#!/bin/bash
# Explicitly staged signed updates, root-owned package and trust key.
set -euo pipefail
umask 077
export PATH=/usr/sbin:/usr/bin:/sbin:/bin
[[ $EUID == 0 ]] || exit 2
root=/opt/tuyaserver
base=/etc/tuyaserver/web-update-test
state=/var/lib/tuyaserver
data=$state/data
request=$data/web-update.request
unit=tuyaserver.service
bin=$root/current/tuyaserver-core
[[ -f $request && ! -L $request ]] || exit 0
exec 8>"$base/worker.lock";flock -n 8 || exit 1
old=$(readlink "$root/current")
[[ $old =~ ^releases/[0-9]+\.[0-9]+\.[0-9]+$ && -d $root/$old && ! -L $root/$old ]] || exit 2
old_version=${old#releases/}
status(){
 local tmp
 tmp=$(mktemp "$base/.status.XXXXXXXX")
 printf '%s\n' "$*" >"$tmp"
 chown root:tuyaserver "$tmp"
 chmod 640 "$tmp"
 mv -Tf "$tmp" "$base/status"
}
port=$(sed -n 's/^TUYA_PORT=//p' /etc/tuyaserver/server.env)
[[ $port =~ ^[0-9]{1,5}$ ]] && ((10#$port>=1024 && 10#$port<=65535)) || exit 2
health(){
 local v=$1 reply i
 for ((i=0;i<25;i++));do
  if systemctl is-active --quiet "$unit" && reply=$(curl --noproxy '*' --cacert /etc/tuyaserver/tls/cert.pem -fsS --max-time 2 "https://127.0.0.1:$port/api/health" 2>/dev/null) && [[ $reply == *'"status":"ok"'* && $reply == *'"production":true'* && $reply == *'"control_enabled":false'* && $reply == *'"zigbee_control_enabled":false'* && $reply == *'"version":"'"$v"'"'* ]];then return 0;fi
  sleep 1
 done
 return 1
}
point(){
 local link=$1 target=$2 temp
 temp=$(mktemp -d "$root/.link.XXXXXXXX")
 ln -s "$target" "$temp/value"
 mv -Tf "$temp/value" "$link"
 rmdir "$temp"
}
discard(){ runuser -u tuyaserver -- rm -f -- "$request"; }
reject(){ status failed_verification_manual_restart_required; discard || true; echo 'Update rejected; inspect service before restarting.' >&2; exit 1; }
status checking
[[ $(systemctl show tuyaserver-noise.service -p LoadState --value) == not-found ]] || reject
# Request is untrusted. Read as service user, not root; no symlinks, FIFO or
# unrestricted length. It can authorize only the fixed, preapproved package.
token=$(timeout 5 runuser -u tuyaserver -- python3 - "$request" <<'PY'
import os,sys,stat
fd=os.open(sys.argv[1],os.O_RDONLY|os.O_NOFOLLOW|os.O_NONBLOCK)
try:
 s=os.fstat(fd)
 assert stat.S_ISREG(s.st_mode) and s.st_uid==os.getuid() and 0<s.st_size<=256
 raw=os.read(fd,257)
 assert len(raw)==s.st_size
 sys.stdout.write(raw.decode('ascii'))
finally:os.close(fd)
PY
) || reject
[[ $(readlink "$root/current") == "$old" ]] || reject
source="$base/stage"
download_dir=
if [[ -f $base/on-demand.enabled && ! -L $base/on-demand.enabled && $(cat "$base/on-demand.enabled") == 1 ]];then
 status downloading
 download_dir=$(mktemp -d "$base/.confirmed.XXXXXXXX")
 trap 'rm -rf -- "$download_dir"' EXIT
 if ! timeout 120 /usr/bin/python3 "$base/github-update-fetch.py" system download "$download_dir" "$token";then
  status failed_download_retry; discard || true; exit 1
 fi
 source=$download_dir
 status checking
 expected=$("$bin" verify-web-release "$source" "$base/trusted.key") || reject
else
 expected=$(runuser -u tuyaserver -- "$bin" verify-web-release "$base/stage" "$base/trusted.key") || reject
fi
[[ $token == "$expected" ]] || reject
read -r next_version commit digest <<<"$expected"
[[ $next_version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ && $commit =~ ^[0-9a-f]{40}$ && $digest =~ ^[0-9a-f]{64}$ ]] || reject
next=releases/$next_version
[[ ! -e "$root/$next" && ! -L "$root/$next" ]] || reject
status verified
# Preserve the existing non-controlling stand safety requirement.
health "$old_version" || reject
work=$(mktemp -d "$root/.web-update.XXXXXXXX")
stopped=0
success=0
finish(){
 local code=$?
 trap - EXIT
 if (( ! success ));then
  if ((stopped));then
   status rollback
   systemctl stop "$unit" || true
   if [[ $(systemctl show "$unit" -p MainPID --value) == 0 ]];then
    point "$root/current" "$old"
    systemctl reset-failed "$unit" || true
    if systemctl start "$unit" && health "$old_version";then status failed_previous_restored;else status failed_service_unhealthy;fi
   else status failed_service_not_stopped;fi
  else status failed_verification_manual_restart_required;fi
 fi
 discard || true
 rm -rf -- "$work"
 [[ -z $download_dir ]] || rm -rf -- "$download_dir"
 exit "$code"
}
trap finish EXIT
trap 'exit 130' HUP INT TERM
# Root owns the directory and files. The service cannot change them.
# Validate archive types before extraction even after signature verification.
python3 - "$source/package.tar.gz" <<'PY'
import tarfile,sys
expected={'ARCH','VERSION','index.html','tuyaserver','tuyaserver-core','tuyaserver-maintenance','tuyaserver.service'}
with tarfile.open(sys.argv[1],'r:gz') as t:
 m=t.getmembers()
 names={x.name for x in m}
 assert len(m)==len(names) and names in (expected,expected|{"tuyaserver-noise"})
 assert all(x.isfile() and 0<x.size<=128*1024*1024 for x in m)
 assert sum(x.size for x in m)<=150*1024*1024
PY
mkdir "$work/payload"
tar -xzf "$source/package.tar.gz" -C "$work/payload" --no-same-owner --no-same-permissions
p=$work/payload
[[ $(cat "$p/VERSION") == "$next_version" && $(cat "$p/ARCH") == "$(uname -m)" ]]
cmp -s "$p/tuyaserver.service" /etc/systemd/system/tuyaserver.service
# Existing backup uses its own lock, so call before locking transition.
status backup
/usr/local/bin/tuyaserver backup
exec 9>/etc/tuyaserver/maintenance.lock
flock -w 30 9
[[ $(readlink "$root/current") == "$old" && ! -e "$root/$next" && ! -L "$root/$next" ]]
install -d -m755 "$root/$next"
install -m755 "$p/tuyaserver-core" "$p/tuyaserver" "$p/tuyaserver-maintenance" "$root/$next/"
if [[ -f $p/tuyaserver-noise ]];then
 chmod 755 "$p/tuyaserver-noise"
 install -m755 "$p/tuyaserver-noise" "$root/$next/"
 [[ $(runuser -u tuyaserver -- "$root/$next/tuyaserver-noise" --version) == "$next_version" ]]
fi
install -m644 "$p/index.html" "$root/$next/"
[[ $(runuser -u tuyaserver -- "$root/$next/tuyaserver-core" --version) == "$next_version" ]]
runuser -u tuyaserver -- "$root/$next/tuyaserver-core" check "$data/tuyaserver.sqlite3" >/dev/null
runuser -u tuyaserver -- "$root/$next/tuyaserver-core" check-vault "$data/tuyaserver.sqlite3" "$data/master.key" >/dev/null
status switching
sleep 2
stopped=1
systemctl stop "$unit"
[[ $(systemctl show "$unit" -p MainPID --value) == 0 ]]
point "$root/current" "$next"
status restarting
systemctl start "$unit"
status healthcheck
health "$next_version"
point "$root/previous" "$old"
status installed "$next_version" "$commit"
success=1
echo "Installed $next_version; previous version and backup retained."

