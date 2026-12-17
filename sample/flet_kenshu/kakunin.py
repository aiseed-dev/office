"""Checks that this machine is ready for the workshop. It opens no window.

    python kakunin.py

Every line starts with OK or NG. Steps 1 to 5 need every line above
"第6回" to be OK. Step 6 also needs polars, and aiseed office on the machine.
"""
import importlib
import importlib.metadata
import os
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
bad = 0


def line(ok, text):
    global bad
    bad += 0 if ok else 1
    print("OK " if ok else "NG ", text)


def version(package):
    """The version of an installed package; None when it cannot be imported"""
    try:
        importlib.import_module(package.replace("-", "_"))
    except Exception:
        return None
    try:
        return importlib.metadata.version(package)
    except importlib.metadata.PackageNotFoundError:
        return "(版は分かりません)"


line(sys.version_info >= (3, 10), f"Python {sys.version.split()[0]}(3.10 以上)")
for package in ("officework", "flet", "flet-office"):
    v = version(package)
    line(v is not None, f"{package} {v or 'が入っていません: pip install flet-office'}")

if version("officework"):
    from officework import sheet

    try:
        # The form as it was published: opened, laid out and written as a PDF
        form = sheet.Book.open(os.path.join(HERE, "請求書の様式.xlsx"))
        with tempfile.TemporaryDirectory() as tmp:
            form.save(os.path.join(tmp, "kakunin.pdf"))
            size = os.path.getsize(os.path.join(tmp, "kakunin.pdf"))
        pages = form.draw_list()
        line(len(pages["pages"]) == 1, f"様式を PDF にできます({len(pages['pages'])} ページ、{size:,} バイト)")
        fonts = "、".join(f["name"] for f in pages["fonts"])
        line(bool(fonts), f"様式を描く書体: {fonts}")
    except Exception as e:
        line(False, f"様式を開けません: {e}")

print("--- 第6回")
v = version("polars")
print("OK " if v else "-- ", f"polars {v or 'が入っていません(第6回だけで使います): pip install polars'}")
print("--  aiseed office は、06_henshu.py を動かして確かめます")
sys.exit(1 if bad else 0)
