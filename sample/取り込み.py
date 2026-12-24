# 受注台帳.xlsx のマクロ「取り込み」
# サーバーが受け取った注文のうち、まだ台帳に無い分を台帳の下へ書き足します。
# 取り込んだ件数を K2 に控えるので、何度実行しても重複しません。
#
# 先に、デモ用のサーバーを起動しておきます(このリポジトリのフォルダーで)。
#     python3 sample/catalog_server.py     # 127.0.0.1:8765 で待ちます。止めるときは Ctrl+C
#
# 使い方(マクロとして):
#   1. 中身を読んで確かめます。
#   2. 受注台帳.xlsx と同じフォルダーの macros/取り込み.py に置きます。
#   3. 同じフォルダーの pyproject.toml に、次の2行を書きます。
#          [project.entry-points."officework.plugins"]
#          "取り込み" = "macros.取り込み:main"
#   4. aiseed office で、そのフォルダーを「フォルダーを開く」で開き、
#      「このフォルダーを信用する」を押します。
#   5. 受注台帳.xlsx を開き、表示タブ > マクロ のダイアログで「取り込み」を選んで実行します。
#
# templates/ の問い合わせ台帳にも「取り込み」があります。同じフォルダーで両方使うときは、
# どちらかを別の名前(ファイル名と pyproject.toml の名前)にしてください。
#
# Linux のマクロはサンドボックスの中で動き、ネットワークに出られません。
# そのときは、ターミナルのパネルなど自分のシェルから、このファイルを
# python で直接実行してください(開いているブックにつないで動きます)。
URL = "http://127.0.0.1:8765"

import csv
import io
import json
import urllib.request

# マクロは別のプロセスで動くので、`s` や `b` は最初から入っていません。
# 開いているブックには Book.caller() でつなぎます。
from officework.app import sheet as xw


def main():
    b = xw.Book.caller()
    s = b.sheets.active

    orders = json.loads(
        urllib.request.urlopen(URL + "/orders", timeout=5).read().decode("utf-8"))
    raw = urllib.request.urlopen(URL + "/catalog.csv", timeout=5).read().decode("utf-8")
    master = {r[0]: (r[2], int(r[4])) for r in list(csv.reader(io.StringIO(raw)))[1:]}
    done = int(float(s["K2"].value or 0))
    new = orders[done:]
    if not new:
        print(f"新しい注文はありません(累計 {len(orders)} 件)")
        return
    n = 2
    while s[f"A{n}"].value not in (None, ""):
        n += 1
    lines = 0
    for i, o in enumerate(new, start=done + 1):
        for line in o.get("明細", []):
            code = str(line.get("品番", ""))
            name, price = master.get(code, ("(不明な品番)", 0))
            s[f"A{n}"].value = [[
                i, o.get("社名", ""), code, name,
                int(line.get("数量", 0)), price, f"=E{n}*F{n}", "FALSE",
            ]]
            n += 1
            lines += 1
    s["K2"].value = len(orders)
    b.app.calculate()
    print(f"{len(new)} 件({lines} 行)を取り込みました(累計 {len(orders)} 件)")


if __name__ == "__main__":
    main()
