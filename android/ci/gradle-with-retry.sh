#!/usr/bin/env bash
set -euo pipefail
umask 077
log=$(mktemp)
trap 'rm -f "$log"' EXIT
# Retry only dependency-resolution failures with explicit transient HTTP evidence.
for attempt in 1 2 3; do
  if gradle --console=plain "$@" 2>&1 | tee "$log"; then
    exit 0
  else
    statuses=("${PIPESTATUS[@]}")
    rc=${statuses[0]}
    if (( statuses[1] != 0 )); then
      echo 'Gradle log capture failed; not retrying.' >&2
      exit 1
    fi
  fi
  if ! grep -Eqi 'Could not (resolve|download|get resource)' "$log" ||
     ! grep -Eqi 'Could not (GET|HEAD).*Received status code (408|429|500|502|503|504)([^0-9]|$)' "$log" ||
     grep -Eqi '(^|[[:space:]])error:|Compilation failed|compile[^[:space:]]* FAILED|Received status code (400|401|403|404|407)([^0-9]|$)' "$log"; then
    echo 'Gradle failed without an eligible transient dependency error; not retrying.' >&2
    exit "$rc"
  fi
  if (( attempt == 3 )); then
    echo 'Gradle transient dependency failure: all 3 attempts exhausted.' >&2
    exit "$rc"
  fi
  delay=30
  if (( attempt == 2 )); then delay=90; fi
  echo "Gradle transient dependency failure: attempt $attempt/3; retry in ${delay}s." >&2
  sleep "$delay"
done
