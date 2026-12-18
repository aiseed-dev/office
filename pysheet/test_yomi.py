# The readings of a Japanese text from Python (`officework.yomi`, `officework.yomi_parts`).
# With the reading dictionary installed (OFFICEWORK_YOMI, or officework-yomi.bin in
# ~/.local/share/officework/yomi/) the readings are checked; without it the error is.
#
# By hand:
#   OFFICEWORK_YOMI=/mnt/hdd2/officework/mozc/out/officework-yomi.bin .venv/bin/python pysheet/test_yomi.py
import sys

import officework


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


if officework._sheet.yomi_path() is None:
    try:
        officework.yomi("日本語")
    except RuntimeError as e:
        check("not installed" in str(e), f"the error does not say it: {e}")
    else:
        check(False, "no error without the dictionary")
    try:
        officework.yomi_parts("日本語")
    except RuntimeError:
        pass
    else:
        check(False, "no error from yomi_parts without the dictionary")
    print("the reading dictionary is not installed: only the error was checked")
else:
    check(officework.yomi("日本語を読む") == "にほんごをよむ", officework.yomi("日本語を読む"))
    parts = officework.yomi_parts("人気のない路地を歩く")
    check("".join(s for s, _ in parts) == "人気のない路地を歩く", f"the pieces do not cover the text: {parts}")
    check(("路地", "ろじ") in parts, parts)
    # kana and ASCII read as themselves, katakana as hiragana
    check(officework.yomi("ABC123です") == "ABC123です", officework.yomi("ABC123です"))
    check(officework.yomi("テスト") == "てすと", officework.yomi("テスト"))
    # a kanji that no word covers has the reading ""
    check(officework.yomi_parts("鑪")[0][1] in ("", "たたら"), officework.yomi_parts("鑪"))
    print("yomi OK")
