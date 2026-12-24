# 注文書.xlsx のマクロ「送信」
# 注文行(品番と数量の入った行)をサーバーへ送ります。
#
# 先に、デモ用のサーバーを起動しておきます(このリポジトリのフォルダーで)。
#     python3 sample/catalog_server.py     # 127.0.0.1:8765 で待ちます。止めるときは Ctrl+C
#
# 使い方(マクロとして):
#   1. 中身を読んで確かめます。
#   2. 注文書.xlsx と同じフォルダーの macros/送信.py に置きます。
#   3. 同じフォルダーの pyproject.toml に、次の2行を書きます。
#          [project.entry-points."officework.plugins"]
#          "送信" = "macros.送信:main"
#   4. aiseed office で、そのフォルダーを「フォルダーを開く」で開き、
#      「このフォルダーを信用する」を押します。
#   5. 注文書.xlsx を開き、表示タブ > マクロ のダイアログで「送信」を選んで実行します。
#
# Linux のマクロはサンドボックスの中で動き、ネットワークに出られません。
# そのときは、ターミナルのパネルなど自分のシェルから、このファイルを
# python で直接実行してください(開いているブックにつないで動きます)。
URL = "http://127.0.0.1:8765/order"

import json
import urllib.request

# マクロは別のプロセスで動くので、`s` や `b` は最初から入っていません。
# 開いているブックには Book.caller() でつなぎます。
from officework.app import sheet as xw


def main():
    b = xw.Book.caller()
    s = b.sheets.active

    lines = []
    for n in range(7, 17):
        code = s[f"A{n}"].value
        qty = s[f"D{n}"].value
        if code and qty:
            lines.append({"品番": str(code), "数量": int(qty)})
    if not lines:
        print("注文行がありません(品番と数量を入れてから)")
        return
    order = {
        "社名": s["B3"].value or "(未記入)",
        "担当": s["D3"].value or "",
        "明細": lines,
    }
    req = urllib.request.Request(
        URL, json.dumps(order, ensure_ascii=False).encode("utf-8"),
        {"Content-Type": "application/json"})
    r = json.loads(urllib.request.urlopen(req, timeout=5).read().decode("utf-8"))
    print(f"送信しました(受付番号 {r['受付番号']}・明細 {len(lines)} 行)")


if __name__ == "__main__":
    main()
