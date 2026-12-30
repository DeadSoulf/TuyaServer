#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
[[ $# == 3 ]] || { echo 'package.sh BINARY ARCH OUTPUT_DIR' >&2; exit 2; }
binary=$(realpath "$1"); arch=$2; dest=$(realpath -m "$3")
case "$arch" in x86_64|aarch64) ;; *) exit 2;; esac
gateway="$(dirname "$binary")/tuyaserver_noise"
[[ -x $gateway && ! -L $gateway ]]
version=$("$binary" --version)
[[ $("$gateway" --version) == "$version" ]]
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-rc\.[1-9][0-9]*)?$ ]]
python3 app/build.py --check
mkdir -p "$dest"
tmp=$(mktemp -d);trap 'rm -rf "$tmp"' EXIT
install -m755 "$binary" "$tmp/tuyaserver-core"
install -m755 "$gateway" "$tmp/tuyaserver-noise"
install -m644 app/index.html "$tmp/index.html"
install -m644 deploy/tuyaserver-native.service "$tmp/tuyaserver.service"
install -m755 deploy/tuyaserverctl "$tmp/tuyaserver"
install -m755 deploy/native-maintenance.sh "$tmp/tuyaserver-maintenance"
printf '%s\n' "$version" > "$tmp/VERSION"
printf '%s\n' "$arch" > "$tmp/ARCH"
tar -C "$tmp" -czf "$dest/tuyaserver-linux-$arch.tar.gz" ARCH VERSION index.html tuyaserver tuyaserver-core tuyaserver-maintenance tuyaserver-noise tuyaserver.service
(cd "$dest"; sha256sum "tuyaserver-linux-$arch.tar.gz" > "tuyaserver-linux-$arch.tar.gz.sha256")
