"""The orders of the plugin ショップ (`_shop`), on the server: the cart, the last page before an order, the
order itself, the stock, and the mails.

`officepress receive` (`_inquiries`) answers under `/officepress-shop/`. The cart is a cookie with SKUs
and numbers. What a browser sends is never a price: `_shop.quote` takes the prices from the catalog
that the last publish made. The last page shows the whole purchase, and the browser sends back a hash
of it; if a price, the shipping or a condition is another one by then, the page is shown again and
nothing is ordered. The page also has a token, so that a second press gives the same order.

The orders are files in `<repository without .git>.注文/`, one for each, next to the bare repository:
they hold names and addresses, so they are never in git, in the site folder or on the site.
`shop.json` there has the numbers in stock and the next number of an order. One lock is around every
change of these files, so two buyers of the last piece come one after the other.

The states are those of WooCommerce for a bank transfer: on-hold (the order is there, the money is
not), processing (paid), completed (sent), cancelled, refunded. Stock is taken when the order is made.
"""

from __future__ import annotations

import base64
import binascii
import datetime as _dt
import hashlib
import json
import os
import re
import secrets
import sys
import threading
import time
import unicodedata
from urllib.parse import parse_qs, urlsplit

from . import _forms as forms
from . import _inquiries as inq
from . import _mailcheck as check
from . import _members as members
from . import _shop as shop
from . import _siteops as ops
from . import site as _site

SiteError = ops.SiteError
yen = shop.yen
_esc = _site._esc

STATES = {"on-hold": "保留中", "processing": "処理中", "completed": "完了", "cancelled": "キャンセル済み", "refunded": "返金済み"}
# where an order can go from each state. Back to the one before is for a slip of the hand
NEXT = {"on-hold": ("processing", "cancelled"), "processing": ("completed", "refunded", "on-hold"), "completed": ("refunded", "processing"),
        "cancelled": ("on-hold",), "refunded": ()}
TOLD = {("on-hold", "processing"), ("processing", "completed"), ("on-hold", "cancelled"), ("processing", "refunded"), ("completed", "refunded")}
GONE = ("cancelled", "refunded")            # the goods stay in the shop, or come back
FIRST_NUMBER = 1001
STATE_FILE = "shop.json"
COOKIE, CART_DAYS = "__Host-officepress-cart", 7
TOKEN_SECONDS = 86400                       # the last page before an order is good for so long
PER_ADDRESS, PER_MAILBOX = (10, 3600), (5, 3600)
MAX_LIST, MAX_STOCK = 1000, 1_000_000
CONSENT = ("代金の受け取りを確かめた後の、ご注文を承諾したことのお知らせを、書面の代わりに、電子メールで受け取ります。"
           "お知らせは、メールの本文に文字で書いて送ります(添付ファイルはありません)。印刷できます。")
PREFECTURES = ("北海道 青森県 岩手県 宮城県 秋田県 山形県 福島県 茨城県 栃木県 群馬県 埼玉県 千葉県 東京都 神奈川県 新潟県 富山県 石川県 福井県 山梨県 長野県 "
               "岐阜県 静岡県 愛知県 三重県 滋賀県 京都府 大阪府 兵庫県 奈良県 和歌山県 鳥取県 島根県 岡山県 広島県 山口県 徳島県 香川県 愛媛県 高知県 福岡県 "
               "佐賀県 長崎県 熊本県 大分県 宮崎県 鹿児島県 沖縄県").split()


# ---------------------------------------------------------------- the store


def store_path(repo: str) -> str:
    return inq.store_path(repo).removesuffix(".問い合わせ") + ".注文"


def _locked(repo: str):
    return members.locked_folder(store_path(repo))


def _state(repo: str) -> dict:
    """{"next": number, "stock": {sku: number}}. A file that cannot be read stops the shop: with an
    empty one, everything would look sold out and the numbers of the orders would start again."""
    path = os.path.join(store_path(repo), STATE_FILE)
    if not os.path.isfile(path):
        return {"next": FIRST_NUMBER, "stock": {}}
    try:
        return inq._read(path)
    except ValueError:
        raise SiteError(f"{path} を読めません")


def _keep_state(repo: str, st: dict):
    inq._write(os.path.join(store_path(repo), STATE_FILE), st)


def _path(repo: str, id) -> str:
    if not re.fullmatch(r"[0-9]{1,9}", str(id)):
        raise SiteError(f"注文番号の形が正しくありません: {str(id)[:40]}")
    return os.path.join(store_path(repo), f"{int(id)}.json")


def _get(repo: str, id) -> dict | None:
    try:
        return inq._read(_path(repo, id))
    except (SiteError, OSError, ValueError):
        return None


def stored(repo: str, since: str = "") -> list:
    """The orders on this machine, the newest first (at most `MAX_LIST`); only down to the date `since`."""
    d = store_path(repo)
    names = [n[:-5] for n in os.listdir(d) if re.fullmatch(r"[0-9]{1,9}\.json", n)] if os.path.isdir(d) else []
    out = []
    for n in sorted(names, key=int, reverse=True)[:MAX_LIST]:
        o = _get(repo, n)
        if o and since and o["date"] < since:
            break
        out += [o] if o else []
    return out


def _take(st: dict, wanted: dict, titles: dict) -> str:
    """Takes `wanted` ({sku: number}) out of the stock, all or nothing. Returns why it cannot, or ""."""
    for sku, n in wanted.items():
        left = st["stock"].get(sku, 0)
        if left < n:
            return f"「{titles.get(sku, sku)}」は、在庫が足りません(残り {max(left, 0)})。" if left > 0 else f"「{titles.get(sku, sku)}」は、在庫切れです。"
    for sku, n in wanted.items():
        st["stock"][sku] -= n
    return ""


def by_token(repo: str, token: str, now: float) -> dict | None:
    """The order that this token made. Tokens are short-lived, so only the new orders are read."""
    # two days: the date of an order is in the time of the site, `now` is not
    since = _dt.datetime.fromtimestamp(now - 2 * TOKEN_SECONDS - 86400).strftime("%Y-%m-%d")
    return next((o for o in stored(repo, since) if check.matches(token, o["key"])), None)


def place(repo: str, c, products: dict, items: list, who: dict, token: str, when: _dt.datetime, ip: str = "", agent: str = "") -> tuple:
    """Makes the order: (order, True if it is new, why there is none). Everything is in the lock."""
    q = shop.quote(items, products, c)
    wanted = {sku: n for sku, n in items if products[sku]["manage_stock"]}
    with _locked(repo):
        old = by_token(repo, token, time.time())
        if old:
            return old, False, ""
        st = _state(repo)
        no = _take(st, wanted, {x["sku"]: x["title"] for x in q["lines"]})
        if no:
            return None, False, no
        id = st["next"]
        while os.path.exists(_path(repo, id)):
            id += 1
        date = f"{when:%Y-%m-%d %H:%M:%S}"
        order = {"id": id, "date": date, "state": "on-hold", "key": check.kept(token), **who, **q, "taken": wanted,
                 "due": f"{when + _dt.timedelta(days=c.pay_days):%Y-%m-%d}", "ship_days": c.ship_days, "paid": "", "sent": "",
                 "consent": CONSENT, "terms": [list(x) for x in shop.terms(c)], "log": [[date, "on-hold", ""]], "mails": [], "ip": ip, "agent": agent[:300]}
        # the stock first: if the machine stops between the two files, too little is sold and not too much
        before = _state(repo)
        _keep_state(repo, dict(st, next=id + 1))
        try:
            inq._write(_path(repo, id), order)
        except OSError:
            _keep_state(repo, before)
            raise
    return order, True, ""


# ---------------------------------------------------------------- the mails


def lines_text(o: dict) -> str:
    out = [f"ご注文番号: {o['id']}", f"ご注文日: {o['date'][:10]}", ""]
    for x in o["lines"]:
        out += [f"{x['title']}({x['sku']})", f"  {yen(x['price'])} × {x['qty']} = {yen(x['sum'])}"]
    out += ["", f"小計: {yen(o['subtotal'])}", f"送料: {yen(o['shipping']) if o['shipping'] else '無料'}", f"合計: {yen(o['total'])}(税込)"]
    return "\n".join(out + [f"  うち {rate}% 対象 {yen(amount)}(消費税 {yen(tax)})" for rate, amount, tax in o["taxes"]])


def address_text(o: dict) -> str:
    return "\n".join(x for x in (f"〒{o['postcode']}", o["pref"] + o["address"], o["building"], f"{o['name']} 様", o["phone"]) if x)


def day(text: str) -> str:
    d = _dt.date.fromisoformat(text)
    return f"{d.year} 年 {d.month} 月 {d.day} 日"


def ship_by(o: dict) -> str:
    return day(f"{_dt.date.fromisoformat(o['paid']) + _dt.timedelta(days=o['ship_days']):%Y-%m-%d}")


def mail_text(s, c, o: dict, kind: str, note: str = "") -> tuple:
    """(the subject, the body) of the mail for the state `kind`, or of "notice" for the people of the shop."""
    site, note = s.title or s.url, note.strip()
    if kind == "notice":
        return f"[{site}] 新規注文: {o['id']}", (f"新しい注文がありました。\n\nご注文番号: {o['id']}\n注文した人: {o['name']}\n合計: {yen(o['total'])}\n"
                                             f"支払いの期限: {day(o['due'])}\n\n内容は、aiseed press の「注文」で読めます。")
    head = f"{o['name']} 様\n\n"
    words = dict(shop.terms(c))
    if kind == "on-hold":
        subject, body = "ご注文を受け付けました", (
            f"ご注文ありがとうございます。次の内容で受け付けました。\n\n{lines_text(o)}\n\n"
            f"【お振込先】\n{c.bank}\n\n{day(o['due'])}までに、合計 {yen(o['total'])}をお振り込みください。{c.extra}\n"
            f"入金を確かめた後に、ご注文を承諾したことをメールでお知らせし、{o['ship_days']} 日以内に発送します。\n\n【お届け先】\n{address_text(o)}\n\n"
            f"【返品とキャンセル】\n{words['返品とキャンセル']}")
    elif kind == "processing":
        # what article 13 of the act and article 37 of its rules ask for, when the money comes first
        subject, body = "ご入金を確かめ、ご注文を承諾しました", (
            f"代金を受け取りました。ご注文を承諾します。\n\n受け取った金額: {yen(o['total'])}\n受け取った日: {day(o['paid'])}\n"
            f"商品の引き渡し時期: {ship_by(o)}までに発送します。\n\n{lines_text(o)}\n\n【お届け先】\n{address_text(o)}")
    elif kind == "completed":
        subject, body = "商品を発送しました", f"次のご注文の商品を発送しました。\n\n{lines_text(o)}\n\n【お届け先】\n{address_text(o)}"
    elif kind == "cancelled":
        subject, body = "ご注文をキャンセルしました", f"次のご注文を、キャンセルしました。代金は、お振り込みにならないでください。\n\n{lines_text(o)}"
    else:
        # and article 38: the money that was received goes back, and how
        subject, body = "ご注文を取り消し、代金をお返しします", (
            f"次のご注文を取り消し、受け取った代金をお返しします。\n\n返金の方法: {note}\n受け取った金額: {yen(o['total'])}\n"
            f"受け取った日: {day(o['paid'])}\n\n{lines_text(o)}")
        note = ""
    foot = "\n".join(x for x in (c.seller, c.address, f"電話: {c.phone}", c.mail, s.url) if x)
    return f"[{site}] {subject}(ご注文番号 {o['id']})", head + (f"{note}\n\n" if note else "") + body + f"\n\n-- \n{foot}"


def _mail(s, c, o: dict, kind: str, note: str = "") -> str:
    """Sends one mail. Returns "sent", or the reason that it was not sent."""
    try:
        config = inq.mail_settings()
        if config is None:
            raise SiteError("サーバーに、メールを送る設定がありません")
        subject, body = mail_text(s, c, o, kind, note)
        reply = o["mail"] if kind == "notice" else c.mail
        # the whole text is one value: what a customer typed is never read as a mail-tag
        made = inq.make_mail(forms.Mail(to=c.notify if kind == "notice" else o["mail"], sender=c.sender, subject="[_subject]", body="[_body]",
                                        headers=f"Reply-To: {reply}"),
                             {"_subject": (subject, True), "_body": (body, True)}, config["差出人"])
        if made is None:
            raise SiteError("宛先がありません")
        inq.send_mail(config, *made)
        return "sent"
    except Exception as e:                  # the order is stored: a mail that fails must not lose it
        return (str(e) or type(e).__name__)[:300]


def _told(repo: str, id, date: str, kind: str, result: str):
    with _locked(repo):
        o = _get(repo, id)
        if o:
            o["mails"].append([date, kind, result])
            inq._write(_path(repo, id), o)


# ---------------------------------------------------------------- what the people of the shop do


def _ask(folder: str, *args: str, data=None):
    f = ops._repo_folder(folder)
    s = _site.load_settings(f)
    if ops._personal(s):
        raise SiteError("個人のサイトには、注文を受け取るサーバーがありません")
    by = ops.writer(f)["name"]              # only for a repository on this machine: a server knows who it is
    return inq.ask_server(f, s, "officepress-orders", lambda repo, work, a, d: command(repo, work, a, d, by), args, data)


WITH_DATA = ("change", "set-stock")


def command(repo: str, work: str, args: list, data=None, by: str = "") -> object:
    """What the app asks for: `list`, `stock`, `resend <number>`, `delete <number>...`, and with `data`
    `change` and `set-stock`. `by` is the writer, for the record of the order."""
    word, rest = (args[0], args[1:]) if args else ("", [])
    if word == "list" and not rest:
        # the token of the customer's page and the traces of the browser are of no use to a reader
        return [{k: v for k, v in o.items() if k not in ("key", "ip", "agent", "terms", "consent")} for o in stored(repo)]
    if word == "stock" and not rest:
        return _state(repo)["stock"]
    if word == "change" and not rest and isinstance(data, dict):
        return _change(repo, work, data, by)
    if word == "set-stock" and not rest and isinstance(data, dict):
        return _set_stock(repo, data)
    if word == "resend" and len(rest) == 1:
        return _resend(repo, work, rest[0])
    if word == "delete" and rest:
        return _delete(repo, rest)
    raise SiteError("officepress-orders は、list、stock、change、set-stock、resend、delete だけを受け付けます")


def _date(text) -> str:
    try:
        return _dt.date.fromisoformat(str(text)).isoformat()
    except ValueError:
        raise SiteError("入金日は、2026-12-31 の形で書いてください")


def _change(repo: str, work: str, d: dict, by: str) -> dict:
    s, c = _site.load_settings(work), shop.load(work)
    was, to, tell = d.get("from"), d.get("to"), bool(d.get("mail"))
    note = forms._clean(d.get("note"))[:2000]
    if was not in STATES or to not in NEXT[was]:
        raise SiteError("この注文ステータスには変えられません")
    if to == "refunded" and tell and not note:
        raise SiteError("返金の方法を書いてください。お客様へのメールに要ります")
    when = _site.site_now(s, None)
    paid = _date(d.get("paid")) if to == "processing" and was == "on-hold" else ""
    if paid > f"{when:%Y-%m-%d}":
        raise SiteError("入金日が、今日より後です")
    date = f"{when:%Y-%m-%d %H:%M:%S}"
    with _locked(repo):
        o = _get(repo, d.get("id"))
        if o is None:
            raise SiteError(f"注文がありません: {d.get('id')}")
        if o["state"] != was:
            raise SiteError(f"注文 {o['id']} は、もう「{STATES[o['state']]}」に変わっています。読み込み直してください")
        if paid and paid < o["date"][:10]:
            raise SiteError("入金日が、注文の日より前です")
        st = _state(repo)
        if to in GONE and d.get("restock"):
            for sku, n in o["taken"].items():
                st["stock"][sku] = st["stock"].get(sku, 0) + n
            o["back"], o["taken"] = o["taken"], {}
        elif was == "cancelled" and o.get("back"):
            no = _take(st, o["back"], {x["sku"]: x["title"] for x in o["lines"]})
            if no:
                raise SiteError(no)
            o["taken"] = o.pop("back")
        o["state"] = to
        o["log"].append([date, to, by[:100]])
        if was == "on-hold":
            o["paid"] = paid
        elif to == "on-hold":
            o["paid"] = ""
        o["sent"] = f"{when:%Y-%m-%d}" if to == "completed" else "" if to == "processing" else o["sent"]
        # fewer goods in the shop before the order says so, and more only after it: never sold twice
        if o["taken"]:
            _keep_state(repo, st)
            inq._write(_path(repo, o["id"]), o)
        else:
            inq._write(_path(repo, o["id"]), o)
            _keep_state(repo, st)
    failed = ""
    if tell and (was, to) in TOLD:
        r = _mail(s, c, o, to, note)
        _told(repo, o["id"], date, to, r)
        failed = "" if r == "sent" else r
        o = _get(repo, o["id"]) or o
    return {"state": to, "failed": failed}


def _resend(repo: str, work: str, id: str) -> dict:
    """The mail of the present state again, without the words that were added by hand."""
    s, c, o = _site.load_settings(work), shop.load(work), _get(repo, id)
    if o is None:
        raise SiteError(f"注文がありません: {id[:20]}")
    if o["state"] == "refunded":
        raise SiteError("返金のメールは、もう一度送れません")       # how the money goes back is not kept
    r = _mail(s, c, o, o["state"])
    _told(repo, o["id"], f"{_site.site_now(s, None):%Y-%m-%d %H:%M:%S}", o["state"], r)
    return {"state": o["state"], "failed": "" if r == "sent" else r}


def _delete(repo: str, ids: list) -> dict:
    """Deletes orders for good. Not those that are still open: their stock would be lost with them."""
    for i in ids:
        _path(repo, i)          # refuses what is not a number
    with _locked(repo):
        found = [o for o in (_get(repo, i) for i in ids) if o]
        for o in found:
            if o["state"] in ("on-hold", "processing"):
                raise SiteError(f"注文 {o['id']} は「{STATES[o['state']]}」なので、削除できません")
        for o in found:
            os.remove(_path(repo, o["id"]))
    return {"done": len(found)}


def _set_stock(repo: str, d: dict) -> dict:
    sku, was, to = str(d.get("sku", "")), d.get("from"), d.get("to")
    if not shop._SKU.match(sku) or type(to) is not int or not 0 <= to <= MAX_STOCK:
        raise SiteError(f"在庫数は、0 から {MAX_STOCK:,} までの数字で書いてください")
    with _locked(repo):
        st = _state(repo)
        now = st["stock"].get(sku, 0)
        if now != was:                      # an order came while somebody was counting
            raise SiteError(f"「{sku}」の在庫数が、{was} から {now} に変わっています。読み込み直して、もう一度入れてください")
        st["stock"][sku] = to
        _keep_state(repo, st)
    return {"sku": sku, "stock": to}


def list_orders(folder: str) -> list:
    """注文: the orders on the server, the newest first. Each has `id` (the number), `date`, `state` (`STATES`),
    `name`, `mail`, `phone`, `postcode`, `pref`, `address`, `building`, `memo`, `lines`, `subtotal`, `shipping`, `total`,
    `taxes` ([[rate, amount, tax in it]]), `due`, `paid`, `sent`, `log` ([[date, state, writer]]) and `mails`."""
    return _ask(folder, "list")


def change_order(folder: str, id: int, was: str, to: str, mail: bool = True, note: str = "", paid: str = "", restock: bool = False) -> dict:
    """Changes the state of an order that is `was` now. `paid`: the day the money came, for "processing".
    `restock`: puts the goods back into the stock ("cancelled", "refunded"). `note`: words for the mail to
    the customer. Returns `state` and `failed` (why the mail could not go, or "")."""
    return _ask(folder, "change", data={"id": id, "from": was, "to": to, "mail": mail, "note": note, "paid": paid, "restock": restock})


def resend_order(folder: str, id: int) -> dict:
    return _ask(folder, "resend", str(id))


def delete_orders(folder: str, ids: list) -> int:
    """Deletes orders that are completed, cancelled or refunded, for good."""
    return _ask(folder, "delete", *[str(i) for i in ids])["done"] if ids else 0


def list_stock(folder: str) -> dict:
    """在庫数: {sku: number} on the server."""
    return _ask(folder, "stock")


def set_stock(folder: str, sku: str, was: int, to: int) -> dict:
    """Sets the number in stock. `was` is the number on the screen: refused if an order changed it meanwhile."""
    return _ask(folder, "set-stock", data={"sku": sku, "from": was, "to": to})


# ---------------------------------------------------------------- what a browser sends


def pack(items: list) -> str:
    return ",".join(f"{sku}={n}" for sku, n in items)


def unpack(text: str) -> list:
    """[(sku, number)] of `a=1,b=2`; what is not of this form is left out."""
    out: dict = {}
    for part in text.split(",")[:shop.MAX_KINDS]:
        sku, _eq, n = part.partition("=")
        if shop._SKU.match(sku) and re.fullmatch(r"[0-9]{1,2}", n) and int(n):
            out[sku] = int(n)
    return list(out.items())


def read_cookie(headers) -> list:
    text = inq.cookie_of(headers, COOKIE)
    try:
        return unpack(base64.urlsafe_b64decode(text + "=" * (-len(text) % 4)).decode("ascii"))
    except (binascii.Error, ValueError):
        return []


def cookie(items: list) -> str:
    text = base64.urlsafe_b64encode(pack(items).encode("ascii")).decode("ascii").rstrip("=")
    return f"{COOKIE}={text}; Path=/; Max-Age={CART_DAYS * 86400 if items else 0}; Secure; HttpOnly; SameSite=Lax"


def number(text: str) -> int | None:
    t = unicodedata.normalize("NFKC", text).strip()
    return int(t) if re.fullmatch(r"[0-9]{1,4}", t) else None


# the fields of 購入手続き: name, label, what the browser may fill in, the longest text, needed
FIELDS = (("name", "お名前", "name", 100, True), ("postcode", "郵便番号", "postal-code", 20, True), ("pref", "都道府県", "address-level1", 10, True),
          ("address", "市区町村と番地", "street-address", 200, True), ("building", "建物名と部屋番号", "address-line2", 100, False),
          ("phone", "電話番号", "tel", 30, True), ("mail", "メールアドレス", "email", 254, True), ("memo", "注文メモ", "off", 1000, False))


def read_who(said) -> tuple:
    """(the customer, {field: what is wrong})."""
    who, bad = {}, {}
    for name, label, _fill, most, needed in FIELDS:
        text = "".join(ch if ch == "\n" and name == "memo" or unicodedata.category(ch) != "Cc" else " " for ch in said(name).replace("\r\n", "\n"))
        text = text.strip() if name == "memo" else " ".join(text.split())
        if len(text) > most:
            bad[name] = f"{label}は、{most} 文字までで入れてください。"
        elif needed and not text:
            bad[name] = f"{label}を入れてください。"
        who[name] = text[:most]
    digits = re.sub(r"[-\s〒]", "", _plain(who["postcode"]))
    if re.fullmatch(r"[0-9]{7}", digits):
        who["postcode"] = f"{digits[:3]}-{digits[3:]}"
    else:
        bad.setdefault("postcode", "郵便番号は、7 桁の数字で入れてください。")
    who["phone"] = _plain(who["phone"])
    if not re.fullmatch(r"0[0-9]{9,10}", re.sub(r"[-()\s]", "", who["phone"])):
        bad.setdefault("phone", "電話番号は、市外局番から入れてください。")
    if who["pref"] not in PREFECTURES:
        bad["pref"] = "都道府県を選んでください。"
    mail = members.clean_mail(who["mail"])
    if not mail:
        bad.setdefault("mail", "メールアドレスを正しく入れてください。")
    who["mail"] = mail or who["mail"]
    return who, bad


def _plain(text: str) -> str:
    return re.sub(r"[‐‑‒–—―−ー]", "-", unicodedata.normalize("NFKC", text))


def seen_of(q: dict, c) -> str:
    """The hash of all that the last page says about the purchase."""
    return hashlib.sha256(json.dumps([q, shop.terms(c), CONSENT], ensure_ascii=False, sort_keys=True).encode("utf-8")).hexdigest()


def new_token() -> str:
    return f"{int(time.time())}-{secrets.token_urlsafe(24)}"


def good_token(token: str) -> bool:
    m = re.fullmatch(r"([0-9]{1,12})-[A-Za-z0-9_-]{32}", token)
    return bool(m) and -300 <= time.time() - int(m.group(1)) <= TOKEN_SECONDS


# ---------------------------------------------------------------- the screens


class Shop:
    """The addresses under `shop.PREFIX`. `receiver` is the program of the forms (`_inquiries.Receiver`)."""

    def __init__(self, receiver):
        self.r = receiver
        self.repo, self.work = receiver.repo, receiver.work
        self.lock, self.full = threading.Lock(), {}         # token -> its order is one too many

    def too_many(self, token: str, limits: list) -> bool:
        """Decides once for each token: several presses for one order must not get different answers."""
        with self.lock:
            for old in [t for t in self.full if not good_token(t)]:
                del self.full[old]
            if token not in self.full:
                self.full[token] = self.r.over(limits)
            return self.full[token]

    def handle(self, method: str, path: str, read, headers, ip: str) -> "inq.Answer":
        c, s = shop.load(self.work), _site.load_settings(self.work)
        try:
            products = inq._read(os.path.join(self.work, shop.PRIVATE_DIR, shop.CATALOG))
        except (OSError, ValueError):
            products = None
        if not c.on or products is None or shop.why_not(s, c):
            raise inq.Refused(404, "お買い物カゴは、いまは使えません。")
        u = urlsplit(path)
        v = _Visit(self, c, s, products, headers, ip)
        if method == "POST":
            if u.path != "add":             # that one comes from the pages of the site, and only fills a cart
                members.same_site(v.here, headers)
            q = read()
            fn = {"add": v.add, "update": v.update, "checkout": v.show_checkout, "confirm": v.confirm, "place": v.place}.get(u.path)
        else:
            try:
                q = parse_qs(u.query, encoding="utf-8", errors="replace", max_num_fields=20)
            except ValueError:
                q = {}
            fn = {"": v.show_cart, "checkout": v.show_checkout, "order": v.show_order}.get(u.path)
        if fn is None:
            raise inq.Refused(404, "ページがありません。")
        v.said = lambda key: (q.get(key) or [""])[0]
        v.posted = method == "POST"
        return fn()


class _Visit:
    def __init__(self, sh: Shop, c, s, products: dict, headers, ip: str):
        self.sh, self.repo, self.c, self.s, self.products, self.headers, self.ip = sh, sh.repo, c, s, products, headers, ip
        self.here = shop.address(s)
        self.items = self.in_cookie = read_cookie(headers)
        self.posted = False
        self.said = lambda key: ""

    # -- the parts of a screen

    def screen(self, title: str, inner: str, status: int = 200, cookie: str = "", rest=None) -> "inq.Answer":
        with open(os.path.join(self.sh.work, shop.PRIVATE_DIR, shop.FRAME), encoding="utf-8") as fh:
            html = fh.read()
        body = f'<h1 class="title">{_esc(title)}</h1>\n{forms.render_box("shop", shop.box(inner))}'
        html = html.replace(members.FRAME_TITLE, _esc(title)).replace(members.FRAME_BODY, body)
        return inq.Answer(page=html, status=status, cookie=cookie, rest=rest)

    @staticmethod
    def words(text: str, bad: bool = False) -> str:
        return inq.Receiver.words(text, bad) + "\n" if text else ""

    def link(self, to: str, label: str) -> str:
        return f'<a href="{_esc(self.here + to)}">{_esc(label)}</a>'

    def hidden(self, values: dict) -> str:
        return "".join(f'<input type="hidden" name="{_esc(k)}" value="{_esc(v)}">' for k, v in values.items())

    def form(self, action: str, inner: str, label: str = "", css: str = "") -> str:
        press = f'<p><button type="submit" class="{css} button">{_esc(label)}</button></p>' if label else ""
        return f'<form action="{_esc(self.here + action)}" method="post" class="wpcf7-form">{inner}{press}</form>\n'

    def table(self, q: dict, change: bool = False) -> str:
        rows = ""
        for i, x in enumerate(q["lines"]):
            title = f'<a href="{_esc(self.s.url + _site._href("index.html", x["url"]))}">{_esc(x["title"])}</a>' if change else _esc(x["title"])
            n = (f'<input type="hidden" name="sku{i}" value="{_esc(x["sku"])}"><span class="quantity"><input type="number" name="qty{i}" value="{x["qty"]}" '
                 f'min="0" max="{shop.MAX_QTY}" aria-label="{_esc(x["title"])} の数量"></span>') if change else str(x["qty"])
            rows += f'<tr><td>{title}</td><td class="amount">{yen(x["price"])}</td><td class="amount">{n}</td><td class="amount">{yen(x["sum"])}</td></tr>\n'
        tax = "<br>".join(f"<small>うち {rate}% 対象 {yen(amount)}(消費税 {yen(t)})</small>" for rate, amount, t in q["taxes"])
        tax = f'<tr><td colspan="4" class="amount">{tax}</td></tr>\n' if tax else ""
        return ('<table class="shop_table">\n<thead><tr><th>商品</th><th class="amount">価格<small>(税込)</small></th><th class="amount">数量</th><th class="amount">小計</th></tr></thead>\n'
                f'<tbody>\n{rows}</tbody>\n<tfoot>\n<tr><th colspan="3">小計</th><td class="amount">{yen(q["subtotal"])}</td></tr>\n'
                f'<tr><th colspan="3">送料</th><td class="amount">{yen(q["shipping"]) if q["shipping"] else "無料"}</td></tr>\n'
                f'<tr><th colspan="3">合計(税込)</th><td class="amount"><strong>{yen(q["total"])}</strong></td></tr>\n{tax}</tfoot>\n</table>\n')

    @staticmethod
    def pairs(rows: list) -> str:
        return "<dl>\n" + "".join(f"<dt>{_esc(k)}</dt>\n<dd>{_esc(v)}</dd>\n" for k, v in rows if v) + "</dl>\n"

    def there(self, items: list) -> tuple:
        """The items that can be bought now, and words about the others."""
        left, stock = [], _state(self.repo)["stock"]
        said = []
        for sku, n in items:
            p = self.products.get(sku)
            if p is None:
                said.append("お買い物カゴの商品の 1 つは、いまは売っていないので、除きました。")
                continue
            most = stock.get(sku, 0) if p["manage_stock"] else shop.MAX_QTY
            if most <= 0:
                said.append(f"「{p['title']}」は、在庫切れです。お買い物カゴから除きました。")
                continue
            if n > most:
                said.append(f"「{p['title']}」の在庫は {most} です。数量を {most} にしました。")
            left.append((sku, min(n, most)))
        return left, " ".join(dict.fromkeys(said))

    # -- お買い物カゴ

    def show_cart(self, text: str = "") -> "inq.Answer":
        items, said = self.there(self.items)
        keep = cookie(items) if items != self.in_cookie else ""
        text = " ".join(x for x in (text, said) if x)
        shop_link = f'<p><a href="{_esc(self.s.url + _site._href("index.html", shop.LIST_URL))}">{shop.LIST_TITLE}</a></p>\n'
        if not items:
            return self.screen("お買い物カゴ", self.words(text, True) + "<p>お買い物カゴは空です。</p>\n" + shop_link, cookie=keep)
        q = shop.quote(items, self.products, self.c)
        inner = self.words(text, True) + self.form("update", self.table(q, True), "お買い物カゴを更新", "update_cart") \
            + "<p>数量を 0 にすると、お買い物カゴから除きます。</p>\n" + f'<p>{_esc(shop.shipping_words(self.c))}</p>\n' \
            + f'<p><a class="checkout-button button" href="{_esc(self.here)}checkout">購入手続きに進む</a></p>\n' + shop_link
        return self.screen("お買い物カゴ", inner, cookie=keep)

    def put(self, items: dict) -> "inq.Answer":
        return inq.Answer(to=self.here, cookie=cookie(list(items.items())[:shop.MAX_KINDS]))

    def add(self) -> "inq.Answer":
        sku, n, items = self.said("sku"), number(self.said("quantity") or "1"), dict(self.items)
        if sku not in self.products:
            return self.show_cart("この商品は、いまは売っていません。")
        if n is None or n < 1:
            return self.show_cart("数量を、1 以上の数字で入れてください。")
        if sku not in items and len(items) >= shop.MAX_KINDS:
            return self.show_cart(f"お買い物カゴに入る商品は、{shop.MAX_KINDS} 種類までです。")
        items[sku] = min(items.get(sku, 0) + n, shop.MAX_QTY)
        return self.put(items)

    def update(self) -> "inq.Answer":
        items = dict(self.items)
        for i in range(shop.MAX_KINDS):
            sku, n = self.said(f"sku{i}"), number(self.said(f"qty{i}"))
            if sku in items and n is not None:
                items[sku] = min(n, shop.MAX_QTY)
        return self.put({k: n for k, n in items.items() if n})

    # -- 購入手続き

    def show_checkout(self, bad: dict | None = None, text: str = "") -> "inq.Answer":
        items, said = self.there(self.items)
        if not items or said:
            return self.show_cart()
        bad, rows = bad or {}, ""
        for name, label, fill, most, needed in FIELDS:
            value, id = self.said(name) if self.posted else "", f"shop-{name}"
            must = " required" if needed else ""
            wrong = f' aria-invalid="true" aria-describedby="{id}-tip"' if name in bad else ""
            if name == "pref":
                box = f'<select id="{id}" name="{name}" autocomplete="{fill}"{must}{wrong}><option value="">選んでください</option>' + "".join(
                    f'<option{" selected" if p == value else ""}>{p}</option>' for p in PREFECTURES) + "</select>"
            elif name == "memo":
                box = f'<textarea id="{id}" name="{name}" rows="3" cols="40" maxlength="{most}"{wrong}>{_esc(value)}</textarea>'
            else:
                kind = {"mail": "email", "phone": "tel"}.get(name, "text")
                box = f'<input type="{kind}" id="{id}" name="{name}" value="{_esc(value)}" maxlength="{most}" size="40" autocomplete="{fill}"{must}{wrong}>'
            tip = f'<span class="wpcf7-not-valid-tip" id="{id}-tip">{_esc(bad[name])}</span>' if name in bad else ""
            rows += f'<p><label for="{id}">{label}{"" if needed else "(任意)"}</label><br>\n{box}{tip}</p>\n'
        agree = (f'<p><label><input type="checkbox" name="consent" value="1" required{" checked" if self.said("consent") else ""}> {_esc(CONSENT)}</label>'
                 + (f'<span class="wpcf7-not-valid-tip">{_esc(bad["consent"])}</span>' if "consent" in bad else "") + "</p>\n")
        trap = (f'<div class="officepress-check" aria-hidden="true" style="position:absolute;left:-9999px"><label>この欄は空のままにしてください '
                f'<input type="text" name="{forms.TRAP}" tabindex="-1" autocomplete="off"></label></div>\n')
        text = text or ("入力した内容を確かめてください。" if bad else "")
        inner = self.words(text, True) + self.table(shop.quote(items, self.products, self.c)) + "<h2>注文する人とお届け先</h2>\n" \
            + "<p>商品は、この住所に送ります。お知らせは、このメールアドレスに送ります。</p>\n" + self.form("confirm", rows + agree + trap, "注文内容の確認に進む") \
            + f"<p>{self.link('', 'お買い物カゴに戻る')}</p>\n"
        return self.screen("購入手続き", inner)

    def check(self) -> tuple:
        who, bad = read_who(self.said)
        if not self.said("consent"):
            bad["consent"] = "お知らせを電子メールで受け取ることに、承諾してください。"
        return who, bad

    def confirm(self, text: str = "", items: list | None = None) -> "inq.Answer":
        """注文内容の最終確認: what article 12-6 of the act on specified commercial transactions wants on one page."""
        who, bad = self.check()
        if bad or self.said(forms.TRAP).strip():
            return self.show_checkout(bad)
        items = self.items if items is None else items
        left, said = self.there(items)
        if not left or said:
            self.items = items
            return self.show_cart(text)
        q, now = shop.quote(items, self.products, self.c), _site.site_now(self.s, None)
        due = day(f"{now + _dt.timedelta(days=self.c.pay_days):%Y-%m-%d}")
        rows = [(k, v + (f"(今日ご注文の場合は、{due}まで)" if k == "お支払いの時期" else "")) for k, v in shop.terms(self.c)]
        law = f'<a href="{_esc(self.s.url + _site._href("index.html", shop.LAW_URL))}">{shop.LAW_TITLE}</a>'
        values = {**who, "consent": "1"}
        inner = self.words(text, True) + "<p>まだ注文は終わっていません。内容を確かめて、「注文する」を押してください。</p>\n" + self.table(q) \
            + self.pairs([("お届け先", address_text(who)), ("メールアドレス", who["mail"]), ("注文メモ", who["memo"]), *rows, ("販売業者", self.c.seller)]) \
            + f"<p>{law}</p>\n<p>「注文する」を押すと、この内容で商品を申し込みます。{yen(q['total'])}のお支払いが必要です。</p>\n" \
            + self.form("place", self.hidden({**values, "items": pack(items), "seen": seen_of(q, self.c), "token": new_token()}), "注文する", "place_order") \
            + self.form("checkout", self.hidden(values), "入力に戻る") + f"<p>{self.link('', 'お買い物カゴに戻る')}</p>\n"
        return self.screen("注文内容の最終確認", inner)

    def place(self) -> "inq.Answer":
        token, items = self.said("token"), unpack(self.said("items"))
        # a second press, or the button "back" of the browser: the order is there already
        old = by_token(self.repo, token, time.time()) if good_token(token) else None
        if old:
            return inq.Answer(to=f"{self.here}order?key={old['id']}.{token}")
        who, bad = self.check()
        if bad or self.said(forms.TRAP).strip() or not items:
            return self.show_checkout(bad)
        if any(sku not in self.products for sku, _n in items):
            self.items = items
            return self.show_cart()
        if not good_token(token) or self.said("seen") != seen_of(shop.quote(items, self.products, self.c), self.c):
            return self.confirm("価格か条件が変わったか、画面を開いてから時間が経っています。もう一度、内容を確かめてください。まだ注文は終わっていません。", items)
        if self.sh.too_many(token, [("shop:" + self.ip, PER_ADDRESS), ("shop-to:" + who["mail"], PER_MAILBOX), ("", inq.PER_SITE)]):
            return self.confirm("送った回数が多すぎます。時間をおいて、もう一度試してください。まだ注文は終わっていません。", items)
        order, new, no = place(self.repo, self.c, self.products, items, who, token, _site.site_now(self.s, None), self.ip, self.headers.get("User-Agent", ""))
        if order is None:
            self.items = items
            return self.show_cart(f"{no}注文は受け付けていません。")
        return inq.Answer(to=f"{self.here}order?key={order['id']}.{token}", cookie=cookie([]), rest=(lambda: self.tell(order)) if new else None)

    def tell(self, o: dict):
        """After the answer: the mail to the customer, and the notices to the people of the shop."""
        from . import _chat
        for kind in ("on-hold", "notice"):
            if kind == "on-hold" or self.c.notify:
                _told(self.repo, o["id"], o["date"], kind, _mail(self.s, self.c, o, kind))
        for name, result in _chat.send_order(self.sh.work, self.s, o).items():
            _told(self.repo, o["id"], o["date"], name, result)

    # -- 注文を完了しました

    def show_order(self) -> "inq.Answer":
        id, _dot, token = self.said("key").partition(".")
        o = _get(self.repo, id)
        if o is None or not check.matches(token, o["key"]):
            return self.screen("注文", self.words("この注文は見つかりません。", True), 404)
        new = o["state"] == "on-hold"
        rows = [("ご注文番号", str(o["id"])), ("ご注文日", o["date"][:10]), ("注文ステータス", "お支払い待ち" if new else STATES[o["state"]])]
        if new:
            rows += [("お振込先", self.c.bank), ("お支払いの期限", f"{day(o['due'])}までに、{yen(o['total'])}をお振り込みください。{self.c.extra}"),
                     ("商品の引き渡し時期", f"代金の入金を確かめた後、{o['ship_days']} 日以内に発送します。")]
        said = f"ご注文ありがとうございます。同じ内容を、{o['mail']} にメールで送ります。" if new else ""
        return self.screen("注文を完了しました" if new else "注文", self.words(said) + self.pairs(rows) + self.table(o)
                           + self.pairs([("お問い合わせ", "\n".join((self.c.seller, self.c.phone, self.c.mail)))]))


# ---------------------------------------------------------------- the command line


def add_commands(cmd):
    p = cmd("orders", "the orders of the shop")
    p.add_argument("--state", choices=STATES, help="only these")
    p = cmd("order", "change the state of an order (processing: the money came; completed: the goods are sent)")
    p.add_argument("id", type=int)
    p.add_argument("state", choices=STATES)
    p.add_argument("--paid", default="", metavar="DATE", help="for processing: the day the money came")
    p.add_argument("--restock", action="store_true", help="for cancelled and refunded: put the goods back into the stock")
    p.add_argument("--note", default="", help="words for the mail to the customer (for refunded: how the money goes back)")
    p.add_argument("--no-mail", action="store_true", help="do not tell the customer")
    p = cmd("order-delete", "delete orders that are completed, cancelled or refunded, for good")
    p.add_argument("id", type=int, nargs="+")
    cmd("products", "the products of the shop, with the number in stock")
    p = cmd("stock", "set the number in stock of a product")
    p.add_argument("sku")
    p.add_argument("number", type=int)


def run(a, emit):
    js = getattr(a, "json", False)
    if a.cmd == "orders":
        found = [o for o in list_orders(a.folder) if a.state in (None, o["state"])]
        emit(found, js, "\n".join(f"{o['id']}  {o['state']}  {o['date'][:16]}  {yen(o['total'])}  {o['name']} <{o['mail']}>" for o in found) or "(no order)")
        return 0
    if a.cmd == "order":
        o = next((o for o in list_orders(a.folder) if o["id"] == a.id), None)
        if o is None:
            raise SiteError(f"注文がありません: {a.id}")
        r = change_order(a.folder, a.id, o["state"], a.state, not a.no_mail, a.note, a.paid, a.restock)
        emit(r, js, r["state"] + (f"\nmail: {r['failed']}" if r["failed"] else ""))
        return 0
    if a.cmd == "order-delete":
        n = delete_orders(a.folder, a.id)
        emit({"done": n}, js, str(n))
        return 0
    if a.cmd == "products":
        stock = {} if ops.is_personal(a.folder) else list_stock(a.folder)
        found = [{"path": x.path, "title": x.title, "sku": p.sku, "price": p.price, "stock": stock.get(p.sku, 0) if p.manage_stock else None,
                  "problems": p.problems} for x, p in shop.list_products(a.folder)]
        emit(found, js, "\n".join(f"{x['sku'] or '-'}  {yen(x['price'])}  {'-' if x['stock'] is None else x['stock']}  {x['title']}" + "".join(
            f"\n  {n}" for n in x["problems"]) for x in found) or "(no product)")
        return 0
    if a.cmd == "stock":
        r = set_stock(a.folder, a.sku, list_stock(a.folder).get(a.sku, 0), a.number)
        emit(r, js, f"{r['sku']}  {r['stock']}")
        return 0
    return None
