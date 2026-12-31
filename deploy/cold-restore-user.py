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


def inner(stage, host_home, host_net, host_pid, host_mnt):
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


def outer(backup):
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
        subprocess.run(command, check=True, timeout=90)
    print("Isolated cold-start PASS; temporary restored files removed. No off-host restore proven.")


if __name__ == "__main__":
    os.umask(0o077)
    if len(sys.argv) == 7 and sys.argv[1] == "--inside":
        inner(Path(sys.argv[2]), Path(sys.argv[3]), *sys.argv[4:])
    else:
        p = argparse.ArgumentParser(description=__doc__)
        p.add_argument("backup", type=Path)
        outer(p.parse_args().backup)
