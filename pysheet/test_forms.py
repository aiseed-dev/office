# Forms filled from a data book (`fill`, `fill_form`, `fill_template`), as the forms manual
# describes them.
#
# By hand:
#   .venv/bin/python pysheet/test_forms.py
import os
import struct
import sys
import tempfile
import warnings
import zipfile
import zlib

from officework import doc, sheet

warnings.simplefilter("ignore")
tmp = tempfile.TemporaryDirectory(prefix="ow-forms-")
at = lambda name: os.path.join(tmp.name, name)


def check(got, want, msg):
    if got != want:
        print(f"NG: {msg}: {got!r} instead of {want!r}", file=sys.stderr)
        sys.exit(1)


def put(name, text):
    with open(at(name), "w", encoding="utf-8") as f:
        f.write(text)


def png(w, h):
    chunk = lambda t, b: struct.pack(">I", len(b)) + t + b + struct.pack(">I", zlib.crc32(t + b))
    head = struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)
    rows = zlib.compress((b"\0" + b"\xff\0\0" * w) * h)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", rows) + chunk(b"IEND", b"")


put("data.sheet.adoc", """= データ

.基本
|===
|届出日 |2019-05-01
|氏名 |山田 太郎
|長い |あいうえおかきくけこ
|区分 |開業
|性別 |女
|写真 |p.png
|空 |
|===

.事業所
|===
|所在地

|北1条
|北7条
|北10条
|===
""")
with open(at("p.png"), "wb") as f:
    f.write(png(8, 4))
data = sheet.Book.open(at("data.sheet.adoc"))
row_number = "事業所.所在地(表の印には行の番号が要ります。例: {事業所.1.所在地})"

# A sheet form: the marks it holds, and what each kind becomes
put("f.form.adoc", """= 様式

.様式
|===
|{氏名} |{届出日.和暦年}年{届出日.月}月
|{事業所.3.所在地} |{事業所.4.所在地}
|{区分=開業}開業 |{区分=廃業}廃業
|印なし |{空}
|{事業所.所在地} |{電話}
|===
""")
form = sheet.Book.open(at("f.form.adoc"))
check(form.fields()[:3], [("様式", "A1", ["氏名"]), ("様式", "B1", ["届出日.和暦年", "届出日.月"]),
                          ("様式", "A2", ["事業所.3.所在地"])], "Book.fields")
check(len(form.fields()), 9, "a cell without a mark is not a field")
b = sheet.Book.fill(form, data)
check([[c.value or "" for c in row] for row in b[0].iter_rows()],
      [["山田 太郎", "元年5月"], ["北10条", ""], ["■開業", "□廃業"], ["印なし", ""], ["", ""]], "filled cells")
check(sorted(b.missing), sorted([row_number, "電話"]), "missing")
check(form[0]["A1"].value, "{氏名}", "the form itself stays")

# set_field: a row beyond the table is added, a column it lacks is refused
data.set_field("事業所.4.所在地", "東10条")
check(sheet.Book.fill(form, data)[0]["B2"].value, "東10条", "a row was added")
try:
    data.set_field("事業所.1.電話", "1")
    check("accepted", "ValueError", "a column the table lacks")
except ValueError:
    pass

# A shape named after a data item takes the picture, in its proportions, and loses its text
f = sheet.Book()
f[0].add_shape("rect", "C2", 80, 100, name="写真", text="写真を貼る")
b = sheet.Book.fill(f, data)
page = b.draw_list()["pages"][0]
pic = [i["rect"] for i in page["items"] if i["type"] == "image"]
check(len(pic), 1, "one picture")
check(round(pic[0][2] / pic[0][3], 2), 2.0, "its proportions")
check([(x["name"], x["kind"]) for x in page["fields"]], [("写真", "image")], "its field")
check([i for i in page["items"] if i["type"] == "text"], [], "the shape's own text")


# A blank of underlined spaces keeps its length (a full-width character counts 2)
def blank(*runs):
    d = doc.Doc()
    p = d.add_paragraph("氏名")
    for text, underline in runs:
        p.add_run(text).underline = underline
    return "".join(r.text for r in doc.Doc.fill_form(d, data).paragraphs[0].runs)


check(blank(("{氏名}" + " " * 20, True)), "氏名山田 太郎" + " " * 11, "the answer takes its width")
check(blank(("{長い}" + " " * 6, True)), "氏名あいうえおかきくけこ", "too few spaces")
check(blank(("{氏", True), ("名}   ", True), (" " * 12, True)), "氏名山田 太郎" + " " * 6, "over several runs")
check(blank(("{氏名}" + " " * 4, False)), "氏名山田 太郎" + " " * 4, "no underline, no space taken")

# Word files: a text box, a table inside a cell, the header and the footer
P = "<w:p><w:r><w:t>%s</w:t></w:r></w:p>"
BOX = ('<w:p><w:r><w:drawing><wp:anchor xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"'
       ' behindDoc="0" distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="1" locked="0"'
       ' layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/>'
       '<wp:positionH relativeFrom="column"><wp:posOffset>3000000</wp:posOffset></wp:positionH>'
       '<wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV>'
       '<wp:extent cx="1800000" cy="720000"/><wp:wrapNone/><wp:docPr id="1" name="box"/>'
       '<a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">'
       '<a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">'
       '<wps:wsp xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:cNvSpPr txBox="1"/>'
       '<wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1800000" cy="720000"/></a:xfrm>'
       '<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr><wps:txbx><w:txbxContent>'
       + P % "箱{氏名}{住所}" + '</w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp>'
       '</a:graphicData></a:graphic></wp:anchor></w:drawing></w:r></w:p>')
TBL = '<w:tbl><w:tblPr><w:tblW w:w="%d" w:type="dxa"/></w:tblPr><w:tblGrid><w:gridCol w:w="%d"/></w:tblGrid>%s</w:tbl>'
ROW = '<w:tr><w:tc><w:tcPr><w:tcW w:w="%d" w:type="dxa"/></w:tcPr>%s</w:tc></w:tr>'
inner = TBL % (3000, 3000, ROW % (3000, P % "中{氏名}") + ROW % (3000, P % "{性別:男・女}") + ROW % (3000, P % "{事業所.1.所在地}"))
nested = TBL % (6000, 6000, ROW % (6000, inner + P % "外"))
d = doc.Doc()
d.add_paragraph("本文{氏名}")
d.header = "頭{氏名}"
d.footer = "足{氏名}"
d.save(at("plain.docx"))
with zipfile.ZipFile(at("plain.docx")) as src, zipfile.ZipFile(at("form.docx"), "w") as out:
    for n in src.namelist():
        x = src.read(n)
        if n == "word/document.xml":
            x = x.decode("utf-8").replace("<w:body>", "<w:body>" + BOX + nested, 1).encode("utf-8")
        out.writestr(n, x)


def parts(name):
    with zipfile.ZipFile(at(name)) as z:
        return {n: z.read(n).decode("utf-8") for n in z.namelist() if n.endswith(".xml")}


filled = doc.Doc.fill_form(doc.Doc.open(at("form.docx")), data)
check(filled.missing, ["住所"], "a name asked for in the text box only")
check(filled.bessi, [("事業所", 2, 4)], "rows of a table inside a cell go on to the 別紙")
page = filled.draw_list()["pages"][0]
drawn = "".join(i["text"] for i in page["items"] if i["type"] == "text")
for words in ("箱山田 太郎", "中山田 太郎", "男・女", "本文山田 太郎"):
    check(words in drawn, True, f"{words} on the page ({drawn})")
sex = [x for x in page["fields"] if x["name"] == "性別"]
check([(x["kind"], x["value"]) for x in sex], [("choice", "女")], "a field inside a table inside a cell")
x, y, w, h = sex[0]["rect"]
circle = [i for i in page["items"] if i["type"] == "path" and i["stroke"] and len(i["d"]) > 20]
check(len(circle), 1, "the chosen option has its ellipse")
cx = [c[-2] for c in circle[0]["d"] if len(c) > 2]
check(x + w / 2 < (min(cx) + max(cx)) / 2 < x + w + h, True, "around the second option")
check((filled.header, filled.footer), ("頭{氏名}", "足{氏名}"), "fill_form leaves headers and footers")
filled.save(at("filled.docx"))
body = parts("filled.docx")["word/document.xml"]
check(("箱山田 太郎" in body, "{氏名}" in body), (True, False), "the saved docx")

# fill_template fills them too, and changes nothing else
doc.Doc.fill_template(at("form.docx"), data, at("done.docx"))
before, after = parts("form.docx"), parts("done.docx")
check([n for n in after if "{氏名}" in after[n]], [], "no mark is left")
check(sum("山田 太郎" in x for x in after.values()), 3, "body, header and footer")
check([n for n in before if before[n] != after[n] and "{氏名}" not in before[n]], [], "the other parts")

# A mail merge (`render`) reaches a table inside a cell too
merged = doc.Doc.open(at("form.docx"))
merged.render({"氏名": "佐藤"})
merged.save(at("merged.docx"))
check("中佐藤" in parts("merged.docx")["word/document.xml"], True, "render in a table inside a cell")
print("ok")
