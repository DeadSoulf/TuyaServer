#!/usr/bin/env python3
"""Compare HTTPS read API only with workers disabled, on the same sanitized backup.
No cloud credentials or hardware access. Never writes the source database.
Usage: bench_read_api.py BINARY PYTHON_ROOT [CYCLES]
"""
import hashlib,json,os,pathlib,socket,sqlite3,ssl,statistics,subprocess,sys,tempfile,time,urllib.request
binary=pathlib.Path(sys.argv[1]).resolve()
prod=pathlib.Path(sys.argv[2]).resolve()
cycles=int(sys.argv[3]) if len(sys.argv)>3 else 30
assert 5<=cycles<=100
routes=("/api/devices","/api/zigbee","/api/energy/consumption")
def port():
    with socket.socket() as s:s.bind(("127.0.0.1",0));return s.getsockname()[1]
def stats(pid):
    p=pathlib.Path("/proc")/str(pid)
    fields=(p/"stat").read_text().rsplit(")",1)[1].split()
    cpu=(int(fields[11])+int(fields[12]))/os.sysconf("SC_CLK_TCK")
    status={s.split(":",1)[0]:s.split(":",1)[1].strip() for s in (p/"status").read_text().splitlines() if ":" in s}
    return cpu,int(status["VmRSS"].split()[0])/1024
with tempfile.TemporaryDirectory(prefix="tuya-bench-") as tmp:
    root=pathlib.Path(tmp);base_db=root/"backup.sqlite";password="RustBenchSyntheticOnly";salt=b"\x09"*16
    stored="scrypt-v2:"+salt.hex()+":"+hashlib.scrypt(password.encode(),salt=salt,n=32768,r=8,p=3,maxmem=64*1024*1024).hex()
    with sqlite3.connect((prod/"data/tuyaserver.sqlite3").as_uri()+"?mode=ro",uri=True) as src,sqlite3.connect(base_db) as c:
        src.backup(c)
        c.execute("UPDATE devices SET local_key=NULL")
        c.execute("DELETE FROM users")
        c.execute("DELETE FROM family_access")
        c.execute("INSERT INTO admin(id,password) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET password=excluded.password",(stored,))
        c.execute("UPDATE devices SET dps=json_remove(dps,'$.106') WHERE json_valid(dps)")
        expected=(c.execute("SELECT COUNT(*) FROM devices").fetchone()[0],c.execute("SELECT COUNT(*) FROM zigbee_nodes n JOIN devices d ON d.id=n.gateway_id WHERE d.category='wg2'").fetchone()[0])
    base_db.chmod(0o600)
    cert=root/"cert.pem";key=root/"key.pem"
    subprocess.run(["openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=localhost","-addext","subjectAltName=IP:127.0.0.1","-keyout",str(key),"-out",str(cert)],check=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    env={k:v for k,v in os.environ.items() if not k.startswith("TUYA_")}
    ctx=ssl.create_default_context(cafile=str(cert))
    for engine in ("python","rust"):
        p=port();url=f"https://127.0.0.1:{p}"
        e=env.copy()
        if engine=="python":
            data=root/"python";data.mkdir(mode=0o700)
            # SQLite backup, not file copy: committed changes may still be in WAL.
            with sqlite3.connect(base_db) as source,sqlite3.connect(data/"tuyaserver.sqlite3") as dest:source.backup(dest)
            e["TUYA_DATA_DIR"]=str(data)
            command=[str(prod/".venv/bin/python"),"-m","uvicorn","app.main:app","--host","127.0.0.1","--port",str(p),"--lifespan","off","--ssl-certfile",str(cert),"--ssl-keyfile",str(key),"--no-access-log"]
        else:
            e["TUYA_PREVIEW_WEB_UI"]=str(prod/"app/index.html")
            command=[str(binary),"serve-preview",str(base_db),str(p),str(cert),str(key)]
        proc=subprocess.Popen(command,cwd=prod,env=e,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        try:
            def get(path,data=None,cookie=None):
                h={}
                if data is not None:h.update({"Content-Type":"application/json","X-Tuya-Request":"1"})
                if cookie:h["Cookie"]=cookie
                r=urllib.request.Request(url+path,headers=h,data=json.dumps(data).encode() if data is not None else None)
                with urllib.request.urlopen(r,context=ctx,timeout=10) as response:return json.loads(response.read()),response.headers
            for _ in range(100):
                if proc.poll() is not None:raise RuntimeError(engine+" exited")
                try:get("/api/health");break
                except OSError:time.sleep(.1)
            else:raise RuntimeError("server startup failed")
            _,h=get("/api/login",{"username":"admin","password":password})
            cookie=h["Set-Cookie"].split(";",1)[0]
            a=get(routes[0],cookie=cookie)[0];z=get(routes[1],cookie=cookie)[0];get(routes[2],cookie=cookie)
            assert (len(a),len(z["nodes"]))==expected
            # Warmup excludes password hashing from measurement.
            for _ in range(3):
                for route in routes:get(route,cookie=cookie)
            before,rss0=stats(proc.pid);t0=time.monotonic();times=[]
            for _ in range(cycles):
                for route in routes:
                    t=time.monotonic();get(route,cookie=cookie);times.append((time.monotonic()-t)*1000)
            elapsed=time.monotonic()-t0;after,rss=stats(proc.pid)
            print(json.dumps({"engine":engine,"requests":len(times),"elapsed_s":round(elapsed,3),"server_cpu_s":round(after-before,3),"rss_mib":round(rss,2),"rss_before_mib":round(rss0,2),"median_ms":round(statistics.median(times),2),"p95_ms":round(sorted(times)[int(.95*(len(times)-1))],2)}),flush=True)
        finally:
            proc.terminate()
            try:proc.wait(timeout=5)
            except subprocess.TimeoutExpired:proc.kill();proc.wait()
