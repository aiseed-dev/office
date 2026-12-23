#!/usr/bin/env bash
# cargo test を回し、落ちたら**どの試験が落ちたか**を走行ページの要約
# (GITHUB_STEP_SUMMARY)に書き出す。
#
# なぜ要るか: CI のログは認証が要り、貼ってもらえるのは大抵ログの尻尾 —
# そこには「1 failed」までしか出ず、落ちた試験の**名前**が届かない。
# 3 OS 対応の週(2026-08-13)にこの往復を4回やった。名前さえあれば
# 1回で済んでいた。以後、機械が自分で名乗る。
#
# Windows の runner でも Git Bash で動く(step に shell: bash と書く)。
set -uo pipefail
log="${RUNNER_TEMP:-/tmp}/cargo-test.log"
cargo test "$@" 2>&1 | tee "$log"
code=${PIPESTATUS[0]}
if [ "$code" -ne 0 ] && [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
  {
    echo "### 落ちた試験 — \`cargo test $*\`"
    echo '```'
    # failures: の塊(名前の一覧)。--no-fail-fast だと複数回出る
    grep -A 40 '^failures:$' "$log" | head -160
    echo '```'
    # 前は -A 8 だった。python_smoke の失敗は panic の文の中にスクリプトの
    # stdout / stderr が丸ごと入るので、8行では Python の traceback の
    # 手前で切れていた
    echo "落ちた場所(panicked の前後):"
    echo '```'
    grep -B 2 -A 40 'panicked at' "$log" | head -200
    echo '```'
    # **試験まで行けずに落ちた分は、上の2つのどちらにも出ない**
    # (2026-08-24、mac の python_smoke で踏んだ — 要約が空のまま
    # 「1 target failed」だけが残り、原因の往復がもう1回増えた)。
    # 組めない・リンクできない・信号で死んだ、をここで拾う
    echo "試験の外の失敗(組めない・リンクできない・信号で死んだ):"
    echo '```'
    grep -B 4 -A 12 -E "^error: test failed|^error: could not compile|error: linking|process didn't exit successfully|signal: [0-9]|dyld\[" "$log" | head -120
    echo '```'
    echo "結び(どの対象が落ちたか):"
    echo '```'
    grep -A 10 -E '^error: [0-9]+ targets? failed' "$log" | head -20
    echo '```'
  } >> "$GITHUB_STEP_SUMMARY"
fi
# The step summary and the log need a sign-in; the annotations do not. Put the
# names of the failed tests and the first panic lines there as well, so they can
# be read from outside (GitHub shows up to 10 errors of a step).
# `|| [ -n "$l" ]`: the `cut` of macOS ends without a newline, and `read` then
# fails on the only line, so the panic message was missing there.
if [ "$code" -ne 0 ] && [ -n "${GITHUB_ACTIONS:-}" ]; then
  grep -A 40 '^failures:$' "$log" | grep -E '^    [A-Za-z0-9_:]+$' | sort -u | head -6 \
    | while read -r t; do echo "::error title=failed test::$t"; done
  grep -A 3 'panicked at' "$log" | grep -v '^--$' | head -12 | tr '\n' ' ' | cut -c1-900 \
    | while read -r l || [ -n "$l" ]; do echo "::error title=panic::$l"; done
  grep -E "^error: could not compile|error: linking|process didn't exit successfully" "$log" | head -2 \
    | while read -r l; do echo "::error title=not a test failure::$l"; done
fi
exit "$code"
