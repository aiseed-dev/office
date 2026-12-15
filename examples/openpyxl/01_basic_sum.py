"""Make a new workbook with a small sales list and a SUM formula.

Writes <out>/01_basic_sum.xlsx (sheet "売上", values in A1:B5, =SUM in B6).
"""
import sys
from openpyxl import Workbook

out = sys.argv[1]
wb = Workbook()
ws = wb.active
ws.title = "売上"
ws.append(["支店", "売上(円)"])
for name, amount in [("東京支店", 1250000), ("大阪支店", 980000),
                     ("名古屋支店", 720000), ("福岡支店", 515000)]:
    ws.append([name, amount])
ws["A6"] = "合計"
ws["B6"] = "=SUM(B2:B5)"
wb.save(f"{out}/01_basic_sum.xlsx")
