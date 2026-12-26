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


# Without a display (a build machine) Flet starts a web server instead of its socket, and
# wants flet-web. Nothing is drawn here, so any name will do
if sys.platform.startswith("linux"):
    os.environ.setdefault("DISPLAY", ":0")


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

# ── the lookup on PATH: pip's launcher of the same name is not the app ────
# With a venv activated the launcher (`aiseed-office = "officework.app:main"`)
# is first on PATH. Taking it for the app made it start itself without end.
import io
import zipfile

NAME = "aiseed-office" + (".exe" if sys.platform == "win32" else "")
SCRIPT = (
    "#!/usr/bin/python3\n# -*- coding: utf-8 -*-\nimport re\nimport sys\n"
    "from officework.app import main\nif __name__ == '__main__':\n    sys.exit(main())\n"
)


def executable(path, data):
    with open(path, "wb") as f:
        f.write(data)
    os.chmod(path, os.stat(path).st_mode | stat.S_IXUSR)


with tempfile.TemporaryDirectory() as d:
    venv, venv2, wrap, real = (os.path.join(d, n) for n in ("venv", "venv2", "wrap", "real"))
    for folder in (venv, venv2, wrap, real):
        os.mkdir(folder)
    # pip's launcher as a text script (Linux, macOS)
    executable(os.path.join(venv, NAME), SCRIPT.encode())
    # pip's launcher as Windows has it: a program with a zip at its end,
    # the script compressed in it
    packed = io.BytesIO()
    with zipfile.ZipFile(packed, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("__main__.py", SCRIPT * 20)
    executable(os.path.join(venv2, NAME), b"MZ" + bytes(5000) + b"#!python.exe\r\n" + packed.getvalue())
    # a script that wraps the app (the tar.gz has one), and the app
    executable(os.path.join(wrap, NAME), b'#!/usr/bin/env bash\nexec "$here/bin/aiseed-office" "$@"\n')
    executable(os.path.join(real, NAME), b"\x7fELF" + bytes(9000))
    check(app._is_launcher(os.path.join(venv, NAME)), "the text launcher is not recognised")
    check(app._is_launcher(os.path.join(venv2, NAME)), "the zip launcher is not recognised")
    check(not app._is_launcher(os.path.join(wrap, NAME)), "a wrapper script is taken for the launcher")
    check(not app._is_launcher(os.path.join(real, NAME)), "the app is taken for the launcher")
    old_path = os.environ.get("PATH", "")
    try:
        os.environ["PATH"] = os.pathsep.join([venv, venv2, real, wrap])
        check(app._on_path(NAME) == os.path.join(real, NAME), f"the launcher was found first: {app._on_path(NAME)}")
        os.environ["PATH"] = os.pathsep.join([venv, wrap, real])
        check(app._on_path(NAME) == os.path.join(wrap, NAME), "the wrapper script was skipped")
        os.environ["PATH"] = os.pathsep.join([venv, venv2])
        check(app._on_path(NAME) is None, "only launchers on PATH, and one was taken for the app")
    finally:
        os.environ["PATH"] = old_path

    # A launcher that was started in place of the app starts nothing again:
    # it says how to install the app and ends
    me = os.path.join(venv, NAME)
    started = []
    saved = (sys.argv, app.subprocess.Popen, app._exe, os.environ.get(app._STARTED), app._libs_message)
    app.subprocess.Popen = lambda *a, **k: started.append(a)
    app._exe = lambda *a, **k: me
    app._libs_message = lambda exe: None  # it runs ldd, through the Popen replaced above
    try:
        sys.argv = [me[:-4] if me.endswith(".exe") else me]  # pip's script drops ".exe"
        os.environ[app._STARTED] = app._child_env(me)[app._STARTED]
        try:
            app.main()
            check(False, "a launcher started as the app went on")
        except SystemExit as e:
            check(e.code == app._HOWTO, "a launcher started as the app does not say how to install it")
        check(not started, "a launcher started as the app started something")
        # started by something else (the app ran a program that calls the launcher): it goes on
        os.environ[app._STARTED] = os.path.join(real, NAME)
        app._exe = lambda *a, **k: os.path.join(real, NAME)
        check(app.main() == 0 and len(started) == 1, "the launcher did not start the app")
        check(started[0][0] == [os.path.join(real, NAME)], f"started {started[0]}")
    finally:
        sys.argv, app.subprocess.Popen, app._exe = saved[:3]
        app._libs_message = saved[4]
        if saved[3] is None:
            os.environ.pop(app._STARTED, None)
        else:
            os.environ[app._STARTED] = saved[3]

# ── Windows: setup.exe does not put the app on PATH ───────────────────────
# The folders it proposes are looked at (and, on Windows, the folder its
# uninstall entry names, which this test cannot make up)
saved_env = {k: os.environ.get(k) for k in ("LOCALAPPDATA", "ProgramFiles")}
try:
    os.environ["LOCALAPPDATA"], os.environ["ProgramFiles"] = os.path.join("L", "local"), os.path.join("P", "files")
    places = app._windows_places("aiseed-office.exe")
    check(os.path.join("L", "local", "Programs", "aiseed office", "aiseed-office.exe") in places, f"the user's folder: {places}")
    check(os.path.join("P", "files", "aiseed office", "aiseed-office.exe") in places, f"the machine's folder: {places}")
finally:
    for k, v in saved_env.items():
        if v is None:
            os.environ.pop(k, None)
        else:
            os.environ[k] = v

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

        # ── before_main, name, assets_dir and upload_dir go on to Flet ────
        given = {}

        async def recorded(target, **k):
            given.update(k)
            return await saved_run_async(target, **k)

        ours = {"before_main": lambda page: None, "name": "x", "assets_dir": d, "upload_dir": d}
        ft.run_async = recorded
        try:
            ow.run(main, **ours)
        finally:
            ft.run_async = saved_run_async
        check({k: given.get(k) for k in ours} == ours and given["view"] is None, f"arguments for Flet: {given}")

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
