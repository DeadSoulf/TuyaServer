# Embedded Linux-only decoder broker. No credentials in arguments, logs or files.
# The child has its own network namespace and only a single configured fake
# camera endpoint on lo. The parent never connects anywhere else.
import base64
import ipaddress
import fcntl
import json
import os
import re
import resource
import selectors
import signal
import struct
import socket
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse

LIMIT = 32 * 1024 * 1024
CODECS = {"h264": "H264", "hevc": "H265", "mjpeg": "MJPEG", "mpeg4": "MPEG4", "mpeg2video": "MPEG2", "vp8": "VP8", "vp9": "VP9", "av1": "AV1"}
TRANSPORTS = {"rtsp_tcp": "rtsp", "rtsp_udp": "rtsp", "rtmp": "rtmp", "http_flv": "http"}
ENV = {"PATH": "/usr/bin:/bin", "LC_ALL": "C"}

def failure(state):
    return {"state": state, "verified_stream": False}

def relay(a, b, deadline, inspect=None):
    total = 0
    try:
        with a, b, selectors.DefaultSelector() as sel:
            a.settimeout(1); b.settimeout(1)
            sel.register(a, selectors.EVENT_READ, b)
            sel.register(b, selectors.EVENT_READ, a)
            while time.monotonic() < deadline:
                for key, _ in sel.select(.2):
                    data = key.fileobj.recv(65536)
                    if not data:
                        return
                    total += len(data)
                    if total > LIMIT:
                        return
                    if inspect is not None and key.fileobj is a:
                        data = inspect(data, b)
                    if data:
                        key.data.sendall(data)
    except (OSError,ValueError,UnicodeError):
        pass

def serve(listener, target, deadline, connection_status, inspect=None):
    # One active decoder only, up to three connections (auth/RTSP retry).
    listener.settimeout(.2)
    count = 0
    while time.monotonic() < deadline and count < 3:
        try:
            a, _ = listener.accept()
        except socket.timeout:
            continue
        except OSError:
            return
        count += 1
        try:
            b = target()
            connection_status.append(True)
        except OSError:
            connection_status.append(False)
            a.close()
            continue
        relay(a, b, deadline, inspect)

# UDP RTP is receive-only: inspect the client's bounded SETUP request and
# bind exactly its negotiated local client_port pair. No arbitrary UDP
# destination is opened and no decoder-originated UDP leaves the namespace.
class UdpRtp:
    def __init__(self, cfg, deadline):
        self.cfg = cfg
        self.deadline = deadline
        self.buf = bytearray()
        self.ports = {}
        self.total = 0
        self.lock = threading.Lock()

    def receive(self, sock, port):
        try:
            with sock, socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM) as channel:
                channel.settimeout(.5)
                channel.connect(self.cfg["udp_relay"])
                sock.settimeout(.2)
                while time.monotonic() < self.deadline:
                    try:
                        data, src = sock.recvfrom(65507)
                    except socket.timeout:
                        continue
                    if src[0] != self.cfg["address"]:
                        continue
                    with self.lock:
                        self.total += len(data)
                        if self.total > LIMIT:
                            return
                    channel.send(struct.pack("!HH", port, src[1])+data)
        except OSError:
            pass

    def inspect(self, data, upstream):
        self.buf.extend(data)
        if len(self.buf)>65536:
            raise OSError("RTSP request limit")
        ready=bytearray()
        while True:
            end=self.buf.find(b"\r\n\r\n")
            if end<0:
                break
            headers=bytes(self.buf[:end]).decode("ascii","strict").split("\r\n")
            if not re.fullmatch(r"[A-Z_]+ [^\r\n ]+ RTSP/1\.0",headers[0]):
                raise OSError("unsupported RTSP request")
            fields={}
            for line in headers[1:]:
                k,v=line.split(":",1)
                k=k.strip().lower()
                if k in fields:
                    raise OSError("duplicate RTSP header")
                fields[k]=v.strip()
            length=int(fields.get("content-length","0"))
            if not 0<=length<=32768:
                raise OSError("RTSP body limit")
            size=end+4+length
            if len(self.buf)<size:
                break
            if headers[0].startswith("SETUP "):
                # Accept only unicast UDP RTP pairs, no multicast/destination or
                # interleaved TCP. The camera must send to our TCP peer address.
                transport=fields.get("transport","")
                match=re.fullmatch(r"RTP/AVP(?:/UDP)?;unicast;client_port=(\d{4,5})-(\d{4,5})(?:;mode=play)?",transport,re.I)
                if not match:
                    raise OSError("unsupported UDP SETUP")
                a,b=map(int,match.groups())
                if not 30000<=a<b<=60000 or b!=a+1:
                    raise OSError("UDP port range")
                if (a,b) not in self.ports:
                    if len(self.ports)>=2 or any(a in pair or b in pair for pair in self.ports):
                        raise OSError("UDP pair limit")
                    sockets=[]
                    try:
                        for port in (a,b):
                            sock=socket.socket(socket.AF_INET,socket.SOCK_DGRAM)
                            sockets.append(sock)
                            sock.bind((upstream.getsockname()[0],port))
                    except OSError:
                        for sock in sockets:sock.close()
                        raise
                    self.ports[(a,b)]=sockets
                    for sock,port in zip(sockets,(a,b)):
                        threading.Thread(target=self.receive,args=(sock,port),daemon=True).start()
            ready.extend(self.buf[:size])
            del self.buf[:size]
        return bytes(ready)

def udp_child(channel,cfg,deadline):
    sources={}
    try:
        channel.settimeout(.2)
        while time.monotonic()<deadline:
            try:
                packet=channel.recv(65511)
            except socket.timeout:
                continue
            if len(packet)<5:
                continue
            dst,src=struct.unpack("!HH",packet[:4])
            if not 30000<=dst<=60000 or not src:
                continue
            if src not in sources:
                if len(sources)>=4:
                    continue
                s=socket.socket(socket.AF_INET,socket.SOCK_DGRAM)
                try:
                    s.bind((cfg["address"],src))
                except OSError:
                    s.close();continue
                sources[src]=s
            try:
                sources[src].sendto(packet[4:],(cfg["address"],dst))
            except OSError:
                pass
    finally:
        for s in sources.values():s.close()

def decode(cfg, deadline):
    scheme = TRANSPORTS[cfg["transport"]]
    auth = ""
    if cfg["username"]:
        auth = urllib.parse.quote(cfg["username"], safe="") + ":" + urllib.parse.quote(cfg["password"], safe="") + "@"
    url = f"{scheme}://{auth}{cfg['address']}:{cfg['port']}{cfg['path']}"
    # concat permits credential-bearing URL via stdin, not argv. The protocol
    # whitelist excludes local files, Unix sockets, subprocesses and TLS.
    script = "ffconcat version 1.0\nfile '" + url + "'\n"
    if cfg["transport"].startswith("rtsp_"):
        script += "option rtsp_transport "+("udp" if cfg["transport"]=="rtsp_udp" else "tcp")+"\noption timeout 3000000\noption allowed_media_types video\noption format_whitelist rtsp\n"
        if cfg["transport"]=="rtsp_udp":
            script += "option min_port 30000\noption max_port 60000\n"
    else:
        script += "option rw_timeout 3000000\noption format_whitelist flv\noption analyzeduration 1000000\noption probesize 1048576\n"
        if cfg["transport"]=="rtmp":
            script+="option rtmp_live live\n"
    preview = cfg.get("preview") is True
    frame_bytes = 320*180*3 if preview else 1
    output_limit = 2*frame_bytes
    cmd = ["/usr/bin/ffmpeg", "-nostdin", "-hide_banner", "-loglevel", "info", "-xerror",
           "-max_alloc", "33554432", "-max_pixels", "8388608", "-threads", "1", "-filter_threads", "1",
           "-protocol_whitelist", "pipe,tcp,rtp,udp,rtsp,http,rtmp",
           "-probesize", "2097152", "-analyzeduration", "3000000",
           "-f", "concat", "-safe", "0", "-i", "pipe:0",
           "-map", "0:v:0", "-an", "-sn", "-dn", "-frames:v", "2",
           "-vf", ("showinfo,scale=320:180:force_original_aspect_ratio=decrease,pad=320:180:(ow-iw)/2:(oh-ih)/2" if preview else "showinfo,scale=1:1"), "-fps_mode", "passthrough",
           "-pix_fmt", ("bgr24" if preview else "gray"), "-threads", "1", "-f", "rawvideo", "pipe:1"]
    proc = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                            stderr=subprocess.PIPE, env=ENV, cwd="/", start_new_session=False)
    out = bytearray()
    err = bytearray()
    try:
        proc.stdin.write(script.encode())
        proc.stdin.close()
        with selectors.DefaultSelector() as sel:
            sel.register(proc.stdout, selectors.EVENT_READ, out)
            sel.register(proc.stderr, selectors.EVENT_READ, err)
            while sel.get_map():
                if time.monotonic() >= deadline:
                    return failure("timeout")
                for k, _ in sel.select(.1):
                    chunk = os.read(k.fileobj.fileno(), 4096)
                    if not chunk:
                        sel.unregister(k.fileobj)
                        continue
                    k.data.extend(chunk)
                    if len(out) > output_limit or len(err) > 65536:
                        return failure("limit")
        if proc.wait(timeout=max(.1, deadline-time.monotonic())) != 0 or len(out) != output_limit:
            msg = err.decode("utf-8", "replace").lower()
            if re.search(r"\b(?:401|403)\b|unauthorized|authentication failed|forbidden", msg):
                return failure("auth_error")
            if re.search(r"\b404\b|not found", msg):
                return failure("path_not_found")
            if re.search(r"method SETUP failed: 461",msg,re.I):
                return failure("transport_rejected")
            if "timed out" in msg or "timeout" in msg:
                return failure("timeout")
            return failure("no_video")
        msg = err.decode("utf-8", "replace")
        codec = re.search(r"^\s*Stream #0:\d+[^\n]*?Video: ([a-zA-Z0-9_]+)[^\n]*", msg, re.M)
        nominal = re.search(r"[, ](\d+(?:\.\d+)?) fps(?:,|\s|$)",codec.group(0)) if codec else None
        frames = re.findall(r"^\[Parsed_showinfo_0[^\n]*?\bn:\s*([01])\s+pts:\s*\S+\s+pts_time:\s*([-+0-9.eE]+)[^\n]*?\bs:(\d+)x(\d+)\b", msg, re.M)
        if len(frames) != 2 or [f[0] for f in frames] != ["0", "1"]:
            return failure("no_video")
        w,h = int(frames[0][2]),int(frames[0][3])
        if frames[0][2:] != frames[1][2:] or not (1 <= w <= 4096 and 1 <= h <= 4096 and w*h <= 8388608):
            return failure("limit")
        delta = float(frames[1][1]) - float(frames[0][1])
        fps = round(1/delta,2) if .004 <= delta <= 10 else None
        result = {"state":"verified","verified_stream":True,"frames":2,"width":w,"height":h,
                "codec":CODECS.get(codec.group(1).lower()) if codec else None,
                "sample_fps":fps,"nominal_fps":float(nominal.group(1)) if nominal else None}
        if preview:
            result["preview_bgr"] = base64.b64encode(out[frame_bytes:]).decode("ascii")
        return result
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()
        for f in (proc.stdin,proc.stdout,proc.stderr):
            f.close()

def child(cfg):
    if os.readlink("/proc/self/ns/net") == cfg["parent_netns"]:
        return failure("sandbox_unavailable")
    # Configure only the isolated loopback via IPv4 ioctls (no netlink or
    # external command; compatible with the packaged service address families).
    with socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as sock:
        flags=fcntl.ioctl(sock,0x8913,struct.pack("16s24x",b"lo"))
        fcntl.ioctl(sock,0x8914,struct.pack("16sH22x",b"lo",struct.unpack_from("H",flags,16)[0]|1))
        def set_ip(code,addr):
            fcntl.ioctl(sock,code,struct.pack("16sHH4s8x8x",b"lo:probe",socket.AF_INET,0,socket.inet_aton(addr)))
        set_ip(0x8916,cfg["address"])
        set_ip(0x891c,"255.255.255.255")
    # Keep one bounded decode. Avoid core dumps and oversized allocation.
    resource.setrlimit(resource.RLIMIT_CORE,(0,0))
    resource.setrlimit(resource.RLIMIT_AS,(1536*1024*1024,1536*1024*1024))
    resource.setrlimit(resource.RLIMIT_CPU,(8,9))
    deadline = time.monotonic()+8
    with socket.socket(socket.AF_INET,socket.SOCK_STREAM) as listener:
        listener.bind((cfg["address"],cfg["port"]))
        listener.listen(2)
        def target():
            s=socket.socket(socket.AF_UNIX,socket.SOCK_STREAM)
            s.settimeout(1)
            try:
                s.connect(cfg["relay"])
                return s
            except OSError:
                s.close()
                raise
        threading.Thread(target=serve,args=(listener,target,deadline,[]),daemon=True).start()
        if cfg["transport"]=="rtsp_udp":
            with socket.socket(socket.AF_UNIX,socket.SOCK_DGRAM) as channel:
                channel.bind(cfg["udp_relay"])
                threading.Thread(target=udp_child,args=(channel,cfg,deadline),daemon=True).start()
                return decode(cfg,deadline)
        return decode(cfg,deadline)

def parent(cfg):
    ip=ipaddress.IPv4Address(cfg["address"])
    # Tests may use loopback, production Rust always checks the configured LAN.
    if not ip.is_private or ip.is_unspecified or ip.is_multicast:
        return failure("invalid")
    if cfg["transport"] not in TRANSPORTS or not 1 <= cfg["port"] <= 65535:
        return failure("unsupported")
    path=cfg["path"]
    if not re.fullmatch(r"/[A-Za-z0-9/_.~?&=+%:,$;-]{0,511}",path) or path.startswith("//"):
        return failure("invalid")
    if any(ord(c)<32 or ord(c)==127 for c in cfg["username"]+cfg["password"]):
        return failure("invalid")
    if len(cfg["username"].encode())>128 or len(cfg["password"].encode())>256:
        return failure("invalid")
    connections=[]
    with tempfile.TemporaryDirectory(prefix="ts-probe-",dir="/tmp") as directory:
        with socket.socket(socket.AF_UNIX,socket.SOCK_STREAM) as listener:
            relay_path=directory+"/relay.sock"
            listener.bind(relay_path);listener.listen(2)
            deadline=time.monotonic()+12
            def target():
                return socket.create_connection((str(ip),cfg["port"]),timeout=2)
            cfg["udp_relay"]=directory+"/rtp.sock"
            inspector=UdpRtp(cfg,deadline) if cfg["transport"]=="rtsp_udp" else None
            threading.Thread(target=serve,args=(listener,target,deadline,connections,inspector.inspect if inspector else None),daemon=True).start()
            cfg["relay"]=relay_path
            cfg["parent_netns"]=os.readlink("/proc/self/ns/net")
            # Source is the embedded constant supplied by the Rust caller;
            # credentials only travel over stdin. No shell or external config.
            source=sys.argv[1]
            cmd=["/usr/bin/unshare","--user","--map-root-user","--net","--fork","--kill-child=SIGKILL",
                 "/usr/bin/python3","-I","-S","-c",source,"child"]
            proc=subprocess.Popen(cmd,stdin=subprocess.PIPE,stdout=subprocess.PIPE,
                                  stderr=subprocess.DEVNULL,env=ENV,cwd="/",start_new_session=True)
            try:
                raw,_=proc.communicate(json.dumps(cfg).encode(),timeout=11)
                if proc.returncode or len(raw)>(240*1024 if cfg.get("preview") is True else 4096):
                    return failure("sandbox_unavailable")
                result=json.loads(raw)
                if result.get("state")!="verified" and connections and not any(connections):
                    return {**failure("unreachable"),"reachable":False}
                result["reachable"]=any(connections) if connections else None
                return result
            except subprocess.TimeoutExpired:
                return failure("timeout")
            finally:
                if proc.poll() is None:
                    os.killpg(proc.pid,signal.SIGKILL);proc.wait()

try:
    resource.setrlimit(resource.RLIMIT_CORE,(0,0))
    cfg=json.loads(sys.stdin.buffer.read(16385))
    result=child(cfg) if sys.argv[1:]==["child"] else parent(cfg)
except (OSError,ValueError,KeyError,RuntimeError,subprocess.SubprocessError):
    result=failure("sandbox_unavailable")
print(json.dumps(result,separators=(",",":")),flush=True)
