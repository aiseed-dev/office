"""Cells written one after the other: the formulas are calculated when something is read, so a
long loop is quick, and what is read is always the value after the last write."""
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from officework import Workbook, sheet

FAILED = []


def check(ok, what):
    if not ok:
        FAILED.append(what)
        print("NG", what)


w = Workbook()
a = w.active
b = w.create_sheet("b")
a["A1"] = 2
a["B1"] = "=A1*10"
check(a["B1"].value == 20 or a._s["B1"] == 20, "a formula has its value at once")
a["A1"] = 3
check(a._s["B1"] == 30, "a write to a cell changes what reads it")
b["A1"] = f"='{a.title}'!B1+1"
check(b._s["A1"] == 31, "a formula of another sheet")
a["A1"] = 4
check(b._s["A1"] == 41, "a change reaches the other sheet")
a["A1"] = 5
a["A1"].font = sheet.Font(bold=True)
check(a._s.display("B1") == "50", "the shown text after a format")
check(b._s["A1"] == 51, "the other sheet after a format")

# The next row of append is below the cells that an array fills
s = w.create_sheet("c")
s["A1"] = "=SEQUENCE(4)"
s.append(["below"])
check(s._s["A5"] == "below", "append under an array")
s.append(["=ROW()", "=A6*2"])
s.append(["=ROW()", "=B6+A7"])
check([s._s["B6"], s._s["B7"]] == [12, 19], "formulas of appended rows")
s["A1"] = None
check(s._s["A2"] is None, "the cells of an array go with it")

# An iteration takes a step with each write
i = Workbook()
c = i.active
check(c._s.row_count == 0, "an empty sheet has no row")
c["C7"] = 1
check(c._s.row_count == 7, "the last row in use")


def seconds(f):
    t = time.perf_counter()
    f()
    return time.perf_counter() - t


def appended():
    s = Workbook().active
    for r in range(400):
        s.append([r, "東京"] + [1.5] * 31)


def formatted():
    w = Workbook()
    for k in range(3):
        s = w.create_sheet(f"s{k}")
        for r in range(1, 120):
            for c in range(1, 34):
                s.cell(r, c).value = 1.5
        s["A200"] = "=SUM(A1:A119)"
        for r in range(1, 120):
            s.cell(r, 3).number_format = "0.0"


# Each took more than ten seconds in the build for tests when every write calculated the sheet
check(seconds(appended) < 5, "400 rows are appended quickly")
check(seconds(formatted) < 5, "formats on several sheets are put quickly")

print("NG" if FAILED else "OK", "test_writes")
sys.exit(1 if FAILED else 0)
