#!/bin/sh
# Reproduce the offline upgrade/rollback drill with two actual release executables.
# Usage: sh tests/update_smoke.sh OLD_BINARY NEW_BINARY SOURCE_SQLITE NEW_VERSION
set -eu
umask 077
[ "$#" = 4 ] || exit 2
oldbin=$(realpath "$1"); newbin=$(realpath "$2"); source=$(realpath "$3"); version=$4
script=$(cd "$(dirname "$0")/.." && pwd -P)/pilot-update.sh
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
mkdir -m700 "$tmp/rust-update-pilot" "$tmp/release"
p="$tmp/rust-update-pilot"; r="$tmp/release"
cp "$oldbin" "$p/tuyaserver-core"; cp "$newbin" "$r/tuyaserver-core"
chmod 700 "$p/tuyaserver-core" "$r/tuyaserver-core"
"$newbin" backup "$source" "$p/rust-pilot.sqlite"
digest(){ sha256sum "$1" | cut -d' ' -f1; }
old=$(digest "$p/tuyaserver-core"); new=$(digest "$r/tuyaserver-core"); dbhash=$(digest "$p/rust-pilot.sqlite")
test "$old" != "$new"
python3 - "$r" "$version" <<'PY'
import pathlib,sys,json,hashlib,platform
p=pathlib.Path(sys.argv[1]); data=(p/'tuyaserver-core').read_bytes()
(p/'manifest.json').write_text(json.dumps({'version':sys.argv[2],'sha256':hashlib.sha256(data).hexdigest(),'bytes':len(data),'schema_min':22,'schema_max':22,'architecture':platform.machine()},separators=(',',':')))
PY
openssl genpkey -algorithm ED25519 -out "$tmp/signing.pem"
openssl pkey -in "$tmp/signing.pem" -pubout -outform DER | tail -c 32 > "$tmp/trusted.pub"
openssl pkeyutl -sign -rawin -inkey "$tmp/signing.pem" -in "$r/manifest.json" -out "$r/manifest.sig"
chmod 600 "$r/manifest.json" "$r/manifest.sig"
cp "$r/tuyaserver-core" "$tmp/good"
printf X >> "$r/tuyaserver-core"
if sh "$script" install "$p" "$r" "$tmp/trusted.pub"; then echo "Tampered candidate accepted" >&2; exit 1; fi
test "$(digest "$p/tuyaserver-core")" = "$old"
test ! -e "$p/tuyaserver-core.previous"
cp "$tmp/good" "$r/tuyaserver-core"; chmod 700 "$r/tuyaserver-core"
sh "$script" install "$p" "$r" "$tmp/trusted.pub"
test "$(digest "$p/tuyaserver-core")" = "$new"
test "$(digest "$p/tuyaserver-core.previous")" = "$old"
sh "$script" rollback "$p"
test "$(digest "$p/tuyaserver-core")" = "$old"
test "$(digest "$p/rust-pilot.sqlite")" = "$dbhash"
echo 'UPDATE PASS: rejected tamper; signed upgrade and rollback; identical DB hash'
