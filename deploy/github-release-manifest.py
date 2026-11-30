#!/usr/bin/python3
"""Generate the exact manifest consumed by the current signed web updater."""
import hashlib,json,pathlib,re,sys
p=pathlib.Path(sys.argv[1])
version,commit,arch=sys.argv[2:5]
assert re.fullmatch(r'(0|[1-9][0-9]{0,8})\.(0|[1-9][0-9]{0,8})\.(0|[1-9][0-9]{0,8})',version)
assert re.fullmatch(r'[0-9a-f]{40}',commit)
assert arch in ('x86_64','aarch64')
assert 0<p.stat().st_size<=128*1024*1024
with p.open('rb') as f:
    digest=hashlib.file_digest(f,'sha256').hexdigest()
schema=int(re.search(r'pub const SCHEMA_VERSION: i64 = (\d+);',pathlib.Path('rust-core/src/storage.rs').read_text())[1])
m=dict(version=version,commit=commit,architecture=arch,schema=schema,bytes=p.stat().st_size,sha256=digest)
p.with_name(p.name+'.manifest.json').write_text(json.dumps(m,separators=(',',':')))
