# -*- coding: utf-8 -*-
"""officework.app.sheet: works on the workbook that is open in aiseed office, from
Jupyter or any Python, in the shape of xlwings.

To move a script of xlwings, change its import line:

    from officework.app import sheet as xw
    import pandas as pd

    wb = xw.Book()                 # 新しいブック(未保存が無ければ)
    xw.Range('A1').value = df      # DataFrame をセルへ(見出し・index つき)
    df2 = xw.Range('A1').options(pd.DataFrame, expand='table').value
    wb.sheets['Sheet1'].range('B2').value = [[1, 2], [3, 4]]
    wb.save('集計.xlsx')

@xw.func と @xw.sub はありません(Excel のアドインの仕組みのため)。
このアプリでは、フォルダーのマクロ(macros/*.py)が同じ役目をします。
"""

import os

from .. import OfficeworkError, app_name as _target_app, call as _shared_call, launch as _launch

JoofficeError = OfficeworkError  # 旧名との互換
JocalcError = OfficeworkError


def _call(cmd, **kw):
    # **話し相手は aiseed-office**(配りが1本になった)。単体の calc が
    # 動いていればそちらへ繋ぎます — 手元で試している人の邪魔をしない
    return _shared_call(_target_app(), cmd, **kw)

def _print_call(printer=None, copies=1, **kw):
    # The app writes the PDF and hands it to lp; a refusal comes back as the app's error
    if printer is not None:
        kw["printer"] = printer
    kw["copies"] = int(copies)
    return _call("print", **kw).get("note", "")


def _col_name(n):
    # 0 → A, 25 → Z, 26 → AA
    s = ""
    n += 1
    while n > 0:
        n, r = divmod(n - 1, 26)
        s = chr(65 + r) + s
    return s


def _parse_a1(a1):
    # "B2" → (row0, col0)
    col = 0
    i = 0
    for ch in a1:
        if ch.isalpha():
            col = col * 26 + (ord(ch.upper()) - 64)
            i += 1
        else:
            break
    return int(a1[i:]) - 1, col - 1


class Options:
    def __init__(self, rng, convert=None, expand=None, index=True, header=True):
        self._rng = rng
        self._convert = convert
        self._expand = expand
        self._index = index
        self._header = header

    @property
    def value(self):
        rng = self._rng
        if self._expand == "table":
            rng = rng.expand("table")
        grid = rng._get()
        conv = self._convert
        if conv is not None and conv.__name__ == "DataFrame":
            return _grid_to_frame(grid, conv, index=self._index, header=self._header)
        return rng._plain(grid)

    @value.setter
    def value(self, v):
        self._rng.value = v


class Range:
    def __init__(self, a1, sheet=None):
        if ":" in a1:
            left, right = a1.split(":", 1)
            self._r0, self._c0 = _parse_a1(left)
            self._r1, self._c1 = _parse_a1(right)
        else:
            self._r0, self._c0 = _parse_a1(a1)
            self._r1, self._c1 = self._r0, self._c0
        self._sheet = sheet  # None = いまのシート

    def _a1(self):
        a = "{}{}".format(_col_name(self._c0), self._r0 + 1)
        if (self._r0, self._c0) == (self._r1, self._c1):
            return a
        return "{}:{}{}".format(a, _col_name(self._c1), self._r1 + 1)

    def _kw(self):
        kw = {"a1": self._a1()}
        if self._sheet is not None:
            kw["sheet"] = self._sheet
        return kw

    def _make(self, r0, c0, r1, c1):
        out = Range("{}{}".format(_col_name(c0), r0 + 1), sheet=self._sheet)
        out._r1, out._c1 = r1, c1
        return out

    def expand(self, mode="table"):
        if mode != "table":
            raise OfficeworkError("expand は 'table' だけに対応しています")
        r = _call("expand", **self._kw())
        return self._make(
            self._r0, self._c0,
            self._r0 + r["rows"] - 1, self._c0 + r["cols"] - 1,
        )

    def options(self, convert=None, **kw):
        return Options(self, convert=convert, **kw)

    def _get(self):
        return [[_moment(v) for v in row] for row in _call("get", **self._kw())["values"]]

    def _plain(self, grid):
        # 1×1 はそのまま、1行/1列は1次元、他は2次元(xlwings と同じ)
        if len(grid) == 1 and len(grid[0]) == 1:
            return grid[0][0]
        if len(grid) == 1:
            return grid[0]
        if all(len(r) == 1 for r in grid):
            return [r[0] for r in grid]
        return grid

    @property
    def value(self):
        return self._plain(self._get())

    @value.setter
    def value(self, v):
        grid = _to_grid(v)
        _call("set", values=grid, **self._kw())

    @property
    def formula(self):
        f = _call("get_formula", **self._kw())["formulas"]
        return self._plain(f)

    @formula.setter
    def formula(self, v):
        # 式も set と同じ道(= から始まる文字列は式になる)
        self.value = v

    # ── xlwings 互換層(参照の算術。橋には出ない)────────────────

    @property
    def formula2(self):
        # xlwings では動的配列の式の別名。うちは式は1種類
        return self.formula

    @formula2.setter
    def formula2(self, v):
        self.formula = v

    @property
    def raw_value(self):
        # 変換(options)を通さない素の値。うちは value と同じ物
        return self._plain(self._get())

    @raw_value.setter
    def raw_value(self, v):
        self.value = v

    def get_value(self):
        # xlwings では「その場で取りに行く」手。中身は value と同じ
        return self.value

    @property
    def row(self):
        return self._r0 + 1

    @property
    def column(self):
        return self._c0 + 1

    @property
    def shape(self):
        return (self._r1 - self._r0 + 1, self._c1 - self._c0 + 1)

    @property
    def size(self):
        r, c = self.shape
        return r * c

    @property
    def count(self):
        return self.size

    def get_address(self, row_absolute=True, column_absolute=True,
                    include_sheetname=False, external=False):
        def one(r, c):
            return "{}{}{}{}".format(
                "$" if column_absolute else "", _col_name(c),
                "$" if row_absolute else "", r + 1,
            )

        a = one(self._r0, self._c0)
        if (self._r0, self._c0) != (self._r1, self._c1):
            a = "{}:{}".format(a, one(self._r1, self._c1))
        if include_sheetname or external:
            a = "{}!{}".format(self.sheet.name, a)
        if external:
            a = "[{}]{}".format(Book.attach().name, a)
        return a

    @property
    def address(self):
        return self.get_address()

    @property
    def sheet(self):
        if self._sheet is not None:
            return Sheet(self._sheet)
        info = _call("book_info")
        return Sheet(info["sheets"][info["active"]])

    def __iter__(self):
        """**1つずつのセルを順に返す。** VBA の `For Each cell In Selection`
        に当たる書き方で、乗り換える人が最初に探す形です(2026-08-20 発注者)。

            for cell in xw.selection():
                cell.offset(0, 1).value = "済"

        並びは**左から右、上から下**(Excel と同じ)。
        """
        for r in range(self._r0, self._r1 + 1):
            for c in range(self._c0, self._c1 + 1):
                yield self._make(r, c, r, c)

    def __len__(self):
        return self.size

    @property
    def rows(self):
        return [self._make(r, self._c0, r, self._c1)
                for r in range(self._r0, self._r1 + 1)]

    @property
    def columns(self):
        return [self._make(self._r0, c, self._r1, c)
                for c in range(self._c0, self._c1 + 1)]

    def offset(self, row_offset=0, column_offset=0):
        return self._make(
            self._r0 + row_offset, self._c0 + column_offset,
            self._r1 + row_offset, self._c1 + column_offset,
        )

    def resize(self, row_size=None, column_size=None):
        r, c = self.shape
        if row_size is None:
            row_size = r
        if column_size is None:
            column_size = c
        return self._make(
            self._r0, self._c0,
            self._r0 + row_size - 1, self._c0 + column_size - 1,
        )

    @property
    def last_cell(self):
        return self._make(self._r1, self._c1, self._r1, self._c1)

    @property
    def current_region(self):
        # xlwings の current_region。うちは expand("table") と同族(台帳のとおり)
        return self.expand("table")

    # ── ここから下は橋(rpc)に出る ──────────────────────────────

    def clear(self):
        """中身も書式も消す(結合はそのまま — 解くのは unmerge)。"""
        _call("clear", **self._kw())

    def clear_contents(self):
        """値と式だけ消す(書式は据え置き)。"""
        _call("clear_contents", **self._kw())

    def merge(self, across=False):
        """結合する。across=True は xlwings と同じく行ごとに結合する。
        作法はアプリの結合と同じ(左上以外の中身は消える・空の左上へは
        最初の中身が書式ごと移る)。"""
        if across:
            for r in self.rows:
                _call("merge", **r._kw())
        else:
            _call("merge", **self._kw())

    def unmerge(self):
        """範囲に掛かる結合を全部解く(xlwings と同じ)。"""
        _call("unmerge", **self._kw())

    @property
    def merge_area(self):
        """左上のセルを含む結合の範囲。結合が無ければセル自身。"""
        kw = {"a1": "{}{}".format(_col_name(self._c0), self._r0 + 1)}
        if self._sheet is not None:
            kw["sheet"] = self._sheet
        return Range(_call("merge_area", **kw)["a1"], sheet=self._sheet)

    @property
    def merge_cells(self):
        """範囲に結合が掛かっているか(xlwings と同じ真偽)。"""
        kw = {}
        if self._sheet is not None:
            kw["sheet"] = self._sheet
        for a, b in _call("merges", **kw)["merges"]:
            r0, c0 = _parse_a1(a)
            r1, c1 = _parse_a1(b)
            if not (r1 < self._r0 or r0 > self._r1 or c1 < self._c0 or c0 > self._c1):
                return True
        return False

    def end(self, direction):
        """Ctrl+矢印相当。direction は "up" / "down" / "left" / "right"。
        端は使っている範囲まで(Excel の 1048576 行目には飛ばない)。"""
        d = str(direction).lower().lstrip("*")
        kw = {"a1": "{}{}".format(_col_name(self._c0), self._r0 + 1), "direction": d}
        if self._sheet is not None:
            kw["sheet"] = self._sheet
        return Range(_call("end", **kw)["a1"], sheet=self._sheet)

    def select(self):
        """画面の選択をこの範囲に動かして見せる。"""
        _call("select", **self._kw())

    def insert(self, shift="down"):
        """この範囲の**行(か列)を丸ごと**挿す。shift="down" なら範囲の
        行数ぶんの行、"right" なら列数ぶんの列。**残った式の参照が付いて
        動く**(明細の行を増やす操作)。

        部分的なセルのずらし(範囲の中だけ下げる)は模型に無い — 行・列は
        丸ごと動く、が家の作法。"""
        rows, cols = self.shape
        if shift == "down":
            _call("insert_rows", at=str(self.row), count=rows, **self._sheet_kw())
        elif shift == "right":
            _call("insert_cols", at=_col_name(self._c0), count=cols,
                  **self._sheet_kw())
        else:
            raise OfficeworkError('shift は "down" か "right"')

    def delete(self, shift="up"):
        """この範囲の**行(か列)を丸ごと**抜く。shift="up" なら行、
        "left" なら列。抜いた所を指していた式は #REF! になる —
        黙って別のセルを指すより良い。"""
        rows, cols = self.shape
        if shift == "up":
            _call("delete_rows", at=str(self.row), count=rows, **self._sheet_kw())
        elif shift == "left":
            _call("delete_cols", at=_col_name(self._c0), count=cols,
                  **self._sheet_kw())
        else:
            raise OfficeworkError('shift は "up" か "left"')

    @property
    def note(self):
        """セルのコメント(xlwings の note)。無ければ None。"""
        t = _call("note", **self._kw())["text"]
        return None if t is None else Note(self, t)

    @note.setter
    def note(self, value):
        _call("note", text=None if value is None else str(
            getattr(value, "text", value)), **self._kw())

    @property
    def phonetic(self):
        """The phonetic guide (furigana) of the range: ``.text`` (the reading), ``.visible``,
        ``.character_type``, ``.alignment`` and ``.font``. xlwings has none of its own; the names
        follow Excel's ``Range.Phonetic``. On one cell a property gives a value, on a range a
        list of rows. A setter changes every cell that holds text."""
        from .._phonetic import Phonetic

        return Phonetic(_RangePhonetic(self))

    def set_phonetic(self, show=False, overwrite=True):
        """Give the text cells of the range the reading of the dictionary (Excel's
        ``Range.SetPhonetic``). With ``show=True`` the guides are shown too. Returns how many
        cells got a reading. A text with no kanji, or with a kanji the dictionary does not know,
        is left as it is."""
        r = _call("set_phonetic", show=bool(show), overwrite=bool(overwrite), **self._kw())
        return r["set"]

    @property
    def hyperlink(self):
        """セルのリンク(無ければ None)。"""
        return _call("hyperlink", **self._kw())["url"]

    def add_hyperlink(self, address, text_to_display=None, screen_tip=None):
        """リンクを張る(xlwings と同じ口)。text_to_display を渡すと
        セルの字もそれにする。screen_tip(吹き出し)は模型に無いので断る。"""
        if screen_tip is not None:
            raise NotImplementedError("吹き出し(screen_tip)は模型に無い(台帳)")
        _call("hyperlink", url=str(address), **self._kw())
        if text_to_display is not None:
            self.value = text_to_display

    @property
    def table(self):
        """この範囲を含む表(テーブル)。無ければ None。"""
        kw = {}
        if self._sheet is not None:
            kw["sheet"] = self._sheet
        for name, ref in _call("sheet_tables", **kw)["tables"]:
            a, b = ref.split(":")
            r0, c0 = _parse_a1(a)
            r1, c1 = _parse_a1(b)
            if (r0 <= self._r0 and self._r1 <= r1
                    and c0 <= self._c0 and self._c1 <= c1):
                return TableRef(name, ref)
        return None

    def group(self, level=1, hidden=False, axis="rows"):
        """行(既定)か列をグループにする。level=0 で外す。
        **畳んだ状態(hidden)は保存に残る** — 畳んだ台帳は畳んだまま渡る。"""
        a = "columns" if str(axis).lower().startswith("c") else "rows"
        _call("group", axis=a, level=int(level), hidden=bool(hidden), **self._kw())

    def ungroup(self, axis="rows"):
        """グループを外す。"""
        self.group(level=0, axis=axis)

    @property
    def has_array(self):
        """配列式(スピル)の左上か。"""
        return _call("array_info", **self._kw())["has_array"]

    @property
    def formula_array(self):
        """配列式の式(そうでなければ None)。"""
        r = _call("array_info", **self._kw())
        return r.get("formula") if r["has_array"] else None

    def _layout(self):
        return _call("layout", **self._kw())

    @property
    def left(self):
        """紙の上の左端(ポイント)。列幅から測る — 画面の画素ではない。"""
        return self._layout()["left"]

    @property
    def top(self):
        return self._layout()["top"]

    @property
    def width(self):
        """範囲の幅(ポイント)。画像・図形の置き場所の計算に使う。"""
        return self._layout()["width"]

    @property
    def height(self):
        return self._layout()["height"]

    def move(self, rows=0, cols=0, translate=False):
        """この範囲を動かす(切り取って貼るのと同じ)。移った先は上書き。
        **外から動かした範囲を指していた式は付いて動く**(Excel の切り貼りと
        同じ作法)。translate=True なら範囲の中の相対参照もずれる。"""
        _call("move_range", rows=int(rows), cols=int(cols),
              translate=bool(translate), **self._kw())

    def autofit(self, axis="columns"):
        """中身に合わせて列幅(既定)か行高を決める。リボンの「自動調整」と
        **同じ測り**(文字の幅はアプリが持っている)。axis は
        "columns" / "rows"(xlwings と同じ言い方。"c"/"r" でも通る)。
        DataFrame を落とした後、これで読める幅になる。"""
        a = str(axis).lower()
        kind = "rows" if a.startswith("r") else "columns"
        _call("autofit", axis=kind, **self._kw())

    def _sheet_kw(self):
        return {"sheet": self._sheet} if self._sheet is not None else {}

    @property
    def name(self):
        """この範囲をちょうど指す名前(xlwings と同じ)。無ければ None。"""
        me = self._a1()
        target_sheet = self.sheet.name
        for sheet, n, ref in _call("names")["names"]:
            if sheet == target_sheet and ref == me:
                return Name(n)
        return None

    @name.setter
    def name(self, value):
        kw = {"name": str(value), "a1": self._a1()}
        if self._sheet is not None:
            kw["sheet"] = self._sheet
        _call("define_name", **kw)

    # ── 書式(xlwings の形。合否は相手の定義どおり)──────────────

    @property
    def font(self):
        return _RangeFont(self)

    @property
    def color(self):
        """セルの塗り(背景)の色。xlwings と同じく (r, g, b) のタプル。
        塗りが無ければ None。読みは範囲の左上。"""
        d = _call("get_fmt", **self._kw())
        return _tuple_of(d["fill"]) if "fill" in d else None

    @color.setter
    def color(self, v):
        _call("set_fmt", fill=_hex_of(v), **self._kw())

    @property
    def number_format(self):
        return _call("get_fmt", **self._kw()).get("number_format", "General")

    @number_format.setter
    def number_format(self, v):
        _call("set_fmt",
              number_format=None if v in (None, "General") else v, **self._kw())

    @property
    def wrap_text(self):
        return bool(_call("get_fmt", **self._kw()).get("wrap"))

    @wrap_text.setter
    def wrap_text(self, v):
        _call("set_fmt", wrap=bool(v), **self._kw())

    @property
    def align(self):
        """横の揃え。"left" / "center" / "right" / "justify" / "distributed"。
        指定が無ければ None(数は右、文字は左、の既定に従う)。"""
        return _call("get_fmt", **self._kw()).get("horizontal")

    @align.setter
    def align(self, v):
        _call("set_fmt", horizontal=v, **self._kw())

    @property
    def valign(self):
        """縦の揃え。"top" / "center" / "bottom"。"""
        return _call("get_fmt", **self._kw()).get("vertical")

    @valign.setter
    def valign(self, v):
        _call("set_fmt", vertical=v, **self._kw())

    @property
    def indent(self):
        """字下げの段数(1段 = 全角約1字)。日本の帳票の階層はこれで見せる。"""
        return int(_call("get_fmt", **self._kw()).get("indent", 0))

    @indent.setter
    def indent(self, v):
        _call("set_fmt", indent=int(v), **self._kw())

    @property
    def rotation(self):
        """文字の向き(度。90 = 縦向き)。指定が無ければ None。"""
        return _call("get_fmt", **self._kw()).get("rotation")

    @rotation.setter
    def rotation(self, v):
        _call("set_fmt", rotation=None if v is None else int(v), **self._kw())

    @property
    def locked(self):
        """シートを保護したときに堰き止められるか。**既定は True**。"""
        return bool(_call("get_fmt", **self._kw()).get("locked", True))

    @locked.setter
    def locked(self, v):
        _call("set_fmt", locked=bool(v), **self._kw())

    @property
    def formula_hidden(self):
        """保護中に式を数式バーに出さない。"""
        return bool(_call("get_fmt", **self._kw()).get("formula_hidden"))

    @formula_hidden.setter
    def formula_hidden(self, v):
        _call("set_fmt", formula_hidden=bool(v), **self._kw())

    @property
    def rtl_text(self):
        """セルの中を右横書きに(1字ずつ右から。昔の看板の書き方)。"""
        return bool(_call("get_fmt", **self._kw()).get("rtl_text"))

    @rtl_text.setter
    def rtl_text(self, v):
        _call("set_fmt", rtl_text=bool(v), **self._kw())

    @property
    def shrink(self):
        """枠に収まるまで字を縮める。"""
        return bool(_call("get_fmt", **self._kw()).get("shrink"))

    @shrink.setter
    def shrink(self, v):
        _call("set_fmt", shrink=bool(v), **self._kw())

    def table_style(self, what, on=True):
        """表のデザインの飾り。`what` は "header"(見出しの帯)/ "band_row"
        (1行おきの縞)/ "band_col" / "first_col" / "last_col"。

        **`on=False` では塗りを剥がしません。** 掛ける前の姿を覚えていないので、
        剥がすと元の色まで消えます。外れるのは表の性質だけ — 色を消すなら
        `clear_formats()`。
        """
        _call("table_style", what=what, on=bool(on), **self._kw())
        return self

    def add_total_row(self):
        """この範囲の下に合計行(=SUM)を足す。すぐ下に中身があれば断る
        (黙って上書きしない)。"""
        _call("table_total", **self._kw())
        return self

    def unlist(self):
        """表オブジェクトを外して普通の範囲に戻す(書式と式は残る)。
        xlwings/Excel の `ListObject.Unlist()` にあたる。"""
        _call("table_to_range", **self._kw())
        return self

    def clear_formats(self):
        """範囲の書式を消す(値は残る)。"""
        _call("clear_formats", **self._kw())

    @property
    def column_width(self):
        """列幅(字数 — xlsx と同じ単位)。範囲の列がまちまちなら None。"""
        return _call("col_width", **self._kw())["value"]

    @column_width.setter
    def column_width(self, v):
        _call("col_width", value=float(v), **self._kw())

    @property
    def row_height(self):
        """行高(ポイント)。範囲の行がまちまちなら None。"""
        return _call("row_height", **self._kw())["value"]

    @row_height.setter
    def row_height(self, v):
        _call("row_height", value=float(v), **self._kw())

    def __len__(self):
        return self.size

    def __repr__(self):
        return "<officework.app.sheet Range {}>".format(self._a1())


def _moment(v):
    # A moment with a time zone comes as "\x1d<unix seconds>[<IANA zone>]" and
    # becomes an aware datetime, as officework.sheet returns it
    if isinstance(v, str) and v.startswith("\x1d") and v.endswith("]") and "[" in v:
        import datetime
        from zoneinfo import ZoneInfo

        unix, zone = v[1:-1].split("[", 1)
        return datetime.datetime.fromtimestamp(float(unix), ZoneInfo(zone))
    return v


def _default_frame():
    # polars を第一に(無ければ pandas)— DESIGN「Python 側の道具は polars を第一に」
    try:
        import polars as pl

        return pl.DataFrame
    except ImportError:
        import pandas as pd

        return pd.DataFrame


def _moment_columns(rows):
    """The columns whose values are all moments with a time zone (aware
    datetimes, None allowed): {column index: values}."""
    import datetime

    out = {}
    width = max((len(r) for r in rows), default=0)
    for i in range(width):
        vals = [r[i] if i < len(r) else None for r in rows]
        seen = [v for v in vals if v is not None]
        if seen and all(isinstance(v, datetime.datetime) and v.tzinfo is not None for v in seen):
            out[i] = vals
    return out


def _moment_text(v):
    """A moment with a time zone as the cell shows it
    (`2026-10-01 10:00 Asia/Tokyo`); anything else unchanged."""
    import datetime

    if isinstance(v, datetime.datetime) and v.tzinfo is not None:
        fmt = "%Y-%m-%d %H:%M" if v.second == 0 else "%Y-%m-%d %H:%M:%S"
        return v.strftime(fmt) + " " + (getattr(v.tzinfo, "key", None) or str(v.tzinfo))
    return v


def _moment_series(pl, name, vals):
    """A polars Datetime column of moments with a time zone (decided
    2026-09-24): one zone in the column keeps it, mixed zones become UTC
    (the moments stay right; which place each was in is lost)."""
    import datetime

    zones = {getattr(v.tzinfo, "key", None) or str(v.tzinfo) for v in vals if v is not None}
    zone = zones.pop() if len(zones) == 1 else "UTC"
    utc = [None if v is None else v.astimezone(datetime.timezone.utc).replace(tzinfo=None)
           for v in vals]
    return (pl.Series(name, utc, dtype=pl.Datetime("us"))
            .dt.replace_time_zone("UTC")
            .dt.convert_time_zone(zone))


def _grid_to_frame(grid, convert, index=True, header=True):
    """セルの2次元(values)を DataFrame へ。**polars を第一に**、pandas は従来どおり。

    polars には index という物が無いので、polars のときは index は効かない
    (見出しの列もただの列として入る)。
    """
    if (getattr(convert, "__module__", "") or "").startswith("polars"):
        import polars as pl

        if not grid:
            return pl.DataFrame()
        body = grid[1:] if header else grid
        moments = _moment_columns(body)
        # The moment columns are made below; leave them empty here. A moment in
        # a column that also has other values goes as the text the cell shows:
        # polars makes a mixed column text, and would otherwise turn the
        # moment into a number of microseconds
        body = [[None if i in moments else _moment_text(v) for i, v in enumerate(row)]
                for row in body]
        if header:
            names = ["" if c is None else str(c) for c in grid[0]]
            df = pl.DataFrame(body, schema=names, orient="row")
        else:
            df = pl.DataFrame(body, orient="row")
        return df.with_columns(
            [_moment_series(pl, df.columns[i], vals) for i, vals in moments.items()]
        )
    import pandas as pd

    if not grid:
        return pd.DataFrame()
    if header:
        head, body = grid[0], grid[1:]
    else:
        head, body = None, grid
    df = pd.DataFrame(body, columns=head)
    if index and df.shape[1] >= 1:
        df = df.set_index(df.columns[0])
        # xlwings と同じく、見出しの欄が None なら index 名も無し
        if df.index.name is None or df.index.name == "":
            df.index.name = None
    return df


def _binder_dir():
    """マクロの置き場(綴り = 文書のフォルダー)。

    officework が走らせたときは環境変数 `OFFICEWORK_BINDER` に入っている。
    自分で走らせたときは、いまのフォルダーから上へたどって
    `pyproject.toml` のある所を使う。
    """
    import os

    b = os.environ.get("OFFICEWORK_BINDER")
    if b:
        return b
    d = os.getcwd()
    while True:
        if os.path.isfile(os.path.join(d, "pyproject.toml")):
            return d
        up = os.path.dirname(d)
        if up == d:
            return None
        d = up


def _find_entry(name, groups, binder):
    """名前のエントリーを探す → (module, attr)。綴りの pyproject.toml が先、
    次にこの Python に入っているパッケージ(entry_points)。"""
    import os

    if binder:
        try:
            import tomllib

            with open(os.path.join(binder, "pyproject.toml"), "rb") as f:
                eps = tomllib.load(f).get("project", {}).get("entry-points", {})
        except (OSError, ImportError):
            eps = {}
        for g in groups:
            v = eps.get(g, {}).get(name)
            if isinstance(v, str):
                module, _, attr = v.partition(":")
                return module.strip(), attr.split("[")[0].strip()
    from importlib.metadata import entry_points

    for g in groups:
        for ep in entry_points(group=g):
            if ep.name == name:
                return ep.module, ep.attr or ""
    return None


def run_macro(name, where=None):
    """綴りのマクロを1つ走らせる。

    マクロは綴り(文書のフォルダー)の `pyproject.toml` の
    `[project.entry-points."officework.plugins"]` と `"officework.ribbon"` に
    書かれている。`where` に `"plugins"` か `"ribbon"` を渡すと、その一方だけを探す
    (省くと plugins → ribbon の順)。**記録した台本がそのまま走る**ために要る入り口。

    走るのは**この Python の中**で、calc の中ではない。マクロが
    `xw.Book.attach()` で動いているブックを掴む形なら、押したときと
    同じことが起きる。返りは `"モジュール:関数"`。
    """
    import importlib
    import sys

    groups = ["officework." + where] if where else ["officework.plugins", "officework.ribbon"]
    binder = _binder_dir()
    hit = _find_entry(name, groups, binder)
    if hit is None:
        raise LookupError(
            "{} がマクロに登録されていません({} の中を見ました。綴り: {})".format(
                name, " / ".join(groups), binder))
    module, attr = hit
    if binder and binder not in sys.path:
        sys.path.insert(0, binder)
    m = importlib.import_module(module)
    if attr:
        getattr(m, attr)()
    return "{}:{}".format(module, attr) if attr else module


def _hex_of(v):
    # 色 → "RRGGBB"。(r, g, b) のタプル / "#RRGGBB" / "RRGGBB" を受ける
    if v is None:
        return None
    if isinstance(v, (tuple, list)) and len(v) == 3:
        return "%02X%02X%02X" % tuple(int(x) for x in v)
    s = str(v).lstrip("#")
    return (s[-6:] if len(s) == 8 else s).upper()


def _tuple_of(hex6):
    # "RRGGBB" → (r, g, b)。xlwings は色をタプルで見せる
    return tuple(int(hex6[i:i + 2], 16) for i in (0, 2, 4))


class _RangeFont:
    """Range.font の返り。xlwings と同じく、性質ごとに読み書きする
    (font.bold = True は太字だけを変える — openpyxl の「一式の置き換え」とは
    逆の作法。相手の定義に合わせてある)。"""

    __slots__ = ("_rng",)

    def __init__(self, rng):
        self._rng = rng

    def _get(self, key, default=None):
        return _call("get_fmt", **self._rng._kw()).get(key, default)

    def _set(self, **kw):
        kw.update(self._rng._kw())
        _call("set_fmt", **kw)

    @property
    def name(self):
        return self._get("font")

    @name.setter
    def name(self, v):
        self._set(font=v)

    @property
    def size(self):
        return self._get("size")

    @size.setter
    def size(self, v):
        self._set(size=None if v is None else float(v))

    @property
    def bold(self):
        return bool(self._get("bold"))

    @bold.setter
    def bold(self, v):
        self._set(bold=bool(v))

    @property
    def italic(self):
        return bool(self._get("italic"))

    @italic.setter
    def italic(self, v):
        self._set(italic=bool(v))

    @property
    def subscript(self):
        """下付き。"""
        return bool(self._get("subscript"))

    @subscript.setter
    def subscript(self, v):
        self._set(subscript=bool(v))

    @property
    def underline(self):
        return bool(self._get("underline"))

    @underline.setter
    def underline(self, v):
        self._set(underline=bool(v))

    @property
    def strike(self):
        """打ち消し線。xlwings の api.Font.Strikethrough にあたる。"""
        return bool(self._get("strike"))

    @strike.setter
    def strike(self, v):
        self._set(strike=bool(v))

    @property
    def color(self):
        c = self._get("color")
        return _tuple_of(c) if c else None

    @color.setter
    def color(self, v):
        self._set(color=_hex_of(v))

    def __repr__(self):
        return "<officework.app.sheet Font {}>".format(self._rng._a1())


class _RangePhonetic:
    """The backend of ``Range.phonetic`` (see ``_phonetic.py``)."""

    _KEYS = ("reading", "visible", "kind", "align", "font_name", "font_size",
             "font_bold", "font_italic", "font_color")

    def __init__(self, rng):
        self._rng = rng

    def shape(self):
        return self._rng.shape

    def states(self):
        cells = _call("phonetic", **self._rng._kw())["cells"]
        return [[None if c is None else dict(zip(self._KEYS, c)) for c in row] for row in cells]

    def change(self, **kw):
        kw.update(self._rng._kw())
        _call("phonetic", **kw)

    def change_grid(self, rows):
        _call("phonetic", readings=rows, **self._rng._kw())


def _to_grid(v):
    # DataFrame / ndarray / 2次元 / 1次元 / スカラー を 2次元へ
    name = type(v).__name__
    mod = type(v).__module__ or ""
    if mod.startswith("polars"):
        # polars には index が無い — 見出し1行+中身をそのまま
        if name == "DataFrame":
            return [[str(c) for c in v.columns]] + [
                [_scalar(x) for x in row] for row in v.rows()
            ]
        if name == "Series":
            return [[_scalar(x)] for x in v.to_list()]
    if name == "DataFrame":
        rows = [
            [v.index.name if v.index.name is not None else ""]
            + [str(c) for c in v.columns]
        ]
        for idx, row in zip(v.index, v.itertuples(index=False)):
            rows.append([_scalar(idx)] + [_scalar(x) for x in row])
        return rows
    if name == "Series":
        return [[_scalar(x)] for x in v]
    if name == "ndarray":
        v = v.tolist()
        name = type(v).__name__
    if isinstance(v, (list, tuple)):
        if v and isinstance(v[0], (list, tuple)):
            return [[_scalar(x) for x in row] for row in v]
        return [[_scalar(x) for x in v]]  # 1次元は横1行(xlwings と同じ)
    return [[_scalar(v)]]


def _scalar(x):
    if x is None:
        return None
    if isinstance(x, bool):
        return x
    if isinstance(x, (int, float)):
        # NaN は空欄に
        if x != x:
            return None
        return x
    if hasattr(x, "item"):  # numpy の数
        try:
            return x.item()
        except Exception:
            pass
    if hasattr(x, "isoformat"):  # 日付は文字で(v1 の割り切り)
        return x.isoformat()
    return str(x)


class PageSetup:
    """印刷の設定(読むだけ)。paper は xlsx の用紙コード(9=A4)。"""

    __slots__ = (
        "paper", "landscape", "margins_mm", "print_area", "title_rows", "title_cols")

    def __init__(self, r):
        self.paper = r.get("paper")
        self.landscape = r.get("landscape", False)
        self.margins_mm = r.get("margins_mm")
        self.print_area = r.get("print_area") or []
        # 毎ページ繰り返す見出し。行は "1:2"、列は "A:B"(openpyxl と同じ形)
        self.title_rows = r.get("title_rows")
        self.title_cols = r.get("title_cols")

    @property
    def orientation(self):
        return "landscape" if self.landscape else "portrait"

    def __repr__(self):
        return "<officework.app.sheet PageSetup 紙{} {}>".format(
            self.paper, self.orientation)


class Note:
    """セルのコメント(xlwings の Note の役)。text の読み書き。"""

    __slots__ = ("_rng", "text")

    def __init__(self, rng, text):
        self._rng = rng
        self.text = text

    def delete(self):
        self._rng.note = None

    def __repr__(self):
        return "<officework.app.sheet Note {!r}>".format(self.text)


class TableRef:
    """範囲を含む表(xlwings の Range.table の返り)。名前と範囲だけ持つ。"""

    __slots__ = ("name", "ref")

    def __init__(self, name, ref):
        self.name = name
        self.ref = ref

    def __repr__(self):
        return "<officework.app.sheet Table {} {}>".format(self.name, self.ref)

    # ── 大きな表は polars の物として(2026-09-04)。エージェントの道具・MCP と
    # 同じ名前で、セルで読まずに型・先頭・SQL で触る。実体は calc の ops ──

    def schema(self):
        """列の名前と型(``"number"`` / ``"text"``)と行の数。

            t = sheet.tables["売上"]
            t.schema()   # {"rows": 12345, "cols": [["品名", "text"], ["金額", "number"]]}
        """
        r = _call("table_schema", table=self.name)
        return {"rows": r.get("rows", 0), "cols": r.get("cols", [])}

    def head(self, n=5):
        """先頭 ``n`` 行(見出しつき。``n`` は 50 まで)。"""
        return _call("table_head", table=self.name, n=n).get("values", [])

    def query(self, sql, limit=200):
        """SQL で絞る・集計する。``FROM`` には表の名前を書きます。

            t.query("SELECT 品名, SUM(金額) AS 計 FROM 売上 GROUP BY 品名")
            # {"total": 3, "values": [["品名", "計"], ["鉛筆", "400"], ...]}

        ``values`` は見出しつきの小さな表(``limit`` 行まで)、``total`` は
        絞った後の全行数です。数万行の表でも返るのは答えの分だけです。
        """
        r = _call("table_query", table=self.name, sql=sql, limit=limit)
        return {"total": r.get("total", 0), "values": r.get("values", [])}

    def frame(self, sql=None, limit=200):
        """``query`` の答えを polars の DataFrame で(polars が入っていれば)。
        ``sql`` を省くと表の全部(``limit`` 行まで)。"""
        try:
            import polars as pl
        except ImportError as e:
            raise RuntimeError(
                "polars が入っていません。次で入ります:\n  pip install polars"
            ) from e

        r = self.query(sql or "SELECT * FROM {}".format(self.name), limit)
        rows = r["values"]
        if not rows:
            return pl.DataFrame()
        head, body = rows[0], rows[1:]
        return pl.DataFrame({h: [row[i] for row in body] for i, h in enumerate(head)})


class Picture:
    """シートに浮かぶ画像(読みの札)。anchor は留めたセル、大きさは px。"""

    __slots__ = ("anchor", "width", "height")

    def __init__(self, anchor, width, height):
        self.anchor = anchor
        self.width = width
        self.height = height

    def __repr__(self):
        return "<officework.app.sheet Picture {} {:.0f}×{:.0f}px>".format(
            self.anchor, self.width, self.height)


def _image_bytes(image):
    # path / bytes / matplotlib figure (anything with savefig) -> PNG/JPEG bytes
    if isinstance(image, bytes):
        return image
    if hasattr(image, "savefig"):  # matplotlib の figure
        import io as _io

        buf = _io.BytesIO()
        image.savefig(buf, format="png", bbox_inches="tight")
        return buf.getvalue()
    with open(image, "rb") as f:
        return f.read()


class _Pictures:
    """Sheet.pictures の返り。add で貼り、並びは読み(留めたセルと大きさ)。"""

    def __init__(self, sheet):
        self._sheet = sheet

    def _list(self):
        r = _call("pictures", sheet=self._sheet.name)
        return [Picture(a, w, h) for a, w, h in r["pictures"]]

    def add(self, image, anchor=None, width=None, height=None):
        """Paste a picture. image is a path, bytes, or a matplotlib figure.
        anchor is "E2" or a Range (A1 when omitted). width / height are in px
        (give only one and the aspect ratio is kept). Saving puts it in the
        xlsx as well."""
        data = _image_bytes(image)
        a1 = "A1"
        if anchor is not None:
            a1 = anchor._a1().split(":")[0] if isinstance(anchor, Range) else str(anchor)
        kw = {"sheet": self._sheet.name, "a1": a1, "data": data.hex()}
        if width is not None:
            kw["width_px"] = float(width)
        if height is not None:
            kw["height_px"] = float(height)
        r = _call("add_image", **kw)  # 片方だけなら向こうが縦横比を保つ
        return Picture(a1, r["width_px"], r["height_px"])

    def __len__(self):
        return len(self._list())

    def __iter__(self):
        return iter(self._list())

    def __getitem__(self, i):
        return self._list()[i]

    def __repr__(self):
        return "<officework.app.sheet Pictures {}>".format(len(self._list()))


class _FreezePanes:
    """Sheet.freeze_panes の返り(xlwings と同じ形)。

    freeze_at には**固定する範囲そのもの**を渡す — "B2" なら上2行と左2列、
    "1:1" なら上1行だけ、"A:A" なら左1列だけが固定される。
    """

    def __init__(self, sheet):
        self._sheet = sheet

    def freeze_at(self, frozen_range):
        if isinstance(frozen_range, Range):
            if frozen_range._sheet not in (None, self._sheet.name):
                raise OfficeworkError("別のシートの範囲です")
            a1 = frozen_range._a1()
        else:
            a1 = str(frozen_range).replace("$", "")
        last = a1.split(":")[-1]
        if last.isalpha():  # "A:A" — 列だけ
            rows, cols = 0, _parse_a1(last + "1")[1] + 1
        elif last.isdigit():  # "1:1" — 行だけ
            rows, cols = int(last), 0
        else:  # "B2" / "A1:B2" — 右下までの行と列
            r, c = _parse_a1(last)
            rows, cols = r + 1, c + 1
        _call("freeze", sheet=self._sheet.name, rows=rows, cols=cols)

    def unfreeze(self):
        _call("freeze", sheet=self._sheet.name, rows=0, cols=0)

    def __repr__(self):
        r = _call("freeze", sheet=self._sheet.name)
        return "<officework.app.sheet FreezePanes 行{} 列{}>".format(r["rows"], r["cols"])


class Sheet:
    def __init__(self, name):
        self.name = name

    def range(self, a1):
        return Range(a1, sheet=self.name)

    def __getitem__(self, a1):
        return self.range(a1)

    # ── xlwings 互換層 ──────────────────────────────────────────

    @property
    def book(self):
        return Book.attach()

    @property
    def index(self):
        # xlwings と同じ1起点
        return _call("book_info")["sheets"].index(self.name) + 1

    @property
    def cells(self):
        # 使っている所だけでなく、シートの全部のセル(xlwings と同じ定義)。
        # 読み書きするまでは参照の算術だけなので、大きさは害にならない
        return self.range("A1:XFD1048576")

    @property
    def used_range(self):
        # expand("table") が同じ役(台帳のとおり)
        return self.range("A1").expand("table")

    def clear(self):
        """シートの中身も書式も全部消す(結合はそのまま)。"""
        _call("clear", sheet=self.name)

    def clear_contents(self):
        """シートの値と式を全部消す(書式は据え置き)。"""
        _call("clear_contents", sheet=self.name)

    def clear_formats(self):
        """シートの書式を全部消す(値は残る)。"""
        _call("clear_formats", sheet=self.name)

    def autofit(self, axis="columns"):
        """シート全体を中身に合わせる(xlwings と同じ口)。"""
        self.used_range.autofit(axis)

    @property
    def tables(self):
        """このシートの表(テーブル)。名前で引ける。"""
        return {n: TableRef(n, r)
                for n, r in _call("sheet_tables", sheet=self.name)["tables"]}

    @property
    def names(self):
        """このシートに属する名前付き範囲。"""
        return [Name(n) for s, n, _ in _call("names")["names"] if s == self.name]

    @property
    def page_setup(self):
        """印刷の設定(紙のコード・向き・余白 mm・印刷範囲・タイトル行)。"""
        return PageSetup(_call("page_setup", sheet=self.name))

    def set_page_setup(self, paper=None, landscape=None, scale=None,
                       fit_to_w=None, fit_to_h=None, print_gridlines=None,
                       print_headings=None, margins_mm=None):
        """印刷の設定を書く。**渡した物だけ**変わる(2026-08-16)。

        - `paper`: 紙のコード(9 = A4、8 = A3。xlsx の paperSize)
        - `landscape`: 横向きなら True
        - `scale`: 印刷の倍率(10〜400%)。`fit_to_*` とは両立しない
        - `margins_mm`: (左, 右, 上, 下) の mm
        """
        kw = {"sheet": self.name}
        for k, v in (("paper", paper), ("landscape", landscape), ("scale", scale),
                     ("fit_to_w", fit_to_w), ("fit_to_h", fit_to_h),
                     ("print_gridlines", print_gridlines),
                     ("print_headings", print_headings)):
            if v is not None:
                kw[k] = v
        if margins_mm is not None:
            l, r, t, b = margins_mm
            kw.update(margin_l=l, margin_r=r, margin_t=t, margin_b=b)
        _call("set_page_setup", **kw)
        return self

    def insert_rows(self, at, count=1):
        """行を挿す(at は1起点の行番号)。**残った式の参照が付いて動く**。"""
        _call("insert_rows", at=str(at), count=count, sheet=self.name)

    def delete_rows(self, at, count=1):
        """行を抜く(1起点)。抜いた所を指していた式は #REF! になる。"""
        _call("delete_rows", at=str(at), count=count, sheet=self.name)

    def insert_cols(self, at, count=1):
        """列を挿す(at は "C" の形)。"""
        _call("insert_cols", at=str(at), count=count, sheet=self.name)

    def delete_cols(self, at, count=1):
        """列を抜く(at は "C" の形)。"""
        _call("delete_cols", at=str(at), count=count, sheet=self.name)

    def activate(self):
        """画面のシートをこのシートに切り替える。"""
        _call("activate_sheet", sheet=self.name)

    @property
    def freeze_panes(self):
        """ウィンドウ枠の固定(xlwings と同じ形)。
        freeze_at("B2") で上2行・左2列、freeze_at("1:1") で上1行、
        unfreeze() で解除。保存で xlsx にも載る。"""
        return _FreezePanes(self)

    @property
    def visible(self):
        return _call("sheet_visible", sheet=self.name)["visible"]

    @visible.setter
    def visible(self, value):
        # 隠す作法はアプリの「非表示」と同じ — 最後の見えている1枚は断られる
        _call("sheet_visible", sheet=self.name, value=bool(value))

    def copy(self, name=None):
        """シートを複製する(アプリの「コピーを作成」と同じ作法 — 写しは
        自分の右隣に入り、画面はそこへ移る。名前は省略で「名前 (2)」)。
        返りは写しのシート。undo の束は消える(アプリの複製と同じ)。"""
        kw = {"sheet": self.name}
        if name is not None:
            kw["new_name"] = name
        return Sheet(_call("copy_sheet", **kw)["name"])

    def delete(self):
        """シートを削除する(最後の1枚は断られる。元に戻せない操作)。"""
        _call("delete_sheet", sheet=self.name)

    def select(self):
        # xlwings では activate と実質同じ(アプリは1つ)
        self.activate()

    def to_pdf(self, path):
        """Save this sheet as a PDF (following the form's print settings). It
        returns where it was saved. The settings that took effect are put in the
        reply's note, in the same wording as the app's status bar."""
        _call("to_pdf", path=os.path.abspath(path), sheet=self.name)
        return os.path.abspath(path)

    def print_out(self, printer=None, copies=1):
        """Print this sheet on a printer of the operating system (CUPS on Linux and macOS,
        the print spooler on Windows), with the pages of ``to_pdf``. ``printer=None`` is the system default printer.
        It returns what the spooler answers."""
        return _print_call(sheet=self.name, printer=printer, copies=copies)

    def load(self, convert=None, index=True, header=True):
        """使っている範囲を DataFrame に。**polars を第一に**
        (polars が無ければ pandas)。convert で選べる。"""
        rng = self.used_range
        return _grid_to_frame(rng._get(), convert or _default_frame(),
                              index=index, header=header)

    @property
    def pictures(self):
        """The pictures on the sheet (the role of xlwings' pictures).
        `pictures.add(図, anchor="E2")`, where the picture can be a path, bytes,
        or a **matplotlib figure** (the same as xlwings)."""
        return _Pictures(self)

    def __repr__(self):
        return "<officework.app.sheet Sheet {}>".format(self.name)


class _Sheets:
    def __getitem__(self, key):
        info = _call("book_info")
        names = info["sheets"]
        if isinstance(key, int):
            return Sheet(names[key])
        if key in names:
            return Sheet(key)
        raise OfficeworkError("シート「{}」がありません".format(key))

    @property
    def active(self):
        info = _call("book_info")
        return Sheet(info["sheets"][info["active"]])

    def __iter__(self):
        return (Sheet(n) for n in _call("book_info")["sheets"])

    def __len__(self):
        return len(_call("book_info")["sheets"])


class Book:
    """ブック。**Python が主で、calc は従**(発注者 2026-08-15)。

        wb = xw.Book()              # calc が起ち上がり、画面が出る
        wb = xw.Book("台帳.xlsx")   # そのファイルを開いた calc が出る

    calc が動いていなければ**こちらが起こす**。openpyxl は画面を持たず、
    xlwings は Excel(と Windows)が要った — officework は自前の画面を
    持っているので、Python から呼べば画面が出て、そこを操れる。

    既に動いている aiseed office に付きたいときは `Book.attach()`。
    起こしたくないときは `xw.Book(launch=False)`。
    """

    def __init__(self, path=None, launch=True, allow_damaged=False):
        if launch:
            _launch(_target_app(), path)      # 動いていれば何もしない
        if path is not None:
            info = _call("book_info")
            if info.get("path") != os.path.abspath(path):
                _call("open", path=os.path.abspath(path))
                info = _call("book_info")
            # A file with a damaged part: the app shows what can be read and does not
            # write over the file. The program has to say that it takes a part of it
            if info.get("damaged") and not allow_damaged:
                raise OSError(
                    "{}: 壊れた部品があります: {}。読める所だけを使うときは allow_damaged=True を渡します".format(
                        path, ", ".join(info["damaged"])))
        elif not launch:
            _call("new")
        else:
            # 起こしたばかりなら空のブックが出ている。既に動いていて中身が
            # あるときだけ、新しいブックにする(打ちかけを黙って消さない)
            if _call("book_info").get("path") or _call("ui_state").get("dirty"):
                _call("new")
        self.sheets = _Sheets()

    @staticmethod
    def attach():
        """新規も開くもせず、いま aiseed office に出ているブックにそのまま付く。"""
        b = Book.__new__(Book)
        _call("ping")
        b.sheets = _Sheets()
        return b

    @staticmethod
    def caller():
        """呼び出し元のブック。calc が plugins の手続きを走らせているときも、
        Jupyter から触っているときも、**動いている calc のブック**を返す
        (officework には Excel のアドイン機構のような境目が無いので
        attach() と同じもの)。xlwings の書き方をそのまま持ち込めるように残す。"""
        return Book.attach()

    @property
    def name(self):
        p = _call("book_info").get("path")
        return os.path.basename(p) if p else "ブック1"

    @property
    def read_only_recommended(self):
        """開いた人に「見るだけ」を勧める旗。**鍵ではありません** — 直せます。"""
        return bool(_call("book_info").get("read_only_rec"))

    @read_only_recommended.setter
    def read_only_recommended(self, v):
        _call("read_only_rec", on=bool(v))

    @property
    def fullname(self):
        return _call("book_info").get("path")

    # ── xlwings 互換層 ──────────────────────────────────────────

    @property
    def sheet_names(self):
        return list(_call("book_info")["sheets"])

    @property
    def app(self):
        # App クラスは作らない(アプリは1つ、ブックも1つ — 選ぶ道具が要らない)。
        # wb.app.books のような書き方だけ通るように、小さな取っ手を返す
        return _app

    @property
    def selection(self):
        """いま画面で選んでいる範囲。「選んで、Jupyter で加工」の入り方。"""
        r = _call("selection")
        return Range(r["a1"], sheet=r["sheet"])

    @property
    def names(self):
        """名前付き範囲(xlwings の Names の役)。
        wb.names.add("単価", "=Sheet1!$A$1")・wb.names["単価"].refers_to。"""
        return _Names()

    def load(self, convert=None, index=True, header=True):
        """いま選んでいる範囲を DataFrame に(1マスだけなら表に広げる)。
        **polars を第一に**(polars が無ければ pandas)。"""
        rng = self.selection
        if rng.shape == (1, 1):
            rng = rng.expand("table")
        return _grid_to_frame(rng._get(), convert or _default_frame(),
                              index=index, header=header)

    @property
    def format(self):
        """The name of the format the open workbook uses (``:書式:`` of a ``.sheet.adoc``),
        or None when it names none (it then uses the ``標準`` of its folder). Assign a
        name to change it, like choosing it on File > Format: the look of the file
        ``書式/<name>.tmpl.adoc`` of the folder is put on the workbook, as one step of Undo.
        None or ``"標準"`` takes the name away. Only a workbook saved as ``.sheet.adoc``
        has a format (an ``xlsx`` keeps its look in the file)::

            wb = xw.Book.attach()
            wb.format = "月次"
        """
        return _call("format").get("format")

    @format.setter
    def format(self, name):
        _call("set_format", name="" if name is None else str(name))

    @property
    def format_file(self):
        """The path of the file the format is read from, or None when the folder has none."""
        return _call("format").get("file")

    def formats(self):
        """The formats of the folder of the workbook (``書式/*.tmpl.adoc``), ``"標準"`` first."""
        return list(_call("formats")["formats"])

    def copy_format(self, new_name):
        """Copies the format in use to ``書式/<new_name>.tmpl.adoc`` of the folder and returns
        the file. A name that exists is refused. The workbook keeps its format: assign
        ``wb.format = new_name`` to use the copy."""
        return _call("copy_format", name=str(new_name))["file"]

    def save(self, path=None, overwrite=False):
        """Save the workbook where it is, or to ``path``. When another program changed the
        file since the app read it, nothing is written and an error tells so;
        ``overwrite=True`` writes over it."""
        args = {} if path is None else {"path": os.path.abspath(path)}
        if overwrite:
            args["overwrite"] = True
        _call("save", **args)

    def close(self):
        """ブックを閉じる(未保存の変更があれば断る)。
        アプリは常にブックを1つ持つ造りなので、閉じると**新しい空のブック**に
        戻る — 窓は閉じない(起動も終了も人の物)。"""
        _call("close")

    def to_pdf(self, path=None, include=None, exclude=None):
        """ブック全体を1つの PDF に(xlwings と同じ口)。

        **頁番号(&P)と総頁(&N)はブック通し** — Excel がブック全体を
        刷るときと同じ数え方。紙・向き・余白・印刷範囲はシートごとに効く
        (1冊に A4 縦と横が混ざってよい)。隠したシートは刷らない。
        include / exclude(シートの選り分け)は持たない — 要るなら
        Sheet.to_pdf を並べるか、隠してから刷る。"""
        if include is not None or exclude is not None:
            raise NotImplementedError(
                "シートの選り分け(include / exclude)は持たない。"
                "隠したシートは刷らないので、visible で選ぶ(台帳)"
            )
        if path is None:
            p = self.fullname
            path = (os.path.splitext(p)[0] if p else "ブック1") + ".pdf"
        _call("to_pdf", path=os.path.abspath(path), whole=True)
        return os.path.abspath(path)

    def print_out(self, printer=None, copies=1):
        """Print the whole book on a printer of the operating system (CUPS on Linux
        and macOS, the print spooler on Windows). The pages are those of ``to_pdf``. ``printer`` is a name the system knows
        (``None`` is the system default printer); ``copies`` is 1 or more. It returns what
        the spooler answers, and raises with the spooler's message when the job is refused."""
        return _print_call(whole=True, printer=printer, copies=copies)

    def __repr__(self):
        return "<officework.app.sheet Book {}>".format(self.name)


class _Books:
    @property
    def active(self):
        return Book.attach()

    def open(self, path):
        return Book(path)

    def add(self):
        return Book()


books = _Books()


class Name:
    """名前付き範囲の1件(xlwings の Name の役)。refers_to は "=シート!$A$1"。"""

    __slots__ = ("name",)

    def __init__(self, name):
        self.name = name

    @property
    def refers_to(self):
        for sheet, n, ref in _call("names")["names"]:
            if n == self.name:
                def abs1(cell):
                    # "A1" → "$A$1"(xlwings と同じ絶対参照の形)
                    i = 0
                    while i < len(cell) and cell[i].isalpha():
                        i += 1
                    return "$" + cell[:i] + "$" + cell[i:]
                return "={}!{}".format(
                    sheet, ":".join(abs1(p) for p in ref.split(":")))
        raise OfficeworkError("名前「{}」がありません".format(self.name))

    @refers_to.setter
    def refers_to(self, v):
        sheet, a1 = _parse_refers(v)
        kw = {"name": self.name, "a1": a1}
        if sheet:
            kw["sheet"] = sheet
        _call("define_name", **kw)

    def delete(self):
        _call("delete_name", name=self.name)

    def __repr__(self):
        return "<officework.app.sheet Name {}>".format(self.name)


def _parse_refers(v):
    # "=Sheet!$A$1:$B$2" / "Sheet!A1" / "A1" → (シート名か None, "A1:B2")
    s = str(v).lstrip("=").replace("$", "")
    if "!" in s:
        sheet, ref = s.rsplit("!", 1)
        return sheet.strip("'"), ref
    return None, s


class _Names:
    """Book.names の返り(xlwings の Names の役)。"""

    def add(self, name, refers_to):
        sheet, a1 = _parse_refers(refers_to)
        kw = {"name": name, "a1": a1}
        if sheet:
            kw["sheet"] = sheet
        _call("define_name", **kw)
        return Name(name)

    def _list(self):
        return [n for _, n, _ in _call("names")["names"]]

    def __getitem__(self, key):
        names = self._list()
        if isinstance(key, int):
            return Name(names[key])
        if key in names:
            return Name(key)
        raise OfficeworkError("名前「{}」がありません".format(key))

    def __contains__(self, key):
        return key in self._list()

    def __iter__(self):
        return (Name(n) for n in self._list())

    def __len__(self):
        return len(self._list())

    def __repr__(self):
        return "<officework.app.sheet Names {}>".format(self._list())


class _App:
    """Book.app の返り。App クラスは作らない(台帳)ので、名前は出さない。"""

    _status_bar = None

    @property
    def books(self):
        return books

    def calculate(self):
        """全再計算(xlwings の App.calculate)。"""
        _call("calculate")

    @property
    def version(self):
        return _call("ping").get("version", "")

    @property
    def selection(self):
        return Book.attach().selection

    @property
    def status_bar(self):
        # The app's status bar cannot be read back, so we remember the last text
        # we sent and return that.
        return self._status_bar

    @status_bar.setter
    def status_bar(self, text):
        _call("status", text=str(text))
        self._status_bar = str(text)

    def __repr__(self):
        return "<officework.app.sheet app>"


_app = _App()


def load(convert=None, index=True, header=True):
    """いま選んでいる範囲を DataFrame に(xlwings の xw.load と同じ入り方)。"""
    return Book.attach().load(convert=convert, index=index, header=header)


def selection():
    """**いま画面で選んでいる範囲。**

    VBA の `Selection` に当たる入り口です(2026-08-20 発注者)。前は
    `Book.attach().selection` と書くしかなく、マクロを書く人には遠すぎました。

        from officework.app import sheet as xw

        for cell in xw.selection():
            cell.offset(0, 1).value = "済"
    """
    return Book.attach().selection


def ping():
    """calc が応じるかの確かめ。"""
    return _call("ping")


def press(button):
    """**リボンのボタンを id で押します。**(2026-09-09 発注者「マクロで使えるので、
    製品版にも組み込んで」)

    id はリボンの各ボタンの名前(`bold`・`align-center`・`instable` など。
    docs の commands の一覧と同じ)です。前に出ているタブが文書なら文書の、表なら
    表のボタンが効きます。`escape` を渡すと Esc と同じで、開いた一覧や小窓を閉じます。

        from officework.app import sheet as xw

        xw.press("bold")        # 選んでいる範囲を太字に
        xw.press("escape")      # 開いた物を閉じる

    押せない id(灰色のボタン・知らない名前)は断られます(OfficeworkError)。
    """
    return _call("press", id=str(button))


def _wait_keys():
    """Waits until the app has sent the queued keystrokes (it does so within 30 ms)."""
    import time

    for _ in range(100):
        if not _call("ui_state").get("keys_pending"):
            return
        time.sleep(0.03)


def keys(keystrokes):
    """**Send keystrokes to the sheet as the keyboard does**, for example
    `xw.keys("f2 end shift-enter")`. The names are separated by spaces: letters
    and digits ("a"), "enter", "tab", "escape", "backspace", "f2", the arrow
    keys ("left", "ctrl-left"), with the prefixes "ctrl-", "shift-" and "alt-".
    A space is "space"."""
    r = _call("keys", keys=str(keystrokes))
    _wait_keys()
    return r


def type_text(text):
    """**Type text into the sheet as the keyboard does**, one key per character.
    A newline is Enter and a tab is Tab."""
    r = _call("type", text=str(text))
    _wait_keys()
    return r


def ui_state():
    """**What is open on screen right now.** The text of the status bar, and the
    names of the open menus, dialogs and panels. It is meant for checking what
    happened after a `press` (used by the check tool tools/ribbon_press.py)."""
    return _call("ui_state")
