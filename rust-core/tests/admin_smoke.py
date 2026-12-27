#!/usr/bin/env python3
"""Web TLS regression using a private SQLite backup and a synthetic test account.
Usage: web_smoke.py BINARY UI_HTML SQLITE_SOURCE
The original DB is opened read-only. No hardware access, production changes, or keys."""
import base64,hashlib,json,os,pathlib,re,socket,sqlite3,ssl,subprocess,sys,tempfile,time,urllib.error,urllib.request
binary,ui,source=map(lambda s:pathlib.Path(s).resolve(),sys.argv[1:4])
with tempfile.TemporaryDirectory(prefix="tuya-web-smoke-") as tmp:
    root=pathlib.Path(tmp);db=root/"rust-pilot.sqlite";password="RustWebSmokeOnly"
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
    env["TUYA_PREVIEW_ADMIN_WRITE"]="1"
    if len(sys.argv)==6:
        env["TUYA_PREVIEW_VAULT"]=str(pathlib.Path(sys.argv[4]).resolve())
        env["TUYA_PREVIEW_YANDEX_CACHE"]=str(pathlib.Path(sys.argv[5]).resolve())
    env["TUYA_NETWORKS"]="192.0.2.0/24"
    (root/"master.key").write_text("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=")
    (root/"master.key").chmod(0o600)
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
        assert b"UI 3" in html and "тестовый режим".encode() in html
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
        req("/api/edge/nodes",status=401)
        req("/api/edge/nodes",headers=wh,status=403)
        assert req("/api/edge/nodes",headers=ah)[0]=={"state":"disabled","nodes":[]}
        req("/api/scenario-preview",headers=wh,status=403)
        req("/api/alerts",headers=wh,status=403)
        req("/api/timezone",{"timezone":"UTC"},wh,status=403)
        stats=req("/api/cloud",headers=ah)[0]
        assert stats["total"]==counts[0]
        cat=req("/api/scenario-preview/catalog",headers=ah)[0]
        assert cat["mode"]=="simulation_only"
        if cat["sources"] and cat["targets"]:
            source=cat["sources"][0]["id"];target=cat["targets"][0]["id"]
            body={"name":"Rust synthetic scenario","trigger":{"source":source,"button":1,"event":"click"},"actions":[{"target":target,"action":"toggle"}]}
            sid=req("/api/scenario-preview/save",body,ah)[0]["id"]
            assert req("/api/scenario-preview/test",{"scenario_id":sid,"button":1,"event":"click"},ah)[0]["commands_sent"]==0
            mismatch=req("/api/scenario-preview/test",{"scenario_id":sid,"button":1,"event":"double_click"},ah)[0]
            assert not mismatch["matched"] and mismatch["planned"]==[]
            req("/api/scenario-preview/save",dict(body,actions=body["actions"]*2),ah,status=400)
            req("/api/scenario-preview/remove",{"scenario_id":sid},ah)
        cat=req("/api/alerts/catalog",headers=ah)[0]
        assert all(x["value"] is None for x in cat["metrics"])
        req("/api/alerts/save",{"name":"Rust synthetic reminder","kind":"daily","daily_time":"12:00","enabled":True},ah)
        req("/api/alerts/save",{"name":"Invalid","kind":"daily","daily_time":"25:00","enabled":True},ah,status=400)
        rules=req("/api/alerts",headers=ah)[0]["rules"]
        rid=next(x["id"] for x in rules if x["name"]=="Rust synthetic reminder")
        req("/api/alerts/toggle",{"rule_id":rid,"enabled":False},ah)
        assert next(x for x in req("/api/alerts",headers=ah)[0]["rules"] if x["id"]==rid)["enabled"]==0
        req("/api/alerts/remove",{"rule_id":rid},ah)
        req("/api/alerts/ack",{},ah)
        old=req("/api/timezone",headers=ah)[0]["timezone"]
        assert req("/api/timezone",{"timezone":"UTC"},ah)[0]["timezone"]=="UTC"
        req("/api/timezone",{"timezone":"invalid/timezone"},ah,status=400)
        assert req("/api/timezone",{"timezone":old},ah)[0]["timezone"]==old
        req("/api/device-labels",{"source":allowed,"alias":"Rust synthetic alias","location":"Test"},ah)
        assert next(d for d in req("/api/devices",headers=ah)[0] if d["source_key"]==allowed)["display_name"]=="Rust synthetic alias"
        assert "UTC" in req("/api/timezone?options=1",headers=ah)[0]["options"]
        assert "options" not in req("/api/timezone?options=1",headers=wh)[0]
        order=req("/api/device-order",headers=ah)[0]
        new_order=[allowed] if order["order"]!=[allowed] else []
        update=req("/api/device-order",{"order":new_order,"revision":order["revision"]},ah)[0]
        assert update["order"]==new_order and update["revision"]==order["revision"]+1
        req("/api/device-order",{"order":new_order,"revision":order["revision"]},ah,409)
        req("/api/device-order",{"order":new_order,"revision":update["revision"]},wh,403)
        req("/api/device-order",{"order":[allowed,allowed],"revision":update["revision"]},ah,400)
        cards=req("/api/card-preferences",headers=ah)[0]["cards"]
        card=cards.get(allowed,{"revision":0,"hidden":None})
        fields=["dp:1","relay"] if card["hidden"]!=["dp:1","relay"] else []
        c=req("/api/card-preferences",{"source":allowed,"hidden":fields,"revision":card["revision"]},ah)[0]
        assert c["hidden"]==fields and c["revision"]==card["revision"]+1
        req("/api/card-preferences",{"source":allowed,"hidden":fields,"revision":card["revision"]},ah,409)
        req("/api/card-preferences",{"source":allowed,"hidden":["<script>"],"revision":c["revision"]},ah,400)
        with sqlite3.connect(db) as con:
            before=con.execute("SELECT source FROM device_favorites ORDER BY source").fetchall()
        assert req("/api/favorites",{"source":allowed,"enabled":True},wh)[0]["sources"]==[allowed]
        req("/api/favorites",{"source":"wifi:unknown","enabled":True},wh,403)
        assert req("/api/favorites",{"source":allowed,"enabled":False},wh)[0]["sources"]==[]
        with sqlite3.connect(db) as con:
            assert con.execute("SELECT source FROM device_favorites ORDER BY source").fetchall()==before
        user="rust_new_user"
        create={"username":user,"role":"operator","enabled":True,"password":"RustNewUserPasswordOnly","create":True}
        req("/api/users",create,wh,403)
        req("/api/users",dict(create,username="admin"),ah,400)
        req("/api/users",create,ah)
        req("/api/users",create,ah,409)
        with sqlite3.connect(db) as con:
            stored=con.execute("SELECT password FROM users WHERE username=?",(user,)).fetchone()[0]
        scheme,salt,digest=stored.split(":");assert scheme=="scrypt-v2"
        assert hashlib.scrypt(create["password"].encode(),salt=bytes.fromhex(salt),n=32768,r=8,p=3,maxmem=64*1024*1024).hex()==digest
        users=req("/api/users",headers=ah)[0]["users"]
        assert any(u["owner"] and u["username"]=="admin" for u in users)
        assert next(u for u in users if u["username"]==user)["grant_counts"]=={"view":0,"control":0,"cameras":0}
        assert all("password" not in u for u in users)
        req("/api/family-access?username="+user,headers=wh,status=403)
        family=req("/api/family-access?username="+user,headers=ah)[0]
        assert family["grants"]=={} and family["role"]=="operator"
        g={"username":user,"revision":family["revision"],"grants":{allowed:"view"}}
        req("/api/family-access",dict(g,grants={allowed:"control"}),ah,403)
        req("/api/family-access",g,ah)
        req("/api/family-access",g,ah,409)
        assert req("/api/family-access?username="+user,headers=ah)[0]["grants"]=={allowed:"view"}
        assert next(u for u in req("/api/users",headers=ah)[0]["users"] if u["username"]==user)["grant_counts"]=={"view":1,"control":0,"cameras":0}
        token=req("/api/v1/auth/login",{"username":user,"password":create["password"]})[0]["access_token"]
        th={"Authorization":"Bearer "+token}
        assert [d["id"] for d in req("/api/v1/devices",headers=th)[0]["devices"]]==[allowed]
        req("/api/users",{"username":user,"role":"viewer","enabled":False},ah)
        req("/api/v1/auth/session",headers=th,status=401)
        assert req("/api/mobile-sessions/revoke",{},ah)[0]["revoked"]>=1
        req("/api/v1/auth/session",headers={"Authorization":"Bearer "+mobile},status=401)
        assert req("/api/session",headers=ah)[0]["authenticated"]
        # Test the isolated registry; never connect to these TEST-NET addresses.
        device={"id":"rust_synthetic_device","name":"Test meter","address":"192.0.2.99","version":"3.5","local_key":"0123456789abcdef"}
        req("/api/devices",device,wh,403)
        req("/api/devices",dict(device,address="127.0.0.1"),ah,400)
        req("/api/devices",dict(device,local_key="short"),ah,400)
        req("/api/devices",device,ah)
        req("/api/devices",dict(device,id="rust_duplicate_address"),ah,409)
        with sqlite3.connect(db) as con:
            encrypted=con.execute("SELECT local_key FROM devices WHERE id=?",(device["id"],)).fetchone()[0]
            assert encrypted!=device["local_key"].encode() and encrypted.startswith(b"gAAAA")
        req("/api/devices",dict(device,name="Renamed",local_key=""),ah)
        with sqlite3.connect(db) as con:
            assert con.execute("SELECT local_key FROM devices WHERE id=?",(device["id"],)).fetchone()[0]==encrypted
        req("/api/devices/"+device["id"]+"/delete",{},ah)
        req("/api/devices/"+device["id"]+"/delete",{},ah,404)
        req("/api/energy/topology",headers=wh,status=403)
        topo=req("/api/energy/topology",headers=ah)[0]
        ids=[d["id"] for d in topo["devices"]]
        if len(ids)>=3:
            a,b,c=ids[:3]
            req("/api/energy/topology",{"root_id":a,"parents":{b:c,c:b},"revision":topo["revision"]},ah,400)
            body={"root_id":a,"parents":{b:a,c:b},"revision":topo["revision"]}
            saved=req("/api/energy/topology",body,ah)[0]
            if saved["revision"]!=topo["revision"]:req("/api/energy/topology",body,ah,409)
            assert req("/api/energy/balance?period=today",headers=ah)[0]["valid"]
            req("/api/energy/balance?period=invalid",headers=ah,status=400)
            req("/api/devices/"+a+"/delete",{},ah,409)
            # Clear only test-copy outdoor rows to create deterministic manual readings.
            with sqlite3.connect(db) as con:con.execute("DELETE FROM outdoor_readings")
            import datetime,zoneinfo
            zone=req("/api/timezone",headers=ah)[0]["timezone"]
            tz=zoneinfo.ZoneInfo(zone)
            now=datetime.datetime.now(tz)
            t1=(now-datetime.timedelta(days=3)).strftime("%Y-%m-%dT%H:%M")
            t2=(now-datetime.timedelta(days=2)).strftime("%Y-%m-%dT%H:%M")
            reading={"local_time":t1,"timezone":zone,"phase_a":100,"phase_b":200,"phase_c":300,"note":"Synthetic"}
            req("/api/energy/outdoor",reading,ah)
            req("/api/energy/outdoor",reading,ah,409)
            req("/api/energy/outdoor",dict(reading,local_time=t2,phase_a=99),ah,400)
            req("/api/energy/outdoor",dict(reading,local_time=t2,phase_a=101,phase_b=201,phase_c=301),ah)
            rows=req("/api/energy/outdoor",headers=ah)[0]["readings"]
            assert len(rows)==2 and rows[0]["comparison"]["outdoor_kwh"]==3
            assert rows[0]["comparison"]["status"] in ("complete","partial","no_data")
        imported=req("/api/import",{"devices":[{"id":"rust_import_test","key":"0123456789abcdef","ip":"192.0.2.2","version":"3.5","product_id":"untrusted"},{"id":"bad/id","key":"bad"}]},ah)[0]
        assert imported=={"imported":1,"skipped":1}
        with sqlite3.connect(db) as con:
            row=con.execute("SELECT address,version,product,local_key FROM devices WHERE id='rust_import_test'").fetchone()
            assert row[:3]==(None,None,None) and row[3].startswith(b"gAAAA")
        req("/api/devices/rust_import_test/delete",{},ah)
        req("/api/scan",{},ah,403)
        req("/api/devices/"+did+"/switch",{"dp":"1","expected":False,"value":True},ah,403)
        req("/api/zigbee/example/relay-switch",{"cid":"example","expected":False,"value":True},ah,403)
        if len(sys.argv)==6:
            cloud=req("/api/yandex/account",headers=ah)[0]["devices"]
            assert len(cloud)>0 and all("local_key" not in d for d in cloud)
            assert req("/api/yandex/account",headers=wh)[0]["devices"]==[]
            selected=cloud[0];cid=selected["id"];old=selected["visible"]
            req("/api/yandex/visibility",{"cloud_id":cid,"visible":not old},ah)
            assert next(d for d in req("/api/yandex/account",headers=ah)[0]["devices"] if d["id"]==cid)["visible"]== (not old)
            req("/api/yandex/visibility",{"cloud_id":cid,"visible":old},ah)
            req("/api/inventory/links",headers=wh,status=403)
            # Remove only copy links for deterministic validation.
            with sqlite3.connect(db) as con:con.execute("DELETE FROM device_links")
            body={"cloud_id":cid,"kind":"local","target_id":did,"gateway_id":""}
            req("/api/inventory/link",body,ah)
            assert any(l["cloud_id"]==cid for l in req("/api/inventory/links",headers=ah)[0]["links"])
            req("/api/inventory/link",body,ah,409)
            req("/api/inventory/unlink",{"cloud_id":cid},ah)
            req("/api/inventory/link",{"cloud_id":cid,"kind":"yandex","target_id":cid},ah,400)
            cloud_metrics=[m for m in req("/api/alerts/catalog",headers=ah)[0]["metrics"] if m["source"].startswith("yandex:")]
            assert cloud_metrics and all(m["value"] is None for m in cloud_metrics)
            print("CLOUD TLS PASS: full admin cache selection, viewer isolation, explicit links, cloud alerts")
        obs=req("/api/zigbee-observations",headers=ah)[0]
        assert obs["push_events_verified"] is False and len(obs["observations"])<=100
        req("/api/zigbee-observations",headers=wh,status=403)
        req("/api/devices/"+did+"/status",{},ah,403)
        req("/api/devices/"+did+"/preflight",{},ah,403)
        req("/api/devices/"+did+"/factory-settings/read",{},ah,403)
        req("/api/zigbee/example/scan",{},ah,403)
        req("/api/zigbee/example/read",{"cid":"example"},ah,403)
        assert req("/api/yandex",headers=ah)[0]["configured"] is False
        req("/api/yandex",headers=wh,status=403)
        req("/api/yandex/check",{},ah,403)
        req("/api/yandex/sync",{},ah,503)
        req("/api/yandex/sync",{},wh,403)
        req("/api/discovery/merge",{},ah,403)
        req("/api/zigbee/example/capture-scenes",{},ah,403)
        req("/api/devices/"+did+"/factory-settings/write",{"dp":"140","value":2,"expected":1},ah,501)
        print("RC TLS PASS: station config, disabled sync, protected discovery and capture, factory writes refused")
        print("DIAGNOSTICS TLS PASS: admin-only scene journal; hardware reads disabled in ordinary preview")
        print("REGISTRY/ENERGY TLS PASS: registration, encrypted key, duplicate/address checks, dependency-safe removal, topology and manual readings")
        print("SETTINGS TLS PASS: order/card CAS, per-user favorites, timezone options, scrypt compatibility, family ACL, no new control grants, revocation")
        print("ADMIN TLS PASS: scenarios, zero commands, alerts CRUD, timezone, labels, viewer denial")
        req("/api/logout",{},wh)
        assert not req("/api/session",headers=wh)[0]["authenticated"]
        with sqlite3.connect(db) as c:c.execute("UPDATE users SET revision=2 WHERE username=?",(username,))
        req("/api/v1/auth/session",headers={"Authorization":"Bearer "+mobile},status=401)
        print(f"WEB TLS PASS: UI 3 CSP, host/origin, separate sessions, ACL, read-only routes, snapshot Wi-Fi={counts[0]}, Zigbee={counts[1]}, histories, logout, revocation")
    finally:
        p.terminate()
        try:p.wait(timeout=5)
        except subprocess.TimeoutExpired:p.kill();p.wait()
