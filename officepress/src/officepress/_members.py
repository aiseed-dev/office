"""The plugin 会員のログイン: members of the site, and pages that only they can read.

A page with `members: true` in its head is for members. The build (`site.build`) puts only its title
and a link to the login into the public site. The page itself goes to `Report.private`, and
`serve_publish` writes that into `<the server's working copy>/.git/officepress-members/`: no web
server shows that folder, and git does not record it. The program that receives the forms
(`officepress receive`, `_inquiries`) hands the page out to a browser that is logged in.

There are no passwords. A member gets a mail with an address that works once, or uses a Google or
Apple account with the same mail address (`_openid`). The members are files in the folder
`<repository without .git>.会員/`, one per person, next to the bare repository: names and addresses are
never in git, in the site folder or on the site.

The answer to an address that somebody types is always the same, and the work is done after it: a
visitor cannot find out who is a member.
"""

from __future__ import annotations

import contextlib
import json
import mimetypes
import os
import re
import secrets
import sys
import time
import unicodedata
from dataclasses import dataclass
from urllib.parse import parse_qs, quote, unquote, urljoin, urlsplit

from . import _forms as forms
from . import _inquiries as inq
from . import _mailcheck as check
from . import _openid as openid
from . import _plugins as plugins
from . import _siteops as ops
from . import site as _site

SiteError = ops.SiteError

FILE = f"{plugins.PLUGIN_DIR}/会員のログイン.toml"
PREFIX = "/officepress-member/"             # what the web server passes on, besides the forms
JOIN = {"open": "だれでも", "approve": "承認してから", "closed": "受け付けない"}    # who can become a member
MAX_DAYS = 365
WORDS = "このページは、会員だけが読めます。"
LOGIN_SECONDS, JOIN_SECONDS = 3600, 86400   # how long the address in a mail works
STATES = ("active", "stopped")              # where the administrator can put a member
NEW, PENDING = "new", "pending"             # the address is not confirmed yet; waits for the administrator
PER_ADDRESS, PER_MAILBOX = (20, 600), (5, 3600)     # (number, seconds): what is asked from one address, mails to one
MAX_BROWSERS = 10                           # a member is logged in with at most so many
MAX_ADD, MAX_ADD_MAIL = 2000, 50
COOKIE, COOKIE_ASK = "__Host-officepress-member", "__Host-officepress-login"
PRIVATE_DIR = os.path.join(".git", "officepress-members")
FRAME, LIST = "_frame.html", "_list.json"   # made by the build: the look of the site for our screens; what there is
FRAME_TITLE, FRAME_BODY = "OFFICEPRESS-MEMBER-TITLE", "<!--officepress-member-->"
_ID = re.compile(r"^[0-9a-f]{16}$")


@dataclass
class Login:
    on: bool = False
    join: str = "approve"
    days: int = 14                          # how long a browser stays logged in; 14 as in WordPress
    google: bool = False
    apple: bool = False
    words: str = WORDS                      # what a visitor reads in the place of a page for members
    join_words: str = ""                    # what is above the form to become a member
    notify: str = ""                        # who gets a mail about a new member
    sender: str = ""


# ---------------------------------------------------------------- the settings


def load(folder: str) -> Login:
    path = os.path.join(ops._site_folder(folder), *FILE.split("/"))
    if not os.path.isfile(path):
        return Login()
    try:
        raw = _site._read_toml(path)
    except (ValueError, OSError) as e:
        raise SiteError(f"{FILE}: {e}")
    days = raw.get("ログインの日数", 14)
    return Login(on=_site._truthy(raw.get("使う")), join=next((k for k, v in JOIN.items() if v == raw.get("会員登録")), "approve"),
                 days=min(max(days, 1), MAX_DAYS) if type(days) is int else 14,
                 google=_site._truthy(raw.get("Google")), apple=_site._truthy(raw.get("Apple")), words=str(raw.get("案内") or WORDS),
                 join_words=str(raw.get("会員登録の案内") or ""), notify=str(raw.get("お知らせの宛先") or ""), sender=str(raw.get("送信元") or ""))


def save(folder: str, c: Login) -> Login:
    """Writes the settings. The site changes with the next publish."""
    root = ops._site_folder(folder)
    c.words, c.notify, c.sender = (forms._clean(x, True) for x in (c.words, c.notify, c.sender))
    c.words, c.join_words = c.words or WORDS, forms._clean(c.join_words)
    if c.join not in JOIN:
        raise SiteError("会員登録は、だれでも、承認してから、受け付けない、のどれかです。")
    if type(c.days) is not int or not 1 <= c.days <= MAX_DAYS:
        raise SiteError(f"ログインの日数は、1 から {MAX_DAYS} までの数字で書いてください。")
    if c.notify and not inq._addresses(c.notify):
        raise SiteError("お知らせの宛先が、メールアドレスではありません。")

    def yes(v):
        return "true" if v else "false"
    v = forms._value
    text = "\n".join([f"使う = {yes(c.on)}", f"会員登録 = {v(JOIN[c.join])}", f"ログインの日数 = {c.days}", f"Google = {yes(c.google)}",
                      f"Apple = {yes(c.apple)}", f"案内 = {v(c.words)}", f"会員登録の案内 = {v(c.join_words)}",
                      f"お知らせの宛先 = {v(c.notify)}", f"送信元 = {v(c.sender)}"]) + "\n"
    path = os.path.join(root, *FILE.split("/"))
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as fh:
        fh.write(text)
    return c


def address(s, prefix: str = PREFIX) -> str:
    """The full address of the login (or of another `prefix`), or "" if this site has nothing that could answer there."""
    if ops._personal(s) or not s.url or ops._target_kind(s) != "folder" and not s.form_action.strip():
        return ""
    where = urljoin(check.receiver_address(s), prefix)
    u = urlsplit(where)
    # the cookies are for https only; a browser makes an exception for its own machine
    return where if u.scheme == "https" or u.scheme == "http" and u.hostname in ("localhost", "127.0.0.1") else ""


def why_not(s) -> str:
    """Why the site cannot have members, or ""."""
    if ops._personal(s):
        return "会員を確かめる自社のサーバーが無いので、このプラグインは働きません。会員だけのページは公開しません。"
    if not s.url:
        return "サイト.toml の「URL」が空なので、ログインのアドレスを作れません。書くまで、会員だけのページは公開しません。"
    if not address(s):
        return "会員のログインには、https のサイトと、自社のサーバーが要ります。それまで、会員だけのページは公開しません。"
    return ""


def notes(folder: str) -> list:
    """What to look at, in words for people."""
    c, no = load(folder), why_not(_site.load_settings(folder))
    out = [no] if no else []
    if c.join != "closed" and not c.notify:
        out.append("「お知らせの宛先」が空なので、会員登録があっても、メールでは知らせません。")
    return out


def not_ready(work: str) -> list:
    """What the server still needs, for the report of a publish."""
    try:
        c = load(work)
        if not c.on or why_not(_site.load_settings(work)):
            return []
        origin = ops._origin(work)
        out = [] if origin and os.path.isdir(inq.store_path(ops.parse_remote(origin).path)) else [
            "会員のログインを受け持つプログラム(officepress receive)が、サーバーでまだ動いていません。会員はログインできません"]
        out += [] if inq.mail_settings() else ["ログインのメールを送る設定が、サーバーにありません。会員はメールでログインできません"]
        ready = check.ways(c)
    except SiteError as e:
        return [str(e)]
    return out + [f"{openid.WAYS[w].title} でのログインの設定が、サーバーにありません({openid.settings_file()})。ボタンは出ません"
                  for w, on in (("google", c.google), ("apple", c.apple)) if on and w not in ready]


# ---------------------------------------------------------------- the store


def store_path(repo: str) -> str:
    return inq.store_path(repo).removesuffix(".問い合わせ") + ".会員"


def _locked(repo: str):
    return locked_folder(store_path(repo))


@contextlib.contextmanager
def locked_folder(d: str):
    """The program for the browsers and the commands of the app change the same files."""
    os.makedirs(d, mode=0o700, exist_ok=True)
    os.chmod(d, 0o700)
    with open(os.path.join(d, ".lock"), "w") as fh:
        try:
            import fcntl
            fcntl.flock(fh, fcntl.LOCK_EX)
        except ImportError:
            pass
        yield d


def _path(repo: str, id: str) -> str:
    if not _ID.match(id):
        raise SiteError(f"番号の形が正しくありません: {id[:40]}")
    return os.path.join(store_path(repo), id + ".json")


def _get(repo: str, id: str) -> dict | None:
    try:
        return inq._read(_path(repo, id))
    except (SiteError, OSError, ValueError):
        return None


def stored(repo: str) -> list:
    """The members on this machine, the newest first."""
    d = store_path(repo)
    found = [_get(repo, n[:-5]) for n in os.listdir(d) if n.endswith(".json")] if os.path.isdir(d) else []
    return sorted((m for m in found if m), key=lambda m: (m["made"], m["id"]), reverse=True)


def _by_mail(repo: str, mail: str) -> dict | None:
    return next((m for m in stored(repo) if m["mail"] == mail), None)


def _change(repo: str, id: str, fn) -> dict | None:
    """Changes a member with `fn(member)`. Returns it, or None if there is no such member."""
    with _locked(repo):
        m = _get(repo, id)
        if m is not None:
            fn(m)
            inq._write(_path(repo, id), m)
        return m


def clean_name(text) -> str:
    return " ".join("".join(" " if unicodedata.category(c) == "Cc" else c for c in str(text or "")).split())[:100]


def clean_mail(text) -> str:
    """The address as it is kept, or "" if it is not one."""
    text = str(text or "").strip().lower()
    return text if len(text) <= 254 and forms._EMAIL.match(text) else ""


def _new(name: str, mail: str, state: str, by: str, date: str) -> dict:
    return {"id": secrets.token_hex(8), "name": name, "mail": mail, "state": state, "by": by, "made": date, "last": "",
            "sent": "", "links": [], "browsers": []}


def _drop_old(repo: str, now: float):
    """Forgets who never confirmed the address (called with the lock held)."""
    for m in stored(repo):
        if m["state"] == NEW and not any(k["until"] > now for k in m["links"]):
            os.remove(_path(repo, m["id"]))


# ---------------------------------------------------------------- the mails


MAILS = {
    "login": ("[_site_title] ログイン", """下のアドレスを開いて「ログインする」を押すと、[_site_title] にログインできます。

[_link]

このアドレスは、1 時間、1 回だけ使えます。ログインしたいブラウザーで開いてください。
心当たりがないときは、何もしないでください。"""),
    "join": ("[_site_title] 会員登録の確認", """[_site_title] の会員登録に、このメールアドレスが入力されました。
下のアドレスを開いて「登録する」を押すと、続きに進みます。

[_link]

このアドレスは、24 時間、1 回だけ使えます。
心当たりがないときは、何もしないでください。登録は行われず、入力された内容は消えます。"""),
    "wait": ("[_site_title] 会員登録の承認を待っています", """[_site_title] の会員登録は、管理者の承認を待っています。
承認されると、メールでお知らせします。"""),
    "welcome": ("[_site_title] 会員登録が終わりました", """[_site_title] の会員として登録されました。
次のアドレスからログインできます。このメールアドレスを入れてください。

[_link]"""),
    "notice": ("[_site_title] 新しい会員: [_name]", """[_site_title] に会員登録がありました。

名前: [_name]
メールアドレス: [_mail]
状態: [_state]

aiseed press の「ユーザー」の「会員」で確かめられます。"""),
}


def _send(s, c: Login, kind: str, to: str, **values) -> str:
    """Sends one of `MAILS`. Returns "sent", or the reason that it was not sent."""
    try:
        config = inq.mail_settings()
        if config is None:
            raise SiteError("サーバーに、メールを送る設定がありません")
        subject, body = MAILS[kind]
        values = {f"_{k}": (v, False) for k, v in dict(values, site_title=s.title or s.url).items()}
        made = inq.make_mail(forms.Mail(to=to, sender=c.sender, subject=subject, body=f"{body}\n\n-- \n[_site_title] {s.url}"), values, config["差出人"])
        if made is None:
            raise SiteError("宛先がありません")
        inq.send_mail(config, *made)
        return "sent"
    except Exception as e:
        return (str(e) or type(e).__name__)[:300]


# ---------------------------------------------------------------- what the administrator does


def _ask(folder: str, *args: str, data=None):
    f = ops._repo_folder(folder)
    s = _site.load_settings(f)
    if ops._personal(s):
        raise SiteError("個人のサイトには、会員を確かめるサーバーがありません")
    return inq.ask_server(f, s, "officepress-members", command, args, data)


def command(repo: str, work: str, args: list, data=None) -> object:
    """What the app asks for: `list`, `add` (with `data`), `state <state> <id>...`, `delete <id>...`."""
    word, rest = (args[0], args[1:]) if args else ("", [])
    if word == "list" and not rest:
        now = time.time()
        if os.path.isdir(store_path(repo)):
            with _locked(repo):
                _drop_old(repo, now)
        # nothing of the secrets of the links and the browsers goes to a reader
        return [dict({k: v for k, v in m.items() if k not in ("links", "browsers")}, browsers=sum(b["until"] > now for b in m["browsers"]))
                for m in stored(repo)]
    if word == "add" and not rest and isinstance(data, dict):
        return _add(repo, work, data.get("people"), bool(data.get("mail")))
    if word == "state" and len(rest) > 1 and rest[0] in STATES:
        return _set_state(repo, work, rest[1:], rest[0])
    if word == "delete" and rest:
        with _locked(repo):
            paths = [_path(repo, i) for i in rest]
            there = [p for p in paths if os.path.isfile(p)]
            for p in there:
                os.remove(p)
        return {"done": len(there)}
    raise SiteError("officepress-members は、list、add、state、delete だけを受け付けます")


def _add(repo: str, work: str, people, mail: bool) -> dict:
    rows = [(clean_name(p[0]), clean_mail(p[1])) for p in people if isinstance(p, list) and len(p) == 2] if isinstance(people, list) else []
    if not rows or len(rows) != len(people) or not all(n and m for n, m in rows):
        raise SiteError("名前とメールアドレスの形が正しくありません")
    if len(rows) > (MAX_ADD_MAIL if mail else MAX_ADD):
        raise SiteError(f"1 回に追加できるのは、{MAX_ADD} 人までです。メールを送るときは、{MAX_ADD_MAIL} 人までです")
    s = _site.load_settings(work)
    c = load(work)
    if mail and (not c.on or not address(s)):
        raise SiteError("プラグインがサイトで働いていないので、メールを送れません。有効化して「公開」を押してから、追加してください")
    date = f"{_site.site_now(s, None):%Y-%m-%d %H:%M:%S}"
    added, there = [], []
    with _locked(repo):
        known = {m["mail"]: m for m in stored(repo)}
        for name, to in rows:
            old = known.get(to)
            if old and old["state"] != NEW:
                there.append(to)
                continue
            m = dict(_new(name, to, "active", "管理者", date), **({"id": old["id"]} if old else {}))
            inq._write(_path(repo, m["id"]), m)
            known[to] = m
            added.append(m)
    return {"added": len(added), "there": there, "failed": _welcome(repo, s, c, added) if mail else ""}


def _welcome(repo: str, s, c: Login, people: list) -> str:
    """Tells new members that they can log in. Returns the reason of the last mail that could not go."""
    failed = ""
    for m in people:
        state = _send(s, c, "welcome", m["mail"], link=address(s))
        _change(repo, m["id"], lambda x: x.update(sent=state))
        failed = failed if state == "sent" else state
    return failed


def _set_state(repo: str, work: str, ids: list, state: str) -> dict:
    done, approved = 0, []
    for id in ids:
        was = []

        def put(m):
            was.append(m["state"])
            if m["state"] != NEW:           # nobody has shown yet that the address is theirs
                m["state"] = state
            if state == "stopped":
                m.update(links=[], browsers=[])
        _path(repo, id)
        m = _change(repo, id, put)
        if m and was[0] != NEW:
            done += 1
            if was[0] == PENDING and state == "active":
                approved.append(m)
    s = _site.load_settings(work)
    return {"done": done, "failed": _welcome(repo, s, load(work), approved) if approved else ""}


def list_members(folder: str) -> list:
    """The members on the server, the newest first. Each has `id`, `name`, `mail`, `state` ("active" |
    "pending": waits for the administrator | "stopped" | "new": the address is not confirmed), `by` ("登録" or
    "管理者"), `made`, `last` (the last login, or ""), `sent` (what became of the last mail) and `browsers`
    (how many are logged in)."""
    return _ask(folder, "list")


def add_members(folder: str, people: list, mail: bool = False) -> dict:
    """Adds members ([(name, address)]) who can log in at once. `mail`: tells them so. Returns `added`,
    `there` (the addresses that were members already) and `failed` (why a mail could not go, or "")."""
    return _ask(folder, "add", data={"people": [list(p) for p in people], "mail": mail})


def set_members(folder: str, ids: list, state: str) -> dict:
    """"active": approves, or lets in again. "stopped": logs out, and lets in no more. Who waited for the
    approval gets a mail. Returns `done` and `failed`."""
    return _ask(folder, "state", state, *ids) if ids else {"done": 0, "failed": ""}


def delete_members(folder: str, ids: list) -> int:
    """Deletes members for good."""
    return _ask(folder, "delete", *ids)["done"] if ids else 0


def read_people(text: str) -> tuple:
    """`名前, address` lines (also with a tab, or the address first) as ([(name, address)], [the lines
    that cannot be read])."""
    out, bad = [], []
    for line in str(text or "").splitlines():
        if not line.strip():
            continue
        parts = [p.strip().strip('"').strip() for p in re.split(r"[,、\t]", line)]
        mails = [p for p in parts if clean_mail(p)]
        name = clean_name(" ".join(p for p in parts if p not in mails))
        if len(mails) == 1 and name:
            out.append((name, clean_mail(mails[0])))
        else:
            bad.append(line.strip())
    return out, bad


# ---------------------------------------------------------------- the pages for members


def private_dir(work: str) -> str:
    return os.path.join(work, PRIVATE_DIR)


def keep(work: str, files: dict, folder: str = PRIVATE_DIR):
    """Writes what the build made for members only (`Report.private`) to where only this account can
    read it, and removes what is not there any more. `folder`: another place of the same kind."""
    d = os.path.join(work, folder)
    if files or os.path.isdir(d):
        os.makedirs(d, mode=0o700, exist_ok=True)
        os.chmod(d, 0o700)
        _site._write(d, files, _site.Report())


# ---------------------------------------------------------------- the web program


def kind_of(path: str) -> str:
    """The Content-Type of a file. Without the character set, a browser shows Japanese text in wrong letters."""
    kind = mimetypes.guess_type(path)[0] or "application/octet-stream"
    if kind.startswith("text/"):
        with open(path, "rb") as fh, contextlib.suppress(UnicodeDecodeError):
            fh.read().decode("utf-8")
            kind += "; charset=utf-8"       # another set, such as Shift_JIS, is left for the browser to find
    return kind


class Members:
    """The addresses under `PREFIX`. `receiver` is the program of the forms (`_inquiries.Receiver`)."""

    def __init__(self, receiver):
        self.r = receiver
        self.repo, self.work = receiver.repo, receiver.work
        self.asked: dict = {}               # who is at Google or Apple now: the hash of the state -> what was asked

    # -- one request

    def handle(self, method: str, path: str, read, headers, ip: str) -> "inq.Answer":
        """`path` is the part after `PREFIX`, `read()` gives the fields of a form."""
        c, s = load(self.work), _site.load_settings(self.work)
        here = address(s)
        there = self.list()
        if not c.on or not here or there is None:
            raise inq.Refused(404, "会員のログインは、いまは使えません。")
        u = urlsplit(path)
        v = _Visit(self, c, s, here, there, headers, ip)
        name = u.path
        if method == "POST":
            v.same_site()
            q = read()
            v.said = lambda key: (q.get(key) or [""])[0]
            fn = {"login": v.ask_login, "register": v.register, "enter": v.enter, "with": v.go_out, "name": v.set_name,
                  "logout": v.logout, "leave": v.leave}.get(name)
        else:
            try:
                q = parse_qs(u.query, encoding="utf-8", errors="replace", max_num_fields=20)
            except ValueError:
                q = {}
            v.said = lambda key: (q.get(key) or [""])[0]
            if name.startswith("page/"):
                return v.page(unquote(name[5:]))
            fn = {"": v.home, "login": v.show_login, "register": v.show_register, "enter": v.show_enter, "leave": v.show_leave}.get(name)
        if fn is None:
            raise inq.Refused(404, "ページがありません。")
        return fn()

    def list(self) -> dict | None:
        try:
            return inq._read(os.path.join(private_dir(self.work), LIST))
        except (OSError, ValueError):
            return None

    def come_back(self, got, cookie: str) -> "inq.Answer":
        """The visitor comes back from Google or Apple, to the address of the forms: it is the one that
        is registered there."""
        c, s = load(self.work), _site.load_settings(self.work)
        there = self.list()
        if not c.on or not address(s) or there is None:
            raise inq.Refused(404, "会員のログインは、いまは使えません。")
        return _Visit(self, c, s, address(s), there, {}).came_back(got, cookie)


def same_site(here: str, headers):
    """Another site must not send a form of ours, for example to log somebody in as another member."""
    u = urlsplit(here)
    origin, site = headers.get("Origin", ""), headers.get("Sec-Fetch-Site", "")
    if site not in ("", "same-origin") or origin and origin != f"{u.scheme}://{u.netloc}":
        raise inq.Refused(403, f"このページからは送れません。{here} を開いて、もう一度試してください。")


class _Visit:
    def __init__(self, members: Members, c: Login, s, here: str, there: dict, headers, ip: str = ""):
        self.m, self.repo, self.c, self.s, self.here, self.there, self.headers = members, members.repo, c, s, here, there, headers
        self.ip = ip
        self.said = lambda key: ""

    def same_site(self):
        same_site(self.here, self.headers)

    def who(self) -> dict | None:
        """The member of this browser."""
        id, _dot, secret = inq.cookie_of(self.headers, COOKIE).partition(".")
        m = _get(self.repo, id) if _ID.match(id) else None
        now = time.time()
        if m and m["state"] == "active" and any(b["until"] > now and check.matches(secret, b["key"]) for b in m["browsers"]):
            return m
        return None

    def target(self) -> str:
        """The page that the visitor wanted to read, if there is such a page."""
        to = self.said("to")
        return to if to in self.there["files"] else ""

    def page_address(self, rel: str) -> str:
        return f"{self.here}page/{quote(rel, safe='/-_.~')}"

    # -- the screens

    def screen(self, title: str, inner: str, status: int = 200, cookie: str = "", rest=None) -> "inq.Answer":
        with open(os.path.join(private_dir(self.m.work), FRAME), encoding="utf-8") as fh:
            html = fh.read()
        body = f"<h1>{_site._esc(title)}</h1>\n{forms.render_box('member', inner)}"
        html = html.replace(FRAME_TITLE, _site._esc(title)).replace(FRAME_BODY, body)
        return inq.Answer(page=html, status=status, cookie=cookie, rest=rest)

    def words(self, text: str, bad: bool = False) -> str:
        return inq.Receiver.words(text, bad) + "\n"

    def form(self, action: str, fields: str, label: str, **hidden) -> str:
        e = _site._esc
        keep = "".join(f'<input type="hidden" name="{e(k)}" value="{e(v)}">' for k, v in hidden.items() if v)
        return (f'<form action="{e(self.here + action)}" method="post" class="wpcf7-form">{keep}{fields}'
                f'<p><input type="submit" class="wpcf7-form-control wpcf7-submit" value="{e(label)}"></p></form>\n')

    @staticmethod
    def field(label: str, name: str, value: str = "", kind: str = "text", fill: str = "") -> str:
        e = _site._esc
        return (f'<p><label>{e(label)}<br>\n<input type="{kind}" name="{name}" value="{e(value)}" maxlength="254" autocomplete="{fill or kind}" '
                'size="40" class="wpcf7-form-control" required></label></p>\n')

    def link(self, action: str, label: str) -> str:
        return f'<a href="{_site._esc(self.here + action)}">{_site._esc(label)}</a>'

    def home(self) -> "inq.Answer":
        """会員ページ: the pages for members, and what a member can do."""
        m = self.who()
        if m is None:
            return self.show_login()
        e = _site._esc
        rows = "".join(f'<li>{e(p["date"])} <a href="{e(self.page_address(p["url"]))}">{e(p["title"])}</a></li>\n' for p in self.there["pages"])
        pages = f"<h2>会員だけのページ</h2>\n<ul>\n{rows}</ul>\n" if rows else ""
        return self.screen("会員ページ", f"<p>{e(m['name'])} さん({e(m['mail'])})</p>\n{pages}<h2>登録の内容</h2>\n"
                           + self.form("name", self.field("名前", "name", m["name"], fill="name"), "名前を変える")
                           + self.form("logout", "", "ログアウト") + f"<p>{self.link('leave', '退会する')}</p>\n")

    def show_login(self, text: str = "", bad: bool = True) -> "inq.Answer":
        if self.who() and not text:
            return inq.Answer(to=self.page_address(self.target()) if self.target() else self.here)
        to = self.target()
        inner = self.words(text, bad) if text else ""
        inner += self.form("login", self.field("メールアドレス", "mail", kind="email"), "ログインのメールを送る", to=to)
        for w in self.ways():
            inner += self.form("with", "", f"{openid.WAYS[w].title} でログイン", way=w, to=to)
        if self.c.join != "closed":
            inner += f"<p>{self.link('register', '会員登録')}</p>\n"
        return self.screen("ログイン", inner)

    def ways(self) -> list:
        try:
            return check.ways(self.c)
        except SiteError as e:
            print(f"officepress receive: {e}", file=sys.stderr, flush=True)
            return []

    def show_register(self, text: str = "", name: str = "", mail: str = "") -> "inq.Answer":
        if self.c.join == "closed":
            return self.screen("会員登録", "<p>会員登録は、受け付けていません。</p>", 404)
        e = _site._esc
        inner = "".join(f"<p>{e(x)}</p>\n" for x in self.c.join_words.split("\n") if x.strip())
        inner += self.words(text, True) if text else ""
        trap = (f'<div class="officepress-check" aria-hidden="true" style="position:absolute;left:-9999px"><label>この欄は空のままにしてください '
                f'<input type="text" name="{forms.TRAP}" tabindex="-1" autocomplete="off"></label></div>\n')
        inner += self.form("register", self.field("名前", "name", name, fill="name") + self.field("メールアドレス", "mail", mail, "email") + trap,
                           "確認のメールを送る")
        return self.screen("会員登録", inner + f"<p>{self.link('login', 'ログイン')}</p>\n")

    # -- the mail with the address

    def too_many(self, mail: str) -> bool:
        return self.m.r.over([("member:" + self.ip, PER_ADDRESS), ("member-to:" + mail, PER_MAILBOX)])

    def cannot(self, mail: str) -> str:
        """Why no mail can go now, whoever the address belongs to; "" if it can."""
        try:
            if inq.mail_settings() is None:
                return "いまは、メールを送れません。サイトの管理者に知らせてください。"
        except SiteError as e:
            print(f"officepress receive: {e}", file=sys.stderr, flush=True)
            return "いまは、メールを送れません。サイトの管理者に知らせてください。"
        return "送った回数が多すぎます。時間をおいて、もう一度試してください。" if self.too_many(mail) else ""

    def ask_login(self) -> "inq.Answer":
        mail, to = clean_mail(self.said("mail")), self.target()
        no = "メールアドレスを正しく入れてください。" if not mail else self.cannot(mail)
        if no:
            return self.show_login(no)
        # the same words for everybody: they do not tell who is a member
        return self.screen("ログイン", self.words("このアドレスの会員がいれば、ログインのメールを送ります。メールの中のアドレスを、このブラウザーで開いてください。")
                           + f"<p>{self.link('login', '別のアドレスを入れる')}</p>\n", rest=lambda: self.after(mail, to=to))

    def register(self) -> "inq.Answer":
        if self.c.join == "closed":
            return self.show_register()
        name, mail = clean_name(self.said("name")), clean_mail(self.said("mail"))
        no = "名前を入れてください。" if not name else "メールアドレスを正しく入れてください。" if not mail else self.cannot(mail)
        if no:
            return self.show_register(no, name, self.said("mail")[:254])
        trapped = bool(self.said(forms.TRAP).strip())
        return self.screen("会員登録", self.words("確認のメールを送ります。メールの中のアドレスを開いて、登録を続けてください。"),
                           rest=None if trapped else lambda: self.after(mail, name))

    def after(self, mail: str, name: str = "", to: str = ""):
        """After the answer: sends the mail that fits this address, if any."""
        now = time.time()
        with _locked(self.repo):
            _drop_old(self.repo, now)
            m = _by_mail(self.repo, mail)
            if m is None or m["state"] == NEW:
                if not name:
                    return                  # a login: not a member
                m = m or _new(name, mail, NEW, "登録", self.date())
            kind = {NEW: "join", "active": "login", PENDING: "wait"}.get(m["state"])
            if kind is None:
                return
            secret, kept = check.new_secret()
            if kind != "wait":
                m["links"] = [k for k in m["links"] if k["until"] > now][-4:] + [
                    {"key": kept, "until": int(now) + (JOIN_SECONDS if kind == "join" else LOGIN_SECONDS), "to": to, "name": name}]
            inq._write(_path(self.repo, m["id"]), m)
        state = _send(self.s, self.c, kind, mail, link=f"{self.here}enter?key={m['id']}.{secret}")
        _change(self.repo, m["id"], lambda x: x.update(sent=state))

    def date(self) -> str:
        return f"{_site.site_now(self.s, None):%Y-%m-%d %H:%M:%S}"

    def by_key(self, key: str) -> tuple:
        """(the member, the link) of the address in a mail."""
        id, _dot, secret = key.partition(".")
        m = _get(self.repo, id) if _ID.match(id) else None
        k = next((k for k in m["links"] if k["until"] > time.time() and check.matches(secret, k["key"])), None) if m else None
        return (m, k) if k else (None, None)

    def gone(self) -> "inq.Answer":
        return self.screen("ログイン", self.words("このアドレスは使えません。期限が切れたか、もう使ったか、アドレスの一部が欠けています。", True)
                           + f"<p>{self.link('login', 'ログイン')}</p>\n", 404)

    def show_enter(self) -> "inq.Answer":
        """The page of the address in a mail. It does nothing yet: programs that check mails open every
        address, but press no button."""
        m, _k = self.by_key(self.said("key"))
        if m is None:
            return self.gone()
        new = m["state"] == NEW
        text = f"{m['mail']} を、会員として登録します。" if new else f"{m['mail']} でログインします。"
        return self.screen("会員登録" if new else "ログイン", f"<p>{_site._esc(text)}</p>\n" + self.form("enter", "", "登録する" if new else "ログインする", key=self.said("key")))

    def enter(self) -> "inq.Answer":
        m, k = self.by_key(self.said("key"))
        if m is None:
            return self.gone()
        new = []

        def use(x):
            if k in x["links"]:             # two presses at once: only the first one counts
                x["links"].remove(k)
                new.append(x["state"] == NEW)
                if x["state"] == NEW:
                    # the name that was typed for this very mail: anybody can type the address again
                    x.update(name=k["name"], state="active" if self.c.join == "open" else PENDING, links=[], made=self.date())
        m = _change(self.repo, m["id"], use)
        if m is None or not new:
            return self.gone()

        def tell():
            state = "会員です" if m["state"] == "active" else "承認を待っています"
            no = _send(self.s, self.c, "notice", self.c.notify, name=m["name"], mail=m["mail"], state=state)
            if no != "sent":
                print("officepress receive: the notice of a new member was not sent", file=sys.stderr, flush=True)
        rest = tell if new[0] and self.c.notify else None
        if m["state"] != "active":
            return self.screen("会員登録", self.words("メールアドレスを確認しました。管理者が承認すると、メールでお知らせします。"), rest=rest)
        return self.let_in(m, k["to"], rest)

    def let_in(self, m: dict, to: str, rest=None) -> "inq.Answer":
        secret, kept = check.new_secret()
        now, seconds = time.time(), self.c.days * 86400

        def add(x):
            x["browsers"] = [b for b in x["browsers"] if b["until"] > now][1 - MAX_BROWSERS:] + [{"key": kept, "until": int(now) + seconds}]
            x["last"] = self.date()
        _change(self.repo, m["id"], add)
        return inq.Answer(to=self.page_address(to) if to in self.there["files"] else self.here, rest=rest,
                          cookie=f"{COOKIE}={m['id']}.{secret}; Path=/; Max-Age={seconds}; Secure; HttpOnly; SameSite=Lax")

    # -- Google and Apple

    def go_out(self) -> "inq.Answer":
        way = self.said("way")
        if way not in self.ways():
            return self.show_login("この方法は使えません。")
        now = time.time()
        state, kept = check.new_secret()
        browser, kept_browser = check.new_secret()
        nonce = secrets.token_urlsafe(24)
        with self.m.r.lock:
            asked = self.m.asked
            for k in [k for k, a in asked.items() if a["until"] < now] + list(asked)[:max(0, len(asked) - 999)]:
                asked.pop(k, None)
            asked[kept] = {"way": way, "browser": kept_browser, "nonce": nonce, "to": self.target(), "until": now + 900}
        return inq.Answer(to=openid.ask_address(way, check.receiver_address(self.s), inq.LOGIN + state, nonce),
                          # `None`: Apple's page posts its answer back, which is a request from another site
                          cookie=f"{COOKIE_ASK}={browser}; Path=/; Max-Age=900; Secure; HttpOnly; SameSite=None")

    def came_back(self, got, cookie: str) -> "inq.Answer":
        key = check.kept(got("state").removeprefix(inq.LOGIN))
        with self.m.r.lock:                 # a state is used one time, and only by the browser that asked
            a = self.m.asked.get(key)
            a = self.m.asked.pop(key) if a and check.matches(cookie, a["browser"]) else None
        if a is None or a["until"] < time.time():
            return self.show_login("時間が経ったので、ログインできませんでした。もう一度押してください。")
        title = openid.WAYS[a["way"]].title
        if got("error") or not got("code"):
            return self.show_login(f"{title} でのログインを取りやめました。")
        try:
            mail = openid.vouched(a["way"], openid.account(a["way"], got("code"), check.receiver_address(self.s), a["nonce"]))
        except openid.NotConfirmed as e:
            return self.show_login(f"{e}メールアドレスを入れて、ログインのメールを受け取ってください。")
        except SiteError as e:
            print(f"officepress receive: {e}", file=sys.stderr, flush=True)
            return self.show_login(f"{title} では、いまログインできません。")
        m = _by_mail(self.repo, mail)
        if m is None or m["state"] != "active":
            wait = m is not None and m["state"] == PENDING
            return self.show_login("会員登録は、管理者の承認を待っています。" if wait else f"{mail} では、ログインできません。会員登録したメールアドレスのアカウントを使ってください。")
        return self.let_in(m, a["to"])

    # -- a member who is logged in

    def set_name(self) -> "inq.Answer":
        m, name = self.who(), clean_name(self.said("name"))
        if m and name:
            _change(self.repo, m["id"], lambda x: x.update(name=name))
        return inq.Answer(to=self.here)

    GONE = f"{COOKIE}=; Path=/; Max-Age=0; Secure; HttpOnly; SameSite=Lax"

    def logout(self) -> "inq.Answer":
        m = self.who()
        if m:
            secret = inq.cookie_of(self.headers, COOKIE).partition(".")[2]
            _change(self.repo, m["id"], lambda x: x.update(browsers=[b for b in x["browsers"] if not check.matches(secret, b["key"])]))
        return self.screen("ログアウト", self.words("ログアウトしました。") + f"<p>{self.link('login', 'ログイン')}</p>\n", cookie=self.GONE)

    def show_leave(self) -> "inq.Answer":
        m = self.who()
        if m is None:
            return self.show_login()
        return self.screen("退会", "<p>退会すると、名前とメールアドレスをサーバーから消し、会員だけのページを読めなくなります。</p>\n"
                           + self.form("leave", "", "退会する") + f"<p>{self.link('', '会員ページに戻る')}</p>\n")

    def leave(self) -> "inq.Answer":
        m = self.who()
        if m is None:
            return self.show_login()
        with _locked(self.repo), contextlib.suppress(FileNotFoundError):
            os.remove(_path(self.repo, m["id"]))
        return self.screen("退会", self.words("退会しました。名前とメールアドレスを消しました。"), cookie=self.GONE)

    def page(self, rel: str) -> "inq.Answer":
        """A page or a file for members. `there["files"]` is what the build made: nothing else is read."""
        m = self.who()
        if m is None:                       # also for a page that does not exist: the answer tells nothing
            return inq.Answer(to=f"{self.here}login" + (f"?to={quote(rel, safe='')}" if rel in self.there["files"] else ""))
        path = os.path.join(private_dir(self.m.work), "page", *rel.split("/"))
        if rel not in self.there["files"] or not os.path.isfile(path):
            return self.screen("ページがありません", f"<p>{self.link('', '会員ページ')}</p>\n", 404)
        if not rel.endswith(".html"):
            return inq.Answer(file=path, kind=kind_of(path))
        with open(path, encoding="utf-8") as fh:
            html = fh.read()
        bar = (f'<p class="officepress-member" style="text-align:right;font-size:.85em;margin:.3em 1em">{_site._esc(m["name"])} さん '
               f'{self.link("", "会員ページ")}</p>')
        return inq.Answer(page=re.sub(r"(?i)<body\b[^>]*>", lambda x: x.group(0) + bar, html, count=1))


# ---------------------------------------------------------------- the command line


def add_commands(cmd):
    p = cmd("members", "the members of the site")
    p.add_argument("--state", choices=(*STATES, PENDING, NEW), help="only these")
    p = cmd("add-members", "add members: one line of the standard input for each, with the name, a comma and the mail address")
    p.add_argument("--mail", action="store_true", help="tell them by mail that they can log in")
    p = cmd("member", "approve members or let them in again (active), let them in no more (stopped), or delete them for good")
    p.add_argument("state", choices=(*STATES, "delete"))
    p.add_argument("id", nargs="+")


def run(a, emit):
    js = getattr(a, "json", False)
    if a.cmd == "members":
        found = [m for m in list_members(a.folder) if a.state in (None, m["state"])]
        emit(found, js, "\n".join(f"{m['id']}  {m['state']}  {m['name']} <{m['mail']}>  {m['last'] or '-'}" for m in found) or "(no member)")
        return 0
    if a.cmd == "add-members":
        people, bad = read_people(sys.stdin.read())
        if bad or not people:
            raise SiteError(f"読めない行があります: {bad[0][:80]}" if bad else "追加する人がありません")
        r = add_members(a.folder, people, a.mail)
        emit(r, js, f"{r['added']} added" + "".join(f"\nalready a member: {x}" for x in r["there"]) + (f"\nmail: {r['failed']}" if r["failed"] else ""))
        return 0
    if a.cmd == "member":
        r = {"done": delete_members(a.folder, a.id), "failed": ""} if a.state == "delete" else set_members(a.folder, a.id, a.state)
        emit(r, js, str(r["done"]) + (f"\nmail: {r['failed']}" if r["failed"] else ""))
        return 0
    return None
