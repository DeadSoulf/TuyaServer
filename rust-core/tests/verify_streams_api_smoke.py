#!/usr/bin/env python3
"""Run inside an isolated user/network namespace. Only synthetic fixtures."""
import base64,http.server,json,os,pathlib,socket,sqlite3,ssl,subprocess,sys,tempfile,threading,time,urllib.error,urllib.request
binary,ui=map(lambda x:pathlib.Path(x).resolve(),sys.argv[1:3])
if os.environ.get("TS_VERIFY_TEST_NAMESPACE")!="1":
    parent=os.readlink("/proc/self/ns/net")
    env=os.environ.copy();env["TS_VERIFY_TEST_NAMESPACE"]="1";env["TS_VERIFY_PARENT_NS"]=parent
    if subprocess.run(["/usr/bin/unshare","-Urn","true"],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL).returncode:
        if "--skip-if-unavailable" in sys.argv:
            print("SKIP: isolated API namespace unavailable")
            sys.exit(0)
        raise RuntimeError("namespace unavailable")
    subprocess.run(["/usr/bin/unshare","-Urn",sys.executable,str(pathlib.Path(__file__).resolve()),str(binary),str(ui)],env=env,check=True)
    sys.exit(0)
assert os.readlink("/proc/self/ns/net")!=os.environ.get("TS_VERIFY_PARENT_NS")
subprocess.run(["/usr/sbin/ip","link","set","lo","up"],check=True)
subprocess.run(["/usr/sbin/ip","addr","add","192.168.100.10/32","dev","lo"],check=True)
flv=subprocess.check_output(["/usr/bin/ffmpeg","-nostdin","-loglevel","error","-f","lavfi","-i","testsrc2=size=160x120:rate=5","-c:v","libx264","-preset","ultrafast","-threads","1","-an","-t","2","-f","flv","pipe:1"])
class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path!="/fixture":
            self.send_error(404);return
        if self.headers.get("Authorization")!="Basic "+base64.b64encode(b"synthetic:fixture").decode():
            self.send_response(401);self.send_header("WWW-Authenticate",'Basic realm="fixture"');self.end_headers();return
        self.send_response(200);self.send_header("Content-Type","video/x-flv");self.send_header("Content-Length",str(len(flv)));self.end_headers();self.wfile.write(flv)
    def log_message(self,*args):pass
fixture=http.server.ThreadingHTTPServer(("192.168.100.10",0),Fixture)
threading.Thread(target=fixture.serve_forever,daemon=True).start()
try:
    with tempfile.TemporaryDirectory(prefix="verify-streams-api-") as directory:
        root=pathlib.Path(directory);data=root/"data";data.mkdir(mode=0o700)
        password=subprocess.check_output([str(binary),"init",str(data)],text=True).strip()
        cert=root/"cert.pem";key=root/"key.pem"
        subprocess.run(["openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=localhost","-addext","subjectAltName=IP:127.0.0.1","-keyout",str(key),"-out",str(cert)],check=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        with socket.socket() as s:s.bind(("127.0.0.1",0));port=s.getsockname()[1]
        url=f"https://127.0.0.1:{port}";ctx=ssl.create_default_context(cafile=str(cert))
        env={"PATH":"/usr/bin:/bin","TUYA_RUST_PRODUCTION":"1","TUYA_RUST_COMBINED":"1","TUYA_RUST_COMBINED_WRITE":"1","TUYA_PREVIEW_ADMIN_WRITE":"1","TUYA_PREVIEW_WEB_UI":str(ui),"TUYA_RUST_BIND_IPV4":"127.0.0.1","TUYA_RUST_HTTPS_HOSTS":"fixture.invalid","TUYA_NETWORKS":"192.168.100.0/24"}
        with (root/"log").open("w") as log:
            proc=subprocess.Popen([str(binary),"serve-production",str(data/"tuyaserver.sqlite3"),str(port),str(cert),str(key),str(data/"master.key"),"--exclusive"],env=env,stdout=log,stderr=log)
            def req(path,body=None,cookie=None,status=200,token=None,csrf=True):
                headers={}
                if cookie:headers["Cookie"]=cookie
                if token:headers["Authorization"]="Bearer "+token
                if body is not None:
                    headers.update({"Content-Type":"application/json","Origin":url})
                    if csrf:headers["X-Tuya-Request"]="1"
                request=urllib.request.Request(url+path,data=json.dumps(body).encode() if body is not None else None,headers=headers)
                try:r=urllib.request.urlopen(request,context=ctx,timeout=40)
                except urllib.error.HTTPError as e:r=e
                with r:
                    raw=r.read();assert r.status==status,(path,r.status,status)
                    return json.loads(raw),r.headers
            try:
                for _ in range(60):
                    try:
                        if req("/api/health")[0]["status"]=="ok":break
                    except OSError:time.sleep(.3)
                else:raise RuntimeError("candidate unavailable")
                cookie=req("/api/login",{"username":"admin","password":password})[1]["Set-Cookie"].split(";",1)[0]
                mobile=req("/api/v1/auth/login",{"username":"admin","password":password})[0]["access_token"]
                body={"id":"","revision":0,"address":"192.168.100.10","port":fixture.server_port,"transport":"http_flv","main_path":"/fixture","sub_path":"/missing","username":"synthetic","password":"fixture"}
                result=req("/api/cameras/verify-streams",dict(body,preview=True),cookie)[0]
                assert result["read_only"] and not result["saved"],result
                assert result["main"]["state"]=="verified",result["main"]["state"]
                assert result["sub"]["state"]=="path_not_found",result["sub"]["state"]
                assert result["main"]["frames"]==2 and result["main"]["codec"]=="H264"
                bmp=base64.b64decode(result["main"]["preview_bmp"],validate=True)
                assert len(bmp)==54+320*180*3 and bmp[:2]==b"BM"
                assert int.from_bytes(bmp[18:22],"little",signed=True)==320
                assert int.from_bytes(bmp[22:26],"little",signed=True)==-180
                assert "preview_bmp" not in result["sub"]
                assert "synthetic" not in json.dumps(result) and "/fixture" not in json.dumps(result)
                assert req("/api/cameras",cookie=cookie)[0]["cameras"]==[]
                saved=req("/api/cameras",dict(body,name="Fixture",enabled=False,mode="off",days=30),cookie)[0]
                time.sleep(5.2)
                stored={k:saved[k] for k in ["id","revision","address","port","transport","main_path","sub_path"]}
                result=req("/api/cameras/verify-streams",stored,cookie)[0]
                assert result["main"]["state"]=="verified" and result["sub"]["state"]=="path_not_found",result
                rows=req("/api/cameras",cookie=cookie)[0]["cameras"]
                assert len(rows)==1 and rows[0]["revision"]==saved["revision"]
                print("PASS: HTTPS verification before save, independent main/sub results, stored secret, no camera registry mutation",flush=True)
                req("/api/v1/cameras/verify-streams",body,status=401)
                req("/api/v1/cameras/verify-streams",body,token=mobile,status=403,csrf=False)
                req("/api/v1/cameras/verify-streams",body,token=mobile,status=429)
                time.sleep(5.2)
                mobile_result=req("/api/v1/cameras/verify-streams",stored,token=mobile)[0]
                assert mobile_result["main"]["state"]=="verified" and mobile_result["sub"]["state"]=="path_not_found",mobile_result
                assert "preview_bmp" not in mobile_result["main"]
                assert req("/api/cameras",cookie=cookie)[0]["cameras"][0]["revision"]==saved["revision"]
                assert "synthetic" not in json.dumps(mobile_result) and "/fixture" not in json.dumps(mobile_result)
                print("PASS: mobile bearer verification, shared Web cooldown, CSRF, stored secret and unchanged revision",flush=True)
            finally:
                proc.terminate()
                try:proc.wait(timeout=10)
                except subprocess.TimeoutExpired:proc.kill();proc.wait()
finally:
    fixture.shutdown();fixture.server_close()
