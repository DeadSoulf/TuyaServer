#!/usr/bin/env python3
"""Synthetic video transport tests. All servers bind loopback, no real camera."""
import base64
import contextlib
import http.server
import json
import pathlib
import re
import socket
import struct
import subprocess
import sys
import threading
import time

SOURCE=(pathlib.Path(__file__).resolve().parents[1]/"src/web_cameras/verify_relay.py").read_text()
HOST="127.0.0.2"
ENC=["/usr/bin/ffmpeg","-nostdin","-loglevel","error","-re","-f","lavfi","-i","testsrc2=size=160x120:rate=5",
     "-c:v","libx264","-preset","ultrafast","-tune","zerolatency","-g","5","-threads","1","-an"]
def port(host=HOST,kind=socket.SOCK_STREAM):
    with socket.socket(socket.AF_INET,kind) as s:
        s.bind((host,0))
        return s.getsockname()[1]

def check(transport,p,path="/fixture",preview=True):
    config=dict(address=HOST,port=p,path=path,transport=transport,username="",password="",preview=preview)
    reply=subprocess.run(["/usr/bin/python3","-I","-S","-c",SOURCE,SOURCE],input=json.dumps(config).encode(),
                         capture_output=True,timeout=16,check=True)
    assert not reply.stderr, "helper emitted unexpected diagnostics"
    return json.loads(reply.stdout)

def verified(result):
    assert result["state"]=="verified",result.get("state")
    assert result["reachable"] is True and result["frames"]==2
    assert (result["width"],result["height"],result["codec"])==(160,120,"H264")
    pixels=base64.b64decode(result["preview_bgr"],validate=True)
    assert len(pixels)==320*180*3 and len(set(pixels))>8

def stop(p):
    if p.poll() is None:p.terminate()
    try:p.wait(timeout=3)
    except subprocess.TimeoutExpired:p.kill();p.wait()

def rtsp(udp):
    listener=socket.socket();listener.bind((HOST,0));listener.listen(1);listener.settimeout(15)
    p=listener.getsockname()[1]
    errors=[]
    def server():
        producer=None
        receiver=None
        try:
            c,_=listener.accept()
            with c,c.makefile("rb") as r:
                c.settimeout(15);peer=c.getpeername()[0]
                while True:
                    line=r.readline(4096)
                    if not line:break
                    method=line.split()[0].decode();h={}
                    while True:
                        l=r.readline(4096)
                        if l in (b"\r\n",b""):break
                        k,v=l.decode().strip().split(":",1);h[k.lower()]=v.strip()
                    headers={"CSeq":h["cseq"]};body=b""
                    if method=="OPTIONS":headers["Public"]="OPTIONS, DESCRIBE, SETUP, PLAY, TEARDOWN"
                    elif method=="DESCRIBE":
                        body=(f"v=0\r\no=- 1 1 IN IP4 {HOST}\r\ns=fixture\r\nc=IN IP4 {HOST}\r\nt=0 0\r\na=control:*\r\n"
                              "m=video 0 RTP/AVP 96\r\na=rtpmap:96 H264/90000\r\na=fmtp:96 packetization-mode=1\r\na=control:trackID=0\r\n").encode()
                        headers.update({"Content-Type":"application/sdp","Content-Base":f"rtsp://{HOST}:{p}/fixture/"})
                    elif method=="SETUP":
                        if udp:
                            client=int(re.search(r"client_port=(\d+)-",h["transport"])[1])
                            server_port=port(HOST,socket.SOCK_DGRAM)
                            headers["Transport"]=f"RTP/AVP/UDP;unicast;client_port={client}-{client+1};server_port={server_port}-{server_port+1};source={HOST}"
                        else:
                            assert "interleaved=0-1" in h["transport"]
                            headers["Transport"]="RTP/AVP/TCP;unicast;interleaved=0-1"
                        headers["Session"]="123456"
                    elif method=="PLAY":headers.update({"Session":"123456","Range":"npt=0.000-"})
                    elif method=="TEARDOWN":headers["Session"]="123456"
                    c.sendall(("RTSP/1.0 200 OK\r\n"+"".join(f"{k}: {v}\r\n" for k,v in headers.items())+f"Content-Length: {len(body)}\r\n\r\n").encode()+body)
                    if method=="PLAY":
                        if udp:
                            url=f"rtp://{peer}:{client}?localaddr={HOST}&localrtpport={server_port}"
                        else:
                            receiver=socket.socket(socket.AF_INET,socket.SOCK_DGRAM);receiver.bind((HOST,0));receiver.settimeout(.25)
                            url=f"rtp://{HOST}:{receiver.getsockname()[1]}"
                        producer=subprocess.Popen(ENC+["-t","10","-f","rtp","-payload_type","96",url],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
                        if not udp:
                            end=time.monotonic()+10
                            while time.monotonic()<end:
                                try:packet=receiver.recv(65507)
                                except socket.timeout:continue
                                try:c.sendall(b"$\x00"+struct.pack("!H",len(packet))+packet)
                                except OSError:break
                            break
                    if method=="TEARDOWN":break
        except (OSError,AssertionError,ValueError,KeyError) as e:
            errors.append(type(e).__name__)
        finally:
            if receiver:receiver.close()
            if producer:stop(producer)
    t=threading.Thread(target=server,daemon=True);t.start()
    try:
        result=check("rtsp_udp" if udp else "rtsp_tcp",p)
        verified(result)
        print("PASS RTSP UDP" if udp else "PASS RTSP TCP",{k:v for k,v in result.items() if k!="preview_bgr"},flush=True)
    finally:
        listener.close();t.join(12)

def flv():
    data=subprocess.check_output(ENC+["-t","2","-f","flv","pipe:1"])
    redirects=[]
    class Trap(http.server.BaseHTTPRequestHandler):
        def do_GET(self):redirects.append(True);self.send_error(418)
        def log_message(self,*args):pass
    trap=http.server.ThreadingHTTPServer(("127.0.0.3",0),Trap)
    threading.Thread(target=trap.serve_forever,daemon=True).start()
    class Fixture(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            if self.path=="/auth":self.send_error(401);return
            if self.path=="/missing":self.send_error(404);return
            if self.path=="/redirect":
                self.send_response(302);self.send_header("Location",f"http://127.0.0.3:{trap.server_port}/private");self.end_headers();return
            self.send_response(200);self.send_header("Content-Type","video/x-flv");self.send_header("Content-Length",str(len(data)));self.end_headers();self.wfile.write(data)
        def log_message(self,*args):pass
    h=http.server.ThreadingHTTPServer((HOST,0),Fixture);threading.Thread(target=h.serve_forever,daemon=True).start()
    try:
        verified(check("http_flv",h.server_port))
        assert check("http_flv",h.server_port,"/auth")["state"]=="auth_error"
        assert check("http_flv",h.server_port,"/missing")["state"]=="path_not_found"
        assert check("http_flv",h.server_port,"/redirect")["verified_stream"] is False
        assert not redirects, "escaped configured endpoint"
        print("PASS HTTP-FLV, 401, 404, cross-host redirect blocked",flush=True)
    finally:h.shutdown();h.server_close();trap.shutdown();trap.server_close()

def rtmp():
    p=port()
    proc=subprocess.Popen(ENC+["-t","20","-f","flv","-listen","1",f"rtmp://{HOST}:{p}/live/fixture"],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    try:
        time.sleep(.6)
        verified(check("rtmp",p,"/live/fixture"))
        print("PASS RTMP",flush=True)
    finally:stop(proc)

if subprocess.run(["/usr/bin/unshare","-Urn","true"],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL).returncode:
    if "--skip-if-unavailable" in sys.argv:
        print("SKIP: user network namespace unavailable (runtime must fail closed)")
        sys.exit(0)
    raise RuntimeError("user network namespace unavailable")
for fn in (lambda:rtsp(False),lambda:rtsp(True),flv,rtmp):fn()
