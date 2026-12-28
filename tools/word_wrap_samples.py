#!/usr/bin/env python3
"""Make docx files that show how Word wraps text around floating pictures and shapes, and
measure the PDFs Word makes of them.

    python3 tools/word_wrap_samples.py make OUTDIR       # writes wrap_<n>.docx (a batch of cases each) and cases.json
    python3 tools/winvm_pdf.py OUTDIR/wrap_*.docx        # Word's PDFs (wrap_<n>.ms.pdf)
    python3 tools/word_wrap_samples.py measure OUTDIR [ms|ow] [case-name-prefix]
        # per case: the object's rectangle and, per text line, the baseline and the x-segments

Every case starts on a new page with a marker paragraph `#<n>#`, then a paragraph `P` that holds
the anchor and a long text, then a paragraph `Q` with more text. Page: A4, margins 72 pt, so
the column runs from x = 72 to x = 523.3 pt. Text is 10.5 pt `ＭＳ 明朝` (hiragana, so every
character is 10.5 pt wide and a line's width shows how much room Word gave it) or 11 pt
`Times New Roman`. Paragraph spacing is 0.

The file with a case count over BATCH is split in several files, since Word needs a moment for each
page. Uses pdfplumber (the .venv of the project) when measuring.
"""
import json
import re
import struct
import sys
import zlib
import zipfile
from pathlib import Path

EMU = 12700
BATCH = 40
PAGE_W, PAGE_H = 11906, 16838
MARGIN = 1440  # twips
COL_W_PT = (PAGE_W - 2 * MARGIN) / 20
JA = "ＭＳ 明朝"
EN = "Times New Roman"

NS = ('xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" '
      'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" '
      'xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" '
      'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" '
      'xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" '
      'xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" '
      'xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"')

HIRAGANA = "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわをん"
EN_TEXT = ("The quick brown fox jumps over the lazy dog while seven wizards quickly box a dozen "
           "jugs of liquid honey, and nobody notices how long this sentence keeps going on. ")


def png(w, h):
    raw = b"".join(b"\x00" + b"\x20\x40\xc0" * w for _ in range(h))
    def chunk(t, d):
        c = struct.pack(">I", len(d)) + t + d
        return c + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))


RECT = [(0, 0), (0, 21600), (21600, 21600), (21600, 0), (0, 0)]
TRI = [(0, 21600), (10800, 0), (21600, 21600), (0, 21600)]


def wrap_xml(w, dist):
    """`w` is sq_both, sq_left, sq_right, sq_largest, tight_rect, tight_tri, thru_rect, thru_tri, tb, none."""
    if w == "none":
        return "<wp:wrapNone/>"
    if w == "tb":
        return "<wp:wrapTopAndBottom/>"
    if w.startswith("sq_"):
        t = {"both": "bothSides", "left": "left", "right": "right", "largest": "largest"}[w[3:]]
        return f'<wp:wrapSquare wrapText="{t}"/>'
    kind, shape = w.split("_")
    pts = RECT if shape == "rect" else TRI
    tag = "wp:wrapTight" if kind == "tight" else "wp:wrapThrough"
    poly = f'<wp:start x="{pts[0][0]}" y="{pts[0][1]}"/>' + "".join(f'<wp:lineTo x="{x}" y="{y}"/>' for x, y in pts[1:])
    return f'<{tag} wrapText="bothSides"><wp:wrapPolygon edited="0">{poly}</wp:wrapPolygon></{tag}>'


def anchor(c, n):
    """The `w:r` with the floating object of case `c` (object number n: 0 or 1)."""
    o = c["objs"][n]
    W, H = o.get("w", 120), o.get("h", 80)
    cx, cy = int(W * EMU), int(H * EMU)
    d = o.get("dist", (0, 0, 0, 0))  # l, t, r, b
    dl, dt, dr, db = (int(v * EMU) for v in d)
    eff = o.get("eff", (0, 0, 0, 0))
    el, et, er, eb = (int(v * EMU) for v in eff)
    hf, hv = o.get("hfrom", "column"), o.get("hoff", 0)
    vf, vv = o.get("vfrom", "paragraph"), o.get("voff", 0)
    hpos = f'<wp:align>{hv}</wp:align>' if isinstance(hv, str) else f'<wp:posOffset>{int(hv * EMU)}</wp:posOffset>'
    vpos = f'<wp:align>{vv}</wp:align>' if isinstance(vv, str) else f'<wp:posOffset>{int(vv * EMU)}</wp:posOffset>'
    behind = o.get("behind", 0)
    wrap = wrap_xml(o.get("wrap", "sq_both"), d)
    ident = 10 + n
    head = (f'<wp:anchor distT="{dt}" distB="{db}" distL="{dl}" distR="{dr}" simplePos="0" relativeHeight="{251658240 + n}" '
            f'behindDoc="{behind}" locked="0" layoutInCell="1" allowOverlap="1">'
            f'<wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="{hf}">{hpos}</wp:positionH>'
            f'<wp:positionV relativeFrom="{vf}">{vpos}</wp:positionV>'
            f'<wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent l="{el}" t="{et}" r="{er}" b="{eb}"/>{wrap}'
            f'<wp:docPr id="{ident}" name="o{n}"/><wp:cNvGraphicFramePr/>')
    kind = o.get("kind", "pic")
    if kind == "pic":
        g = (f'<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">'
             f'<pic:pic><pic:nvPicPr><pic:cNvPr id="0" name="p.png"/><pic:cNvPicPr/></pic:nvPicPr>'
             f'<pic:blipFill><a:blip r:embed="rId2"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>'
             f'<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr>'
             f'</pic:pic></a:graphicData></a:graphic>')
    elif kind == "txbx":
        g = (f'<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">'
             f'<wps:wsp><wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm>'
             f'<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="FFE0A0"/></a:solidFill><a:ln w="9525"><a:solidFill><a:srgbClr val="000000"/></a:solidFill></a:ln></wps:spPr>'
             f'<wps:txbx><w:txbxContent><w:p><w:r><w:t>BOX</w:t></w:r></w:p></w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic>')
    elif kind == "group":
        hw, hh = cx // 2, cy
        g = (f'<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingGroup">'
             f'<wpg:wgp xmlns:wpg="http://schemas.microsoft.com/office/word/2010/wordprocessingGroup"><wpg:cNvGrpSpPr/><wpg:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/>'
             f'<a:chOff x="0" y="0"/><a:chExt cx="{cx}" cy="{cy}"/></a:xfrm></wpg:grpSpPr>'
             f'<wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{hw}" cy="{hh}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="C04020"/></a:solidFill></wps:spPr><wps:bodyPr/></wps:wsp>'
             f'<wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="{hw}" y="0"/><a:ext cx="{cx - hw}" cy="{hh}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="2040C0"/></a:solidFill></wps:spPr><wps:bodyPr/></wps:wsp>'
             f'</wpg:wgp></a:graphicData></a:graphic>')
    else:
        prst = "triangle" if o.get("wrap", "").endswith("_tri") else "rect"
        g = (f'<a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">'
             f'<wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm>'
             f'<a:prstGeom prst="{prst}"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="C04020"/></a:solidFill><a:ln><a:noFill/></a:ln></wps:spPr>'
             f'<wps:bodyPr/></wps:wsp></a:graphicData></a:graphic>')
    return f'<w:r><w:drawing>{head}{g}</wp:anchor></w:drawing></w:r>'


def run(t, font, sz=None):
    sz = sz or (21 if font == JA else 22)
    return (f'<w:r><w:rPr><w:rFonts w:ascii="{font}" w:eastAsia="{font}" w:hAnsi="{font}"/>'
            f'<w:sz w:val="{sz}"/></w:rPr><w:t xml:space="preserve">{t}</w:t></w:r>')


def long_text(kind, nchars, seed=0):
    """Text of about `nchars` characters. ja: hiragana; en: English words."""
    if kind == "ja":
        s = (HIRAGANA * (nchars // len(HIRAGANA) + 2))
        return s[seed:seed + nchars]
    s = EN_TEXT * (nchars // len(EN_TEXT) + 2)
    return s[:nchars]


def case_body(i, c):
    font = EN if c.get("lang") == "en" else JA
    kind = c.get("lang", "ja")
    n_p = c.get("p_chars", 300 if kind == "ja" else 700)
    n_q = c.get("q_chars", 300 if kind == "ja" else 700)
    brk = '<w:pageBreakBefore/>'
    out = [f'<w:p><w:pPr>{brk}</w:pPr>{run(f"#{i:03d}#", JA)}</w:p>']
    pre = c.get("pre_lines", 0)
    for k in range(pre):
        out.append(f'<w:p>{run("前" + str(k), JA)}</w:p>')
    sz = c.get("sz")
    ppr = ""
    if c.get("spb"):
        ppr += f'<w:spacing w:before="{int(c["spb"] * 20)}" w:after="0"/>'
    if c.get("ind"):
        ppr += f'<w:ind w:left="{int(c["ind"][0] * 20)}" w:right="{int(c["ind"][1] * 20)}" w:firstLine="{int(c["ind"][2] * 20)}"/>'
    if c.get("jc"):
        ppr += f'<w:jc w:val="{c["jc"]}"/>'
    ppr = f"<w:pPr>{ppr}</w:pPr>"
    first = "".join(anchor(c, n) for n in range(len(c["objs"])))
    anchor_at = c.get("anchor_at", "start")
    text = long_text(kind, n_p)
    if anchor_at == "start":
        out.append(f'<w:p>{ppr}{first}{run(text, font, sz)}</w:p>')
    elif anchor_at == "middle":
        h = len(text) // 2
        out.append(f'<w:p>{ppr}{run(text[:h], font, sz)}{first}{run(text[h:], font, sz)}</w:p>')
    else:
        out.append(f'<w:p>{ppr}{run(text, font, sz)}{first}</w:p>')
    for k in range(c.get("n_q", 1)):
        out.append(f'<w:p>{ppr}{run(long_text(kind, n_q, k + 3), font, sz)}</w:p>')
    return "".join(out)


def build(path, cs_with_ids, grid=""):
    body = "".join(case_body(i, c) for i, c in cs_with_ids)
    doc = (f'<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document {NS}><w:body>{body}'
           f'<w:sectPr><w:pgSz w:w="{PAGE_W}" w:h="{PAGE_H}"/><w:pgMar w:top="{MARGIN}" w:right="{MARGIN}" w:bottom="{MARGIN}" w:left="{MARGIN}" '
           f'w:header="720" w:footer="720" w:gutter="0"/>' + (f"<w:docGrid{grid}/>" if grid else "") + '</w:sectPr></w:body></w:document>')
    styles = (f'<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:styles {NS}><w:docDefaults><w:rPrDefault><w:rPr>'
              f'<w:rFonts w:ascii="{JA}" w:eastAsia="{JA}" w:hAnsi="{JA}"/><w:sz w:val="21"/><w:szCs w:val="21"/>'
              '<w:lang w:val="en-US" w:eastAsia="ja-JP"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>'
              '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style></w:styles>')
    settings = (f'<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:settings {NS}>'
                '<w:compat><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat></w:settings>')
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("[Content_Types].xml",
                   '<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
                   '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
                   '<Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/>'
                   '<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>'
                   '<Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/>'
                   '<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>')
        z.writestr("_rels/.rels",
                   '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
                   '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>')
        z.writestr("word/_rels/document.xml.rels",
                   '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
                   '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>'
                   '<Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings" Target="settings.xml"/>'
                   '<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/p.png"/></Relationships>')
        z.writestr("word/media/p.png", png(40, 40))
        z.writestr("word/document.xml", doc)
        z.writestr("word/styles.xml", styles)
        z.writestr("word/settings.xml", settings)


def obj(**kw):
    return kw


def cases():
    cs = []

    def add(name, *objs, **kw):
        cs.append(dict(name=name, objs=list(objs), **kw))

    # 1. wrap kinds, for a picture and a shape, in the middle of the column, no distances
    for kind in ("pic", "shape"):
        for w in ("sq_both", "sq_left", "sq_right", "sq_largest", "tight_rect", "thru_rect", "tight_tri", "thru_tri", "tb", "none"):
            hoff = 165 if w != "sq_left" else 165
            add(f"{kind}_{w}_mid", obj(kind=kind, wrap=w, hoff=hoff, voff=0))
    add("pic_none_behind", obj(kind="pic", wrap="none", behind=1, hoff=165))
    add("shape_none_behind", obj(kind="shape", wrap="none", behind=1, hoff=165))
    # 2. wrap sides, anchored at the left / right of the column (does text go to the other side)
    for w in ("sq_both", "sq_left", "sq_right", "sq_largest", "tight_rect"):
        add(f"pic_{w}_left", obj(kind="pic", wrap=w, hoff=0))
        add(f"pic_{w}_right", obj(kind="pic", wrap=w, hoff=COL_W_PT - 120))
    # off-centre: the larger side differs (object at 1/3: left side 150 wide, right side 181)
    for w in ("sq_both", "sq_left", "sq_right", "sq_largest"):
        add(f"pic_{w}_third", obj(kind="pic", wrap=w, hoff=150))
        add(f"pic_{w}_twothird", obj(kind="pic", wrap=w, hoff=181))
    # 3. distances and effect extent
    d = (7, 5, 9, 11)  # l, t, r, b
    for w in ("sq_both", "tight_rect", "thru_rect", "tb", "sq_left", "sq_right"):
        add(f"pic_{w}_dist", obj(kind="pic", wrap=w, hoff=0 if w != "sq_left" else 200, dist=d, voff=10))
    add("pic_sq_both_dist_right", obj(kind="pic", wrap="sq_both", hoff=COL_W_PT - 120, dist=d, voff=10))
    add("pic_sq_both_eff", obj(kind="pic", wrap="sq_both", hoff=0, eff=(3, 4, 6, 8), voff=10))
    add("pic_sq_both_eff_dist", obj(kind="pic", wrap="sq_both", hoff=0, eff=(3, 4, 6, 8), dist=d, voff=10))
    add("pic_tight_rect_eff", obj(kind="pic", wrap="tight_rect", hoff=0, eff=(3, 4, 6, 8), voff=10))
    add("pic_tb_eff_dist", obj(kind="pic", wrap="tb", hoff=0, eff=(3, 4, 6, 8), dist=d, voff=10))
    # distT/distB with the vertical edge: voff sweeps so that line edges meet the object edge
    for v in (-20, -10, -5, 0, 5, 9, 14, 20):
        add(f"pic_sq_both_v{v}", obj(kind="pic", wrap="sq_both", hoff=0, voff=v, dist=(6, 6, 6, 6)), pre_lines=2)
    # 4. position bases
    for hf, ho in (("column", 0), ("margin", 0), ("page", 72), ("page", 0), ("leftMargin", 0), ("rightMargin", 0), ("character", 0), ("insideMargin", 0), ("outsideMargin", 0)):
        add(f"pic_sq_both_h_{hf}_{ho}", obj(kind="pic", wrap="sq_both", hfrom=hf, hoff=ho, voff=0))
    for h in ("left", "center", "right"):
        add(f"pic_sq_both_align_{h}", obj(kind="pic", wrap="sq_both", hoff=h))
        add(f"pic_sq_both_alignpage_{h}", obj(kind="pic", wrap="sq_both", hfrom="page", hoff=h))
    for vf, vo in (("paragraph", 30), ("line", 0), ("line", 30), ("margin", 100), ("page", 172), ("topMargin", 100), ("insideMargin", 100)):
        add(f"pic_sq_both_v_{vf}_{vo}", obj(kind="pic", wrap="sq_both", hoff=0, vfrom=vf, voff=vo), anchor_at="middle", pre_lines=1)
    add("pic_sq_both_v_align_top", obj(kind="pic", wrap="sq_both", hoff=0, vfrom="margin", voff="top"), pre_lines=2)
    add("pic_sq_both_v_align_center", obj(kind="pic", wrap="sq_both", hoff=0, vfrom="margin", voff="center"), pre_lines=2)
    # 5. anchor in the middle of the paragraph: text before the anchor line
    add("pic_sq_both_anchor_end", obj(kind="pic", wrap="sq_both", hoff=0, voff=0), anchor_at="end", pre_lines=1)
    # 6. English text
    for w in ("sq_both", "sq_left", "sq_right", "sq_largest", "tight_tri", "tb"):
        add(f"en_pic_{w}_mid", obj(kind="pic", wrap=w, hoff=165, dist=(7, 5, 9, 11)), lang="en")
    add("en_pic_sq_both_left", obj(kind="pic", wrap="sq_both", hoff=0), lang="en")
    # 7. the narrow gap: an object of width COL - g at the left; g is the room right of it (both sides)
    for g in (4, 8, 11, 13, 16, 22, 30, 45, 64):
        add(f"gap_ja_{g}", obj(kind="pic", wrap="sq_both", hoff=0, w=COL_W_PT - g, h=60), voff=0)
    for g in (4, 8, 11, 13, 16, 22, 30, 45, 64):
        add(f"gap_ja_dist_{g}", obj(kind="pic", wrap="sq_both", hoff=0, w=COL_W_PT - g - 10, h=60, dist=(0, 0, 10, 0)))
    for g in (8, 16, 24, 40):
        add(f"gap_en_{g}", obj(kind="pic", wrap="sq_both", hoff=0, w=COL_W_PT - g, h=60), lang="en")
    # object that touches the column on both sides (no room either side), and wider than the column
    add("pic_sq_full", obj(kind="pic", wrap="sq_both", hoff=0, w=COL_W_PT, h=60))
    add("pic_sq_wide", obj(kind="pic", wrap="sq_both", hoff=-20, w=COL_W_PT + 40, h=60))
    add("pic_tb_full", obj(kind="pic", wrap="tb", hoff=0, w=COL_W_PT, h=60))
    # 8. tall object that spans the next paragraphs (short paragraphs)
    add("span_sq", obj(kind="pic", wrap="sq_both", hoff=0, h=250, voff=0), p_chars=60, q_chars=90, n_q=4)
    add("span_tight_tri", obj(kind="pic", wrap="tight_tri", hoff=0, h=250, voff=0), p_chars=60, q_chars=90, n_q=4)
    add("span_tb", obj(kind="pic", wrap="tb", hoff=0, h=250, voff=0), p_chars=60, q_chars=90, n_q=4)
    # 9. two objects on one page
    add("two_left_right", obj(kind="pic", wrap="sq_both", hoff=0, voff=0), obj(kind="shape", wrap="sq_both", hoff=COL_W_PT - 100, w=100, h=100, voff=20))
    add("two_overlap_rows", obj(kind="pic", wrap="sq_both", hoff=0, voff=0), obj(kind="shape", wrap="sq_both", hoff=130, w=100, h=100, voff=0), p_chars=500)
    add("two_stacked", obj(kind="pic", wrap="sq_both", hoff=165, voff=0), obj(kind="shape", wrap="sq_both", hoff=165, w=100, h=60, voff=120), p_chars=500)
    # 10. near the bottom of the page
    add("bottom_sq", obj(kind="pic", wrap="sq_both", hoff=0, h=200, voff=0), pre_lines=33, p_chars=200)
    add("bottom_sq_page", obj(kind="pic", wrap="sq_both", hoff=0, h=200, vfrom="page", voff=700), pre_lines=3)
    add("bottom_tb", obj(kind="pic", wrap="tb", hoff=0, h=200, voff=0), pre_lines=33, p_chars=200)
    # 11. round 2: the narrowest room Word still uses (right gap g, text size sz half-points)
    for g in (14, 17, 18, 19, 20, 21):
        add(f"gap2_ja_{g}", obj(kind="pic", wrap="sq_both", hoff=0, w=COL_W_PT - g, h=60))
    for g in (16, 19, 22):
        add(f"gap2_left_{g}", obj(kind="pic", wrap="sq_both", hoff=g, w=COL_W_PT - g, h=60))
    for sz, gs in ((42, (18, 22, 26, 30, 45)), (28, (14, 18, 22, 26)), (14, (8, 10, 12, 14, 16))):
        for g in gs:
            add(f"gap2_sz{sz}_{g}", obj(kind="pic", wrap="sq_both", hoff=0, w=COL_W_PT - g, h=60), sz=sz)
    # tb with the distance above, and an object lower than the first line (text above stays)
    for v in (14, 20, 26, 40):
        add(f"pic_tb_v{v}", obj(kind="pic", wrap="tb", hoff=0, voff=v, dist=(7, 5, 9, 11)))
    # near the bottom of the page: the paragraph starts at about y = 700
    add("bottom2_sq", obj(kind="pic", wrap="sq_both", hoff=0, h=200, voff=0), pre_lines=45, p_chars=200)
    add("bottom2_tb", obj(kind="pic", wrap="tb", hoff=0, h=200, voff=0), pre_lines=45, p_chars=200)
    add("bottom2_sq_off", obj(kind="pic", wrap="sq_both", hoff=0, h=100, voff=60), pre_lines=45, p_chars=200)
    add("bottom2_tb_off", obj(kind="pic", wrap="tb", hoff=0, h=100, voff=60), pre_lines=45, p_chars=200)
    # text boxes and groups
    for k in ("txbx", "group"):
        add(f"{k}_sq_both_mid", obj(kind=k, wrap="sq_both", hoff=165))
        add(f"{k}_sq_both_dist", obj(kind=k, wrap="sq_both", hoff=0, dist=(7, 5, 9, 11), voff=10))
        add(f"{k}_tb", obj(kind=k, wrap="tb", hoff=0))
    # paragraph indents, alignment and spacing before
    add("ind_left_mid", obj(kind="pic", wrap="sq_both", hoff=165), ind=(30, 0, 0))
    add("ind_left_leftobj", obj(kind="pic", wrap="sq_both", hoff=0), ind=(30, 0, 0))
    add("ind_right_rightobj", obj(kind="pic", wrap="sq_both", hoff=COL_W_PT - 120), ind=(0, 30, 0))
    add("ind_first_leftobj", obj(kind="pic", wrap="sq_both", hoff=0), ind=(0, 0, 21))
    add("ind_hang_leftobj", obj(kind="pic", wrap="sq_both", hoff=0), ind=(21, 0, -21))
    for jc in ("center", "right", "both"):
        add(f"jc_{jc}_mid", obj(kind="pic", wrap="sq_both", hoff=165), jc=jc, p_chars=250)
        add(f"jc_{jc}_left", obj(kind="pic", wrap="sq_both", hoff=0), jc=jc, p_chars=250)
        add(f"jc_en_{jc}_mid", obj(kind="pic", wrap="sq_both", hoff=165), jc=jc, lang="en")
    add("spb_sq_both", obj(kind="pic", wrap="sq_both", hoff=0), spb=15, pre_lines=1)
    add("spb_sq_both_v10", obj(kind="pic", wrap="sq_both", hoff=0, voff=10), spb=15, pre_lines=1)
    # the document grid (Japanese documents): 18 pt pitch
    G = ' w:type="lines" w:linePitch="360"'
    for nm, o in (("sq_both_mid", obj(kind="pic", wrap="sq_both", hoff=165)), ("sq_both_left", obj(kind="pic", wrap="sq_both", hoff=0)),
                  ("sq_both_dist", obj(kind="pic", wrap="sq_both", hoff=0, dist=(7, 5, 9, 11), voff=10)),
                  ("tight_tri", obj(kind="pic", wrap="tight_tri", hoff=165)), ("tb", obj(kind="pic", wrap="tb", hoff=165, dist=(7, 5, 9, 11), voff=10)),
                  ("sq_both_h200", obj(kind="pic", wrap="sq_both", hoff=0, h=200, voff=20)), ("sq_both_v7", obj(kind="pic", wrap="sq_both", hoff=0, voff=7, h=60))):
        add(f"grid_{nm}", o, grid=G)
    add("grid_sq_both_en", obj(kind="pic", wrap="sq_both", hoff=165), grid=G, lang="en")
    # round 3: the object does not fit above the bottom margin. The paragraph starts at y = 698.75
    # (45 lines before it), the body ends at 769.9 and the page at 841.9; h is the object's height
    for h in (60, 70, 80, 100, 130, 143, 160):
        add(f"bottom3_sq_h{h}", obj(kind="pic", wrap="sq_both", hoff=0, h=h, voff=0), pre_lines=45, p_chars=200)
    for h in (60, 100, 143):
        add(f"bottom3_tb_h{h}", obj(kind="pic", wrap="tb", hoff=0, h=h, voff=0), pre_lines=45, p_chars=200)
    for h in (60, 100):
        add(f"bottom3_none_h{h}", obj(kind="pic", wrap="none", hoff=0, h=h, voff=0), pre_lines=45, p_chars=200)
    # round 4: vertical alignment counted from the paragraph or the line, with the anchor in the
    # middle of the paragraph and at its start
    for vf in ("paragraph", "line"):
        for al in ("top", "center", "bottom", "inside", "outside"):
            add(f"valign_{vf}_{al}", obj(kind="pic", wrap="sq_both", hoff=0, vfrom=vf, voff=al), anchor_at="middle", pre_lines=1)
        for al in ("top", "center", "bottom"):
            add(f"valign_{vf}_{al}_start", obj(kind="pic", wrap="sq_both", hoff=0, vfrom=vf, voff=al), pre_lines=1)
    return cs


def make(out):
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    cs = cases()
    for i, c in enumerate(cs):
        c["id"] = i
    nfile = 0
    for grid in ("", ' w:type="lines" w:linePitch="360"'):
        sel = [c for c in cs if c.get("grid", "") == grid]
        for b in range(0, len(sel), BATCH):
            name = f"wrap_{nfile:02d}"
            build(out / f"{name}.docx", [(c["id"], c) for c in sel[b:b + BATCH]], grid)
            for c in sel[b:b + BATCH]:
                c["file"] = name
            nfile += 1
    (out / "cases.json").write_text(json.dumps(cs, ensure_ascii=False, indent=1))
    print(len(cs), "cases in", nfile, "files")


def page_objects(pg):
    """Rectangles of images and filled shapes on the page (x0, top, x1, bottom)."""
    out = [(x["x0"], x["top"], x["x1"], x["bottom"]) for x in pg.images]
    for r in pg.rects + pg.curves:
        col = r.get("non_stroking_color")
        if col in (None, (1, 1, 1), (1,), 1, [1, 1, 1]) or not r.get("fill"):
            continue
        if r["width"] > 500 and r["height"] > 700:
            continue
        out.append((r["x0"], r["top"], r["x1"], r["bottom"]))
    return out


def lines_of(pg, split=8.0):
    """[(baseline_bottom, [(x0, x1, text)])] top to bottom."""
    chars = [c for c in pg.chars if c["text"].strip()]
    chars.sort(key=lambda c: (round(c["bottom"], 0), c["x0"]))
    rows = []
    for c in chars:
        if rows and abs(rows[-1][0] - c["bottom"]) < 2.0:
            rows[-1][1].append(c)
        else:
            rows.append([c["bottom"], [c]])
    res = []
    for b, cs in rows:
        cs.sort(key=lambda c: c["x0"])
        segs = []
        for c in cs:
            if segs and c["x0"] - segs[-1][1] <= split:
                segs[-1][1] = c["x1"]
                segs[-1][2] += c["text"]
            else:
                segs.append([c["x0"], c["x1"], c["text"]])
        res.append((b, segs))
    return res


def measure(out, suffix="ms", prefix=""):
    import pdfplumber
    out = Path(out)
    cs = json.loads((out / "cases.json").read_text())
    files = sorted({c["file"] for c in cs})
    for f in files:
        pdf = out / f"{f}.{suffix}.pdf"
        if not pdf.exists():
            continue
        with pdfplumber.open(pdf) as p:
            marks = {}
            for pi, pg in enumerate(p.pages):
                m = re.search(r"#(\d{3})#", pg.extract_text() or "")
                if m:
                    marks[int(m.group(1))] = pi
            mine = [c for c in cs if c["file"] == f]
            for k, c in enumerate(mine):
                if not c["name"].startswith(prefix):
                    continue
                if c["id"] not in marks:
                    print(f"== {c['name']}: no page")
                    continue
                first = marks[c["id"]]
                nxt = marks.get(mine[k + 1]["id"], len(p.pages)) if k + 1 < len(mine) else len(p.pages)
                print(f"== {c['id']:03d} {c['name']}  pages {first + 1}..{nxt}")
                for pi in range(first, nxt):
                    pg = p.pages[pi]
                    for o in page_objects(pg):
                        print(f"   page{pi + 1} obj x {o[0]:.1f}..{o[2]:.1f}  y {o[1]:.1f}..{o[3]:.1f}")
                    for b, segs in lines_of(pg):
                        s = "  ".join(f"[{x0:.1f}..{x1:.1f}]{t[:2]}{len(t)}" for x0, x1, t in segs)
                        print(f"   page{pi + 1} b={b:6.1f}  {s}")


if __name__ == "__main__":
    {"make": make, "measure": measure}[sys.argv[1]](*sys.argv[2:])
