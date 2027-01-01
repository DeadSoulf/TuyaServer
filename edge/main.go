// TuyaServer Edge Lite: optional locally approved Tuya session transport.
package main

import (
	"bytes"
	"context"
	"crypto/tls"
	"crypto/x509"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"net/url"
	"os"
	"os/signal"
	"path/filepath"
	"regexp"
	"runtime"
	"strings"
	"syscall"
	"time"
)

const version = "0.1.7"

type Config struct{ Node, Site, Endpoint, CA, Cert, Key string }
type Report struct {
	Node, Site, Version, Arch string
	Seq                       uint64
	Started, Time             int64
	Memory                    uint64
	Load                      string
}
type State struct {
	Node, Site string
	Seq        uint64
	Queue      []Report
	Dropped    uint64
}

var idPattern = regexp.MustCompile("^[a-zA-Z0-9][a-zA-Z0-9_-]{0,47}$")

func validID(s string) bool { return idPattern.MatchString(s) }
func writeJSON(path string, v any) error {
	dir := filepath.Dir(path)
	f, e := os.CreateTemp(dir, ".write-")
	if e != nil {
		return e
	}
	defer os.Remove(f.Name())
	if e = json.NewEncoder(f).Encode(v); e == nil {
		e = f.Sync()
	}
	if ce := f.Close(); e == nil {
		e = ce
	}
	if e != nil {
		return e
	}
	if e = os.Rename(f.Name(), path); e != nil {
		return e
	}
	d, e := os.Open(dir)
	if e != nil {
		return e
	}
	defer d.Close()
	return d.Sync()
}
// Read and validate the same descriptor; reject aliases, special files and
// oversized local state without ever blocking on a FIFO or reading past the cap.
// Agent mounts can have RouterOS-assigned permissions; Hub files must be private.
func readBoundedRegular(path string, limit int64, private bool) ([]byte, error) {
	f, err := os.OpenFile(path, os.O_RDONLY|syscall.O_NOFOLLOW|syscall.O_NONBLOCK, 0)
	if err != nil {
		return nil, err
	}
	defer f.Close()
	info, err := f.Stat()
	if err != nil {
		return nil, err
	}
	if !info.Mode().IsRegular() || (private && info.Mode().Perm()&0077 != 0) || info.Size() > limit {
		return nil, errors.New("invalid local file or permissions")
	}
	b, err := io.ReadAll(io.LimitReader(f, limit+1))
	if err != nil {
		return nil, err
	}
	if int64(len(b)) > limit {
		return nil, errors.New("local file exceeds size limit")
	}
	return b, nil
}

func transport(c Config) (*http.Client, error) {
	u, e := url.Parse(c.Endpoint)
	if e != nil || u.Scheme != "https" || u.User != nil || u.Path != "" || u.RawQuery != "" || u.Fragment != "" || u.Port() == "" || !validID(c.Node) || !validID(c.Site) {
		return nil, errors.New("invalid node configuration")
	}
	ip := net.ParseIP(u.Hostname())
	if !ip.IsPrivate() && !ip.IsLoopback() {
		return nil, errors.New("private hub address required")
	}
	roots := x509.NewCertPool()
	if !roots.AppendCertsFromPEM([]byte(c.CA)) {
		return nil, errors.New("invalid CA")
	}
	cert, e := tls.X509KeyPair([]byte(c.Cert), []byte(c.Key))
	if e != nil {
		return nil, e
	}
	return &http.Client{Timeout: 10 * time.Second, Transport: &http.Transport{TLSClientConfig: &tls.Config{MinVersion: tls.VersionTLS13, Certificates: []tls.Certificate{cert}, RootCAs: roots}, IdleConnTimeout: 90 * time.Second}, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}, nil
}
func (s *State) appendSample(start int64) {
	var m runtime.MemStats
	runtime.ReadMemStats(&m)
	load := ""
	if b, e := os.ReadFile("/proc/loadavg"); e == nil {
		if fields := strings.Fields(string(b)); len(fields) > 0 && len(fields[0]) < 24 {
			load = fields[0]
		}
	}
	s.Seq++
	if len(s.Queue) >= 60 {
		s.Queue = s.Queue[1:]
		s.Dropped++
	}
	s.Queue = append(s.Queue, Report{Node: s.Node, Site: s.Site, Version: version, Arch: runtime.GOARCH, Seq: s.Seq, Started: start, Time: time.Now().Unix(), Memory: m.Alloc, Load: load})
}
// Retry only a transient transport outage, or a gateway/service failure,
// using the identical serialized report at the same authenticated endpoint.
// Never retry certificate verification, authentication, conflict or redirect.
func retryableReportError(err error) bool {
	var certErr *tls.CertificateVerificationError
	if errors.As(err, &certErr) {
		return false
	}
	var netErr net.Error
	return errors.Is(err, io.EOF) || errors.Is(err, io.ErrUnexpectedEOF) ||
		errors.Is(err, syscall.ECONNRESET) || errors.Is(err, syscall.ECONNREFUSED) ||
		errors.Is(err, syscall.EPIPE) || errors.Is(err, syscall.ENETUNREACH) ||
		errors.Is(err, syscall.EHOSTUNREACH) || (errors.As(err, &netErr) && netErr.Timeout())
}

func sendReport(ctx context.Context, cl *http.Client, endpoint string, b []byte) (http.Header, error) {
	for attempt := 0; attempt < 2; attempt++ {
		req, err := http.NewRequestWithContext(ctx, http.MethodPost, endpoint+"/v1/report", bytes.NewReader(b))
		if err != nil {
			return nil, err
		}
		req.Header.Set("Content-Type", "application/json")
		r, err := cl.Do(req)
		var retry bool
		if err != nil {
			retry = retryableReportError(err)
			err = errors.New("connection or TLS failure")
		} else {
			r.Body.Close()
			if r.StatusCode == http.StatusNoContent {
				return r.Header, nil
			}
			retry = r.StatusCode == http.StatusBadGateway || r.StatusCode == http.StatusServiceUnavailable || r.StatusCode == http.StatusGatewayTimeout
			err = fmt.Errorf("hub HTTP %d", r.StatusCode)
		}
		if !retry || attempt != 0 || ctx.Err() != nil {
			return nil, err
		}
		// Discard old idle connections before re-dialing; OS routing may
		// have recovered. This never selects an alternative endpoint.
		cl.CloseIdleConnections()
		select {
		case <-ctx.Done():
			return nil, ctx.Err()
		case <-time.After(250 * time.Millisecond):
		}
	}
	return nil, errors.New("report retry exhausted")
}

func flush(ctx context.Context, cl *http.Client, endpoint string, s *State) error {
	for len(s.Queue) > 0 {
		b, e := json.Marshal(s.Queue[0])
		if e != nil {
			return e
		}
		h, e := sendReport(ctx, cl, endpoint, b)
		if e != nil {
			return e
		}
		s.Queue = s.Queue[1:]
		// Process only after the final telemetry ACK. Never hold up queued reports.
		if len(s.Queue) == 0 && h.Get(taskHeader) != "" {
			return sendInventory(ctx, cl, endpoint, h, "/inventory/devices.json")
		}
	}
	return nil
}

// Reserve sequence numbers before use. A crash only skips unused numbers.
// Seq on disk remains compatible with 0.1.0 and the diagnostic once command.
// The last 60 samples are buffered in RAM during service. A controlled stop
// checkpoints only unsent samples; an abrupt power loss can still lose RAM.
const reservationSize uint64 = 1440

func (s *State) reserve(path string, high uint64) (uint64, error) {
	if s.Seq < high {
		return high, nil
	}
	if s.Seq == ^uint64(0) {
		return high, errors.New("sequence exhausted")
	}
	end := s.Seq + min(reservationSize, ^uint64(0)-s.Seq)
	snapshot := State{Node: s.Node, Site: s.Site, Seq: end, Dropped: s.Dropped}
	if err := writeJSON(path, snapshot); err != nil {
		return high, err
	}
	return end, nil
}

// A controlled stop can retain the unsent suffix using the old on-disk
// format. An empty queue needs no extra NAND write.
func (s *State) checkpointPending(path string) error {
	if len(s.Queue) == 0 {
		return nil
	}
	return writeJSON(path, s)
}

func run(ctx context.Context, dir string, once bool) (retErr error) {
	// Serialize both commands on the directory, since state.json is replaced.
	lock, err := os.Open(dir)
	if err != nil {
		return err
	}
	defer lock.Close()
	if err := syscall.Flock(int(lock.Fd()), syscall.LOCK_EX|syscall.LOCK_NB); err != nil {
		return fmt.Errorf("cannot lock node data directory: %w", err)
	}
	b, e := readBoundedRegular(filepath.Join(dir, "node.json"), 65536, false)
	if e != nil {
		return e
	}
	var c Config
	if json.Unmarshal(b, &c) != nil {
		return errors.New("invalid node.json")
	}
	cl, e := transport(c)
	if e != nil {
		return e
	}
	defer cl.CloseIdleConnections()
	path := filepath.Join(dir, "state.json")
	s := State{Node: c.Node, Site: c.Site}
	if b, e = readBoundedRegular(path, 256<<10, false); e == nil {
		var saved State
		if json.Unmarshal(b, &saved) != nil || saved.Node != c.Node || saved.Site != c.Site || len(saved.Queue) > 60 || saved.Seq < uint64(len(saved.Queue)) {
			return errors.New("invalid state or node mismatch")
		}
		s = saved
		for i, r := range s.Queue {
			if r.Node != s.Node || r.Site != s.Site || r.Seq == 0 || r.Seq != s.Seq-uint64(len(s.Queue)-1-i) {
				return errors.New("bad queue")
			}
		}
	} else if !os.IsNotExist(e) {
		return e
	}
	start := time.Now().Unix()
	high := s.Seq
	// Keep the existing state.json format: the saved Seq is the highest
	// generated number, and the pending queue is its contiguous suffix.
	// Only reclaim unused lease numbers after the last transport call has
	// returned, while holding the same exclusive directory lock.
	sampled := false
	defer func() {
		if !once && sampled && retErr == nil && ctx.Err() != nil {
			if err := s.checkpointPending(path); err != nil {
				retErr = fmt.Errorf("checkpoint pending telemetry: %w", err)
			}
		}
	}()
	if !once {
	  bindings, err:=loadAgentTransport(dir)
	  if err!=nil {log.Print("Tuya transport disabled: invalid local allowlist")} else if len(bindings)>0 {
	    transportCtx, stop:=context.WithCancel(ctx)
	    finished:=make(chan struct{})
	    go func(){defer close(finished);runAgentTransport(transportCtx,cl,c,bindings)}()
	    defer func(){stop();<-finished}()
	  }
	}
	var nextLog time.Time
	for {
		if ctx.Err() != nil {
			return nil
		}
		if once {
			if s.Seq == ^uint64(0) {
				return errors.New("sequence exhausted")
			}
			s.appendSample(start)
			if e = writeJSON(path, &s); e != nil {
				return e
			}
		} else {
			high, e = s.reserve(path, high)
			if e != nil {
				return e
			}
			s.appendSample(start)
			sampled = true
		}
		call, cancel := context.WithTimeout(ctx, 25*time.Second)
		e = flush(call, cl, c.Endpoint, &s)
		cancel()
		if time.Now().After(nextLog) {
			if e != nil {
				log.Printf("%v, pending=%d dropped=%d", e, len(s.Queue), s.Dropped)
			} else {
				log.Printf("ack seq=%d", s.Seq)
			}
			nextLog = time.Now().Add(time.Hour)
		}
		if once {
			return e
		}
		select {
		case <-ctx.Done():
			return nil
		case <-time.After(time.Minute):
		}
	}
}
func cli(a []string) error {
	if len(a) == 0 {
		a = []string{"run", "/data"}
	}
	switch {
	case len(a) == 1 && a[0] == "--version":
		fmt.Println(version)
		return nil
	case len(a) == 3 && a[0] == "init":
		return initHub(a[1], a[2])
	case len(a) == 5 && a[0] == "enroll":
		return enroll(a[1], a[2], a[3], a[4])
	case len(a) == 3 && a[0] == "revoke":
		return revoke(a[1], a[2])
	case len(a) == 3 && a[0] == "serve":
		return serve(a[1], a[2])
	case len(a) == 2 && a[0] == "status":
		return status(a[1])
	case len(a) == 2 && a[0] == "cert-status":
		return printCertificateStatus(a[1])
	case len(a) == 2 && a[0] == "renew-hub-cert":
		return renewHubCertificate(a[1])
	case len(a) == 2 && (a[0] == "run" || a[0] == "once"):
		ctx, stop := signal.NotifyContext(context.Background(), syscall.SIGTERM, os.Interrupt)
		defer stop()
		return run(ctx, a[1], a[0] == "once")
	}
	return errors.New("usage: edge init DIR IP | enroll DIR NODE SITE https://IP:PORT | revoke DIR NODE | status DIR | cert-status DIR | renew-hub-cert DIR | serve DIR IP:PORT | run DIR | once DIR | --version")
}
func main() {
	syscall.Umask(0077)
	if e := cli(os.Args[1:]); e != nil {
		log.Fatal(e)
	}
}
