# Tests of the screens of the site app (`SiteApp`, `run_app`) with the controls of flet and
# without a window: a stand-in for the page and for the document, and clicks that call the
# handlers of the controls. How a screen looks is not tested here.
# It needs flet, and is skipped without it (not in GitHub Actions). Run by the OfficePress job
# of tests.yml. By hand:
#   PYTHONPATH=officepress/src <a Python with flet> officepress/tests/test_site_screens.py
import asyncio
import dataclasses
import inspect
import os
import shutil
import sys
import tempfile
import types

root = tempfile.mkdtemp(prefix="ow-sitescreens-")
home = os.path.join(root, "home")
os.makedirs(home)
open(os.path.join(home, "gitconfig"), "w").close()
# never the user's own git / ssh settings
os.environ.update(HOME=home, USERPROFILE=home, GIT_CONFIG_GLOBAL=os.path.join(home, "gitconfig"), GIT_CONFIG_NOSYSTEM="1",
                  XDG_CONFIG_HOME=os.path.join(home, ".config"), APPDATA=os.path.join(home, "appdata"))
for k in ("CLOUDFLARE_API_TOKEN", "CLOUDFLARE_ACCOUNT_ID", "OFFICEWORK_SSH_CONFIG", "GIT_SSH_COMMAND"):
    os.environ.pop(k, None)

try:
    import flet as ft
except ImportError:
    if os.environ.get("GITHUB_ACTIONS"):
        sys.exit("NG: flet is not installed")
    print("screens: skipped (no flet)")
    sys.exit(0)

from officework import flet as ow  # noqa: E402
from officepress import _forms as forms  # noqa: E402
from officepress import _inquiries as inq  # noqa: E402
from officepress import _siteapp as app  # noqa: E402
from officepress import _siteops as ops  # noqa: E402
from officepress import site  # noqa: E402

os.environ["PYTHONPATH"] = os.path.dirname(os.path.dirname(os.path.abspath(site.__file__)))
t = app.t


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


def read(p):
    with open(p, encoding="utf-8") as f:
        return f.read()


def write(p, text):
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)


class Page:
    """What `SiteApp` uses of the page of flet."""
    def __init__(self, width=1100):
        self.width, self.controls = width, []

    def add(self, *controls):
        self.controls += controls

    def update(self):
        pass


class Doc(ft.Container):
    """The document of aiseed office: it has the file it was made for, and keeps the body typed."""
    made: list = []

    def __init__(self, src, on_change=None, **_kw):
        super().__init__()
        self.src, self.typed, self.on_change = src, "", on_change
        Doc.made.append(self)

    async def save(self):
        if self.typed:
            write(self.src, read(self.src).rstrip("\n") + "\n\n" + self.typed + "\n")
            self.typed = ""


def parts(c):
    """The controls that are shown in `c`, itself first."""
    if isinstance(c, (list, tuple)):
        for x in c:
            yield from parts(x)
    elif isinstance(c, ft.BaseControl) and getattr(c, "visible", True) is not False:
        yield c
        for f in dataclasses.fields(c):
            if f.name not in ("parent", "page") and not f.name.startswith("_"):
                yield from parts(getattr(c, f.name, None))


def words(c) -> list:
    out = []
    for x in parts(c):
        for name in ("value", "content", "label", "title"):
            v = getattr(x, name, None)
            if isinstance(v, str) and v:
                out.append(v)
    return out


async def call(handler, control=None):
    r = handler(types.SimpleNamespace(control=control))
    if inspect.isawaitable(r):
        await r


async def click(where, label):
    """Presses the button or the link whose only text is `label`."""
    found = [x for x in parts(where) if getattr(x, "on_click", None) and words(x) == [label]]
    check(len(found) == 1, f"{len(found)} buttons {label!r}: {words(where)}")
    await call(found[0].on_click)


async def drive(page):
    a = app.SiteApp(page, S)
    await a.start()
    check(a.screen == "dashboard" and a.head.value == t("m_dashboard"), (a.screen, a.head.value))
    check("最初の投稿" in words(a.body), words(a.body))

    # every screen of the menu opens, and says no error
    for _section, _icon, subs in app.MENU:
        for screen, _label in subs:
            await call(a.go(screen))
            check(a.screen == screen and a.head.value and a.body.controls and not a.error.value,
                  (screen, a.screen, a.head.value, a.error.value))
            check(a.menu.visible and a.bar.visible, screen)
    # narrow, and with the menu folded
    page.width = 500
    for screen in ("dashboard", "posts", "themes", "menus"):
        await call(a.go(screen))
        await a.on_resize()
        check(not a.error.value, (screen, a.error.value))
    await a.do_fold()
    check(a.menu.width == app.MENU_FOLDED and a.links.visible, "the folded menu")
    await a.do_fold()
    page.width = 1100

    # a new post: a title is needed
    await call(a.go("new_post"))
    await click(a.body, t("create"))
    check(a.fields["title"].error and a.screen == "new_post", "an empty title")
    a.fields["title"].value, a.fields["date"].value, a.fields["typed"].value = "Opening hours", "2026-12-21", "お知らせ"
    await click(a.body, t("create"))
    rel = "記事/2026/2026-12-21-opening-hours.md"
    f = os.path.join(S, *rel.split("/"))
    check(a.current == rel and os.path.isfile(f) and Doc.made[-1].src == f, a.current)
    check(not a.menu.visible, "the editor has no menu")

    # the buttons of the bar and the links of the panel are those of the manual
    bar = [words(x)[0] for x in parts(a.bar) if getattr(x, "on_click", None)]
    check(bar == [t(k) for k in ("to_posts", "add_image", "save_draft", "preview", "publish", "panel")], bar)
    check([words(x)[0] for x in parts(a.panel) if getattr(x, "on_click", None)]
          == [t("add"), t("history"), t("to_trash")], words(a.panel))
    await click(a.bar, t("panel"))
    check(not a.panel.visible, "設定 hides the panel")
    await click(a.bar, t("panel"))

    # saving: the body alone keeps the document; any field of the panel makes it read the file again
    n = len(Doc.made)
    a.doc.typed = "年末は 30 日まで開けます。"
    await call(a.doc.on_change)
    check(a.hint.value == t("unsaved"), "not saved yet")
    await click(a.bar, t("save_draft"))
    check(not a.error.value and a.hint.value == "" and "年末は 30 日まで" in read(f), a.error.value)
    check(len(Doc.made) == n, "the body alone does not open the file again")
    for key, value, line in (("title", "Winter hours", "Winter hours"), ("tags", "冬, 年末", "年末"),
                             ("date", "2026-12-20 09:00", "2026-12-20 09:00"), ("status", "draft", "draft: true")):
        a.fields[key].value = value
        await call(a.fields[key].on_change if key != "status" else a.fields[key].on_select)
        await click(a.bar, t("save_draft"))
        n += 1
        check(not a.error.value and len(Doc.made) == n and line in read(f).split("---")[1], (key, a.error.value, read(f)))
    a.fields["new_category"].value = "催し"
    await click(a.panel, t("add"))
    await click(a.bar, t("save_draft"))
    check(len(Doc.made) == n + 1 and "催し" in read(f).split("---")[1], read(f))
    a.fields["date"].value = "someday"
    await click(a.bar, t("save_draft"))
    check(a.fields["date"].error and a.error.value and "someday" not in read(f), "a date that cannot be read")
    a.fields["date"].value = "2026-12-20 09:00"
    check(site.history(S, rel), "the saves are recorded")

    # preview and publish: a draft stays a draft until the second button
    await click(a.bar, t("publish"))
    check(a.head.value == t("preview_title") and any("年末は 30 日まで" in w for w in words(a.body)), words(a.body))
    check("draft: true" in read(f) and not os.path.isdir(OUT), "nothing is published yet")
    # a writer whose role may not publish: the draft stays a draft, and nothing is saved
    real, ops.publish_refusal = ops.publish_refusal, lambda _f: "公開できるのは、管理者だけです"
    before = len(site.history(S, rel))
    await click(a.body, t("do_publish"))
    ops.publish_refusal = real
    check("管理者だけ" in a.error.value and t("save_draft") in a.error.value and "draft: true" in read(f)
          and len(site.history(S, rel)) == before and not os.path.isdir(OUT), a.error.value)
    await click(a.body, t("do_publish"))
    page_file = os.path.join(OUT, *rel[:-3].split("/")) + ".html"
    check(not a.error.value and os.path.isfile(page_file) and "draft: true" not in read(f), a.error.value)
    check(a.preview_out is None, "the preview is removed")

    # the trash and back
    await a.open_article(rel)
    await click(a.panel, t("to_trash"))
    check(not os.path.exists(f) and a.status.value == a.words("trashed_ok"), a.error.value)
    await a.do_restore("ごみ箱/" + rel)
    check(os.path.isfile(f) and not a.error.value, a.error.value)

    # 外観: a menu is written, a theme is changed
    await call(a.go("menus"))
    await click(a.body, t("save_menu"))
    check("[メニュー]" in read(os.path.join(S, "サイト.toml")) and not a.error.value, a.error.value)
    await a.do_activate("blog")
    check(os.path.isfile(os.path.join(S, "デザイン", "style.css")) and not a.error.value, a.error.value)
    a.clear_preview()

    # お問い合わせ: a form from a kind, a field, the mail, and leaving without saving
    await call(a.go("new_form"))
    made = [x for x in parts(a.body) if getattr(x, "on_click", None)]
    check(len(made) == len(forms.KINDS), words(a.body))
    await call(made[0].on_click)
    check(a.form is not None and t("tab_mail") in words(a.body), words(a.body))
    await click(a.body, t("add"))
    check(a.error.value == t("err_label"), "a field needs a label")
    a.item_label.value, a.item_kind.value = "会社名", "text"
    await click(a.body, t("add"))
    check("[text text-1]" in a.form.form and a.form.form.index("text-1") < a.form.form.index("[submit")
          and "会社名: [text-1]\n\nメッセージ本文:" in a.form.mail.body, (a.form.form, a.form.mail.body))
    await click(a.body, t("tab_mail"))
    to = next(x for x in parts(a.body) if getattr(x, "label", None) == t("f_to"))
    to.value = "boss@example.jp"
    await call(to.on_change, to)
    await call(a.go("forms"))
    check(a.error.value == t("form_unsaved") and a.form is not None, a.error.value)
    await click(a.body, t("tab_messages"))
    await click(a.body, t("save_form"))
    check(not a.error.value and not a.form_dirty and site.get_form(S, "お問い合わせ").mail.to == "boss@example.jp", a.error.value)
    check(t("form_notes") not in words(a.body), words(a.body))
    await call(a.go("forms"))
    check(a.form is None and "お問い合わせ" in words(a.body), words(a.body))
    await click(a.body, t("make_page"))
    check(os.path.isfile(os.path.join(S, "お問い合わせ.md")) and t("make_page") not in words(a.body), a.error.value)
    await click(a.body, t("duplicate"))
    check(len(site.list_forms(S)) == 2, "copied")
    twin = next(f for f in site.list_forms(S) if "コピー" in f.title)
    await a.do_form_delete(twin.id, twin.title)
    check(len(site.list_forms(S)) == 2 and a.status.value, "the first press asks")
    await a.do_form_delete(twin.id, twin.title)
    check(len(site.list_forms(S)) == 1, "the second press deletes")

    # 受信メッセージ
    if os.name != "nt":
        store = inq.store_path(bare)
        os.makedirs(store)
        for n in range(25):
            i = f"20261226-1000{n:02}-0000000{n % 10}"
            inq._write(os.path.join(store, i + ".json"), {
                "id": i, "date": f"2026-12-26 10:00:{n:02}", "state": "inbox", "form": "お問い合わせ", "subject": "" if n else "最初", "name": f"人{n}",
                "email": "a@example.jp", "fields": [["your-name", f"人{n}"], ["your-message", "長い文" * 30], ["c", ["一", "二"]]], "mail": {"メール": "sent"}})
        await call(a.go("inquiries"))
        check("人24" in words(a.body) and "人4" not in words(a.body) and t("n_items", n=25) in words(a.body), words(a.body))
        await click(a.body, "›")
        check("最初" in words(a.body), words(a.body))
        await click(a.body, "最初")
        check("一、二" in words(a.body) and "メール: " + t("mail_sent") in words(a.body), words(a.body))
        await click(a.body, t("inq_to_trash"))
        check(t("inq_trash") + "(1)" in words(a.body) and a.status.value == t("inq_moved", n=1), (a.error.value, words(a.body)))
        await a.do_inq_view("trash")
        a.inq_picks, a.inq_bulk.value = {"20261226-100000-00000000"}, "delete"
        await click(a.body, t("apply"))
        check(len(inq.stored(bare)) == 25, "the first press asks")
        a.inq_bulk.value = "delete"
        await click(a.body, t("apply"))
        check(len(inq.stored(bare)) == 24 and not a.error.value, a.error.value)
        page.width = 500
        await call(a.go("inquiries"))
        await a.on_resize()
        check(t("col_date") not in words(a.body), "a narrow window has fewer columns")
        page.width = 1100


S, OUT = os.path.join(root, "site"), os.path.join(root, "www")
ow.Doc = Doc
bare = os.path.join(root, "srv", "blog.git")
site.setup_server(bare)
site.setup_clone(bare, S, title="見本")
write(os.path.join(S, "サイト.toml"),
      f"タイトル = \"見本\"\nリポジトリー = '{bare}'\n公開先 = \"folder\"\n公開フォルダー = '{OUT}'\n")
write(os.path.join(S, "記事", "2026", "2026-12-01-first.md"), "---\ntitle: 最初の投稿\ndate: 2026-12-01\ncategory: お知らせ\n---\n\n本文です。\n")
write(os.path.join(S, "会社案内.md"), "---\ntitle: 会社案内\n---\n\n会社の案内です。\n")
ops.set_writer(S, "山田 花子", "hanako@example.com")
check(ops.save_draft(S).status == "saved", "the first save")

# `run_app` gives the page of the window to the app
pages = []


def run(main, **_kw):
    page = Page()
    asyncio.run(main(page))
    pages.append(page)


real, ow.run = ow.run, run
app.run_app(S)
check(len(pages) == 1 and "最初の投稿" in words(pages[0].controls), "run_app opens the site")
empty = os.path.join(root, "empty")
os.makedirs(empty)
app.run_app(empty)
check(t("m_dashboard") not in words(pages[1].controls), "a folder that is not a site starts the first setup")
ow.run = real

asyncio.run(drive(Page()))
shutil.rmtree(root, ignore_errors=True)
print("screens: ok")
