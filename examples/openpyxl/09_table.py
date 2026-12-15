"""Turn a range into a worksheet table with a built-in style.

Writes <out>/09_table.xlsx (sheet "社員", table "社員表" over A1:D5).
"""
import sys
from openpyxl import Workbook
from openpyxl.worksheet.table import Table, TableStyleInfo

out = sys.argv[1]
wb = Workbook()
ws = wb.active
ws.title = "社員"
ws.append(["社員番号", "氏名", "部署", "給与"])
for row in [(1001, "山田太郎", "総務", 320000), (1002, "佐藤花子", "営業", 350000),
            (1003, "鈴木一郎", "経理", 330000), (1004, "田中美咲", "営業", 340000)]:
    ws.append(row)
tab = Table(displayName="社員表", ref="A1:D5")
tab.tableStyleInfo = TableStyleInfo(name="TableStyleMedium9", showRowStripes=True)
ws.add_table(tab)
wb.save(f"{out}/09_table.xlsx")
