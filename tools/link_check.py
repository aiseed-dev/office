#!/usr/bin/env python3
"""The links between the documents that users read lead somewhere.

Looks at the manuals (`docs/ja`, `docs/en`, `officepress/docs`), the READMEs and the pages of the
packages: `link:` and `xref:` and `image::` of AsciiDoc, `](…)` of Markdown. A link to a file has
to name a file of the repository, and `#anchor` an anchor or a heading of that file. Links to this
repository on GitHub are read as links to its files. Other addresses are not opened: the check
does not use the network.

    python3 tools/link_check.py
"""
import re
import sys
from pathlib import Path
from urllib.parse import unquote

ROOT = Path(__file__).resolve().parent.parent
GLOBS = ("README*.adoc", "docs/*.adoc", "docs/ja/**/*.adoc", "docs/en/**/*.adoc", "officepress/docs/**/*.adoc",
         "pysheet/README*.md", "flet-office/README*.md", "officepress/README*.md", "packaging/**/README*.md")
SKIP = (".flatpak-builder/", "build-dir/", "packaging/out/")
HERE = re.compile(r"https://github\.com/aiseed-dev/office(?:work)?/(?:blob|tree|raw)/[^/]+/")
ADOC = re.compile(r"(?:link:|xref:|image::?)(\+\+.*?\+\+|[^\s\[\]]+)\[|<<([^\s<>,]+?\.adoc(?:#[^>,]*)?)(?:,[^>]*)?>>")
MD = re.compile(r"\]\(([^)\s]+)\)")
# Asciidoctor does not read a `link:` whose address has a blank: it is written %20
BLANK = re.compile(r"link:(?!\+\+)([^\s\[\]`][^\[\]\n`]* [^\[\]\n`]*)\[")
# Blocks that show source text
FENCE = re.compile(r"^(-{4,}|\.{4,}|`{3,}).*?^\1\s*$", re.M | re.S)


def anchors(p: Path) -> set:
    src = p.read_text(encoding="utf-8")
    out = set(re.findall(r"\[\[([^\],]+)", src)) | set(re.findall(r"\[#([^\],.%]+)", src))
    for h in re.findall(r"^(?:=+|#+) (.+)$", src, re.M):
        h = re.sub(r"[`*_]", "", h).strip()
        out |= {h, "_" + re.sub(r"[^\w]+", "_", h.lower()).strip("_"), re.sub(r"[^\w\- ]", "", h.lower()).replace(" ", "-")}
    return out


def main() -> int:
    files = sorted({p for g in GLOBS for p in ROOT.glob(g) if not any(s in p.as_posix() for s in SKIP)})
    bad, n = [], 0
    for p in files:
        src = p.read_text(encoding="utf-8")
        shown = FENCE.sub(lambda m: "\n" * m.group(0).count("\n"), src)
        for m in BLANK.finditer(shown) if p.suffix == ".adoc" else ():
            line = shown[shown.rfind("\n", 0, m.start()) + 1:m.start()]
            if line.count("`") % 2 == 0 and not line.startswith("//"):
                bad.append(f"{p.relative_to(ROOT)}:{shown.count(chr(10), 0, m.start()) + 1}  a blank in the address (write %20): {m[1]}")
        rx = MD if p.suffix == ".md" else ADOC
        for m in rx.finditer(shown):
            # A sample of the notation between backquotes is not a link
            line = shown[shown.rfind("\n", 0, m.start()) + 1:m.start()]
            if line.count("`") % 2 or line.startswith("//"):
                continue
            to = next(g for g in m.groups() if g).strip("+")
            base = p.parent
            if HERE.match(to):
                to, base = HERE.sub("", to), ROOT
            if re.match(r"[a-z][a-z0-9+.-]*:|\{", to):
                continue
            n += 1
            name, _, at = unquote(to).partition("#")
            target = (base / name) if name else p
            where = f"{p.relative_to(ROOT)}:{shown.count(chr(10), 0, m.start()) + 1}"
            if not target.exists():
                bad.append(f"{where}  no such file: {to}")
            elif at and target.suffix in (".adoc", ".md") and at not in anchors(target):
                bad.append(f"{where}  no such place: {to}")
    if len(files) < 500 or n < 500:
        bad.append(f"only {len(files)} files and {n} links were found: have the documents moved?")
    for b in bad:
        print(b, file=sys.stderr)
    print(f"{n} links in {len(files)} documents, {len(bad)} lead nowhere")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
