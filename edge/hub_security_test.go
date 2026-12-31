package main

import (
	"bytes"
	"crypto/sha256"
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

func TestHubRechecksCertificateChainOnEveryRequest(t *testing.T) {
	dir := filepath.Join(t.TempDir(), "hub")
	if err := initHub(dir, "127.0.0.1"); err != nil {
		t.Fatal(err)
	}
	if err := enroll(dir, "n1", "home", "https://127.0.0.1:9443"); err != nil {
		t.Fatal(err)
	}
	var cfg Config
	if err := readHubFile(filepath.Join(dir, "nodes/n1.json"), &cfg); err != nil {
		t.Fatal(err)
	}
	pair, err := tls.X509KeyPair([]byte(cfg.Cert), []byte(cfg.Key))
	if err != nil {
		t.Fatal(err)
	}
	leaf, err := x509.ParseCertificate(pair.Certificate[0])
	if err != nil {
		t.Fatal(err)
	}
	var hub hubIdentity
	var key string
	if err := readHubFile(filepath.Join(dir, "hub.json"), &hub); err != nil {
		t.Fatal(err)
	}
	if err := readHubFile(filepath.Join(dir, "issuer.json"), &key); err != nil {
		t.Fatal(err)
	}
	ca, _, err := hubSigner(hub.CA, key)
	if err != nil {
		t.Fatal(err)
	}
	post := func(path string, payload any, chain []*x509.Certificate, want int) {
		t.Helper()
		b, err := json.Marshal(payload)
		if err != nil {
			t.Fatal(err)
		}
		r := httptest.NewRequest(http.MethodPost, path, bytes.NewReader(b))
		// Simulates a connection with a previously verified chain; validity
		// changes while the certificate pin and peer identity remain unchanged.
		r.TLS = &tls.ConnectionState{VerifiedChains: [][]*x509.Certificate{chain}}
		w := httptest.NewRecorder()
		hubReportHandler(dir)(w, r)
		if w.Code != want {
			t.Fatalf("%s: got %d want %d", path, w.Code, want)
		}
	}
	// The expired CA test catches the original gap: leaf NotAfter was checked
	// but a chain already verified at the handshake was never checked again.
	expiredCA := *ca
	expiredCA.NotAfter = time.Now().Add(-time.Minute)
	futureLeaf := *leaf
	futureLeaf.NotBefore = time.Now().Add(time.Minute)
	id := strings.Repeat("a", 32)
	if err := os.Mkdir(filepath.Join(dir, "requests"), 0700); err != nil {
		t.Fatal(err)
	}
	if err := writeJSON(filepath.Join(dir, "requests/n1.json"), inventoryTask{id, time.Now().Unix() + 180}); err != nil {
		t.Fatal(err)
	}
	report := Report{Node: "n1", Site: "home", Seq: 1}
	result := inventoryResult{ID: id, Devices: []observation{}}
	for _, chain := range [][]*x509.Certificate{{leaf, &expiredCA}, {&futureLeaf, ca}, {}} {
		post("/v1/report", report, chain, 403)
		post("/v1/discovery", result, chain, 403)
	}
	var row hubRegistration
	if err := readHubRegistration(dir, "n1", &row); err != nil || row.Report.Seq != 0 || row.Seen != 0 {
		t.Fatal("rejected report advanced registry", err)
	}
	if _, err := os.Stat(filepath.Join(dir, "results/n1.json")); !os.IsNotExist(err) {
		t.Fatal("rejected result wrote file", err)
	}
	post("/v1/report", report, []*x509.Certificate{leaf, ca}, 204)
	post("/v1/discovery", result, []*x509.Certificate{leaf, ca}, 204)
	if err := revoke(dir, "n1"); err != nil {
		t.Fatal(err)
	}
	report.Seq++
	post("/v1/report", report, []*x509.Certificate{leaf, ca}, 403)
	post("/v1/discovery", result, []*x509.Certificate{leaf, ca}, 403)
}

func TestHubRejectsSymlinkRegistryDirectory(t *testing.T) {
	dir := filepath.Join(t.TempDir(), "hub")
	if err := initHub(dir, "127.0.0.1"); err != nil {
		t.Fatal(err)
	}
	registry := filepath.Join(dir, "registry")
	outside := filepath.Join(t.TempDir(), "registry")
	if err := os.Mkdir(outside, 0700); err != nil {
		t.Fatal(err)
	}
	if err := os.Remove(registry); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(outside, registry); err != nil {
		t.Fatal(err)
	}
	row := hubRegistration{Node: "n1", Site: "home"}
	now := time.Now()
	cert := &x509.Certificate{Raw: []byte("fixture"), NotBefore: now.Add(-time.Hour), NotAfter: now.Add(time.Hour)}
	cert.Subject.CommonName = "n1"
	row.Fingerprint = sha256.Sum256(cert.Raw)
	path := filepath.Join(outside, "n1.json")
	if err := writeJSON(path, row); err != nil {
		t.Fatal(err)
	}
	if err := revoke(dir, "n1"); err == nil {
		t.Fatal("revocation followed directory alias")
	}
	if err := enroll(dir, "n2", "home", "https://127.0.0.1:9443"); err == nil {
		t.Fatal("enrollment followed directory alias")
	}
	if err := status(dir); err == nil {
		t.Fatal("status followed directory alias")
	}
	b, _ := json.Marshal(Report{Node: "n1", Site: "home", Seq: 1})
	r := httptest.NewRequest(http.MethodPost, "/v1/report", bytes.NewReader(b))
	r.TLS = &tls.ConnectionState{VerifiedChains: [][]*x509.Certificate{{cert}}}
	w := httptest.NewRecorder()
	hubReportHandler(dir)(w, r)
	if w.Code != 403 {
		t.Fatalf("aliased registry accepted: %d", w.Code)
	}
	var got hubRegistration
	if err := readHubFile(path, &got); err != nil || got != row {
		t.Fatal("external row was changed", err)
	}
	if _, err := os.Stat(filepath.Join(outside, "n2.json")); !os.IsNotExist(err) {
		t.Fatal("external registry received new entry", err)
	}
}
