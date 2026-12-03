#!/usr/bin/env bash
# Safely rotate a public certificate for the user-level TuyaServer service.
set -euo pipefail
umask 077

if [[ $# -ne 4 || ( "$4" != "--check" && "$4" != "--apply" ) ]]; then
  echo "Usage: $0 <hostname> <fullchain.pem> <privkey.pem> <--check|--apply>" >&2
  exit 2
fi
host=$1
chain=$2
key=$3
mode=$4
if [[ ! "$host" =~ ^[a-zA-Z0-9]([a-zA-Z0-9.-]*[a-zA-Z0-9])?$ || "$host" == *..* ]]; then
  echo "Invalid DNS hostname" >&2; exit 2
fi
[[ -r "$chain" && -r "$key" ]] || { echo "Certificate/key unreadable" >&2; exit 2; }
command -v openssl >/dev/null
command -v systemctl >/dev/null
command -v curl >/dev/null

root="${TUYA_TLS_DIR:-$HOME/.local/share/tuyaserver-rust-production}"
port="${TUYA_TLS_PORT:-8080}"
service="${TUYA_TLS_SERVICE:-tuyaserver}"
[[ "$port" =~ ^[1-9][0-9]{0,4}$ ]] && (( port <= 65535 )) || { echo "Invalid port" >&2; exit 2; }
[[ -d "$root" ]] || { echo "Target directory not found: $root" >&2; exit 2; }
work=$(mktemp -d "$root/.tls-preflight.XXXXXXXX")
cleanup() { rm -rf -- "$work"; }
trap cleanup EXIT
cp -- "$chain" "$work/fullchain.pem"
cp -- "$key" "$work/privkey.pem"

openssl x509 -in "$work/fullchain.pem" -noout >/dev/null
openssl x509 -in "$work/fullchain.pem" -checkhost "$host" -noout | grep -Fq 'does match'
openssl x509 -in "$work/fullchain.pem" -noout -checkend 2592000 >/dev/null || {
  echo "Certificate expires within 30 days" >&2; exit 1;
}
openssl verify -purpose sslserver -verify_hostname "$host" \
  -CAfile /etc/ssl/certs/ca-certificates.crt \
  -untrusted "$work/fullchain.pem" "$work/fullchain.pem" >/dev/null || {
  echo "Certificate chain is not trusted by the operating system" >&2; exit 1;
}
openssl x509 -in "$work/fullchain.pem" -pubkey -noout |
  openssl pkey -pubin -outform DER >"$work/cert-public.der"
openssl pkey -in "$work/privkey.pem" -passin pass: -pubout -outform DER >"$work/key-public.der"
cmp -s "$work/cert-public.der" "$work/key-public.der" || {
  echo "Private key does not match certificate" >&2; exit 1;
}
echo "Preflight OK: hostname, validity, CA chain, key pairing"
[[ "$mode" == "--apply" ]] || exit 0

[[ -f "$root/cert.pem" && -f "$root/key.pem" ]] || {
  echo "Existing certificate/key missing; refusing to modify" >&2; exit 1;
}
cp -p -- "$root/cert.pem" "$work/old-cert.pem"
cp -p -- "$root/key.pem" "$work/old-key.pem"
cp -- "$work/fullchain.pem" "$root/.cert.pem.next"
cp -- "$work/privkey.pem" "$root/.key.pem.next"
chmod 0600 "$root/.cert.pem.next" "$root/.key.pem.next"
mv -f -- "$root/.cert.pem.next" "$root/cert.pem"
mv -f -- "$root/.key.pem.next" "$root/key.pem"

ok=0
if systemctl --user restart "$service" &&
   curl --noproxy '*' --resolve "$host:$port:127.0.0.1" \
     --fail --silent --show-error --max-time 12 \
     --output /dev/null "https://$host:$port/"; then
  ok=1
fi
if [[ "$ok" -eq 1 ]]; then
  echo "Certificate installed and HTTPS verified; service=$service"
  exit 0
fi
echo "HTTPS validation failed; restoring old certificate and restarting service" >&2
cp -- "$work/old-cert.pem" "$root/cert.pem"
cp -- "$work/old-key.pem" "$root/key.pem"
chmod 0600 "$root/cert.pem" "$root/key.pem"
systemctl --user restart "$service" || true
exit 1
