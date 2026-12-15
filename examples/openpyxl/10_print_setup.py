"""Set freeze panes, print titles, A4 landscape fit-to-width, header and footer.

Writes <out>/10_print_setup.xlsx (sheet "明細", 60 rows).
"""
import sys
from openpyxl import Workbook

out = sys.argv[1]
wb = Workbook()
ws = wb.active
ws.title = "明細"
ws.append(["番号", "品名", "数量", "金額"])
for i in range(1, 61):
    ws.append([i, f"部品{i:03d}", i % 7 + 1, (i % 7 + 1) * 1200])
ws.freeze_panes = "A2"
ws.print_title_rows = "1:1"
ws.print_area = "A1:D61"
ws.page_setup.orientation = "landscape"
ws.page_setup.paperSize = ws.PAPERSIZE_A4
ws.page_setup.fitToWidth = 1
ws.page_setup.fitToHeight = 0
ws.sheet_properties.pageSetUpPr.fitToPage = True
ws.print_options.horizontalCentered = True
ws.page_margins.left = ws.page_margins.right = 0.5
ws.oddHeader.center.text = "サンプル商事株式会社 明細"
ws.oddFooter.center.text = "&P / &N ページ"
ws.oddFooter.right.text = "&D"
wb.save(f"{out}/10_print_setup.xlsx")
