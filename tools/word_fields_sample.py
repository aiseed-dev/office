#!/usr/bin/env python3
"""Make the docx files that show how Word works fields out (Windows VM, `tools/winvm_word.py`).

    python3 tools/word_fields_sample.py OUT_DIR

Writes in OUT_DIR:

  datepics-<lang>-<n>.docx  one `CREATEDATE \\@ "picture"` field per picture of PICTURES,
                           for the moment MOMENTS[n] (set as the creation date of the
                           file) and the language `ja` (ja-JP) or `en` (en-US) on the
                           runs. CREATEDATE needs no clock, so the moment is known.
  datepics-now.docx        the same pictures as DATE fields (ja-JP), results saved as "STALE"
  stale.docx               fields whose saved result is wrong on purpose (PAGEREF to a
                           bookmark on page 2, REF, SEQ, NUMPAGES, PAGE, TITLE, DATE, TIME),
                           to see which Word works out by itself when it exports or prints
                           (docs/design/flet-client.ja.adoc, "Update fields before printing")
"""
import sys
import zipfile
from pathlib import Path
from xml.sax.saxutils import escape

# (created, as in docProps/core.xml)
MOMENTS = [
    "2026-11-04T15:07:09Z",  # Wednesday, afternoon
    "2019-05-01T00:05:00Z",  # first day of Reiwa, just after midnight
    "1989-01-07T12:00:00Z",  # last day of Showa, noon
    "1989-01-08T23:59:58Z",  # first day of Heisei, just before midnight
    "2020-02-29T09:03:07Z",  # leap day, single-digit month/hour/minute/second
]

DATE_PICTURES = [
    "yyyy/M/d", "yy/MM/dd", "yyyy年M月d日", "yyyy-MM-dd", "y", "yy", "yyyy", "Y", "YY", "YYYY",
    "M", "MM", "MMM", "MMMM", "d", "dd", "ddd", "dddd", "D", "DD", "DDD", "DDDD",
    "aaa", "aaaa", "w", "W", "ww",
    "e", "ee", "E", "EE", "n", "nn", "g", "gg", "ggg", "G", "GG",
    "ggge年M月d日", "gge年", "ge.ee.dd", "E年", "EE年", "nn年",
    "A", "O", "AA", "OO", "O月A日",
    "yyyy年M月d日(aaa)", "yyyy年M月d日aaaa", "'Today is 'yyyy/M/d",
    "bb", "bbbb", "BB", "BBBB",
    "a", "aa", "aaaaa", "e年", "ee年", "n年", "ggge年", "gggn年", "e月", "E月", "bbbb年", "B", "b", "gg年",
    "yyyy年M月d日(ddd)", "yyyy年M月d日 dddd", "d MMMM yyyy", "MMM d",
]
TIME_PICTURES = [
    "H:mm", "HH:mm:ss", "H", "HH", "h:mm", "hh:mm:ss", "h", "hh",
    "h:mm am/pm", "h:mm AM/PM", "h:mm a/p", "h:mm A/P", "h:mm:ss am/pm",
    "am/pm", "AM/PM", "a/p", "A/P", "AM", "PM", "am", "pm",
    "m", "mm", "s", "ss", "H時m分s秒", "H:mm 'ごろ'",
]
PICTURES = DATE_PICTURES + TIME_PICTURES

CT = ('<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
      '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
      '<Default Extension="xml" ContentType="application/xml"/>'
      '<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>'
      '<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>'
      '<Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/></Types>')
RELS = ('<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>'
        '<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/></Relationships>')
DOC_RELS = ('<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>')
STYLES = ('<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
          '<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr>'
          '<w:rFonts w:ascii="ＭＳ 明朝" w:eastAsia="ＭＳ 明朝" w:hAnsi="ＭＳ 明朝"/><w:sz w:val="21"/><w:szCs w:val="21"/>'
          '<w:lang w:val="en-US" w:eastAsia="ja-JP"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="0"/></w:pPr></w:pPrDefault></w:docDefaults>'
          '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style></w:styles>')


def core(created, title="", props=None):
    t = f"<dc:title>{escape(title)}</dc:title>" if title else ""
    # props: creator, subject, keywords, description (the real values of the document information)
    for tag, key in (("dc:creator", "creator"), ("dc:subject", "subject"), ("cp:keywords", "keywords"), ("dc:description", "description")):
        if props and props.get(key):
            t += f"<{tag}>{escape(props[key])}</{tag}>"
    return ('<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
            '<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" '
            'xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" '
            'xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">' + t +
            f'<dcterms:created xsi:type="dcterms:W3CDTF">{created}</dcterms:created>'
            f'<dcterms:modified xsi:type="dcterms:W3CDTF">{created}</dcterms:modified></cp:coreProperties>')


def run(inner, lang):
    # ja: the language of the run is Japanese for both the Latin and the East Asian text
    l = '<w:lang w:val="ja-JP" w:eastAsia="ja-JP"/>' if lang == "ja" else '<w:lang w:val="en-US" w:eastAsia="ja-JP"/>'
    return f"<w:r><w:rPr>{l}</w:rPr>{inner}</w:r>"


def field(instr, cached, lang="ja"):
    return (run('<w:fldChar w:fldCharType="begin"/>', lang)
            + run(f'<w:instrText xml:space="preserve"> {escape(instr)} </w:instrText>', lang)
            + run('<w:fldChar w:fldCharType="separate"/>', lang)
            + run(f'<w:t xml:space="preserve">{escape(cached)}</w:t>', lang)
            + run('<w:fldChar w:fldCharType="end"/>', lang))


def text(s, lang="ja"):
    return run(f'<w:t xml:space="preserve">{escape(s)}</w:t>', lang)


def write(path, body, created, title="", props=None):
    doc = ('<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
           '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>'
           + body + '<w:sectPr><w:footerReference w:type="default" r:id="rId9" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"/>'
           '<w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1134" w:right="1134" w:bottom="1134" w:left="1134" '
           'w:header="567" w:footer="567" w:gutter="0"/></w:sectPr></w:body></w:document>')
    # A footer with PAGE and NUMPAGES whose saved results are wrong
    footer = ('<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
              '<w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p>'
              + text("page ") + field("PAGE", "77") + text(" of ") + field("NUMPAGES", "88") + '</w:p></w:ftr>')
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("[Content_Types].xml", CT.replace("</Types>", '<Override PartName="/word/footer1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/></Types>'))
        z.writestr("_rels/.rels", RELS)
        z.writestr("word/_rels/document.xml.rels", DOC_RELS.replace("</Relationships>", '<Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer" Target="footer1.xml"/></Relationships>'))
        z.writestr("word/document.xml", doc)
        z.writestr("word/footer1.xml", footer)
        z.writestr("word/styles.xml", STYLES)
        z.writestr("docProps/core.xml", core(created, title, props))


def pictures_body(kind, lang):
    out = []
    for pic in PICTURES:
        out.append("<w:p>" + text(f"[{pic}] ", lang) + field(f'{kind} \\@ "{pic}"', "STALE", lang) + "</w:p>")
    return "".join(out)


def build(out_dir):
    out = Path(out_dir)
    out.mkdir(parents=True, exist_ok=True)
    for lang, ns in (("ja", range(len(MOMENTS))), ("en", (0, 1))):
        for n in ns:
            write(out / f"datepics-{lang}-{n}.docx", pictures_body("CREATEDATE", lang), MOMENTS[n])
    write(out / "datepics-now.docx", pictures_body("DATE", "ja"), MOMENTS[0])
    # Fields with a wrong saved result. The bookmark is on page 2
    p = lambda *xs: "<w:p>" + "".join(xs) + "</w:p>"
    body = (
        p(text("PAGEREF: "), field("PAGEREF target", "99"))
        + p(text("REF: "), field("REF target", "STALE"))
        + p(text("SEQ: "), field("SEQ Figure", "99"), text(" "), field("SEQ Figure", "99"))
        + p(text("NUMPAGES: "), field("NUMPAGES", "99"))
        + p(text("PAGE: "), field("PAGE", "99"))
        + p(text("TITLE: "), field("TITLE", "STALE"))
        + p(text("DATE: "), field('DATE \\@ "yyyy/M/d"', "2000/1/1"))
        + p(text("TIME: "), field('TIME \\@ "H:mm"', "0:00"))
        + p(text("CREATEDATE: "), field('CREATEDATE \\@ "yyyy/M/d"', "2000/1/1"))
        + p(text("AUTHOR: "), field("AUTHOR", "STALE"))
        + p(text("SUBJECT: "), field("SUBJECT", "STALE"))
        + p(text("KEYWORDS: "), field("KEYWORDS", "STALE"))
        + p(text("COMMENTS: "), field("COMMENTS", "STALE"))
        + p(text("REF upper: "), field("REF target \\* Upper", "STALE"))
        + '<w:p><w:r><w:br w:type="page"/></w:r></w:p>'
        + '<w:p><w:bookmarkStart w:id="0" w:name="target"/>' + text("the target on page 2") + '<w:bookmarkEnd w:id="0"/></w:p>'
    )
    write(out / "stale.docx", body, MOMENTS[0], "Real Title",
          {"creator": "Real Author", "subject": "Real Subject", "keywords": "Real Keywords", "description": "Real Comments"})


if __name__ == "__main__":
    build(sys.argv[1])
