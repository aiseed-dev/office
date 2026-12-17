# Tests of the large-table sheet in officework.sheet: a table kept in columns,
# made and read with write_df / read_df. Run by tests/python_smoke.rs.
#
# No DataFrame library is needed: a table of cells is turned into an Arrow
# stream with read_df (it returns a polars DataFrame when polars is there and
# the Arrow stream object otherwise, and write_df takes both).
import datetime as dt
import os
import sys
import tempfile
import zipfile

from officework import sheet as office_sheet


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


def refused(fn, *words):
    """Calls fn and returns the message of its ValueError (None when it passes)."""
    try:
        fn()
    except ValueError as e:
        for w in words:
            check(w in str(e), f"the message lacks {w!r}: {e}")
        return str(e)
    check(False, "a ValueError was expected")


def source():
    """A table of cells: text, whole numbers, dates, logical values, fractions, with gaps."""
    wb = office_sheet.Book()
    s = wb[0]
    for c, h in enumerate(["品名", "金額", "日付", "済", "率"], start=1):
        s.cell(1, c, h)
    data = [
        ("りんご", 100, dt.date(2026, 1, 5), True, 0.5),
        ("みかん", None, dt.date(2026, 1, 6), False, 1.25),
        ("りんご", 300, None, None, None),
        (None, 400, dt.date(2026, 2, 1), True, 2.0),
    ]
    for r, row in enumerate(data, start=2):
        for c, v in enumerate(row, start=1):
            if v is not None:
                s.cell(r, c, v)
    return s.read_df()


def new_book():
    wb = office_sheet.Book()
    ws = wb[0]
    ws.title = "売上"
    return wb, ws


def table_of(ws):
    return [list(r) for r in ws.values()]


# ── make a large-table sheet, read it, compare with the same table of cells ──
frame = source()
wb, ws = new_book()
check(not ws.is_large_table, "a new sheet is not a large-table sheet")
shape = ws.write_df(frame, large_table=True)
check(shape == (5, 5), f"write_df returns (rows with the header, columns): {shape}")
check(ws.is_large_table, "large_table=True makes a large-table sheet")
check(ws.shape == (5, 5), f"shape: {ws.shape}")

cells_wb = office_sheet.Book()
cells_ws = cells_wb[0]
cells_ws.write_df(frame)
check(not cells_ws.is_large_table, "write_df without large_table writes cells")
check(table_of(ws) == table_of(cells_ws), f"values differ from the cells: {table_of(ws)} {table_of(cells_ws)}")
for ref in ["A1", "B2", "C2", "C3", "C4", "D2", "D3", "D4", "E3"]:
    check(ws.display(ref) == cells_ws.display(ref), f"display {ref}: {ws.display(ref)!r} {cells_ws.display(ref)!r}")
check(ws["C2"].value == cells_ws["C2"].value and ws["C2"].value == dt.date(2026, 1, 5), f"a date column reads as dates: {ws['C2'].value!r}")
check(ws["C2"].number_format == "yyyy/m/d", f"the date column's format: {ws['C2'].number_format}")
check(ws["B2"].value == 100 and ws["B3"].value is None, "numbers and empty values")
check(ws["D3"].value is False and ws["D4"].value is None, "logical values")
check(ws["A5"].value is None, "an empty text")

# read_df gives the same table back
back = ws.read_df()
check(back.shape == (4, 5), f"read_df shape: {back.shape}")
check(list(back.columns) == ["品名", "金額", "日付", "済", "率"], f"read_df columns: {back.columns}")
chk = office_sheet.Book()[0]
chk.write_df(back)
check(table_of(chk) == table_of(cells_ws), "read_df of a large-table sheet is the table of the cells")
check(chk.display("C2") == "2026/1/5", f"dates come back as dates: {chk.display('C2')}")

# a range goes through the values
part = ws.read_df("A1:B3", header=True)
check(part.shape == (2, 2), f"read_df with a range: {part.shape}")

# ── formulas on another sheet read the table ─────────────────────────────────
other = wb.create_sheet("集計")
other["A1"] = "=SUM(売上[金額])"
other["A2"] = '=VLOOKUP("みかん",売上!A:C,3,FALSE)'
other["A3"] = "=COUNTA(売上[品名])"
other["A4"] = "=売上!B2+売上!B5"
wb.recalc()
check(other["A1"].value == 800, f"SUM over the table: {other['A1'].value}")
check(other["A2"].value is not None and other["A2"].value == 46028, f"VLOOKUP: {other['A2'].value}")
check(other["A3"].value == 3, f"COUNTA: {other['A3'].value}")
check(other["A4"].value == 500, f"cell references: {other['A4'].value}")

# ── writing a value ──────────────────────────────────────────────────────────
ws["B2"] = 500
check(ws["B2"].value == 500, "a value goes into the table")
ws["B3"] = None
check(ws["B3"].value is None, "None empties a place")
ws["C3"] = dt.date(2026, 3, 1)
check(ws["C3"].value == dt.date(2026, 3, 1), f"a date: {ws['C3'].value!r}")
refused(lambda: ws.__setitem__("B2", "x"), "金額", "文字列")
refused(lambda: ws.__setitem__("B2", "=1+1"), "数式")
refused(lambda: ws.__setitem__("Z99", 1), "Z99")
refused(lambda: ws.__setitem__("B1", 5), "見出し")
check(ws["B2"].value == 500, "a refused value leaves the table as it was")
ws["B1"] = "売上額"
check(ws["B1"].value == "売上額", "a text on row 1 renames the column")
ws["B1"] = "金額"

# ── what a large-table sheet does not do ─────────────────────────────────────
NO = "大きな表のシートでは、この操作はできません。"
shared = refused(lambda: ws.merge_cells("A1:B2"), NO, "to_cells")
refused(lambda: ws["A2"].__setattr__("number_format", "0"), NO)
refused(lambda: ws._s.set_fmt("A2", bold=True), NO)
refused(lambda: ws._s.move_range("A1:B2", 1, 0), NO)
refused(lambda: ws._s.set_array_formula("A1:A2", "=1"), NO)
refused(lambda: ws._s.set_comment("A2", "メモ"), NO)
refused(lambda: ws._s.set_hyperlink("A2", "https://example.com/"), NO)
refused(lambda: ws._s.add_table("A1:B2", "別表", None, True, False, True, False, True), NO)
refused(lambda: ws._s.remove_table("売上"), NO)
refused(lambda: ws._s.write_array([[1, 2]], "A1"), NO)
refused(lambda: ws._s.add_pivot("A1:B4", "G1", ["品名"], "金額"), NO)
check(ws._s.unmerge_cells("A1:B2") == 0, "unmerge has nothing to do")
check(ws._s.comment("A2") is None and ws._s.hyperlink("A2") is None, "reading comments and links")
check(ws.is_large_table and ws.shape == (5, 5), "the refusals changed nothing")
# the things that do not touch cells are allowed
ws.freeze_panes = "A2"
check(ws.freeze_panes == "A2", "freeze panes")
ws._s.set_col_width("A", 20.0)
ws.insert_row(3)
check(ws.shape == (6, 5) and ws["A3"].value is None and ws["A4"].value == "みかん", "insert_row")
ws.remove_row(3)
check(ws.shape == (5, 5) and ws["A3"].value == "みかん", "remove_row")
ws.insert_col("F")
check(ws.shape == (5, 6) and ws["F1"].value == "列1", f"insert_col: {ws.shape} {ws['F1'].value}")
ws.remove_col("F")
check(ws.shape == (5, 5), "remove_col")

# ── write_df onto a large-table sheet ────────────────────────────────────────
refused(lambda: ws.write_df(frame, "B2"), "A1", "header")
refused(lambda: ws.write_df(frame, header=False), "A1", "header")
refused(lambda: office_sheet.Book()[0].write_df(frame, "B2", large_table=True), "A1")
check(ws.shape == (5, 5), "refused write_df changed nothing")
ws.write_df(frame.select("品名", "金額") if hasattr(frame, "select") else frame)
check(ws.is_large_table, "write_df on a large-table sheet keeps it a large-table sheet")

# ── append ───────────────────────────────────────────────────────────────────
ws.write_df(frame)
ws.append(["もも", 50, dt.date(2026, 4, 1), True, 0.75])
check(ws.shape == (6, 5) and ws["A6"].value == "もも" and ws["B6"].value == 50, f"append: {ws.shape}")
ws.append({"A": "ぶどう", "B": 7})
check(ws.shape == (7, 5) and ws["A7"].value == "ぶどう" and ws["C7"].value is None, "append a dict")
refused(lambda: ws.append(["x", "y"]), "金額", "文字列")
check(ws.shape == (7, 5), "an append that does not fit adds no row")
refused(lambda: ws.append(["a", 1, None, None, None, 6]), "F8")
check(ws.shape == (7, 5), "an append past the last column adds no row")

# ── to_cells / to_large_table ────────────────────────────────────────────────
before = table_of(ws)
ws.to_cells()
check(not ws.is_large_table, "to_cells")
check(table_of(ws) == before, "to_cells keeps the values")
check(ws["C2"].number_format == "yyyy/m/d", "to_cells keeps the column's format")
ws["D2"] = "メモ"  # a cell can hold what a column cannot
refused(lambda: ws.to_large_table(), "D")
check(not ws.is_large_table, "a refused to_large_table leaves the sheet")
ws["D2"] = True
ws.to_large_table()
check(ws.is_large_table and table_of(ws) == before, "to_large_table")
other["A1"] = "=SUM(売上[金額])"
wb.recalc()
check(other["A1"].value == 857, f"a formula reads the table after the round trip: {other['A1'].value}")

# ── save as xlsx and read again: an ordinary sheet ───────────────────────────
with tempfile.TemporaryDirectory() as t:
    path = os.path.join(t, "売上.xlsx")
    wb.save(path)
    with zipfile.ZipFile(path) as z:
        check(z.testzip() is None, "a valid zip")
    again = office_sheet.load_workbook(path)
    a = again["売上"]
    check(not a.is_large_table, "a saved sheet is read back as an ordinary sheet")
    check(table_of(a) == table_of(ws), f"saved values: {table_of(a)} {table_of(ws)}")
    check(a["C2"].number_format == "yyyy/m/d" and a["C2"].value == dt.date(2026, 1, 5), "saved date format")
    again.recalc()
    check(again["集計"]["A1"].value == 857, f"the formula after reading: {again['集計']['A1'].value}")
    check([x[0] for x in a._s.tables] == ["売上"], f"the table definition: {a._s.tables}")

# ── the name of the table follows the sheet ──────────────────────────────────
wb2, w2 = new_book()
w2.write_df(frame, large_table=True)
check([x[0] for x in w2._s.tables] == ["売上"], f"the table is named after the sheet: {w2._s.tables}")
w2.title = "実績"
check([x[0] for x in w2._s.tables] == ["実績"], f"a rename renames the table: {w2._s.tables}")
cp = wb2.copy_worksheet(w2)
check(cp.is_large_table, "a copy is a large-table sheet")
check([x[0] for x in cp._s.tables] == [cp.title], f"a copy's table is named after the copy: {cp.title} {cp._s.tables}")
cp.title = "控え"
check([x[0] for x in cp._s.tables] == ["控え"] and [x[0] for x in w2._s.tables] == ["実績"], "each keeps its own name")
check(table_of(cp) == table_of(w2), "a copy holds the same table")
# a formula that names the table still works after the sheet is renamed
wb4, w4 = new_book()
w4.write_df(frame, large_table=True)
f4 = wb4.create_sheet("集計")
f4["A1"] = "=SUM(売上[金額])"
wb4.recalc()
w4.title = "実績"
wb4.recalc()
check(f4["A1"].value == 800 and f4.formula("A1") == "=SUM(実績[金額])", f"a rename keeps the formula: {f4['A1'].value} {f4.formula('A1')}")
cp["B2"] = 1
check(w2["B2"].value == 100, "a copy is apart from the original")

# ── fonts and the other things that read a whole book ────────────────────────
wb3, w3 = new_book()
w3.write_df(frame, large_table=True)
check(isinstance(wb3.fonts_used(), list), "fonts_used on a book with a large-table sheet")

print("large table: ok")
