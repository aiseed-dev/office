# Tests of the plugin ショップ: the settings, prices and tax, what the site has of a product, the cart, the
# last page before an order, the order, the stock when many buy at once, the mails, and what the shop does.
# Run by the aiseed press job of tests.yml. By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_site_shop.py
import dataclasses
import datetime
import email
import email.policy
import html
import http.client
import io
import json
import os
import random
import re
import shutil
import socketserver
import subprocess
import sys
import tempfile
import threading
from contextlib import redirect_stderr, redirect_stdout
from fractions import Fraction
from urllib.parse import parse_qs, quote, urlencode, urlsplit

root = os.path.realpath(tempfile.mkdtemp(prefix="ow-shop-"))
home = os.path.join(root, "home")
os.makedirs(home)
open(os.path.join(home, "gitconfig"), "w").close()
# never the user's own git / ssh / mail settings
os.environ.update(HOME=home, USERPROFILE=home, GIT_CONFIG_GLOBAL=os.path.join(home, "gitconfig"), GIT_CONFIG_NOSYSTEM="1",
                  XDG_CONFIG_HOME=os.path.join(home, ".config"))
for k in ("CLOUDFLARE_API_TOKEN", "CLOUDFLARE_ACCOUNT_ID", "OFFICEWORK_SSH_CONFIG", "GIT_SSH_COMMAND", "http_proxy", "https_proxy"):
    os.environ.pop(k, None)

from officepress import _design as look  # noqa: E402
from officepress import _forms as forms  # noqa: E402
from officepress import _inquiries as inq  # noqa: E402
from officepress import _orders as od  # noqa: E402
from officepress import _shop as sh  # noqa: E402
from officepress import _siteops as ops  # noqa: E402
from officepress import _siteserver as srv  # noqa: E402
from officepress import site  # noqa: E402

os.environ["PYTHONPATH"] = os.path.dirname(os.path.dirname(os.path.abspath(site.__file__)))


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


def refused(fn, *a, kind=site.SiteError, **kw):
    try:
        fn(*a, **kw)
    except kind as e:
        return str(e)
    check(False, f"{fn.__name__} was accepted: {a} {kw}")


def write(p, t):
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, "wb") as f:
        f.write(t if isinstance(t, bytes) else t.encode("utf-8"))


def read(p):
    with open(p, encoding="utf-8") as f:
        return f.read()


def everything(folder):
    out = b""
    for d, _x, names in os.walk(folder):
        for n in names:
            with open(os.path.join(d, n), "rb") as f:
                out += os.path.relpath(os.path.join(d, n), folder).encode() + b"\n" + f.read() + b"\n"
    return out


# ---------------------------------------------------------------- prices
for text, n in (("1200", 1200), ("1,200", 1200), ("１２００円", 1200), ("¥1,200", 1200), (" 1 ", 1), ("9999999", 9999999), ("0", None), ("-5", None), ("12.5", None),
                ("1,20", None), ("99999999", None), ("", None), ("1e3", None), ("٣", None)):
    check(sh.read_price(text) == n, (text, sh.read_price(text)))
ok = {"sku": "A-1", "regular_price": "1200"}
p = sh.product(dict(ok, sale_price="980", tax_rate="8%", manage_stock="true", free_shipping="はい"))
check((p.price, p.regular, p.tax_rate, p.manage_stock, p.free_shipping, p.problems) == (980, 1200, 8, True, True, []), p)
check(sh.product(ok).price == 1200 and sh.product(ok).tax_rate == 10, "the plain one")
for bad in ({"sku": ""}, {"sku": "茶"}, {"sku": "a=1"}, {"sku": "a,b"}, {"sku": "x" * 41}, {"regular_price": ""}, {"regular_price": "たくさん"}, {"sale_price": "1200"},
            {"sale_price": "1300"}, {"sale_price": "x"}, {"tax_rate": "5"}):
    check(sh.product(dict(ok, **bad)).problems, bad)

# the sums, against another way to count: exact fractions, and each piece by itself
rnd = random.Random(20261227)
for _ in range(3000):
    n = rnd.randint(1, 6)
    cat = {f"S{i}": {"title": f"t{i}", "url": "", "price": rnd.choice((1, 9, 99, 101, 1080, rnd.randint(1, 50000))), "tax_rate": rnd.choice((8, 10)),
                     "manage_stock": False, "free_shipping": rnd.random() < .3} for i in range(n)}
    items = [(s, rnd.randint(1, 99)) for s in cat]
    c = sh.Shop(fee=rnd.choice((0, 1, 600, 777)), free_from=rnd.choice((0, 5000, 10000)))
    q = sh.quote(items, cat, c)
    goods = sum(cat[s]["price"] for s, k in items for _i in range(k))
    fee = c.fee
    if all(cat[s]["free_shipping"] for s, _k in items) or (c.free_from and not goods < c.free_from):
        fee = 0
    check(q["subtotal"] == goods and q["shipping"] == fee and q["total"] == goods + fee, (items, cat, c, q))
    amount = {8: 0, 10: fee}
    for s, k in items:
        amount[cat[s]["tax_rate"]] += cat[s]["price"] * k
    want = [[r, amount[r], int(Fraction(amount[r] * r, 100 + r))] for r in (10, 8) if amount[r]]
    check(q["taxes"] == want and sum(a for _r, a, _t in q["taxes"]) == q["total"], (q["taxes"], want))
one = {"S": {"title": "", "url": "", "price": 5000, "tax_rate": 8, "manage_stock": False, "free_shipping": False}}
C = sh.Shop(fee=600, free_from=10000)
check(sh.quote([("S", 1)], one, C)["total"] == 5600 and sh.quote([("S", 2)], one, C)["total"] == 10000, "just enough for the free shipping")
check(sh.quote([("S", 1)], one, dataclasses.replace(C, tax=False))["taxes"] == [], "a shop that adds no tax")
check(od.unpack(od.pack([("A-1", 2), ("b.c_d", 99)])) == [("A-1", 2), ("b.c_d", 99)] and od.unpack("a=0,b=100,c=-1,=3,d,茶=1,e=2=3,f=1") == [("f", 1)], od.unpack("a=0,b=100,c=-1,=3,d,茶=1,e=2=3,f=1"))

# ---------------------------------------------------------------- the settings
bare, S = os.path.join(root, "srv", "shop.git"), os.path.join(root, "site")
W, OUT, O = os.path.join(root, "srv", "shop"), os.path.join(root, "www"), os.path.join(root, "o")
site.setup_server(bare)
site.setup_clone(bare, S, title="サンプル商店")
CONF = (f"タイトル = \"サンプル商店\"\nURL = \"https://www.example.jp\"\nリポジトリー = '{bare}'\n公開先 = \"folder\"\n公開フォルダー = '{OUT}'\n"
        f"サーバーのPython = '{sys.executable}'\n")
TOML = os.path.join(S, "サイト.toml")
write(TOML, CONF)
ops.set_writer(S, "山田 花子", "hanako@example.jp")
check(sh.load(S) == sh.Shop() and not any(p.on for p in site.list_plugins(S)), "off at first")
no = refused(site.set_plugin, S, "shop", True)
check(all(x in no for x in ("振込先", "発送までの日数", "定額送料", "返品とキャンセル", "所在地")) and not sh.is_on(S), no)
BANK = "サンプル銀行 本店\n普通 0000000\nサンプルシヨウジ(カ"
FULL = sh.Shop(on=True, bank=BANK, pay_days=7, ship_days=3, fee=600, free_from=10000, returns='商品の到着から 8 日以内に、"電話" でご連絡ください。\n送料はお客様の負担です。',
               seller="サンプル商事株式会社", manager="山田 花子", address="東京都千代田区サンプル町 1-2-3", phone="03-0000-0000", mail="shop@example.jp",
               notify="店 <boss@example.jp>", other="海外には発送しません。")
c = sh.save(S, FULL)
check(sh.load(S) == c and sh.notes(S) == [] and sh.is_on(S), (sh.load(S), c))
for name in sh._NEEDED:
    if name != "pay_days":
        check(sh._KEYS[name][0] in refused(sh.save, S, dataclasses.replace(FULL, **{name: None if name in ("fee", "ship_days") else ""})), name)
for bad in (dict(pay_days=0), dict(ship_days=91), dict(fee=-1), dict(fee=1.5), dict(mail="x"), dict(notify="boss"), dict(free_from=True)):
    refused(sh.save, S, dataclasses.replace(FULL, **bad))
check(sh.save(S, dataclasses.replace(FULL, fee=0)).fee == 0 and "送料無料" == sh.shipping_words(sh.load(S)), "no fee is not an empty field")
sh.save(S, FULL)
# a number that somebody wrote wrong by hand must not become another price
T = os.path.join(S, *sh.FILE.split("/"))
good = read(T)
write(T, good.replace("定額送料 = 600", "定額送料 = 六百"))
check(sh.load(S).fee is None and "定額送料" in sh.why_not(site.load_settings(S), sh.load(S)), "a wrong number")
write(T, good)

# ---------------------------------------------------------------- the products and the site
path = site.new_product(S, "緑茶 100g", "1,200", manage_stock=True)
rel = os.path.relpath(path, S).replace(os.sep, "/")
check(rel == "商品/緑茶-100g.md" and "draft: true" in read(path) and "sku: P0001" in read(path) and "regular_price: 1200" in read(path), read(path))
check("もうあります" in refused(site.new_product, S, "別の茶", "100", "p0001"), "the same SKU")
refused(site.new_product, S, "茶", "無料")
check(sh.free_sku(S) == "P0002", sh.free_sku(S))
before = read(path)
a = ops.set_article_meta(S, rel, product={"sale_price": "980", "tax_rate": "8"})
check(a.product_data["sale_price"] == "980" and [x for x in read(path).split("\n") if x not in before.split("\n")] == ["sale_price: 980", "tax_rate: 8"], read(path))
refused(ops.set_article_meta, S, rel, product={"sku": "x\ndraft: false"})
ops.set_article_meta(S, rel, draft=False, summary="香りのよい煎茶です。")
write(path, read(path).rstrip("\n") + "\n\n# 緑茶 100g\n\n香りのよい煎茶です。\n")
PRODUCT = "---\ntitle: {}\nsku: {}\nregular_price: {}\n{}---\n\n# {}\n\n説明です。\n"


def goods(name, sku, price, more=""):
    write(os.path.join(S, "商品", name + ".md"), PRODUCT.format(name, sku, price, more, name))


goods("急須", "POT-1", 3000, "date: 2026-12-01\n")
goods("鉄瓶", "POT-2", 5000, "manage_stock: true\n")
goods("ダウンロードの本", "BOOK", 500, "free_shipping: true\n")
goods("値段なし", "X-1", "未定")
goods("双子 1", "TWIN", 100)
goods("双子 2", "twin", 100)
goods("下書きの品", "DRAFT", 100, "draft: true\n")
goods('<b>"品"', "HTML", 100) if os.name != "nt" else goods("品", "HTML", 100)
write(os.path.join(S, "記事", "お知らせ.md"), "---\ntitle: お知らせ\ndate: 2026-12-02\n---\n\n# お知らせ\n\n[緑茶](../商品/緑茶-100g.md)\n")
r = site.build(S, O)
data = everything(O)
HERE = "https://www.example.jp/officepress-shop/"
page = read(os.path.join(O, "商品", "緑茶-100g.html"))
check("<del>標準価格 1,200円</del> <ins>セール価格 980円</ins>" in page and f'action="{HERE}add"' in page and 'name="sku" value="P0001"' in page and
      page.index("</h1>") < page.index("officepress-shop") < page.index("<p>香り") and "<script" not in page.replace('<script type="application/ld+json">', ""), page)
check("商品一覧" in page and "一律 600円(商品の合計が 10,000円以上のときは無料)" in page, "the way and the shipping")
for word in ("サンプル銀行", "0000000", "officepress-members", "_catalog", "boss@example.jp", "プラグイン"):
    check(word.encode() not in data, f"{word} is on the public site")
law = html.unescape(read(os.path.join(O, "特定商取引法.html")))
for word in ("サンプル商事株式会社", "山田 花子", "千代田区サンプル町 1-2-3", "03-0000-0000", "7 日以内に、お振り込み", "3 日以内に発送します", '"電話" でご連絡', "振込手数料は、お客様", "600円", "海外には"):
    check(word in law, word)
shown = read(os.path.join(O, "商品", "index.html"))
check(all(x in shown for x in ("緑茶 100g", "急須", "ダウンロードの本", "980円")) and not any(x in shown for x in ("値段なし", "双子", "下書き", "<b>")), shown)
check("急須" not in read(os.path.join(O, "archive.html")) + read(os.path.join(O, "feed.xml")) + read(os.path.join(O, "index.html")), "a product is not a post")
check(all(x in read(os.path.join(O, "sitemap.xml")) for x in (quote("商品/index.html"), quote("商品/急須.html"))), "the sitemap")
bad = [w for w in r.warnings if "商品として売れない" in w]
check(len(bad) == 3 and any("値段なし" in w and "未定" in w for w in bad) and sum("2 つあります" in w for w in bad) == 2, r.warnings)
check("officepress-shop" not in read(os.path.join(O, "商品", "値段なし.html")), "no price: no button")
cat = json.loads(r.shop[sh.CATALOG])
check(set(cat) == {"P0001", "POT-1", "POT-2", "BOOK", "HTML"} and cat["P0001"]["price"] == 980 and cat["P0001"]["tax_rate"] == 8, cat)
check(site.build(S, O).shop == r.shop and everything(O) == data, "the same again")
# in every design that comes with aiseed press
for design in [d if isinstance(d, str) else getattr(d, "id", None) or d.name for d in look.list_designs()]:
    D = os.path.join(root, "design-" + str(design))
    shutil.copytree(S, D)
    look.use_design(D, design)
    x = site.build(D, os.path.join(root, "design-out"))
    check("お買い物カゴに追加" in read(os.path.join(root, "design-out", "商品", "緑茶-100g.html")) and x.unknown_marks == [], design)
# without a server: the price only. Off: ordinary pages
for conf, on in ((CONF + 'フォームの送り先 = ""\n', True), (CONF.replace('"folder"', '"cloudflare"'), True), (CONF.replace("https:", "http:"), True), (CONF, False)):
    write(TOML, conf)
    sh.save(S, dataclasses.replace(FULL, on=on))
    x = site.build(S, os.path.join(root, "o2"))
    page = read(os.path.join(root, "o2", "商品", "緑茶-100g.html"))
    full = conf.startswith(CONF) and on
    check(("980円" in page) == on and ("お買い物カゴ" in page) == full and bool(x.shop) == full and os.path.exists(os.path.join(root, "o2", "特定商取引法.html")) == full, (conf, on))
write(TOML, CONF)
sh.save(S, FULL)

if os.name == "nt":
    print("shop: the server part is skipped (a server is Linux)")
    sys.exit(0)

# ---------------------------------------------------------------- the server
p = site.publish(S)
check(p.status == "published" and any("お買い物カゴは使えません" in w for w in p.warnings), (p.error, p.warnings))
P = os.path.join(W, sh.PRIVATE_DIR)
check(sorted(os.listdir(P)) == [".site-files", sh.CATALOG, sh.FRAME] and os.stat(P).st_mode & 0o777 == 0o700 and ops._changes(W, site.load_settings(W)) == {}, os.listdir(P))
mails: list = []


class Smtp(socketserver.StreamRequestHandler):
    def handle(self):
        self.wfile.write(b"220 test\r\n")
        to = []
        while line := self.rfile.readline().decode().strip():
            word = line.split(" ")[0].upper()
            if word == "DATA":
                self.wfile.write(b"354 go\r\n")
                data = b""
                while not data.endswith(b"\r\n.\r\n"):
                    data += self.rfile.readline()
                mails.append((to, email.message_from_bytes(data[:-3].replace(b"\r\n..", b"\r\n."), policy=email.policy.default)))
                to = []
            elif word == "RCPT":
                to.append(line.split("<")[1].split(">")[0])
            self.wfile.write(b"221 bye\r\n" if word == "QUIT" else b"250 ok\r\n")
            if word == "QUIT":
                return


smtp = socketserver.ThreadingTCPServer(("127.0.0.1", 0), Smtp)
threading.Thread(target=smtp.serve_forever, daemon=True).start()
MAILCONF = os.path.join(home, ".config", "officepress", "メール.toml")
write(MAILCONF, f'サーバー = "127.0.0.1"\nポート = {smtp.server_address[1]}\n暗号化 = "なし"\n差出人 = "サンプル商店 <web@example.jp>"\n')
rec = inq.Receiver(W)
server = inq.make_server(rec, port=0)
threading.Thread(target=server.serve_forever, daemon=True).start()
n_ip, lock = [0], threading.Lock()


def ask(method, path="", values=None, cookie="", ip=None, **head):
    with lock:
        n_ip[0] += 1
        k = n_ip[0]
    con = http.client.HTTPConnection("127.0.0.1", server.server_address[1], timeout=60)
    head = {k.replace("_", "-"): v for k, v in head.items()}
    head["X-Forwarded-For"] = ip or f"192.0.{k // 250}.{k % 250}"
    if cookie:
        head["Cookie"] = "other=1; " + cookie
    if values is not None:
        head["Content-Type"] = "application/x-www-form-urlencoded"
    con.request(method, "/officepress-shop/" + path, urlencode(values) if values is not None else None, head)
    a = con.getresponse()
    body = a.read().decode("utf-8", "replace")
    check(a.getheader("Cache-Control") == "no-store" and a.getheader("X-Robots-Tag") == "noindex"
          and a.getheader("Referrer-Policy") == ("no-referrer" if path.startswith("order") else "same-origin"), a.getheaders())
    return a.status, a.getheader("Location") or "", body, a.getheader("Set-Cookie") or ""


def wait(fn):
    for _ in range(400):
        if fn():
            return
        threading.Event().wait(0.05)
    check(False, "nothing came")


def fields(page, action):
    """The hidden fields of the form `action` in a page."""
    form = re.search(rf'<form action="{re.escape(HERE + action)}".*?</form>', page, re.S).group(0)
    return {html.unescape(k): html.unescape(v) for k, v in re.findall(r'<input type="hidden" name="([^"]*)" value="([^"]*)">', form)}


def cart(*items):
    return od.cookie(list(items)).split(";")[0]


def stock():
    return od._state(bare)["stock"]


def set_stock(sku, n):
    site.set_stock(S, sku, stock().get(sku, 0), n)


def orders():
    return od.stored(bare)


def settled(id, n):
    """The order when `n` of its mails are done."""
    wait(lambda: len(od._get(bare, id)["mails"]) >= n)
    return od._get(bare, id)


# -- the cart
status, _t, body, _c = ask("GET")
check(status == 200 and "お買い物カゴは空です" in body and 'class="site-nav"' in body and "OFFICEPRESS-MEMBER" not in body, body)
check("在庫切れ" in ask("GET", cookie=cart(("P0001", 1)))[2], "nothing in stock before somebody counts")
set_stock("P0001", 5)
set_stock("POT-2", 1)
status, to, _b, ck = ask("POST", "add", {"sku": "P0001", "quantity": "2"}, Origin="https://elsewhere.example", Sec_Fetch_Site="cross-site")
check((status, to) == (303, HERE) and all(x in ck for x in ("__Host-officepress-cart=", "Secure", "HttpOnly", "SameSite=Lax", "Path=/")), (status, to, ck))
ck = ck.split(";")[0]
ck = ask("POST", "add", {"sku": "POT-1", "quantity": "１"}, cookie=ck)[3].split(";")[0]
body = ask("GET", cookie=ck)[2]
check(all(x in body for x in ("1,960円", "3,000円", "4,960円", "5,560円", "10% 対象 3,600円(消費税 327円)", "8% 対象 1,960円(消費税 145円)", "購入手続きに進む")), body)
check(od.read_cookie({"Cookie": ask("POST", "update", {"sku0": "P0001", "qty0": "0", "sku1": "POT-1", "qty1": "3"}, cookie=ck)[3]}) == [("POT-1", 3)], "the number 0 takes it out")
status, _t, body, new = ask("GET", cookie=cart(("P0001", 50), ("GONE", 1)))
check("在庫は 5 です" in body and "いまは売っていない" in body and od.read_cookie({"Cookie": new}) == [("P0001", 5)], body)
for sku, n, words in (("NO", "1", "売っていません"), ("DRAFT", "1", "売っていません"), ("P0001", "0", "1 以上"), ("P0001", "x", "1 以上"), ("P0001", "-1", "1 以上")):
    check(words in ask("POST", "add", {"sku": sku, "quantity": n})[2], (sku, n))
for bad in ("__Host-officepress-cart=" + x for x in ("", "!!!", "YQ", "a" * 3000, "5pel5pys", "UDAwMDE9OTk5")):
    check(ask("GET", cookie=bad)[0] == 200, bad)

# -- 購入手続き and the last page
WHO = {"name": "佐藤 [_body] <b>太郎</b>", "postcode": "１００ー０００１", "pref": "東京都", "address": "千代田区千代田1-1", "building": "", "phone": "０９０-0000-0000",
       "mail": "Taro@Example.net", "memo": "午後に\nお願いします", "consent": "1"}
status, _t, body, _c = ask("GET", "checkout", cookie=ck)
check(status == 200 and "<option>沖縄県</option>" in body and "書面の代わりに" in body and body.count("<option") == 48, body)
check("お買い物カゴは空です" in ask("GET", "checkout")[2], "nothing to buy")
for change, words in (({"name": " "}, "お名前を入れて"), ({"postcode": "1234"}, "7 桁"), ({"pref": "江戸"}, "都道府県を選んで"), ({"address": ""}, "市区町村と番地を"),
                      ({"phone": "12"}, "市外局番"), ({"mail": "a@b"}, "メールアドレスを正しく"), ({"mail": "a@b.example\nBcc: x@y.example"}, "メールアドレスを正しく"),
                      ({"consent": ""}, "承諾してください"), ({"memo": "あ" * 1001}, "1000 文字まで")):
    for step in ("confirm", "place"):
        body = ask("POST", step, dict(WHO, **change, items="P0001=1"), cookie=ck)[2]
        check(words in body and "入力した内容を確かめて" in body and "注文内容の最終確認" not in body, (change, step))
check('value="千代田区千代田1-1"' in ask("POST", "confirm", dict(WHO, mail="x"), cookie=ck)[2], "what was typed stays")
check(ask("POST", "confirm", WHO, cookie=ck, Origin="https://elsewhere.example")[0] == 403 and ask("POST", "place", WHO, cookie=ck, Sec_Fetch_Site="cross-site")[0] == 403, "from another site")
check("購入手続き" in ask("POST", "confirm", dict(WHO, **{forms.TRAP: "x"}), cookie=ck)[2], "the trap")
status, _t, body, _c = ask("POST", "confirm", WHO, cookie=ck, Origin="https://www.example.jp", Sec_Fetch_Site="same-origin")
text = html.unescape(body)
due = datetime.datetime.now(datetime.timezone(datetime.timedelta(hours=9))).date() + datetime.timedelta(days=7)
for word in ("<h1 class=\"title\">注文内容の最終確認</h1>", ">注文する</button>", "5,560円", "緑茶 100g", "送料", "銀行振込(前払い)", "7 日以内に、お振り込み", od.day(due.isoformat()),
             "3 日以内に発送します", "8 日以内に", "振込手数料は", "100-0001", "千代田区千代田1-1", "特定商取引法", "お支払いが必要です", "サンプル商事株式会社"):
    check(word in text, word)
check("<b>太郎" not in body and "サンプル銀行" not in body and orders() == [], "nothing is ordered yet")
F = fields(body, "place")
check(F["items"] == "P0001=2,POT-1=1" and F["mail"] == "taro@example.net" and F["phone"] == "090-0000-0000", F)
check("千代田区" in ask("POST", "checkout", fields(body, "checkout"), cookie=ck)[2], "back to the fields")

# -- the order
before = stock()
status, to, _b, new = ask("POST", "place", dict(F, price="1", total="1"), cookie=ck)
check(status == 303 and to.startswith(HERE + "order?key=1001.") and "Max-Age=0" in new, (status, to, new))
o = settled(1001, 2)
check((o["total"], o["subtotal"], o["shipping"], o["state"], o["due"], o["taken"]) == (5560, 4960, 600, "on-hold", due.isoformat(), {"P0001": 2}), o)
check(stock() == dict(before, P0001=3) and F["token"] not in json.dumps(o) and os.stat(od._path(bare, 1001)).st_mode & 0o777 == 0o600, stock())
check(ask("POST", "place", F, cookie=ck)[1] == to and len(orders()) == 1 and stock()["P0001"] == 3 and len(mails) == 2, "a second press is the same order")
body = html.unescape(ask("GET", to[len(HERE):])[2])
check("注文を完了しました" in body and BANK in body and "5,560円" in body and "1001" in body and "千代田1-1" not in body, body)
KEY = to[len(HERE):]
for bad in ("order", "order?key=", "order?key=1001", "order?key=1001.", KEY[:-1], KEY.replace("1001", "1002"), "order?key=../shop.x", "order?key=shop." + F["token"]):
    check(ask("GET", bad)[0] == 404, bad)
got = {m[1]["Subject"].split("]")[1][:6]: m for m in mails}
to1, m1 = got[" ご注文を受"]
text = m1.get_content().replace("\r\n", "\n")
check(to1 == ["taro@example.net"] and m1["Reply-To"] == "shop@example.jp" and "[_body]" in text and text.count("ご注文ありがとうございます") == 1, text)
for word in (BANK, "ご注文番号: 1001", "980円 × 2 = 1,960円", "合計: 5,560円", od.day(due.isoformat()), "〒100-0001", "8 日以内に", "サンプル商事株式会社"):
    check(word in text, word)
to2, m2 = got[" 新規注文:"]
check(to2 == ["boss@example.jp"] and "千代田" not in str(m2.get_content()) and "5,560円" in m2.get_content(), m2)

# -- nothing that the browser says is believed
for change, words in (({"seen": "0" * 64}, "もう一度"), ({"items": "P0001=1"}, "もう一度"), ({"token": "1-" + "a" * 32}, "もう一度"), ({"token": ""}, "もう一度"),
                      ({"token": f"99999999999-{'a' * 32}"}, "もう一度"), ({"items": "NO=1"}, "売っていない"), ({"items": ""}, "購入手続き")):
    x = dict(F, token=od.new_token())
    x.update(change)
    status, _t, body, _c = ask("POST", "place", x, cookie=ck)
    check(status == 200 and words in body and len(orders()) == 1, (change, body[-1500:]))
# a price that changes while the last page is open: shown again, with the new one, and not ordered
ops.set_article_meta(S, rel, product={"sale_price": ""})
check(site.publish(S).status == "published", "publish")
x = dict(F, token=od.new_token())
status, _t, body, _c = ask("POST", "place", x, cookie=ck)
check(status == 200 and "もう一度、内容を確かめて" in body and "2,400円" in body and len(orders()) == 1, body)
x = fields(body, "place")
# and a condition that changes
sh.save(S, dataclasses.replace(FULL, ship_days=5))
site.publish(S)
status, _t, body, _c = ask("POST", "place", x, cookie=ck)
check(status == 200 and "5 日以内に発送します" in body and len(orders()) == 1, body)
check(ask("POST", "place", fields(body, "place"), cookie=ck)[0] == 303 and orders()[0]["total"] == 6000 and orders()[0]["ship_days"] == 5, orders()[0])
settled(1002, 2)
check(orders()[1]["total"] == 5560 and orders()[1]["ship_days"] == 3, "the first order stays as it was")


# ---------------------------------------------------------------- many at once
def at_once(jobs):
    out, gate = [None] * len(jobs), threading.Barrier(len(jobs))

    def one(i):
        gate.wait()
        out[i] = jobs[i]()
    ts = [threading.Thread(target=one, args=(i,)) for i in range(len(jobs))]
    [t.start() for t in ts]
    [t.join() for t in ts]
    return out


def ready(items, i):
    body = ask("POST", "confirm", dict(WHO, mail=f"b{i}@example.net"), cookie=cart(*items))[2]
    return fields(body, "place")


# 16 people, the last kettle; then 16 people with 1 to 3 teas each, and 7 teas
n = len(orders())
sent = [ready([("POT-2", 1)], i) for i in range(16)]
r = at_once([lambda f=f: ask("POST", "place", f) for f in sent])
check([a[0] for a in r].count(303) == 1 and sum("在庫切れ" in a[2] and "注文は受け付けていません" in a[2] for a in r) == 15 and stock()["POT-2"] == 0 and len(orders()) == n + 1,
      ([a[0] for a in r], stock()))
set_stock("P0001", 7)
sent = [ready([("P0001", 1 + i % 3), ("POT-1", 1)], 20 + i) for i in range(16)]
r = at_once([lambda f=f: ask("POST", "place", f) for f in sent])
sold = sum(o["taken"]["P0001"] for o in orders()[:[a[0] for a in r].count(303)])
check(stock()["P0001"] == 7 - sold >= 0 and sold >= 5 and len({o["id"] for o in orders()}) == len(orders()), (stock(), sold))
# one person who presses eight times
set_stock("P0001", 50)
n, f = len(orders()), ready([("P0001", 1)], 40)
r = at_once([lambda: ask("POST", "place", f) for _ in range(8)])
check(len({a[1] for a in r}) == 1 and r[0][0] == 303 and len(orders()) == n + 1 and stock()["P0001"] == 49, ([a[:2] for a in r], stock()))
# the shop counts while people buy: nobody's change is lost
set_stock("P0001", 40)
sent = [ready([("P0001", 1)], 50 + i) for i in range(8)]


def count():
    for _ in range(200):
        try:
            was = stock()["P0001"]
            return site.set_stock(S, "P0001", was, was + 100)
        except site.SiteError as e:
            check("変わっています" in str(e), e)
    check(False, "never")


r = at_once([lambda f=f: ask("POST", "place", f) for f in sent] + [count])
check(all(a[0] == 303 for a in r[:-1]) and stock()["P0001"] == 132, stock())
for o in orders():
    settled(o["id"], 2)
check(all(m[2] == "sent" for o in orders() for m in o["mails"]) and len(mails) == 2 * len(orders()), "every mail")
# too many from one address
f = [ready([("BOOK", 1)], 70 + i) for i in range(12)]
r = [ask("POST", "place", x, ip="198.51.100.7") for x in f]
check([a[0] for a in r] == [303] * 10 + [200] * 2 and "多すぎます" in r[-1][2], [a[0] for a in r])
check(orders()[0]["shipping"] == 0 and orders()[0]["total"] == 500, "nothing to send, no fee")
for o in orders():
    settled(o["id"], 2)

# ---------------------------------------------------------------- what the shop does
found = site.list_orders(S)
check([o["id"] for o in found] == sorted((o["id"] for o in found), reverse=True) and not any(k in found[0] for k in ("key", "ip", "agent")), found[0])
today = datetime.datetime.now(datetime.timezone(datetime.timedelta(hours=9))).date()


def change(id, was, to, **kw):
    n = len(mails)
    r = site.change_order(S, id, was, to, **kw)
    return r, mails[n:]


for bad in (("on-hold", "completed", {}), ("on-hold", "refunded", {}), ("on-hold", "processing", {}), ("on-hold", "processing", {"paid": "12/27"}),
            ("on-hold", "processing", {"paid": str(today + datetime.timedelta(days=2))}), ("on-hold", "processing", {"paid": "2026-01-01"}),
            ("processing", "completed", {}), ("on-hold", "nothing", {}), ("x", "on-hold", {})):
    refused(site.change_order, S, 1001, bad[0], bad[1], **bad[2])
check(orders()[-1]["state"] == "on-hold", "nothing changed")
r, sent = change(1001, "on-hold", "processing", paid=str(today), note="ありがとうございます。")
o = od._get(bare, 1001)
text = sent[0][1].get_content().replace("\r\n", "\n")
check(r == {"state": "processing", "failed": ""} and o["paid"] == str(today) and o["log"][-1][1:] == ["processing", "山田 花子"] and o["mails"][-1][1:] == ["processing", "sent"], o)
# article 37 of the rules of the act: these six
for word in ("ご注文を承諾します", "サンプル商事株式会社", "千代田区サンプル町 1-2-3", "03-0000-0000", "受け取った金額: 5,560円", f"受け取った日: {od.day(str(today))}",
             "緑茶 100g(P0001)\n  980円 × 2", f"{od.day(str(today + datetime.timedelta(days=3)))}までに発送します", "ありがとうございます。"):
    check(word in text, (word, text))
check("もう「処理中」に変わって" in refused(site.change_order, S, 1001, "on-hold", "processing", paid=str(today)), "two people at once")
check("処理中" in ask("GET", KEY)[2] and "サンプル銀行" not in ask("GET", KEY)[2], "the page of the customer")
r, sent = change(1001, "processing", "completed", note="送り状の番号: 1234-5678")
check("1234-5678" in sent[0][1].get_content() and "発送しました" in sent[0][1]["Subject"] and od._get(bare, 1001)["sent"] == str(today), sent)
check(change(1001, "completed", "processing")[1] == [] and od._get(bare, 1001)["sent"] == "", "a slip of the hand: nobody is told")
had = stock()["P0001"]
check("返金の方法" in refused(site.change_order, S, 1001, "processing", "refunded"), "how the money goes back")
r, sent = change(1001, "processing", "refunded", note="12 月 28 日に、お振り込みの口座へ返します。", restock=True)
check("返金の方法: 12 月 28 日に" in sent[0][1].get_content() and stock()["P0001"] == had + 2 and od._get(bare, 1001)["taken"] == {}, stock())
for to in od.STATES:
    refused(site.change_order, S, 1001, "refunded", to, restock=True)
check(stock()["P0001"] == had + 2, "the goods come back once")
# cancelled, with and without the goods, and taken back
kettle = next(o for o in orders() if "POT-2" in o["taken"])["id"]
change(kettle, "on-hold", "cancelled", restock=True, mail=False)
check(stock()["POT-2"] == 1 and len(od._get(bare, kettle)["mails"]) == 2, "back in the shop, and nobody is told")
change(kettle, "cancelled", "on-hold", mail=False)
check(stock()["POT-2"] == 0 and od._get(bare, kettle)["taken"] == {"POT-2": 1}, "taken again")
change(kettle, "on-hold", "cancelled", restock=True, mail=False)
set_stock("POT-2", 0)
check("在庫切れ" in refused(site.change_order, S, kettle, "cancelled", "on-hold") and od._get(bare, kettle)["state"] == "cancelled", "somebody else has it")
had = stock()["P0001"]
r, sent = change(1002, "on-hold", "cancelled")
check(stock()["P0001"] == had and "お振り込みにならないで" in sent[0][1].get_content(), "the goods are not back")
change(1002, "cancelled", "on-hold")
check(stock()["P0001"] == had, "so they are not taken a second time")
# a mail that cannot go: the state is kept, the reason is told, and it can be sent again
good = read(MAILCONF)
write(MAILCONF, good.replace(str(smtp.server_address[1]), "1"))
r, _s = change(1002, "on-hold", "processing", paid=str(today))
check(r["state"] == "processing" and r["failed"] and od._get(bare, 1002)["state"] == "processing", r)
write(MAILCONF, good)
n = len(mails)
check(site.resend_order(S, 1002)["failed"] == "" and "承諾" in mails[n][1]["Subject"], "again")
# deleted for good: not what is open. A number is never used again
refused(site.delete_orders, S, [1002])
check(site.delete_orders(S, [1001, 424242]) == 1, "one was there")
check(od._get(bare, 1001) is None and ask("GET", KEY)[0] == 404, "gone")
top = max(o["id"] for o in orders())
change(top, "on-hold", "cancelled", mail=False)
site.delete_orders(S, [top])
check(int(ask("POST", "place", ready([("BOOK", 1)], 90))[1].split("key=")[1].split(".")[0]) == top + 1, "the next number")
settled(top + 1, 2)
for bad in (("P0001", stock()["P0001"], -1), ("P0001", stock()["P0001"], "5"), ("P0001", stock()["P0001"], True), ("P0001", 9999, 5), ("a=b", 0, 5), ("NEW", 1, 5)):
    refused(site.set_stock, S, *bad)
# the file of the stock is damaged: no order, and nothing starts again from the first number
f, keep = ready([("P0001", 1)], 91), read(os.path.join(od.store_path(bare), od.STATE_FILE))
write(os.path.join(od.store_path(bare), od.STATE_FILE), "{")
n = len(orders())
check(ask("POST", "place", f)[0] == 500 and len(orders()) == n and "読めません" in refused(site.list_stock, S), "damaged")
write(os.path.join(od.store_path(bare), od.STATE_FILE), keep)
# the order cannot be written: the goods are still there
real, inq._write = inq._write, lambda path, item: real(path, item) if path.endswith(od.STATE_FILE) else (_ for _ in ()).throw(OSError("full"))
had = stock()
refused(od.place, bare, FULL, cat, [("P0001", 1)], {"name": "x"}, od.new_token(), datetime.datetime.now(), kind=OSError)
inq._write = real
check(stock() == had, "the disk is full")
for place in (OUT, W, bare, S):
    data = everything(place)
    check(b"taro@example.net" not in data and "千代田区千代田".encode() not in data, f"a customer is in {place}")


# ---------------------------------------------------------------- over ssh, and on the command line
class Stdin:
    def __init__(self, data):
        self.buffer = io.BytesIO(data)


def shell(who, cmd, data=b""):
    out, err, old = io.StringIO(), io.StringIO(), sys.stdin
    sys.stdin = Stdin(data)
    try:
        with redirect_stdout(out), redirect_stderr(err):
            rc = srv.shell(who, bare, W, cmd)
    finally:
        sys.stdin = old
    return rc, out.getvalue(), err.getvalue()


srv._save_writers(bare, {k: {"名前": n, "メール": f"{k}@example.jp", "役割": role, "鍵": "SHA256:" + k} for k, n, role in (
    ("a", "店長", "管理者"), ("e", "田中", "編集者"), ("t", "鈴木", "投稿者"), ("k", "木村", "寄稿者"))})
for who in "tk":
    for word in ("list", "stock", "delete 1002"):
        rc, out, err = shell(who, "officepress-orders " + word)
        check(rc == 126 and not out and "管理者、編集者だけ" in err, (who, word, err))
for who in "ae":
    rc, out, _e = shell(who, "officepress-orders list")
    check(rc == 0 and len(json.loads(out)) == len(orders()), who)
rc, out, err = shell("e", "officepress-orders change", json.dumps({"id": 1002, "from": "processing", "to": "completed", "mail": False}).encode())
check(rc == 0 and od._get(bare, 1002)["log"][-1][2] == "田中", (rc, out, err))
for bad in ("", " list x", " change", " change x", " set-stock", " resend", " delete", " delete ../../x", " read"):
    rc, out, _e = shell("a", "officepress-orders" + bad, b"[1]")
    check(rc == 1 and not out, bad)
os.remove(srv.writers_path(bare))


def cli(*args):
    r = subprocess.run([sys.executable, "-m", "officepress", *args], capture_output=True, text=True, encoding="utf-8")
    return r.returncode, r.stdout + r.stderr


check(cli("stock", S, "POT-2", "4") == (0, "POT-2  4\n") and "POT-2  5,000円  4  鉄瓶" in cli("products", S)[1], cli("products", S))
check("1002  completed" in cli("orders", S, "--state", "completed")[1] and "processing" in cli("order", S, "1002", "processing")[1], "the state")
check(cli("order-delete", S, "1002")[0] != 0, "open")
# off again: no cart, and the files for the server are gone. The orders stay
n = len(orders())
site.set_plugin(S, "shop", False)
check(site.publish(S).status == "published" and ask("GET")[0] == 404 and os.listdir(P) == [".site-files"] and len(orders()) == n, os.listdir(P))
check("お買い物カゴ" not in read(os.path.join(OUT, "商品", "緑茶-100g.html")) and not os.path.exists(os.path.join(OUT, "特定商取引法.html")), "off")
server.shutdown()
print("shop: ok")
