"""Merge cells and set column widths and row heights (a form title block).

Writes <out>/04_merge_sizes.xlsx (sheet "請求書").
"""
import sys
from openpyxl import Workbook
from openpyxl.styles import Alignment, Font

out = sys.argv[1]
wb = Workbook()
ws = wb.active
ws.title = "請求書"
ws.merge_cells("A1:E1")
ws["A1"] = "請 求 書"
ws["A1"].font = Font(size=20, bold=True)
ws["A1"].alignment = Alignment(horizontal="center", vertical="center")
ws.merge_cells("A3:B3")
ws["A3"] = "サンプル商事株式会社 御中"
ws.merge_cells("D3:E4")
ws["D3"] = "令和8年4月30日\n請求番号 2026-0042"
ws["D3"].alignment = Alignment(wrap_text=True, horizontal="right")
ws.row_dimensions[1].height = 36
ws.row_dimensions[3].height = 22
for col, width in zip("ABCDE", (14, 22, 10, 14, 16)):
    ws.column_dimensions[col].width = width
ws["A6"], ws["B6"], ws["D6"] = "ご請求金額", 330000, "円"
wb.save(f"{out}/04_merge_sizes.xlsx")
