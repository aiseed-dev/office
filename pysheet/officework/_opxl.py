"""The parts of openpyxl's worksheet API that are views onto engine settings.

`ws.page_setup`, `ws.page_margins`, `ws.print_options`, `ws.sheet_properties`,
`ws.defined_names` and `ws.conditional_formatting` have the names and the
attributes of openpyxl 3.1. They hold no data of their own: every read and
write goes to the sheet of the engine, which is also what the app prints from.
The classes of the rules (`CellIsRule` and the others) are in
`officework.openpyxl.formatting.rule`.
"""

# openpyxl's own default margins (PageMargins in openpyxl/worksheet/page.py), in
# inches: left, right, top, bottom, header, footer. ECMA-376 18.3.1.62 gives the
# attributes no default, so a program that never sets margins gets these from
# `officework.openpyxl.Workbook()`, the bytes openpyxl itself writes.
OPENPYXL_MARGINS = (0.75, 0.75, 1.0, 1.0, 0.5, 0.5)

_MM = 25.4

import weakref

# fitToWidth and fitToHeight that wait for fitToPage, per workbook and sheet title
_PENDING = weakref.WeakKeyDictionary()


def _pending_for(sheet):
    return _PENDING.setdefault(sheet._book, {}).setdefault(sheet.title, {})


def apply_openpyxl_margins(raw_sheet):
    """Give an engine sheet openpyxl's default margins when it has none of its own."""
    if raw_sheet.margins_mm is None:
        left, right, top, bottom, header, footer = OPENPYXL_MARGINS
        raw_sheet.margins_mm = (left * _MM, right * _MM, top * _MM, bottom * _MM)
        raw_sheet.hf_margins_mm = (header * _MM, footer * _MM)


def apply_openpyxl_row_height(raw_sheet):
    """Give an engine sheet openpyxl's default row height (15 pt, sheetFormatPr
    defaultRowHeight, written as a hint without customHeight) when it has none of its own."""
    if raw_sheet.default_row_height is None:
        raw_sheet.default_row_height = 15.0
        # openpyxl writes no customHeight, so Excel sizes the rows from the font
        raw_sheet.default_row_auto = True


class PageSetup:
    """`ws.page_setup`: orientation, paperSize, scale, fitToWidth, fitToHeight.

    openpyxl keeps `fitToWidth` and `fitToHeight` without acting on them until
    `ws.sheet_properties.pageSetUpPr.fitToPage` is True. The engine has one
    switch, so the two numbers wait here (on the workbook) until then.
    """

    def __init__(self, sheet):
        object.__setattr__(self, "_ws", sheet)

    # -- the values that map one to one ------------------------------------
    @property
    def orientation(self):
        return self._ws._s.orientation

    @orientation.setter
    def orientation(self, value):
        self._ws._s.orientation = "portrait" if value is None else str(value)

    @property
    def paperSize(self):  # noqa: N802  openpyxl's name
        return self._ws._s.paper_size

    @paperSize.setter
    def paperSize(self, value):  # noqa: N802
        self._ws._s.paper_size = None if value is None else int(value)

    @property
    def scale(self):
        return self._ws._s.print_scale

    @scale.setter
    def scale(self, value):
        self._ws._s.print_scale = None if value is None else int(value)

    # -- fit to pages -------------------------------------------------------
    def _pending(self):
        return _pending_for(self._ws)

    def _fit(self, index):
        eng = self._ws._s.fit_to
        if eng[index] is not None:
            return eng[index]
        return self._pending().get(index)

    def _set_fit(self, index, value):
        value = None if value is None else int(value)
        self._pending()[index] = value
        eng = list(self._ws._s.fit_to)
        if eng[0] is not None or eng[1] is not None:  # fit to page is on
            eng[index] = value if value is not None else 1
            self._ws._s.fit_to = tuple(eng)

    @property
    def fitToWidth(self):  # noqa: N802
        return self._fit(0)

    @fitToWidth.setter
    def fitToWidth(self, value):  # noqa: N802
        self._set_fit(0, value)

    @property
    def fitToHeight(self):  # noqa: N802
        return self._fit(1)

    @fitToHeight.setter
    def fitToHeight(self, value):  # noqa: N802
        self._set_fit(1, value)

    def __setattr__(self, name, value):
        if name in ("firstPageNumber", "useFirstPageNumber", "copies", "draft"):
            raise NotImplementedError(f"page_setup.{name} is not in the engine")
        if not hasattr(type(self), name):
            raise AttributeError(f"PageSetup has no attribute {name!r}")
        object.__setattr__(self, name, value)

    def __repr__(self):
        return (f"<PageSetup orientation={self.orientation!r} paperSize={self.paperSize!r} "
                f"scale={self.scale!r} fitToWidth={self.fitToWidth!r} "
                f"fitToHeight={self.fitToHeight!r}>")


class PageMargins:
    """`ws.page_margins`: left, right, top, bottom, header, footer in inches."""

    _NAMES = ("left", "right", "top", "bottom", "header", "footer")

    def __init__(self, sheet):
        object.__setattr__(self, "_ws", sheet)

    def _all(self):
        """The six values in inches; the margin the writer uses when the sheet has none."""
        raw = self._ws._s
        mm = raw.margins_mm
        if mm is None:
            mm = (20.0, 20.0, 20.0, 20.0)  # what the xlsx writer puts in (write.rs)
        hf = raw.hf_margins_mm or (0.3 * _MM, 0.3 * _MM)
        return [v / _MM for v in (*mm, *hf)]

    def _set(self, index, value):
        vals = self._all()
        vals[index] = float(value)
        mm = [v * _MM for v in vals]
        raw = self._ws._s
        raw.margins_mm = tuple(mm[:4])
        raw.hf_margins_mm = tuple(mm[4:])

    def __getattr__(self, name):
        if name in self._NAMES:
            return round(self._all()[self._NAMES.index(name)], 5)
        raise AttributeError(name)

    def __setattr__(self, name, value):
        if name not in self._NAMES:
            raise AttributeError(f"PageMargins has no attribute {name!r}")
        self._set(self._NAMES.index(name), value)

    def __repr__(self):
        return "<PageMargins " + " ".join(f"{n}={getattr(self, n)}" for n in self._NAMES) + ">"


class PrintOptions:
    """`ws.print_options`: horizontalCentered, verticalCentered, gridLines, headings."""

    _MAP = {
        "horizontalCentered": "print_h_centered",
        "verticalCentered": "print_v_centered",
        "gridLines": "print_gridlines",
        "headings": "print_headings",
    }

    def __init__(self, sheet):
        object.__setattr__(self, "_ws", sheet)

    def __getattr__(self, name):
        if name in self._MAP:
            return bool(getattr(self._ws._s, self._MAP[name]))
        if name == "gridLinesSet":
            return True
        raise AttributeError(name)

    def __setattr__(self, name, value):
        if name not in self._MAP:
            raise AttributeError(f"PrintOptions has no attribute {name!r}")
        setattr(self._ws._s, self._MAP[name], bool(value))

    def __repr__(self):
        return "<PrintOptions " + " ".join(f"{n}={getattr(self, n)}" for n in self._MAP) + ">"


class _PageSetupProperties:
    """`ws.sheet_properties.pageSetUpPr`: fitToPage (and autoPageBreaks, kept as written)."""

    def __init__(self, sheet):
        object.__setattr__(self, "_ws", sheet)

    @property
    def fitToPage(self):  # noqa: N802
        eng = self._ws._s.fit_to
        return eng[0] is not None or eng[1] is not None

    @fitToPage.setter
    def fitToPage(self, value):  # noqa: N802
        raw = self._ws._s
        if value:
            pend = _pending_for(self._ws)
            w, h = pend.get(0), pend.get(1)
            cur = raw.fit_to
            raw.fit_to = (w if w is not None else (cur[0] if cur[0] is not None else 1),
                          h if h is not None else (cur[1] if cur[1] is not None else 1))
        else:
            cur = raw.fit_to
            pend = _pending_for(self._ws)
            for i in (0, 1):
                if cur[i] is not None:
                    pend[i] = cur[i]
            raw.fit_to = (None, None)

    def __setattr__(self, name, value):
        if name == "autoPageBreaks":
            return  # the engine always breaks pages by itself
        if not hasattr(type(self), name):
            raise AttributeError(f"PageSetupProperties has no attribute {name!r}")
        object.__setattr__(self, name, value)


class SheetProperties:
    """`ws.sheet_properties`: pageSetUpPr and tabColor."""

    def __init__(self, sheet):
        object.__setattr__(self, "_ws", sheet)

    @property
    def pageSetUpPr(self):  # noqa: N802
        return _PageSetupProperties(self._ws)

    @pageSetUpPr.setter
    def pageSetUpPr(self, value):  # noqa: N802
        _PageSetupProperties(self._ws).fitToPage = bool(getattr(value, "fitToPage", False))

    @property
    def tabColor(self):  # noqa: N802
        return self._ws._s.tab_color

    @tabColor.setter
    def tabColor(self, value):  # noqa: N802
        rgb = getattr(value, "rgb", value)
        self._ws._s.tab_color = None if rgb is None else str(rgb)[-6:].upper()

    def __setattr__(self, name, value):
        if not hasattr(type(self), name):
            raise NotImplementedError(f"sheet_properties.{name} is not in the engine")
        object.__setattr__(self, name, value)


class SheetDefinedNames:
    """`ws.defined_names`: the names that only this sheet can use (localSheetId).

    The engine keeps a name with the sheet it points at, so a sheet-level name
    must point into its own sheet.
    """

    def __init__(self, sheet):
        self._ws = sheet

    def _all(self):
        from .sheet import DefinedName
        ws = self._ws
        return {n: DefinedName(n, attr_text="'{}'!{}".format(ws.title.replace("'", "''"), _dollars(ref)))
                for n, ref, scoped in ws._s.names_scoped if scoped}

    def __getitem__(self, name):
        try:
            return self._all()[name]
        except KeyError:
            raise KeyError(f"no sheet-level name {name!r}") from None

    def __setitem__(self, name, dn):
        from .sheet import _split_ref
        sheet, ref = _split_ref(getattr(dn, "attr_text", dn), self._ws.title)
        if sheet != self._ws.title:
            raise NotImplementedError(
                f"a sheet-level name must point into its own sheet ({self._ws.title!r}), not {sheet!r}")
        self._ws._s.define_name(name, ref, True)

    def add(self, dn):
        self[dn.name] = dn

    def append(self, dn):
        self[dn.name] = dn

    def __delitem__(self, name):
        if name not in self._all():
            raise KeyError(f"no sheet-level name {name!r}")
        self._ws._s.delete_name(name)

    def __contains__(self, name):
        return name in self._all()

    def __iter__(self):
        return iter(self._all())

    def __len__(self):
        return len(self._all())

    def keys(self):
        return self._all().keys()

    def items(self):
        return self._all().items()

    def values(self):
        return self._all().values()

    def get(self, name, default=None):
        return self._all().get(name, default)

    @property
    def definedName(self):  # noqa: N802
        return list(self._all().values())


def _dollars(ref):
    """'A1' -> '$A$1', 'A1:B2' -> '$A$1:$B$2' (the form Excel writes in a name)."""
    import re
    return re.sub(r"\$?([A-Z]+)\$?(\d+)", r"$\1$\2", ref)
