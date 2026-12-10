#!/usr/bin/env python3
"""Private backup/restore rehearsal for the existing user-systemd deployment.

Never overwrites live state. Run as the service user, not root.
The SQLite snapshot is online; other state is copied and checked for changes.
For a coordinated snapshot of all state, run while both services are stopped.
"""
import argparse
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

def digest(p):
    h = hashlib.sha256()
    with p.open("rb") as f:
        for block in iter(lambda: f.read(1024 * 1024), b""):
            h.update(block)
    return h.hexdigest()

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
    if not manifest.is_file() or manifest.is_symlink() or manifest.stat().st_size > 1024 * 1024:
        raise ValueError("Invalid manifest")
    files = json.loads(manifest.read_text())["files"]
    if not isinstance(files, dict) or not REQUIRED.issubset(files):
        raise ValueError("Incomplete backup")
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
            actual[name] = digest(f)
    if actual != files:
        raise ValueError("Backup contents or checksums differ")
    noise = {"noise/server.key", "noise/server.pub", "noise/clients.txt", "noise/tuyaserver-noise"}
    if any(n.startswith("noise/") for n in files) and not noise.issubset(files):
        raise ValueError("Incomplete Noise state")
    return len(files)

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
        for f in ("github-trusted.key", "trusted.key", "web-update-user.sh", "github-update-fetch.py"):
            copy_file(UPDATE / f, root / "update" / f)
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
            json.dump({"format": 1, "files": files}, f, sort_keys=True)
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
        # No service activation, secrets stay on this host.
        print(f"Restore rehearsal PASS: {count} files, SQLite, vault, cloud authentication, TLS and Noise identity")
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
