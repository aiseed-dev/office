#!/usr/bin/env python3
"""Run the Python examples of the manuals and see whether they work.

    .venv/bin/python tools/manual_examples.py              # Japanese and English
    .venv/bin/python tools/manual_examples.py ja/commands  # only the files whose path holds this
    .venv/bin/python tools/manual_examples.py -v ...       # also list what was left out, and why

Every `[source,python]` block under docs/ja and docs/en is taken from the page and run. The
short examples of the command pages use names that the page takes for granted (`d` a document,
`s` a sheet, `p` a paragraph ...); `samples()` makes them anew for each block. In the books the
blocks of one page follow each other, so they share their names.

The examples open, save and delete files. They run in a folder made for the run, with a home
folder of their own, and with bubblewrap (`bwrap`), when the machine has it, nothing else can be
written and there is no network.

An example that needs the running app, Flet or a printer is not run here: it is only compiled,
and counted as "left out". The package is the one of target/debug/pysheet-stage, which
`cargo test -p pysheet` puts there; set OFFICEWORK_PATH for another one.
"""
import ast
import concurrent.futures
import functools
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
BLOCK = re.compile(r"^\[source,\s*python[^\]]*\]\n(?:\.[^\n]*\n)?(-{4,})\n(.*?)\n\1$", re.M | re.S)
FILE = re.compile(r"""["']([^"'\n]*?\.(?:docx|dotx|xlsx|xltx|odt|ods|ott|ots|adoc|md|csv|txt|png|parquet|html))["']""")
#: What an example needs that is not here -> why it is left out
NEEDS = [
    (re.compile(r"officework\.app|\bxw\.|\bmcp\b"), "the running app"),
    (re.compile(r"\bflet\b|flet_office|\bft\."), "Flet"),
    (re.compile(r"\.print_out\("), "a printer"),
]


def blocks(path):
    text = path.read_text(encoding="utf-8")
    for m in BLOCK.finditer(text):
        yield text[:m.start()].count("\n") + 1, m[2]


# ---- the side that runs the examples (a process of its own for each page) ----

def samples(english=False):
    """The names the short examples take for granted"""
    from datetime import date
    from officework import doc, sheet
    from officework.styles import Alignment, Border, Font, PatternFill, Protection, Side
    d = doc.Doc()
    d.add_heading("見出し", 1)
    p = d.add_paragraph("本文の字です。")
    d.add_paragraph("次の段落です。")
    t = d.add_table(2, 3)
    t.cell(0, 0).text = "品名"
    b = sheet.Book()
    s = b[b.sheet_names[0]]
    for i, row in enumerate([["Item", "Qty", "Price"] if english else ["品名", "数量", "単価"], ["りんご,青森", 2, 100], ["みかん,愛媛", 3, 50], ["りんご,青森", 2, 100]]):
        for j, v in enumerate(row):
            s["ABC"[j] + str(i + 1)] = v
    return dict(d=d, p=p, r=p.runs[0], t=t, cell=t.cell(0, 0), b=b, s=s, ws=s, wb=b, c=s["B2"], date=date,
                Alignment=Alignment, Border=Border, Font=Font, PatternFill=PatternFill, Protection=Protection, Side=Side)


def make_file(name):
    """A file an example opens: a small one of the kind its name says"""
    f = pathlib.Path(name)
    if f.is_absolute() or ".." in f.parts or f.exists():
        return
    f.parent.mkdir(parents=True, exist_ok=True)
    k, x = f.suffix, samples()
    if k in (".docx", ".dotx", ".odt", ".ott", ".adoc", ".md", ".html") and not name.endswith(".sheet.adoc"):
        x["d"].save(str(f))
    elif k in (".xlsx", ".xltx", ".ods", ".ots", ".adoc"):
        x["b"].save(str(f))
    elif k == ".png":
        import struct, zlib
        chunk = lambda t, v: struct.pack(">I", len(v)) + t + v + struct.pack(">I", zlib.crc32(t + v))
        f.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 2, 0, 0, 0))
                      + chunk(b"IDAT", zlib.compress(b"\0\0\0\0")) + chunk(b"IEND", b""))
    elif k == ".csv":
        f.write_text("品名,数量\nりんご,2\n", encoding="utf-8")
    elif k == ".txt":
        f.write_text("メモの字\n", encoding="utf-8")


def tracked(ns):
    """A document with two tracked insertions, read from its file"""
    import io
    import zipfile
    from officework import doc
    ns["d"].save("変更.docx")
    out = io.BytesIO()
    with zipfile.ZipFile("変更.docx") as z, zipfile.ZipFile(out, "w") as w:
        for n in z.namelist():
            b = z.read(n)
            if n == "word/document.xml":
                new = '<w:ins w:id="{0}" w:author="山田" w:date="2026-01-01T00:00:00Z"><w:r><w:t>字{0}</w:t></w:r></w:ins></w:p>'
                head, *rest = b.decode().split("</w:p>")
                b = (head + new.format(91) + rest[0] + new.format(92) + "</w:p>".join(rest[1:])).encode()
            w.writestr(n, b)
    pathlib.Path("変更.docx").write_bytes(out.getvalue())
    ns["d"] = doc.Doc("変更.docx")


# What an example needs to be there first: a piece of its code, and what is done with its names
SETUP = [
    ("d.changes[0]", tracked),
    ('Path("仕事")', lambda ns: (pathlib.Path("仕事").mkdir(exist_ok=True), pathlib.Path("仕事/あ.adoc").write_text("字\n"))),
    ('Path("work")', lambda ns: (pathlib.Path("work").mkdir(exist_ok=True), pathlib.Path("work/a.adoc").write_text("字\n"))),
]


def run_page(page, alone):
    import contextlib
    import io
    import traceback
    english = "docs/en/" in str(page)
    out, ns = [], samples(english)
    for line, code in blocks(pathlib.Path(page)):
        why = next((w for r, w in NEEDS if r.search(code)), None)
        try:
            prog = compile(code, f"{page}:{line}", "exec")
        except SyntaxError as e:
            out.append((line, "NG", f"not Python: {e.msg}"))
            continue
        if why:
            out.append((line, "left out", why))
            continue
        if alone:
            ns = samples(english)
        try:
            for piece, make in SETUP:
                if piece in code:
                    make(ns)
            for n in FILE.findall(code):
                make_file(n)
            with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
                exec(prog, ns)
            out.append((line, "ok", ""))
        except ModuleNotFoundError as e:
            # (a library of its own that the machine does not have)
            out.append((line, "NG" if str(e.name).startswith("officework") else "left out", f"needs {e.name}"))
        except BaseException as e:
            at = [f.lineno for f in traceback.extract_tb(e.__traceback__) if f.filename.startswith(page)]
            out.append((line, "NG", f"line {line + 1 + (at[-1] if at else 0)}: {type(e).__name__}: {str(e)[:200]}"))
    return out


# ---- the side that hands the pages out ----

@functools.cache
def can_shut_in() -> bool:
    """bwrap is there and allowed (a container or a system policy may refuse it)"""
    return bool(shutil.which("bwrap")) and subprocess.run(
        ["bwrap", "--ro-bind", "/", "/", "--unshare-net", "true"], capture_output=True).returncode == 0


def page_result(page, package):
    with tempfile.TemporaryDirectory(prefix="manual-examples-") as tmp:
        work = pathlib.Path(tmp) / "work"
        home = pathlib.Path(tmp) / "home"
        work.mkdir()
        home.mkdir()
        cmd = [sys.executable, str(pathlib.Path(__file__).resolve()), "--page", str(page)]
        env = {**os.environ, "HOME": str(home), "XDG_CONFIG_HOME": str(home / ".config"), "XDG_RUNTIME_DIR": str(home),
               "PYTHONPATH": str(package), "PYTHONDONTWRITEBYTECODE": "1", "TMPDIR": str(home)}
        for k in ("DISPLAY", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS"):
            env.pop(k, None)
        if can_shut_in():
            cmd = ["bwrap", "--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc", "--bind", tmp, tmp,
                   "--unshare-net", "--die-with-parent", "--chdir", str(work), *cmd]
        try:
            r = subprocess.run(cmd, cwd=work, env=env, capture_output=True, text=True, timeout=120, stdin=subprocess.DEVNULL)
        except subprocess.TimeoutExpired:
            return [(0, "NG", "the page took more than 120 seconds")]
        try:
            return json.loads(r.stdout.splitlines()[-1])
        except (IndexError, ValueError):
            return [(0, "NG", "the process ended: " + (r.stderr.strip()[-300:] or f"exit {r.returncode}"))]


def main():
    if "--page" in sys.argv:
        page = sys.argv[-1]
        print(json.dumps(run_page(page, "/commands/" in page)))
        return 0
    args = [a for a in sys.argv[1:] if not a.startswith("-")]
    package = pathlib.Path(os.environ.get("OFFICEWORK_PATH", ROOT / "target/debug/pysheet-stage")).resolve()
    if not (package / "officework").is_dir():
        sys.exit(f"no package at {package}: run cargo test -p pysheet first")
    pages = [p for lang in ("ja", "en") for p in sorted((ROOT / "docs" / lang).rglob("*.adoc"))
             if (not args or any(a in str(p) for a in args)) and next(blocks(p), None)]
    if not pages:
        sys.exit("no page with a Python example was found")
    n = {"ok": 0, "NG": 0, "left out": 0}
    with concurrent.futures.ThreadPoolExecutor(min(8, os.cpu_count() or 2)) as ex:
        for p, res in zip(pages, ex.map(lambda p: page_result(p, package), pages)):
            for line, state, text in res:
                n[state] += 1
                if state == "NG" or (state != "ok" and "-v" in sys.argv):
                    print(f"{state}  {p.relative_to(ROOT)}:{line}  {text}")
    print(f"examples: {sum(n.values())} of {len(pages)} pages, {n['ok']} worked, {n['NG']} did not, {n['left out']} left out")
    return 1 if n["NG"] else 0


if __name__ == "__main__":
    sys.exit(main())
