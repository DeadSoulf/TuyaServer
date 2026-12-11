#!/usr/bin/env python3
"""Verify deployed dual tariffs against anonymous historical usage.
Only copy meter model/category/product and usage intervals from a read-only DB.
Never copy credentials, names, addresses, grants or actual tariff settings.
Preview listens on loopback, and does not poll devices.
"""
import datetime as dt, json, math, os, pathlib, socket, sqlite3, ssl, subprocess, sys, tempfile, time, urllib.request
from zoneinfo import ZoneInfo
binary,ui,source=(pathlib.Path(v).resolve() for v in sys.argv[1:4])
with sqlite3.connect(source.as_uri()+"?mode=ro",uri=True) as c:
    zone=c.execute("SELECT name FROM system_timezone WHERE id=1").fetchone()
    zone=zone[0] if zone else "UTC"
    rows=c.execute("SELECT id,category,model,product FROM devices WHERE model IN ('TO-Q-SY1-JWT','TO-Q-SYS-JWT','KWS-306WF')").fetchall()
    usage={f"meter_{i}":c.execute("SELECT ts,value,span_s FROM energy_samples WHERE device_id=? AND metric='usage' ORDER BY ts",(r[0],)).fetchall() for i,r in enumerate(rows)}
os.umask(0o077)
with tempfile.TemporaryDirectory(prefix="tuya-tariff-audit-") as tmp:
    root=pathlib.Path(tmp); data=root/"data";data.mkdir(mode=0o700)
    password=subprocess.check_output([binary,"init",data],text=True).strip()
    db=data/"rust-pilot.sqlite";(data/"tuyaserver.sqlite3").rename(db)
    with sqlite3.connect(db) as c:
        for i,(_,cat,model,prod) in enumerate(rows):
            key=f"meter_{i}"
            c.execute("INSERT INTO devices(id,name,protocol,category,model,product) VALUES(?,?,'3.5',?,?,?)",(key,key,cat,model,prod))
            c.executemany("INSERT INTO energy_samples VALUES(?,'usage',?,?,?)",[(key,*v) for v in usage[key]])
        c.execute("INSERT INTO system_timezone VALUES(1,?) ON CONFLICT(id) DO UPDATE SET name=excluded.name",(zone,))
    cert,key=root/"cert.pem",root/"key.pem"
    subprocess.run(["openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=localhost","-addext","subjectAltName=IP:127.0.0.1","-keyout",key,"-out",cert],check=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    with socket.socket() as s:s.bind(("127.0.0.1",0));port=s.getsockname()[1]
    env={k:v for k,v in os.environ.items() if not k.startswith("TUYA_")}
    env.update(TUYA_PREVIEW_WEB_UI=str(ui),TUYA_PREVIEW_ADMIN_WRITE="1",TUYA_NETWORKS="192.0.2.0/24")
    proc=subprocess.Popen([binary,"serve-preview",db,str(port),cert,key],env=env,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    try:
        opener=urllib.request.build_opener(urllib.request.ProxyHandler({}),urllib.request.HTTPSHandler(context=ssl.create_default_context(cafile=str(cert))))
        def req(path,body=None,headers=None):
            h=dict(headers or {})
            if body is not None:h.update({"Content-Type":"application/json","X-Tuya-Request":"1"})
            r=urllib.request.Request(f"https://127.0.0.1:{port}"+path,data=json.dumps(body).encode() if body is not None else None,headers=h)
            with opener.open(r,timeout=15) as response:return json.load(response),response.headers
        for _ in range(100):
            if proc.poll() is not None:raise RuntimeError("preview failed")
            try:req("/api/health");break
            except OSError:time.sleep(.1)
        else:raise RuntimeError("preview not ready")
        _,h=req("/api/login",{"username":"admin","password":password});wh={"Cookie":h["Set-Cookie"].split(";",1)[0]}
        m,_=req("/api/v1/auth/login",{"username":"admin","password":password});mh={"Authorization":"Bearer "+m["access_token"]}
        pref,_=req("/api/personal-preferences",headers=wh)
        cfg={"value":None,"currency":"RUB","mode":"dual","dual":{"day_rate":4.,"night_rate":2.,"day_start":"07:00","night_start":"23:00"}}
        pref["prefs"]["tariff"]=cfg
        req("/api/personal-preferences",{"revision":pref["revision"],"prefs":pref["prefs"]},wh)
        result,_=req("/api/energy/cost",headers=wh)
        mobile,_=req("/api/v1/energy/cost",headers=mh)
        assert result["tariff_config"]==mobile["tariff_config"]==cfg
        assert result["timezone"]==zone
        tz=ZoneInfo(zone);checked=0;meters=0;split=0;max_error=0.
        # Independent reference: classify each minute segment by local time.
        def day_fraction(ts,span):
            t=ts-span;seconds=0
            while t<ts:
                local=dt.datetime.fromtimestamp(t,tz);n=min(ts-t,60-local.second)
                if 7<=local.hour<23:seconds+=n
                t+=n
            return seconds/span
        end=int(time.time());local=dt.datetime.fromtimestamp(end,tz)
        starts={"today":int(local.replace(hour=0,minute=0,second=0,microsecond=0).timestamp()),"month":int(local.replace(day=1,hour=0,minute=0,second=0,microsecond=0).timestamp()),"year":int(local.replace(month=1,day=1,hour=0,minute=0,second=0,microsecond=0).timestamp())}
        for d in result["devices"]:
            meters+=1
            for period,start in starts.items():
                p=d["periods"][period]
                # Derive exact server cutoff from returned elapsed interval.
                cutoff=start+p["elapsed_seconds"]
                included=[(ts,v,span) for ts,v,span in usage[d["id"]] if start<=ts-span and ts<=cutoff and span>=0]
                assert len(included)==p["count"]
                if not included:assert p["estimated_cost"] is None;continue
                if any(not (1<=span<=900) or not math.isfinite(v) or v<0 for _,v,span in included):assert p["estimated_cost"] is None;continue
                day=night=0.
                for ts,v,span in included:
                    fraction=day_fraction(ts,span);day+=v*fraction;night+=v*(1-fraction)
                    if period=="year" and 0<fraction<1:split+=1
                for k,expected in [("day_kwh",day),("night_kwh",night),("kwh",day+night),("estimated_cost",4*day+2*night)]:
                    assert math.isclose(p[k],expected,rel_tol=1e-8,abs_tol=1e-8),(period,k)
                    max_error=max(max_error,abs(p[k]-expected))
                checked+=1
        assert meters and checked and split
        assert {d["id"] for d in result["devices"]}=={d["id"] for d in mobile["devices"]}
        print("HISTORICAL DUAL TARIFF PASS",json.dumps({"meters":meters,"usage_rows":sum(map(len,usage.values())),"checked_meter_periods":checked,"split_intervals":split,"max_absolute_error":max_error,"timezone":zone,"test_rates_only":True}))
    finally:
        proc.terminate()
        try:proc.wait(timeout=5)
        except subprocess.TimeoutExpired:proc.kill();proc.wait()
