#!/usr/bin/env bash
# Runs the Python tests given (tests.yml) and fails at the end if one of them failed, so that one
# run shows all the failures of a system. The last lines of a failed test go into an annotation:
# the log and the step summary need a sign-in, the annotations do not.
#
#   bash tools/ci-python.sh pysheet/test_flet.py pysheet/test_tex.py
set -uo pipefail
log="$(mktemp)"
code=0
for t in "$@"; do
  echo "== $t"
  if ! (cd "$(dirname "$t")" && python -P "$(basename "$t")") >"$log" 2>&1; then
    code=1
    if [ -n "${GITHUB_ACTIONS:-}" ]; then
      echo "::error title=$(basename "$t")::$(tail -n 8 "$log" | tr '\r\n' '  ' | cut -c1-900)"
    fi
  fi
  cat "$log"
done
rm -f "$log"
exit "$code"
