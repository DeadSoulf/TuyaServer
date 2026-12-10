#!/usr/bin/env python3
"""Test authenticated encrypted export with synthetic files and ephemeral keys."""
import hashlib, importlib.util, io, json, os, pathlib, subprocess, sys, tarfile, tempfile
os.umask(0o077)
root=pathlib.Path(__file__).resolve().parent
spec=importlib.util.spec_from_file_location("full_backup",root/"full-backup-user.py")
backup=importlib.util.module_from_spec(spec);spec.loader.exec_module(backup)
def run(args, **kw):
    return subprocess.run(args,stdout=subprocess.PIPE,stderr=subprocess.PIPE,**kw)
with tempfile.TemporaryDirectory(prefix="tuya-encryption-fixture-") as tmp:
    p=pathlib.Path(tmp);snap=p/"synthetic";snap.mkdir(mode=0o700)
    files={}
    for i,name in enumerate(sorted(backup.REQUIRED)):
        f=snap/name;f.parent.mkdir(mode=0o700,parents=True,exist_ok=True)
        f.write_bytes(("synthetic fixture "+str(i)).encode()+b"\x00\xff")
        files[name]=backup.digest(f)
    (snap/"manifest.json").write_text(json.dumps({"format":1,"files":files},sort_keys=True))
    assert backup.verify_files(snap)==len(files)
    cert=p/"recipient.pem";key=p/"recipient.key"
    run(["openssl","req","-x509","-newkey","rsa:3072","-nodes","-days","1","-subj","/CN=synthetic-fixture","-keyout",str(key),"-out",str(cert)],check=True)
    fp=hashlib.sha256(run(["openssl","x509","-in",str(cert),"-outform","DER"],check=True).stdout).hexdigest()
    out=p/"fixture.cms";args=[sys.executable,str(root/"export-encrypted-backup.py"),str(snap),str(cert)]
    assert run(args+["0"*64,str(out)]).returncode!=0 and not out.exists()
    run(args+[fp,str(out)],check=True)
    original=out.read_bytes()
    assert out.stat().st_mode&0o077==0
    assert run(args+[fp,str(out)]).returncode!=0 and out.read_bytes()==original
    def decrypt(path):
        return run(["openssl","cms","-decrypt","-binary","-inform","DER","-in",str(path),"-recip",str(cert),"-inkey",str(key)])
    plain=decrypt(out);assert plain.returncode==0,plain.stderr.decode(errors="replace")
    with tarfile.open(fileobj=io.BytesIO(plain.stdout),mode="r:gz") as a:
        assert {m.name for m in a.getmembers()}==set(files)|{"manifest.json"}
        for m in a.getmembers():
            assert m.isfile() and m.mode&0o077==0 and a.extractfile(m).read()==(snap/m.name).read_bytes()
    corrupt=p/"corrupt.cms";damaged=bytearray(original);damaged[-20]^=1;corrupt.write_bytes(damaged)
    assert decrypt(corrupt).returncode!=0
    assert not list(p.glob(".tuya-encrypted-*"))
print("ENCRYPTED BACKUP PASS: fingerprint, roundtrip, no overwrite, tamper rejection")
