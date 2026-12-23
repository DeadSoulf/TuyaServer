#!/bin/bash
set -eu
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
g++ -DPTZ_MOCK -std=c++17 -I"$1/incEn" ptz.cpp mock.cpp -pthread -o "$tmp/mock"
[[ $("$tmp/mock" --capabilities) == ptz-hold-v1 ]]
run(){ "$tmp/mock" 127.0.0.1 "$1" <<< $'test\nfixture'; }
[[ $(run probe) == 'OK channel=1' ]]
for pair in left:23 right:24 up:21 down:22 up_left:25 up_right:26 down_left:27 down_right:28 zoom_in:11 zoom_out:12; do
  cmd=${pair#*:}
  [[ $(run "${pair%:*}") == "$cmd 0"$'\n'"$cmd 1"$'\nOK channel=1' ]]
done
for flag in BAD_LOGIN BAD_CHANNEL BAD_PREVIEW BAD_START BAD_STOP; do
  export "$flag=1"
  if run left >"$tmp/log"; then exit 1; fi
  case $flag in
    BAD_LOGIN|BAD_CHANNEL|BAD_PREVIEW) [[ ! -s "$tmp/log" ]] ;;
    *) grep -qx '23 1' "$tmp/log";;
  esac
  unset "$flag"
done
if DELAY_START=1 run right >"$tmp/log"; then exit 1;fi
[[ $(grep -c '^24 0$' "$tmp/log") == 1 && $(grep -c '^24 1$' "$tmp/log") == 2 ]]
LOSE_FIRST=1 run right >"$tmp/log"
[[ $(grep -c '^24 0$' "$tmp/log") == 1 && $(grep -c '^24 1$' "$tmp/log") == 3 ]]
if BAD_CLOSE=1 run probe; then exit 1;fi
python3 - "$tmp/mock" <<'PY'
import subprocess,sys,time
for disconnect in (True,False):
    child=subprocess.Popen([sys.argv[1],"127.0.0.1","right","hold"],stdin=subprocess.PIPE,stdout=subprocess.PIPE)
    child.stdin.write(b"test\nfixture\nH")
    child.stdin.flush()
    time.sleep(.45)
    assert child.poll() is None
    if disconnect: child.stdin.close()
    assert child.wait(timeout=4)==0
    events=child.stdout.read().splitlines()
    assert events.count(b"24 0")==1 and b"24 1" in events,events
PY
echo PASS
