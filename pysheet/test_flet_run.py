# officework.flet.run: the entry point that starts the installed officework
# as the window of a Flet program. No display is needed: the window is
# replaced by a small script that does what the real one does (connects to
# the page URL, ends on EOF).
#
#   cd /tmp && python -P pysheet/test_flet_run.py      (-P: use the installed officework)
#
# Skipped (exit 0, says so) when flet is not installed.
import os
import signal
import stat
import sys
import tempfile
import threading

try:
    import flet as ft  # noqa: F401
except ImportError:
    print("flet is not installed: skipped")
    sys.exit(0)

from officework import app
from officework import flet as ow


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


def main(page):  # never called: the fake window does not register
    pass


# ── the app is missing: the way to install it is said, Flet is not started ─
def boom(*a, **k):
    raise AssertionError("Flet was started although the app is missing")


saved_exe, saved_run_async = app._exe, ft.run_async
app._exe = lambda *a, **k: None
ft.run_async = boom
try:
    ow.run(main)
    check(False, "run() returned although the app is missing")
except SystemExit as e:
    check(e.code == app._HOWTO, "the message is not the install message")
    check("aiseed office" in e.code and "releases" in e.code, "the install message does not say where")
app._exe, ft.run_async = saved_exe, saved_run_async

# ── view, host and port are not accepted ──────────────────────────────────
for k in ("view", "host", "port"):
    try:
        ow.run(main, **{k: 1})
        check(False, f"run() took {k}")
    except TypeError:
        pass

# ── the lookup: the environment variable first ────────────────────────────
with tempfile.TemporaryDirectory() as d:
    fake = os.path.join(d, "officework")
    open(fake, "w").close()
    old = os.environ.get("OFFICEWORK_AISEED_OFFICE")
    os.environ["OFFICEWORK_AISEED_OFFICE"] = fake
    check(app._exe() == fake, "OFFICEWORK_AISEED_OFFICE is not used")
    if old is None:
        del os.environ["OFFICEWORK_AISEED_OFFICE"]
    else:
        os.environ["OFFICEWORK_AISEED_OFFICE"] = old

# ── the address ───────────────────────────────────────────────────────────
real = ow._is_windows
try:
    ow._is_windows = lambda: False
    url, port, uds = ow._choose_address()
    check(port == 0 and url == uds and not url.startswith("tcp://"), f"unix address: {url} {port}")
    check(os.path.isdir(os.path.dirname(uds)) and not os.path.exists(uds), "unix socket folder")
    check(len(uds) < 100, "unix socket path too long")
    os.rmdir(os.path.dirname(uds))
    ow._is_windows = lambda: True
    url, port, uds = ow._choose_address()
    check(uds is None and port > 0 and url == f"tcp://localhost:{port}", f"tcp address: {url} {port}")
finally:
    ow._is_windows = real

# ── the address is what Flet's server really uses (a Unix socket) ─────────
if sys.platform != "win32":
    # ── a window that ends at once: run() returns ────────────────────────
    with tempfile.TemporaryDirectory() as d:
        win = os.path.join(d, "officework")
        with open(win, "w") as f:
            f.write("#!/bin/sh\nexit 0\n")
        os.chmod(win, os.stat(win).st_mode | stat.S_IXUSR)
        app._exe = lambda *a, **k: win
        ow.run(main)
        check("flet_desktop" not in sys.modules, "flet_desktop was imported")

        # ── a window that stays until the socket closes; Ctrl+C ends run() ─
        win2 = os.path.join(d, "officework2")
        log = os.path.join(d, "args.txt")
        with open(win2, "w") as f:
            f.write(
                f"#!{sys.executable}\n"
                "import socket, sys\n"
                f"open({log!r}, 'w').write(' '.join(sys.argv[1:]))\n"
                "s = socket.socket(socket.AF_UNIX)\n"
                "s.connect(sys.argv[1])\n"
                "while s.recv(4096):\n"
                "    pass\n"
            )
        os.chmod(win2, os.stat(win2).st_mode | stat.S_IXUSR)
        app._exe = lambda *a, **k: win2
        timer = threading.Timer(1.5, lambda: os.kill(os.getpid(), signal.SIGINT))
        before = signal.getsignal(signal.SIGINT)
        timer.start()
        ow.run(main)
        timer.join()
        got = open(log).read().split()
        check(len(got) == 2 and os.path.basename(got[1]) == "window.pid", f"window arguments: {got}")
        check(not os.path.exists(got[0]) and not os.path.exists(os.path.dirname(got[0])), "socket folder left behind")
        check(signal.getsignal(signal.SIGINT) is before, "SIGINT handler not restored")
        check("flet_desktop" not in sys.modules, "flet_desktop was imported")

app._exe = saved_exe
print("ok")
