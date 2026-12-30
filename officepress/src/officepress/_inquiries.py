"""Receives the contact forms of the site, on the server: the web program, the mails, the store.

    officepress receive <the server's working copy>

listens on this machine only (127.0.0.1), and the web server of the site passes `/officepress-form`
on to it. A form that is accepted is written as one file into the folder
`<repository without .git>.問い合わせ/`, next to the bare repository: it holds names and
addresses, so it is never in git, in the site folder or on the site. Then the mails of the form
are sent. The app reads the folder over ssh (`officepress-inquiries`, `_siteserver`).

With the plugin メールアドレスの本人確認 (`_mailcheck`) a message first waits (state "waiting") until
the visitor has shown that the address is theirs; the mails of the form go out after that. The same
address of this program takes the link of the mail and the answers of Google and Apple.

The answer needs no JavaScript: after a form is accepted the browser goes back to the page, which
shows the words of thanks (`:target`); otherwise it gets the page again with what was typed and
what is wrong with it.

The same program answers under `/officepress-member/` for the plugin 会員のログイン (`_members`), and under
`/officepress-shop/` for the plugin ショップ (`_orders`).
"""

from __future__ import annotations

import datetime as _dt
import json
import os
import re
import secrets
import shutil
import sys
import threading
import time
from collections import deque
from dataclasses import dataclass
from urllib.parse import parse_qs, quote, urlsplit

from . import _forms as forms
from . import _chat as chat
from . import _mailcheck as check
from . import _openid as openid
from . import _siteops as ops
from . import site as _site

SiteError = ops.SiteError

STATES = ("inbox", "spam", "trash")         # where a message can be put
WAITING = "waiting"                         # its address is not confirmed yet
_ID = re.compile(r"^\d{8}-\d{6}-[0-9a-f]{8}$")
MAX_BODY = 64 * 1024
# how many forms are taken: (number, seconds), from one address and in all
PER_ADDRESS, PER_SITE = (5, 600), (300, 3600)
# and how many mails to confirm an address go to one address
PER_MAILBOX = (3, 3600)
COOKIE = "__Host-officepress-check"         # the browser that sent the form, for Google and Apple
LOGIN = "login."                            # a state of Google or Apple that begins so is one of `_members`
MAX_LIST = 1000


# ---------------------------------------------------------------- the store


def store_path(repo: str) -> str:
    p = os.path.realpath(os.path.expanduser(repo)).rstrip(os.sep)
    return (p[:-4] if p.endswith(".git") else p) + ".問い合わせ"


def _write(path: str, item: dict):
    tmp = path + ".tmp"
    fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w", encoding="utf-8", newline="\n") as fh:
        json.dump(item, fh, ensure_ascii=False, indent=2)
        fh.write("\n")
        fh.flush()
        os.fsync(fh.fileno())           # `_cloudforms.fetch` deletes the other copy after this
    os.replace(tmp, path)


def _file(repo: str, id: str) -> str:
    if not _ID.match(id):
        raise SiteError(f"番号の形が正しくありません: {id[:40]}")
    p = os.path.join(store_path(repo), id + ".json")
    if not os.path.isfile(p):
        raise SiteError(f"メッセージがありません: {id}")
    return p


def _read(path: str) -> dict:
    with open(path, encoding="utf-8") as fh:
        return json.load(fh)


def stored(repo: str) -> list:
    """The messages on this machine, the newest first (at most `MAX_LIST`)."""
    d = store_path(repo)
    names = sorted((n for n in os.listdir(d) if n.endswith(".json") and _ID.match(n[:-5])), reverse=True) \
        if os.path.isdir(d) else []
    out = []
    for n in names[:MAX_LIST]:
        try:
            out.append(_read(os.path.join(d, n)))
        except (OSError, ValueError):
            continue            # being removed, or not written by this program
    return out


def set_state(repo: str, ids: list, state: str) -> int:
    if state not in STATES:
        raise SiteError("the state is inbox, spam or trash")
    paths = [_file(repo, i) for i in ids]
    for p in paths:
        item = _read(p)
        item["state"] = state
        _write(p, item)
    return len(paths)


def remove(repo: str, ids: list) -> int:
    """Deletes messages for good. Only those in the trash or marked as spam."""
    paths = [_file(repo, i) for i in ids]
    for p in paths:
        if _read(p).get("state") not in ("trash", "spam"):
            raise SiteError("完全に削除できるのは、ゴミ箱とスパムのメッセージだけです")
    for p in paths:
        os.remove(p)
    return len(paths)


def clean(repo: str, now: float | None = None) -> int:
    """Deletes the messages whose address was not confirmed in time (`_mailcheck.KEEP_DAYS`)."""
    now = time.time() if now is None else now
    d = store_path(repo)
    # the name begins with the date: only the old files are read
    old = _dt.datetime.fromtimestamp(now - (check.KEEP_DAYS - 1) * 86400).strftime("%Y%m%d")
    n = 0
    for name in os.listdir(d) if os.path.isdir(d) else []:
        if not name.endswith(".json") or not _ID.match(name[:-5]) or name[:8] > old:
            continue
        path = os.path.join(d, name)
        try:
            i = _read(path)
            if i.get("state") == WAITING and i["confirm"]["made"] < now - check.KEEP_DAYS * 86400:
                os.remove(path)
                n += 1
        except (OSError, ValueError, KeyError, TypeError):
            continue
    return n


def not_ready(folder: str) -> list:
    """What this server still needs to confirm addresses, for the report of a publish."""
    try:
        c = check.load(folder)
        if not c.on:
            return []
        out = [] if mail_settings() else ["確認のメールを送る設定が、サーバーにありません。フォームから送っても、メッセージは届きません"]
        ready = check.ways(c)
    except SiteError as e:
        return [str(e)]
    return out + [f"{openid.WAYS[w].title} での確認の設定が、サーバーにありません({openid.settings_file()})。ボタンは出ません"
                  for w, on in (("google", c.google), ("apple", c.apple)) if on and w not in ready]


# ---------------------------------------------------------------- from the writer's PC


def _ask(folder: str, *args: str) -> object:
    f = ops._repo_folder(folder)
    s = _site.load_settings(f)
    if ops._personal(s):
        return command(f, list(args))           # they are on this PC (`fetch_inquiries`)
    return ask_server(f, s, "officepress-inquiries", lambda repo, _work, args, _data: command(repo, args), args)


def ask_server(f: str, s, word: str, fn, args, data=None) -> object:
    """Asks the server for `word args`, with `data` as JSON in the standard input. If the repository is on
    this machine: `fn(repository, working copy, args, data)`."""
    url = ops._origin(f) or s.repo
    if not url:
        raise SiteError("no server: the site folder has no origin")
    remote = ops.parse_remote(url)
    if remote.host is None:
        return fn(remote.path, s.work_copy or ops._default_work_copy(remote.path), list(args), data)
    r = ops._on_server(remote, [word, *args], input=json.dumps(data).encode() if data is not None else None, timeout=60 if data is None else 600)
    line = next((x for x in reversed(r.out.strip().splitlines()) if x[:1] in "[{"), "")
    if not r.ok or not line:
        raise SiteError(ops._refusal(r) or (r.err.strip() or r.out.strip() or f"the server returned {r.rc}")[-400:])
    return json.loads(line)


def command(repo: str, args: list) -> object:
    """What the app asks for: `list`, `state <state> <id>...`, `delete <id>...`."""
    word, rest = (args[0], args[1:]) if args else ("", [])
    if word == "list" and not rest:
        clean(repo)
        # what is kept of the secrets of the links is of no use to a reader
        return [{k: v for k, v in i.items() if k != "confirm"} for i in stored(repo)]
    if word == "state" and len(rest) > 1:
        return {"done": set_state(repo, rest[1:], rest[0])}
    if word == "delete" and rest:
        return {"done": remove(repo, rest)}
    raise SiteError("officepress-inquiries は、list、state、delete だけを受け付けます")


def fetch_inquiries(folder: str) -> int:
    """For a site of one person: takes the new messages from Cloudflare to this PC (`_cloudforms`).
    Returns how many are new."""
    from . import _cloudforms
    return _cloudforms.fetch(folder)


def start_forms(folder: str) -> str:
    """For a site of one person: makes the database at Cloudflare that receives the forms."""
    from . import _cloudforms
    return _cloudforms.start(folder)


def list_inquiries(folder: str) -> list:
    """受信メッセージ: the messages on the server (of a site of one person: on this PC), the newest first. Each has `id`, `date`, `state`
    ("inbox" | "spam" | "trash" | "waiting"), `form`, `page`, `subject`, `name`, `email`, `fields`
    ([[name, value or list of values]]), `ip`, `agent` and `mail` (what became of the mails). A message
    whose address is checked (`_mailcheck`) also has `verified` (when, or "") and `verified_by`."""
    return _ask(folder, "list")


def set_inquiries(folder: str, ids: list, state: str) -> int:
    return _ask(folder, "state", state, *ids)["done"] if ids else 0


def delete_inquiries(folder: str, ids: list) -> int:
    """Deletes messages of the trash or the spam for good."""
    return _ask(folder, "delete", *ids)["done"] if ids else 0


# ---------------------------------------------------------------- the mails


def mail_file() -> str:
    return os.path.join(os.environ.get("XDG_CONFIG_HOME") or os.path.expanduser("~/.config"), "officepress", "メール.toml")


_MAIL_SETTINGS = {"サーバー": "", "ポート": 587, "暗号化": "starttls", "ユーザー": "", "パスワード": "", "差出人": ""}


def mail_settings() -> dict | None:
    """The settings of the account's file, `{"sendmail": path}` with only the machine's own mail
    program, or None: there is no way to send."""
    path = mail_file()
    if not os.path.isfile(path):
        program = shutil.which("sendmail", path="/usr/sbin:/usr/lib:/usr/bin")
        return {"sendmail": program, "差出人": ""} if program else None
    raw = _site._read_toml(path)
    unknown = [k for k in raw if k not in _MAIL_SETTINGS]
    if unknown:
        raise SiteError(f"{path}: 知らないキーです: {unknown[0]}")
    c = dict(_MAIL_SETTINGS, **raw)
    if c["パスワード"] and os.name != "nt" and os.stat(path).st_mode & 0o077:
        raise SiteError(f"{path}: ほかの人が読めます。chmod 600 で、本人だけが読めるようにしてください")
    if c["暗号化"] not in ("starttls", "ssl", "なし"):
        raise SiteError(f"{path}: 暗号化は starttls、ssl、なし のどれかです")
    if c["暗号化"] == "なし" and c["パスワード"] and c["サーバー"] not in ("localhost", "127.0.0.1", "::1"):
        raise SiteError(f"{path}: 暗号化しないで、パスワードを送ることはできません")
    if not c["サーバー"]:
        program = shutil.which("sendmail", path="/usr/sbin:/usr/lib:/usr/bin")
        if not program:
            raise SiteError(f"{path}: サーバーがありません")
        c["sendmail"] = program
    return c


def _addresses(text: str) -> list:
    """`営業部 <a@example.com>, b@example.com` as addresses of a mail. A part that is not an
    address is left out."""
    from email.headerregistry import Address
    out = []
    for part in re.findall(r"(?:\"[^\"]*\"|<[^>]*>|[^,])+", text):
        spec = forms._address_of(part)
        if forms._EMAIL.match(spec):
            name = part[:part.rindex("<")].strip().strip('"').strip() if "<" in part else ""
            out.append(Address(name, addr_spec=spec))
    return out


_OWN_HEADERS = {"from", "to", "subject", "date", "message-id", "sender", "return-path", "received"}


def make_mail(m, values: dict, default_from: str):
    """(the message, the addresses it goes to), or None if nobody gets it."""
    from email.message import EmailMessage
    from email.policy import SMTP
    from email.utils import format_datetime, make_msgid
    msg = EmailMessage(policy=SMTP)
    to = _addresses(forms.fill(m.to, values, address=True))
    sender = _addresses(forms.fill(m.sender, values, address=True)) or _addresses(default_from)
    if not to:
        return None
    if not sender:
        raise SiteError("差出人のアドレスがありません(フォームの「送信元」か、メール.toml の「差出人」)")
    msg["From"], msg["To"] = sender[0], to
    msg["Subject"] = " ".join(forms.fill(m.subject, values).split())
    everyone = [a.addr_spec for a in to]
    for line in m.headers.split("\n"):
        name, colon, text = line.partition(":")
        name = name.strip()
        low = name.lower()
        if not colon or not re.fullmatch(r"[A-Za-z][A-Za-z0-9-]*", name) or low in _OWN_HEADERS \
                or low.startswith(("content-", "mime-", "resent-")) or name in msg:
            continue
        if low in ("reply-to", "cc", "bcc"):
            found = _addresses(forms.fill(text, values, address=True))
            if found and low != "bcc":
                msg[name] = found
            everyone += [a.addr_spec for a in found] if low != "reply-to" else []
        else:
            text = " ".join(forms.fill(text, values).split())
            if text:
                msg[name] = text
    msg["Date"] = format_datetime(_dt.datetime.now(_dt.timezone.utc))
    msg["Message-ID"] = make_msgid(domain=sender[0].domain)
    msg["Auto-Submitted"] = "auto-generated"
    msg.set_content(forms.fill(m.body, values, body=True, skip_blank=m.skip_blank) + "\n")
    return msg, sender[0].addr_spec, list(dict.fromkeys(everyone))


def send_mail(config: dict, msg, sender: str, to: list):
    if config.get("sendmail"):
        r = ops._run([config["sendmail"], "-i", "-f", sender, "--", *to], input=msg.as_bytes(), timeout=60)
        if not r.ok:
            raise OSError((r.err.strip() or f"sendmail: {r.rc}")[-300:])
        return
    import smtplib
    import ssl
    # The name that greets the mail server is the domain of the sender. Without one, smtplib looks
    # up the name of this machine, which takes tens of seconds where no DNS knows it (often a Mac).
    args = (config["サーバー"], int(config["ポート"]), sender.rpartition("@")[2])
    if config["暗号化"] == "ssl":
        link = smtplib.SMTP_SSL(*args, timeout=20, context=ssl.create_default_context())
    else:
        link = smtplib.SMTP(*args, timeout=20)
    with link:
        if config["暗号化"] == "starttls":
            link.starttls(context=ssl.create_default_context())
        if config["ユーザー"]:
            link.login(config["ユーザー"], config["パスワード"])
        link.send_message(msg, sender, to)


def send_mails(f, values: dict) -> dict:
    """Sends the mails of a form. Returns what became of each: {"メール": "", "メール (2)": ""} with
    "sent", "none" (nobody to send to) or the reason that it was not sent."""
    out = {}
    for label, m in (("メール", f.mail), ("メール (2)", f.mail2)):
        if m is f.mail2 and not m.on:
            continue
        try:
            config = mail_settings()
            made = make_mail(m, values, (config or {}).get("差出人", ""))
            if made is None:
                out[label] = "none"
            elif config is None:
                raise SiteError("サーバーに、メールを送る設定がありません")
            else:
                send_mail(config, *made)
                out[label] = "sent"
        except Exception as e:           # the message is stored: a mail that fails must not lose it
            out[label] = (str(e) or type(e).__name__)[:300]
    return out


# ---------------------------------------------------------------- one form that was sent


class Refused(Exception):
    """An answer without a page: (status, words)."""


@dataclass
class Answer:
    """What the browser gets: another address, or a page."""
    to: str = ""
    page: str = ""
    rest: object = None         # what is done after the answer
    cookie: str = ""
    status: int = 200
    file: str = ""              # a file to send instead of a page, and what it is
    kind: str = "text/html"


def sender_of(given: dict, kinds: dict) -> dict:
    """`subject`, `name` and `email` of a message. `kinds`: name of a field -> its type."""
    def first(name, kind):
        v = given.get(name) or next((given[n] for n in given if kinds[n] == kind and given[n]), "")
        return v if isinstance(v, str) else ""
    return {"subject": first("your-subject", ""), "name": first("your-name", ""), "email": first("your-email", "email")}


def has_disallowed(s, item: dict) -> bool:
    """True if a word of `禁止の語` is in the message."""
    words = "\n".join([item["ip"], item["agent"]] + [x for _n, v in item["fields"] for x in ([v] if isinstance(v, str) else v)]).casefold()
    return any(w.strip() and w.strip().casefold() in words for w in s.disallowed_words)


class Receiver:
    """What to do with a form that was sent. `work` is the server's working copy: the forms and the
    pages in it are those of the last publish."""

    def __init__(self, work: str):
        self.work = ops._repo_folder(work)
        self.repo = ops._origin(self.work) or ""
        if not self.repo or ops.parse_remote(self.repo).host is not None:
            raise SiteError(f"{self.work} is not the server's working copy of the site")
        self.repo = ops.parse_remote(self.repo).path
        self.store = store_path(self.repo)
        os.makedirs(self.store, mode=0o700, exist_ok=True)
        os.chmod(self.store, 0o700)
        self.lock = threading.Lock()
        self.times: dict = {}
        self.cleaned = 0.0

    def too_many(self, ip: str, clock: float, mailbox: str = "") -> bool:
        return self.over([(ip, PER_ADDRESS), ("", PER_SITE)] + ([("to:" + mailbox.lower(), PER_MAILBOX)] if mailbox else []), clock)

    def over(self, limits: list, clock: float | None = None) -> bool:
        """Counts one more for each key of `limits` ([(key, (number, seconds))]); True if one is full."""
        clock = time.monotonic() if clock is None else clock
        with self.lock:
            for key in [k for k, q in self.times.items() if not q or q[-1] < clock - PER_SITE[1]]:
                del self.times[key]
            full = False
            for key, (n, seconds) in limits:
                q = self.times.setdefault(key, deque())
                while q and q[0] <= clock - seconds:
                    q.popleft()
                full = full or len(q) >= n
            if not full:
                for key, _limit in limits:
                    self.times[key].append(clock)
            return full

    def take(self, sent: dict, ip: str = "", agent: str = "", now=None, clock: float | None = None) -> Answer:
        """Handles a form that a browser sent (name -> list of texts); raises `Refused`."""
        def said(key):
            return (sent.get(key) or [""])[0]
        s = _site.load_settings(self.work)
        f = forms.find_form(forms.list_forms(self.work, []), said("_form"))
        out = os.path.abspath(os.path.join(self.work, s.output))
        page = said("_page")
        if f is None or page not in ops._manifest(out) or not page.endswith(".html"):
            raise Refused(404, "このフォームは、いまは使えません。")
        with open(os.path.join(out, *page.split("/")), encoding="utf-8") as fh:
            html = fh.read()
        # the form as the last build put it into this page
        there = re.search(rf"<!--officepress-form {re.escape(f.id)}-->.*?<!--/officepress-form-->", html, re.S)
        if there is None:
            raise Refused(404, "このフォームは、いまは使えません。")
        address = (s.url or "/") + quote(page, safe="/-_.~")
        action = re.search(r'<form action="([^"]*)"', there.group(0)).group(1)
        given = forms.read_sent(f, sent)
        codes = forms.validate(f, given)
        c = check.load(self.work)
        mailbox = check.address_in(f, given) if check.applies(c, s, f) else ""

        def again(errors: dict, words: str):
            text = forms.render(f, _site._html.unescape(action), page, given, errors, words)
            return Answer(page=self.with_address(html[:there.start()] + text + html[there.end():], address))
        if codes:
            words = "accept_terms" if set(codes.values()) == {"accept_terms"} else "validation_error"
            return again({n: f.message(c) for n, c in codes.items()}, f.message(words))
        if self.too_many(ip, time.monotonic() if clock is None else clock, mailbox):
            return again({}, f.message("mail_sent_ng"))
        when = _site.site_now(s, now)
        item = self.item(f, s, given, page, address, ip, agent, when)
        if said(forms.TRAP).strip() or has_disallowed(s, item):
            item["state"] = "spam"
        elif mailbox:
            return self.ask(c, s, f, item, mailbox) or again({}, f.message("mail_sent_ng"))
        _write(os.path.join(self.store, item["id"] + ".json"), item)
        if item["state"] == "spam":
            return again({}, f.message("spam"))
        return Answer(to=f"{address}#{forms.anchor(f)}-sent", rest=lambda: self.send(f, s, given, item))

    @staticmethod
    def with_address(html: str, address: str) -> str:
        # the links of the page are written from its own address
        base = f'<base href="{_site._esc(address)}">'
        return re.sub(r"(?i)<head\b[^>]*>", lambda m: m.group(0) + base, html, count=1)

    def send(self, f, s, given: dict, item: dict):
        """Sends the mails of the form and the notices to the chats, and keeps what became of them."""
        def keep(sent):
            self.change(item["id"], lambda i: i.update(mail={**i.get("mail", {}), **sent}))
        keep(send_mails(f, self.values(f, s, given, item)))
        told = chat.send(self.work, s, f, item)
        if told:
            keep(told)

    def change(self, id: str, fn):
        """Changes a stored message with `fn(item)`. Returns it, or None if it is not there any more."""
        path = os.path.join(self.store, id + ".json")
        with self.lock:
            if not _ID.match(id) or not os.path.isfile(path):
                return None
            item = _read(path)
            fn(item)
            _write(path, item)
            return item

    # -- is the address the visitor's own? (`_mailcheck`)

    def ask(self, c, s, f, item: dict, mailbox: str):
        """Keeps the message until its address is confirmed, and sends the mail with the link.
        Returns the answer, or None if there is no way to confirm it."""
        now = time.time()
        if self.cleaned < now - 3600:
            self.cleaned = now
            clean(self.repo, now)
        link, kept = check.new_secret()
        browser, kept_browser = check.new_secret()
        item.update(state=WAITING, verified="", verified_by="", confirm={
            "address": mailbox, "made": int(now), "until": int(now) + c.hours * 3600, "link": kept, "browser": kept_browser})
        _write(os.path.join(self.store, item["id"] + ".json"), item)
        try:
            config = mail_settings()
            if config is None:
                raise SiteError("サーバーに、メールを送る設定がありません")
            m, values = check.mail(c, s, f.title, mailbox, f"{check.receiver_address(s)}?confirm={item['id']}.{link}", item["date"][:10])
            send_mail(config, *make_mail(m, values, config["差出人"]))
            state = "sent"
        except Exception as e:                  # the reason is for the people of the site
            state = (str(e) or type(e).__name__)[:300]
        self.change(item["id"], lambda i: i.update(mail={"確認のメール": state}))
        try:
            ways = check.ways(c)
        except SiteError as e:
            print(f"officepress receive: {e}", file=sys.stderr, flush=True)
            ways = []
        if not ways:
            return Answer(to=f"{item['url']}#{forms.anchor(f)}-check") if state == "sent" else None
        # `None`: Apple's page posts its answer back, which is a request from another site
        cookie = f"{COOKIE}={item['id']}.{browser}; Path=/; Max-Age=3600; Secure; HttpOnly; SameSite=None"
        return Answer(to=f"{check.receiver_address(s)}?wait={item['id']}", cookie=cookie)

    def find(self, token: str, key: str) -> dict | None:
        """The message of `<id>.<secret>`, if the secret is the one kept as `confirm[key]`."""
        id, _dot, secret = token.partition(".")
        path = os.path.join(self.store, id + ".json")
        if not _ID.match(id) or not os.path.isfile(path):
            return None
        item = _read(path)
        return item if check.matches(secret, item.get("confirm", {}).get(key, "")) else None

    def box(self, inner: str, item: dict | None = None, status: int = 200) -> Answer:
        """A page of the site with `inner` in the place of the form."""
        s = _site.load_settings(self.work)
        out = os.path.abspath(os.path.join(self.work, s.output))
        if item and item["page"] in ops._manifest(out):
            with open(os.path.join(out, *item["page"].split("/")), encoding="utf-8") as fh:
                html = fh.read()
            text = forms.render_box(item["form_id"], inner)
            new, n = re.subn(rf"(?s)<!--officepress-form {re.escape(item['form_id'])}-->.*?<!--/officepress-form-->", lambda m: text, html, count=1)
            if n:
                return Answer(page=self.with_address(new, item["url"]), status=status)
        link = f'<p><a href="{_site._esc(s.url)}">{_site._esc(s.title or s.url)}</a></p>' if s.url else ""
        return Answer(status=status, page=f'<!DOCTYPE html>\n<html lang="ja"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width">'
                      f"<title>{_site._esc(s.title or 'メールアドレスの確認')}</title></head><body>{forms.render_box('', inner)}{link}</body></html>")

    @staticmethod
    def words(text: str, bad: bool = False) -> str:
        return f'<div class="wpcf7-response-output{" wpcf7-failed" if bad else ""}" role="{"alert" if bad else "status"}">{_site._esc(text)}</div>'

    def button(self, name: str, value: str, label: str) -> str:
        e = _site._esc
        action = check.receiver_address(_site.load_settings(self.work))
        return (f'<form action="{e(action)}" method="post" class="wpcf7-form"><input type="hidden" name="{e(name)}" value="{e(value)}">'
                f'<p><input type="submit" class="wpcf7-form-control wpcf7-submit" value="{e(label)}"></p></form>')

    def gone(self) -> Answer:
        return self.box(self.words("この確認のアドレスは使えません。期限が切れたか、アドレスの一部が欠けています。お手数ですが、フォームからもう一度送ってください。", True),
                        status=404)

    def show_link(self, token: str) -> Answer:
        """The page of the link in the mail. It confirms nothing yet: programs that check mails open
        every link, but press no button."""
        item = self.find(token, "link")
        if item is None or not item["verified"] and item["confirm"]["until"] < time.time():
            return self.gone()
        if item["verified"]:
            return self.box(self.words("メールアドレスは、確認が済んでいます。"), item)
        return self.box(f"<p>フォーム「{_site._esc(item['form'])}」に書いたメールアドレスを確認します。「確認する」を押すと、メッセージを送ります。</p>\n"
                        + self.button("_confirm", token, "確認する"), item)

    def take_link(self, token: str) -> Answer:
        item = self.find(token, "link")
        if item is None or not item["verified"] and item["confirm"]["until"] < time.time():
            return self.gone()
        return self.accept(item["id"], "メール")

    def accept(self, id: str, by: str) -> Answer:
        """The address is the visitor's own: the message goes to the inbox, and its mails are sent once."""
        s = _site.load_settings(self.work)
        first = []

        def confirmed(i):
            if not i["verified"]:
                i.update(verified=f"{_site.site_now(s, None):%Y-%m-%d %H:%M:%S}", verified_by=by)
                if i["state"] == WAITING:       # not put into the trash meanwhile
                    i["state"] = "inbox"
                    first.append(True)
        item = self.change(id, confirmed)
        if item is None:
            return self.gone()
        f = forms.find_form(forms.list_forms(self.work, []), item["form_id"])
        rest = (lambda: self.send(f, s, dict(item["fields"]), item)) if first and f else None
        return Answer(to=f"{item['url']}#wpcf7-{item['form_id']}-sent", rest=rest)

    def show_ways(self, id: str, cookie: str, words: str = "") -> Answer:
        """After the form: the mail is on its way, or the visitor uses an account of Google or Apple."""
        item = self.find(cookie, "browser")
        c = check.load(self.work)
        if item is None or item["id"] != id:            # the browser keeps no cookies
            path = os.path.join(self.store, id + ".json")
            if not _ID.match(id) or not os.path.isfile(path):
                return self.gone()
            sent = _read(path).get("mail", {}).get("確認のメール") == "sent"
            return self.box(self.words(c.words if sent else forms.MESSAGES["mail_sent_ng"], not sent))
        if item["verified"]:
            return Answer(to=f"{item['url']}#wpcf7-{item['form_id']}-sent")
        sent = item["mail"].get("確認のメール") == "sent"
        head = (self.words(words, True) if words else "") + (self.words(c.words) if sent else "")
        ways = [openid.WAYS[w].title for w in check.ways(c)]
        asks = "".join(self.button("_with", t.lower(), f"{t} で確認する") for t in ways)
        if asks:
            head += (f"<p>{'メールの代わりに、' if sent else ''}{' か '.join(ways)} のアカウントでも確認できます。"
                     "アカウントのメールアドレスが、フォームに書いたアドレスと同じかだけを確かめます。</p>\n")
        return self.box(head + asks, item)

    def start(self, way: str, cookie: str) -> Answer:
        """Sends the visitor to Google or Apple."""
        item = self.find(cookie, "browser")
        s = _site.load_settings(self.work)
        if item is None or way not in check.ways(check.load(self.work)):
            return self.gone()
        state, kept = check.new_secret()
        nonce = secrets.token_urlsafe(24)
        self.change(item["id"], lambda i: i["confirm"].update(asked={"way": way, "state": kept, "nonce": nonce, "until": int(time.time()) + 900}))
        return Answer(to=openid.ask_address(way, check.receiver_address(s), f"{item['id']}.{state}", nonce))

    def come_back(self, got, cookie: str) -> Answer:
        """The visitor comes back from Google or Apple. Only the browser that sent the form can
        confirm it: a link with a state of somebody else does nothing."""
        item = self.find(cookie, "browser")
        id, _dot, state = got("state").partition(".")
        if item is None or item["id"] != id:
            return self.gone()
        asked: dict = {}

        def once(i):                            # a state is used one time
            a = i["confirm"].get("asked") or {}
            if check.matches(state, a.get("state", "")):
                asked.update(i["confirm"].pop("asked"))
        self.change(id, once)
        if not asked or asked["until"] < time.time():
            return self.show_ways(id, cookie, "時間が経ったので、確認できませんでした。もう一度押してください。")
        title = openid.WAYS[asked["way"]].title
        if got("error") or not got("code"):
            return self.show_ways(id, cookie, f"{title} での確認を取りやめました。")
        try:
            claims = openid.account(asked["way"], got("code"), check.receiver_address(_site.load_settings(self.work)), asked["nonce"])
            openid.confirm(asked["way"], claims, item["confirm"]["address"])
        except openid.NotConfirmed as e:
            return self.show_ways(id, cookie, str(e))
        except SiteError as e:
            print(f"officepress receive: {e}", file=sys.stderr, flush=True)
            return self.show_ways(id, cookie, f"{title} では、いま確認できません。")
        return self.accept(id, title)

    def item(self, f, s, given, page, address, ip, agent, when) -> dict:
        return {"id": f"{when:%Y%m%d-%H%M%S}-{secrets.token_hex(4)}", "date": f"{when:%Y-%m-%d %H:%M:%S}", "state": "inbox",
                "form": f.title, "form_id": f.id, "page": page, "url": address,
                **sender_of(given, {t.name: t.type for t in forms.form_tags(f)}),
                "fields": [[n, v] for n, v in given.items()], "ip": ip, "agent": agent[:300], "mail": {}}

    def values(self, f, s, given, item) -> dict:
        out = forms.mail_values(f, given)
        page = next((a for a in ops.list_articles(self.work) if os.path.splitext(a.path)[0] + ".html" == item["page"]), None)
        date, clock = item["date"].split(" ")
        special = {"_date": date, "_time": clock[:5], "_url": item["url"], "_remote_ip": item["ip"], "_user_agent": item["agent"],
                   "_contact_form_title": f.title, "_post_title": page.title if page else "", "_post_url": item["url"],
                   "_site_title": s.title, "_site_description": s.description, "_site_url": s.url,
                   "_site_domain": (urlsplit(s.url).hostname or "").removeprefix("www.")}
        out.update({k: (v, k == "_user_agent") for k, v in special.items()})
        return out


# ---------------------------------------------------------------- the web program


def cookie_of(headers, name: str) -> str:
    m = re.search(rf"(?:^|;\s*){re.escape(name)}=([A-Za-z0-9_.-]+)", headers.get("Cookie") or "")
    return m.group(1) if m else ""


def make_server(receiver: Receiver, host: str = "127.0.0.1", port: int = 8765):
    from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
    from . import _members, _orders, _shop
    members, orders = _members.Members(receiver), _orders.Shop(receiver)

    class Handler(BaseHTTPRequestHandler):
        server_version, sys_version = "officepress", ""
        timeout = 30

        def answer(self, status: int, text: str, kind: str = "text/plain", to: str = "", cookie: str = "", file: str = ""):
            data = text.encode("utf-8")
            member = self.path.startswith((_members.PREFIX, _shop.PREFIX))
            self.send_response(status)
            if to:
                self.send_header("Location", to)
            if cookie:
                self.send_header("Set-Cookie", cookie)
            self.send_header("Content-Type", kind if file else kind + "; charset=utf-8")
            self.send_header("Content-Length", str(os.path.getsize(file) if file else len(data)))
            self.send_header("Cache-Control", "no-store")
            self.send_header("X-Content-Type-Options", "nosniff")
            # an address of ours can hold a secret. With `no-referrer` a browser does not say either from
            # which site a form comes, and the login wants to know that
            # (the address of an order is a secret that lasts, and its page has no form)
            self.send_header("Referrer-Policy", "same-origin" if member and not self.path.startswith(_shop.PREFIX + "order") else "no-referrer")
            if member:
                self.send_header("X-Robots-Tag", "noindex")
                self.send_header("X-Frame-Options", "SAMEORIGIN")
            self.send_header("Connection", "close")
            self.end_headers()
            if self.command != "HEAD" and file:
                with open(file, "rb") as fh:
                    shutil.copyfileobj(fh, self.wfile)
            elif self.command != "HEAD":
                self.wfile.write(data)
            self.wfile.flush()
            self.close_connection = True

        def cookie(self) -> str:
            return cookie_of(self.headers, COOKIE)

        def ip(self) -> str:
            ip = self.client_address[0]
            if ip in ("127.0.0.1", "::1"):
                # the web server in front adds the address it saw at the end
                ip = self.headers.get("X-Forwarded-For", "").split(",")[-1].strip()[:64] or ip
            return ip

        def back(self, got):
            """From Google or Apple: to the login of a member, or to the check of a form."""
            if got("state").startswith(LOGIN):
                return members.come_back(got, cookie_of(self.headers, _members.COOKIE_ASK))
            return receiver.come_back(got, self.cookie())

        def reply(self, work):
            try:
                a = work()
            except Refused as e:
                self.answer(e.args[0], e.args[1] + "\n")
                return
            except Exception as e:
                # the log has the kind of the fault, not what the visitor wrote
                print(f"officepress receive: {type(e).__name__}", file=sys.stderr, flush=True)
                self.answer(500, forms.MESSAGES["mail_sent_ng"] + "\n")
                return
            if a.to:
                self.answer(303, "", to=a.to, cookie=a.cookie)
            else:
                self.answer(a.status, a.page, a.kind, cookie=a.cookie, file=a.file)
            if a.rest:
                try:
                    a.rest()            # the visitor does not wait for the mails
                except Exception as e:
                    print(f"officepress receive: {type(e).__name__}", file=sys.stderr, flush=True)

        def do_GET(self):
            if self.path.startswith(_members.PREFIX):
                self.reply(lambda: members.handle("GET", self.path[len(_members.PREFIX):], dict, self.headers, self.ip()))
                return
            if self.path.startswith(_shop.PREFIX):
                self.reply(lambda: orders.handle("GET", self.path[len(_shop.PREFIX):], dict, self.headers, self.ip()))
                return
            try:
                q = parse_qs(urlsplit(self.path).query, encoding="utf-8", errors="replace", max_num_fields=50)
            except ValueError:
                q = {}

            def got(key):
                return (q.get(key) or [""])[0]
            if got("confirm"):
                self.reply(lambda: receiver.show_link(got("confirm")))
            elif got("wait"):
                self.reply(lambda: receiver.show_ways(got("wait"), self.cookie()))
            elif got("state") and self.command == "GET":
                self.reply(lambda: self.back(got))
            else:
                self.answer(405, "お問い合わせフォームを受け取る所です。サイトのページのフォームから送ってください。\n")

        do_HEAD = do_GET

        def do_POST(self):
            size = self.headers.get("Content-Length", "")
            if not re.fullmatch(r"[0-9]{1,9}", size) or int(size) > MAX_BODY:
                self.answer(413, "送られた内容が大きすぎます。\n")
                return
            if self.headers.get_content_type() != "application/x-www-form-urlencoded":
                self.answer(415, "この形では受け取れません。\n")
                return
            data = self.rfile.read(int(size)).decode("ascii", "replace")
            try:
                sent = parse_qs(data, keep_blank_values=True, encoding="utf-8", errors="replace", max_num_fields=300)
            except ValueError:
                self.answer(400, "この形では受け取れません。\n")
                return

            def got(key):
                return (sent.get(key) or [""])[0]
            if self.path.startswith(_members.PREFIX):
                self.reply(lambda: members.handle("POST", self.path[len(_members.PREFIX):], lambda: sent, self.headers, self.ip()))
            elif self.path.startswith(_shop.PREFIX):
                self.reply(lambda: orders.handle("POST", self.path[len(_shop.PREFIX):], lambda: sent, self.headers, self.ip()))
            elif got("_confirm"):
                self.reply(lambda: receiver.take_link(got("_confirm")))
            elif got("_with"):
                self.reply(lambda: receiver.start(got("_with"), self.cookie()))
            elif got("state") and "_form" not in sent:
                self.reply(lambda: self.back(got))
            else:
                self.reply(lambda: receiver.take(sent, self.ip(), self.headers.get("User-Agent", "")))

        def log_message(self, format, *args):
            pass                        # the log of the web server in front has the addresses

    class Server(ThreadingHTTPServer):
        request_queue_size = 128            # with the 5 of the library, a few senders at the same moment are cut off
        daemon_threads = False          # a stop waits for the mails

    return Server((host, port), Handler)


def receive(work: str, host: str = "127.0.0.1", port: int = 8765):
    """Runs until it is stopped."""
    import signal
    r = Receiver(work)
    server = make_server(r, host, port)

    def stop(*_a):
        threading.Thread(target=server.shutdown).start()
    signal.signal(signal.SIGTERM, stop)
    print(f"http://{host}:{server.server_address[1]}  {r.store}", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()


def test_mail(to: str) -> None:
    """Sends one mail with the settings of this account, to see if they work."""
    config = mail_settings()
    if config is None:
        raise SiteError(f"メールを送る設定がありません({mail_file()})")
    made = make_mail(forms.Mail(to=to, subject="aiseed press のメールの確認",
                                body="このメールが届いていれば、お問い合わせフォームのメールも送れます。"), {}, config["差出人"])
    if made is None:
        raise SiteError(f"メールアドレスではありません: {to}")
    send_mail(config, *made)


# ---------------------------------------------------------------- the command line


def add_commands(cmd):
    p = cmd("receive", "on the server: receive the contact forms of the site (for the web server on this machine)",
            json_opt=False)
    p.add_argument("--host", default="127.0.0.1")
    p.add_argument("--port", type=int, default=8765)
    p.add_argument("--test-mail", metavar="ADDRESS", help="only send one mail to this address, to check the settings")
    p.add_argument("--test-chat", metavar="NAME", help="only send one notice to this chat, to check the settings")
    cmd("forms-start", "for a site of one person: receive the forms on Cloudflare (makes a D1 database in your account)")
    p = cmd("inquiries", "the messages that the contact forms received")
    p.add_argument("--state", choices=STATES + (WAITING,), help="only these")
    p = cmd("inquiry", "put messages into the inbox, the spam or the trash, or delete them for good")
    p.add_argument("state", choices=STATES + ("delete",))
    p.add_argument("id", nargs="+")


def run(a, emit):
    js = getattr(a, "json", False)
    if a.cmd == "receive":
        if a.test_mail:
            try:
                test_mail(a.test_mail)
            except OSError as e:
                raise SiteError(f"メールを送れませんでした: {e}")
            print("メールを送りました。")
            return 0
        if a.test_chat:
            chat.test(a.test_chat)
            print("チャットに送りました。")
            return 0
        receive(a.folder, a.host, a.port)
        return 0
    if a.cmd == "forms-start":
        r = start_forms(a.folder)
        emit({"status": r}, js, r)
        return 0
    if a.cmd == "inquiries":
        if ops.is_personal(a.folder):
            try:
                fetch_inquiries(a.folder)
            except SiteError as e:
                print(f"officepress inquiries: {e}", file=sys.stderr)       # those of this PC are still shown
        found = [i for i in list_inquiries(a.folder) if a.state in (None, i["state"])]
        emit(found, js, "\n".join(f"{i['id']}  {i['state']}  {i['form']}  {i['name']} <{i['email']}>  {i['subject']}" for i in found)
             or "(no message)")
        return 0
    if a.cmd == "inquiry":
        n = delete_inquiries(a.folder, a.id) if a.state == "delete" else set_inquiries(a.folder, a.id, a.state)
        emit({"done": n}, js, str(n))
        return 0
    return None
