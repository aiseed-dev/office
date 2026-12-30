# Tests of the site app that need no window (`officepress._siteapp`): the list filter, the
# new-article form, the choices for a conflict, the words for a result, the front matter
# writer, and that a key's passphrase never goes through the arguments of a program.
# Run by the aiseed press job of tests.yml. By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_site_app.py
import datetime
import os
import re
import shutil
import subprocess
import sys
import tempfile
import types

root = tempfile.mkdtemp(prefix="ow-siteapp-")
home = os.path.join(root, "home")
os.makedirs(home)
open(os.path.join(home, "gitconfig"), "w").close()
# never the user's own git / ssh settings
os.environ.update(HOME=home, USERPROFILE=home, GIT_CONFIG_GLOBAL=os.path.join(home, "gitconfig"), GIT_CONFIG_NOSYSTEM="1",
                  XDG_CONFIG_HOME=os.path.join(home, ".config"))
for k in ("CLOUDFLARE_API_TOKEN", "CLOUDFLARE_ACCOUNT_ID", "OFFICEWORK_SSH_CONFIG", "GIT_SSH_COMMAND"):
    os.environ.pop(k, None)

from officepress import _siteapp as app  # noqa: E402
from officepress import _siteops as ops  # noqa: E402
from officepress import site  # noqa: E402

# the pre-receive hook of the bare repository runs `python -m officepress`: it needs the package path
os.environ["PYTHONPATH"] = os.path.dirname(os.path.dirname(os.path.abspath(site.__file__)))

try:
    check_flet = "flet" in sys.modules
except Exception:
    check_flet = False


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


def read(p):
    with open(p, encoding="utf-8") as f:
        return f.read()


def write(p, t):
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, "w", encoding="utf-8", newline="\n") as f:
        f.write(t)


def git(folder, *a):
    r = subprocess.run(["git", "-C", folder, *a], capture_output=True, text=True, encoding="utf-8")
    check(r.returncode == 0, f"git {a}: {r.stderr}")
    return r.stdout


check(not check_flet, "the screen model does not import flet")

# ---------------------------------------------------------------- the list
D = datetime.datetime


def art(path, title, cats=(), date=None, draft=False, state=""):
    return ops.Article(path=path, title=title, categories=list(cats), date=date, draft=draft,
                       changed=bool(state), state=state)


items = [art("a.md", "新製品のお知らせ", ["お知らせ", "製品"], D(2026, 12, 20)),
         art("b.md", "社内の旅行", ["社内"], D(2026, 12, 19), draft=True, state="new"),
         art("c.md", "製品の使い方", ["製品"], D(2026, 12, 18), state="modified")]
check(app.all_categories(items) == ["お知らせ", "製品", "社内"], app.all_categories(items))
check([a.path for a in app.filter_articles(items)] == ["a.md", "b.md", "c.md"], "no filter shows all")
check([a.path for a in app.filter_articles(items, "製品")] == ["a.md", "c.md"], "a category")
check([a.path for a in app.filter_articles(items, "")] == ["a.md", "b.md", "c.md"], "an empty category is all")
check([a.path for a in app.filter_articles(items, only_changed=True)] == ["b.md", "c.md"], "not saved only")
check([a.path for a in app.filter_articles(items, "製品", True)] == ["c.md"], "both filters")
check([a.path for a in app.filter_articles(items, query="旅行")] == ["b.md"], "title search")
# the views, the months, the order, the pages and the columns of the list (as in WordPress)
later = art("d.md", "春の催し", ["お知らせ"], D(2027, 3, 1))
later.scheduled = True
posts = items + [later]
check([app.post_status(a) for a in posts] == ["publish", "draft", "publish", "future"], "the status")
check(app.list_views(posts, 0) == [("all", 4), ("publish", 2), ("future", 1), ("draft", 1), ("changed", 2)],
      app.list_views(posts, 0))
check(app.list_views([], 2) == [("all", 0), ("trash", 2)], "a view with nothing is not shown")
check([a.path for a in app.filter_articles(posts, status="publish")] == ["a.md", "c.md"], "published")
check([a.path for a in app.filter_articles(posts, status="changed")] == ["b.md", "c.md"], "not saved")
check([a.path for a in app.filter_articles(posts, "お知らせ", month="2027-03")] == ["d.md"], "a month and a category")
check(app.list_months(posts) == ["2027-03", "2026-12"], app.list_months(posts))
check([a.path for a in app.sort_articles(posts, "date", True)] == ["d.md", "a.md", "b.md", "c.md"], "the newest first")
check([a.path for a in app.sort_articles(posts, "title", False)] == ["a.md", "d.md", "b.md", "c.md"], "by title")
check(app.sort_articles([art("p.md", "x"), items[0]], "date", False)[0].path == "p.md", "no date is the oldest")
many = list(range(45))
check(app.list_page(many, 1) == (many[:20], 1, 3) and app.list_page(many, 3) == (many[40:], 3, 3), "pages of 20")
check(app.list_page(many, 9)[1] == 3 and app.list_page([], 1) == ([], 1, 1), "a page that is gone")
check(app.list_columns(1100) == ["author", "categories", "tags", "comments", "date"], app.list_columns(1100))
check("tags" not in app.list_columns(700) and app.list_columns(100) == ["date"], "narrow: the date stays")
check(app.list_columns(1100, True) == ["author", "comments", "date"], "fixed pages")
check([s for s, _i, _subs in app.MENU] == ["dashboard", "posts", "media", "pages", "comments", "contact", "products", "orders", "appearance", "plugins", "users", "tools", "settings"],
      "the order of the menu of WordPress (お問い合わせ is where Contact Form 7 puts it)")
check(not any(s in ("products", "orders") for s, _i, _subs in app.menu_for(False)) and app.menu_for(False, True) == app.MENU, "the shop is in the menu when it is on")
check(not any(s in ("products", "orders") for s, _i, _subs in app.menu_for(True, True)), "not for a 寄稿者")
check(all("m_" + s in app.T and all(label in app.T for _k, label in subs) for s, _i, subs in app.MENU), "labels")
check(app.menu_section("tags") == "posts" and app.menu_section("") == "", "menu_section")
# the start of the app: `main` without a window
import contextlib
import io
from officework import app as window
said, ran, real = [], [], (window._exe, app.run_app, app.show_problem, app.start_folder)
app.show_problem, app.start_folder = said.append, lambda: "/a site"
window._exe, app.run_app = lambda: None, ran.append
with contextlib.redirect_stdout(io.StringIO()) as out:
    check(app.main(["--help"]) == 0 and "usage: officepress app" in out.getvalue(), out.getvalue())
check(app.main(["x"]) == 1 and not ran and said == [app.no_window()], "aiseed office is not installed")
window._exe = lambda: "/usr/bin/aiseed-office"
check(app.main(["x"]) == 0 and app.main([]) == 0 and ran == ["x", "/a site"], ran)


def stops(code):
    def run(_folder):
        raise SystemExit(code)
    return run


app.run_app = stops("flet is missing")
check(app.main(["x"]) == 1 and said[-1] == "flet is missing", said)
app.run_app = stops(3)
try:
    app.main(["x"])
    check(False, "another exit code goes on")
except SystemExit as e:
    check(e.code == 3, e.code)
# started from an icon on Windows: there is no stderr, so the reason goes into a dialog


def breaks(_folder):
    raise ValueError("no disk")


app.run_app, real_err = breaks, sys.stderr
try:
    app.main(["x"])
    check(False, "with a terminal the traceback goes on")
except ValueError:
    pass
sys.stderr = None
try:
    code = app.main(["x"])
finally:
    sys.stderr = real_err
check(code == 1 and "ValueError: no disk" in said[-1], said)
window._exe, app.run_app, app.show_problem, app.start_folder = real
import ctypes
boxes, real_platform, real_dll = [], sys.platform, getattr(ctypes, "windll", None)
ctypes.windll = types.SimpleNamespace(user32=types.SimpleNamespace(MessageBoxW=lambda *a: boxes.append(a)))
sys.platform, sys.stderr = "win32", None
try:
    app.show_problem("理由")
finally:
    sys.platform, sys.stderr = real_platform, real_err
    if real_dll is None:
        del ctypes.windll
    else:
        ctypes.windll = real_dll
check(len(boxes) == 1 and boxes[0][1:3] == ("理由", "aiseed press"), boxes)
# every command starts without a black window on Windows
check((site.NO_CONSOLE == {}) == (os.name != "nt"), site.NO_CONSOLE)
flags, real_run = [], subprocess.run
site_flags = dict(site.NO_CONSOLE)
site.NO_CONSOLE["creationflags"] = 0x08000000
subprocess.run = lambda cmd, **kw: flags.append((cmd[0], kw.get("creationflags"))) or types.SimpleNamespace(returncode=0, stdout=b"", stderr=b"")
real_which, shutil.which = shutil.which, lambda name: name
try:
    ops._git(root, "status")
    app.copy_text("x")
    os.makedirs(os.path.join(root, "named", ".git"))
    site._former_names(os.path.join(root, "named"))
finally:
    subprocess.run, shutil.which = real_run, real_which
    site.NO_CONSOLE.clear()
    site.NO_CONSOLE.update(site_flags)
check(len(flags) >= 3 and all(f == 0x08000000 for _c, f in flags), flags)
# the window of aiseed office starts without a console, in the language of Windows
import asyncio
started, real_start, real_lang, real_name = [], asyncio.create_subprocess_exec, app.windows_language, os.name


async def start_window(*args, **kw):
    started.append((args, kw))


def start_as(name, env):
    os.name = name
    try:
        with app.window_for_windows():
            create = asyncio.create_subprocess_exec
    finally:
        os.name = real_name
    asyncio.run(create("window", "tcp://x", env=env))
    return started[-1]


site.NO_CONSOLE["creationflags"] = 0x08000000
asyncio.create_subprocess_exec, app.windows_language = start_window, lambda: "ja_JP"
try:
    check(start_as("nt", {"A": "1"}) == (("window", "tcp://x"), {"env": {"A": "1", "LANG": "ja_JP"},
                                                                 "creationflags": 0x08000000}), started)
    check(start_as("nt", {"LANG": "de_DE"})[1]["env"] == {"LANG": "de_DE"}, "a language that is set stays")
    app.windows_language = lambda: ""
    check(start_as("nt", {})[1]["env"] == {}, "an unknown language")
    check(start_as("posix", {}) == (("window", "tcp://x"), {"env": {}}), "nothing changes on the other systems")
    check(asyncio.create_subprocess_exec is start_window, "it is put back")
finally:
    asyncio.create_subprocess_exec, app.windows_language = real_start, real_lang
    site.NO_CONSOLE.clear()
    site.NO_CONSOLE.update(site_flags)
if os.name == "nt":
    check(re.fullmatch(r"[a-z]{2,3}_\w+", app.windows_language()), app.windows_language())
# the git of the package for Windows comes first on PATH, and only there
pack, real_prefix, real_name, real_path = os.path.join(root, "pack"), sys.prefix, os.name, os.environ["PATH"]
own = os.path.join(pack, "git", "cmd")
os.makedirs(own)
os.makedirs(os.path.join(pack, "python"))
try:
    for name, marked, want in (("nt", False, False), ("posix", True, False), ("nt", True, True)):
        if marked:
            open(os.path.join(pack, "python", "officepress-app"), "w").close()
        sys.prefix, os.name = os.path.join(pack, "python"), name
        site.use_own_git()
        sys.prefix, os.name = real_prefix, real_name
        check((os.environ["PATH"] == own + os.pathsep + real_path) == want, (name, marked, os.environ["PATH"]))
finally:
    sys.prefix, os.name, os.environ["PATH"] = real_prefix, real_name, real_path

# 外観
from officepress import _design, _menus
rep = _design.DesignReport(missing=["デザイン/ページ.html"], unknown_marks=["デザイン/トップ.html: {x}"], broken_links=[["a.css", "b.png"]],
                           external=[["a.css", "https://a.example/f"]], warnings=["w"])
check(app.theme_faults(rep) == [("足りないファイル", "デザイン/ページ.html"), ("知らない印", "デザイン/トップ.html: {x}"),
      ("つながらないリンク", "a.css: b.png"), ("ネットが要る物", "a.css: https://a.example/f"), ("そのほか", "w")], app.theme_faults(rep))
item = lambda label, link="a.md", sub=False: {"label": label, "link": link, "sub": sub}
check(app.menu_error([item("a"), item("a", sub=True)]) == "", "a good menu")
check(["2 つ" in app.menu_error([item("a"), item("a")]), "URL" in app.menu_error([item("a", "")]), "ラベル" in app.menu_error([item("")]),
       "最初" in app.menu_error([item("a", sub=True)])] == [True] * 4, "why a menu cannot be saved")
check([app.menu_kind(x) for x in ("会社.md", "category/a.html", "https://a.example/", "#top")]
      == ["固定ページ", "カテゴリー", "カスタムリンク", "カスタムリンク"], "what an item leads to")
check(app.short_label("あ" * 12) == "あ" * 12 and app.short_label("あ" * 13) == "あ" * 11 + "…", "a long name in a link")
# the dashboard
now = datetime.datetime(2026, 12, 26, 10, 0)


def dated(path, day, author="花子", **kw):
    a = types.SimpleNamespace(path=path, title=path, kind="article", date=day, draft=False, scheduled=False,
                              author=author)
    a.__dict__.update(kw)
    return a


D = datetime.datetime
dash_items = [dated(f"p{i}", D(2026, 12, i)) for i in range(1, 8)] \
    + [dated(f"f{i}", D(2027, 1, i), scheduled=True) for i in range(1, 7)] \
    + [dated(f"d{i}", D(2026, 11, i), draft=True) for i in range(1, 6)] \
    + [dated("other", D(2026, 12, 25), draft=True, author="太郎"), dated("anon", D(2026, 12, 24), draft=True, author=""),
       dated("会社", None, kind="page"), dated("準備中", None, kind="page", draft=True)]
said = [(dash_items[0], {"id": str(i), "date": f"2026-12-{i:02d}", "name": "客", "content": "x"}) for i in range(1, 8)]
d = app.dashboard(dash_items, said, "花子")
check((d.posts, d.pages, d.comments) == (7, 1, 7), d)
check([a.path for a in d.soon] == ["f1", "f2", "f3", "f4", "f5"], "the next one first")
check([a.path for a in d.recent] == ["p7", "p6", "p5", "p4", "p3"], "the newest first")
check([a.path for a in d.drafts] == ["anon", "d5", "d4"] and d.more_drafts, "the drafts of the writer")
check([c["id"] for _a, c in d.comments_new] == ["7", "6", "5", "4", "3"], "the newest comments")
check(app.dashboard([]) == app.Dashboard(), "an empty site")
check([app.day_text(x, now) for x in (D(2026, 12, 26, 9, 5), D(2026, 12, 27), D(2026, 1, 3), D(2027, 1, 3), None)]
      == ["今日 09:05", "明日", "1月3日", "2027年1月3日", ""], "the dates of the dashboard")
# quick edit: only what differs
q = app.quick_changes(items[0], "新製品のお知らせ", "お知らせ、製品", "", "2026-12-20", "publish")
check(not q.values and not q.errors, q)
q = app.quick_changes(items[0], " 新しい  題 ", "製品", "春", "2026-12-21", "draft")
check(q.values == {"title": "新しい 題", "draft": True, "date": "2026-12-21", "categories": ["製品"], "tags": ["春"]}, q)
q = app.quick_changes(items[0], " ", "", "", "いつか", "publish")
check(set(q.errors) == {"title", "date"}, q)
q = app.quick_changes(art("p.md", "会社案内"), "会社", "", "", "", "publish", page=True)
check(q.values == {"title": "会社"} and not q.errors, q)
# the panel of the editor: lists of names, a date with a time, and what is no change
timed = art("t.md", "朝の  お知らせ", ["A, B"], D(2026, 12, 25, 9, 0))
timed.tags = ["x"]
check(app.date_input(timed.date) == "2026-12-25 09:00" and app.date_input(D(2026, 12, 25)) == "2026-12-25"
      and app.date_input(None) == "", "date_input")
q = app.quick_changes(timed, "朝の お知らせ", ["A, B"], "x", "2026-12-25 09:00", "publish")
check(not q.values and not q.errors, q)
q = app.quick_changes(timed, "朝の お知らせ", "A, B", "x", "2026-12-25 09:00", "publish")
check(not q.values and not q.errors, q)
q = app.quick_changes(timed, "朝の お知らせ", ["A, B", "C"], "", "2026-12-25", "publish")
check(q.values == {"date": "2026-12-25", "categories": ["A, B", "C"], "tags": []}, q)
now = D(2026, 12, 21, 12, 0)
check([app.panel_state("draft", "2027-01-01", now), app.panel_state("publish", "2026-12-21 12:01", now),
       app.panel_state("publish", "2026-12-21 12:00", now), app.panel_state("publish", "いつか", now),
       app.panel_state("publish", "", now, page=True)] == ["draft", "future", "publish", "", "publish"], "panel_state")
check(app.state_marks(items[0]) == "", "no marks")
check(app.state_marks(items[1]) == "下書き 新規", app.state_marks(items[1]))
check(app.state_marks(items[2]) == "未保存", app.state_marks(items[2]))

# ---------------------------------------------------------------- the new-article form
today = datetime.date(2026, 12, 21)
r = app.validate_new_article("  ", today=today)
check(not r.ok and "title" in r.errors and not r.errors.get("date"), r)
r = app.validate_new_article("お知らせ", date="2026/13/45", today=today)
check(not r.ok and "date" in r.errors, r)
r = app.validate_new_article("  新製品の  お知らせ ", typed="告知、 技術 ,告知,", picked=["製品", "告知"], today=today)
check(r.ok and r.title == "新製品の お知らせ" and r.date == D(2026, 12, 21), r)
check(r.categories == ["製品", "告知", "技術"], r.categories)
r = app.validate_new_article("x", date="2026-12-05", today=today)
check(r.ok and r.date == D(2026, 12, 5) and r.categories == [], r)
check(app.split_categories("a,b、 c , a") == ["a", "b", "c"], "split_categories")

# ---------------------------------------------------------------- the choices for a conflict
merged = "head\n<<<<<<< ours\nA1\n=======\nB1\n>>>>>>> theirs\nmiddle\n<<<<<<< ours\nA2\nA2b\n=======\nB2\n>>>>>>> theirs\ntail\n"
cf = ops.Conflict(path="記事/x.md", ours="", theirs="", merged=merged,
                  hunks=[{"ours": "A1", "theirs": "B1"}, {"ours": "A2\nA2b", "theirs": "B2"}])
check(app.pick_slots(cf) == 2, "two places")
check(app.compose_conflict(merged, ["ours", "theirs"]) == "head\nA1\nmiddle\nB2\ntail\n", "ours then theirs")
check(app.compose_conflict(merged, ["both", "ours"]) == "head\nA1\nB1\nmiddle\nA2\nA2b\ntail\n", "both then ours")
check(app.conflict_choice(cf, ["ours", "ours"]) == "ours", "all ours: the short form")
check(app.conflict_choice(cf, ["both", "both"]) == "both", "all both: the short form")
ch = app.conflict_choice(cf, ["theirs", "ours"])
check(ch == {"text": "head\nB1\nmiddle\nA2\nA2b\ntail\n"}, ch)
for bad in (["ours"], ["ours", None], ["ours", "x"]):
    try:
        app.conflict_choice(cf, bad)
    except ValueError:
        pass
    else:
        check(False, f"a missing or wrong pick is refused: {bad}")
gone = ops.Conflict(path="記事/y.md", kind="deleted_by_us", ours=None, theirs="x\n")
check(app.pick_slots(gone) == 1 and app.pick_options(gone) == ["ours", "theirs"], "a deleted file: one choice")
check(app.pick_options(cf) == ["ours", "theirs", "both"], "text: three choices")
check(app.conflict_choices([cf, gone], {cf.path: ["ours", "ours"], gone.path: ["theirs"]})
      == {cf.path: "ours", gone.path: "theirs"}, "conflict_choices")
try:
    app.conflict_choices([cf, gone], {cf.path: ["ours", "ours"]})
except ValueError:
    pass
else:
    check(False, "a file without a pick is refused")

# the mapping through the real operations: two places, one each way
srv = os.path.join(root, "srv")
bare = os.path.join(srv, "blog.git")
ops.setup_server(bare)
pcA, pcB = os.path.join(root, "pcA"), os.path.join(root, "pcB")
ops.setup_clone(bare, pcA, title="試験")
ops.set_writer(pcA, "山田")
a_path = ops.new_article(pcA, "最初", date="2026-12-20")
rel = os.path.relpath(a_path, pcA).replace(os.sep, "/")
write(a_path, read(a_path) + "1行目\n\n2行目\n\n3行目\n\n4行目\n\n5行目\n\n6行目\n\n7行目\n")
check(ops.save_draft(pcA).status == "saved", "first save")
ops.setup_clone(bare, pcB)
ops.set_writer(pcB, "佐藤")
b_path = os.path.join(pcB, *rel.split("/"))
write(a_path, read(a_path).replace("2行目", "2行目(山田)").replace("6行目", "6行目(山田)"))
write(b_path, read(b_path).replace("2行目", "2行目(佐藤)").replace("6行目", "6行目(佐藤)"))
check(ops.save_draft(pcA).status == "saved", "A saves first")
r = ops.save_draft(pcB)
check(r.status == "conflict" and len(r.conflicts[0].hunks) == 2, r)
msg = app.explain_save(r)
check("同じ所" in msg, msg)
choices = app.conflict_choices(r.conflicts, {rel: ["ours", "theirs"]})
check(isinstance(choices[rel], dict), choices)
r = ops.resolve_conflicts(pcB, choices)
check(r.status == "saved" and r.pushed, r)
t = read(b_path)
check("2行目(佐藤)" in t and "6行目(山田)" in t and "2行目(山田)" not in t and "6行目(佐藤)" not in t, t)

# ---------------------------------------------------------------- the words
check("つながりました" in app.explain_check({"kind": "ok", "ok": True}), "ok")
for kind in ("key_not_registered", "host_key", "unreachable", "no_git"):
    m = app.explain_check({"kind": kind, "detail": ""})
    check(m and not m.startswith("つながりませんでした"), (kind, m))
check("つながりませんでした" in app.explain_check({"kind": "failed", "detail": "boom"}), "failed")
check("boom" in app.explain_check({"kind": "failed", "detail": "boom"}), "the detail is kept")
check("サーバーに送りました" in app.explain_save(ops.SaveResult(status="saved", pushed=True)), "saved")
check("つながりません" in app.explain_save(ops.SaveResult(status="offline")), "offline")
pr = ops.PublishResult(status="published", target="folder", articles=3, pages=9)
check("投稿 3 件" in app.explain_publish(pr) and "サーバー" in app.explain_publish(pr), app.explain_publish(pr))
pr = ops.PublishResult(status="published", target="cloudflare", url="https://x.pages.dev")
check("Cloudflare" in app.explain_publish(pr) and "https://x.pages.dev" in app.explain_publish(pr), "cloudflare")
pr = ops.PublishResult(status="conflict", save=ops.SaveResult(status="conflict"))
check("同じ所" in app.explain_publish(pr), "a publish stopped by a conflict")
pr = ops.PublishResult(status="refused", error="公開できるのは、管理者だけです", save=ops.SaveResult(status="saved", pushed=True))
check(app.explain_publish(pr) == "公開できるのは、管理者だけです。変更は、サーバーに送ってあります。", app.explain_publish(pr))
pr = ops.PublishResult(status="refused", save=ops.SaveResult(status="refused", error="名前が違います"))
check("断りました" in app.explain_publish(pr) and "送ってあります" not in app.explain_publish(pr), "the save was refused")
check(app.history_rows([{"files": list("abcde")}])[0][3] == "a, b, c ほか 2 件", "many files")
rows = app.history_rows([{"date": "2026-12-21T10:05:00+09:00", "author": "山田", "message": "m", "files": ["a", "b"]}])
check(rows == [("2026-12-21 10:05", "山田", "m", "a, b")], rows)
pt = app.page_text("<html><body><h1>題</h1><p><a>日付</a><a>お知らせ</a></p><script>x()</script></body></html>")
check(pt == "題\n日付 お知らせ", repr(pt))

# ---------------------------------------------------------------- the conflict screen shows the text as it reads
check(app.source_format("記事/x.md") == "md" and app.source_format("a/B.ADOC") == "adoc"
      and app.source_format("サイト.toml") == "" and app.source_format("画像/a.png") == "", "source_format")
check(app.rendered_markdown("Sale from **Monday** at nine.", "md") == "Sale from **Monday** at nine.", "Markdown is as it is")
check(app.rendered_markdown("", "adoc") == "", "empty")
ad = app.rendered_markdown("== 見出し\n\nSale from *Monday* at _nine_ with https://example.com[a link].\n\n* one\n* two\n", "adoc")
check(ad == "# 見出し\n\nSale from **Monday** at *nine* with [a link](https://example.com).\n\n- one\n- two", repr(ad))
fm = "---\ntitle: x\n<<<<<<< ours\ndate: 2026-12-21\n=======\ndate: 2026-12-22\n>>>>>>> theirs\n---\n\nA\n<<<<<<< ours\nB\n=======\nC\n>>>>>>> theirs\n"
check(app.hunk_in_front_matter(fm, 0) and not app.hunk_in_front_matter(fm, 1), "the first place is in the front matter")
check(not app.hunk_in_front_matter("A\n<<<<<<< ours\nB\n=======\nC\n>>>>>>> theirs\n", 0), "no front matter")
check(app.image_adoc({"link": "../../画像/2026/a-1.png", "alt": "赤い図"}) == "image::../../画像/2026/a-1.png[赤い図]\n", "image_adoc")
check("add_image" in app.T and "raw_md" in app.T and "raw_adoc" in app.T, "the words")

# ---------------------------------------------------------------- lines that fit the window
check(app.flow([], 100, 5) == [] and app.flow([50, 45, 1], 100, 5) == [[0, 1], [2]], "flow")
check(app.flow([200, 50, 45], 100, 5) == [[0], [1, 2]], "a wide one has its own line")
check(app.button_width("下書きで保存") == 132, "the width of a button, as the window draws it")

# ---------------------------------------------------------------- is_site_clone
check(app.is_site_clone(pcA) and app.is_site_clone(pcB), "a clone")
check(not app.is_site_clone(root) and not app.is_site_clone(os.path.join(root, "none")), "not a clone")
plain = os.path.join(root, "plain")
os.makedirs(plain)
git(plain, "init", "-q")
check(not app.is_site_clone(plain), "a git folder without a server or settings is not a site")

# ---------------------------------------------------------------- the front matter
solo = os.path.join(root, "solo")
os.makedirs(solo)
p = ops.new_article(solo, "新製品", ["お知らせ"], "2026-12-21")
rel = os.path.relpath(p, solo).replace(os.sep, "/")
write(p, "---\ntitle: \"新製品\"\ndate: 2026-12-21\ncategory: [お知らせ]\nauthor: 山田\n---\n\n本文  \n\n二行目\n")
before = read(p)
a = ops.set_article_meta(solo, rel)
check(read(p) == before and a.title == "新製品", "nothing given: the file is not changed")
a = ops.set_article_meta(solo, rel, draft=True)
check(read(p) == before.replace("author: 山田\n", "author: 山田\ndraft: true\n") and a.draft, read(p))
a = ops.set_article_meta(solo, rel, title="新しい題", categories=["製品", "告知"], date="2026-12-25", draft=False)
t = read(p)
check(t == '---\ntitle: "新しい題"\ndate: 2026-12-25\ncategory: [製品, 告知]\nauthor: 山田\n---\n\n本文  \n\n二行目\n', t)
check(a.title == "新しい題" and a.categories == ["製品", "告知"] and not a.draft and a.date == D(2026, 12, 25), a)
a = ops.set_article_meta(solo, rel, categories=[])
check("category" not in read(p) and a.categories == [], read(p))
for bad in (dict(title=" "), dict(date="not a date")):
    try:
        ops.set_article_meta(solo, rel, **bad)
    except ops.SiteError:
        pass
    else:
        check(False, f"refused: {bad}")
nofm = os.path.join(solo, "記事", "plain.md")
write(nofm, "本文だけ\n")
ops.set_article_meta(solo, "記事/plain.md", title="題")
check(read(nofm) == '---\ntitle: "題"\n---\n\n本文だけ\n', repr(read(nofm)))
yaml_list = os.path.join(solo, "記事", "list.md")
write(yaml_list, "---\ntitle: x\ncategory:\n  - a\n  - b\n---\n\nbody\n")
ops.set_article_meta(solo, "記事/list.md", categories=["c"])
check(read(yaml_list) == "---\ntitle: x\ncategory: [c]\n---\n\nbody\n", repr(read(yaml_list)))

# the preview builds in a temporary folder and tells about a draft
ops.set_article_meta(solo, rel, draft=False)
pv = ops.preview(solo, rel)
check(os.path.isfile(pv["page"]) and pv["page"].endswith(".html") and not pv["draft"], pv)
check(not os.path.exists(os.path.join(solo, "公開")), "the preview does not write into the site folder")
shutil.rmtree(pv["out"])
ops.set_article_meta(solo, rel, draft=True)
pv = ops.preview(solo, rel)
check(pv["draft"] and os.path.basename(pv["page"]) != "index.html" and os.path.isfile(pv["page"]), pv)
check(rel in site.build(solo, os.path.join(root, "draft-out")).skipped_drafts, "a draft is left out of the site")
shutil.rmtree(pv["out"])

# ---------------------------------------------------------------- lock files and old versions are not recorded
write(os.path.join(pcA, "記事", "2026", ".~lock.x.md#"), ",user,pc,21.12.2026 10:00,;\n")
write(os.path.join(pcA, "記事", "2026", ".jo-history", "x.md", "20261221-100000.md"), "old\n")
check(not ops.status(pcA)["changed"], ops.status(pcA))
r = ops.save_draft(pcA)
check(r.status in ("saved", "nothing") and not r.files, r)
check(".~lock" not in git(pcA, "ls-files") and ".jo-history" not in git(pcA, "ls-files"), "nothing was recorded")

# ---------------------------------------------------------------- the passphrase is not in an argument
if os.name == "nt":
    try:
        ops.setup_key(os.path.join(root, "k1", "id_test"), "S3cr3t")
        check(False, "a passphrase is not supported on Windows")
    except ops.SiteError as e:
        check("passphrase" in str(e) and "S3cr3t" not in str(e), str(e))
elif shutil.which("ssh-keygen"):
    secret = "S3cr3t pass-phrase 47"
    calls = []
    real_run = subprocess.run

    def spy(cmd, *args, **kw):
        calls.append((list(cmd), dict(kw.get("env") or {})))
        return real_run(cmd, *args, **kw)

    ops.subprocess = types.SimpleNamespace(run=spy, TimeoutExpired=subprocess.TimeoutExpired,
                                           CalledProcessError=subprocess.CalledProcessError)
    try:
        key = os.path.join(root, "k1", "id_test")
        k = ops.setup_key(key, secret)
        check(k["created"] and k["public_key"].startswith("ecdsa-sha2-nistp384 "), k)
        os.remove(key + ".pub")
        k2 = ops.setup_key(key, secret)          # the public key is made again from the private one
        check(k2["public_key"] == k["public_key"], "the public key is made again with the passphrase")
    finally:
        ops.subprocess = subprocess
    check(calls and all(c[0][0] == "ssh-keygen" for c in calls), calls)
    for argv, env in calls:
        check(not any(secret in a for a in argv), f"the passphrase is in an argument: {argv}")
        check(not any(secret in v for v in env.values()), "the passphrase is in the environment")
        check("-N" not in argv or argv[argv.index("-N") + 1] == "", f"-N carries a passphrase: {argv}")
        check("-P" not in argv or argv[argv.index("-P") + 1] == "", f"-P carries a passphrase: {argv}")
    check(any(e.get("SSH_ASKPASS_REQUIRE") == "force" for _a, e in calls), "askpass was used")
    # the key is really protected by it
    bad = subprocess.run(["ssh-keygen", "-y", "-P", "", "-f", key], capture_output=True)
    check(bad.returncode != 0, "the private key needs its passphrase")
    good = subprocess.run(["ssh-keygen", "-y", "-P", secret, "-f", key], capture_output=True, text=True)
    check(good.returncode == 0 and good.stdout.strip() == k["public_key"], "the passphrase opens the key")
    check(not os.listdir(os.path.dirname(key)) == [], "key files exist")
    # a passphrase that ssh-keygen could not read never leaves a key without one
    python = sys.executable
    for n, (no, program) in enumerate((("first line\nsecond line", python), (secret, os.path.join(root, "nowhere")))):
        where = os.path.join(root, "k4", f"id_{n}")
        try:
            sys.executable = program
            ops.setup_key(where, no)
            check(False, f"{n} was accepted")
        except ops.SiteError as e:
            check("パスフレーズ" in str(e), str(e))
        finally:
            sys.executable = python
        check(not os.path.exists(where) and not os.path.exists(where + ".pub"), "a key without a passphrase is left")
    # the Python is in a folder with a blank in its name
    os.makedirs(os.path.join(root, "my python"))
    link = os.path.join(root, "my python", "python3")
    with open(link, "w") as fh:
        fh.write(f'#!/bin/sh\nexec "{python}" "$@"\n')
    os.chmod(link, 0o755)
    try:
        sys.executable = link
        k4 = ops.setup_key(os.path.join(root, "k5", "id_test"), secret)
    finally:
        sys.executable = python
    good = subprocess.run(["ssh-keygen", "-y", "-P", secret, "-f", k4["path"]], capture_output=True)
    check(good.returncode == 0, "the passphrase opens the key")
    # no passphrase: a key without one, and the empty -N
    k3 = ops.setup_key(os.path.join(root, "k2", "id_plain"))
    free = subprocess.run(["ssh-keygen", "-y", "-P", "", "-f", k3["path"]], capture_output=True, text=True)
    check(free.returncode == 0 and free.stdout.strip() == k3["public_key"], "a key without a passphrase")
else:
    print("ssh-keygen is not installed: the passphrase test is skipped")

# aiseed office is missing: the command of each system
for system, command in (("darwin", "brew install --cask aiseed-dev/tap/aiseed-office"),
                        ("linux", "sudo apt install aiseed-office"), ("win32", "releases")):
    text = app.no_window(system)
    check(command in text and text.count("install") == (system != "win32"), text)

shutil.rmtree(root, ignore_errors=True)
print("ok")
