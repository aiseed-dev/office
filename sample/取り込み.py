# 受注台帳.xlsx の手続き「取り込み」—
# 店(catalog_server)に溜まった注文を台帳へ追記する。
#
# 据え付け: 中身を確かめてから、ブックと同じフォルダーの macros/取り込み.py へ置き、
# pyproject.toml の officework.plugins に書く(templates/ の問い合わせ台帳の取り込みと同名 — 同じ機械で両方
# 使うなら、どちらかを別名で置く。@名前 はファイル名がそのまま)。
# 以後、台帳を開いて データ > Python のパネルで「@取り込み」
# 取込済の件数(K2)を控えているので、新しい注文だけが入る。
URL = "http://127.0.0.1:8765"

import csv
import io
import json
import urllib.request

# **開いている calc に繋ぎます。** `@取り込み` で呼ぶ手続きは別のプロセスで
# 走るので、`s` や `b` は最初から入っていません(入っているのは
# データ > Python の1行の欄だけです)
from officework import calc as xw


def 取り込む():
    b = xw.Book.attach()
    s = b.active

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
    b.recalc()
    print(f"{len(new)} 件({lines} 行)を取り込みました(累計 {len(orders)} 件)")


取り込む()
