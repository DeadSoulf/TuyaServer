#!/usr/bin/env python3
"""Personal preference API regression on temporary SQLite copy.
Usage: personal_smoke.py BINARY UI_HTML SQLITE_SOURCE
No hardware access, production changes, or keys."""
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
            try:resp=urllib.request.urlopen(r,context=ctx,timeout=60 if path.endswith("/login") else 10)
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
        # Personal preference tests; only temporary SQLite copy is modified.
        req("/api/personal-preferences",headers={},status=401)
        req("/api/personal-preferences",headers={"Authorization":"Bearer "+mobile},status=401)
        a=req("/api/personal-preferences",headers=ah)[0]
        b=req("/api/personal-preferences",headers=wh)[0]
        assert b["revision"]==0 and b["writable"]
        prefs={"groups":[{"id":"test-group","name":"Synthetic group","keys":[allowed]}],"tariff":{"value":4.32,"currency":"RUB"},"limits":{},"widgets":["favoriteHome"]}
        payload={"revision":0,"prefs":prefs}
        req("/api/personal-preferences",payload,{**wh,"Origin":"https://evil.invalid"},status=403)
        saved=req("/api/personal-preferences",payload,wh)[0]
        assert saved["revision"]==1 and saved["prefs"]==prefs
        assert req("/api/personal-preferences",headers=ah)[0]==a
        assert req("/api/personal-preferences",headers=wh)[0]["prefs"]==prefs
        req("/api/personal-preferences",payload,wh,status=409)
        hidden=next(d["source_key"] for d in req("/api/devices",headers=ah)[0] if d["source_key"]!=allowed)
        invalid=json.loads(json.dumps(prefs));invalid["groups"][0]["keys"].append(hidden)
        req("/api/personal-preferences",{"revision":1,"prefs":invalid},wh,status=403)
        invalid=json.loads(json.dumps(prefs));invalid["tariff"]["value"]=-1
        req("/api/personal-preferences",{"revision":1,"prefs":invalid},wh,status=400)
        invalid=json.loads(json.dumps(prefs));invalid["groups"][0]["keys"]=[allowed,allowed]
        req("/api/personal-preferences",{"revision":1,"prefs":invalid},wh,status=400)
        assert req("/api/personal-preferences",headers=wh)[0]["revision"]==1
        # Historical foreign tariffs remain readable, without treating foreign amounts as rubles.
        for currency in ("UAH","EUR","USD"):
            legacy=json.loads(json.dumps(prefs));legacy["tariff"]["currency"]=currency
            with sqlite3.connect(db) as c:
                c.execute("UPDATE obsidian_personal_preferences SET prefs_json=? WHERE username=?",(json.dumps(legacy),username))
            current=req("/api/personal-preferences",headers=wh)[0]
            assert current["revision"]==1
            assert current["prefs"]=={**prefs,"tariff":{"value":None,"currency":"RUB"}}
            cost=req("/api/energy/cost",headers=wh)[0]
            assert cost["currency"]=="RUB" and cost["tariff"] is None
            assert all(p["estimated_cost"] is None for d in cost["devices"] for p in d["periods"].values())
            req("/api/personal-preferences",{"revision":1,"prefs":legacy},wh,status=400)
        with sqlite3.connect(db) as c:
            c.execute("UPDATE obsidian_personal_preferences SET prefs_json=? WHERE username=?",(json.dumps(prefs),username))
        print("RUB ONLY PASS: legacy foreign tariff suppressed, other preferences retained, foreign writes rejected")

        with sqlite3.connect(db) as c:
            c.execute("DELETE FROM family_access WHERE username=? AND source=?",(username,allowed))
        filtered=req("/api/personal-preferences",headers=wh)[0]
        assert filtered["prefs"]["groups"][0]["keys"]==[]
        assert filtered["revision"]==1
        req("/api/personal-preferences",{"revision":1,"prefs":prefs},wh,status=403)
        req("/api/bulk-relays",status=401)
        req("/api/bulk-relays",headers={"Authorization":"Bearer "+mobile},status=401)
        assert req("/api/bulk-relays",headers=ah)[0]=={"enabled":False,"max_items":4,"candidates":[]}
        assert req("/api/bulk-relays",headers=wh)[0]["candidates"]==[]
        payload={"items":[{"source":"zigbee:synthetic/relay","expected":False}],"value":True}
        req("/api/bulk-relays",payload,ah,status=403)
        req("/api/bulk-relays",payload,wh,status=403)
        req("/api/bulk-relays",payload,{**ah,"Origin":"https://evil.invalid"},status=403)
        req("/api/bulk-relays",{"items":payload["items"]*2,"value":True},ah,status=400)
        req("/api/bulk-relays",{"items":[{"source":"wifi:breaker","expected":False}],"value":True},ah,status=400)
        print("BULK RELAYS PASS: disabled preview, no bearer access, CSRF, duplicate and breaker rejection")
        req("/api/compound-alerts",status=401)
        req("/api/compound-alerts",headers=wh,status=403)
        req("/api/compound-alerts",headers={"Authorization":"Bearer "+mobile},status=401)
        assert req("/api/compound-alerts",headers=ah)[0]["mode"]=="notification_only"
        cat=req("/api/alerts/catalog",headers=ah)[0]["metrics"]
        assert len(cat)>0
        m=cat[0]
        rule={"rule_id":None,"name":"Compound synthetic","logic":"and","conditions":[{"source":m["source"],"metric":m["metric"],"op":"gt","threshold":10,"hysteresis":2}],"hold_seconds":60,"enabled":True}
        req("/api/compound-alerts/save",rule,wh,status=403)
        req("/api/compound-alerts/save",rule,{**ah,"Origin":"https://evil.invalid"},status=403)
        req("/api/compound-alerts/save",{**rule,"logic":"xor"},ah,status=400)
        req("/api/compound-alerts/save",{**rule,"conditions":rule["conditions"]*2},ah,status=400)
        rid=req("/api/compound-alerts/save",rule,ah)[0]["id"]
        result=req("/api/compound-alerts/test",{"rule_id":rid},ah)[0]
        assert result["commands_sent"]==0 and result["state"]=="unknown"
        assert any(r["id"]==rid for r in req("/api/compound-alerts",headers=ah)[0]["rules"])
        req("/api/compound-alerts/toggle",{"rule_id":rid,"enabled":False},ah)
        assert next(r for r in req("/api/compound-alerts",headers=ah)[0]["rules"] if r["id"]==rid)["enabled"]==0
        req("/api/compound-alerts/remove",{"rule_id":rid},ah)
        assert not any(r["id"]==rid for r in req("/api/compound-alerts",headers=ah)[0]["rules"])
        print("COMPOUND ALERTS PASS: admin-only, CSRF, invalid rule rejection, save/test/toggle/remove, no hardware commands")
        req("/api/action-schedules",status=401)
        req("/api/action-schedules",headers=wh,status=403)
        req("/api/action-schedules",headers={"Authorization":"Bearer "+mobile},status=401)
        sched=req("/api/action-schedules",headers=ah)[0]
        assert not sched["physical_enabled"] and sched["targets"]
        target=sched["targets"][0]["source"]
        rule={"id":None,"revision":None,"name":"Synthetic schedule","time":"08:00","target":target,"value":True,"enabled":True,"physical":False}
        req("/api/action-schedules/save",rule,wh,status=403)
        req("/api/action-schedules/save",rule,{**ah,"Origin":"https://evil.invalid"},status=403)
        req("/api/action-schedules/save",{**rule,"physical":True},ah,status=403)
        req("/api/action-schedules/save",{**rule,"time":"24:00"},ah,status=400)
        req("/api/action-schedules/save",{**rule,"target":"wifi:breaker"},ah,status=400)
        rid=req("/api/action-schedules/save",rule,ah)[0]["id"]
        saved=next(r for r in req("/api/action-schedules",headers=ah)[0]["rules"] if r["id"]==rid)
        assert saved["revision"]==1 and saved["enabled"] and not saved["physical"]
        req("/api/action-schedules/save",{**rule,"id":rid,"revision":1,"enabled":False},ah)
        req("/api/action-schedules/save",{**rule,"id":rid,"revision":1},ah,status=400)
        saved=next(r for r in req("/api/action-schedules",headers=ah)[0]["rules"] if r["id"]==rid)
        assert saved["revision"]==2 and not saved["enabled"]
        req("/api/action-schedules/remove",{"rule_id":rid},ah)
        assert not any(r["id"]==rid for r in req("/api/action-schedules",headers=ah)[0]["rules"])
        print("ACTION SCHEDULES PASS: owner-only, CSRF, disabled physical mode, validation, revision, save/remove")
        req("/api/site-plans",status=401)
        req("/api/site-plans",headers=wh,status=403)
        req("/api/site-plans",headers={"Authorization":"Bearer "+mobile},status=401)
        plans=req("/api/site-plans",headers=ah)[0]
        assert plans["writable"]
        room={"id":"room","kind":"room","name":"Test room","x":0,"y":0,"w":100,"h":80,"angle":0,"fov":90,"range":100,"device":"","room":""}
        camera={**room,"id":"camera","kind":"camera","name":"Camera","room":"room","fov":120}
        device={**room,"id":"device","kind":"device","name":"Device","room":"room","device":allowed}
        objects=[room,camera,device]+[{**room,"id":f"r{i}","name":f"Room {i}"} for i in range(60)]
        plan={"id":None,"revision":0,"name":"Synthetic plan","objects":objects}
        assert len(json.dumps(plan).encode())>4096
        req("/api/site-plans/save",plan,wh,status=403)
        req("/api/site-plans/save",plan,{**ah,"Origin":"https://evil.invalid"},status=403)
        req("/api/site-plans/save",{**plan,"objects":[{**device,"device":"wifi:missing-synthetic-device"},room]},ah,status=403)
        req("/api/site-plans/save",{**plan,"objects":[camera]},ah,status=400)
        req("/api/site-plans/save",{**plan,"objects":[room,room]},ah,status=400)
        made=req("/api/site-plans/save",plan,ah)[0]
        pid=made["id"]
        assert made["revision"]==1
        loaded=req(f"/api/site-plans/{pid}",headers=ah)[0]
        assert loaded["objects"]==objects
        mt=req("/api/v1/auth/login",{"username":"admin","password":password})[0]["access_token"]
        mh={"Authorization":"Bearer "+mt}
        vh={"Authorization":"Bearer "+mobile}
        route="/api/site-plans/readings"
        req(route,status=401)
        req(route,headers=wh,status=403)
        req(route,headers=mh,status=401)
        web_devices=req(route,headers=ah)[0]["devices"]
        phone=req("/api/v1/devices",headers=mh)[0]["devices"]
        keys={"id","kind","transport","fresh","online","metrics"}
        assert web_devices and all(set(d)<=keys for d in web_devices)
        def projection(rows):
            return [{k:v for k,v in d.items() if k in keys} for d in rows]
        assert web_devices==projection(phone)
        print("PLAN READINGS PASS: same devices and metrics, session and role checks")
        assert req(f"/api/v1/site-plans/{pid}",headers=mh)[0]==loaded
        assert req("/api/v1/site-plans",headers=mh)[0]["writable"]
        req("/api/v1/site-plans/save",plan,vh,status=403)
        req("/api/v1/site-plans/save",plan,ah,status=401)
        req("/api/v1/site-plans/save",plan,{**mh,"X-Tuya-Request":"0"},status=403)
        req("/api/v1/site-plans/save",{**plan,"id":pid,"revision":0},mh,status=409)
        made2=req("/api/v1/site-plans/save",{"id":None,"revision":0,"name":"Mobile plan","objects":objects},mh)[0]
        assert req(f"/api/site-plans/{made2['id']}",headers=ah)[0]["objects"]==objects
        assert req("/api/v1/site-plans",headers=mh)[0]["marker_move"]
        move={**made2,"marker":"device","x":-41.5,"y":128}
        route="/api/v1/site-plans/move"
        req(route,move,vh,status=403)
        req(route,move,ah,status=401)
        req(route,move,{**mh,"X-Tuya-Request":"0"},status=403)
        req(route,{**move,"marker":"room"},mh,status=400)
        req(route,{**move,"x":4001},mh,status=400)
        moved=req(route,move,mh)[0]
        assert moved=={"id":made2["id"],"revision":2}
        req(route,move,mh,status=409)
        other=req(f"/api/site-plans/{made2['id']}",headers=ah)[0]
        assert other["objects"]==[room,camera,{**device,"x":-41.5,"y":128,"room":""}]+objects[3:]
        assert req(f"/api/site-plans/{pid}",headers=ah)[0]==loaded
        other["objects"][2]["y"]=33
        saved=req("/api/site-plans/save",other,ah)[0]
        assert req(f"/api/v1/site-plans/{made2['id']}",headers=mh)[0]=={**other,**saved}
        req("/api/v1/site-plans/remove",saved,mh)
        print("PLAN SYNC PASS: mobile move, Web edit, ACL, conflict, isolation")
        # Shared device order: same revision and ACL for Web and mobile, distinct authentication.
        initial=req("/api/device-order",headers=ah)[0]
        assert req("/api/v1/device-order",headers=mh)[0]==initial
        req("/api/v1/device-order",headers=ah,status=401)
        payload={"order":[allowed],"revision":initial["revision"]}
        req("/api/v1/device-order",payload,vh,status=403)
        req("/api/v1/device-order",payload,{**mh,"X-Tuya-Request":"0"},status=403)
        req("/api/v1/device-order",{**payload,"order":[allowed,allowed]},mh,status=400)
        req("/api/v1/device-order",{**payload,"order":["wifi:missing_test_device"]},mh,status=400)
        saved=req("/api/v1/device-order",payload,mh)[0]
        assert req("/api/device-order",headers=ah)[0]==saved
        # Earlier ACL revocation must still be enforced by both audiences.
        assert req("/api/v1/device-order",headers=vh)[0]["order"]==[]
        assert req("/api/device-order",headers=wh)[0]["order"]==[]
        # Explicitly restore only the original fixture grant for subsequent tests.
        with sqlite3.connect(db) as c:
            c.execute("INSERT INTO family_access(username,source,level) VALUES(?,?,'view')",(username,allowed))
        assert req("/api/v1/device-order",headers=vh)[0]["order"]==[allowed]
        assert req("/api/device-order",headers=wh)[0]["order"]==[allowed]
        req("/api/v1/device-order",{**payload,"revision":saved["revision"]+1},mh,status=409)
        reset=req("/api/device-order",{"order":[],"revision":saved["revision"]},ah)[0]
        assert req("/api/v1/device-order",headers=mh)[0]==reset
        pref=req("/api/v1/personal-preferences",headers=vh)[0]
        pref["prefs"]["tariff"]["value"]=6.25
        changed=req("/api/v1/personal-preferences",{"prefs":pref["prefs"],"revision":pref["revision"]},vh)[0]
        assert req("/api/personal-preferences",headers=wh)[0]==changed
        req("/api/v1/personal-preferences",{"prefs":pref["prefs"],"revision":pref["revision"]},vh,status=409)
        daily={"rule_id":None,"name":"Mobile reminder","kind":"daily","daily_time":"12:00","enabled":False}
        req("/api/v1/alerts/save",daily,vh,status=403)
        req("/api/v1/alerts/save",daily,mh)
        rule=next(r for r in req("/api/alerts",headers=ah)[0]["rules"] if r["name"]=="Mobile reminder")
        req("/api/v1/alerts/toggle",{"rule_id":rule["id"],"enabled":True},mh)
        req("/api/v1/alerts/remove",{"rule_id":rule["id"]},mh)
        assert "metrics" in req("/api/v1/automation/catalog",headers=mh)[0]
        req("/api/v1/automation/catalog",headers=vh,status=403)
        print("MOBILE WRITE PASS: shared map and preferences, alert mutation, bearer audience, role checks, revision conflict, marker")

        req(f"/api/site-plans/{pid}",headers=wh,status=403)
        req("/api/site-plans/save",{**plan,"id":pid,"revision":0},ah,status=409)
        updated=req("/api/site-plans/save",{**plan,"id":pid,"revision":1,"name":"Synthetic floor 2"},ah)[0]
        assert updated["revision"]==2
        req("/api/site-plans/remove",{"id":pid,"revision":1},ah,status=409)
        req("/api/site-plans/remove",{"id":pid,"revision":2},ah)
        req(f"/api/site-plans/{pid}",headers=ah,status=404)
        print("SITE PLANS PASS: admin-only, CSRF, bounded large JSON, ACL, room links, revisions, save/read/remove")
        print("PERSONAL PREFS PASS: account isolation, CSRF, bearer rejection, revisions, ACL revocation, input validation")
    finally:
        p.terminate()
        try:p.wait(timeout=5)
        except subprocess.TimeoutExpired:p.kill();p.wait()
