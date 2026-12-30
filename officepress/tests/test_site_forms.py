# Tests of the contact forms: the files, the form-tags of Contact Form 7, the HTML, the checks, the
# mails (a small SMTP server on this machine), the program that receives a form over HTTP, and the
# messages over the forced command of ssh. Run by the aiseed press job of tests.yml. By hand:
#   PYTHONPATH=officepress/src .venv/bin/python officepress/tests/test_site_forms.py
import email
import email.policy
import html
import http.client
import json
import os
import re
import shutil
import socketserver
import subprocess
import sys
import tempfile
import threading
from urllib.parse import urlencode

root = os.path.realpath(tempfile.mkdtemp(prefix="ow-siteforms-"))
home = os.path.join(root, "home")
os.makedirs(home)
open(os.path.join(home, "gitconfig"), "w").close()
# never the user's own git / ssh / mail settings
os.environ.update(HOME=home, USERPROFILE=home, GIT_CONFIG_GLOBAL=os.path.join(home, "gitconfig"), GIT_CONFIG_NOSYSTEM="1",
                  XDG_CONFIG_HOME=os.path.join(home, ".config"))
for k in ("CLOUDFLARE_API_TOKEN", "CLOUDFLARE_ACCOUNT_ID", "OFFICEWORK_SSH_CONFIG", "GIT_SSH_COMMAND"):
    os.environ.pop(k, None)

from officepress import _forms as forms  # noqa: E402
from officepress import _inquiries as inq  # noqa: E402
from officepress import _siteops as ops  # noqa: E402
from officepress import _siteserver as srv  # noqa: E402
from officepress import site  # noqa: E402

os.environ["PYTHONPATH"] = os.path.dirname(os.path.dirname(os.path.abspath(site.__file__)))


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


def refused(fn, *a, **k):
    try:
        fn(*a, **k)
    except site.SiteError as e:
        return str(e)
    check(False, f"{fn.__name__}{a} was accepted")


def read(p):
    with open(p, encoding="utf-8") as f:
        return f.read()


def write(p, t):
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, "w", encoding="utf-8", newline="\n") as f:
        f.write(t)


def F(text, **k):
    return forms.Form(title="t", id="abc1234", form=text, **k)


def tag(text):
    got = forms.form_tags(F(text))
    check(len(got) == 1, (text, got))
    return got[0]


def sent(text, **values):
    f = F(text)
    given = forms.read_sent(f, {k: v if isinstance(v, list) else [v] for k, v in values.items()})
    return given, forms.validate(f, given)


# ---------------------------------------------------------------- the form-tags
x = tag('[text* your-name size:20 maxlength:80 class:wide id:nm placeholder "山田 花子"]')
check((x.type, x.required, x.name, x.values, x.limits) == ("text", True, "your-name", ["山田 花子"], (None, 80)), x)
x = tag("[select dep multiple \"営業|a@example.jp\" '採用']")
check(x.values == ["営業", "採用"] and x.pipes == {"営業": "a@example.jp"} and x.many, x)
check(tag("[email a.b 40/100]").name == "a_b" and tag("[email a.b 40/100]").limits == (None, 100), "a dot in a name")
check(tag("[textarea m 30x5/200]はじめに[/textarea]").content == "はじめに", "the text between the tags")
check(tag("[text a minlength:9 maxlength:3]").limits == (None, None), "limits that cannot both hold")
check(forms.form_tags(F("[[text a]] [text 1a] [other b] [text a=\"x\" b]")) == [], "not form-tags")
check(forms._scan("[[text a]]")[0] == "[text a]", "an escaped tag")
for bad in ('<script>"', "a" * 5000 + "[" * 200):       # it ends soon, whatever is written
    forms.form_tags(F("[text " + bad))

# ---------------------------------------------------------------- the HTML
h = forms.render(F('<label> 氏名\n    [text* your-name] </label>\n\n[radio r default:2 "a" "<b>"]\n\n[submit "送る"]'), "/x?a&b", "お 問.html")
check('action="/x?a&amp;b"' in h and 'name="_page" value="お 問.html"' in h and 'name="_form" value="abc1234"' in h, h)
check(re.search(r'<p><label> 氏名<br />\s*<span class="wpcf7-form-control-wrap" data-name="your-name"><input type="text" name="your-name"', h), h)
check('value="&lt;b&gt;" checked' in h and "<b>" not in h and '<input type="submit"' in h and 'value="送る"' in h, h)
check("\ue000" not in h and "aria-required" in h and " required" in h, h)
h = forms.render(F("[textarea a]\n[text b]\n[submit]"), "/x", "p.html", {"a": "</textarea><script>", "b": '"><img src=x>'}, {"b": "だめ<"}, "<失敗>")
check("<script>" not in h and "<img" not in h and "&lt;/textarea&gt;" in h and "だめ&lt;" in h and "&lt;失敗&gt;" in h, h)
check('aria-invalid="true" aria-describedby="b-error"' in h and 'id="b-error"' in h, h)
h = forms.render(F('[select s include_blank "x"] [checkbox c "1" "2"] [acceptance ok]<a href="p.html">規約</a>に同意[/acceptance] [date d min:2026-01-01] [number n min:1 max:9 step:2 "3"]'), "/x", "p.html")
check('<option value="">' in h and h.count('type="checkbox"') == 3 and '<a href="p.html">規約</a>' in h
      and 'min="2026-01-01"' in h and 'min="1" max="9" step="2"' in h and 'value="3"' in h, h)

# ---------------------------------------------------------------- the checks
E = "[email* a] [tel t] [url u] [number n min:2 max:5] [date d min:2026-01-01 max:2026-12-31] [text s minlength:2 maxlength:3] [textarea m]"
for values, want in (
        (dict(a=""), {"a": "invalid_required"}), (dict(a="x@y"), {"a": "invalid_email"}),
        (dict(a="a@example.com, b@example.com"), {"a": "invalid_email"}), (dict(a="a@example.com\r\nBcc: b@example.com"), {"a": "invalid_email"}),
        (dict(a="a@example.com"), {}), (dict(a="ａ＠ｅｘａｍｐｌｅ．ｃｏｍ"), {}),
        (dict(a="a@b.jp", t="０９０ー１２３４ー５６７８"), {}), (dict(a="a@b.jp", t="12345"), {"t": "invalid_tel"}),
        (dict(a="a@b.jp", t="abc-defg"), {"t": "invalid_tel"}), (dict(a="a@b.jp", u="javascript:alert(1)"), {"u": "invalid_url"}),
        (dict(a="a@b.jp", u="https://example.com/あ"), {}), (dict(a="a@b.jp", n="1"), {"n": "number_too_small"}),
        (dict(a="a@b.jp", n="５.５"), {"n": "number_too_large"}), (dict(a="a@b.jp", n="nan"), {"n": "invalid_number"}),
        (dict(a="a@b.jp", d="2026-02-30"), {"d": "invalid_date"}), (dict(a="a@b.jp", d="2025-12-31"), {"d": "date_too_early"}),
        (dict(a="a@b.jp", d="2027-01-01"), {"d": "date_too_late"}), (dict(a="a@b.jp", s="1"), {"s": "invalid_too_short"}),
        (dict(a="a@b.jp", s="1234"), {"s": "invalid_too_long"}), (dict(a="a@b.jp", m="あ" * 2001), {"m": "invalid_too_long"}),
        (dict(a="a@b.jp", m="あ" * 2000), {})):
    check(sent(E, **values)[1] == want, (values if len(str(values)) < 200 else "long", sent(E, **values)[1], want))
C = '[select* s first_as_label "選択" "b"] [checkbox* c "1" "2"] [radio r "x" "y"] [checkbox e exclusive "p" "q"] [acceptance ok] 同意 [/acceptance] [hidden h "x"]'
check(set(sent(C)[1].values()) == {"invalid_required", "accept_terms"}, sent(C)[1])
given, errors = sent(C, s="b", c=["1", "2"], r="x", ok="1", h="changed", other="dropped")
check(errors == {} and given["c"] == ["1", "2"] and given["h"] == "x" and "other" not in given, (given, errors))
check(sent(C, s="選択", c="3", r=["x", "y"], e=["p", "q"], ok="1")[1] ==
      {"s": "invalid_choice", "c": "invalid_choice", "r": "too_many_choices", "e": "too_many_choices"}, "wrong choices")
check(sent("[acceptance a invert]x[/acceptance]", a="1")[1] == {"a": "accept_terms"} and sent("[acceptance a optional]x[/acceptance]")[1] == {}, "acceptance")
check(sent("[text a]", a="x\x00y\x1b\nz")[0] == {"a": "xy z"}, sent("[text a]", a="x\x00y\x1b\nz")[0])

# ---------------------------------------------------------------- the mails
f = F('[text n] [email a] [select d "営業|sales@example.jp" "採用|jobs@example.jp"] [checkbox c "1" "2"] [acceptance ok]<b>規約</b>に同意[/acceptance]')
f.mail = forms.Mail(to="[d], 店長 <boss@example.jp>", subject="[n] [[n]] [zzz]", headers="Reply-To: [n] <[a]>\nCc: [n]\nX-Test: [n]\nFrom: evil@example.com\nBcc: b@example.jp",
                    body="[n]\n[d] [_raw_d]\n[c]\n[ok]\n[a]", sender="[n] <web@example.jp>")
given = forms.read_sent(f, {"n": ["x@example.com, y@example.com"], "a": ["a@example.jp"], "d": ["採用"], "c": ["1", "2"], "ok": ["1"]})
msg, sender, to = inq.make_mail(f.mail, forms.mail_values(f, given), "")
check(to == ["jobs@example.jp", "boss@example.jp", "b@example.jp"], to)          # the visitor adds nobody
check(sender == "web@example.jp" and str(msg["From"]).endswith("<web@example.jp>") and msg["Cc"] is None and msg["Bcc"] is None, msg)
check("a@example.jp" in str(msg["Reply-To"]) and "x@example.com" not in [a.addr_spec for a in msg["Reply-To"].addresses], msg["Reply-To"])
check(msg["Subject"] == "x@example.com, y@example.com [n] [zzz]", msg["Subject"])
check(msg.get_content() == "x@example.com, y@example.com\njobs@example.jp 採用\n1、2\n同意する: 規約に同意\na@example.jp\n", msg.get_content())
check(forms.fill("a [n]\nb\n[m]", {"n": ("", True), "m": ("1", True)}, body=True, skip_blank=True) == "b\n1", "blank lines are left out")
check(inq.make_mail(forms.Mail(to="[n]"), {"n": ("", True)}, "a@example.jp") is None, "nobody to send to")

# ---------------------------------------------------------------- the files
bare, S = os.path.join(root, "srv", "blog.git"), os.path.join(root, "site")
W, OUT = os.path.join(root, "srv", "blog"), os.path.join(root, "www")
site.setup_server(bare)
site.setup_clone(bare, S, title="サンプル商店")
CONF = (f"タイトル = \"サンプル商店\"\nURL = \"https://www.example.jp\"\nリポジトリー = '{bare}'\n公開先 = \"folder\"\n公開フォルダー = '{OUT}'\n"
        f"禁止の語 = [\"casino\"]\nサーバーのPython = '{sys.executable}'\n")
write(os.path.join(S, "サイト.toml"), CONF)
ops.set_writer(S, "山田 花子", "hanako@example.jp")
f = site.save_form(S, forms.new_form())
check(f.path == "フォーム/お問い合わせ.toml" and re.fullmatch(r"[0-9a-f]{7}", f.id), f)
check(f.shortcode == f'[contact-form-7 id="{f.id}" title="お問い合わせ"]', f.shortcode)
got = site.get_form(S, f.id)
check(got == f, (got, f))
check("もうあります" in refused(site.save_form, S, forms.new_form()), "the same title twice")
f.form += "\n<p title='a' class=\"b\">\"\"\" 'x'</p>"
f.mail.subject, f.mail.to = "[_site_title] \"[your-subject]\" 'q'", "店長 <boss@example.jp>\nx"
f.messages = {"mail_sent_ok": "ありがとう。\"すぐ\"返事します。", "spam": forms.MESSAGES["spam"], "nothing": "x"}
f = site.save_form(S, f)
got = site.get_form(S, "お問い合わせ")
check(got == f and list(got.messages) == ["mail_sent_ok"] and "”””" in got.form and "\n" not in got.mail.to, got)
f.form, f.mail.to, f.mail.subject = forms.DEFAULT_FORM, "店長 <boss@example.jp>", forms.Form("").mail.subject
f.mail2.on = True
f = site.save_form(S, f)
c = site.copy_form(S, f.id)
check(c.id != f.id and c.title == "お問い合わせ のコピー" and len(site.list_forms(S)) == 2, c)
site.delete_form(S, c.id)
check([x.id for x in site.list_forms(S)] == [f.id], "deleted")
bad = os.path.join(S, "フォーム", "壊れた.toml")
write(bad, "これは設定ではない\n")
notes: list = []
check([x.id for x in site.list_forms(S, notes)] == [f.id] and "壊れた.toml" in notes[0], notes)
os.remove(bad)
# every form to start from can be read, checked, written and shown
for kind in forms.KINDS:
    k = forms.new_form(kind)
    k.title += " 見本"
    k = site.save_form(S, k)
    notes = [n for n in site.check_form(k) if "「送信先」が空" not in n and "@example.com" not in n]
    check(notes == [] and all(f"[{n}]" in k.mail.body or f"[_raw_{n}]" in k.mail.body for n in forms.mail_tags(k)), (kind, notes, k.mail.body))
    check("\ue000" not in forms.render(k, "/x", "p.html") and "同意: [your-consent]" in k.mail.body or "consent" not in k.form, k.mail.body)
    site.delete_form(S, k.id)
check(any("[nobody]" in n for n in site.check_form(F("[text a]\n[submit]", mail=forms.Mail(to="a@example.jp", body="[nobody]")))), "an unknown mail-tag")
notes = site.check_form(F("[file up] [text a] [text a]"))
check(any("[file]" in n for n in notes) and any("2 つ" in n for n in notes) and any("[submit]" in n for n in notes), notes)

# ---------------------------------------------------------------- the pages
rel = site.add_form_page(S, f.id)
check(rel == "お問い合わせ.md" and f.shortcode in read(os.path.join(S, rel)), rel)
write(os.path.join(S, "記事", "a.md"), "---\ntitle: 記事\ndate: 2026-12-01\n---\n\n本文です。\n\n[contact-form-7 title=\"お問い合わせ\"]\n\n"
      "    [contact-form-7 title=\"お問い合わせ\"]\n\n[contact-form-7 title=\"無い\"]\n")
write(os.path.join(S, "b.adoc"), "= B\n\n++++\n[contact-form-7 title=\"お問い合わせ\"]\n++++\n")
write(os.path.join(S, "c.html"), "<html><head><title>C</title></head><body><p>[contact-form-7 title=\"お問い合わせ\"]</p></body></html>")
r = site.build(S, os.path.join(root, "out"))
a = read(os.path.join(root, "out", "記事", "a.html"))
check(a.count("<form ") == 1 and "[contact-form-7 title=" in html.unescape(a), a)        # the one in code stays
check(sorted(r.forms[f.id]) == ["b.html", "c.html", "お問い合わせ.html", "記事/a.html"], r.forms)
check([w for w in r.warnings if "「無い」" in w], r.warnings)
check("<form" not in read(os.path.join(root, "out", "feed.xml")) and not os.path.exists(os.path.join(root, "out", "フォーム")), "the feed")
for name in ("b.html", "c.html"):
    check(re.search(r"<!--officepress-form \w+--><div class=\"wpcf7\"", read(os.path.join(root, "out", name))), name)
check("<p><!--" not in read(os.path.join(root, "out", "c.html")), "a <div> is not in a <p>")
# nothing receives the form: it is not shown
for extra in ("使い方 = \"個人\"\n", "公開先 = \"cloudflare\"\n"):
    write(os.path.join(S, "サイト.toml"), CONF.replace('公開先 = "folder"\n', "") + extra)
    r = site.build(S, os.path.join(root, "out2"))
    check("<form" not in read(os.path.join(root, "out2", "お問い合わせ.html")) and any("受け取る所がない" in w for w in r.warnings), r.warnings)
write(os.path.join(S, "サイト.toml"), CONF.replace('"folder"', '"cloudflare"') + 'フォームの送り先 = "https://form.example.jp/f"\n')
site.build(S, os.path.join(root, "out2"))
check('action="https://form.example.jp/f"' in read(os.path.join(root, "out2", "お問い合わせ.html")), "another address")
write(os.path.join(S, "サイト.toml"), CONF)

if os.name == "nt":
    # The program runs on the server, which is not Windows (test_site_server.py)
    shutil.rmtree(root, ignore_errors=True)
    print("site forms: ok (without the server)")
    sys.exit(0)

# ---------------------------------------------------------------- the program that receives
p = site.publish(S)
check(p.status == "published" and any("まだ動いていません" in w for w in p.warnings), (p.error, p.warnings))
mails: list = []
greetings: list = []


class Smtp(socketserver.StreamRequestHandler):
    def handle(self):
        self.wfile.write(b"220 test\r\n")
        to, frm = [], ""
        while line := self.rfile.readline().decode().strip():
            word = line.split(" ")[0].upper()
            if word == "DATA":
                self.wfile.write(b"354 go\r\n")
                data = b""
                while not data.endswith(b"\r\n.\r\n"):
                    data += self.rfile.readline()
                mails.append((frm, to, email.message_from_bytes(data[:-3].replace(b"\r\n..", b"\r\n."), policy=email.policy.default)))
                to = []
            elif word in ("EHLO", "HELO"):
                greetings.append(line.split(" ")[1])
            elif word == "MAIL":
                frm = line.split("<")[1].split(">")[0]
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
check(rec.store == os.path.join(root, "srv", "blog.問い合わせ") and os.stat(rec.store).st_mode & 0o777 == 0o700, rec.store)
server = inq.make_server(rec, port=0)
threading.Thread(target=server.serve_forever, daemon=True).start()


def post(values, ip="192.0.2.1", kind="application/x-www-form-urlencoded", raw=None, method="POST"):
    c = http.client.HTTPConnection("127.0.0.1", server.server_address[1], timeout=20)
    c.request(method, "/officepress-form", raw if raw is not None else urlencode(values, doseq=True),
              {"Content-Type": kind, "X-Forwarded-For": "198.51.100.9, " + ip, "User-Agent": "test"})
    r = c.getresponse()
    return r.status, r.getheader("Location"), r.read().decode()


def wait(fn):
    for _ in range(200):
        if fn():
            return
        threading.Event().wait(0.05)
    check(False, "nothing came")


GOOD = {"_form": f.id, "_page": "お問い合わせ.html", "_confirm_url": "", "your-name": "佐藤 <太郎>", "your-email": "taro@example.net",
        "your-subject": "営業時間", "your-message": "年末は\r\n開いていますか。"}
status, to, _body = post(GOOD)
check(status == 303 and to == f"https://www.example.jp/%E3%81%8A%E5%95%8F%E3%81%84%E5%90%88%E3%82%8F%E3%81%9B.html#wpcf7-{f.id}-sent", (status, to))
page = read(os.path.join(OUT, "お問い合わせ.html"))
check(f'id="wpcf7-{f.id}-sent"' in page and "すぐ" in page, "the place of the thanks is on the page")
wait(lambda: len(mails) == 2)
(frm, to, m), (_f2, to2, m2) = mails
check((frm, to, to2) == ("web@example.jp", ["boss@example.jp"], ["taro@example.net"]), mails)
check(greetings == ["example.jp"] * 2, ("the name of this machine is not looked up: that can take long", greetings))
check(m["Subject"] == 'サンプル商店 "営業時間"' and str(m["Reply-To"]) == "taro@example.net", m)
check("差出人: 佐藤 <太郎> taro@example.net" in m.get_content() and "年末は\n開いていますか。" in m.get_content().replace("\r\n", "\n")
      and "(サンプル商店 https://www.example.jp/)" in m.get_content(), m.get_content())
wait(lambda: inq.stored(bare)[0]["mail"])
item = inq.stored(bare)[0]
check((item["name"], item["email"], item["subject"], item["state"], item["ip"], item["page"]) ==
      ("佐藤 <太郎>", "taro@example.net", "営業時間", "inbox", "192.0.2.1", "お問い合わせ.html"), item)
check(item["mail"] == {"メール": "sent", "メール (2)": "sent"} and dict(item["fields"])["your-message"] == "年末は\n開いていますか。", item)
path = os.path.join(rec.store, item["id"] + ".json")
check(os.stat(path).st_mode & 0o777 == 0o600, "only the account reads a message")

# what is wrong is shown on the same page, with what was typed
status, to, body = post(dict(GOOD, **{"your-email": "だめ", "your-name": "<script>x</script>"}))
check(status == 200 and forms.MESSAGES["invalid_email"] in body and forms.MESSAGES["validation_error"] in body, body)
check("<script>x" not in body and "&lt;script&gt;x" in body and "開いていますか。" in body and body.count("<form ") == 1, body)
check('<base href="https://www.example.jp/%E3' in body and 'class="site-nav"' in body, body)
check(len(inq.stored(bare)) == 1, "a wrong form is not kept")
# the trap and a forbidden word: kept as spam, no mail
for change in ({"_confirm_url": "http://x"}, {"your-message": "CASINO bonus"}):
    status, to, body = post(dict(GOOD, **change), ip="192.0.2.2")
    check(status == 200 and forms.MESSAGES["spam"] in body, (status, body[:200]))
check([i["state"] for i in inq.stored(bare)].count("spam") == 2 and len(mails) == 2, "spam")
# not a form of the site, too large, another kind, no form at all
for values, want in ((dict(GOOD, _form="zzz"), 404), (dict(GOOD, _page="../../../etc/passwd"), 404), (dict(GOOD, _page="index.html"), 404), ({}, 404)):
    check(post(values)[0] == want, values)
check(post(None, raw="a=" + "x" * 70000)[0] == 413 and post(None, raw="{}", kind="application/json")[0] == 415, "sizes and kinds")
check(post(None, raw="&".join("a=1" for _ in range(400)))[0] == 400 and post({}, method="GET")[0] == 405, "too many fields, GET")
# too often from one address: not kept, and another address still can
before = len(inq.stored(bare))
got = [post(GOOD, ip="192.0.2.3")[0] for _ in range(7)]
check(got == [303] * 5 + [200] * 2 and len(inq.stored(bare)) == before + 5, got)
check(post(GOOD, ip="192.0.2.4")[0] == 303, "another address")
wait(lambda: len(mails) == 14)
check(not rec.too_many("9", 1e9) and [rec.too_many("9", 1e9) for _ in range(5)][-1] and not rec.too_many("9", 1e9 + 700), "the time passes")
# the mail does not go: the message is kept, and says why
write(conf, MAILCONF.replace(str(smtp.server_address[1]), "1"))
check(post(GOOD, ip="192.0.2.5")[0] == 303, "without a mail server")
wait(lambda: inq.stored(bare)[0]["ip"] == "192.0.2.5" and inq.stored(bare)[0]["mail"] or any(i["ip"] == "192.0.2.5" and i["mail"] for i in inq.stored(bare)))
item = next(i for i in inq.stored(bare) if i["ip"] == "192.0.2.5")
check(item["mail"]["メール"] not in ("sent", "none", ""), item["mail"])
write(conf, MAILCONF.replace('"なし"', '"starttls"') + 'ユーザー = "u"\nパスワード = "p"\n')
os.chmod(conf, 0o644)
check("chmod 600" in refused(inq.mail_settings), "a password that others can read")
os.chmod(conf, 0o600)
check(inq.mail_settings()["パスワード"] == "p", "the settings")
write(conf, MAILCONF.replace("127.0.0.1", "mail.example.jp") + 'パスワード = "p"\n')
check("暗号化しないで" in refused(inq.mail_settings), "a password in the clear")
write(conf, MAILCONF)
n = len(mails)
r = subprocess.run([sys.executable, "-m", "officepress", "receive", W, "--test-mail", "admin@example.jp"], capture_output=True, text=True, encoding="utf-8")
check(r.returncode == 0 and len(mails) == n + 1 and mails[-1][1] == ["admin@example.jp"], r)

# ---------------------------------------------------------------- 受信メッセージ
found = site.list_inquiries(S)
check(len(found) == len(inq.stored(bare)) and found[0]["date"] >= found[-1]["date"], len(found))
one = next(i["id"] for i in found if i["state"] == "inbox")
check("ゴミ箱とスパム" in refused(site.delete_inquiries, S, [one]), "the inbox is not deleted at once")
check(site.set_inquiries(S, [one], "trash") == 1 and site.delete_inquiries(S, [one]) == 1 and len(site.list_inquiries(S)) == len(found) - 1, "deleted")
for bad in ("../../x", "20260101-000000-zzzzzzzz", "20260101-000000-00000000"):
    refused(site.set_inquiries, S, [bad], "trash")
check(not subprocess.run(["git", "-C", S, "log", "-p", "--all"], capture_output=True).stdout.count(b"taro@example.net"), "never in git")
key = os.path.join(root, "k")
subprocess.run(["ssh-keygen", "-q", "-t", "ecdsa", "-b", "384", "-N", "", "-f", key], check=True)
srv.add_writer(read(key + ".pub"), "hanako", bare, "山田 花子", "hanako@example.jp", record=True)
subprocess.run(["ssh-keygen", "-q", "-t", "ecdsa", "-b", "384", "-N", "", "-f", key + "2"], check=True)
srv.add_writer(read(key + "2.pub"), "taro", bare, "鈴木 太郎", "taro@example.jp", record=True)


def shell(who, command):
    return subprocess.run([sys.executable, "-m", "officepress", "shell", who, "--repo", bare], capture_output=True, text=True,
                          encoding="utf-8", env=dict(os.environ, SSH_ORIGINAL_COMMAND=command))


r = shell("hanako", "officepress-inquiries list")
check(r.returncode == 0 and len(json.loads(r.stdout)) == len(found) - 1, r)
r = shell("taro", "officepress-inquiries list")
check(r.returncode != 0 and "投稿者" in r.stderr and not r.stdout, r)
for bad in ("officepress-inquiries", "officepress-inquiries list x", "officepress-inquiries state inbox", "officepress-inquiries state gone x",
            "officepress-inquiries delete ../../../etc/passwd", "officepress-inquiries read"):
    r = shell("hanako", bad)
    check(r.returncode == 1 and "officepress:" in r.stderr and not r.stdout, (bad, r))

os.remove(srv.writers_path(bare))         # the hook would ask for the key of a writer

# the next publish does not warn, and a form that was changed there is the one that receives
f.form = f.form.replace("[submit", "[text* your-company]\n\n[submit")
site.save_form(S, f)
check(post(GOOD, ip="192.0.2.6")[0] == 303, "not published yet: the old form")
p = site.publish(S)
check(p.status == "published" and not any("まだ動いていません" in w for w in p.warnings), (p.status, p.error, p.warnings))
check(post(GOOD, ip="192.0.2.7")[0] == 200 and post(dict(GOOD, **{"your-company": "x"}), ip="192.0.2.7")[0] == 303, "the new form")

# the command stops by itself after SIGTERM
proc = subprocess.Popen([sys.executable, "-m", "officepress", "receive", W, "--port", "0"], stdout=subprocess.PIPE, text=True, encoding="utf-8")
check(proc.stdout.readline().startswith("http://127.0.0.1:"), "it says where it listens")
proc.terminate()
check(proc.wait(20) == 0, proc.returncode)
r = subprocess.run([sys.executable, "-m", "officepress", "form-new", S, "資料", "--kind", "brochure", "--to", "a@example.jp", "--page", "--json"],
                   capture_output=True, text=True, encoding="utf-8")
d = json.loads(r.stdout)
check(d["notes"] == [] and d["page"] == "資料.md" and d["path"] == "フォーム/資料.toml", r)
r = subprocess.run([sys.executable, "-m", "officepress", "forms", S], capture_output=True, text=True, encoding="utf-8")
check(r.returncode == 0 and d["shortcode"] in r.stdout, r)

server.shutdown()
server.server_close()
smtp.shutdown()
smtp.server_close()
shutil.rmtree(root, ignore_errors=True)
print("site forms: ok")
