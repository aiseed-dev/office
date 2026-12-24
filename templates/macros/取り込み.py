# 問い合わせ台帳.xlsx の手続き「取り込み」。
# フォームの受信箱(CSV)から、新着を台帳の下へ書き足します。
# pyproject.toml の officework.plugins に登録してあります。
# 表示タブの「マクロ」のダイアログで「取り込み」を選んで動かします。
#
# SOURCE には、CSV を返す URL か、このフォルダーに置いた CSV の名前を書きます。
# Linux ではマクロからネットに出られないので、CSV を保存して名前を書いてください。
import csv
import io
import os

from officework.app import sheet as xw

SOURCE = "inbox.csv"


def main():
    if SOURCE.startswith("http"):
        import urllib.request
        raw = urllib.request.urlopen(SOURCE, timeout=5).read()
    else:
        folder = os.environ.get("OFFICEWORK_BINDER") or os.getcwd()
        with open(os.path.join(folder, SOURCE), "rb") as f:
            raw = f.read()
    rows = list(csv.DictReader(io.StringIO(raw.decode("utf-8"))))
    s = xw.Book.caller().sheets.active
    last = s.used_range.last_cell.row   # 最後の行(1 起点)
    for i, r in enumerate(rows):
        n = last + 1 + i
        s[f"A{n}"].value = r.get("received", "")
        s[f"B{n}"].value = r.get("name", "")
        s[f"C{n}"].value = r.get("email", "")
        s[f"D{n}"].value = r.get("body", "")
        s[f"E{n}"].value = "未対応"
    print(f"{len(rows)} 件を取り込みました")
