#!/usr/bin/env bash
# Verify signed release binary, install separate unprivileged Noise gateway.
# This does NOT touch the existing TuyaServer service or database.
set -euo pipefail
umask 077
[[ $# == 3 ]] || { echo "Usage: $0 <binary> <binary.sha256> <binary.sig>" >&2;exit 2; }
[[ $EUID -ne 0 ]] || { echo 'Do not run as root' >&2; exit 2; }
binary=$(realpath -e -- "$1")
sha=$(realpath -e -- "$2")
sig=$(realpath -e -- "$3")
[[ -f $binary && -f $sha && -f $sig && ! -L $binary && ! -L $sha && ! -L $sig ]] || exit 2
[[ $(stat -c %s "$binary") -le 40000000 && $(stat -c %s "$sig") -eq 64 ]] || exit 2
expected=$(awk 'NR==1 && NF==2{print $1}' "$sha")
[[ $expected =~ ^[a-fA-F0-9]{64}$ ]] || exit 2
actual=$(sha256sum "$binary" | awk '{print $1}')
[[ $actual == "$expected" ]] || { echo "SHA-256 mismatch" >&2;exit 1; }
root=$(dirname "$(dirname "$(realpath -e "$0")")")
trusted=$(tr -d '[:space:]' < "$root/deploy/github-release-public.hex")
[[ $trusted =~ ^[a-fA-F0-9]{64}$ ]] || exit 2
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
printf '302a300506032b6570032100%s' "$trusted" | python3 -c 'import sys;sys.stdout.buffer.write(bytes.fromhex(sys.stdin.read()))' > "$work/ed25519.der"
openssl pkeyutl -verify -pubin -inkey "$work/ed25519.der" -keyform DER -rawin -in "$binary" -sigfile "$sig" >/dev/null || {
 echo "Signed release verification failed" >&2;exit 1;
}
installed="$HOME/.local/share/tuyaserver-noise"
mkdir -p "$installed"
chmod 0700 "$installed"
cp -- "$binary" "$work/verified-gateway"
chmod 0700 "$work/verified-gateway"
version=$("$work/verified-gateway" --version)
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "Invalid binary version" >&2;exit 2; }
case $(uname -m) in x86_64) arch=x86_64;; aarch64) arch=aarch64;; *) exit 2;; esac
[[ $(basename "$binary") == "tuyaserver-noise-linux-$arch" ]] || { echo "Wrong machine architecture" >&2;exit 2; }
install -m700 "$binary" "$installed/tuyaserver-noise.next"
mv -f "$installed/tuyaserver-noise.next" "$installed/tuyaserver-noise"
echo "Noise gateway $version installed. Existing API unaffected."
echo "Create identity using: $installed/tuyaserver-noise init"
echo "Show QR: $installed/tuyaserver-noise show SERVER_HOSTNAME 8181"
echo "Enroll device: $installed/tuyaserver-noise enroll HEX_DEVICE_PUBLIC_KEY"
echo "After pairing, activate with: systemctl --user enable --now tuyaserver-noise"
