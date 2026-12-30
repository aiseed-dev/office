"""ダッシュボード > 更新: the version in use, and the button that looks for a newer one."""

from __future__ import annotations

import asyncio
import webbrowser

from . import __version__
from . import _edition as edition
from . import _siteapp as app
from . import _updates as updates
from .site import SiteError

# The words of the button and of the answers are those of aiseed office
T = {
    "m_updates": "更新",
    "up_now": "お使いの版は OfficePress {version} です。",
    "up_now_press": "お使いの版は aiseed press Personal {version} です。",
    "up_help_press": "新しい版は、Microsoft Store が入れます。",
    "up_help": "「更新を確認」を押したときだけ、GitHub につないで調べます。サイトとこの PC の情報は送りません。",
    "up_check": "更新を確認", "up_checking": "確認しています…", "up_latest": "最新の版です。",
    "up_new": "新しい版 {version} があります。",
    "up_new_command": "新しい版 {version} があります。次のコマンドで更新できます。",
    "up_page": "ダウンロードのページを開く", "up_copy": "コピー",
    "up_failed": "更新を確認できませんでした。ネットワークの接続を確かめてください。",
}


class UpdateScreens:
    """The part of `SiteApp` for the updates of the app."""

    async def go_updates(self, _e=None):
        self.up_busy = False
        self.open_screen("updates", app.t("m_updates"))
        self.fill_updates([])

    def fill_updates(self, answer: list):
        ft, t = app.ft, app.t
        self.set_body(self.white_box([
            ft.Text(t("up_now", version=__version__), size=13),
            *([] if edition.press() else [ft.Row([self.blue_button(t("up_check"), self.do_check_updates)])]),
            *answer,
            ft.Text(t("up_help"), size=12, color=app.QUIET)]))

    async def do_check_updates(self, _e=None):
        ft, t = app.ft, app.t
        if self.up_busy:
            return
        self.up_busy = True
        self.say("")
        self.fill_updates([ft.Text(t("up_checking"), size=13)])
        try:
            new = await asyncio.to_thread(updates.check)
        except SiteError:
            answer = [ft.Text(t("up_failed"), size=13, color=app.TRASH_INK)]
        else:
            answer = self.update_answer(new)
        self.up_busy = False
        if self.screen == "updates":        # the writer may have gone to another screen
            self.fill_updates(answer)

    def update_answer(self, new) -> list:
        ft, t = app.ft, app.t
        if new is None:
            return [ft.Text(t("up_latest"), size=13)]

        async def copy(_e=None):
            self.say(t("copied") if app.copy_text(new.command) else t("copy_failed"))

        async def open_page(_e=None):
            webbrowser.open(new.page)
        if new.command:
            return [ft.Text(t("up_new_command", version=new.version), size=13),
                    ft.Row([ft.Text(new.command, size=13, selectable=True),
                            self.small_button(t("up_copy"), copy)], spacing=10)]
        return [ft.Text(t("up_new", version=new.version), size=13),
                ft.Row([self.small_button(t("up_page"), open_page)])]
