#!/usr/bin/env bash
# Integration regression for the opt-in Noise gateway; no real devices or account data.
set -euo pipefail
umask 077
cd "$(dirname "$0")/../.."
[[ $# -eq 1 && -x "$1" ]] || { echo "Usage: $0 <tuyaserver_noise binary>" >&2;exit 2; }
binary=$(realpath -e "$1")
tmp=$(mktemp -d)
backend_pid=
gateway_pid=
cleanup(){
  if [[ -n "$gateway_pid" ]]; then kill "$gateway_pid" 2>/dev/null || :;wait "$gateway_pid" 2>/dev/null || :;fi
  if [[ -n "$backend_pid" ]]; then kill "$backend_pid" 2>/dev/null || :;wait "$backend_pid" 2>/dev/null || :;fi
  rm -rf "$tmp"
}
trap cleanup EXIT

# Generate throwaway trusted CA and SAN certificate; no production TLS material touched.
openssl req -new -x509 -nodes -newkey rsa:2048 -days 1 \
  -subj '/CN=127.0.0.1' \
  -addext 'subjectAltName=IP:127.0.0.1' \
  -addext 'basicConstraints=critical,CA:TRUE' \
  -addext 'extendedKeyUsage=serverAuth' \
  -keyout "$tmp/key.pem" -out "$tmp/cert.pem" >/dev/null 2>&1

mkdir -m700 "$tmp/classes" "$tmp/state"
javac --release 8 -encoding UTF-8 -d "$tmp/classes" \
  $(find android/vendor/noise-java/src/main/java -name '*.java') \
  android/src/org/tuyaserver/mobile/NoisePairing.java \
  android/tests/NoiseGatewayClientTest.java
java -cp "$tmp/classes" org.tuyaserver.mobile.NoiseGatewayClientTest keys >"$tmp/keys"
secret=$(sed -n '1p' "$tmp/keys")
public=$(sed -n '2p' "$tmp/keys")
server_public=$(sed -n '3p' "$tmp/keys")
test -n "$secret" && test -n "$public" && test -n "$server_public"
printf '%s\n' "$secret" >"$tmp/state/server.key"
printf '%s\n' "$server_public" >"$tmp/state/server.pub"
printf '%s\n' "$public" >"$tmp/state/clients.txt"
chmod 0600 "$tmp/state"/*

python3 rust-core/tests/noise_gateway_backend.py "$tmp/cert.pem" "$tmp/key.pem" >"$tmp/backend.log" 2>&1 &
backend_pid=$!
for i in $(seq 1 60);do
  if curl -fsS --cacert "$tmp/cert.pem" --max-time 1 https://127.0.0.1:8080/api/v1/health >/dev/null 2>&1;then break;fi
  kill -0 "$backend_pid"
  sleep 0.1
done
curl -fsS --cacert "$tmp/cert.pem" --max-time 3 https://127.0.0.1:8080/api/v1/health >/dev/null
TUYA_NOISE_DIR="$tmp/state" TUYA_NOISE_LOCAL_CERT="$tmp/cert.pem" TUYA_NOISE_BACKEND_PORT=8080 \
  "$binary" serve 8181 >"$tmp/gateway.log" 2>&1 &
gateway_pid=$!
for i in $(seq 1 60);do
  if grep -Fq 'Noise gateway serving' "$tmp/gateway.log";then break;fi
  kill -0 "$gateway_pid"
  sleep 0.1
done
grep -Fq 'Noise gateway serving' "$tmp/gateway.log" || {
  cat "$tmp/gateway.log" >&2;exit 1;
}
if ! java -cp "$tmp/classes" org.tuyaserver.mobile.NoiseGatewayClientTest;then
  cat "$tmp/gateway.log" >&2;exit 1
fi
echo "Rust gateway + Java client + local verified TLS API integration PASS"
