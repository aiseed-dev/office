"""Headless tests of flet_office. They run under pytest and as a script."""

import math
import os
import shutil
import subprocess
import sys
import tempfile
import types

import flet as ft
import flet.canvas as cv

from flet_office._draw import field_at, layers
from flet_office._fonts import family_name, register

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
    from flet_office import _fonts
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
    from flet_office import Sheet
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
    from flet_office import Doc, Form, Sheet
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

    def update(self):
        self.updates += 1

    def run_task(self, handler, *args):
        import asyncio
        asyncio.run(handler(*args))


def _mounted_form(d, log, form_text=None, data_text=None, **kwargs):
    """A Form that believes it is on a page, with the font waits set to zero."""
    from flet_office import Form, _view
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
    from flet_office import _view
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
    from flet_office import Doc
    part = Doc(_long_doc())
    _mount(part)
    assert part.page_count >= 4
    assert _drawn(part) == set(range(part.page_count)) == part._done


def test_scrolling_control_draws_the_pages_near_the_view():
    ow, why = _engine()
    if ow is None:
        print("skip test_scrolling_control_draws_the_pages_near_the_view:", why)
        return
    from flet_office import Doc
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
    from flet_office import Doc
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
    from flet_office import Doc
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
    from flet_office import Form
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
        n = len(form._layers[0].controls)
        # A paint-again appends one empty rect to the marks canvas like any other
        form._paint_again()
        assert len(last.shapes) == len(fields) + 2
    with tempfile.TemporaryDirectory() as d:
        off = _fields_form(d, [], show_fields=False)
        assert len(off._layers[0].controls) == n - 1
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
    from flet_office._dates import read_date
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


if __name__ == "__main__":
    for name, fn in list(globals().items()):
        if name.startswith("test_") and callable(fn):
            fn()
            print("ran", name)
    print("ok")
