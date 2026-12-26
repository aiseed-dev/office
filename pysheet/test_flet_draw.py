"""Headless tests of the drawn controls of officework.flet (Flet's own window;
the flet_office package gives the same ones). They run under pytest and as a
script. Skipped (exit 0, says so) when flet is not installed."""

import asyncio
import datetime
import math
import os
import shutil
import subprocess
import sys
import tempfile
import types
import weakref
import zlib
import struct

try:
    import flet as ft
    import flet.canvas as cv
except ImportError:
    print("flet is not installed: skipped")
    sys.exit(0)

from officework._flet_draw import field_at, layers
from officework._flet_fonts import family_name, register

FAMILY = {0: "ow-test"}


def _text(**kw):
    it = {"type": "text", "x": 10.0, "baseline": 30.0, "top": 20.0, "text": "ab", "font": 0,
          "size": 10, "color": "#000000", "xs": [0, 6.0]}
    it.update(kw)
    return it


def _page(items):
    return {"size": [100, 100], "items": items, "fields": []}


def _texts(shapes):
    return [s for s in shapes if isinstance(s, cv.Text)]


def test_layers_order_and_counts():
    items = [
        {"type": "fill", "rect": [0, 0, 50, 50], "color": "#FFFFFF"},
        _text(text="abc", xs=[0, 6, 12]),
        {"type": "line", "from": [0, 1], "to": [5, 1], "width": 1, "color": "#000000"},
        _text(text="de", xs=[0, 6], clip=[5, 15, 40, 20]),
        {"type": "line", "from": [0, 90], "to": [50, 90], "width": 1, "color": "#000000"},
    ]
    bottom, clipped, top = layers(_page(items), FAMILY)
    # fill, 3 characters, the line before the last text; the last text is the clipped one
    assert [type(s).__name__ for s in bottom] == ["Rect", "Text", "Text", "Text", "Line"], bottom
    assert len(clipped) == 1
    assert len(top) == 1 and isinstance(top[0], cv.Line)


def test_clip_container_and_shift():
    z = 2.0
    bottom, clipped, top = layers(_page([_text(clip=[5, 15, 40, 20])]), FAMILY, z)
    assert bottom == [] and top == []
    c = clipped[0]
    assert isinstance(c, ft.Container)
    assert (c.left, c.top, c.width, c.height) == (10.0, 30.0, 80.0, 40.0)
    assert c.clip_behavior == ft.ClipBehavior.HARD_EDGE
    ts = _texts(c.content.shapes)
    assert len(ts) == 2
    # The first character: x = 10 - clip x 5, top = 20 - clip y 15, then scaled
    assert abs(ts[0].x - 5 * z) < 1e-9 and abs(ts[0].y - 5 * z) < 1e-9


def test_space_keeps_following_characters():
    it = _text(text="a b", xs=[0, 6, 9])
    bottom, _, _ = layers(_page([it]), FAMILY)
    ts = _texts(bottom)
    assert [t.value for t in ts] == ["a", "b"]
    assert abs(ts[1].x - 19.0) < 1e-9


def test_rotation_90_places_second_above_first():
    it = _text(text="ab", xs=[0, 10.0], rotation=90)
    bottom, _, _ = layers(_page([it]), FAMILY)
    a, b = _texts(bottom)
    assert b.y < a.y
    assert abs(a.x - b.x) < 1e-6


def test_no_xs_is_one_text():
    it = _text()
    del it["xs"]
    bottom, _, _ = layers(_page([it]), FAMILY)
    assert len(_texts(bottom)) == 1 and _texts(bottom)[0].value == "ab"


def test_missing_family_is_default_font():
    bottom, _, _ = layers(_page([_text()]), {0: None})
    assert _texts(bottom)[0].style.font_family is None


def test_field_at():
    p = {"fields": [{"name": "a", "rect": [10, 10, 20, 10]}]}
    assert field_at(p, 15, 15)["name"] == "a"
    assert field_at(p, 5, 5) is None
    assert field_at({}, 5, 5) is None


def test_family_name():
    a = family_name({"file": "/x/a.ttc", "index": 0})
    assert a == family_name({"file": "/x/a.ttc", "index": 0})
    assert a != family_name({"file": "/x/a.ttc", "index": 1})
    assert a != family_name({"file": "/x/b.ttc", "index": 0})
    assert a.startswith("ow-") and len(a) == 15


def _a_font_file():
    if not shutil.which("fc-list"):
        return None
    out = subprocess.run(["fc-list", ":", "file"], capture_output=True, text=True).stdout
    for line in out.splitlines():
        path = line.strip().rstrip(":").strip()
        if path and os.path.isfile(path):
            return path
    return None


def test_register():
    path = _a_font_file()
    if path is None:
        print("skip test_register (no font file found)")
        return
    dl = {"fonts": [{"id": 3, "file": path, "index": 0}, {"id": 4, "file": "/no/such.ttf", "index": 0},
                    {"id": 5, "file": "", "index": 0}]}
    page = types.SimpleNamespace(fonts={"keep": "/k.ttf"})
    fam = register(page, dl)
    assert fam[4] is None and fam[5] is None
    assert page.fonts[fam[3]] == path and page.fonts["keep"] == "/k.ttf"
    # Nothing new: page.fonts is not assigned again
    same = page.fonts
    register(page, dl)
    assert page.fonts is same
    # None at first
    page = types.SimpleNamespace(fonts=None)
    register(page, dl)
    assert len(page.fonts) == 1


def _a_collection():
    """A .ttc file of this machine with at least two faces, or None."""
    import struct
    if not shutil.which("fc-list"):
        return None
    out = subprocess.run(["fc-list", ":", "file"], capture_output=True, text=True).stdout
    for line in sorted(set(out.splitlines())):
        path = line.strip().rstrip(":").strip()
        if path.lower().endswith(".ttc") and os.path.isfile(path):
            with open(path, "rb") as f:
                head = f.read(12)
            if head[:4] == b"ttcf" and struct.unpack(">I", head[8:12])[0] >= 2:
                return path
    return None


def test_a_later_face_of_a_collection_gets_its_own_file():
    import struct
    from officework import _flet_fonts as _fonts
    assert _fonts.one_face(b"OTTO" + bytes(100), 1) is None, "not a collection"
    ttc = _a_collection()
    if ttc is None:
        print("skip test_a_later_face_of_a_collection_gets_its_own_file: no .ttc with two faces here")
        return
    with open(ttc, "rb") as f:
        data = f.read()
    face = _fonts.one_face(data, 1)
    assert face[:4] != b"ttcf" and _fonts.one_face(data, 10 ** 6) is None
    # Every table of the new directory lies inside the new file and holds
    # the bytes the collection's directory points at
    (off,) = struct.unpack_from(">I", data, 12 + 4)
    (n,) = struct.unpack_from(">H", face, 4)
    assert n == struct.unpack_from(">H", data, off + 4)[0] > 0
    for i in range(n):
        tag, _, t_off, t_len = struct.unpack_from(">4sIII", face, 12 + 16 * i)
        tag0, _, o_off, o_len = struct.unpack_from(">4sIII", data, off + 12 + 16 * i)
        assert tag == tag0 and t_len == o_len and t_off + t_len <= len(face)
        assert face[t_off:t_off + t_len] == data[o_off:o_off + o_len]
    with tempfile.TemporaryDirectory() as d:
        old = _fonts.cache_dir
        _fonts.cache_dir = lambda: os.path.join(d, "fonts")
        try:
            page = types.SimpleNamespace(fonts=None)
            dl = {"fonts": [{"id": 0, "file": ttc, "index": 0}, {"id": 1, "file": ttc, "index": 1}]}
            fam = _fonts.register(page, dl)
            assert page.fonts[fam[0]] == os.path.abspath(ttc), "the first face is the collection itself"
            cut = page.fonts[fam[1]]
            assert cut != ttc and os.path.dirname(cut) == os.path.join(d, "fonts")
            with open(cut, "rb") as f:
                assert f.read() == face
            # The second time the file is found, not written again
            before = os.stat(cut).st_mtime_ns
            assert _fonts.face_file(ttc, 1) == cut and os.stat(cut).st_mtime_ns == before
        finally:
            _fonts.cache_dir = old


def _engine():
    try:
        import officework
        from officework import doc, sheet  # noqa: F401
    except Exception as e:  # a load error of the extension, or not installed
        return None, f"cannot import officework: {e}"
    print("officework:", officework.__file__)
    return officework, None


def _make_files(d):
    from officework import doc
    from officework.openpyxl import Workbook
    wb = Workbook()
    ws = wb.active
    ws["A1"] = "Hello world"
    ws["B2"] = 42
    x = os.path.join(d, "a.xlsx")
    wb.save(x)
    dx = os.path.join(d, "a.docx")
    D = doc.Doc()
    D.add_paragraph("Hello document")
    D.save(dx)
    return x, dx


def test_engine_sheet_to_shapes():
    ow, why = _engine()
    if ow is None:
        print("skip test_engine_sheet_to_shapes:", why)
        return
    from officework.flet import Sheet
    with tempfile.TemporaryDirectory() as d:
        x, _ = _make_files(d)
        sh = Sheet(x)
        dl = sh._draw_list()
        texts = [it for p in dl["pages"] for it in p["items"] if it["type"] == "text"]
        if not texts or "xs" not in texts[0]:
            print("skip test_engine_sheet_to_shapes: this officework has no xs in its draw list")
            return
        family = {f["id"]: None for f in dl["fonts"]}
        n_shapes = 0
        for p in dl["pages"]:
            b, c, t = layers(p, family)
            n_shapes += len(_texts(b)) + sum(len(_texts(k.content.shapes)) for k in c) + len(_texts(t))
        want = sum(1 for it in texts for ch in it["text"] if not ch.isspace())
        assert n_shapes >= want > 0, (n_shapes, want)
        assert sh.page_count == len(dl["pages"])


def test_construct_headless():
    ow, why = _engine()
    if ow is None:
        print("skip test_construct_headless:", why)
        return
    from officework import doc, sheet
    from officework.flet import Doc, Form, Sheet
    with tempfile.TemporaryDirectory() as d:
        x, dx = _make_files(d)
        assert Doc(dx).zoom == 1.0 and Doc(dx, zoom=1.5).zoom == 1.5
        assert Doc(dx).spacing == 16
        Sheet(x)
        Sheet(sheet.Book.open(x), zoom=0.8)
        f = Form(x, x, on_change=lambda n, v: None)
        assert f.data_book is not None
        Form(doc.Doc.open(dx), sheet.Book.open(x))
        # Pages are built at mount, so nothing is drawn yet
        assert Doc(dx).controls == []
        # Without a page, reload does not raise either
        s = Sheet(x)
        s.reload()


FORM_ADOC = """= form

.Sheet1
|===
|Name |{name}
|Town |{town}
|===
"""

DATA_ADOC = """= data

.basic
[cols="1,3"]
|===
|name |Yamada
|town |Tokyo
|===
"""


class _Page:
    """A stand-in for the Flet page: a font table, and tasks that run at once."""

    def __init__(self):
        self.fonts = None
        self.updates = 0
        self.dialogs = []  # what show_dialog was given

    def update(self):
        self.updates += 1

    def show_dialog(self, d):
        self.dialogs.append(d)

    def run_task(self, handler, *args):
        import asyncio
        asyncio.run(handler(*args))


def _mounted_form(d, log, form_text=None, data_text=None, **kwargs):
    """A Form that believes it is on a page, with the font waits set to zero."""
    from officework import _flet_view as _view
    from officework.flet import Form
    _view._FONT_WAITS = (0, 0)
    fp, dp = os.path.join(d, "f.form.adoc"), os.path.join(d, "d.sheet.adoc")
    with open(fp, "w", encoding="utf-8") as f:
        f.write(form_text or FORM_ADOC)
    with open(dp, "w", encoding="utf-8") as f:
        f.write(data_text or DATA_ADOC)
    form = Form(fp, dp, on_change=lambda n, v: log.append((n, v)), **kwargs)
    page = _Page()
    form._mounted_page = lambda: page
    form.update = lambda: None
    form.did_mount()
    return form, page


def _tap_event(form, name):
    f = next(f for f in form._draw_list()["pages"][0]["fields"] if f["name"] == name)
    x, y, w, h = f["rect"]
    return types.SimpleNamespace(local_position=types.SimpleNamespace(x=x + w / 2, y=y + h / 2))


def _value(form, name):
    return next(f["value"] for f in form._draw_list()["pages"][0]["fields"] if f["name"] == name)


def test_form_edit_with_enter():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_edit_with_enter:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        log = []
        form, page = _mounted_form(d, log)
        assert len(form.controls) == form.page_count == 1
        stack = form.controls[0]
        assert _value(form, "name") == "Yamada" and form.missing == []
        form._tap(0, _tap_event(form, "name"))
        box = form._box
        assert form._editing[1]["name"] == "name" and box.value == "Yamada"
        assert form.controls[0] is stack, "the page stack stays while the page is drawn again"
        box.value = "Sato"
        box.on_submit(None)
        assert log == [("name", "Sato")] and form._editing is None and form._box is None
        assert _value(form, "name") == "Sato"
        # Enter is followed by a blur of the same box: it must not write again
        box.on_blur(None)
        assert log == [("name", "Sato")]
        assert form.controls[0] is stack


def test_form_click_on_another_field_keeps_the_value():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_click_on_another_field_keeps_the_value:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        log = []
        form, page = _mounted_form(d, log)
        form._tap(0, _tap_event(form, "name"))
        first = form._box
        first.value = "Sato"
        # The click on the other field arrives before the first box's blur
        form._tap(0, _tap_event(form, "town"))
        assert log == [("name", "Sato")]
        assert form._editing[1]["name"] == "town" and form._box is not first
        first.on_blur(None)  # late, from a box that is gone
        assert log == [("name", "Sato")] and form._editing[1]["name"] == "town"
        assert _value(form, "town") == "Tokyo"
        # A click outside every field ends the edit and opens no box
        form._box.value = "Osaka"
        form._tap(0, types.SimpleNamespace(local_position=types.SimpleNamespace(x=1, y=1)))
        assert log == [("name", "Sato"), ("town", "Osaka")] and form._editing is None
        assert form.data_book is not None and _value(form, "town") == "Osaka"


def _long_doc(paragraphs=300, first="Hello document"):
    from officework import doc
    D = doc.Doc()
    D.add_paragraph(first)
    for i in range(paragraphs):
        D.add_paragraph(f"Paragraph {i}")
    return D


def _mount(control, height=None):
    """Makes a control believe it is on a stand-in page (of this height)."""
    from officework import _flet_view as _view
    _view._FONT_WAITS = (0, 0)
    page = _Page()
    if height is not None:
        page.height = height
    control._mounted_page = lambda: page
    control.update = lambda: None
    control.did_mount()
    return page


def _drawn(part):
    return {i for i, layer in enumerate(part._layers) if layer.controls}


def _canvases(layer):
    return [c.content if isinstance(c, ft.Container) else c for c in layer.controls]


def test_pages_without_scroll_are_all_drawn():
    ow, why = _engine()
    if ow is None:
        print("skip test_pages_without_scroll_are_all_drawn:", why)
        return
    from officework.flet import Doc
    part = Doc(_long_doc())
    _mount(part)
    assert part.page_count >= 4
    assert _drawn(part) == set(range(part.page_count)) == part._done


def test_scrolling_control_draws_the_pages_near_the_view():
    ow, why = _engine()
    if ow is None:
        print("skip test_scrolling_control_draws_the_pages_near_the_view:", why)
        return
    from officework.flet import Doc
    seen = []
    part = Doc(_long_doc(), scroll=ft.ScrollMode.AUTO, on_scroll=seen.append)
    _mount(part, height=500)
    n = part.page_count
    assert n >= 4
    dl = part._draw_list()
    tops = part._tops(dl)
    assert tops[1] == dl["pages"][0]["size"][1] + 16
    near = {i for i, t in enumerate(tops) if t <= 1000}
    assert 0 in near and n - 1 not in near
    assert _drawn(part) == near == part._done
    assert len(part.controls) == n, "white paper for every page"
    # Scroll to the last page
    last = n - 1
    e = types.SimpleNamespace(pixels=tops[last], viewport_dimension=500)
    part._scrolled(e)
    assert seen == [e], "the caller's handler gets the event"
    assert last in _drawn(part) and 0 not in _drawn(part)
    assert _drawn(part) == part._done == part._wanted(dl)
    assert part.controls[0].controls[1].controls == [], "the empty page is white paper still"
    # An event without numbers leaves the view as it is
    part._scrolled(types.SimpleNamespace(pixels=None, viewport_dimension=None))
    assert part._view == (tops[last], tops[last] + 500)
    # A draw again keeps to the view
    part._draw()
    assert last in _drawn(part) and 0 not in _drawn(part)


def test_scroll_handler_that_is_a_coroutine_is_scheduled():
    ow, why = _engine()
    if ow is None:
        print("skip test_scroll_handler_that_is_a_coroutine_is_scheduled:", why)
        return
    from officework.flet import Doc
    seen = []

    async def handler(e):
        seen.append(e)

    part = Doc(_long_doc(), scroll=ft.ScrollMode.AUTO, on_scroll=handler)
    _mount(part, height=500)
    e = types.SimpleNamespace(pixels=0, viewport_dimension=500)
    part._scrolled(e)
    assert seen == [e]


def test_paint_again_adds_one_shape_to_each_canvas():
    ow, why = _engine()
    if ow is None:
        print("skip test_paint_again_adds_one_shape_to_each_canvas:", why)
        return
    from officework.flet import Doc
    part = Doc(_long_doc(), scroll=ft.ScrollMode.AUTO)
    _mount(part, height=500)
    before = {i: [len(c.shapes) for c in _canvases(part._layers[i])] for i in _drawn(part)}
    assert before and all(before.values())
    part._paint_again()
    assert {i: [len(c.shapes) - 1 for c in _canvases(part._layers[i])] for i in _drawn(part)} == before
    for i in _drawn(part):
        for c in _canvases(part._layers[i]):
            assert isinstance(c.shapes[-1], cv.Rect)
    assert _drawn(part) == part._done


def test_open_editor_keeps_its_page_when_the_view_goes_far():
    ow, why = _engine()
    if ow is None:
        print("skip test_open_editor_keeps_its_page_when_the_view_goes_far:", why)
        return
    from officework.flet import Form
    with tempfile.TemporaryDirectory() as d:
        dp = os.path.join(d, "d.sheet.adoc")
        with open(dp, "w", encoding="utf-8") as f:
            f.write(DATA_ADOC)
        form = Form(_long_doc(first="Name: {name}"), dp, scroll=ft.ScrollMode.AUTO)
        _mount(form, height=500)
        n = form.page_count
        if n < 4 or not form._draw_list()["pages"][0]["fields"]:
            print("skip test_open_editor_keeps_its_page_when_the_view_goes_far: no multi-page form")
            return
        form._tap(0, _tap_event(form, "name"))
        assert form._editing[0] == 0 and form._keep() == {0}
        far = form._tops(form._draw_list())[n - 1]
        form._scrolled(types.SimpleNamespace(pixels=far, viewport_dimension=500))
        assert n - 1 in _drawn(form) and 0 in _drawn(form), "page 0 stays for the editor"
        # the editor: Container > Column > [KeyboardListener > frame > TextField, the date example]
        assert form._box in [c.content.controls[0].content.content for c in form.controls[0].controls
                             if isinstance(c, ft.Container) and isinstance(c.content, ft.Column)
                             and isinstance(c.content.controls[0], ft.KeyboardListener)]
        # The edit ends: the page is emptied at the next scroll event
        form._box.value = "Sato"
        form._box.on_submit(None)
        form._scrolled(types.SimpleNamespace(pixels=far, viewport_dimension=500))
        assert 0 not in _drawn(form)


FIELDS_FORM = """= form

.Sheet1
|===
|屋号 |{屋号} |
|青色申告 |{青色申告:する・しない} |
|区分 |{区分=開業}開業 |{区分=廃業}廃業
|届出日 |{届出日.年}年{届出日.月}月{届出日.日}日 |
|備考 |{備考} |
|===
"""

FIELDS_DATA = """= data

.basic
[cols="1,3"]
|===
|屋号 |みほん商店
|青色申告 |する
|区分 |開業
|届出日 |2026-09-24
|備考 |
|===
"""


def _fields_form(d, log, **kwargs):
    return _mounted_form(d, log, FIELDS_FORM, FIELDS_DATA, **kwargs)[0]


def _marks_canvases(form, i=0):
    return [c for c in form._layers[i].controls
            if isinstance(c, cv.Canvas) and c.shapes and all(isinstance(r, cv.Rect) for r in c.shapes)
            and all(r.paint.color == ft.Colors.with_opacity(0.10, ft.Colors.BLUE_700) for r in c.shapes)]


def test_form_marks_over_the_fields():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_marks_over_the_fields:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        form = _fields_form(d, [])
        fields = form._draw_list()["pages"][0]["fields"]
        assert len(fields) == 5
        # The marks canvas is the last control: a date's button icon is drawn only next to its open box
        last = form._layers[0].controls[-1]
        # The mount ran `_paint_again` once (zero font waits): one empty rect follows the marks
        assert isinstance(last, cv.Canvas) and len(last.shapes) == len(fields) + 1
        z = form.zoom
        assert (last.shapes[-1].width, last.shapes[-1].height) == (0, 0)
        for r, f in zip(last.shapes, fields):
            x, y, w, h = f["rect"]
            assert isinstance(r, cv.Rect)
            # one pixel in on every side
            assert (r.x, r.y, r.width, r.height) == (x * z + 1, y * z + 1, w * z - 2, h * z - 2)
        buttons = len(_icons(form))
        assert buttons == 0
        n = len(form._layers[0].controls)
        # A paint-again appends one empty rect to the marks canvas like any other
        form._paint_again()
        assert len(last.shapes) == len(fields) + 2
    with tempfile.TemporaryDirectory() as d:
        off = _fields_form(d, [], show_fields=False)
        assert len(off._layers[0].controls) == n - 1 - buttons
        assert not _marks_canvases(off)


def test_form_choice_list_writes_the_option():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_choice_list_writes_the_option:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        log = []
        form = _fields_form(d, log)
        form._tap(0, _tap_event(form, "青色申告"))
        over = form.controls[0].controls[form.controls[0]._fixed_count:]
        assert len(over) == 1 and isinstance(over[0], ft.Container) and not isinstance(over[0], ft.TextField)
        assert form._box is None and form._editing[1]["name"] == "青色申告"
        rows = over[0].content.controls
        assert len(rows) == 3
        assert [r.bgcolor for r in rows] == [ft.Colors.BLUE_50, ft.Colors.WHITE, ft.Colors.WHITE]
        assert rows[-1].content.value == "\u2014"
        rows[1].on_click(None)
        assert _value(form, "青色申告") == "しない"
        assert log == [("青色申告", "しない")] and form._editing is None
        # Open again and clear the choice
        form._tap(0, _tap_event(form, "青色申告"))
        over = form.controls[0].controls[form.controls[0]._fixed_count:]
        stale = over[0].content.controls
        assert stale[1].bgcolor == ft.Colors.BLUE_50
        stale[-1].on_click(None)
        assert _value(form, "青色申告") == "" and log[-1] == ("青色申告", "")
        n = len(log)
        # A late click on a list that is gone changes nothing
        stale[0].on_click(None)
        assert len(log) == n and _value(form, "青色申告") == "" and form._editing is None
        # The same option again is not written
        form._tap(0, _tap_event(form, "青色申告"))
        form.controls[0].controls[form.controls[0]._fixed_count].content.controls[-1].on_click(None)
        assert len(log) == n


def test_form_click_elsewhere_closes_the_choice_list():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_click_elsewhere_closes_the_choice_list:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        log = []
        form = _fields_form(d, log)
        form._tap(0, _tap_event(form, "青色申告"))
        form._tap(0, _tap_event(form, "屋号"))
        assert log == [] and _value(form, "青色申告") == "する"
        assert form._editing[1]["name"] == "屋号" and isinstance(form._box, ft.TextField)


def test_form_choice_list_near_the_bottom_opens_above():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_choice_list_near_the_bottom_opens_above:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        form = _fields_form(d, [])
        p = form._draw_list()["pages"][0]
        z = form.zoom
        f = {"kind": "choice", "name": "x", "options": ["a", "b"], "value": "",
             "rect": [50.0, p["size"][1] - 30, 54.0, 19.84]}
        c = form._choices(f, p)
        assert c.top < f["rect"][1] * z
        f["rect"] = [50.0, 100.0, 54.0, 19.84]
        assert form._choices(f, p).top == (100.0 + 19.84) * z


def test_form_unchanged_text_is_not_written():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_unchanged_text_is_not_written:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        log = []
        form = _fields_form(d, log)
        calls = []
        real = form.data_book.set_field
        try:
            form.data_book.set_field = lambda *a: (calls.append(a), real(*a))[1]
            counted = True
        except AttributeError:
            counted = False
        form._tap(0, _tap_event(form, "屋号"))
        form._box.on_submit(None)
        assert log == [] and form._editing is None and form._box is None
        if counted:
            assert calls == []
        else:
            print("note: set_field cannot be wrapped; checked through the log only")


def _key(name):
    return types.SimpleNamespace(key=name)


def test_form_tab_writes_and_moves_to_the_next_typed_field():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_tab_writes_and_moves_to_the_next_typed_field:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        log = []
        form = _fields_form(d, log)
        form._tap(0, _tap_event(form, "屋号"))
        old = form._box
        old.value = "新しい店"
        form._key_down(_key("Tab"))
        assert log == [("屋号", "新しい店")]
        assert form._editing[1]["name"] == "届出日", "the choice fields are skipped"
        assert isinstance(form._box, ft.TextField) and form._box is not old
        assert form._box.value == form._editing[1]["value"]
        old.on_blur(None)
        assert log == [("屋号", "新しい店")] and form._editing[1]["name"] == "届出日"
        # Without a change nothing is written, and it still moves
        form._key_down(_key("Tab"))
        assert log == [("屋号", "新しい店")] and form._editing[1]["name"] == "備考"
        # After the last field it wraps to the first
        form._key_down(_key("Tab"))
        assert form._editing[1]["name"] == "屋号" and len(log) == 1


def test_form_shift_tab_moves_back():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_shift_tab_moves_back:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        log = []
        form = _fields_form(d, log)
        form._tap(0, _tap_event(form, "届出日"))
        form._key_down(_key("Shift Left"))
        form._key_down(_key("Tab"))
        assert form._editing[1]["name"] == "屋号" and log == []
        form._key_down(_key("Tab"))  # Shift still held: wraps to the last
        assert form._editing[1]["name"] == "備考"
        form._key_up(_key("Shift Left"))
        form._key_down(_key("Tab"))
        assert form._editing[1]["name"] == "屋号"
        form._key_down(_key("Tab"))
        assert form._editing[1]["name"] == "届出日"


def test_form_escape_closes_without_writing():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_escape_closes_without_writing:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        log = []
        form = _fields_form(d, log)
        before = _value(form, "屋号")
        form._tap(0, _tap_event(form, "屋号"))
        old = form._box
        old.value = "消える"
        form._key_down(_key("Escape"))
        assert form._editing is None and form._box is None and log == []
        assert _value(form, "屋号") == before
        old.on_blur(None)
        assert log == [] and _value(form, "屋号") == before


def test_form_editor_is_a_placed_keyboard_listener():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_editor_is_a_placed_keyboard_listener:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        form = _fields_form(d, [])
        form._tap(0, _tap_event(form, "屋号"))
        f = form._editing[1]
        over = form._over(0, form._draw_list()["pages"][0])
        assert len(over) == 1 and isinstance(over[0], ft.Container)
        z = form.zoom
        assert (over[0].left, over[0].top) == (f["rect"][0] * z, f["rect"][1] * z)
        listener, note = over[0].content.controls
        # the frame is as large as the field, white, and holds the box
        frame = listener.content
        assert isinstance(listener, ft.KeyboardListener) and frame is form._frame and frame.content is form._box
        assert (frame.width, frame.height) == (f["rect"][2] * z, max(f["rect"][3] * z, 18 * z))
        assert frame.bgcolor == ft.Colors.WHITE and frame.border == ft.Border.all(1, ft.Colors.BLUE_700)
        assert note is form._note and not note.visible


def test_form_keys_without_an_editor_do_nothing():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_keys_without_an_editor_do_nothing:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        log = []
        form = _fields_form(d, log)
        for k in ("Tab", "Escape", "Shift Left", "A"):
            form._key_down(_key(k))
        form._key_up(_key("Shift Left"))
        assert form._editing is None and form._box is None and log == []
        # A choice list has no box: Tab does nothing there either
        form._tap(0, _tap_event(form, "青色申告"))
        form._key_down(_key("Tab"))
        assert form._editing[1]["name"] == "青色申告" and log == []


def test_read_date():
    from officework._flet_dates import read_date
    table = {
        "2026-9-5": "2026-09-05", "2026/9/5": "2026-09-05", "2026.9.5": "2026-09-05",
        "2026-09/05": "2026-09-05", "2026年9月5日": "2026-09-05", "2026年9月5": "2026-09-05",
        "令和8年9月5日": "2026-09-05", "令和8年9月5": "2026-09-05", "令和元年5月1日": "2019-05-01",
        "平成31年4月30日": "2019-04-30", "昭和64年1月7日": "1989-01-07",
        "大正15年12月25日": "1926-12-25", "明治45年7月30日": "1912-07-30",
        "R8.9.5": "2026-09-05", "R8/9/5": "2026-09-05", "R8-9-5": "2026-09-05",
        "r8.9.5": "2026-09-05", "H31.4.30": "2019-04-30", "s64.1.7": "1989-01-07",
        "T15.12.25": "1926-12-25", "M45.7.30": "1912-07-30",
        "２０２６／９／５": "2026-09-05", "2026年 9月 5日": "2026-09-05", " 2026 - 9 - 5 ": "2026-09-05",
        "": "", "  ": "",
        "abc": None, "2026-13-01": None, "2026-02-30": None, "9/5": None,
        "令和8年": None, "20260905": None,
    }
    for text, want in table.items():
        assert read_date(text) == want, (text, read_date(text), want)


def _date_form(d, log):
    form = _fields_form(d, log)
    asked = []
    form._focus = asked.append
    return form, asked


def test_form_date_is_read_and_written():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_date_is_read_and_written:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        log = []
        form, asked = _date_form(d, log)
        form._tap(0, _tap_event(form, "届出日"))
        box = form._box
        box.value = "令和8年9月5日"
        box.on_submit(None)
        assert _value(form, "届出日") == "2026-09-05" and log == [("届出日", "2026-09-05")]
        assert form._editing is None and form._box is None and asked == []


def test_form_refused_date_keeps_the_editor():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_refused_date_keeps_the_editor:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        log = []
        form, asked = _date_form(d, log)
        form._tap(0, _tap_event(form, "届出日"))
        box = form._box
        box.value = "abc"
        box.on_submit(None)
        assert log == [] and _value(form, "届出日") == "2026-09-24"
        assert form._editing[1]["name"] == "届出日" and form._box is box
        assert form._note.visible and form._note.content.value == "2026-09-24" and asked == [box]
        assert form._frame.border == ft.Border.all(1, ft.Colors.RED_700)
        editing = form._editing
        form._key_down(_key("Tab"))
        assert form._editing is editing and form._box is box and log == []
        form._tap(0, _tap_event(form, "屋号"))
        assert form._editing is editing and form._box is box and log == []
        box.value = "2026/10/1"
        form._key_down(_key("Tab"))
        assert log == [("届出日", "2026-10-01")] and _value(form, "届出日") == "2026-10-01"
        assert form._editing[1]["name"] == "備考"


def test_form_escape_after_a_refused_date():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_escape_after_a_refused_date:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        log = []
        form, asked = _date_form(d, log)
        form._tap(0, _tap_event(form, "届出日"))
        form._box.value = "abc"
        form._box.on_submit(None)
        form._key_down(_key("Escape"))
        assert form._editing is None and form._box is None and log == []
        assert _value(form, "届出日") == "2026-09-24"


def test_form_untouched_date_is_not_rewritten():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_untouched_date_is_not_rewritten:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        log = []
        form, asked = _date_form(d, log)
        form.data_book.set_field("届出日", "2026/9/5")
        form.reload()
        form._tap(0, _tap_event(form, "届出日"))
        form._box.on_submit(None)
        assert log == [] and _value(form, "届出日") == "2026/9/5" and form._editing is None


def test_form_cleared_date_writes_empty():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_cleared_date_writes_empty:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        log = []
        form, asked = _date_form(d, log)
        form._tap(0, _tap_event(form, "届出日"))
        form._box.value = ""
        form._box.on_submit(None)
        assert log == [("届出日", "")] and form._editing is None


def test_form_text_field_takes_any_text():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_text_field_takes_any_text:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        log = []
        form, asked = _date_form(d, log)
        form._tap(0, _tap_event(form, "屋号"))
        form._box.value = "abc"
        form._box.on_submit(None)
        assert log == [("屋号", "abc")] and asked == []


# --- an outer scroller (the page's View or a Column with scroll) ---

def _put_in(child, parent):
    """Puts `child` inside `parent` the way Flet records it: a weak link to the
    parent, which the caller keeps alive. Both supported Flet versions do it so."""
    child._parent = weakref.ref(parent)
    return parent


def _scroll_event(pixels, viewport, total):
    return types.SimpleNamespace(pixels=pixels, viewport_dimension=viewport,
                                 max_scroll_extent=total - viewport)


def _page_height(part, dl):
    tops = part._tops(dl)
    return tops[-1] + dl["pages"][-1]["size"][1] * part.zoom


def test_outer_column_scroll_draws_the_pages_near_the_view():
    ow, why = _engine()
    if ow is None:
        print("skip test_outer_column_scroll_draws_the_pages_near_the_view:", why)
        return
    from officework.flet import Doc
    part = Doc(_long_doc())
    outer = _put_in(part, ft.Column(scroll=ft.ScrollMode.AUTO))
    _mount(part, height=500)
    n = part.page_count
    assert n >= 4
    dl = part._draw_list()
    tops = part._tops(dl)
    watch = outer._flet_office_watch
    assert outer.on_scroll == watch.event and part._watch is watch and watch.last is None
    # No event yet: the scroller is at its start
    near = {i for i, t in enumerate(tops) if t <= 1000}
    assert _drawn(part) == near == part._done and n - 1 not in near
    # Far down, with no other content in the scrolled area
    last = n - 1
    height = _page_height(part, dl)
    outer.on_scroll(_scroll_event(tops[last], 500, height))
    assert watch.last == (tops[last], 500, height)
    assert last in _drawn(part) and 0 not in _drawn(part)
    assert _drawn(part) == part._done == part._wanted(dl)
    assert part.controls[0].controls[1].controls == [], "the empty page is white paper"
    # The same position with 500 pixels of other content: a page that is
    # inside the range only because of the slack comes back
    k = last - 2
    bottom = tops[k] + dl["pages"][k]["size"][1]
    assert tops[last] - 1000 <= bottom < tops[last] - 500
    assert k not in _drawn(part)
    outer.on_scroll(_scroll_event(tops[last], 500, height + 500))
    assert k in _drawn(part) and last in _drawn(part)
    assert _drawn(part) == part._done
    # A draw again keeps to the last event
    part._draw()
    assert k in _drawn(part) and 0 not in _drawn(part)


def test_outer_handler_of_the_app_is_still_called():
    ow, why = _engine()
    if ow is None:
        print("skip test_outer_handler_of_the_app_is_still_called:", why)
        return
    from officework.flet import Doc
    seen = []
    part = Doc(_long_doc())
    outer = _put_in(part, ft.Column(scroll=ft.ScrollMode.AUTO, on_scroll=seen.append))
    _mount(part, height=500)
    e = _scroll_event(0, 500, 5000)
    outer.on_scroll(e)
    assert seen == [e]
    # The app sets another handler after us: it is taken and ours is put back
    other = []
    outer.on_scroll = other.append
    part._draw()
    assert outer.on_scroll == outer._flet_office_watch.event
    outer.on_scroll(e)
    assert other == [e] and seen == [e]

    async def handler(ev):
        seen.append(("async", ev))

    part2 = Doc(_long_doc())
    outer2 = _put_in(part2, ft.Column(scroll=ft.ScrollMode.AUTO, on_scroll=handler))
    _mount(part2, height=500)
    outer2.on_scroll(e)
    assert seen[-1] == ("async", e)


def test_outer_scroller_choice():
    ow, why = _engine()
    if ow is None:
        print("skip test_outer_scroller_choice:", why)
        return
    from officework.flet import Doc
    # A Row that scrolls sideways is passed over
    part = Doc(_long_doc())
    row = _put_in(part, ft.Row(scroll=ft.ScrollMode.AUTO))
    col = _put_in(row, ft.Column(scroll=ft.ScrollMode.AUTO))
    _mount(part, height=500)
    assert part._watch is not None and part._watch.scroller() is col
    assert row.on_scroll is None
    # A Column without scroll is passed over too
    plain = Doc(_long_doc())
    c1 = _put_in(plain, ft.Column())
    c2 = _put_in(c1, ft.Column(scroll=ft.ScrollMode.AUTO))
    _mount(plain, height=500)
    assert plain._watch.scroller() is c2
    # A ListView: unknown way of scrolling, every page is drawn, nothing is watched
    lv = Doc(_long_doc())
    lst = _put_in(lv, ft.ListView())
    _put_in(lst, ft.Column(scroll=ft.ScrollMode.AUTO))
    _mount(lv, height=500)
    assert lv._watch is None and lst.on_scroll is None
    assert _drawn(lv) == set(range(lv.page_count))
    # Nothing around it
    alone = Doc(_long_doc())
    _mount(alone, height=500)
    assert alone._watch is None and _drawn(alone) == set(range(alone.page_count))


def test_outer_watch_is_left_at_unmount():
    ow, why = _engine()
    if ow is None:
        print("skip test_outer_watch_is_left_at_unmount:", why)
        return
    from officework.flet import Doc
    seen = []

    def handler(e):
        seen.append(e)

    a, b = Doc(_long_doc()), Doc(_long_doc())
    outer = ft.Column(scroll=ft.ScrollMode.AUTO, on_scroll=handler)
    _put_in(a, outer)
    _put_in(b, outer)
    _mount(a, height=500)
    _mount(b, height=500)
    assert a._watch is b._watch is outer._flet_office_watch
    a.will_unmount()
    assert a._watch is None and outer.on_scroll == outer._flet_office_watch.event
    b.will_unmount()
    assert b._watch is None and outer.on_scroll == handler
    assert not hasattr(outer, "_flet_office_watch")


def test_own_scroll_wins_over_an_outer_one():
    ow, why = _engine()
    if ow is None:
        print("skip test_own_scroll_wins_over_an_outer_one:", why)
        return
    from officework.flet import Doc
    part = Doc(_long_doc(), scroll=ft.ScrollMode.AUTO)
    outer = _put_in(part, ft.Column(scroll=ft.ScrollMode.AUTO))
    _mount(part, height=500)
    assert part._watch is None and outer.on_scroll is None
    assert not hasattr(outer, "_flet_office_watch")
    assert _drawn(part) != set(range(part.page_count))


# --- the button of a date or picture field ---

def test_button_zone():
    d = {"kind": "date", "name": "x", "value": "", "rect": [100.0, 50.0, 90.0, 20.0]}
    assert _button_of(d) == (174.0, 50.0, 16.0, 20.0)
    assert _button_of({**d, "kind": "image"}) == (174.0, 50.0, 16.0, 20.0)
    narrow = {**d, "rect": [10.0, 5.0, 30.0, 12.0]}
    assert _button_of(narrow) == (30.0, 5.0, 10.0, 12.0)
    for kind in ("text", "multiline", "choice"):
        assert _button_of({**d, "kind": kind}) is None


def _button_of(f):
    from officework._flet_view import _button
    return _button(f)


def _icons(form, i=0):
    return [c for c in form._layers[i].controls
            if isinstance(c, ft.Container) and isinstance(c.content, ft.Icon)]


def _button_event(form, name, inside=True):
    f = next(f for f in form._draw_list()["pages"][0]["fields"] if f["name"] == name)
    x, y, w, h = _button_of(f)
    return types.SimpleNamespace(local_position=types.SimpleNamespace(
        x=(x + w / 2 if inside else x - 1) * form.zoom, y=(y + h / 2) * form.zoom))


def _field_of(form, name):
    return next(f for f in form._draw_list()["pages"][0]["fields"] if f["name"] == name)


def test_form_date_button_icon_and_editor_width():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_date_button_icon_and_editor_width:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        form = _fields_form(d, [], zoom=1.5)
        z = form.zoom
        f = _field_of(form, "届出日")
        bx, by, bw, bh = _button_of(f)
        # Over the closed field no icon is drawn: it would cover the end of the date
        assert _icons(form) == []
        # The editor leaves the zone free, and the icon is drawn there
        e = _tap_event(form, "届出日")
        e.local_position.x *= z  # the event is in pixels
        e.local_position.y *= z
        form._tap(0, e)
        over = form._over(0, form._draw_list()["pages"][0])
        assert over[0].content.controls[0].content.width == (f["rect"][2] - bw) * z
        icons = _icons(form)
        assert len(icons) == 1
        edited = icons[0]
        assert (edited.left, edited.top, edited.width, edited.height) == (bx * z, by * z, bw * z, bh * z)
        assert edited.content.icon == ft.Icons.CALENDAR_MONTH
        assert edited.content.size <= min(edited.width, edited.height)
        assert edited.bgcolor == ft.Colors.WHITE and edited.border == ft.Border.all(1, ft.Colors.BLUE_700)
        assert edited.content.color == ft.Colors.BLUE_700
        assert isinstance(form._layers[0].controls[-2], cv.Canvas), "the marks stay first"
    with tempfile.TemporaryDirectory() as d:
        off = _fields_form(d, [], show_fields=False)
        assert _icons(off) == [] and not _marks_canvases(off)
        off._tap(0, _tap_event(off, "届出日"))
        icons = _icons(off)
        assert len(icons) == 1 and icons[0].bgcolor == ft.Colors.WHITE
        assert icons[0].border == ft.Border.all(1, ft.Colors.BLUE_700)
        assert icons[0].content.color == ft.Colors.BLUE_700
        # Another field's editor shows no icon
        off._tap(0, _tap_event(off, "屋号"))
        assert _icons(off) == []


def _local_midnight_utc(y, m, d):
    return datetime.datetime(y, m, d).astimezone().astimezone(datetime.timezone.utc)


def _ok(picker, value):
    picker.value = value
    picker.on_change(types.SimpleNamespace(control=picker))


def test_form_date_button_opens_the_calendar_and_writes():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_date_button_opens_the_calendar_and_writes:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        log = []
        form = _fields_form(d, log)
        page = form._mounted_page()
        form._tap(0, _button_event(form, "届出日"))
        assert len(page.dialogs) == 1 and isinstance(page.dialogs[0], ft.DatePicker)
        picker = page.dialogs[0]
        assert form._editing is None and form._box is None
        assert picker.value == datetime.datetime(2026, 9, 24)
        # Another click while the calendar is open does not open a second one
        form._tap(0, _button_event(form, "届出日"))
        assert len(page.dialogs) == 1
        _ok(picker, _local_midnight_utc(2026, 9, 25))
        assert log == [("届出日", "2026-09-25")] and _value(form, "届出日") == "2026-09-25"
        assert form._dialog is None
        # The same day again writes nothing
        form._tap(0, _button_event(form, "届出日"))
        assert len(page.dialogs) == 2 and page.dialogs[1].value == datetime.datetime(2026, 9, 25)
        _ok(page.dialogs[1], _local_midnight_utc(2026, 9, 25))
        assert log == [("届出日", "2026-09-25")]
        # Dismissing writes nothing, and a click opens a calendar again
        form._tap(0, _button_event(form, "届出日"))
        assert len(page.dialogs) == 3
        page.dialogs[2].on_dismiss(None)
        assert log == [("届出日", "2026-09-25")] and form._dialog is None
        form._tap(0, _button_event(form, "届出日"))
        assert len(page.dialogs) == 4
        # A click left of the zone opens the editor as before
        page.dialogs[3].on_dismiss(None)
        form._tap(0, _button_event(form, "届出日", inside=False))
        assert form._editing[1]["name"] == "届出日" and len(page.dialogs) == 4
        # An empty date: the calendar shows today (no value given)
        form._box.value = ""
        form._box.on_submit(None)
        form._tap(0, _button_event(form, "届出日"))
        assert page.dialogs[4].value is None


def test_day():
    from officework._flet_view import _day
    assert _day(datetime.datetime(2026, 9, 25)) == "2026-09-25"
    assert _day(datetime.date(2026, 9, 5)) == "2026-09-05"
    assert _day(_local_midnight_utc(2026, 9, 25)) == "2026-09-25"
    # Not midnight here (a client in another zone): the nearest day
    mid = datetime.datetime(2026, 9, 25).astimezone()
    for shift in (3, -3):
        v = mid + datetime.timedelta(hours=shift)
        assert _day(v) == "2026-09-25", (shift, v)


def test_form_typed_text_then_the_button():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_typed_text_then_the_button:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        log = []
        form, asked = _date_form(d, log)
        page = form._mounted_page()
        form._tap(0, _tap_event(form, "届出日"))
        form._box.value = "abc"
        form._tap(0, _button_event(form, "届出日"))
        assert log == [] and _value(form, "届出日") == "2026-09-24" and asked == []
        assert form._editing is None and form._box is None
        assert len(page.dialogs) == 1 and page.dialogs[0].value == datetime.datetime(2026, 9, 24)
        assert _icons(form) == [], "no editor, no red refusal"
        page.dialogs[0].on_dismiss(None)
        # A valid typed date is written first, and the calendar opens with it
        form._tap(0, _tap_event(form, "届出日"))
        form._box.value = "2026/10/1"
        form._tap(0, _button_event(form, "届出日"))
        assert log == [("届出日", "2026-10-01")] and form._editing is None
        assert len(page.dialogs) == 2 and page.dialogs[1].value == datetime.datetime(2026, 10, 1)


TWO_DATES_FORM = FIELDS_FORM.replace("|備考 |{備考} |", "|期日 |{期日.年}年{期日.月}月{期日.日}日 |\n|備考 |{備考} |")
TWO_DATES_DATA = FIELDS_DATA.replace("|備考 |", "|期日 |2026-10-01\n|備考 |")


def test_form_refused_box_of_another_field_blocks_the_button():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_refused_box_of_another_field_blocks_the_button:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        log = []
        form = _mounted_form(d, log, TWO_DATES_FORM, TWO_DATES_DATA)[0]
        page = form._mounted_page()
        form._focus = lambda box: None
        if _field_of(form, "期日")["kind"] != "date":
            print("skip: no second date field")
            return
        form._tap(0, _tap_event(form, "届出日"))
        box = form._box
        box.value = "abc"
        box.on_submit(None)
        form._tap(0, _button_event(form, "期日"))
        assert form._editing[1]["name"] == "届出日" and form._box is box
        assert page.dialogs == [] and log == []


def test_form_picked_value_ends_another_open_box():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_picked_value_ends_another_open_box:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        log = []
        form = _fields_form(d, log)
        form._focus = lambda box: None
        form._tap(0, _tap_event(form, "屋号"))
        form._box.value = "新しい店"
        form._picked("届出日", "2026-11-11")
        assert log == [("屋号", "新しい店"), ("届出日", "2026-11-11")] and form._editing is None
        # A refused box is dropped
        form._tap(0, _tap_event(form, "届出日"))
        form._box.value = "abc"
        form._picked("届出日", "2026-12-12")
        assert form._editing is None and form._box is None and log[-1] == ("届出日", "2026-12-12")
        form._picked("no such field", "x")
        assert len(log) == 3


# --- picture fields ---

IMG_FORM = """= form

.Sheet1
|===
|Name |{name}
|===

[.shapes]
.Sheet1
[cols="1,1,1"]
|===
|shape |item |value

|I3 |at |C3
|I3 |kind |rect
|I3 |width |124
|I3 |height |120
|I3 |dx |1
|I3 |dy |1
|I3 |line |BCBCBC
|I3 |text |x
|I3 |field |photo
|I3 |to |D8 10,10
|===
"""

IMG_DATA = """= data

.basic
[cols="1,3"]
|===
|name |Yamada
|photo |
|===
"""


def _write_png(path):
    def chunk(kind, body):
        c = struct.pack(">I", len(body)) + kind + body
        return c + struct.pack(">I", zlib.crc32(kind + body) & 0xFFFFFFFF)
    raw = b"\x00\xff\x00\x00"
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 2, 0, 0, 0))
                + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))


def _image_form(d, log):
    form, page = _mounted_form(d, log, IMG_FORM, IMG_DATA)
    return form, page


class _StubPicker:
    def __init__(self, files):
        self.files = files
        self.calls = []

    async def pick_files(self, **kw):
        self.calls.append(kw)
        return self.files


def test_picture_value_and_data_dir():
    ow, why = _engine()
    if ow is None:
        print("skip test_picture_value_and_data_dir:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        form, _ = _image_form(d, [])
        base = os.path.abspath(d)
        assert form._data_dir() == base
        assert form._picture_value(os.path.join(base, "photo.png")) == "photo.png"
        assert form._picture_value(os.path.join(base, "sub", "photo.png")) == "sub/photo.png"
        other = os.path.join(tempfile.gettempdir(), "elsewhere-dir", "photo.png")
        assert form._picture_value(other) == other
        # A sibling folder whose name starts like the data folder is not inside it
        sibling = base + "-x/photo.png"
        assert form._picture_value(sibling) == sibling
        # A data book given as an object that has a path, and one made in memory
        mem = types.SimpleNamespace(path=os.path.join(base, "sub", "x.sheet.adoc"))
        form._data_src = form._data_obj = mem
        assert form._data_dir() == os.path.join(base, "sub")
        assert form._picture_value(os.path.join(base, "sub", "p", "a.png")) == "p/a.png"
        assert form._picture_value(os.path.join(base, "a.png")) == os.path.join(base, "a.png")
        none = types.SimpleNamespace(path=None)
        form._data_src = form._data_obj = none
        assert form._data_dir() is None
        assert form._picture_value(os.path.join(base, "photo.png")) == os.path.join(base, "photo.png")


def test_choose_file_writes_the_picture():
    ow, why = _engine()
    if ow is None:
        print("skip test_choose_file_writes_the_picture:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        log = []
        form, page = _image_form(d, log)
        base = os.path.abspath(d)
        picture = os.path.join(base, "photo.png")
        _write_png(picture)
        stub = form._file_picker = _StubPicker([types.SimpleNamespace(name="photo.png", path=picture)])
        asyncio.run(form._choose_file("photo"))
        assert log == [("photo", "photo.png")] and _value(form, "photo") == "photo.png"
        kw = stub.calls[0]
        assert kw["initial_directory"] == base and kw["allowed_extensions"] == ["png", "jpg", "jpeg"]
        assert kw["file_type"] == ft.FilePickerFileType.CUSTOM
        assert form._choosing is False
        # The same file again writes nothing
        asyncio.run(form._choose_file("photo"))
        assert len(log) == 1
        # A cancelled dialog and a file without a path write nothing
        stub.files = []
        asyncio.run(form._choose_file("photo"))
        stub.files = [types.SimpleNamespace(name="photo.png", path=None)]
        asyncio.run(form._choose_file("photo"))
        assert len(log) == 1
        # A dialog that is already open is not opened twice
        form._choosing = True
        n = len(stub.calls)
        stub.files = [types.SimpleNamespace(name="x.png", path=os.path.join(base, "x.png"))]
        asyncio.run(form._choose_file("photo"))
        assert len(stub.calls) == n and len(log) == 1


def test_form_picture_button():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_picture_button:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        log = []
        form, page = _image_form(d, log)
        f = next((f for f in form._draw_list()["pages"][0]["fields"] if f["name"] == "photo"), None)
        if f is None or f["kind"] != "image":
            print("skip: this engine has no picture field")
            return
        icons = _icons(form)
        # A picture's icon is drawn with the marks: it has no text to cover
        assert len(icons) == 1 and icons[0].content.icon == ft.Icons.IMAGE_OUTLINED
        assert icons[0].bgcolor is None and icons[0].border is None
        assert icons[0].content.color == ft.Colors.with_opacity(0.55, ft.Colors.BLUE_700)
        picture = os.path.join(os.path.abspath(d), "photo.png")
        _write_png(picture)
        form._file_picker = _StubPicker([types.SimpleNamespace(name="photo.png", path=picture)])
        form._tap(0, _button_event(form, "photo"))
        assert log == [("photo", "photo.png")] and form._editing is None
        # A click left of the zone opens the text editor, narrower than the field
        form._tap(0, _button_event(form, "photo", inside=False))
        assert form._editing[1]["name"] == "photo"
        over = form._over(0, form._draw_list()["pages"][0])
        f = _field_of(form, "photo")
        assert over[0].content.controls[0].content.width == f["rect"][2] - _button_of(f)[2]



def test_a_picture_is_cut_at_its_clip_box():
    try:
        import io
        from PIL import Image
    except ImportError:
        print("skip test_a_picture_is_cut_at_its_clip_box: no Pillow")
        return
    from officework._flet_draw import _cut
    pic = Image.new("RGB", (40, 20), "red")
    pic.paste("blue", (20, 0, 40, 20))
    buf = io.BytesIO()
    pic.save(buf, "PNG")
    # Drawn 80 x 40 points at (10, 10); the box keeps the lower part of the right half
    data, rect = _cut(buf.getvalue(), (10, 10, 80, 40), (50, 30, 100, 100))
    assert rect == (50, 30, 40, 20)
    part = Image.open(io.BytesIO(data)).convert("RGB")
    assert part.size == (20, 10) and set(part.getdata()) == {(0, 0, 255)}
    assert _cut(buf.getvalue(), (10, 10, 80, 40), (200, 200, 5, 5)) is None, "nothing is inside"


def test_the_cache_folder_of_the_fonts():
    from unittest import mock
    from officework import _flet_fonts as fonts
    tail = os.path.join("flet-office", "fonts")
    with mock.patch.dict(os.environ, {"XDG_CACHE_HOME": "/c", "LOCALAPPDATA": "/l", "HOME": "/h"}):
        for platform, base in (("linux", "/c"), ("win32", "/l")):
            with mock.patch.object(sys, "platform", platform):
                assert fonts.cache_dir() == os.path.join(base, tail), platform
        with mock.patch.object(sys, "platform", "darwin"):
            # normpath: this runs on Windows too, where expanduser leaves the "/" of the path
            assert os.path.normpath(fonts.cache_dir()).endswith(os.path.join("Library", "Caches", tail))
    # A file that is not a collection, and a folder that cannot be made: None, and no error
    with tempfile.TemporaryDirectory() as d:
        plain = os.path.join(d, "a.ttc")
        with open(plain, "wb") as f:
            f.write(b"not a font")
        with mock.patch.object(fonts, "cache_dir", lambda: os.path.join(plain, "x")):
            assert fonts.face_file(plain, 1) is None
        assert fonts.face_file(os.path.join(d, "none.ttc"), 1) is None


def test_form_field_of_several_lines():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_field_of_several_lines:", why)
        return
    with tempfile.TemporaryDirectory() as d:
        log = []
        two_lines = FIELDS_DATA.replace("|備考 |\n", "|備考 |一 +\n二\n")
        form = _mounted_form(d, log, FIELDS_FORM, two_lines)[0]
        form._tap(0, _tap_event(form, "備考"))
        box = form._box
        # Enter starts a new line there: the box takes it itself and there is no submit
        assert box.multiline and not box.shift_enter
        box.value = "一行目\n二行目"
        form._key_down(_key("Enter"))
        assert log == [] and form._box is box, "Enter does not close it"
        form._tap(0, types.SimpleNamespace(local_position=types.SimpleNamespace(x=1, y=1)))
        assert log == [("備考", "一行目\n二行目")] and form._editing is None
        assert _value(form, "備考") == "一行目\n二行目"


def test_form_made_from_a_docx_is_filled_edited_and_saved():
    ow, why = _engine()
    if ow is None:
        print("skip test_form_made_from_a_docx_is_filled_edited_and_saved:", why)
        return
    from officework import doc
    from officework.flet import Form
    with tempfile.TemporaryDirectory() as d:
        paper = doc.Doc()
        paper.add_paragraph("Name: {name}")
        paper.save(os.path.join(d, "f.docx"))
        with open(os.path.join(d, "d.sheet.adoc"), "w", encoding="utf-8") as f:
            f.write(DATA_ADOC)
        log = []
        form = Form(os.path.join(d, "f.docx"), os.path.join(d, "d.sheet.adoc"),
                    on_change=lambda n, v: log.append((n, v)))
        _mount(form)
        form._tap(0, _tap_event(form, "name"))
        form._box.value = "Sato"
        form._box.on_submit(None)
        assert log == [("name", "Sato")] and _value(form, "name") == "Sato"
        form.data_book.set_field("name", "Ito")
        form.reload()
        assert _value(form, "name") == "Ito"
        for name, head in (("o.pdf", b"%PDF"), ("o.png", b"\x89PNG"), ("o.docx", b"PK")):
            form.save(os.path.join(d, name))
            with open(os.path.join(d, name), "rb") as f:
                assert f.read().startswith(head), name
        assert doc.Doc.open(os.path.join(d, "o.docx")).paragraphs[0].text == "Name: Ito"


def test_src_and_zoom_given_later_and_reload():
    ow, why = _engine()
    if ow is None:
        print("skip test_src_and_zoom_given_later_and_reload:", why)
        return
    from officework.flet import Doc
    with tempfile.TemporaryDirectory() as d:
        paths = [os.path.join(d, n) for n in ("a.adoc", "b.adoc")]
        for p, text in zip(paths, ("= A\n\nfirst\n", "= B\n\nsecond\n")):
            with open(p, "w", encoding="utf-8") as f:
                f.write(text)
        words = lambda v: "".join(i["text"] for i in v._draw_list()["pages"][0]["items"] if i["type"] == "text")
        view = Doc(paths[0])
        _mount(view)
        width = view.controls[0].width
        assert "first" in words(view)
        view.src, view.zoom = paths[1], 2.0
        view.reload()
        assert "second" in words(view) and view.controls[0].width == width * 2
        with open(paths[1], "w", encoding="utf-8") as f:
            f.write("= B\n\nthird\n")
        view.reload()
        assert "third" in words(view), "the file is read again"
        view.save(os.path.join(d, "v.pdf"))
        with open(os.path.join(d, "v.pdf"), "rb") as f:
            assert f.read(4) == b"%PDF"



def test_the_example_programs_of_flet_office():
    folder = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "flet-office", "examples")
    ow, why = _engine()
    try:
        import flet_office  # noqa: F401
    except ImportError:
        why = ow = None
    if ow is None or not os.path.isdir(folder):
        print("skip test_the_example_programs_of_flet_office:", why or "no flet_office")
        return
    import runpy
    from unittest import mock
    from officework.flet import Doc, Form
    with tempfile.TemporaryDirectory() as d:
        # Copied: form.py writes form.pdf next to itself
        for name in os.listdir(folder):
            if os.path.isfile(os.path.join(folder, name)):
                shutil.copy(os.path.join(folder, name), d)

        def start(program, *args):
            page, added = _Page(), []
            page.add = lambda *c: added.extend(c)
            with mock.patch.object(sys, "argv", [program, *args]):
                runpy.run_path(os.path.join(d, program))["main"](page)
            _mount(added[-1])
            assert added[-1].page_count >= 1, program
            return page, added

        page, (row, form) = start("form.py")
        assert isinstance(form, Form) and len(form.missing) == 1, form.missing
        button, status = row.controls
        button.on_click(None)
        with open(os.path.join(d, "form.pdf"), "rb") as f:
            assert f.read(4) == b"%PDF"
        assert status.value.startswith("Saved ") and page.updates == 1
        page, (view,) = start("view.py")
        assert isinstance(view, Doc) and view.zoom == 1.0 and page.title.endswith("notice.adoc")
        _, (view,) = start("view.py", os.path.join(d, "kaigyou.sheet.adoc"), "1.5")
        assert not isinstance(view, Doc) and view.zoom == 1.5


if __name__ == "__main__":
    for name, fn in list(globals().items()):
        if name.startswith("test_") and callable(fn):
            fn()
            print("ran", name)
    print("ok")
