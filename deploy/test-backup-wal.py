"""Exercise the candidate backup command against a busy synthetic WAL database."""
import sqlite3
import subprocess
import sys
import tempfile
import time
from pathlib import Path

with tempfile.TemporaryDirectory() as directory:
    source = Path(directory) / "source.db"
    target = Path(directory) / "copy.db"
    db = sqlite3.connect(source, isolation_level=None)
    assert db.execute("pragma journal_mode=wal").fetchone() == ("wal",)
    db.executescript("""
        pragma user_version=22;
        create table counters(id integer primary key, value integer);
        insert into counters values(1,0);
        create table padding(data blob);
        insert into padding values(zeroblob(16777216));
        insert into counters values(2,0);
    """)
    with subprocess.Popen([sys.argv[1], "backup", source, target]) as proc:
        deadline = time.monotonic() + 12
        writes = 0
        while proc.poll() is None:
            if time.monotonic() >= deadline:
                proc.kill()
                raise TimeoutError("backup stalled under writes")
            db.execute("update counters set value=value+1")
            writes += 1
            time.sleep(0.005)
        assert proc.returncode == 0 and writes > 1
    db.close()
    copy = sqlite3.connect(target)
    assert copy.execute("pragma integrity_check").fetchall() == [("ok",)]
    values = copy.execute("select value from counters order by id").fetchall()
    assert len(values) == 2 and values[0] == values[1] and values[0][0] < writes
    assert copy.execute("select length(data) from padding").fetchone() == (16777216,)
    copy.close()
    print("WAL snapshot PASS, concurrent commits:", writes)
