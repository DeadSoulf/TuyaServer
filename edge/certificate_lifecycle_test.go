package main

import (
	"bytes"
	"context"
	"crypto/sha256"
	"crypto/tls"
	"crypto/x509"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"testing"
	"time"
)

func TestCertificateLifecyclePreservesNodeIdentity(t *testing.T) {
	dir := filepath.Join(t.TempDir(), "hub")
	if err := cli([]string{"init", dir, "127.0.0.1"}); err != nil {
		t.Fatal(err)
	}
	endpoint := "https://127.0.0.1:9443"
	for _, node := range []string{"active", "revoked"} {
		if err := cli([]string{"enroll", dir, node, "site", endpoint}); err != nil {
			t.Fatal(err)
		}
	}
	if err := cli([]string{"revoke", dir, "revoked"}); err != nil {
		t.Fatal(err)
	}
	paths := []string{"issuer.json", "nodes/active.json", "nodes/revoked.json", "registry/active.json", "registry/revoked.json"}
	saved := make(map[string][]byte)
	for _, path := range paths {
		var err error
		saved[path], err = os.ReadFile(filepath.Join(dir, path))
		if err != nil {
			t.Fatal(err)
		}
	}
	oldHub, oldCA, oldLeaf, _, err := loadHubLifecycle(dir)
	if err != nil {
		t.Fatal(err)
	}
	pre, err := inspectCertificates(dir)
	if err != nil || pre.CA.State != "valid" || pre.Hub.State != "valid" || len(pre.Nodes) != 2 || pre.Nodes[0].Revoked || !pre.Nodes[1].Revoked {
		t.Fatalf("unexpected expiry report: %+v %v", pre, err)
	}
	if err := cli([]string{"renew-hub-cert", dir}); err != nil {
		t.Fatal(err)
	}
	hub, ca, leaf, _, err := loadHubLifecycle(dir)
	if err != nil || hub.CA != oldHub.CA || hub.Host != oldHub.Host || sha256.Sum256(ca.Raw) != sha256.Sum256(oldCA.Raw) ||
		bytes.Equal(leaf.RawSubjectPublicKeyInfo, oldLeaf.RawSubjectPublicKeyInfo) || leaf.NotAfter.After(ca.NotAfter) {
		t.Fatal("renewal changed trust or failed to rotate server key", err)
	}
	for _, path := range paths {
		b, err := os.ReadFile(filepath.Join(dir, path))
		if err != nil || !bytes.Equal(b, saved[path]) {
			t.Fatalf("renewal modified %s: %v", path, err)
		}
	}

	// Simulate a Hub restart, using the new leaf and exactly the old node
	// credential; revoked node remains rejected even though its CA is valid.
	pair, err := tls.X509KeyPair([]byte(hub.Cert), []byte(hub.Key))
	if err != nil {
		t.Fatal(err)
	}
	pool := x509.NewCertPool()
	pool.AddCert(ca)
	srv := httptest.NewUnstartedServer(hubReportHandler(dir))
	srv.TLS = &tls.Config{MinVersion: tls.VersionTLS13, ClientAuth: tls.RequireAndVerifyClientCert, ClientCAs: pool, Certificates: []tls.Certificate{pair}}
	srv.StartTLS()
	defer srv.Close()
	for _, node := range []string{"active", "revoked"} {
		var cfg Config
		if err := readHubFile(filepath.Join(dir, "nodes", node+".json"), &cfg); err != nil {
			t.Fatal(err)
		}
		cfg.Endpoint = srv.URL // test listener's temporary loopback port
		cl, err := transport(cfg)
		if err != nil {
			t.Fatal(err)
		}
		defer cl.CloseIdleConnections()
		state := State{Queue: []Report{{Node: node, Site: "site", Seq: 1}}}
		err = flush(context.Background(), cl, srv.URL, &state)
		if (node == "active" && (err != nil || len(state.Queue) != 0)) ||
			(node == "revoked" && (err == nil || len(state.Queue) != 1)) {
			t.Fatalf("node authorization after renewal: %s %v", node, err)
		}
	}
	// Registry mismatch must stop expiry inspection rather than imply a
	// healthy registration for an unrecognized credential.
	var row hubRegistration
	if err := readHubRegistration(dir, "active", &row); err != nil {
		t.Fatal(err)
	}
	row.Fingerprint[0] ^= 1
	if err := writeJSON(filepath.Join(dir, "registry/active.json"), row); err != nil {
		t.Fatal(err)
	}
	if _, err := inspectCertificates(dir); err == nil {
		t.Fatal("certificate scan ignored pin mismatch")
	}
}

func TestCertificateExpiryAndIssuerLimit(t *testing.T) {
	now := time.Now().UTC().Truncate(time.Second)
	leaf := &x509.Certificate{NotBefore: now.Add(-time.Hour), NotAfter: now.AddDate(1, 0, 0)}
	issuer := &x509.Certificate{NotBefore: now.Add(-time.Hour), NotAfter: now.Add(12*time.Hour)}
	if state := certState(leaf, issuer, now); state.State != "expires_soon" || !state.EffectiveNotAfter.Equal(issuer.NotAfter) {
		t.Fatal(state)
	}
	if state := certState(leaf, issuer, issuer.NotAfter); state.State != "expired" {
		t.Fatal(state)
	}
	if state := certState(leaf, issuer, leaf.NotBefore.Add(-time.Second)); state.State != "not_yet_valid" {
		t.Fatal(state)
	}
	dir := filepath.Join(t.TempDir(), "hub")
	if err := initHub(dir, "127.0.0.1"); err != nil {
		t.Fatal(err)
	}
	_, ca, _, signer, err := loadHubLifecycle(dir)
	if err != nil {
		t.Fatal(err)
	}
	ca.NotAfter = now.Add(time.Hour)
	cert, key, _, err := issueHubCert("n", nil, ca, signer)
	if err != nil {
		t.Fatal(err)
	}
	issued, err := leafPair(cert, key)
	if err != nil || !issued.NotAfter.Equal(ca.NotAfter) {
		t.Fatal("issued leaf exceeds issuer", err)
	}
	ca.NotAfter = now.Add(-time.Hour)
	if _, _, _, err := issueHubCert("n", nil, ca, signer); err == nil {
		t.Fatal("expired CA issued a leaf")
	}
	report := certificateStatusReport{CA: certState(ca, nil, now)}
	b, err := json.Marshal(report)
	if err != nil || bytes.Contains(b, []byte("PRIVATE KEY")) || bytes.Contains(b, []byte("CERTIFICATE-----")) {
		t.Fatal("unsafe status output", err)
	}
}
