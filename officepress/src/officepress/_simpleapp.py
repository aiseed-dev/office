"""The settings of the plugins that have a few fields only: 目次, 関連記事 and Google アナリティクス."""

from __future__ import annotations

from . import _plugins as plugins
from . import _related as related
from . import _siteapp as app
from . import _toc as toc

T = {
    "sp_toc_help": "見出しの多いページで、見出しへのリンクの一覧を、本文の最初の見出しの前に出します。"
                   "ページごとに変えるときは、ファイルの先頭に toc: true か toc: false と書きます。",
    "sp_toc_least": "目次を出す見出しの数(1 から {max}。これより少ないページには出しません)",
    "sp_toc_articles": "投稿に出す", "sp_toc_pages": "固定ページに出す",
    "sp_related_help": "同じタグやカテゴリーの投稿を、投稿の後に並べます。同じタグが多い投稿を先にします。",
    "sp_related_count": "並べる数(1 から {max})",
    "sp_analytics_help": "サイトを見た人の数や、見られたページを、Google アナリティクスで調べられるようにします。"
                         "結果は、Google アナリティクスの画面で見ます。",
    "sp_analytics_id": "測定 ID", "sp_analytics_hint": "G-XXXXXXXXXX",
    "sp_analytics_where": "測定 ID は、Google アナリティクスの「管理」→「データ ストリーム」で、サイトを選ぶと出ます。",
    "sp_analytics_privacy": "有効化して公開すると、見た人のブラウザーが Google に接続し、アクセスの情報を送ります。"
                            "Google アナリティクスの利用規約に従い、使っていることをプライバシーポリシーのページに書いてください。"
                            "プレビューと、会員だけのページでは送りません。",
    "sp_err_number": "数は、1 から {max} までの数字で書いてください。",
}

# plugin -> its rows: (kind, the name in the settings, the words of the label)
FIELDS = {
    "toc": [("number", "least", "sp_toc_least"), ("check", "articles", "sp_toc_articles"), ("check", "pages", "sp_toc_pages")],
    "related": [("number", "count", "sp_related_count")],
    "analytics": [("text", "id", "sp_analytics_id"), ("words", "", "sp_analytics_where"), ("words", "", "sp_analytics_privacy")],
}
MAX = {"toc": toc.MAX, "related": related.MAX, "analytics": 0}


class SimpleScreens:
    """The part of `SiteApp` for these plugins."""

    def init_simple(self):
        self.simple = None                 # the settings on the screen
        self.simple_id = ""
        self.simple_typed: dict = {}       # the numbers as they are typed

    async def open_simple(self, id: str):
        ok, c = await self.work(app.t("p_load"), plugins._module(id).load, self.folder)
        if not ok:
            return
        self.simple, self.simple_id = c, id
        self.simple_typed = {name: str(getattr(c, name)) for kind, name, _l in FIELDS[id] if kind == "number"}
        self.plugin_dirty = self.plugin_warned = False
        self.open_screen("plugins", next(p.title for p in plugins.list_plugins(self.folder) if p.id == id),
                         nav=[(app.t("to_plugins"), self.go("plugins"))])
        self.fill_simple()
        self.page.update()

    def fill_simple(self):
        ft, t, c, id = app.ft, app.t, self.simple, self.simple_id

        def changed(kind, name):
            async def handler(e):
                if kind == "number":
                    self.simple_typed[name] = e.control.value or ""
                else:
                    setattr(c, name, bool(e.control.value) if kind == "check" else e.control.value or "")
                self.plugin_dirty, self.plugin_warned = True, False
            return handler
        rows = []
        for kind, name, label in FIELDS[id]:
            words = t(label, max=MAX[id])
            if kind == "words":
                rows.append(ft.Text(words, size=12, color=app.QUIET))
            elif kind == "check":
                rows.append(ft.Checkbox(label=words, value=getattr(c, name), on_change=changed(kind, name)))
            else:
                value = self.simple_typed[name] if kind == "number" else getattr(c, name)
                rows.append(ft.Row([self.field(words, value, expand=True, on_change=changed(kind, name),
                                               **({"hint_text": t("sp_analytics_hint")} if kind == "text" else {}))]))
        self.body.controls = [ft.Container(height=1), ft.Text(t(f"sp_{id}_help"), size=12, color=app.QUIET),
                              self.white_box(rows), ft.Row([self.blue_button(t("save_form"), self.do_plugin_save)])]

    async def write_simple(self) -> bool:
        most = MAX[self.simple_id]
        for name, typed in self.simple_typed.items():
            typed = typed.strip()
            if not (typed.isascii() and typed.isdigit() and 1 <= int(typed) <= most):
                self.say("", app.t("sp_err_number", max=most))
                return False
            setattr(self.simple, name, int(typed))
        ok, c = await self.work(app.t("p_load"), plugins._module(self.simple_id).save, self.folder, self.simple)
        if ok:
            self.simple, self.plugin_dirty, self.plugin_warned = c, False, False
        return ok
