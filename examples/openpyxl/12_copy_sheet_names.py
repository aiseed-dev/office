"""Copy a worksheet and define names (a workbook-level and a sheet-level one).

Writes <out>/12_copy_sheet_names.xlsx (sheets "4月", "4月 Copy", "5月").
"""
import sys
from openpyxl import Workbook
from openpyxl.styles import Font
from openpyxl.workbook.defined_name import DefinedName

out = sys.argv[1]
wb = Workbook()
ws = wb.active
ws.title = "4月"
ws.append(["項目", "金額"])
ws.append(["家賃", 120000])
ws.append(["光熱費", 18000])
ws["A4"], ws["B4"] = "合計", "=SUM(B2:B3)"
ws["A1"].font = Font(bold=True)
ws.column_dimensions["A"].width = 16
copy = wb.copy_worksheet(ws)
may = wb.create_sheet("5月")
may["A1"] = "未入力"
wb.defined_names["消費税率"] = DefinedName("消費税率", attr_text="'4月'!$B$2")
wb.defined_names["費用"] = DefinedName("費用", attr_text="'4月'!$B$2:$B$3")
ws.defined_names["ローカル"] = DefinedName("ローカル", attr_text="'4月'!$A$1")
wb.save(f"{out}/12_copy_sheet_names.xlsx")
