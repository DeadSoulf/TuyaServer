"""Build the self-contained Web page without a bundler or network access.

Edit app/src, then run python3 app/build.py. Commit index.html with the sources.
The deployment and CSP code consume one inline stylesheet and one classic script.
"""
import argparse
from pathlib import Path

APP = Path(__file__).resolve().parent
SRC = APP / "src"
OUTPUT = APP / "index.html"

# Both cascade order and initialization order matter. Keep the classic shared
# script scope until features have explicit imports and exports.
PARTS = {
    "styles": ("base.css", "theme.css", "navigation.css"),
    "scripts": (
        "session.js", "devices.js", "metrics.js", "automation.js",
        "site-plan.js", "diagnostics.js", "cameras.js", "edge.js",
        "settings.js", "dashboard.js",
    ),
}


def assemble(src=SRC):
    files = {name for names in PARTS.values() for name in names}
    extra = {p.name for p in src.iterdir() if p.suffix in {".css", ".js"}} - files
    if extra:
        raise ValueError(f"Unregistered Web sources: {sorted(extra)}")
    page = (src / "page.html").read_bytes()
    for name, paths in PARTS.items():
        marker = f"/* @{name} */\n".encode()
        if page.count(marker) != 1:
            raise ValueError(f"Expected exactly one {name} marker in page.html")
        parts = []
        for path in paths:
            part = (src / path).read_bytes()
            if not part.endswith(b"\n"):
                raise ValueError(f"Missing final newline in {path}")
            parts.append(part)
        page = page.replace(marker, b"".join(parts))
    return page


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="Detect stale output without writing")
    args = parser.parse_args()
    result = assemble()
    if args.check:
        if not OUTPUT.exists() or OUTPUT.read_bytes() != result:
            parser.error("app/index.html is stale. Run python3 app/build.py")
    else:
        OUTPUT.write_bytes(result)


if __name__ == "__main__":
    main()
