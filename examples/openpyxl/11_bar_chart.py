"""Draw a bar chart from a monthly sales table.

Writes <out>/11_bar_chart.xlsx (sheet "月別", chart anchored at D2).
"""
import sys
from openpyxl import Workbook
from openpyxl.chart import BarChart, Reference

out = sys.argv[1]
wb = Workbook()
ws = wb.active
ws.title = "月別"
ws.append(["月", "売上"])
for m, v in enumerate([120, 135, 160, 150, 180, 210], start=1):
    ws.append([f"{m}月", v])
ch = BarChart()
ch.type = "col"
ch.title = "月別売上(百万円)"
ch.y_axis.title = "売上"
ch.x_axis.title = "月"
data = Reference(ws, min_col=2, min_row=1, max_row=7)
cats = Reference(ws, min_col=1, min_row=2, max_row=7)
ch.add_data(data, titles_from_data=True)
ch.set_categories(cats)
ch.width, ch.height = 16, 8
ws.add_chart(ch, "D2")
wb.save(f"{out}/11_bar_chart.xlsx")
