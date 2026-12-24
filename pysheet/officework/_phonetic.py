"""The phonetic guide (furigana) of cells, for ``officework.sheet`` and ``officework.app.sheet``.

    c = ws["A1"]                       # officework.sheet (openpyxl's shape)
    c.set_phonetic(show=True)          # the reading of the dictionary, shown
    c.phonetic.text                    # "ニホンゴ"
    c.phonetic.character_type = "hiragana"
    c.phonetic.font.size = 8

    r = xw.Range("A1:A3")              # officework.app.sheet (xlwings' shape)
    r.phonetic.visible = False

The names follow Excel's VBA: ``Range.Phonetic`` (``Text``, ``Visible``, ``CharacterType``,
``Alignment``, ``Font``) and ``Range.SetPhonetic``. Both modules use this one class; each gives it
a backend that reads and changes the cells.
"""

CHARACTER_TYPES = ("hiragana", "katakana", "katakana_half", "no_conversion")
ALIGNMENTS = ("no_control", "left", "center", "distributed")


def _hex_of(v):
    if v is None:
        return None
    if isinstance(v, str):
        return v.lstrip("#").upper()[-6:]
    r, g, b = v[:3]
    return "{:02X}{:02X}{:02X}".format(int(r), int(g), int(b))


def _tuple_of(h):
    return (int(h[0:2], 16), int(h[2:4], 16), int(h[4:6], 16)) if h else None


class PhoneticFont:
    """The font of the guide. A part that was never set follows the text of the cell (``None``).

    ``font.size = 8`` changes the size only. ``font.reset()`` makes the whole font follow the
    text again."""

    __slots__ = ("_ph",)

    def __init__(self, ph):
        self._ph = ph

    @property
    def name(self):
        return self._ph._first("font_name")

    @name.setter
    def name(self, v):
        self._ph._change(font_name=None if v is None else str(v))

    @property
    def size(self):
        return self._ph._first("font_size")

    @size.setter
    def size(self, v):
        self._ph._change(font_size=None if v is None else float(v))

    @property
    def bold(self):
        return bool(self._ph._first("font_bold"))

    @bold.setter
    def bold(self, v):
        self._ph._change(font_bold=bool(v))

    @property
    def italic(self):
        return bool(self._ph._first("font_italic"))

    @italic.setter
    def italic(self, v):
        self._ph._change(font_italic=bool(v))

    @property
    def color(self):
        """``(r, g, b)``, or ``None``. Set it with a tuple or ``"RRGGBB"``."""
        return _tuple_of(self._ph._first("font_color"))

    @color.setter
    def color(self, v):
        self._ph._change(font_color=_hex_of(v))

    def reset(self):
        self._ph._change(font_default=True)

    def __repr__(self):
        return "<PhoneticFont name={!r} size={!r} bold={} italic={} color={!r}>".format(
            self.name, self.size, self.bold, self.italic, self.color
        )


class Phonetic:
    """The phonetic guide of a cell or a range.

    On one cell a property gives its value. On a range it gives a list of rows (``None`` for a
    cell without text), like ``Range.value`` does for a range of several cells. A setter changes
    every cell of the range that holds text; ``text`` may also be a list of rows."""

    __slots__ = ("_b",)

    def __init__(self, backend):
        self._b = backend

    def _states(self):
        return self._b.states()

    def _first(self, key):
        for row in self._states():
            for st in row:
                if st is not None:
                    return st[key]
        return None

    def _grid(self, key):
        g = [[None if st is None else st[key] for st in row] for row in self._states()]
        if len(g) == 1 and len(g[0]) == 1:
            return g[0][0]
        if len(g) == 1:
            return g[0]
        if all(len(r) == 1 for r in g):
            return [r[0] for r in g]
        return g

    def _change(self, **kw):
        self._b.change(**kw)

    @property
    def text(self):
        """The reading, as it is kept (katakana when the dictionary made it). ``None`` when the cell has none."""
        return self._grid("reading")

    @text.setter
    def text(self, v):
        if isinstance(v, (list, tuple)):
            rows = [list(r) if isinstance(r, (list, tuple)) else [r] for r in v]
            if v and not isinstance(v[0], (list, tuple)):
                # A flat list: a row for a one-row range, a column otherwise
                h, w = self._b.shape()
                rows = [list(v)] if h == 1 else [[x] for x in v]
            self._b.change_grid([[None if x is None else str(x) for x in r] for r in rows])
        else:
            self._change(reading=None if v is None else str(v))

    @property
    def visible(self):
        """Whether the cell shows its guide. ``True`` needs a reading: set ``text`` or call ``set_phonetic()`` first."""
        return self._grid("visible")

    @visible.setter
    def visible(self, v):
        self._change(visible=bool(v))

    @property
    def character_type(self):
        """``"hiragana"``, ``"katakana"``, ``"katakana_half"`` or ``"no_conversion"``."""
        return self._grid("kind")

    @character_type.setter
    def character_type(self, v):
        if v not in CHARACTER_TYPES:
            raise ValueError("character_type must be one of {}".format(", ".join(CHARACTER_TYPES)))
        self._change(kind=v)

    @property
    def alignment(self):
        """``"no_control"`` (Excel's General), ``"left"``, ``"center"`` or ``"distributed"``."""
        return self._grid("align")

    @alignment.setter
    def alignment(self, v):
        if v == "general":
            v = "no_control"
        if v not in ALIGNMENTS:
            raise ValueError("alignment must be one of {}".format(", ".join(ALIGNMENTS)))
        self._change(align=v)

    @property
    def font(self):
        return PhoneticFont(self)

    def __repr__(self):
        return "<Phonetic {!r}>".format(self._grid("reading"))
