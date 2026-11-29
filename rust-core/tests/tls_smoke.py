#!/usr/bin/env python3
"""TLS smoke test of the Rust preview with synthetic SQLite data; no production DB."""
import hashlib
import os
import json
import pathlib
import socket
import sqlite3
import ssl
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request

binary = pathlib.Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory(prefix="tuya-rust-tls-") as tmp:
    root = pathlib.Path(tmp)
    db = root / "fixture.sqlite"
    salt = b"\x01" * 16
    password = "RustMigrationTestOnly"
    stored = "scrypt-v2:" + salt.hex() + ":" + hashlib.scrypt(password.encode(), salt=salt, n=32768, r=8, p=3, maxmem=64*1024*1024).hex()
    with sqlite3.connect(db) as c:
        c.executescript("""
            PRAGMA user_version=22;
            CREATE TABLE admin(id INTEGER PRIMARY KEY,password TEXT);
            CREATE TABLE users(username TEXT PRIMARY KEY,role TEXT,enabled INTEGER,password TEXT,revision INTEGER);
            CREATE TABLE family_access(username TEXT,source TEXT,level TEXT);
            CREATE TABLE device_favorites(source TEXT PRIMARY KEY);
            CREATE TABLE user_favorites(username TEXT,source TEXT);
            CREATE TABLE yandex_visible(cloud_id TEXT);
            CREATE TABLE system_timezone(id INTEGER PRIMARY KEY,name TEXT);
            CREATE TABLE devices(id TEXT PRIMARY KEY,category TEXT,name TEXT,model TEXT,product TEXT,connection TEXT,checked_at TEXT);
            CREATE TABLE zigbee_nodes(gateway_id TEXT,cid TEXT,name TEXT,category TEXT,product TEXT,online INTEGER,read_at TEXT);
            CREATE TABLE device_labels(source TEXT PRIMARY KEY,alias TEXT,location TEXT);
            CREATE TABLE energy_samples(device_id TEXT,metric TEXT,ts INTEGER,value REAL,span_s INTEGER);
            CREATE TABLE climate_samples(source_id TEXT,metric TEXT,ts INTEGER,value REAL);
            INSERT INTO devices VALUES('allowed','dlq','Meter','TO-Q-SY1-JWT','jdj6ccklup7btq3a','online',NULL),('hidden','dlq','Hidden','TO-Q-SY1-JWT','jdj6ccklup7btq3a','online',NULL),('hub','wg2','Hub',NULL,NULL,'online',NULL);
            INSERT INTO zigbee_nodes VALUES('hub','sensor','Sensor','wsdcg','vtA4pDd6PLUZzXgZ',1,NULL);
            INSERT INTO device_labels VALUES('wifi:allowed','Kitchen meter','Kitchen');
            INSERT INTO family_access VALUES('member','zigbee:hub/sensor','view');
            
            INSERT INTO device_favorites VALUES('wifi:owner');
            INSERT INTO user_favorites VALUES('member','wifi:allowed'),('member','wifi:hidden');
            INSERT INTO family_access VALUES('member','wifi:allowed','view');
            INSERT INTO system_timezone VALUES(1,'Europe/Kyiv');
        """)
        now=int(time.time())
        c.executemany("INSERT INTO energy_samples VALUES(?,?,?,?,?)", [('allowed','usage',now-100,1.5,300),('allowed','usage',now-400,0.5,300),('allowed','usage',now-86400+5,99,300),('hidden','usage',now-100,500,300)])
        c.execute("INSERT INTO climate_samples VALUES(?,?,?,?)", ('zigbee:hub/sensor','temperature',now-100,22.0))
        c.execute("INSERT INTO admin VALUES(1,?)", (stored,))
        c.execute("INSERT INTO users VALUES('member','viewer',1,?,1)", (stored,))
    cert = root / "cert.pem"
    key = root / "key.pem"
    subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1", "-subj", "/CN=localhost", "-addext", "subjectAltName=IP:127.0.0.1", "-keyout", str(key), "-out", str(cert)], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    process = subprocess.Popen([str(binary), "serve-preview", str(db), str(port), str(cert), str(key)], stdout=subprocess.DEVNULL)
    try:
        ctx = ssl.create_default_context(cafile=str(cert))
        def request(path, data=None, token=None, marker=True, status=200):
            headers = {}
            if token:
                headers["Authorization"] = "Bearer " + token
            if data is not None:
                headers["Content-Type"] = "application/json"
                if marker:
                    headers["X-Tuya-Request"] = "1"
            req = urllib.request.Request(f"https://127.0.0.1:{port}/api/v1/{path}", data=json.dumps(data).encode() if data is not None else None, headers=headers)
            try:
                response = urllib.request.urlopen(req, context=ctx, timeout=5)
            except urllib.error.HTTPError as err:
                response = err
            with response:
                assert response.status == status, (path, response.status, status)
                assert response.headers["Cache-Control"] == "no-store"
                raw = response.read()
                return json.loads(raw) if response.headers.get_content_type() == "application/json" else None
        for _ in range(50):
            if process.poll() is not None:
                raise RuntimeError("Preview exited before test")
            try:
                health = request("health")
                break
            except (OSError, urllib.error.URLError):
                time.sleep(.1)
        else:
            raise RuntimeError("Preview did not start")
        assert health["migration_preview"] and health["api_version"] == 1
        request("auth/session", status=401)
        request("auth/login", {"username":"member","password":password}, marker=False, status=403)
        request("auth/login", {"username":"member","password":"wrong"}, status=401)
        reply = request("auth/login", {"username":"member","password":password})
        token = reply["access_token"]
        assert len(token) == 43 and reply["expires_in"] == 43200
        session = request("auth/session", token=token)
        assert session["user"]["role"] == "viewer" and session["control_enabled"] is False
        assert session["timezone"] == "Europe/Kyiv"
        assert request("favorites", token=token) == {"sources":["wifi:allowed"]}
        inventory = request("preview/local-inventory", token=token)
        assert {d["id"] for d in inventory["devices"]} == {"wifi:allowed","zigbee:hub/sensor"}
        assert not inventory["cloud_available"]
        history = request("energy/history?did=allowed&metric=usage&period=day", token=token)
        assert history["summary"]["count"] == 2 and history["summary"]["total"] == 2 and history["summary"]["covered_seconds"] == 600
        assert history["device"]["name"] == "Kitchen meter"
        assert request("energy/history?did=allowed&period=week", token=token)["summary"]["total"] == 101
        request("energy/history?did=hidden", token=token, status=403)
        request("energy/history?did=allowed&metric=unknown", token=token, status=400)
        request("energy/history?did=allowed&period=invalid", token=token, status=400)
        climate = request("climate/history?did=zigbee%3Ahub%2Fsensor&metric=temperature", token=token)
        assert climate["summary"]["count"] == 1 and climate["summary"]["last"] == 22.0
        request("climate/history?did=zigbee%3Ahub%2Fhidden", token=token, status=403)
        request("favorites", {"source":"wifi:allowed","enabled":False}, token=token, status=403)
        request("devices/switch", {"source":"wifi:allowed","expected":False,"value":True}, token=token, status=403)
        assert request("auth/logout", {}, token=token) == {"ok":True}
        request("auth/session", token=token, status=401)
        reply = request("auth/login", {"username":"member","password":password})
        with sqlite3.connect(db) as c:
            c.execute("UPDATE users SET revision=2 WHERE username='member'")
        request("auth/session", token=reply["access_token"], status=401)
        print("TLS smoke PASS: TLS, login, ACL favorites/inventory/energy/climate, interval coverage, week history, logout, revocation, no writes")
    finally:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()

    # The control pilot must fail closed even with its transport enabled.
    # All targets below are synthetic TEST-NET addresses. None of the following
    # requests can pass authorization or expected-state checks to reach TCP.
    db2=root/"rust-pilot.sqlite"
    with sqlite3.connect(db) as src,sqlite3.connect(db2) as dst:
        src.backup(dst)
        dst.executescript("""
          ALTER TABLE devices ADD COLUMN local_key BLOB;
          ALTER TABLE devices ADD COLUMN address TEXT;
          ALTER TABLE devices ADD COLUMN version TEXT;
          ALTER TABLE devices ADD COLUMN dps TEXT;
          UPDATE devices SET local_key=X'01',address='192.0.2.4',version='3.5',dps='{"1":true}' WHERE id='allowed';
          CREATE TABLE events(id INTEGER PRIMARY KEY,message TEXT NOT NULL);
        """)
    db2.chmod(0o600)
    master=root/"master.key"
    master.write_text("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=")
    master.chmod(0o600)
    env={k:v for k,v in os.environ.items() if not k.startswith("TUYA_")}
    env.update(TUYA_RUST_CONTROL_PILOT="1",TUYA_MOBILE_CONTROL="1",TUYA_ENABLE_CONTROL="1",
               TUYA_WIFI_RELAY_ALLOWLIST="allowed",TUYA_NETWORKS="192.0.2.0/24")
    argv=[str(binary),"serve-control-preview",str(db2),str(port),str(cert),str(key),str(master),"--exclusive"]
    denied_env=dict(env,TUYA_RUST_CONTROL_PILOT="0")
    assert subprocess.run(argv,env=denied_env,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,timeout=5).returncode!=0
    process=subprocess.Popen(argv,env=env,stdout=subprocess.DEVNULL)
    try:
        for _ in range(50):
            if process.poll() is not None:raise RuntimeError("Control pilot exited")
            try:request("health");break
            except (OSError,urllib.error.URLError):time.sleep(.1)
        else:raise RuntimeError("Control pilot failed to start")
        # Same-directory lock prevents another native pilot.
        assert subprocess.run(argv,env=env,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,timeout=5).returncode!=0
        cmd={"source":"wifi:allowed","expected":False,"value":True}
        request("devices/switch",cmd,status=401)
        viewer=request("auth/login",{"username":"member","password":password})["access_token"]
        request("devices/switch",cmd,token=viewer,status=403)
        admin=request("auth/login",{"username":"admin","password":password})["access_token"]
        assert request("auth/session",token=admin)["control_enabled"] is True
        request("devices/switch",cmd,token=admin,marker=False,status=403)
        request("devices/switch",cmd,token=admin,status=409)
        request("devices/switch",dict(cmd,source="wifi:hidden"),token=admin,status=403)
        request("devices/switch",dict(cmd,value=False),token=admin,status=400)
        request("devices/switch",dict(cmd,value="true"),token=admin,status=422)
        request("auth/logout",{},token=admin)
        request("devices/switch",cmd,token=admin,status=401)
        with sqlite3.connect(db2) as c:
            assert c.execute("SELECT COUNT(*) FROM events").fetchone()[0]==0
            assert c.execute("SELECT dps FROM devices WHERE id='allowed'").fetchone()[0]=='{"1":true}'
        print("CONTROL TLS PASS: opt-in, lock, auth, ACL, marker, stale state, allowlist, strict bool, logout; zero commands sent")
    finally:
        process.terminate()
        try:process.wait(timeout=5)
        except subprocess.TimeoutExpired:process.kill();process.wait()
