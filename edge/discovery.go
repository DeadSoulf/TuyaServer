package main

import (
	"bytes"
	"context"
	"crypto/sha256"
	"crypto/x509"
	"encoding/json"
	"errors"
	"io"
	"net"
	"net/http"
	"net/netip"
	"os"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"syscall"
	"time"
	"unicode"
)

// The sole task type is a read-only snapshot of a local mount. The Hub
// cannot supply a path, target, URL, credentials or a shell command.
const (
	taskHeader   = "X-Edge-Inventory"
	expiryHeader = "X-Edge-Expires"
	maxInventory = 256 << 10
)

var inventoryID = regexp.MustCompile("^[a-f0-9]{32}$")

type inventoryTask struct {
	ID      string `json:"id"`
	Expires int64  `json:"expires"`
}

func (q inventoryTask) live() bool {
	now := time.Now().Unix()
	return inventoryID.MatchString(q.ID) && q.Expires > now && q.Expires <= now+300
}

type observation struct {
	MAC      string `json:"mac"`
	IP       string `json:"ip"`
	Name     string `json:"name"`
	Vendor   string `json:"vendor"`
	Model    string `json:"model"`
	Protocol string `json:"protocol"`
}

type inventoryResult struct {
	ID      string        `json:"id"`
	Seen    int64         `json:"seen"`
	Devices []observation `json:"devices"`
	Error   string        `json:"error,omitempty"`
}

func cleanDevices(devices []observation) ([]observation, bool) {
	if devices == nil || len(devices) > 512 {
		return nil, false
	}
	out := make([]observation, 0, len(devices))
	seen := make(map[string]bool)
	for _, d := range devices {
		ip, err := netip.ParseAddr(d.IP)
		mac, e := net.ParseMAC(d.MAC)
		if err != nil || !ip.Is4() || !ip.IsPrivate() || e != nil || len(mac) != 6 ||
			mac[0]&1 != 0 || mac.String() == "00:00:00:00:00:00" ||
			(d.Protocol != "dhcp" && d.Protocol != "arp") {
			return nil, false
		}
		for _, s := range []string{d.Name, d.Vendor, d.Model} {
			if len(s) > 96 || strings.IndexFunc(s, unicode.IsControl) >= 0 {
				return nil, false
			}
		}
		d.MAC = strings.ToUpper(mac.String())
		key := d.MAC + "/" + d.IP
		if !seen[key] {
			seen[key] = true
			out = append(out, d)
		}
	}
	return out, true
}

func readSnapshot(path string) ([]observation, string) {
	f, err := os.OpenFile(path, os.O_RDONLY|syscall.O_NOFOLLOW|syscall.O_NONBLOCK, 0)
	if err != nil {
		return nil, "inventory_unavailable"
	}
	defer f.Close()
	info, err := f.Stat()
	if err != nil || !info.Mode().IsRegular() || info.Size() > maxInventory {
		return nil, "inventory_invalid"
	}
	if age := time.Since(info.ModTime()); age > 150*time.Second || age < -30*time.Second {
		return nil, "inventory_stale"
	}
	b, err := io.ReadAll(io.LimitReader(f, maxInventory+1))
	var devices []observation
	if err != nil || len(b) > maxInventory || json.Unmarshal(b, &devices) != nil {
		return nil, "inventory_invalid"
	}
	clean, ok := cleanDevices(devices)
	if !ok {
		return nil, "inventory_invalid"
	}
	return clean, ""
}

func sendInventory(ctx context.Context, cl *http.Client, endpoint string, h http.Header, path string) error {
	expires, err := strconv.ParseInt(h.Get(expiryHeader), 10, 64)
	q := inventoryTask{h.Get(taskHeader), expires}
	if err != nil || !q.live() {
		return errors.New("invalid or expired discovery request")
	}
	devices, reason := readSnapshot(path)
	if devices == nil {
		devices = []observation{}
	}
	payload, err := json.Marshal(inventoryResult{ID: q.ID, Devices: devices, Error: reason})
	if err != nil || len(payload) >= maxInventory {
		payload, _ = json.Marshal(inventoryResult{ID: q.ID, Devices: []observation{}, Error: "inventory_invalid"})
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, endpoint+"/v1/discovery", bytes.NewReader(payload))
	if err != nil {
		return err
	}
	req.Header.Set("Content-Type", "application/json")
	resp, err := cl.Do(req)
	if err != nil {
		return errors.New("discovery connection failed")
	}
	resp.Body.Close()
	if resp.StatusCode != http.StatusNoContent {
		return errors.New("hub rejected discovery result")
	}
	return nil
}

func privateDir(path string) bool {
	info, err := os.Lstat(path)
	return err == nil && info.IsDir() && info.Mode().Perm()&0077 == 0
}

// Called while holding the Hub directory lock. The durable result is the
// completion marker, even after a Hub restart or a lost HTTP response.
func pendingTask(dir, node string) (inventoryTask, bool) {
	requests := filepath.Join(dir, "requests")
	var q inventoryTask
	if !privateDir(requests) || readHubFile(filepath.Join(requests, node+".json"), &q) != nil || !q.live() {
		return q, false
	}
	results := filepath.Join(dir, "results")
	if err := os.Mkdir(results, 0700); err != nil && !os.IsExist(err) {
		return q, false
	}
	if !privateDir(results) {
		return q, false
	}
	path := filepath.Join(results, node+".json")
	info, err := os.Lstat(path)
	if os.IsNotExist(err) {
		return q, true
	}
	if err != nil || !info.Mode().IsRegular() || info.Mode().Perm()&0077 != 0 || info.Size() > maxInventory {
		return q, false
	}
	var previous struct{ ID string }
	b, err := os.ReadFile(path)
	return q, err == nil && json.Unmarshal(b, &previous) == nil && previous.ID != q.ID
}

func receiveResult(dir string, w http.ResponseWriter, r *http.Request, cert *x509.Certificate) {
	node := cert.Subject.CommonName
	if !validID(node) || time.Now().After(cert.NotAfter) {
		w.WriteHeader(403)
		return
	}
	var result inventoryResult
	dec := json.NewDecoder(http.MaxBytesReader(w, r.Body, maxInventory))
	dec.DisallowUnknownFields()
	if dec.Decode(&result) != nil || dec.Decode(new(any)) != io.EOF || !inventoryID.MatchString(result.ID) {
		w.WriteHeader(400)
		return
	}
	normalized, ok := cleanDevices(result.Devices)
	if !ok || (result.Error != "" && (len(normalized) > 0 || (result.Error != "inventory_invalid" &&
		result.Error != "inventory_unavailable" && result.Error != "inventory_stale"))) {
		w.WriteHeader(400)
		return
	}
	result.Devices = normalized
	code := 204
	err := withHubLock(dir, func() error {
		var row hubRegistration
		if readHubRegistration(dir, node, &row) != nil || currentHubClient(r) == nil ||
			row.Revoked || row.Node != node || row.Fingerprint != sha256.Sum256(cert.Raw) {
			code = 403
			return nil
		}
		q, pending := pendingTask(dir, node)
		if !pending || q.ID != result.ID {
			code = 409
			return nil
		}
		result.Seen = time.Now().Unix()
		if b, err := json.Marshal(result); err != nil || len(b) >= maxInventory {
			code = 413
			return nil
		}
		return writeJSON(filepath.Join(dir, "results", node+".json"), result)
	})
	if err != nil {
		code = 503
	}
	w.WriteHeader(code)
}
