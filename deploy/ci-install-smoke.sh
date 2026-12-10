#!/bin/bash
# Run only in a disposable, clean CI VM, never on a real controller.
set -euo pipefail
umask 077
[[ ${GITHUB_ACTIONS:-} == true && $EUID == 0 ]] || { echo 'Disposable GitHub Actions runner required' >&2; exit 2; }
bundle=$(realpath "${1:?bundle required}")
tmp=$(mktemp -d)
cleanup(){
 systemctl stop tuyaserver.service >/dev/null 2>&1 || true
 rm -rf "$tmp"
}
trap cleanup EXIT
openssl genpkey -algorithm ED25519 -out "$tmp/test-private.pem"
openssl pkey -in "$tmp/test-private.pem" -pubout -out "$tmp/test-public.pem"
# Do not overwrite or publish production release signatures.
cp "$bundle" "$tmp/test.tar.gz"
openssl pkeyutl -sign -rawin -inkey "$tmp/test-private.pem" -in "$tmp/test.tar.gz" -out "$tmp/test.tar.gz.sig"
bash install.sh --bundle "$tmp/test.tar.gz" --pubkey "$tmp/test-public.pem" --host test.local --port 18080 >/dev/null
systemctl is-enabled --quiet tuyaserver.service
systemctl is-active --quiet tuyaserver.service
pid=$(systemctl show tuyaserver.service -p MainPID --value)
[[ $(readlink -f "/proc/$pid/exe") == /opt/tuyaserver/releases/*/tuyaserver-core ]]
curl --noproxy '*' --cacert /etc/tuyaserver/tls/cert.pem -fsS https://127.0.0.1:18080/api/health
echo
# Login with the one-time password without exposing it in the job log.
python3 - <<'PY'
import json,ssl,urllib.request,pathlib
p=pathlib.Path('/etc/tuyaserver/initial-admin-password').read_text().strip()
ctx=ssl.create_default_context(cafile='/etc/tuyaserver/tls/cert.pem')
url='https://127.0.0.1:18080'
q=urllib.request.Request(url+'/api/login',data=json.dumps({'username':'admin','password':p}).encode(),headers={'Content-Type':'application/json','X-Tuya-Request':'1'})
with urllib.request.urlopen(q,context=ctx,timeout=5) as r:
 assert json.load(r)['ok'];cookie=r.headers['Set-Cookie'].split(';',1)[0]
with urllib.request.urlopen(urllib.request.Request(url+'/api/devices',headers={'Cookie':cookie}),context=ctx,timeout=5) as r:assert json.load(r)==[]
PY
backup=$(tuyaserver backup)
test -f "$backup/tuyaserver.sqlite3"
test -f "$backup/master.key"
# A second installation must refuse existing paths and preserve the first.
if bash install.sh --bundle "$tmp/test.tar.gz" --pubkey "$tmp/test-public.pem" --host test.local --port 18080 >/dev/null 2>&1; then exit 1;fi
systemctl is-active --quiet tuyaserver.service
tuyaserver stop
# Reject a damaged key before replacing the original data directory.
bad=$(mktemp -d /var/backups/tuyaserver/backup.XXXXXXXX)
cp "$backup/tuyaserver.sqlite3" "$bad/tuyaserver.sqlite3"
printf 'invalid key' > "$bad/master.key"
original=$(stat -c '%d:%i' /var/lib/tuyaserver/data)
if tuyaserver restore "$bad" --confirm; then echo 'Invalid backup accepted' >&2; exit 1; fi
[[ $(stat -c '%d:%i' /var/lib/tuyaserver/data) == "$original" ]]
[[ $(systemctl show tuyaserver.service -p ActiveState --value) == inactive ]]
tuyaserver restore "$backup" --confirm
systemctl is-active --quiet tuyaserver.service
# Signed malformed candidate simulates a startup failure; old program must return.
v=$(tuyaserver version)
mkdir "$tmp/payload"
tar -xzf "$tmp/test.tar.gz" -C "$tmp/payload"
next=999.0.0
printf '%s\n' "$next" >"$tmp/payload/VERSION"
cat >"$tmp/payload/tuyaserver-core" <<EOF
#!/bin/sh
case "\$1" in
 --version) echo "$next";;
 check|check-vault) exec /opt/tuyaserver/releases/$v/tuyaserver-core "\$@";;
 *) exit 1;;
esac
EOF
chmod 755 "$tmp/payload/tuyaserver-core"
tar -C "$tmp/payload" -czf "$tmp/fail.tar.gz" ARCH VERSION index.html tuyaserver tuyaserver-core tuyaserver-maintenance tuyaserver.service
openssl pkeyutl -sign -rawin -inkey "$tmp/test-private.pem" -in "$tmp/fail.tar.gz" -out "$tmp/fail.tar.gz.sig"
tuyaserver stop
if tuyaserver update "$tmp/fail.tar.gz"; then echo 'Failed startup incorrectly accepted' >&2;exit 1;fi
[[ $(tuyaserver version) == "$v" ]]
systemctl is-active --quiet tuyaserver.service
tuyaserver stop
tuyaserver uninstall --keep-data
test -f /var/lib/tuyaserver/data/tuyaserver.sqlite3
echo 'CLEAN INSTALL PASS: fresh systemd service, login, backup, restore, duplicate install rejection, failed-upgrade rollback and keep-data uninstall'
