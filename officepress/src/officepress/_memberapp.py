"""The screens of the plugin 会員のログイン in the site app: its settings, and 会員 (the list of the members)."""

from __future__ import annotations

from . import _mailcheck as mailcheck
from . import _members as members
from . import _plugins as plugins
from . import _siteapp as app
from . import site as _site

T = {
    "m_members": "会員", "p_members": "会員を読み込んでいます…", "p_member": "会員を変えています…",
    # the settings
    "ml_help": "投稿と固定ページの「会員だけに見せる」を選ぶと、ログインした会員だけが読めます。ほかの人には、タイトルと、ログインのリンクだけが見えます。"
               "会員は、メールに届くアドレスでログインします。パスワードはありません。",
    "ml_join": "会員登録", "ml_open": "だれでも登録できる", "ml_approve": "登録の後に、管理者が承認する",
    "ml_closed": "サイトからは受け付けない(「会員」の画面で追加する)",
    "ml_join_words": "会員登録の画面に出す案内", "ml_join_hint": "例: 名前とメールアドレスは、会報を届けるために使います。",
    "ml_notify": "会員登録を知らせる宛先", "ml_words": "会員でない人に出す案内", "ml_days": "ログインしたままにする日数(1 から {max})",
    "ml_ids": "Google と Apple でのログイン",
    "ml_ids_help": "選ぶと、ログインの画面にボタンが出ます。アカウントのメールアドレスが、会員のメールアドレスと同じときに、ログインできます。メールでのログインも使えます。",
    "ml_links": "サイトからのリンク", "ml_links_help": "「外観」の「メニュー」の「カスタムリンク」に入れると、サイトのメニューからログインできます。",
    "ml_login": "ログイン", "ml_register": "会員登録",
    "ml_server": "サーバーで、officepress receive を動かし、Web サーバーが /officepress-member/ をこのプログラムに渡すようにします。手順は、手引きの第 2 部にあります。",
    "ml_err_days": "日数は、1 から {max} までの数字で書いてください。",
    # the list
    "mem_help": "会員だけのページを読める人です。名前とメールアドレスはサーバーにあり、サイトのフォルダーと履歴には入りません。",
    "mem_new_help": "会員登録のメールは送りましたが、メールアドレスの確認が、まだ済んでいない人です。1 日たつと消えます。",
    "mem_personal": "個人のサイトには、会員を確かめるサーバーがないので、会員のログインは使えません。",
    "mem_off": "「会員のログイン」のプラグインは、まだ有効化していません。「プラグイン」で有効化して「公開」を押すと、サイトで働きます。",
    "mem_active": "会員", "mem_pending": "承認待ち", "mem_new": "確認待ち", "mem_stopped": "停止中",
    "no_members": "この一覧に、会員はいません。", "mem_add": "会員を追加", "to_members": "‹ 会員",
    "col_member": "名前", "col_mail": "メールアドレス", "col_made": "登録", "col_last": "最後のログイン",
    "mem_approve": "承認する", "mem_stop": "停止する", "mem_restart": "停止をやめる", "mem_refuse": "承認しない", "mem_delete": "完全に削除する",
    "mem_delete_ask": "{n} 人を完全に削除します。元に戻せません。よければ、もう一度「適用」を押してください。",
    "mem_done": "{n} 人を変えました。", "mem_deleted": "{n} 人を削除しました。", "select_members": "会員を選んでください。",
    "mem_mail_failed": "メールを送れませんでした: {why}", "mem_mail_bad": "前のメール: {why}",
    "mem_add_help": "1 行に 1 人ずつ、名前とメールアドレスを「,」で区切って書きます。Excel から 2 つの列を写すこともできます。追加した人は、すぐにログインできます。",
    "mem_lines": "名前とメールアドレス", "mem_hint": "佐藤 太郎, taro@example.com",
    "mem_tell": "登録したことをメールで知らせる(1 回に {n} 人まで)", "mem_do_add": "追加",
    "mem_none": "追加する人を書いてください。", "mem_bad": "名前とメールアドレスを読めない行があります: {line}",
    "mem_too_many": "1 回に追加できるのは、{n} 人までです。", "mem_added": "{n} 人を追加しました。", "mem_there": "もう会員です: {who}",
}

ACTIONS = {"active": [("stopped", "mem_stop"), ("delete", "mem_delete")],
           "pending": [("active", "mem_approve"), ("stopped", "mem_refuse"), ("delete", "mem_delete")],
           "stopped": [("active", "mem_restart"), ("delete", "mem_delete")],
           "new": [("delete", "mem_delete")]}


def is_on(folder: str) -> bool:
    try:
        return members.load(folder).on
    except members.SiteError:
        return False


class MemberScreens:
    """The part of `SiteApp` for the members."""

    def init_members(self):
        self.mlogin = None                 # the settings of 会員のログイン on the screen
        self.mem_table = self.mem_wide = False

    # -- the settings ----------------------------------------------------------------

    async def open_login(self):
        ok, c = await self.work(app.t("p_load"), members.load, self.folder)
        if not ok:
            return
        self.mlogin, self.ml_days = c, str(c.days)
        self.plugin_dirty = self.plugin_warned = False
        self.open_screen("plugins", next(p.title for p in plugins.list_plugins(self.folder) if p.id == "members"),
                         nav=[(app.t("to_plugins"), self.go("plugins"))])
        self.fill_login()
        self.page.update()

    def fill_login(self):
        ft, t, c = app.ft, app.t, self.mlogin
        s = _site.load_settings(self.folder)

        def typed(key):
            async def handler(e):
                v = e.control.value
                if key == "days":
                    self.ml_days = v or ""
                else:
                    setattr(c, key, v if isinstance(v, bool) else v or "")
                self.plugin_dirty, self.plugin_warned = True, False
            return handler

        def text(key, label, **kw):
            return ft.Row([self.field(label, self.ml_days if key == "days" else getattr(c, key), expand=True, on_change=typed(key), **kw)])

        def head(key):
            return ft.Text(t(key), size=13, weight=ft.FontWeight.W_600)

        def quiet(words):
            return ft.Text(words, size=12, color=app.QUIET)

        def copy(label, address):
            return ft.Row([*([ft.Text(label, size=12, width=70)] if label else []), ft.Text(address, size=12, color=app.PAGE_INK, selectable=True),
                           self.small_button(t("copy"), self.later(self.do_copy_shortcode, address))], spacing=10)
        here, back = members.address(s), mailcheck.receiver_address(s)
        links = [copy(t("ml_login"), here)] + ([copy(t("ml_register"), here + "register")] if c.join != "closed" else []) if here \
            else [quiet(t("mc_no_url"))]
        notes = [ft.Text(n, size=12, color=ft.Colors.ORANGE_800, selectable=True) for n in members.notes(self.folder)]
        self.body.controls = [
            ft.Container(height=1), quiet(t("ml_help")), *notes,
            self.white_box([head("ml_join"), ft.RadioGroup(value=c.join, on_change=typed("join"), content=ft.Column(
                [ft.Radio(value=k, label=t("ml_" + k)) for k in members.JOIN], spacing=0)),
                text("join_words", t("ml_join_words"), hint_text=t("ml_join_hint"), multiline=True, min_lines=2, max_lines=6),
                text("notify", t("ml_notify"), hint_text=t("to_hint"))]),
            self.white_box([text("words", t("ml_words")), text("days", t("ml_days", max=members.MAX_DAYS)),
                            text("sender", t("f_from"), hint_text=t("from_hint"))]),
            self.white_box([head("ml_ids"), quiet(t("ml_ids_help")), ft.Checkbox(label="Google", value=c.google, on_change=typed("google")),
                            ft.Checkbox(label="Apple", value=c.apple, on_change=typed("apple")), quiet(t("mc_ids_setup")),
                            copy("", back) if back else quiet(t("mc_no_url"))]),
            self.white_box([head("ml_links"), quiet(t("ml_links_help")), *links, quiet(t("ml_server"))]),
            ft.Row([self.blue_button(t("save_form"), self.do_plugin_save)])]

    async def write_login(self) -> bool:
        days = self.ml_days.strip()
        if not (days.isascii() and days.isdigit() and 1 <= int(days) <= members.MAX_DAYS):
            self.say("", app.t("ml_err_days", max=members.MAX_DAYS))
            return False
        self.mlogin.days = int(days)
        ok, c = await self.work(app.t("p_load"), members.save, self.folder, self.mlogin)
        if ok:
            self.mlogin, self.plugin_dirty, self.plugin_warned = c, False, False
        return ok

    # -- 会員 --------------------------------------------------------------------------

    async def go_members(self, _e=None):
        self.mem_view, self.mem_page = "", 1
        await self.load_members()

    async def load_members(self, _e=None):
        ft, t = app.ft, app.t
        self.mem_picks, self.mem_ask, self.mem_table, self.mem_items = set(), [], False, []
        if app.is_personal_site(self.folder):
            self.open_screen("members", t("m_members"))
            self.set_body(ft.Text(t("mem_personal")))
            return
        self.open_screen("members", t("m_members"), [(t("mem_add"), self.show_add_members), (t("reload"), self.load_members)])
        self.set_body()
        ok, found = await self.work(t("p_members"), members.list_members, self.folder)
        if self.screen == "members" and ok:
            self.mem_items = found
            self.mem_view = self.mem_view or ("pending" if any(m["state"] == "pending" for m in found) else "active")
            self.fill_members()
            self.page.update()

    def fill_members(self):
        ft, t = app.ft, app.t
        counts = {s: sum(1 for m in self.mem_items if m["state"] == s) for s in ACTIONS}
        states = [s for s in ACTIONS if s == "active" or counts[s] or s == self.mem_view]
        views = [self.link(f"{t('mem_' + s)}({counts[s]})", self.later(self.do_mem_view, s), app.PAGE_INK if s == self.mem_view else app.LINK,
                           bold=s == self.mem_view) for s in states]
        shown, page, last = app.list_page([m for m in self.mem_items if m["state"] == self.mem_view], self.mem_page)
        self.mem_page = page
        ids = {m["id"] for m in shown}
        self.mem_picks &= ids
        self.mem_bulk = ft.Dropdown(width=180, height=40, text_size=13, dense=True, value="", on_select=lambda e: None, options=[
            ft.DropdownOption(key="", text=t("bulk")), *[ft.DropdownOption(key=k, text=t(label)) for k, label in ACTIONS[self.mem_view]]])
        bar = [self.mem_bulk, self.small_button(t("apply"), self.do_mem_bulk), ft.Text(t("n_items", n=counts[self.mem_view]), size=13)]
        if last > 1:
            bar += [self.link("‹", self.later(self.do_mem_page, page - 1)), ft.Text(t("page_of", i=page, n=last), size=13),
                    self.link("›", self.later(self.do_mem_page, page + 1))]
        self.mem_table, wide = True, self.room() >= app.INQ_WIDE
        self.mem_wide = wide
        cells = [(260, "mail"), (100, "made"), (130, "last")] if wide else [(230, "mail")]

        async def check_all(e):
            self.mem_picks = set(ids) if e.control.value else set()
            self.fill_members()
            self.page.update()
        rows = [self.cells(ft.Checkbox(value=bool(ids) and self.mem_picks == ids, on_change=check_all), ft.Text(t("col_member"), size=14),
                           [(w, ft.Text(t("col_" + k), size=14)) for w, k in cells], border=ft.Border(bottom=ft.BorderSide(1, app.LINE)))]
        for n, m in enumerate(shown):
            text = {"mail": m["mail"], "made": m["made"][:10], "last": m["last"][:16] or t("none")}
            name = [ft.Text(m["name"], size=14, weight=ft.FontWeight.W_600, color=app.PAGE_INK, selectable=True)]
            if m["sent"] not in ("", "sent"):
                name.append(ft.Text(t("mem_mail_bad", why=m["sent"]), size=12, color=ft.Colors.ORANGE_800))
            rows.append(self.cells(self.mem_box(m["id"]), ft.Column(name, spacing=2),
                                   [(w, ft.Text(text[k], size=13, color=app.PAGE_INK, selectable=k == "mail")) for w, k in cells],
                                   bgcolor=app.STRIPE if n % 2 == 0 else "#ffffff"))
        table = ft.Container(bgcolor="#ffffff", border=ft.Border.all(1, app.LINE), content=ft.Column(rows, spacing=0))
        off = [] if is_on(self.folder) else [ft.Text(t("mem_off"), size=12, color=ft.Colors.ORANGE_800)]
        self.body.controls = [ft.Container(height=1), ft.Text(t("mem_new_help" if self.mem_view == "new" else "mem_help"), size=12, color=app.QUIET), *off,
                              ft.Row(views, spacing=14), ft.Row(bar, spacing=10), table if shown else ft.Text(t("no_members"))]

    def mem_box(self, id: str):
        def changed(e):
            (self.mem_picks.add if e.control.value else self.mem_picks.discard)(id)
        return app.ft.Checkbox(value=id in self.mem_picks, on_change=changed)

    async def do_mem_view(self, state: str):
        self.mem_view, self.mem_page, self.mem_picks, self.mem_ask = state, 1, set(), []
        self.say("")
        self.fill_members()
        self.page.update()

    async def do_mem_page(self, n: int):
        self.mem_page = n
        self.fill_members()
        self.page.update()

    async def do_mem_bulk(self, _e=None):
        t = app.t
        action, ids = self.mem_bulk.value or "", sorted(self.mem_picks)
        if not action or not ids:
            self.say("", t("select_members" if action else "select_action"))
            return
        if action == "delete" and self.mem_ask != ids:
            self.mem_ask = ids
            self.say(t("mem_delete_ask", n=len(ids)))
            return
        self.mem_ask = []
        if action == "delete":
            ok, n = await self.work(t("p_member"), members.delete_members, self.folder, ids)
            failed = ""
        else:
            ok, r = await self.work(t("p_member"), members.set_members, self.folder, ids, action)
            n, failed = (r["done"], r["failed"]) if ok else (0, "")
        if not ok:
            return
        await self.load_members()
        if not self.error.value:
            self.say(t("mem_deleted" if action == "delete" else "mem_done", n=n), t("mem_mail_failed", why=failed) if failed else "")

    async def show_add_members(self, _e=None):
        ft, t = app.ft, app.t
        self.mem_table = False
        self.say("")
        self.open_screen("members", t("mem_add"), nav=[(t("to_members"), self.go("members"))])
        self.mem_lines = self.field(t("mem_lines"), "", expand=True, multiline=True, min_lines=8, max_lines=18, hint_text=t("mem_hint"))
        self.mem_tell = ft.Checkbox(label=t("mem_tell", n=members.MAX_ADD_MAIL), value=False)
        self.set_body(ft.Text(t("mem_add_help"), size=12, color=app.QUIET), self.white_box([ft.Row([self.mem_lines]), self.mem_tell]),
                      ft.Row([self.blue_button(t("mem_do_add"), self.do_add_members)]))

    async def do_add_members(self, _e=None):
        t, mail = app.t, bool(self.mem_tell.value)
        people, bad = members.read_people(self.mem_lines.value)
        most = members.MAX_ADD_MAIL if mail else members.MAX_ADD
        if bad or not people or len(people) > most:
            self.say("", t("mem_bad", line=bad[0][:60]) if bad else t("mem_too_many", n=most) if people else t("mem_none"))
            return
        ok, r = await self.work(t("p_member"), members.add_members, self.folder, people, mail)
        if not ok:
            return
        self.mem_view, self.mem_page = "active", 1
        await self.load_members()
        if not self.error.value:
            there = r["there"]
            words = t("mem_added", n=r["added"]) + (" " + t("mem_there", who="、".join(there[:5]) + ("…" if there[5:] else "")) if there else "")
            self.say(words, t("mem_mail_failed", why=r["failed"]) if r["failed"] else "")
