#!/usr/bin/env python3
"""**出発点の3つに対して、いま何ができているか。**

    .venv/bin/python tools/cover_check.py

発注者(2026-08-29)「出発点を Euro-Office と python-docx と openpyxl に
している。これらができることを、すべてできるようにするのが今回の目的」。

100%の互換を目指すと複雑になりすぎるので、**この3つができること**を
完了の定義にします。そこまで来ているかを数える道具です。

openpyxl と python-docx は**同じ名前の物があるか**を見ます。名前だけの
一致なので、中身が正しいかは別の試験(test_compat.py など)の受け持ちです。
ここは「まだ触っていない口」を見つけるための粗い網です。

Euro-Office のリボンは Rust の側で数えます:

    cargo run -q -p face --example cover
"""
import inspect
import sys

from officework import _doc as od
from officework import sheet as ow

# 見ない名前。**本家の内部の作りに由来する物**で、こちらが持つ意味がない
LEFT_OUT = {
    # openpyxl の内部
    "path", "parser", "write_only", "encoding", "iso_dates", "epoch",
    "mime_type", "template", "excel_base_date",
    # python-docx の内部
    "element", "part", "_p", "_r", "_tbl",
}


def cls_members(cls):
    return {n for n, _ in inspect.getmembers(cls) if not n.startswith("_")}


def obj_members(obj):
    return {n for n in dir(obj) if not n.startswith("_")}


def compare_with(heading, upstream_cls, own_obj):
    upstream = cls_members(upstream_cls) - LEFT_OUT
    ours = obj_members(own_obj)
    lacking = sorted(upstream - ours)
    n_have = len(upstream) - len(lacking)
    percent = n_have * 100 // max(1, len(upstream))
    print(f"{heading:34} {n_have:3} / {len(upstream):3}  ({percent}%)")
    return lacking


def compare_chart():
    """**チャートは種類で数えます。**

    本家(openpyxl)は OOXML のチャート XML の模型を持ち、こちらは図形の
    集まりとして描きます。作りが違うので、欄の名前を突き合わせても意味が
    ありません(本家の欄のほとんどは Excel に描かせるための指図です)。

    利用者から見て同じなのは**どの種類のグラフが出せるか**なので、そこを
    数えます。
    """
    import inspect

    import openpyxl.chart as oc

    upstream = sorted(
        n for n in dir(oc) if n.endswith("Chart") and inspect.isclass(getattr(oc, n))
    )
    # 本家の名前と、こちらの `add_chart` の `kind` の対応
    pairs = {
        "AreaChart": "area",
        "BarChart": "bar",
        "BubbleChart": "bubble",
        "DoughnutChart": "doughnut",
        "LineChart": "line",
        "PieChart": "pie",
        "ProjectedPieChart": "projected_pie",
        "RadarChart": "radar",
        "ScatterChart": "scatter",
        "StockChart": "stock",
        "SurfaceChart": "surface",
    }
    b = ow.Book()
    ws = b[0]
    # 高安終値は3列、等高線は格子が要るので、4列の見本にします
    for r, v in enumerate([3, 1, 4, 1, 5], start=1):
        ws.cell(r, 1).value = f"項目{r}"
        ws.cell(r, 2).value = v + 4
        ws.cell(r, 3).value = v
        ws.cell(r, 4).value = v + 2
    n_have, lacking = [], []
    for name in upstream:
        kind = pairs.get(name)
        if kind is None:
            lacking.append(name)
            continue
        try:
            span = "B1:D5" if kind in ("stock", "surface") else "B1:B5"
            ws.add_chart(kind, data=span, categories="A1:A5", at="F1")
            n_have.append(name)
        except Exception:
            lacking.append(name)
    percent = len(n_have) * 100 // max(1, len(upstream))
    print(f"{'openpyxl チャートの種類':34} {len(n_have):3} / {len(upstream):3}  ({percent}%)")
    return lacking


def main():
    holes = {}

    # --- openpyxl ---
    from openpyxl.cell.cell import Cell as OCell
    from openpyxl.workbook import Workbook as OBook
    from openpyxl.worksheet.worksheet import Worksheet as OSheet

    b = ow.Book()
    holes["openpyxl.Workbook"] = compare_with("openpyxl Workbook", OBook, b)
    holes["openpyxl.Worksheet"] = compare_with("openpyxl Worksheet", OSheet, b[0])
    holes["openpyxl.Cell"] = compare_with("openpyxl Cell", OCell, b[0]["A1"])

    # --- python-docx ---
    from docx.document import Document as DDoc
    from docx.table import Table as DTable
    from docx.text.paragraph import Paragraph as DPara
    from docx.text.run import Run as DRun

    d = od.Doc()
    p = d.add_paragraph("x")
    r = p.add_run("y")
    t = d.add_table(1, 1)
    holes["python-docx.Document"] = compare_with("python-docx Document", DDoc, d)
    holes["python-docx.Paragraph"] = compare_with("python-docx Paragraph", DPara, p)
    holes["python-docx.Run"] = compare_with("python-docx Run", DRun, r)
    holes["python-docx.Table"] = compare_with("python-docx Table", DTable, t)

    # --- チャート(種類で数えます)---
    holes["openpyxl.Chart"] = compare_chart()

    left = sum(len(v) for v in holes.values())
    print(f"\nまだ無い口: {left}")
    for k, v in holes.items():
        if v:
            print(f"  {k}")
            for n in v:
                print(f"      {n}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
