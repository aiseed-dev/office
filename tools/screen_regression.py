"""Screen regression check for the writer and calc of aiseed office.

    .venv/bin/python tools/screen_regression.py                    # shoot every screen, compare, report
    .venv/bin/python tools/screen_regression.py --only 'w-home*,c-file-*'
    .venv/bin/python tools/screen_regression.py --app calc
    .venv/bin/python tools/screen_regression.py --accept w-home c-ribbon-home   # after looking at the report
    .venv/bin/python tools/screen_regression.py --accept all-new   # first baseline of screens that have none
    .venv/bin/python tools/screen_regression.py --list
    .venv/bin/python tools/screen_regression.py --eo-shot w-home   # shoot Euro-Office on :61 as that screen
    .venv/bin/python tools/screen_regression.py --eo-seed          # crop old side-by-side pairs

What it does: for each screen of tools/screen_regression.toml it starts the app (writer or
calc) on its own nested display with a scratch HOME, drives it through the socket
API and, where the socket has no command, through the pointer and keys of
tools/x_drive.py, waits until two captures are equal, shoots, and compares with
the accepted image. The report (summary.txt and report.html) is written to
<data>/screen-regression/runs/<date-time>/ and lists only the screens that changed, each
with the accepted image, the new image, the changed box and the Euro-Office image
of the same screen when one is stored.

It builds nothing. It runs the debug binaries target/debug/writer and
target/debug/calc (--bin-dir DIR takes others, for example a copy kept so that a
build in the middle of a run cannot change the program). The release build has only
the combined `aiseed-office` binary, which this check does not use.

Rules kept: only :60 (--display) is used, only the processes started here are stopped
(their pids are kept in the work folder), the user's settings are never read (HOME is
a scratch folder), nothing is downloaded. Accepted images live outside git in
<data>/screen-regression/accepted/<id>.png; tools/screen_regression_accepted.json (in git) keeps for each
screen the hash of its pixels, the date and the commit, so that a change of the
baseline can be reviewed. Exit status: 0 when every shot equals its accepted image.
"""
import argparse
import datetime
import fnmatch
import hashlib
import html
import importlib.util
import json
import os
import shutil
import signal
import socket
import subprocess
import sys
import time
import tomllib
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
TOOLS = ROOT / "tools"
CONFIG = TOOLS / "screen_regression.toml"
# SCREEN_REGRESSION_INDEX and OFFICEWORK_DATA move the index and the images, for trying the tool without touching the baseline
INDEX = Path(os.environ.get("SCREEN_REGRESSION_INDEX", TOOLS / "screen_regression_accepted.json"))

sys.path.insert(0, str(TOOLS))
import owdata  # noqa: E402

DATA = owdata.BASE / "screen-regression"
ACCEPTED = DATA / "accepted"
RUNS = DATA / "runs"
EO_DIR = DATA / "euro-office"

# A pixel counts as changed when a channel differs by more than this, and a screen counts as
# changed when at least MIN_PIXELS pixels did. Software rendering is exact, so both are small.
PIXEL_TOLERANCE = 12
MIN_PIXELS = 3
# The modification time given to the copy of the test document (2026-01-02 03:04:05 UTC)
FILE_TIME = 1767323045

_spec = importlib.util.spec_from_file_location("nested_display", TOOLS / "nested_display.py")
nd = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(nd)


# The conda Python of .venv crashes when it loads libX11 through ctypes, so the two scripts that
# talk to X (nested_display.py and x_drive.py) run with the system Python
SYSTEM_PYTHON = "/usr/bin/python3"


class Unreachable(Exception):
    """The screen could not be reached (a step failed or an expectation did not hold)."""


# ---------------------------------------------------------------- processes


class Procs:
    """The processes this run started; only these are ever stopped."""

    def __init__(self, work):
        self.work = work
        self.pids = {}

    def add(self, name, proc):
        self.pids[name] = proc
        (self.work / f"{name}.pid").write_text(str(proc.pid))

    def stop(self, name):
        p = self.pids.pop(name, None)
        if p is None:
            return
        if p.poll() is None:
            p.terminate()
            try:
                p.wait(timeout=15)
            except subprocess.TimeoutExpired:
                p.kill()
                p.wait()
        try:
            (self.work / f"{name}.pid").unlink()
        except FileNotFoundError:
            pass

    def stop_all(self):
        for n in list(self.pids):
            self.stop(n)


# ---------------------------------------------------------------- the app


class App:
    def __init__(self, procs, work, display, bin_dir, app, doc, size, theme, extra):
        self.procs, self.work, self.display = procs, work, display
        self.bin_dir, self.app, self.doc, self.size = bin_dir, app, doc, size
        self.theme, self.extra = theme, extra
        self.sock = work / "xdg" / "aiseed-office" / f"{app}.sock"

    def start(self):
        w = self.work
        for d in ("home", "xdg"):
            shutil.rmtree(w / d, ignore_errors=True)
        (w / "xdg").mkdir(parents=True)
        os.chmod(w / "xdg", 0o700)
        cfg = w / "home" / ".config" / "aiseed-office"
        cfg.mkdir(parents=True)
        (cfg / "settings.toml").write_text(f'theme = "{self.theme}"\n{self.extra}\n')
        (cfg / f"window-{self.app}.txt").write_text(f"0 0 {self.size[0]} {self.size[1]}\n")
        doc = w / Path(self.doc).name
        shutil.copyfile(ROOT / self.doc, doc)
        # The File page shows the times of the file: keep them the same on every run
        os.utime(doc, (FILE_TIME, FILE_TIME))
        env = {k: v for k, v in os.environ.items() if k not in ("WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS")}
        env.update(
            DISPLAY=self.display, MESA_VK_WSI_DEBUG="sw", XMODIFIERS="@im=none", LANG="ja_JP.UTF-8",
            LC_ALL="ja_JP.UTF-8", OFFICEWORK_NO_BLINK="1", XDG_RUNTIME_DIR=str(w / "xdg"), HOME=str(w / "home"),
            PYO3_PYTHON=str(ROOT / ".venv/bin/python"), LD_LIBRARY_PATH=str(ROOT / ".venv/lib"),
        )
        log = open(w / "app.log", "wb")
        p = subprocess.Popen([str(self.bin_dir / self.app), str(doc)], env=env, stdout=log, stderr=log, cwd=ROOT)
        self.procs.add("app", p)
        t0 = time.time()
        while time.time() - t0 < 180:
            if p.poll() is not None:
                raise Unreachable(f"{self.app} died at start (see {w / 'app.log'})")
            if self.sock.exists():
                try:
                    if self.call(cmd="ping").get("ok"):
                        break
                except OSError:
                    pass
            time.sleep(1)
        else:
            raise Unreachable("the app did not answer in 180 s")

    def stop(self):
        self.procs.stop("app")

    def alive(self):
        p = self.procs.pids.get("app")
        return p is not None and p.poll() is None

    def call(self, **kw):
        s = socket.socket(socket.AF_UNIX)
        s.settimeout(20)
        s.connect(str(self.sock))
        s.sendall((json.dumps(kw, ensure_ascii=False) + "\n").encode())
        buf = b""
        while not buf.endswith(b"\n"):
            c = s.recv(65536)
            if not c:
                break
            buf += c
        s.close()
        return json.loads(buf.decode())


# ---------------------------------------------------------------- pointer and keys


def drive(display, *args):
    r = subprocess.run([SYSTEM_PYTHON, "-I", str(TOOLS / "x_drive.py"), display, *map(str, args)],
                       capture_output=True, text=True)
    if r.returncode:
        raise Unreachable(f"x_drive {args}: {r.stderr.strip()[-200:]}")


def capture(display, size, masks=()):
    subprocess.run(["xrefresh", "-display", display], check=True)
    time.sleep(0.5)
    tmp = nd.xwd_to_png  # the conversion is shared with tools/nested_display.py
    data = subprocess.run(["xwd", "-silent", "-display", display, "-root"], capture_output=True, check=True).stdout
    path = Path(f"/tmp/.screen-regression-{os.getpid()}.png")
    tmp(data, str(path))
    im = Image.open(path).convert("RGB").crop((0, 0, size[0], size[1]))
    im.load()
    path.unlink()
    # Parts that change on every run (the creation time of a file) are painted over before anything is compared
    for box in masks:
        im.paste((128, 128, 128), tuple(box))
    return im


def stable_capture(display, size, masks=(), tries=10):
    prev = capture(display, size, masks)
    for _ in range(tries):
        time.sleep(0.4)
        cur = capture(display, size, masks)
        if cur.tobytes() == prev.tobytes():
            return cur, True
        prev = cur
    return prev, False


# ---------------------------------------------------------------- steps


def check_expect(state, want):
    """want maps a ui_state field to a value; a list wanted of a list field must be contained."""
    for k, v in want.items():
        got = state.get(k)
        if isinstance(v, list) and isinstance(got, list):
            ok = all(x in got for x in v)
        elif v == "truthy":
            ok = bool(got)
        elif v == "falsy":
            ok = not got
        elif isinstance(v, dict) and "not" in v:
            ok = got != v["not"] and not (isinstance(got, list) and v["not"] in got)
        else:
            ok = got == v
        if not ok:
            raise Unreachable(f"expected {k}={v!r}, the app says {got!r}")


def run_step(app, step):
    (kind, val), = ((k, v) for k, v in step.items())
    d = app.display
    if kind == "press":
        r = app.call(cmd="press", id=val)
        if not r.get("ok"):
            raise Unreachable(f"press {val}: {r.get('err')}")
        time.sleep(0.6)
    elif kind == "rpc":
        r = app.call(**val)
        if not r.get("ok"):
            raise Unreachable(f"rpc {val}: {r.get('err')}")
        time.sleep(0.4)
    elif kind in ("click", "rclick", "dclick", "move"):
        drive(d, kind, *val)
        time.sleep(0.3)
    elif kind == "click_box":
        # calc only: click a ribbon button by id, in the middle or (edge = "right") on its arrow
        bid, edge = (val, "") if isinstance(val, str) else (val[0], val[1])
        # The boxes are those of the last drawn frame; a window that was just started or a tab that was just
        # shown has not drawn the final one until it is asked to
        subprocess.run(["xrefresh", "-display", d], check=True)
        time.sleep(0.6)
        boxes = {b["id"]: b for b in app.call(cmd="ribbon").get("boxes", [])}
        if bid not in boxes:
            raise Unreachable(f"no ribbon button {bid} on the shown tab")
        b = boxes[bid]
        x, y = b["x"] + (b["w"] - 7 if edge else b["w"] // 2), b["y"] + b["h"] // 2
        drive(d, "move", x, y)  # the hover must be on the arrow before the click, or the click goes to the main part
        time.sleep(0.3)
        drive(d, "click", x, y)
        time.sleep(0.3)
    elif kind == "drag":
        drive(d, "drag", *val)
    elif kind == "key":
        for k in ([val] if isinstance(val, str) else val):
            drive(d, "key", k)
    elif kind == "type":
        drive(d, "type", val)
    elif kind == "wheel":
        drive(d, "wheel", *val)
        time.sleep(0.3)
    elif kind == "wait":
        time.sleep(val)
    elif kind == "expect":
        time.sleep(0.4)
        check_expect(app.call(cmd="ui_state"), val)
    else:
        raise Unreachable(f"unknown step {kind}")


def run_steps(app, steps):
    for s in steps:
        run_step(app, s)


def state_sig(app):
    """What a screen can leave behind that shows in other screens: the status bar text and the changed flag."""
    st = app.call(cmd="ui_state")
    dirty = st["dirty"] if "dirty" in st else app.call(cmd="status").get("dirty")
    return (st.get("status"), dirty)


def is_clean(app, ignore=()):
    """Nothing is open after Esc. `ignore` names panels that stay on purpose (the writer's `nav`)."""
    st = app.call(cmd="ui_state")
    return not [o for o in st.get("open") or [] if o not in ignore] and not st.get("list") and not st.get("pick")


# ---------------------------------------------------------------- compare


def pixel_hash(im):
    return hashlib.sha256(im.tobytes()).hexdigest()


def diff_of(a, b):
    """Return (box, count) of the pixels that differ by more than the tolerance."""
    if a.size != b.size:
        return (0, 0, *b.size), a.size[0] * a.size[1]
    d = ImageChops.difference(a, b).convert("L").point(lambda v: 255 if v > PIXEL_TOLERANCE else 0)
    box = d.getbbox()
    n = d.histogram()[255] if box else 0
    return box, n


def diff_image(before, after, box):
    out = Image.eval(after, lambda v: 255 - (255 - v) // 3)
    if before.size == after.size:
        mask = ImageChops.difference(before, after).convert("L").point(lambda v: 255 if v > PIXEL_TOLERANCE else 0)
        out.paste(Image.new("RGB", after.size, (230, 20, 20)), mask=mask)
    if box:
        ImageDraw.Draw(out).rectangle((box[0] - 2, box[1] - 2, box[2] + 1, box[3] + 1), outline=(0, 90, 255), width=2)
    return out


def load_index():
    if INDEX.exists():
        return json.loads(INDEX.read_text())
    return {"screens": {}}


def commit_id():
    r = subprocess.run(["git", "-C", str(ROOT), "rev-parse", "--short", "HEAD"], capture_output=True, text=True)
    return r.stdout.strip()


# ---------------------------------------------------------------- config


def load_screens(cfg_path=CONFIG):
    cfg = tomllib.loads(cfg_path.read_text())
    defaults = cfg.get("defaults", {})
    screens = []
    for s in cfg["screen"]:
        d = dict(defaults.get(s["app"], {}))
        d.update(s)
        d.setdefault("steps", [])
        d.setdefault("reset", [])
        screens.append(d)
    ids = [s["id"] for s in screens]
    dup = {i for i in ids if ids.count(i) > 1}
    if dup:
        raise SystemExit(f"screen_regression: duplicate screen ids {sorted(dup)}")
    return screens


def select(screens, only, app):
    out = screens
    if app:
        out = [s for s in out if s["app"] == app]
    if only:
        pats = [p for p in only.split(",") if p]
        out = [s for s in out if any(fnmatch.fnmatch(s["id"], p) for p in pats)]
    return out


def group_key(s):
    return (s["app"], s["doc"], tuple(s["size"]), s.get("theme", "light"), s.get("settings", ""), s.get("fresh_id", ""))


# ---------------------------------------------------------------- the run


def run(args):
    screens = select(load_screens(), args.only, args.app)
    if not screens:
        raise SystemExit("screen_regression: no screen selected")
    bin_dir = Path(args.bin_dir) if args.bin_dir else ROOT / "target" / "debug"
    stamp = datetime.datetime.now().strftime("%Y-%m-%d_%H%M%S")
    run_dir = RUNS / stamp
    run_dir.mkdir(parents=True)
    work = Path(args.work).expanduser()
    work.mkdir(parents=True, exist_ok=True)
    index = load_index()["screens"]
    procs = Procs(work)

    def bye(*_):
        procs.stop_all()
        sys.exit(130)

    signal.signal(signal.SIGTERM, bye)
    signal.signal(signal.SIGINT, bye)
    maxw = max(s["size"][0] for s in screens)
    maxh = max(s["size"][1] for s in screens)
    if subprocess.run(["xwininfo", "-display", args.display, "-root"], capture_output=True).returncode == 0:
        raise SystemExit(f"screen_regression: display {args.display} is already in use; this check never stops other people's displays")
    nd_proc = subprocess.Popen([SYSTEM_PYTHON, "-I", str(TOOLS / "nested_display.py"), "start", args.display, f"{maxw}x{maxh}"],
                               stderr=subprocess.DEVNULL)
    procs.add("display", nd_proc)
    for _ in range(40):
        if subprocess.run(["xwininfo", "-display", args.display, "-root"], capture_output=True).returncode == 0:
            break
        time.sleep(0.5)
    else:
        procs.stop_all()
        raise SystemExit("screen_regression: the nested display did not start")

    results = {}
    app = None
    cur_key = None
    t_start = time.time()
    try:
        for s in screens:
            sid = s["id"]
            key = group_key(s)
            t0 = time.time()
            try:
                if app is None or key != cur_key or not app.alive():
                    if app:
                        app.stop()
                    app = App(procs, work, args.display, bin_dir, s["app"], s["doc"], s["size"], s.get("theme", "light"),
                              s.get("settings", ""))
                    cur_key = key
                    app.start()
                    run_steps(app, s.get("startup", []))
                    time.sleep(1.0)
                    base_sig = state_sig(app)
                run_steps(app, s["steps"])
                if s.get("park", True):
                    drive(args.display, "move", *s.get("park_at", [s["size"][0] // 2, s["size"][1] - 3]))
                time.sleep(float(s.get("settle", 0.5)))
                im, stable = stable_capture(args.display, s["size"], s.get("mask", []))
                im.save(run_dir / f"{sid}.png")
                results[sid] = {"status": "shot", "stable": stable}
            except (Unreachable, OSError, ValueError, subprocess.SubprocessError) as e:
                results[sid] = {"status": "failed", "why": str(e)}
                # The state after a failure is not trusted: the next screen starts a fresh app
                if app:
                    app.stop()
                    app = None
            else:
                # Leave the screen: reset steps, Esc twice, the first tab; a screen that is not clean afterwards
                # makes the next screen start from a fresh app
                try:
                    run_steps(app, s["reset"])
                    run_steps(app, [{"key": "Escape"}, {"key": "Escape"}])
                    if s.get("home_tab"):
                        run_steps(app, [{"click": s["home_tab"]}])
                    time.sleep(0.3)
                    if not is_clean(app, s.get("clean_ignore", ())):
                        results[sid]["leaves_open"] = True
                        app.stop()
                        app = None
                    elif state_sig(app) != base_sig:
                        # A message in the status bar or the changed flag would show in the next screen, and
                        # then a run of only some screens would not give the same pictures as a full run
                        app.stop()
                        app = None
                except (Unreachable, OSError, ValueError, subprocess.SubprocessError):
                    app.stop()
                    app = None
            results[sid]["secs"] = round(time.time() - t0, 1)
            print(f"  shot {sid} ({results[sid]['status']}, {results[sid]['secs']} s) {results[sid].get('why', '')}",
                  file=sys.stderr, flush=True)
    finally:
        procs.stop_all()
    total = round(time.time() - t_start)
    report(run_dir, screens, results, index, total)
    (DATA / "last-run").write_text(str(run_dir))
    return run_dir, results


def report(run_dir, screens, results, index, total):
    lines, rows = [], []
    counts = {"same": 0, "changed": 0, "new": 0, "failed": 0}
    for s in screens:
        sid = s["id"]
        r = results[sid]
        acc = ACCEPTED / f"{sid}.png"
        eo = EO_DIR / args_eo_version / f"{sid}.png"
        note = ""
        if r["status"] == "failed":
            st, detail = "failed", r["why"]
        else:
            after = Image.open(run_dir / f"{sid}.png").convert("RGB")
            if not acc.exists():
                st, detail = "new", "no accepted image yet"
            else:
                before = Image.open(acc).convert("RGB")
                ent = index.get(sid, {})
                if ent and ent.get("hash") != pixel_hash(before):
                    note = " (the accepted file does not match tools/screen_regression_accepted.json)"
                if pixel_hash(before) == pixel_hash(after):
                    st, detail = "same", ""
                else:
                    box, n = diff_of(before, after)
                    if n < MIN_PIXELS and before.size == after.size:
                        st, detail = "same", f"{n} px differ below the tolerance"
                    else:
                        st = "changed"
                        detail = f"box {box[0]},{box[1]}-{box[2]},{box[3]} ({box[2]-box[0]}x{box[3]-box[1]}), {n} px"
                        diff_image(before, after, box).save(run_dir / f"{sid}.diff.png")
                        shutil.copyfile(acc, run_dir / f"{sid}.before.png")
            if not r.get("stable", True):
                note += " [frame never became stable]"
            if r.get("leaves_open"):
                note += " [left something open after Esc]"
        counts[st] += 1
        lines.append(f"{st:8} {sid:28} {detail}{note}")
        if st in ("changed", "failed", "new") or note:
            rows.append((sid, st, detail + note, eo))
    head = (f"{counts['same']} same, {counts['changed']} changed, {counts['new']} new, {counts['failed']} failed; "
            f"{len(screens)} screens in {total} s")
    (run_dir / "summary.txt").write_text(head + "\n" + "\n".join(lines) + "\n")
    out = ["<meta charset=utf-8><title>screen_regression</title><style>body{font:14px sans-serif;margin:16px}"
           "img{max-width:100%;border:1px solid #999}td{vertical-align:top;padding:4px}h2{margin:24px 0 4px}</style>",
           f"<h1>{html.escape(head)}</h1><pre>" + html.escape("\n".join(lines)) + "</pre>"]
    for sid, st, detail, eo in rows:
        out.append(f"<h2>{html.escape(sid)}: {st}</h2><div>{html.escape(detail)}</div><table><tr>")
        cells = []
        if (run_dir / f"{sid}.before.png").exists():
            cells.append(("accepted", f"{sid}.before.png"))
        if (run_dir / f"{sid}.png").exists():
            cells.append(("new", f"{sid}.png"))
        if (run_dir / f"{sid}.diff.png").exists():
            cells.append(("difference (box)", f"{sid}.diff.png"))
        if eo.exists():
            shutil.copyfile(eo, run_dir / f"{sid}.eo.png")
            cells.append((f"Euro-Office {args_eo_version}", f"{sid}.eo.png"))
        for title, f in cells:
            out.append(f"<td><b>{title}</b><br><a href='{f}'><img src='{f}' width=420></a></td>")
        out.append("</tr></table>")
    (run_dir / "report.html").write_text("\n".join(out))
    print(head)
    print("\n".join(lines))
    print(f"report: {run_dir / 'report.html'}")


# ---------------------------------------------------------------- accept


def accept(ids):
    last = Path((DATA / "last-run").read_text().strip())
    shots = {p.name[:-4] for p in last.glob("*.png") if p.name.count(".") == 1}
    if ids == ["all"]:
        ids = sorted(shots)
    elif ids == ["all-new"]:
        ids = sorted(i for i in shots if not (ACCEPTED / f"{i}.png").exists())
    ACCEPTED.mkdir(parents=True, exist_ok=True)
    index = load_index()
    for i in ids:
        if i not in shots:
            print(f"no shot of {i} in {last}", file=sys.stderr)
            continue
        shutil.copyfile(last / f"{i}.png", ACCEPTED / f"{i}.png")
        im = Image.open(ACCEPTED / f"{i}.png").convert("RGB")
        index["screens"][i] = {"hash": pixel_hash(im), "size": list(im.size),
                               "date": datetime.date.today().isoformat(), "commit": commit_id()}
        print(f"accepted {i}")
    index["screens"] = dict(sorted(index["screens"].items()))
    # One line per screen, so that a change of the baseline reads as a short diff
    rows = [f" {json.dumps(k)}: {json.dumps(v, ensure_ascii=False)}" for k, v in index["screens"].items()]
    INDEX.write_text('{"screens": {\n' + ",\n".join(rows) + "\n}}\n")


# ---------------------------------------------------------------- Euro-Office images


def eo_shot(sid, display, version):
    """Shoot the root of a nested display that shows Euro-Office, as the Euro-Office image of a screen."""
    if sid not in {s["id"] for s in load_screens()}:
        raise SystemExit(f"screen_regression: unknown screen id {sid}")
    out = EO_DIR / version / f"{sid}.png"
    out.parent.mkdir(parents=True, exist_ok=True)
    data = subprocess.run(["xwd", "-silent", "-display", display, "-root"], capture_output=True, check=True).stdout
    nd.xwd_to_png(data, str(out))
    print(out)


def eo_seed(version):
    """Cut the Euro-Office part out of old pair images listed in [eo_seed] of the config.

    The pair images made by the survey scripts (~/ops/officework/odtw/*/pair.py) put ours on top and Euro-Office
    below it, with a magenta bar (255, 0, 255) between them. A pair whose bar is not found is
    skipped. The pairs of the ribbon tabs are strips of the ribbon only, so the Euro-Office image
    of those screens shows the ribbon and not the whole window."""
    table = tomllib.loads(CONFIG.read_text()).get("eo_seed", {})
    n = 0
    for sid, src in table.items():
        p = Path(src).expanduser()
        if not p.exists():
            print(f"skip {sid}: {p} is missing", file=sys.stderr)
            continue
        im = Image.open(p).convert("RGB")
        w, h = im.size
        bar = [y for y in range(h) if im.getpixel((5, y)) == (255, 0, 255) and im.getpixel((w - 5, y)) == (255, 0, 255)]
        if not bar:
            print(f"skip {sid}: no magenta bar in {p.name}", file=sys.stderr)
            continue
        half = im.crop((0, max(bar) + 1, w, h))
        out = EO_DIR / version / f"{sid}.png"
        out.parent.mkdir(parents=True, exist_ok=True)
        half.save(out)
        n += 1
    print(f"{n} Euro-Office images seeded in {EO_DIR / version}")


args_eo_version = "9.3.8"


def main():
    global args_eo_version
    ap = argparse.ArgumentParser(description="Screen regression check (see the top of this file).")
    ap.add_argument("--only", help="screen ids or patterns, comma separated")
    ap.add_argument("--app", choices=["writer", "calc"])
    ap.add_argument("--display", default=":60", help="the nested display this run starts (default :60)")
    ap.add_argument("--bin-dir", help="folder with the writer and calc binaries (default target/debug)")
    ap.add_argument("--work", default=str(owdata.BASE / "odtw" / "screen-regression" / "scratch"), help="scratch folder: HOME, sockets, logs of the app")
    ap.add_argument("--accept", nargs="+", metavar="ID", help="accept the shots of the last run for these ids (or all, all-new)")
    ap.add_argument("--list", action="store_true", help="list the screens")
    ap.add_argument("--eo-shot", metavar="ID", help="store the root of --eo-display as the Euro-Office image of ID")
    ap.add_argument("--eo-display", default=":61")
    ap.add_argument("--eo-version", default="9.3.8")
    ap.add_argument("--eo-seed", action="store_true", help="crop the Euro-Office halves named in [eo_seed] of the config")
    args = ap.parse_args()
    args_eo_version = args.eo_version
    if args.list:
        for s in select(load_screens(), args.only, args.app):
            print(f"{s['id']:28} {s['app']:7} {s['doc']} {s['size'][0]}x{s['size'][1]} {s.get('theme', 'light')}")
    elif args.accept:
        accept(args.accept)
    elif args.eo_shot:
        eo_shot(args.eo_shot, args.eo_display, args.eo_version)
    elif args.eo_seed:
        eo_seed(args.eo_version)
    else:
        _, results = run(args)
        sys.exit(0 if all(r["status"] == "shot" for r in results.values()) and not _changed(_) else 1)


def _changed(run_dir):
    return any(run_dir.glob("*.diff.png")) or any(
        ln.startswith(("changed", "new", "failed")) for ln in (run_dir / "summary.txt").read_text().splitlines()[1:])


if __name__ == "__main__":
    main()
