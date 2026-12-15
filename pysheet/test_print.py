# print_out of the engine (sheet.Book and doc.Doc): the PDF is made, handed to lp and removed.
# No real printing: a fake `lp` that records its arguments is put first in PATH.
import os
import stat
import sys
import tempfile

from officework import _spool, doc
from officework import sheet as office_sheet


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


if os.name == "nt":
    print("print_out: skipped on Windows (no lp)")
    sys.exit(0)

work = tempfile.mkdtemp(prefix="print-test-")
log = os.path.join(work, "lp.log")
fake = os.path.join(work, "bin")
os.mkdir(fake)
script = os.path.join(fake, "lp")
with open(script, "w") as f:
    f.write(
        '#!/bin/sh\n'
        'if [ "$FAKE_LP_FAIL" = 1 ]; then echo "lp: The printer or class does not exist." >&2; exit 1; fi\n'
        'printf "%%s\\n" "$*" >> "%s"\n'
        'for a in "$@"; do last="$a"; done\n'
        'head -c 5 "$last" >> "%s"; echo >> "%s"\n'
        'echo "request id is fake-1 (1 file(s))"\n' % (log, log, log)
    )
os.chmod(script, os.stat(script).st_mode | stat.S_IEXEC)
os.environ["PATH"] = fake + os.pathsep + os.environ["PATH"]

# The arguments
check(_spool.lp_args(None, 1, "a.pdf") == ["-n", "1", "a.pdf"], "default printer: no -d")
check(_spool.lp_args("HL-1", 3, "a.pdf") == ["-d", "HL-1", "-n", "3", "a.pdf"], "printer and copies")
for bad in (("-o", 1), ("", 1), ("X", 0)):
    try:
        _spool.lp_args(bad[0], bad[1], "a.pdf")
        check(False, f"{bad} should be refused")
    except ValueError:
        pass

# A document
d = doc.Doc()
d.add_paragraph("Hello")
msg = d.print_out("HL-1", copies=2)
check(msg == "request id is fake-1 (1 file(s))", f"the spooler's answer comes back: {msg!r}")
line = open(log).read().splitlines()
check(line[0].startswith("-d HL-1 -n 2 ") and line[0].endswith("print.pdf"), f"lp arguments: {line[0]!r}")
check(line[1] == "%PDF-", f"lp got a PDF: {line[1]!r}")
path = line[0].split()[-1]
check(not os.path.exists(path), "the temporary PDF is removed")

# A book, on the default printer
b = office_sheet.Book()
b.active["A1"] = "x"
b.print_out()
line = open(log).read().splitlines()
check(line[2].startswith("-n 1 "), f"default printer has no -d: {line[2]!r}")

# A refusal carries the spooler's message
os.environ["FAKE_LP_FAIL"] = "1"
try:
    d.print_out("nope")
    check(False, "a refused job should raise")
except RuntimeError as e:
    check("does not exist" in str(e), f"the spooler's message is kept: {e}")
print("print_out OK")
