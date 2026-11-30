#!/bin/bash
# Only the existing user-systemd deployment; no root, shell commands from HTTP,
# or URLs provided by the browser.
set -euo pipefail
umask 077
export PATH=/usr/bin:/bin
[[ $EUID != 0 ]] || exit 2
root="$HOME/.local/share/tuyaserver-rust-production"
base="$HOME/.local/share/tuyaserver-web-update"
data="$HOME/tuyaserver/data"
db="$data/tuyaserver.sqlite3"
request="$data/web-update.request"
bin="$root/tuyaserver-core"
ui="$HOME/tuyaserver/app/index.html"
unit=tuyaserver.service
[[ -f $request && ! -L $request ]] || exit 0
exec 9>"$root/web-update.lock";flock -n 9 || exit 1
work=$(mktemp -d "$root/.web-update.XXXXXXXX")
old=$("$bin" --version)
verified=0
switched=0
success=0
status(){
 local tmp
 tmp=$(mktemp "$base/.status.XXXXXXXX")
 printf '%s\n' "$*" >"$tmp"
 mv -Tf "$tmp" "$base/status"
}
health(){
 local v=$1 response i
 for ((i=0;i<30;i++));do
  if systemctl --user is-active --quiet "$unit" && response=$(curl --noproxy '*' --cacert "$root/cert.pem" -fsS --max-time 3 https://127.0.0.1:8080/api/health 2>/dev/null) && [[ $response == *'"status":"ok"'* && $response == *'"production":true'* && $response == *'"version":"'"$v"'"'* ]];then return 0;fi
  sleep 1
 done
 return 1
}
finish(){
 local code=$?
 trap - EXIT
 if (( ! success ));then
  if ((verified));then
   status rollback
   systemctl --user stop "$unit" || true
   if [[ $(systemctl --user show "$unit" -p MainPID --value) == 0 ]];then
    if ((switched));then
     install -m700 "$backup/tuyaserver-core" "$root/tuyaserver-core.restore"
     mv -Tf "$root/tuyaserver-core.restore" "$bin"
     install -m600 "$backup/index.html" "$ui.restore"
     mv -Tf "$ui.restore" "$ui"
    fi
    systemctl --user reset-failed "$unit" || true
    if systemctl --user start "$unit" && health "$old";then status failed_previous_restored;else status failed_service_unhealthy;fi
   else status failed_service_not_stopped;fi
  else status failed_verification_manual_restart_required;fi
 fi
 rm -f "$request";rm -rf -- "$work"
 exit "$code"
}
trap finish EXIT
trap 'exit 130' HUP INT TERM
status checking
for f in ready.json ready.sig package.tar.gz;do [[ -f $base/stage/$f && ! -L $base/stage/$f ]];done
[[ $(stat -c %s "$base/stage/package.tar.gz") -le 134217728 ]]
install -m600 "$base/stage/ready.json" "$base/stage/ready.sig" "$base/stage/package.tar.gz" "$work/"
token=$("$bin" verify-web-release "$work" "$base/trusted.key")
[[ $(stat -c %s "$request") -le 256 && $(cat "$request") == "$token" ]]
verified=1
status verified
read -r next commit digest <<<"$token"
[[ $next =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
# Reject links, duplicate entries and oversized payloads before extraction.
python3 - "$work/package.tar.gz" <<'PY_ARCHIVE'
import tarfile,sys
expected={'ARCH','VERSION','index.html','tuyaserver','tuyaserver-core','tuyaserver-maintenance','tuyaserver.service'}
with tarfile.open(sys.argv[1],'r:gz') as archive:
 members=archive.getmembers()
 assert len(members)==len(expected) and {m.name for m in members}==expected
 assert all(m.isfile() and 0<m.size<=128*1024*1024 for m in members)
 assert sum(m.size for m in members)<=150*1024*1024
PY_ARCHIVE
mkdir "$work/payload"
tar -xzf "$work/package.tar.gz" -C "$work/payload" --no-same-owner --no-same-permissions
p="$work/payload"
for f in ARCH VERSION index.html tuyaserver tuyaserver-core tuyaserver-maintenance tuyaserver.service;do [[ -f $p/$f && ! -L $p/$f ]];done
[[ $(cat "$p/ARCH") == "$(uname -m)" && $(cat "$p/VERSION") == "$next" ]]
chmod 700 "$p/tuyaserver-core"
[[ $("$p/tuyaserver-core" --version) == "$next" ]]
"$p/tuyaserver-core" check "$db" >/dev/null
"$p/tuyaserver-core" check-vault "$db" "$data/master.key" >/dev/null
status backup
backup=$(mktemp -d "$root/before-web-update.XXXXXXXX")
cp -p "$bin" "$backup/tuyaserver-core"
cp -p "$ui" "$backup/index.html"
"$bin" backup "$db" "$backup/tuyaserver.sqlite3" >/dev/null
status switching
sleep 2
systemctl --user stop "$unit"
[[ $(systemctl --user show "$unit" -p MainPID --value) == 0 ]]
switched=1
install -m700 "$p/tuyaserver-core" "$root/tuyaserver-core.new"
install -m600 "$p/index.html" "$ui.new"
mv -Tf "$root/tuyaserver-core.new" "$bin"
mv -Tf "$ui.new" "$ui"
status restarting
systemctl --user start "$unit"
status healthcheck
health "$next"
status installed "$next" "$commit"
success=1
echo "Installed $next; previous binary, UI and SQLite snapshot retained."
