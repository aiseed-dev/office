"""図を描く — データを図形に変える層。

2026-08-27 発注者「チャートは python による独自描画でいいのでは。
d3 のチャートの書き方が参考になるのでは」。

## なぜ自分で描くのか

xlsx の図(`c:chart`)は、Excel が読んで**その場で描く**指図です。
指図を書くだけなら openpyxl でもできますが、**openpyxl は描けません** —
Excel で開くまで図は見えず、PDF にも出せません。

こちらは組版のエンジンを持っているので、図形の集まりとして自分で
描きます。**画面にも紙(PDF)にも xlsx にも同じ物が出ます**。xlsx へは
図形(prstGeom / custGeom)として書くので、Excel でも図形として開けます。

*失う物。* Excel の中で「データを差し替えたら図も変わる」はしません。
描いた時のデータで固まります。作り直したいときは、もう一度描きます。

## d3 の書き方を借りる

d3 の芯は**スケール**です。データの値の範囲(domain)を、絵の上の
長さの範囲(range)へ写す関数を先に作り、印(棒・線・扇)はその関数を
通して置く。軸の目盛りも同じ関数から出ます。

    c = Chart(width=320, height=200)
    x = c.band(["4月", "5月", "6月"])        # 区分 → 位置
    y = c.linear([0, 300])                   # 値 → 高さ
    c.bars(x, y, [120, 180, 240])
    c.axis_left(y)
    c.axis_bottom(x)
    c.place(ws, "A9")

種類ごとの近道もあります([`bar`] [`line`] [`pie`])。台本を短く書きたい
ときはそちらを使ってください。
"""

import math

# 図形の座標は px で持ちます。**左上が (0, 0)**(画面と同じ向き)で、
# 紙へ出すときにエンジンが上下を直します
_PAD = {"left": 44.0, "right": 12.0, "top": 26.0, "bottom": 30.0}
# 目盛りの字と題の大きさ(pt)
_TICK_PT = 8.0
_TITLE_PT = 11.0
# 既定の色。**最初の色から順に使います**。Excel の既定の並びに寄せました
PALETTE = [
    "4472C4", "ED7D31", "A5A5A5", "FFC000", "5B9BD5", "70AD47",
    "264478", "9E480E", "636363", "997300",
]


class Linear:
    """値 → 長さ。d3 の `scaleLinear` です。"""

    def __init__(self, domain, range_):
        (self.d0, self.d1), (self.r0, self.r1) = domain, range_
        if self.d1 == self.d0:
            self.d1 = self.d0 + 1.0

    def __call__(self, v):
        t = (float(v) - self.d0) / (self.d1 - self.d0)
        return self.r0 + t * (self.r1 - self.r0)

    def ticks(self, n=5):
        """目盛りの値。**人が読みやすい刻み**(1 / 2 / 5 の倍数)に寄せます"""
        span = (self.d1 - self.d0) / max(1, n)
        power = 10.0 ** math.floor(math.log10(span)) if span > 0 else 1.0
        for m in (1, 2, 2.5, 5, 10):
            if span <= power * m:
                tick = power * m
                break
        else:
            tick = power * 10
        v = math.ceil(self.d0 / tick) * tick
        out = []
        while v <= self.d1 + tick * 1e-9:
            out.append(round(v, 10))
            v += tick
        return out


class Band:
    """区分 → 位置。d3 の `scaleBand` です。棒グラフの横方向に使います。"""

    def __init__(self, labels, range_, padding=0.2):
        self.labels = list(labels)
        self.r0, self.r1 = range_
        self.padding = padding
        n = max(1, len(self.labels))
        self.step = (self.r1 - self.r0) / n
        self.width = self.step * (1.0 - padding)

    def __call__(self, label):
        i = self.labels.index(label) if label in self.labels else int(label)
        return self.r0 + self.step * i + (self.step - self.width) / 2.0

    def center(self, label):
        return self(label) + self.width / 2.0

    def ticks(self, n=None):
        return list(self.labels)


class Chart:
    """図1つ。置いた図形を溜めて、最後にシートへ流します。"""

    def __init__(self, width=320.0, height=200.0, *, padding=None, title=None):
        self.width = float(width)
        self.height = float(height)
        self.pad = dict(_PAD)
        if padding:
            self.pad.update(padding)
        self._shapes = []          # (kind, x, y, w, h, kw)
        self._title = title
        self._next_colour = 0

    # ── 描く場所 ────────────────────────────────────────────────

    @property
    def plot(self):
        """絵を描く枠 (左, 上, 右, 下)。題と軸の分を除いた内側です"""
        p = self.pad
        return (p["left"], p["top"], self.width - p["right"], self.height - p["bottom"])

    def band(self, labels, padding=0.2):
        l, _, r, _ = self.plot
        return Band(labels, (l, r), padding)

    def linear(self, domain, *, vertical=True):
        l, t, r, b = self.plot
        # 縦は**下が小さい値**です(画面の y は下向きなので入れ替えます)
        return Linear(domain, (b, t) if vertical else (l, r))

    def color(self, i=None):
        """順に色を配ります"""
        if i is None:
            i, self._next_colour = self._next_colour, self._next_colour + 1
        return PALETTE[i % len(PALETTE)]

    # ── 印(marks)────────────────────────────────────────────────

    def rect(self, x, y, w, h, *, fill=None, line=None, line_w=1.0):
        self._shapes.append(("rect", x, y, w, h,
                             {"fill": fill, "line": line, "line_w": line_w}))

    def path(self, points, *, line=None, fill=None, line_w=1.5):
        """点の列(絵の上の px)で好きな形。左上と右下を自分で割り出します"""
        xs = [p[0] for p in points]
        ys = [p[1] for p in points]
        x0, y0, x1, y1 = min(xs), min(ys), max(xs), max(ys)
        w, h = max(x1 - x0, 0.001), max(y1 - y0, 0.001)
        # 図形の中では 0〜1 に正規化して持ちます(模型の決め)
        norm = [((px - x0) / w, (py - y0) / h) for px, py in points]
        self._shapes.append(("path", x0, y0, w, h,
                             {"points": norm, "line": line, "fill": fill,
                              "line_w": line_w}))

    def line(self, x1, y1, x2, y2, *, line="808080", line_w=0.8):
        self._shapes.append(("line", min(x1, x2), min(y1, y2),
                             abs(x2 - x1) or 0.001, abs(y2 - y1) or 0.001,
                             {"line": line, "line_w": line_w}))

    def label(self, text, x, y, w, h, *, align="center", pt=_TICK_PT):
        # No inset: the box is sized for the text itself. With DrawingML's
        # default 0.1in each side, a 40px tick box kept 15pt for "4,000"
        # and broke it over two lines (2026-10-13)
        self._shapes.append(("rect", x, y, w, h,
                             {"text": str(text), "align": align, "font_pt": pt,
                              "fill": None, "line": None, "line_w": 0.0, "inset": 0.0}))

    # ── 軸 ─────────────────────────────────────────────────────

    def axis_left(self, scale, *, n=5, fmt=None):
        """左の軸。目盛りの線と数を置きます"""
        l, t, r, b = self.plot
        self.line(l, t, l, b)
        for v in scale.ticks(n):
            y = scale(v)
            self.line(l, y, r, y, line="E0E0E0", line_w=0.5)
            self.label(fmt(v) if fmt else _short(v),
                       0.0, y - 7.0, l - 4.0, 14.0, align="right")
        return self

    def axis_bottom(self, scale, *, n=None, fmt=None):
        """下の軸。区分の名前(band)か数(linear)を並べます"""
        l, t, r, b = self.plot
        self.line(l, b, r, b)
        for v in scale.ticks(n) if n else scale.ticks():
            if isinstance(scale, Band):
                x, w = scale(v), scale.width
            else:
                x, w = scale(v) - 20.0, 40.0
            self.label(fmt(v) if fmt else v, x, b + 3.0, w, 14.0)
        return self

    # ── 種類 ────────────────────────────────────────────────────

    def bars(self, x, y, values, *, color=None, labels=None):
        """縦棒。`values` は数の列、または列の列(系列が複数)です"""
        series_list = values if values and isinstance(values[0], (list, tuple)) else [values]
        n = len(series_list)
        for si, series in enumerate(series_list):
            colour = (color[si] if isinstance(color, (list, tuple)) else color) or self.color(si)
            for i, v in enumerate(series):
                mark = x.labels[i] if i < len(x.labels) else i
                # 系列が複数なら、区分の幅を分け合います
                w = x.width / n
                px = x(mark) + w * si
                y0, y1 = y(0), y(v)
                self.rect(px, min(y0, y1), w * 0.92, abs(y1 - y0), fill=colour)
        if labels:
            for i, v in enumerate(series_list[0]):
                mark = x.labels[i] if i < len(x.labels) else i
                self.label(v, x(mark), y(v) - 15.0, x.width, 14.0)
        return self

    def lines(self, x, y, values, *, color=None):
        """折れ線。区分の真ん中を結びます"""
        series_list = values if values and isinstance(values[0], (list, tuple)) else [values]
        for si, series in enumerate(series_list):
            colour = (color[si] if isinstance(color, (list, tuple)) else color) or self.color(si)
            pts = []
            for i, v in enumerate(series):
                mark = x.labels[i] if i < len(x.labels) else i
                cx = x.center(mark) if isinstance(x, Band) else x(mark)
                pts.append((cx, y(v)))
            if len(pts) >= 2:
                self.path(pts, line=colour, line_w=1.8)
        return self

    def areas(self, x, y, values, *, color=None):
        """面グラフ。折れ線の下を塗ります。

        塗りは薄めにします(系列が重なったとき下の系列が見えるように)。
        線は折れ線と同じ濃さで引きます。
        """
        series_list = values if values and isinstance(values[0], (list, tuple)) else [values]
        base_y = y(0)
        for si, series in enumerate(series_list):
            colour = (color[si] if isinstance(color, (list, tuple)) else color) or self.color(si)
            pts = []
            for i, v in enumerate(series):
                mark = x.labels[i] if i < len(x.labels) else i
                cx = x.center(mark) if isinstance(x, Band) else x(mark)
                pts.append((cx, y(v)))
            if len(pts) < 2:
                continue
            # 下を閉じた形にしてから塗り、線はその上に引きます
            self.path([(pts[0][0], base_y)] + pts + [(pts[-1][0], base_y)], fill=colour)
            self.path(pts, line=colour, line_w=1.8)
        return self

    def points(self, x, y, values, *, color=None, size=None):
        """散布。`values` は (x, y) の組の列、または組の列の列です。

        `size` を渡すと点の大きさが変わります(バブル)。数の列で渡すと
        値ごとの大きさ、1つの数なら全部その大きさです。
        """
        series_list = (
            values
            if values and isinstance(values[0], (list, tuple)) and values[0]
            and isinstance(values[0][0], (list, tuple))
            else [values]
        )
        for si, series in enumerate(series_list):
            colour = (color[si] if isinstance(color, (list, tuple)) else color) or self.color(si)
            sizes = size[si] if isinstance(size, (list, tuple)) and si < len(size) else size
            for i, (vx, vy) in enumerate(series):
                r = 3.0
                if isinstance(sizes, (list, tuple)):
                    if i < len(sizes):
                        r = max(2.0, min(20.0, float(sizes[i])))
                elif sizes is not None:
                    r = max(2.0, min(20.0, float(sizes)))
                # 点は 12 角形。円に見えて、形は path 1つで済みます
                import math as _m

                self.path(
                    [
                        (x(vx) + r * _m.cos(k / 12.0 * _m.tau),
                         y(vy) + r * _m.sin(k / 12.0 * _m.tau))
                        for k in range(12)
                    ],
                    fill=colour,
                )
        return self

    def radar(self, labels, values, *, color=None, rings=4):
        """レーダー。区分を円周に等分して、値を中心からの長さにします"""
        import math as _m

        l, t, r, b = self.plot
        cx, cy = (l + r) / 2.0, (t + b) / 2.0
        # **区分の名前を置く余白を外に取ります。** 取らないと上の名前が
        # 題に重なります(2026-08-29 に紙で見て気づきました)
        LABEL_W, LABEL_H = 46.0, 12.0
        rad = max(10.0, min(r - l - LABEL_W, b - t - LABEL_H * 2.0) / 2.0)
        series_list = values if values and isinstance(values[0], (list, tuple)) else [values]
        largest = max((max(x) for x in series_list if x), default=1.0) or 1.0
        n = max(1, len(labels))
        angle = lambda i: i / n * _m.tau - _m.pi / 2.0  # 真上から時計回り

        def ring(rr, numbers=None):
            """輪を作る。**最後に先頭へ戻して閉じます** — 閉じないと
            上に切れ目が空きます(`path` は閉じない道です)"""
            pts = [
                (cx + rr * (1.0 if numbers is None else numbers[i] / largest) * _m.cos(angle(i)),
                 cy + rr * (1.0 if numbers is None else numbers[i] / largest) * _m.sin(angle(i)))
                for i in range(n)
            ]
            return pts + pts[:1]

        for k in range(1, rings + 1):
            self.path(ring(rad * k / rings), line="D0D0D0", line_w=0.8)
        for i in range(n):
            self.line(cx, cy, cx + rad * _m.cos(angle(i)), cy + rad * _m.sin(angle(i)),
                      line="D0D0D0")
        for si, series in enumerate(series_list):
            colour = (color[si] if isinstance(color, (list, tuple)) else color) or self.color(si)
            numbers = list(series[:n]) + [0.0] * max(0, n - len(series))
            self.path(ring(rad, numbers), line=colour, line_w=1.8)
        # 区分の名前を外側に。真上と真下は上下へ、左右は外へ寄せます
        for i, name in enumerate(labels[:n]):
            a = angle(i)
            lx = cx + (rad + 8.0) * _m.cos(a) - LABEL_W / 2.0
            ly = cy + (rad + 8.0) * _m.sin(a) - LABEL_H / 2.0
            self.label(str(name), lx, ly, LABEL_W, LABEL_H)
        return self

    def hlc(self, x, y, high, low, close, open=None, *, color=None):
        """**高安終値。** 日ごとに、高値から安値へ縦線を引き、終値に横棒を出します。

        `open`(始値)を渡すと左にも横棒を出します(四本値)。
        株価の見方は世界共通なので、色は上げ下げで変えず1色にします。
        """
        colour = color or "333333"
        span = max(2.0, x.width * 0.3) if isinstance(x, Band) else 4.0
        for i in range(len(high)):
            mark = x.labels[i] if isinstance(x, Band) and i < len(x.labels) else i
            cx = x.center(mark) if isinstance(x, Band) else x(mark)
            self.line(cx, y(high[i]), cx, y(low[i]), line=colour, line_w=1.2)
            if i < len(close):
                self.line(cx, y(close[i]), cx + span, y(close[i]), line=colour, line_w=1.2)
            if open and i < len(open):
                self.line(cx - span, y(open[i]), cx, y(open[i]), line=colour, line_w=1.2)
        return self

    def surface(self, grid, *, color=None, rows=None, cols=None):
        """**等高線(面)。** 高さの格子を斜めから見た形で置きます。

        `grid` は数の行の並びです。奥ほど小さく描く遠近は付けません
        (Excel も付けません)。高さで色の濃さを変えます。
        """
        if not grid or not grid[0]:
            raise ValueError("等高線に置く数がありません")
        l, t, r, b = self.plot
        nr, nc = len(grid), len(grid[0])
        flat = [v for row in grid for v in row]
        lo, hi = min(flat), max(flat)
        span = (hi - lo) or 1.0
        # 斜めから見る。奥へ行くほど右上へずらします
        depth_x = (r - l) * 0.25
        depth_y = (b - t) * 0.22
        w = (r - l) - depth_x
        h = (b - t) - depth_y
        usable_h = h * 0.85  # 高さに使う分。低いと平らに潰れて形が読めません
        base = self.color(0) if color is None else color

        def ten(ri, ci, v):
            fx = ci / max(1, nc - 1)
            fy = ri / max(1, nr - 1)
            return (l + fx * w + fy * depth_x,
                    b - fy * depth_y - (v - lo) / span * usable_h)

        # 奥から手前へ。後から描いた面が手前に来ます
        for ri in range(nr - 1, 0, -1):
            for ci in range(nc - 1):
                four = [
                    ten(ri, ci, grid[ri][ci]),
                    ten(ri, ci + 1, grid[ri][ci + 1]),
                    ten(ri - 1, ci + 1, grid[ri - 1][ci + 1]),
                    ten(ri - 1, ci, grid[ri - 1][ci]),
                ]
                middle = (grid[ri][ci] + grid[ri][ci + 1]
                        + grid[ri - 1][ci] + grid[ri - 1][ci + 1]) / 4.0
                # 高いほど濃く。下を上げないと白に近すぎて形が見えません
                k = 0.35 + 0.65 * ((middle - lo) / span)
                colour = "".join(
                    f"{min(255, int(255 - (255 - int(base[j:j+2], 16)) * k)):02X}"
                    for j in (0, 2, 4)
                )
                self.path(four, fill=colour, line="9AA6B2", line_w=0.4)
        _ = (rows, cols)
        return self

    def arcs(self, values, *, labels=None, color=None, hole=0.0):
        """円グラフ。**扇は多角形に刻んで**置きます(48 分の1周ずつ)"""
        l, t, r, b = self.plot
        cx, cy = (l + r) / 2.0, (t + b) / 2.0
        rad = min(r - l, b - t) / 2.0
        total = float(sum(values)) or 1.0
        angle = -math.pi / 2.0                 # 12時から時計回り(Excel と同じ)
        for i, v in enumerate(values):
            colour = (color[i] if isinstance(color, (list, tuple)) else color) or self.color(i)
            span = 2.0 * math.pi * float(v) / total
            segments = max(2, int(48 * span / (2.0 * math.pi)) + 1)
            outer = [(cx + rad * math.cos(angle + span * k / segments),
                     cy + rad * math.sin(angle + span * k / segments))
                    for k in range(segments + 1)]
            if hole > 0:
                inner_path = [(cx + rad * hole * math.cos(angle + span * k / segments),
                         cy + rad * hole * math.sin(angle + span * k / segments))
                        for k in range(segments, -1, -1)]
                self.path(outer + inner_path, fill=colour, line=colour, line_w=0.5)
            else:
                self.path([(cx, cy)] + outer, fill=colour, line=colour, line_w=0.5)
            if labels and i < len(labels):
                middle = angle + span / 2.0
                lx = cx + rad * 0.68 * math.cos(middle)
                ly = cy + rad * 0.68 * math.sin(middle)
                self.label(labels[i], lx - 28.0, ly - 7.0, 56.0, 14.0)
            angle += span
        return self

    # ── 置く ────────────────────────────────────────────────────

    def title(self, text, pt=_TITLE_PT):
        self._title = (text, pt)
        return self

    def place(self, ws, at, *, dx=0.0, dy=0.0, frame=True):
        """シートへ流し込む。`at` は左上を留めるセル("A9")です"""
        if frame:
            ws.add_shape("rect", at, self.width, self.height,
                         dx=dx, dy=dy, fill="FFFFFF", line="D0D0D0", line_w=0.8)
        if self._title:
            t, pt = self._title if isinstance(self._title, tuple) else (self._title, _TITLE_PT)
            ws.add_shape("rect", at, self.width, self.pad["top"], dx=dx, dy=dy,
                         text=str(t), align="center", font_pt=pt, line_w=0.0)
        for kind, x, y, w, h, kw in self._shapes:
            ws.add_shape(kind, at, w, h, dx=dx + x, dy=dy + y, **kw)
        return self


def _short(v):
    """目盛りの数を短く。1000 の位で区切り、整数は小数点を出しません"""
    f = float(v)
    if abs(f - round(f)) < 1e-9:
        return "{:,}".format(int(round(f)))
    return "{:,.1f}".format(f)


# ── 近道 ───────────────────────────────────────────────────────


def bar(ws, at, values, labels=None, *, title=None, width=320.0, height=200.0,
        color=None, value_labels=False, **kw):
    """縦棒の図を1行で。`values` は数の列か、列の列(系列が複数)です"""
    series_list = values if values and isinstance(values[0], (list, tuple)) else [values]
    c = Chart(width, height, title=title)
    x = c.band(labels or list(range(1, len(series_list[0]) + 1)))
    top_v = max(max(s) for s in series_list)
    low_v = min(min(s) for s in series_list)
    y = c.linear([min(0.0, low_v), top_v])
    c.axis_left(y)
    c.axis_bottom(x)
    c.bars(x, y, series_list, color=color, labels=value_labels)
    return c.place(ws, at, **kw)


def line(ws, at, values, labels=None, *, title=None, width=320.0, height=200.0,
         color=None, **kw):
    """折れ線の図を1行で"""
    series_list = values if values and isinstance(values[0], (list, tuple)) else [values]
    c = Chart(width, height, title=title)
    x = c.band(labels or list(range(1, len(series_list[0]) + 1)), padding=0.0)
    y = c.linear([min(0.0, min(min(s) for s in series_list)), max(max(s) for s in series_list)])
    c.axis_left(y)
    c.axis_bottom(x)
    c.lines(x, y, series_list, color=color)
    return c.place(ws, at, **kw)


def pie(ws, at, values, labels=None, *, title=None, width=280.0, height=200.0,
        color=None, hole=0.0, **kw):
    """円グラフを1行で。`hole` を 0.5 などにするとドーナツになります"""
    c = Chart(width, height, title=title)
    c.arcs(list(values), labels=labels, color=color, hole=hole)
    return c.place(ws, at, **kw)


def area(ws, at, values, labels=None, *, title=None, width=320.0, height=200.0,
         color=None, **kw):
    """面グラフを1行で。折れ線の下を塗ります"""
    series_list = values if values and isinstance(values[0], (list, tuple)) else [values]
    c = Chart(width, height, title=title)
    x = c.band(labels or list(range(1, len(series_list[0]) + 1)), padding=0.0)
    y = c.linear([min(0.0, min(min(s) for s in series_list)), max(max(s) for s in series_list)])
    c.axis_left(y)
    c.axis_bottom(x)
    c.areas(x, y, series_list, color=color)
    return c.place(ws, at, **kw)


def scatter(ws, at, values, *, title=None, width=320.0, height=200.0,
            color=None, size=None, **kw):
    """散布図を1行で。`values` は (x, y) の組の列です。

    `size` を渡すとバブルになります(組ごとの大きさ、または1つの数)。
    """
    groups = (
        values
        if values and isinstance(values[0], (list, tuple)) and values[0]
        and isinstance(values[0][0], (list, tuple))
        else [values]
    )
    flat = [p for s in groups for p in s]
    if not flat:
        raise ValueError("散布図に置く点がありません")
    c = Chart(width, height, title=title)
    xs = [p[0] for p in flat]
    ys = [p[1] for p in flat]
    # **点の半径ぶん、目盛りの端に余裕を取ります。** 取らないと端の点が
    # 枠から半分はみ出します(2026-08-29 に紙で見て気づきました)
    max_r = 3.0
    if isinstance(size, (list, tuple)):
        flat_sizes = [v for e in size for v in (e if isinstance(e, (list, tuple)) else [e])]
        if flat_sizes:
            max_r = max(2.0, min(20.0, max(float(v) for v in flat_sizes)))
    elif size is not None:
        max_r = max(2.0, min(20.0, float(size)))
    l, t, r, b = c.plot
    x0, x1 = min(xs), max(xs)
    y0, y1 = min(0.0, min(ys)), max(ys)
    margin_x = (x1 - x0 or 1.0) * max_r / max(1.0, (r - l) - max_r * 2.0)
    margin_y = (y1 - y0 or 1.0) * max_r / max(1.0, (b - t) - max_r * 2.0)
    x = c.linear([x0 - margin_x, x1 + margin_x], vertical=False)
    y = c.linear([y0 - margin_y, y1 + margin_y])
    c.axis_left(y)
    c.points(x, y, groups, color=color, size=size)
    return c.place(ws, at, **kw)


def radar(ws, at, values, labels=None, *, title=None, width=280.0, height=240.0,
          color=None, **kw):
    """レーダーを1行で"""
    series_list = values if values and isinstance(values[0], (list, tuple)) else [values]
    c = Chart(width, height, title=title)
    c.radar(labels or list(range(1, len(series_list[0]) + 1)), series_list, color=color)
    return c.place(ws, at, **kw)


def stock(ws, at, high, low, close, open=None, labels=None, *,
          title=None, width=340.0, height=200.0, color=None, **kw):
    """高安終値の図を1行で。`open` を渡すと四本値になります"""
    if not high or not low or not close:
        raise ValueError("高値・安値・終値の3つが要ります")
    c = Chart(width, height, title=title)
    x = c.band(labels or list(range(1, len(high) + 1)))
    y = c.linear([min(low), max(high)])
    c.axis_left(y)
    c.axis_bottom(x)
    c.hlc(x, y, high, low, close, open, color=color)
    return c.place(ws, at, **kw)


def surface(ws, at, grid, *, title=None, width=320.0, height=240.0, color=None, **kw):
    """等高線(面)の図を1行で。`grid` は数の行の並びです"""
    c = Chart(width, height, title=title)
    c.surface(grid, color=color)
    return c.place(ws, at, **kw)


def projected_pie(ws, at, values, labels=None, *, title=None, width=340.0,
                  height=200.0, color=None, pulled=2, **kw):
    """**補助縦棒つきの円。** 小さい区分を右の積み上げ棒へ出します。

    `pulled` が棒へ出す個数です(小さい方から数えます)。円の側は、
    出した分をまとめた1切れになります — Excel と同じ見せ方です。
    """
    numbers = [float(v) for v in values]
    if not numbers:
        raise ValueError("円に置く数がありません")
    name = list(labels) if labels else [str(i + 1) for i in range(len(numbers))]
    name += [""] * (len(numbers) - len(name))
    n = max(1, min(int(pulled), len(numbers) - 1))
    # 小さい方から n 個を棒へ
    by_size = sorted(range(len(numbers)), key=lambda i: numbers[i])
    bar_ids = sorted(by_size[:n])
    pie_ids = [i for i in range(len(numbers)) if i not in bar_ids]

    c = Chart(width, height, title=title)
    l, t, r, b = c.plot
    # 円は左 6 割、棒は右
    left_x = l + (r - l) * 0.58
    c.pad = dict(c.pad, right=c.width - left_x)
    pie_values = [numbers[i] for i in pie_ids] + [sum(numbers[i] for i in bar_ids)]
    c.arcs(pie_values, labels=[name[i] for i in pie_ids] + ["その他"], color=color)
    # **「その他」の扇の両端**を、結ぶ線のために覚えます(`arcs` と同じ置き方 —
    # 12時から時計回りで、最後の扇が「その他」です)
    ccx, ccy = (l + left_x) / 2.0, (t + b) / 2.0
    rad = min(left_x - l, b - t) / 2.0
    all_total = float(sum(pie_values)) or 1.0
    start = -math.pi / 2.0 + 2.0 * math.pi * (all_total - pie_values[-1]) / all_total
    end = start + 2.0 * math.pi * pie_values[-1] / all_total
    c.pad = dict(c.pad, right=c.width - r)

    # 棒は右端に積み上げ
    bx = l + (r - l) * 0.78
    bw = (r - l) * 0.16
    total = sum(numbers[i] for i in bar_ids) or 1.0
    y0 = t + (b - t) * 0.15
    bar_h = (b - t) * 0.7
    # **円の「その他」と棒を結びます**(Excel と同じ見せ方)。棒より先に
    # 引くので、線の端が棒に隠れて始点と終点がきれいに収まります
    for edge_angle, by in ((start, y0), (end, y0 + bar_h)):
        c.line(ccx + rad * math.cos(edge_angle), ccy + rad * math.sin(edge_angle),
               bx, by, line="B0B0B0", line_w=0.8)
    y = y0
    for k, i in enumerate(bar_ids):
        h = bar_h * numbers[i] / total
        c.rect(bx, y, bw, h, fill=c.color(len(pie_ids) + k))
        c.label(name[i], bx + bw + 2.0, y + h / 2.0 - 6.0, 44.0, 12.0, align="left")
        y += h
    return c.place(ws, at, **kw)


# ── openpyxl と同じ書き方の口 ────────────────────────────────────
#
# openpyxl は「図の入れ物を作り、`Reference` でセルの範囲を指し、
# `ws.add_chart(図, "E2")` で置く」形です(2026-09-01)。こちらは
# `ws.add_chart("bar", data=…, at=…)` の1行で置きますが、本家の見本を
# そのまま持ってこられるよう、同じ名前と同じ手順も用意します。
#
# 図そのものはこちらが描きます — 本家は指図を書くだけで、Excel で
# 開くまで絵は出ません。


class Reference:
    """セルの範囲。**openpyxl の `Reference` と同じ**呼び方です。

        Reference(ws, min_col=2, min_row=3, max_col=4, max_row=7)

    `ws` は省けます(同じシートの中で使うとき)。
    """

    __slots__ = ("worksheet", "min_col", "min_row", "max_col", "max_row")

    def __init__(self, worksheet=None, min_col=1, min_row=1,
                 max_col=None, max_row=None, range_string=None):
        if range_string is not None:
            raise TypeError(
                "range_string は受けません。min_col / min_row などで指します")
        self.worksheet = worksheet
        self.min_col = int(min_col)
        self.min_row = int(min_row)
        self.max_col = int(max_col) if max_col is not None else self.min_col
        self.max_row = int(max_row) if max_row is not None else self.min_row

    def reference(self):
        """"B3:D7" の形に直します。"""
        from .sheet import get_column_letter as _g
        return "{}{}:{}{}".format(
            _g(self.min_col), self.min_row, _g(self.max_col), self.max_row)

    def __str__(self):
        return self.reference()

    def __repr__(self):
        return "Reference({})".format(self.reference())


class _OpenpyxlChart:
    """図の入れ物。**openpyxl の `BarChart` などと同じ**使い方です。

        c = BarChart()
        c.title = "売上"
        c.add_data(Reference(...), titles_from_data=True)
        c.set_categories(Reference(...))
        ws.add_chart(c, "G2")

    置くのは `ws.add_chart` で、そのとき初めて描きます。
    """

    #: この入れ物が作る図の種類(`Sheet.add_chart` の `kind`)
    kind = "bar"

    def __init__(self):
        self.title = None
        self.style = None
        self.x_axis = _Axis()
        self.y_axis = _Axis()
        self.legend = _Legend()  # None: no legend, as in openpyxl
        self.grouping = None     # clustered / stacked / percentStacked (bar), standard (line, area)
        self.overlap = None
        self.holeSize = None     # doughnut, percent
        self.width = 15.0    # cm(本家と同じ単位)
        self.height = 7.5
        self._data = None
        self._cats = None
        self._heading = False

    def add_data(self, data, titles_from_data=False, from_rows=False):
        """値の範囲を渡します。`titles_from_data` は本家と同じ意味です。"""
        if from_rows:
            raise ValueError("from_rows はまだ受けません(列に並んだ値だけです)")
        self._data = data
        self._heading = bool(titles_from_data)

    def set_categories(self, labels):
        """区分の名前の範囲を渡します。"""
        self._cats = labels

    def _draw_args(self):
        """`Sheet.add_chart` に渡す形へ。"""
        if self._data is None:
            raise ValueError("add_data で値の範囲を渡してください")
        d = self._data
        if self._heading:
            # 本家は1行目を系列の名前として外します。こちらの add_chart は
            # 見出し付きのまま受けるので、そのまま渡します
            pass
        return {
            "kind": self.kind,
            "data": str(d),
            "categories": str(self._cats) if self._cats is not None else None,
            "title": self.title,
            # cm (openpyxl's unit) to px at 96 dpi; the default 15 x 7.5 cm is 567 x 283 px
            "width": self.width / 2.54 * 96.0,
            "height": self.height / 2.54 * 96.0,
        }

    def _spec_input(self):
        """What `chart_spec` needs to write the chart as a real xlsx chart."""
        grouping = self.grouping
        if self.kind == "bar" and self.grouping is None:
            grouping = "clustered"
        legend = getattr(self.legend, "position", None) if self.legend is not None else None
        return {
            "kind": self.kind,
            "data": self._data,
            "categories": self._cats,
            "title": self.title,
            "x_title": getattr(self.x_axis, "title", None),
            "y_title": getattr(self.y_axis, "title", None),
            "legend": legend,
            "style": self.style,
            "grouping": grouping,
            "bar_dir": "bar" if getattr(self, "type", "col") == "bar" else "col",
            "hole_size": self.holeSize or 0,
        }


class _Legend:
    """`chart.legend`: where the legend goes (`position`: r, l, t, b, tr)."""

    __slots__ = ("position",)

    def __init__(self, position="r"):
        self.position = position


class _Axis:
    """図の軸。題だけ持ちます(本家の `x_axis` / `y_axis` の役)。"""

    __slots__ = ("title", "delete")

    def __init__(self):
        self.title = None
        self.delete = False


class BarChart(_OpenpyxlChart):
    """縦棒。"""
    kind = "bar"


class LineChart(_OpenpyxlChart):
    """折れ線。"""
    kind = "line"


class PieChart(_OpenpyxlChart):
    """円。"""
    kind = "pie"


class DoughnutChart(_OpenpyxlChart):
    """ドーナツ。"""
    kind = "doughnut"


class AreaChart(_OpenpyxlChart):
    """面。"""
    kind = "area"


class ScatterChart(_OpenpyxlChart):
    """散布。"""
    kind = "scatter"


class RadarChart(_OpenpyxlChart):
    """レーダー。"""
    kind = "radar"


class BubbleChart(_OpenpyxlChart):
    """Bubble."""
    kind = "bubble"


class StockChart(_OpenpyxlChart):
    """High-low-close (3 columns) or open-high-low-close (4 columns)."""
    kind = "stock"


class SurfaceChart(_OpenpyxlChart):
    """Surface."""
    kind = "surface"


# -- the chart as a real xlsx chart ----------------------------------------------
#
# `Sheet.add_chart` draws shapes for the app and the PDF. It also hands the engine
# this description, so that an xlsx save writes one chart part (`xl/charts/chartN.xml`)
# whose series point at the cells, and not the shapes.

import re as _re

_RANGE = _re.compile(r"^\$?([A-Za-z]+)\$?(\d+)(?::\$?([A-Za-z]+)\$?(\d+))?$")


def _col_no(letters):
    n = 0
    for ch in letters.upper():
        n = n * 26 + ord(ch) - 64
    return n


def _a1(col, row):
    from .sheet import get_column_letter
    return "${}${}".format(get_column_letter(col), row)


def _quote(title):
    return "'" + title.replace("'", "''") + "'"


def _num(v):
    if isinstance(v, bool):
        return None
    if isinstance(v, int):
        return str(v)
    if isinstance(v, float):
        return "%.15g" % v
    return None


def _cells(ws, c1, r1, c2, r2):
    """The values of the cells, one list per column (the series run down the columns)."""
    return [[ws.cell(row=r, column=c).value for r in range(r1, r2 + 1)]
            for c in range(c1, c2 + 1)]


def _ref(ws, col, r1, r2, values, as_text=None):
    """A `ChartData` dict for a column of cells. Text when any value is text."""
    sheet = _quote(ws.title)
    f = "{}!{}".format(sheet, _a1(col, r1))
    if r2 != r1:
        f += ":" + _a1(col, r2)
    numeric = (not as_text) and all(v is None or _num(v) is not None for v in values)
    if numeric:
        cache = [_num(v) for v in values]
    else:
        cache = [None if v is None else str(v) for v in values]
    return {"f": f, "numeric": numeric, "cache": cache}


def _parse(ref):
    m = _RANGE.match(str(ref).replace(" ", ""))
    if not m:
        raise ValueError("chart data must be a range of cells such as B1:C7: {!r}".format(ref))
    c1, r1 = _col_no(m.group(1)), int(m.group(2))
    c2, r2 = (_col_no(m.group(3)), int(m.group(4))) if m.group(3) else (c1, r1)
    return c1, r1, c2, r2


def chart_spec(data_sheet, data, cat_sheet, categories, *, kind, title=None, x_title=None,
               y_title=None, legend="r", style=None, grouping=None, bar_dir="col", hole_size=0):
    """The description of a chart for `Sheet.mark_chart`: series are the columns of
    `data` (their first cell is the name when it is text), the categories come from
    `categories`. None when the chart has no cell range to point at."""
    if not isinstance(data, str) and data is not None and hasattr(data, "reference"):
        data = data.reference()
    if not isinstance(data, str):
        return None
    c1, r1, c2, r2 = _parse(data)
    cols = _cells(data_sheet, c1, r1, c2, r2)
    has_head = r2 > r1 and all(isinstance(col[0], str) for col in cols)
    first = r1 + 1 if has_head else r1

    def series_of(i):
        col = c1 + i
        out = {"val": _ref(data_sheet, col, first, r2, cols[i][1 if has_head else 0:])}
        if has_head:
            t = _ref(data_sheet, col, r1, r1, [cols[i][0]], as_text=True)
            out["title"] = t
        return out

    cat = None
    if categories is not None and kind not in ("scatter", "bubble"):
        if hasattr(categories, "reference"):
            categories = categories.reference()
        cc1, cr1, cc2, cr2 = _parse(categories)
        cvals = _cells(cat_sheet, cc1, cr1, cc2, cr2)[0]
        cat = _ref(cat_sheet, cc1, cr1, cr2, cvals)
    series = []
    if kind in ("scatter", "bubble"):
        if len(cols) >= 2:
            x = _ref(data_sheet, c1, first, r2, cols[0][1 if has_head else 0:])
            for i in range(1, len(cols)):
                s = series_of(i)
                s["x"] = x
                if kind == "bubble":
                    s["size"] = (_ref(data_sheet, c1 + 2, first, r2, cols[2][1 if has_head else 0:])
                                 if len(cols) >= 3 else s["val"])
                series.append(s)
                if kind == "bubble" and len(cols) >= 3:
                    break
        else:
            s = series_of(0)
            if kind == "bubble":
                s["size"] = s["val"]
            series.append(s)
    else:
        order = range(len(cols))
        if kind == "stock" and len(cols) == 4:
            order = (3, 0, 1, 2)  # open, high, low, close
        for i in order:
            s = series_of(i)
            if cat is not None:
                s["cat"] = cat
            series.append(s)
    return {
        "kind": kind, "bar_dir": bar_dir, "grouping": grouping, "title": title,
        "x_title": x_title, "y_title": y_title, "legend": legend, "style": style,
        "hole_size": hole_size, "series": series,
    }

