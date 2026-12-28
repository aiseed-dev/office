"""A docx or xlsx with a part that is not well-formed XML: opening raises and names the part;
allow_damaged=True opens what can be read, and the file is then never written over."""

import os
import tempfile
import zipfile

from officework import doc, sheet


def cut(src, dst, part, before):
    """Writes src to dst with `part` cut off before the text `before`"""
    with zipfile.ZipFile(src) as zip_in, zipfile.ZipFile(dst, "w") as zout:
        for name in zip_in.namelist():
            data = zip_in.read(name)
            if name == part:
                data = data[: data.index(before.encode())]
            zout.writestr(name, data)


def refused(call, *words):
    try:
        call()
    except OSError as e:
        for w in words:
            assert w in str(e), str(e)
        return
    raise AssertionError("no error")


with tempfile.TemporaryDirectory() as tmp:
    at = lambda name: os.path.join(tmp, name)

    d = doc.Document()
    d.add_paragraph("first")
    d.add_paragraph("second")
    d.save(at("ok.docx"))
    cut(at("ok.docx"), at("cut.docx"), "word/document.xml", "second")
    before = open(at("cut.docx"), "rb").read()
    refused(lambda: doc.Document(at("cut.docx")), "word/document.xml", "allow_damaged")
    refused(lambda: doc.Doc.open(at("cut.docx")), "word/document.xml")
    d = doc.Document(at("cut.docx"), allow_damaged=True)
    assert d.damaged_parts == ["word/document.xml"]
    assert "first" in [p.text for p in d.paragraphs]
    refused(lambda: d.save(at("cut.docx")), "cut.docx")
    # The AsciiDoc of what could be read goes to another file and leaves the damaged one alone
    d.save_adoc(at("cut.adoc"))
    assert "first" in open(at("cut.adoc"), encoding="utf-8").read()
    d.save(at("copy.docx"))
    assert doc.Document(at("copy.docx")).damaged_parts == []
    assert open(at("cut.docx"), "rb").read() == before

    wb = sheet.Book()
    ws = wb.active
    for r in range(1, 10):
        ws.cell(row=r, column=1, value=r)
    wb.save(at("ok.xlsx"))
    cut(at("ok.xlsx"), at("cut.xlsx"), "xl/worksheets/sheet1.xml", 'r="A7"')
    before = open(at("cut.xlsx"), "rb").read()
    refused(lambda: sheet.Book.open(at("cut.xlsx")), "xl/worksheets/sheet1.xml", "allow_damaged")
    refused(lambda: sheet.load_workbook(at("cut.xlsx")), "sheet1.xml")
    wb = sheet.load_workbook(at("cut.xlsx"), allow_damaged=True)
    assert wb.damaged_parts == ["xl/worksheets/sheet1.xml"]
    assert wb.active["A6"].value == 6 and wb.active["A7"].value is None
    refused(lambda: wb.save(at("cut.xlsx")), "cut.xlsx")
    refused(lambda: wb.save(os.path.join(tmp, ".", "cut.xlsx")), "cut.xlsx")
    wb.save(at("copy.xlsx"))
    assert sheet.Book.open(at("copy.xlsx")).damaged_parts == []
    assert open(at("cut.xlsx"), "rb").read() == before

print("test_damaged.py: ok")
