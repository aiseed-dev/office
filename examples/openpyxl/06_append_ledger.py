"""Open templates/問い合わせ台帳.xlsx and append new rows to the ledger.

Writes <out>/06_append_ledger.xlsx (the template with three more rows).
"""
import sys
from pathlib import Path
from openpyxl import load_workbook

out = sys.argv[1]
src = Path(__file__).resolve().parents[2] / "templates" / "問い合わせ台帳.xlsx"
wb = load_workbook(src)
ws = wb.worksheets[0]
new = [
    ("2026-08-05 10:30", "佐藤一郎", "ichiro@example.jp", "納期の確認", "対応中", "営業へ転送"),
    ("2026-08-06 14:05", "鈴木美咲", "misaki@example.jp", "請求書の宛名変更", "未対応", None),
    ("2026-08-07 16:40", "高橋健", "ken@example.jp", "カタログ送付", "完了", "発送済み"),
]
last = 1
for r in range(1, ws.max_row + 1):
    if ws.cell(row=r, column=1).value not in (None, ""):
        last = r
for i, row in enumerate(new, start=1):
    for j, v in enumerate(row, start=1):
        ws.cell(row=last + i, column=j, value=v)
wb.save(f"{out}/06_append_ledger.xlsx")
