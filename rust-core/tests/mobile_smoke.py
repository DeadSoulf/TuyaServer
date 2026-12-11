#!/usr/bin/env python3
"""Mobile HTTPS regression on a private backup; optional existing encrypted cloud cache.
Usage: mobile_smoke.py BINARY SQLITE_SOURCE [MASTER_KEY ENCRYPTED_CACHE]
Never writes the source database or contacts hardware/cloud."""
import datetime,hashlib,json,os,pathlib,socket,sqlite3,ssl,subprocess,sys,tempfile,time,urllib.error,urllib.request,zoneinfo,math
binary,source=map(lambda x:pathlib.Path(x).resolve(),sys.argv[1:3])
with tempfile.TemporaryDirectory(prefix="tuya-mobile-smoke-") as tmp:
    root=pathlib.Path(tmp);db=root/"rust-pilot.sqlite";password="RustMobileSmokeOnly";salt=b"\x02"*16
    stored="scrypt-v2:"+salt.hex()+":"+hashlib.scrypt(password.encode(),salt=salt,n=32768,r=8,p=3,maxmem=64*1024*1024).hex()
    user="rust_mobile_test"
    with sqlite3.connect(source.as_uri()+"?mode=ro",uri=True) as src,sqlite3.connect(db) as c:
        src.backup(c)
        c.execute("INSERT INTO admin(id,password) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET password=excluded.password",(stored,))
        assert not c.execute("SELECT 1 FROM users WHERE username=?",(user,)).fetchone()
        c.execute("INSERT INTO users(username,role,enabled,password,revision) VALUES(?,'viewer',1,?,1)",(user,stored))
        ids=[r[0] for r in c.execute("SELECT id FROM devices ORDER BY id")]
        assert len(ids)>=2
        allowed="wifi:"+ids[0];hidden="wifi:"+ids[1]
        c.execute("INSERT INTO family_access(username,source,level) VALUES(?,?,'view')",(user,allowed))
        owner_favorites=c.execute("SELECT source FROM device_favorites ORDER BY source").fetchall()
        zig=c.execute("SELECT COUNT(*) FROM zigbee_nodes n JOIN devices d ON d.id=n.gateway_id WHERE d.category='wg2'").fetchone()[0]
        cloud_count=c.execute("SELECT count(*) FROM yandex_visible").fetchone()[0]
        # Isolated synthetic ESPHome registry; no real device address or key.
        c.execute("DROP TABLE IF EXISTS esphome_samples");c.execute("DROP TABLE IF EXISTS esphome_entities");c.execute("DROP TABLE IF EXISTS esphome_nodes")
        c.executescript("""
        CREATE TABLE esphome_nodes(id TEXT PRIMARY KEY,address TEXT,port INTEGER,key_token BLOB,name TEXT,firmware TEXT,online INTEGER,checked INTEGER);
        CREATE TABLE esphome_entities(node TEXT,key TEXT,name TEXT,kind TEXT,unit TEXT,class TEXT,value_json TEXT,ts INTEGER,PRIMARY KEY(node,key));
        CREATE TABLE esphome_samples(node TEXT,key TEXT,unit TEXT,class TEXT,ts INTEGER,value REAL);
        CREATE TABLE IF NOT EXISTS obsidian_personal_preferences(username TEXT PRIMARY KEY,prefs_json TEXT NOT NULL,revision INTEGER NOT NULL);
        """)
        stamp=int(time.time());esp="esphome:aabbccddee01"
        c.execute("INSERT INTO esphome_nodes VALUES(?,?,?,?,?,?,?,?)",(esp[8:],"192.0.2.10",6053,b"synthetic-secret","Fixture ESPHome","fixture",1,stamp))
        c.execute("INSERT INTO esphome_entities VALUES(?,?,?,?,?,?,?,?)",(esp[8:],"0-42","Power","sensor","W","power","42.0",stamp))
        c.execute("INSERT INTO esphome_samples VALUES(?,?,?,?,?,?)",(esp[8:],"0-42","W","power",stamp-10,42.0))
        for name,tariff in [("admin",2.0),(user,3.0)]:
            prefs=json.dumps(dict(groups=[],tariff=dict(value=tariff,currency="RUB"),limits={},widgets=[]))
            c.execute("INSERT INTO obsidian_personal_preferences VALUES(?,?,1) ON CONFLICT(username) DO UPDATE SET prefs_json=excluded.prefs_json,revision=1",(name,prefs))
    db.chmod(0o600)
    cert=root/"cert.pem";key=root/"key.pem"
    subprocess.run(["openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=localhost","-addext","subjectAltName=IP:127.0.0.1","-keyout",str(key),"-out",str(cert)],check=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    with socket.socket() as s:s.bind(("127.0.0.1",0));port=s.getsockname()[1]
    base=f"https://127.0.0.1:{port}/api/v1/"
    env={k:v for k,v in os.environ.items() if not k.startswith("TUYA_")}
    env["TUYA_PREVIEW_FAVORITES_WRITE"]="1"
    if len(sys.argv)==5:
        env["TUYA_PREVIEW_VAULT"]=str(pathlib.Path(sys.argv[3]).resolve())
        env["TUYA_PREVIEW_YANDEX_CACHE"]=str(pathlib.Path(sys.argv[4]).resolve())
    argv=[str(binary),"serve-preview",str(db),str(port),str(cert),str(key)]
    p=subprocess.Popen(argv,env=env,stdout=subprocess.DEVNULL)
    try:
        ctx=ssl.create_default_context(cafile=str(cert))
        def req(path,data=None,token=None,status=200,marker=True):
            h={}
            if token:h["Authorization"]="Bearer "+token
            if data is not None:
                h["Content-Type"]="application/json"
                if marker:h["X-Tuya-Request"]="1"
            r=urllib.request.Request(base+path,data=json.dumps(data).encode() if data is not None else None,headers=h)
            try:resp=urllib.request.urlopen(r,context=ctx,timeout=5)
            except urllib.error.HTTPError as e:resp=e
            with resp:
                assert resp.status==status,(path,resp.status,status)
                return json.loads(resp.read())
        for _ in range(60):
            if p.poll() is not None:raise RuntimeError("mobile preview exited")
            try:req("health");break
            except (OSError,urllib.error.URLError):time.sleep(.1)
        else:raise RuntimeError("mobile preview unavailable")
        assert subprocess.run(argv,env=env,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,timeout=5).returncode!=0
        req("devices",status=401)
        u=req("auth/login",{"username":user,"password":password})["access_token"]
        a=req("auth/login",{"username":"admin","password":password})["access_token"]
        assert not req("auth/session",token=a)["control_enabled"]
        full=req("devices",token=a)
        counts={k:sum(d["transport"]==k for d in full["devices"]) for k in ("wifi","zigbee","yandex")}
        assert counts["wifi"]==len(ids) and counts["zigbee"]==zig
        if len(sys.argv)==5:assert full["cloud_available"] and counts["yandex"]==cloud_count
        else:assert not full["cloud_available"] and counts["yandex"]==0
        assert len([d for d in full["devices"] if d["transport"]=="esphome"])==1
        modules=req("modules",token=a);assert modules["contract_version"]==1
        assert any(m["id"]=="esphome" for m in modules["modules"])
        assert not any(m["id"]=="esphome" for m in req("modules",token=u)["modules"])
        nodes=req("esphome/nodes",token=a)["nodes"];assert len(nodes)==1 and nodes[0]["id"]==esp
        assert nodes[0]["entities"][0]["value"] is None and not nodes[0]["fresh"]
        assert all(v not in json.dumps(nodes) for v in ["192.0.2.10","synthetic-secret","key_token","firmware"])
        req("esphome/nodes",token=u,status=403)
        hist="esphome/history?id="+esp+"&key=0-42&hours=1"
        assert req(hist,token=a)["points"][0]["value"]==42.0
        req(hist,token=u,status=403)
        req("modules",status=401);req("energy/cost",status=401)
        req("yandex/status",status=401)
        assert req("yandex/status",token=a)["owner"]
        assert not req("yandex/status",token=u)["owner"]
        for route,body in [("yandex/authorize/start",{}),("yandex/authorize/finish",{}),("yandex/device",{"id":"synthetic"}),("yandex/permit",{"id":"synthetic","enabled":True}),("yandex/action",{"id":"synthetic","instance":"on","expected":False,"value":True})]:
            req(route,body,status=401);req(route,body,u,403);req(route,body,a,403,False);req(route,body,a,403 if route.startswith("yandex/authorize/") else 503)
        for route in ("site-plans","site-plans/1","automation","events","diagnostics"):
            req(route,status=401)
            req(route,token=u,status=403)
        assert "plans" in req("site-plans",token=a)
        assert set(req("automation",token=a))=={"alerts","compound","scenarios","schedules","writable","schedule_writable"}
        assert not req("automation",token=a)["writable"]
        assert isinstance(req("events",token=a)["events"],list)
        assert req("diagnostics",token=a)["database"]=="ok"
        req("site-plans/9223372036854775807",token=a,status=404)
        for d in full["devices"]:
            common={"id","name","location","kind","transport","online","fresh","updated_at","metrics","relay","actions"}
            if d["transport"] in ("wifi","zigbee"):
                assert set(d)==common|{"model","category","alarm_state"}
                assert d["alarm_state"]==("unverified" if d["transport"]=="zigbee" and d["kind"] in ("smoke","water") else None)
            else:
                assert set(d)==common
            assert not {"address","local_key","key_token","password"}.intersection(d)
            assert d["fresh"] is False and not d["actions"]["switch"]
            assert all({"id","label","unit","value"}<=set(m) and type(m["value"]) in (int,float) for m in d["metrics"])
        assert [d["id"] for d in req("devices",token=u)["devices"]]==[allowed]
        assert req("favorites",token=u)=={"sources":[]}
        req("favorites",{"source":hidden,"enabled":True},u,403)
        req("favorites",{"source":allowed,"enabled":True},u,403,False)
        req("favorites",{"source":"wifi:unknown","enabled":True},a,404)
        for _ in range(2):assert req("favorites",{"source":allowed,"enabled":True},u)=={"sources":[allowed]}
        with sqlite3.connect(db) as c:
            assert c.execute("SELECT source FROM device_favorites ORDER BY source").fetchall()==owner_favorites
            assert c.execute("SELECT count(*) FROM user_favorites WHERE username=?",(user,)).fetchone()[0]==1
        assert req("favorites",{"source":allowed,"enabled":False},u)=={"sources":[]}
        req("favorites",{"source":allowed,"enabled":"true"},u,422)
        energy=req("energy",token=a);climate=req("climate",token=a)
        assert all("metrics" in d for d in energy["devices"]+climate["devices"])
        cloud_climate=[d for d in climate["devices"] if d["id"].startswith("yandex:")]
        if len(sys.argv)==5:
            from urllib.parse import urlencode
            for sensor in cloud_climate:
                for metric in sensor["metrics"]:
                    q="climate/history?"+urlencode({"did":sensor["id"],"metric":metric["id"],"period":"year"})
                    h=req(q,token=a)
                    with sqlite3.connect(db) as c:
                        expected=c.execute("SELECT COUNT(*) FROM climate_samples WHERE source_id=? AND metric=? AND ts>=? AND ts<=?",(sensor["id"],metric["id"],h["start"],h["end"])).fetchone()[0]
                    assert h["summary"]["count"]==expected
                    req(q,token=u,status=403)
            if cloud_climate:
                with sqlite3.connect(db) as c:c.execute("DELETE FROM yandex_visible WHERE cloud_id=?",(cloud_climate[0]["id"][7:],))
                q="climate/history?"+urlencode({"did":cloud_climate[0]["id"],"metric":"temperature"})
                req(q,token=a,status=400)
        print("Cloud climate catalog sources:",len(cloud_climate))

        result=req("energy/consumption",token=a)
        now=datetime.datetime.now(zoneinfo.ZoneInfo(result["timezone"]))
        for dev in result["devices"]:
            for kind,dt in [("today",now.replace(hour=0,minute=0,second=0,microsecond=0)),("month",now.replace(day=1,hour=0,minute=0,second=0,microsecond=0)),("year",now.replace(month=1,day=1,hour=0,minute=0,second=0,microsecond=0))]:
                start=int(dt.timestamp());period=dev["periods"][kind];end=start+period["elapsed_seconds"]
                assert abs(end-int(time.time()))<10
                with sqlite3.connect(db) as c:
                    expected=c.execute("SELECT SUM(value),COALESCE(SUM(span_s),0),COUNT(*) FROM energy_samples WHERE device_id=? AND metric='usage' AND ts>=? AND ts<=? AND ts-span_s>=? AND span_s>=0",(dev["id"],start,end,start)).fetchone()
                assert (period["kwh"] is None and expected[0] is None) or math.isclose(period["kwh"],expected[0],abs_tol=1e-9)
                assert (period["covered_seconds"],period["count"])==expected[1:]
        for token,tariff in [(a,2.0),(u,3.0)]:
            cost=req("energy/cost",token=token)
            assert cost["estimate_only"] and cost["tariff"]==tariff and cost["currency"]=="RUB"
            if token==u:assert all("wifi:"+d["id"]==allowed for d in cost["devices"])
            for d in cost["devices"]:
                for period in d["periods"].values():
                    v=period["kwh"];expected=period["estimated_cost"]
                    if v is None or v<0 or not period["count"]:assert expected is None
                    else:assert math.isclose(expected,v*tariff)
                    if period["coverage_percent"] is not None:assert 0<=period["coverage_percent"]<=100
        restricted=req("energy/consumption",token=u)
        assert all("wifi:"+d["id"]==allowed for d in restricted["devices"])
        req("devices/switch",{"source":allowed,"expected":False,"value":True},u,403)
        req("auth/logout",{},u);req("devices",token=u,status=401)
        print("MOBILE TLS PASS: devices by transport",counts,"calendar SQL parity, ACL, isolated favorites, disabled control, logout")
    finally:
        p.terminate()
        try:p.wait(timeout=5)
        except subprocess.TimeoutExpired:p.kill();p.wait()
