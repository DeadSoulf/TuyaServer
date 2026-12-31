package main

import (
	"bytes"
	"context"
	"crypto/tls"
	"crypto/x509"
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"sync"
	"testing"
	"time"
)

// First ACK is lost after a durable Hub write. A second report must have
// exactly the same bytes and not repeat the registry write/Seen update.
func TestReportRetryAfterLostACK(t *testing.T) {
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
	var mu sync.Mutex
	var bodies, rows [][]byte
	srv := httptest.NewUnstartedServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		defer mu.Unlock()
		body, err := io.ReadAll(r.Body)
		if err != nil {
			t.Error(err)
			w.WriteHeader(500)
			return
		}
		bodies = append(bodies, body)
		r.Body = io.NopCloser(bytes.NewReader(body))
		result := httptest.NewRecorder()
		hubReportHandler(dir)(result, r)
		if result.Code != 204 {
			t.Errorf("durable report rejected: %d", result.Code)
		}
		row, err := os.ReadFile(filepath.Join(dir, "registry/n1.json"))
		if err != nil {
			t.Error(err)
		}
		rows = append(rows, row)
		if len(rows) == 1 {
			w.WriteHeader(503)
		} else {
			w.WriteHeader(result.Code)
		}
	}))
	srv.TLS = &tls.Config{MinVersion: tls.VersionTLS13, ClientAuth: tls.RequireAndVerifyClientCert, ClientCAs: pool, Certificates: []tls.Certificate{pair}}
	srv.StartTLS()
	defer srv.Close()
	if err := enroll(dir, "n1", "site", srv.URL); err != nil {
		t.Fatal(err)
	}
	var cfg Config
	if err := readHubFile(filepath.Join(dir, "nodes/n1.json"), &cfg); err != nil {
		t.Fatal(err)
	}
	cl, err := transport(cfg)
	if err != nil {
		t.Fatal(err)
	}
	defer cl.CloseIdleConnections()
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	s := State{Queue: []Report{{Node: "n1", Site: "site", Seq: 42}}}
	if err := flush(ctx, cl, cfg.Endpoint, &s); err != nil || len(s.Queue) != 0 {
		t.Fatal("queued report not recovered", err)
	}
	mu.Lock()
	defer mu.Unlock()
	if len(bodies) != 2 || len(rows) != 2 || !bytes.Equal(bodies[0], bodies[1]) || !bytes.Equal(rows[0], rows[1]) {
		t.Fatal("retry not an exact, idempotent replay")
	}
}

type reportRoundTripper func(*http.Request) (*http.Response, error)

func (f reportRoundTripper) RoundTrip(r *http.Request) (*http.Response, error) {
	return f(r)
}

func TestReportRetryBoundaries(t *testing.T) {
	for _, tc := range []struct {
		name string
		code, attempts int
		err error
		succeed bool
	}{
		{"forbidden", 403, 1, nil, false},
		{"conflict", 409, 1, nil, false},
		{"redirect", 302, 1, nil, false},
		{"unavailable", 503, 2, nil, false},
		{"transport-eof", 0, 2, io.EOF, true},
		{"certificate-rejected", 0, 1, &tls.CertificateVerificationError{Err: errors.New("fixture")}, false},
	} {
		t.Run(tc.name, func(t *testing.T) {
			attempts := 0
			cl := &http.Client{Transport: reportRoundTripper(func(r *http.Request) (*http.Response, error) {
				attempts++
				if r.URL.String() != "https://127.0.0.1:9443/v1/report" {
					t.Fatal("retry changed endpoint")
				}
				if tc.succeed && attempts == 2 {
					return &http.Response{StatusCode: 204, Header: make(http.Header), Body: http.NoBody}, nil
				}
				if tc.err != nil {
					return nil, tc.err
				}
				return &http.Response{StatusCode: tc.code, Header: make(http.Header), Body: http.NoBody}, nil
			})}
			s := State{Queue: []Report{{Node: "n", Site: "s", Seq: 1}}}
			err := flush(context.Background(), cl, "https://127.0.0.1:9443", &s)
			if attempts != tc.attempts || (err == nil) != tc.succeed || (len(s.Queue) == 0) != tc.succeed {
				t.Fatalf("attempts=%d queue=%d error=%v", attempts, len(s.Queue), err)
			}
		})
	}
	// Cancellation must not permit an extra retry or consume the queue.
	ctx, cancel := context.WithCancel(context.Background())
	attempts := 0
	cl := &http.Client{Transport: reportRoundTripper(func(r *http.Request) (*http.Response, error) {
		attempts++
		cancel()
		return nil, io.EOF
	})}
	s := State{Queue: []Report{{Seq: 1}}}
	if err := flush(ctx, cl, "https://127.0.0.1:9443", &s); err == nil || attempts != 1 || len(s.Queue) != 1 {
		t.Fatal("cancellation retried or consumed pending report")
	}
}
