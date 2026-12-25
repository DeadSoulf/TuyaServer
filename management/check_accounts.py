"""Run additional Web, mobile and account checks on an isolated synthetic home."""
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def main(binary):
    binary = Path(binary).resolve(strict=True)
    ui = ROOT / "app/index.html"
    version = subprocess.check_output([binary, "--version"], text=True, timeout=5).strip()
    if f'version = "{version}"' not in (ROOT / "rust-core/Cargo.toml").read_text().splitlines():
        raise SystemExit("Build a matching candidate first")
    with tempfile.TemporaryDirectory(prefix="tuya-accounts-") as tmp:
        home = Path(tmp)
        env = dict(os.environ, HOME=tmp, NO_PROXY="*", no_proxy="*")
        subprocess.run([binary, "init", home], check=True, timeout=20,
                       stdout=subprocess.DEVNULL, env=env)
        db = home / "tuyaserver.sqlite3"
        with sqlite3.connect(db) as c:
            c.execute("INSERT INTO devices(id,name,protocol) VALUES('a','A','3.3')")
            c.execute("INSERT INTO devices(id,name,protocol,category) VALUES('b','B','3.5','wg2')")
            c.execute("INSERT INTO devices(id,name,protocol,model,product) "
                      "VALUES('c','C','3.3','TO-Q-SY1-JWT','jdj6ccklup7btq3a')")
            c.execute("INSERT INTO zigbee_nodes(gateway_id,cid,name,category,product) "
                      "VALUES('b','relay','relay','kg','LnAjU2Xj3hTvIHQ1')")
        c.close()
        for name, args in [("admin", [ui, db]), ("personal", [ui, db]),
                           ("web", [ui, db]), ("mobile", [db]),
                           ("tls", []), ("yandex_rooms", [ui])]:
            script = ROOT / "rust-core/tests" / f"{name}_smoke.py"
            subprocess.run([sys.executable, script, binary, *args], env=env,
                           check=True, cwd=ROOT, timeout=90)
            print(f"PASS {name}", flush=True)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("Usage: python3 management/check_accounts.py CANDIDATE_CORE")
    main(sys.argv[1])
