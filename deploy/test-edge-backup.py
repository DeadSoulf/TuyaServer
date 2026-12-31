#!/usr/bin/env python3
"""Synthetic mTLS enrollment, snapshot and restore tests; no equipment."""
import hashlib, importlib.util, json, os, pathlib, shutil, subprocess, tempfile
os.umask(0o077)
spec=importlib.util.spec_from_file_location("backup", pathlib.Path(__file__).with_name("full-backup-user.py"))
backup=importlib.util.module_from_spec(spec);spec.loader.exec_module(backup)
def run(*args, data=None):
    return subprocess.run(["openssl", *map(str,args)], input=data, check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE).stdout
def write(p, value):
    p.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    p.write_text(json.dumps(value))
def fail(fn):
    try: fn()
    except (ValueError, OSError, subprocess.CalledProcessError): return
    raise AssertionError("Invalid backup accepted")
with tempfile.TemporaryDirectory() as t:
    p=pathlib.Path(t)
    edge=p/"edge_live";edge.mkdir(mode=0o700)
    for name in ("nodes","registry","inventory","requests","results"):
        (edge/name).mkdir(mode=0o700)
    ca=p/"ca.pem";cak=p/"ca.key"
    run("req","-x509","-newkey","ed25519","-nodes","-days","2","-subj","/CN=Fixture CA",
        "-addext","basicConstraints=critical,CA:TRUE","-addext","keyUsage=critical,keyCertSign","-keyout",cak,"-out",ca)
    def issue(name, ext):
        key=p/(name+".key");cert=p/(name+".pem");csr=p/(name+".csr");conf=p/(name+".ext")
        conf.write_text(ext)
        run("req","-new","-newkey","ed25519","-nodes","-subj","/CN="+name,"-keyout",key,"-out",csr)
        run("x509","-req","-in",csr,"-CA",ca,"-CAkey",cak,"-CAcreateserial","-days","1","-extfile",conf,"-out",cert)
        return cert.read_text(),key.read_text()
    hc,hk=issue("hub","basicConstraints=CA:FALSE\nkeyUsage=digitalSignature\nextendedKeyUsage=serverAuth\nsubjectAltName=IP:127.0.0.1\n")
    nc,nk=issue("node","basicConstraints=CA:FALSE\nkeyUsage=digitalSignature\nextendedKeyUsage=clientAuth\n")
    write(edge/"hub.json",{"Host":"127.0.0.1","CA":ca.read_text(),"Cert":hc,"Key":hk})
    write(edge/"issuer.json",cak.read_text())
    write(edge/"nodes/node.json",{"Node":"node","Site":"site","CA":ca.read_text(),"Cert":nc,"Key":nk})
    pin=list(hashlib.sha256(run("x509","-outform","DER",data=nc.encode())).digest())
    row={"Node":"node","Site":"site","Fingerprint":pin,"Revoked":True,"Seen":0,"Report":{}}
    write(edge/"registry/node.json",row)
    mac="02:00:00:00:00:01"
    write(edge/"inventory/site.json",{mac:{"mac":mac,"site":"site","node":"node","state":"added"}})
    write(edge/"requests/node.json",{"synthetic":"do not copy"})
    write(edge/"results/node.json",{"synthetic":"do not copy"})
    binary=p/"edge-binary";binary.write_bytes(b"fixture");binary.chmod(0o700)
    backup.EDGE=edge;backup.EDGE_BINARY=binary
    snap=p/"snapshot";snap.mkdir(mode=0o700)
    backup.capture_edge(snap)
    assert not (snap/"edge/requests").exists() and not (snap/"edge/results").exists()
    assert backup.check_edge(snap)==(1,1,1)
    for name in backup.REQUIRED|{"systemd/tuyaserver-edge.service"}:
        f=snap/name;f.parent.mkdir(mode=0o700,parents=True,exist_ok=True);f.write_text("fixture")
    def manifest():
        files={f.relative_to(snap).as_posix():backup.digest(f) for f in snap.rglob("*") if f.is_file() and f.name!="manifest.json"}
        write(snap/"manifest.json",{"format":2,"edge":True,"files":files})
        return len(files)
    n=manifest(); assert backup.verify_files(snap)==n
    # The verifier must reject malformed manifests and special files without
    # blocking or changing the valid original snapshot.
    badmanifest=snap/"manifest.json";original=badmanifest.read_bytes()
    for bad in (b"[]", b'{"format":2,"files":null}', b'{"format":2,"files":[]}',
                b'{"format":1,"format":2,"files":{}}'):
        badmanifest.write_bytes(bad)
        fail(lambda:backup.verify_files(snap))
    badmanifest.write_bytes(original)
    assert backup.verify_files(snap)==n
    extra=snap/"unexpected"
    os.mkfifo(extra,0o600)
    fail(lambda:backup.digest(extra));fail(lambda:backup.verify_files(snap))
    extra.unlink()
    extra.symlink_to(badmanifest)
    fail(lambda:backup.digest(extra));fail(lambda:backup.verify_files(snap))
    extra.unlink()
    os.link(badmanifest,extra)
    fail(lambda:backup.digest(badmanifest));fail(lambda:backup.verify_files(snap))
    extra.unlink()
    badmanifest.chmod(0o644)
    fail(lambda:backup.verify_files(snap))
    badmanifest.chmod(0o600)
    assert backup.verify_files(snap)==n
    restore=p/"restore";backup.copy_tree(snap,restore)
    assert backup.verify_files(restore)==n and backup.check_edge(restore)==(1,1,1)
    bad={**row,"Fingerprint":[0]*32};write(restore/"edge/registry/node.json",bad)
    fail(lambda:backup.check_edge(restore));fail(lambda:backup.verify_files(restore))
    (snap/"edge/issuer.json").unlink();manifest();fail(lambda:backup.verify_files(snap))
    badsnap=p/"bad";badsnap.mkdir(mode=0o700)
    # A symlink must not be included even if it targets our fixture.
    (edge/"inventory/unexpected.json").symlink_to(edge/"inventory/site.json")
    fail(lambda:backup.capture_edge(badsnap))
print("EDGE BACKUP PASS: mTLS identity, saved registry, revocation, restore, tamper/missing/symlink rejection, transient exclusion")
