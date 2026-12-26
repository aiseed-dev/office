#!/usr/bin/env python3
"""Checks that the English and the Japanese edition of a manual have the same shape.

    python3 tools/manual_pair_check.py

The two editions of docs/en and docs/ja (and of officepress/docs) are compared by their
headings (the level of each, in order) and by the number of their source blocks and tables.
The words are not compared. Ends with 1 when a pair differs or an edition is missing.
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# Written by a program from a table of each language: other checks compare them
MADE = {"functions.adoc", "README.adoc"}


def shape(path):
    """The headings (level, text) outside blocks, and how many source blocks and tables there are."""
    heads, blocks, tables, fence = [], 0, 0, None
    for line in path.read_text(encoding="utf-8").splitlines():
        s = line.rstrip()
        if fence:
            if s == fence:
                fence = None
            continue
        if re.fullmatch(r"-{4,}|\.{4,}|/{4,}|\+{4,}", s):
            fence = s
            blocks += s[0] in "-."
        elif s == "|===":
            tables += 1
        elif m := re.match(r"(={1,6}) (\S.*)", s):
            heads.append((len(m[1]), m[2]))
    return heads, blocks, tables // 2


def main():
    wrong = pairs = 0
    for base in (ROOT / "docs", ROOT / "officepress" / "docs"):
        en, ja = ({p.name for p in (base / lang).glob("*.adoc")} for lang in ("en", "ja"))
        for name in sorted((en | ja) - MADE):
            if name not in en or name not in ja:
                print(f"{base.relative_to(ROOT)}: {name} has no {'English' if name not in en else 'Japanese'} edition")
                wrong += 1
                continue
            pairs += 1
            a, b = shape(base / "en" / name), shape(base / "ja" / name)
            if [h[0] for h in a[0]] != [h[0] for h in b[0]]:
                wrong += 1
                at = next((i for i, (x, y) in enumerate(zip(a[0], b[0])) if x[0] != y[0]), min(len(a[0]), len(b[0])))
                near = lambda h: " ".join(("=" * h[at][0], h[at][1])) if at < len(h) else "(no more)"
                print(f"{name}: {len(a[0])} headings in English, {len(b[0])} in Japanese; the first difference is"
                      f" at {at + 1}: {near(a[0])} / {near(b[0])}")
            for what, x, y in (("listings", a[1], b[1]), ("tables", a[2], b[2])):
                if x != y:
                    wrong += 1
                    print(f"{name}: {x} {what} in English, {y} in Japanese")
    print(f"{pairs} pairs of manuals, {wrong} differences")
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main())
