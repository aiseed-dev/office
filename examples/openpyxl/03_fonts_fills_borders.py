"""Style cells: fonts, fills, borders and alignment (wrap, vertical text).

Writes <out>/03_fonts_fills_borders.xlsx (sheet "見積書").
"""
import sys
from openpyxl import Workbook
from openpyxl.styles import Alignment, Border, Font, PatternFill, Side

out = sys.argv[1]
wb = Workbook()
ws = wb.active
ws.title = "見積書"
ws["A1"] = "見積書 サンプル商事株式会社"
ws["A1"].font = Font(name="MS Pゴシック", size=16, bold=True, color="1F3864")
ws["A1"].alignment = Alignment(horizontal="left", vertical="center")

thin = Side(style="thin", color="000000")
medium = Side(style="medium", color="C00000")
head_fill = PatternFill("solid", fgColor="D9E1F2")
for col, text in enumerate(["品名", "数量", "単価", "備考"], start=1):
    c = ws.cell(row=3, column=col, value=text)
    c.font = Font(bold=True, italic=(col == 4), underline="single" if col == 1 else None)
    c.fill = head_fill
    c.border = Border(left=thin, right=thin, top=medium, bottom=thin)
    c.alignment = Alignment(horizontal="center", vertical="center")
ws["A4"] = "事務用椅子"
ws["B4"] = 10
ws["C4"] = 18000
ws["D4"] = "納期は発注から二週間後です。分納の場合は別途ご相談ください。"
ws["D4"].alignment = Alignment(wrap_text=True, vertical="top")
ws["A5"] = "縦書き"
ws["A5"].alignment = Alignment(textRotation=255, horizontal="center", vertical="center")
ws["B5"] = "右寄せ"
ws["B5"].alignment = Alignment(horizontal="right", indent=1)
ws["C5"] = "縮小"
ws["C5"].alignment = Alignment(shrink_to_fit=True)
for r in (4, 5):
    for col in range(1, 5):
        ws.cell(row=r, column=col).border = Border(left=thin, right=thin, top=thin, bottom=thin)
ws["C4"].fill = PatternFill("solid", fgColor="FFF2CC")
ws.row_dimensions[4].height = 40
ws.row_dimensions[5].height = 60
ws.column_dimensions["D"].width = 30
wb.save(f"{out}/03_fonts_fills_borders.xlsx")
