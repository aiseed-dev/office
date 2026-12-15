"""`ws.conditional_formatting`: add rules to a sheet.

openpyxl keeps the rules in a dictionary that a program can read back. Here a
rule goes straight into the engine's sheet, which has no way to give it back as
an openpyxl `Rule`; reading the list raises an error that says so.
"""
import re

from ...sheet import _rgb_of
from .rule import Rule

_SYMBOL = {"greaterThan": ">", "greaterThanOrEqual": ">=", "lessThan": "<",
           "lessThanOrEqual": "<=", "equal": "=", "notEqual": "<>"}


class ConditionalFormatting:
    """The cells a group of rules applies to (`sqref`)."""

    def __init__(self, sqref=(), pivot=None, cfRule=(), extLst=None):
        self.sqref = str(sqref)
        self.cells = self.sqref
        self.pivot = pivot
        self.cfRule = list(cfRule)
        self.rules = self.cfRule

    def __repr__(self):
        return f"<ConditionalFormatting {self.sqref}>"


class ConditionalFormattingList:
    """`ws.conditional_formatting`."""

    def __init__(self, sheet=None):
        self._ws = sheet

    def add(self, range_string, cfRule):  # noqa: N803
        """Add a rule such as ColorScaleRule, FormulaRule or CellIsRule to the cells."""
        if not isinstance(cfRule, Rule):
            raise ValueError("Only instances of openpyxl.formatting.rule.Rule may be added")
        sqref = getattr(range_string, "sqref", range_string)
        for area in str(sqref).split():
            _apply(self._ws._s, area.replace("$", ""), cfRule)

    def __iter__(self):
        raise NotImplementedError(
            "the rules already in a sheet cannot be read back as openpyxl Rule objects")

    __len__ = __iter__


def _look(dxf):
    """The colour and decoration keywords of the engine for a rule's `dxf`."""
    if dxf is None:
        return {}
    for part in ("numFmt", "alignment", "protection"):
        if getattr(dxf, part, None) is not None:
            raise NotImplementedError(f"dxf.{part} of a conditional format is not in the engine")
    border = dxf.border
    if border is not None and any(getattr(getattr(border, s, None), "style", None)
                                  for s in ("left", "right", "top", "bottom")):
        raise NotImplementedError("a border in a conditional format is not in the engine")
    out = {}
    font = dxf.font
    if font is not None:
        if getattr(font, "color", None) is not None:
            out["color"] = _rgb_of(font.color)
        for key in ("bold", "italic", "strike"):
            if getattr(font, key, None) is not None:
                out[key] = bool(getattr(font, key))
        u = getattr(font, "underline", None)
        if u is not None:
            out["underline"] = u not in ("none", False)
    fill = dxf.fill
    if fill is not None:
        # In a dxf the colour of a solid fill is bgColor; fgColor counts when bgColor is unset
        rgbs = [_rgb_of(c) for c in (getattr(fill, "bgColor", None), getattr(fill, "fgColor", None))
                if c is not None]
        coloured = [r for r in rgbs if r != "000000"]
        out["fill"] = (coloured or rgbs or [None])[0]
    return out


def _vos(cfvo):
    return [(o.type, "" if o.val is None else _num(o.val)) for o in cfvo]


def _num(v):
    if isinstance(v, float) and v == int(v):
        return str(int(v))
    return str(v)


def _formulas(rule):
    f = rule.formula
    if f is None:
        return []
    if isinstance(f, str):
        f = [f]
    return [str(x).strip().lstrip("=") for x in f]


def _top_left(area):
    m = re.match(r"\$?([A-Z]+)\$?(\d+)", area)
    return m.group(1) + m.group(2)


def _is_number(text):
    try:
        float(text)
        return True
    except ValueError:
        return False


def _apply(raw, area, rule):
    t = rule.type
    look = _look(rule.dxf)
    f = _formulas(rule)
    if t == "cellIs":
        op = rule.operator
        if op in ("between", "notBetween") and len(f) == 2 and all(map(_is_number, f)):
            raw.conditional_formatting_cellis(area, op, f[0], f[1], **look)
        elif op in _SYMBOL and len(f) == 1 and _is_number(f[0]):
            raw.conditional_formatting_cellis(area, op, f[0], **look)
        else:
            # The engine compares with numbers only; any other operand becomes the formula Excel means
            tl = _top_left(area)
            if op == "between":
                expr = f"AND({tl}>={f[0]},{tl}<={f[1]})"
            elif op == "notBetween":
                expr = f"OR({tl}<{f[0]},{tl}>{f[1]})"
            elif op in _SYMBOL and len(f) == 1:
                expr = f"{tl}{_SYMBOL[op]}{f[0]}"
            else:
                raise ValueError(f"cellIs rule with operator {op!r} and formula {rule.formula!r}")
            raw.conditional_formatting_formula(area, expr, **look)
    elif t == "expression":
        if len(f) != 1:
            raise ValueError("an expression rule takes one formula")
        raw.conditional_formatting_formula(area, f[0], **look)
    elif t == "colorScale":
        cs = rule.colorScale
        cols = [_rgb_of(c) for c in cs.color]
        if len(cols) not in (2, 3) or len(cs.cfvo) != len(cols):
            raise ValueError("a colour scale has two or three points and as many colours")
        kw = dict(start=cols[0], end=cols[-1], mid=cols[1] if len(cols) == 3 else None)
        raw.conditional_formatting_colorscale(area, vos=_vos(cs.cfvo), **kw)
    elif t == "dataBar":
        db = rule.dataBar
        kw = {}
        if db.color is not None:
            kw["color"] = _rgb_of(db.color)
        if len(db.cfvo) != 2:
            raise ValueError("a data bar has two points")
        raw.conditional_formatting_databar(
            area, vos=_vos(db.cfvo), show_value=db.showValue is not False,
            min_length=db.minLength, max_length=db.maxLength, **kw)
    elif t == "iconSet":
        ic = rule.iconSet
        raw.conditional_formatting_iconset(
            area, ic.iconSet or "3TrafficLights1", vos=_vos(ic.cfvo) or None,
            show_value=ic.showValue is not False, reverse=bool(ic.reverse))
    elif t == "top10":
        raw.conditional_formatting_top(
            area, int(rule.rank or 10), bottom=bool(rule.bottom),
            percent=bool(rule.percent), **look)
    elif t == "aboveAverage":
        raw.conditional_formatting_average(
            area, below=rule.aboveAverage is False, equal=bool(rule.equalAverage),
            std_dev=int(rule.stdDev or 0), **look)
    elif t in ("duplicateValues", "uniqueValues"):
        raw.conditional_formatting_duplicates(area, unique=t == "uniqueValues", **look)
    elif t == "containsText":
        raw.conditional_formatting_text(area, rule.text or "", **look)
    else:
        raise NotImplementedError(f"conditional format of type {t!r} is not in the engine")
