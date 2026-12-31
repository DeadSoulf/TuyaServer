package main

import (
	"context"
	"crypto/tls"
	"crypto/x509"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"testing"
	"time"
)

func TestGracefulStopCheckpointsPendingTelemetry(t *testing.T) {
	t.Run("not_delivered_once", func(t *testing.T) { testGracefulCheckpoint(t, false, true) })
	t.Run("lost_ack_service_restart", func(t *testing.T) { testGracefulCheckpoint(t, true, false) })
}

func testGracefulCheckpoint(t *testing.T, delivered, once bool) {
	dir := filepath.Join(t.TempDir(), "hub")
	agentDir := t.TempDir()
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
	if !pool.AppendCertsFromPEM([]byte(hub.CA)) {
		t.Fatal("invalid fixture CA")
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	// Stop at the first transport response, with an unsuccessful HTTP
	// result for the unacked case. On restart use the real Hub handler.
	requests := make(chan int, 2)
	replayed := make(chan uint64, 2)
	srv := httptest.NewUnstartedServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		select {
		case <-ctx.Done():
			// Capture the committed sequence before allowing the HTTP client
			// to proceed to the next report. There are no discovery requests
			// in this fixture; only the telemetry status is returned.
			result := httptest.NewRecorder()
			hubReportHandler(dir)(result, r)
			if result.Code != http.StatusNoContent {
				t.Errorf("replay status: %d", result.Code)
			}
			var row hubRegistration
			if err := readHubRegistration(dir, "n1", &row); err != nil {
				t.Error(err)
			}
			replayed <- row.Report.Seq
			w.WriteHeader(result.Code)
		default:
			code := http.StatusServiceUnavailable
			if delivered {
				// A request can be committed by the Hub but lose its ACK.
				// Return a failure to the agent after the actual Hub write.
				result := httptest.NewRecorder()
				hubReportHandler(dir)(result, r)
				code = result.Code
			}
			w.WriteHeader(http.StatusServiceUnavailable)
			requests <- code
		}
	}))
	srv.TLS = &tls.Config{MinVersion: tls.VersionTLS13, ClientAuth: tls.RequireAndVerifyClientCert, ClientCAs: pool, Certificates: []tls.Certificate{pair}}
	srv.StartTLS()
	defer srv.Close()
	if err := enroll(dir, "n1", "home", srv.URL); err != nil {
		t.Fatal(err)
	}
	if err := os.Rename(filepath.Join(dir, "nodes/n1.json"), filepath.Join(agentDir, "node.json")); err != nil {
		t.Fatal(err)
	}
	done := make(chan error, 1)
	go func() { done <- run(ctx, agentDir, false) }()
	select {
	case code := <-requests:
		if delivered && code != http.StatusNoContent {
			t.Fatalf("fixture report was not committed: %d", code)
		}
	case err := <-done:
		t.Fatalf("agent stopped before HTTP attempt: %v", err)
	case <-ctx.Done():
		t.Fatal("no HTTP attempt")
	}
	cancel()
	if err := <-done; err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(agentDir, "state.json")
	var saved State
	if err := readHubFile(path, &saved); err != nil {
		t.Fatal(err)
	}
	if saved.Seq != 1 || len(saved.Queue) != 1 || saved.Queue[0].Seq != 1 {
		t.Fatalf("pending report not checkpointed: %+v", saved)
	}
	// Both the diagnostic and normal service load the existing format.
	// Confirm replay and the next sample using a fresh context.
	restart, stop := context.WithTimeout(context.Background(), 5*time.Second)
	defer stop()
	restarted := make(chan error, 1)
	go func() { restarted <- run(restart, agentDir, once) }()
	for _, want := range []uint64{1, 2} {
		select {
		case got := <-replayed:
			if got != want {
				t.Fatalf("replay sequence got %d want %d", got, want)
			}
		case <-restart.Done():
			t.Fatalf("missing replay sequence %d", want)
		}
	}
	if !once {
		stop()
	}
	if err := <-restarted; err != nil {
		t.Fatal(err)
	}
	var row hubRegistration
	if err := readHubRegistration(dir, "n1", &row); err != nil || row.Report.Seq != 2 {
		t.Fatalf("restart did not deliver queued/new reports: %+v %v", row, err)
	}
}

func TestCheckpointPendingWriteBudgetAndFailure(t *testing.T) {
	path := filepath.Join(t.TempDir(), "state.json")
	s := State{Node: "n", Site: "s"}
	end, err := s.reserve(path, s.Seq)
	if err != nil || end != reservationSize {
		t.Fatal("reservation failed", err)
	}
	before, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	s.appendSample(1)
	s.Queue = nil // the sample was acknowledged
	bad := filepath.Join(path, "impossible")
	if err := s.checkpointPending(bad); err != nil {
		t.Fatal("acknowledged stop attempted a write", err)
	}
	after, err := os.ReadFile(path)
	if err != nil || string(before) != string(after) {
		t.Fatal("empty checkpoint changed lease", err)
	}
	s.appendSample(1)
	if err := s.checkpointPending(bad); err == nil {
		t.Fatal("checkpoint write failure was ignored")
	}
	if err := s.checkpointPending(path); err != nil {
		t.Fatal(err)
	}
	var saved State
	if err := readHubFile(path, &saved); err != nil || saved.Seq != 2 || len(saved.Queue) != 1 || saved.Queue[0].Seq != 2 {
		t.Fatal("checkpoint did not preserve highest generated sequence", err)
	}
}
