"""The settings of the plugin チャットへの通知 in the site app."""

from __future__ import annotations

from . import _chat as chat
from . import _forms as forms
from . import _plugins as plugins
from . import _shop as shop
from . import _siteapp as app

T = {
    "ch_help": "フォームにメッセージが届くと、フォームの名前と届いた日時をチャットに送ります。氏名、メールアドレス、本文は送りません。内容は「受信メッセージ」にあります。",
    "ch_name": "通知先の名前", "ch_hint": "例: 営業のチャット", "ch_forms": "通知するフォーム", "ch_no_forms": "コンタクトフォームはまだありません。",
    "ch_add": "通知先を追加", "ch_remove": "この通知先を外す", "ch_none": "通知先はまだありません。",
    "ch_server": "チャットのアドレスとトークンは、ここには書きません。サーバーのファイル ~/.config/officepress/チャット.toml に、同じ名前で書きます。"
                 "使えるのは、{kinds} と、自社のプログラム(Webhook)です。書き方は、手引きの第 2 部にあります。",
}


class ChatScreens:
    """The part of `SiteApp` for the chats."""

    def init_chat(self):
        self.chat = None                   # the settings on the screen

    async def open_chat(self):
        ok, r = await self.work(app.t("p_load"), lambda: (chat.load(self.folder), forms.list_forms(self.folder, [])))
        if not ok:
            return
        self.chat, self.ch_forms = r
        self.plugin_dirty = self.plugin_warned = False
        self.open_screen("plugins", next(p.title for p in plugins.list_plugins(self.folder) if p.id == "chat"),
                         nav=[(app.t("to_plugins"), self.go("plugins"))])
        self.fill_chat()
        self.page.update()

    def fill_chat(self):
        ft, t, c = app.ft, app.t, self.chat

        def changed():
            self.plugin_dirty, self.plugin_warned = True, False

        def quiet(words):
            return ft.Text(words, size=12, color=app.QUIET)

        def name(r):
            async def handler(e):
                r.name = e.control.value or ""
                changed()
            return handler

        def pick(r, id):
            async def handler(e):
                r.skip = [x for x in r.skip if x != id] + ([] if e.control.value else [id])
                changed()
            return handler

        def remove(r):
            async def handler(_e=None):
                c.rooms = [x for x in c.rooms if x is not r]
                changed()
                self.fill_chat()
                self.page.update()
            return handler

        async def add(_e=None):
            c.rooms.append(chat.Room())
            changed()
            self.fill_chat()
            self.page.update()
        rooms = [self.white_box([
            ft.Row([self.field(t("ch_name"), r.name, expand=True, hint_text=t("ch_hint"), on_change=name(r)), self.link(t("ch_remove"), remove(r))],
                   spacing=12),
            ft.Text(t("ch_forms"), size=13, weight=ft.FontWeight.W_600),
            *([ft.Checkbox(label=t("m_orders"), value=chat.ORDERS not in r.skip, on_change=pick(r, chat.ORDERS))] if shop.is_on(self.folder) else []),
            *([ft.Checkbox(label=f.title, value=f.id not in r.skip, on_change=pick(r, f.id)) for f in self.ch_forms] or [quiet(t("ch_no_forms"))])])
            for r in c.rooms]
        self.body.controls = [
            ft.Container(height=1), quiet(t("ch_help")), quiet(t("ch_server", kinds="、".join(k for k in chat.KINDS if k != "Webhook"))),
            *(rooms or [quiet(t("ch_none"))]), ft.Row([self.small_button(t("ch_add"), add)]),
            ft.Row([self.blue_button(t("save_form"), self.do_plugin_save)])]

    async def write_chat(self) -> bool:
        ok, c = await self.work(app.t("p_load"), chat.save, self.folder, self.chat)
        if ok:
            self.chat, self.plugin_dirty, self.plugin_warned = c, False, False
        return ok
