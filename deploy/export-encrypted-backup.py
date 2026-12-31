#!/usr/bin/env python3
"""Export a verified full backup as an authenticated encrypted archive.
Requires an independently verified RSA recipient certificate; no private key
or plaintext archive on the controller. Does not upload or decrypt.
"""
import argparse
import hashlib
import importlib.util
import json
import os
import re
import stat
import subprocess
import tarfile
import tempfile
from pathlib import Path

def main():
    if os.getuid() == 0:
        raise SystemExit("Run as the unprivileged service account")
    os.umask(0o077)
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("backup", type=Path)
    p.add_argument("certificate", type=Path)
    p.add_argument("fingerprint", help="trusted SHA256 of DER certificate, 64 hex digits")
    p.add_argument("output", type=Path, help="new .cms file in an existing private directory")
    a = p.parse_args()
    fingerprint = a.fingerprint.lower().replace(":", "")
    if not re.fullmatch(r"[0-9a-f]{64}", fingerprint) or a.output.suffix != ".cms":
        raise ValueError("Invalid fingerprint or output extension")
    spec = importlib.util.spec_from_file_location("full_backup", Path(__file__).with_name("full-backup-user.py"))
    backup = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(backup)
    backup.private_dir(a.output.parent)
    if a.backup.resolve() in a.output.parent.resolve().parents or a.backup.resolve() == a.output.parent.resolve():
        raise ValueError("Output must be outside backup directory")
    backup.verify_files(a.backup)
    backup.check_edge(a.backup)
    manifest = json.loads((a.backup / "manifest.json").read_text())
    names = sorted([*manifest["files"], "manifest.json"])
    der = subprocess.check_output(["openssl","x509","-in",a.certificate,"-outform","DER"])
    if hashlib.sha256(der).hexdigest() != fingerprint:
        raise ValueError("Recipient fingerprint mismatch")
    with tempfile.TemporaryDirectory(prefix="tuya-recipient-") as tmp:
        cert = Path(tmp) / "recipient.pem"
        cert.write_bytes(subprocess.check_output(["openssl","x509","-inform","DER","-outform","PEM"],input=der))
        # Require a modern RSA key and an unexpired certificate; the operator pins
        # the complete certificate out of band, not an arbitrary subject name.
        subprocess.run(["openssl","x509","-in",cert,"-checkend","0","-noout"],check=True,stdout=subprocess.DEVNULL)
        pub = subprocess.check_output(["openssl","x509","-in",cert,"-pubkey","-noout"])
        desc = subprocess.check_output(["openssl","rsa","-pubin","-text","-noout"],input=pub,stderr=subprocess.DEVNULL).decode()
        bits = re.search(r"Public-Key: \((\d+) bit\)",desc)
        if not bits or int(bits.group(1)) < 3072:
            raise ValueError("RSA recipient must have at least 3072 bits")
        # Create a private temporary ciphertext in the same directory and publish
        # without replacing an existing file. The plaintext tar exists only in a pipe.
        fd, temp = tempfile.mkstemp(prefix=".tuya-encrypted-",dir=a.output.parent)
        try:
            with os.fdopen(fd,"wb") as out:
                cmd = ["openssl","cms","-encrypt","-binary","-aes-256-gcm","-stream","-outform","DER",
                       "-recip",cert,"-keyopt","rsa_padding_mode:oaep","-keyopt","rsa_oaep_md:sha256",
                       "-keyopt","rsa_mgf1_md:sha256"]
                with subprocess.Popen(cmd,stdin=subprocess.PIPE,stdout=out) as proc:
                    try:
                        with tarfile.open(fileobj=proc.stdin,mode="w|gz") as archive:
                            for name in names:
                                path = a.backup / name
                                if path.resolve() != path.absolute() or not path.is_file():
                                    raise ValueError("Unsafe archive input")
                                srcfd = os.open(path,os.O_RDONLY|os.O_NOFOLLOW|os.O_NONBLOCK)
                                with os.fdopen(srcfd,"rb") as src:
                                    st = os.fstat(src.fileno())
                                    if not stat.S_ISREG(st.st_mode) or st.st_uid!=os.getuid() or st.st_nlink!=1 or st.st_mode&0o077 or st.st_size>backup.LIMIT:
                                        raise ValueError("Unsafe archive input")
                                    info = tarfile.TarInfo(name)
                                    info.size=st.st_size
                                    info.mode=0o700 if st.st_mode&0o100 else 0o600
                                    archive.addfile(info,src)
                    finally:
                        proc.stdin.close()
                    if proc.wait()!=0:
                        raise ValueError("Encryption failed")
                out.flush()
                os.fsync(out.fileno())
            backup.verify_files(a.backup)
            # Verify the completed private file before publication. Once linked
            # it temporarily has two names, which backup digest rejects.
            checksum = backup.digest(Path(temp))
            # Atomic no-overwrite publication on the same filesystem.
            os.link(temp,a.output,follow_symlinks=False)
            parent_fd = os.open(a.output.parent,os.O_RDONLY|os.O_DIRECTORY|os.O_NOFOLLOW)
            try:
                os.fsync(parent_fd)
            finally:
                os.close(parent_fd)

            print("Encrypted archive SHA256:",checksum)
        finally:
            os.unlink(temp)

if __name__ == "__main__":
    main()
