#!/usr/bin/env python3
"""Isolated Web/mobile device-order regression; no live database or equipment."""
import json, os, pathlib, socket, sqlite3, ssl, subprocess, sys, tempfile, time, urllib.error, urllib.request

binary, ui = (pathlib.Path(v).resolve() for v in sys.argv[1:3])
with tempfile.TemporaryDirectory(prefix="tuya-order-ci-") as tmp:
    root = pathlib.Path(tmp)
    data = root / "data"
    data.mkdir(mode=0o700)
    password = subprocess.check_output([binary, "init", data], text=True).strip()
    db = data / "rust-pilot.sqlite"
    (data / "tuyaserver.sqlite3").rename(db)
    with sqlite3.connect(db) as c:
        c.executemany("INSERT INTO devices(id,name,protocol) VALUES(?,?,'3.3')", [("a", "A"), ("b", "B")])
        c.execute("INSERT INTO users(username,role,enabled,password,revision) SELECT 'viewer_test','viewer',1,password,1 FROM admin")
        c.execute("INSERT INTO family_access(username,source,level) VALUES('viewer_test','wifi:a','view')")
    cert, key = root / "cert.pem", root / "key.pem"
    subprocess.run(["openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=localhost","-addext","subjectAltName=IP:127.0.0.1","-keyout",key,"-out",cert],check=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    with socket.socket() as sock:
        sock.bind(("127.0.0.1",0))
        port = sock.getsockname()[1]
    env = {k:v for k,v in os.environ.items() if not k.startswith("TUYA_")}
    env.update(TUYA_PREVIEW_WEB_UI=str(ui), TUYA_PREVIEW_ADMIN_WRITE="1", TUYA_NETWORKS="192.0.2.0/24")
    proc = subprocess.Popen([binary,"serve-preview",db,str(port),cert,key],env=env,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE,text=True)
    try:
        ctx = ssl.create_default_context(cafile=str(cert))
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), urllib.request.HTTPSHandler(context=ctx))
        base = f"https://127.0.0.1:{port}"
        def req(path, body=None, headers=None, status=200):
            h=dict(headers or {})
            if body is not None:
                h.setdefault("Content-Type","application/json")
                h.setdefault("X-Tuya-Request","1")
            q=urllib.request.Request(base+path,data=json.dumps(body).encode() if body is not None else None,headers=h)
            try:
                r=opener.open(q,timeout=20)
            except urllib.error.HTTPError as e:
                r=e
            with r:
                assert r.status==status,(path,r.status,status)
                raw=r.read()
                return (json.loads(raw) if raw and r.headers.get_content_type()=="application/json" else raw),r.headers
        for _ in range(100):
            if proc.poll() is not None:
                raise RuntimeError(proc.stderr.read())
            try:
                req("/api/health")
                break
            except OSError:
                time.sleep(.1)
        else:
            raise RuntimeError("preview not ready")
        spoof={"X-Tuya-Verified-Peer":"192.168.1.7","X-Forwarded-For":"192.168.1.7"}
        assert req("/api/health",headers=spoof)[0]["remember_lan"] is False
        req("/api/login",{"username":"admin","password":password,"remember_lan":True},headers=spoof,status=403)
        _,h=req("/api/login",{"username":"admin","password":password})
        assert "Max-Age=43200;" in h["Set-Cookie"]
        wh={"Cookie":h["Set-Cookie"].split(";",1)[0]}
        m,_=req("/api/v1/auth/login",{"username":"admin","password":password})
        mh={"Authorization":"Bearer "+m["access_token"]}
        v,_=req("/api/v1/auth/login",{"username":"viewer_test","password":password})
        vh={"Authorization":"Bearer "+v["access_token"]}
        _,h=req("/api/login",{"username":"viewer_test","password":password})
        vwh={"Cookie":h["Set-Cookie"].split(";",1)[0]}
        with sqlite3.connect(db) as c:
            c.execute("INSERT INTO devices(id,name,protocol,category) VALUES('hub_diag','Fixture gateway','3.4','wg2')")
            for cid,cat,prod in [('wet','sj','rzeSU2h9uoklxEwq'),('smoke','ywbj','up3pngle'),('remote','wxkg','tzvbimpq'),('other','sj','unverified')]:
                c.execute("INSERT INTO zigbee_nodes(gateway_id,cid,name,category,product,dps) VALUES('hub_diag',?,?,?,?,?)",(cid,cid,cat,prod,'{"101":false}'))
        diag,_=req("/api/zigbee-observations",headers=wh)
        assert {n["diagnostic_kind"] for n in diag["nodes"]}=={"water","smoke","scene2"}
        assert all(n["cid"]!="other" for n in diag["nodes"])
        assert diag["push_events_verified"] is False and diag["capture_enabled"] is False and diag["candidates"]==[]
        req("/api/zigbee/hub_diag/capture-scenes",{"cid":"wet","test":{"event":"wet","button":None}},wh,403)
        # Mobile bearer must not be accepted by the Web diagnostics route.
        req("/api/zigbee-observations",headers=mh,status=401)
        a,_=req("/api/device-order",headers=wh)
        assert req("/api/v1/device-order",headers=mh)[0]==a
        req("/api/v1/device-order",headers=wh,status=401)
        req("/api/device-order",headers=mh,status=401)
        # Reject a valid session even if it is repackaged for the wrong audience.
        cookie_name,web_token=wh["Cookie"].split("=",1)
        req("/api/v1/device-order",headers={"Authorization":"Bearer "+web_token},status=401)
        req("/api/device-order",headers={"Cookie":cookie_name+"="+m["access_token"]},status=401)
        payload={"order":["wifi:b","wifi:a"],"revision":a["revision"]}
        req("/api/v1/device-order",payload,vh,403)
        req("/api/v1/device-order",payload,{**mh,"X-Tuya-Request":"0"},403)
        req("/api/v1/device-order",{**payload,"order":["wifi:a","wifi:a"]},mh,400)
        req("/api/v1/device-order",{**payload,"order":["wifi:nonexistent"]},mh,400)
        saved,_=req("/api/v1/device-order",payload,mh)
        assert saved["order"]==payload["order"]
        assert req("/api/device-order",headers=wh)[0]==saved
        viewer_order,_=req("/api/v1/device-order",headers=vh)
        assert viewer_order["order"]==["wifi:a"] and viewer_order["revision"]==saved["revision"]
        assert req("/api/device-order",headers=vwh)[0]==viewer_order
        req("/api/device-order",{"order":["wifi:a"],"revision":saved["revision"]},vwh,403)
        req("/api/v1/device-order",payload,mh,409)
        req("/api/device-order",{"order":[],"revision":a["revision"]},wh,409)
        assert req("/api/v1/device-order",headers=mh)[0]==saved
        assert req("/api/device-order",saved,wh)[0]==saved  # unchanged order does not advance revision
        reset,_=req("/api/device-order",{"order":[],"revision":saved["revision"]},wh)
        assert req("/api/v1/device-order",headers=mh)[0]==reset
        print("SHARED ORDER PASS: both directions, read ACL, admin-only writes, CSRF, invalid keys, revision conflict")
        # Check the shared personal preferences contract, including a viewer's own
        # preferences and rejection of devices outside their access grant.
        personal="/api/personal-preferences"; mobile="/api/v1/personal-preferences"
        current,_=req(personal,headers=wh)
        assert req(mobile,headers=mh)[0]==current
        prefs={"groups":[{"id":"test-group","name":"Room","keys":["wifi:a","wifi:b"]}],"tariff":{"value":4.2,"currency":"RUB"},"limits":{},"widgets":["favoriteHome","obsOverviewMain"]}
        body={"revision":current["revision"],"prefs":prefs}
        saved,_=req(mobile,body,mh)
        assert req(personal,headers=wh)[0]==saved
        req(personal,body,wh,409)
        req(mobile,body,wh,401);req(personal,body,mh,401)
        viewer,_=req(mobile,headers=vh)
        assert viewer["prefs"]["groups"]==[]
        req(mobile,{"revision":viewer["revision"],"prefs":prefs},vh,403)
        vp={**prefs,"groups":[{"id":"viewer-room","name":"Viewer room","keys":["wifi:a"]}]}
        own,_=req(mobile,{"revision":viewer["revision"],"prefs":vp},vh)
        assert req(mobile,headers=vh)[0]==own and req(personal,headers=wh)[0]==saved
        assert req(personal,headers=vwh)[0]==own
        assert req(personal,{"revision":own["revision"],"prefs":vp},vwh)[0]==own
        viewer_edit={**vp,"widgets":["obsOverviewMain"]}
        viewer_saved,_=req(personal,{"revision":own["revision"],"prefs":viewer_edit},vwh)
        assert viewer_saved["revision"]==own["revision"]+1
        assert req(mobile,headers=vh)[0]==viewer_saved
        req(mobile,{"revision":own["revision"],"prefs":vp},vh,409)
        assert req(personal,headers=wh)[0]==saved
        changed={**prefs,"tariff":{"value":5.3,"currency":"RUB"},"widgets":["obsOverviewMain","favoriteHome"]}
        saved2,_=req(personal,{"revision":saved["revision"],"prefs":changed},wh)
        assert req(mobile,headers=mh)[0]==saved2 and saved2["prefs"]==changed
        print("PERSONAL PREFS PASS: Web/mobile roundtrip, per-user isolation, ACL, auth audience and revision")
        dual={**changed,"tariff":{"value":None,"currency":"RUB","mode":"dual","dual":{"day_rate":4.,"night_rate":2.,"day_start":"07:00","night_start":"23:00"}}}
        two,_=req(mobile,{"revision":saved2["revision"],"prefs":dual},mh)
        assert two==req(personal,headers=wh)[0] and two["prefs"]==dual
        assert req("/api/energy/cost",headers=wh)[0]["tariff_config"]==dual["tariff"]
        assert req("/api/v1/energy/cost",headers=mh)[0]["tariff_config"]==dual["tariff"]
        invalid=json.loads(json.dumps(dual));invalid["tariff"]["dual"]["night_start"]="07:00"
        req(personal,{"revision":two["revision"],"prefs":invalid},wh,400)
        req(personal,{"revision":two["revision"],"prefs":changed},wh,409)
        single={**changed,"tariff":{**changed["tariff"],"mode":"single"}}
        req(personal,{"revision":two["revision"],"prefs":single},wh)
        print("DUAL TARIFF PREFS PASS: shared config, invalid boundary, legacy overwrite protection")

        # Evidence in the journal is not an actionable event. No production
        # equipment, alarm trigger or physical command is used by this fixture.
        with sqlite3.connect(db) as c:
            for i,(label,value) in enumerate([("wet",True),("wet",True),("dry",False),("dry",False)],1):
                meta={"diagnostic_kind":"water","operator_expected":{"event":label,"button":None},"capture_id":i,"report_count":1,"decoded":False}
                c.execute("INSERT INTO zigbee_observations(gateway_id,cid,ts,values_json,changes_json,kind) VALUES('hub_diag','wet',unixepoch(),?,?,'push_report')",(json.dumps({"101":value}),json.dumps(meta)))
        with sqlite3.connect(db) as c:
            for _ in range(110):
                c.execute("INSERT INTO zigbee_observations(gateway_id,cid,ts,values_json,changes_json,kind) VALUES('hub_diag','wet',unixepoch(),?,'{}','auto_report')",(json.dumps({"101":True}),))
        diag,_=req("/api/zigbee-observations",headers=wh)
        assert diag["push_events_verified"] is False and diag["auto_reports_enabled"] is False
        assert sum(x["kind"]=="auto_report" for x in diag["observations"])==25
        assert len(diag["candidates"])==1 and len(diag["candidates"][0]["codes"])==2
        assert all(x["decoded"] is False for x in diag["candidates"][0]["codes"])
        metrics,_=req("/api/alerts/catalog",headers=wh)
        assert not any(m.get("source") in ("zigbee:hub_diag/wet","zigbee:hub_diag/smoke") and m.get("metric") in ("alarm","smoke","water_leak","leak") for m in metrics["metrics"])
        scenarios,_=req("/api/scenario-preview/catalog",headers=wh)
        assert scenarios["mode"]=="simulation_only"
        assert all(x["verified_events"] is False for x in scenarios["sources"])
        print("ZIGBEE EVIDENCE PASS: candidates remain unverified, no alarm mapping or scenario execution")
        with sqlite3.connect(db) as c:
            c.execute("INSERT INTO zigbee_nodes(gateway_id,cid,name,category,product) VALUES('hub_diag','relay','Fixture relay','kg','LnAjU2Xj3hTvIHQ1')")
        saved,_=req("/api/scenario-preview/save",{"scenario_id":None,"name":"Simulation fixture","trigger":{"source":"hub_diag/remote","button":1,"event":"click"},"actions":[{"target":"hub_diag/relay","action":"on"}]},wh)
        body={"scenario_id":saved["id"],"button":1,"event":"click","request_id":"00000000-0000-4000-8000-000000000001"}
        first,_=req("/api/scenario-preview/test",body,wh)
        second,_=req("/api/v1/scenario-preview/test",body,mh)
        assert first==second and first["matched"] is True and first["commands_sent"]==0
        req("/api/v1/scenario-preview/test",{**body,"event":"double_click"},mh,400)
        req("/api/v1/scenario-preview/test",body,vh,403)
        with sqlite3.connect(db) as c:
            assert c.execute("SELECT count(*) FROM scenario_tests").fetchone()[0]==1
            c.execute("INSERT INTO alert_rules(name,kind,source,metric,op,threshold,hold_seconds,enabled,state) VALUES('Fixture alert','threshold','fixture','fixture','gt',0.5,0,1,'unknown')")
            c.execute("INSERT INTO alert_events(rule_id,ts,kind,message) VALUES(1,unixepoch(),'alert','Fixture alert')")
        summary,_=req("/api/alerts/summary",headers=wh)
        assert summary==req("/api/v1/alerts/summary",headers=mh)[0]
        assert summary["enabled_rules"]==1 and summary["unknown_or_pending"]==1 and summary["unread"]==1 and summary["smoke_water_verified"] is False
        req("/api/v1/alerts/summary",headers=vh,status=403)
        req("/api/alerts/summary",headers=mh,status=401)
        print("SIMULATION IDEMPOTENCY AND ALERT SUMMARY PASS")
        q="/event-feed?alert=0&compound=0&zigbee=0"
        history,_=req("/api"+q,headers=wh)
        assert history==req("/api/v1"+q,headers=mh)[0]
        assert history["physical_commands"] is False and history["alert"]["items"][0]["message"]=="Fixture alert"
        assert history["zigbee"]["more"] is True and len(history["zigbee"]["items"])==50
        assert all(e["diagnostic_only"] and not e["actionable"] for e in history["zigbee"]["items"])
        req("/api/v1"+q,headers=vh,status=403)
        req("/api"+q,headers=mh,status=401)
        req("/api/v1/event-feed?alert=-1",headers=mh,status=400)
        next_page,_=req("/api/v1/event-feed?alert=%d&compound=%d&zigbee=%d"%(history["alert"]["next"],history["compound"]["next"],history["zigbee"]["next"]),headers=mh)
        assert not next_page["alert"]["items"]
        assert next_page["zigbee"]["items"][0]["id"]>history["zigbee"]["items"][-1]["id"]
        d,_=req("/api/diagnostics",headers=wh)
        assert d["host"]["network_scope"]=="host_non_loopback_cumulative"
        assert "filesystem_available_bytes" in d["host"]
        assert d["host_history"]=={"interval_seconds":300,"retention_days":7,"points":[]}
        md,_=req("/api/v1/diagnostics",headers=mh)
        assert md["host_history"]==d["host_history"]
        req("/api/v1/diagnostics",headers=vh,status=403)

        # The same real ACL update must invalidate both authentication audiences.
        grants,_=req("/api/family-access?username=viewer_test",headers=wh)
        req("/api/family-access",{"username":"viewer_test","revision":grants["revision"],"grants":{}},wh)
        req(personal,headers=vwh,status=401)
        req(mobile,headers=vh,status=401)
        _,h=req("/api/login",{"username":"viewer_test","password":password})
        revoked_web={"Cookie":h["Set-Cookie"].split(";",1)[0]}
        v,_=req("/api/v1/auth/login",{"username":"viewer_test","password":password})
        revoked_mobile={"Authorization":"Bearer "+v["access_token"]}
        projected,_=req(personal,headers=revoked_web)
        assert req(mobile,headers=revoked_mobile)[0]==projected
        assert projected["prefs"]["groups"][0]["keys"]==[]
        for endpoint,headers in [(personal,revoked_web),(mobile,revoked_mobile)]:
            req(endpoint,{"revision":projected["revision"],"prefs":viewer_edit},headers,403)
        current_grants,_=req("/api/family-access?username=viewer_test",headers=wh)
        req("/api/family-access",{"username":"viewer_test","revision":current_grants["revision"],"grants":grants["grants"]},wh)
        req(personal,headers=revoked_web,status=401)
        req(mobile,headers=revoked_mobile,status=401)
        print("CROSS-CLIENT ACL PASS: revoke, both sessions invalidated, projection and stale writes denied")

        # Bounded load test with synthetic data, no production credentials/devices.
        import concurrent.futures,statistics
        def reads(_):
            t=time.monotonic()
            try:
                req("/api/v1"+q,headers=mh)
                return (time.monotonic()-t)*1000,True
            except AssertionError as ex:
                if ex.args[0][1]!=429:raise
                return (time.monotonic()-t)*1000,False
        with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
            load=list(pool.map(reads,range(160)))
        ok=[ms for ms,success in load if success]
        assert ok and len(load)==160
        print("EVENT FEED PASS; isolated 160-request burst",json.dumps({"ok":len(ok),"rate_limited":160-len(ok),"median_ms":round(statistics.median(ok),2),"p95_ms":round(sorted(ok)[int(.95*(len(ok)-1))],2)}))



        # Abrupt process death, not a physical power interruption. No live
        # service is touched. Retained events remain, old bearer is invalid.
        proc.kill()
        proc.wait(timeout=5)
        proc=subprocess.Popen([binary,"serve-preview",db,str(port),cert,key],env=env,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE,text=True)
        for _ in range(100):
            if proc.poll() is not None:raise RuntimeError(proc.stderr.read())
            try:
                req("/api/health");break
            except OSError:time.sleep(.1)
        else:raise RuntimeError("preview restart not ready")
        req("/api/v1"+q,headers=mh,status=401)
        auth,_=req("/api/v1/auth/login",{"username":"admin","password":password})
        fresh={"Authorization":"Bearer "+auth["access_token"]}
        recovered,_=req("/api/v1"+q,headers=fresh)
        assert recovered==history
        repeated,_=req("/api/v1/scenario-preview/test",body,fresh)
        assert repeated==first
        with sqlite3.connect(db) as c:
            assert c.execute("SELECT count(*) FROM scenario_tests").fetchone()[0]==1
            assert c.execute("PRAGMA quick_check(1)").fetchone()[0]=="ok"
        print("PROCESS RESTART PASS: event history, idempotency, SQLite and session revocation")
        # Mobile registration is create-only; scan in isolated preview is disabled.
        add={"id":"android_fixture","name":"Android fixture","address":"192.0.2.100","version":"3.5","local_key":""}
        req("/api/v1/devices/scan",{},fresh,403)
        req("/api/v1/devices/add",{**add,"address":"127.0.0.1"},fresh,400)
        req("/api/v1/devices/add",add,fresh)
        req("/api/v1/devices/add",add,fresh,409)
        req("/api/v1/devices/add",{**add,"id":"another_fixture"},fresh,409)
        req("/api/v1/devices/add",add,{"Cookie":wh["Cookie"]},401)
        with sqlite3.connect(db) as c:
            assert c.execute("SELECT name,protocol,local_key,category FROM devices WHERE id='android_fixture'").fetchone()==("Android fixture","wifi",None,None)
        v,_=req("/api/v1/auth/login",{"username":"viewer_test","password":password})
        viewer={"Authorization":"Bearer "+v["access_token"]}
        req("/api/v1/devices/add",{**add,"id":"viewer_fixture","address":"192.0.2.101"},viewer,403)
        req("/api/v1/devices/scan",{},viewer,403)
        print("MOBILE REGISTRY PASS: create-only, network allowlist, auth audience, viewer denied")
        req("/api/v1/zigbee/refresh",{"gateway_id":"hub_diag"},fresh,403)
        req("/api/v1/zigbee/refresh",{"gateway_id":"hub_diag"},viewer,403)
        req("/api/v1/zigbee/refresh",{"gateway_id":"hub_diag"},wh,401)
        req("/api/v1/zigbee/refresh",{"gateway_id":"../invalid"},fresh,400)

        qbody={"request_id":"00000000-0000-4000-8000-000000000099","scenario_id":body["scenario_id"],"button":1,"event":"click"}
        job,_=req("/api/v1/event-queue",qbody,fresh)
        assert job["state"]=="pending" and job["commands_sent"]==0
        reused,_=req("/api/v1/event-queue",qbody,fresh)
        assert reused["id"]==job["id"] and reused["reused"] is True
        req("/api/v1/event-queue",{**qbody,"button":2},fresh,400)
        # Reusing a direct simulation UUID cannot create queued work, even
        # across a Core restart; a queue UUID cannot create an extra audit.
        req("/api/v1/event-queue",body,fresh,400)
        req("/api/v1/scenario-preview/test",qbody,fresh,400)
        with sqlite3.connect(db) as c:
            assert c.execute("SELECT count(*) FROM scenario_tests").fetchone()[0]==1

        req("/api/v1/event-queue",qbody,viewer,403)
        req("/api/v1/event-queue",headers=viewer,status=403)
        req("/api/event-queue",headers=fresh,status=401)
        queued,_=req("/api/v1/event-queue",headers=fresh)
        assert queued["pending"]==1 and queued["items"][0]["id"]==job["id"]
        with sqlite3.connect(db) as c:
            assert c.execute("SELECT count(*) FROM event_work_queue").fetchone()[0]==1
        print("EVENT QUEUE API PASS: durable insertion, duplicate, cross-mode key conflict, ACL")
        req("/api/v1/esphome/discover",{},fresh,403)
        req("/api/v1/esphome/discover",{},viewer,403)
        req("/api/v1/esphome/add",{"address":"192.0.2.100","port":6053,"key":""},fresh,403)
        req("/api/v1/esphome/add",{"address":"192.0.2.100","port":6053,"key":""},viewer,403)



    finally:
        if proc.poll() is None:
            proc.terminate()
            proc.wait(timeout=5)
