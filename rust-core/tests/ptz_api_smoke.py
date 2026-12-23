#!/usr/bin/env python3
"""Synthetic ONVIF or --hikvision helper fixture. Never contacts cameras or physical devices.
A fresh nested network namespace is mandatory; CI may explicitly skip if unavailable."""
import http.server,json,os,pathlib,socket,sqlite3,ssl,subprocess,sys,tempfile,threading,time,urllib.error,urllib.request,xml.etree.ElementTree as ET
binary,ui=map(lambda x:pathlib.Path(x).resolve(),sys.argv[1:3])
if os.environ.get("TS_PTZ_TEST_NAMESPACE")!="1":
    env=os.environ.copy();env["TS_PTZ_TEST_NAMESPACE"]="1";env["TS_PTZ_PARENT_NS"]=os.readlink("/proc/self/ns/net")
    if subprocess.run(["/usr/bin/unshare","-Urn","true"],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL).returncode:
        if "--skip-if-unavailable" in sys.argv:
            print("SKIP: isolated PTZ namespace unavailable");sys.exit(0)
        raise RuntimeError("namespace unavailable")
    subprocess.run(["/usr/bin/unshare","-Urn",sys.executable,str(pathlib.Path(__file__).resolve()),str(binary),str(ui),*sys.argv[3:]],env=env,check=True);sys.exit(0)
assert os.readlink("/proc/self/ns/net")!=os.environ.get("TS_PTZ_PARENT_NS")
subprocess.run(["/usr/sbin/ip","link","set","lo","up"],check=True)
subprocess.run(["/usr/sbin/ip","addr","add","192.168.100.10/32","dev","lo"],check=True)
SOAP="http://www.w3.org/2003/05/soap-envelope";DEV="http://www.onvif.org/ver10/device/wsdl";MEDIA="http://www.onvif.org/ver10/media/wsdl";PTZ="http://www.onvif.org/ver20/ptz/wsdl";TT="http://www.onvif.org/ver10/schema"
moves=[];wrong_profile=False;fail_move=False
class Fixture(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        n=int(self.headers.get("Content-Length","0"));assert 0<n<=262144
        root=ET.fromstring(self.rfile.read(n));op=list(root.find("{"+SOAP+"}Body"))[0];name=op.tag.split("}")[-1]
        ip=f"http://192.168.100.10:{self.server.server_port}"
        if name=="GetCapabilities":
            ns=DEV;body=f"<m:Capabilities><tt:Media><tt:XAddr>{ip}/media</tt:XAddr></tt:Media><tt:PTZ><tt:XAddr>{ip}/ptz</tt:XAddr></tt:PTZ></m:Capabilities>"
        elif name=="GetProfiles":
            ns=MEDIA;body='<m:Profiles token="profile-one"><tt:VideoSourceConfiguration><tt:SourceToken>source-one</tt:SourceToken></tt:VideoSourceConfiguration><tt:VideoEncoderConfiguration><tt:Encoding>H264</tt:Encoding><tt:Resolution><tt:Width>640</tt:Width><tt:Height>480</tt:Height></tt:Resolution></tt:VideoEncoderConfiguration><tt:PTZConfiguration token="ptz-one"/></m:Profiles>'
        elif name=="GetStreamUri":
            ns=MEDIA;body=f'<m:MediaUri><tt:Uri>rtsp://192.168.100.10:554/{("wrong" if wrong_profile else "fixture")}</tt:Uri></m:MediaUri>'
        elif name=="GetConfigurationOptions":
            ns=PTZ;body='<m:PTZConfigurationOptions><tt:Spaces><tt:RelativePanTiltTranslationSpace><tt:URI>http://www.onvif.org/ver10/tptz/PanTiltSpaces/TranslationGenericSpace</tt:URI><tt:XRange><tt:Min>-1</tt:Min><tt:Max>1</tt:Max></tt:XRange><tt:YRange><tt:Min>-1</tt:Min><tt:Max>1</tt:Max></tt:YRange></tt:RelativePanTiltTranslationSpace></tt:Spaces></m:PTZConfigurationOptions>'
        elif name=="RelativeMove":
            assert self.path=="/ptz"
            assert op.find("{"+PTZ+"}ProfileToken").text=="profile-one"
            tr=op.find("{"+PTZ+"}Translation").find("{"+TT+"}PanTilt")
            assert tr.attrib["x"]=="-0.1" and tr.attrib["y"]=="0"
            assert root.find("{"+SOAP+"}Header") is not None
            moves.append(name)
            if fail_move:self.send_error(500);return
            ns=PTZ;body=""
        else:self.send_error(404);return
        raw=f'<s:Envelope xmlns:s="{SOAP}" xmlns:m="{ns}" xmlns:tt="{TT}"><s:Body><m:{name}Response>{body}</m:{name}Response></s:Body></s:Envelope>'.encode()
        self.send_response(200);self.send_header("Content-Type","application/soap+xml");self.send_header("Content-Length",str(len(raw)));self.end_headers();self.wfile.write(raw)
    def log_message(self,*args):pass
fixture=http.server.ThreadingHTTPServer(("192.168.100.10",0),Fixture)
threading.Thread(target=fixture.serve_forever,daemon=True).start()
try:
    with tempfile.TemporaryDirectory(prefix="tuya-ptz-fixture-") as td:
        p=pathlib.Path(td);data=p/"data";data.mkdir(mode=0o700)
        password=subprocess.check_output([str(binary),"init",str(data)],text=True).strip()
        cert=p/"cert.pem";key=p/"key.pem"
        subprocess.run(["openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=localhost","-addext","subjectAltName=IP:127.0.0.1","-keyout",str(key),"-out",str(cert)],check=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        with socket.socket() as sock:sock.bind(("127.0.0.1",0));port=sock.getsockname()[1]
        url=f"https://127.0.0.1:{port}";ctx=ssl.create_default_context(cafile=str(cert))
        env={"PATH":"/usr/bin:/bin","TUYA_RUST_PRODUCTION":"1","TUYA_RUST_COMBINED":"1","TUYA_RUST_COMBINED_WRITE":"1","TUYA_PREVIEW_ADMIN_WRITE":"1","TUYA_PREVIEW_WEB_UI":str(ui),"TUYA_RUST_BIND_IPV4":"127.0.0.1","TUYA_RUST_HTTPS_HOSTS":"fixture.invalid","TUYA_NETWORKS":"192.168.100.0/24","TUYA_CAMERA_PTZ":"1"}
        native="--hikvision" in sys.argv
        if native:
            bound="cam_"+"1"*32
            helper=p/"mock"
            helper.write_text('#!/bin/sh\nread u;read p;[ "$u:$p:$1:$2" = "synthetic:fixture:192.168.100.10:left" ] || exit 2\nif [ "$3" = hold ]; then cat > "$0.pulses"; exit 0; fi\necho call >> "$0.calls"\n[ ! -f "$0.fail" ]\n')
            helper.chmod(0o700)
            env.update(TUYA_HIKVISION_PTZ_CAMERA_ID=bound,TUYA_HIKVISION_PTZ_HELPER=str(helper))
        with (p/"log").open("w") as log:
            proc=subprocess.Popen([str(binary),"serve-production",str(data/"tuyaserver.sqlite3"),str(port),str(cert),str(key),str(data/"master.key"),"--exclusive"],env=env,stdout=log,stderr=log)
            def req(path,body=None,cookie=None,status=200,bearer=None):
                headers={}
                if cookie:headers["Cookie"]=cookie
                if bearer:headers["Authorization"]="Bearer "+bearer
                if body is not None:headers.update({"Content-Type":"application/json","Origin":url,"X-Tuya-Request":"1"})
                q=urllib.request.Request(url+path,data=json.dumps(body).encode() if body is not None else None,headers=headers)
                try:r=urllib.request.urlopen(q,context=ctx,timeout=40)
                except urllib.error.HTTPError as e:r=e
                with r:raw=r.read();assert r.status==status,(path,r.status,status,raw[:200]);return json.loads(raw),r.headers
            try:
                for _ in range(60):
                    try:req("/api/health");break
                    except OSError:time.sleep(.25)
                else:raise RuntimeError("fixture failed")
                cookie=req("/api/login",{"username":"admin","password":password})[1]["Set-Cookie"].split(";",1)[0]
                saved=req("/api/cameras",{"id":"","revision":0,"name":"PTZ fixture","address":"192.168.100.10","port":554,"main_path":"/fixture","sub_path":"","username":"synthetic","password":"fixture","enabled":True,"mode":"off","days":1,"transport":"rtsp_tcp"},cookie)[0]
                # Mark only this synthetic registry row applied; no Frigate involved.
                with sqlite3.connect(data/"tuyaserver.sqlite3") as c:c.execute("UPDATE camera_registry SET saved_revision=revision WHERE id=?",(saved["id"],))
                if native:
                    with sqlite3.connect(data/"tuyaserver.sqlite3") as c:
                        for table in ("camera_registry","camera_options"):
                            c.execute(f"UPDATE {table} SET id=? WHERE id=?",(bound,saved["id"]))
                    saved["id"]=bound
                body={"id":saved["id"],"revision":saved["revision"],"onvif_port":fixture.server_port,"username":"synthetic","password":"fixture","direction":"left","confirmed":True}
                req("/api/cameras/ptz",body,status=401)
                mobile=req("/api/v1/auth/login",{"username":"admin","password":password})[0]["access_token"]
                req("/api/v1/cameras/ptz",body,cookie=cookie,status=401)
                req("/api/cameras/ptz",body,bearer=mobile,status=401)
                req("/api/cameras/ptz",dict(body,confirmed=False),cookie,400)
                req("/api/cameras/ptz",dict(body,revision=0),cookie,409)
                if native:
                    body.update(username="",password="")
                    result=req("/api/v1/cameras/ptz",body,bearer=mobile)[0]
                    assert result["protocol"]=="hcnetsdk" and result["acknowledged"] and not result["position_verified"]
                    req("/api/v1/cameras/ptz",body,status=409,bearer=mobile)
                    time.sleep(3.1)
                    from concurrent.futures import ThreadPoolExecutor
                    import uuid
                    def gesture(phase,key,status=200):
                        return req("/api/v1/cameras/ptz",dict(body,phase=phase,hold_id=key),status=status,bearer=mobile)
                    old,key=str(uuid.uuid4()),str(uuid.uuid4())
                    gesture("start",str(uuid.uuid4()),409)  # step-only helper
                    assert not (p/"mock.pulses").exists()
                    with helper.open("a") as script:script.write("\n# ptz-hold-v1\n")
                    gesture("stop",old,409)
                    gesture("start",old,409)
                    with ThreadPoolExecutor(1) as pool:
                        cancelled=str(uuid.uuid4())
                        first=pool.submit(gesture,"start",cancelled,409)
                        time.sleep(.3)
                        gesture("stop",cancelled)
                        first.result(timeout=5)
                        gesture("keep",cancelled,409)
                        pending=pool.submit(gesture,"start",key)
                        time.sleep(.3)
                        req("/api/v1/cameras/ptz",dict(body,phase="keep",direction="right",hold_id=key),status=409,bearer=mobile)
                        time.sleep(1.2)
                        gesture("keep",key)
                        gesture("stop",old,409)
                        time.sleep(.4)
                        gesture("stop",key)
                        pending.result(timeout=5)
                    assert (p/"mock.pulses").read_bytes().startswith(b"H")
                    with ThreadPoolExecutor(1) as pool:
                        lost=str(uuid.uuid4())
                        waiting=pool.submit(gesture,"start",lost)
                        time.sleep(.4)
                        gesture("keep",lost)
                        waiting.result(timeout=5)
                        gesture("keep",lost,409)
                    gesture("keep",key,409)
                    gesture("start",key,409)
                    time.sleep(3.1)
                    (p/"mock.fail").touch()
                    req("/api/v1/cameras/ptz",body,status=502,bearer=mobile)
                    assert (p/"mock.calls").read_text().splitlines()==["call","call"] and not moves
                    print("HCNetSDK mobile API PASS: vault, binding, cooldown, failure, no fallback")
                else:
                    wrong_profile=True;req("/api/cameras/ptz",body,cookie,409);assert moves==[]
                    time.sleep(3.1);wrong_profile=False
                    result=req("/api/cameras/ptz",body,cookie)[0];assert result["acknowledged"] and not result["position_verified"];assert len(moves)==1
                    req("/api/cameras/ptz",body,cookie,409);assert len(moves)==1
                    time.sleep(3.1);fail_move=True;req("/api/v1/cameras/ptz",body,status=502,bearer=mobile);assert len(moves)==2
                    print("PTZ API PASS: isolated exact profile, opt-in, confirmation, revision, one finite step, cooldown, uncertain response not retried")
            finally:
                proc.terminate()
                try:proc.wait(timeout=8)
                except subprocess.TimeoutExpired:proc.kill();proc.wait()
finally:
    fixture.shutdown();fixture.server_close()
