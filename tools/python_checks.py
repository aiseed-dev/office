#!/usr/bin/env python3
"""Run the Python tests that compare officework with openpyxl and python-docx, and the pages' own code.

`cargo test -p pysheet` runs the tests that need nothing but the engine. These need openpyxl and
python-docx too, or are written like a user's script: `test/basic_*.py`, `test/same_code_docx.py`,
`pysheet/test_chart.py`, `test_font.py` and `test_readme.py`. Each runs in its own empty folder.

    PYTHONPATH=<folder of the officework package> python3 tools/python_checks.py
"""
import concurrent.futures as cf
import os
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCRIPTS = sorted((ROOT / "test").glob("basic_*.py")) + [ROOT / "test/same_code_docx.py"] + [
    ROOT / "pysheet" / n for n in ("test_chart.py", "test_font.py", "test_readme.py")]


def run(p: Path):
    with tempfile.TemporaryDirectory() as tmp:
        try:
            r = subprocess.run([sys.executable, "-P", str(p)], cwd=tmp, capture_output=True, text=True,
                               timeout=180, encoding="utf-8", errors="replace",
                               env={**os.environ, "PYTHONUTF8": "1", "PYTHONDONTWRITEBYTECODE": "1"})
        except subprocess.TimeoutExpired:
            return p, 1, "no end after 180 seconds"
        return p, r.returncode, r.stdout + r.stderr


def main() -> int:
    bad = 0
    with cf.ThreadPoolExecutor() as ex:
        for p, code, out in ex.map(run, SCRIPTS):
            print(f"{'ok' if code == 0 else 'FAILED'}  {p.relative_to(ROOT)}")
            if code:
                bad += 1
                print("\n".join("    " + x for x in out.splitlines()[-25:]))
                if os.environ.get("GITHUB_ACTIONS"):
                    # The log needs a sign-in; the annotations of a run do not
                    print(f"::error title={p.name}::{' '.join(out.splitlines()[-6:])[:900]}")
    print(f"{len(SCRIPTS)} scripts, {bad} failed")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
