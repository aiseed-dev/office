# Tests of the format of a .sheet.adoc book: Book.format, formats() and copy_format().
# The look of a format is the file `書式/名前.tmpl.adoc` of the folder of the book.
# Run by tests/python_smoke.rs.
import os
import sys
import tempfile

from officework import sheet as office_sheet


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


def refused(fn):
    try:
        fn()
    except ValueError as e:
        return str(e)
    check(False, "a ValueError was expected")


def make_look(folder, name, row_height):
    """Writes a format whose look is the height of row 1."""
    b = office_sheet.Book()
    b[0]["A1"] = "x"
    b[0]._s.set_row_height(1, row_height)
    b.save_look(os.path.join(folder, "書式", f"{name}.tmpl.adoc"))


def height(b):
    return b[0]._s.row_height(1)


with tempfile.TemporaryDirectory() as tmp:
    make_look(tmp, "月次", 30.0)
    make_look(tmp, "日報", 18.0)
    book = os.path.join(tmp, "台帳.sheet.adoc")

    # A new book has no folder: the list and the copy are refused, the name is just kept
    b = office_sheet.Book()
    b[0]["A1"] = "項目"
    check(b.format is None, f"a new book names no format: {b.format!r}")
    refused(lambda: b.formats())
    refused(lambda: b.copy_format("x"))
    b.format = "月次"
    check(b.format == "月次", "the name is kept before the book has a folder")
    b.format = "標準"
    check(b.format is None, "標準 takes the name away")

    # Saved as a .sheet.adoc: the folder is known, the name is written to the head
    b.format = "月次"
    b.save(book)
    text = open(book, encoding="utf-8").read()
    check(":書式: 月次" in text, f"the name is written: {text[:80]!r}")
    check(b.formats() == ["標準", "日報", "月次"], f"the folder's formats: {b.formats()}")

    # Opening applies the look of the format the book names, and the name stays
    r = office_sheet.Book.open(book)
    check(r.format == "月次", f"the name is read: {r.format!r}")
    check(height(r) == 30.0, f"the look of 月次 is applied: {height(r)}")

    # Choosing another format puts its look on the book; the line follows the save
    r.format = "日報"
    check(r.format == "日報" and height(r) == 18.0, f"日報 is used: {r.format!r} {height(r)}")
    r.save(book)
    check(":書式: 日報" in open(book, encoding="utf-8").read(), "the new name is written")
    check(":書式: 月次" not in open(book, encoding="utf-8").read(), "the old line is replaced, not repeated")

    # 標準 takes the line away
    r.format = None
    check(r.format is None, "no name")
    r.save(book)
    check("書式:" not in open(book, encoding="utf-8").read(), "the line is gone")

    # A name with no file in the folder only becomes the name; the look stays
    r.format = "どこにもない"
    check(r.format == "どこにもない" and height(r) == 18.0, "a name with no file keeps the look")
    r.format = None

    # copy_format copies the file of the format in use under a new name, and refuses a name
    # that exists
    r.format = "月次"
    at = r.copy_format("月次-2")
    check(at.endswith(os.path.join("書式", "月次-2.tmpl.adoc")) and os.path.isfile(at), f"the copy: {at}")
    check(r.format == "月次", "copy_format does not switch")
    check(r.formats() == ["標準", "日報", "月次", "月次-2"], f"the list now: {r.formats()}")
    check("exists" in refused(lambda: r.copy_format("月次-2")), "an existing name is refused")
    check("exists" in refused(lambda: r.copy_format("標準")), "標準 is always there")
    refused(lambda: r.copy_format("a/b"))
    refused(lambda: r.copy_format(""))
    r.format = "月次-2"
    check(height(r) == 30.0, "the copy says the same look")

    # With no file for the format, the copy holds the look the book has now
    r2 = office_sheet.Book.open(book)
    r2.format = None
    r2[0]._s.set_row_height(1, 44.0)
    at2 = r2.copy_format("手元")
    check(os.path.isfile(at2), "a copy of the look of the book")
    r2.format = "手元"
    check(height(r2) == 44.0, f"the look of the copy: {height(r2)}")

print("ok")
