#!/bin/bash
# Owner-confirmed, signed, coordinated Core/Web/Noise update for user systemd.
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
noise_unit=tuyaserver-noise.service
noise_bin="$HOME/.local/share/tuyaserver-noise/tuyaserver-noise"
[[ -f $request && ! -L $request ]] || exit 0
exec 9>"$root/web-update.lock";flock -n 9 || exit 1
work=$(mktemp -d "$root/.web-update.XXXXXXXX")
old=$("$bin" --version)
switching=0
downloading=0
success=0
noise_installed=0
noise_active=0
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
noise_health(){
 local v=$1 pid i sockets
 [[ $("$noise_bin" --version) == "$v" ]] || return 1
 if (( ! noise_active ));then return 0;fi
 for ((i=0;i<25;i++));do
  if systemctl --user is-active --quiet "$noise_unit";then
   pid=$(systemctl --user show "$noise_unit" -p MainPID --value)
   if [[ $pid =~ ^[1-9][0-9]*$ && $(readlink "/proc/$pid/exe") == "$noise_bin" ]];then
    sockets=$(ss -H -ltnp 'sport = :8181')
    [[ $sockets == *"pid=$pid,"* ]] && return 0
   fi
  fi
  sleep 1
 done
 return 1
}
stop_unit(){
 systemctl --user stop "$1" && [[ $(systemctl --user show "$1" -p MainPID --value) == 0 ]]
}
replace(){
 local mode=$1 source=$2 target=$3
 install -m"$mode" "$source" "$target.next"
 mv -Tf "$target.next" "$target"
}
rollback(){
 status rollback
 # Do not overwrite files beneath an unconfirmed running process.
 if ((noise_active));then stop_unit "$noise_unit" || { status failed_service_not_stopped;return 1; };fi
 stop_unit "$unit" || { status failed_service_not_stopped;return 1; }
 replace 700 "$backup/tuyaserver-core" "$bin" || return 1
 replace 600 "$backup/index.html" "$ui" || return 1
 if ((noise_installed));then replace 700 "$backup/tuyaserver-noise" "$noise_bin" || return 1;fi
 systemctl --user reset-failed "$unit" || true
 systemctl --user start "$unit" && health "$old" || return 1
 if ((noise_active));then
  systemctl --user reset-failed "$noise_unit" || true
  systemctl --user start "$noise_unit" || return 1
 fi
 if ((noise_installed));then noise_health "$old_noise" || return 1;fi
 status failed_previous_restored
}
finish(){
 local code=$?
 trap - EXIT
 if (( ! success ));then
  if ((switching));then
   if ! rollback;then
    [[ $(cat "$base/status") == failed_service_not_stopped ]] || status failed_service_unhealthy
   fi
  elif ((downloading));then
   status failed_download_retry
  else
   status failed_verification_manual_restart_required
  fi
 fi
 rm -f "$request";rm -rf -- "$work"
 exit "$code"
}
trap finish EXIT
trap 'exit 130' HUP INT TERM
if [[ -f $base/on-demand.enabled && ! -L $base/on-demand.enabled && $(cat "$base/on-demand.enabled") == 1 ]];then
 downloading=1
 status downloading
 [[ $(stat -c %s "$request") -le 256 ]]
 timeout 120 /usr/bin/python3 "$base/github-update-fetch.py" user download "$work" "$(cat "$request")"
 downloading=0
else
 for f in ready.json ready.sig package.tar.gz;do [[ -f $base/stage/$f && ! -L $base/stage/$f ]];done
 [[ $(stat -c %s "$base/stage/package.tar.gz") -le 134217728 ]]
 install -m600 "$base/stage/ready.json" "$base/stage/ready.sig" "$base/stage/package.tar.gz" "$work/"
fi
status checking
token=$("$bin" verify-web-release "$work" "$base/trusted.key")
[[ $(stat -c %s "$request") -le 256 && $(cat "$request") == "$token" ]]
status verified
read -r next commit digest <<<"$token"
[[ $next =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
# Both supported layouts are exact. A deployed gateway requires the full layout.
python3 - "$work/package.tar.gz" <<'PY_ARCHIVE'
import tarfile,sys
expected={'ARCH','VERSION','index.html','tuyaserver','tuyaserver-core','tuyaserver-maintenance','tuyaserver.service'}
with tarfile.open(sys.argv[1],'r:gz') as archive:
 members=archive.getmembers()
 names={m.name for m in members}
 assert len(members)==len(names) and names in (expected,expected|{'tuyaserver-noise'})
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
# Never enroll a new client, generate keys, enable an inactive service or
# change its network settings as a side effect of an update.
noise_load=$(systemctl --user show "$noise_unit" -p LoadState --value)
if [[ -e $noise_bin || -L $noise_bin || $noise_load != not-found ]];then
 [[ -f $noise_bin && ! -L $noise_bin && -x $noise_bin ]]
 [[ -f $p/tuyaserver-noise && ! -L $p/tuyaserver-noise ]]
 noise_installed=1
 old_noise=$("$noise_bin" --version)
 [[ $old_noise =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
 chmod 700 "$p/tuyaserver-noise"
 [[ $("$p/tuyaserver-noise" --version) == "$next" ]]
 if systemctl --user is-active --quiet "$noise_unit";then noise_active=1;fi
 if ((noise_active));then noise_health "$old_noise";fi
fi
"$p/tuyaserver-core" check "$db" >/dev/null
"$p/tuyaserver-core" check-vault "$db" "$data/master.key" >/dev/null
status backup
backup=$(mktemp -d "$root/before-web-update.XXXXXXXX")
cp -p "$bin" "$backup/tuyaserver-core"
cp -p "$ui" "$backup/index.html"
if ((noise_installed));then cp -p "$noise_bin" "$backup/tuyaserver-noise";fi
"$bin" backup "$db" "$backup/tuyaserver.sqlite3" >/dev/null
status switching
sleep 2
switching=1
if ((noise_active));then stop_unit "$noise_unit";fi
stop_unit "$unit"
replace 700 "$p/tuyaserver-core" "$bin"
replace 600 "$p/index.html" "$ui"
if ((noise_installed));then replace 700 "$p/tuyaserver-noise" "$noise_bin";fi
status restarting
systemctl --user start "$unit"
status healthcheck
health "$next"
if ((noise_active));then systemctl --user start "$noise_unit";fi
if ((noise_installed));then noise_health "$next";fi
status installed "$next" "$commit"
success=1
# Keep the immediately preceding verified rollback only. Prune under the
# update lock, after both services pass health checks; cleanup cannot roll
# back an otherwise successful installation.
if ! (
 [[ $("$backup/tuyaserver-core" --version) == "$old" ]] || exit 1
 if ((noise_installed));then [[ $("$backup/tuyaserver-noise" --version) == "$old_noise" ]] || exit 1;fi
 "$bin" check "$backup/tuyaserver.sqlite3" >/dev/null || exit 1
 "$bin" check-vault "$backup/tuyaserver.sqlite3" "$data/master.key" >/dev/null || exit 1
 python3 - "$root" "$backup" <<'PY_RETENTION'
import os, pathlib, re, stat, sys
root, keep = map(pathlib.Path, sys.argv[1:])
uid = os.getuid()
name = re.compile(r"before-web-update\.[A-Za-z0-9]{8}\Z")
allowed = {"tuyaserver-core", "tuyaserver-noise", "index.html",
           "tuyaserver.sqlite3", "tuyaserver.sqlite3-wal", "tuyaserver.sqlite3-shm"}
required = {"tuyaserver-core", "index.html", "tuyaserver.sqlite3"}
root_stat = root.lstat()
if not stat.S_ISDIR(root_stat.st_mode) or root_stat.st_uid != uid:
    raise SystemExit("Unsafe rollback root")
def safe(p):
    if p.parent != root or not name.fullmatch(p.name):
        return False
    st = p.lstat()
    if not stat.S_ISDIR(st.st_mode) or st.st_uid != uid or st.st_dev != root_stat.st_dev:
        return False
    for f in p.iterdir():
        info = f.lstat()
        if (f.name not in allowed or not stat.S_ISREG(info.st_mode)
                or info.st_uid != uid or info.st_dev != st.st_dev or info.st_nlink != 1):
            return False
    return True
if not safe(keep) or not required <= {p.name for p in keep.iterdir()}:
    raise SystemExit("Previous rollback is incomplete or unsafe")
removed = 0
for p in root.iterdir():
    if p == keep or not name.fullmatch(p.name):
        continue
    if not safe(p):
        print("Unexpected rollback contents retained:", p.name, file=sys.stderr)
        continue
    # The directory must contain only known updater artifacts; no recursion.
    for f in p.iterdir():
        f.unlink()
    p.rmdir()
    removed += 1
print("Previous rollback retained:", keep.name, "; removed:", removed)
PY_RETENTION
); then
 echo 'WARNING: previous rollback retention incomplete; old copies retained for inspection' >&2
fi
echo "Installed $next; Core/Web and configured Noise updated together. Previous binaries, UI and SQLite snapshot retained."
