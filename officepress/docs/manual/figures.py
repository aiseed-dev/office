#!/usr/bin/env python3
"""Draws the figures of the manual with pictures: `<language>/images/*.svg`.

    python3 officepress/docs/manual/figures.py            writes the figures
    python3 officepress/docs/manual/figures.py --check    says which are not up to date

A screenshot figure is one SVG: the picture from `shots/` inside it, with a frame and a number on
every place to press. The numbers are those of the list below the figure in the text, so the
frames move here, not in a drawing program, when a screen changes. The places are measured on the
pictures by hand. The other figures are boxes and arrows. Standard library only.

After it, build the site:  officepress build officepress/docs/manual/ja
"""
import base64
import os
import struct
import sys
from xml.sax.saxutils import escape

HERE = os.path.dirname(os.path.abspath(__file__))
STYLE = ('text{font-family:"Hiragino Sans","Noto Sans JP","Noto Sans CJK JP","Yu Gothic UI",Meiryo,sans-serif}'
         ".frame{fill:none;stroke:#c9341c;stroke-width:3}.mark{fill:#c9341c;stroke:#fff;stroke-width:2}"
         ".number{fill:#fff;font-weight:700;text-anchor:middle}"
         ".box{fill:#fff;stroke:#c9ced3;stroke-width:2}.box.on{fill:#eaf3fa;stroke:#2271b1}.box.reader{fill:#f3f4f5}"
         ".title{font-size:19px;font-weight:700;text-anchor:middle;fill:#1d2327}"
         ".small{font-size:15px;text-anchor:middle;fill:#50575e}.side{font-size:17px;font-weight:700;fill:#1d2327}"
         ".arrow{stroke:#50575e;stroke-width:2;fill:none}.head{fill:#50575e}")

# name -> the places to press, in the order of the numbers: (x, y, width, height), and "left" when
# the number goes to the left end
SHOTS = {
    "mode": [(28, 187, 122, 32)],
    "make-site": [(22, 59, 528, 49), (22, 105, 328, 49), (22, 151, 528, 49), (22, 197, 528, 49), (22, 251, 140, 35)],
    "cloudflare": [(194, 189, 163, 36), (24, 95, 524, 44), (24, 141, 524, 44), (24, 189, 163, 36)],
    "new-post": [(4, 102, 152, 27), (168, 53, 528, 51), (168, 166, 528, 51), (170, 221, 164, 36)],
    "editor": [(40, 288, 488, 458), (78, 4, 100, 34), (813, 301, 270, 125), (793, 4, 100, 34, "left")],
    "publish": [(10, 150, 164, 36), (180, 150, 178, 36)],
}

WORDS = {
    "ja": {
        "start": [("1 入れる", "PC に入れる"), ("2 サイトを作る", "名前を決める"), ("3 つなぐ", "Cloudflare"), ("4 公開する", "サイトに載る")],
        "write": [("1 作る", "タイトルを入れる"), ("2 書く", "本文と画像"), ("3 確かめる", "ブラウザーで見る"), ("4 公開する", "サイトに載る")],
        "draft": ("下書き", "サイトに載らない"), "waiting": ("予約済み", "日付を待っている"), "published": ("公開済み", "サイトに載っている"),
        "to_published": "「公開」を押す", "to_waiting": "日付を先にして「公開」", "due": "日付が来て公開",
        "one": "個人", "team": "チーム", "pc": ("自分の PC", "書く・サイトを作る"), "cloud": "Cloudflare Pages",
        "pc_short": "PC", "server": ("自分たちのサーバー", "まとめる・サイトを作る"), "reader": "見る人", "publish": "公開", "save": "保存・公開",
    },
}


def svg(view: tuple, body: str) -> str:
    x, y, w, h = view
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="{x} {y} {w} {h}">'
            f"<style>{STYLE}</style>{body}</svg>\n")


def shot(name: str) -> str:
    with open(os.path.join(HERE, "shots", name + ".png"), "rb") as f:
        data = f.read()
    w, h = struct.unpack(">II", data[16:24])
    r = 13 * max(1.0, w / 800)
    out = [f'<image href="data:image/png;base64,{base64.b64encode(data).decode()}" width="{w}" height="{h}"/>',
           f'<rect x=".5" y=".5" width="{w - 1}" height="{h - 1}" fill="none" stroke="#c9ced3"/>']
    marks = []        # drawn last, so that no frame covers a number
    for n, (x, y, bw, bh, *left) in enumerate(SHOTS[name], 1):
        # the number sits on the end of the frame, most of it outside, and inside the picture
        cx, cy = min(x + bw + r * .6, w - r - 2) if not left else x - r * .6, max(y + min(bh / 2, r) - (r if bh > 60 else 0), r + 2)
        out.append(f'<rect class="frame" x="{x}" y="{y}" width="{bw}" height="{bh}" rx="6"/>')
        marks.append(f'<circle class="mark" cx="{cx:g}" cy="{cy:g}" r="{r:g}"/>'
                     f'<text class="number" style="font-size:{r * 1.2:.0f}px" x="{cx:g}" y="{cy + r * .42:.1f}">{n}</text>')
    return svg((0, 0, w, h), "".join(out + marks))


HEAD = ('<defs><marker id="a" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto">'
        '<path d="M0 0L10 5L0 10z" class="head"/></marker></defs>')


def text(x, y, words, cls="small") -> str:
    return f'<text class="{cls}" x="{x:g}" y="{y:g}">{escape(words)}</text>'


def box(x, y, w, h, title, small="", cls="") -> str:
    return (f'<rect class="box {cls}" x="{x}" y="{y}" width="{w}" height="{h}" rx="10"/>'
            + text(x + w / 2, y + h / 2 + (-3 if small else 6), title, "title")
            + (text(x + w / 2, y + h / 2 + 19, small) if small else ""))


def arrow(x1, y1, x2, y2, words="") -> str:
    return (f'<path class="arrow" d="M{x1} {y1}L{x2} {y2}" marker-end="url(#a)"/>'
            + (text((x1 + x2) / 2, y1 - 10, words) if words else ""))


def steps(items: list) -> str:
    out = [HEAD]
    for i, (title, small) in enumerate(items):
        x = 5 + 236 * i
        out.append(box(x, 5, 180, 80, title, small, "on" if i == len(items) - 1 else ""))
        if i:
            out.append(arrow(x - 51, 45, x - 5, 45))
    return svg((0, 0, 898, 90), "".join(out))


def states(t: dict) -> str:
    return svg((0, 0, 900, 235), HEAD + box(20, 70, 190, 80, *t["draft"])
               + arrow(215, 95, 640, 47) + text(415, 48, t["to_published"])
               + arrow(215, 125, 375, 172) + text(225, 188, t["to_waiting"])
               + box(380, 145, 200, 80, *t["waiting"])
               + arrow(585, 170, 700, 95) + text(730, 152, t["due"])
               + box(645, 7, 230, 80, *t["published"], "on"))


def where(t: dict) -> str:
    return svg((0, 0, 900, 235), HEAD
               + text(20, 24, t["one"], "side") + box(20, 38, 190, 64, *t["pc"]) + arrow(215, 70, 365, 70, t["publish"])
               + box(370, 38, 210, 64, t["cloud"]) + arrow(585, 70, 685, 70) + box(690, 38, 190, 64, t["reader"], "", "reader")
               + text(20, 148, t["team"], "side") + box(20, 162, 85, 64, t["pc_short"]) + box(125, 162, 85, 64, t["pc_short"])
               + arrow(215, 194, 365, 194, t["save"]) + box(370, 162, 210, 64, *t["server"])
               + arrow(585, 194, 685, 194) + box(690, 162, 190, 64, t["reader"], "", "reader"))


def main() -> int:
    old = 0
    for lang, t in WORDS.items():
        figures = {f"shot-{n}": shot(n) for n in SHOTS}
        figures |= {"flow-start": steps(t["start"]), "flow-write": steps(t["write"]), "flow-status": states(t), "flow-where": where(t)}
        for name, body in figures.items():
            path = os.path.join(HERE, lang, "images", name + ".svg")
            if "--check" in sys.argv[1:]:
                try:
                    with open(path, encoding="utf-8") as f:      # git may have changed the ends of the lines
                        same = f.read() == body
                except OSError:
                    same = False
                if not same:
                    old += 1
                    print("not up to date:", os.path.relpath(path))
                continue
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "w", encoding="utf-8", newline="\n") as f:
                f.write(body)
    return 1 if old else 0


if __name__ == "__main__":
    sys.exit(main())
