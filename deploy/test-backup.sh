#!/bin/bash
# Exercise backup control flow with synthetic files and no system services.
set -euo pipefail
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
backuproot=$tmp/backups state=$tmp/state data=$tmp/data config=$tmp/config bin=mock
mkdir -p "$backuproot" "$state" "$data" "$config"
printf db > "$data/tuyaserver.sqlite3"
printf key > "$data/master.key"
printf config > "$config/server.env"
chown(){ :; }
install(){
 local src=${@: -2:1} dst=${@: -1}
 cp -- "$src" "$dst"
}
runuser(){
 if [[ $5 == backup ]]; then cp -- "$6" "$7"; return; fi
 [[ $5 == check-vault && ${reject_key:-no} == no ]]
}
eval "$(sed -n '/^backup()(/,/^)/p' "$(dirname "$0")/native-maintenance.sh")"
reject_key=yes
if result=$(backup); then echo 'Rejected key was accepted' >&2; exit 1; fi
[[ -z $(ls -A "$backuproot") && -z $(ls -A "$state") ]]
reject_key=no
mv "$config/server.env" "$tmp/config.saved"
if result=$(backup); then echo 'Missing config was accepted' >&2; exit 1; fi
[[ -z $(ls -A "$backuproot") && -z $(ls -A "$state") ]]
mv "$tmp/config.saved" "$config/server.env"
result=$(backup)
cmp "$result/tuyaserver.sqlite3" "$data/tuyaserver.sqlite3"
cmp "$result/master.key" "$data/master.key"
cmp "$result/server.env" "$config/server.env"
[[ -z $(ls -A "$state") ]]
echo 'BACKUP CONTROL FLOW PASS'
