#!/usr/bin/env python3
"""How wide Excel's `#` is in each face: probes and analysis.

A number that does not fit its cell is printed as a row of `#`, and how many
fit depends on the width of `#` in the face (bold is wider). `typeset::font::
hash_em_face` holds the widths measured: Yu Gothic regular 0.587 em (Excel
16.0.20430, 2026-10-13). The bold face and the other fonts are measured here.

    python3 tools/gen_hash_probe.py probes DIR          # one workbook
    python3 tools/winvm_pdf.py DIR/hash.xlsx --out DIR  # Excel prints it (Windows VM)
    python3 tools/gen_hash_probe.py table DIR           # em per font, face and size

Each row of the probe has 1e15 with the format `#,##0` in a column of 10
digits, which cannot hold it, so the cell shows `#`. The width of the word in
the PDF over the number of `#` in it is the advance of `#`.
"""
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import gen_row_fit as g  # noqa: E402

FACES = [(f, b, s) for f in g.FONTS for b in (False, True) for s in (11, 14)]


def probes(out):
    out.mkdir(parents=True, exist_ok=True)
    fonts = "".join(
        f'<font>{"<b/>" if b else ""}<sz val="{s}"/><name val="{f}"/><family val="3"/></font>' for f, b, s in FACES)
    xfs = "".join(
        f'<xf numFmtId="3" fontId="{i + 1}" fillId="0" borderId="0" xfId="0" applyNumberFormat="1" applyFont="1"/>'
        for i in range(len(FACES)))
    rows = "".join(f'<row r="{i + 1}"><c r="A{i + 1}" s="{i + 1}"><v>1000000000000000</v></c></row>'
                   for i in range(len(FACES)))
    g.package(out / "hash.xlsx", "游ゴシック", 11, fonts, xfs, rows,
              '<cols><col min="1" max="1" width="10" customWidth="1"/></cols>')
    print(f"{len(FACES)} rows in {out / 'hash.xlsx'}")


def table(d):
    pdf = d / "hash.ms.pdf"
    t = subprocess.run(["pdftotext", "-bbox", str(pdf), "-"], capture_output=True, text=True, check=True).stdout
    words = re.findall(r'<word xMin="([\d.]+)" yMin="[\d.]+" xMax="([\d.]+)" yMax="[\d.]+">(#+)</word>', t)
    if len(words) != len(FACES):
        print(f"{len(words)} words of # for {len(FACES)} faces: some number was not drawn as #")
    for (f, b, s), (a, z, h) in zip(FACES, words):
        n = len(h)
        print(f"{f} {'bold' if b else 'regular'} {s}pt: {n} # over {float(z) - float(a):.3f}pt = {(float(z) - float(a)) / n / s:.4f} em")


if __name__ == "__main__":
    a = sys.argv[1:]
    if len(a) == 2 and a[0] == "probes":
        probes(Path(a[1]))
    elif len(a) == 2 and a[0] == "table":
        table(Path(a[1]))
    else:
        raise SystemExit(__doc__)
