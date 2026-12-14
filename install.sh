#!/bin/bash
# Download under the invoking user's GitHub identity; install only a signed package.
# Usage: bash install.sh --version 0.99.2 --pubkey /path/to/trusted-release.pem
# Offline: sudo bash install.sh --bundle /path/package.tar.gz --pubkey /path/trusted.pem
set -euo pipefail
umask 077
repo=DeadSoulf/TuyaServer
version= pubkey= bundle= network= host= port=8080
while (($#)); do
 case "$1" in
 --version) version=${2:?}; shift 2;;
 --pubkey) pubkey=${2:?}; shift 2;;
 --bundle) bundle=${2:?}; shift 2;;
 --network) network=${2:?}; shift 2;;
 --host) host=${2:?}; shift 2;;
 --port) port=${2:?}; shift 2;;
 *) echo "Unknown option: $1" >&2; exit 2;;
 esac
done
die(){ echo "$*" >&2; exit 1; }
[[ -n $pubkey && -f $pubkey && ! -L $pubkey ]] || die 'Specify independently trusted Ed25519 public key with --pubkey'
pubkey=$(realpath "$pubkey")
arch=$(uname -m)
case "$arch" in x86_64|aarch64) ;; *) die "Unsupported architecture: $arch";; esac
[[ $port =~ ^[0-9]{1,5}$ ]] && ((10#$port>=1024 && 10#$port<=65535)) || die 'Invalid port'
port=$((10#$port))
[[ $network =~ ^[0-9.,/]*$ ]] || die 'Invalid network CIDR list'
[[ -z $host || $host =~ ^[a-zA-Z0-9.-]+$ ]] || die 'Invalid host'
tmp=$(mktemp -d);trap 'rm -rf "$tmp"' EXIT
if [[ -z $bundle ]]; then
 [[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-rc\.[1-9][0-9]*)?$ ]] || die 'Pin an exact published version with --version'
 name="tuyaserver-linux-$arch.tar.gz"
 if command -v gh >/dev/null && gh auth status >/dev/null 2>&1; then
   gh release download "v$version" --repo "$repo" --dir "$tmp" --pattern "$name" --pattern "$name.sig"
 else
   for f in "$name" "$name.sig"; do
     curl --fail --silent --show-error --location --proto '=https' --max-time 180 "https://github.com/$repo/releases/download/v$version/$f" -o "$tmp/$f"
   done
 fi
 bundle="$tmp/$name"
fi
bundle=$(realpath "$bundle")
[[ -f $bundle && -f $bundle.sig && ! -L $bundle.sig ]] || die 'Missing bundle or signature'
openssl pkeyutl -verify -pubin -inkey "$pubkey" -rawin -in "$bundle" -sigfile "$bundle.sig" >/dev/null || die 'Signature verification failed'
if [[ $EUID != 0 ]]; then
  pin=(); [[ -z $version ]] || pin=(--version "$version")
  sudo bash "$(realpath "$0")" --bundle "$bundle" --pubkey "$pubkey" --network "$network" --host "$host" --port "$port" "${pin[@]}"
  exit
fi
# Only fresh installations; never silently overwrite a migrated/user service.
[[ $(uname -s) == Linux && -d /run/systemd/system ]] || die 'Linux with systemd required'
for p in /opt/tuyaserver /etc/tuyaserver /var/lib/tuyaserver /var/backups/tuyaserver /etc/systemd/system/tuyaserver.service /usr/local/bin/tuyaserver; do
 [[ ! -e $p && ! -L $p ]] || die "Existing installation/path: $p. Migration must be explicit."
done
[[ $(systemctl show -p LoadState --value tuyaserver.service) == not-found ]] || die 'Existing systemd service'
# Avoid disrupting any process already using the requested port.
[[ -z $(ss -H -ltn "sport = :$port") ]] || die "Port $port is already in use"
getent passwd tuyaserver >/dev/null && die 'Existing service user; inspect before installation'
[[ -n $host ]] || host=$(ip -4 -o addr show scope global | awk 'NR==1 {split($4,a,"/");print a[1]}')
[[ $host =~ ^[a-zA-Z0-9.-]+$ && $host != localhost && $host != 127.0.0.1 ]] || die 'Specify a reachable --host IP or DNS name'
host=${host,,}
# Verify a root-owned snapshot, then extract only the exact signed package contents.
install -m600 "$bundle" "$tmp/bundle.tar.gz"
install -m600 "$bundle.sig" "$tmp/bundle.sig"
install -m600 "$pubkey" "$tmp/trusted.pem"
openssl pkeyutl -verify -pubin -inkey "$tmp/trusted.pem" -rawin -in "$tmp/bundle.tar.gz" -sigfile "$tmp/bundle.sig" >/dev/null
expected=$(printf '%s\n' ARCH VERSION index.html tuyaserver tuyaserver-core tuyaserver-maintenance tuyaserver.service | sort)
entries=$(tar -tzf "$tmp/bundle.tar.gz" | sort)
full=$(printf '%s\n' "$expected" tuyaserver-noise | sort)
[[ $entries == "$expected" || $entries == "$full" ]] || die 'Unexpected package entries'
mkdir "$tmp/payload"
tar --extract --gzip --file "$tmp/bundle.tar.gz" --directory "$tmp/payload" --no-same-owner --no-same-permissions
for f in ARCH VERSION index.html tuyaserver tuyaserver-core tuyaserver-maintenance tuyaserver.service; do [[ -f $tmp/payload/$f && ! -L $tmp/payload/$f ]] || die 'Invalid package file'; done
p="$tmp/payload"
[[ $(cat "$p/ARCH") == "$arch" ]] || die 'Architecture mismatch'
v=$(cat "$p/VERSION")
[[ $v =~ ^[0-9]+\.[0-9]+\.[0-9]+(-rc\.[1-9][0-9]*)?$ ]] || die 'Invalid version'
[[ -z $version || $v == "$version" ]] || die 'Version mismatch'
chmod 700 "$p/tuyaserver-core"
[[ $("$p/tuyaserver-core" --version) == "$v" ]] || die 'Executable version mismatch'
"$p/tuyaserver-core" check-networks "$network" >/dev/null
if [[ $entries == "$full" ]];then
 [[ -f $p/tuyaserver-noise && ! -L $p/tuyaserver-noise ]]
 chmod 700 "$p/tuyaserver-noise"; [[ $("$p/tuyaserver-noise" --version) == "$v" ]]
fi
useradd --system --user-group --home-dir /var/lib/tuyaserver --shell /usr/sbin/nologin tuyaserver
install -d -m755 /opt/tuyaserver/releases "/opt/tuyaserver/releases/$v"
install -d -m750 -o root -g tuyaserver /etc/tuyaserver /etc/tuyaserver/tls
install -d -m750 -o root -g tuyaserver /var/lib/tuyaserver
install -d -m700 -o tuyaserver -g tuyaserver /var/lib/tuyaserver/data
install -d -m700 /var/backups/tuyaserver
install -m755 "$p/tuyaserver-core" "$p/tuyaserver" "$p/tuyaserver-maintenance" "/opt/tuyaserver/releases/$v/"
if [[ $entries == "$full" ]];then install -m755 "$p/tuyaserver-noise" "/opt/tuyaserver/releases/$v/";fi
install -m644 "$p/index.html" "/opt/tuyaserver/releases/$v/"
ln -s "releases/$v" /opt/tuyaserver/current
install -m644 "$tmp/trusted.pem" /etc/tuyaserver/release-public.pem
ln -s /opt/tuyaserver/current/tuyaserver /usr/local/bin/tuyaserver
install -m644 "$p/tuyaserver.service" /etc/systemd/system/tuyaserver.service
cat >/etc/tuyaserver/server.env <<EOF
TUYA_PORT=$port
TUYA_RUST_PRODUCTION=1
TUYA_RUST_COMBINED=1
TUYA_RUST_BIND_IPV4=0.0.0.0
TUYA_RUST_HTTPS_HOSTS=$host
TUYA_NETWORKS=$network
TUYA_RUST_COMBINED_WRITE=1
TUYA_PREVIEW_ADMIN_WRITE=1
TUYA_PREVIEW_FAVORITES_WRITE=1
TUYA_PREVIEW_WEB_UI=/opt/tuyaserver/current/index.html
TUYA_RUST_MANUAL_READ=1
TUYA_RUST_CONTROL_PILOT=0
TUYA_RUST_COMBINED_CONTROL=0
TUYA_RUST_WEB_CONTROL=0
TUYA_MOBILE_CONTROL=0
TUYA_RUST_COMBINED_YANDEX=0
TUYA_RUST_YANDEX_REFRESH=0
EOF
chmod 640 /etc/tuyaserver/server.env
chgrp tuyaserver /etc/tuyaserver/server.env
san=DNS:$host; [[ $host =~ ^[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+$ ]] && san=IP:$host
openssl req -x509 -newkey rsa:3072 -nodes -days 365 -subj "/CN=$host" -addext "subjectAltName=$san,DNS:localhost,IP:127.0.0.1" -addext extendedKeyUsage=serverAuth -keyout /etc/tuyaserver/tls/key.pem -out /etc/tuyaserver/tls/cert.pem >/dev/null 2>&1
chgrp tuyaserver /etc/tuyaserver/tls/key.pem /etc/tuyaserver/tls/cert.pem
chmod 640 /etc/tuyaserver/tls/key.pem;chmod 644 /etc/tuyaserver/tls/cert.pem
# Root-only one-time recovery file; do not expose the password through process arguments.
runuser -u tuyaserver -- /opt/tuyaserver/current/tuyaserver-core init /var/lib/tuyaserver/data >/etc/tuyaserver/initial-admin-password
chmod 600 /etc/tuyaserver/initial-admin-password
systemctl daemon-reload
if ! systemctl start tuyaserver.service; then die 'Start failed; data retained; inspect journalctl -u tuyaserver'; fi
ok=0
for ((i=0;i<30;i++)); do
 if curl --noproxy '*' --cacert /etc/tuyaserver/tls/cert.pem -fsS --max-time 2 "https://127.0.0.1:$port/api/health" >/dev/null 2>&1; then ok=1;break;fi
 sleep 1
done
if (( !ok )); then systemctl stop tuyaserver.service;die 'Health check failed; service stopped; data and initial credentials retained';fi
systemctl enable tuyaserver.service
printf 'TuyaServer %s installed: https://%s:%s/\nLogin: admin\nInitial password: ' "$v" "$host" "$port"
cat /etc/tuyaserver/initial-admin-password
echo 'Save password securely, then remove /etc/tuyaserver/initial-admin-password. Trust the local TLS certificate explicitly. Configure network and device allowlists before enabling control.'
