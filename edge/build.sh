#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
export CGO_ENABLED=0 GOOS=linux
mkdir -p dist
for target in amd64 arm64 armv7 armv5; do
  unset GOARM
  case "$target" in
    armv*) export GOARCH=arm GOARM=${target#armv} ;;
    *) export GOARCH="$target" ;;
  esac
  out="dist/tuyaserver-edge-0.1.7-linux-$target"
  go build -buildvcs=false -trimpath -ldflags="-s -w" -o "$out" .
  test "$(wc -c < "$out")" -le 15728640
  python3 package.py "$out" "$target" "$out.tar.gz"
  case "$target" in
    amd64) runner=() ;;
    arm64) runner=(qemu-aarch64) ;;
    armv7) runner=(qemu-arm -cpu cortex-a9) ;;
    armv5) runner=(qemu-arm -cpu arm926) ;;
  esac
  test "$("${runner[@]}" "$out" --version)" = 0.1.7
  echo "$target PASS"
done
