package main

import (
	"bytes"
	"crypto/ed25519"
	"crypto/sha256"
	"crypto/tls"
	"crypto/x509"
	"encoding/json"
	"errors"
	"fmt"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"time"
)

type certificateState struct {
	NotBefore         time.Time
	NotAfter          time.Time
	EffectiveNotAfter time.Time
	State             string
}
type nodeCertificateState struct {
	Node, Site  string
	Revoked     bool
	Certificate certificateState
}
type certificateStatusReport struct {
	CA, Hub certificateState
	Nodes   []nodeCertificateState
}

func certState(cert, issuer *x509.Certificate, now time.Time) certificateState {
	start, end := cert.NotBefore, cert.NotAfter
	if issuer != nil {
		if issuer.NotBefore.After(start) {
			start = issuer.NotBefore
		}
		if issuer.NotAfter.Before(end) {
			end = issuer.NotAfter
		}
	}
	state := "valid"
	switch {
	case now.Before(start):
		state = "not_yet_valid"
	case !now.Before(end):
		state = "expired"
	case end.Sub(now) <= 30*24*time.Hour:
		state = "expires_soon"
	}
	return certificateState{cert.NotBefore.UTC(), cert.NotAfter.UTC(), end.UTC(), state}
}

func leafPair(cert, key string) (*x509.Certificate, error) {
	pair, err := tls.X509KeyPair([]byte(cert), []byte(key))
	if err != nil || len(pair.Certificate) != 1 {
		return nil, errors.New("invalid certificate/key pair")
	}
	return x509.ParseCertificate(pair.Certificate[0])
}

// Inspect the historical validity window, so an expired but authentic
// credential can still be diagnosed/renewed. Never use this for request auth.
func checkIssuedPair(cert, key, identity, host string, ca *x509.Certificate, usage x509.ExtKeyUsage) (*x509.Certificate, error) {
	leaf, err := leafPair(cert, key)
	if err != nil || leaf.IsCA || leaf.Subject.CommonName != identity {
		return nil, errors.New("certificate identity mismatch")
	}
	at := leaf.NotBefore
	if ca.NotBefore.After(at) {
		at = ca.NotBefore
	}
	if !at.Before(leaf.NotAfter) || !at.Before(ca.NotAfter) {
		return nil, errors.New("certificate has no issuer validity window")
	}
	pool := x509.NewCertPool()
	pool.AddCert(ca)
	if _, err := leaf.Verify(x509.VerifyOptions{Roots: pool, CurrentTime: at, DNSName: host, KeyUsages: []x509.ExtKeyUsage{usage}}); err != nil {
		return nil, errors.New("invalid certificate issuer or purpose")
	}
	return leaf, nil
}

// Must be called under the existing Hub directory lock.
func loadHubLifecycle(dir string) (hub hubIdentity, ca, leaf *x509.Certificate, signer ed25519.PrivateKey, err error) {
	if err = readHubFile(filepath.Join(dir, "hub.json"), &hub); err != nil {
		return
	}
	if privateHubIP(hub.Host) == nil {
		err = errors.New("invalid Hub IP")
		return
	}
	var key string
	if err = readHubFile(filepath.Join(dir, "issuer.json"), &key); err != nil {
		return
	}
	ca, signer, err = hubSigner(hub.CA, key)
	if err != nil {
		return
	}
	if _, err = leafPair(hub.CA, key); err != nil {
		return
	}
	if !ca.IsCA || !ca.BasicConstraintsValid || ca.KeyUsage&x509.KeyUsageCertSign == 0 || ca.CheckSignatureFrom(ca) != nil {
		err = errors.New("invalid Hub CA")
		return
	}
	leaf, err = checkIssuedPair(hub.Cert, hub.Key, "TuyaServer Edge Hub", hub.Host, ca, x509.ExtKeyUsageServerAuth)
	return
}

func inspectCertificates(dir string) (report certificateStatusReport, err error) {
	err = withHubLock(dir, func() error {
		hub, ca, leaf, _, err := loadHubLifecycle(dir)
		if err != nil {
			return err
		}
		now := time.Now()
		report.CA, report.Hub = certState(ca, nil, now), certState(leaf, ca, now)
		report.Nodes = []nodeCertificateState{}
		root := filepath.Join(dir, "registry")
		bundles := filepath.Join(dir, "nodes")
		if !privateDir(root) || !privateDir(bundles) {
			return errors.New("invalid registry or nodes directory")
		}
		entries, err := os.ReadDir(root)
		if err != nil {
			return err
		}
		for _, entry := range entries {
			if filepath.Ext(entry.Name()) != ".json" {
				continue
			}
			node := strings.TrimSuffix(entry.Name(), ".json")
			var row hubRegistration
			if err := readHubRegistration(dir, node, &row); err != nil || row.Node != node || !validID(row.Site) {
				return errors.New("invalid certificate registry entry")
			}
			var cfg Config
			if err := readHubFile(filepath.Join(bundles, entry.Name()), &cfg); err != nil || cfg.Node != row.Node || cfg.Site != row.Site {
				return fmt.Errorf("invalid enrollment for %s", node)
			}
			u, err := url.Parse(cfg.Endpoint)
			if err != nil || cfg.Endpoint != "https://"+u.Host || !hubAddress(u.Host, hub.Host) {
				return fmt.Errorf("invalid endpoint for %s", node)
			}
			roots := x509.NewCertPool()
			roots.AddCert(ca)
			bundleRoots := x509.NewCertPool()
			if !bundleRoots.AppendCertsFromPEM([]byte(cfg.CA)) || !roots.Equal(bundleRoots) {
				return fmt.Errorf("CA mismatch for %s", node)
			}
			cert, err := checkIssuedPair(cfg.Cert, cfg.Key, node, "", ca, x509.ExtKeyUsageClientAuth)
			if err != nil || sha256.Sum256(cert.Raw) != row.Fingerprint {
				return fmt.Errorf("certificate pin mismatch for %s", node)
			}
			report.Nodes = append(report.Nodes, nodeCertificateState{node, row.Site, row.Revoked, certState(cert, ca, now)})
		}
		return nil
	})
	return
}

func printCertificateStatus(dir string) error {
	report, err := inspectCertificates(dir)
	if err != nil {
		return err
	}
	// No PEM, private keys, endpoint addresses or fingerprints in output.
	return json.NewEncoder(os.Stdout).Encode(report)
}

// Renew only the Hub server leaf, retaining CA, identity, IP, registry,
// sequence history, revocation and all node bundles. Atomic single-file
// replacement; the caller must arrange a verified backup and an authorized
// Hub restart afterwards. Existing listener connections are not changed.
func renewHubCertificate(dir string) error {
	return withHubLock(dir, func() error {
		hub, ca, old, signer, err := loadHubLifecycle(dir)
		if err != nil {
			return err
		}
		now := time.Now()
		if now.Before(ca.NotBefore) || !now.Before(ca.NotAfter) {
			return errors.New("Hub CA is not currently valid; coordinated CA migration required")
		}
		cert, key, _, err := issueHubCert("TuyaServer Edge Hub", privateHubIP(hub.Host), ca, signer)
		if err != nil {
			return err
		}
		leaf, err := checkIssuedPair(cert, key, "TuyaServer Edge Hub", hub.Host, ca, x509.ExtKeyUsageServerAuth)
		if err != nil {
			return err
		}
		oldState, newState := certState(old, ca, now), certState(leaf, ca, now)
		if !now.Before(leaf.NotAfter) || now.Before(leaf.NotBefore) ||
			newState.EffectiveNotAfter.Before(oldState.EffectiveNotAfter) || bytes.Equal(leaf.RawSubjectPublicKeyInfo, old.RawSubjectPublicKeyInfo) {
			return errors.New("new Hub certificate failed renewal checks")
		}
		hub.Cert, hub.Key = cert, key
		return writeJSON(filepath.Join(dir, "hub.json"), hub)
	})
}
