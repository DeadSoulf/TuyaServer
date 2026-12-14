#!/usr/bin/env bash
set -euo pipefail
helper=${1:-$(dirname "$0")/../ci/gradle-with-retry.sh}
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT
export RETRY_FIXTURE="$fixture"
export PATH="$fixture:$PATH"
cat > "$fixture/gradle" <<'STUB'
#!/usr/bin/env bash
set -eu
n=$(cat "$RETRY_FIXTURE/count"); n=$((n+1)); echo "$n" > "$RETRY_FIXTURE/count"
[[ "$*" == '--console=plain --no-daemon assembleRelease' ]] || exit 98
case "$RETRY_CASE" in
  success) exit 0 ;;
  recover) if (( n == 3 )); then exit 0; fi ;;
  compile) echo 'MainActivity.java:12: error: cannot find symbol'; exit 7 ;;
  permanent) echo 'Could not resolve dependency'; echo 'Could not GET URL. Received status code 403 from server'; exit 8 ;;
  mixed) echo 'MainActivity.java:12: error: cannot find symbol' ;;
  unrelated) echo 'Received status code 429 from server'; exit 9 ;;
esac
echo 'Could not resolve all artifacts for configuration :classpath.'
echo 'Could not GET URL. Received status code 429 from server: Too Many Requests'
exit 7
STUB
cat > "$fixture/sleep" <<'STUB'
#!/usr/bin/env bash
printf '%s\n' "$1" >> "$RETRY_FIXTURE/delays"
STUB
chmod +x "$fixture/gradle" "$fixture/sleep"
check() {
  export RETRY_CASE=$1
  local expected_rc=$2 expected_count=$3 expected_delays=$4 rc=0
  echo 0 > "$fixture/count"; : > "$fixture/delays"
  bash "$helper" --no-daemon assembleRelease > "$fixture/output" 2>&1 || rc=$?
  if [[ "$rc" != "$expected_rc" || $(cat "$fixture/count") != "$expected_count" || $(paste -sd, "$fixture/delays") != "$expected_delays" ]]; then
    cat "$fixture/output" >&2; echo "FAIL: $RETRY_CASE rc=$rc" >&2; exit 1
  fi
  echo "PASS: $RETRY_CASE"
}
check success 0 1 ''
check recover 0 3 '30,90'
check exhausted 7 3 '30,90'
check compile 7 1 ''
check permanent 8 1 ''
check mixed 7 1 ''
check unrelated 9 1 ''
