#!/usr/bin/env python3
"""Daily, local, verified user-systemd backups; retain one verified snapshot."""
import fcntl
import importlib.util
import os
import re
import shutil
import stat
from pathlib import Path

# A valid manifest is not proof of a successful restore rehearsal. Keep the
# marker outside the immutable archive, bound to its exact manifest digest.
def marker(parent, root):
    return parent / (".rehearsed-" + root.name)

def mark_rehearsed(backup, parent, root):
    backup.verify_files(root)
    payload = (backup.digest(root / "manifest.json") + "\n").encode("ascii")
    path = marker(parent, root)
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    with os.fdopen(fd, "wb") as f:
        f.write(payload)
        f.flush()
        os.fsync(f.fileno())
    # Make the marker directory entry durable before any pruning.
    fd = os.open(parent, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)

def rehearsed_snapshots(backup, parent):
    snapshots = []
    for p in parent.iterdir():
        if not re.fullmatch(r"tuya-full-[a-z0-9_]{8}", p.name) or p.is_symlink() or not p.is_dir():
            continue
        try:
            backup.verify_files(p)
            fd = os.open(marker(parent,p), os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
            with os.fdopen(fd,"rb") as f:
                s = os.fstat(f.fileno())
                if not stat.S_ISREG(s.st_mode) or s.st_uid != os.getuid() or s.st_nlink != 1 or s.st_mode & 0o077:
                    raise ValueError("Unsafe rehearsal marker")
                if f.read(66) != (backup.digest(p / "manifest.json")+"\n").encode("ascii"):
                    raise ValueError("Snapshot manifest changed after rehearsal")
            snapshots.append((s.st_mtime_ns,p))
        except (OSError, ValueError, KeyError):
            print("Snapshot without verified rehearsal retained for inspection")
    return [p for _,p in sorted(snapshots,reverse=True)]

def retain_one(backup, parent, root):
    snapshots = rehearsed_snapshots(backup,parent)
    # Always keep the newly verified snapshot, even if the clock moved backwards.
    if root not in snapshots:
        raise ValueError("New snapshot has no verified rehearsal")
    for p in snapshots:
        if p == root:
            continue
        shutil.rmtree(p)
        marker(parent,p).unlink()

def main():
    if os.getuid() == 0:
        raise SystemExit("Use the unprivileged service account")
    os.umask(0o077)
    spec = importlib.util.spec_from_file_location("full_backup", Path(__file__).with_name("full-backup-user.py"))
    backup = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(backup)
    parent = Path.home() / ".local/share/tuyaserver-daily-backups"
    parent.mkdir(mode=0o700, exist_ok=True)
    backup.private_dir(parent)
    fd = os.open(parent / ".lock", os.O_CREAT | os.O_RDWR | os.O_NOFOLLOW, 0o600)
    try:
        s = os.fstat(fd)
        if not stat.S_ISREG(s.st_mode) or s.st_uid != os.getuid() or s.st_nlink != 1 or s.st_mode & 0o077:
            raise ValueError("Unsafe backup lock")
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        root = backup.capture(parent)
        backup.rehearsal(root, parent)
        mark_rehearsed(backup,parent,root)
        retain_one(backup,parent,root)
        print("Daily backup and restore rehearsal PASS; verified snapshots retained: 1")
    finally:
        os.close(fd)

if __name__ == "__main__":
    main()
