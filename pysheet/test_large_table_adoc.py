# Tests of the large-table sheet in a .sheet.adoc: the data goes to a Parquet
# file next to the text, the text keeps the `table::` line and `[.columns]`.
# Run by tests/python_smoke.rs.
import datetime as dt
import os
import sys
import tempfile
import warnings

from officework import sheet as office_sheet


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


def refused(fn):
    try:
        fn()
    except ValueError as e:
        return str(e)
    check(False, "a ValueError was expected")


def make_cells_table(wb, title="売上"):
    """A sheet of cells shaped like a table, with a number format on the amount column."""
    ws = wb[0]
    ws.title = title
    for c, h in enumerate(["品名", "金額", "日付"], start=1):
        ws.cell(1, c, h)
    rows = [("りんご", 100, dt.date(2026, 1, 5)), ("みかん", 250, dt.date(2026, 1, 6)), ("ぶどう", 450, dt.date(2026, 2, 1))]
    for r, row in enumerate(rows, start=2):
        for c, v in enumerate(row, start=1):
            ws.cell(r, c, v)
        ws.cell(r, 2).number_format = "#,##0"
    return ws


def values(ws):
    return [list(r) for r in ws.values()]


with tempfile.TemporaryDirectory() as tmp:
    adoc = os.path.join(tmp, "決算.sheet.adoc")

    # ── save and open ────────────────────────────────────────────────────────
    wb = office_sheet.Book()
    ws = make_cells_table(wb)
    ws.to_large_table()
    check(ws.is_large_table, "to_large_table")
    check(ws.large_table_file is None, f"no path before a save: {ws.large_table_file!r}")
    chk = wb.create_sheet("集計")
    chk["A1"] = "=SUM(売上[金額])"
    wb.recalc()
    check(chk["A1"].value == 800, f"sum before save: {chk['A1'].value}")
    before = values(ws)
    with warnings.catch_warnings():
        warnings.simplefilter("error")
        wb.save(adoc)
    check(os.path.exists(os.path.join(tmp, "決算-売上.parquet")), "the parquet file is written")
    check(ws.large_table_file == "決算-売上.parquet", f"path after save: {ws.large_table_file!r}")
    text = open(adoc, encoding="utf-8").read()
    check("table::決算-売上.parquet[]" in text, "the text has the table:: line")
    check("[.columns]" in text, "the text has [.columns]")
    check("りんご" not in text and "250" not in text, "no data rows in the text")

    wb2 = office_sheet.Book.open(adoc)
    w2 = wb2["売上"]
    check(w2.is_large_table, "opens as a large table")
    check(values(w2) == before, f"same values: {values(w2)} {before}")
    check(w2.large_table_file == "決算-売上.parquet", "path after open")
    check(w2["B2"].number_format == "#,##0", f"number format is back: {w2['B2'].number_format}")
    check(wb2["集計"]["A1"].value == 800, f"formula after open: {wb2['集計']['A1'].value}")
    check(w2.read_df().shape == (3, 3), "read_df shape")

    # ── a path of the user's own; a rename keeps it ──────────────────────────
    adoc2 = os.path.join(tmp, "別.sheet.adoc")
    wb3 = office_sheet.Book()
    w3 = wb3[0]
    w3.title = "売上"
    w3.write_df(w2.read_df(), large_table=True, file="data/売上.parquet")
    check(w3.large_table_file == "data/売上.parquet", "file= is set")
    wb3.save(adoc2)
    check(os.path.exists(os.path.join(tmp, "data", "売上.parquet")), "file in the subfolder")
    w3.title = "実績"
    wb3.save(adoc2)
    check(w3.large_table_file == "data/売上.parquet", "a rename keeps the path")
    check(not os.path.exists(os.path.join(tmp, "別-実績.parquet")), "no new file after a rename")
    check(not os.path.exists(os.path.join(tmp, "data", "実績.parquet")), "no renamed file either")
    # file kept when write_df is called again without file
    w3.write_df(w2.read_df())
    check(w3.large_table_file == "data/売上.parquet", "write_df without file keeps the path")
    # clearing the path gives the default at the next save
    w3.large_table_file = None
    check(w3.large_table_file is None, "cleared")
    wb3.save(adoc2)
    check(w3.large_table_file == "別-実績.parquet", f"default after clear: {w3.large_table_file!r}")

    # ── the Parquet file is missing ──────────────────────────────────────────
    os.remove(os.path.join(tmp, "決算-売上.parquet"))
    wb4 = office_sheet.Book.open(adoc)
    w4 = wb4["売上"]
    check(w4.is_large_table and w4.shape[0] <= 1, f"opens with columns only: {w4.shape}")
    check(any("決算-売上.parquet" in n for n, _ in wb4.unsupported), f"a report line names the file: {wb4.unsupported}")
    wb4.save(adoc)
    check("table::決算-売上.parquet[]" in open(adoc, encoding="utf-8").read(), "the table:: line stays")
    check(not os.path.exists(os.path.join(tmp, "決算-売上.parquet")), "no empty file is made")

    # ── bad paths ────────────────────────────────────────────────────────────
    for bad in ["../x.parquet", "/tmp/x.parquet", "x.csv", "a\\b.parquet"]:
        wb5 = office_sheet.Book()
        w5 = make_cells_table(wb5)
        refused(lambda: w5.write_df(w5.read_df(), large_table=True, file=bad))
        w5.to_large_table()
        refused(lambda: setattr(w5, "large_table_file", bad))
    wb6 = office_sheet.Book()
    w6 = make_cells_table(wb6)
    refused(lambda: w6.write_df(w6.read_df(), file="x.parquet"))
    refused(lambda: setattr(w6, "large_table_file", "x.parquet"))

    # ── the warning for a long sheet of cells ────────────────────────────────
    def book_with_rows(n):
        b = office_sheet.Book()
        s = b[0]
        s.title = "長い"
        s.cell(1, 1, "a")
        for r in range(2, n + 1):
            s.cell(r, 1, r)
        return b, s

    long_adoc = os.path.join(tmp, "長.sheet.adoc")
    b181, s181 = book_with_rows(181)
    with warnings.catch_warnings(record=True) as got:
        warnings.simplefilter("always")
        b181.save(long_adoc)
    ours = [w for w in got if issubclass(w.category, UserWarning)]
    check(len(ours) == 1, f"exactly one warning: {[str(w.message) for w in got]}")
    check("長い(181 行)" in str(ours[0].message) and "180" in str(ours[0].message), str(ours[0].message))
    check(os.path.basename(ours[0].filename) != "sheet.py", f"the warning points at the caller: {ours[0].filename}")
    check(os.path.getsize(long_adoc) > 0 and not b181["長い"].is_large_table, "still written as cells")
    b180, _ = book_with_rows(180)
    with warnings.catch_warnings(record=True) as got:
        warnings.simplefilter("always")
        b180.save(long_adoc)
    check(not [w for w in got if issubclass(w.category, UserWarning)], "180 rows: no warning")

print("large table adoc: ok")
