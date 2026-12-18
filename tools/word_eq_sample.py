#!/usr/bin/env python3
"""Make a docx of `EQ \\o\\ad(text, spaces)` fields in known cases, to measure
where Word puts the characters (docs/design/flet-client.ja.adoc, "EQ \\o\\ad").

    python3 tools/word_eq_sample.py OUT.docx

Each paragraph is `［` + the field + `］` in ＭＳ 明朝 10.5pt, so the position of
`］` minus the position of `［` is the width of the field. CASES gives, for the
paragraph number, the text and the spaces of the field; FITS are the same with a run
that has `w:fitText`.
"""
import sys
import zipfile

FW = "　"
CASES = [
    ("所在地", FW * 5),
    ("業務内容", FW * 5),
    ("氏名", FW * 5),
    ("氏名", FW * 3),
    ("事業の名称", FW * 3),
    ("事業の名称", FW * 5),
    ("住所", " " * 10),
    ("住所", FW * 2 + " " * 3),
    ("ABC", FW * 5),
    ("一", FW * 5),
    ("氏　名", FW * 5),
    ("所在地", FW * 5 + " "),
    ("所在地", FW * 5 + " " * 2),
    ("所在地", FW * 5 + ""),
    ("会社", FW * 8),
    ("ア", FW * 4),
]

# (text, width in twips) of a run with `w:fitText`: the same paragraphs, to see
# whether the extra space also follows the last character
FITS = [("所在地", 1260), ("氏名", 1260), ("業務内容", 1260), ("一", 1260), ("ABC", 1260)]

RPR = '<w:rPr><w:rFonts w:ascii="ＭＳ 明朝" w:eastAsia="ＭＳ 明朝" w:hAnsi="ＭＳ 明朝"/></w:rPr>'


def run(inner):
    return f"<w:r>{RPR}{inner}</w:r>"


def para(text, spaces):
    t = lambda s: f'<w:instrText xml:space="preserve">{s}</w:instrText>'
    return (
        "<w:p>"
        + run("<w:t>［</w:t>")
        + run('<w:fldChar w:fldCharType="begin"/>')
        + run(t(f"eq \\o\\ad({text},{spaces})"))
        + run('<w:fldChar w:fldCharType="end"/>')
        + run("<w:t>］</w:t>")
        + "</w:p>"
    )


def fit_para(text, twips, i):
    fit = f'<w:rPr><w:rFonts w:ascii="ＭＳ 明朝" w:eastAsia="ＭＳ 明朝" w:hAnsi="ＭＳ 明朝"/><w:fitText w:val="{twips}" w:id="{1000 + i}"/></w:rPr>'
    return ("<w:p>" + run("<w:t>［</w:t>") + f"<w:r>{fit}<w:t>{text}</w:t></w:r>" + run("<w:t>］</w:t>") + "</w:p>")


def build(path):
    body = "".join(para(t, s) for t, s in CASES) + "".join(fit_para(t, w, i) for i, (t, w) in enumerate(FITS))
    doc = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>'
        + body
        + '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1418" w:right="1418" w:bottom="1418" w:left="1418" '
        'w:header="851" w:footer="992" w:gutter="0"/></w:sectPr></w:body></w:document>'
    )
    styles = (
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        '<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr>'
        '<w:rFonts w:ascii="ＭＳ 明朝" w:eastAsia="ＭＳ 明朝" w:hAnsi="ＭＳ 明朝"/><w:sz w:val="21"/><w:szCs w:val="21"/>'
        '<w:lang w:val="en-US" w:eastAsia="ja-JP"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="120"/></w:pPr></w:pPrDefault></w:docDefaults>'
        '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style></w:styles>'
    )
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("[Content_Types].xml",
                   '<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
                   '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
                   '<Default Extension="xml" ContentType="application/xml"/>'
                   '<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>'
                   '<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>')
        z.writestr("_rels/.rels",
                   '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
                   '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>')
        z.writestr("word/_rels/document.xml.rels",
                   '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
                   '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>')
        z.writestr("word/document.xml", doc)
        z.writestr("word/styles.xml", styles)


if __name__ == "__main__":
    build(sys.argv[1])
