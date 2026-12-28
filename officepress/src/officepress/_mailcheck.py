"""The plugin メールアドレスの本人確認: is the address in a contact form the visitor's own?

The program that receives the forms (`_inquiries`) asks this module. A message waits until its
address is confirmed: with the link in a mail to that address, or, if the site allows it, with the
visitor's Google or Apple account (`_openid`). The settings are the file
`プラグイン/メールアドレスの本人確認.toml` of the site.

The mail goes to an address that anybody can type. So it never has anything in it that the visitor
wrote, and one address gets only a few mails (`_inquiries.PER_MAILBOX`).
"""

from __future__ import annotations

import hashlib
import hmac
import os
import secrets
from dataclasses import dataclass, field
from urllib.parse import urljoin

from . import _forms as forms
from . import _openid as openid
from . import _plugins as plugins
from . import _siteops as ops
from . import site as _site

SiteError = ops.SiteError

FILE = f"{plugins.PLUGIN_DIR}/メールアドレスの本人確認.toml"
MAX_HOURS = 168
KEEP_DAYS = 7           # a message whose address was not confirmed is deleted after this

WORDS = "確認のメールを送りました。メールの中のアドレスを開いて、「確認する」を押してください。押すまで、メッセージは届きません。"
SUBJECT = "[_site_title] メールアドレスの確認"
BODY = f"""[_site_title] のフォーム「[_contact_form_title]」に、このメールアドレスが入力されました。
下のアドレスを開いて「確認する」を押すと、メッセージが届きます。

[_confirm_url]

このアドレスは、[_confirm_hours] 時間使えます。
心当たりがないときは、何もしないでください。メッセージは届かず、内容は {KEEP_DAYS} 日後に消えます。

-- 
[_site_title] [_site_url]"""
TAGS = ("_confirm_url", "_confirm_hours", "_contact_form_title", "_site_title", "_site_url", "_date")


@dataclass
class MailCheck:
    on: bool = False
    hours: int = 24                                  # how long the link of the mail works
    skip: list = field(default_factory=list)         # the ids of the forms that are not checked
    google: bool = False
    apple: bool = False
    words: str = WORDS                               # what the visitor reads after sending the form
    sender: str = ""
    subject: str = SUBJECT
    body: str = BODY


# ---------------------------------------------------------------- the settings


def load(folder: str) -> MailCheck:
    path = os.path.join(ops._site_folder(folder), *FILE.split("/"))
    if not os.path.isfile(path):
        return MailCheck()
    try:
        raw = _site._read_toml(path)
    except (ValueError, OSError) as e:
        raise SiteError(f"{FILE}: {e}")
    mail = raw.get("メール")
    mail = mail if isinstance(mail, dict) else {}
    skip = raw.get("確認しないフォーム", [])
    hours = raw.get("期限の時間", 24)
    return MailCheck(on=_site._truthy(raw.get("使う")), hours=min(max(hours, 1), MAX_HOURS) if type(hours) is int else 24,
                     skip=[str(x) for x in skip] if isinstance(skip, list) else [],
                     google=_site._truthy(raw.get("Google")), apple=_site._truthy(raw.get("Apple")),
                     words=str(raw.get("案内") or WORDS), sender=str(mail.get("送信元") or ""),
                     subject=str(mail.get("題名") or SUBJECT), body=str(mail.get("メッセージ本文") or BODY))


def save(folder: str, c: MailCheck) -> MailCheck:
    """Writes the settings. The site changes with the next publish."""
    root = ops._site_folder(folder)
    c.words, c.sender, c.subject = (forms._clean(x, True) for x in (c.words, c.sender, c.subject))
    c.words, c.subject, c.body = c.words or WORDS, c.subject or SUBJECT, forms._clean(c.body) or BODY
    if not isinstance(c.hours, int) or not 1 <= c.hours <= MAX_HOURS:
        raise SiteError(f"期限は、1 から {MAX_HOURS} までの時間で書いてください。")
    if "[_confirm_url]" not in c.body:
        raise SiteError("メッセージ本文に [_confirm_url] を入れてください。確認のアドレスが入る所です。")

    def yes(v):
        return "true" if v else "false"
    v = forms._value
    text = "\n".join([f"使う = {yes(c.on)}", f"期限の時間 = {c.hours}",
                      "確認しないフォーム = [" + ", ".join(f'"{x}"' for x in c.skip) + "]",
                      f"Google = {yes(c.google)}", f"Apple = {yes(c.apple)}", f"案内 = {v(c.words)}", "", "[メール]",
                      f"送信元 = {v(c.sender)}", f"題名 = {v(c.subject)}", f"メッセージ本文 = {v(c.body)}"]) + "\n"
    path = os.path.join(root, *FILE.split("/"))
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as fh:
        fh.write(text)
    return c


def has_address(f) -> bool:
    return any(t.type == "email" for t in forms.form_tags(f))


def address_in(f, given: dict) -> str:
    """The address that is checked: `your-email`, or the first field for an address that is filled in."""
    names = [t.name for t in forms.form_tags(f) if t.type == "email"]
    return next((given[n] for n in sorted(names, key=lambda n: n != "your-email") if given.get(n)), "")


def applies(c: MailCheck, s, f) -> bool:
    return c.on and not ops._personal(s) and f.id not in c.skip and has_address(f) and s.url.startswith(("https://", "http://"))


def receiver_address(s) -> str:
    """The full address of the program that receives the forms: the links go there, and it is what
    has to be registered at Google and Apple. "" if the address of the site is not set."""
    return urljoin(s.url, s.form_action.strip() or forms.DEFAULT_ACTION) if s.url else ""


def ways(c: MailCheck) -> list:
    """The accounts that can be used besides the mail, on this machine: ["google", "apple"]."""
    asked = [w for w, on in (("google", c.google), ("apple", c.apple)) if on]
    if not asked:
        return []
    ready = openid.settings()
    return [w for w in asked if w in ready]


def notes(folder: str) -> list:
    """What to look at, in words for people."""
    c, s = load(folder), _site.load_settings(folder)
    out = []
    if ops._personal(s):
        out.append("フォームを受け取る自社のサーバーが無いので、このプラグインは働きません。")
    elif not s.url:
        out.append("サイト.toml の「URL」が空なので、確認のアドレスを作れません。書くまで、メッセージは確認しないで届きます。")
    elif (c.google or c.apple) and not s.url.startswith("https://"):
        out.append("Google と Apple での確認には、https のサイトが要ります。")
    if "[_confirm_url]" not in c.body:
        out.append("メッセージ本文に [_confirm_url] がありません。確認のアドレスは、本文の後に付けます。")
    used = [m.group(2) for text in (c.subject, c.body) for m in forms._MAIL_TAG.finditer(text) if not (m.group(1) and m.group(3))]
    for n in dict.fromkeys(used):
        if n not in TAGS:
            out.append(f"確認のメールでは使えないメールタグです: [{n}]")
    return out


# ---------------------------------------------------------------- the secrets of the links


def new_secret() -> tuple:
    """(a secret for a link or a cookie, what is kept of it)"""
    text = secrets.token_urlsafe(32)
    return text, kept(text)


def kept(secret: str) -> str:
    return hashlib.sha256(secret.encode("utf-8", "replace")).hexdigest()


def matches(secret: str, value: str) -> bool:
    return bool(secret and value) and hmac.compare_digest(kept(secret), value)


# ---------------------------------------------------------------- the mail


def mail(c: MailCheck, s, title: str, to: str, link: str, date: str):
    """(the `Mail`, the values of its mail-tags) for `_inquiries.make_mail`."""
    values = {"_confirm_url": link, "_confirm_hours": str(c.hours), "_contact_form_title": title, "_site_title": s.title,
              "_site_url": s.url, "_date": date}
    body = c.body if "[_confirm_url]" in c.body else c.body + "\n\n[_confirm_url]"
    return forms.Mail(to=to, sender=c.sender, subject=c.subject, body=body), {k: (v, False) for k, v in values.items()}
