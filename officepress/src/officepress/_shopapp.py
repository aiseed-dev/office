"""The screens of the plugin ショップ in the site app: its settings, 商品 (the list, a new product, and
商品データ in the panel of the editor) and 注文."""

from __future__ import annotations

import datetime as _dt

from . import _orders as orders
from . import _plugins as plugins
from . import _shop as shop
from . import _siteapp as app
from . import site as _site

T = {
    "m_products": "商品", "m_all_products": "すべての商品", "m_add_product": "新商品を追加", "m_orders": "注文",
    "to_products": "‹ すべての商品", "panel_product": "商品", "to_orders": "‹ 注文",
    "p_orders": "注文を読み込んでいます…", "p_order": "注文を変えています…", "p_stock": "在庫数を読み込んでいます…",
    # the settings
    "sh_help": "有効化すると、「商品」と「注文」の画面が左のメニューに出ます。注文は、自社のサーバーが受け取ります。支払いは銀行振込です。",
    "sh_personal": "個人のサイトでは、商品の一覧と価格だけを公開します。注文は受け取れません。",
    "sh_pay": "支払い", "sh_bank": "振込先", "sh_bank_hint": "銀行名、支店名、口座の種類、口座番号、口座名義",
    "sh_bank_help": "振込先は、注文した人の画面とメールにだけ出します。",
    "sh_pay_days": "支払いの期限(注文の日から何日以内。1 から {max})", "sh_extra": "商品代金と送料のほかに、お客様が負担するお金",
    "sh_tax": "合計に、消費税の内訳を出す", "sh_ship": "配送", "sh_fee": "定額送料(円。0 は送料無料)", "sh_free": "送料無料になる商品の合計(円。0 は使わない)",
    "sh_ship_days": "発送までの日数(入金を確かめた後、何日以内。1 から {max})",
    "sh_law": "特定商取引法に基づく表記", "sh_law_help": "この内容から、「特定商取引法に基づく表記」のページと、「注文内容の最終確認」の画面を作ります。内容が正しいかは、お店で確かめてください。",
    "sh_seller": "販売業者", "sh_manager": "運営責任者", "sh_address": "所在地", "sh_phone": "電話番号", "sh_mail": "お客様が問い合わせるメールアドレス",
    "sh_returns": "返品とキャンセル", "sh_returns_hint": "受けられるか、いつまでか、送料をだれが払うか", "sh_other": "その他の条件",
    "sh_told": "お知らせ", "sh_notify": "新しい注文を知らせる宛先",
    "sh_links": "サイトからのリンク", "sh_links_help": "「外観」の「メニュー」の「カスタムリンク」に入れると、サイトのメニューから開けます。",
    "sh_cart": "お買い物カゴ", "sh_list": "商品一覧",
    "sh_server": "サーバーで、officepress receive を動かし、Web サーバーが /officepress-shop/ をこのプログラムに渡すようにします。手順は、手引きの第 2 部にあります。",
    "sh_err_number": "「{name}」は、{least} から {most} までの数字で書いてください。",
    # 商品
    "pr_help": "価格と SKU は商品のファイルにあり、「公開」を押すとサイトに出ます。在庫数はサーバーにあり、変えるとすぐに働きます。",
    "pr_off": "「ショップ」のプラグインは、まだ有効化していません。", "no_products": "商品はまだありません。",
    "col_product": "名前", "col_sku": "SKU", "col_stock": "在庫", "col_price": "価格", "pr_stock": "在庫数を変える", "pr_stock_of": "「{name}」の在庫数", "pr_not_kept": "管理しない",
    "pr_none_left": "在庫切れ", "pr_stock_ok": "「{name}」の在庫数を {n} にしました。", "pr_stock_err": "在庫数は、0 以上の数字で書いてください。",
    "pr_name": "商品名", "pr_price": "標準価格(円、税込)", "pr_sku": "SKU(空のときは、自動で付けます)", "pr_manage": "この商品の在庫数を追跡",
    "pr_new_help": "下書きとして作ります。説明と画像を書いてから、公開してください。",
    # 商品データ
    "pd_head": "商品データ", "pd_regular": "標準価格(円、税込)", "pd_sale": "セール価格(円、税込)", "pd_sku": "SKU", "pd_tax": "消費税", "pd_tax10": "10%", "pd_tax8": "8%(軽減税率)",
    "pd_free": "この商品には、送料がかからない", "pd_stock_help": "在庫数は、「商品」の一覧で入れます。", "pd_image_help": "一番上に出る画像です。商品の一覧と、SNS でも使います。",
    # 注文
    "or_help": "氏名と住所はサーバーにあり、サイトのフォルダーと履歴には入りません。",
    "or_personal": "個人のサイトには、注文を受け取るサーバーがありません。", "no_orders": "この一覧に、注文はありません。",
    "or_all": "すべて", "col_order": "注文", "col_order_date": "日付", "col_order_state": "ステータス", "col_order_total": "合計",
    "or_late": "支払いの期限({day})を過ぎています", "or_mail_bad": "送れなかったメールがあります",
    "or_title": "注文 {id}", "or_items": "商品", "or_who": "注文した人とお届け先", "or_pay": "支払いと発送", "or_log": "注文メモと履歴",
    "or_name": "名前", "or_mail": "メールアドレス", "or_phone": "電話番号", "or_address": "お届け先住所", "or_memo": "お客様の注文メモ", "or_due": "支払いの期限", "or_paid": "入金日",
    "or_sent": "発送日", "or_history": "履歴", "or_mails": "メール", "or_subtotal": "小計", "or_shipping": "送料", "or_total": "合計(税込)", "or_no_fee": "無料",
    "or_tax": "うち {rate}% 対象 {amount}(消費税 {tax})", "or_change": "注文ステータスを変える", "or_to": "新しいステータス",
    "or_paid_on": "入金日(例: {day})", "or_paid_help": "通帳などで、{total}の入金を確かめてから変えてください。",
    "or_restock": "商品を在庫に戻す", "or_tell": "お客様にメールで知らせる", "or_note": "メールに書き足す文(任意)", "or_note_refund": "返金の方法(例: いつ、どの口座に返すか)",
    "or_refund_help": "返金そのものは、銀行で行ってください。", "or_do": "変える", "or_done": "注文 {id} を「{state}」にしました。",
    "or_mail_failed": "メールを送れませんでした: {why}", "or_resend": "今のステータスのメールをもう一度送る", "or_resent": "メールを送りました。",
    "or_delete": "完全に削除する", "or_delete_ask": "注文 {id} を完全に削除します。元に戻せません。よければ、もう一度押してください。", "or_deleted": "注文 {id} を削除しました。",
}
MAILS = {"notice": "お店へのお知らせ", "on-hold": "注文の受け付け", "processing": "入金と承諾", "completed": "発送", "cancelled": "キャンセル", "refunded": "返金"}
LABELS = {"pay_days": "支払いの期限", "ship_days": "発送までの日数", "fee": "定額送料", "free_from": "送料無料になる商品の合計"}


def ours(folder: str, articles: list, products: bool = False) -> list:
    """The articles that are not products, or those that are. Without the plugin there are no products."""
    on = shop.is_on(folder)
    return [a for a in articles if (on and shop.is_product(a.path)) == products]


def late(o: dict, today: str) -> bool:
    return o["state"] == "on-hold" and o["due"] < today


class ShopScreens:
    """The part of `SiteApp` for the shop."""

    def init_shop(self):
        self.shop_c = None                 # the settings on the screen
        self.shop_typed: dict = {}         # the numbers as they are typed
        self.selling = False               # the list and the editor are for products
        self.stock: dict | None = None     # {sku: number} of the server, None: not known
        self.stock_row = ""                # the product whose number is being changed (its SKU)
        self.or_table = self.or_wide = False
        self.or_items: list = []
        self.or_view, self.or_page, self.or_ask = "", 1, 0

    # -- the settings ----------------------------------------------------------------

    async def open_shop(self):
        ok, c = await self.work(app.t("p_load"), shop.load, self.folder)
        if not ok:
            return
        self.shop_c = c
        self.shop_typed = {n: "" if getattr(c, n) is None else str(getattr(c, n)) for n in shop._LIMITS}
        self.plugin_dirty = self.plugin_warned = False
        self.open_screen("plugins", next(p.title for p in plugins.list_plugins(self.folder) if p.id == "shop"),
                         nav=[(app.t("to_plugins"), self.go("plugins"))])
        self.fill_shop()
        self.page.update()

    def fill_shop(self):
        ft, t, c = app.ft, app.t, self.shop_c
        s = _site.load_settings(self.folder)

        def typed(key):
            async def handler(e):
                v = e.control.value
                if key in self.shop_typed:
                    self.shop_typed[key] = v or ""
                else:
                    setattr(c, key, v if isinstance(v, bool) else v or "")
                self.plugin_dirty, self.plugin_warned = True, False
            return handler

        def text(key, label, lines=1, **kw):
            more = {"multiline": True, "min_lines": lines, "max_lines": 8} if lines > 1 else {}
            return ft.Row([self.field(label, self.shop_typed.get(key, getattr(c, key)), expand=True, on_change=typed(key), **more, **kw)])

        def head(key):
            return ft.Text(t(key), size=13, weight=ft.FontWeight.W_600)

        def quiet(words):
            return ft.Text(words, size=12, color=app.QUIET)

        def copy(label, address):
            return ft.Row([ft.Text(label, size=12, width=170), ft.Text(address, size=12, color=app.PAGE_INK, selectable=True),
                           self.small_button(t("copy"), self.later(self.do_copy_shortcode, address))], spacing=10)
        if app.is_personal_site(self.folder):
            self.body.controls = [ft.Container(height=1), quiet(t("sh_personal")), *[quiet(n) for n in shop.notes(self.folder)[1:]]]
            return
        here = shop.address(s)
        links = [copy(t("sh_list"), shop.LIST_URL), copy(t("sh_cart"), here), copy(t("sh_law"), shop.LAW_URL)] if here else [quiet(t("mc_no_url"))]
        notes = [ft.Text(n, size=12, color=ft.Colors.ORANGE_800, selectable=True) for n in shop.notes(self.folder)]
        self.body.controls = [
            ft.Container(height=1), quiet(t("sh_help")), *notes,
            self.white_box([head("sh_pay"), text("bank", t("sh_bank"), 3, hint_text=t("sh_bank_hint")), quiet(t("sh_bank_help")),
                            text("pay_days", t("sh_pay_days", max=shop.MAX_DAYS)), text("extra", t("sh_extra")),
                            ft.Checkbox(label=t("sh_tax"), value=c.tax, on_change=typed("tax"))]),
            self.white_box([head("sh_ship"), text("fee", t("sh_fee")), text("free_from", t("sh_free")), text("ship_days", t("sh_ship_days", max=shop.MAX_DAYS))]),
            self.white_box([head("sh_law"), quiet(t("sh_law_help")), *[text(k, t("sh_" + k)) for k in ("seller", "manager", "address", "phone", "mail")],
                            text("returns", t("sh_returns"), 3, hint_text=t("sh_returns_hint")), text("other", t("sh_other"), 2)]),
            self.white_box([head("sh_told"), text("notify", t("sh_notify"), hint_text=t("to_hint")), text("sender", t("f_from"), hint_text=t("from_hint"))]),
            self.white_box([head("sh_links"), quiet(t("sh_links_help")), *links, quiet(t("sh_server"))]),
            ft.Row([self.blue_button(t("save_form"), self.do_plugin_save)])]

    async def write_shop(self) -> bool:
        for name, typed in self.shop_typed.items():
            least, most = shop._LIMITS[name]
            typed = typed.strip().replace(",", "")
            if not typed:
                setattr(self.shop_c, name, 0 if name == "free_from" else None)
            elif typed.isascii() and typed.isdigit() and least <= int(typed) <= most:
                setattr(self.shop_c, name, int(typed))
            else:
                self.say("", app.t("sh_err_number", name=LABELS[name], least=least, most=f"{most:,}"))
                return False
        ok, c = await self.work(app.t("p_load"), shop.save, self.folder, self.shop_c)
        if ok:
            self.shop_c, self.plugin_dirty, self.plugin_warned = c, False, False
        return ok

    # -- 商品 --------------------------------------------------------------------------

    async def go_products(self, _e=None):
        self.selling, self.pages, self.stock_row = True, True, ""
        self.reset_filter()
        await self.load_stock()

    async def load_stock(self, _e=None):
        """The list at once, and the numbers when the server has answered."""
        self.show_products()
        if app.is_personal_site(self.folder) or not any(p.manage_stock for _a, p in self.products):
            return
        ok, found = await self.work(app.t("p_stock"), orders.list_stock, self.folder)
        self.stock = found if ok else None
        if self.screen == "products":
            self.fill_products()
            self.page.update()

    def show_products(self):
        ft, t = app.ft, app.t
        self.current, self.fields = None, {}
        self.open_screen("products", t("m_products"), [(t("m_add_product"), self.go("new_product")), (t("reload"), self.load_stock)])
        self.say("")
        try:
            self.products = shop.list_products(self.folder)
        except app.SiteError as e:
            self.products = []
            self.say("", t("e_prefix") + app.ja(e))
        self.body.scroll = ft.ScrollMode.AUTO
        self.fill_products()
        self.page.update()

    def fill_products(self):
        ft, t = app.ft, app.t
        shown, page, last = app.list_page(self.products, self.page_no)
        self.page_no = page
        wide = self.room() >= app.INQ_WIDE
        cols = [(110, "sku"), (90, "stock"), (110, "price")] if wide else [(80, "stock"), (90, "price")]
        rows = [self.cells(ft.Container(), ft.Text(t("col_product"), size=14), [(w, ft.Text(t("col_" + k), size=14)) for w, k in cols],
                           border=ft.Border(bottom=ft.BorderSide(1, app.LINE)))]
        for n, (a, p) in enumerate(shown):
            left = (self.stock or {}).get(p.sku, 0)
            stock = t("pr_not_kept") if not p.manage_stock else t("none") if self.stock is None else str(left) if left else t("pr_none_left")
            text = {"sku": p.sku or t("none"), "stock": stock, "price": shop.yen(p.price) if p.regular else t("none")}
            marks = app.state_marks(a)
            title = [self.link(a.title + (f" — {marks}" if marks else ""), self.later(self.open_article, a.path), size=14, bold=True)]
            title += [ft.Text(x, size=12, color=ft.Colors.ORANGE_800) for x in p.problems]
            acts = [(t("edit"), self.later(self.open_article, a.path), app.LINK)]
            if p.manage_stock and self.stock is not None and not p.problems:
                acts.append((t("pr_stock"), self.later(self.do_stock_row, p.sku), app.LINK))
            acts += [(t("row_preview"), self.later(self.show_preview, a.path, False), app.LINK), (t("row_trash"), self.later(self.do_trash, a.path), app.TRASH_INK)]
            red = ft.Colors.RED_700 if p.manage_stock and self.stock is not None and not left else app.PAGE_INK
            rows.append(self.row_with_actions(ft.Column(title, spacing=2), acts, ft.Container(),
                                              [(w, ft.Text(text[k], size=13, color=red if k == "stock" else app.PAGE_INK)) for w, k in cols], n))
            if p.sku and p.sku == self.stock_row:
                self.stock_field = self.field(t("pr_stock_of", name=a.title), str(left), width=300, autofocus=True, on_submit=self.later(self.do_stock, a.title, p.sku, left))
                rows.append(ft.Container(padding=10, content=ft.Row([self.stock_field, self.btn(t("update"), self.later(self.do_stock, a.title, p.sku, left)),
                                                                     self.btn(t("cancel"), self.later(self.do_stock_row, ""))], spacing=10)))
        bar = [ft.Text(t("n_items", n=len(self.products)), size=13)]
        if last > 1:
            bar += [self.link("‹", self.later(self.do_products_page, page - 1)), ft.Text(t("page_of", i=page, n=last), size=13),
                    self.link("›", self.later(self.do_products_page, page + 1))]
        table = ft.Container(bgcolor="#ffffff", border=ft.Border.all(1, app.LINE), content=ft.Column(rows, spacing=0))
        self.body.controls = [ft.Container(height=1), ft.Text(t("pr_help"), size=12, color=app.QUIET), ft.Row(bar, spacing=10),
                              table if shown else ft.Text(t("no_products"))]

    async def do_products_page(self, n: int):
        self.page_no = n
        self.fill_products()
        self.page.update()

    async def do_stock_row(self, sku: str):
        self.stock_row = sku
        self.say("")
        self.fill_products()
        self.page.update()

    async def do_stock(self, title: str, sku: str, was: int):
        typed = (self.stock_field.value or "").strip()
        if not (typed.isascii() and typed.isdigit() and int(typed) <= orders.MAX_STOCK):
            self.say("", app.t("pr_stock_err"))
            return
        ok, r = await self.work(app.t("p_stock"), orders.set_stock, self.folder, sku, was, int(typed))
        if not ok:
            return
        self.stock_row, self.stock = "", dict(self.stock or {}, **{sku: r["stock"]})
        self.fill_products()
        self.say(app.t("pr_stock_ok", name=title, n=r["stock"]))

    async def show_new_product(self, _e=None):
        ft, t = app.ft, app.t
        self.selling = True
        self.open_screen("new_product", t("m_add_product"))
        self.say("")
        f = self.fields = {}
        f["title"] = self.field(t("pr_name"), "", width=520, autofocus=True)
        f["price"] = self.field(t("pr_price"), "", width=260)
        f["sku"] = self.field(t("pr_sku"), "", width=400)
        f["manage"] = ft.Checkbox(label=t("pr_manage"), value=not app.is_personal_site(self.folder))
        self.set_body(ft.Text(t("pr_new_help"), size=12, color=app.QUIET), f["title"], f["price"], f["sku"], f["manage"],
                      ft.Row([self.btn(t("create"), self.do_create_product), self.btn(t("cancel"), self.go_products)]))

    async def do_create_product(self, _e=None):
        f = self.fields
        f["title"].error = None if (f["title"].value or "").strip() else app.t("err_title")
        self.page.update()
        if f["title"].error:
            return
        ok, path = await self.work(app.t("p_create"), shop.new_product, self.folder, f["title"].value, f["price"].value or "", f["sku"].value or "", bool(f["manage"].value))
        if ok:
            await self.open_article(app.os.path.relpath(path, self.folder).replace(app.os.sep, "/"))

    # -- 商品データ in the panel of the editor

    def product_fields(self, art, w) -> list:
        ft, t, f, d = app.ft, app.t, self.fields, art.product_data
        for key, label in (("regular_price", "pd_regular"), ("sale_price", "pd_sale"), ("sku", "pd_sku")):
            f[key] = self.field(t(label), d.get(key, ""), width=w, on_change=self.on_field)
        f["tax_rate"] = ft.Dropdown(label=t("pd_tax"), width=w, dense=True, value="8" if shop.product(d).tax_rate == 8 else "10", on_select=self.on_field,
                                    options=[ft.DropdownOption(key="10", text=t("pd_tax10")), ft.DropdownOption(key="8", text=t("pd_tax8"))])
        for key, label in (("manage_stock", "pr_manage"), ("free_shipping", "pd_free")):
            f[key] = ft.Checkbox(label=t(label), value=_site._truthy(d.get(key) or ""), on_change=self.on_field)
        return [ft.Text(t("pd_head"), size=13, weight=ft.FontWeight.W_600, color=app.PAGE_INK), f["regular_price"], f["sale_price"], f["tax_rate"], f["sku"], f["manage_stock"],
                ft.Text(t("pd_stock_help"), size=12, color=app.QUIET), f["free_shipping"]]

    def product_changes(self) -> tuple:
        """(the lines of 商品データ that differ from the file, what is wrong with the fields)."""
        f, old = self.fields, self.article.product_data
        new = {k: (f[k].value or "").strip() for k in ("regular_price", "sale_price", "sku")}
        for k in ("regular_price", "sale_price"):
            n = shop.read_price(new[k])
            new[k] = str(n) if n else new[k]
        new["tax_rate"] = "8" if f["tax_rate"].value == "8" else ""
        for k in ("manage_stock", "free_shipping"):
            new[k] = "true" if f[k].value else ""
        now = {k: old.get(k, "") for k in new}
        # `税率: 10` and `在庫を管理: はい` say the same in other words: not a change
        same = {"tax_rate": lambda v: "" if shop.product({"tax_rate": v}).tax_rate == 10 else "8"} | {
            k: lambda v: "true" if _site._truthy(v) else "" for k in ("manage_stock", "free_shipping")} | {
            k: lambda v: str(shop.read_price(v) or v) for k in ("regular_price", "sale_price")}
        diff = {k: v for k, v in new.items() if v != same.get(k, str)(now[k])}
        return diff, shop.product(new).problems if diff else []

    # -- 注文 --------------------------------------------------------------------------

    async def go_orders(self, _e=None):
        self.or_view, self.or_page = "", 1
        await self.load_orders()

    async def load_orders(self, _e=None):
        ft, t = app.ft, app.t
        self.or_table, self.or_items, self.or_ask = False, [], 0
        if app.is_personal_site(self.folder):
            self.open_screen("orders", t("m_orders"))
            self.set_body(ft.Text(t("or_personal")))
            return False
        self.open_screen("orders", t("m_orders"), [(t("reload"), self.load_orders)])
        self.set_body()
        ok, found = await self.work(t("p_orders"), orders.list_orders, self.folder)
        if ok and self.screen == "orders":
            self.or_items = found
            self.fill_orders()
            self.page.update()
        return ok

    def today(self) -> str:
        return f"{_site.site_now(_site.load_settings(self.folder)):%Y-%m-%d}"

    def fill_orders(self):
        ft, t = app.ft, app.t
        counts = {s: sum(1 for o in self.or_items if o["state"] == s) for s in orders.STATES}
        if self.or_view and not counts[self.or_view]:
            self.or_view = ""
        views = [self.link(f"{label}({n})", self.later(self.do_or_view, s), app.PAGE_INK if s == self.or_view else app.LINK, bold=s == self.or_view)
                 for s, label, n in [("", t("or_all"), len(self.or_items))] + [(s, orders.STATES[s], n) for s, n in counts.items() if n]]
        shown, page, last = app.list_page([o for o in self.or_items if self.or_view in ("", o["state"])], self.or_page)
        self.or_page = page
        self.or_table, wide = True, self.room() >= app.INQ_WIDE
        self.or_wide = wide
        cols = [(110, "date"), (120, "state"), (100, "total")] if wide else [(100, "state"), (90, "total")]
        today = self.today()
        rows = [self.cells(ft.Container(), ft.Text(t("col_order"), size=14), [(w, ft.Text(t("col_order_" + k), size=14)) for w, k in cols],
                           border=ft.Border(bottom=ft.BorderSide(1, app.LINE)))]
        for n, o in enumerate(shown):
            name = [self.link(f"#{o['id']} {o['name']}", self.later(self.show_order, o["id"]), size=14, bold=True)]
            warn = [t("or_late", day=o["due"])] if late(o, today) else []
            warn += [t("or_mail_bad")] if self.unsent(o) else []
            name += [ft.Text(x, size=12, color=ft.Colors.ORANGE_800) for x in warn]
            text = {"date": o["date"][:10], "state": orders.STATES[o["state"]], "total": shop.yen(o["total"])}
            rows.append(self.cells(ft.Container(), ft.Column(name, spacing=2), [(w, ft.Text(text[k], size=13, color=app.PAGE_INK)) for w, k in cols],
                                   bgcolor=app.STRIPE if n % 2 == 0 else "#ffffff"))
        bar = [ft.Text(t("n_items", n=len(self.or_items) if not self.or_view else counts[self.or_view]), size=13)]
        if last > 1:
            bar += [self.link("‹", self.later(self.do_or_page, page - 1)), ft.Text(t("page_of", i=page, n=last), size=13),
                    self.link("›", self.later(self.do_or_page, page + 1))]
        table = ft.Container(bgcolor="#ffffff", border=ft.Border.all(1, app.LINE), content=ft.Column(rows, spacing=0))
        off = [] if shop.is_on(self.folder) else [ft.Text(t("pr_off"), size=12, color=ft.Colors.ORANGE_800)]
        self.body.controls = [ft.Container(height=1), ft.Text(t("or_help"), size=12, color=app.QUIET), *off, ft.Row(views, spacing=14, wrap=True),
                              ft.Row(bar, spacing=10), table if shown else ft.Text(t("no_orders"))]

    @staticmethod
    def unsent(o: dict) -> list:
        """The mails whose last try failed."""
        last = {kind: result for _d, kind, result in o["mails"]}
        return [k for k, r in last.items() if r != "sent"]

    async def do_or_view(self, state: str):
        self.or_view, self.or_page = state, 1
        self.say("")
        self.fill_orders()
        self.page.update()

    async def do_or_page(self, n: int):
        self.or_page = n
        self.fill_orders()
        self.page.update()

    async def show_order(self, id: int):
        ft, t = app.ft, app.t
        o = self.order = next(x for x in self.or_items if x["id"] == id)
        self.or_table, self.or_ask = False, 0
        self.say("")
        self.open_screen("orders", t("or_title", id=id), nav=[(t("to_orders"), self.back_to_orders)])

        def head(key):
            return ft.Text(t(key), size=14, weight=ft.FontWeight.W_600)

        def table(pairs):
            return self.white_box([ft.Row([ft.Container(width=150, content=ft.Text(k, size=13, color=app.QUIET)),
                                           ft.Container(expand=True, content=ft.Text(v or t("none"), size=13, selectable=True))],
                                          vertical_alignment=ft.CrossAxisAlignment.START) for k, v in pairs])

        def line(left, right, bold=False):
            w = ft.FontWeight.W_600 if bold else None
            return ft.Row([ft.Container(expand=True, content=ft.Text(left, size=13, weight=w, selectable=True)), ft.Text(right, size=13, weight=w)])
        items = [line(f"{x['title']}({x['sku']})  {shop.yen(x['price'])} × {x['qty']}", shop.yen(x["sum"])) for x in o["lines"]]
        items += [line(t("or_subtotal"), shop.yen(o["subtotal"])), line(t("or_shipping"), shop.yen(o["shipping"]) if o["shipping"] else t("or_no_fee")),
                  line(t("or_total"), shop.yen(o["total"]), True)]
        items += [ft.Text(t("or_tax", rate=r, amount=shop.yen(a), tax=shop.yen(x)), size=12, color=app.QUIET) for r, a, x in o["taxes"]]
        log = "\n".join(f"{d[:16]}  {orders.STATES[s]}" + (f"  {who}" if who else "") for d, s, who in o["log"])
        mail = "\n".join(f"{d[:16]}  {MAILS.get(k, k)}: " + (t("mail_sent") if r == "sent" else t("mail_failed", why=r)) for d, k, r in o["mails"])
        due = o["due"] + (f"  {t('or_late', day=o['due'])}" if late(o, self.today()) else "")
        self.or_box = ft.Column([], spacing=8)
        self.fill_change(orders.NEXT[o["state"]][0] if orders.NEXT[o["state"]] else "")
        more = [] if o["state"] == "refunded" else [self.small_button(t("or_resend"), self.do_resend)]
        more += [] if o["state"] in ("on-hold", "processing") else [self.small_button(t("or_delete"), self.do_or_delete)]
        self.set_body(ft.Text(orders.STATES[o["state"]], size=16, weight=ft.FontWeight.W_600), *([self.white_box([self.or_box])] if orders.NEXT[o["state"]] else []),
                      head("or_items"), self.white_box(items), head("or_who"),
                      table([(t("or_name"), o["name"]), (t("or_address"), orders.address_text(o)), (t("or_mail"), o["mail"]), (t("or_memo"), o["memo"])]),
                      head("or_pay"), table([(t("or_due"), due), (t("or_paid"), o["paid"]), (t("or_sent"), o["sent"])]),
                      head("or_log"), table([(t("or_history"), log), (t("or_mails"), mail)]), ft.Row(more, spacing=8))

    def fill_change(self, to: str):
        """The box that changes the state, with what the new state needs."""
        ft, t, o = app.ft, app.t, self.order
        if not to:
            return
        was = o["state"]

        async def picked(e):
            self.or_ask = 0
            self.fill_change(e.control.value)
            self.page.update()
        f = self.or_f = {"to": to}
        rows = [ft.Text(t("or_change"), size=13, weight=ft.FontWeight.W_600), ft.Dropdown(label=t("or_to"), width=260, dense=True, value=to, on_select=picked, options=[
            ft.DropdownOption(key=k, text=orders.STATES[k]) for k in orders.NEXT[was]])]
        if (was, to) == ("on-hold", "processing"):
            f["paid"] = self.field(t("or_paid_on", day=self.today()), "", width=260)
            rows += [ft.Text(t("or_paid_help", total=shop.yen(o["total"])), size=12, color=app.QUIET), f["paid"]]
        if to == "refunded":
            rows.append(ft.Text(t("or_refund_help"), size=12, color=app.QUIET))
        if to in orders.GONE and o["taken"]:
            # what was sent may not come back in a state to be sold again
            f["restock"] = ft.Checkbox(label=t("or_restock"), value=was != "completed")
            rows.append(f["restock"])
        if (was, to) in orders.TOLD:
            f["mail"] = ft.Checkbox(label=t("or_tell"), value=True)
            f["note"] = self.field(t("or_note_refund" if to == "refunded" else "or_note"), "", expand=True, multiline=True, min_lines=2, max_lines=6)
            rows += [f["mail"], ft.Row([f["note"]])]
        self.or_box.controls = rows + [ft.Row([self.blue_button(t("or_do"), self.do_order)])]

    async def do_order(self, _e=None):
        t, f, o = app.t, self.or_f, self.order

        def said(key, empty):
            return f[key].value or empty if key in f else empty
        paid = said("paid", "").strip()
        if "paid" in f:
            try:
                paid = _dt.date.fromisoformat(paid.replace("/", "-")).isoformat()
            except ValueError:
                self.say("", t("or_paid_on", day=self.today()))
                return
        ok, r = await self.work(t("p_order"), orders.change_order, self.folder, o["id"], o["state"], f["to"], bool(said("mail", False)), said("note", ""), paid,
                                bool(said("restock", False)))
        if not ok:
            return
        if await self.load_orders():
            await self.show_order(o["id"])
            self.say(t("or_done", id=o["id"], state=orders.STATES[r["state"]]), t("or_mail_failed", why=r["failed"]) if r["failed"] else "")

    async def do_resend(self, _e=None):
        t, id = app.t, self.order["id"]
        ok, r = await self.work(t("p_order"), orders.resend_order, self.folder, id)
        if ok and await self.load_orders():
            await self.show_order(id)
            self.say("" if r["failed"] else t("or_resent"), t("or_mail_failed", why=r["failed"]) if r["failed"] else "")

    async def do_or_delete(self, _e=None):
        t, id = app.t, self.order["id"]
        if self.or_ask != id:
            self.or_ask = id
            self.say(t("or_delete_ask", id=id))
            return
        ok, _n = await self.work(t("p_order"), orders.delete_orders, self.folder, [id])
        if ok and await self.load_orders():
            self.say(t("or_deleted", id=id))

    async def back_to_orders(self, _e=None):
        self.say("")
        self.open_screen("orders", app.t("m_orders"), [(app.t("reload"), self.load_orders)])
        self.fill_orders()
        self.page.update()
