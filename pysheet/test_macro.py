# A macro of a binder is found by name and run from Python (`xw.run_macro`).
#
# The macros live in the binder (the folder with pyproject.toml), under
# [project.entry-points."officework.plugins"] and "officework.ribbon". This
# checks that `run_macro` finds them there, puts the binder on sys.path, calls
# the function, and says so when a name is missing.
#
# By hand:
#   .venv/bin/python pysheet/test_macro.py
import os
import sys
import tempfile

from officework.app import sheet as xw


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


d = tempfile.mkdtemp(prefix="ow-run-macro-")
os.makedirs(os.path.join(d, "macros"))
open(os.path.join(d, "macros", "__init__.py"), "w").close()
with open(os.path.join(d, "macros", "補助.py"), "w", encoding="utf-8") as f:
    f.write("def 文言():\n    return '走りました'\n")
with open(os.path.join(d, "macros", "書く.py"), "w", encoding="utf-8") as f:
    f.write(
        "import os\n"
        "from macros.補助 import 文言\n\n"
        "def main():\n"
        "    open(os.path.join(os.environ['OFFICEWORK_BINDER'], '結果.txt'), 'w', encoding='utf-8').write(文言())\n"
    )
with open(os.path.join(d, "macros", "ボタン.py"), "w", encoding="utf-8") as f:
    f.write("def 押す():\n    open(__file__ + '.pressed', 'w').write('1')\n")
with open(os.path.join(d, "pyproject.toml"), "w", encoding="utf-8") as f:
    f.write(
        "[project]\nname = 't'\nversion = '0.1.0'\n\n"
        '[project.entry-points."officework.plugins"]\n"月末の書き込み" = "macros.書く:main"\n\n'
        '[project.entry-points."officework.ribbon"]\n"請求書" = "macros.ボタン:押す"\n'
    )

os.environ["OFFICEWORK_BINDER"] = d
got = xw.run_macro("月末の書き込み")
check(got == "macros.書く:main", got)
check(open(os.path.join(d, "結果.txt"), encoding="utf-8").read() == "走りました", "the macro did not run")

# The binder is found from the current folder when the variable is not set
del os.environ["OFFICEWORK_BINDER"]
os.chdir(os.path.join(d, "macros"))
check(xw.run_macro("請求書", where="ribbon") == "macros.ボタン:押す", "ribbon entry")
check(os.path.exists(os.path.join(d, "macros", "ボタン.py.pressed")), "the ribbon macro did not run")

# A name from the other group is not found when `where` is given; a missing name says so
for name, where in (("月末の書き込み", "ribbon"), ("ない", None)):
    try:
        xw.run_macro(name, where=where)
    except LookupError as e:
        check("pyproject" not in str(e) or name in str(e), str(e))
    else:
        check(False, f"{name} must not be found")
print("ok")
