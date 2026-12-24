# The names of the modules that work on the open app: `officework.app.sheet` and
# `officework.app.doc`, and the names before 0.21 (`officework.calc`, `officework.writer`),
# which written macros use. No app is needed here: a small server answers in its place.
#   cd /tmp && python -P pysheet/test_app_names.py      (-P: use the installed officework)
import json
import os
import socket
import subprocess
import sys
import tempfile
import threading

import officework

# The processes started here use the officework this one found, also where it is not installed
# (the copy that `cargo test -p pysheet` makes)
ENV = dict(os.environ, PYTHONUTF8="1", PYTHONPATH=os.pathsep.join(
    [os.path.dirname(os.path.dirname(os.path.abspath(officework.__file__)))]
    + [p for p in [os.environ.get("PYTHONPATH")] if p]))


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


# Each way of importing, in a process of its own: the order of the imports must not matter
for code in (
    "from officework import calc as xw; from officework.app import sheet as s; assert xw is s",
    "from officework.app import sheet as s; from officework import calc as xw; assert xw is s",
    "import officework.calc; assert officework.calc.__name__ == 'officework.app.sheet'",
    "from officework.calc import Book; from officework.app.sheet import Book as B; assert B is Book",
    "from officework import writer; from officework.app import doc; assert writer is doc and doc.Doc",
    "from officework.app import doc; import officework.writer as w; assert w is doc",
    "from officework.writer import Doc; from officework.app.doc import Doc as D; assert D is Doc",
    # the modules for files are other modules, and stay what they are
    "import officework; from officework.app import sheet, doc; from officework import sheet as fs, doc as fd;"
    " assert fs is not sheet and fd is not doc and officework.sheet is fs and fs.load_workbook and fd.Document",
    "from officework.app import main, _exe, _is_launcher; import officework.mcp" if "mcp" in sys.argv
    else "from officework.app import main, _exe, _is_launcher",
):
    r = subprocess.run([sys.executable, "-P", "-c", code], capture_output=True, text=True, env=ENV)
    check(r.returncode == 0, f"{code}\n{r.stderr}")

# The command is found and says how to import
r = subprocess.run([sys.executable, "-P", "-m", "officework.app", "--help"], capture_output=True, text=True,
                   encoding="utf-8", env=ENV)
check(r.returncode == 0 and "from officework.app import sheet as xw" in r.stdout, r.stdout + r.stderr)

if hasattr(socket, "AF_UNIX") and os.name != "nt":
    # A macro written with the old name reaches the app as one with the new name does
    d = tempfile.mkdtemp(prefix="ow-n-")
    path = os.path.join(d, "s")
    srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    srv.bind(path)
    srv.listen(8)
    seen = []

    def serve():
        while True:
            c, _ = srv.accept()
            with c, c.makefile("rwb") as f:
                for line in f:
                    q = json.loads(line)
                    seen.append(q["cmd"])
                    f.write(json.dumps({"ok": True, "showing": "document", "format": "通知文"}).encode() + b"\n")
                    f.flush()

    threading.Thread(target=serve, daemon=True).start()
    env = dict(ENV, OFFICEWORK_SOCK=path, OFFICEWORK_DOC="1")
    for name in ("from officework import writer as doc", "from officework.app import doc"):
        del seen[:]
        r = subprocess.run([sys.executable, "-P", "-c", name + "\nprint(doc.Doc.attach().format)"],
                           capture_output=True, text=True, encoding="utf-8", env=env, timeout=30)
        check(r.returncode == 0 and r.stdout.strip() == "通知文" and "ping" in seen, (name, r.stdout, r.stderr, seen))

print("app names: ok")
