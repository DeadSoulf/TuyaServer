package main

import (
	"bytes"
	"context"
	"crypto/tls"
	"crypto/x509"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func TestInventoryValidation(t *testing.T) {
	p := filepath.Join(t.TempDir(), "devices.json")
	valid := observation{IP: "192.168.15.9", MAC: "02:ab:00:00:00:09", Protocol: "dhcp", Name: "door"}
	if _, reason := readSnapshot(p); reason != "inventory_unavailable" {
		t.Fatal(reason)
	}
	if err := writeJSON(p, []observation{valid, valid}); err != nil {
		t.Fatal(err)
	}
	if rows, reason := readSnapshot(p); reason != "" || len(rows) != 1 || rows[0].MAC != "02:AB:00:00:00:09" {
		t.Fatal(reason, rows)
	}
	past := time.Now().Add(-151 * time.Second)
	if err := os.Chtimes(p, past, past); err != nil {
		t.Fatal(err)
	}
	if _, reason := readSnapshot(p); reason != "inventory_stale" {
		t.Fatal(reason)
	}
	for _, bad := range []observation{
		{IP: "203.0.113.2", MAC: valid.MAC, Protocol: "arp"},
		{IP: "127.0.0.1", MAC: valid.MAC, Protocol: "arp"},
		{IP: valid.IP, MAC: "01:23:45:67:89:ab", Protocol: "dhcp"},
		{IP: valid.IP, MAC: valid.MAC, Name: "a\nb", Protocol: "arp"},
		{IP: valid.IP, MAC: valid.MAC, Protocol: "shell"},
	} {
		if _, ok := cleanDevices([]observation{bad}); ok {
			t.Fatal("invalid device accepted")
		}
	}
	if _, ok := cleanDevices(make([]observation, 513)); ok {
		t.Fatal("unlimited rows")
	}
	if err := os.WriteFile(p, []byte(strings.Repeat(" ", maxInventory)+"[]"), 0600); err != nil {
		t.Fatal(err)
	}
	if _, reason := readSnapshot(p); reason != "inventory_invalid" {
		t.Fatal(reason)
	}
}

func TestInventoryMTLS(t *testing.T) {
	dir := filepath.Join(t.TempDir(), "hub")
	if err := initHub(dir, "127.0.0.1"); err != nil {
		t.Fatal(err)
	}
	var hub hubIdentity
	if err := readHubFile(filepath.Join(dir, "hub.json"), &hub); err != nil {
		t.Fatal(err)
	}
	pair, err := tls.X509KeyPair([]byte(hub.Cert), []byte(hub.Key))
	if err != nil {
		t.Fatal(err)
	}
	pool := x509.NewCertPool()
	pool.AppendCertsFromPEM([]byte(hub.CA))
	srv := httptest.NewUnstartedServer(hubReportHandler(dir))
	srv.TLS = &tls.Config{MinVersion: tls.VersionTLS13, ClientAuth: tls.RequireAndVerifyClientCert, ClientCAs: pool, Certificates: []tls.Certificate{pair}}
	srv.StartTLS()
	defer srv.Close()
	client := func(node string) *http.Client {
		if err := enroll(dir, node, "home", srv.URL); err != nil {
			t.Fatal(err)
		}
		var cfg Config
		if err := readHubFile(filepath.Join(dir, "nodes", node+".json"), &cfg); err != nil {
			t.Fatal(err)
		}
		cl, err := transport(cfg)
		if err != nil {
			t.Fatal(err)
		}
		t.Cleanup(cl.CloseIdleConnections)
		return cl
	}
	a, b := client("n1"), client("n2")
	if err := os.Mkdir(filepath.Join(dir, "requests"), 0700); err != nil {
		t.Fatal(err)
	}
	request := func(id string, ttl int64) {
		if err := writeJSON(filepath.Join(dir, "requests/n1.json"), inventoryTask{id, time.Now().Unix() + ttl}); err != nil {
			t.Fatal(err)
		}
	}
	ack := func(cl *http.Client, n string, seq uint64, want string) http.Header {
		payload, _ := json.Marshal(Report{Node: n, Site: "home", Seq: seq})
		resp, err := cl.Post(srv.URL+"/v1/report", "application/json", bytes.NewReader(payload))
		if err != nil {
			t.Fatal(err)
		}
		defer resp.Body.Close()
		if resp.StatusCode != 204 || resp.Header.Get(taskHeader) != want {
			t.Fatal("invalid task delivery", resp.StatusCode, resp.Header.Get(taskHeader))
		}
		return resp.Header
	}
	path := filepath.Join(t.TempDir(), "devices.json")
	if err := writeJSON(path, []observation{{IP: "10.1.1.2", MAC: "02:00:00:00:00:12", Protocol: "arp"}}); err != nil {
		t.Fatal(err)
	}
	id := strings.Repeat("b", 32)
	request(id, -1)
	ack(a, "n1", 1, "")
	request(id, 180)
	ack(b, "n2", 1, "")
	h := ack(a, "n1", 2, id)
	send := func(cl *http.Client, h http.Header) error {
		return sendInventory(context.Background(), cl, srv.URL, h, path)
	}
	if send(b, h) == nil {
		t.Fatal("cross-node result")
	}
	if err := send(a, h); err != nil {
		t.Fatal(err)
	}
	if send(a, h) == nil {
		t.Fatal("duplicate result accepted")
	}
	var stored inventoryResult
	if err := readHubFile(filepath.Join(dir, "results/n1.json"), &stored); err != nil || len(stored.Devices) != 1 || stored.ID != id || stored.Seen <= 0 {
		t.Fatal("missing completion")
	}
	ack(a, "n1", 3, "")
	id2 := strings.Repeat("a", 32)
	request(id2, 180)
	if send(a, h) == nil {
		t.Fatal("old result accepted")
	}
	h = ack(a, "n1", 4, id2)
	if err := revoke(dir, "n1"); err != nil {
		t.Fatal(err)
	}
	if send(a, h) == nil {
		t.Fatal("revoked client uploaded a result")
	}
}
