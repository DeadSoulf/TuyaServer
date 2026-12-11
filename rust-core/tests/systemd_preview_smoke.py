#!/usr/bin/env python3
"""Isolated systemd combined-service lifecycle test.
No valid device keys, no cloud credentials, no changes to the production unit.
The only eligible poll target has an invalid encrypted key, so no LAN request is sent.
Usage: systemd_preview_smoke.py BINARY UI_HTML SQLITE_SOURCE
"""
import hashlib,json,os,pathlib,socket,sqlite3,ssl,subprocess,sys,tempfile,time,urllib.request,urllib.error,uuid
binary,ui,source=map(lambda s:pathlib.Path(s).resolve(),sys.argv[1:4])
unit="tuya-rust-synthetic-"+uuid.uuid4().hex[:12]+".service"
def ctl(*args,check=True):
    return subprocess.run(["systemctl","--user",*args],check=check,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True).stdout.strip()
with tempfile.TemporaryDirectory(prefix="tuya-systemd-preview-") as tmp:
    root=pathlib.Path(tmp);db=root/"rust-pilot.sqlite";password="RustSystemdSyntheticOnly"
    salt=b"\x07"*16;stored="scrypt-v2:"+salt.hex()+":"+hashlib.scrypt(password.encode(),salt=salt,n=32768,r=8,p=3,maxmem=64*1024*1024).hex()
    with sqlite3.connect(source.as_uri()+"?mode=ro",uri=True) as src,sqlite3.connect(db) as c:
        src.backup(c)
        c.execute("UPDATE devices SET local_key=NULL")
        c.execute("DELETE FROM users");c.execute("DELETE FROM family_access")
        c.execute("INSERT INTO admin(id,password) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET password=excluded.password",(stored,))
        c.execute("INSERT INTO devices(id,name,protocol,address,version,local_key) VALUES('rust_synthetic_systemd','Synthetic','wifi','192.0.2.99','3.5',X'01')")
    db.chmod(0o600)
    master=root/"master.key";master.write_text("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=");master.chmod(0o600)
    cert=root/"cert.pem";key=root/"key.pem"
    subprocess.run(["openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=localhost","-addext","subjectAltName=IP:127.0.0.1","-keyout",str(key),"-out",str(cert)],check=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    with socket.socket() as s:s.bind(("127.0.0.1",0));port=s.getsockname()[1]
    argv=[str(binary),"serve-combined-preview",str(db),str(port),str(cert),str(key),str(master),"0","--exclusive"]
    env={"PATH":"/usr/bin:/bin","TUYA_NETWORKS":"192.0.2.0/24","TUYA_RUST_COMBINED":"1","TUYA_PREVIEW_WEB_UI":str(ui),"TUYA_RUST_MANUAL_READ":"1"}
    base=f"https://127.0.0.1:{port}";ctx=ssl.create_default_context(cafile=str(cert))
    def req(path,data=None,cookie=None,status=200):
        headers={}
        if data is not None:headers.update({"Content-Type":"application/json","X-Tuya-Request":"1"})
        if cookie:headers["Cookie"]=cookie
        r=urllib.request.Request(base+path,data=json.dumps(data).encode() if data is not None else None,headers=headers)
        try:resp=urllib.request.urlopen(r,context=ctx,timeout=3)
        except urllib.error.HTTPError as e:resp=e
        with resp:
            assert resp.status==status,(path,resp.status,status)
            raw=resp.read();return (json.loads(raw) if resp.headers.get_content_type()=="application/json" else raw,resp.headers)
    def wait_health():
        for _ in range(60):
            try:
                if req("/api/health")[0]["status"]=="ok":return
            except (OSError,urllib.error.URLError):pass
            time.sleep(.1)
        raise RuntimeError("unit did not become healthy")
    try:
        assert ctl("is-active","tuyaserver.service")=="active"
        # Combined control requires the second opt-in before opening network sessions.
        denied=dict(env,TUYA_RUST_CONTROL_PILOT="1")
        assert subprocess.run(argv,env=denied,timeout=5,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL).returncode!=0
        # Ordinary flags alone must not enable writes in the combined service.
        assert subprocess.run(argv,env=dict(env,TUYA_PREVIEW_ADMIN_WRITE="1"),timeout=5,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL).returncode!=0
        env.update(TUYA_RUST_COMBINED_WRITE="1",TUYA_PREVIEW_ADMIN_WRITE="1",TUYA_PREVIEW_FAVORITES_WRITE="1")
        subprocess.run(["systemd-run","--user","--unit="+unit,"--property=Type=exec","--property=Restart=no","--property=NoNewPrivileges=yes","--property=UMask=0077","/usr/bin/env","-i",*[f"{k}={v}" for k,v in env.items()],*argv],check=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        wait_health();oldpid=ctl("show",unit,"-p","MainPID","--value");assert oldpid.isdigit() and oldpid!="0"
        _,h=req("/api/login",{"username":"admin","password":password});cookie=h["Set-Cookie"].split(";",1)[0]
        assert req("/api/session",cookie=cookie)[0]["authenticated"]
        records=req("/api/devices",cookie=cookie)[0]
        assert all(not d["profile"]["fresh"] and not d["pilot"]["permitted"] for d in records)
        req("/api/devices/rust_synthetic_systemd/status",{},cookie,502)
        req("/api/devices/rust_synthetic_systemd/preflight",{},cookie,403)
        req("/api/devices/rust_synthetic_systemd/factory-settings/read",{},cookie,403)
        req("/api/devices/rust_synthetic_systemd/factory-settings/write",{"dp":"140","value":2,"expected":1},cookie,501)
        assert req("/api/zigbee-observations",cookie=cookie)[0]["push_events_verified"] is False
        diag=req("/api/diagnostics",cookie=cookie)[0]
        assert diag["manual_read_enabled"] and diag["polling"]["successful_cache_updates"]==0
        history=diag["host_history"]
        assert history["interval_seconds"]==300 and history["retention_days"]==7
        assert 0<len(history["points"])<=288
        first=history["points"][-1]
        assert set(first)=={"ts","cpu","ram","disk","rx","tx"}
        synthetic="wifi:rust_synthetic_systemd"
        req("/api/device-labels",{"source":synthetic,"alias":"Native settings persisted","location":"Synthetic"},cookie)
        req("/api/favorites",{"source":synthetic,"enabled":True},cookie)
        assert synthetic in req("/api/favorites",cookie=cookie)[0]["sources"]
        order=req("/api/device-order",cookie=cookie)[0]
        saved=req("/api/device-order",{"order":[synthetic],"revision":order["revision"]},cookie)[0]
        assert saved["order"]==[synthetic]
        req("/api/device-order",{"order":[synthetic],"revision":order["revision"]},cookie,409)
        req("/api/smartlife/start",{"user_code":"synthetic"},cookie,403)
        # Rename and invalid key updates are serialized with the poller.
        req("/api/devices",{"id":"rust_synthetic_systemd","name":"Synthetic renamed","address":"192.0.2.99","version":"3.5","local_key":""},cookie)
        with sqlite3.connect(db) as c:
            assert c.execute("SELECT local_key FROM devices WHERE id='rust_synthetic_systemd'").fetchone()[0]==b"\x01"
        req("/api/devices/rust_synthetic_systemd/switch",{"dp":"1","expected":False,"value":True},cookie,403)
        assert subprocess.run(argv,env=env,timeout=5,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL).returncode!=0
        ctl("restart",unit);wait_health()
        newpid=ctl("show",unit,"-p","MainPID","--value");assert newpid not in ("0",oldpid)
        assert not req("/api/session",cookie=cookie)[0]["authenticated"]
        _,h=req("/api/login",{"username":"admin","password":password});cookie=h["Set-Cookie"].split(";",1)[0]
        assert synthetic in req("/api/favorites",cookie=cookie)[0]["sources"]
        assert req("/api/device-order",cookie=cookie)[0]["order"]==[synthetic]
        assert next(d for d in req("/api/devices",cookie=cookie)[0] if d["source_key"]==synthetic)["display_name"]=="Native settings persisted"
        after=req("/api/diagnostics",cookie=cookie)[0]["host_history"]
        assert first in after["points"], "resource history lost after process restart"
        print("HOST HISTORY RESTART PASS: persisted sample and bounded public projection")
        print("COMBINED WRITE PASS: explicit opt-in, native preferences/registry writes, stale revision denial and restart persistence")

        ctl("stop",unit);assert ctl("show",unit,"-p","ActiveState","--value")=="inactive"
        assert ctl("is-active","tuyaserver.service")=="active"
        with sqlite3.connect(db) as c:assert c.execute("PRAGMA quick_check").fetchone()[0]=="ok"
        # Extended test requires explicit opt-in and no manual/control/cloud actions.
        long=argv.copy();long[-2]="86400"
        assert subprocess.run(long,env=env,timeout=5,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL).returncode!=0
        assert subprocess.run(long,env=dict(env,TUYA_RUST_SOAK="1"),timeout=5,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL).returncode!=0
        short=argv.copy();short[-2]="30"
        safe_env=dict(env,TUYA_RUST_MANUAL_READ="0",TUYA_RUST_SOAK="1",TUYA_RUST_COMBINED_WRITE="0",TUYA_PREVIEW_ADMIN_WRITE="0",TUYA_PREVIEW_FAVORITES_WRITE="0")
        out=subprocess.run(short,env=safe_env,timeout=45,check=True,capture_output=True,text=True)
        reports=[json.loads(line) for line in out.stdout.splitlines() if line.startswith("{")]
        assert any(r.get("kind")=="poll_progress" for r in reports)
        final=next(r for r in reports if r.get("kind")=="poll_final")
        assert final["uptime_seconds"]>=30 and final["successful_cache_updates"]==0 and final["invalid_key_attempts"]>=1
        print("SOAK 30-SECOND PASS: extended duration gate, finite graceful exit, progress/final counters, no real hardware access")
        print("SYSTEMD PASS: synthetic combined unit start/restart/stop; PID changed; old session rejected; duplicate controller denied; no fresh measurements; production unchanged")
    finally:
        ctl("stop",unit,check=False)
        ctl("reset-failed",unit,check=False)
