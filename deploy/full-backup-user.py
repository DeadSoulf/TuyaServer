#!/usr/bin/env python3
"""Private backup/restore rehearsal for the existing user-systemd deployment.

Never overwrites live state. Run as the service user, not root.
The SQLite snapshot is online; other state is copied and checked for changes.
For a coordinated snapshot of all state, run while both services are stopped.
"""
import argparse
import fcntl
import ipaddress
import re
import time
import base64
import hmac
import hashlib
import json
import os
import shutil
import stat
import subprocess
import tempfile
from pathlib import Path

HOME = Path.home()
DATA = HOME / "tuyaserver/data"
CORE = HOME / ".local/share/tuyaserver-rust-production"
NOISE = HOME / ".local/share/tuyaserver-noise"
EDGE = HOME / ".local/share/tuyaserver-edge"
EDGE_BINARY = HOME / ".local/bin/tuyaserver-edge"
EDGE_REQUIRED = {"edge/hub.json", "edge/issuer.json", "edge/tuyaserver-edge", "systemd/tuyaserver-edge.service"}
EDGE_ID = re.compile(r"[A-Za-z0-9][A-Za-z0-9_-]{0,47}\Z")
EDGE_MAC = re.compile(r"(?:[0-9A-Fa-f]{2}:){5}[0-9A-Fa-f]{2}\Z")
UPDATE = HOME / ".local/share/tuyaserver-web-update"
UNITS = HOME / ".config/systemd/user"
BINARY = CORE / "tuyaserver-core"
SKIP = {"tuyaserver.sqlite3", "tuyaserver.sqlite3-wal", "tuyaserver.sqlite3-shm",
        "rust-controller.lock", "web-update.request"}
REQUIRED = {"data/tuyaserver.sqlite3", "data/master.key", "core/tuyaserver-core",
            "core/index.html", "core/cert.pem", "core/key.pem",
            "systemd/tuyaserver.service", "update/github-trusted.key",
            "update/trusted.key", "update/web-update-user.sh",
            "update/github-update-fetch.py"}
LIMIT = 512 * 1024 * 1024

def private_dir(p):
    st = p.lstat()
    if not stat.S_ISDIR(st.st_mode) or st.st_uid != os.getuid() or st.st_mode & 0o077:
        raise ValueError("Expected private directory")

def private_read(p, limit=None, hash_only=False):
    # Open once, reject links/FIFOs and bound reads before consuming contents.
    # Digest and manifest parsing must inspect the same verified descriptor.
    fd = os.open(p, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as f:
        before = os.fstat(f.fileno())
        if (not stat.S_ISREG(before.st_mode) or before.st_uid != os.getuid()
                or before.st_nlink != 1 or before.st_mode & 0o077
                or (limit is not None and before.st_size > limit)):
            raise ValueError("Unsafe backup file")
        h = hashlib.sha256()
        data = bytearray()
        remaining = before.st_size
        while remaining:
            block = f.read(min(remaining, 1024 * 1024))
            if not block:
                raise ValueError("Backup file truncated during read")
            remaining -= len(block)
            if hash_only:
                h.update(block)
            else:
                data.extend(block)
        if f.read(1):
            raise ValueError("Backup file grew during read")
        after = os.fstat(f.fileno())
        current = p.lstat()
        def identity(st):
            return (st.st_dev, st.st_ino, st.st_size, st.st_mtime_ns, st.st_ctime_ns,
                    st.st_mode, st.st_nlink, st.st_uid)
        if identity(before) != identity(after) or identity(after) != identity(current):
            raise ValueError("Backup file changed during read")
        return h.hexdigest() if hash_only else bytes(data)

def digest(p, limit=None):
    return private_read(p, limit, hash_only=True)

def unique_json_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("Duplicate manifest field")
        result[key] = value
    return result

def copy_file(src, dest):
    # O_NOFOLLOW on the source and descriptor-based metadata validation.
    fd = os.open(src, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    try:
        a = os.fstat(fd)
        if (not stat.S_ISREG(a.st_mode) or a.st_uid != os.getuid()
                or a.st_nlink != 1 or a.st_size > LIMIT):
            raise ValueError("Unsafe backup input")
        dest.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        with os.fdopen(fd, "rb", closefd=False) as f, dest.open("xb") as out:
            shutil.copyfileobj(f, out, 1024 * 1024)
            out.flush()
            os.fsync(out.fileno())
        b = os.fstat(fd)
        if (a.st_size, a.st_mtime_ns, a.st_ino, a.st_ctime_ns) != (b.st_size, b.st_mtime_ns, b.st_ino, b.st_ctime_ns):
            raise ValueError("Backup source changed during copy; retry")
        dest.chmod(0o700 if a.st_mode & 0o100 else 0o600)
    finally:
        os.close(fd)

def copy_tree(src, dst, skip=()):
    private_dir(src)
    dst.mkdir(mode=0o700, parents=True, exist_ok=True)
    for f in sorted(src.iterdir()):
        if f.name in skip:
            continue
        if f.is_symlink():
            raise ValueError("Symlinks in backup inputs are not supported")
        if f.is_dir():
            copy_tree(f, dst / f.name)
        else:
            copy_file(f, dst / f.name)

def verify_files(root):
    private_dir(root)
    manifest = root / "manifest.json"
    doc = json.loads(private_read(manifest, 1024 * 1024), object_pairs_hook=unique_json_object)
    if not isinstance(doc, dict) or type(doc.get("format")) is not int or doc["format"] not in (1, 2):
        raise ValueError("Unsupported backup format")
    files = doc.get("files")
    if not isinstance(files, dict) or not REQUIRED.issubset(files):
        raise ValueError("Incomplete backup")
    if any(not isinstance(v, str) or re.fullmatch(r"[0-9a-f]{64}", v) is None for v in files.values()):
        raise ValueError("Invalid backup checksum")
    if doc["format"] == 2:
        enabled = "systemd/tuyaserver-edge.service" in files or any(n.startswith("edge/") for n in files)
        if type(doc.get("edge")) is not bool or doc["edge"] != enabled or (enabled and not EDGE_REQUIRED.issubset(files)):
            raise ValueError("Incomplete Edge backup")
    actual = {}
    for f in root.rglob("*"):
        s = f.lstat()
        if s.st_uid != os.getuid() or s.st_mode & 0o077 or f.is_symlink():
            raise ValueError("Unsafe backup entry")
        if f.is_dir():
            continue
        if not stat.S_ISREG(s.st_mode) or s.st_nlink != 1 or s.st_size > LIMIT:
            raise ValueError("Unsafe backup file")
        name = f.relative_to(root).as_posix()
        if name != "manifest.json":
            actual[name] = digest(f, LIMIT)
    if actual != files:
        raise ValueError("Backup contents or checksums differ")
    noise = {"noise/server.key", "noise/server.pub", "noise/clients.txt", "noise/tuyaserver-noise"}
    if any(n.startswith("noise/") for n in files) and not noise.issubset(files):
        raise ValueError("Incomplete Noise state")
    return len(files)

def edge_files(directory, required=False):
    if not directory.exists() and not directory.is_symlink():
        if required:
            raise ValueError("Missing Edge registry directory")
        return {}
    private_dir(directory)
    rows = {}
    for p in sorted(directory.iterdir()):
        st = p.lstat()
        if (p.suffix != ".json" or not EDGE_ID.fullmatch(p.stem) or
                not stat.S_ISREG(st.st_mode) or st.st_uid != os.getuid() or
                st.st_mode & 0o077 or st.st_nlink != 1 or st.st_size > 300000):
            raise ValueError("Unsafe Edge record")
        rows[p.stem] = p
    return rows

def capture_edge(root):
    private_dir(EDGE)
    fd = os.open(EDGE, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        deadline = time.monotonic() + 5
        while True:
            try:
                fcntl.flock(fd, fcntl.LOCK_SH | fcntl.LOCK_NB)
                break
            except BlockingIOError:
                if time.monotonic() >= deadline:
                    raise ValueError("Edge registry busy; retry backup")
                time.sleep(0.05)
        # The Hub and Core share this directory lock. Copy persistent state
        # only; never restore expired or executable discovery requests/results.
        dest = root / "edge"
        dest.mkdir(mode=0o700)
        for name in ("hub.json", "issuer.json"):
            p = EDGE / name
            st = p.lstat()
            if not stat.S_ISREG(st.st_mode) or st.st_mode & 0o077 or st.st_size > 65536:
                raise ValueError("Unsafe Edge identity")
            copy_file(p, dest / name)
        # Optional explicit route policies belong to persistent Edge state,
        # never copy the runtime Unix socket or pending sessions.
        optional = ("transport-hub.json", "transport-core.json")
        present = [(EDGE / n).exists() or (EDGE / n).is_symlink() for n in optional]
        if any(present) and not all(present):
            raise ValueError("Incomplete Edge transport configuration")
        if all(present):
            for name in optional:
                path=EDGE/name
                st=path.lstat()
                if not stat.S_ISREG(st.st_mode) or st.st_mode&0o077 or st.st_size>32768:
                    raise ValueError("Unsafe Edge transport configuration")
                copy_file(path,dest/name)
        for folder in ("nodes", "registry", "inventory"):
            (dest / folder).mkdir(mode=0o700)
            for p in edge_files(EDGE / folder, required=folder != "inventory").values():
                copy_file(p, dest / folder / p.name)
        copy_file(EDGE_BINARY, dest / "tuyaserver-edge")
    finally:
        os.close(fd)

def check_edge_transport(edge, sites):
    paths=[edge/"transport-hub.json",edge/"transport-core.json"]
    present=[p.exists() or p.is_symlink() for p in paths]
    if not any(present):
        return
    if not all(present):
        raise ValueError("Incomplete Edge transport configuration")
    docs=[]
    for p in paths:
        st=p.lstat()
        if not stat.S_ISREG(st.st_mode) or st.st_mode&0o077 or st.st_size>32768:
            raise ValueError("Unsafe transport configuration")
        docs.append(json.loads(p.read_text()))
    if not isinstance(docs[0],dict) or set(docs[0])!={"bindings"} or not isinstance(docs[1],dict) or set(docs[1])!={"routes"}:
        raise ValueError("Unknown transport configuration fields")
    hub,core=docs[0]["bindings"],docs[1]["routes"]
    if not isinstance(hub,list) or not isinstance(core,list) or not 1<=len(hub)==len(core)<=128:
        raise ValueError("Invalid transport configuration size")
    bindings={}
    for row in hub:
        if not isinstance(row,dict) or set(row)!={"id","node","site","mac","ip"}:
            raise ValueError("Invalid Hub transport binding")
        binding,node,site,mac,ip=(row[k] for k in ("id","node","site","mac","ip"))
        if not all(isinstance(v,str) for v in (binding,node,site,mac,ip)) or not all(EDGE_ID.fullmatch(v) for v in (binding,node,site)) or not EDGE_MAC.fullmatch(mac) or node not in sites or sites[node][0]!=site or binding in bindings:
            raise ValueError("Invalid Hub transport identity")
        addr=ipaddress.IPv4Address(ip)
        if not any(addr in ipaddress.ip_network(n) for n in ("10.0.0.0/8","172.16.0.0/12","192.168.0.0/16")) or str(addr)!=ip:
            raise ValueError("Invalid private transport address")
        bindings[binding]=(node,site,mac,ip)
    seen=set();ids=set();ips=set()
    for row in core:
        if not isinstance(row,dict) or set(row)!={"device_id","binding_id","node","site","mac","address"}:
            raise ValueError("Invalid native transport route")
        did,bid=row["device_id"],row["binding_id"]
        if not isinstance(did,str) or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_-]{0,127}",did) or not isinstance(bid,str) or bid not in bindings or bid in seen or did in ids or row["address"] in ips or bindings[bid]!=(row["node"],row["site"],row["mac"],row["address"]):
            raise ValueError("Mismatched native transport route")
        seen.add(bid);ids.add(did);ips.add(row["address"])


def check_edge(root):
    doc = json.loads((root / "manifest.json").read_text()) if (root / "manifest.json").is_file() else None
    if doc is not None and doc["format"] == 1 and not (root / "edge").exists():
        return None  # legacy snapshot: readable, but Edge was not included
    edge = root / "edge"
    if not edge.exists():
        return None
    private_dir(edge)
    def read(p):
        return json.loads(p.read_text())
    def openssl(*args, data=None):
        return subprocess.run(["openssl", *args], input=data, check=True,
                              stdout=subprocess.PIPE, stderr=subprocess.DEVNULL).stdout
    hub = read(edge / "hub.json")
    issuer = read(edge / "issuer.json")
    def pem(value):
        if not isinstance(value, str) or len(value) > 65536:
            raise ValueError("Invalid Edge certificate data")
        return value.encode("ascii")
    def cert_der(value):
        return openssl("x509", "-outform", "DER", data=pem(value))
    def verify_pair(cert, key):
        public = openssl("x509", "-pubkey", "-noout", data=pem(cert))
        expected = openssl("pkey", "-pubin", "-outform", "DER", data=public)
        actual = openssl("pkey", "-pubout", "-outform", "DER", data=pem(key))
        if not hmac.compare_digest(expected, actual):
            raise ValueError("Edge certificate and private key differ")
        return cert_der(cert)
    ca = verify_pair(hub["CA"], issuer)
    verify_pair(hub["Cert"], hub["Key"])
    host = ipaddress.ip_address(hub["Host"])
    if not (host.is_private or host.is_loopback):
        raise ValueError("Invalid Edge Hub host")
    nodes = edge_files(edge / "nodes")
    registry = edge_files(edge / "registry")
    inventory = edge_files(edge / "inventory")
    sites = {}
    def valid_id(value):
        return isinstance(value, str) and EDGE_ID.fullmatch(value) is not None
    with tempfile.TemporaryDirectory(prefix=".edge-verify-", dir=root.parent) as tmp:
        ca_path = Path(tmp) / "ca.pem"
        cert_path = Path(tmp) / "cert.pem"
        ca_path.write_bytes(pem(hub["CA"]))
        def verify_chain(value, purpose, ip=None):
            cert_path.write_bytes(pem(value))
            args = ["verify", "-no_check_time", "-CAfile", str(ca_path), "-purpose", purpose]
            if ip is not None:
                args += ["-verify_ip", str(ip)]
            openssl(*args, str(cert_path))
        openssl("verify", "-no_check_time", "-CAfile", str(ca_path), str(ca_path))
        verify_chain(hub["Cert"], "sslserver", host)
        for name, path in nodes.items():
            row = read(path)
            if row["Node"] != name or not valid_id(row["Site"]) or cert_der(row["CA"]) != ca:
                raise ValueError("Invalid Edge enrollment")
            der = verify_pair(row["Cert"], row["Key"])
            verify_chain(row["Cert"], "sslclient")
            sites[name] = (row["Site"], hashlib.sha256(der).digest())
        revoked = 0
        for name, path in registry.items():
            row = read(path)
            if name not in sites or row["Node"] != name or row["Site"] != sites[name][0] or type(row["Revoked"]) is not bool:
                raise ValueError("Invalid Edge registration")
            pin = row["Fingerprint"]
            if (not isinstance(pin, list) or len(pin) != 32 or
                    any(type(x) is not int or not 0 <= x <= 255 for x in pin) or
                    not hmac.compare_digest(bytes(pin), sites[name][1])):
                raise ValueError("Edge registration fingerprint differs")
            revoked += row["Revoked"]
        devices = 0
        for site, path in inventory.items():
            rows = read(path)
            if not isinstance(rows, dict) or len(rows) > 512:
                raise ValueError("Invalid Edge inventory")
            for mac, row in rows.items():
                if (not EDGE_MAC.fullmatch(mac) or row.get("mac") != mac or
                        row.get("site") != site or row.get("state") != "added" or
                        not valid_id(row.get("node"))):
                    raise ValueError("Invalid saved Edge device")
                devices += 1
    check_edge_transport(edge,sites)
    return len(registry), revoked, devices

def check_database(root):
    for args in (["check", root / "data/tuyaserver.sqlite3"],
                 ["check-vault", root / "data/tuyaserver.sqlite3", root / "data/master.key"]):
        subprocess.run([BINARY, *args], check=True, stdout=subprocess.DEVNULL)

def check_credentials(root):
    # Verify known cloud Fernet files without decrypting or emitting secrets.
    key = base64.urlsafe_b64decode((root / "data/master.key").read_bytes())
    if len(key) != 32:
        raise ValueError("Invalid master key")
    for name in ("yandex_oauth.enc", "yandex_inventory.enc"):
        p = root / "data" / name
        if not p.exists():
            continue
        raw = base64.urlsafe_b64decode(p.read_bytes())
        if (len(raw) < 73 or raw[0] != 0x80 or (len(raw)-57) % 16
                or not hmac.compare_digest(raw[-32:], hmac.digest(key[:16], raw[:-32], "sha256"))):
            raise ValueError("Invalid authenticated cloud backup")
    def openssl(*args, data=None):
        return subprocess.run(["openssl", *args], input=data, check=True,
                              stdout=subprocess.PIPE, stderr=subprocess.DEVNULL).stdout
    cert_pub = openssl("x509", "-in", root / "core/cert.pem", "-pubkey", "-noout")
    cert_der = openssl("pkey", "-pubin", "-outform", "DER", data=cert_pub)
    key_der = openssl("pkey", "-in", root / "core/key.pem", "-pubout", "-outform", "DER")
    if not hmac.compare_digest(cert_der, key_der):
        raise ValueError("TLS certificate and private key differ")
    if (root / "noise").is_dir():
        secret = bytes.fromhex((root / "noise/server.key").read_text().strip())
        public = bytes.fromhex((root / "noise/server.pub").read_text().strip())
        if len(secret) != 32 or len(public) != 32:
            raise ValueError("Invalid Noise identity")
        pkcs8 = bytes.fromhex("302e020100300506032b656e04220420") + secret
        expected = bytes.fromhex("302a300506032b656e032100") + public
        if not hmac.compare_digest(openssl("pkey", "-inform", "DER", "-pubout", "-outform", "DER", data=pkcs8), expected):
            raise ValueError("Noise public and private keys differ")
        clients = [bytes.fromhex(x) for x in (root / "noise/clients.txt").read_text().splitlines()]
        if len(clients) > 128 or len(set(clients)) != len(clients) or any(len(k) != 32 for k in clients):
            raise ValueError("Invalid Noise client list")

def capture(parent):
    private_dir(parent)
    for p in (DATA, CORE, UPDATE):
        private_dir(p)
    root = Path(tempfile.mkdtemp(prefix="tuya-full-", dir=parent))
    try:
        (root / "data").mkdir(mode=0o700)
        subprocess.run([BINARY, "backup", DATA / "tuyaserver.sqlite3", root / "data/tuyaserver.sqlite3"],
                       check=True, stdout=subprocess.DEVNULL)
        copy_tree(DATA, root / "data", SKIP)
        for f in ("tuyaserver-core", "cert.pem", "key.pem"):
            copy_file(CORE / f, root / "core" / f)
        copy_file(HOME / "tuyaserver/app/index.html", root / "core/index.html")
        for pattern in ("tuyaserver*.service", "tuyaserver*.path", "tuyaserver*.timer"):
            for f in UNITS.glob(pattern):
                copy_file(f, root / "systemd" / f.name)
        for folder in UNITS.glob("tuyaserver*.service.d"):
            if folder.is_symlink() or not folder.is_dir():
                raise ValueError("Unsafe unit override directory")
            for f in folder.glob("*.conf"):
                copy_file(f, root / "systemd" / folder.name / f.name)
        if NOISE.exists() or NOISE.is_symlink():
            copy_tree(NOISE, root / "noise")
        edge_enabled = EDGE.exists() or EDGE.is_symlink() or (root / "systemd/tuyaserver-edge.service").exists()
        if edge_enabled:
            capture_edge(root)
            check_edge(root)
        for f in ("github-trusted.key", "trusted.key", "web-update-user.sh", "github-update-fetch.py"):
            copy_file(UPDATE / f, root / "update" / f)
        marker=UPDATE/"on-demand.enabled"
        if marker.exists() or marker.is_symlink():
            if marker.is_symlink() or private_read(marker,8)!=b"1\n":
                raise ValueError("Invalid on-demand update marker")
            copy_file(marker,root/"update"/marker.name)
        automation = HOME / ".local/share/tuyaserver-backup-tools"
        if automation.exists() or automation.is_symlink():
            private_dir(automation)
            for name in ("full-backup-user.py", "daily-backup-user.py"):
                copy_file(automation / name, root / "automation" / name)
        check_database(root)
        check_credentials(root)
        # SQLite may create sidecars during validation; never archive ephemeral WAL/SHM.
        for suffix in ("-wal", "-shm"):
            p = root / "data" / ("tuyaserver.sqlite3" + suffix)
            if p.exists():
                if suffix == "-wal" and p.stat().st_size:
                    raise ValueError("Unexpected uncheckpointed backup WAL")
                p.unlink()
        files = {f.relative_to(root).as_posix(): digest(f) for f in root.rglob("*") if f.is_file()}
        with (root / "manifest.json").open("x") as f:
            json.dump({"format": 2, "edge": edge_enabled, "files": files}, f, sort_keys=True)
            f.flush()
            os.fsync(f.fileno())
        count = verify_files(root)
        print(f"Backup verified: {count} files; {root}")
        return root
    except BaseException:
        shutil.rmtree(root)
        raise

def rehearsal(root, parent):
    private_dir(parent)
    count = verify_files(root)
    target = Path(tempfile.mkdtemp(prefix="tuya-restore-test-", dir=parent))
    try:
        copy_tree(root, target)
        verify_files(target)
        check_database(target)
        check_credentials(target)
        edge = check_edge(target)
        # No service activation, secrets stay on this host.
        print(f"Restore rehearsal PASS: {count} files, SQLite, vault, cloud authentication, TLS and Noise identity")
        if edge is not None:
            print(f"Edge restore rehearsal PASS: {edge[0]} registrations, {edge[1]} revoked, {edge[2]} saved devices")
        elif "systemd/tuyaserver-edge.service" in json.loads((target / "manifest.json").read_text())["files"]:
            print("Legacy backup: Edge data not included")
    finally:
        shutil.rmtree(target)

def main():
    if os.getuid() == 0:
        raise SystemExit("Use the unprivileged service account")
    os.umask(0o077)
    p = argparse.ArgumentParser(description=__doc__)
    sub = p.add_subparsers(dest="cmd", required=True)
    c = sub.add_parser("capture"); c.add_argument("parent", type=Path)
    v = sub.add_parser("verify"); v.add_argument("backup", type=Path)
    r = sub.add_parser("rehearse"); r.add_argument("backup", type=Path); r.add_argument("parent", type=Path)
    a = p.parse_args()
    if a.cmd == "capture": capture(a.parent)
    elif a.cmd == "verify": print(f"Backup verified: {verify_files(a.backup)} files")
    else: rehearsal(a.backup, a.parent)

if __name__ == "__main__":
    main()
