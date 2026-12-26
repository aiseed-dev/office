"""Receives the contact forms of the site, on the server: the web program, the mails, the store.

    officepress receive <the server's working copy>

listens on this machine only (127.0.0.1), and the web server of the site passes `/officepress-form`
on to it. A form that is accepted is written as one file into the folder
`<repository without .git>.問い合わせ/`, next to the bare repository: it holds names and
addresses, so it is never in git, in the site folder or on the site. Then the mails of the form
are sent. The app reads the folder over ssh (`officepress-inquiries`, `_siteserver`).

The answer needs no JavaScript: after a form is accepted the browser goes back to the page, which
shows the words of thanks (`:target`); otherwise it gets the page again with what was typed and
what is wrong with it.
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
from urllib.parse import parse_qs, quote, urlsplit

from . import _forms as forms
from . import _siteops as ops
from . import site as _site

SiteError = ops.SiteError

STATES = ("inbox", "spam", "trash")
_ID = re.compile(r"^\d{8}-\d{6}-[0-9a-f]{8}$")
MAX_BODY = 64 * 1024
# how many forms are taken: (number, seconds), from one address and in all
PER_ADDRESS, PER_SITE = (5, 600), (300, 3600)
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


# ---------------------------------------------------------------- from the writer's PC


def _ask(folder: str, *args: str) -> object:
    f = ops._repo_folder(folder)
    s = _site.load_settings(f)
    if ops._personal(s):
        raise SiteError("個人のサイトには、フォームを受け取るサーバーがありません")
    url = ops._origin(f) or s.repo
    if not url:
        raise SiteError("no server: the site folder has no origin")
    remote = ops.parse_remote(url)
    if remote.host is None:
        return command(remote.path, list(args))
    r = ops._on_server(remote, ["officepress-inquiries", *args], timeout=60)
    line = next((x for x in reversed(r.out.strip().splitlines()) if x[:1] in "[{"), "")
    if not r.ok or not line:
        raise SiteError((r.err.strip() or r.out.strip() or f"the server returned {r.rc}")[-400:])
    return json.loads(line)


def command(repo: str, args: list) -> object:
    """What the app asks for: `list`, `state <state> <id>...`, `delete <id>...`."""
    word, rest = (args[0], args[1:]) if args else ("", [])
    if word == "list" and not rest:
        return stored(repo)
    if word == "state" and len(rest) > 1:
        return {"done": set_state(repo, rest[1:], rest[0])}
    if word == "delete" and rest:
        return {"done": remove(repo, rest)}
    raise SiteError("officepress-inquiries は、list、state、delete だけを受け付けます")


def list_inquiries(folder: str) -> list:
    """受信メッセージ: the messages on the server, the newest first. Each has `id`, `date`, `state`
    ("inbox" | "spam" | "trash"), `form`, `page`, `subject`, `name`, `email`, `fields`
    ([[name, value or list of values]]), `ip`, `agent` and `mail` (what became of the mails)."""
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
    args = (config["サーバー"], int(config["ポート"]))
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

    def too_many(self, ip: str, clock: float) -> bool:
        with self.lock:
            for key in [k for k, q in self.times.items() if not q or q[-1] < clock - PER_SITE[1]]:
                del self.times[key]
            full = False
            for key, (n, seconds) in ((ip, PER_ADDRESS), ("", PER_SITE)):
                q = self.times.setdefault(key, deque())
                while q and q[0] <= clock - seconds:
                    q.popleft()
                full = full or len(q) >= n
            if not full:
                self.times[ip].append(clock)
                self.times[""].append(clock)
            return full

    def take(self, sent: dict, ip: str = "", agent: str = "", now=None, clock: float | None = None) -> tuple:
        """Handles what a browser sent (name -> list of texts). Returns (the address to go to, "",
        what is left to do) or ("", the page to show, None); raises `Refused`."""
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

        def again(errors: dict, words: str):
            text = forms.render(f, _site._html.unescape(action), page, given, errors, words)
            full = html[:there.start()] + text + html[there.end():]
            # the links of the page are written from its own address
            base = f'<base href="{_site._esc(address)}">'
            full = re.sub(r"(?i)<head\b[^>]*>", lambda m: m.group(0) + base, full, count=1)
            return "", full, None
        if codes:
            words = "accept_terms" if set(codes.values()) == {"accept_terms"} else "validation_error"
            return again({n: f.message(c) for n, c in codes.items()}, f.message(words))
        if self.too_many(ip, time.monotonic() if clock is None else clock):
            return again({}, f.message("mail_sent_ng"))
        when = _site.site_now(s, now)
        item = self.item(f, s, given, page, address, ip, agent, when)
        words = "\n".join([ip, agent] + [x for _n, v in item["fields"] for x in ([v] if isinstance(v, str) else v)]).casefold()
        if said(forms.TRAP).strip() or any(w.strip() and w.strip().casefold() in words for w in s.disallowed_words):
            item["state"] = "spam"
        path = os.path.join(self.store, item["id"] + ".json")
        _write(path, item)
        if item["state"] == "spam":
            return again({}, f.message("spam"))
        values = self.values(f, s, given, item)

        def mails():
            item["mail"] = send_mails(f, values)
            with self.lock:
                if os.path.isfile(path):         # not deleted meanwhile
                    _write(path, dict(_read(path), mail=item["mail"]))
        return f"{address}#{forms.anchor(f)}-sent", "", mails

    def item(self, f, s, given, page, address, ip, agent, when) -> dict:
        kinds = {t.name: t.type for t in forms.form_tags(f)}

        def first(name, kind):
            v = given.get(name) or next((given[n] for n in given if kinds[n] == kind and given[n]), "")
            return v if isinstance(v, str) else ""
        return {"id": f"{when:%Y%m%d-%H%M%S}-{secrets.token_hex(4)}", "date": f"{when:%Y-%m-%d %H:%M:%S}", "state": "inbox",
                "form": f.title, "form_id": f.id, "page": page, "url": address,
                "subject": given.get("your-subject") if isinstance(given.get("your-subject"), str) else "",
                "name": first("your-name", ""), "email": first("your-email", "email"),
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


def make_server(receiver: Receiver, host: str = "127.0.0.1", port: int = 8765):
    from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

    class Handler(BaseHTTPRequestHandler):
        server_version, sys_version = "officepress", ""
        timeout = 30

        def answer(self, status: int, text: str, kind: str = "text/plain", to: str = ""):
            data = text.encode("utf-8")
            self.send_response(status)
            if to:
                self.send_header("Location", to)
            self.send_header("Content-Type", kind + "; charset=utf-8")
            self.send_header("Content-Length", str(len(data)))
            self.send_header("Cache-Control", "no-store")
            self.send_header("X-Content-Type-Options", "nosniff")
            self.send_header("Connection", "close")
            self.end_headers()
            if self.command != "HEAD":
                self.wfile.write(data)
            self.wfile.flush()
            self.close_connection = True

        def do_GET(self):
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
            try:
                ip = self.client_address[0]
                if ip in ("127.0.0.1", "::1"):
                    # the web server in front adds the address it saw at the end
                    ip = self.headers.get("X-Forwarded-For", "").split(",")[-1].strip()[:64] or ip
                to, page, rest = receiver.take(sent, ip, self.headers.get("User-Agent", ""))
            except Refused as e:
                self.answer(e.args[0], e.args[1] + "\n")
                return
            except Exception as e:
                # the log has the kind of the fault, not what the visitor wrote
                print(f"officepress receive: {type(e).__name__}", file=sys.stderr, flush=True)
                self.answer(500, forms.MESSAGES["mail_sent_ng"] + "\n")
                return
            if to:
                self.answer(303, "", to=to)
                rest()                  # the visitor does not wait for the mails
            else:
                self.answer(200, page, "text/html")

        def log_message(self, format, *args):
            pass                        # the log of the web server in front has the addresses

    class Server(ThreadingHTTPServer):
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
    made = make_mail(forms.Mail(to=to, subject="OfficePress のメールの確認",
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
    p = cmd("inquiries", "the messages that the contact forms received")
    p.add_argument("--state", choices=STATES, help="only these")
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
        receive(a.folder, a.host, a.port)
        return 0
    if a.cmd == "inquiries":
        found = [i for i in list_inquiries(a.folder) if a.state in (None, i["state"])]
        emit(found, js, "\n".join(f"{i['id']}  {i['state']}  {i['form']}  {i['name']} <{i['email']}>  {i['subject']}" for i in found)
             or "(no message)")
        return 0
    if a.cmd == "inquiry":
        n = delete_inquiries(a.folder, a.id) if a.state == "delete" else set_inquiries(a.folder, a.id, a.state)
        emit({"done": n}, js, str(n))
        return 0
    return None
