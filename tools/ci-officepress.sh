#!/usr/bin/env bash
# Runs every aiseed press test (tests.yml) and fails at the end if one of them failed, so that
# one run shows all the failures of a system. The last lines of a failed test go into an
# annotation: the log and the step summary need a sign-in, the annotations do not.
# On Windows it runs in Git Bash (`shell: bash`).
#
#   tools/ci-officepress.sh             the source, with the `python` of PATH
#   tools/ci-officepress.sh <python>    the aiseed press that is installed in that Python
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1
# `pwd -W` is the Windows form of the folder (C:/...); only Git Bash knows it
root="$(pwd -W 2>/dev/null || pwd)"
python="${1:-python}"
if [ $# = 0 ]; then export PYTHONPATH="$root/officepress/src"; else unset PYTHONPATH; fi
log="$(mktemp)"
code=0
for t in officepress/tests/test_*.py; do
  echo "== $t"
  if ! "$python" -B -P "$t" >"$log" 2>&1; then
    code=1
    if [ -n "${GITHUB_ACTIONS:-}" ]; then
      echo "::error title=$(basename "$t")::$(tail -n 6 "$log" | tr '\r\n' '  ' | cut -c1-900)"
    fi
  fi
  cat "$log"
done
rm -f "$log"
exit "$code"
