"""The screens of the plugins in the site app: インストール済みプラグイン (the list, as in WordPress) and
the settings of メールアドレスの本人確認. Those of 会員のログイン are in `_memberapp`,
those of チャットへの通知 in `_chatapp`, those of ショップ in `_shopapp`, and the short ones in `_simpleapp`."""

from __future__ import annotations

from . import _forms as forms
from . import _mailcheck as mailcheck
from . import _plugins as plugins
from . import _siteapp as app
from . import site as _site

T = {
    "m_plugins": "プラグイン", "m_installed": "インストール済みプラグイン",
    "plugins_help": "OfficePress に入っているプラグインです。有効化すると、次に「公開」を押したときからサイトで働きます。",
    "plugins_help_press": "aiseed press Personal に入っているプラグインです。有効化すると、次に「公開」を押したときからサイトで働きます。",
    "deactivate": "無効化", "plugin_settings": "設定", "plugin_on": "有効", "to_plugins": "‹ プラグイン",
    "plugin_activated": "「{name}」を有効化しました。「公開」を押すと、サイトで働きます。",
    "plugin_deactivated": "「{name}」を無効化しました。「公開」を押すと、サイトで止まります。",
    "plugin_unsaved": "プラグインの設定の変更を、まだ保存していません。「保存」を押してください。もう一度押すと、変更を捨てて移ります。",
    "plugin_saved": "設定を保存しました。「公開」を押すと、サイトで働きます。",
    "plugin_saved_off": "設定を保存しました。プラグインは、まだ有効化していません。",
    # メールアドレスの本人確認
    "mc_help": "フォームを送った人に、確認のメールを送ります。その人がメールのアドレスを開いて「確認する」を押すと、メッセージが「受信トレイ」に入り、"
               "フォームのメールを送ります。それまでは「確認待ち」に入り、{days} 日たつと消えます。",
    "mc_forms": "確認するフォーム", "mc_no_forms": "コンタクトフォームはまだありません。",
    "mc_no_address": "{name}(メールアドレスの項目が無いので、確認しません)",
    "mc_hours": "確認のアドレスを使える時間(1 から {max})", "mc_words": "フォームを送った人に出す案内",
    "mc_mail": "確認のメール", "mc_tags": "[ ] で囲んだ名前の所に、次の内容が入ります。フォームに書かれた内容は入れられません。",
    "mc_ids": "Google と Apple での確認",
    "mc_ids_help": "選ぶと、フォームを送った後の画面にボタンが出ます。アカウントのメールアドレスが、フォームに書いたアドレスと同じときに、確認が済みます。"
                   "メールでの確認も使えます。",
    "mc_ids_setup": "使うには、Google と Apple にサイトを登録し、受け取った ID をサーバーのファイル ~/.config/officepress/外部のID.toml に書きます。"
                    "登録するときに、戻り先のアドレスとして次を写します。",
    "mc_no_url": "サイト.toml の「URL」を書くと、ここに戻り先のアドレスが出ます。",
    "mc_err_hours": "時間は、1 から {max} までの数字で書いてください。",
}


class PluginScreens:
    """The part of `SiteApp` for the plugins."""

    def init_plugins(self):
        self.mcheck = None                 # the settings of メールアドレスの本人確認 on the screen
        self.plugin_dirty = self.plugin_warned = False

    def leave_plugin(self):
        self.mcheck = self.mlogin = self.chat = self.simple = self.shop_c = None
        self.plugin_dirty = self.plugin_warned = False

    async def go_plugins(self, _e=None):
        def load():
            found = plugins.list_plugins(self.folder)
            return found, {p.id: plugins._module(p.id).notes(self.folder) for p in found if p.on}
        ok, r = await self.work(app.t("p_load"), load)
        if not ok:
            return
        ft, t = app.ft, app.t
        self.leave_plugin()
        self.open_screen("plugins", t("m_plugins"))
        cards = []
        for p in r[0]:
            acts = [self.link(t("deactivate" if p.on else "activate"), self.later(self.do_plugin, p.id, p.title, not p.on)),
                    self.link(t("plugin_settings"), self.later(self.open_plugin, p.id))]
            lines = [ft.Text(p.title, size=14, weight=ft.FontWeight.W_600, color=app.PAGE_INK)]
            if p.on:
                lines[0] = ft.Row([lines[0], ft.Text(t("plugin_on"), size=12, color=ft.Colors.GREEN_800)], spacing=10)
            lines += [ft.Text(p.about, size=13)] + [ft.Text(n, size=12, color=ft.Colors.ORANGE_800) for n in r[1].get(p.id, [])]
            cards.append(self.white_box([*lines, ft.Row(acts, spacing=12)]))
        self.set_body(ft.Text(t("plugins_help"), size=12, color=app.QUIET), *cards)

    async def do_plugin(self, id: str, title: str, on: bool):
        ok, _r = await self.work(app.t("p_load"), plugins.set_plugin, self.folder, id, on)
        if ok:
            await self.go_plugins()
            self.say(app.t("plugin_activated" if on else "plugin_deactivated", name=title))

    # -- メールアドレスの本人確認 --------------------------------------------------------

    async def open_plugin(self, id: str):
        if id == "members":
            await self.open_login()
            return
        if id == "shop":
            await self.open_shop()
            return
        if id == "chat":
            await self.open_chat()
            return
        if id != "mail-check":
            await self.open_simple(id)
            return
        ok, r = await self.work(app.t("p_load"), lambda: (mailcheck.load(self.folder), forms.list_forms(self.folder, [])))
        if not ok:
            return
        self.mcheck, self.mc_all = r
        self.mc_hours = str(self.mcheck.hours)
        self.plugin_dirty = self.plugin_warned = False
        self.open_screen("plugins", next(p.title for p in plugins.list_plugins(self.folder) if p.id == id), nav=[(app.t("to_plugins"), self.go("plugins"))])
        self.fill_plugin()
        self.page.update()

    def fill_plugin(self):
        ft, t, c = app.ft, app.t, self.mcheck
        s = _site.load_settings(self.folder)

        def typed(key):
            async def handler(e):
                v = e.control.value
                if key == "hours":
                    self.mc_hours = v or ""
                else:
                    setattr(c, key, v if isinstance(v, bool) else v or "")
                self.plugin_dirty, self.plugin_warned = True, False
            return handler

        def pick(id):
            async def handler(e):
                c.skip = [x for x in c.skip if x != id] + ([] if e.control.value else [id])
                self.plugin_dirty, self.plugin_warned = True, False
            return handler

        def text(key, label, **kw):
            return ft.Row([self.field(label, self.mc_hours if key == "hours" else getattr(c, key), expand=True, on_change=typed(key), **kw)])

        def head(key):
            return ft.Text(t(key), size=13, weight=ft.FontWeight.W_600)

        def quiet(words):
            return ft.Text(words, size=12, color=app.QUIET)
        boxes = [ft.Checkbox(label=f.title, value=f.id not in c.skip, on_change=pick(f.id)) if mailcheck.has_address(f)
                 else quiet(t("mc_no_address", name=f.title)) for f in self.mc_all]
        back = mailcheck.receiver_address(s)
        place = [ft.Row([ft.Text(back, size=12, color=app.PAGE_INK, selectable=True),
                         self.small_button(t("copy"), self.later(self.do_copy_shortcode, back))], spacing=10)] if back else [quiet(t("mc_no_url"))]
        notes = [ft.Text(n, size=12, color=ft.Colors.ORANGE_800, selectable=True) for n in mailcheck.notes(self.folder)]
        self.body.controls = [
            ft.Container(height=1), quiet(t("mc_help", days=mailcheck.KEEP_DAYS)), *notes,
            self.white_box([head("mc_forms"), *(boxes or [quiet(t("mc_no_forms"))])]),
            self.white_box([text("words", t("mc_words"), multiline=True, min_lines=2, max_lines=4),
                            text("hours", t("mc_hours", max=mailcheck.MAX_HOURS))]),
            self.white_box([head("mc_mail"), quiet(t("mc_tags")), ft.Text(" ".join(f"[{n}]" for n in mailcheck.TAGS), size=12, selectable=True),
                            text("sender", t("f_from"), hint_text=t("from_hint")), text("subject", t("f_subject")),
                            text("body", t("f_body"), multiline=True, min_lines=8, max_lines=18)]),
            self.white_box([head("mc_ids"), quiet(t("mc_ids_help")), ft.Checkbox(label="Google", value=c.google, on_change=typed("google")),
                            ft.Checkbox(label="Apple", value=c.apple, on_change=typed("apple")), quiet(t("mc_ids_setup")), *place]),
            ft.Row([self.blue_button(t("save_form"), self.do_plugin_save)])]

    def stay_for_plugin(self) -> bool:
        """True the first time the writer leaves the settings with changes that are not saved."""
        if not self.plugin_dirty or self.plugin_warned:
            return False
        self.plugin_warned = True
        self.say("", app.t("plugin_unsaved"))
        return True

    async def write_plugin(self) -> bool:
        if self.mlogin is not None:
            return await self.write_login()
        if self.chat is not None:
            return await self.write_chat()
        if self.simple is not None:
            return await self.write_simple()
        if self.shop_c is not None:
            return await self.write_shop()
        hours = self.mc_hours.strip()
        if not (hours.isascii() and hours.isdigit() and 1 <= int(hours) <= mailcheck.MAX_HOURS):
            self.say("", app.t("mc_err_hours", max=mailcheck.MAX_HOURS))
            return False
        self.mcheck.hours = int(hours)
        ok, c = await self.work(app.t("p_load"), mailcheck.save, self.folder, self.mcheck)
        if ok:
            self.mcheck, self.plugin_dirty, self.plugin_warned = c, False, False
        return ok

    async def keep_plugin(self) -> bool:
        """Before the site is saved or published from the bar: writes the settings if they were changed."""
        return not self.plugin_dirty or await self.write_plugin()

    async def do_plugin_save(self, _e=None):
        if await self.write_plugin():
            (self.fill_login if self.mlogin is not None else self.fill_chat if self.chat is not None
             else self.fill_simple if self.simple is not None else self.fill_shop if self.shop_c is not None else self.fill_plugin)()
            self.say(app.t("plugin_saved" if (self.mlogin or self.chat or self.simple or self.shop_c or self.mcheck).on else "plugin_saved_off"))
