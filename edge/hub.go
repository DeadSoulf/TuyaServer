package main

import (
	"crypto/ed25519"
	"crypto/rand"
	"crypto/sha256"
	"crypto/tls"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/json"
	"encoding/pem"
	"errors"
	"fmt"
	"io"
	"log"
	"math/big"
	"net"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"strconv"
	"syscall"
	"time"
)

type hubIdentity struct {
	Host, CA, Cert, Key string
}
type hubRegistration struct {
	Node, Site  string
	Fingerprint [32]byte
	Revoked     bool
	Seen        int64
	Report      Report
}

// The registry is shared by the listener and independent administration commands.
// Serialize read-modify-write across processes, including revocation and replay.
func withHubLock(dir string, fn func() error) error {
	info, err := os.Lstat(dir)
	if err != nil {
		return err
	}
	if !info.IsDir() || info.Mode().Perm()&0077 != 0 {
		return errors.New("hub directory must be private (0700)")
	}
	fd, err := os.Open(dir)
	if err != nil {
		return err
	}
	defer fd.Close()
	if err = syscall.Flock(int(fd.Fd()), syscall.LOCK_EX); err != nil {
		return err
	}
	return fn()
}

func readHubFile(path string, dst any) error {
	b, err := readBoundedRegular(path, 65536, true)
	if err != nil {
		return err
	}
	return json.Unmarshal(b, dst)
}
// Registration paths are private directories, not aliases to arbitrary files.
func readHubRegistration(dir, node string, row *hubRegistration) error {
	root := filepath.Join(dir, "registry")
	if !validID(node) || !privateDir(root) {
		return errors.New("invalid registry directory or node")
	}
	return readHubFile(filepath.Join(root, node+".json"), row)
}

// TLS verifies certificate chains at handshake time. Recheck validity for
// every request, including requests on a previously established connection.
func currentHubClient(r *http.Request) *x509.Certificate {
	if r.TLS == nil {
		return nil
	}
	now := time.Now()
	for _, chain := range r.TLS.VerifiedChains {
		if len(chain) == 0 {
			continue
		}
		valid := true
		for _, cert := range chain {
			if cert == nil || now.Before(cert.NotBefore) || now.After(cert.NotAfter) {
				valid = false
				break
			}
		}
		if valid {
			return chain[0]
		}
	}
	return nil
}

func hubUnused(path string) error {
	_, err := os.Lstat(path)
	if os.IsNotExist(err) {
		return nil
	}
	if err != nil {
		return err
	}
	return errors.New("hub entry already exists")
}

func issueHubCert(name string, ip net.IP, issuer *x509.Certificate, signer ed25519.PrivateKey) (string, string, [32]byte, error) {
	var empty [32]byte
	pub, key, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		return "", "", empty, err
	}
	serial, err := rand.Int(rand.Reader, new(big.Int).Lsh(big.NewInt(1), 126))
	if err != nil {
		return "", "", empty, err
	}
	now := time.Now()
	tmpl := &x509.Certificate{SerialNumber: serial.Add(serial, big.NewInt(1)), Subject: pkix.Name{CommonName: name},
		NotBefore: now.Add(-5 * time.Minute), NotAfter: now.AddDate(1, 0, 0), KeyUsage: x509.KeyUsageDigitalSignature, BasicConstraintsValid: true}
	switch {
	case issuer == nil:
		tmpl.IsCA = true
		tmpl.MaxPathLenZero = true
		tmpl.KeyUsage |= x509.KeyUsageCertSign
		tmpl.NotAfter = now.AddDate(5, 0, 0)
		issuer, signer = tmpl, key
	case ip != nil:
		tmpl.IPAddresses = []net.IP{ip}
		tmpl.ExtKeyUsage = []x509.ExtKeyUsage{x509.ExtKeyUsageServerAuth}
	default:
		tmpl.ExtKeyUsage = []x509.ExtKeyUsage{x509.ExtKeyUsageClientAuth}
	}
	if !tmpl.IsCA {
		if now.Before(issuer.NotBefore) || !now.Before(issuer.NotAfter) {
			return "", "", empty, errors.New("issuer is not currently valid")
		}
		if tmpl.NotBefore.Before(issuer.NotBefore) {
			tmpl.NotBefore = issuer.NotBefore
		}
		if tmpl.NotAfter.After(issuer.NotAfter) {
			tmpl.NotAfter = issuer.NotAfter
		}
	}
	raw, err := x509.CreateCertificate(rand.Reader, tmpl, issuer, pub, signer)
	if err != nil {
		return "", "", empty, err
	}
	keyDER, err := x509.MarshalPKCS8PrivateKey(key)
	if err != nil {
		return "", "", empty, err
	}
	return string(pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: raw})), string(pem.EncodeToMemory(&pem.Block{Type: "PRIVATE KEY", Bytes: keyDER})), sha256.Sum256(raw), nil
}
func hubSigner(ca, key string) (*x509.Certificate, ed25519.PrivateKey, error) {
	pair, err := tls.X509KeyPair([]byte(ca), []byte(key))
	if err != nil {
		return nil, nil, err
	}
	priv, ok := pair.PrivateKey.(ed25519.PrivateKey)
	if !ok {
		return nil, nil, errors.New("invalid CA key")
	}
	cert, err := x509.ParseCertificate(pair.Certificate[0])
	return cert, priv, err
}
func privateHubIP(s string) net.IP {
	ip := net.ParseIP(s)
	if ip.IsLoopback() || ip.IsPrivate() {
		return ip
	}
	return nil
}

func initHub(dir, host string) error {
	ip := privateHubIP(host)
	if ip == nil {
		return errors.New("hub requires a private or loopback IP address")
	}
	if err := os.MkdirAll(dir, 0700); err != nil {
		return err
	}
	return withHubLock(dir, func() error {
		for _, entry := range []string{"hub.json", "issuer.json", "nodes", "registry"} {
			if err := hubUnused(filepath.Join(dir, entry)); err != nil {
				return err
			}
		}
		ca, key, _, err := issueHubCert("TuyaServer Edge CA", nil, nil, nil)
		if err != nil {
			return err
		}
		issuer, signer, err := hubSigner(ca, key)
		if err != nil {
			return err
		}
		cert, priv, _, err := issueHubCert("TuyaServer Edge Hub", ip, issuer, signer)
		if err != nil {
			return err
		}
		for _, sub := range []string{"nodes", "registry"} {
			if err := os.Mkdir(filepath.Join(dir, sub), 0700); err != nil {
				return err
			}
		}
		if err := writeJSON(filepath.Join(dir, "issuer.json"), key); err != nil {
			return err
		}
		return writeJSON(filepath.Join(dir, "hub.json"), hubIdentity{ip.String(), ca, cert, priv})
	})
}

func hubAddress(addr, host string) bool {
	h, p, err := net.SplitHostPort(addr)
	port, e := strconv.ParseUint(p, 10, 16)
	return err == nil && e == nil && port > 0 && privateHubIP(h) != nil && net.ParseIP(h).Equal(net.ParseIP(host))
}

func enroll(dir, node, site, endpoint string) error {
	if !validID(node) || !validID(site) {
		return errors.New("invalid node or site")
	}
	return withHubLock(dir, func() error {
		var hub hubIdentity
		if err := readHubFile(filepath.Join(dir, "hub.json"), &hub); err != nil {
			return err
		}
		u, err := url.Parse(endpoint)
		if err != nil || endpoint != "https://"+u.Host || !hubAddress(u.Host, hub.Host) {
			return errors.New("expected https://HUB_IP:PORT without path")
		}
		if !privateDir(filepath.Join(dir, "registry")) || !privateDir(filepath.Join(dir, "nodes")) {
			return errors.New("invalid registry or nodes directory")
		}
		reg := filepath.Join(dir, "registry", node+".json")
		bundle := filepath.Join(dir, "nodes", node+".json")
		if err := hubUnused(reg); err != nil {
			return err
		}
		if err := hubUnused(bundle); err != nil {
			return err
		}
		var key string
		if err := readHubFile(filepath.Join(dir, "issuer.json"), &key); err != nil {
			return err
		}
		issuer, signer, err := hubSigner(hub.CA, key)
		if err != nil {
			return err
		}
		cert, priv, pin, err := issueHubCert(node, nil, issuer, signer)
		if err != nil {
			return err
		}
		// An interrupted enrollment can only leave an unregistered credential.
		if err := writeJSON(bundle, Config{Node: node, Site: site, Endpoint: endpoint, CA: hub.CA, Cert: cert, Key: priv}); err != nil {
			return err
		}
		return writeJSON(reg, hubRegistration{Node: node, Site: site, Fingerprint: pin})
	})
}
func revoke(dir, node string) error {
	if !validID(node) {
		return errors.New("invalid node")
	}
	return withHubLock(dir, func() error {
		path := filepath.Join(dir, "registry", node+".json")
		var row hubRegistration
		if err := readHubRegistration(dir, node, &row); err != nil {
			return err
		}
		if row.Node != node {
			return errors.New("registry node mismatch")
		}
		row.Revoked = true
		return writeJSON(path, row)
	})
}
func status(dir string) error {
	return withHubLock(dir, func() error {
		root := filepath.Join(dir, "registry")
		if !privateDir(root) {
			return errors.New("invalid registry directory")
		}
		entries, err := os.ReadDir(root)
		if err != nil {
			return err
		}
		rows := []hubRegistration{}
		for _, entry := range entries {
			if filepath.Ext(entry.Name()) != ".json" {
				continue
			}
			var row hubRegistration
			if err := readHubFile(filepath.Join(root, entry.Name()), &row); err != nil {
				return err
			}
			rows = append(rows, row)
		}
		return json.NewEncoder(os.Stdout).Encode(rows)
	})
}

func hubReportHandler(dir string) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodPost || (r.URL.Path != "/v1/report" && r.URL.Path != "/v1/discovery") || r.URL.RawQuery != "" {
			w.WriteHeader(404)
			return
		}
		cert := currentHubClient(r)
		if cert == nil {
			w.WriteHeader(403)
			return
		}
		if r.URL.Path == "/v1/discovery" {
			receiveResult(dir, w, r, cert)
			return
		}
		var report Report
		dec := json.NewDecoder(http.MaxBytesReader(w, r.Body, 4096))
		dec.DisallowUnknownFields()
		if dec.Decode(&report) != nil || dec.Decode(new(any)) != io.EOF || report.Seq == 0 || !validID(report.Node) || !validID(report.Site) || len(report.Load) > 128 || len(report.Version) > 64 || len(report.Arch) > 32 {
			w.WriteHeader(400)
			return
		}
		if report.Node != cert.Subject.CommonName || time.Now().After(cert.NotAfter) {
			w.WriteHeader(403)
			return
		}
		code := http.StatusNoContent
		err := withHubLock(dir, func() error {
			path := filepath.Join(dir, "registry", report.Node+".json")
			var row hubRegistration
			if err := readHubRegistration(dir, report.Node, &row); err != nil || currentHubClient(r) == nil || row.Revoked || row.Fingerprint != sha256.Sum256(cert.Raw) || row.Node != report.Node || row.Site != report.Site {
				code = 403
				return nil
			}
			if report.Seq <= row.Report.Seq {
				if report.Seq == row.Report.Seq && report != row.Report {
					code = 409
				}
				return nil
			}
			row.Report = report
			row.Seen = time.Now().Unix()
			if err := writeJSON(path, row); err != nil {
				return err
			}
			if pending, ok := pendingTask(dir, report.Node); ok {
				w.Header().Set(taskHeader, pending.ID)
				w.Header().Set(expiryHeader, strconv.FormatInt(pending.Expires, 10))
			}
			return nil
		})
		if err != nil {
			code = 503
		}
		w.WriteHeader(code)
	}
}

func serve(dir, addr string) error {
	var hub hubIdentity
	err := withHubLock(dir, func() error { return readHubFile(filepath.Join(dir, "hub.json"), &hub) })
	if err != nil {
		return err
	}
	host := hub.Host
	var relay net.IP
	if raw, ok := os.LookupEnv("EDGE_RELAY_IP"); ok {
		relay = privateHubIP(raw)
		host, _, _ = net.SplitHostPort(addr)
		if relay == nil || relay.IsLoopback() || !relay.IsPrivate() {
			return errors.New("invalid relay")
		}
	}
	if !hubAddress(addr, host) {
		return fmt.Errorf("listener must match the configured private hub IP and specify a port")
	}
	pair, err := tls.X509KeyPair([]byte(hub.Cert), []byte(hub.Key))
	if err != nil {
		return err
	}
	pool := x509.NewCertPool()
	if !pool.AppendCertsFromPEM([]byte(hub.CA)) {
		return errors.New("invalid CA certificate")
	}
	handler:=http.Handler(hubReportHandler(dir))
 broker, err:=newTuyaBroker(dir)
 if err!=nil{log.Print("Tuya transport disabled: invalid private hub configuration");broker=nil}
 if broker!=nil{defer broker.close();handler=broker.handler(handler)}
 s := http.Server{Addr: addr, Handler: handler, ReadHeaderTimeout: 5 * time.Second, ReadTimeout: 10 * time.Second,
		WriteTimeout: 10 * time.Second, IdleTimeout: 30 * time.Second, MaxHeaderBytes: 8192,
		TLSConfig: &tls.Config{MinVersion: tls.VersionTLS13, ClientAuth: tls.RequireAndVerifyClientCert, ClientCAs: pool, Certificates: []tls.Certificate{pair}}}
	if relay != nil {
		s.TLSConfig.GetConfigForClient = func(hello *tls.ClientHelloInfo) (*tls.Config, error) {
			peer, ok := hello.Conn.RemoteAddr().(*net.TCPAddr)
			if !ok || !peer.IP.Equal(relay) {
				return nil, errors.New("unexpected relay")
			}
			return nil, nil
		}
	}
	return s.ListenAndServeTLS("", "")
}
