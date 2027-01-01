#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
fixture=$(mktemp -d)
pid=""
stop(){ if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; pid=""; fi; }
trap 'stop; rm -rf "$fixture"' EXIT
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=localhost -addext 'subjectAltName=DNS:localhost' -addext 'extendedKeyUsage=serverAuth' -keyout "$fixture/key.pem" -out "$fixture/cert.pem" >/dev/null 2>&1
openssl req -x509 -key "$fixture/key.pem" -days 2 -subj /CN=localhost -addext 'subjectAltName=DNS:localhost' -addext 'extendedKeyUsage=serverAuth' -out "$fixture/renewed.pem" >/dev/null 2>&1
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=localhost -addext 'subjectAltName=DNS:localhost' -addext 'extendedKeyUsage=serverAuth' -keyout "$fixture/foreign-key.pem" -out "$fixture/foreign.pem" >/dev/null 2>&1
openssl req -new -key "$fixture/key.pem" -subj /CN=localhost -out "$fixture/expired.csr" >/dev/null 2>&1
mkdir "$fixture/newcerts"; touch "$fixture/index.txt"; printf '01\n' > "$fixture/serial"
cat > "$fixture/ca.cnf" <<EOF
[ca]
default_ca = ca_default
[ca_default]
database = $fixture/index.txt
serial = $fixture/serial
new_certs_dir = $fixture/newcerts
certificate = $fixture/cert.pem
private_key = $fixture/key.pem
default_md = sha256
policy = policy_any
x509_extensions = server
[policy_any]
commonName = supplied
[server]
subjectAltName = DNS:localhost
extendedKeyUsage = serverAuth
EOF
openssl ca -batch -selfsign -config "$fixture/ca.cnf" -in "$fixture/expired.csr" -startdate 20200101000000Z -enddate 20200102000000Z -out "$fixture/expired.pem" -notext >/dev/null 2>&1
test_case(){
 local cert="$1" key="$2" mode="$3"
 local port
 port=$(python3 -c 'import socket;s=socket.socket();s.bind(("127.0.0.1",0));print(s.getsockname()[1])')
 openssl s_server -accept "127.0.0.1:$port" -cert "$cert" -key "$key" -www -quiet >"$fixture/log" 2>&1 &
 pid=$!
 for i in $(seq 1 30);do if python3 -c 'import socket,sys;s=socket.create_connection(("127.0.0.1",int(sys.argv[1])),.2);s.close()' "$port" 2>/dev/null;then break;fi;sleep .1;done
 java -cp build/test org.tuyaserver.mobile.ServerTlsTest "$port" "$fixture/cert.pem" "$mode"
 stop
}
test_case "$fixture/cert.pem" "$fixture/key.pem" accept
test_case "$fixture/renewed.pem" "$fixture/key.pem" accept
test_case "$fixture/foreign.pem" "$fixture/foreign-key.pem" reject
test_case "$fixture/expired.pem" "$fixture/key.pem" reject
