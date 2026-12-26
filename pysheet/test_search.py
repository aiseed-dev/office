# The folder search from Python (`officework.search`): the same search as the dialog
# "Search a folder" of the app.
#
# By hand:
#   .venv/bin/python pysheet/test_search.py
import os
import sys
import tempfile
from pathlib import Path

import officework
from officework import Document, Workbook


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


d = tempfile.mkdtemp(prefix="ow-search-")
os.makedirs(os.path.join(d, "報告"))
os.makedirs(os.path.join(d, ".hidden"))


def put(rel, text):
    with open(os.path.join(d, rel), "w", encoding="utf-8") as f:
        f.write(text)


put("見積書.md", "見積書の表紙\n金額は後で\n")
put("下書き.md", "見積書 下書き\n")
put("報告/打合せ.md", "見積り書を送る\nABC 123\n")
put(".hidden/x.md", "見積書\n")
doc = Document()
doc.add_paragraph("見積書の確認")
doc.save(os.path.join(d, "確認.docx"))
wb = Workbook()
wb.active["A1"] = "見積書"
wb.active["B1"] = "金額"
wb.save(os.path.join(d, "台帳.xlsx"))

# The path relative to the folder, with "/" on every OS. Both sides are resolved
# first: on macOS the temporary folder is a link (/var -> /private/var).
rel = lambda r: Path(os.path.realpath(r.path)).relative_to(os.path.realpath(d)).as_posix()

# Words, the file name first, and the documents' contents are read
r = officework.search(d, "見積書")
names = sorted(rel(x) for x in r)
check(names == ["下書き.md", "台帳.xlsx", "報告/打合せ.md", "確認.docx", "見積書.md"],
      f"fuzzy names: {names}")
check(rel(r[0]) == "見積書.md", f"the name that holds the words comes first: {rel(r[0])}")
check(r.hits == sum(len(x.hits) for x in r) and r.looked >= 5 and not r.cut, "counts")
near = [x for x in r if rel(x) == "報告/打合せ.md"][0]
check(near.near and near.hits[0].near, "okurigana difference is a near match")

# Spans are character offsets of the line, with the line number from 1
top = r[0].hits[0]
check(top.line == 1 and top.text == "見積書の表紙" and top.spans == [(0, 3)], f"hit: {top}")
check(top.highlighted() == "[見積書]の表紙", top.highlighted())

# -word leaves files out; "phrase"; width, kana and case differences in fuzzy
check(sorted(rel(x) for x in officework.search(d, "見積書 -下書き")) == sorted(n for n in names if n != "下書き.md"),
      "-word")
check([rel(x) for x in officework.search(d, "abc １２３")] == ["報告/打合せ.md"], "width and case ignored")
check(officework.search(d, "abc", case=True) == [], "case option")

# Exact: the characters as they are (no near matches)
ex = officework.search(d, "見積書", fuzzy=False)
check("報告/打合せ.md" not in [rel(x) for x in ex], "exact has no near match")
check(officework.search(d, "ABC １２３", fuzzy=False) == [], "exact does not fold the width")

# files, limit, and a folder that is not there
check([rel(x) for x in officework.search(d, "見積書", files="*.docx")] == ["確認.docx"], "files")
check(len(officework.search(d, "見積書", limit=2)) == 2, "limit")
try:
    officework.search(os.path.join(d, "none"), "x")
    check(False, "a missing folder must raise")
except NotADirectoryError:
    pass
check(officework.search(d, "   ") == [], "empty query")

# "a phrase", also after "-"; several patterns; what a result carries
put("旅費.md", "交通費 の精算\n")
put("旅費.txt", "精算 交通費\n")
name = lambda q, **k: sorted(rel(x) for x in officework.search(d, q, **k))
check(name("交通費 精算") == ["旅費.md", "旅費.txt"], "both words, in any order")
check(name('"精算 交通費"') == ["旅費.txt"], "phrase")
check(name('"精算 交通費"', fuzzy=False) == ["旅費.txt"], "phrase, exact")
check(name('精算 -"精算 交通費"') == ["旅費.md"], "-phrase")
check(name("精算", files="*.md; *.docx") == ["旅費.md"], "several patterns")
one = officework.search(d, "精算", files="*.txt")[0]
check(one.size == os.path.getsize(one.path) and abs(one.modified - os.path.getmtime(one.path)) < 1, "size, modified")

# Every document the app opens is read, templates and workbooks with macros too; one that
# cannot be read is counted
wb = Workbook()
wb.active["A1"] = "稟議"
wb.save(os.path.join(d, "稟議.xlsx"))
wb.save(os.path.join(d, "稟議.ods"))
os.rename(os.path.join(d, "稟議.xlsx"), os.path.join(d, "稟議.xlsm"))
doc = Document()
doc.add_paragraph("稟議")
doc.save(os.path.join(d, "稟議.odt"))
doc.save(os.path.join(d, "稟議.dotx"))
doc.save(os.path.join(d, "稟議.ott"))
check(name("稟議") == ["稟議.dotx", "稟議.ods", "稟議.odt", "稟議.ott", "稟議.xlsm"], f"formats: {name('稟議')}")
check(officework.search(d, "稟議").unread == 0, "all read")
with open(os.path.join(d, "壊れた.docx"), "wb") as f:
    f.write(b"PK")
check(officework.search(d, "稟議").unread == 1, "a damaged document is counted")
print("ok")
