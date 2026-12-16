"""The three controls: Doc, Sheet and Form.

Each is a Flet Column that holds one Stack per page. The engine (officework)
lays the pages out and gives them as a draw list; `_draw.layers` turns a page
of the list into canvas shapes.

The pages are built in `did_mount()`. Fonts are registered in `page.fonts`,
which belongs to the page and not to this control, and a font is known to the
client only after the page is updated. So the page needs to exist, and
`build()` runs while the page's own patch is still being computed. `did_mount()`
runs after the patch, when `self.page` works and `page.fonts` can be changed
and sent.
"""

import asyncio
import os

import flet as ft
import flet.canvas as cv

from ._draw import field_at, layers
from ._fonts import register


# Seconds to wait for the client to load newly registered fonts: the
# drawing goes out after the first, and once more after the second
_FONT_WAITS = (0.3, 1.5)


def _is_path(x):
    return isinstance(x, (str, os.PathLike))


class _Pages(ft.Column):
    """Common base: the pages of an engine object, one Stack each.

    `src` is a path or an opened engine object. `zoom` 1 draws one point as
    one logical pixel.
    """

    def __init__(self, src, zoom=1.0, spacing=16, _open_now=True, **kwargs):
        super().__init__(spacing=spacing, **kwargs)
        self.src = src
        self.zoom = zoom
        self._obj = None
        self._list = None
        self._family_of = {}
        self._drawn = None  # (zoom, page sizes) the page stacks were made for
        self._layers = []   # per page, the Stack that holds the drawing
        # A file that cannot be read fails here, where the program can
        # catch it, and not later when the control goes on the page
        if _open_now:
            self._engine()

    # --- engine side (filled in by the subclasses) ---

    def _open(self):
        """The engine object that has `draw_list()` and `save()`."""
        raise NotImplementedError

    def _engine(self):
        if self._obj is None:
            self._obj = self._open()
        return self._obj

    def _draw_list(self):
        if self._list is None:
            self._list = self._engine().draw_list()
        return self._list

    def _reset(self):
        """Forgets the list. A path is read again; an opened object is used as it is."""
        self._list = None
        self._obj = None

    # --- public ---

    @property
    def page_count(self):
        return len(self._draw_list()["pages"])

    def save(self, path):
        """Saves with the engine; the extension decides the format."""
        self._engine().save(str(path))

    def reload(self):
        """Gets the draw list again and draws the pages again.

        Call it after the content of `src` was changed in Python.
        """
        self._reset()
        self._refresh()

    # --- drawing ---

    def _mounted_page(self):
        try:
            return self.page
        except RuntimeError:
            return None

    def _stacks(self, dl):
        """Makes the page stacks (white paper, nothing drawn) when the pages
        or the zoom changed.

        The stacks stay while the pages keep their sizes; only the drawing
        inside is replaced. A control over the page (the Form's click
        catcher) then lives on, and an event that is on its way to it while
        the page is drawn again is not lost.
        """
        key = (self.zoom, [tuple(p["size"]) for p in dl["pages"]])
        if key != self._drawn:
            self._drawn = key
            self._layers = []
            self.controls = [self._page_stack(i, p) for i, p in enumerate(dl["pages"])]

    def _draw(self):
        """Draws every page again and sends it."""
        dl = self._draw_list()
        self._stacks(dl)
        for i, p in enumerate(dl["pages"]):
            self._draw_page(i, p)
        self.update()

    def _refresh(self):
        """Draws again when the control is on a page; otherwise did_mount does it."""
        page = self._mounted_page()
        if page is None:
            return
        dl = self._draw_list()
        before = page.fonts
        self._family_of = register(page, dl)
        if page.fonts is before:
            self._draw()
            return
        # New fonts. The font table belongs to the page, so the page is
        # updated. The client loads a font some time after it gets the
        # table and does not say when it is done, and a canvas that was
        # painted before that keeps the fallback font. So the paper goes
        # out now and the drawing follows after a wait
        self._stacks(dl)
        page.update()
        page.run_task(self._draw_after_fonts)

    async def _draw_after_fonts(self):
        for wait in _FONT_WAITS:
            await asyncio.sleep(wait)
            # The second drawing is only for a slow font; it does not
            # take an editor away from the user
            if self._mounted_page() is None or (wait is not _FONT_WAITS[0] and self._busy()):
                return
            self._draw()

    def _busy(self):
        """Whether drawing again now would disturb the user (never here)."""
        return False

    def _page_stack(self, i, p):
        """The Stack of page `i`: white paper, the drawing, then the fixed
        controls over the page. The drawing is filled in by `_draw_page`."""
        w, h = p["size"]
        z = self.zoom
        layer = ft.Stack([], width=w * z, height=h * z)
        self._layers.append(layer)
        fixed = [ft.Container(width=w * z, height=h * z, bgcolor=ft.Colors.WHITE), layer, *self._fixed(i, p)]
        stack = ft.Stack(fixed, width=w * z, height=h * z)
        stack._fixed_count = len(fixed)
        return stack

    def _draw_page(self, i, p):
        w, h = p["size"]
        z = self.zoom
        bottom, clipped, top = layers(p, self._family_of, z)
        parts = [cv.Canvas(shapes=bottom, width=w * z, height=h * z), *clipped]
        if top:
            parts.append(cv.Canvas(shapes=top, width=w * z, height=h * z))
        self._layers[i].controls = parts
        stack = self.controls[i]
        stack.controls = stack.controls[:stack._fixed_count] + self._over(i, p)

    def _fixed(self, i, p):
        """Controls over page `i` that stay while the page is drawn again (none here)."""
        return []

    def _over(self, i, p):
        """Controls over page `i` that are made again with each drawing (none here)."""
        return []

    def did_mount(self):
        super().did_mount()
        self._refresh()


class Doc(_Pages):
    """The pages of a document (docx).

    `src` is a path or an opened `officework.doc.Doc`.
    """

    def _open(self):
        from officework import doc
        if _is_path(self.src):
            return doc.Doc.open(os.fspath(self.src))
        return self.src


class Sheet(_Pages):
    """The printed pages of a workbook (xlsx, ods).

    `src` is a path or an opened `officework.sheet.Book`.
    """

    def _open(self):
        from officework import sheet
        if _is_path(self.src):
            return sheet.Book.open(os.fspath(self.src))
        return self.src


class Form(_Pages):
    """A form filled with data, whose fields can be written by a click.

    `form` is a path or an opened object: a docx path or an
    `officework.doc.Doc` is a document form, anything else a workbook form.
    `data` is a path or an opened `officework.sheet.Book`. A value that is
    confirmed goes into the data book; then the form is filled again and
    drawn again, and `on_change(name, value)` is called.
    """

    def __init__(self, form, data, on_change=None, zoom=1.0, spacing=16, **kwargs):
        super().__init__(form, zoom=zoom, spacing=spacing, _open_now=False, **kwargs)
        self.form = form
        self._data_src = data
        self.on_change = on_change
        self._form_obj = None
        self._data_obj = None
        self._editing = None  # (page index, field)
        self._box = None  # the TextField over the field that is edited
        self._engine()

    # --- engine side ---

    def _form(self):
        from officework import doc, sheet
        if self._form_obj is None:
            f = self.form
            if _is_path(f):
                path = os.fspath(f)
                opener = doc.Doc if path.lower().endswith(".docx") else sheet.Book
                self._form_obj = opener.open(path)
            else:
                self._form_obj = f
        return self._form_obj

    @property
    def data_book(self):
        """The data book, opened when it was a path.

        It is not called `data`: every Flet control has a `data` field of
        its own.
        """
        from officework import sheet
        if self._data_obj is None:
            d = self._data_src
            self._data_obj = sheet.Book.open(os.fspath(d)) if _is_path(d) else d
        return self._data_obj

    def _open(self):
        from officework import doc, sheet
        form = self._form()
        if isinstance(form, doc.Doc):
            return doc.Doc.fill_form(form, self.data_book)
        return sheet.Book.fill(form, self.data_book)

    def _reset(self):
        # The form and the data stay open; the form is filled again
        self._list = None
        self._obj = None

    @property
    def missing(self):
        """Names of the form that the data did not have."""
        return list(self._draw_list().get("missing") or [])

    # --- editing ---

    def _busy(self):
        return self._editing is not None

    def _fixed(self, i, p):
        z = self.zoom
        w, h = p["size"]
        return [ft.GestureDetector(content=ft.Container(width=w * z, height=h * z),
                                   on_tap_down=lambda e, i=i: self._tap(i, e))]

    def _over(self, i, p):
        if self._editing and self._editing[0] == i:
            return [self._editor(self._editing[1])]
        return []

    def _tap(self, i, e):
        pos = e.local_position
        # A click outside the editor ends the edit. The editor's blur event
        # may come before or after this click, so the value is taken here
        # and `_set` ignores the box that is no longer the current one
        if self._editing and self._box is not None:
            self._set(self._box, self._editing[1]["name"], draw=False)
        f = field_at(self._draw_list()["pages"][i], pos.x / self.zoom, pos.y / self.zoom)
        self._editing = (i, f) if f else None
        self._box = None
        self._refresh()

    def _editor(self, f):
        z = self.zoom
        x, y, w, h = f["rect"]
        multi = f["kind"] == "multiline"
        hint = {"date": "2026-09-24", "image": "photo.jpg"}.get(f["kind"])
        if f["kind"] == "choice":
            # One of the options, as the form writes them
            hint = " / ".join(f.get("options", []))
        box = ft.TextField(value=f["value"], left=x * z, top=y * z, width=w * z,
                           height=None if multi else max(h * z, 32),
                           multiline=multi, min_lines=max(1, round(h / 16)) if multi else None,
                           text_size=10.5 * z, dense=True, autofocus=True, hint_text=hint,
                           content_padding=4,
                           # The page is white paper whatever the app's theme is,
                           # so the editor does not take its colours from the theme
                           bgcolor=ft.Colors.WHITE, color=ft.Colors.BLACK,
                           cursor_color=ft.Colors.BLACK,
                           hint_style=ft.TextStyle(color=ft.Colors.GREY_500),
                           border_color=ft.Colors.BLUE_700, focused_border_color=ft.Colors.BLUE_700)

        def done(e):
            self._set(box, f["name"])

        box.on_submit = done
        box.on_blur = done
        self._box = box
        return box

    def _set(self, box, name, draw=True):
        """Puts the editor's value into the data and fills the form again.

        Only the current editor counts: Enter, blur and a click elsewhere
        can each report the same edit.
        """
        if box is not self._box:
            return
        value = box.value or ""
        self._editing = None
        self._box = None
        self.data_book.set_field(name, value)
        self._list = None
        self._obj = None
        if draw:
            self._refresh()
        if self.on_change:
            self.on_change(name, value)
