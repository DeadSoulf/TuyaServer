"""Build and verify a reproducible single-platform Docker save archive."""
import argparse
import gzip
import hashlib
import io
import json
import os
from pathlib import Path
import re
import struct
import tarfile
import tempfile

TAG = "tuyaserver-edge:0.1.3"
PLATFORMS = {"amd64": (2, 62), "arm64": (2, 183), "armv5": (1, 40), "armv7": (1, 40)}


def check_elf(data, platform):
    cls, machine = PLATFORMS[platform]
    if len(data) < 64 or data[:7] != b"\x7fELF" + bytes([cls, 1, 1]):
        raise ValueError("Expected little-endian ELF for " + platform)
    if struct.unpack_from("<HH", data, 16) != (2, machine):
        raise ValueError("Wrong architecture or non-executable ELF")
    if cls == 1:
        # Both GOARM targets share EM_ARM. Check embedded Go build settings.
        match = re.search(rb"build\s+GOARM=([0-9]+)(?:,|\n)", data)
        if not match or match[1].decode() != platform[-1]:
            raise ValueError("Missing or mismatched GOARM build setting")
        offset, = struct.unpack_from("<I", data, 28)
        size, count = struct.unpack_from("<HH", data, 42)
    else:
        offset, = struct.unpack_from("<Q", data, 32)
        size, count = struct.unpack_from("<HH", data, 54)
    if size != (32 if cls == 1 else 56) or offset + size * count > len(data):
        raise ValueError("Invalid ELF program headers")
    types = {struct.unpack_from("<I", data, offset + size * i)[0] for i in range(count)}
    if 1 not in types or {2, 3} & types:
        raise ValueError("A static executable without an interpreter is required")


def digest(data):
    return hashlib.sha256(data).hexdigest()


def encode(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":")).encode()


def add(tar, name, data=b"", mode=0o644, directory=False):
    entry = tarfile.TarInfo(name)
    if directory:
        entry.type = tarfile.DIRTYPE
    entry.size = len(data)
    entry.mode = mode
    tar.addfile(entry, io.BytesIO(data))


def build(data, platform, output):
    check_elf(data, platform)
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w", format=tarfile.USTAR_FORMAT) as tar:
        add(tar, "data", mode=0o700, directory=True)
        add(tar, "edge", data, 0o755)
    layer = buf.getvalue()
    lid = digest(layer)
    arch, _, variant = platform.partition("v")
    config = {
        "architecture": arch, "os": "linux",
        "config": {"Entrypoint": ["/edge"], "WorkingDir": "/"},
        "rootfs": {"type": "layers", "diff_ids": ["sha256:" + lid]},
        "history": [{"created_by": "COPY edge /edge"}],
    }
    if variant:
        config["variant"] = "v" + variant
    blob = encode(config)
    cname = digest(blob) + ".json"
    lname = lid + "/layer.tar"
    manifest = [{"Config": cname, "RepoTags": [TAG], "Layers": [lname]}]
    repo, tag = TAG.split(":")
    with tempfile.NamedTemporaryFile(dir=output.parent, delete=False) as tmp:
        name = Path(tmp.name)
    try:
        with open(name, "wb") as raw, gzip.GzipFile(filename="", fileobj=raw, mode="wb", mtime=0) as gz:
            with tarfile.open(fileobj=gz, mode="w|", format=tarfile.USTAR_FORMAT) as tar:
                add(tar, cname, blob)
                add(tar, lid, directory=True, mode=0o755)
                add(tar, lid + "/VERSION", b"1.0")
                add(tar, lid + "/json", encode({"id": lid, "os": "linux", "architecture": arch, "config": config["config"]}))
                add(tar, lname, layer)
                add(tar, "manifest.json", encode(manifest))
                add(tar, "repositories", encode({repo: {tag: lid}}))
        with tarfile.open(name, "r:gz") as tar:
            if json.load(tar.extractfile("manifest.json")) != manifest:
                raise ValueError("Manifest mismatch")
            cfg = tar.extractfile(cname).read()
            if digest(cfg) + ".json" != cname or json.loads(cfg) != config:
                raise ValueError("Config mismatch")
            recovered = tar.extractfile(lname).read()
            if "sha256:" + digest(recovered) != config["rootfs"]["diff_ids"][0]:
                raise ValueError("Layer mismatch")
            with tarfile.open(fileobj=io.BytesIO(recovered)) as fs:
                if fs.getnames() != ["data", "edge"] or not fs.getmember("data").isdir():
                    raise ValueError("Unexpected filesystem")
                if fs.getmember("edge").mode != 0o755 or fs.extractfile("edge").read() != data:
                    raise ValueError("Executable mismatch")
        os.replace(name, output)
    finally:
        name.unlink(missing_ok=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("platform", choices=PLATFORMS)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    if args.binary.resolve() == args.output.resolve():
        parser.error("Choose a distinct output path")
    build(args.binary.read_bytes(), args.platform, args.output)
    print(digest(args.output.read_bytes()), args.output)
