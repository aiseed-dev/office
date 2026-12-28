"""Colours as people write them: `#C00000`, `C00000` and `FFC00000` are one colour in the file,
and what is no colour is refused. Before, `#C00000` was written into the file as it is, and
openpyxl could not open it."""
import os
import re
import sys
import tempfile
import zipfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from officework import Workbook, sheet
from officework import doc

FAILED = []


def check(ok, what):
    if not ok:
        FAILED.append(what)
        print("NG", what)


def saved(change):
    """All parts of a workbook after `change(workbook, sheet)`"""
    w = Workbook()
    s = w.active
    s["A1"] = 1
    s["A2"] = 2
    change(w, s)
    with tempfile.TemporaryDirectory() as d:
        path = os.path.join(d, "a.xlsx")
        w.save(path)
        with zipfile.ZipFile(path) as z:
            return "".join(z.read(n).decode("utf-8", "replace") for n in z.namelist() if n.endswith(".xml"))


def font(c):
    return lambda w, s: setattr(s["A1"], "font", sheet.Font(color=c))


def fill(c):
    return lambda w, s: setattr(s["A1"], "fill", sheet.PatternFill("solid", start_color=c))


def border(c):
    return lambda w, s: setattr(s["A1"], "border", sheet.Border(top=sheet.Side("thin", color=c)))


def tab(c):
    return lambda w, s: setattr(s.sheet_properties, "tabColor", c)


def rule(c):
    return lambda w, s: s._s.conditional_formatting_databar("A1:A2", color=c)


for name, change in (("font", font), ("fill", fill), ("border", border), ("tab", tab), ("data bar", rule)):
    plain = saved(change("C00000"))
    check('rgb="FFC00000"' in plain, f"{name}: the colour is in the file")
    for c in ("#C00000", "FFC00000", "#FFC00000"):
        check(saved(change(c)) == plain, f"{name}: {c} is C00000")
    check(not re.search(r'rgb="[^"]*[^0-9A-Fa-f"]', plain), f"{name}: only digits")

for name, change in (("font", font), ("fill", fill), ("border", border)):
    for c in ("red", "C0", "#12345G"):
        try:
            saved(change(c))
            check(False, f"{name}: {c} is refused")
        except ValueError as e:
            check("RRGGBB" in str(e), f"{name}: the message for {c}: {e}")

d = doc.Document()
r = d.add_paragraph("x").runs[0]
r.font.color.rgb = "#C00000"
check(str(r.font.color.rgb) == "C00000", "the colour of a document's text")

print("NG" if FAILED else "OK", "test_colors")
sys.exit(1 if FAILED else 0)
