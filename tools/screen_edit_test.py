#!/usr/bin/env python3
"""Edit real documents in the running app with the pointer and the keys, and look at the screen.

    .venv/bin/python tools/screen_edit_test.py --docs FOLDER --bin PROGRAM [--workers 4] [--rounds 8]
        [--ops 6] [--seed N] [--out FOLDER]

Each round opens a copy of a document in an app of its own on a display nobody sees, goes to a
place drawn by chance, and clicks, types, drags and presses keys there. Then four things are checked:

* the app is still running and answers
* the document written to a file and opened again holds the same text and formats (`adoc`)
* the screen after the edits equals the screen of the saved file opened anew, at the same place.
  A part of the page that was not drawn again after an edit shows up here
* undo to the first state gives the text of the beginning back

The pictures of a round that differs are kept in OUT with the changed box, to be looked at; one
picture of every round is kept as well, because letters over each other can be equal both times.
A run is repeated with its seed. It takes minutes: run it before a release, not at every change.
Linux only. Needs Xephyr, libXtst, xwd and Pillow. The user's settings, clipboard and windows are
not touched: HOME, the runtime folder and the display are made for the run.
"""
import argparse
import ctypes
import glob
import json
import os
import random
import shutil
import socket
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor

from PIL import Image, ImageChops

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, "tools"))
SIZE = (1100, 1000)
KEYS = {"shift": "Shift_L", "ctrl": "Control_L", "alt": "Alt_L"}
WORDS = ["abc", "2026", "x", "word"]


class Hand:
    """The pointer and the keyboard of one display (XTEST)."""

    def __init__(self, display):
        self.x = ctypes.CDLL("libX11.so.6")
        self.t = ctypes.CDLL("libXtst.so.6")
        self.x.XOpenDisplay.restype = ctypes.c_void_p
        self.x.XOpenDisplay.argtypes = [ctypes.c_char_p]
        self.x.XFlush.argtypes = [ctypes.c_void_p]
        self.x.XStringToKeysym.restype = ctypes.c_ulong
        self.x.XStringToKeysym.argtypes = [ctypes.c_char_p]
        self.x.XKeysymToKeycode.restype = ctypes.c_ubyte
        self.x.XKeysymToKeycode.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
        self.t.XTestFakeMotionEvent.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_ulong]
        for f in (self.t.XTestFakeButtonEvent, self.t.XTestFakeKeyEvent):
            f.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]
        self.d = self.x.XOpenDisplay(display.encode())
        if not self.d:
            raise RuntimeError(f"cannot open {display}")

    def go(self, wait=0.03):
        self.x.XFlush(self.d)
        time.sleep(wait)

    def move(self, x, y):
        self.t.XTestFakeMotionEvent(self.d, -1, int(x), int(y), 0)
        self.go()

    def button(self, n, down):
        self.t.XTestFakeButtonEvent(self.d, n, int(down), 0)
        self.go()

    def click(self, x, y, times=1, n=1):
        self.move(x, y)
        for _ in range(times):
            self.button(n, True)
            self.button(n, False)
        self.go(0.15)

    def drag(self, x0, y0, x1, y1):
        self.move(x0, y0)
        self.button(1, True)
        for i in range(1, 9):
            self.move(x0 + (x1 - x0) * i / 8, y0 + (y1 - y0) * i / 8)
        self.button(1, False)
        self.go(0.15)

    def wheel(self, n):
        for _ in range(abs(n)):
            self.button(5 if n > 0 else 4, True)
            self.button(5 if n > 0 else 4, False)
        self.go(0.2)

    def key(self, spec, times=1):
        *mods, name = spec.split("+")
        code = lambda k: self.x.XKeysymToKeycode(self.d, self.x.XStringToKeysym(k.encode()))
        for _ in range(times):
            for m in mods:
                self.t.XTestFakeKeyEvent(self.d, code(KEYS[m]), 1, 0)
            self.t.XTestFakeKeyEvent(self.d, code(name), 1, 0)
            self.t.XTestFakeKeyEvent(self.d, code(name), 0, 0)
            for m in reversed(mods):
                self.t.XTestFakeKeyEvent(self.d, code(KEYS[m]), 0, 0)
            self.go(0.02)
        self.go(0.1)


class App:
    def __init__(self, seat, path):
        self.seat, self.log = seat, open(os.path.join(seat.dir, "app.log"), "ab")
        env = {k: v for k, v in os.environ.items() if k not in ("WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS")}
        env.update(DISPLAY=seat.display, XMODIFIERS="@im=none", MESA_VK_WSI_DEBUG="sw", OFFICEWORK_NO_BLINK="1",
                   HOME=seat.home, XDG_RUNTIME_DIR=seat.run, LANG="ja_JP.UTF-8")
        for s in glob.glob(seat.run + "/**/*.sock", recursive=True):
            os.unlink(s)
        self.p = subprocess.Popen([seat.bin, path], env=env, stdout=self.log, stderr=self.log)
        end = time.time() + 40
        while time.time() < end and self.p.poll() is None:
            r = self.ask("status", quiet=True)
            if r and r.get("path"):
                break
            time.sleep(0.3)
        else:
            raise RuntimeError("the app did not open the document")
        self.settle()
        # The notes of a missing font and the like cover a part of the page
        for _ in range(4):
            if not self.ask("ui_state").get("msg"):
                break
            self.ask("press", id="msg-ok")
            time.sleep(0.2)
        for note in ("notice-ok", "folder-notice-close"):
            self.ask("press", id=note)
        self.settle()

    def ask(self, verb, quiet=False, **args):
        path = self.seat.run + "/aiseed-office/aiseed-office.sock"
        try:
            with socket.socket(socket.AF_UNIX) as s:
                s.settimeout(60)
                s.connect(path)
                s.sendall((json.dumps({"cmd": verb, **args}) + "\n").encode())
                buf = b""
                while not buf.endswith(b"\n"):
                    b = s.recv(1 << 16)
                    if not b:
                        break
                    buf += b
            return json.loads(buf)
        except (OSError, ValueError):
            if quiet:
                return None
            raise RuntimeError(f"no answer to {verb}" + ("" if self.p.poll() is None else f": the app ended ({self.p.returncode})"))

    def shot(self):
        from nested_display import window_of
        env = {k: v for k, v in os.environ.items() if k != "LD_LIBRARY_PATH"}
        subprocess.run(["xrefresh", "-display", self.seat.display], env=env, check=True)
        time.sleep(0.25)
        data = subprocess.run(["xwd", "-silent", "-display", self.seat.display, "-id", window_of(self.seat.display)],
                              env=env, capture_output=True, check=True).stdout
        import struct
        h = struct.unpack(">25I", data[:100])
        return Image.frombuffer("RGB", (h[4], h[5]), data[h[0] + h[19] * 12:], "raw", "BGRX", h[12], 1).copy()

    def settle(self):
        """The picture once two in a row are equal."""
        a = self.shot()
        for _ in range(12):
            b = self.shot()
            if a.tobytes() == b.tobytes():
                return b
            a = b
        return a

    def close(self):
        if self.p.poll() is None:
            self.p.terminate()
            try:
                self.p.wait(5)
            except subprocess.TimeoutExpired:
                self.p.kill()
                self.p.wait()
        self.log.close()


class Seat:
    """A display, a home folder and a runtime folder of its own."""

    def __init__(self, n, args):
        self.display, self.dir = f":{args.display + n}", os.path.join(args.out, f"seat{n}")
        self.home, self.run, self.bin = self.dir + "/home", f"{args.run}/{n}", args.bin
        for d in (self.home, self.run):
            os.makedirs(d, exist_ok=True)
        os.chmod(self.run, 0o700)
        env = {k: v for k, v in os.environ.items() if k != "LD_LIBRARY_PATH"}
        self.x = subprocess.Popen([sys.executable, "-I", ROOT + "/tools/nested_display.py", "start", self.display,
                                   "x".join(map(str, SIZE))], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        for _ in range(50):
            time.sleep(0.2)
            try:
                self.hand = Hand(self.display)
                return
            except RuntimeError:
                pass
        raise RuntimeError(f"no display {self.display}")

    def close(self):
        self.x.terminate()
        self.x.wait(10)


# The part of the picture that shows the page: inside the rulers, the scroll bars and the panels
PAGE = (95, 217, 803, 815)
# Where the picture begins on the display
AT = (22, 50)


def spot(rng):
    return AT[0] + rng.randint(PAGE[0] + 40, PAGE[2] - 30), AT[1] + rng.randint(PAGE[1] + 15, PAGE[3] - 15)


# The buttons of the ribbon that change the text or the paragraph at once
BUTTONS = ["italic", "underline", "strikeout", "superscript", "subscript", "incfont", "decfont", "markers", "numbering",
           "incoffset", "decoffset", "align-left", "align-center", "align-right", "align-dist", "clearstyle", "pagebreak",
           "footnote"]


# The buttons of the table panel, pressed with the caret in a table
TABLE = ["t-row-above", "t-row-below", "t-col-left", "t-col-right", "t-del-row", "t-del-col", "t-dist-rows", "t-dist-cols",
         "t-b-all", "t-b-none", "t-b-outer", "t-b-top", "t-b-bottom", "t-b-innerh"]


def one_step(rng, hand, app):
    """One operation; returns what was done, for the report."""
    boxes = [b for b in app.ask("drawing_boxes").get("drawing_boxes", [])
             if PAGE[0] < b["px"][0] < PAGE[2] and PAGE[1] < b["px"][1] < PAGE[3]]
    kind = rng.choice(["type", "type", "enter", "delete", "bold", "select", "tab", "cut", "undo redo", "button", "button", "button", "table", "table"] + ["drawing"] * (3 if boxes else 0))
    x, y = spot(rng)
    if kind == "drawing":
        b = rng.choice(boxes)
        x, y = b["px"][0] + AT[0], b["px"][1] + AT[1]
        hand.drag(x, y, x + rng.randint(-80, 80), y + rng.randint(-60, 60))
        hand.key("Escape")
        return f"drag {b['kind']} {b['index']}"
    if kind == "select":
        x2, y2 = spot(rng)
        hand.drag(x, y, x2, y2)
        what = rng.choice(["ctrl+b", "ctrl+u", "Delete", "x"])
        hand.key(what)
        return f"select {x},{y}-{x2},{y2} {what}"
    if kind == "button":
        b = rng.choice(BUTTONS)
        if rng.random() < 0.5:
            x2, y2 = spot(rng)
            hand.drag(x, y, x2, y2)
            where = f"select {x},{y}-{x2},{y2}"
        else:
            hand.click(x, y)
            where = f"click {x},{y}"
        app.ask("press", id=b)
        time.sleep(0.1)
        return f"{where} button {b}"
    if kind == "table":
        # A few places are tried: a table is not everywhere
        b = rng.choice(TABLE)
        for _ in range(4):
            hand.click(x, y)
            if app.ask("press", id=b).get("ok"):
                time.sleep(0.1)
                return f"click {x},{y} table {b}"
            x, y = spot(rng)
        return f"click {x},{y}"
    hand.click(x, y, 2 if kind in ("bold", "cut") else 1)
    if kind == "type":
        w = rng.choice(WORDS)
        for c in w:
            hand.key(c)
        return f"click {x},{y} type {w}"
    if kind == "undo redo":
        hand.key("a")
        hand.key("ctrl+z")
        hand.key("ctrl+y")
        return f"click {x},{y} a undo redo"
    k, n = {"enter": ("Return", 1), "delete": (rng.choice(["BackSpace", "Delete"]), rng.randint(1, 5)), "bold": ("ctrl+b", 1),
            "tab": ("Tab", 1), "cut": ("ctrl+x", 1)}[kind]
    hand.key(k, n)
    return f"click {x},{y} {k} x{n}"


def at_place(hand, app, down):
    """The picture of the page with the caret at the top of the document and the view `down` steps below."""
    hand.key("Escape", 2)
    hand.key("ctrl+Home")
    app.settle()
    hand.move((PAGE[0] + PAGE[2]) // 2, (PAGE[1] + PAGE[3]) // 2)
    # (Ctrl+Home shows the caret, which can leave the view a little below the top)
    hand.wheel(-30)
    hand.wheel(down)
    # On the title bar: without a window manager the keys go to the window under the pointer
    hand.move(AT[0] + 700, AT[1] + 48)
    return app.settle()


def differs(a, b):
    """The box where two pictures of the page differ by more than a trace, or None."""
    d = ImageChops.difference(a.crop(PAGE), b.crop(PAGE)).convert("L").point(lambda v: 255 if v > 40 else 0)
    return d.getbbox()


def one_round(seat, doc, seed, args):
    rng, name = random.Random(seed), os.path.splitext(os.path.basename(doc))[0]
    work = os.path.join(seat.dir, f"in{os.path.splitext(doc)[1]}")
    saved = os.path.join(seat.dir, f"out{os.path.splitext(doc)[1]}")
    shutil.copy(doc, work)
    os.chmod(work, 0o644)
    out, app, faults, steps = os.path.join(args.out, f"{name[:40]}-{seed}"), None, [], []
    try:
        app = App(seat, work)
        first, down = app.ask("adoc")["adoc"], rng.randint(0, args.scroll)
        at_place(seat.hand, app, down)
        for _ in range(args.ops):
            steps.append(one_step(rng, seat.hand, app))
            if app.p.poll() is not None:
                raise RuntimeError(f"the app ended ({app.p.returncode})")
            state = app.ask("ui_state")
            if set(state["open"]) & {"menu", "msg_box", "list", "pw"}:
                seat.hand.key("Escape", 2)
        edited = app.ask("adoc")["adoc"]
        now = at_place(seat.hand, app, down)
        r = app.ask("save", path=saved)
        if not r.get("ok"):
            raise RuntimeError(f"save: {r}")
        # Back to the beginning: an undo step for each operation, and some more for the typed letters
        for _ in range(12):
            before = app.ask("adoc")["adoc"]
            seat.hand.key("ctrl+z", 8)
            if app.ask("adoc")["adoc"] == before:
                break
        if app.ask("adoc")["adoc"] != first:
            faults.append("undo to the beginning")
            open(out + ".first.adoc", "w").write(first)
            open(out + ".undone.adoc", "w").write(app.ask("adoc")["adoc"])
        app.close()
        app = App(seat, saved)
        if app.ask("adoc")["adoc"] != edited:
            faults.append("text or formats after saving")
            open(out + ".a.adoc", "w").write(edited)
            open(out + ".b.adoc", "w").write(app.ask("adoc")["adoc"])
        new = at_place(seat.hand, app, down)
        box = differs(now, new)
        if box:
            faults.append(f"screen {box}")
        pair = Image.new("RGB", (2 * (PAGE[2] - PAGE[0]) + 10, PAGE[3] - PAGE[1]), (200, 0, 0))
        pair.paste(now.crop(PAGE), (0, 0))
        pair.paste(new.crop(PAGE), (PAGE[2] - PAGE[0] + 10, 0))
        pair.save(out + (".diff.png" if box else ".png"))
    except Exception as e:  # noqa: BLE001 - every kind of fault goes into the report
        faults.append(f"{type(e).__name__}: {e}")
    finally:
        if app:
            app.close()
    return {"doc": name, "seed": seed, "down": locals().get("down"), "ops": len(steps), "steps": steps, "faults": faults}


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--docs", required=True)
    p.add_argument("--bin", required=True)
    p.add_argument("--workers", type=int, default=4)
    p.add_argument("--rounds", type=int, default=8)
    p.add_argument("--ops", type=int, default=6)
    p.add_argument("--scroll", type=int, default=60)
    p.add_argument("--limit", type=float, default=600, help="seconds after which no new round begins")
    p.add_argument("--seed", type=int, default=int(time.time()))
    p.add_argument("--display", type=int, default=70)
    p.add_argument("--out", required=True)
    p.add_argument("--run", default="/tmp/ow-screen-edit")
    args = p.parse_args()
    os.makedirs(args.out, exist_ok=True)
    docs = sorted(f for f in glob.glob(args.docs + "/*") if f.lower().endswith((".docx", ".odt", ".adoc", ".md")))
    rng = random.Random(args.seed)
    jobs = [(rng.choice(docs), args.seed * 1000 + i) for i in range(args.rounds)]
    seats, results, end = [], [], time.time() + args.limit

    def work(n):
        seat = seats[n]
        done = []
        for d, s in jobs[n::args.workers]:
            if time.time() > end:
                break
            done.append(one_round(seat, d, s, args))
        return done

    try:
        for n in range(args.workers):
            seats.append(Seat(n, args))
        with ThreadPoolExecutor(args.workers) as ex:
            for r in ex.map(work, range(args.workers)):
                results += r
    finally:
        for s in seats:
            s.close()
    with open(os.path.join(args.out, "report.json"), "w") as f:
        json.dump({"seed": args.seed, "results": results}, f, ensure_ascii=False, indent=1)
    bad = [r for r in results if r["faults"]]
    for r in bad:
        print(r["doc"][:40], r["seed"], "; ".join(r["faults"])[:200])
    print(f"seed {args.seed}: {len(results)} rounds, {sum(r['ops'] for r in results)} operations, {len(bad)} rounds with a finding")


if __name__ == "__main__":
    main()
