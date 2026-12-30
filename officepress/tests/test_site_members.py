# Tests of the plugin 会員のログイン: the settings, what the public site has of a page for members, the
# registration, the login by mail and with Google, the pages, and what the administrator does.
# Run by the aiseed press job of tests.yml. By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_site_members.py
import base64
import dataclasses
import email
import email.policy
import http.client
import http.server
import io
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
from contextlib import redirect_stderr, redirect_stdout
from urllib.parse import parse_qs, quote, urlencode, urlsplit

root = os.path.realpath(tempfile.mkdtemp(prefix="ow-members-"))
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
from officepress import _members as mb  # noqa: E402
from officepress import _openid as openid  # noqa: E402
from officepress import _siteops as ops  # noqa: E402
from officepress import _siteserver as srv  # noqa: E402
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
    with open(p, "wb") as f:
        f.write(t if isinstance(t, bytes) else t.encode("utf-8"))
    if mode:
        os.chmod(p, mode)


def read(p):
    with open(p, encoding="utf-8") as f:
        return f.read()


def everything(folder):
    """All that a folder holds, names and contents."""
    out = b""
    for d, _x, names in os.walk(folder):
        for n in names:
            with open(os.path.join(d, n), "rb") as f:
                out += os.path.relpath(os.path.join(d, n), folder).encode() + b"\n" + f.read() + b"\n"
    return out


# ---------------------------------------------------------------- the settings
bare, S = os.path.join(root, "srv", "blog.git"), os.path.join(root, "site")
W, OUT, O = os.path.join(root, "srv", "blog"), os.path.join(root, "www"), os.path.join(root, "o")
site.setup_server(bare)
site.setup_clone(bare, S, title="サンプル商店")
CONF = (f"タイトル = \"サンプル商店\"\nURL = \"https://www.example.jp\"\nリポジトリー = '{bare}'\n公開先 = \"folder\"\n公開フォルダー = '{OUT}'\n"
        f"サーバーのPython = '{sys.executable}'\n")
TOML = os.path.join(S, "サイト.toml")
write(TOML, CONF)
ops.set_writer(S, "山田 花子", "hanako@example.jp")
check(mb.load(S) == mb.Login(), "off at first")
c = mb.save(S, mb.Login(on=True, join="open", days=30, google=True, words='会員の "ページ" です', join_words="名前は、\n会員証に使います。", notify="店 <boss@example.jp>"))
check(mb.load(S) == c and mb.notes(S) == [], (mb.load(S), c))
for bad in (mb.Login(join="x"), mb.Login(days=0), mb.Login(days=366), mb.Login(notify="boss")):
    refused(mb.save, S, bad)
check(any("お知らせ" in n for n in (mb.save(S, mb.Login(on=True)), mb.notes(S))[1]), "nobody is told")
s = site.load_settings(S)
check(mb.address(s) == "https://www.example.jp/officepress-member/", mb.address(s))
for change, ok in ((dict(url=""), False), (dict(url="http://www.example.jp/"), False), (dict(url="http://localhost:81/"), True), (dict(mode="個人"), False),
                   (dict(target="cloudflare"), False), (dict(target="cloudflare", form_action="https://f.example.jp/officepress-form"), True)):
    x = dataclasses.replace(s, **change)
    check(bool(mb.address(x)) == ok and bool(mb.why_not(x)) != ok, change)
check(mb.read_people("佐藤 太郎, Taro@Example.net\n\nb@example.net\t鈴木\n名前だけ\na@example.net,b@example.net,c\n") ==
      ([("佐藤 太郎", "taro@example.net"), ("鈴木", "b@example.net")], ["名前だけ", "a@example.net,b@example.net,c"]), "lines")

# ---------------------------------------------------------------- the public site has the title only
SECRET = "秘密の卸値"
write(os.path.join(S, "画像", "図.png"), b"\x89PNG secret picture")
write(os.path.join(S, "画像", "共通.png"), b"\x89PNG shared picture")
write(os.path.join(S, "資料", "価格表.pdf"), b"%PDF secret prices")
write(os.path.join(S, "記事", "会報.md"), f"---\ntitle: 会報 12 月号\ndate: 2026-12-01\ncategory: 会報\ntags: [冬]\nmembers: true\n---\n\n# 会報 12 月号\n\n{SECRET}は 100 円です。\n\n"
      "![図](../画像/図.png)\n\n![共通](../画像/共通.png)\n\n[価格表](../資料/価格表.pdf) [規約](../規約.md) [案内](案内.md) [上へ](#top)\n")
write(os.path.join(S, "記事", "案内.md"), "---\ntitle: 案内\ndate: 2026-12-02\n---\n\n# 案内\n\nだれでも読めます。\n\n![共通](../画像/共通.png)\n\n[会報](会報.md)\n")
write(os.path.join(S, "規約.adoc"), f"= 会員の規約\n:members: true\n\n{SECRET}を話さないこと。\n")
write(os.path.join(S, "規約.md"), f"---\ntitle: 会員の規約\n会員だけ: はい\n---\n\n{SECRET}を話さないこと。\n")
os.remove(os.path.join(S, "規約.adoc"))
arts = {a.path: a for a in site.list_articles(S)}
check(arts["記事/会報.md"].members and arts["規約.md"].members and not arts["記事/案内.md"].members, arts)
r = site.build(S, O)
data = everything(O)
for word in (SECRET, "secret picture", "secret prices", "図.png", "価格表", "officepress-members", "プラグイン"):
    check(word.encode() not in data, f"{word} is on the public site")
check(b"shared picture" in data and set(r.members) == {"記事/会報.md", "規約.md"} and any("共通.png" in w for w in r.warnings), r)
page = read(os.path.join(O, "記事", "会報.html"))
HERE = "https://www.example.jp/officepress-member/"
check("会報 12 月号" in page and mb.WORDS in page and f'href="{HERE}page/{quote("記事/会報.html")}"' in page, page)
check(mb.WORDS in read(os.path.join(O, "feed.xml")) and "会報 12 月号" in read(os.path.join(O, "archive.html")), "lists")
check(set(json.loads(r.private["_list.json"])["files"]) == {"記事/会報.html", "規約.html", "画像/図.png", "資料/価格表.pdf"}, list(r.private))
full = r.private["page/記事/会報.html"].decode()
for link in (f'{HERE}page/{quote("画像/図.png")}', f'https://www.example.jp/{quote("画像/共通.png")}', f'{HERE}page/{quote("資料/価格表.pdf")}',
             f'{HERE}page/{quote("規約.html")}', f'https://www.example.jp/{quote("記事/案内.html")}', f'{HERE}page/{quote("記事/会報.html")}#top'):
    check(f'="{link}"' in full, (link, full))
check(SECRET in full and site.build(S, O).private == r.private, "twice the same")
v = site.preview(S, "記事/会報.md")
check(v["members"] and SECRET in read(v["page"]) and SECRET not in read(os.path.join(v["out"], "規約.html")), "the preview shows the page itself")
shutil.rmtree(v["out"])
# where the login cannot work, the page is not there at all
for conf, on in ((CONF, False), (CONF.replace("https://www", "http://www"), True), (CONF.replace('"folder"', '"cloudflare"') + '使い方 = "個人"\n', True)):
    write(TOML, conf)
    site.set_plugin(S, "members", on)
    r = site.build(S, O)
    check(not r.private and not r.members and not os.path.exists(os.path.join(O, "記事", "会報.html")) and SECRET.encode() not in everything(O)
          and any("公開しません" in w and "記事/会報.md" in w for w in r.warnings), (conf, r))
    check("会報 12 月号" not in read(os.path.join(O, "archive.html")), "nor in the lists")
write(TOML, CONF)
write(os.path.join(S, "プラグイン", "会員のログイン.toml"), "使う =\nログインの日数 = \n")
check(mb.load(S) == mb.Login(), "a key without a value")
write(os.path.join(S, "プラグイン", "会員のログイン.toml"), "使う\n")
r = site.build(S, O)
check(not r.members and any("会員のログイン.toml" in w for w in r.warnings), "settings that cannot be read")
mb.save(S, mb.Login(on=True, join="open"))
# the mark in the front matter
a = site.set_article_meta(S, "記事/案内.md", members=True)
check(a.members and "members: true\n---" in read(os.path.join(S, "記事", "案内.md")), read(os.path.join(S, "記事", "案内.md")))
check(not site.set_article_meta(S, "記事/案内.md", members=False).members and "members" not in read(os.path.join(S, "記事", "案内.md")), "taken away")
check(not site.set_article_meta(S, "規約.md", members=False).members and site.set_article_meta(S, "規約.md", members=True).members, "the Japanese key")
f = forms.new_form()
f.mail.to = "boss@example.jp"
f = site.save_form(S, f)
write(os.path.join(S, "申し込み.md"), f'---\ntitle: 申し込み\nmembers: true\n---\n\n[contact-form-7 id="{f.id}" title="{f.title}"]\n')
r = site.build(S, O)
check(any("フォームを置けません" in w for w in r.warnings) and b"wpcf7-form\"" not in r.private["page/申し込み.html"], r.warnings)
os.remove(os.path.join(S, "申し込み.md"))

if os.name == "nt":
    # The program runs on the server, which is not Windows (test_site_server.py)
    shutil.rmtree(root, ignore_errors=True)
    print("site members: ok (without the server)")
    sys.exit(0)

# a design writes the date and the categories itself: they are there once
D = os.path.join(root, "design")
write(os.path.join(D, "サイト.toml"), 'タイトル = "店"\nURL = "https://www.example.jp"\n公開先 = "folder"\n')
write(os.path.join(D, "記事", "会報.md"), f"---\ntitle: 会報\ndate: 2026-12-01\ncategory: 会報\nmembers: true\n---\n\n{SECRET}\n")
site.set_plugin(D, "members", True)
for design in ("", "company"):
    if design:
        look.use_design(D, design)
    site.build(D, out=os.path.join(root, "design-out"))
    with open(os.path.join(root, "design-out", "記事", "会報.html"), encoding="utf-8") as fh:
        page = fh.read()
    check(page.count(">2026-12-01<") == 1 and "ログインして読む" in page and SECRET not in page, page)

# ---------------------------------------------------------------- the server
p = site.publish(S)
check(p.status == "published" and any("officepress receive" in w for w in p.warnings), (p.error, p.warnings))
P = mb.private_dir(W)
check(SECRET.encode() in everything(P) and SECRET.encode() not in everything(OUT) and os.stat(P).st_mode & 0o777 == 0o700, "the page is for the program only")
check(ops._changes(W, site.load_settings(W)) == {}, "nothing for git")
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
rec = inq.Receiver(W)
server = inq.make_server(rec, port=0)
threading.Thread(target=server.serve_forever, daemon=True).start()
n_ip = [0]


def ask(method, path="", values=None, cookie="", ip=None, base="/officepress-member/", **head):
    n_ip[0] += 1
    con = http.client.HTTPConnection("127.0.0.1", server.server_address[1], timeout=20)
    head = {k.replace("_", "-"): v for k, v in head.items()}
    head["X-Forwarded-For"] = ip or f"192.0.{n_ip[0] // 250}.{n_ip[0] % 250}"
    if cookie:
        head["Cookie"] = "other=1; " + cookie
    if values is not None:
        head["Content-Type"] = "application/x-www-form-urlencoded"
    con.request(method, base + path, urlencode(values) if values is not None else None, head)
    a = con.getresponse()
    body = a.read()
    check(a.getheader("Cache-Control") == "no-store" and a.getheader("X-Content-Type-Options") == "nosniff", a.getheaders())
    if base.endswith("member/"):
        check(a.getheader("Referrer-Policy") == "same-origin" and a.getheader("X-Robots-Tag") == "noindex", a.getheaders())
    return a.status, a.getheader("Location") or "", body.decode("utf-8", "replace"), a.getheader("Set-Cookie") or ""


def wait(fn):
    for _ in range(200):
        if fn():
            return
        threading.Event().wait(0.05)
    check(False, "nothing came")


def member(mail):
    return next((m for m in mb.stored(bare) if m["mail"] == mail), None)


def next_mail(n):
    """The mail number `n` (from 0): (who gets it, its text, the key of the address in it)."""
    wait(lambda: len(mails) > n)
    text = mails[n][1].get_content().replace("\r\n", "\n")
    key = re.search(re.escape(HERE) + r"enter\?key=(\S+)", text)
    return mails[n][0], text, key.group(1) if key else ""


def settled(mail):
    wait(lambda: member(mail) and member(mail)["sent"] == "sent")


# without a way to send mails the visitor is told, whoever it is
if not shutil.which("sendmail", path="/usr/sbin:/usr/lib:/usr/bin"):
    check("いまは、メールを送れません" in ask("POST", "login", {"mail": "taro@example.net"})[2], "no mail settings")
write(conf, MAILCONF)

# -- the registration
status, _t, body, _c = ask("GET")
check(status == 200 and "<h1>ログイン</h1>" in body and 'class="site-nav"' in body and "OFFICEPRESS-MEMBER" not in body and f'action="{HERE}login"' in body
      and "会員登録" in body and "Google" not in body and "<title>ログイン" in body, body)
check('action="{}register"'.format(HERE) in ask("GET", "register")[2], "the form")
for values, words in (({"name": "", "mail": "a@example.net"}, "名前を"), ({"name": "佐藤", "mail": "a@"}, "メールアドレスを"), ({"name": "佐藤", "mail": "a@b.example\nBcc: x@y.example"}, "メールアドレスを")):
    check(words in ask("POST", "register", values)[2], values)
check(ask("POST", "register", {"name": "bot", "mail": "bot@example.net", forms.TRAP: "x"})[0] == 200, "the trap")
status, _t, body, cookie = ask("POST", "register", {"name": "佐藤 http://spam.example\r\nX: y", "mail": "Taro@Example.net"})
check(status == 200 and "確認のメールを送ります" in body and not cookie, body)
to, text, key = next_mail(0)
settled("taro@example.net")
check(to == ["taro@example.net"] and "spam" not in str(mails[0][1]) and "24 時間" in text and len(mails) == 1 and member("bot@example.net") is None, text)
m = member("taro@example.net")
check(m["state"] == "new" and key.split(".")[1] not in json.dumps(m), m)
for method in ("GET", "HEAD", "GET"):       # programs that check mails open the address: nothing happens
    status, _t, body, cookie = ask(method, "enter?key=" + key)
    check(status == 200 and not cookie and member("taro@example.net")["state"] == "new", (method, status))
check("登録する" in body and "taro@example.net" in body, body)
for bad in (key[:-1], key + "x", "x" + key, m["id"], m["id"] + ".", "../../x.y", "0" * 16 + "." + key.split(".")[1], ""):
    check(ask("GET", "enter?" + urlencode({"key": bad}))[0] == 404 and ask("POST", "enter", {"key": bad})[0] == 404, bad)
# another person types the same address and another name: the name of the mail that is used counts
ask("POST", "register", {"name": "別の人", "mail": "taro@example.net"})
next_mail(1)
settled("taro@example.net")
status, to, _b, cookie = ask("POST", "enter", {"key": key})
check((status, to) == (303, HERE) and all(x in cookie for x in ("__Host-officepress-member=", "Secure", "HttpOnly", "SameSite=Lax", "Path=/", f"Max-Age={14 * 86400}")), (status, to, cookie))
taro = cookie.split(";")[0]
m = member("taro@example.net")
check(m["state"] == "active" and m["name"] == "佐藤 http://spam.example X: y" and m["last"] and taro.split(".")[1] not in json.dumps(m) and m["links"] == [], m)
check(ask("POST", "enter", {"key": key})[0] == 404 and len(mails) == 2, "the address works once; nobody is told when nobody is named")

# -- the pages
REL = "記事/会報.html"
AT = "page/" + quote(REL)
status, to, _b, _c = ask("GET", AT)
check((status, to) == (303, f"{HERE}login?to={quote(REL, safe='')}"), (status, to))
check(f'name="to" value="{REL}"' in ask("GET", to[len(HERE):])[2], "the page is remembered")
status, _t, body, _c = ask("GET", AT, cookie=taro)
check(status == 200 and SECRET in body and "佐藤 http" in body and "会員ページ" in body, body)
check(ask("GET", "page/" + quote("資料/価格表.pdf"), cookie=taro)[2] == "%PDF secret prices" and "secret" not in ask("GET", "page/" + quote("資料/価格表.pdf"))[2], "a file")
check(ask("HEAD", AT, cookie=taro)[:3] == (200, "", ""), "HEAD")
for name, data, kind in (("a.txt", "食パン".encode(), "text/plain; charset=utf-8"), ("b.txt", "食パン".encode("cp932"), "text/plain"), ("c.pdf", b"%PDF", "application/pdf")):
    write(os.path.join(root, name), data)
    check(mb.kind_of(os.path.join(root, name)) == kind, (name, mb.kind_of(os.path.join(root, name))))
for bad in ("_list.json", "_frame.html", "../../config", "../page/" + quote(REL), "..%2F..%2Fconfig", "%2Fetc%2Fpasswd", ".site-files", "", "%00", "x" * 3000):
    status, to, body, _c = ask("GET", "page/" + bad, cookie=taro)
    check(status == 404 and SECRET not in body and "repositoryformatversion" not in body, (bad, status))
    check(ask("GET", "page/" + bad)[:2] == (303, HERE + "login"), bad)
for bad in (taro[:-1], taro + "x", taro.replace(m["id"], "0" * 16), taro.split(".")[0], "__Host-officepress-member=../x.y"):
    check(ask("GET", AT, cookie=bad)[0] == 303, bad)
status, _t, body, _c = ask("GET", cookie=taro)
check("会報 12 月号" in body and "会員の規約" in body and "退会する" in body and "taro@example.net" in body, body)
check(ask("GET", "login", cookie=taro)[1] == HERE and ask("GET", "login?" + urlencode({"to": REL}), cookie=taro)[1] == HERE + AT, "logged in already")
check(ask("GET", "nothing", cookie=taro)[0] == 404 and ask("POST", "nothing", {}, cookie=taro)[0] == 404, "no such address")

# -- the login by mail
n = len(mails)
same = set()
for who in ("taro@example.net", "nobody@example.net", "bot@example.net"):
    status, _t, body, cookie = ask("POST", "login", {"mail": who, "to": REL})
    same.add((status, body, cookie))
check(len(same) == 1, "the answer does not tell who is a member")
to, text, key = next_mail(n)
threading.Event().wait(0.3)
check(to == ["taro@example.net"] and "1 時間" in text and len(mails) == n + 1 and member("nobody@example.net") is None, mails[n:])
check(ask("POST", "enter", {"key": key}, Origin="https://evil.example")[0] == 403 and ask("POST", "enter", {"key": key}, Origin="null")[0] == 403
      and ask("POST", "enter", {"key": key}, Sec_Fetch_Site="cross-site")[0] == 403, "another site cannot press the button")
got = []
ts = [threading.Thread(target=lambda: got.append(ask("POST", "enter", {"key": key}, Origin="https://www.example.jp", Sec_Fetch_Site="same-origin")[:2])) for _ in range(5)]
[t.start() for t in ts], [t.join() for t in ts]
check(sorted(got) == [(303, HERE + AT)] + [(404, "")] * 4, got)
check(len(member("taro@example.net")["browsers"]) == 2, "two browsers")
ask("POST", "login", {"mail": "taro@example.net", "to": "https://evil.example/"})
_t, _x, key = next_mail(n + 1)
settled("taro@example.net")
mb._change(bare, m["id"], lambda x: x["links"][-1].update(until=time.time() - 1))
check(ask("GET", "enter?key=" + key)[0] == 404 and ask("POST", "enter", {"key": key})[0] == 404, "too late")
ask("POST", "login", {"mail": "taro@example.net", "to": "https://evil.example/"})
_t, _x, key = next_mail(n + 2)
check(ask("POST", "enter", {"key": key})[1] == HERE, "only pages of the site")
# five mails went to this address: no more in this hour, whatever is asked
check("多すぎます" in ask("POST", "register", {"name": "誰か", "mail": "taro@example.net"})[2] and "多すぎます" in ask("POST", "login", {"mail": "taro@example.net"})[2]
      and "多すぎます" not in ask("POST", "login", {"mail": "x1@example.net"})[2], "a flood")
rec.times.clear()
# a member who registers again gets the mail to log in
ask("POST", "register", {"name": "誰か", "mail": "taro@example.net"})
_t, text, _k = next_mail(n + 3)
check("ログインする" in text and member("taro@example.net")["name"].startswith("佐藤"), text)
settled("taro@example.net")
got = ["多すぎます" in ask("POST", "login", {"mail": f"y{i}@example.net"}, ip="198.51.100.7")[2] for i in range(21)]
check(got == [False] * 20 + [True], "20 from one address in 10 minutes")
rec.times.clear()
# too old, stopped, logged out
mb._change(bare, m["id"], lambda x: x["browsers"][0].update(until=time.time() - 1))
check(ask("GET", AT, cookie=taro)[0] == 303, "after the days of the settings")
mb._change(bare, m["id"], lambda x: x["browsers"][0].update(until=time.time() + 1000))
check(ask("POST", "name", {"name": "佐藤 太郎"}, cookie=taro)[0] == 303 and member("taro@example.net")["name"] == "佐藤 太郎", "the name")
check(ask("POST", "name", {"name": "悪い人"}, cookie=taro, Sec_Fetch_Site="cross-site")[0] == 403 and ask("POST", "name", {"name": "x"})[0] == 303
      and member("taro@example.net")["name"] == "佐藤 太郎", "only the member")
k = len(member("taro@example.net")["browsers"])
status, _t, _b, cookie = ask("POST", "logout", {}, cookie=taro)
check(status == 200 and "Max-Age=0" in cookie and ask("GET", AT, cookie=taro)[0] == 303 and len(member("taro@example.net")["browsers"]) == k - 1, "this browser only")

# ---------------------------------------------------------------- the administrator
site.set_plugin(S, "members", True)
c = mb.load(S)
c.join, c.notify = "approve", "boss@example.jp"
mb.save(S, c)
check(site.publish(S).status == "published", "publish")
n = len(mails)
ask("POST", "register", {"name": "鈴木", "mail": "jiro@example.net"})
_t, _x, key = next_mail(n)
status, _t, body, cookie = ask("POST", "enter", {"key": key})
check(status == 200 and "承認" in body and not cookie, body)
to, text, _k = next_mail(n + 1)
check(to == ["boss@example.jp"] and "鈴木" in text and "承認を待っています" in text, text)
ask("POST", "login", {"mail": "jiro@example.net"})
to, text, key = next_mail(n + 2)
check(to == ["jiro@example.net"] and not key and "承認を待って" in text, text)
settled("jiro@example.net")
seen = site.list_members(S)
check([(x["name"], x["state"], x["browsers"]) for x in seen] == [("鈴木", "pending", 0), ("佐藤 太郎", "active", 2)] and "links" not in seen[0] and '"key"' not in json.dumps(seen), seen)
r = site.set_members(S, [seen[0]["id"]], "active")
check(r == {"done": 1, "failed": ""} and next_mail(n + 3)[0] == ["jiro@example.net"] and HERE in next_mail(n + 3)[1], r)
check(site.set_members(S, [seen[0]["id"]], "active")["done"] == 1 and len(mails) == n + 4, "one mail")
r = site.add_members(S, [("高橋", "Saburo@example.net"), ("鈴木", "jiro@example.net"), ("高橋", "saburo@example.net")])
check(r == {"added": 1, "there": ["jiro@example.net", "saburo@example.net"], "failed": ""} and len(mails) == n + 4, r)
r = site.add_members(S, [("田中", "shiro@example.net")], True)
check(r["added"] == 1 and next_mail(n + 4)[0] == ["shiro@example.net"] and member("shiro@example.net")["by"] == "管理者", r)
for bad in ([], [("", "a@example.net")], [("a", "b")], [("a", f"a{i}@example.net") for i in range(51)]):
    refused(site.add_members, S, bad, True)
refused(site.set_members, S, ["../x"], "active")
refused(site.set_members, S, [seen[0]["id"]], "gone")
# stopped: logged out at once, and no mail
ask("POST", "login", {"mail": "shiro@example.net"})
key = next_mail(n + 5)[2]
shiro = ask("POST", "enter", {"key": key})[3].split(";")[0]
check(ask("GET", AT, cookie=shiro)[0] == 200, "in")
ask("POST", "login", {"mail": "shiro@example.net"})
key = next_mail(n + 6)[2]
settled("shiro@example.net")
site.set_members(S, [member("shiro@example.net")["id"]], "stopped")
check(ask("GET", AT, cookie=shiro)[0] == 303 and ask("POST", "enter", {"key": key})[0] == 404, "out")
ask("POST", "login", {"mail": "shiro@example.net"}), ask("POST", "register", {"name": "x", "mail": "shiro@example.net"})
threading.Event().wait(0.3)
check(len(mails) == n + 7 and member("shiro@example.net")["state"] == "stopped", "no mail")
check(site.delete_members(S, [member("shiro@example.net")["id"]]) == 1 and member("shiro@example.net") is None, "deleted")
# the roles, over ssh
srv._save_writers(bare, {k: {"名前": k, "メール": f"{k}@example.jp", "役割": role, "鍵": "x"} for k, role in (("a", "管理者"), ("e", "編集者"), ("t", "投稿者"), ("k", "寄稿者"))})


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


for who in "etk":
    rc, out, err = shell(who, "officepress-members list")
    check(rc == 126 and not out and "管理者だけ" in err, (who, rc, out))
rc, out, _e = shell("a", "officepress-members list")
check(rc == 0 and len(json.loads(out)) == 3, out)
rc, out, _e = shell("a", "officepress-members add", json.dumps({"people": [["中村", "goro@example.net"]], "mail": False}).encode())
check(rc == 0 and json.loads(out)["added"] == 1, out)
for bad in ("", " list x", " add x", " add", " state active", " state new " + seen[0]["id"], " delete", " delete ../../etc/passwd", " read"):
    rc, out, _e = shell("a", "officepress-members" + bad, b"[1]")
    check(rc == 1 and not out, bad)
os.remove(srv.writers_path(bare))       # with a list, a save needs the key of a writer
# on the command line
r = subprocess.run([sys.executable, "-m", "officepress", "add-members", S], input="木村, rokuro@example.net\n", capture_output=True, text=True, encoding="utf-8")
check(r.returncode == 0 and "1 added" in r.stdout, r)
r = subprocess.run([sys.executable, "-m", "officepress", "members", S, "--state", "active", "--json"], capture_output=True, text=True, encoding="utf-8")
check(r.returncode == 0 and len(json.loads(r.stdout)) == 5, r)
# who never confirms is forgotten
ask("POST", "register", {"name": "x", "mail": "late@example.net"})
settled("late@example.net")
check(any(x["state"] == "new" for x in site.list_members(S)), "waits")
mb._change(bare, member("late@example.net")["id"], lambda x: x["links"][0].update(until=time.time() - 1))
check(not any(x["state"] == "new" for x in site.list_members(S)) and member("late@example.net") is None, "forgotten")
# no registration: the form is gone, and what is sent anyway does nothing
c = mb.load(S)
c.join, c.google, c.apple = "closed", True, True
mb.save(S, c)
ids, akey = openid.settings_file(), os.path.join(home, "AuthKey.p8")
subprocess.run(["openssl", "genpkey", "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:P-256", "-out", akey], check=True, capture_output=True)
os.chmod(akey, 0o600)
p = site.publish(S)
check(p.status == "published" and sum("外部のID.toml" in w for w in p.warnings) == 2, p.warnings)
check(ask("GET", "register")[0] == 404 and ask("POST", "register", {"name": "x", "mail": "new@example.net"})[0] == 404 and "register" not in ask("GET", "login")[2], "closed")
check(member("new@example.net") is None, "nobody new")

# ---------------------------------------------------------------- Google and Apple
reply: dict = {}


class Provider(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        q = {k: v[0] for k, v in parse_qs(self.rfile.read(int(self.headers["Content-Length"])).decode()).items()}
        claims = dict({"iss": openid.WAYS[self.path[1:]].issuers[0], "aud": q["client_id"], "exp": time.time() + 600, "email_verified": True}, **reply)
        token = ".".join(base64.urlsafe_b64encode(x).rstrip(b"=").decode() for x in (b"{}", json.dumps(claims).encode(), b"sig"))
        self.send_response(200 if q["code"] == "good" else 400)
        self.end_headers()
        self.wfile.write(json.dumps({"id_token": token}).encode())

    def log_message(self, *a):
        pass


prov = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Provider)
threading.Thread(target=prov.serve_forever, daemon=True).start()
for k in openid.WAYS:
    openid.WAYS[k] = dataclasses.replace(openid.WAYS[k], token=f"http://127.0.0.1:{prov.server_address[1]}/{k}")
write(ids, '[Google]\nクライアントID = "g.apps"\nシークレット = "s3"\n\n[Apple]\nサービスID = "jp.example.web"\nチームID = "TEAM123456"\n'
           f"キーID = \"KEY1234567\"\nキーのファイル = '{akey}'\n", 0o600)
body = ask("GET", "login")[2]
check("Google でログイン" in body and "Apple でログイン" in body, body)
FORM = "/officepress-form"


def go(way, to=""):
    status, there, _b, cookie = ask("POST", "with", {"way": way, "to": to})
    check(status == 303 and "SameSite=None" in cookie and "Secure" in cookie, (status, cookie))
    q = {k: v[0] for k, v in parse_qs(urlsplit(there).query).items()}
    check(q["redirect_uri"] == "https://www.example.jp" + FORM and q["state"].startswith("login."), q)
    return cookie.split(";")[0], q


site.add_members(S, [("G", "goro@gmail.com")])
cookie, q = go("google", REL)
back = "?" + urlencode({"state": q["state"], "code": "good"})
reply.update(email="Goro@gmail.com", nonce=q["nonce"])
check("もう一度押して" in ask("GET", back, base=FORM)[2] and "もう一度押して" in ask("GET", back, base=FORM, cookie="__Host-officepress-login=x")[2], "another browser")
status, to, _b, new = ask("GET", back, base=FORM, cookie=cookie)
check((status, to) == (303, HERE + AT) and ask("GET", AT, cookie=new.split(";")[0])[0] == 200, (status, to, new))
check("もう一度押して" in ask("GET", back, base=FORM, cookie=cookie)[2], "a state is used once")
for change, code, words in ((dict(email="nobody@gmail.com"), "good", "nobody@gmail.com では、ログインできません"), (dict(email="goro@example.net"), "good", "確かめられません"),
                            (dict(email_verified=False), "good", "確かめられません"), (dict(nonce="x"), "good", "いまログインできません"), ({}, "bad", "いまログインできません"), ({}, "", "取りやめました")):
    cookie, q = go("google")
    reply.clear()
    reply.update(dict(email="goro@gmail.com", nonce=q["nonce"]), **change)
    status, _t, body, new = ask("GET", "?" + urlencode({"state": q["state"], "code": code}), base=FORM, cookie=cookie)
    check(status == 200 and words in body and not new, (change, code, body))
cookie, q = go("apple")
reply.clear()
reply.update(email="goro@example.net", email_verified="true", nonce=q["nonce"])
status, to, _b, new = ask("POST", values={"state": q["state"], "code": "good"}, base=FORM, cookie=cookie, Origin="https://appleid.apple.com", Sec_Fetch_Site="cross-site")
check((status, to) == (303, HERE) and new.startswith("__Host-officepress-member="), (status, to))
goro = new.split(";")[0]
check("この方法は使えません" in ask("POST", "with", {"way": "x"})[2], "an unknown way")

# -- leaving, and the plugin is turned off
check("退会する" in ask("GET", "leave", cookie=goro)[2] and member("goro@example.net"), "asked first")
status, _t, body, cookie = ask("POST", "leave", {}, cookie=goro)
check(status == 200 and "消しました" in body and "Max-Age=0" in cookie and member("goro@example.net") is None and ask("GET", AT, cookie=goro)[0] == 303, body)
check(ask("POST", base=FORM, values={"_form": f.id, "_page": "x.html"})[0] == 404, "the forms still have their address")
g = new.split(";")[0]
site.set_plugin(S, "members", False)
p = site.publish(S)
check(p.status == "published" and SECRET.encode() not in everything(P) + everything(OUT) and not os.path.exists(os.path.join(OUT, "記事", "会報.html")), "nothing is left")
check(ask("GET")[0] == 404 and ask("GET", AT)[0] == 404 and ask("GET", "?" + urlencode({"state": "login.x"}), base=FORM)[0] == 404, "off")
check(b"example.net" not in everything(S) and SECRET.encode() in everything(S), "no member is in the site folder")

server.shutdown()
server.server_close()
for x in (smtp, prov):
    x.shutdown()
    x.server_close()
shutil.rmtree(root, ignore_errors=True)
print("site members: ok")
