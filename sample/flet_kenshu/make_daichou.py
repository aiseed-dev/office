"""Writes the sample ledger of contracts, 工事台帳.xlsx, next to this script.

    python make_daichou.py

Run it again to put the ledger back as it was. The contracts are made up.
"""
import os

from officework import sheet

HERE = os.path.dirname(os.path.abspath(__file__))
ROWS = [
    ["工事番号", "工事名", "宛先", "請負代金額", "前払金受領額", "今回請求額", "請求日"],
    ["R8-0123", "見本橋補修工事", "石狩振興局長", 12650000, 5060000, 7590000, "2026-12-17"],
    ["R8-0131", "見本川護岸工事", "空知総合振興局長", 38500000, 15400000, 23100000, "2026-12-21"],
    ["R8-0140", "道道見本線舗装工事", "石狩振興局長", 8910000, 0, 8910000, "2027-01-15"],
    ["R8-0152", "見本小学校外壁改修工事", "後志総合振興局長", 21780000, 8712000, 13068000, "2027-01-29"],
]

book = sheet.Workbook()
ws = book.active
ws.title = "工事台帳"
for row in ROWS:
    ws.append(row)
for col, width in zip("ABCDEFG", (10, 26, 20, 14, 14, 14, 12)):
    ws.column_dimensions[col].width = width
for row in ws.iter_rows(min_row=2, min_col=4, max_col=6):
    for cell in row:
        cell.number_format = "#,##0"
book.save(os.path.join(HERE, "工事台帳.xlsx"))
print("工事台帳.xlsx")
