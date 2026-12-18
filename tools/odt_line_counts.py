#!/usr/bin/env python3
"""Count, per odt of the corpus, how many differences officework's PDF has
against LibreOffice's PDF (`compare` of tools/ms_compare.py).

    .venv/bin/python tools/odt_line_counts.py [--corpus DIR] [--ref DIR] [--out DIR]
                                             [--only NAME] [--exe PATH] [--no-run]
                                             [--tsv FILE] [--against FILE]
                                             [--list NAME]

* The corpus is `owdata.corpus("odt")`. Our PDFs are written to `<out>/ow/`
  (default `owdata.cmp("odt-counts")`) by the `odt_pdf` example of the paper
  crate, which is built first unless `--exe` names one. `--no-run` counts the
  PDFs that are already there.
* The reference PDFs are `<ref>/<stem>.lo.pdf` (default
  `owdata.cmp("corpus-odt-ref")`). A missing one is made with
  `tools/lo_pdf.py`, one file per call. Several files in one LibreOffice call
  are not used on purpose: an embedded font of one document is then found by
  the next ones, and the reference PDFs change with the order.
* One line per document: the number of differences. The total and the number
  of documents with differences are printed at the end. `--tsv FILE` writes
  `<stem>\\t<count>` lines (-1 for a document that could not be compared).
  `--against FILE` reads such a file and prints the documents whose count
  changed, with the sum of the better and of the worse.
* `--list NAME` prints the differences of the documents whose name contains
  NAME (the first 40 each) instead of only counting.

The differences are all kinds `compare` knows (line missing, y, x, letter x,
colour ...), as in the rounds of docs/design/odf-analysis.ja.adoc.
"""
import argparse
import glob
import os
import subprocess
import sys
from concurrent.futures import ProcessPoolExecutor, ThreadPoolExecutor

import owdata

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PY = os.path.join(ROOT, ".venv", "bin", "python")


def _count(args):
    ow, lo, listing = args
    import ms_compare

    try:
        d = ms_compare.compare(ow, lo)
    except Exception:  # an unreadable PDF counts as -1
        return os.path.basename(ow)[:-7], -1, []
    return os.path.basename(ow)[:-7], len(d), d[:40] if listing else []


def read_tsv(path):
    out = {}
    for ln in open(path, encoding="utf-8"):
        k, _, v = ln.rstrip("\n").partition("\t")
        if k:
            out[k] = int(v)
    return out


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--corpus", default=str(owdata.corpus("odt")))
    ap.add_argument("--ref", default=str(owdata.cmp("corpus-odt-ref")))
    ap.add_argument("--out", default=str(owdata.cmp("odt-counts")))
    ap.add_argument("--only", default="")
    ap.add_argument("--exe", default="")
    ap.add_argument("--no-run", action="store_true")
    ap.add_argument("--tsv", default="")
    ap.add_argument("--against", default="")
    ap.add_argument("--list", default="")
    ap.add_argument("--jobs", type=int, default=6)
    a = ap.parse_args()

    files = sorted(glob.glob(os.path.join(a.corpus, "**", "*.odt"), recursive=True))
    if a.only or a.list:
        files = [f for f in files if (a.only or a.list) in os.path.basename(f)]
    ow_dir = os.path.join(a.out, "ow")
    os.makedirs(ow_dir, exist_ok=True)
    os.makedirs(a.ref, exist_ok=True)

    # Reference PDFs, one LibreOffice call per file
    for f in files:
        stem = os.path.basename(f)[:-4]
        if not os.path.exists(os.path.join(a.ref, stem + ".lo.pdf")):
            subprocess.run([sys.executable, os.path.join(ROOT, "tools/lo_pdf.py"), f, "--out", a.ref], check=False)

    if not a.no_run:
        exe = a.exe
        if not exe:
            env = dict(os.environ, PYO3_PYTHON=PY)
            b = subprocess.run(["cargo", "build", "-q", "-p", "paper", "--example", "odt_pdf"], cwd=ROOT, env=env)
            if b.returncode:
                return b.returncode
            exe = os.path.join(ROOT, "target/debug/examples/odt_pdf")

        def run(f):
            stem = os.path.basename(f)[:-4]
            subprocess.run([exe, f, os.path.join(ow_dir, stem + ".ow.pdf")], capture_output=True)

        with ThreadPoolExecutor(a.jobs) as ex:
            list(ex.map(run, files))

    sys.path.insert(0, os.path.join(ROOT, "tools"))
    pairs = []
    for f in files:
        stem = os.path.basename(f)[:-4]
        ow, lo = os.path.join(ow_dir, stem + ".ow.pdf"), os.path.join(a.ref, stem + ".lo.pdf")
        if os.path.exists(ow) and os.path.exists(lo):
            pairs.append((ow, lo, bool(a.list)))
    with ProcessPoolExecutor(a.jobs) as ex:
        res = list(ex.map(_count, pairs))
    counts = {k: n for k, n, _ in res}
    if a.list:
        for k, n, d in res:
            print(f"== {k}: {n}")
            for x in d:
                print("  ", x)
        return 0
    ok = {k: v for k, v in counts.items() if v >= 0}
    for k, v in sorted(ok.items(), key=lambda kv: -kv[1]):
        if v:
            print(f"{v:6d}  {k}")
    print(f"{len(counts)} documents; errors {len(counts) - len(ok)}; total {sum(ok.values())}; "
          f"with differences {sum(1 for v in ok.values() if v > 0)}")
    if a.tsv:
        with open(a.tsv, "w", encoding="utf-8") as g:
            for k in sorted(counts):
                g.write(f"{k}\t{counts[k]}\n")
    if a.against:
        old = read_tsv(a.against)
        better = worse = 0
        for k in sorted(counts):
            o, n = old.get(k, 0), counts[k]
            if o != n:
                print(f"changed {k}: {o} -> {n}")
                if n > o:
                    worse += n - o
                else:
                    better += o - n
        print(f"better by {better}, worse by {worse}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
