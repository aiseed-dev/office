# Tests of the screens of the site app (`SiteApp`, `run_app`) with the controls of flet and
# without a window: a stand-in for the page and for the document, and clicks that call the
# handlers of the controls. How a screen looks is not tested here.
# It needs flet, and is skipped without it (not in GitHub Actions). Run by the aiseed press job
# of tests.yml. By hand:
#   PYTHONPATH=officepress/src <a Python with flet> officepress/tests/test_site_screens.py
import asyncio
import dataclasses
import datetime
import inspect
import os
import shutil
import sys
import tempfile
import types
import webbrowser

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
from officepress import _analytics as analytics  # noqa: E402
from officepress import _chat as chat  # noqa: E402
from officepress import _forms as forms  # noqa: E402
from officepress import _inquiries as inq  # noqa: E402
from officepress import _members as members  # noqa: E402
from officepress import _mailcheck as mailcheck  # noqa: E402
from officepress import _orders as orders  # noqa: E402
from officepress import _shop as shop  # noqa: E402
from officepress import _siteapp as app  # noqa: E402
from officepress import _siteops as ops  # noqa: E402
from officepress import _toc as toc  # noqa: E402
from officepress import _updates as updates  # noqa: E402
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

    async def insert_at_cursor(self, adoc):
        self.typed += adoc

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
    check(page.theme_mode == ft.ThemeMode.LIGHT, "the screens are light in the dark mode of the system too")

    # every screen of the menu opens, and says no error
    for _section, _icon, subs in app.MENU:
        for screen, _label in subs:
            await call(a.go(screen))
            check(a.screen == screen and a.head.value and a.body.controls and not a.error.value,
                  (screen, a.screen, a.head.value, a.error.value))
            check(a.menu.visible and a.bar.visible, screen)
    # the manual opens in the browser, and only when it is asked for
    opened, app.webbrowser = [], types.SimpleNamespace(open=lambda url: opened.append(url))
    await click(a.bar, t("help"))
    check(opened == [app.MANUAL_URL], opened)
    app.webbrowser = webbrowser
    # narrow, and with the menu folded
    page.width = 800
    await call(a.go("comments"))
    row = [x for x in parts(a.body) if isinstance(x, ft.Row) and a.queue_field in x.controls]
    check(len(row) == 1 and len(row[0].controls) == 1, "the button goes to the next line when it does not fit")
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
    check("draft: true" in read(f) and a.fields["status"].value == "draft", "a new post is a draft")
    check(not a.menu.visible, "the editor has no menu")

    # the buttons of the bar and the links of the panel are those of the manual
    bar = [words(x)[0] for x in parts(a.bar) if getattr(x, "on_click", None)]
    check(bar == [t(k) for k in ("to_posts", "add_image", "add_block", "save_draft", "preview", "publish", "panel")], bar)
    check([words(x)[0] for x in parts(a.panel) if getattr(x, "on_click", None)]
          == [t("add"), t("pick_image"), t("history"), t("to_trash")], words(a.panel))
    await click(a.bar, t("panel"))
    check(not a.panel.visible, "設定 hides the panel")
    await click(a.bar, t("panel"))

    # a block goes into the text; the people of the balloons of the site can be chosen again
    check(t("bl_help") not in words(a.body), "the strip is put away")
    await click(a.bar, t("add_block"))
    await click(a.strip, "FAQ")
    check(not a.strip.visible and a.doc.typed.startswith("【FAQ】\n\n==== ") and a.hint.value == t("unsaved"), a.doc.typed)
    a.doc.typed = ""
    await click(a.bar, t("add_block"))
    await click(a.strip, "ふきだし")
    check(t("bl_before") not in words(a.strip), "nobody has spoken yet")
    a.who.value, a.side.value = "店長", "右"
    a.balloon_picture = "画像/2026/店長 1.png"
    await click(a.strip, t("bl_put"))
    check(a.doc.typed.startswith('【ふきだし 名前="店長" 画像="../../画像/2026/店長%201.png" 向き="右"】\n'), a.doc.typed)
    await click(a.bar, t("save_draft"))
    await click(a.bar, t("add_block"))
    await click(a.strip, "ふきだし")
    check(a.people == [("店長", "画像/2026/店長 1.png", "右")], a.people)
    again = next(x for x in parts(a.strip) if isinstance(x, ft.Dropdown) and x.label == t("bl_before"))
    again.value = "0"
    await call(again.on_select, again)
    check((a.who.value, a.side.value, a.balloon_picture) == ("店長", "右", "画像/2026/店長 1.png"), a.who.value)
    await click(a.bar, t("add_block"))
    check(not a.strip.visible, "the button puts the strip away")

    # saving: the body alone keeps the document; any field of the panel makes it read the file again
    n = len(Doc.made)
    a.doc.typed = "年末は 30 日まで開けます。"
    await call(a.doc.on_change)
    check(a.hint.value == t("unsaved"), "not saved yet")
    await click(a.bar, t("save_draft"))
    check(not a.error.value and a.hint.value == "" and "年末は 30 日まで" in read(f), a.error.value)
    check(len(Doc.made) == n, "the body alone does not open the file again")
    for key, value, line in (("title", "Winter hours", "Winter hours"), ("tags", "冬, 年末", "年末"),
                             ("date", "2026-12-20 09:00", "2026-12-20 09:00"), ("status", "publish", "title:"),
                             ("status", "draft", "draft: true")):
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

    # 更新: nothing is asked before the button, and an answer that comes late stays off another screen
    asked, real_check, real_open, real_copy = [], updates.check, webbrowser.open, app.copy_text
    opened, copied, answer = [], [], [None]

    def look():
        asked.append(1)
        if isinstance(answer[0], Exception):
            raise answer[0]
        return answer[0]
    updates.check, webbrowser.open = look, opened.append
    app.copy_text = lambda text: copied.append(text) or True
    await call(a.go("updates"))
    check(not asked and any("0.1.0" in w for w in words(a.body)) and t("up_latest") not in words(a.body), words(a.body))
    await click(a.body, t("up_check"))
    check(asked == [1] and t("up_latest") in words(a.body) and t("up_checking") not in words(a.body), words(a.body))
    answer[0] = updates.Update("0.9.0", "https://github.com/aiseed-dev/office/releases/tag/officepress-v0.9.0")
    await click(a.body, t("up_check"))
    check(t("up_new", version="0.9.0") in words(a.body) and t("up_copy") not in words(a.body), words(a.body))
    await click(a.body, t("up_page"))
    check(opened == [answer[0].page], opened)
    answer[0] = updates.Update("0.9.0", "x", "brew update")
    await click(a.body, t("up_check"))
    check("brew update" in words(a.body) and t("up_page") not in words(a.body), words(a.body))
    await click(a.body, t("up_copy"))
    check(copied == ["brew update"] and a.status.value == t("copied"), copied)
    answer[0] = ops.SiteError("GitHub: 500")
    await click(a.body, t("up_check"))
    check(t("up_failed") in words(a.body) and not any("500" in w for w in words(a.body)), words(a.body))
    answer[0] = None
    late = asyncio.ensure_future(a.do_check_updates())
    await asyncio.sleep(0)
    check(t("up_checking") in words(a.body), words(a.body))
    await call(a.go("menus"))
    await late
    check(t("save_menu") in words(a.body) and t("up_latest") not in words(a.body), words(a.body))
    updates.check, webbrowser.open, app.copy_text = real_check, real_open, real_copy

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

    # プラグイン: off, on, its settings, and leaving without saving
    await call(a.go("plugins"))
    check(t("activate") in words(a.body) and t("deactivate") not in words(a.body), words(a.body))
    def card():
        """The box of メールアドレスの本人確認."""
        return next(c for c in a.body.controls if "メールアドレスの本人確認" in words(c))

    def is_on(id):
        return next(p.on for p in site.list_plugins(S) if p.id == id)
    await click(card(), t("activate"))
    check(is_on("mail-check") and any("URL" in w for w in words(a.body)) and not a.error.value, (a.error.value, words(a.body)))
    await click(card(), t("plugin_settings"))
    box = next(x for x in parts(a.body) if getattr(x, "label", None) == "お問い合わせ")
    box.value = False
    await call(box.on_change, box)
    hours = next(x for x in parts(a.body) if getattr(x, "label", None) == t("mc_hours", max=168))
    hours.value = "500"
    await call(hours.on_change, hours)
    await click(a.body, t("save_form"))
    check(a.error.value == t("mc_err_hours", max=168), a.error.value)
    hours.value = "48"
    await call(hours.on_change, hours)
    await call(a.go("posts"))
    check(a.error.value == t("plugin_unsaved") and a.screen == "plugins", a.error.value)
    await click(a.body, t("save_form"))
    c = mailcheck.load(S)
    check((c.on, c.hours, c.skip) == (True, 48, [site.list_forms(S)[0].id]) and a.status.value == t("plugin_saved"), (c, a.error.value))
    await call(a.go("plugins"))
    await click(a.body, t("deactivate"))
    check(not is_on("mail-check") and mailcheck.load(S).hours == 48, "off, and the settings stay")

    # 目次 and Google アナリティクス: the settings with a few fields
    await a.open_plugin("toc")
    least = next(x for x in parts(a.body) if getattr(x, "label", None) == t("sp_toc_least", max=20))
    least.value = "0"
    await call(least.on_change, least)
    await click(a.body, t("save_form"))
    check(a.error.value == t("sp_err_number", max=20), a.error.value)
    least.value = "2"
    await call(least.on_change, least)
    box = next(x for x in parts(a.body) if getattr(x, "label", None) == t("sp_toc_pages"))
    box.value = False
    await call(box.on_change, box)
    await call(a.go("posts"))
    check(a.error.value == t("plugin_unsaved") and a.screen == "plugins", a.error.value)
    await click(a.body, t("save_form"))
    check(toc.load(S) == toc.Toc(False, 2, True, False) and a.status.value == t("plugin_saved_off"), (toc.load(S), a.error.value))
    await a.open_plugin("analytics")
    id = next(x for x in parts(a.body) if getattr(x, "label", None) == t("sp_analytics_id"))
    id.value = "UA-123"
    await call(id.on_change, id)
    await click(a.body, t("save_form"))
    check("G-XXXXXXXXXX" in a.error.value and analytics.load(S).id == "", a.error.value)
    id.value = "g-test123456"
    await call(id.on_change, id)
    await click(a.body, t("save_form"))
    check(analytics.load(S).id == "G-TEST123456" and not a.error.value, a.error.value)

    # チャットへの通知: a chat is added, a form is left out, and it is removed
    await a.open_plugin("chat")
    check(t("ch_none") in words(a.body), words(a.body))
    await click(a.body, t("ch_add"))
    await click(a.body, t("save_form"))
    check("名前" in a.error.value and chat.load(S).rooms == [], a.error.value)
    name = next(x for x in parts(a.body) if getattr(x, "label", None) == t("ch_name"))
    name.value = "営業のチャット"
    await call(name.on_change, name)
    box = next(x for x in parts(a.body) if getattr(x, "label", None) == "お問い合わせ")
    box.value = False
    await call(box.on_change, box)
    await call(a.go("posts"))
    check(a.error.value == t("plugin_unsaved") and a.screen == "plugins", a.error.value)
    await click(a.body, t("save_form"))
    check(chat.load(S) == chat.Chat(False, [chat.Room("営業のチャット", [site.list_forms(S)[0].id])]) and a.status.value == t("plugin_saved_off"), a.error.value)
    await click(a.body, t("ch_remove"))
    await click(a.body, t("save_form"))
    check(chat.load(S).rooms == [] and t("ch_none") in words(a.body), "removed")

    # 会員のログイン: its settings, the mark of a page, and 会員
    await a.open_plugin("members")
    check(t("ml_approve") in words(a.body) and t("mc_no_url") in words(a.body), words(a.body))
    days = next(x for x in parts(a.body) if getattr(x, "label", None) == t("ml_days", max=365))
    days.value = "0"
    await call(days.on_change, days)
    await click(a.body, t("save_form"))
    check(a.error.value == t("ml_err_days", max=365), a.error.value)
    days.value = "30"
    await call(days.on_change, days)
    join = next(x for x in parts(a.body) if isinstance(x, ft.RadioGroup))
    join.value = "closed"
    await call(join.on_change, join)
    await call(a.go("posts"))
    check(a.error.value == t("plugin_unsaved") and a.screen == "plugins", a.error.value)
    await click(a.body, t("save_form"))
    c = members.load(S)
    check((c.on, c.days, c.join) == (False, 30, "closed") and a.status.value == t("plugin_saved_off"), (c, a.error.value))
    await call(a.go("pages"))
    await a.open_article("会社案内.md")
    check("members" not in a.fields, "off: nothing in the panel")
    site.set_plugin(S, "members", True)
    await a.open_article("会社案内.md")
    check(a.fields["members"].value is False, "the panel")
    a.fields["members"].value = True
    await call(a.fields["members"].on_change, a.fields["members"])
    await a.do_save_article()
    check("members: true" in read(os.path.join(S, "会社案内.md")), a.error.value)
    site.set_plugin(S, "members", False)
    await a.open_article("会社案内.md")
    check(a.fields["members"].value is True and t("members_off") in words(a.panel_controls(a.article)), "the plugin is off")
    a.fields["members"].value = False
    await call(a.fields["members"].on_change, a.fields["members"])
    a.article.members = True
    check(app.quick_changes(a.article, "会社案内", [], [], "", "publish", True, False).values == {"members": False}
          and app.quick_changes(a.article, "会社案内", [], [], "", "publish", True).values == {} and t("mark_members") in app.state_marks(a.article), "changes")
    check(await a.write_article(), a.error.value)
    check("members" not in read(os.path.join(S, "会社案内.md")), "taken away")
    if os.name != "nt":
        await call(a.go("members"))
        check(t("no_members") in words(a.body) and t("mem_off") in words(a.body), words(a.body))
        await a.show_add_members()
        for text, error in (("", t("mem_none")), ("名前だけ", t("mem_bad", line="名前だけ")), ("a, a@example.net\n" * 2001, t("mem_too_many", n=2000))):
            a.mem_lines.value = text
            await click(a.body, t("mem_do_add"))
            check(a.error.value == error, (a.error.value, error))
        a.mem_lines.value = "".join(f"人{n}, m{n}@example.net\n" for n in range(25))
        await click(a.body, t("mem_do_add"))
        check(a.status.value == t("mem_added", n=25) and t("n_items", n=25) in words(a.body) and t("mem_active") + "(25)" in words(a.body), (a.error.value, words(a.body)))
        await a.show_add_members()
        a.mem_lines.value = "人, M1@example.net\n新しい人\tnew@example.net"
        await click(a.body, t("mem_do_add"))
        check(a.status.value == t("mem_added", n=1) + " " + t("mem_there", who="m1@example.net"), a.status.value)
        await click(a.body, "›")
        check(t("page_of", i=2, n=2) in words(a.body), words(a.body))
        one = members.stored(bare)[0]
        members._change(bare, one["id"], lambda m: m.update(state="pending", sent="だめ"))
        await call(a.go("members"))
        check(a.mem_view == "pending" and one["name"] in words(a.body) and t("mem_mail_bad", why="だめ") in words(a.body), "who waits comes first")
        a.mem_picks, a.mem_bulk.value = {one["id"]}, "stopped"
        await click(a.body, t("apply"))
        check(a.status.value == t("mem_done", n=1) and t("mem_stopped") + "(1)" in words(a.body), (a.error.value, words(a.body)))
        await a.do_mem_view("stopped")
        for press in (1, 0):
            a.mem_picks, a.mem_bulk.value = {one["id"]}, "delete"
            await click(a.body, t("apply"))
            check(len(members.stored(bare)) == 25 + press, "the second press deletes")
        page.width = 500
        await a.on_resize()
        check(t("col_last") not in words(a.body), "a narrow window has fewer columns")
        page.width = 1100
        await a.on_resize()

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
        # a message whose address is not confirmed yet has a view of its own
        check(t("inq_waiting") not in " ".join(words(a.body)), words(a.body))
        i = "20261226-110000-0000000a"
        inq._write(os.path.join(store, i + ".json"), {
            "id": i, "date": "2026-12-26 11:00:00", "state": "waiting", "form": "お問い合わせ", "subject": "待つ", "name": "人", "email": "a@example.jp",
            "fields": [["your-name", "人"]], "mail": {"確認のメール": "sent"}, "verified": "", "verified_by": "", "confirm": {"made": 9e9, "link": "x"}})
        await call(a.go("inquiries"))
        await click(a.body, t("inq_waiting") + "(1)")
        await click(a.body, "待つ")
        check(t("check_no") in words(a.body) and "確認のメール: " + t("mail_sent") in words(a.body), words(a.body))
        await click(a.body, t("inq_to_inbox"))
        check(inq.stored(bare)[0]["state"] == "inbox" and not a.error.value, a.error.value)
        page.width = 500
        await call(a.go("inquiries"))
        await a.on_resize()
        check(t("col_date") not in words(a.body), "a narrow window has fewer columns")
        page.width = 1100

    # ショップ: the settings, a product, its data in the editor, the stock, and an order
    if os.name != "nt":
        await shop_screens(a, page)


async def shop_screens(a, page):
    check(t("m_orders") not in words(a.menu), "not in the menu before it is on")
    await a.open_plugin("shop")
    boxes = {x.label: x for x in parts(a.body) if isinstance(x, ft.TextField)}
    for key, value in (("sh_bank", "サンプル銀行 普通 0000000"), ("sh_seller", "サンプル商店"), ("sh_manager", "山田 花子"), ("sh_address", "東京都千代田区 1-1"),
                       ("sh_phone", "03-0000-0000"), ("sh_mail", "shop@example.jp"), ("sh_returns", "8 日以内")):
        boxes[t(key)].value = value
        await call(boxes[t(key)].on_change, boxes[t(key)])
    fee, days = boxes[t("sh_fee")], boxes[t("sh_ship_days", max=shop.MAX_DAYS)]
    fee.value, days.value = "六百", "3"
    await call(fee.on_change, fee)
    await call(days.on_change, days)
    await click(a.body, t("save_form"))
    check("定額送料" in a.error.value and shop.load(S).fee is None, a.error.value)
    fee.value = "1,000"
    await call(fee.on_change, fee)
    await click(a.body, t("save_form"))
    check(shop.load(S).fee == 1000 and shop.load(S).ship_days == 3 and not a.error.value, (shop.load(S), a.error.value))
    await call(a.go("plugins"))
    await a.do_plugin("shop", "ショップ", True)
    check(shop.is_on(S) and t("m_orders") in words(a.menu) and t("m_products") in words(a.menu), (a.error.value, words(a.menu)))
    # a new product opens in the editor, with 商品データ in the panel
    await call(a.go("new_product"))
    a.fields["title"].value, a.fields["price"].value = "緑茶 100g", "1,200"
    await click(a.body, t("create"))
    rel = "商品/緑茶-100g.md"
    f = os.path.join(S, *rel.split("/"))
    check(a.current == rel and a.selling and t("pd_head") in words(a.panel) and t("to_products") in words(a.bar) and "date" not in a.fields, (a.current, a.error.value))
    before = read(f)
    check(not a.panel_changes().values and await a.write_article() and read(f) == before, "opened and saved: the same bytes")
    a.fields["sale_price"].value = "1,300"
    check(not await a.write_article() and "セール価格" in a.error.value and read(f) == before, a.error.value)
    a.fields["sale_price"].value, a.fields["tax_rate"].value = "980", "8"
    check(await a.write_article() and "sale_price: 980\ntax_rate: 8" in read(f), read(f))
    a.fields["status"].value = "publish"
    await a.back_to_list()
    check(a.screen == "products" and "980円" in words(a.body) and "draft" not in read(f), (a.screen, words(a.body)))
    # by hand, in other words: not changed by the panel
    write(f, read(f).replace("regular_price: 1200", "regular_price: 1,200円").replace("manage_stock: true", "manage_stock: はい"))
    await a.open_article(rel)
    check(not a.panel_changes().values, a.panel_changes().values)
    await call(a.go("pages"))
    check(not any(w.startswith("緑茶") for w in words(a.body)) and not a.selling, "a product is no fixed page")
    await call(a.go("dashboard"))
    check(not any(w.startswith("緑茶") for w in words(a.body)), "nor on the dashboard")
    # the stock
    await call(a.go("products"))
    check(t("pr_none_left") in words(a.body), words(a.body))
    await click(a.body, t("pr_stock"))
    a.stock_field.value = "-1"
    await click(a.body, t("update"))
    check(a.error.value == t("pr_stock_err"), a.error.value)
    a.stock_field.value = "5"
    await click(a.body, t("update"))
    check(orders.list_stock(S) == {"P0001": 5} and "5" in words(a.body) and not a.error.value, a.error.value)
    # an order: paid, sent, and given back
    c, cat = shop.load(S), {"P0001": {"title": "緑茶 100g", "url": "x", "price": 980, "tax_rate": 8, "manage_stock": True, "free_shipping": False}}
    who = {"name": "佐藤 太郎", "postcode": "100-0001", "pref": "東京都", "address": "千代田区 1-1", "building": "", "phone": "090-0000-0000", "mail": "taro@example.net", "memo": "午後に"}
    for n, day in enumerate((datetime.datetime.now() - datetime.timedelta(days=1), datetime.datetime.now() - datetime.timedelta(days=30))):
        check(orders.place(bare, c, cat, [("P0001", 2)], who, orders.new_token(), day)[1], "an order")
    await call(a.go("orders"))
    said = words(a.body)
    check("#1001 佐藤 太郎" in said and "2,960円" in said and "保留中(2)" in said and sum("過ぎています" in w for w in said) == 1, said)
    await click(a.body, "#1001 佐藤 太郎")
    check("午後に" in words(a.body) and any("千代田区 1-1" in w for w in words(a.body)) and t("or_delete") not in words(a.body), words(a.body))
    await click(a.body, t("or_do"))
    check(orders.stored(bare)[1]["state"] == "on-hold" and a.error.value, "the day of the money is needed")
    a.or_f["paid"].value, a.or_f["mail"].value = datetime.date.today().isoformat(), False
    await click(a.body, t("or_do"))
    check(orders.stored(bare)[1]["state"] == "processing" and a.status.value == t("or_done", id=1001, state="処理中") and not a.error.value, a.error.value)
    # a mail that cannot go is said, and the order keeps the state
    conf = os.path.join(home, ".config", "officepress", "メール.toml")
    old = read(conf) if os.path.exists(conf) else None
    write(conf, 'サーバー = "127.0.0.1"\nポート = 1\n暗号化 = "なし"\n差出人 = "web@example.jp"\n')
    await click(a.body, t("or_do"))
    if old is None:
        os.remove(conf)
    else:
        write(conf, old)
    check(orders.stored(bare)[1]["state"] == "completed" and "メールを送れませんでした" in a.error.value, (a.status.value, a.error.value))
    a.fill_change("refunded")
    check(a.or_f["restock"].value is False, "what was sent is not in the shop")
    a.or_f["restock"].value = True
    await click(a.body, t("or_do"))
    check("返金の方法" in a.error.value and orders.stored(bare)[1]["state"] == "completed", a.error.value)
    a.or_f["mail"].value = False
    await click(a.body, t("or_do"))
    check(orders.stored(bare)[1]["state"] == "refunded" and orders.list_stock(S) == {"P0001": 3}, (a.error.value, orders.list_stock(S)))
    for left in (2, 1):
        await click(a.body, t("or_delete"))
        check(len(orders.stored(bare)) == left, "the second press deletes")
    check(a.screen == "orders" and a.status.value == t("or_deleted", id=1001), a.status.value)
    page.width = 500
    await a.on_resize()
    check(t("col_order_date") not in words(a.body), "a narrow window has fewer columns")
    await call(a.go("products"))
    check(t("col_sku") not in words(a.body) and not a.error.value, a.error.value)
    page.width = 1100
    # off again: the menu is as it was, and the products are pages
    await a.open_plugin("shop")
    await call(a.go("plugins"))
    await a.do_plugin("shop", "ショップ", False)
    check(t("m_orders") not in words(a.menu), "gone from the menu")
    await call(a.go("pages"))
    check(any(w.startswith("緑茶 100g") for w in words(a.body)), words(a.body))


S, OUT = os.path.join(root, "site"), os.path.join(root, "www")
ow.Doc = Doc
bare = os.path.join(root, "srv", "blog.git")
site.setup_server(bare)
site.setup_clone(bare, S, title="見本")
write(os.path.join(S, "サイト.toml"),
      f"タイトル = \"見本\"\nリポジトリー = '{bare}'\n公開先 = \"folder\"\n公開フォルダー = '{OUT}'\nサーバーのPython = '{sys.executable}'\n")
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


async def drive_contributor(page, folder):
    """The screens of a contributor (寄稿者): only their own drafts can be changed."""
    a = app.SiteApp(page, folder)
    await a.start()
    menu = words(a.menu)
    check(t("m_posts") in menu and t("m_users") in menu and t("m_tools") in menu
          and not [k for k in ("media", "pages", "comments", "contact", "appearance") if t("m_" + k) in menu], menu)
    check(t("publish") not in words(a.bar) and t("save_draft") in words(a.bar), words(a.bar))
    await call(a.go("themes"))
    check(a.screen == "dashboard" and a.error.value == t("limited_screen"), a.error.value)
    # the list: actions for the own drafts only
    await call(a.go("posts"))
    check(a.head_buttons.controls and t("m_categories") not in words(a.menu), "the list")
    by = {x.path: x for x in a.articles}
    mine, theirs = "記事/2026/2026-12-02-mine.md", "記事/2026/2026-12-01-first.md"
    check(a.fixed & set(by) == set(by) - {mine}, a.fixed)
    check(t("edit") in words(a.post_row(by[mine], 0)) and t("row_trash") in words(a.post_row(by[mine], 0)), "own draft")
    check([w for w in words(a.post_row(by[theirs], 0)) if w in (t("edit"), t("quick_edit"), t("row_trash"), t("row_preview"))]
          == [t("row_preview")], words(a.post_row(by[theirs], 0)))
    await a.do_quick(mine)
    check([o.key for o in a.quick_fields["status"].options] == ["draft"], "quick edit")
    # another post opens to look at, without the editor
    n = len(Doc.made)
    await a.open_article(theirs)
    check(len(Doc.made) == n and a.current is None and a.status.value == t("limited_open"), a.status.value)
    check(t("do_publish") not in words(a.body), words(a.body))
    # the own draft: no picture, no publishing, and it stays a draft
    await a.open_article(mine)
    check(len(Doc.made) == n + 1 and not {t("publish"), t("add_image")} & set(words(a.bar)), words(a.bar))
    await click(a.bar, t("add_block"))
    await click(a.strip, "ふきだし")
    check(t("bl_picture") not in words(a.strip) and t("bl_put") in words(a.strip), "a balloon, but no new picture")
    await click(a.bar, t("add_block"))
    check([o.key for o in a.fields["status"].options] == ["draft"] and a.note.value == t("limited_note"), a.note.value)
    a.doc.typed = "寄稿の本文です。"
    await click(a.bar, t("save_draft"))
    check(not a.error.value, a.error.value)
    check("寄稿の本文" in ops._git(folder, "show", "origin/main:" + mine).out, "sent to the server")
    # a new post is a draft
    await a.show_new()
    a.fields["title"].value = "寄稿の二つ目"
    await click(a.body, t("create"))
    check("draft: true" in read(os.path.join(folder, *a.current.split("/"))), a.current)
    second = a.current
    await click(a.bar, t("save_draft"))
    check(not a.error.value, a.error.value)
    # changes made outside of the app are refused, shown, and taken back with one button
    with open(os.path.join(folder, "会社案内.md"), "a", encoding="utf-8") as f:
        f.write("勝手な変更\n")
    write(os.path.join(folder, "画像", "x.png"), "x")
    ops.set_article_meta(folder, second, draft=False)
    ops.set_article_meta(folder, mine, title="題を直した")
    a.show_list()
    await click(a.bar, t("save_draft"))
    said = words(a.body)
    check(a.head.value == t("refused_title") and "「会社案内.md」は、投稿ではありません" in said and {t("undo_draft"), t("undo_server"), t("undo_remove")} <= set(said), said)
    check("題を直した" not in ops._git(folder, "show", "origin/main:" + mine).out, "nothing is sent")
    await click(a.body, t("undo_do"))
    check(a.status.value == t("undo_ok") and not a.error.value, a.error.value)
    check("勝手な変更" not in read(os.path.join(folder, "会社案内.md")) and not os.path.exists(os.path.join(folder, "画像", "x.png"))
          and "draft: true" in read(os.path.join(folder, *second.split("/"))), "taken back")
    await click(a.bar, t("save_draft"))
    check(not a.error.value and "題を直した" in ops._git(folder, "show", "origin/main:" + mine).out, a.error.value)
    # the trash: the own draft goes there and back; nobody else's, and it is not emptied
    await a.do_trash(mine)
    await a.go_trash()
    check(t("empty_trash") not in words(a.body) and not a.fixed & {"ごみ箱/" + mine} and "ごみ箱/記事/2026/2026-12-03-old.md" in a.fixed, a.fixed)
    await a.do_save()
    check(not a.error.value, a.error.value)
    await a.do_restore("ごみ箱/" + mine)
    await a.do_save()
    check(not a.error.value and ops._git(folder, "cat-file", "-e", "origin/main:" + mine, check=False).ok, a.error.value)
    # the administrator gave another role
    ops._git(folder, "config", "officepress.role", "投稿者")
    await call(a.go("posts"))
    check(t("m_appearance") in words(a.menu) and t("publish") in words(a.bar) and not a.fixed, "a new role")


async def drive_personal(page, folder):
    """The contact forms on a site of one person: Cloudflare receives them, and this PC takes them from there."""
    a = app.SiteApp(page, folder)
    await a.start()
    f = forms.save_form(folder, forms.new_form("contact"))
    toml, asked, new = os.path.join(folder, "サイト.toml"), [], [2]

    def start(where):
        asked.append(where)
        write(toml, read(toml) + 'フォームのデータベース = "11111111-2222-3333-4444-555555555555"\n')

    def fetch(where):
        asked.append("fetch")
        if new[0] is None:
            raise site.SiteError("つながりません")
        for n in range(new[0]):
            i = f"20261228-10000{n}-0000000{n}"
            inq._write(os.path.join(inq.store_path(where), i + ".json"), {
                "id": i, "date": f"2026-12-28 10:00:0{n}", "state": "inbox", "form": f.title, "subject": f"題{n}", "name": "人", "email": "",
                "fields": [["your-name", "人"]], "mail": {}})
        n, new[0] = new[0], 0
        return n
    kept = inq.start_forms, inq.fetch_inquiries
    inq.start_forms, inq.fetch_inquiries = start, fetch
    try:
        os.makedirs(inq.store_path(folder))
        await call(a.go("inquiries"))
        check(t("forms_start_help") in words(a.body) and not asked and not a.error.value, "nothing is asked before the start")
        await call(a.go("forms"))
        said = words(a.body)
        check(t("forms_personal") in said and t("forms_help") not in said and not [w for w in said if "送信先" in w], said)
        await click(a.body, t("forms_start"))
        check(asked == [folder] and a.status.value == t("forms_started") and t("forms_start") not in words(a.body), (asked, a.error.value))
        await call(a.go("new_form"))
        check(words(a.body).count(t("use_kind")) == len(forms.KINDS) - 1 and forms.KINDS["department"][0] not in words(a.body), words(a.body))
        await a.open_form(f.id)
        check(t("tab_messages") in words(a.body) and t("tab_mail") not in words(a.body), "no mail is sent, so there is no mail to write")
        await call(a.go("inquiries"))
        check(a.status.value == t("inq_fetched", n=2) and "題0" in words(a.body) and asked[1:] == ["fetch"], (a.status.value, a.error.value))
        await click(a.body, "題0")
        await click(a.body, t("inq_to_trash"))
        check(asked[1:] == ["fetch"] and t("inq_trash") + "(1)" in words(a.body) and a.status.value == t("inq_moved", n=1), (asked, a.error.value))
        new[0] = None
        await click(a.head_buttons, t("reload"))
        check("つながりません" in a.error.value and "題1" in words(a.body), "without the network, those of this PC")
    finally:
        inq.start_forms, inq.fetch_inquiries = kept

    # another language: the link of a row makes the page, and opens it when it is there
    write(os.path.join(folder, "案内.md"), "---\ntitle: ご案内\n---\n\n文\n")
    await call(a.go("pages"))
    check(t("translate", language="英語") not in words(a.body), "a site with one language")
    write(os.path.join(folder, "サイト.toml"), read(os.path.join(folder, "サイト.toml")) + "\n[言語.en]\nタイトル = \"Hanako\"\n")
    await call(a.go("pages"))
    row = next(x for x in a.articles if x.path == "案内.md")
    await click(a.post_row(row, 0), t("translate", language="英語"))
    check(not a.error.value and a.article.path == "en/案内.md" and a.article.draft and os.path.isfile(os.path.join(folder, "en", "案内.md")), a.error.value)
    await call(a.go("pages"))
    by = {x.path: x for x in a.articles}
    check(t("open_translation", language="英語") in words(a.post_row(by["案内.md"], 0))
          and t("open_translation", language="日本語") in words(a.post_row(by["en/案内.md"], 0)), words(a.body))
    await click(a.post_row(by["en/案内.md"], 0), t("open_translation", language="日本語"))
    check(a.article.path == "案内.md", a.article.path)


one = os.path.join(root, "一人")
site.setup_personal(one, "一人のサイト", "山田 花子", "hanako-blog")
asyncio.run(drive_personal(Page(), one))

if os.name != "nt":      # the server's hook is a shell script
    from officepress import _siteserver as srv
    srv._save_writers(bare, {i: {"名前": n, "メール": i + "@example.com", "役割": role, "鍵": ""}
                             for i, n, role in (("hanako", "山田 花子", "編集者"), ("kiko", "寄稿 きこ", "寄稿者"))})
    os.environ["OFFICEPRESS_WRITER"] = "hanako"
    head = "---\ntitle: {}\ndate: 2026-12-02\nauthor: {}\ndraft: true\n---\n\n文\n"
    write(os.path.join(S, "記事", "2026", "2026-12-02-mine.md"), head.format("寄稿", "寄稿 きこ"))
    write(os.path.join(S, "ごみ箱", "記事", "2026", "2026-12-03-old.md"), head.format("古い", "山田 花子"))
    r = ops.save_draft(S)
    check(r.status == "saved" and r.pushed, r)
    K = os.path.join(root, "kiko")
    site.setup_clone(bare, K)
    ops.set_writer(K, "寄稿 きこ", "kiko@example.com", "寄稿者")
    os.environ["OFFICEPRESS_WRITER"] = "kiko"
    asyncio.run(drive_contributor(Page(), K))
    # an editor publishes the draft while the contributor writes on in it
    mine = "記事/2026/2026-12-02-mine.md"
    ops._git(K, "config", "officepress.role", "寄稿者")
    os.environ["OFFICEPRESS_WRITER"] = "hanako"
    check(ops.save_draft(S).status in ("saved", "nothing"), "taken in")
    ops.set_article_meta(S, mine, draft=False)
    check(ops.save_draft(S).pushed, "published")
    os.environ["OFFICEPRESS_WRITER"] = "kiko"
    write(os.path.join(K, *mine.split("/")), read(os.path.join(K, *mine.split("/"))) + "\n続き\n")
    r = ops.save_draft(K)
    check(r.status == "refused" and [(x.path, x.kind) for x in r.refused] == [(mine, "server")], r)
    check(ops.save_draft(K).status == "refused", "again, until it is taken back")
    u = ops.undo_refused(K)
    check(u["restored"] == [mine] and u["commit"] and read(os.path.join(K, *mine.split("/"))) == read(os.path.join(S, *mine.split("/"))), u)
    check(ops.save_draft(K).status in ("saved", "nothing") and "続き" in ops._git(K, "log", "-p", "--", mine).out, "the text is in the history")
    check(ops.undo_refused(K)["commit"] == "", "nothing is left to take back")
shutil.rmtree(root, ignore_errors=True)
print("screens: ok")
