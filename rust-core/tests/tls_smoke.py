#!/usr/bin/env python3
"""TLS smoke test of the Rust preview with synthetic SQLite data; no production DB."""
import hashlib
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
            CREATE TABLE devices(id TEXT PRIMARY KEY,category TEXT);
            CREATE TABLE zigbee_nodes(gateway_id TEXT);
            INSERT INTO device_favorites VALUES('wifi:owner');
            INSERT INTO user_favorites VALUES('member','wifi:allowed'),('member','wifi:hidden');
            INSERT INTO family_access VALUES('member','wifi:allowed','view');
            INSERT INTO system_timezone VALUES(1,'Europe/Kyiv');
        """)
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
        request("favorites", {"source":"wifi:allowed","enabled":False}, token=token, status=405)
        request("devices/switch", {"source":"wifi:allowed","expected":False,"value":True}, token=token, status=404)
        assert request("auth/logout", {}, token=token) == {"ok":True}
        request("auth/session", token=token, status=401)
        reply = request("auth/login", {"username":"member","password":password})
        with sqlite3.connect(db) as c:
            c.execute("UPDATE users SET revision=2 WHERE username='member'")
        request("auth/session", token=reply["access_token"], status=401)
        print("TLS smoke PASS: verified TLS, health, login, marker, session, ACL favorites, logout, revocation, no write endpoints")
    finally:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
