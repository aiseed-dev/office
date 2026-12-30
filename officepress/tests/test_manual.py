# The manual with pictures (docs/manual) builds with aiseed press: nothing leads nowhere, every
# picture has its words, and the figures are those of figures.py. By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_manual.py
import os
import shutil
import subprocess
import sys
import tempfile

from officepress import site

DOCS = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "docs", "manual")


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


r = subprocess.run([sys.executable, "-I", os.path.join(DOCS, "figures.py"), "--check"], capture_output=True, text=True)
check(r.returncode == 0, r.stdout + r.stderr)

root = tempfile.mkdtemp(prefix="ow-manual-")
src = os.path.join(root, "ja")
shutil.copytree(os.path.join(DOCS, "ja"), src, ignore=shutil.ignore_patterns("公開"))
b = site.build(src)
check(not b.broken_links and not b.no_alt and not b.unknown_marks, (b.broken_links, b.no_alt, b.unknown_marks))
# the only warning: the front page is the page `index`
check(len(b.warnings) == 1 and "front page" in b.warnings[0], b.warnings)
out = os.path.join(src, "公開")
for name in ("index.html", "start.html", "write.html"):
    with open(os.path.join(out, name), encoding="utf-8") as f:
        text = f.read()
    # the pages stand in a folder of another site: no address from its top
    check('href="/' not in text and 'src="/' not in text, name)
shutil.rmtree(root, ignore_errors=True)
print("manual: ok")
