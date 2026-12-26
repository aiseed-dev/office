# The same Sheet, Doc and Form in the two windows: drawn pages in Flet's own
# window (`ft.run`), the embedded control in the aiseed office window
# (`officework.flet.run`). No window is opened: the window is told to the
# controls the way `run` does, with the flag `officework.flet._IN_WINDOW`.
#
#   cd /tmp && python -P pysheet/test_flet_windows.py      (-P: use the installed officework)
#
# Skipped (exit 0, says so) when flet is not installed.
import asyncio
import os
import sys
import tempfile

try:
    import flet as ft  # noqa: F401
except ImportError:
    print("flet is not installed: skipped")
    sys.exit(0)

import officework.flet as ow
from officework import doc, sheet


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


FORM = "= form\n\n.Sheet1\n|===\n|Name |{name}\n|===\n"
DATA = "= data\n\n.basic\n[cols=\"1,3\"]\n|===\n|name |Yamada\n|===\n"


def build(control):
    """What Flet does when the control is placed on a page"""
    control.build()
    return control


with tempfile.TemporaryDirectory() as d:
    xlsx, docx = os.path.join(d, "a.xlsx"), os.path.join(d, "a.docx")
    sheet.Book().save(xlsx)
    doc.Doc().save(docx)
    fp, dp = os.path.join(d, "f.form.adoc"), os.path.join(d, "d.sheet.adoc")
    open(fp, "w", encoding="utf-8").write(FORM)
    open(dp, "w", encoding="utf-8").write(DATA)

    # ── Flet's own window: the pages are drawn, the arguments of the other window are ignored
    check(not ow.in_window(), "in_window is False outside run")
    calls = []
    s = build(ow.Sheet(xlsx, sheet="Sheet1", watch="A1:B2", read_only=True, ribbon=True,
                       on_change=lambda e: calls.append(e), expand=True))
    check(s._inner is None and s.controls == [], "Flet's window: no embedded control")
    check(s.page_count == 1, "Flet's window: the pages are laid out")
    dd = build(ow.Doc(src=docx, read_only=True, pages=False, history=False, spacing=4, zoom=0.5))
    check(dd._inner is None and dd.zoom == 0.5 and dd.spacing == 4, "Doc arguments of Flet's window")
    check(build(ow.Doc()).page_count == 1 and build(ow.Sheet()).page_count == 1, "no src: an empty one")
    fm = build(ow.Form(fp, dp, on_change=lambda n, v: None, show_fields=False))
    check(fm._inner is None and fm.page_count == 1, "Form is drawn in Flet's window")
    out = os.path.join(d, "out.xlsx")
    r = s.save(out)
    check(os.path.exists(out) and r == out, "save in Flet's window writes and returns the path")
    try:
        s.save()
    except TypeError:
        pass
    else:
        check(False, "save() without a path in Flet's window")

    async def awaited():
        check(await s.save(out) == out, "the saved path can be awaited")
        try:
            await s.get("A1")
        except RuntimeError as e:
            check("aiseed office window" in str(e), f"message: {e}")
        else:
            check(False, "get() worked in Flet's window")
        try:
            await dd.get_adoc()
        except RuntimeError:
            pass
        else:
            check(False, "get_adoc() worked in Flet's window")

    asyncio.run(awaited())

    # ── the aiseed office window: the embedded control holds the work
    ow._IN_WINDOW = True
    try:
        check(ow.in_window(), "in_window is True under run")
        got = []

        async def on_sel(e):
            got.append(("select", e.control))

        s = build(ow.Sheet(xlsx, sheet="Sheet1", watch="A1:B2", read_only=True, ribbon=True,
                           history=False, zoom=1.5, on_change=lambda e: got.append(("change", e.control)),
                           on_select=on_sel, expand=True))
        check(len(s.controls) == 1 and isinstance(s.controls[0], ow._EmbeddedSheet), "embedded Sheet")
        i = s._inner
        check(i is s.controls[0], "the inner control is the child")
        check(i.src == xlsx and i.sheet == "Sheet1" and i.watch == "A1:B2" and i.read_only
              and i.ribbon and i.history is False and i.zoom == 1.5 and i.expand is True, "Sheet arguments pass on")

        # A value given later goes on to the window, which opens the file again
        other = os.path.join(d, "b.xlsx")
        sheet.Book().save(other)
        s.src, s.sheet, s.read_only, s.zoom = other, "Sheet2", False, 2.0
        check(i.src == other and i.sheet == "Sheet2" and i.read_only is False and i.zoom == 2.0,
              "src, sheet, read_only and zoom given later pass on")
        check((s.src, s.sheet, s.read_only, s.zoom) == (other, "Sheet2", False, 2.0), "and can be read back")
        s.on_change = lambda e: got.append(("later", e.control))
        s.src, s.sheet = xlsx, "Sheet1"

        class E:
            control = i
        i.on_change(E())
        check(got == [("later", s)], "a handler given later is the one that is called")
        got.clear()
        s.on_change = lambda e: got.append(("change", e.control))
        i.on_change(E())
        asyncio.run(i.on_select(E()))
        check(got == [("change", s), ("select", s)], "e.control is the control the program made")

        async def fake(name, args=None, timeout=None):
            fake.calls.append((name, args))
            return [[1]] if name == "get" else "done"

        fake.calls = []
        i._invoke_method = fake

        async def inside():
            check(await s.get("A1") == [[1]], "get goes to the window")
            check(await s.set("A1", 5) == "done", "set goes to the window")
            await s.save("x.xlsx")
            check([c[0] for c in fake.calls] == ["get", "set", "save"], f"calls: {fake.calls}")
            check(os.path.isabs(fake.calls[2][1]["path"]), "save sends an absolute path")

        asyncio.run(inside())

        dd = build(ow.Doc(src=docx, pages=False, ribbon=True, width=300, spacing=4))
        check(isinstance(dd._inner, ow._EmbeddedDoc) and dd._inner.src == docx and dd._inner.pages is False
              and dd._inner.ribbon and dd._inner.width == 300, "embedded Doc and its arguments")
        dd.pages, dd.src = True, None
        check(dd._inner.pages is True and dd._inner.src is None and dd.zoom == 1.0, "a Doc passes them on too")
        # an opened engine object is saved to a file the window can open
        s2 = build(ow.Sheet(sheet.Book()))
        check(s2._inner.src.endswith(".xlsx") and os.path.exists(s2._inner.src), "an engine object is saved for the window")
        # reload(): the window opens the file again, a changed object from a new copy
        old = s2._inner.src
        s2.src.active["A1"] = 5
        s2.reload()
        check(s2._inner.src != old and os.path.exists(s2._inner.src) and s2._inner.reloads == 1, "reload of an object")
        dd.src = docx
        dd.reload()
        check(dd._inner.src == docx and dd._inner.reloads == 1, "reload of a file")
        check(ow.Sheet()._inner is None and build(ow.Sheet())._inner.src is None, "no src: an empty sheet")
        # a form is drawn as pages in the aiseed office window too, and its fields can be written
        fm = build(ow.Form(fp, dp))
        check(fm._inner is None and fm.page_count == 1, "Form is drawn as pages in the aiseed office window")
        check(not fm._draw_list() is None, "the filled form is available")
        fm.reload()
    finally:
        ow._IN_WINDOW = False

    check(not ow.in_window(), "the flag is off again")

# flet_office gives the same classes (when the repository is next to this file;
# the smoke test of the build copies the file alone)
src = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "flet-office", "src")
if os.path.isdir(src):
    sys.path.insert(0, src)
    import flet_office

    check(flet_office.Doc is ow.Doc and flet_office.Sheet is ow.Sheet and flet_office.Form is ow.Form,
          "flet_office re-exports the controls of officework.flet")
print("OK")
