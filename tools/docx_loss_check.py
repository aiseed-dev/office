#!/usr/bin/env python3
"""Counts what a save of docx files loses: elements and attributes of every part under word/.

Each file is saved twice by `ooxml/examples/resave.rs`: as it was read, and with every paragraph
and table written anew, as an edit in each of them would do. An element or an attribute of which
there are fewer afterwards is printed with the number of files, the number lost and one file.
Relationship and paragraph ids are not compared, and empty w:rPr and w:pPr are left out.

  python3 tools/docx_loss_check.py <folder of docx files>

It says what is fewer, not what is wrong: `nil` borders become `none` and a page break at the end
of a paragraph becomes `w:pageBreakBefore` of the next one. It takes about 10 seconds for 160
files. A regular check, and one to run after a change of the docx reader or writer.
"""
import collections
import os
import re
import subprocess
import sys
import tempfile
import zipfile
from concurrent.futures import ProcessPoolExecutor

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
IDS = {"w:id", "r:id", "r:embed", "r:link", "w14:paraId", "w14:textId", "id"}


def counts(z, names):
    c = collections.Counter()
    for n in names:
        x = z.read(n).decode("utf8", "replace")
        x = re.sub(r"<w:rPr\s*/>|<w:rPr></w:rPr>|<w:pPr\s*/>", "", x)
        for tag, attrs in re.findall(r'<([A-Za-z0-9]+:[A-Za-z0-9]+)((?:\s+[\w:]+="[^"]*")*)', x):
            c[tag] += 1
            for k, v in re.findall(r'([\w:]+)="([^"]*)"', attrs):
                if k.startswith("xmlns") or "rsid" in k or k in IDS:
                    continue
                c[f"{tag} {k}"] += 1
                if len(v) < 14 and not v[:1].isdigit() and v[:1] != "-":
                    c[f"{tag} {k}={v}"] += 1
    return c


def parts(z):
    """The parts by name without their number (a save can rename styles2.xml to styles.xml)"""
    d = collections.defaultdict(list)
    for n in z.namelist():
        if n.startswith("word/") and n.endswith(".xml"):
            d[re.sub(r"\d*\.xml$", "", n)].append(n)
    return d


def one(job):
    path, out = job
    name, lost = os.path.basename(path), []
    for kind in "se":
        try:
            a, b = zipfile.ZipFile(path), zipfile.ZipFile(os.path.join(out, kind + name))
        except (OSError, zipfile.BadZipFile):
            lost.append((kind, "-", "the file was not saved", 1, name))
            continue
        pa, pb = parts(a), parts(b)
        for part, names in pa.items():
            was, now = counts(a, names), counts(b, pb.get(part, []))
            lost += [(kind, part, k, was[k] - now[k], name) for k in was if now[k] < was[k]]
    return lost


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    folder = sys.argv[1]
    files = [os.path.join(folder, f) for f in sorted(os.listdir(folder)) if f.lower().endswith(".docx")]
    env = {**os.environ, "PYO3_PYTHON": os.path.join(REPO, ".venv/bin/python")}
    build = ["cargo", "build", "-q", "--profile", "typing", "-p", "ooxml", "--example", "resave"]
    subprocess.run(build, cwd=REPO, env=env, check=True)
    program = os.path.join(REPO, "target/typing/examples/resave")
    workers = min(8, os.cpu_count() or 1)
    with tempfile.TemporaryDirectory(dir=os.path.join(REPO, "target/typing")) as out:
        runs = [subprocess.Popen([program, out, *files[i::workers]]) for i in range(workers)]
        failed = [r.wait() for r in runs]
        total = collections.defaultdict(lambda: [0, 0, ""])
        with ProcessPoolExecutor(workers) as pool:
            for lost in pool.map(one, [(f, out) for f in files]):
                for kind, part, what, n, name in lost:
                    t = total[kind, part, what]
                    t[0], t[1], t[2] = t[0] + 1, t[1] + n, name
    print(f"{len(files)} files" + (", a save ended with an error" if any(failed) else ""))
    for kind, title in (("s", "saved as read"), ("e", "every paragraph and table written anew")):
        rows = sorted((v, k) for k, v in total.items() if k[0] == kind)[::-1]
        print(f"== {title}: {len(rows)} kinds with fewer than before")
        for (docs, n, name), (_, part, what) in rows[:60]:
            print(f"{docs}\t{n}\t{part}\t{what}\t{name}")


if __name__ == "__main__":
    main()
