#!/bin/bash
# Автоматическая локальная сборка на чистом Debian/Ubuntu.
# Использовать только с архивом исходников из доверенного коммита TuyaServer.
# Не требует gh, Python, Docker, предварительно установленного Rust или ключа релиза.
set -euo pipefail
umask 077
export PATH=/usr/sbin:/usr/bin:/sbin:/bin
die(){ echo "Ошибка: $*" >&2; exit 1; }
[[ $EUID == 0 ]] || die 'Запустите установку с правами root.'
[[ $# == 1 && -f $1 && ! -L $1 ]] || die 'Необходим архив исходников из доверенного коммита.'
archive=$(realpath "$1")
[[ -d /run/systemd/system ]] || die 'Требуется Linux с работающим systemd.'
# До установки пакетов и сборки убедиться, что это действительно чистая установка.
for p in /opt/tuyaserver /etc/tuyaserver /var/lib/tuyaserver /var/backups/tuyaserver /etc/systemd/system/tuyaserver.service /usr/local/bin/tuyaserver; do
 [[ ! -e $p && ! -L $p ]] || die "Обнаружена существующая установка: $p. Данные не изменены."
done
[[ $(systemctl show -p LoadState --value tuyaserver.service) == not-found ]] || die 'Служба TuyaServer уже существует.'
getent passwd tuyaserver >/dev/null && die 'Пользователь tuyaserver уже существует.'
. /etc/os-release
case "${ID:-}" in debian|ubuntu|raspbian) ;; *) die 'Этот загрузчик предназначен для Debian/Ubuntu/Raspberry Pi OS.';; esac
arch=$(uname -m)
case "$arch" in x86_64|aarch64) ;; *) die "Неподдерживаемая архитектура $arch";; esac
# Пользовательский источник и код сборки не запускаются от root.
echo 'Установка системных зависимостей...'
export DEBIAN_FRONTEND=noninteractive
apt-get update
apt-get install -y --no-install-recommends ca-certificates curl openssl iproute2 coreutils tar gzip util-linux passwd sudo build-essential pkg-config
[[ -z $(ss -H -ltn 'sport = :8080') ]] || die 'Порт 8080 уже занят.'
# Rust release с LTO требует места под временные файлы.
available=$(df -Pk /var/tmp | awk 'NR==2 {print $4}')
[[ $available =~ ^[0-9]+$ ]] && ((available>=6*1024*1024)) || die 'Для локальной сборки нужно не менее 6 ГиБ свободного места в /var/tmp.'
work=$(mktemp -d /var/tmp/tuyaserver-build.XXXXXXXX)
builduser="tuya-build-$$"
created=0
cleanup(){
 if ((created)); then userdel "$builduser" >/dev/null 2>&1 || true; fi
 rm -rf -- "$work"
}
trap cleanup EXIT
trap 'exit 130' HUP INT TERM
chmod 711 "$work"
useradd --system --user-group --no-create-home --home-dir "$work/build" --shell /usr/sbin/nologin "$builduser"
created=1
install -d -m700 -o "$builduser" -g "$builduser" "$work/build"
install -m600 -o "$builduser" -g "$builduser" "$archive" "$work/build/source.tar.gz"
# Не использовать install.sh из каталога, доступного сборочному пользователю.
# Сохранить точный оригинал из доверенного архива до запуска сборки.
mapfile -t scripts < <(tar -tzf "$archive" | grep -E '^[^/]+/install\.sh$')
[[ ${#scripts[@]} == 1 ]] || die 'Архив не содержит единственный install.sh.'
tar -xOzf "$archive" "${scripts[0]}" >"$work/install.sh"
bash -n "$work/install.sh"
jobs=$(nproc); ((jobs>2)) && jobs=2
echo 'Автоматическая сборка TuyaServer Rust из исходников; компилятор устанавливается только во временный каталог.'
runuser -u "$builduser" -- env -i HOME="$work/build" PATH=/usr/bin:/bin CARGO_HOME="$work/build/cargo" RUSTUP_HOME="$work/build/rustup" BUILD_ARCH="$arch" BUILD_JOBS="$jobs" bash -c '
 set -euo pipefail
 umask 077
 cd "$HOME"
 mkdir src
 tar -xzf source.tar.gz -C src --strip-components=1 --no-same-owner --no-same-permissions
 curl --proto "=https" --tlsv1.2 -fsSL --retry 2 --max-time 120 https://sh.rustup.rs -o rustup-init.sh
 sh rustup-init.sh -y --profile minimal --default-toolchain 1.100.1 --no-modify-path
 export PATH="$CARGO_HOME/bin:$PATH"
 cd src/rust-core
 cargo +1.100.1 test --release --locked -j "$BUILD_JOBS" -- --test-threads=1
 cargo +1.100.1 build --release --locked -j "$BUILD_JOBS"
 cd ..
 bash deploy/package.sh rust-core/target/release/tuyaserver-core "$BUILD_ARCH" "$HOME/dist"
'
name="tuyaserver-linux-$arch.tar.gz"
# Подписываем только локально собранный архив; это НЕ подпись разработчика.
install -m600 "$work/build/dist/$name" "$work/$name"
openssl genpkey -algorithm ED25519 -out "$work/local-signing.pem"
openssl pkey -in "$work/local-signing.pem" -pubout -out "$work/local-public.pem"
openssl pkeyutl -sign -rawin -inkey "$work/local-signing.pem" -in "$work/$name" -out "$work/$name.sig"
rm -f "$work/local-signing.pem"
# Только один однозначный приватный IPv4-маршрут интерфейса по умолчанию.
# При неоднозначности оставляем список сетей пустым. Управление выключено.
iface=$(ip -4 route show default | awk 'NR==1 {for(i=1;i<NF;i++)if($i=="dev"){print $(i+1);break}}')
network=
host=
if [[ -n $iface ]]; then
 host=$(ip -4 -o addr show dev "$iface" scope global | awk 'NR==1 {split($4,a,"/");print a[1]}')
 mapfile -t nets < <(ip -4 route show dev "$iface" proto kernel scope link | awk '$1 ~ /^[0-9.]+\/[0-9]+$/ {split($1,a,"/");split(a[1],b,".");if(a[2]>=16 && a[2]<=30 && (b[1]==10 || (b[1]==192 && b[2]==168) || (b[1]==172 && b[2]>=16 && b[2]<=31)))print $1}')
 if ((${#nets[@]}==1)); then network=${nets[0]}; fi
fi
echo "Локальная сеть: ${network:-не определена; настройте после установки}"
args=(--bundle "$work/$name" --pubkey "$work/local-public.pem")
[[ -z $network ]] || args+=(--network "$network")
[[ -z $host ]] || args+=(--host "$host")
bash "$work/install.sh" "${args[@]}"
echo 'Установлена локально собранная версия. Официальные обновления требуют отдельно подтверждённого ключа выпуска. Временный компилятор, исходники и ключ локальной подписи удаляются.'
