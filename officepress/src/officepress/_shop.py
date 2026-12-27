"""The plugin ショップ: products, their pages, and what a purchase costs. The orders are in `_orders`.

A product is a page in the folder `商品/`, written like any other page. Its price, its SKU and the
rest of 商品データ are lines of its head, so they are in git with the site. How many are in stock is
not: it changes with every order, and is kept on the server (`_orders`).

The build puts the price and the button お買い物カゴに追加 into the page of a product, and makes the list
of the products and the page 特定商取引法に基づく表記. For the server it also makes the catalog, the only
place from which `_orders` takes a price: `serve_publish` writes it into
`<the server's working copy>/.git/officepress-shop/`, which no web server shows.

The names of the fields and the screens are those of WooCommerce. The payment is a bank transfer
before the goods are sent. All prices include the consumption tax and are whole yen.
"""

from __future__ import annotations

import json
import os
import re
import unicodedata
from dataclasses import dataclass, field

from . import _forms as forms
from . import _plugins as plugins
from . import _siteops as ops
from . import site as _site

SiteError = ops.SiteError

FILE = f"{plugins.PLUGIN_DIR}/ショップ.toml"
FOLDER = "商品"                              # the folder of the products
LIST_URL, LAW_URL = f"{FOLDER}/index.html", "特定商取引法.html"
LIST_TITLE, LAW_TITLE = "商品一覧", "特定商取引法に基づく表記"
PREFIX = "/officepress-shop/"               # what the web server passes on, besides the forms
PRIVATE_DIR = os.path.join(".git", "officepress-shop")
FRAME, CATALOG = "_frame.html", "_catalog.json"
MAX_PRICE, MAX_QTY, MAX_KINDS, MAX_DAYS = 9_999_999, 99, 30, 90
TAX_RATES = (10, 8)
SHIPPING_TAX = 10
_SKU = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,39}$")
_esc = _site._esc


@dataclass
class Shop:
    on: bool = False
    bank: str = ""                          # where the money goes, as the customer reads it
    pay_days: int = 7                       # the order is paid within so many days
    ship_days: int | None = None            # and sent within so many days after that
    fee: int | None = None                  # 定額送料
    free_from: int = 0                      # from this subtotal the shipping is free; 0: never
    returns: str = ""
    extra: str = "振込手数料は、お客様の負担です。"    # what the customer pays besides
    other: str = ""
    tax: bool = True                        # show how much of the total is consumption tax
    seller: str = ""
    manager: str = ""
    address: str = ""
    phone: str = ""
    mail: str = ""                          # where a customer can write to
    notify: str = ""                        # who gets a mail about a new order
    sender: str = ""


# the field -> its key in the file, its kind
_KEYS = {"on": ("使う", "yes"), "bank": ("振込先", "text"), "pay_days": ("支払いの期限の日数", "number"), "ship_days": ("発送までの日数", "number"),
         "fee": ("定額送料", "number"), "free_from": ("送料無料になる金額", "number"), "returns": ("返品とキャンセル", "text"),
         "extra": ("商品代金と送料のほかの負担", "text"), "other": ("その他の条件", "text"), "tax": ("消費税の内訳", "yes"),
         "seller": ("販売業者", "line"), "manager": ("運営責任者", "line"), "address": ("所在地", "line"), "phone": ("電話番号", "line"),
         "mail": ("メールアドレス", "line"), "notify": ("お知らせの宛先", "line"), "sender": ("送信元", "line")}
_NEEDED = ("bank", "pay_days", "ship_days", "fee", "returns", "seller", "manager", "address", "phone", "mail")
_LIMITS = {"pay_days": (1, MAX_DAYS), "ship_days": (1, MAX_DAYS), "fee": (0, MAX_PRICE), "free_from": (0, MAX_PRICE)}


# ---------------------------------------------------------------- the settings


def load(folder: str) -> Shop:
    raw, c = plugins.read(folder, FILE), Shop()
    for name, (key, kind) in _KEYS.items():
        if key not in raw:
            continue
        v = raw[key]
        if kind == "yes":
            setattr(c, name, _site._truthy(v))
        elif kind == "number":
            least, most = _LIMITS[name]
            # a number that cannot be read is an empty field, not some other number
            setattr(c, name, v if type(v) is int and least <= v <= most else None)
        else:
            setattr(c, name, str(v))
    c.free_from = c.free_from or 0
    return c


def missing(c: Shop) -> list:
    """The names of the fields that the law or an order needs and that are empty."""
    return [_KEYS[n][0] for n in _NEEDED if getattr(c, n) in ("", None)]


def save(folder: str, c: Shop) -> Shop:
    """Writes the settings. The site changes with the next publish."""
    from . import _inquiries as inq
    for name, (key, kind) in _KEYS.items():
        v = getattr(c, name)
        if kind in ("text", "line"):
            setattr(c, name, forms._clean(v, kind == "line"))
        elif kind == "number" and v is not None:
            least, most = _LIMITS[name]
            if type(v) is not int or not least <= v <= most:
                raise SiteError(f"「{key}」は、{least} から {most:,} までの数字で書いてください。")
    for name in ("mail", "notify"):
        if getattr(c, name) and not inq._addresses(getattr(c, name)):
            raise SiteError(f"「{_KEYS[name][0]}」が、メールアドレスではありません。")
    if c.on and not ops._personal(_site.load_settings(folder)) and missing(c):
        raise SiteError(f"ショップを有効化する前に、「設定」で次の項目を書いてください: {'、'.join(missing(c))}")
    lines = []
    for name, (key, kind) in _KEYS.items():
        v = getattr(c, name)
        if v is not None:
            lines.append(f"{key} = " + (("true" if v else "false") if kind == "yes" else str(v) if kind == "number" else forms._value(v)))
    path = os.path.join(ops._site_folder(folder), *FILE.split("/"))
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as fh:
        fh.write("\n".join(lines) + "\n")
    return c


def is_on(folder: str) -> bool:
    try:
        return load(folder).on
    except SiteError:
        return False


def address(s) -> str:
    """The full address of the cart, or "" if this site has nothing that could answer there."""
    from . import _members
    return _members.address(s, PREFIX)


def why_not(s, c: Shop) -> str:
    """Why this site cannot take orders, or ""."""
    if ops._personal(s):
        return "個人のサイトには、注文を受け取る自社のサーバーが無いので、商品のページに、価格だけを出します。"
    if not s.url:
        return "サイト.toml の「URL」が空なので、注文を受け取れません。書くまで、商品のページに、価格だけを出します。"
    if not address(s):
        return "注文を受け取るには、https のサイトと、自社のサーバーが要ります。それまで、商品のページに、価格だけを出します。"
    if missing(c):
        return f"ショップの設定に、空の項目があるので、注文を受け取りません: {'、'.join(missing(c))}"
    return ""


def notes(folder: str) -> list:
    """What to look at, in words for people."""
    s, c = _site.load_settings(folder), load(folder)
    no = why_not(s, c)
    out = [no] if no else []
    if ops._personal(s):
        out.append("「特定商取引法に基づく表記」のページは、固定ページとして作ってください。")
    elif not c.notify:
        out.append("「お知らせの宛先」が空なので、注文があっても、メールでは知らせません。")
    return out


def not_ready(work: str) -> list:
    """What the server still needs, for the report of a publish."""
    from . import _inquiries as inq
    try:
        c = load(work)
        if not c.on or why_not(_site.load_settings(work), c):
            return []
        origin = ops._origin(work)
        out = [] if origin and os.path.isdir(inq.store_path(ops.parse_remote(origin).path)) else [
            "注文を受け取るプログラム(officepress receive)が、サーバーでまだ動いていません。お買い物カゴは使えません"]
        return out + ([] if inq.mail_settings() else ["注文のメールを送る設定が、サーバーにありません。振込先は、注文した後の画面にだけ出ます"])
    except SiteError as e:
        return [str(e)]


# ---------------------------------------------------------------- a product


@dataclass
class Product:
    sku: str = ""
    title: str = ""
    url: str = ""                           # its page, under the site
    regular: int = 0                        # 標準価格
    sale: int | None = None                 # セール価格
    tax_rate: int = 10
    manage_stock: bool = False              # 在庫を管理: the number is on the server
    free_shipping: bool = False
    problems: list = field(default_factory=list)      # why it cannot be sold

    @property
    def price(self) -> int:
        return self.regular if self.sale is None else self.sale


def yen(n: int) -> str:
    return f"{n:,}円"


def read_price(text) -> int | None:
    """`1200`, `1,200`, `１２００円` as a number; None if it is not a price."""
    t = unicodedata.normalize("NFKC", str(text)).strip().removesuffix("円").strip().removeprefix("¥").strip()
    if not re.fullmatch(r"[0-9]{1,7}|[0-9]{1,3}(,[0-9]{3})+", t):
        return None
    n = int(t.replace(",", ""))
    return n if 1 <= n <= MAX_PRICE else None


def product(data: dict, title: str = "", url: str = "") -> Product:
    """The product of the lines of a head (`Page.product_data`)."""
    p = Product(sku=str(data.get("sku", "")).strip(), title=title, url=url)
    if not _SKU.match(p.sku):
        p.problems.append("SKU は、半角の英数字と . _ - で、40 文字までで書いてください" if p.sku else "SKU がありません")
    regular, sale = str(data.get("regular_price", "")).strip(), str(data.get("sale_price", "")).strip()
    n = read_price(regular)
    if n is None:
        p.problems.append(f"標準価格「{regular}」を読めません" if regular else "標準価格がありません")
    p.regular = n or 0
    if sale:
        p.sale = read_price(sale)
        if p.sale is None:
            p.problems.append(f"セール価格「{sale}」を読めません")
        elif n and p.sale >= n:
            p.problems.append("セール価格は、標準価格より安くしてください")
    rate = unicodedata.normalize("NFKC", str(data.get("tax_rate", "")).strip()).removesuffix("%") or "10"
    if rate in [str(r) for r in TAX_RATES]:
        p.tax_rate = int(rate)
    else:
        p.problems.append("税率は、10 か 8 です")
    p.manage_stock, p.free_shipping = _site._truthy(data.get("manage_stock") or ""), _site._truthy(data.get("free_shipping") or "")
    return p


def is_product(rel: str) -> bool:
    """True if the file is in the folder of the products. The page 商品/index is the list of them."""
    return rel.startswith(FOLDER + "/") and os.path.splitext(rel)[1].lower() in _site.PAGE_SUFFIXES \
        and os.path.splitext(rel)[0] != f"{FOLDER}/index"


def list_products(folder: str) -> list:
    """The products of the site folder: [(Article, Product)], by title."""
    found = [a for a in ops.list_articles(folder) if is_product(a.path)]
    out = [(a, product(a.product_data, a.title, os.path.splitext(a.path)[0] + ".html")) for a in found]
    _same_sku([p for _a, p in out])
    return sorted(out, key=lambda x: (x[0].title, x[0].path))


def _same_sku(products: list):
    seen: dict = {}
    for p in products:
        if p.sku:
            seen.setdefault(p.sku.casefold(), []).append(p)
    for same in seen.values():
        if len(same) > 1:
            for p in same:
                p.problems.append(f"SKU「{p.sku}」の商品が {len(same)} つあります")


def free_sku(folder: str) -> str:
    """The next `P0001` that no product has."""
    taken = {p.sku.casefold() for _a, p in list_products(folder)}
    n = 1
    while f"p{n:04d}" in taken:
        n += 1
    return f"P{n:04d}"


def new_product(folder: str, title: str, price: str = "", sku: str = "", manage_stock: bool = False) -> str:
    """新商品を追加: makes `商品/<title>.md` as a draft. Returns the absolute path."""
    sku = sku.strip() or free_sku(folder)
    data = {"sku": sku, "regular_price": price, "manage_stock": "true" if manage_stock else ""}
    p = product(data)
    if p.problems:
        raise SiteError("。".join(p.problems))
    if sku.casefold() in {x.sku.casefold() for _a, x in list_products(folder)}:
        raise SiteError(f"SKU「{sku}」の商品が、もうあります")
    path = ops.new_page(folder, title, FOLDER, draft=True)
    ops.set_article_meta(folder, os.path.relpath(path, ops._site_folder(folder)), product=dict(data, regular_price=str(p.regular)))
    return path


# ---------------------------------------------------------------- what a purchase costs


def shipping_words(c: Shop) -> str:
    if not c.fee:
        return "送料無料"
    return f"送料 全国一律 {yen(c.fee)}" + (f"(商品の合計が {yen(c.free_from)}以上のときは無料)" if c.free_from else "")


def quote(items: list, products: dict, c: Shop) -> dict:
    """What `items` ([(sku, number)]) cost. `products`: sku -> its line of the catalog. The tax that
    is in the total is rounded down once for each rate, not for each product."""
    lines = []
    for sku, n in items:
        p = products[sku]
        lines.append({"sku": sku, "title": p["title"], "url": p["url"], "price": p["price"], "qty": n, "tax_rate": p["tax_rate"], "sum": p["price"] * n})
    subtotal = sum(x["sum"] for x in lines)
    free = not lines or all(products[x["sku"]]["free_shipping"] for x in lines) or bool(c.free_from and subtotal >= c.free_from)
    fee = 0 if free else c.fee or 0
    by_rate: dict = {}
    for rate, amount in [(x["tax_rate"], x["sum"]) for x in lines] + ([(SHIPPING_TAX, fee)] if fee else []):
        by_rate[rate] = by_rate.get(rate, 0) + amount
    taxes = [[rate, by_rate[rate], by_rate[rate] * rate // (100 + rate)] for rate in sorted(by_rate, reverse=True)] if c.tax else []
    return {"lines": lines, "subtotal": subtotal, "shipping": fee, "total": subtotal + fee, "taxes": taxes}


def terms(c: Shop) -> list:
    """The conditions of a purchase as (title, words): on the last page before an order, and in 特定商取引法."""
    return [("お支払い方法", "銀行振込(前払い)"), ("お支払いの時期", f"ご注文の日から {c.pay_days} 日以内に、お振り込みください。"),
            ("商品の引き渡し時期", f"代金の入金を確かめた後、{c.ship_days} 日以内に発送します。"), ("返品とキャンセル", c.returns)] \
        + ([("商品代金と送料のほかの負担", c.extra)] if c.extra else []) + ([("その他", c.other)] if c.other else [])


# ---------------------------------------------------------------- what the build puts into the site


# `:where` counts for nothing, so any rule of the design wins
STYLE = ("<style>:where(.officepress-shop table){border-collapse:collapse;width:100%}"
         ":where(.officepress-shop th,.officepress-shop td){padding:.5em .6em;border-bottom:1px solid #d0d7de;text-align:left;vertical-align:top}"
         ".officepress-shop th.amount,.officepress-shop td.amount{text-align:right}:where(.officepress-shop .amount){white-space:nowrap}"
         ".officepress-shop a.button{display:inline-block;padding:.4em 1em;border:1px solid;border-radius:3px;text-decoration:none}:where(.officepress-shop .price){font-size:1.2em}"
         ":where(.officepress-shop .price ins){text-decoration:none;font-weight:bold}:where(.officepress-shop .price small){font-size:.7em}"
         ":where(.officepress-shop .quantity input){width:4.5em}:where(.officepress-shop input,.officepress-shop select,.officepress-shop textarea,"
         ".officepress-shop button){font:inherit;max-width:100%;box-sizing:border-box}:where(.officepress-shop dt){font-weight:bold;margin-top:.8em}"
         ":where(.officepress-shop dd){margin:0;white-space:pre-line}"
         ":where(.officepress-shop ul.products){list-style:none;padding:0;display:grid;grid-template-columns:repeat(auto-fill,minmax(11em,1fr));gap:1.5em}"
         ":where(.officepress-shop ul.products img){width:100%;height:auto}"
         # the total must be on the screen of a phone, not beside it
         "@media(max-width:30em){.officepress-shop .shop_table :is(th,td){padding:.4em .25em}.officepress-shop th.amount{white-space:normal}"
         ":where(.officepress-shop .quantity input){width:3.2em}}</style>")


def box(inner: str) -> str:
    return f'<div class="officepress-shop">\n{STYLE}\n{inner}</div>\n'


def price_html(p: Product) -> str:
    small = "<small>(税込)</small>"
    if p.sale is None:
        return f'<p class="price"><span class="amount">{yen(p.regular)}</span>{small}</p>\n'
    return f'<p class="price"><del>標準価格 {yen(p.regular)}</del> <ins>セール価格 {yen(p.sale)}</ins>{small}</p>\n'


def list_html(items: list) -> str:
    """The products as a list: [(Product, the link, the picture)]."""
    rows = "".join(f'<li class="product"><a href="{_esc(link)}">{picture}<h2 class="woocommerce-loop-product__title">{_esc(p.title)}</h2></a>{price_html(p)}</li>\n'
                   for p, link, picture in items)
    return box(f'<ul class="products">\n{rows}</ul>\n' if items else "<p>商品は、まだありません。</p>\n")


def law_html(c: Shop) -> str:
    rows = [("販売業者", c.seller), ("運営責任者", c.manager), ("所在地", c.address), ("電話番号", c.phone), ("メールアドレス", c.mail),
            ("販売価格", "各商品のページに、消費税を含む価格を表示しています。"), ("送料", shipping_words(c)), *terms(c)]
    return box("<dl>\n" + "".join(f"<dt>{_esc(k)}</dt>\n<dd>{_esc(v)}</dd>\n" for k, v in rows) + "</dl>\n")


class Site:
    """The shop in one build. `here`: the address of the cart, "" if this site takes no orders."""

    def __init__(self, folder: str, s, pages: list, warnings: list):
        self.c, self.here, self.items = Shop(), "", {}
        try:
            self.c = load(folder)
        except SiteError as e:
            warnings.append(str(e))
        if not self.c.on:
            return
        no = why_not(s, self.c)
        if no:
            warnings.append(no)
        self.here = "" if no else address(s)
        ours = [p for p in pages if is_product(p.rel)]
        for page in ours:
            page.date = None                # a product is not a post
            self.items[page.rel] = product(page.product_data, page.title, page.url)
            if page.members:
                self.items[page.rel].problems.append("「会員だけに見せる」商品は、売れません")
        _same_sku(list(self.items.values()))
        for rel, p in self.items.items():
            if p.problems:
                warnings.append(f"{rel}: 商品として売れないので、価格とボタンを出しません: {'。'.join(p.problems)}")

    def on_sale(self) -> list:
        return [(rel, p) for rel, p in self.items.items() if not p.problems]

    def product_box(self, b, page) -> str:
        """The price and the button, for the page of a product; "" for another page."""
        p = self.items.get(page.rel)
        if p is None or p.problems:
            return ""
        inner = price_html(p)
        if self.here:
            fee = "送料無料" if p.free_shipping else shipping_words(self.c)
            inner += (f'<p class="shipping">{_esc(fee)}</p>\n<form class="cart" action="{_esc(self.here)}add" method="post">'
                      f'<input type="hidden" name="sku" value="{_esc(p.sku)}"><label class="quantity">数量 '
                      f'<input type="number" name="quantity" value="1" min="1" max="{MAX_QTY}" required></label> '
                      '<button type="submit" class="single_add_to_cart_button button">お買い物カゴに追加</button></form>\n'
                      f'<p><a href="{_esc(self.here)}">お買い物カゴを見る</a> / '
                      f'<a href="{_esc(_site._href(page.url, LAW_URL))}">{LAW_TITLE}</a></p>\n')
        return box(inner)

    def build(self, b):
        """The list of the products and 特定商取引法, unless the site has a page of its own there."""
        def put(url, title, inner):
            if url in b.files:
                b.r.warnings.append(f"{url} comes from a page; the page of the shop is not made")
                return
            head = f'<h1 class="title">{_esc(title)}</h1>\n'
            b.files[url] = b.wrap(url, title, f'<article class="page">\n{head}{inner}</article>\n', b.default_css, content=head + inner).encode("utf-8")
        if not self.c.on:
            return
        pages = sorted((b.page_urls[rel] for rel, _p in self.on_sale()), key=lambda p: (p.order, p.title, p.rel))
        put(LIST_URL, LIST_TITLE, list_html([(self.items[p.rel], _site._href(LIST_URL, p.url), _site._parts().featured(b, p, LIST_URL)) for p in pages]))
        if self.here:
            put(LAW_URL, LAW_TITLE, law_html(self.c))

    def private(self, b) -> dict:
        """The files for the server (`_orders`): the look of the site for its screens, and the catalog."""
        if not self.here:
            return {}
        lines = {p.sku: {"title": p.title, "url": p.url, "price": p.price, "tax_rate": p.tax_rate, "manage_stock": p.manage_stock,
                         "free_shipping": p.free_shipping} for _rel, p in self.on_sale()}
        return {FRAME: b.frame(), CATALOG: json.dumps(lines, ensure_ascii=False).encode("utf-8")}
