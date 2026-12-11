#!/usr/bin/env bash
# Read-only preflight; no disk, package, firewall or service changes.
set -euo pipefail
failures=0
check() { if "$@" >/dev/null 2>&1; then return 0; else return 1; fi; }
fail() { printf 'BLOCKED: %s\n' "$*"; failures=$((failures+1)); }
pass() { printf 'PASS: %s\n' "$*"; }
printf 'Virtualization: %s\n' "$(systemd-detect-virt || true)"
printf 'CPU cores: %s\n' "$(nproc)"
if [[ $EUID -eq 0 ]]; then pass 'administrator'; else fail 'administrator required for system deployment'; fi
if check docker info && check docker compose version; then pass 'Docker Engine and Compose'; else fail 'Docker Engine or Compose unavailable'; fi
if [[ -c /dev/dri/renderD128 ]]; then printf 'GPU: render node present (permissions and driver still require verification)\n'; else printf 'GPU: no standard render node; software decode only until verified\n'; fi
if [[ $# -ne 1 ]]; then
    fail 'provide a dedicated existing mounted archive directory'
else
    media=$(realpath -e -- "$1" 2>/dev/null || true)
    if [[ -n "$media" && -d "$media" && "$media" != / ]] && check mountpoint -q -- "$media" && [[ $(stat -c %d "$media") != $(stat -c %d /) ]]; then
        available=$(df -Pk "$media" | awk 'NR==2 {print $4}')
        if [[ "$available" =~ ^[0-9]+$ ]] && ((available>=104857600)); then pass 'dedicated mounted storage with at least 100 GiB available'; else fail 'archive requires at least 100 GiB available'; fi
    else
        fail 'not a separate mounted filesystem; refusing system disk'
    fi
fi
if command -v ss >/dev/null; then
    for port in 5000 8971; do
        if ss -ltnH | awk -v p=":$port" '$4 ~ p "$" {found=1} END {exit !found}'; then fail "TCP port $port occupied (check existing deployment)"; else pass "TCP port $port free"; fi
    done
else fail 'ss unavailable; cannot verify ports'; fi
if [[ -e /opt/tuyaserver-frigate ]]; then fail 'existing deployment; use an upgrade workflow'; else pass 'no existing installation directory'; fi
printf 'Blocking checks: %s\n' "$failures"
((failures==0))
