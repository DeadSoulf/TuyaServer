#!/usr/bin/env python3
"""Synthetic scheduler regression. No real services or network."""
from pathlib import Path
from types import SimpleNamespace
import os
import sys
import tempfile
import test_runner as r

assert r.classify({"app/src/site-plan.js","app/build.py","app/src/base.css"})=="web"
assert r.classify(set())=="plan"
assert r.classify({"docs/FRIGATE.md","management/TASKS.json"})=="plan"
assert r.classify({"app/index.html","rust-core/tests/map_fit_smoke.js"})=="web"
assert r.classify({"rust-core/src/web_cameras.rs"})=="fixtures"
assert r.classify({"app/index.html","android/AndroidManifest.xml"})=="fixtures"
assert r.classify({"management/test_runner.py"})=="fixtures"
quick,fixtures=r.catalogue(None)
assert len({t.name for t in quick+fixtures})==len(quick+fixtures)
assert {t.name for t in fixtures} >= {"verify_relay","verify_streams_api","video_api","device_order","camera_path","github_update","backup_control","backup_daily","backup_encrypted"}
assert "web_modules" in {t.name for t in quick}
assert "web_ptz_hold_smoke" in {t.name for t in quick}
_,with_probe=r.catalogue(Path("candidate-core-for-tests"))
assert {t.name for t in with_probe if "candidate-core-for-tests" in t.command}==r.CORE_TESTS
assert {"ptz_api","hikvision_api"} <= r.CORE_TESTS
args=SimpleNamespace(ci=False)
with tempfile.TemporaryDirectory(prefix="runner-unit-") as directory:
    root=Path(directory)
    def invoke(name,source,timeout=5,allow=False,ci=False):
        return r.run(r.Test(name,(sys.executable,"-c",source),timeout,False,allow),SimpleNamespace(ci=ci),root)
    assert invoke("pass","print('PASS')")["status"]=="PASS"
    assert invoke("fail","raise SystemExit(7)")["status"]=="FAIL"
    assert invoke("skip_local","print('SKIP: fixture unavailable')",allow=True)["status"]=="FAIL"
    assert invoke("skip_ci","print('SKIP: fixture unavailable')",allow=True,ci=True)["status"]=="SKIP"
    assert invoke("skip_unexpected","print('SKIP: unexpected')",ci=True)["status"]=="FAIL"
    assert invoke("timeout","import time; time.sleep(30)",timeout=1)["status"]=="TIMEOUT"
    os.environ["TUYA_TEST_SECRET"]="synthetic"
    try:
        assert invoke("env","import os; assert 'TUYA_TEST_SECRET' not in os.environ; assert os.environ['HOME'].startswith(os.environ['TMPDIR'])")["status"]=="PASS"
    finally:
        os.environ.pop("TUYA_TEST_SECRET")
print("RUNNER PASS: classification, unique gates, success, failure, skip policy, timeout, isolated environment")
