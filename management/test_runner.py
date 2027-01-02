#!/usr/bin/env python3
"""Bounded local/CI test orchestration. Never installs or talks to real devices."""
import argparse
import concurrent.futures
import dataclasses
import hashlib
import json
import os
from pathlib import Path
import re
import signal
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
TESTS = "rust-core/tests/"
UI = "app/index.html"

@dataclasses.dataclass(frozen=True)
class Test:
    name: str
    command: tuple
    timeout: int = 60
    network: bool = False
    allow_ci_skip: bool = False

CORE_TESTS=frozenset({"verify_streams_api","camera_path","video_api","ptz_api","hikvision_api","device_order","github_update","backup_wal"})

def catalogue(binary):
    required={"update_ui_smoke","map_fit_smoke","web_connection_smoke","device_artwork_smoke",
              "zigbee_diagnostics_smoke","scenario_editor_smoke","web_diagnostics_queue_smoke",
              "web_camera_tools_smoke","web_mjpeg_verify_smoke","web_camera_credentials_smoke","archive_seek_smoke","archive_timeline_smoke","web_video_load_smoke","web_ptz_hold_smoke"}
    found={p.stem for p in (ROOT/TESTS).glob("*_smoke.js")}
    if not required <= found:
        raise RuntimeError("Missing required Web regression: "+", ".join(sorted(required-found)))
    web = [Test(p.stem, ("node", str(p.relative_to(ROOT)),
                         "." if p.stem == "device_artwork_smoke" else UI))
           for p in sorted((ROOT / TESTS).glob("*_smoke.js"))]
    py = sys.executable
    core = str(binary) if binary else ""
    fixtures = [
        Test("verify_relay", (py, TESTS+"verify_relay_smoke.py"), 100, True, True),
        Test("verify_streams_api", (py, TESTS+"verify_streams_api_smoke.py", core, UI), 150, True, True),
        Test("camera_path", (py, TESTS+"camera_path_smoke.py", core, UI), 240, True),
        Test("video_api", (py, TESTS+"video_api_smoke.py", core, UI), 240, True),
        Test("ptz_api", (py, TESTS+"ptz_api_smoke.py", core, UI), 150, True, True),
        Test("hikvision_api", (py, TESTS+"ptz_api_smoke.py", core, UI, "--hikvision"), 150, True, True),
        Test("device_order", (py, TESTS+"device_order_smoke.py", core, UI), 300, True),
        Test("github_update", (py, TESTS+"github_update_smoke.py", core), 120),
        Test("github_on_demand", (py, "deploy/test-github-on-demand.py"), 60),
        Test("unified_update", (py, "deploy/test-unified-update.py"), 60),
        Test("backup_control", ("bash", "deploy/test-backup.sh")),
        Test("backup_wal", (py, "deploy/test-backup-wal.py", core)),
        Test("backup_daily", (py, "deploy/test-daily-backup.py")),
        Test("backup_edge", (py, "deploy/test-edge-backup.py"), 60),
        Test("edge_route_prepare", (py, "deploy/test-prepare-edge-tuya.py")),
        Test("edge_route_backup", (py, "deploy/test-edge-transport-backup.py")),
        Test("edge_relay_restore", (py, "deploy/test-edge-relay-address.py")),
        Test("backup_encrypted", (py, "deploy/test-encrypted-backup.py"), 120),
    ]
    return [Test("plan", (py, "management/check_plan.py")),
            Test("test_runner", (py,"management/test_runner_smoke.py")),
            Test("web_modules", (py,TESTS+"web_modules_smoke.py"))]+web, fixtures

def classify(names):
    docs={"README.md","management/HANDOFF.md","management/STATUS.json","management/TASKS.json",
          "management/DECISIONS.md","management/ROADMAP.md"}
    relevant={p for p in names if not (p.startswith("docs/") or p in docs)}
    if not relevant: return "plan"
    if all(p in {"app/index.html", "app/build.py", TESTS+"web_modules_smoke.py"}
           or p.startswith("app/src/") or p.startswith(TESTS) and p.endswith("_smoke.js")
           for p in relevant): return "web"
    return "fixtures"

def select(args, quick, fixtures):
    if args.suite == "web":
        return quick
    if args.suite == "camera":
        return quick + fixtures[:6]
    if args.suite == "fixtures":
        return quick + fixtures
    # Conservative selection: no baseline, any unknown/core/deploy/CI change,
    # or a non-Web changed test requires the full fixture set. Docs-only
    # runs plan; HTML/JS-only runs Web. Release CI always uses fixtures.
    if not args.base:
        return quick+fixtures
    try:
        base=subprocess.check_output(["git","rev-parse","--verify","--end-of-options",args.base+"^{commit}"],cwd=ROOT,stderr=subprocess.DEVNULL,text=True).strip()
        paths = subprocess.check_output(["git","diff","--name-only","-z",base,"--"],cwd=ROOT).split(b"\0")
        paths += subprocess.check_output(["git","ls-files","--others","--exclude-standard","-z"],cwd=ROOT).split(b"\0")
        names = {os.fsdecode(p) for p in paths if p}
    except subprocess.CalledProcessError:
        return quick+fixtures
    mode=classify(names)
    return quick[:1] if mode=="plan" else quick if mode=="web" else quick+fixtures

def run(test, args, directory):
    started=time.monotonic()
    cmd=list(test.command)
    if test.network:
        if args.ci and test.allow_ci_skip:
            cmd.append("--skip-if-unavailable")
        if not args.ci:
            # Each network fixture has independent ports/loopback and no LAN.
            # If user namespaces are disabled, fail; never fall back to host.
            cmd=["/usr/bin/unshare","-Urn","--fork","--kill-child=SIGKILL",
                 "sh","-c",'/usr/sbin/ip link set lo up && exec "$@"',"fixture",*cmd]
    # Each test gets a private HOME/TMPDIR and only non-secret execution
    # variables. No ambient production configuration, proxy or signing keys.
    home=directory/(test.name+"-home")
    home.mkdir(mode=0o700)
    env={k:os.environ[k] for k in ("PATH","LANG","LC_ALL","TZ","PYTHONUTF8") if k in os.environ}
    env.update(HOME=str(home),TMPDIR=str(home),XDG_CONFIG_HOME=str(home/"config"),
               XDG_DATA_HOME=str(home/"data"),XDG_STATE_HOME=str(home/"state"))
    if args.ci: env["GITHUB_ACTIONS"]="true"
    logfile=directory/(test.name+".log")
    rc=None
    status="FAIL"
    try:
        with logfile.open("wb") as log:
            proc=subprocess.Popen(cmd,cwd=ROOT,env=env,stdin=subprocess.DEVNULL,
                                  stdout=log,stderr=subprocess.STDOUT,start_new_session=True)
            try:
                rc=proc.wait(timeout=test.timeout)
            except subprocess.TimeoutExpired:
                status="TIMEOUT"
                os.killpg(proc.pid,signal.SIGKILL)
                proc.wait()
            finally:
                # Also reap descendants if a fixture failed before cleanup.
                try: os.killpg(proc.pid,signal.SIGKILL)
                except ProcessLookupError: pass
        if rc == 0:
            with logfile.open("rb") as log:
                skipped=any(line.startswith(b"SKIP:") for line in log)
            status=("SKIP" if args.ci and test.allow_ci_skip else "FAIL") if skipped else "PASS"
    except OSError as exc:
        with logfile.open("ab") as log:
            log.write(("Runner error: "+str(exc)+"\n").encode())
    return {"name":test.name,"status":status,"seconds":round(time.monotonic()-started,2),
            "exit_code":rc,"log":str(logfile)}

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--suite",choices=("web","camera","fixtures","changed"),default="changed")
    p.add_argument("--base",help="Git baseline for changed suite")
    p.add_argument("--binary",type=Path,help="Previously built candidate Core, not production executable")
    p.add_argument("--jobs",type=int,default=2,choices=(1,2,3))
    p.add_argument("--ci",action="store_true",help="Only in GitHub-hosted clean test runners")
    p.add_argument("--list",action="store_true")
    p.add_argument("--only",action="append",default=[],help="Select a named test for local reruns; repeat as needed")
    args=p.parse_args()
    if args.ci and (os.environ.get("GITHUB_ACTIONS")!="true" or args.suite!="fixtures"):
        p.error("--ci requires the complete fixtures suite on a clean GitHub Actions runner")
    if args.binary: args.binary=args.binary.resolve()
    quick,fixtures=catalogue(args.binary)
    tests=select(args,quick,fixtures)
    if args.only:
        if args.ci: p.error("--only is not permitted for CI gates")
        names=set(args.only)
        if not names <= {t.name for t in tests}: p.error("unknown test or test outside selected suite")
        tests=[t for t in tests if t.name in names]
    if args.list:
        print("\n".join(t.name for t in tests))
        return 0
    needs_binary=any(t.name in CORE_TESTS for t in tests)
    if needs_binary:
        if not args.binary or not args.binary.is_file() or not os.access(args.binary,os.X_OK):
            p.error("fixture suite requires --binary from the integrated candidate build")
        if not args.ci and any(x in str(args.binary) for x in ("/.local/share/tuyaserver-rust-production/", "/usr/local/bin/", "/usr/bin/")):
            p.error("refusing production/system executable; supply candidate build")
        version=re.search(r'^version = "([0-9.]+)"', (ROOT/"rust-core/Cargo.toml").read_text(),re.M).group(1)
        actual=subprocess.check_output([str(args.binary),"--version"],text=True,timeout=5).strip()
        if actual!=version: p.error("candidate binary version does not match checkout")
    os.umask(0o077)
    directory=Path(tempfile.mkdtemp(prefix="tuya-test-report-"))
    started=time.monotonic()
    # Record identity, but don't claim that a version match proves source provenance.
    meta={"head":subprocess.check_output(["git","rev-parse","HEAD"],cwd=ROOT,text=True).strip(),
          "dirty":bool(subprocess.check_output(["git","status","--porcelain"],cwd=ROOT)),
          "suite":args.suite,"jobs":args.jobs,"selected":[t.name for t in tests]}
    if needs_binary:
        with args.binary.open("rb") as f: meta["binary_sha256"]=hashlib.file_digest(f,"sha256").hexdigest()
    print("Report:",directory,flush=True)
    results=[]
    with concurrent.futures.ThreadPoolExecutor(max_workers=args.jobs) as executor:
        pending={executor.submit(run,t,args,directory):t for t in tests}
        for f in concurrent.futures.as_completed(pending):
            result=f.result();results.append(result)
            print(f"{result['status']:7} {result['name']:28} {result['seconds']:7.2f}s",flush=True)
    elapsed=round(time.monotonic()-started,2)
    meta.update(wall_seconds=elapsed,serial_seconds=round(sum(x["seconds"] for x in results),2),
                results=sorted(results,key=lambda x:x["name"]))
    counts={s:sum(r["status"]==s for r in results) for s in ("PASS","FAIL","TIMEOUT","SKIP")}
    meta["counts"]=counts
    (directory/"report.json").write_text(json.dumps(meta,indent=2)+"\n")
    print("Summary:",counts,"wall",elapsed,"s; sum of test times",meta["serial_seconds"],"s",flush=True)
    if args.ci:
        for r in results:
            if r["status"] in {"FAIL","TIMEOUT","SKIP"}:
                print(r["name"]+": "+Path(r["log"]).read_text(errors="replace")[-4000:],flush=True)
    if counts["SKIP"]: print("SKIP is not a successful execution; inspect the report.",flush=True)
    return int(bool(counts["FAIL"] or counts["TIMEOUT"]))

if __name__=="__main__":
    raise SystemExit(main())
