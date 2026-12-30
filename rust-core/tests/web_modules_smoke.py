"""Exercise source assembly and reject stale output on a disposable copy."""
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

source = Path(__file__).resolve().parents[2] / "app"
with tempfile.TemporaryDirectory() as temp:
    app = Path(temp) / "app"
    shutil.copytree(source / "src", app / "src")
    shutil.copyfile(source / "build.py", app / "build.py")
    build = [sys.executable, str(app / "build.py")]
    subprocess.run(build, check=True)
    output = app / "index.html"
    original = output.read_bytes()
    assert original == (source / "index.html").read_bytes()
    subprocess.run([*build, "--check"], check=True)
    for name in ("site-plan.js", "theme.css"):
        with (app / "src" / name).open("ab") as f:
            f.write(b"/* smoke */\n")
        stale = subprocess.run([*build, "--check"], capture_output=True)
        assert stale.returncode != 0 and b"is stale" in stale.stderr
        assert output.read_bytes() == original
        subprocess.run(build, check=True)
        original = output.read_bytes()
        subprocess.run([*build, "--check"], check=True)
    assert original.count(b"/* smoke */") == 2
print("WEB MODULES PASS: reproducible assembly, stale JS/CSS detected without edits")
