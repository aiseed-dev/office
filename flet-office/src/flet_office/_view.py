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

When the control scrolls by itself (its `scroll` is set), only the pages
near the visible part are drawn and the others stay white paper. Pages are
drawn as they come near and emptied when they go far, so the memory of the
client keeps in step with what is visible.
"""

import asyncio
import inspect
import os

import flet as ft
import flet.canvas as cv

from ._dates import read_date
from ._draw import field_at, layers
from ._fonts import register


# Seconds to wait for the client to load newly registered fonts: the
# drawing goes out after the first, and the canvases are painted again after
# the second (for a slow font)
_FONT_WAITS = (0.3, 1.5)


def _is_path(x):
    return isinstance(x, (str, os.PathLike))


class _Pages(ft.Column):
    """Common base: the pages of an engine object, one Stack each.

    `src` is a path or an opened engine object. `zoom` 1 draws one point as
    one logical pixel.

    If the control scrolls by itself (`scroll` is set), only the pages within
    one viewport above and below the visible part are drawn; the others are
    white paper. Pages are drawn as they come near and emptied when they go
    far, which keeps the client's memory in step with what is visible. The
    caller's `on_scroll` is still called. Without `scroll` every page is drawn.
    """

    def __init__(self, src, zoom=1.0, spacing=16, _open_now=True, **kwargs):
        self._user_on_scroll = kwargs.pop("on_scroll", None)
        super().__init__(spacing=spacing, on_scroll=self._scrolled, **kwargs)
        self.src = src
        self.zoom = zoom
        self._obj = None
        self._list = None
        self._family_of = {}
        self._drawn = None  # (zoom, page sizes) the page stacks were made for
        self._layers = []   # per page, the Stack that holds the drawing
        self._view = None   # (top, bottom) of the visible part; None before the first scroll event
        self._done = set()  # pages whose drawing is in the client for the current draw list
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
            self._done = set()
            self.controls = [self._page_stack(i, p) for i, p in enumerate(dl["pages"])]

    def _tops(self, dl):
        """The top offset of each page in this control, in logical pixels."""
        tops, y = [], 0.0
        for p in dl["pages"]:
            tops.append(y)
            y += p["size"][1] * self.zoom + (self.spacing or 0)
        return tops

    def _keep(self):
        """Pages that must stay drawn whatever the scroll position (none here)."""
        return set()

    def _wanted(self, dl):
        """Indexes of the pages to draw: all, or those near the visible part
        when the control scrolls by itself."""
        n = len(dl["pages"])
        if not self.scroll:
            return set(range(n))
        if self._view is not None:
            top, bottom = self._view
        else:
            page = self._mounted_page()
            top, bottom = 0, getattr(page, "height", None) or 1200
        margin = bottom - top
        lo, hi = top - margin, bottom + margin
        tops = self._tops(dl)
        near = {i for i, (t, p) in enumerate(zip(tops, dl["pages"]))
                if t <= hi and t + p["size"][1] * self.zoom >= lo}
        if not near and n:
            near = {min(range(n), key=lambda i: abs(tops[i] - top))}
        return near | (self._keep() & set(range(n)))

    def _empty_page(self, i):
        """Takes the drawing off page `i`; the paper and the fixed controls stay."""
        self._layers[i].controls = []
        stack = self.controls[i]
        stack.controls = stack.controls[:stack._fixed_count]

    def _draw(self):
        """Draws the wanted pages again, empties the others and sends it."""
        dl = self._draw_list()
        self._stacks(dl)
        wanted = self._wanted(dl)
        for i, p in enumerate(dl["pages"]):
            if i in wanted:
                self._draw_page(i, p)
            else:
                self._empty_page(i)
        self._done = wanted
        self.update()

    def _scrolled(self, e):
        """Scroll event: draws the pages that came near, empties those that
        went far, then calls the caller's handler."""
        pixels = getattr(e, "pixels", None)
        height = getattr(e, "viewport_dimension", None)
        if pixels is not None and height is not None:
            self._view = (pixels, pixels + height)
            if self.scroll and self._layers and self._mounted_page() is not None:
                dl = self._draw_list()
                wanted = self._wanted(dl)
                if wanted != self._done:
                    for i in sorted(wanted - self._done):
                        self._draw_page(i, dl["pages"][i])
                    for i in self._done - wanted:
                        self._empty_page(i)
                    self._done = wanted
                    self.update()
        handler = self._user_on_scroll
        if handler is not None:
            if inspect.iscoroutinefunction(handler):
                page = self._mounted_page()
                if page is not None:
                    page.run_task(handler, e)
            else:
                handler(e)

    def _paint_again(self):
        """Makes the client paint the drawn canvases again.

        The client paints a canvas again when its shapes change, and uses the
        fonts that have loaded by then. A shape that draws nothing is added
        to each canvas; nothing is replaced, so an editor stays.
        """
        for layer in self._layers:
            for c in layer.controls:
                canvas = c.content if isinstance(c, ft.Container) else c
                if isinstance(canvas, cv.Canvas):
                    canvas.shapes.append(cv.Rect(0, 0, 0, 0, paint=ft.Paint(color="#00000000")))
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
        # out now, the drawing follows after a wait, and the canvases are
        # painted again after a second wait
        self._stacks(dl)
        page.update()
        page.run_task(self._draw_after_fonts)

    async def _draw_after_fonts(self):
        for n, wait in enumerate(_FONT_WAITS):
            await asyncio.sleep(wait)
            if self._mounted_page() is None:
                return
            if n == 0:
                self._draw()
            else:
                # Only for a slow font: the canvases are painted again and
                # nothing is replaced, so an editor stays
                self._paint_again()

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
        # Marks go last in the layer: still under the fixed controls, so clicks reach them
        parts += self._marks(i, p)
        self._layers[i].controls = parts
        stack = self.controls[i]
        stack.controls = stack.controls[:stack._fixed_count] + self._over(i, p)

    def _fixed(self, i, p):
        """Controls over page `i` that stay while the page is drawn again (none here)."""
        return []

    def _marks(self, i, p):
        """Controls drawn on page `i` after its canvases, under the fixed controls (none here)."""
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
    drawn again, and `on_change(name, value)` is called. A value that did not
    change is not written and does not call `on_change`.

    With `show_fields` (the default) every field gets a pale mark on the
    screen, so the user sees where a click does something; saving is not
    affected. A click on a choice field opens a list of its options under
    the field, and a click on a row writes that option. Other fields open a
    text editor. In the editor, Tab writes the value and opens the next field
    that is typed (a choice field is passed over), Shift+Tab the previous one,
    and Escape closes the editor without writing.

    A date field takes a date typed as `2026-09-05`, `2026/9/5`,
    `2026年9月5日`, `令和8年9月5日` or `R8.9.5` and writes it as `2026-09-05`.
    A text that is not a date is not written: the box stays open and shows
    the example.
    """

    def __init__(self, form, data, on_change=None, show_fields=True, zoom=1.0, spacing=16, **kwargs):
        super().__init__(form, zoom=zoom, spacing=spacing, _open_now=False, **kwargs)
        self.form = form
        self._data_src = data
        self.on_change = on_change
        self.show_fields = show_fields
        self._form_obj = None
        self._data_obj = None
        self._editing = None  # (page index, field)
        self._box = None  # the TextField over the field that is edited (None for a choice list)
        self._note = None  # the example of a date under the box, shown after a refusal
        self._frame = None  # the white box, as large as the field, that holds the TextField
        self._shift = False  # Shift is held (the key event has no modifier fields)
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

    def _keep(self):
        # The page of an open editor stays drawn: emptying it would take the editor away
        return {self._editing[0]} if self._editing else set()

    def _fixed(self, i, p):
        z = self.zoom
        w, h = p["size"]
        return [ft.GestureDetector(content=ft.Container(width=w * z, height=h * z),
                                   on_tap_down=lambda e, i=i: self._tap(i, e))]

    def _marks(self, i, p):
        fields = p.get("fields")
        if not self.show_fields or not fields:
            return []
        z = self.zoom
        w, h = p["size"]
        paint = ft.Paint(color=ft.Colors.with_opacity(0.10, ft.Colors.BLUE_700))
        # One pixel in on every side, so the marks of fields that touch
        # (cells of one column) can be told apart
        shapes = [cv.Rect(x * z + 1, y * z + 1, max(fw * z - 2, 1), max(fh * z - 2, 1), paint=paint)
                  for x, y, fw, fh in (f["rect"] for f in fields)]
        return [cv.Canvas(shapes=shapes, width=w * z, height=h * z)]

    def _over(self, i, p):
        if self._editing and self._editing[0] == i:
            f = self._editing[1]
            if f["kind"] == "choice" and f.get("options"):
                return [self._choices(f, p)]
            return [self._editor(f)]
        return []

    def _key_down(self, e):
        """A key typed into the editor: Shift is tracked, Escape cancels, Tab moves."""
        if e.key in ("Shift Left", "Shift Right"):
            self._shift = True
        elif e.key == "Escape":
            self._cancel()
        elif e.key == "Tab":
            self._move(-1 if self._shift else 1)

    def _key_up(self, e):
        if e.key in ("Shift Left", "Shift Right"):
            self._shift = False

    def _cancel(self):
        """Closes the open editor without writing. The blur that follows from
        the removed box is ignored by `_set`."""
        if not self._editing:
            return
        self._editing = None
        self._box = None
        self._shift = False
        self._refresh()

    def _typed_fields(self):
        """Fields that are typed (not a choice with options) as (page index,
        field), in reading order: page, then top to bottom, then left to right."""
        found = [(i, f) for i, p in enumerate(self._draw_list()["pages"])
                 for f in p.get("fields") or []
                 if not (f["kind"] == "choice" and f.get("options"))]
        return sorted(found, key=lambda t: (t[0], round(t[1]["rect"][1]), t[1]["rect"][0]))

    def _move(self, step):
        """Writes the open field and opens the typed field `step` places on
        (wrapping round).

        Choice fields are not in the order: they have no text box and get no
        keys, so Tab goes from the typed field before a choice to the one after
        it. `_shift` is kept, so Shift+Tab can be pressed again in the new editor.
        """
        if not (self._editing and self._box):
            return
        name = self._editing[1]["name"]
        # Without drawing: the form may be filled again, and it is drawn once below
        if not self._set(self._box, name, draw=False):
            return  # refused: the box stays open
        order = self._typed_fields()
        at = next((n for n, (_, f) in enumerate(order) if f["name"] == name), None)
        if at is None:
            self._refresh()
            return
        self._editing = order[(at + step) % len(order)]
        self._box = None
        self._refresh()

    def _tap(self, i, e):
        pos = e.local_position
        # A click outside the editor ends the edit. The editor's blur event
        # may come before or after this click, so the value is taken here
        # and `_set` ignores the box that is no longer the current one.
        # A choice list has no box: a click elsewhere writes nothing, it
        # only closes the list and opens the field under the click
        self._shift = False
        if self._editing and self._box is not None:
            # False can only mean refused here (the box is the current one):
            # the editor stays and the clicked field is not opened
            if not self._set(self._box, self._editing[1]["name"], draw=False):
                return
        f = field_at(self._draw_list()["pages"][i], pos.x / self.zoom, pos.y / self.zoom)
        self._editing = (i, f) if f else None
        self._box = None
        self._refresh()

    def _editor(self, f):
        z = self.zoom
        x, y, w, h = f["rect"]
        multi = f["kind"] == "multiline"
        hint = {"date": "2026-09-24", "image": "photo.jpg"}.get(f["kind"])
        # The box has no border or size of its own: a TextField draws its
        # outline around its one line of text, lower than a tall field, and
        # the text of the page showed under it. The frame below is as large
        # as the field, covers it in white and carries the border
        box = ft.TextField(value=f["value"], multiline=multi, fit_parent_size=multi or None,
                           text_size=10.5 * z, dense=True, autofocus=True, hint_text=hint,
                           content_padding=ft.Padding.symmetric(horizontal=4, vertical=1),
                           border=ft.InputBorder.NONE,
                           # The page is white paper whatever the app's theme is,
                           # so the editor does not take its colours from the theme
                           color=ft.Colors.BLACK, cursor_color=ft.Colors.BLACK,
                           hint_style=ft.TextStyle(color=ft.Colors.GREY_500))

        def done(e):
            self._set(box, f["name"])

        box.on_submit = done
        box.on_blur = done
        self._box = box
        # The example of a date, shown under the box after a text that is no
        # date was refused. Flet's own `error` is not used: it takes its
        # colour from the theme and squeezes a box of a fixed height
        self._note = ft.Container(
            content=ft.Text("2026-09-24", color=ft.Colors.RED_700, size=10.5 * z, no_wrap=True),
            bgcolor=ft.Colors.WHITE, border=ft.Border.all(1, ft.Colors.RED_700),
            padding=ft.Padding.symmetric(horizontal=6, vertical=2), visible=False)
        # One line sits in the middle of the field; several lines fill it
        # from the top and scroll inside it
        self._frame = ft.Container(
            content=box, width=w * z, height=max(h * z, 18 * z),
            alignment=None if multi else ft.Alignment.CENTER_LEFT,
            bgcolor=ft.Colors.WHITE, border=ft.Border.all(1, ft.Colors.BLUE_700))
        listener = ft.KeyboardListener(content=self._frame, on_key_down=self._key_down,
                                       on_key_up=self._key_up)
        # The listener has no position of its own, so a Container places it
        return ft.Container(content=ft.Column([listener, self._note], spacing=0, tight=True),
                            left=x * z, top=y * z)

    def _choices(self, f, p):
        """The list of a choice field's options, just under the field.

        The last row, "—", clears the choice. The list goes above the field
        when it would pass the bottom of the page. Colours are fixed: the page
        is white paper whatever the app's theme is.
        """
        z = self.zoom
        x, y, w, h = f["rect"]
        size = 10.5 * z
        rows = [(o, o) for o in f["options"]] + [("\u2014", "")]
        items = [ft.Container(
            content=ft.Text(label, color=ft.Colors.BLACK, size=size, no_wrap=True),
            padding=ft.Padding.symmetric(horizontal=8, vertical=5),
            bgcolor=ft.Colors.BLUE_50 if v == f["value"] else ft.Colors.WHITE,
            on_click=lambda e, v=v: self._pick(f, v)) for label, v in rows]
        height = len(rows) * (size * 1.5 + 10) + 2
        top = (y + h) * z
        if top + height > p["size"][1] * z:
            top = max(0, y * z - height)
        # The rows are as wide as the list, so the whole row takes the click
        # and shows the selection; the clip keeps them inside the round corners
        column = ft.Column(items, spacing=0, tight=True,
                           horizontal_alignment=ft.CrossAxisAlignment.STRETCH)
        return ft.Container(content=column, clip_behavior=ft.ClipBehavior.ANTI_ALIAS,
                            left=x * z, top=top, width=max(w * z, 96),
                            bgcolor=ft.Colors.WHITE, border=ft.Border.all(1, ft.Colors.BLUE_700),
                            border_radius=4,
                            shadow=ft.BoxShadow(blur_radius=6, color=ft.Colors.with_opacity(0.25, ft.Colors.BLACK)))

    def _pick(self, f, value):
        """A row of the options list was clicked: writes it and draws again.

        A late click on a list that is gone does nothing.
        """
        if not self._editing or self._editing[1]["name"] != f["name"]:
            return
        self._write(f["name"], value)

    def _write(self, name, value, draw=True):
        """Ends the edit; writes the value into the data only if it changed.

        When it changed, the form is filled again and `on_change` is called.
        """
        old = self._editing[1]["value"] if self._editing else None
        self._editing = None
        self._box = None
        changed = value != old
        if changed:
            self.data_book.set_field(name, value)
            self._list = None
            self._obj = None
        if draw:
            self._refresh()
        if changed and self.on_change:
            self.on_change(name, value)

    def _set(self, box, name, draw=True):
        """Writes the TextField's value (see `_write`).

        Only the current editor counts: Enter, blur and a click elsewhere
        can each report the same edit. A typed date is read and written as
        `YYYY-MM-DD`; an untouched value is never checked or rewritten. Returns
        True when the edit ended (written or unchanged), False when the box is
        not the current one or the value was refused.
        """
        if box is not self._box:
            return False
        value = box.value or ""
        f = self._editing[1]
        if f["kind"] == "date" and value != f["value"]:
            d = read_date(value)
            if d is None:
                self._refuse(box)
                return False
            value = d
        self._write(name, value, draw)
        return True

    def _refuse(self, box):
        """Keeps the box open and shows what a date looks like. The example is
        the same as the hint, not a text in one language."""
        self._frame.border = ft.Border.all(1, ft.Colors.RED_700)
        self._note.visible = True
        self.update()
        self._focus(box)

    def _focus(self, box):
        """Asks the client to put the keyboard focus back into the box: a click
        elsewhere or Tab took it away. `TextField.focus` is a coroutine."""
        page = self._mounted_page()
        if page is None:
            return
        if inspect.iscoroutinefunction(box.focus):
            page.run_task(box.focus)
        else:
            box.focus()
