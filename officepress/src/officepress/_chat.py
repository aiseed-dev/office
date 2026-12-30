"""The plugin チャットへの通知: tells the staff in a chat that a message came through a contact form.

The settings of the site (`プラグイン/チャットへの通知.toml`, in git) have the names of the chats and the
forms of each. The address and the secret of a chat are only on the server, in
`~/.config/officepress/チャット.toml` of the account that runs `officepress receive`.

A chat belongs to another company, so nothing that the visitor wrote goes there: only the name of
the form and where to read the message. This also keeps visitors from writing mentions into it.
"""

from __future__ import annotations

import json
import os
import urllib.error
import urllib.request
from dataclasses import dataclass, field
from urllib.parse import quote, urlencode, urlsplit

from . import _forms as forms
from . import _plugins as plugins
from . import _siteops as ops
from . import site as _site

SiteError = ops.SiteError

FILE = f"{plugins.PLUGIN_DIR}/チャットへの通知.toml"
TIMEOUT = 10
ORDERS = "shop"             # stands for the orders of the shop where the id of a form can be
_ROOM = "通知先."          # the table of a chat in the file of the site: [通知先.<name>]
CHATWORK, LINE = "https://api.chatwork.com/v2/rooms/", "https://api.line.me/v2/bot/message/push"

# The kinds of chats, and what the file on the server must have for each
KINDS = {"Slack": ("アドレス",), "Teams": ("アドレス",), "Google Chat": ("アドレス",), "Discord": ("アドレス",),
         "Chatwork": ("トークン", "ルーム"), "LINE": ("トークン", "宛先"), "Webhook": ("アドレス",)}


@dataclass
class Room:
    name: str = ""
    skip: list = field(default_factory=list)         # the ids of the forms that it is not told about


@dataclass
class Chat:
    on: bool = False
    rooms: list = field(default_factory=list)


# ---------------------------------------------------------------- the settings of the site


def load(folder: str) -> Chat:
    path = os.path.join(ops._site_folder(folder), *FILE.split("/"))
    if not os.path.isfile(path):
        return Chat()
    try:
        raw = _site._read_toml(path)
    except (ValueError, OSError) as e:
        raise SiteError(f"{FILE}: {e}")
    out = []
    for key, r in raw.items():
        name = key.removeprefix(_ROOM).strip().strip('"')
        if key.startswith(_ROOM) and name and isinstance(r, dict):
            skip = r.get("通知しないフォーム", [])
            out.append(Room(name, [str(x) for x in skip] if isinstance(skip, list) else []))
    return Chat(on=_site._truthy(raw.get("使う")), rooms=out)


def save(folder: str, c: Chat) -> Chat:
    """Writes the settings. The site changes with the next publish."""
    root = ops._site_folder(folder)
    for r in c.rooms:
        r.name = forms._title(r.name)
    names = [r.name for r in c.rooms]
    if not all(names):
        raise SiteError("通知先の名前を入れてください。")
    for n in names:
        if names.count(n) > 1:
            raise SiteError(f"同じ名前の通知先が 2 つあります: {n}")
    lines = [f"使う = {'true' if c.on else 'false'}"]
    for r in c.rooms:
        lines += ["", f"[{_ROOM}{r.name}]", "通知しないフォーム = [" + ", ".join(f'"{x}"' for x in r.skip) + "]"]
    path = os.path.join(root, *FILE.split("/"))
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as fh:
        fh.write("\n".join(lines) + "\n")
    return c


def notes(folder: str) -> list:
    """What to look at, in words for people."""
    c, s = load(folder), _site.load_settings(folder)
    out = []
    if ops._personal(s):
        out.append("フォームを受け取る自社のサーバーが無いので、このプラグインは働きません。")
    if not c.rooms:
        out.append("通知先がありません。「設定」で追加してください。")
    return out


# ---------------------------------------------------------------- the settings of the server


def settings_file() -> str:
    return os.path.join(os.environ.get("XDG_CONFIG_HOME") or os.path.expanduser("~/.config"), "officepress", "チャット.toml")


def settings() -> dict:
    """{name: its settings} of the chats on this machine."""
    path = settings_file()
    if not os.path.isfile(path):
        return {}
    try:
        raw = _site._read_toml(path)
    except (ValueError, OSError) as e:
        raise SiteError(f"{path}: {e}")
    if os.name != "nt" and os.stat(path).st_mode & 0o077:
        raise SiteError(f"{path}: ほかの人が読めます。chmod 600 で、本人だけが読めるようにしてください")
    return {name: {k: str(v).strip() for k, v in r.items()} for name, r in raw.items() if isinstance(r, dict)}


def _room(name: str) -> dict:
    """The settings of the chat `name` on this machine, checked. No message has a secret in it."""
    r = settings().get(name)
    if r is None:
        raise SiteError(f"サーバーの {settings_file()} に、「{name}」がありません")
    kind = r.get("種類", "")
    if kind not in KINDS:
        raise SiteError(f"「{name}」の種類は、{'、'.join(KINDS)} のどれかです")
    for k in KINDS[kind]:
        if not r.get(k):
            raise SiteError(f"「{name}」に、{k} がありません")
    if "アドレス" in KINDS[kind]:
        try:
            u = urlsplit(r["アドレス"])
            here = u.scheme == "http" and u.hostname in ("127.0.0.1", "localhost", "::1")
            fine = bool(u.hostname) and (u.scheme == "https" or here) and r["アドレス"].isascii() and not any(c <= " " for c in r["アドレス"])
        except ValueError:
            fine = False
        if not fine:
            raise SiteError(f"「{name}」のアドレスは、https:// で始まるアドレスで書いてください")
    return r


def not_ready(folder: str) -> list:
    """What this server still needs, for the report of a publish."""
    try:
        c = load(folder)
    except SiteError as e:
        return [str(e)]
    out = []
    for r in c.rooms if c.on else []:
        try:
            _room(r.name)
        except SiteError as e:
            out.append(f"チャットへの通知: {e}")
    return out


# ---------------------------------------------------------------- the notice


class _Stay(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *_a):
        return None                     # the secret goes to the address in the settings and nowhere else


def _request(r: dict, text: str, event: dict) -> urllib.request.Request:
    kind, head = r["種類"], {"Content-Type": "application/json; charset=utf-8", "User-Agent": "officepress"}
    to = r.get("アドレス", "")
    if kind == "Slack":
        body = {"text": text.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")}
    elif kind == "Teams":
        # what the trigger "When a Teams webhook request is received" of Workflows takes
        card = {"type": "AdaptiveCard", "version": "1.4", "body": [{"type": "TextBlock", "text": x, "wrap": True} for x in text.split("\n")]}
        body = {"type": "message", "attachments": [{"contentType": "application/vnd.microsoft.card.adaptive", "contentUrl": None, "content": card}]}
    elif kind == "Google Chat":
        body = {"text": text}
    elif kind == "Discord":
        body = {"content": text, "allowed_mentions": {"parse": []}}
    elif kind == "Chatwork":
        to = f"{CHATWORK}{quote(r['ルーム'], safe='')}/messages"
        head.update({"Content-Type": "application/x-www-form-urlencoded", "x-chatworktoken": r["トークン"]})
        return urllib.request.Request(to, urlencode({"body": text, "self_unread": 1}).encode("ascii"), head)
    elif kind == "LINE":
        to = LINE
        head["Authorization"] = f"Bearer {r['トークン']}"
        body = {"to": r["宛先"], "messages": [{"type": "text", "text": text}]}
    else:
        body = event
        if r.get("トークン"):
            head["Authorization"] = f"Bearer {r['トークン']}"
    return urllib.request.Request(to, json.dumps(body, ensure_ascii=False).encode("utf-8"), head)


def post(name: str, text: str, event: dict) -> None:
    """Sends one notice to the chat `name`; raises `SiteError` with words for people."""
    r = _room(name)
    try:
        with urllib.request.build_opener(_Stay).open(_request(r, text, event), timeout=TIMEOUT) as a:
            a.read(1000)
    except urllib.error.HTTPError as e:
        e.close()
        raise SiteError(f"{r['種類']} が受け付けませんでした({e.code})")
    except Exception as e:              # its words can have the address, which is a secret
        why = getattr(e, "reason", None)
        raise SiteError(f"{r['種類']} につながりません({type(why if isinstance(why, Exception) else e).__name__})")


def send(folder: str, s, f, item: dict) -> dict:
    """Tells the chats about a message of the form `f`. Returns what became of each, as `send_mails`."""
    try:
        c = load(folder)
    except SiteError as e:
        return {"チャット": str(e)[:300]}
    return _tell(c, f.id, (f"{s.title}: フォーム「{f.title}」に、メッセージが 1 件届きました。\n受信日時: {item['date']}\n"
            "内容は、aiseed press の「受信メッセージ」で読めます。"),
        {"event": "form", "site": s.title, "url": s.url, "form": f.title, "form_id": f.id, "id": item["id"], "date": item["date"]})


def send_order(folder: str, s, o: dict) -> dict:
    """Tells the chats about an order of the shop (`_orders`): its number, not who ordered what."""
    try:
        c = load(folder)
    except SiteError as e:
        return {"チャット": str(e)[:300]}
    return _tell(c, ORDERS, f"{s.title}: 新規注文が 1 件ありました。\nご注文番号: {o['id']}\n注文日時: {o['date']}\n内容は、aiseed press の「注文」で読めます。",
                 {"event": "order", "site": s.title, "url": s.url, "id": o["id"], "date": o["date"]})


def _tell(c: Chat, of: str, text: str, event: dict) -> dict:
    out = {}
    for r in c.rooms if c.on else []:
        if of in r.skip:
            continue
        try:
            post(r.name, text, event)
            out[f"チャット({r.name})"] = "sent"
        except SiteError as e:
            out[f"チャット({r.name})"] = str(e)[:300]
    return out


def test(name: str) -> None:
    """Sends one notice with the settings of this account, to see if they work."""
    post(name, "aiseed press のチャットへの通知の確認です。\nこの文が出ていれば、フォームにメッセージが届いたときも、ここに通知します。", {"event": "test"})
