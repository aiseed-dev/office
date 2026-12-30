# Tests of the plugin メールアドレスの本人確認: the settings, the mail with the link, the page of the link,
# and the confirmation with Google and Apple against a small program that plays both.
# Run by the aiseed press job of tests.yml. By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_site_mailcheck.py
import base64
import dataclasses
import email
import email.policy
import http.client
import http.server
import json
import os
import re
import shutil
import socketserver
import subprocess
import sys
import tempfile
import threading
import time
from urllib.parse import parse_qs, urlencode, urlsplit

root = os.path.realpath(tempfile.mkdtemp(prefix="ow-mailcheck-"))
home = os.path.join(root, "home")
os.makedirs(home)
open(os.path.join(home, "gitconfig"), "w").close()
# never the user's own git / ssh / mail settings
os.environ.update(HOME=home, USERPROFILE=home, GIT_CONFIG_GLOBAL=os.path.join(home, "gitconfig"), GIT_CONFIG_NOSYSTEM="1",
                  XDG_CONFIG_HOME=os.path.join(home, ".config"))
for k in ("CLOUDFLARE_API_TOKEN", "CLOUDFLARE_ACCOUNT_ID", "OFFICEWORK_SSH_CONFIG", "GIT_SSH_COMMAND", "http_proxy", "https_proxy"):
    os.environ.pop(k, None)

from officepress import _forms as forms  # noqa: E402
from officepress import _inquiries as inq  # noqa: E402
from officepress import _mailcheck as mc  # noqa: E402
from officepress import _openid as openid  # noqa: E402
from officepress import _siteops as ops  # noqa: E402
from officepress import site  # noqa: E402

os.environ["PYTHONPATH"] = os.path.dirname(os.path.dirname(os.path.abspath(site.__file__)))


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


def refused(fn, *a, kind=site.SiteError):
    try:
        fn(*a)
    except kind as e:
        return str(e)
    check(False, f"{fn.__name__} was accepted")


def write(p, t, mode=None):
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, "w", encoding="utf-8", newline="\n") as f:
        f.write(t)
    if mode:
        os.chmod(p, mode)


def read(p):
    with open(p, encoding="utf-8") as f:
        return f.read()


def command(*a):
    return subprocess.run([sys.executable, "-m", "officepress", *a], capture_output=True, text=True, encoding="utf-8")


# ---------------------------------------------------------------- the settings
bare, S = os.path.join(root, "srv", "blog.git"), os.path.join(root, "site")
W, OUT = os.path.join(root, "srv", "blog"), os.path.join(root, "www")
site.setup_server(bare)
site.setup_clone(bare, S, title="サンプル商店")
CONF = (f"タイトル = \"サンプル商店\"\nURL = \"https://www.example.jp\"\nリポジトリー = '{bare}'\n公開先 = \"folder\"\n公開フォルダー = '{OUT}'\n"
        f"禁止の語 = [\"casino\"]\nサーバーのPython = '{sys.executable}'\n")
write(os.path.join(S, "サイト.toml"), CONF)
ops.set_writer(S, "山田 花子", "hanako@example.jp")
f = forms.new_form()
f.mail.to, f.mail2.on = "boss@example.jp", True
f = site.save_form(S, f)
page = site.add_form_page(S, f.id)
check([(p.id, p.on) for p in site.list_plugins(S)] == [("toc", False), ("related", False), ("analytics", False), ("mail-check", False), ("members", False), ("shop", False), ("chat", False)] and not os.path.exists(os.path.join(S, "プラグイン")), "off at first")
r = site.build(S, os.path.join(root, "o"))
check("-check" not in read(os.path.join(root, "o", "お問い合わせ.html")), "off: nothing on the page")
r = command("plugin", S, "mail-check", "on", "--json")
check(r.returncode == 0 and [(p["on"], p["notes"]) for p in json.loads(r.stdout) if p["id"] == "mail-check"] == [(True, [])], r)
c = mc.load(S)
check(c == mc.MailCheck(on=True), c)
c.words, c.subject, c.body, c.skip, c.hours, c.google = 'a "b"\nc', "[_site_title] 'x' \"y\"", "[_confirm_url]\n\"\"\"\n\n[your-name]", ["1a2b3c4"], 2, True
c = mc.save(S, c)
check(mc.load(S) == c and c.words == 'a "b" c' and "”””" in c.body, (mc.load(S), c))
check(any("[your-name]" in n for n in mc.notes(S)), "what the visitor wrote is not for this mail")
check("_confirm_url" in refused(mc.save, S, mc.MailCheck(body="x")) and "168" in refused(mc.save, S, mc.MailCheck(hours=0)), "wrong settings")
write(os.path.join(S, "サイト.toml"), CONF.replace("URL = \"https://www.example.jp\"\n", ""))
check(any("URL" in n for n in mc.notes(S)) and not mc.applies(c, site.load_settings(S), f), "no address of the site")
write(os.path.join(S, "サイト.toml"), CONF)
check(not mc.applies(mc.MailCheck(on=True, skip=[f.id]), site.load_settings(S), f), "a form that is not checked")
mc.save(S, mc.MailCheck(on=True))
r = site.build(S, os.path.join(root, "o"))
h = read(os.path.join(root, "o", "お問い合わせ.html"))
check(f'id="wpcf7-{f.id}-check"' in h and mc.WORDS in h and not os.path.exists(os.path.join(root, "o", "プラグイン")), h)

# ---------------------------------------------------------------- what an account says
G = {"email": "Taro@gmail.com", "email_verified": True}
openid.confirm("google", G, "taro@GMAIL.com")
openid.confirm("google", {"email": "a@example.jp", "email_verified": "true", "hd": "example.jp"}, "a@example.jp")
openid.confirm("apple", {"email": "a@example.jp", "email_verified": "true", "is_private_email": "false"}, "a@example.jp")
for way, claims, address in (("google", G, "jiro@gmail.com"), ("google", dict(G, email_verified=False), "taro@gmail.com"),
                             ("google", {"email_verified": True}, ""), ("google", {"email": "a@example.jp", "email_verified": True}, "a@example.jp"),
                             ("google", {"email": "a@notgmail.com", "email_verified": True}, "a@notgmail.com"),
                             ("apple", {"email": "a@example.jp", "email_verified": "false"}, "a@example.jp"),
                             ("apple", {"email": "x@privaterelay.appleid.com", "email_verified": True, "is_private_email": "true"}, "a@example.jp")):
    refused(openid.confirm, way, claims, address, kind=openid.NotConfirmed)

if os.name == "nt":
    # The program runs on the server, which is not Windows (test_site_server.py)
    shutil.rmtree(root, ignore_errors=True)
    print("site mail check: ok (without the server)")
    sys.exit(0)

# ---------------------------------------------------------------- the mail and its link
p = site.publish(S)
check(p.status == "published", p.error)
check(any("メールを送る設定が" in w for w in p.warnings) or shutil.which("sendmail", path="/usr/sbin:/usr/lib:/usr/bin"), p.warnings)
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
conf = os.path.join(home, ".config", "officepress", "メール.toml")
MAILCONF = f'サーバー = "127.0.0.1"\nポート = {smtp.server_address[1]}\n暗号化 = "なし"\n差出人 = "サンプル商店 <web@example.jp>"\n'
write(conf, MAILCONF)
rec = inq.Receiver(W)
server = inq.make_server(rec, port=0)
threading.Thread(target=server.serve_forever, daemon=True).start()
n_ip = [0]


def ask(method, query="", values=None, cookie="", ip=None):
    n_ip[0] += 1
    con = http.client.HTTPConnection("127.0.0.1", server.server_address[1], timeout=20)
    head = {"X-Forwarded-For": ip or f"192.0.2.{n_ip[0]}", "User-Agent": "test"}
    if cookie:
        head["Cookie"] = "other=1; " + cookie
    if values is not None:
        head["Content-Type"] = "application/x-www-form-urlencoded"
    con.request(method, "/officepress-form" + query, urlencode(values) if values is not None else None, head)
    a = con.getresponse()
    check(a.getheader("Referrer-Policy") == "no-referrer" and a.getheader("Cache-Control") == "no-store", a.getheaders())
    return a.status, a.getheader("Location") or "", a.read().decode(), a.getheader("Set-Cookie") or ""


def wait(fn):
    for _ in range(200):
        if fn():
            return
        threading.Event().wait(0.05)
    check(False, "nothing came")


def newest():
    return max(inq.stored(bare), key=lambda i: os.stat(os.path.join(rec.store, i["id"] + ".json")).st_ctime_ns)


def get(id):
    return next(i for i in inq.stored(bare) if i["id"] == id)


def edit_item(id, fn):
    path = os.path.join(rec.store, id + ".json")
    i = json.loads(read(path))
    fn(i)
    inq._write(path, i)


def form(address):
    return {"_form": f.id, "_page": "お問い合わせ.html", "_confirm_url": "", "your-name": "佐藤 http://spam.example", "your-email": address,
            "your-subject": "営業時間", "your-message": "開いていますか。"}


PAGE = "https://www.example.jp/%E3%81%8A%E5%95%8F%E3%81%84%E5%90%88%E3%82%8F%E3%81%9B.html"
BACK = "https://www.example.jp/officepress-form"
status, to, _b, cookie = ask("POST", values=form("taro@example.net"))
check((status, to, cookie) == (303, f"{PAGE}#wpcf7-{f.id}-check", ""), (status, to, cookie))
item = newest()
check((item["state"], item["verified"], item["mail"]) == ("waiting", "", {"確認のメール": "sent"}), item)
check(len(mails) == 1 and mails[0][0] == ["taro@example.net"], "only the mail to confirm: not the one of the form, not its answer")
text = mails[0][1].get_content().replace("\r\n", "\n")
check("spam" not in text and "開いて" in text and "開いていますか" not in text and "営業時間" not in str(mails[0][1]["Subject"]), text)
link = re.search(r"https://www\.example\.jp/officepress-form\?confirm=(\S+)", text).group(1)
check(link.split(".")[1] not in json.dumps(item), "the secret itself is not kept")
# programs that check mails open the link: nothing happens
for method in ("GET", "HEAD", "GET"):
    status, to, body, _c = ask(method, "?confirm=" + link)
    check(status == 200 and get(item["id"])["state"] == "waiting", (method, status))
check('name="_confirm"' in body and "確認する" in body and "開いていますか" not in body and 'class="site-nav"' in body and "<textarea" not in body
      and f'<base href="{PAGE}">' in body and f'action="{BACK}"' in body, body)
for bad in (link[:-1], link + "x", "x" + link, item["id"], "../../x.y", item["id"] + ".", item["id"][:-1] + ("1" if item["id"][-1] == "0" else "0") + "." + link.split(".")[1]):
    check(ask("GET", "?" + urlencode({"confirm": bad}))[0] == 404 and ask("POST", values={"_confirm": bad})[0] == 404, bad)
check(get(item["id"])["state"] == "waiting" and len(mails) == 1, "still waiting")
status, to, _b, _c = ask("POST", values={"_confirm": link})
check((status, to) == (303, f"{PAGE}#wpcf7-{f.id}-sent"), (status, to))
wait(lambda: len(mails) == 3 and len(get(item["id"])["mail"]) == 3)
i = get(item["id"])
check((i["state"], i["verified_by"], [m[0] for m in mails[1:]]) == ("inbox", "メール", [["boss@example.jp"], ["taro@example.net"]]) and i["verified"], i)
check("佐藤" in mails[1][1].get_content() and i["mail"] == {"確認のメール": "sent", "メール": "sent", "メール (2)": "sent"}, i)
# pressed again, at the same time or later: the mails do not go twice
got = []
ts = [threading.Thread(target=lambda: got.append(ask("POST", values={"_confirm": link})[0])) for _ in range(4)]
[t.start() for t in ts], [t.join() for t in ts]
threading.Event().wait(0.3)
check(got == [303] * 4 and len(mails) == 3 and "済んでいます" in ask("GET", "?confirm=" + link)[2], (got, len(mails)))
# the reader does not get what is kept of the secrets
seen = site.list_inquiries(S)
check(all("confirm" not in x for x in seen) and next(x for x in seen if x["id"] == i["id"])["verified_by"] == "メール", seen)

# spam: no mail to anybody
status, _t, body, _c = ask("POST", values=dict(form("a@example.net"), **{"your-message": "casino"}))
check(status == 200 and forms.MESSAGES["spam"] in body and len(mails) == 3 and newest()["state"] == "spam", status)
# the third mail in an hour is the last one to one address, from wherever it is asked
check([ask("POST", values=form(a))[0] for a in ("B@example.net", "b@example.net", "b@EXAMPLE.net", "b@example.net")] == [303] * 3 + [200], "a flood")
check(len(mails) == 6, len(mails))
# too late
item = newest()
link = re.search(r"confirm=(\S+)", mails[-1][1].get_content()).group(1)
edit_item(item["id"], lambda x: x["confirm"].update(until=int(time.time()) - 1))
check(ask("GET", "?confirm=" + link)[0] == 404 and ask("POST", values={"_confirm": link})[0] == 404 and get(item["id"])["state"] == "waiting", "too late")
# put into the trash meanwhile: it stays there
edit_item(item["id"], lambda x: (x["confirm"].update(until=int(time.time()) + 100), x.update(state="trash")))
check(ask("POST", values={"_confirm": link})[0] == 303 and get(item["id"])["state"] == "trash" and get(item["id"])["verified"], "the trash")
threading.Event().wait(0.2)
check(len(mails) == 6, "and no mail goes")
# only old messages that wait are deleted
before = {x["id"]: x["state"] for x in inq.stored(bare)}
waiting = [k for k, v in before.items() if v == "waiting"]
check(waiting and inq.clean(bare) == 0 and inq.clean(bare, time.time() + 6.9 * 86400) == 0, "not yet")
check(inq.clean(bare, time.time() + 7.1 * 86400) == len(waiting) and {x["id"] for x in inq.stored(bare)} == set(before) - set(waiting), "a week later")
# the mail cannot go: the visitor is told, and the reason is kept
write(conf, MAILCONF.replace(str(smtp.server_address[1]), "1"))
status, _t, body, _c = ask("POST", values=form("c@example.net"))
check(status == 200 and forms.MESSAGES["mail_sent_ng"] in body and newest()["state"] == "waiting" and newest()["mail"]["確認のメール"] != "sent", body[:200])
write(conf, MAILCONF)
# the page of the form is gone: the link still works
status = ask("POST", values=form("d@example.net"))[0]
link = re.search(r"confirm=(\S+)", mails[-1][1].get_content()).group(1)
edit_item(newest()["id"], lambda x: x.update(page="無い.html"))
status, _t, body, _c = ask("GET", "?confirm=" + link)
check(status == 200 and 'name="_confirm"' in body and "サンプル商店" in body, body)

# ---------------------------------------------------------------- Google and Apple
asked: list = []
reply: dict = {}


class Provider(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        q = {k: v[0] for k, v in parse_qs(self.rfile.read(int(self.headers["Content-Length"])).decode()).items()}
        asked.append(q)
        claims = dict({"iss": openid.WAYS[self.path[1:]].issuers[0], "aud": q["client_id"], "exp": time.time() + 600,
                       "email_verified": True}, **reply)
        token = ".".join(base64.urlsafe_b64encode(x).rstrip(b"=").decode() for x in (b"{}", json.dumps(claims).encode(), b"sig"))
        data = json.dumps({"id_token": token} if q["code"] == "good" else {"error": "invalid_grant"}).encode()
        self.send_response(200 if q["code"] == "good" else 400)
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *a):
        pass


prov = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Provider)
threading.Thread(target=prov.serve_forever, daemon=True).start()
for k in openid.WAYS:
    openid.WAYS[k] = dataclasses.replace(openid.WAYS[k], token=f"http://127.0.0.1:{prov.server_address[1]}/{k}")
ids, key = openid.settings_file(), os.path.join(home, "AuthKey.p8")
subprocess.run(["openssl", "genpkey", "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:P-256", "-out", key], check=True, capture_output=True)
os.chmod(key, 0o600)
IDS = ('[Google]\nクライアントID = "g.apps"\nシークレット = "the-secret-of-google"\n\n[Apple]\nサービスID = "jp.example.web"\nチームID = "TEAM123456"\n'
       f"キーID = \"KEY1234567\"\nキーのファイル = '{key}'\n")
site.set_plugin(S, "mail-check", True)
c = mc.load(S)
c.google = c.apple = True
mc.save(S, c)
p = site.publish(S)
check(p.status == "published" and sum("外部のID.toml" in w for w in p.warnings) == 2, p.warnings)
check(ask("POST", values=form("e@example.net"))[1].endswith("-check"), "without the settings of the server only the mail")
write(ids, IDS, 0o644)
check("chmod 600" in refused(openid.settings), "a secret that others can read")
os.chmod(ids, 0o600)
check(set(openid.settings()) == {"google", "apple"} and mc.ways(mc.load(W)) == ["google", "apple"], "ready")
# the secret of Apple is a JWT that its key has signed
j = openid.apple_secret(openid.settings()["apple"], 1000)
head, body, sig = j.split(".")
un = lambda x: base64.urlsafe_b64decode(x + "=" * (-len(x) % 4))  # noqa: E731
check(json.loads(un(head)) == {"alg": "ES256", "kid": "KEY1234567"} and json.loads(un(body)) ==
      {"iss": "TEAM123456", "iat": 1000, "exp": 1300, "aud": "https://appleid.apple.com", "sub": "jp.example.web"} and len(un(sig)) == 64, j)


def der_int(b):
    b = b.lstrip(b"\0") or b"\0"
    b = b"\0" + b if b[0] > 127 else b
    return b"\x02" + bytes([len(b)]) + b


seq = der_int(un(sig)[:32]) + der_int(un(sig)[32:])
for name, data in (("sig", b"\x30" + bytes([len(seq)]) + seq), ("text", f"{head}.{body}".encode())):
    with open(os.path.join(root, name), "wb") as fh:
        fh.write(data)
subprocess.run(["openssl", "pkey", "-in", key, "-pubout", "-out", key + ".pub"], check=True, capture_output=True)
r = subprocess.run(["openssl", "dgst", "-sha256", "-verify", key + ".pub", "-signature", os.path.join(root, "sig"), os.path.join(root, "text")], capture_output=True)
check(r.returncode == 0, r)


def send(address):
    """A form that is sent, and the page after it: (the id of the message, the cookie, the page)."""
    status, to, _b, cookie = ask("POST", values=form(address))
    check(status == 303 and to.startswith(BACK + "?wait="), (status, to))
    check(cookie.startswith("__Host-") and all(x in cookie for x in ("Secure", "HttpOnly", "SameSite=None", "Path=/")), cookie)
    cookie = cookie.split(";")[0]
    status, _t, body, _c = ask("GET", to[len(BACK):], cookie=cookie)
    check(status == 200 and mc.WORDS in body, body)
    return to.split("=")[1], cookie, body


def go(way, cookie):
    status, to, _b, _c = ask("POST", values={"_with": way}, cookie=cookie)
    check(status == 303, status)
    q = {k: v[0] for k, v in parse_qs(urlsplit(to).query).items()}
    return to, q


n = len(mails)
id, cookie, body = send("taro@gmail.com")
check("Google で確認する" in body and "Apple で確認する" in body and len(mails) == n + 1, body)
status, _t, body, _c = ask("GET", "?wait=" + id)
check(status == 200 and mc.WORDS in body and "Google" not in body, "another browser has no buttons")
to, q = go("google", cookie)
check(to.startswith("https://accounts.google.com/o/oauth2/v2/auth?") and (q["client_id"], q["redirect_uri"], q["response_type"], q["scope"]) ==
      ("g.apps", BACK, "code", "openid email") and "taro" not in to and "the-secret" not in to, to)
check(ask("GET", "?" + urlencode({"state": q["state"], "code": "good"}))[0] == 404 and not asked, "without the cookie of the browser")
other = send("jiro@gmail.com")
check(ask("GET", "?" + urlencode({"state": q["state"], "code": "good"}), cookie=other[1])[0] == 404 and not asked, "the cookie of another visitor")
reply.update(email="taro@gmail.com", nonce=q["nonce"])
status, to, _b, _c = ask("GET", "?" + urlencode({"state": q["state"], "code": "good"}), cookie=cookie)
check((status, to) == (303, f"{PAGE}#wpcf7-{f.id}-sent"), (status, to))
check(asked[-1] == {"client_id": "g.apps", "client_secret": "the-secret-of-google", "code": "good", "redirect_uri": BACK, "grant_type": "authorization_code"}, asked)
wait(lambda: len(get(id)["mail"]) == 3)
check((get(id)["state"], get(id)["verified_by"]) == ("inbox", "Google"), get(id))
check(ask("GET", "?wait=" + id, cookie=cookie)[0] == 303, "done")

# what does not confirm it: the message waits, and the mail still works
id, cookie = other[:2]
for change, code, words in ((dict(email="taro@gmail.com"), "good", "違います"), (dict(email_verified=False), "good", "確かめられません"), (dict(nonce="x"), "good", "いま確認できません"),
                            (dict(aud="other"), "good", "いま確認できません"), (dict(iss="https://evil.example"), "good", "いま確認できません"),
                            (dict(exp=1), "good", "いま確認できません"), ({}, "used", "いま確認できません"), ({}, "", "取りやめました")):
    _to, q = go("google", cookie)
    reply.clear()
    reply.update(dict(email="jiro@gmail.com", nonce=q["nonce"]), **change)
    back = "?" + urlencode({"state": q["state"], "code": code} if code else {"state": q["state"], "error": "access_denied"})
    status, _t, body, _c = ask("GET", back, cookie=cookie)
    check(status == 200 and words in body and "Google で確認する" in body and get(id)["state"] == "waiting", (change, code, status))
    check("もう一度押してください" in ask("GET", back, cookie=cookie)[2], "a state is used once")
check(ask("HEAD", back, cookie=cookie)[0] == 405 and ask("POST", values={"_with": "other"}, cookie=cookie)[0] == 404, "HEAD, an unknown account")
link = re.search(r"confirm=(\S+)", next(m for t, m in mails if t == ["jiro@gmail.com"]).get_content()).group(1)
check(ask("POST", values={"_confirm": link})[0] == 303 and get(id)["verified_by"] == "メール", "the mail")

# Apple posts its answer back
id, cookie, _b = send("hana@example.net")
to, q = go("apple", cookie)
check(to.startswith("https://appleid.apple.com/auth/authorize?") and (q["client_id"], q["response_mode"], q["scope"]) == ("jp.example.web", "form_post", "email"), to)
reply.clear()
reply.update(email="x@privaterelay.appleid.com", is_private_email="true", email_verified="true", nonce=q["nonce"])
status, _t, body, _c = ask("POST", values={"state": q["state"], "code": "good", "user": '{"name":{}}'}, cookie=cookie)
check(status == 200 and "非公開" in body, body)
_to, q = go("apple", cookie)
check("取りやめました" in ask("POST", values={"state": q["state"], "error": "user_cancelled_authorize"}, cookie=cookie)[2], "cancelled")
_to, q = go("apple", cookie)
reply.update(email="hana@example.net", is_private_email="false", nonce=q["nonce"])
check(ask("POST", values={"state": q["state"], "code": "good"}, cookie=cookie)[0] == 303 and get(id)["verified_by"] == "Apple", get(id))
check(asked[-1]["client_secret"].count(".") == 2 and asked[-1]["client_id"] == "jp.example.web", asked[-1])
check("privaterelay" not in "".join(read(os.path.join(rec.store, x)) for x in os.listdir(rec.store)), "nothing of the account is kept")

server.shutdown()
server.server_close()
for x in (smtp, prov):
    x.shutdown()
    x.server_close()
shutil.rmtree(root, ignore_errors=True)
print("site mail check: ok")
