# Cell functions of a program that uses the library (`sheet.register`), as the Python manual
# describes them.
#
# By hand:
#   .venv/bin/python pysheet/test_register.py
import datetime
import sys

from officework import sheet


def check(got, want, msg):
    if got != want:
        print(f"NG: {msg}: {got!r} instead of {want!r}", file=sys.stderr)
        sys.exit(1)


b = sheet.Book()
s = b[0]

# The name: given or __name__, without regard to case; a range is one argument per cell
check(sheet.register(lambda *a: repr(a), name="Show"), "Show", "the returned name")
s["A1"], s["A2"], s["A3"], s["A4"] = 2, 2.5, "甲", True
s["B1"] = "=SHOW(A1:A5)"
check(s["B1"].value, "(2, 2.5, '甲', True, None)", "arguments")
s["B2"] = "=show(1/0)"
check(s["B2"].value, "#DIV/0!", "an error in an argument is the answer")
sheet.register(lambda *a: "new", name="show")
b.recalc()
check(s["B1"].value, "new", "a second registration replaces the first")

# A built-in name wins
sheet.register(lambda *a: -1, name="SUM")
s["B3"] = "=SUM(1,2)"
check(s["B3"].value, 3, "built-in name")
sheet.unregister("SUM")


# What a function may return
def answer(value):
    sheet.register(lambda: value, name="ANSWER")
    s["C1"] = "=ANSWER()"
    return s["C1"].value


check(answer(datetime.date(2026, 1, 5)), 46027, "a date is its serial number")
check(answer(datetime.datetime(2026, 1, 5, 12)), 46027.5, "a date-time")
check(answer(None), 0, "None is an empty value, which a formula shows as 0")
check(answer([1, 2]), "#VALUE!", "a list does not spill")
check(s["C2"].value, None, "nothing beside it")


# An exception, and a function that touches the workbook
def reciprocal(x):
    return 1 / x


sheet.register(reciprocal)
s["C3"] = "=reciprocal(0)"
check(s["C3"].value, "#PY! ZeroDivisionError: division by zero", "exception")
seen = []


def touches():
    try:
        return s["A1"].value
    except Exception as e:
        seen.append(type(e))
        raise


sheet.register(touches)
s["C4"] = "=touches()"
# (the formula is calculated when the value is read)
check(s["C4"].value.startswith("#PY! RuntimeError"), True, "the cell says so")
check(seen[:1], [RuntimeError], "the workbook inside a function")

# A formula written first, and a function taken away
s["D1"] = "=later(3)"
check(s["D1"].value, "#NAME?", "not registered yet")
sheet.register(lambda x: x + 1, name="later")
b.recalc()
check(s["D1"].value, 4, "after recalc")
check(sheet.functions()[:2], ["ZONED", "TO_ZONE"], "the functions of officework come first")
check("LATER" in [f.upper() for f in sheet.functions()], True, "the list has the registered one")
check((sheet.unregister("LATER"), sheet.unregister("later")), (True, False), "unregister")
b.recalc()
check(s["D1"].value, "#NAME?", "after unregister")
print("ok")
