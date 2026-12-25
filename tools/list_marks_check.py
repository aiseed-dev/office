#!/usr/bin/env python3
"""Compares the marks of lists with those in a PDF of the same document, made by Word or LibreOffice.

  .venv/bin/python tools/list_marks_check.py <list of files>

Each line of the list is a docx file; the PDF stands beside it as <name>.ms.pdf or <name>.pdf. A
mark is right when it stands before the first letters of its paragraph in the text of the PDF.
Bullets are not compared: a PDF often has no letter for them.
"""
import collections
import os
import re
import subprocess
import sys
import unicodedata
from concurrent.futures import ThreadPoolExecutor

import pypdfium2

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def plain(s):
    return re.sub(r"\s|[\ufffe\u0002\u00ad]", "", unicodedata.normalize("NFKC", s))


def pdf_text(path):
    doc = pypdfium2.PdfDocument(path)
    return plain("".join(doc[i].get_textpage().get_text_range() for i in range(len(doc))))


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    files = [l.strip() for l in open(sys.argv[1]) if l.strip()]
    env = {**os.environ, "PYO3_PYTHON": os.path.join(REPO, ".venv/bin/python")}
    subprocess.run(["cargo", "build", "-q", "--profile", "typing", "-p", "paper", "--example", "list_marks"], cwd=REPO, env=env, check=True)
    program = os.path.join(REPO, "target/typing/examples/list_marks")
    with ThreadPoolExecutor(8) as pool:
        ours = list(pool.map(lambda f: subprocess.run([program, f], capture_output=True, text=True).stdout, files))
    right = wrong = unseen = 0
    bad = collections.OrderedDict()
    for f, out in zip(files, ours):
        pdf = next((p for p in (f[:-5] + ".ms.pdf", f[:-5] + ".pdf") if os.path.exists(p)), None)
        if pdf is None:
            continue
        text = pdf_text(pdf)
        for line in out.splitlines():
            mark, _, words = line.partition("\t")
            mark, words = plain(mark), plain(words)[:10]
            if len(words) < 3 or not any(c.isalnum() for c in mark):
                continue
            at = [m.start() for m in re.finditer(re.escape(words), text)]
            if not at:
                unseen += 1
            elif any(text[:i].endswith(mark) for i in at):
                right += 1
            else:
                wrong += 1
                bad.setdefault(f, []).append((mark, text[max(0, at[0] - 8):at[0]], words))
    print(f"{right} marks right, {wrong} wrong in {len(bad)} files, {unseen} whose text is not in the PDF")
    for f, rows in bad.items():
        print(f"{os.path.basename(f)[:40]}: {len(rows)}")
        for mark, there, words in rows[:int(os.environ.get('SHOW', '3'))]:
            print(f"    {mark!r}  in the PDF after {there!r}: {words!r}")


if __name__ == "__main__":
    main()
