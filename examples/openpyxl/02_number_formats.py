"""Apply yen, date, percent and other number formats.

Writes <out>/02_number_formats.xlsx (sheet "書式", one value per format).
"""
import sys
from datetime import date, datetime
from openpyxl import Workbook

out = sys.argv[1]
wb = Workbook()
ws = wb.active
ws.title = "書式"
rows = [
    ("金額(円)", 1234567, '"¥"#,##0'),
    ("金額(カンマ)", 1234567, "#,##0"),
    ("負数は赤", -4500, '#,##0;[Red]-#,##0'),
    ("日付", date(2026, 4, 1), "yyyy/mm/dd"),
    ("和暦風", date(2026, 4, 1), 'yyyy"年"m"月"d"日"'),
    ("日時", datetime(2026, 4, 1, 13, 30), "yyyy/mm/dd hh:mm"),
    ("達成率", 0.8575, "0.0%"),
    ("小数2桁", 3.14159, "0.00"),
    ("文字列", "00123", "@"),
]
for i, (label, value, fmt) in enumerate(rows, start=1):
    ws.cell(row=i, column=1, value=label)
    c = ws.cell(row=i, column=2, value=value)
    c.number_format = fmt
ws.column_dimensions["A"].width = 18
ws.column_dimensions["B"].width = 22
wb.save(f"{out}/02_number_formats.xlsx")
