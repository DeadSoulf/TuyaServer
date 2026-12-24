#!/usr/bin/env python3
"""Isolated Web/mobile Yandex placement regression. Requires cryptography. Uses synthetic data only."""
import json, os, pathlib, socket, sqlite3, ssl, subprocess, sys, tempfile, time, urllib.error, urllib.request

binary, ui = (pathlib.Path(v).resolve() for v in sys.argv[1:3])
with tempfile.TemporaryDirectory(prefix="tuya-rooms-ci-") as tmp:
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
    from cryptography.fernet import Fernet
    secret=Fernet.generate_key()
    vault=root/'vault';vault.write_bytes(secret);vault.chmod(0o600)
    cache=root/'cloud'
    def sync(name):
        cache.write_bytes(Fernet(secret).encrypt(json.dumps(dict(devices=[dict(id='sample',name=name,room='Origin',type='sensor',values=[dict(instance='temperature',value=22)])])).encode()))
        cache.chmod(0o600)
    sync('Original')
    with sqlite3.connect(db) as c:c.execute("insert into yandex_visible(cloud_id) values('sample')")
    env.update(TUYA_PREVIEW_VAULT=str(vault),TUYA_PREVIEW_YANDEX_CACHE=str(cache))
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

        def addplan(name):
            room=dict(id='bedroom',name='Спальня',kind='room',x=20,y=10,w=240,h=200,angle=0,fov=90,range=100,device='',room='')
            return req('/api/site-plans/save',dict(name=name,revision=0,objects=[room]),wh)[0]['id']
        x,y=addplan('Дом 1'),addplan('Дом 2')
        src='yandex:sample'
        b=dict(source=src,alias='Климат',location='',placement=dict(plan=x,revision=1,room='bedroom'))
        def getplan(i):return req('/api/v1/site-plans/'+str(i),headers=mh)[0]
        def device():return next(d for d in req('/api/v1/devices',headers=mh)[0]['devices'] if d['id']==src)
        req('/api/v1/device-label',b,vh,403)
        req('/api/v1/device-label',dict(b,source='yandex:unknown'),mh,400)
        req('/api/device-labels',b,wh)
        assert getplan(x)['objects'][-1]['device']==src
        sync('Renamed')
        assert device()['name']=='Климат' and device()['location']=='Спальня' and device()['metrics'][0]['value']==22
        req('/api/v1/device-label',dict(b,alias='bad'),mh,400)
        assert device()['name']=='Климат'
        b['placement']['plan']=y
        req('/api/v1/device-label',b,mh)
        assert len(getplan(x)['objects'])==1 and len(getplan(y)['objects'])==2
        req('/api/device-labels',dict(b,alias='',placement=dict(plan=0,revision=0,room='')),wh)
        assert device()['name']=='Renamed' and device()['location']=='Origin' and len(getplan(y)['objects'])==1
        print('PASS Yandex Web/mobile placement, ACL, resync, stale revision, move, reset')
    finally:
        proc.terminate();proc.wait(timeout=5)
