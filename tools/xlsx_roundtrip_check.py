#!/usr/bin/env python3
"""Open each xlsx with the engine, save it, and list what the save lost.

    .venv/bin/python tools/xlsx_roundtrip_check.py [--out DIR] [--summary] FILE_OR_DIR...

Each part kind (worksheet, table, styles, drawing, chart, ...) is reduced to a
counter of (parent/tag) and (parent/tag@attribute); a key whose count is lower
after the save is reported as `kind  key  before -> after`.  Parts are compared
by kind, not by name (the writer renumbers sheets and tables).  A part kind that
vanishes entirely is reported as `kind  <part>`.
"""
import argparse, collections, os, re, sys, zipfile
from xml.etree import ElementTree as ET

def kind(name):
    if name.startswith("xl/worksheets/sheet"): return "worksheet"
    if name.startswith("xl/chartsheets/"): return "chartsheet"
    if name.startswith("xl/tables/"): return "table"
    if name.startswith("xl/charts/chart") or name.startswith("xl/charts/"): return "chart:" + re.sub(r"\d+", "N", os.path.basename(name))
    if name.startswith("xl/drawings/drawing"): return "drawing"
    if name.startswith("xl/theme/"): return "theme"
    if name.startswith("xl/comments"): return "comments"
    if name.startswith("xl/pivot"): return "pivot:" + re.sub(r"\d+", "N", name)
    return re.sub(r"\d+", "N", name)

def local(t): return t.rsplit("}", 1)[-1]

def counter(data):
    c = collections.Counter()
    try:
        root = ET.fromstring(data)
    except ET.ParseError:
        return c
    def walk(e, parent):
        k = parent + "/" + local(e.tag)
        c[k] += 1
        for a in e.attrib:
            c[k + "@" + local(a)] += 1
        for ch in e:
            walk(ch, local(e.tag))
    walk(root, "")
    return c

def scan(path):
    out = {}
    with zipfile.ZipFile(path) as z:
        for n in z.namelist():
            if n.endswith(".xml") or n.endswith(".rels") or n.endswith(".vml"):
                if n.endswith(".rels") or n == "[Content_Types].xml": continue
                out.setdefault(kind(n), collections.Counter()).update(counter(z.read(n)))
            else:
                out.setdefault("bin:" + kind(n), collections.Counter())[n.rsplit(".", 1)[-1]] += 1
    return out

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default="/mnt/hdd2/officework/roundtrip")
    ap.add_argument("--summary", action="store_true")
    ap.add_argument("--bin", help="a built sheet example `xlsx_round` to save with instead of the Python engine")
    ap.add_argument("paths", nargs="+")
    a = ap.parse_args()
    if not a.bin:
        from officework import sheet
    files = []
    for p in a.paths:
        if os.path.isdir(p):
            for d, _, fs in os.walk(p):
                files += [os.path.join(d, f) for f in sorted(fs) if f.lower().endswith((".xlsx", ".xlsm")) and not f.startswith("~$")]
        else: files.append(p)
    os.makedirs(a.out, exist_ok=True)
    total = collections.Counter(); bad = 0
    if a.bin:
        import subprocess
        args = [x for f in files for x in (f, os.path.join(a.out, os.path.basename(f)))]
        r = subprocess.run([a.bin] + args, capture_output=True, text=True)
        print(r.stdout, r.stderr[-500:], end="")
    for f in files:
        dst = os.path.join(a.out, os.path.basename(f))
        try:
            if not a.bin:
                sheet.Book.open(f).save(dst)
            elif not os.path.exists(dst):
                raise RuntimeError("not saved")
        except Exception as e:
            print(f"FAIL {os.path.basename(f)}: {str(e)[:120]}"); bad += 1; continue
        # The saved file must be well-formed XML in every part
        with zipfile.ZipFile(dst) as zz:
            for n in zz.namelist():
                if n.endswith((".xml", ".rels")):
                    try:
                        ET.fromstring(zz.read(n))
                    except ET.ParseError as e:
                        print(f"BAD XML {os.path.basename(f)} {n}: {e}"); bad += 1
        b, c = scan(f), scan(dst)
        lines = []
        for k, cnt in b.items():
            after = c.get(k, collections.Counter())
            for key, n in cnt.items():
                if after.get(key, 0) < n:
                    lines.append((k, key, n, after.get(key, 0)))
                    total[(k, key)] += 1
        if lines and not a.summary:
            print("==", os.path.basename(f))
            for k, key, n, m in lines: print(f"  {k}  {key}  {n} -> {m}")
    print("\n== summary: files with each loss")
    for (k, key), n in sorted(total.items(), key=lambda x: (-x[1], x[0])): print(f"{n:4d}  {k}  {key}")
    print("save failures:", bad, "files:", len(files))
main()
