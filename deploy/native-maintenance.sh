#!/bin/bash
# Root-only maintenance. No live command interruption by update/rollback/restore:
# the operator explicitly stops the controller before these operations.
set -euo pipefail
umask 077
[[ $EUID == 0 ]] || { echo 'Root required' >&2; exit 2; }
root=/opt/tuyaserver
state=/var/lib/tuyaserver
data=$state/data
config=/etc/tuyaserver
unit=tuyaserver.service
backuproot=/var/backups/tuyaserver
bin=$root/current/tuyaserver-core
die(){ echo "$*" >&2; exit 1; }
exec 9>"$config/maintenance.lock"
flock -n 9 || die 'Another maintenance operation is active'
[[ -L $root/current && -f $bin && -d $data && ! -L $data ]] || die 'Native installation required'
port=$(sed -n 's/^TUYA_PORT=//p' "$config/server.env")
[[ $port =~ ^[0-9]{1,5}$ ]] && ((10#$port>=1024 && 10#$port<=65535)) || die 'Invalid configured port'
stopped(){
  local status
  status=$(systemctl show "$unit" -p ActiveState --value)
  [[ $status == inactive || $status == failed ]] && [[ $(systemctl show "$unit" -p MainPID --value) == 0 ]] || die 'Stop the service first, after verifying no command is in flight: tuyaserver stop'
}
health(){
 local attempt reply expected
 expected=$("$bin" --version)
 for ((attempt=0;attempt<25;attempt++)); do
  if systemctl is-active --quiet "$unit" && reply=$(curl --noproxy '*' --cacert "$config/tls/cert.pem" -fsS --max-time 2 "https://127.0.0.1:$port/api/health" 2>/dev/null) && [[ $reply == *'"runtime":"rust"'* && $reply == *'"production":true'* && $reply == *\"version\":\""$expected"\"* ]]; then return 0;fi
  sleep 1
 done
 return 1
}
version(){ [[ $1 =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; }
release_link(){
 local value
 value=$(readlink "$1")
 [[ $value == releases/* ]] && version "${value#releases/}" && [[ -d $root/$value && ! -L $root/$value ]] || die 'Invalid release link'
 printf '%s' "$value"
}
point(){
 local link=$1 target=$2 tmp
 tmp=$(mktemp -d "$root/.link.XXXXXXXX")
 ln -s "$target" "$tmp/value"
 mv -Tf "$tmp/value" "$link"
 rmdir "$tmp"
}
backup()(
 local dir='' work='' complete=no
 dir=$(mktemp -d "$backuproot/backup.XXXXXXXX") || return 1
 trap '[[ -z $work ]] || rm -rf -- "$work"; if [[ $complete != yes && -n $dir ]]; then rm -rf -- "$dir"; fi' EXIT
 work=$(mktemp -d "$state/.backup.XXXXXXXX") || return 1
 chown tuyaserver:tuyaserver "$work" || return 1
 runuser -u tuyaserver -- "$bin" backup "$data/tuyaserver.sqlite3" "$work/tuyaserver.sqlite3" >&2 || return 1
 install -o tuyaserver -g tuyaserver -m600 "$data/master.key" "$work/master.key" || return 1
 # Verify the copied database against the copied key before reporting success.
 runuser -u tuyaserver -- "$bin" check-vault "$work/tuyaserver.sqlite3" "$work/master.key" >&2 || return 1
 install -m600 "$work/tuyaserver.sqlite3" "$dir/tuyaserver.sqlite3" || return 1
 install -m600 "$work/master.key" "$dir/master.key" || return 1
 install -m600 "$config/server.env" "$dir/server.env" || return 1
 complete=yes
 printf '%s\n' "$dir"
)
activate(){
 local old=$1 next=$2
 point "$root/current" "$next"
 if systemctl start "$unit" && health; then
  point "$root/previous" "$old"
  echo "Active: ${next#releases/}";return 0
 fi
 systemctl stop "$unit" || die 'Could not stop failed service; inspect manually'
 stopped
 point "$root/current" "$old"
 systemctl reset-failed "$unit" || true
 systemctl start "$unit" && health || die 'Rollback restored old executable, but health failed; inspect logs'
 die "New release failed health check; previous release ${old#releases/} restored"
}
case "${1:-}" in
 backup) backup ;;
 update)
  [[ $# == 2 ]] || die 'Usage: tuyaserver update SIGNED_BUNDLE.tar.gz'
  [[ $(systemctl show tuyaserver-noise.service -p LoadState --value) == not-found ]] || die "Custom system Noise service requires explicit migration"
  stopped
  old=$(release_link "$root/current")
  input=$(realpath "$2")
  [[ -f $input && -f $input.sig && ! -L $input.sig ]] || die 'Bundle and adjacent signature required'
  work=$(mktemp -d "$root/.update.XXXXXXXX");trap 'rm -rf -- "$work"' EXIT
  install -m600 "$input" "$work/bundle.tar.gz"
  install -m600 "$input.sig" "$work/bundle.sig"
  openssl pkeyutl -verify -pubin -inkey "$config/release-public.pem" -rawin -in "$work/bundle.tar.gz" -sigfile "$work/bundle.sig" >/dev/null || die 'Invalid release signature'
  expected=$(printf '%s\n' ARCH VERSION index.html tuyaserver tuyaserver-core tuyaserver-maintenance tuyaserver.service | sort)
entries=$(tar -tzf "$work/bundle.tar.gz" | sort)
full=$(printf '%s\n' "$expected" tuyaserver-noise | sort)
  [[ $entries == "$expected" || $entries == "$full" ]] || die 'Unexpected archive layout'
  mkdir "$work/payload"
  tar -xzf "$work/bundle.tar.gz" -C "$work/payload" --no-same-owner --no-same-permissions
  p=$work/payload
  for f in ARCH VERSION index.html tuyaserver tuyaserver-core tuyaserver-maintenance tuyaserver.service; do [[ -f $p/$f && ! -L $p/$f ]] || die 'Invalid package'; done
  [[ $(cat "$p/ARCH") == "$(uname -m)" ]] || die 'Wrong architecture'
  v=$(cat "$p/VERSION");version "$v" || die 'Stable numeric version required'
  current=${old#releases/}
  [[ $current != "$v" && $(printf '%s\n' "$current" "$v" | sort -V | tail -1) == "$v" ]] || die 'Upgrade must be newer'
  [[ ! -e $root/releases/$v && ! -L $root/releases/$v ]] || die 'Candidate directory already exists; inspect it first'
  cmp -s "$p/tuyaserver.service" /etc/systemd/system/tuyaserver.service || die 'Service format changed; explicit migration needed'
  chmod 755 "$p/tuyaserver-core"
  [[ $("$p/tuyaserver-core" --version) == "$v" ]] || die 'Version mismatch'
  saved=$(backup);echo "Backup: $saved"
  install -d -m755 "$root/releases/$v"
  install -m755 "$p/tuyaserver-core" "$p/tuyaserver" "$p/tuyaserver-maintenance" "$root/releases/$v/"
  if [[ $entries == "$full" ]];then
   [[ -f $p/tuyaserver-noise && ! -L $p/tuyaserver-noise ]]
   chmod 700 "$p/tuyaserver-noise"; [[ $("$p/tuyaserver-noise" --version) == "$v" ]]
   install -m755 "$p/tuyaserver-noise" "$root/releases/$v/"
  fi
  install -m644 "$p/index.html" "$root/releases/$v/"
  # Only schema-compatible updates, with no data transformation.
  runuser -u tuyaserver -- "$root/releases/$v/tuyaserver-core" check "$data/tuyaserver.sqlite3" >/dev/null
  runuser -u tuyaserver -- "$root/releases/$v/tuyaserver-core" check-vault "$data/tuyaserver.sqlite3" "$data/master.key" >/dev/null
  activate "$old" "releases/$v"
  ;;
 rollback)
  [[ $(systemctl show tuyaserver-noise.service -p LoadState --value) == not-found ]] || die "Custom system Noise service requires explicit migration"
  stopped
  old=$(release_link "$root/current");next=$(release_link "$root/previous")
  [[ $old != "$next" ]] || die 'No previous distinct release'
  saved=$(backup);echo "Backup: $saved"
  runuser -u tuyaserver -- "$root/$next/tuyaserver-core" check "$data/tuyaserver.sqlite3" >/dev/null
  runuser -u tuyaserver -- "$root/$next/tuyaserver-core" check-vault "$data/tuyaserver.sqlite3" "$data/master.key" >/dev/null
  activate "$old" "$next"
  ;;
 restore)
  [[ $# == 3 && $3 == --confirm ]] || die 'Usage: tuyaserver restore BACKUP --confirm'
  stopped
  src=$(realpath "$2")
  [[ $src == "$backuproot"/backup.* && -d $src && ! -L $src ]] || die 'Select a native backup'
  for f in tuyaserver.sqlite3 master.key; do [[ -f $src/$f && ! -L $src/$f ]] || die 'Backup incomplete'; done
  stage=$(mktemp -d "$state/.restore.XXXXXXXX")
  chown tuyaserver:tuyaserver "$stage"
  install -o tuyaserver -g tuyaserver -m600 "$src/tuyaserver.sqlite3" "$stage/tuyaserver.sqlite3"
  install -o tuyaserver -g tuyaserver -m600 "$src/master.key" "$stage/master.key"
  if ! runuser -u tuyaserver -- "$bin" check "$stage/tuyaserver.sqlite3" >/dev/null || ! runuser -u tuyaserver -- "$bin" check-vault "$stage/tuyaserver.sqlite3" "$stage/master.key" >/dev/null; then rm -rf -- "$stage";die 'Invalid backup';fi
  # Preserve the entire previous data directory, including tokens and history.
  prior=$(mktemp -d "$state/pre-restore.XXXXXXXX")
  rmdir "$prior"
  mv -T "$data" "$prior"
  if ! mv -T "$stage" "$data"; then mv -T "$prior" "$data";die 'Restore failed';fi
  if systemctl start "$unit" && health; then echo "Restored DB and master key. Previous data: $prior. Configuration retained; cloud authorization not restored.";exit 0;fi
  systemctl stop "$unit" || die 'Could not stop failed service; inspect manually'
  stopped
  mv -T "$data" "$stage";mv -T "$prior" "$data"
  systemctl reset-failed "$unit" || true
  systemctl start "$unit" && health || die 'Old data restored but service unhealthy'
  die 'Restore failed health check; original data restored'
  ;;
 uninstall)
  [[ ${2:-} == --keep-data ]] || die 'Use uninstall --keep-data'
  stopped
  systemctl disable "$unit"
  rm -f /etc/systemd/system/tuyaserver.service /usr/local/bin/tuyaserver
  systemctl daemon-reload
  echo 'Service removed. Program releases, configuration, backup and all data retained.'
  ;;
 *) die 'Unknown maintenance operation';;
esac
