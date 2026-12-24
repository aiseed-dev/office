# 注文書.xlsx のマクロ「更新」
# 品番マスタの写し(H〜J 列)を、サーバーのマスタと入れ替えます。
#
# 先に、デモ用のサーバーを起動しておきます(このリポジトリのフォルダーで)。
#     python3 sample/catalog_server.py     # 127.0.0.1:8765 で待ちます。止めるときは Ctrl+C
#
# 使い方(マクロとして):
#   1. 中身を読んで確かめます。
#   2. 注文書.xlsx と同じフォルダーの macros/更新.py に置きます。
#   3. 同じフォルダーの pyproject.toml に、次の2行を書きます。
#          [project.entry-points."officework.plugins"]
#          "更新" = "macros.更新:main"
#   4. aiseed office で、そのフォルダーを「フォルダーを開く」で開き、
#      「このフォルダーを信用する」を押します。
#   5. 注文書.xlsx を開き、表示タブ > マクロ のダイアログで「更新」を選んで実行します。
#
# Linux のマクロはサンドボックスの中で動き、ネットワークに出られません。
# そのときは、ターミナルのパネルなど自分のシェルから、このファイルを
# python で直接実行してください(開いているブックにつないで動きます)。
URL = "http://127.0.0.1:8765/catalog.csv"

import csv
import io
import urllib.request

# マクロは別のプロセスで動くので、`s` や `b` は最初から入っていません。
# 開いているブックには Book.caller() でつなぎます。
from officework.app import sheet as xw


def main():
    b = xw.Book.caller()
    s = b.sheets.active

    raw = urllib.request.urlopen(URL, timeout=5).read()
    rows = list(csv.reader(io.StringIO(raw.decode("utf-8"))))[1:]
    for i, r in enumerate(rows):
        n = 2 + i
        s[f"H{n}"].value = [[r[0], r[2], int(r[4])]]   # 品番・品名・単価
    for n in range(2 + len(rows), 41):   # 品目が減った分の古い行は消す
        s[f"H{n}:J{n}"].value = [[None, None, None]]
    b.app.calculate()
    print(f"品番マスタを {len(rows)} 品目に更新しました")


if __name__ == "__main__":
    main()
