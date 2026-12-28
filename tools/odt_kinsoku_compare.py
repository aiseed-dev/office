#!/usr/bin/env python3
"""Compare where officework and LibreOffice break Japanese lines in an odt.

    python3 tools/odt_kinsoku_compare.py [--work DIR] [-v]

It writes an odt of test paragraphs (a character that may or may not begin or
end a line is put at the end of a line of 24 full-width characters, under
paragraph styles with `style:line-break` and `style:punctuation-wrap`), makes a
PDF of it with LibreOffice (`tools/lo_pdf.py`, its own profile) and one with
officework (`cargo run -p paper --example odt_pdf`), and compares the number of
characters in each line. The text of both PDFs is the same, so the same line
lengths mean the same breaks. Needs `pdftotext` and the font Noto Serif CJK JP.

Why this exists: the lists of ODF's kinsoku were copied from LibreOffice's
`ja_JP.xml` and checked this way (docs/design/odf-analysis.ja.adoc, 2026-11-03).
Characters that LibreOffice draws with another glyph (U+2011) and Latin letters
and digits (the space between them and Japanese text is counted differently at
the end of a line) are known to differ.
"""
import argparse
import os
import subprocess
import sys
import tempfile
import zipfile
from xml.sax.saxutils import escape

N = 24                      # full-width characters per line
FS = 12                     # pt
FONT = "Noto Serif CJK JP"
TEXT_W = N * FS + 0.5       # pt, small slack to avoid float ties
MARGIN_MM = 20
PT_MM = 25.4 / 72
PAGE_W = TEXT_W * PT_MM + 2 * MARGIN_MM

STYLES = {
    "Pdef":   "",
    "Pstrict": 'style:line-break="strict"',
    "Pnormal": 'style:line-break="normal"',
    "Phang":  'style:punctuation-wrap="hanging"',
    "Psimple": 'style:punctuation-wrap="simple"',
    "Pstrict_simple": 'style:line-break="strict" style:punctuation-wrap="simple"',
    "Pnormal_simple": 'style:line-break="normal" style:punctuation-wrap="simple"',
    "Pnormal_hang": 'style:line-break="normal" style:punctuation-wrap="hanging"',
}

KANJI = "一二三四五六七八九十百千万円日月火水木金土山川田中大小上下左右"  # 24 distinct kanji, ID class

def filler(n, start=0):
    return "".join(KANJI[(start + i) % len(KANJI)] for i in range(n))

TAIL = "天地人和平安"

def para_begin(c, rep=1):
    # 始 + filler to fill N chars exactly, then the test string at position N (first overflow), then tail
    return "始" + filler(N - 1) + c * rep + TAIL + "終"

def para_end(c, rep=1):
    # test string's first char at position N-1 (last fitting char)
    return "始" + filler(N - 2) + c * rep + TAIL + "終"

def content(cases):
    ps = []
    for sty, text in cases:
        ps.append(f'<text:p text:style-name="{sty}">{escape(text)}</text:p>')
    auto = "".join(
        f'<style:style style:name="{n}" style:family="paragraph" style:parent-style-name="Standard"><style:paragraph-properties {a}/></style:style>'
        for n, a in STYLES.items())
    return f'''<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" office:version="1.3">
<office:font-face-decls><style:font-face style:name="{FONT}" svg:font-family="&apos;{FONT}&apos;"/></office:font-face-decls>
<office:automatic-styles>{auto}</office:automatic-styles>
<office:body><office:text>{"".join(ps)}</office:text></office:body></office:document-content>'''

def styles_xml():
    return f'''<?xml version="1.0" encoding="UTF-8"?>
<office:document-styles xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" office:version="1.3">
<office:font-face-decls><style:font-face style:name="{FONT}" svg:font-family="&apos;{FONT}&apos;"/></office:font-face-decls>
<office:styles>
<style:default-style style:family="paragraph"><style:paragraph-properties fo:hyphenation-ladder-count="no-limit" style:writing-mode="lr-tb"/><style:text-properties style:font-name="{FONT}" fo:font-size="{FS}pt" style:font-name-asian="{FONT}" style:font-size-asian="{FS}pt" style:font-name-complex="{FONT}" style:font-size-complex="{FS}pt" fo:language="ja" fo:country="JP" style:language-asian="ja" style:country-asian="JP"/></style:default-style>
<style:style style:name="Standard" style:family="paragraph" style:class="text"/>
</office:styles>
<office:automatic-styles>
<style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="{PAGE_W:.3f}mm" fo:page-height="297mm" fo:margin-top="20mm" fo:margin-bottom="20mm" fo:margin-left="{MARGIN_MM}mm" fo:margin-right="{MARGIN_MM}mm"/></style:page-layout>
</office:automatic-styles>
<office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"/></office:master-styles>
</office:document-styles>'''

MANIFEST = '''<?xml version="1.0" encoding="UTF-8"?>
<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.3">
<manifest:file-entry manifest:full-path="/" manifest:version="1.3" manifest:media-type="application/vnd.oasis.opendocument.text"/>
<manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/>
<manifest:file-entry manifest:full-path="styles.xml" manifest:media-type="text/xml"/>
<manifest:file-entry manifest:full-path="settings.xml" manifest:media-type="text/xml"/>
</manifest:manifest>'''

def write_odt(path, cases, settings=None):
    with zipfile.ZipFile(path, "w") as z:
        z.writestr(zipfile.ZipInfo("mimetype"), "application/vnd.oasis.opendocument.text")
        z.writestr("META-INF/manifest.xml", MANIFEST, zipfile.ZIP_DEFLATED)
        z.writestr("content.xml", content(cases), zipfile.ZIP_DEFLATED)
        z.writestr("styles.xml", styles_xml(), zipfile.ZIP_DEFLATED)
        if settings:
            z.writestr("settings.xml", settings, zipfile.ZIP_DEFLATED)


MANIFEST = '''<?xml version="1.0" encoding="UTF-8"?>
<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.3">
<manifest:file-entry manifest:full-path="/" manifest:version="1.3" manifest:media-type="application/vnd.oasis.opendocument.text"/>
<manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/>
<manifest:file-entry manifest:full-path="styles.xml" manifest:media-type="text/xml"/>
</manifest:manifest>'''


def write_odt(path, cases):
    with zipfile.ZipFile(path, "w") as z:
        z.writestr(zipfile.ZipInfo("mimetype"), "application/vnd.oasis.opendocument.text")
        z.writestr("META-INF/manifest.xml", MANIFEST, zipfile.ZIP_DEFLATED)
        z.writestr("content.xml", content(cases), zipfile.ZIP_DEFLATED)
        z.writestr("styles.xml", styles_xml(), zipfile.ZIP_DEFLATED)


BEGIN_SET = list("!%),.:;?]}¢°’”‰′″℃、。々〉》」』】〕ぁぃぅぇぉっゃゅょゎ゛゜ゝゞァィゥェォッャュョヮヵヶ・ーヽヾ！％），．：；？］｝｡｣､･ｧｨｩｪｫｬｭｮｯｰﾞﾟ〜…‥〻゠ㇰ‼⁇")
END_SET = list("$([¥{£‘“〈《「『【〔＄（［｛｢￥〘〖〝")


def cases():
    out = []
    for sty in ["Pdef", "Pstrict", "Pnormal", "Psimple", "Pnormal_simple"]:
        for c in BEGIN_SET:
            out.append((sty, para_begin(c), c))
        for c in END_SET:
            out.append((sty, para_end(c), c))
    return out


def paragraphs(pdf):
    text = subprocess.run(["pdftotext", "-raw", pdf, "-"], capture_output=True, text=True, check=True).stdout
    paras, cur = [], []
    for line in text.replace("\f", "\n").split("\n"):
        if line.strip():
            cur.append(len(line.replace(" ", "")))
            if "終" in line:
                paras.append(cur)
                cur = []
    return paras


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--work", default=None, help="folder for the files (default: a temporary one)")
    ap.add_argument("-v", action="store_true", help="list the paragraphs that differ")
    a = ap.parse_args()
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    work = a.work or tempfile.mkdtemp(prefix="odt-kinsoku-")
    os.makedirs(work, exist_ok=True)
    cs = cases()
    odt = os.path.join(work, "kinsoku.odt")
    write_odt(odt, [(s, t) for s, t, _ in cs])
    subprocess.run([sys.executable, os.path.join(root, "tools", "lo_pdf.py"), odt, "--out", work,
                    "--profile", os.path.join(work, "lo-profile")], check=True)
    ours = os.path.join(work, "kinsoku.ow.pdf")
    env = dict(os.environ)
    subprocess.run(["cargo", "run", "-q", "-p", "paper", "--example", "odt_pdf", "--", odt, ours], cwd=root, check=True, env=env)
    lo, ow = paragraphs(os.path.join(work, "kinsoku.lo.pdf")), paragraphs(ours)
    if not (len(lo) == len(ow) == len(cs)):
        sys.exit(f"paragraph counts differ: LibreOffice {len(lo)}, officework {len(ow)}, test {len(cs)}")
    bad = [(c, x, y) for c, x, y in zip(cs, lo, ow) if x != y]
    print(f"{len(cs) - len(bad)} of {len(cs)} paragraphs break at the same places")
    if a.v:
        for (sty, _, ch), x, y in bad:
            print(f"{sty} U+{ord(ch):04X} {ch}: LibreOffice {x} officework {y}")
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
