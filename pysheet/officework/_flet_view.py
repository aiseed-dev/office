"""The three controls: Doc, Sheet and Form.

Each control works in two windows, and decides which one when it is placed
(`build()`): in Flet's own window (`ft.run`) it draws the pages as they print;
in the aiseed office window (`officework.flet.run`) it holds the embedded
spreadsheet or document of that window (`officework.flet._EmbeddedSheet` and
`_EmbeddedDoc`). `officework.flet.in_window()` tells which window it is.

In Flet's own window, each is a Flet Column that holds one Stack per page. The engine (officework)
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

The same is done when the control does not scroll but the nearest thing around
it that scrolls vertically is the page's view (`page.scroll`) or a Column with
`scroll`: its scroll events are used. The limit is that the position of the
control inside the scrolled content is not known, so when other tall content
shares the scrolling area, more pages than the visible ones are drawn; before
the first scroll event the scroller is taken to be at its start. Inside any
other scrolling control (a ListView, for example) every page is drawn.
"""

import asyncio
import atexit
import datetime
import functools
import inspect
import os
import pathlib
import shutil
import tempfile
import weakref

import flet as ft
import flet.canvas as cv

from ._flet_dates import read_date
from ._flet_draw import field_at, layers
from ._flet_fonts import register


# Seconds to wait for the client to load newly registered fonts: the
# drawing goes out after the first, and the canvases are painted again after
# the second (for a slow font)
_FONT_WAITS = (0.3, 1.5)


def _is_path(x):
    return isinstance(x, (str, os.PathLike))


def _button(f):
    """The button zone of a field in points `(x, y, w, h)`, or None.

    Date and picture fields have a button at their right end: the right strip
    of the field over its full height, at most 16 points wide and never more
    than a third of the field.
    """
    if f["kind"] not in ("date", "image"):
        return None
    x, y, w, h = f["rect"]
    bw = min(16.0, w / 3)
    return (x + w - bw, y, bw, h)


def _day(v):
    """The day a date picker gave, as `YYYY-MM-DD`.

    The picker gives the midnight of the chosen day in the client's time zone,
    as an aware datetime. Read in this program's zone it is that day when both
    zones are the same. When it is not midnight here (the client is in another
    zone, as a browser can be), the nearest day is taken by going half a day on.
    """
    if isinstance(v, datetime.datetime) and v.tzinfo is not None:
        local = v.astimezone()
        v = local if (local.hour, local.minute) == (0, 0) else v + datetime.timedelta(hours=12)
    return f"{v.year:04d}-{v.month:02d}-{v.day:02d}"


def _in_window():
    """True in the aiseed office window (the program was started with
    `officework.flet.run`). Imported late: `officework.flet` imports this module."""
    from . import flet
    return flet.in_window()


class _Saved(str):
    """The path `save` returns. It can be awaited as well, so that the same call
    works in Flet's own window (`doc.save(path)`) and in the aiseed office window
    (`await doc.save(path)`)."""

    def __await__(self):
        async def done():
            return str(self)
        return done().__await__()


def _forward(name):
    """A method that works in the aiseed office window only: the call goes to the
    embedded control"""
    async def method(self, *args, **kw):
        return await getattr(self._window_only(name), name)(*args, **kw)
    method.__name__ = name
    method.__qualname__ = name
    method.__doc__ = (
        f"`{name}`, as the manual describes it. It works in the aiseed office "
        "window only; in Flet's own window it raises RuntimeError."
    )
    return method


def _event_of(outer, handler):
    """The handler with `e.control` set to the control the program made (not the
    embedded one inside it)"""
    if handler is None:
        return None
    if inspect.iscoroutinefunction(handler):
        async def run_async(e):
            e.control = outer
            return await handler(e)
        return run_async

    def run(e):
        e.control = outer
        return handler(e)
    return run


class _Watch:
    """The scroll events of one outer scroller, shared by the pages under it.

    A scroller has one `on_scroll`, so the watch takes its place and calls the
    app's own handler (`user`) after the parts have been told. It is kept on the
    scroller, so two controls under the same scroller use one watch.
    """

    def __init__(self, scroller):
        self.scroller = weakref.ref(scroller)
        self.user = None  # what the app had set in `on_scroll`
        self.parts = weakref.WeakSet()
        self.last = None  # (pixels, viewport, total) of the latest event

    @staticmethod
    def of(scroller):
        """The watch of `scroller`, made and installed when missing and
        installed again when the app set another handler after us.

        Returns `(watch, changed)`; `changed` is True when `on_scroll` was set
        here, so the caller can update the scroller once and the client starts
        to send the events.
        """
        watch = getattr(scroller, "_flet_office_watch", None)
        if watch is None:
            watch = _Watch(scroller)
            scroller._flet_office_watch = watch
        if scroller.on_scroll == watch.event:
            return watch, False
        watch.user = scroller.on_scroll
        scroller.on_scroll = watch.event
        return watch, True

    def event(self, e):
        pixels = getattr(e, "pixels", None)
        viewport = getattr(e, "viewport_dimension", None)
        extent = getattr(e, "max_scroll_extent", None)
        if pixels is not None and viewport is not None:
            # The content is as high as what can be scrolled plus the viewport
            self.last = (pixels, viewport, (extent or 0) + viewport)
            for part in list(self.parts):
                part._outer_scrolled()
        handler = self.user
        if handler is not None:
            if inspect.iscoroutinefunction(handler):
                for part in list(self.parts):
                    page = part._mounted_page()
                    if page is not None:
                        page.run_task(handler, e)
                        break
            else:
                handler(e)

    def leave(self, part):
        """`part` goes away; the last one puts the app's handler back."""
        self.parts.discard(part)
        if self.parts:
            return
        scroller = self.scroller()
        if scroller is None:
            return
        if scroller.on_scroll == self.event:
            scroller.on_scroll = self.user
        try:
            del scroller._flet_office_watch
        except AttributeError:
            pass


def _window_arg(name):
    """An argument that only the aiseed office window uses, as a property: a value
    given later goes on to the embedded control"""
    def get(self):
        return self._ext[name]

    def put(self, value):
        self._ext[name] = value
        if self._inner is not None:
            setattr(self._inner, name, _event_of(self, value) if name.startswith("on_") else value)
    return property(get, put)


@functools.lru_cache(maxsize=None)
def _copies():
    """The folder of the copies that the window opens; it goes when the program ends"""
    folder = tempfile.mkdtemp(prefix="ow-flet-")
    atexit.register(shutil.rmtree, folder, ignore_errors=True)
    return folder


class _Pages(ft.Column):
    """Common base: the pages of an engine object, one Stack each.

    `src` is a path or an opened engine object. `zoom` 1 draws one point as
    one logical pixel.

    If the control scrolls by itself (`scroll` is set), only the pages within
    one viewport above and below the visible part are drawn; the others are
    white paper. Pages are drawn as they come near and emptied when they go
    far, which keeps the client's memory in step with what is visible. The
    caller's `on_scroll` is still called.

    Without `scroll`, the nearest scrolling control around it is looked for:
    when it is the page's view or a Column with `scroll`, its scroll events are
    used the same way (the app's own `on_scroll` there is still called). The
    position of this control inside the scrolled content is not known, so when
    other tall content shares the scrolling area, more pages than the visible
    ones are drawn; before the first scroll event the scroller is taken to be at
    its start. Without any scrolling around it, or inside another kind of
    scrolling control, every page is drawn.
    """

    # The arguments that only the aiseed office window uses, with their defaults.
    # In Flet's own window they are accepted and ignored.
    _WINDOW_ARGS = {}

    # Set by build(); a property may be read or given before that
    _inner = None

    def __init_subclass__(cls, **kwargs):
        super().__init_subclass__(**kwargs)
        for name in cls._WINDOW_ARGS:
            setattr(cls, name, _window_arg(name))

    @property
    def src(self):
        return self._src

    @src.setter
    def src(self, value):
        self._src = value
        if self._inner is not None:
            self._inner.src = self._embedded_src()

    @property
    def zoom(self):
        return self._zoom

    @zoom.setter
    def zoom(self, value):
        self._zoom = value
        if self._inner is not None and hasattr(self._inner, "zoom"):
            self._inner.zoom = value

    def __init__(self, src=None, zoom=1.0, spacing=16, _open_now=True, **kwargs):
        self._ext = {k: kwargs.pop(k, d) for k, d in self._WINDOW_ARGS.items()}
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
        self._watch = None  # the _Watch of the outer scroller this control listens to
        self._inner = None  # the embedded control of the aiseed office window, set by build()
        # A file that cannot be read fails here, where the program can
        # catch it, and not later when the control goes on the page. Not
        # needed in the aiseed office window, which opens the file itself.
        if _open_now and not self._embeds():
            self._engine()

    # --- the two windows ---

    # Whether the control holds the aiseed office window's own editing screen there.
    # A Form does not: it is drawn as pages in both windows.
    _EMBEDS = True

    def _embeds(self):
        return self._EMBEDS and _in_window()

    def build(self):
        """Decides the window: in the aiseed office window a Sheet or a Doc holds
        the embedded control and draws nothing itself."""
        super().build()
        if self._embeds():
            self._inner = self._embedded()
            self.controls = [self._inner]

    def _embedded(self):
        raise NotImplementedError

    def _window_only(self, name):
        if self._inner is None:
            raise RuntimeError(
                f"{name}() works in the aiseed office window only (a program started with "
                "officework.flet.run); this control is drawn in Flet's own window"
            )
        return self._inner

    def _layout(self):
        """The size the embedded control takes: the room of this control"""
        return {"expand": True if self.expand else None, "width": self.width, "height": self.height}

    def _embedded_src(self):
        """`src` as the path the window opens: a path as it is (made absolute), an
        opened engine object (or the filled form) saved to a file in a new folder"""
        src = self.src
        if src is None or src == "":
            return None
        if _is_path(src):
            return os.path.abspath(os.path.expanduser(os.fspath(src)))
        return self._saved_copy(src)

    def _saved_copy(self, obj):
        from officework import doc
        ext = ".docx" if isinstance(obj, doc.Doc) else ".xlsx"
        path = os.path.join(tempfile.mkdtemp(dir=_copies()), "content" + ext)
        obj.save(path)
        return path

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

    def save(self, path=None):
        """Saves; the extension decides the format. Returns the path, which can be
        awaited as well.

        In Flet's own window the engine object is saved and `path` is needed. In
        the aiseed office window the call goes to the window, and returns an
        awaitable: `await control.save()` saves to the file that was opened.
        """
        if self._inner is not None:
            return self._inner.save(path)
        if path is None:
            raise TypeError("save() needs a path in Flet's own window")
        self._engine().save(str(path))
        return _Saved(os.fspath(path))

    def reload(self):
        """Gets the draw list again and draws the pages again.

        Call it after the content of `src` was changed in Python. In the aiseed
        office window the file is opened again.
        """
        self._reset()
        if self._inner is not None:
            self._inner.src = self._embedded_src()
            self._inner.reloads += 1
            if self._mounted_page() is not None:
                self.update()
            return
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

    def _outer_scroller(self):
        """The nearest thing around this control that scrolls vertically and
        whose scroll events can be taken: the page's View or a Column with
        `scroll`. None when there is none, or when another kind of scrolling
        control (a ListView, say) comes first: how it scrolls is not known."""
        try:
            p = self.parent
            while p is not None:
                if isinstance(p, ft.Row) or not isinstance(p, ft.ScrollableControl):
                    p = p.parent  # a Row scrolls sideways
                    continue
                if isinstance(p, (ft.View, ft.Column)):
                    if p.scroll:
                        return p
                    p = p.parent
                    continue
                # A ListView, GridView, ... scrolls whatever its `scroll` says,
                # and how is not known
                return None
        except Exception:
            return None
        return None

    def _leave(self):
        watch, self._watch = self._watch, None
        if watch is not None:
            watch.leave(self)

    def _attach(self):
        """Listens to the outer scroller when this control does not scroll
        itself. Checked at every drawing, as the controls around may change."""
        scroller = None if self.scroll else self._outer_scroller()
        if scroller is None:
            self._leave()
            return
        if self._watch is not None and self._watch.scroller() is not scroller:
            self._leave()
        watch, changed = _Watch.of(scroller)
        watch.parts.add(self)
        self._watch = watch
        if changed:
            # The client sends scroll events only after it knows there is a handler
            try:
                scroller.update()
            except Exception:
                pass

    def will_unmount(self):
        self._leave()
        super().will_unmount()

    def _span(self, dl):
        """The part of this control, `(lo, hi)` in its own logical pixels,
        whose pages are drawn; None when every page is."""
        if self.scroll:
            if self._view is not None:
                top, bottom = self._view
            else:
                page = self._mounted_page()
                top, bottom = 0, getattr(page, "height", None) or 1200
            margin = bottom - top
            return top - margin, bottom + margin
        if self._watch is None:
            return None
        if self._watch.last is None:
            # No event yet: the scroller is taken to be at its start
            page = self._mounted_page()
            return float("-inf"), 2 * (getattr(page, "height", None) or 1200)
        pixels, viewport, total = self._watch.last
        pages, tops = dl["pages"], self._tops(dl)
        height = tops[-1] + pages[-1]["size"][1] * self.zoom if pages else 0
        # Everything else in the scrolled content is slack: some of it is above
        # this control, but how much is not known. The visible part is then
        # somewhere in [pixels - slack, pixels + viewport]
        slack = max(0, total - height)
        return pixels - slack - viewport, pixels + 2 * viewport

    def _wanted(self, dl):
        """Indexes of the pages to draw: all, or those near the visible part
        when something scrolls this control."""
        n = len(dl["pages"])
        span = self._span(dl)
        if span is None:
            return set(range(n))
        lo, hi = span
        tops = self._tops(dl)
        near = {i for i, (t, p) in enumerate(zip(tops, dl["pages"]))
                if t <= hi and t + p["size"][1] * self.zoom >= lo}
        if not near and n:
            mid = hi - (hi - lo) / 2 if lo != float("-inf") else 0
            near = {min(range(n), key=lambda i: abs(tops[i] - mid))}
        return near | (self._keep() & set(range(n)))

    def _empty_page(self, i):
        """Takes the drawing off page `i`; the paper and the fixed controls stay."""
        self._layers[i].controls = []
        stack = self.controls[i]
        stack.controls = stack.controls[:stack._fixed_count]

    def _draw(self):
        """Draws the wanted pages again, empties the others and sends it."""
        self._attach()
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

    def _draw_near(self):
        """Draws the pages that came near, empties those that went far and
        sends it. Nothing when no page is made yet or the control is not mounted."""
        if not self._layers or self._mounted_page() is None:
            return
        dl = self._draw_list()
        wanted = self._wanted(dl)
        if wanted != self._done:
            for i in sorted(wanted - self._done):
                self._draw_page(i, dl["pages"][i])
            for i in self._done - wanted:
                self._empty_page(i)
            self._done = wanted
            self.update()

    def _outer_scrolled(self):
        """The outer scroller scrolled (called by its `_Watch`)."""
        if not self.scroll and self._watch is not None:
            self._draw_near()

    def _scrolled(self, e):
        """Scroll event: draws the pages that came near, empties those that
        went far, then calls the caller's handler."""
        pixels = getattr(e, "pixels", None)
        height = getattr(e, "viewport_dimension", None)
        if pixels is not None and height is not None:
            self._view = (pixels, pixels + height)
            if self.scroll:
                self._draw_near()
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
        if page is None or self._inner is not None:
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
    """A document (docx, odt, adoc): the same control in both windows.

    In Flet's own window (`ft.run`) it draws the pages as they print. `src` is a
    path or an opened `officework.doc.Doc`; `zoom`, `spacing` and the Column's
    own arguments (`scroll` and so on) apply.

    In the aiseed office window (`officework.flet.run`) it is the document of
    that window, which can be edited: `read_only`, `pages`, `history`, `ribbon`,
    `on_change`, `on_warning` and the block, field and `get_adoc` methods apply.

    An argument that works in one window only is ignored in the other.
    """

    _WINDOW_ARGS = {"read_only": False, "pages": True, "history": True, "ribbon": False,
                    "on_change": None, "on_warning": None}

    def _open(self):
        from officework import doc
        if self.src is None or self.src == "":
            return doc.Doc()
        if _is_path(self.src):
            return doc.Doc.open(os.fspath(self.src))
        return self.src

    def _embedded(self):
        from . import flet
        e = self._ext
        return flet._EmbeddedDoc(
            src=self._embedded_src(), read_only=e["read_only"], pages=e["pages"],
            history=e["history"], ribbon=e["ribbon"],
            on_change=_event_of(self, e["on_change"]),
            on_warning=_event_of(self, e["on_warning"]), **self._layout())

    block_count = _forward("block_count")
    outline = _forward("outline")
    blocks = _forward("blocks")
    find_blocks = _forward("find_blocks")
    replace_blocks = _forward("replace_blocks")
    insert_blocks = _forward("insert_blocks")
    cursor_block = _forward("cursor_block")
    insert_at_cursor = _forward("insert_at_cursor")
    delete_blocks = _forward("delete_blocks")
    fields = _forward("fields")
    fill = _forward("fill")
    get_adoc = _forward("get_adoc")
    set_adoc = _forward("set_adoc")
    get_warnings = _forward("get_warnings")


class Sheet(_Pages):
    """A workbook (xlsx, ods, csv): the same control in both windows.

    In Flet's own window (`ft.run`) it draws the printed pages. `src` is a path
    or an opened `officework.sheet.Book`; `zoom`, `spacing` and the Column's own
    arguments apply.

    In the aiseed office window (`officework.flet.run`) it is the grid of that
    window, which can be edited: `sheet`, `read_only`, `watch`, `show_headers`,
    `show_grid`, `history`, `ribbon`, `on_change`, `on_select`, `on_warning` and the
    `get`, `set`, `read_df`, `write_df`, `read_array` and `write_array` methods apply.

    An argument that works in one window only is ignored in the other.
    """

    _WINDOW_ARGS = {"sheet": None, "read_only": False, "watch": None, "show_headers": True,
                    "show_grid": True, "history": True, "ribbon": False,
                    "on_change": None, "on_select": None, "on_warning": None}

    def _open(self):
        from officework import sheet
        if self.src is None or self.src == "":
            return sheet.Book()
        if _is_path(self.src):
            return sheet.Book.open(os.fspath(self.src))
        return self.src

    def _embedded(self):
        from . import flet
        e = self._ext
        return flet._EmbeddedSheet(
            src=self._embedded_src(), sheet=e["sheet"], read_only=e["read_only"],
            watch=e["watch"], show_headers=e["show_headers"], show_grid=e["show_grid"],
            zoom=self.zoom, history=e["history"], ribbon=e["ribbon"],
            on_change=_event_of(self, e["on_change"]),
            on_select=_event_of(self, e["on_select"]),
            on_warning=_event_of(self, e["on_warning"]), **self._layout())

    get = _forward("get")
    set = _forward("set")
    read_df = _forward("read_df")
    write_df = _forward("write_df")
    read_array = _forward("read_array")
    write_array = _forward("write_array")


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

    A date field and a picture field have a button at their right end (a
    calendar, a picture icon). Its icon is drawn next to the open box of the
    field; on a picture field also with the pale marks. A click on that place
    opens a calendar (date) or a file dialog for png and jpeg files (picture),
    whether the icon is drawn or not, after ending any edit as a click
    elsewhere does; the chosen value is written as if typed. A picture is
    written as its path relative to the folder of the data file when it is
    inside that folder (so the data and its pictures can be moved together),
    otherwise as the full path. Typing in the field works as before.

    A date field takes a date typed as `2026-09-05`, `2026/9/5`,
    `2026年9月5日`, `令和8年9月5日` or `R8.9.5` and writes it as `2026-09-05`.
    A text that is not a date is not written: the box stays open and shows
    the example.

    The same control in both windows: it draws the pages with Flet's `Stack` and
    `Canvas`, which the aiseed office window draws too, and the fields can be
    written in either.
    """

    _EMBEDS = False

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
        self._dialog = None  # the calendar that is open, if any
        self._choosing = False  # a file dialog is open
        self._file_picker = None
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
        if not fields:
            return []
        z = self.zoom
        w, h = p["size"]
        out = []
        if self.show_fields:
            paint = ft.Paint(color=ft.Colors.with_opacity(0.10, ft.Colors.BLUE_700))
            # One pixel in on every side, so the marks of fields that touch
            # (cells of one column) can be told apart
            shapes = [cv.Rect(x * z + 1, y * z + 1, max(fw * z - 2, 1), max(fh * z - 2, 1), paint=paint)
                      for x, y, fw, fh in (f["rect"] for f in fields)]
            out.append(cv.Canvas(shapes=shapes, width=w * z, height=h * z))
        for f in fields:
            zone = _button(f)
            if zone is None:
                continue
            editing = bool(self._editing and self._editing[0] == i and self._editing[1]["name"] == f["name"])
            # A date's icon is drawn only next to its open box: over the
            # closed field it would cover the end of the date, which often
            # runs to the right edge. A picture has no text to cover
            if editing or (self.show_fields and f["kind"] == "image"):
                out.append(self._button_icon(f, zone, editing))
        return out

    def _button_icon(self, f, zone, editing):
        """The icon in the button zone of a date or picture field. It is only
        drawn: the click is taken by the page's click catcher over it."""
        z = self.zoom
        x, y, bw, bh = zone
        blue = ft.Colors.BLUE_700
        icon = ft.Icons.CALENDAR_MONTH if f["kind"] == "date" else ft.Icons.IMAGE_OUTLINED
        return ft.Container(
            content=ft.Icon(icon, size=min(bw, bh, 14) * z * 0.9,
                            color=blue if editing else ft.Colors.with_opacity(0.55, blue)),
            left=x * z, top=y * z, width=bw * z, height=bh * z, alignment=ft.Alignment.CENTER,
            # While the field is edited the zone is part of its white box
            bgcolor=ft.Colors.WHITE if editing else None,
            border=ft.Border.all(1, blue) if editing else None)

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
        f = field_at(self._draw_list()["pages"][i], pos.x / self.zoom, pos.y / self.zoom)
        zone = _button(f) if f else None
        if zone is not None and pos.x / self.zoom >= zone[0]:
            self._button_tap(i, f)
            return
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
        # The list may have been filled again by the write above
        f = field_at(self._draw_list()["pages"][i], pos.x / self.zoom, pos.y / self.zoom)
        self._editing = (i, f) if f else None
        self._box = None
        self._refresh()

    def _editor(self, f):
        z = self.zoom
        x, y, w, h = f["rect"]
        multi = f["kind"] == "multiline"
        zone = _button(f)
        # The button zone stays free at the right end of a date or picture field
        frame_w = w - zone[2] if zone else w
        hint = {"date": "2026-09-24", "image": "photo.jpg"}.get(f["kind"])
        # The box has no border or size of its own: a TextField draws its
        # outline around its one line of text, lower than a tall field, and
        # the text of the page showed under it. The frame below is as large
        # as the field, covers it in white and carries the border
        box = ft.TextField(value=f["value"], multiline=multi, fit_parent_size=multi or None,
                           text_size=10.5 * z, dense=True, autofocus=True, hint_text=hint,
                           content_padding=ft.Padding.symmetric(horizontal=4, vertical=1),
                           border=ft.NoInputBorder(),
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
            content=box, width=frame_w * z, height=max(h * z, 18 * z),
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
        self._put(name, value, old, draw)

    def _put(self, name, value, old, draw=True):
        """Writes only if changed: into the data book, forgets the list and
        the filled object, draws again when asked (even if unchanged), then
        calls `on_change(name, value)`."""
        changed = value != old
        if changed:
            self.data_book.set_field(name, value)
            self._list = None
            self._obj = None
        if draw:
            self._refresh()
        if changed and self.on_change:
            self.on_change(name, value)

    def _field(self, name):
        """The field called `name` in the current draw list (first match over
        the pages), or None."""
        for p in self._draw_list()["pages"]:
            for f in p.get("fields") or []:
                if f["name"] == name:
                    return f
        return None

    # --- the button of a date or picture field ---

    def _button_tap(self, i, f):
        """A click on the button of field `f`: ends any edit, then opens the
        calendar or the file dialog."""
        name = f["name"]
        if self._editing and self._box is not None:
            cur = self._editing[1]
            text = self._box.value or ""
            if (cur["name"] == name and cur["kind"] == "date"
                    and text != cur["value"] and read_date(text) is None):
                # Typed text that is no date, in the field of this very button:
                # it cannot be written and the picker replaces it, so no refusal is shown
                self._editing = None
                self._box = None
            elif not self._set(self._box, cur["name"], draw=False):
                return  # refused: that box stays and nothing opens
        # No editor is open now (or a choice list, which is only closed)
        self._editing = None
        self._box = None
        self._shift = False
        self._refresh()
        if f["kind"] == "date":
            self._open_calendar(name)
        else:
            self._open_file_dialog(name)

    def _picked(self, name, value):
        """A picker gave `value` for field `name`."""
        if self._editing and self._box is not None:
            if not self._set(self._box, self._editing[1]["name"], draw=False):
                # Refused: the typed text is dropped, the picked value wins
                self._editing = None
                self._box = None
        f = self._field(name)
        if f is None:
            return
        self._put(name, value, f["value"])

    def _open_calendar(self, name):
        page = self._mounted_page()
        if page is None or self._dialog is not None:
            return
        first, last = datetime.datetime(1900, 1, 1), datetime.datetime(2100, 12, 31)
        kw = {}
        f = self._field(name)
        day = read_date(f["value"] or "") if f else None
        if day:
            when = datetime.datetime.strptime(day, "%Y-%m-%d")
            if first <= when <= last:
                kw["value"] = when

        def changed(e):
            self._dialog = None
            v = e.control.value
            if v is not None:
                self._picked(name, _day(v))

        def dismissed(e):
            self._dialog = None

        picker = ft.DatePicker(first_date=first, last_date=last, on_change=changed,
                               on_dismiss=dismissed, **kw)
        self._dialog = picker
        try:
            page.show_dialog(picker)
        except Exception:
            self._dialog = None
            raise

    def _open_file_dialog(self, name):
        page = self._mounted_page()
        if page is None:
            return
        page.run_task(self._choose_file, name)

    async def _choose_file(self, name):
        if self._choosing:
            return
        self._choosing = True
        try:
            if self._file_picker is None:
                # A service registers with the page when it is made inside
                # a page task, so it is made here and kept
                self._file_picker = ft.FilePicker()
            files = await self._file_picker.pick_files(
                file_type=ft.FilePickerFileType.CUSTOM,
                allowed_extensions=["png", "jpg", "jpeg"],
                initial_directory=self._data_dir())
        finally:
            self._choosing = False
        if not files or not files[0].path:
            return
        self._picked(name, self._picture_value(files[0].path))

    def _data_dir(self):
        """The folder of the data file as an absolute path, or None (a book
        made in memory has no folder)."""
        src = self._data_src
        path = os.fspath(src) if _is_path(src) else getattr(self.data_book, "path", None)
        return os.path.dirname(os.path.abspath(path)) if path else None

    def _picture_value(self, path):
        """What is written for a chosen picture: the path relative to the data
        folder (with `/`) when it is inside that folder, so the data and its
        pictures can be moved together; otherwise the full path as given,
        because a chain of `..` breaks as soon as either one is moved."""
        base = self._data_dir()
        if base:
            base = os.path.realpath(base)
            full = os.path.realpath(os.path.abspath(path))
            try:
                inside = full != base and os.path.commonpath([base, full]) == base
            except ValueError:  # another drive on Windows
                inside = False
            if inside:
                return pathlib.PurePath(os.path.relpath(full, base)).as_posix()
        return path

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
