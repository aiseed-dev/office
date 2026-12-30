# Tests of the plugin チャットへの通知: its settings, what each service gets, and that no secret and nothing
# that the visitor wrote gets out. A web server of the test plays the services; no network is used.
# Run by the aiseed press job of tests.yml. By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_site_chat.py
import http.client
import http.server
import json
import os
import shutil
import subprocess
import sys
import tempfile
import threading
from urllib.parse import parse_qs, urlencode

root = os.path.realpath(tempfile.mkdtemp(prefix="ow-chat-"))
home = os.path.join(root, "home")
os.makedirs(home)
gitconfig = os.path.join(root, "gitconfig")
open(gitconfig, "w").close()
os.environ.update({"HOME": home, "USERPROFILE": home, "GIT_CONFIG_GLOBAL": gitconfig, "GIT_CONFIG_NOSYSTEM": "1", "XDG_CONFIG_HOME": os.path.join(home, ".config")})
for name in ("http_proxy", "HTTP_PROXY", "all_proxy", "ALL_PROXY"):
    os.environ.pop(name, None)

from officepress import _chat as chat  # noqa: E402
from officepress import _forms as forms  # noqa: E402
from officepress import _inquiries as inq  # noqa: E402
from officepress import _siteops as ops  # noqa: E402
from officepress import site  # noqa: E402

os.environ["PYTHONPATH"] = os.path.dirname(os.path.dirname(os.path.abspath(site.__file__)))


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


def refused(fn, *a):
    try:
        fn(*a)
    except site.SiteError as e:
        return str(e)
    check(False, f"{fn.__name__} was accepted")


def write(p, t, mode=None):
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, "w", encoding="utf-8", newline="\n") as f:
        f.write(t)
    if mode:
        os.chmod(p, mode)


def command(*a):
    return subprocess.run([sys.executable, "-m", "officepress", *a], capture_output=True, text=True, encoding="utf-8")


# ---------------------------------------------------------------- the settings of the site
bare, S = os.path.join(root, "srv", "blog.git"), os.path.join(root, "site")
W, OUT = os.path.join(root, "srv", "blog"), os.path.join(root, "www")
site.setup_server(bare)
site.setup_clone(bare, S, title="サンプル商店")
CONF = (f"タイトル = \"サンプル商店\"\nURL = \"https://www.example.jp\"\nリポジトリー = '{bare}'\n公開先 = \"folder\"\n公開フォルダー = '{OUT}'\n"
        f"禁止の語 = [\"casino\"]\nサーバーのPython = '{sys.executable}'\n")
write(os.path.join(S, "サイト.toml"), CONF)
ops.set_writer(S, "山田 花子", "hanako@example.jp")
f = site.save_form(S, forms.new_form())
f2 = site.save_form(S, forms.new_form("reply"))
site.add_form_page(S, f.id)
site.add_form_page(S, f2.id)
check(chat.load(S) == chat.Chat() and chat.not_ready(S) == [], "off at first")
r = command("plugin", S, "chat", "on", "--json")
got = next(p for p in json.loads(r.stdout) if p["id"] == "chat")
check(r.returncode == 0 and got["on"] and "通知先がありません" in got["notes"][0], r)
R = chat.Room
c = chat.save(S, chat.Chat(True, [R('営業 "東"の\nチャット #1 = [a]', [f2.id]), R("LINE")]))
check(chat.load(S) == c and c.rooms[0].name == "営業 ”東”の チャット #1 = ［a］" and chat.notes(S) == [], (chat.load(S), c))
check("名前" in refused(chat.save, S, chat.Chat(True, [R(" ")])) and "2 つ" in refused(chat.save, S, chat.Chat(True, [R("a"), R(" a")])), "names")
write(os.path.join(S, "サイト.toml"), CONF + "使い方 = \"個人\"\n")
check(any("自社のサーバーが無い" in n for n in chat.notes(S)), chat.notes(S))
write(os.path.join(S, "サイト.toml"), CONF)

# ---------------------------------------------------------------- what each service gets
got_: list = []
answer = {"status": 200, "to": ""}


class Service(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"])).decode("utf-8")
        got_.append((self.path, {k.lower(): v for k, v in self.headers.items()}, body))
        self.send_response(answer["status"])
        if answer["to"]:
            self.send_header("Location", answer["to"])
        self.send_header("Content-Length", "2")
        self.end_headers()
        self.wfile.write(b"ok")

    def do_GET(self):
        got_.append(("GET " + self.path, {}, ""))
        self.send_error(404)

    def log_message(self, *a):
        pass


service = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Service)
threading.Thread(target=service.serve_forever, daemon=True).start()
here = f"http://127.0.0.1:{service.server_address[1]}"
chat.CHATWORK, chat.LINE = here + "/v2/rooms/", here + "/v2/bot/message/push"
conf = chat.settings_file()
check(conf == os.path.join(home, ".config", "officepress", "チャット.toml") and "がありません" in refused(chat.test, "Slack"), conf)
rooms = "".join(f'["{k}"]\n種類 = "{k}"\nアドレス = "{here}/{k.replace(" ", "-")}/SECRET"\n' for k in ("Slack", "Teams", "Google Chat", "Discord", "Webhook"))
rooms += f'トークン = "SECRET"\n["Chatwork"]\n種類 = "Chatwork"\nトークン = "SECRET"\nルーム = "12/3"\n["LINE"]\n種類 = "LINE"\nトークン = "SECRET"\n宛先 = "C1"\n'
write(conf, rooms, 0o600)
TEXT = "A & <!channel>\n2 行目"
for k in chat.KINDS:
    chat.post(k, TEXT, {"event": "form", "form": "お問い合わせ"})
sent = dict(zip(chat.KINDS, got_))
check(len(got_) == len(chat.KINDS) == 7 and sent["Slack"][0] == "/Slack/SECRET", got_)
body = {k: json.loads(v[2]) for k, v in sent.items() if k != "Chatwork"}
check(body["Slack"] == {"text": "A &amp; &lt;!channel&gt;\n2 行目"} and body["Google Chat"] == {"text": TEXT}, body)
card = body["Teams"]["attachments"][0]
check(body["Teams"]["type"] == "message" and card["contentType"] == "application/vnd.microsoft.card.adaptive"
      and [b["text"] for b in card["content"]["body"]] == TEXT.split("\n"), body["Teams"])
check(body["Discord"] == {"content": TEXT, "allowed_mentions": {"parse": []}}, body["Discord"])
check(body["LINE"] == {"to": "C1", "messages": [{"type": "text", "text": TEXT}]} and sent["LINE"][1]["authorization"] == "Bearer SECRET", sent["LINE"])
check(body["Webhook"] == {"event": "form", "form": "お問い合わせ"} and sent["Webhook"][1]["authorization"] == "Bearer SECRET", sent["Webhook"])
p, h, b = sent["Chatwork"]
check(p == "/v2/rooms/12%2F3/messages" and h["x-chatworktoken"] == "SECRET" and parse_qs(b) == {"body": [TEXT], "self_unread": ["1"]}, sent["Chatwork"])
check(all("application/json" in v[1]["content-type"] for k, v in sent.items() if k != "Chatwork"), "the kind of the body")
# what goes wrong is told without the secret, and another address gets nothing
for status, to in ((403, ""), (302, here + "/other"), (307, here + "/other")):
    got_.clear()
    answer.update(status=status, to=to)
    said = refused(chat.test, "Slack")
    check(str(status) in said and "SECRET" not in said and len(got_) == 1, (said, got_))
answer.update(status=200, to="")
for text, word in (('種類 = "Slack"\nアドレス = "http://example.com/SECRET"\n', "https"), ('種類 = "Slack"\nアドレス = "https://a b/SECRET"\n', "https"),
                   ('種類 = "Slack"\nアドレス = "https://[SECRET"\n', "https"), ('種類 = "Slack"\nアドレス = "file:///SECRET"\n', "https"),
                   ('種類 = "Slack"\n', "アドレス"), ('種類 = "LINE"\nトークン = "SECRET"\n', "宛先"), ('種類 = "メール"\n', "種類"),
                   ('種類 = "Slack"\nアドレス = "http://127.0.0.1:1/SECRET"\n', "つながりません"),
                   ('種類 = "Webhook"\nアドレス = "http://127.0.0.1:1/x"\nトークン = "SECRET\\nX: y"\n', "つながりません")):
    write(conf, '["a"]\n' + text, 0o600)
    said = refused(chat.test, "a")
    check(word in said and "SECRET" not in said, (text, said))
if os.name != "nt":
    os.chmod(conf, 0o644)
    check("chmod 600" in refused(chat.test, "a"), "others can read the secrets")
r = command("receive", S, "--test-chat", "無い")
check(r.returncode != 0 and "Traceback" not in r.stderr, r)

if os.name == "nt":
    # The program runs on the server, which is not Windows (test_site_server.py)
    shutil.rmtree(root, ignore_errors=True)
    print("site chat: ok (without the server)")
    sys.exit(0)

# ---------------------------------------------------------------- a form that is sent
os.remove(conf)
chat.save(S, chat.Chat(True, [R("営業", [f2.id]), R("全部"), R("無い")]))
p = site.publish(S)
check(p.status == "published" and sum("チャットへの通知" in w for w in p.warnings) == 3, p.warnings)
rec = inq.Receiver(W)
write(conf, "".join(f'["{n}"]\n種類 = "Webhook"\nアドレス = "{here}/{x}"\n' for n, x in (("営業", "sales"), ("全部", "all"))), 0o600)
write(os.path.join(S, "a.md"), "# a\n")
p = site.publish(S)
check([w for w in p.warnings if "チャットへの通知" in w and "「無い」" in w] and not any("「営業」" in w for w in p.warnings), p.warnings)
server = inq.make_server(rec, port=0)
threading.Thread(target=server.serve_forever, daemon=True).start()


def post(form, page, **more):
    con = http.client.HTTPConnection("127.0.0.1", server.server_address[1], timeout=20)
    con.request("POST", "/officepress-form", urlencode({"_form": form.id, "_page": page, "your-name": "佐藤 太郎", "your-email": "taro@example.net",
                "your-subject": "件名", "your-message": "内緒の本文", **more}),
                {"Content-Type": "application/x-www-form-urlencoded", "X-Forwarded-For": "192.0.2.1"})
    return con.getresponse().status


def wait(fn):
    for _ in range(200):
        if fn():
            return
        threading.Event().wait(0.05)
    check(False, "nothing came")


def newest():
    return max(inq.stored(bare), key=lambda i: os.stat(os.path.join(rec.store, i["id"] + ".json")).st_ctime_ns)


pages = {os.path.basename(p)[:-5]: os.path.relpath(p, OUT).replace(os.sep, "/") for p in
         (os.path.join(d, n) for d, _s, ns in os.walk(OUT) for n in ns if n.endswith(".html"))}
got_.clear()
check(post(f, pages["お問い合わせ"]) == 303, "sent")
wait(lambda: "チャット(無い)" in newest()["mail"])
i = newest()
check(i["mail"]["チャット(営業)"] == i["mail"]["チャット(全部)"] == "sent" and "がありません" in i["mail"]["チャット(無い)"] and "メール" in i["mail"], i["mail"])
check([x[0] for x in got_] == ["/sales", "/all"], got_)
e = json.loads(got_[0][2])
check(e == {"event": "form", "site": "サンプル商店", "url": "https://www.example.jp/", "form": "お問い合わせ", "form_id": f.id, "id": i["id"], "date": i["date"]}, e)
check(not any(w in x[2] for x in got_ for w in ("佐藤", "taro", "件名", "内緒")), "nothing that the visitor wrote")
got_.clear()
reply = next(v for k, v in pages.items() if "返事" in k)
check(post(f2, reply, **{"your-reply": "電話", "your-tel": "03-1234-5678"}) == 303, "the other form")
wait(lambda: "チャット(無い)" in newest()["mail"] and newest()["form_id"] == f2.id)
check([x[0] for x in got_] == ["/all"] and ["your-reply", ["電話"]] in newest()["fields"], newest()["fields"])
got_.clear()
check(post(f, pages["お問い合わせ"], **{"your-message": "casino"}) == 200 and newest()["state"] == "spam" and newest()["mail"] == {} and got_ == [], "spam")
site.set_plugin(S, "chat", False)
site.publish(S)
check(post(f, pages["お問い合わせ"]) == 303, "off")
wait(lambda: newest()["state"] == "inbox" and "メール" in newest()["mail"])
threading.Event().wait(0.3)
check(got_ == [] and list(newest()["mail"]) == ["メール"], (got_, newest()["mail"]))
server.shutdown()
server.server_close()
service.shutdown()
shutil.rmtree(root, ignore_errors=True)
print("site chat: ok")
