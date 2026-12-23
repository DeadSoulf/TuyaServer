#!/bin/bash
set -euo pipefail
[[ $# == 2 && $(uname -m) == x86_64 ]] || { echo 'Usage (Linux x86_64): package.sh SDK_ROOT OUTPUT_DIR' >&2; exit 2; }
sdk=$(realpath "$1"); out=$(realpath -m "$2"); src=$(dirname "$(realpath "$0")")
mkdir -p "$out"; tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/hikvision-ptz/lib"
cp -r "$sdk/lib/." "$tmp/hikvision-ptz/lib/"
g++ -std=c++17 -O2 -Wall -Wextra -Werror -I"$sdk/incEn" "$src/ptz.cpp" -L"$sdk/lib" -Wl,-rpath,'$ORIGIN/lib' -lhcnetsdk -pthread -o "$tmp/hikvision-ptz/ptz"
(cd "$tmp/hikvision-ptz"; find . -type f ! -name SHA256SUMS -print0 | sort -z | xargs -0 sha256sum > SHA256SUMS)
tar -C "$tmp" -czf "$out/hikvision-ptz-linux-x86_64.tar.gz" hikvision-ptz
(cd "$out"; sha256sum hikvision-ptz-linux-x86_64.tar.gz > hikvision-ptz-linux-x86_64.tar.gz.sha256)
