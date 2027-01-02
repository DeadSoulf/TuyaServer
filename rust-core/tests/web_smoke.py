#!/usr/bin/env python3
"""Web TLS regression using a private SQLite backup and a synthetic test account.
Usage: web_smoke.py BINARY UI_HTML SQLITE_SOURCE
The original DB is opened read-only. No hardware access, production changes, or keys."""
import base64,hashlib,json,os,pathlib,re,socket,sqlite3,ssl,subprocess,sys,tempfile,time,urllib.error,urllib.request
binary,ui,source=map(lambda s:pathlib.Path(s).resolve(),sys.argv[1:4])
with tempfile.TemporaryDirectory(prefix="tuya-web-smoke-") as tmp:
    root=pathlib.Path(tmp);db=root/"backup.sqlite";password="RustWebSmokeOnly"
    salt=b"\x01"*16
    stored="scrypt-v2:"+salt.hex()+":"+hashlib.scrypt(password.encode(),salt=salt,n=32768,r=8,p=3,maxmem=64*1024*1024).hex()
    with sqlite3.connect(source.as_uri()+"?mode=ro",uri=True) as src,sqlite3.connect(db) as c:
        src.backup(c)
        c.execute("INSERT INTO admin(id,password) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET password=excluded.password",(stored,))
        username="rust_web_test"
        assert not c.execute("SELECT 1 FROM users WHERE username=?",(username,)).fetchone()
        c.execute("INSERT INTO users(username,role,enabled,password,revision) VALUES(?,'viewer',1,?,1)",(username,stored))
        did=c.execute("SELECT id FROM devices ORDER BY id LIMIT 1").fetchone()[0]
        allowed="wifi:"+did
        c.execute("INSERT INTO family_access(username,source,level) VALUES(?,?,'view')",(username,allowed))
        counts=(c.execute("SELECT count(*) FROM devices").fetchone()[0],c.execute("SELECT count(*) FROM zigbee_nodes n JOIN devices d ON d.id=n.gateway_id WHERE d.category='wg2'").fetchone()[0])
    db.chmod(0o600)
    cert=root/"cert.pem";key=root/"key.pem"
    subprocess.run(["openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=localhost","-addext","subjectAltName=IP:127.0.0.1","-keyout",str(key),"-out",str(cert)],check=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    with socket.socket() as s:s.bind(("127.0.0.1",0));port=s.getsockname()[1]
    base=f"https://127.0.0.1:{port}"
    env={k:v for k,v in os.environ.items() if not k.startswith("TUYA_")}
    env["TUYA_PREVIEW_WEB_UI"]=str(ui)
    p=subprocess.Popen([str(binary),"serve-preview",str(db),str(port),str(cert),str(key)],env=env,stdout=subprocess.DEVNULL)
    try:
        ctx=ssl.create_default_context(cafile=str(cert))
        def req(path,data=None,headers=None,status=200):
            h=dict(headers or {})
            if data is not None:
                h.setdefault("Content-Type","application/json");h.setdefault("X-Tuya-Request","1")
            r=urllib.request.Request(base+path,data=json.dumps(data).encode() if data is not None else None,headers=h)
            try:resp=urllib.request.urlopen(r,context=ctx,timeout=5)
            except urllib.error.HTTPError as e:resp=e
            with resp:
                assert resp.status==status,(path,resp.status,status)
                assert resp.headers["Cache-Control"]=="no-store"
                raw=resp.read()
                return (json.loads(raw) if resp.headers.get_content_type()=="application/json" else raw,resp.headers)
        for _ in range(60):
            if p.poll() is not None:raise RuntimeError("web preview exited")
            try:health=req("/api/health")[0];break
            except (OSError,urllib.error.URLError):time.sleep(.1)
        else:raise RuntimeError("web preview unavailable")
        html,h=req("/")
        script=re.search(rb"<script>([\s\S]*?)</script>",html).group(1)
        assert script==re.search(rb"<script>([\s\S]*?)</script>",ui.read_bytes().replace(b"__TUYA_VERSION__",health["version"].encode()).replace(b"if(s.safety&&data.relay!==false){input.disabled=true;row.lastElementChild.disabled=true}",b"if(data.read_only||s.read_only||(s.safety&&data.relay!==false)){input.disabled=true;row.lastElementChild.disabled=true}").replace(b"finally{meterPolling=false}},10000);",b"finally{meterPolling=false}},1000);")).group(1)
        assert "sha256-"+base64.b64encode(hashlib.sha256(script).digest()).decode() in h["Content-Security-Policy"]
        assert "img-src 'self' data:" in h["Content-Security-Policy"]
        assert b"UI 3" in html and "тестовый режим".encode() in html
        for size in (192,512):
            png,_=req(f"/app-icon-{size}.png")
            assert png[:8]==b"\x89PNG\r\n\x1a\n" and int.from_bytes(png[16:20],"big")==size and int.from_bytes(png[20:24],"big")==size
        assert b'class="brand-icon" src="/app-icon-192.png?brand=homeaiserver"' in html
        manifest=json.loads(req("/manifest.webmanifest")[0])
        assert manifest["name"]=="HomeAiServer — умный дом"
        assert len(manifest["icons"])==2
        for item,size in zip(manifest["icons"],(192,512)):
            assert item["src"]==f"/app-icon-{size}.png?brand=homeaiserver"
            assert req(item["src"])[0]==req(f"/app-icon-{size}.png")[0]
        req("/",headers={"Host":"evil.invalid"},status=403)
        req("/",headers={"X-Tuya-Ingress":"mobile"},status=404)
        req("/api/devices",status=401)
        assert not req("/api/session")[0]["authenticated"]
        login={"username":username,"password":password}
        req("/api/login",login,{"Origin":"https://evil.invalid"},403)
        req("/api/login",login,{"Sec-Fetch-Site":"cross-site"},403)
        req("/api/login",login,{"X-Tuya-Request":"0"},403)
        body,h=req("/api/login",login,{"Origin":base})
        assert "access_token" not in body and "token" not in body
        cookie=h["Set-Cookie"];assert all(x in cookie for x in ["Secure","HttpOnly","SameSite=Strict","Max-Age=43200"])
        webcookie=cookie.split(";",1)[0];wh={"Cookie":webcookie};wt=webcookie.split("=",1)[1]
        assert req("/api/session",headers=wh)[0]["user"]["role"]=="viewer"
        assert not req("/api/session",headers={"Cookie":webcookie+"; "+webcookie})[0]["authenticated"]
        assert [d["source_key"] for d in req("/api/devices",headers=wh)[0]]==[allowed]
        live=req("/api/cards/live",headers=wh)[0];assert len(live["wifi"])==1 and not live["zigbee"]["nodes"]
        req("/api/events",headers=wh,status=403);req("/api/users",headers=wh,status=403)
        for route in ["favorites","device-order","card-preferences","timezone","energy","climate"]:
            req("/api/"+route,headers=wh)
        req("/api/devices",{"id":"test"},wh,422)
        req("/api/energy/consumption",headers=wh)
        req("/api/v1/auth/session",headers={"Authorization":"Bearer "+wt},status=401)
        mobile=req("/api/v1/auth/login",login)[0]["access_token"]
        assert not req("/api/session",headers={"Cookie":"tuya_session="+mobile})[0]["authenticated"]
        assert req("/api/v1/auth/session",headers={"Authorization":"Bearer "+mobile})[0]["user"]["role"]=="viewer"
        admin,h=req("/api/login",{"username":"admin","password":password})
        ah={"Cookie":h["Set-Cookie"].split(";",1)[0]}
        local=req("/api/devices",headers=ah)[0];zig=req("/api/zigbee",headers=ah)[0]
        assert (len(local),len(zig["nodes"]))==counts
        for d in local+zig["nodes"]:
            assert "local_key" not in d and "address" not in d
            if d.get("profile",{}).get("kind")=="smart_meter":assert "106" not in d.get("dps",{})
            assert d["profile"]["fresh"] is False
            assert not d.get("pilot",{}).get("permitted",False) and not d.get("relay_control",{}).get("permitted",False)
        assert req("/api/diagnostics",headers=ah)[0]["database"]=="ok"
        for route in ["energy","climate","events","users","favorites","device-order","card-preferences","timezone"]:
            req("/api/"+route,headers=ah)
        meters=req("/api/energy",headers=ah)[0]["devices"]
        if meters:
            from urllib.parse import urlencode
            req("/api/energy/history?"+urlencode({"did":meters[0]["id"],"metric":"usage"}),headers=ah)
        climates=req("/api/climate",headers=ah)[0]["devices"]
        if climates:
            from urllib.parse import urlencode
            req("/api/climate/history?"+urlencode({"did":climates[0]["id"],"metric":"temperature"}),headers=ah)
        req("/api/logout",{},wh)
        assert not req("/api/session",headers=wh)[0]["authenticated"]
        with sqlite3.connect(db) as c:c.execute("UPDATE users SET revision=2 WHERE username=?",(username,))
        req("/api/v1/auth/session",headers={"Authorization":"Bearer "+mobile},status=401)
        print(f"WEB TLS PASS: UI 3 CSP, host/origin, separate sessions, ACL, read-only routes, snapshot Wi-Fi={counts[0]}, Zigbee={counts[1]}, histories, logout, revocation")
    finally:
        p.terminate()
        try:p.wait(timeout=5)
        except subprocess.TimeoutExpired:p.kill();p.wait()
