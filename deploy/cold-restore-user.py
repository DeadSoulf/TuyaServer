#!/usr/bin/env python3
"""Start restored user services in an ephemeral Linux network/PID/mount namespace.

No host runtime service changes and no physical device traffic. Requires working
unprivileged user namespaces, iproute2, util-linux and curl. Never runs as host root.
"""
import argparse
import importlib.util
import ipaddress
import json
import os
from pathlib import Path
import shutil
import socket
import sqlite3
import hashlib
import secrets
import struct
import zlib
import threading
import subprocess
import sys
import tempfile
import time


def run(*args, **kwargs):
    return subprocess.run(args, check=True, timeout=15, **kwargs)


def namespace(kind):
    return os.readlink(f"/proc/self/ns/{kind}")


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def wait_for(p, check):
    for _ in range(50):
        require(p.poll() is None, "Restored service exited before readiness")
        if check():
            return
        time.sleep(0.2)
    raise RuntimeError("Restored service readiness timeout")


def curl(url, ca, *args):
    return subprocess.run(
        ["curl", "--noproxy", "*", "--silent", "--show-error", "--max-time", "2",
         "--cacert", str(ca), *args, url], capture_output=True, timeout=4)


def prepare_driver_projection(db):
    """Use synthetic credentials exclusively on the already isolated copy."""
    password = secrets.token_urlsafe(24)
    salt = secrets.token_bytes(16)
    digest = hashlib.scrypt(password.encode(), salt=salt, n=32768, r=8, p=3,
                            dklen=64, maxmem=128*1024*1024)
    stored = "scrypt-v2:" + salt.hex() + ":" + digest.hex()
    with sqlite3.connect(db / "tuyaserver.sqlite3") as c:
        require(c.execute("UPDATE admin SET password=? WHERE id=1", (stored,)).rowcount == 1,
                "Fixture owner missing")
        grants = {}
        for (account,) in c.execute("SELECT username FROM users WHERE enabled=1 AND role IN ('operator','viewer') ORDER BY username").fetchall():
            c.execute("UPDATE users SET password=? WHERE username=?", (stored, account))
            grants[account] = {r[0] for r in c.execute("SELECT source FROM family_access WHERE username=? AND level='view'", (account,))}
        relays = c.execute("SELECT count(*) FROM zigbee_nodes n JOIN devices d ON d.id=n.gateway_id WHERE d.category='wg2' AND n.category='kg' AND n.product='LnAjU2Xj3hTvIHQ1'").fetchone()[0]
        scenes = c.execute("SELECT count(*) FROM zigbee_nodes n JOIN devices d ON d.id=n.gateway_id WHERE d.category='wg2' AND n.category='wxkg' AND n.product IN ('tzvbimpq','sj7jbgks')").fetchone()[0]
    c.close()
    return password, grants, relays, scenes


def check_driver_projection(url, ca, fixture):
    """Read-only authenticated API projection, no physical writes or traffic."""
    password, grants, expected_relays, expected_scenes = fixture
    def read_devices(account):
        login = curl(url + "/api/v1/auth/login", ca, "-H", "Content-Type: application/json",
                     "-H", "X-Tuya-Request: 1", "--data-binary",
                     json.dumps({"username": account, "password": password}))
        require(login.returncode == 0, "Fixture login transport")
        token = json.loads(login.stdout).get("access_token")
        require(isinstance(token, str) and bool(token), "Fixture login denied")
        result = curl(url + "/api/v1/devices", ca, "-H", "Authorization: Bearer " + token)
        require(result.returncode == 0, "Fixture devices transport")
        data = json.loads(result.stdout).get("devices")
        require(isinstance(data, list), "Fixture devices response")
        require(all(not d.get("actions", {}).get("switch", False) for d in data),
                "Control active in network-isolated test")
        return data
    rows = read_devices("admin")
    relays = [d for d in rows if d.get("transport") == "zigbee" and d.get("kind") == "relay"]
    scenes = [d for d in rows if d.get("transport") == "zigbee" and d.get("kind") in ("scene2", "scene3")]
    require(len(relays) == expected_relays and len(scenes) == expected_scenes,
            "Fixture installed device inventory mismatch")
    require(all(d.get("driver", {}).get("source") == "signed_builtin"
                and d["driver"]["control_eligible"] is True for d in relays), "Relay driver missing")
    require(all(d.get("driver", {}).get("control_eligible") is False for d in scenes),
            "Scene incorrectly write-capable")
    denied = 0
    checked = 0
    for account, views in grants.items():
        for d in read_devices(account):
            if d.get("id") in views and d.get("driver", {}).get("control_eligible") is True:
                require(d.get("actions", {}).get("switch_reason") == "view_only",
                        "View-only reason missing from actual snapshot")
                checked += 1
            denied += d.get("actions", {}).get("switch_reason") == "view_only"
    print(f"Actual snapshot mobile projection PASS: {len(relays)} relay drivers, {len(scenes)} scene inputs, "
          f"{denied} view-only reasons ({checked} expected grants checked); zero switching", flush=True)


def check_driver_registration(url, ca, db, fixture):
    """Synthetic UDP and registration only inside the private loopback namespace."""
    password = fixture[0]
    a, b = "192.0.2.4", "192.0.2.5"
    first, second = "fixture-" + secrets.token_hex(8), "fixture-" + secrets.token_hex(8)
    with sqlite3.connect(db / "tuyaserver.sqlite3") as c:
        require(c.execute("SELECT count(*) FROM devices WHERE id IN (?,?) OR address IN (?,?)",
                          (first, second, a, b)).fetchone()[0] == 0, "Fixture identity collision")
    c.close()
    login = curl(url + "/api/v1/auth/login", ca, "-H", "Content-Type: application/json",
                 "-H", "X-Tuya-Request: 1", "--data-binary",
                 json.dumps({"username": "admin", "password": password}))
    token = json.loads(login.stdout).get("access_token")
    require(login.returncode == 0 and isinstance(token, str) and bool(token), "Fixture login failed")
    def api(path, body=None):
        cmd = ["curl", "--noproxy", "*", "--silent", "--show-error", "--fail",
               "--max-time", "20", "--cacert", str(ca), "-H", "Authorization: Bearer " + token]
        if body is not None:
            cmd += ["-H", "Content-Type: application/json", "-H", "X-Tuya-Request: 1",
                    "--data-binary", json.dumps(body)]
        r = subprocess.run(cmd + [url + path], capture_output=True, timeout=23)
        require(r.returncode == 0, "Fixture API rejected " + path)
        return json.loads(r.stdout)
    payload = json.dumps({"gwId": first, "ip": a, "version": "3.5",
                          "productKey": "jdj6ccklup7btq3a"}).encode()
    # Valid plaintext 55aa discovery framing. Synthetic identity has no key.
    prefix = struct.pack("!IIIII", 0x55aa, 1, 19, len(payload)+12, 0) + payload
    packet = prefix + struct.pack("!II", zlib.crc32(prefix), 0xaa55)
    stopped = threading.Event()
    failures = []
    def announce():
        try:
            with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock:
                sock.bind((a, 0))
                for _ in range(25):
                    if stopped.wait(0.25):
                        return
                    sock.sendto(packet, ("127.0.0.1", 6666))
        except OSError as e:
            failures.append(type(e).__name__)
    thread = threading.Thread(target=announce, daemon=True)
    thread.start()
    try:
        result = api("/api/v1/devices/scan", {})
    finally:
        stopped.set()
        thread.join(timeout=2)
    require(not failures and not thread.is_alive(), "Synthetic advertisement sender failed")
    found = [d for d in result.get("devices", []) if d.get("id") == first]
    require(len(found)==1 and found[0].get("verified") is False
            and found[0].get("driver_hint", {}).get("match") == "product_hint"
            and found[0]["driver_hint"]["control_eligible"] is False, "Scan did not return safe candidate")
    for ident, address in ((first,a),(second,b)):
        require(api("/api/v1/devices/add", {"id":ident,"name":"Isolated fixture",
                   "address":address,"version":"3.5","local_key":""}).get("ok") is True,
                "Fixture registration failed")
    rows = api("/api/v1/devices")["devices"]
    hints = {d.get("id"): d for d in rows}
    candidate, unknown = hints.get("wifi:"+first,{}),hints.get("wifi:"+second,{})
    require(candidate.get("driver",{}).get("identity_source")=="passive_udp_hint"
            and candidate["driver"]["match"]=="product_hint"
            and candidate["driver"]["state"]=="credentials_required"
            and not candidate["driver"]["control_eligible"]
            and not candidate.get("actions",{}).get("switch",False),
            "Discovery hint lost after add or incorrectly trusted")
    require(unknown.get("driver",{}).get("match")=="unknown"
            and not unknown.get("actions",{}).get("switch",False), "Unobserved identity gained a hint")
    with sqlite3.connect(db / "tuyaserver.sqlite3") as c:
        identity = c.execute("SELECT product,model,local_key FROM devices WHERE id=?", (first,)).fetchone()
        require(identity == (None,None,None), "Synthetic registration changed native identity")
        saved = c.execute("SELECT address,version,product FROM device_driver_hints WHERE device_id=?", (first,)).fetchone()
        require(saved == (a,"3.5","jdj6ccklup7btq3a"), "Separate persisted hint missing")
        require(c.execute("SELECT count(*) FROM device_driver_hints WHERE device_id=?", (second,)).fetchone()[0]==0,
                "Unobserved device got persisted hint")
    c.close()
    print("Discovery-to-registration PASS: exact observed hint retained, unobserved device unknown, no key or write grant",flush=True)


def inner(stage, host_home, host_net, host_pid, host_mnt, projection=False, registration=False):
    require(os.getuid() == 0 and os.getpid() == 1, "Expected private mapped root/PID 1")
    require(all(namespace(kind) != old for kind, old in
                (("net", host_net), ("pid", host_pid), ("mnt", host_mnt))),
            "Namespace isolation missing")
    run("mount", "--make-rprivate", "/")
    home = stage / "home"
    home.mkdir(mode=0o700)
    # Hide the live service user's files and host IPC endpoints. All explicit
    # paths below point exclusively into the restored tree.
    run("mount", "--bind", str(home), str(host_home))
    run("mount", "-t", "tmpfs", "-o", "size=4m,mode=755", "none", "/run")
    links = json.loads(run("ip", "-j", "link", stdout=subprocess.PIPE).stdout)
    require([link["ifname"] for link in links] == ["lo"], "Non-loopback network present")
    run("ip", "link", "set", "lo", "up")
    for family in ("-4", "-6"):
        require(not run("ip", family, "route", "show", "default", stdout=subprocess.PIPE).stdout.strip(),
                "Default route present")
    restored = stage / "snapshot"
    db, core, noise = (restored / x for x in ("data", "core", "noise"))
    edge = home / ".local/share/tuyaserver-edge"
    edge.parent.mkdir(parents=True, mode=0o700)
    (restored / "edge").rename(edge)
    for folder in ("nodes", "registry", "inventory", "requests", "results"):
        (edge / folder).mkdir(mode=0o700, exist_ok=True)
    require(not any((edge / "requests").iterdir()) and not any((edge / "results").iterdir()),
            "Transient discovery state must not be restored")
    # Explicitly disable automatic external OAuth on the COPY only.
    (db / "yandex-live.enabled").unlink(missing_ok=True)
    env = {"PATH": "/usr/bin:/bin", "HOME": str(home), "LANG": "C.UTF-8",
           "TUYA_RUST_PRODUCTION": "1", "TUYA_RUST_COMBINED": "1",
           "TUYA_RUST_BIND_IPV4": "127.0.0.1", "TUYA_RUST_HTTPS_HOSTS": "restore.invalid",
           "TUYA_NETWORKS": "", "TUYA_PREVIEW_WEB_UI": str(core / "index.html"),
           "TUYA_NOISE_DIR": str(noise), "TUYA_NOISE_BACKEND_PORT": "8080",
           "TUYA_NOISE_LOCAL_CERT": str(core / "cert.pem")}
    binary = core / "tuyaserver-core"
    if registration:
        run("ip", "addr", "add", "192.0.2.4/32", "dev", "lo")
        env["TUYA_NETWORKS"] = "192.0.2.0/24"
        env["TUYA_PREVIEW_ADMIN_WRITE"] = "1"
        env["TUYA_RUST_COMBINED_WRITE"] = "1"
    fixture = prepare_driver_projection(db) if projection or registration else None
    for args in (("check", db / "tuyaserver.sqlite3"),
                 ("check-vault", db / "tuyaserver.sqlite3", db / "master.key")):
        run(str(binary), *(str(x) for x in args), env=env, stdout=subprocess.DEVNULL)
    versions = [run(str(p), "--version", env=env, stdout=subprocess.PIPE).stdout.decode().strip()
                for p in (binary, noise / "tuyaserver-noise", edge / "tuyaserver-edge")]
    require(all(v and len(v) <= 32 for v in versions), "Invalid restored version")
    hub = json.loads((edge / "hub.json").read_text())
    ip = ipaddress.ip_address(hub["Host"])
    require(ip.is_loopback or ip.is_private, "Hub IP is not private")
    if not ip.is_loopback:
        run("ip", "addr", "add", f"{ip}/{ip.max_prefixlen}", "dev", "lo")
    endpoint = f"[{ip}]" if ip.version == 6 else str(ip)
    ca = stage / "hub-ca.pem"
    ca.write_text(hub["CA"])
    rows = json.loads(run(str(edge / "tuyaserver-edge"), "status", str(edge),
                          env=env, stdout=subprocess.PIPE).stdout)
    devices = sum(len(json.loads(p.read_text())) for p in (edge / "inventory").glob("*.json"))
    processes = []
    try:
        def start(label, *args):
            with (stage / (label + ".log")).open("wb") as log:
                p = subprocess.Popen([str(a) for a in args], cwd=stage, env=env,
                                     stdout=log, stderr=subprocess.STDOUT)
            processes.append(p)
            return p

        core_p = start("core", binary, "serve-production", db / "tuyaserver.sqlite3", "8080",
                       core / "cert.pem", core / "key.pem", db / "master.key", "--exclusive")
        url = "https://127.0.0.1:8080"
        def core_ready():
            res = curl(url + "/api/health", core / "cert.pem")
            if res.returncode:
                return False
            try:
                h = json.loads(res.stdout)
            except ValueError:
                return False
            require(h.get("status") == "ok" and h.get("production") is True
                    and h.get("version") == versions[0] and h.get("control_enabled") is False,
                    "Core health or physical-control isolation failed")
            return True
        wait_for(core_p, core_ready)
        for path in ("/api/devices", "/api/edge/nodes"):
            res = curl(url + path, core / "cert.pem", "-o", "/dev/null", "-w", "%{http_code}")
            require(res.returncode == 0 and res.stdout == b"401", "API authorization failure")
        print(f"Core {versions[0]} health, vault, no physical control, unauthenticated API PASS", flush=True)
        if fixture is not None:
            check_driver_projection(url, core / "cert.pem", fixture)
        if registration:
            check_driver_registration(url, core / "cert.pem", db, fixture)

        noise_p = start("noise", noise / "tuyaserver-noise", "serve", "8181")
        def noise_ready():
            try:
                with socket.create_connection(("127.0.0.1", 8181), 0.5):
                    return True
            except OSError:
                return False
        wait_for(noise_p, noise_ready)
        print(f"Noise {versions[1]} restored listener PASS", flush=True)

        hub_p = start("edge", edge / "tuyaserver-edge", "serve", edge, f"{endpoint}:9443")
        def hub_ready():
            try:
                with socket.create_connection((str(ip), 9443), 0.5):
                    return True
            except OSError:
                return False
        wait_for(hub_p, hub_ready)
        hub_url = f"https://{endpoint}:9443/v1/report"
        require(curl(hub_url, ca).returncode != 0, "Hub accepted TLS without a client certificate")
        # Read-only replay: same stored sequence is accepted without changing
        # registry state for non-revoked nodes; revoked certificate is refused.
        checked = 0
        for row in rows:
            report = row["Report"]
            if not report.get("seq", report.get("Seq", 0)):
                continue
            node = json.loads((edge / "nodes" / (row["Node"] + ".json")).read_text())
            cert, key = stage / "test-client.pem", stage / "test-client.key"
            cert.write_text(node["Cert"])
            key.write_text(node["Key"])
            res = curl(hub_url, ca, "--cert", str(cert), "--key", str(key),
                       "-H", "Content-Type: application/json", "--data-binary", json.dumps(report),
                       "-o", "/dev/null", "-w", "%{http_code}")
            expected = b"403" if row["Revoked"] else b"204"
            require(res.returncode == 0 and res.stdout == expected, "Hub replay or revocation failure")
            cert.unlink()
            key.unlink()
            checked += 1
        actual_rows = json.loads(run(str(edge / "tuyaserver-edge"), "status", str(edge),
                                     env=env, stdout=subprocess.PIPE).stdout)
        require(actual_rows == rows, "Replay altered restored registry")
        print(f"Edge {versions[2]} mTLS, {len(rows)} registrations, {devices} inventory records, "
              f"{checked} read-only replay checks PASS", flush=True)
        require(all(p.poll() is None for p in processes), "Restored service unexpectedly exited")
    finally:
        for p in reversed(processes):
            if p.poll() is None:
                p.terminate()
        for p in reversed(processes):
            try:
                p.wait(timeout=3)
            except subprocess.TimeoutExpired:
                p.kill()
                p.wait(timeout=3)


def outer(backup, projection=False, registration=False):
    require(os.getuid() != 0, "Use original unprivileged service account")
    host_home = Path.home().resolve()
    require(host_home.is_dir() and host_home != Path("/"), "Invalid service home")
    spec = importlib.util.spec_from_file_location("backup", Path(__file__).with_name("full-backup-user.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    require(mod.verify_files(backup) > 0, "Backup verification failed")
    require((backup / "noise").is_dir() and (backup / "edge").is_dir(),
            "Core, Noise and Edge backup required")
    with tempfile.TemporaryDirectory(prefix="tuya-cold-restore-", dir="/tmp") as tmp:
        stage = Path(tmp)
        mod.copy_tree(backup, stage / "snapshot")
        mod.verify_files(stage / "snapshot")
        mod.check_credentials(stage / "snapshot")
        require(mod.check_edge(stage / "snapshot") is not None, "Edge integrity verification failed")
        script = stage / "cold-restore.py"
        shutil.copyfile(__file__, script)
        command = ["unshare", "--user", "--map-root-user", "--mount", "--net", "--pid",
                   "--fork", "--kill-child", "--mount-proc", sys.executable, str(script),
                   "--inside", str(stage), str(host_home), namespace("net"), namespace("pid"), namespace("mnt")]
        if registration:
            command.append("--driver-registration")
        elif projection:
            command.append("--driver-projection")
        subprocess.run(command, check=True, timeout=90)
    print("Isolated cold-start PASS; temporary restored files removed. No off-host restore proven.")


if __name__ == "__main__":
    os.umask(0o077)
    if len(sys.argv) in (7, 8) and sys.argv[1] == "--inside":
        require(len(sys.argv) == 7 or sys.argv[7] in ("--driver-projection","--driver-registration"), "Invalid inner option")
        inner(Path(sys.argv[2]), Path(sys.argv[3]), *sys.argv[4:7], projection=len(sys.argv) == 8, registration=len(sys.argv) == 8 and sys.argv[7]=="--driver-registration")
    else:
        p = argparse.ArgumentParser(description=__doc__)
        p.add_argument("backup", type=Path)
        p.add_argument("--driver-projection", action="store_true", help="Read-only driver and account tests with synthetic credentials on a private copy (Core >=1.1.88)")
        p.add_argument("--driver-registration", action="store_true", help="Synthetic discovery and registration on a private backup copy, no real network/device writes (Core >=1.1.89)")
        args = p.parse_args()
        outer(args.backup, args.driver_projection, args.driver_registration)
