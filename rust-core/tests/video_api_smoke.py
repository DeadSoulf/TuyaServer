"""Bounded HTTPS video API smoke with synthetic loopback HTTP + WebSocket upstream.
No real cameras, disks, credentials or external network calls.
"""
import base64,hashlib,http.server,json,os,pathlib,socket,sqlite3,ssl,struct,subprocess,sys,tempfile,threading,time,urllib.error,urllib.request

binary,ui=map(lambda p:pathlib.Path(p).resolve(),sys.argv[1:3])
camera="fixture_cam"
now=int(time.time())-60
segment=b"\x00\x00\x00\x18ftyp"+b"0"*1016
sub_segment=b"\x00\x00\x00\x18ftyp"+b"1"*1016
def box(kind,data):
    return struct.pack("!I",8+len(data))+kind+data
clip=box(b"ftyp",b"isom0000")+box(b"moov",b"x")+box(b"mdat",b"x")
class Fixture(http.server.BaseHTTPRequestHandler):
    protocol_version="HTTP/1.1"
    def reply(self,code,body,content_type="application/json",headers=None):
        self.send_response(code);self.send_header("Content-Type",content_type);self.send_header("Content-Length",str(len(body)))
        for k,v in (headers or {}).items():self.send_header(k,v)
        self.end_headers();self.wfile.write(body)
    def do_GET(self):
        if self.path.startswith(f"/api/{camera}/recordings?"):
            self.reply(200,json.dumps([{"start_time":now,"end_time":now+10,"motion":3,"path":"/secret"}]).encode())
        elif self.path==f"/api/{camera}/start/{now}/end/{now+10}/clip.mp4":
            self.reply(200,clip,"video/mp4")
        elif self.path==f"/api/{camera}/start/{now}/end/{now+11}/clip.mp4":
            self.reply(200,clip[:-1],"video/mp4")
        elif self.path==f"/api/{camera}/start/{now}/end/{now+12}/clip.mp4":
            self.reply(302,b"",headers={"Location":"http://127.0.0.1:1/"})
        elif self.path.startswith("/recordings/") and self.path.endswith(f"/{camera}/{time.strftime('%M.%S',time.gmtime(now))}.mp4"):
            if self.headers.get("Range")=="bytes=0-99":
                self.reply(206,segment[:100],"video/mp4",{"Content-Range":f"bytes 0-99/{len(segment)}"})
            else:self.reply(200,segment,"video/mp4")
        elif self.path in (f"/live/mse/api/ws?src={camera}",f"/live/mse/api/ws?src={camera}_sub") and self.headers.get("Upgrade","").lower()=="websocket":
            key=self.headers["Sec-WebSocket-Key"]
            accept=base64.b64encode(hashlib.sha1((key+"258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
            self.send_response(101);self.send_header("Upgrade","websocket");self.send_header("Connection","Upgrade");self.send_header("Sec-WebSocket-Accept",accept);self.end_headers()
            self.connection.settimeout(5);opcode,data=read_frame(self.rfile);assert opcode==1
            assert json.loads(data)["type"]=="mse"
            self.wfile.write(frame(1,b'{"type":"mse","value":"video/mp4; codecs=\\"avc1.640029\\""}'))
            self.wfile.write(frame(2,sub_segment if self.path.endswith("_sub") else segment));self.wfile.flush()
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
            c.execute("CREATE TABLE camera_registry(id TEXT PRIMARY KEY,enabled INTEGER NOT NULL,archived INTEGER NOT NULL,sub_path TEXT NOT NULL)")
            c.execute("INSERT INTO camera_registry VALUES(?,1,0,?)",(camera,"/fixture-sub"))
        cert=p/"cert.pem";key=p/"key.pem"
        subprocess.run(["openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=localhost","-addext","subjectAltName=IP:127.0.0.1","-keyout",str(key),"-out",str(cert)],check=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        with socket.socket() as s:s.bind(("127.0.0.1",0));port=s.getsockname()[1]
        url=f"https://127.0.0.1:{port}";ctx=ssl.create_default_context(cafile=str(cert))
        env={"PATH":"/usr/bin:/bin","TUYA_RUST_PRODUCTION":"1","TUYA_RUST_COMBINED":"1","TUYA_RUST_COMBINED_WRITE":"1","TUYA_PREVIEW_ADMIN_WRITE":"1","TUYA_PREVIEW_WEB_UI":str(ui),"TUYA_RUST_BIND_IPV4":"127.0.0.1","TUYA_RUST_HTTPS_HOSTS":"fixture.invalid","TUYA_NETWORKS":"","TUYA_FRIGATE_PORT":str(fixture.server_port)}
        with (p/"log").open("w") as log:
            proc=subprocess.Popen([str(binary),"serve-production",str(data/"tuyaserver.sqlite3"),str(port),str(cert),str(key),str(data/"master.key"),"--exclusive"],env=env,stdout=log,stderr=log)
            def req(path,body=None,cookie=None,code=200,extra=None):
                headers=dict(extra or {})
                if cookie:headers["Cookie"]=cookie
                if body is not None:headers.update({"Content-Type":"application/json","X-Tuya-Request":"1","Origin":url})
                r=urllib.request.Request(url+path,data=json.dumps(body).encode() if body is not None else None,headers=headers)
                try:x=urllib.request.urlopen(r,context=ctx,timeout=45)
                except urllib.error.HTTPError as e:x=e
                with x:
                    raw=x.read();assert x.status==code,(path,x.status,code);return raw,x.headers
            def ws(origin,cookie,expect,stream="main"):
                with ctx.wrap_socket(socket.create_connection(("127.0.0.1",port),timeout=5),server_hostname="127.0.0.1") as s:
                    s.settimeout(10);key=base64.b64encode(os.urandom(16)).decode()
                    request=f"GET /api/video/{camera}/live?hevc=false&stream={stream} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {origin}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: {key}\r\n"
                    if cookie:request+=f"Cookie: {cookie}\r\n"
                    s.sendall((request+"\r\n").encode())
                    with s.makefile("rb") as f:
                        line=f.readline();assert line.split()[1]==str(expect).encode(),line
                        while f.readline() not in (b"\r\n",b""):pass
                        if expect==101:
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
                route=f"/api/video/{camera}/segment/{now}"
                raw,h=req(route,cookie=cookie,code=206,extra={"Range":"bytes=0-99"});assert raw==segment[:100] and h["Content-Range"].startswith("bytes 0-99/")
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
                req(f"/api/video/{camera}/compatible/{now}",code=401)
                ws("https://example.invalid",cookie,403);ws(url,None,401);ws(url,cookie,101);ws(url,cookie,101,"sub");ws(url,cookie,400,"invalid")
                with sqlite3.connect(data/"tuyaserver.sqlite3") as c:
                    c.execute("UPDATE camera_registry SET sub_path='' WHERE id=?",(camera,))
                ws(url,cookie,404,"sub");ws(url,cookie,101,"main")
                print("VIDEO API PASS: archive timeline, range, admin-only camera registry, Origin, fixed MSE handshake and binary relay")
            finally:
                proc.terminate()
                try:proc.wait(timeout=8)
                except subprocess.TimeoutExpired:proc.kill();proc.wait()
finally:
    fixture.shutdown();fixture.server_close()

