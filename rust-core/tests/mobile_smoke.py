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
        for d in full["devices"]:
            assert set(d)=={"id","name","location","kind","transport","online","fresh","updated_at","metrics","relay","actions"}
            assert d["fresh"] is False and not d["actions"]["switch"]
            assert all(set(m)=={"id","label","unit","value"} and type(m["value"]) in (int,float) for m in d["metrics"])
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
        restricted=req("energy/consumption",token=u)
        assert all("wifi:"+d["id"]==allowed for d in restricted["devices"])
        req("devices/switch",{"source":allowed,"expected":False,"value":True},u,403)
        req("auth/logout",{},u);req("devices",token=u,status=401)
        print("MOBILE TLS PASS: devices by transport",counts,"calendar SQL parity, ACL, isolated favorites, disabled control, logout")
    finally:
        p.terminate()
        try:p.wait(timeout=5)
        except subprocess.TimeoutExpired:p.kill();p.wait()
