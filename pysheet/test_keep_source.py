# Tests that officework keeps the source of an .adoc, .md and .sheet.adoc file it opens:
# a save with no edit writes the same bytes, and an edit changes only the edited lines.
# Run by tests/python_smoke.rs (the folder of the manuals comes from the environment
# variable DOCS_JA).
import difflib
import os
import shutil
import sys
import tempfile

from officework import doc, sheet as office_sheet


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


def read(p):
    with open(p, "rb") as f:
        return f.read().decode("utf-8")


def changed_lines(a, b):
    """The lines that were removed or added (the lines of a diff without its context)"""
    return [l for l in difflib.unified_diff(a.split("\n"), b.split("\n"), lineterm="", n=0)
            if l[:1] in "+-" and l[:3] not in ("+++", "---")]


MD = ("---\n書式: 通知文\n---\n"
      "# 報告\n\n"
      "本文は **太字** と<br>改行を持つ。\n\n"
      "* 一つ目\n* 二つ目\n\n"
      "| 項目 | 金額 |\n|---|---:|\n| 机 | 12,000 |\n| 椅子 | 8,000 |\n\n"
      "最後の段落。\n")

SHEET = (":書式: 標準\n= 見本\n\n"
         "// a comment that a person wrote\n"
         ".basic\n[cols=\"1,3\"]\n|===\n"
         "|屋号 |みほん商店\n|氏名 |見本 太郎\n|区分 |開業\n"
         "|===\n")

with tempfile.TemporaryDirectory() as t:
    # --- .adoc: a hand-written manual ---
    for name in ("writer-manual.adoc", "calc-manual.adoc"):
        src = os.path.join(os.environ.get("DOCS_JA", ""), name)
        if not os.path.isfile(src):
            print(f"skip {name}: no such file")
            continue
        p = os.path.join(t, name)
        shutil.copy(src, p)
        before = read(p)
        d = doc.Doc.open(p)
        out = os.path.join(t, "out-" + name)
        d.save(out)
        check(read(out) == before, f"{name}: a save with no edit changes bytes")
        # Save to the same path too
        d.save(p)
        check(read(p) == before, f"{name}: a save over the file changes bytes")
        # One paragraph changed
        paras = d.paragraphs
        i = next(k for k, q in enumerate(paras) if len(q.text) > 20 and q.style in ("Normal", "本文", "body"))
        old = paras[i].text
        paras[i].text = old + "（追記）"
        d.save(out)
        diff = changed_lines(before, read(out))
        check(len(diff) <= 2, f"{name}: one paragraph edit changed {len(diff)} lines: {diff[:6]}")
        check(any("（追記）" in l for l in diff), f"{name}: the edit is in the diff")
        # The block API: one block added and one removed
        d = doc.Doc.open(p)
        d.insert_blocks(5, "追加した段落です。")
        d.delete_blocks(8)
        d.save(out)
        diff = changed_lines(before, read(out))
        check(len(diff) <= 4 and any("追加した段落です。" in l for l in diff), f"{name}: block API edit: {diff[:8]}")

    # --- .md: front matter, <br>, lists, a table ---
    p = os.path.join(t, "r.md")
    with open(p, "w", encoding="utf-8", newline="") as f:
        f.write(MD)
    d = doc.Doc.open(p)
    out = os.path.join(t, "o.md")
    d.save(out)
    check(read(out) == MD, f"md: a save with no edit changes bytes: {read(out)!r}")
    d.paragraphs[-1].text = "最後の段落を直した。"
    d.save(out)
    diff = changed_lines(MD, read(out))
    check(diff == ["-最後の段落。", "+最後の段落を直した。"], f"md: one paragraph edit: {diff}")
    d = doc.Doc.open(p)
    t0 = d.tables[0]
    t0.cell(2, 1).text = "9,999"
    d.save(out)
    diff = changed_lines(MD, read(out))
    check(len(diff) == 2 and "8,000" in diff[0] and "9,999" in diff[1], f"md: one table cell edit: {diff}")

    # --- .sheet.adoc: cols and a comment ---
    p = os.path.join(t, "台帳.sheet.adoc")
    with open(p, "w", encoding="utf-8", newline="") as f:
        f.write(SHEET)
    b = office_sheet.Book.open(p)
    out = os.path.join(t, "出.sheet.adoc")
    b.save(out)
    check(read(out) == SHEET, f"sheet.adoc: a save with no edit changes bytes: {read(out)!r}")
    ws = b[0]
    ws.cell(2, 2, "見本 次郎")
    b.save(out)
    diff = changed_lines(SHEET, read(out))
    check(diff == ["-|氏名 |見本 太郎", "+|氏名 |見本 次郎"], f"sheet.adoc: one cell edit: {diff}")

print("ok")
