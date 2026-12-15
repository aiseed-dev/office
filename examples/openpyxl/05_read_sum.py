"""Read templates/在庫台帳.xlsx and sum the stock column.

Writes <out>/05_read_sum.xlsx with a copy of the rows and the totals computed
in Python (cells B2:B3), plus a text report on stdout.
"""
import sys
from pathlib import Path
from openpyxl import Workbook, load_workbook

out = sys.argv[1]
src = Path(__file__).resolve().parents[2] / "templates" / "在庫台帳.xlsx"
wb_in = load_workbook(src)
ws_in = wb_in.worksheets[0]
total_qty = 0
total_value = 0
rows = []
for name, model, qty, _point, price, *_ in ws_in.iter_rows(min_row=2, values_only=True):
    if name is None or qty is None:
        continue
    rows.append((name, model, qty, price))
    total_qty += qty
    total_value += qty * price

wb = Workbook()
ws = wb.active
ws.title = "集計"
ws["A1"], ws["B1"] = "在庫数合計", total_qty
ws["A2"], ws["B2"] = "在庫金額合計", total_value
ws["B2"].number_format = '"¥"#,##0'
for i, row in enumerate(rows, start=4):
    for j, v in enumerate(row, start=1):
        ws.cell(row=i, column=j, value=v)
print(f"{ws_in.title}: {len(rows)} items, qty {total_qty}, value {total_value}")
wb.save(f"{out}/05_read_sum.xlsx")
