# The old formats from Python (.doc and .xls are read and never written), where the pictures
# of a text file may come from, and the font of an equation.
#
# By hand:
#   .venv/bin/python pysheet/test_old_formats.py
import os
import sys
import tempfile
from pathlib import Path

from officework import doc, sheet, tex

REPO = Path(os.environ.get("OW_REPO", Path(__file__).resolve().parent.parent))


def check(got, want, msg):
    if got != want:
        print(f"NG: {msg}: {got!r} instead of {want!r}", file=sys.stderr)
        sys.exit(1)


def refused(f, word, msg):
    try:
        f()
    except (ValueError, OSError) as e:
        check(word in str(e), True, f"{msg} says what to do ({e})")
        return
    check("accepted", "refused", msg)


tmp = tempfile.TemporaryDirectory(prefix="ow-old-")
at = lambda name: os.path.join(tmp.name, name)

# A .doc reads as the .docx Word made of the same document
folder = REPO / "ooxml" / "testdata" / "word97"
for name in ("minutes", "form", "03-ruby"):
    old, new = (doc.Doc.open(str(folder / (name + ext))) for ext in (".doc", ".docx"))
    check([p.text for p in old.paragraphs], [p.text for p in new.paragraphs], f"{name}: paragraphs")
    check(old.block_count, new.block_count, f"{name}: blocks")
old.save(at("new.docx"))
check([p.text for p in doc.Doc.open(at("new.docx")).paragraphs], [p.text for p in new.paragraphs], "saved as docx")
refused(lambda: old.save(at("new.doc")), "docx", ".doc is not written")
check(os.path.exists(at("new.doc")), False, "nothing is left")

# An .xls reads as the xlsx it was made from
folder = REPO / "sheet" / "tests" / "data" / "xls"
names = sorted(p.stem for p in folder.glob("*.xls") if (folder / (p.stem + ".xlsx")).exists())
check(len(names) > 0, True, "there are .xls files to read")
for name in names:
    old, new = (sheet.Book.open(str(folder / (name + ext))) for ext in (".xls", ".xlsx"))
    check(old.sheet_names, new.sheet_names, f"{name}: sheets")
    # Formulas are left out: LibreOffice, which made these files, stored 0 for some it had not calculated
    cells = lambda b: {(c.row, c.column): c.value for row in b[0].iter_rows() for c in row
                       if isinstance(c.value, str) and not b[0].formula(c.coordinate)}
    check(cells(old), cells(new), f"{name}: the texts of the first sheet")
refused(lambda: old.save(at("new.xls")), "xlsx", ".xls is not written")
check(os.path.exists(at("new.xls")), False, "nothing is left")

# Where the pictures of a .md may come from: each word lets one more place in
with open(at("p.md"), "w", encoding="utf-8") as f:
    f.write("![a](../none.png)\n\n![b](\\\\\\\\server\\\\share\\\\p.png)\n\n![c](https://example.invalid/x.png)\n")
cannot = lambda images: [what.startswith("絵を読み込めません") for what, _ in doc.Doc.open(at("p.md"), images=images).unsupported]
check(cannot("folder"), [False, False, False], "folder: all three are refused by the place")
check(cannot("computer"), [True, False, False], "computer: only the full path was tried")
if sys.platform != "win32":  # Windows would look for the server
    check(cannot("network"), [True, True, False], "network: the share was tried too")
try:
    doc.Doc.open(at("p.md"), images="everywhere")
    check("accepted", "ValueError", "another word")
except ValueError:
    pass

# The font of the Japanese in an equation: a name the machine does not have gives the default
plain = tex.to_svg(r"\text{売上}")
check(tex.to_svg(r"\text{売上}", font="no such font"), plain, "unknown font")
print("ok")
