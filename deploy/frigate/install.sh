#!/usr/bin/env bash
set -euo pipefail
umask 077
[[ $EUID -eq 0 ]] || { echo "Run as administrator (root)." >&2; exit 1; }
[[ $# -eq 1 ]] || { echo "Usage: bash install.sh /dedicated/mounted/storage" >&2; exit 1; }
src=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
media=$(realpath -e -- "$1")
[[ -d "$media" && "$media" != / && "$media" =~ ^/[a-zA-Z0-9_./-]+$ ]] || { echo "Invalid storage path"; exit 1; }
mountpoint -q -- "$media" || { echo "Storage must be a dedicated mount point"; exit 1; }
[[ $(stat -c %d "$media") != $(stat -c %d /) ]] || { echo "Refusing system disk"; exit 1; }
available=$(df -Pk "$media" | awk 'NR==2 {print $4}')
(( available >= 104857600 )) || { echo "At least 100 GiB free for initial deployment"; exit 1; }
dest=/opt/tuyaserver-frigate
[[ ! -e "$dest" && ! -e "$media/frigate" ]] || { echo "Existing deployment, refusing overwrite"; exit 1; }
docker info >/dev/null
docker compose version >/dev/null
tag=ghcr.io/blakeblackshear/frigate:0.18.4
docker pull "$tag"
digest=$(docker image inspect --format '{{range .RepoDigests}}{{println .}}{{end}}' "$tag" | grep -m1 -E '^ghcr\.io/blakeblackshear/frigate@sha256:[a-f0-9]{64}$')
[[ -n "$digest" ]]
install -d -m 0700 "$dest" "$dest/config" "$media/frigate"
install -m 0600 "$src/compose.yml" "$dest/compose.yml"
install -m 0600 "$src/config.initial.yml" "$dest/config/config.yml"
printf 'FRIGATE_IMAGE=%s\nFRIGATE_MEDIA=%s\n' "$digest" "$media/frigate" >"$dest/.env"
cd "$dest"
docker compose config --quiet
docker compose up -d --pull never
echo "Container started; verify docker compose ps and the local authenticated UI."
echo "Configure cameras before retiring the old recorder."
