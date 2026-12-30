# Tests of aiseed press (`_edition`): the screens and the plugins that it leaves out, and
# publishing by hand: the folder that is written for the page of Cloudflare, without a token.
# The screens need flet and are skipped without it (not in GitHub Actions). Run by
# tools/ci-officepress.sh. By hand:
#   PYTHONPATH=officepress/src <a Python with flet> officepress/tests/test_site_press.py
import asyncio
import inspect
import os
import subprocess
import sys
import tempfile
import types

root = tempfile.mkdtemp(prefix="ow-press-")
home = os.path.join(root, "home")
os.makedirs(home)
open(os.path.join(home, "gitconfig"), "w").close()
# never the user's own git / ssh / Cloudflare settings
os.environ.update(HOME=home, USERPROFILE=home, GIT_CONFIG_GLOBAL=os.path.join(home, "gitconfig"), GIT_CONFIG_NOSYSTEM="1",
                  XDG_CONFIG_HOME=os.path.join(home, ".config"), APPDATA=os.path.join(home, "appdata"))
for k in ("CLOUDFLARE_API_TOKEN", "CLOUDFLARE_ACCOUNT_ID", "OFFICEWORK_SSH_CONFIG", "GIT_SSH_COMMAND"):
    os.environ.pop(k, None)

from officepress import _edition as edition  # noqa: E402
from officepress import _siteapp as app  # noqa: E402
from officepress import _siteops as ops  # noqa: E402
from officepress import site  # noqa: E402


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


def refused(fn, *a, **kw):
    try:
        fn(*a, **kw)
    except site.SiteError as e:
        return str(e)
    return ""


def read(p):
    with open(p, encoding="utf-8") as f:
        return f.read()


def write(p, text):
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)


def files(folder):
    return sorted(os.path.relpath(os.path.join(d, n), folder).replace(os.sep, "/")
                  for d, _s, names in os.walk(folder) for n in names)


# ---------------------------------------------------------------- which one it is
check(not edition.press() and edition.name() == "OfficePress", "without the mark it is OfficePress")
pc = os.path.join(root, "サイト")
site.setup_personal(pc, "花子の日記", "花子", "hanako-blog")
team = os.path.join(root, "team")
subprocess.run(["git", "init", "-q", team], check=True)
subprocess.run(["git", "-C", team, "remote", "add", "origin", os.path.join(root, "x.git")], check=True)
write(os.path.join(team, "サイト.toml"), 'タイトル = "x"\n')
check(app.is_site(team) and app.is_site(pc), "OfficePress opens both")
all_plugins = [p.id for p in site.list_plugins(pc)]
sections = [m[0] for m in app.menu_for(False, True)]

edition._PRESS = True
check(edition.name() == "aiseed press Personal" and app.t("up_now", version="1") == "お使いの版は aiseed press Personal 1 です。", app.t("up_now", version="1"))
check(app.is_site(pc) and not app.is_site(team), "only the site of one person")
left = [m[0] for m in app.menu_for(False, True)]
check(left == [x for x in sections if x not in edition.NO_SECTIONS] and len(left) == len(sections) - 4, left)
check(not any(k in edition.NO_SCREENS for _s, _i, subs in app.menu_for(False) for k, _l in subs), "no members")
check([p.id for p in site.list_plugins(pc)] == [x for x in all_plugins if x not in edition.NO_PLUGINS]
      and set(edition.NO_PLUGINS) <= set(all_plugins), all_plugins)

# ---------------------------------------------------------------- the folder that is written
OUT = ops.export_folder(pc)
check(OUT == pc + "-公開用", OUT)
post = site.new_article(pc, "最初の記事", date="2026-12-20")
rel = os.path.relpath(post, pc).replace(os.sep, "/") if os.path.isabs(post) else post
src = os.path.join(pc, *rel.split("/"))
write(src, read(src).replace("draft: true\n", ""))
write(os.path.join(OUT, "mine.txt"), "x")
r = site.publish(pc)
check(r.status == "failed" and "not empty" in r.error and files(OUT) == ["mine.txt"], "a folder of the user is not touched: " + r.error)
check("空ではありません" in app.explain_publish(r), app.explain_publish(r))
os.remove(os.path.join(OUT, "mine.txt"))
r = site.publish(pc)
check(r.status == "published" and r.target == "export" and r.folder == OUT and r.url == "" and r.token_present is None, r)
there = files(OUT)
check("index.html" in there and "feed.xml" in there and len(there) == r.files, there)
check(site.MANIFEST not in there, "the list of the files is not published")
html = rel.rsplit(".", 1)[0] + ".html"
check(html in there and "https://hanako-blog.pages.dev/" in read(os.path.join(OUT, "feed.xml")), there)
check(not r.warnings, r.warnings)

# what is gone from the site is gone from the folder; a file that the user put there stays
write(os.path.join(OUT, "mine.txt"), "x")
site.trash(pc, rel)
r = site.publish(pc)
check(r.status == "published" and html not in files(OUT) and "mine.txt" in files(OUT), files(OUT))

# the limits of the page of Cloudflare, and a form that nobody receives
real = ops.DRAG_FILES, ops.DRAG_BYTES
ops.DRAG_FILES, ops.DRAG_BYTES = 1, 100
r = site.publish(pc)
check(any("個までです" in w for w in r.warnings) and any("25MB" in w for w in r.warnings), r.warnings)
ops.DRAG_FILES, ops.DRAG_BYTES = real

# ---------------------------------------------------------------- the address
for bad in ("", "hanako-blog.pages.dev", "http://a.example", "https://a", 'https://a.example/"', "https://a.example/x"):
    check("the address is" in refused(ops.set_address, pc, bad), bad)
check(ops.set_address(pc, " https://Hanako-Blog-7xk.pages.dev ") == "https://hanako-blog-7xk.pages.dev/", "an address")
check(site.load_settings(pc).url == "https://hanako-blog-7xk.pages.dev/", "it is in サイト.toml")
check(ops.set_address(pc, "https://hanako-blog-7xk.pages.dev/"), "the same address again")
site.publish(pc)
check("hanako-blog-7xk" in read(os.path.join(OUT, "feed.xml")), "the next publish has it")

# OfficePress goes on with the same folder, and publishes it with the token
edition._PRESS = False
check(site.load_settings(pc).target == "cloudflare" and "token" in site.publish(pc).error, "the same site in OfficePress")
edition._PRESS = True

# ---------------------------------------------------------------- the screens
try:
    import flet as ft
except ImportError:
    if os.environ.get("GITHUB_ACTIONS"):
        sys.exit("NG: flet is not installed")
    print("press: ok (the screens were skipped: no flet)")
    sys.exit(0)
import dataclasses  # noqa: E402

from officework import flet as ow  # noqa: E402
import flet.canvas as cv  # noqa: E402
app.ft, app.cv = ft, cv
t = app.t


class Page:
    def __init__(self):
        self.width, self.controls = 1100, []

    def add(self, *controls):
        self.controls += controls

    def update(self):
        pass


def parts(c):
    if isinstance(c, (list, tuple)):
        for x in c:
            yield from parts(x)
    elif isinstance(c, ft.BaseControl) and getattr(c, "visible", True) is not False:
        yield c
        for f in dataclasses.fields(c):
            if f.name not in ("parent", "page") and not f.name.startswith("_"):
                yield from parts(getattr(c, f.name, None))


def words(c):
    return [v for x in parts(c) for n in ("value", "content", "label", "title")
            for v in [getattr(x, n, None)] if isinstance(v, str) and v]


async def click(where, label):
    found = [x for x in parts(where) if getattr(x, "on_click", None) and words(x) == [label]]
    check(len(found) == 1, f"{len(found)} buttons {label!r}: {words(where)}")
    r = found[0].on_click(types.SimpleNamespace(control=None))
    if inspect.isawaitable(r):
        await r


async def drive():
    # the first setup: no choice of a team, no field for a token
    a = app.SiteApp(Page(), None)
    await a.start()
    seen = words(a.body)
    check(t("p1") in seen and t("mode_team") not in seen and t("mode_again") not in words(a.nav), seen)
    check(not any(x in w for w in seen for x in ("トークン", "アカウント ID", "OfficePress")), seen)
    new = os.path.join(root, "二つ目")
    for k, v in (("title", "二つ目"), ("name", "花子"), ("project", "second"), ("folder", new)):
        a.fields[k].value = v
    await click(a.body, t("p1_btn"))
    check(a.folder == new and not a.error.value and a.fields["address"].value == "https://second.pages.dev/", a.error.value)
    a.fields["address"].value = "https://second-1ab.pages.dev"
    await click(a.body, t("address_btn"))
    check(not a.error.value and "second-1ab" in a.status.value and site.load_settings(new).url.startswith("https://second-1ab"), a.error.value)
    a.fields["address"].value = "abc"
    await click(a.body, t("address_btn"))
    check("https://hanako-blog.pages.dev/" in a.error.value, a.error.value)

    # every screen of the menu opens, and none of them speaks of OfficePress or of a token
    a = app.SiteApp(Page(), pc)
    await a.start()
    for _section, _icon, subs in app.menu_for(False):
        for screen, _label in subs:
            r = a.go(screen)(None)
            await r
            check(a.screen == screen and not a.error.value, (screen, a.error.value))
            check(not any(x in w for w in words(a.body) for x in ("OfficePress", "トークン", "サーバー")), (screen, words(a.body)))
    await a.go("updates")(None)
    check(t("up_check") not in words(a.body) and any("Microsoft Store" in w for w in words(a.body)), words(a.body))

    # 公開: the preview, then the folder and the steps
    await a.do_publish_site()
    await click(a.body, "この内容で書き出す")
    check(a.head.value == t("x_title") and OUT in words(a.body) and not a.error.value, (a.error.value, words(a.body)))
    check(any("hanako-blog" in w and "プロジェクト" in w for w in words(a.body)), words(a.body))
    opened, real_open, real_web = [], app.open_folder, app.webbrowser
    app.open_folder, app.webbrowser = opened.append, types.SimpleNamespace(open=opened.append)
    await click(a.body, t("x_open"))
    await click(a.body, t("p2_open"))
    check(opened == [OUT, "https://dash.cloudflare.com/"], opened)

    def fails(_f):
        raise OSError("x")
    app.open_folder = fails
    await click(a.body, t("x_open"))
    check(a.error.value == t("x_open_failed"), a.error.value)
    app.open_folder, app.webbrowser = real_open, real_web
    await click(a.nav, t("to_posts"))
    check(a.screen == "posts", a.screen)


asyncio.run(drive())
print("press: ok")
