#!/usr/bin/env python3
"""Compare where officework and LibreOffice break lines of mixed Japanese and
Latin text in an odt.

    python3 tools/odt_mixed_compare.py [--work DIR] [--seed N] [--count N] [-v]

It writes an odt of test paragraphs made of Japanese words, Latin words,
numbers and punctuation in random order (the same paragraphs for the same
seed), each one set at several line lengths, makes a PDF of it with
LibreOffice (`tools/lo_pdf.py`, its own profile) and one with officework
(`cargo run -p paper --example odt_pdf`), and compares the text of every line.
Needs `pdftotext` and the font Noto Serif CJK JP.

Why this exists: the line breaking of ODF follows LibreOffice
(docs/design/odf-analysis.ja.adoc). `tools/odt_kinsoku_compare.py` tests the
kinsoku lists with Japanese text only; this one tests what happens next to
Latin letters, digits and signs: the space between Japanese and Latin text
(`style:text-autospace`) and the break after a hyphen.
"""
import argparse
import os
import random
import subprocess
import sys
import tempfile
import zipfile
from xml.sax.saxutils import escape

FS = 12                      # pt
FONT = "Noto Serif CJK JP"
MARGIN_MM = 20
PT_MM = 25.4 / 72
# Line lengths, in full-width characters (plus a small slack against ties)
WIDTHS = [14, 17, 20, 23, 26]

JA = ["東京", "大阪府", "会議", "お知らせ", "ありがとう", "ご案内", "株式会社", "電話番号", "について", "です。",
      "ます、", "の", "を", "は", "ひらがな", "カタカナ", "ソフトウェア", "日本語", "平成"]
LATIN = ["Office", "word", "Excel", "tel", "ABC", "format", "e-mail", "Linux", "PDF", "x", "Hello", "data"]
NUM = ["1", "12", "123", "2026", "03-1234-5678", "1234-5678", "3.14", "50", "1,000", "A-1", "03-"]
SIGN = ["%", "(", ")", "/", "-", "&", "@"]


def paragraph(r):
    parts = []
    for _ in range(r.randint(12, 24)):
        k = r.random()
        if k < 0.5:
            parts.append(r.choice(JA))
        elif k < 0.7:
            parts.append(r.choice(LATIN))
        elif k < 0.9:
            parts.append(r.choice(NUM))
        else:
            parts.append(r.choice(SIGN))
        if r.random() < 0.3 and not parts[-1][0] in "()%":
            parts[-1] += " "
    return "始" + "".join(parts) + "終"


def make_odt(path, paras, width_chars):
    pw = (width_chars * FS + 0.5) * PT_MM + 2 * MARGIN_MM
    ps = "".join(f"<text:p>{escape(t)}</text:p>" for t in paras)
    ns = ('xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" '
          'xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" '
          'xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" '
          'xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" '
          'xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"')
    face = f'<office:font-face-decls><style:font-face style:name="{FONT}" svg:font-family="&apos;{FONT}&apos;"/></office:font-face-decls>'
    content = f'<?xml version="1.0" encoding="UTF-8"?><office:document-content {ns} office:version="1.3">{face}<office:body><office:text>{ps}</office:text></office:body></office:document-content>'
    styles = (f'<?xml version="1.0" encoding="UTF-8"?><office:document-styles {ns} office:version="1.3">{face}<office:styles>'
              f'<style:default-style style:family="paragraph"><style:paragraph-properties style:writing-mode="lr-tb"/>'
              f'<style:text-properties style:font-name="{FONT}" fo:font-size="{FS}pt" style:font-name-asian="{FONT}" style:font-size-asian="{FS}pt" '
              f'style:font-name-complex="{FONT}" style:font-size-complex="{FS}pt" fo:language="ja" fo:country="JP" style:language-asian="ja" style:country-asian="JP"/></style:default-style>'
              f'<style:style style:name="Standard" style:family="paragraph" style:class="text"/></office:styles>'
              f'<office:automatic-styles><style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="{pw:.3f}mm" fo:page-height="297mm" '
              f'fo:margin-top="20mm" fo:margin-bottom="20mm" fo:margin-left="{MARGIN_MM}mm" fo:margin-right="{MARGIN_MM}mm"/></style:page-layout></office:automatic-styles>'
              f'<office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"/></office:master-styles></office:document-styles>')
    manifest = ('<?xml version="1.0" encoding="UTF-8"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.3">'
                '<manifest:file-entry manifest:full-path="/" manifest:version="1.3" manifest:media-type="application/vnd.oasis.opendocument.text"/>'
                '<manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/>'
                '<manifest:file-entry manifest:full-path="styles.xml" manifest:media-type="text/xml"/></manifest:manifest>')
    with zipfile.ZipFile(path, "w") as z:
        z.writestr(zipfile.ZipInfo("mimetype"), "application/vnd.oasis.opendocument.text")
        z.writestr("META-INF/manifest.xml", manifest, zipfile.ZIP_DEFLATED)
        z.writestr("content.xml", content, zipfile.ZIP_DEFLATED)
        z.writestr("styles.xml", styles, zipfile.ZIP_DEFLATED)


def paragraphs(pdf):
    """The lines of every paragraph (the paragraph ends in the line with 終)."""
    text = subprocess.run(["pdftotext", "-raw", pdf, "-"], capture_output=True, text=True, check=True).stdout
    paras, cur = [], []
    for line in text.replace("\f", "\n").split("\n"):
        if line.strip():
            cur.append(line)
            if "終" in line:
                paras.append(cur)
                cur = []
    return paras


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--work", default=None)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--count", type=int, default=60, help="paragraphs for each line length")
    ap.add_argument("-v", action="store_true", help="show the paragraphs that differ")
    a = ap.parse_args()
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    work = a.work or tempfile.mkdtemp(prefix="odt-mixed-")
    os.makedirs(work, exist_ok=True)
    r = random.Random(a.seed)
    paras = [paragraph(r) for _ in range(a.count)]
    tot = bad = 0
    odts = []
    for w in WIDTHS:
        odt = os.path.join(work, f"mixed{w}.odt")
        make_odt(odt, paras, w)
        odts.append(odt)
    subprocess.run([sys.executable, os.path.join(root, "tools", "lo_pdf.py"), *odts, "--out", work,
                    "--profile", os.path.join(work, "lo-profile")], check=True)
    for w, odt in zip(WIDTHS, odts):
        ours = os.path.join(work, f"mixed{w}.ow.pdf")
        subprocess.run(["cargo", "run", "-q", "-p", "paper", "--example", "odt_pdf", "--", odt, ours], cwd=root, check=True)
        lo, ow = paragraphs(os.path.join(work, f"mixed{w}.lo.pdf")), paragraphs(ours)
        if not (len(lo) == len(ow) == len(paras)):
            sys.exit(f"width {w}: paragraph counts differ: LibreOffice {len(lo)}, officework {len(ow)}, test {len(paras)}")
        n = 0
        for p, x, y in zip(paras, lo, ow):
            if x != y:
                n += 1
                if a.v:
                    print(f"--- width {w}: {p}\n  LibreOffice: {' / '.join(x)}\n  officework:  {' / '.join(y)}")
        print(f"width {w}: {len(paras) - n} of {len(paras)} paragraphs break at the same places")
        tot += len(paras)
        bad += n
    print(f"total: {tot - bad} of {tot}")
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
