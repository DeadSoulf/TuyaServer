"""Bounded HTTPS video API smoke with synthetic loopback HTTP + WebSocket upstream.
No real cameras, disks, credentials or external network calls.
"""
import base64,hashlib,http.server,json,os,pathlib,socket,sqlite3,ssl,struct,subprocess,sys,tempfile,threading,time,urllib.error,urllib.request

binary,ui=map(lambda p:pathlib.Path(p).resolve(),sys.argv[1:3])
camera="fixture_cam"
other="private_cam"
now=int(time.time())-60
def synthetic_fmp4(source):
    data=subprocess.check_output(["ffmpeg","-nostdin","-hide_banner","-loglevel","error","-f","lavfi","-i",source,"-t","2","-an","-threads","1","-c:v","libx264","-preset","ultrafast","-pix_fmt","yuv420p","-g","5","-movflags","+frag_keyframe+empty_moov+default_base_moof","-f","mp4","pipe:1"],timeout=15)
    assert 100<len(data)<65536 and data[4:8]==b"ftyp"
    return data
segment=synthetic_fmp4("testsrc2=size=160x90:rate=5")
sub_segment=synthetic_fmp4("color=c=blue:size=160x90:rate=5")
assert segment!=sub_segment
def box(kind,data):
    return struct.pack("!I",8+len(data))+kind+data
clip=box(b"ftyp",b"isom0000")+box(b"moov",b"x")+box(b"mdat",b"x")
arch_segment=box(b"ftyp",b"isom0000")+box(b"moov",b"x")+box(b"mdat",b"x"*1024)
class Fixture(http.server.BaseHTTPRequestHandler):
    protocol_version="HTTP/1.1"
    archive_fault=None
    upstream_arrived=None
    upstream_release=None
    def reply(self,code,body,content_type="application/json",headers=None):
        self.send_response(code);self.send_header("Content-Type",content_type);self.send_header("Content-Length",str(len(body)))
        for k,v in (headers or {}).items():self.send_header(k,v)
        self.end_headers();self.wfile.write(body)
    def whole_archive_reply(self,body,content_type="application/json"):
        if self.archive_fault is None:
            self.reply(200,body,content_type)
        else:
            code,partial=self.archive_fault
            headers={"Content-Range":f"bytes 0-{len(body)-1}/{len(body)+1}"} if partial else None
            self.reply(code,body,content_type,headers)
    def do_GET(self):
        if self.path=="/api/version":
            self.reply(200,b"0.18.2","text/plain")
        elif self.path=="/api/stats":
            self.reply(200,json.dumps({"cameras":{camera:{"camera_fps":5},other:{"camera_fps":5}}}).encode())
        elif self.path=="/api/go2rtc/streams":
            self.reply(200,b"{}")
        elif self.path==f"/api/{camera}/latest.jpg":
            self.reply(200,b"\xff\xd8\xff\xd9","image/jpeg")
        elif self.path.startswith("/api/events?"):
            self.whole_archive_reply(json.dumps([{"camera":camera,"label":"person","start_time":now,"end_time":now+10,"data":{"top_score":0.8,"secret":"private"},"has_clip":True},{"camera":"other","label":"person","start_time":now}]).encode())
        elif self.path.startswith(f"/api/{camera}/recordings?"):
            self.whole_archive_reply(json.dumps([{"start_time":now,"end_time":now+10,"motion":3,"path":"/secret"}]).encode())
        elif self.path==f"/api/{camera}/start/{now}/end/{now+10}/clip.mp4":
            self.whole_archive_reply(clip,"video/mp4")
        elif self.path==f"/api/{camera}/start/{now}/end/{now+11}/clip.mp4":
            self.reply(200,clip[:-1],"video/mp4")
        elif self.path==f"/api/{camera}/start/{now}/end/{now+12}/clip.mp4":
            self.reply(302,b"",headers={"Location":"http://127.0.0.1:1/"})
        elif self.path.startswith("/recordings/") and self.path.endswith(f"/{camera}/{time.strftime('%M.%S',time.gmtime(now))}.mp4"):
            if self.headers.get("Range")=="bytes=0-99":
                self.reply(206,arch_segment[:100],"video/mp4",{"Content-Range":f"bytes 0-99/{len(arch_segment)}"})
            elif self.headers.get("Range")=="bytes=0-98":
                # Wrong interval with correct body length must fail closed.
                self.reply(206,arch_segment[:99],"video/mp4",{"Content-Range":f"bytes 1-99/{len(arch_segment)}"})
            elif self.headers.get("Range")=="bytes=0-97":
                self.reply(206,arch_segment[:97],"video/mp4",{"Content-Range":f"bytes 0-97/{len(arch_segment)}"})
            elif self.headers.get("Range")=="bytes=-5":
                self.reply(206,arch_segment[-5:],"video/mp4",{"Content-Range":f"bytes {len(arch_segment)-5}-{len(arch_segment)-1}/{len(arch_segment)}"})
            else:self.whole_archive_reply(arch_segment,"video/mp4")
        elif self.path in (f"/live/mse/api/ws?src={camera}",f"/live/mse/api/ws?src={camera}_sub") and self.headers.get("Upgrade","").lower()=="websocket":
            key=self.headers["Sec-WebSocket-Key"]
            accept=base64.b64encode(hashlib.sha1((key+"258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
            self.send_response(101);self.send_header("Upgrade","websocket");self.send_header("Connection","Upgrade");self.send_header("Sec-WebSocket-Accept",accept);self.end_headers()
            self.connection.settimeout(5);opcode,data=read_frame(self.rfile);assert opcode==1
            assert json.loads(data)["type"]=="mse"
            if self.upstream_arrived is not None:
                self.upstream_arrived.set()
                assert self.upstream_release.wait(8), "release not signalled"
            self.wfile.write(frame(1,b'{"type":"mse","value":"video/mp4; codecs=\\"avc1.640029\\""}'))
            self.wfile.write(frame(2,sub_segment if self.path.endswith("_sub") else segment));self.wfile.write(frame(8,b"\x03\xe8"));self.wfile.flush()
            self.close_connection=True
        else:self.reply(404,b"{}")
    def log_message(self,*args):pass
def read_frame(f):
    a,b=f.read(2);n=b&127
    if n==126:n=struct.unpack("!H",f.read(2))[0]
    elif n==127:n=struct.unpack("!Q",f.read(8))[0]
    assert n<=4*1024*1024
    mask=f.read(4) if b&128 else None;payload=f.read(n);assert len(payload)==n
    return a&15,bytes(x^mask[i%4] for i,x in enumerate(payload)) if mask else payload
def frame(opcode,body):
    n=len(body)
    return bytes([0x80|opcode,n])+body if n<126 else bytes([0x80|opcode,126])+struct.pack("!H",n)+body
fixture=http.server.ThreadingHTTPServer(("127.0.0.1",0),Fixture)
threading.Thread(target=fixture.serve_forever,daemon=True).start()
try:
    with tempfile.TemporaryDirectory(prefix="tuya-video-smoke-") as td:
        p=pathlib.Path(td);data=p/"data";data.mkdir(mode=0o700)
        password=subprocess.check_output([str(binary),"init",str(data)],text=True).strip()
        with sqlite3.connect(data/"tuyaserver.sqlite3") as c:
            c.execute("CREATE TABLE camera_registry(id TEXT PRIMARY KEY,revision INTEGER NOT NULL,name TEXT NOT NULL,address TEXT NOT NULL,port INTEGER NOT NULL,main_path TEXT NOT NULL,sub_path TEXT NOT NULL,secret BLOB NOT NULL,enabled INTEGER NOT NULL,mode TEXT NOT NULL,days INTEGER NOT NULL,archived INTEGER NOT NULL,saved_revision INTEGER NOT NULL)")
            for cid in (camera,other):
                c.execute("INSERT INTO camera_registry VALUES(?,1,?,'192.0.2.1',554,'/fixture','/fixture-sub',X'00',1,'continuous',30,0,1)",(cid,cid))
            c.execute("INSERT INTO users(username,role,enabled,password,revision) SELECT 'video_viewer','viewer',1,password,1 FROM admin")
        cert=p/"cert.pem";key=p/"key.pem"
        subprocess.run(["openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=localhost","-addext","subjectAltName=IP:127.0.0.1","-keyout",str(key),"-out",str(cert)],check=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        with socket.socket() as s:s.bind(("127.0.0.1",0));port=s.getsockname()[1]
        url=f"https://127.0.0.1:{port}";ctx=ssl.create_default_context(cafile=str(cert))
        env={"PATH":"/usr/bin:/bin","TUYA_RUST_PRODUCTION":"1","TUYA_RUST_COMBINED":"1","TUYA_RUST_COMBINED_WRITE":"1","TUYA_PREVIEW_ADMIN_WRITE":"1","TUYA_PREVIEW_WEB_UI":str(ui),"TUYA_RUST_BIND_IPV4":"127.0.0.1","TUYA_RUST_HTTPS_HOSTS":"fixture.invalid","TUYA_NETWORKS":"","TUYA_FRIGATE_PORT":str(fixture.server_port)}
        with (p/"log").open("w") as log:
            proc=subprocess.Popen([str(binary),"serve-production",str(data/"tuyaserver.sqlite3"),str(port),str(cert),str(key),str(data/"master.key"),"--exclusive"],env=env,stdout=log,stderr=log)
            def req(path,body=None,cookie=None,code=200,extra=None,marker=True):
                headers=dict(extra or {})
                if cookie:headers["Cookie"]=cookie
                if body is not None:headers.update({"Content-Type":"application/json","X-Tuya-Request":"1","Origin":url})
                if not marker:headers.pop("X-Tuya-Request",None)
                r=urllib.request.Request(url+path,data=json.dumps(body).encode() if body is not None else None,headers=headers)
                try:x=urllib.request.urlopen(r,context=ctx,timeout=45)
                except urllib.error.HTTPError as e:x=e
                with x:
                    raw=x.read();assert x.status==code,(path,x.status,code);return raw,x.headers
            def ws(origin,cookie,expect,stream="main",before_media=None):
                with ctx.wrap_socket(socket.create_connection(("127.0.0.1",port),timeout=5),server_hostname="127.0.0.1") as s:
                    s.settimeout(10);key=base64.b64encode(os.urandom(16)).decode()
                    request=f"GET /api/video/{camera}/live?hevc=false&stream={stream} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {origin}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: {key}\r\n"
                    if cookie:request+=f"Cookie: {cookie}\r\n"
                    s.sendall((request+"\r\n").encode())
                    with s.makefile("rb") as f:
                        line=f.readline();assert line.split()[1]==str(expect).encode(),line
                        while f.readline() not in (b"\r\n",b""):pass
                        if expect==101:
                            if before_media is not None:
                                before_media()
                                # The close may precede the negotiation message or
                                # follow it, but no binary media may be disclosed.
                                while True:
                                    first=f.peek(1)
                                    if not first:break
                                    op,d=read_frame(f)
                                    assert op!=2,"revoked Web session received media"
                                    if op==8:break
                                return
                            op,d=read_frame(f);assert op==1 and json.loads(d)["type"]=="mse"
                            op,d=read_frame(f);assert op==2 and d==(sub_segment if stream=="sub" else segment)
            try:
                for _ in range(60):
                    try:req("/api/health");break
                    except OSError:time.sleep(.25)
                else:raise RuntimeError("video fixture did not start")
                q=f"/api/video/{camera}/recordings?after={now-30}&before={now+30}"
                req(q,code=401)
                cookie=req("/api/login",{"username":"admin","password":password})[1]["Set-Cookie"].split(";",1)[0]
                raw,h=req(q,cookie=cookie);d=json.loads(raw);assert d["segments"]==[{"start":float(now),"end":float(now+10),"file":now,"motion":True}];assert b"secret" not in raw
                req(q.replace(camera,"unknown_cam"),cookie=cookie,code=404)
                mq=q.replace("/api/video/","/api/v1/video/")
                req(mq,code=401);req(mq,cookie=cookie,code=401)
                mobile=json.loads(req("/api/v1/auth/login",{"username":"admin","password":password})[0])["access_token"]
                bearer={"Authorization":"Bearer "+mobile}
                assert json.loads(req(mq,extra=bearer)[0])==d
                req(q,extra=bearer,code=401)
                viewer=json.loads(req("/api/v1/auth/login",{"username":"video_viewer","password":password})[0])["access_token"]
                vh={"Authorization":"Bearer "+viewer}
                req(mq,extra=vh,code=403);req(f"/api/v1/video/{camera}/segment/{now}",extra=vh,code=403);req(f"/api/v1/video/{camera}/live?stream=main",extra=vh,code=403)
                req(mq.replace(camera,"unknown_cam"),extra=bearer,code=404)
                assert req(f"/api/v1/video/{camera}/segment/{now}",extra=bearer)[0]==arch_segment
                assert req(f"/api/v1/video/{camera}/export?after={now}&before={now+10}",extra=bearer)[0]==clip
                req(f"/api/v1/video/{camera}/live?stream=main",code=401)
                req(f"/api/v1/video/{camera}/live?stream=main",cookie=cookie,code=401)
                raw,h=req(f"/api/v1/video/{camera}/live?stream=main",extra=bearer);assert raw==segment and h["Content-Type"]=="video/mp4"
                subprocess.run(["ffmpeg","-nostdin","-v","error","-i","pipe:0","-f","null","-"],input=raw,check=True,timeout=10)
                req(f"/api/v1/video/{camera}/live?stream=main",extra={**bearer,"Range":"bytes=10-"},code=416)
                live_clip=f"/api/v1/video/{camera}/live-clip?stream="
                req(live_clip+"main",cookie=cookie,code=401);req(live_clip+"main",extra=vh,code=403)
                for stream,expected in [("main",segment),("sub",sub_segment)]:
                    raw,h=req(live_clip+stream,extra=bearer);assert raw==expected and len(raw)<=4*1024*1024 and h["Content-Type"]=="video/mp4"
                    subprocess.run(["ffmpeg","-nostdin","-v","error","-i","pipe:0","-f","null","-"],input=raw,check=True,timeout=10)

                for path,kwargs in [(q.replace("/recordings?","/events?"),{"cookie":cookie}),(mq.replace("/recordings?","/events?"),{"extra":bearer})]:
                    events=json.loads(req(path,**kwargs)[0]);assert len(events["events"])==1 and events["events"][0]["label"]=="person";assert "private" not in str(events)
                req("/api/cameras/ptz",{"id":camera,"revision":1,"onvif_port":80,"username":"fixture","password":"fixture","direction":"left","confirmed":True},cookie=cookie,code=403)

                route=f"/api/video/{camera}/segment/{now}"
                raw,h=req(route,cookie=cookie,code=206,extra={"Range":"bytes=0-99"});assert raw==arch_segment[:100] and h["Content-Range"].startswith("bytes 0-99/")
                raw,h=req(route,cookie=cookie,code=206,extra={"Range":"bytes=-5"});assert raw==arch_segment[-5:]
                req(route,cookie=cookie,code=502,extra={"Range":"bytes=0-98"})
                req(route,cookie=cookie,code=502,extra={"Range":"bytes=0-97"})
                req(route,cookie=cookie,code=400,extra={"Range":"bytes=-0"})
                req(route,cookie=cookie,code=400,extra={"Range":"bytes=1-2,3-4"})
                req(route,code=401)
                export=f"/api/video/{camera}/export?after={now}&before="
                req(export+str(now+10),code=401)
                raw,h=req(export+str(now+10),cookie=cookie);assert raw==clip and h["Content-Disposition"]==f'attachment; filename="{camera}-{now}-{now+10}.mp4"'
                assert h["Cache-Control"]=="no-store"
                req(export+str(now+11),cookie=cookie,code=502)
                req(export+str(now+12),cookie=cookie,code=502)
                req(export+str(now+61),cookie=cookie,code=400)
                req(export.replace(camera,"unknown_cam")+str(now+10),cookie=cookie,code=404)
                # An archive fault with a syntactically valid body must never
                # be projected as full-success metadata or media bytes.
                archive_routes=[
                    (q,{"cookie":cookie}),(mq,{"extra":bearer}),
                    (q.replace("/recordings?","/events?"),{"cookie":cookie}),
                    (mq.replace("/recordings?","/events?"),{"extra":bearer}),
                    (export+str(now+10),{"cookie":cookie}),
                    (export.replace("/api/video/","/api/v1/video/")+str(now+10),{"extra":bearer}),
                    (route,{"cookie":cookie}),
                    (route.replace("/api/video/","/api/v1/video/"),{"extra":bearer}),
                    (f"/api/video/{camera}/compatible/{now}",{"cookie":cookie}),
                ]
                try:
                    for fault in [(206,True),(200,True),(203,False)]:
                        Fixture.archive_fault=fault
                        for path,kwargs in archive_routes: req(path,code=502,**kwargs)
                finally:
                    Fixture.archive_fault=None
                # Ordinary full aliases and legitimate byte ranges still work.
                assert json.loads(req(q,cookie=cookie)[0])==d
                assert req(route,cookie=cookie,extra={"Range":"bytes=0-99"},code=206)[0]==arch_segment[:100]
                req(f"/api/video/{camera}/compatible/{now}",code=401)
                ws("https://example.invalid",cookie,403);ws(url,None,401);ws(url,cookie,101);ws(url,cookie,101,"sub");ws(url,cookie,400,"invalid")
                with sqlite3.connect(data/"tuyaserver.sqlite3") as c:
                    c.execute("UPDATE camera_registry SET sub_path='' WHERE id=?",(camera,))
                ws(url,cookie,404,"sub");ws(url,cookie,101,"main")
                # A new viewer starts with no cameras; six characters are accepted.
                new_user={"username":"camera_guest","role":"viewer","enabled":True,"password":"aB7xQ2","create":True}
                req("/api/users",dict(new_user,password="short"),cookie=cookie,code=400)
                req("/api/users",dict(new_user,role="admin"),cookie=cookie,code=400)
                req("/api/v1/users",code=401)
                req("/api/v1/users",cookie=cookie,code=401)
                req("/api/v1/users",extra=vh,code=403)
                req("/api/v1/users",new_user,cookie=cookie,code=401)
                req("/api/v1/users",new_user,extra=vh,code=403)
                req("/api/v1/users",new_user,extra=bearer,code=403,marker=False)
                req("/api/v1/users",new_user,extra=bearer)
                req("/api/v1/users",new_user,extra=bearer,code=409)
                users=json.loads(req("/api/v1/users",extra=bearer)[0])["users"]
                assert any(row["username"]==new_user["username"] and row["enabled"] for row in users)
                assert all("password" not in row for row in users)
                def guest():
                    return {"Authorization":"Bearer "+json.loads(req("/api/v1/auth/login",{"username":new_user["username"],"password":new_user["password"]})[0])["access_token"]}
                def guest_cookie():
                    return req("/api/login",{"username":new_user["username"],"password":new_user["password"]})[1]["Set-Cookie"].split(";",1)[0]
                vh=guest()
                assert json.loads(req("/api/v1/cameras",extra=vh)[0])["cameras"]==[]
                req(mq,extra=vh,code=403)
                family_path="/api/family-access?username="+new_user["username"]
                family=json.loads(req(family_path,cookie=cookie)[0])
                assert {row["source"] for row in family["devices"] if row["source"].startswith("camera:")}=={"camera:"+camera,"camera:"+other}
                grant={"username":new_user["username"],"revision":family["revision"],"grants":{"camera:"+camera:"view"}}
                req("/api/family-access",dict(grant,grants={"camera:"+camera:"control"}),cookie=cookie,code=400)
                req("/api/family-access",dict(grant,grants={"camera:nonexistent":"view"}),cookie=cookie,code=400)
                mobile_family_path=family_path.replace("/api/","/api/v1/")
                assert json.loads(req(mobile_family_path,extra=bearer)[0])==family
                req(mobile_family_path,extra=vh,code=403)
                req("/api/v1/family-access",grant,cookie=cookie,code=401)
                req("/api/v1/family-access",grant,extra=vh,code=403)
                req("/api/v1/family-access",grant,extra=bearer,code=403,marker=False)
                req("/api/v1/family-access",dict(grant,grants={"camera:"+camera:"control"}),extra=bearer,code=400)
                req("/api/v1/family-access",dict(grant,grants={"camera:nonexistent":"view"}),extra=bearer,code=400)
                req("/api/v1/family-access",grant,extra=bearer)
                req("/api/v1/family-access",grant,extra=bearer,code=409)
                assert json.loads(req(mobile_family_path,extra=bearer)[0])["grants"]==grant["grants"]
                req(mq,extra=vh,code=401)
                vh=guest();vc=guest_cookie()
                for prefix,kwargs in [("/api",{"cookie":vc}),("/api/v1",{"extra":vh})]:
                    cameras=json.loads(req(prefix+"/cameras",**kwargs)[0])
                    assert [r["id"] for r in cameras["cameras"]]==[camera] and not cameras["ptz_control_enabled"]
                    assert set(cameras["cameras"][0])=={"id","name","enabled","archived","has_substream"}
                    stats=json.loads(req(prefix+"/frigate/status",**kwargs)[0])
                    assert [r["id"] for r in stats["cameras"]]==[camera]
                    assert json.loads(req(prefix+f"/video/{camera}/recordings?after={now-30}&before={now+30}",**kwargs)[0])==d
                    for endpoint in [f"/video/{other}/recordings?after={now-30}&before={now+30}",f"/video/{other}/events?after={now-30}&before={now+30}",f"/video/{other}/segment/{now}",f"/frigate/cameras/{other}/frame"]:
                        req(prefix+endpoint,code=403,**kwargs)
                    req(prefix+f"/video/{camera}/segment/{now}",**kwargs)
                ws(url,vc,101)
                assert req(f"/api/v1/video/{camera}/live?stream=main",extra=vh)[0]==segment
                req(f"/api/v1/video/{other}/live?stream=main",extra=vh,code=403)
                req(f"/api/v1/video/{other}/live-clip?stream=main",extra=vh,code=403)
                req("/api/cameras/ptz",{"id":camera,"revision":1,"onvif_port":80,"username":"fixture","password":"fixture","direction":"left","confirmed":True},cookie=vc,code=403)
                # Revoke the fixture Web session while its upstream
                # subscription is paused, before the first frame arrives.
                Fixture.upstream_arrived=threading.Event()
                Fixture.upstream_release=threading.Event()
                def revoke_pending():
                    try:
                        assert Fixture.upstream_arrived.wait(5)
                        req("/api/logout",{},cookie=vc)
                    finally:Fixture.upstream_release.set()
                try:ws(url,vc,101,before_media=revoke_pending)
                finally:
                    Fixture.upstream_release.set()
                    Fixture.upstream_arrived=None;Fixture.upstream_release=None
                family=json.loads(req(mobile_family_path,extra=bearer)[0])
                both={"camera:"+camera:"view","camera:"+other:"view"}
                req("/api/v1/family-access",dict(grant,revision=family["revision"],grants=both),extra=bearer)
                req(mq,extra=vh,code=401);req(q,cookie=vc,code=401)
                vh=guest()
                assert {r["id"] for r in json.loads(req("/api/v1/cameras",extra=vh)[0])["cameras"]}=={camera,other}
                family=json.loads(req(mobile_family_path,extra=bearer)[0])
                req("/api/family-access",dict(grant,revision=family["revision"],grants={}),cookie=cookie)
                req(mq,extra=vh,code=401);req(q,cookie=vc,code=401)
                req(mq,extra=guest(),code=403)
                print("VIDEO ACL PASS: six-character viewer, default deny, per-camera catalog/status/live/archive, privilege and revocation")
                print("VIDEO API PASS: Web/mobile audiences and roles, archive/MP4/events, disabled PTZ, Origin, live fMP4 relay and synthetic decode")
            finally:
                proc.terminate()
                try:proc.wait(timeout=8)
                except subprocess.TimeoutExpired:proc.kill();proc.wait()
finally:
    fixture.shutdown();fixture.server_close()

