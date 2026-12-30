"""Contact forms: the files of `フォーム/`, the HTML of a form, the checks and the text of the mails.

A form is written as in the WordPress plugin Contact Form 7: HTML with form-tags such as
`[text* your-name]`, a mail with mail-tags such as `[your-name]`, and a shortcode
`[contact-form-7 id="1a2b3c4" title="..."]` that puts the form into a page. The class names of
the HTML are the same too, so that the CSS of a designer keeps working. No code of the plugin is
used, and the form needs no JavaScript: what the plugin does in the browser is done by the
program that receives the form (`_inquiries`).
"""

from __future__ import annotations

import datetime as _dt
import html as _html
import os
import re
import secrets
import unicodedata
from dataclasses import dataclass, field

from . import _siteops as ops
from . import site as _site

SiteError = ops.SiteError

FORM_DIR = "フォーム"
DEFAULT_ACTION = "/officepress-form"
# The field that people do not see. A program that fills in every field gives itself away.
TRAP = "_confirm_url"

# The messages of Contact Form 7, with the words of its Japanese edition.
MESSAGES = {
    "mail_sent_ok": "ありがとうございます。メッセージは送信されました。",
    "mail_sent_ng": "メッセージの送信に失敗しました。後でまたお試しください。",
    "validation_error": "入力内容に問題があります。確認して再度お試しください。",
    "spam": "メッセージの送信に失敗しました。後でまたお試しください。",
    "accept_terms": "メッセージを送信する前に承諾確認が必要です。",
    "invalid_required": "入力してください。",
    "invalid_too_long": "入力されたテキストが長すぎます。",
    "invalid_too_short": "入力されたテキストが短すぎます。",
    "invalid_email": "メールアドレスを入力してください。",
    "invalid_url": "URL を入力してください。",
    "invalid_tel": "電話番号を入力してください。",
    "invalid_number": "数値を入力してください。",
    "number_too_small": "入力された数値が小さすぎます。",
    "number_too_large": "入力された数値が大きすぎます。",
    "invalid_date": "YYYY-MM-DD の形式で日付を入力してください。",
    "date_too_early": "入力された日付が早すぎます。",
    "date_too_late": "入力された日付が遅すぎます。",
    "invalid_choice": "未定義の値がこの項目を通じて送信されました。",
    "too_many_choices": "選べるのは 1 つだけです。",
}

DEFAULT_FORM = """<label> 氏名
    [text* your-name autocomplete:name] </label>

<label> メールアドレス
    [email* your-email autocomplete:email] </label>

<label> 題名
    [text* your-subject] </label>

<label> メッセージ本文 (任意)
    [textarea your-message] </label>

[submit "送信"]"""

DEFAULT_BODY = """差出人: [your-name] [your-email]
題名: [your-subject]

メッセージ本文:
[your-message]

-- 
本メールはあなたのウェブサイト ([_site_title] [_site_url]) のコンタクトフォームに送信があったことをお知らせするものです。"""

DEFAULT_BODY_2 = """メッセージ本文:
[your-message]

-- 
このメールは、ウェブサイト ([_site_title] [_site_url]) のコンタクトフォームに送信された内容の控えです。心当たりがないときは、このメールを無視してください。"""

_NAME_MAIL = """<label> 氏名
    [text* your-name autocomplete:name] </label>

<label> メールアドレス
    [email* your-email autocomplete:email] </label>

"""
_PHONE = """<label> 電話番号{}
    [tel{} your-tel autocomplete:tel] </label>

"""
_AGREE = """[acceptance your-consent]個人情報の取り扱いに同意します[/acceptance]

"""

# The forms to start from: key -> (name, the words of what it is for, the form). The mail of each
# is made from its fields (`new_form`). The first one is the form of Contact Form 7.
KINDS = {
    "contact": ("お問い合わせ", "氏名、メールアドレス、題名、本文です。", DEFAULT_FORM),
    "department": ("お問い合わせ(担当を選ぶ)", "選んだ用件で、メールの送信先が変わります。", _NAME_MAIL + """<label> ご用件
    [select* your-department include_blank "商品について|sales@example.com" "修理・サポート|support@example.com" "採用について|recruit@example.com"] </label>

<label> メッセージ本文
    [textarea* your-message] </label>

[submit "送信"]"""),
    "reply": ("お問い合わせ(返事の方法を選ぶ)", "返事をメールと電話のどちらで受け取るかを選んでもらいます。", _NAME_MAIL + """ご希望の返事の方法
[radio your-reply default:1 "メール" "電話"]

<label> 電話番号 (電話をご希望の方)
    [tel your-tel autocomplete:tel] </label>

<label> 電話に出やすい時間 (任意)
    [text your-time placeholder "平日の 13 時から 17 時"] </label>

<label> メッセージ本文
    [textarea* your-message] </label>

[submit "送信"]"""),
    "brochure": ("資料請求", "送り先の住所と、欲しい資料を聞きます。", """<label> 会社名・団体名 (任意)
    [text your-company autocomplete:organization] </label>

""" + _NAME_MAIL + """<label> 郵便番号
    [text* your-postcode size:10 maxlength:10 autocomplete:postal-code] </label>

<label> 住所
    [text* your-address size:60 autocomplete:street-address] </label>

""" + _PHONE.format(" (任意)", "") + """ご希望の資料
[checkbox* your-documents "総合カタログ" "料金表" "導入事例"]

<label> ご質問など (任意)
    [textarea your-message 40x5] </label>

""" + _AGREE + """[submit "資料を請求する"]"""),
    "booking": ("予約", "希望の日と時間帯、人数を聞きます。予約が決まるのは、返事をしたときです。", _NAME_MAIL + _PHONE.format("", "*") + """<label> 第 1 希望の日
    [date* your-date] </label>

<label> 第 2 希望の日 (任意)
    [date your-date-2] </label>

<label> 時間帯
    [select* your-time include_blank "10:00〜12:00" "13:00〜15:00" "15:00〜17:00"] </label>

<label> 人数
    [number* your-number min:1 max:50 "1"] </label>

<label> ご要望 (任意)
    [textarea your-message 40x5] </label>

[submit "予約を申し込む"]"""),
    "event": ("イベントの申し込み", "参加の方法と人数を聞きます。", _NAME_MAIL + _PHONE.format(" (任意)", "") + """参加の方法
[radio your-way default:1 "会場" "オンライン"]

<label> 参加する人数
    [number* your-number min:1 max:10 "1"] </label>

<label> 連絡事項 (任意)
    [textarea your-message 40x5] </label>

""" + _AGREE + """[submit "申し込む"]"""),
    "survey": ("アンケート", "名前を聞かずに、選択肢で答えてもらいます。", """満足度
[radio your-rating "とても満足" "満足" "ふつう" "不満" "とても不満"]

良かった点 (いくつでも)
[checkbox your-points "品ぞろえ" "価格" "接客" "店の雰囲気"]

<label> ご意見 (任意)
    [textarea your-message] </label>

[submit "送信"]"""),
}

_TEXTS = ("text", "email", "url", "tel")
_NUMBERS = ("number", "range")
_CHOICES = ("select", "checkbox", "radio")
_NAMED = _TEXTS + _NUMBERS + _CHOICES + ("textarea", "date", "acceptance", "hidden")
TYPES = _NAMED + ("submit",)
# form-tags of the plugin that aiseed press does not have: they are left out, and the writer is told
UNKNOWN_TYPES = ("file", "quiz", "captchac", "captchar", "count", "response", "reflection", "recaptcha", "turnstile")

_NAME = re.compile(r"^[A-Za-z][-A-Za-z0-9_:.]*$")
_TAG = re.compile(r"(\[?)\[(" + "|".join(sorted(TYPES + UNKNOWN_TYPES, key=len, reverse=True)) + r")(\*?)"
                  r"(?:\s+([^\]]*?))?(?:\s+/)?\](?:([^\[]*?)\[/\2\*?\])?(\]?)")
_ATTS = re.compile(r"^([-+*=0-9a-zA-Z:.!?#$&@_/|%\s]*?)((?:\s*\"[^\"]*\"|\s*'[^']*')*)$")
_MAIL_TAG = re.compile(r"(\[?)\[[\t ]*([a-zA-Z_][0-9a-zA-Z:._-]*)[\t ]*\](\]?)")
_EMAIL = re.compile(r"^[A-Za-z0-9.!#$%&'*+/=?^_`{|}~-]+@[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?"
                    r"(?:\.[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?)+$")


# ---------------------------------------------------------------- the file of a form


@dataclass
class Mail:
    on: bool = True
    to: str = ""
    sender: str = ""
    subject: str = ""
    headers: str = ""
    body: str = ""
    skip_blank: bool = False


@dataclass
class Form:
    title: str
    id: str = ""
    form: str = DEFAULT_FORM
    mail: Mail = field(default_factory=lambda: Mail(
        subject='[_site_title] "[your-subject]"', headers="Reply-To: [your-email]", body=DEFAULT_BODY))
    mail2: Mail = field(default_factory=lambda: Mail(
        on=False, to="[your-email]", subject='[_site_title] "[your-subject]"', body=DEFAULT_BODY_2))
    messages: dict = field(default_factory=dict)     # only the ones that were changed
    path: str = ""                                   # under the site folder

    @property
    def shortcode(self) -> str:
        return f'[contact-form-7 id="{self.id}" title="{self.title}"]'

    def message(self, key: str) -> str:
        return self.messages.get(key) or MESSAGES[key]


_MAIL_KEYS = (("to", "送信先"), ("sender", "送信元"), ("subject", "題名"), ("headers", "追加ヘッダー"), ("body", "メッセージ本文"))


def _clean(text, one_line: bool = False) -> str:
    """The text as the file can hold it: `\\n` line ends, no empty lines at the ends."""
    text = "\n".join(str(text or "").splitlines())
    text = text.replace('"""', "”””")
    text = "".join(c for c in text if c == "\n" or c == "\t" or unicodedata.category(c) != "Cc")
    return " ".join(text.split()) if one_line else text.strip("\n")


def _title(text) -> str:
    # the shortcode holds the title in quotes and brackets
    return _clean(text, True).translate(str.maketrans({'"': "”", "[": "［", "]": "］", "'": "’"}))


def _value(text: str) -> str:
    if "\n" in text or ('"' in text and "'" in text):
        return f'"""\n{text}\n"""'
    return f"'{text}'" if '"' in text else f'"{text}"'


def _compose(f: Form) -> str:
    lines = [f"タイトル = {_value(f.title)}", f'番号 = "{f.id}"', f"フォーム = {_value(f.form)}"]
    for name, m in (("メール", f.mail), ("メール2", f.mail2)):
        lines += ["", f"[{name}]"]
        if m is f.mail2:
            lines.append(f"使う = {'true' if m.on else 'false'}")
        lines += [f"{ja} = {_value(getattr(m, key))}" for key, ja in _MAIL_KEYS]
        if m.skip_blank:
            lines.append("空の項目の行を除く = true")
    if f.messages:
        lines += ["", "[メッセージ]"] + [f"{k} = {_value(v)}" for k, v in f.messages.items()]
    return "\n".join(lines) + "\n"


def _parse(text: str, rel: str) -> Form:
    try:
        raw = _site._mini_toml(text)
    except ValueError as e:
        raise SiteError(f"{rel}: {e}")

    def mail(name, second):
        t = raw.get(name)
        t = t if isinstance(t, dict) else {}
        return Mail(on=_site._truthy(t.get("使う")) if second else True, skip_blank=_site._truthy(t.get("空の項目の行を除く")),
                    **{key: str(t.get(ja, "")) for key, ja in _MAIL_KEYS})
    said = raw.get("メッセージ")
    stem = os.path.splitext(os.path.basename(rel))[0]
    return Form(title=_title(raw.get("タイトル") or stem), id=str(raw.get("番号") or ""), form=str(raw.get("フォーム") or ""),
                mail=mail("メール", False), mail2=mail("メール2", True), path=rel,
                messages={k: str(v) for k, v in said.items() if k in MESSAGES} if isinstance(said, dict) else {})


def list_forms(folder: str, problems: list | None = None) -> list:
    """The forms of the site, by title. A file that cannot be read goes to `problems`."""
    d = os.path.join(ops._site_folder(folder), FORM_DIR)
    out = []
    for n in sorted(os.listdir(d)) if os.path.isdir(d) else []:
        if not n.endswith(".toml") or n.startswith("."):
            continue
        rel = f"{FORM_DIR}/{n}"
        try:
            with open(os.path.join(d, n), "rb") as fh:
                out.append(_parse(fh.read().decode("utf-8"), rel))
        except (SiteError, OSError, UnicodeDecodeError) as e:
            if problems is None:
                raise SiteError(str(e) if isinstance(e, SiteError) else f"{rel}: {e}")
            problems.append(str(e) if isinstance(e, SiteError) else f"{rel}: {e}")
    return sorted(out, key=lambda f: (f.title, f.path))


def find_form(forms: list, id: str = "", title: str = "") -> Form | None:
    """The form of a shortcode: by its id, or by its title (as Contact Form 7 does)."""
    return next((f for f in forms if id and f.id == id), None) or next((f for f in forms if title and f.title == title), None)


def get_form(folder: str, id: str) -> Form:
    f = find_form(list_forms(folder, []), id, id)
    if f is None:
        raise SiteError(f"フォームがありません: {id}")
    return f


def save_form(folder: str, f: Form) -> Form:
    """Writes a form into its file (a new one gets an id and a file). It is recorded by the next
    save, and is on the site after the next publish."""
    root = ops._site_folder(folder)
    f.title = _title(f.title)
    if not f.title:
        raise SiteError("タイトルを入れてください。")
    f.form = _clean(f.form)
    for m in (f.mail, f.mail2):
        for key, _ja in _MAIL_KEYS:
            setattr(m, key, _clean(getattr(m, key), key in ("to", "sender", "subject")))
    f.messages = {k: _clean(v, True) for k, v in f.messages.items()
                  if k in MESSAGES and _clean(v, True) and _clean(v, True) != MESSAGES[k]}
    others = [x for x in list_forms(root, []) if x.path != f.path]
    if any(x.title == f.title for x in others):
        raise SiteError(f"「{f.title}」という名前のフォームは、もうあります。別のタイトルにしてください。")
    while not re.fullmatch(r"[0-9A-Za-z]+", f.id) or any(x.id == f.id for x in others):
        f.id = secrets.token_hex(4)[:7]
    text = _compose(f)
    if _compose(_parse(text, f.path)) != text:
        raise SiteError("このフォームは、書いた内容のままファイルに保存できません。")
    d = os.path.join(root, FORM_DIR)
    os.makedirs(d, exist_ok=True)
    if not f.path:
        taken, stem, n = {x.lower() for x in os.listdir(d)}, ops._slug(f.title), 1
        name = stem
        while name + ".toml" in taken or ops._WINDOWS_NAMES.match(name):
            n += 1
            name = f"{stem}-{n}"
        f.path = f"{FORM_DIR}/{name}.toml"
    with open(os.path.join(root, *f.path.split("/")), "w", encoding="utf-8", newline="\n") as fh:
        fh.write(text)
    return f


def new_form(kind: str = "contact") -> Form:
    """A form to start from (a key of `KINDS`), not written yet. The mail has every field."""
    if kind not in KINDS:
        raise SiteError(f"この種類のフォームはありません: {kind}")
    title, _about, form = KINDS[kind]
    f = Form(title=title, form=form)
    if kind == "contact":
        return f
    names = mail_tags(f)
    # the words before a field are its name in the mail
    said = {}
    for m in re.finditer(r"(?:<label> *|^)([^\n<\[]+)\n *\[[a-z]+\*? ([-a-z0-9]+)", form, re.M):
        said[m.group(2)] = m.group(1).replace(" (任意)", "").replace(" (いくつでも)", "").strip()
    listed = "\n".join(f"{said.get(n, '同意')}: [{'_raw_' if kind == 'department' and n == 'your-department' else ''}{n}]"
                       for n in names if n != "your-message")
    text = f"{listed}\n\n{said.get('your-message', 'メッセージ本文')}:\n[your-message]"
    about = "[_contact_form_title]" + (" [your-name]" if "your-name" in names else "")
    f.mail.subject, f.mail.body = f"[_site_title] {about}", text + DEFAULT_BODY[DEFAULT_BODY.index("\n\n-- "):]
    f.mail2.subject, f.mail2.body = "[_site_title] [_contact_form_title]", text + DEFAULT_BODY_2[DEFAULT_BODY_2.index("\n\n-- "):]
    if kind == "department":
        f.mail.to = "[your-department]"
    if "your-email" not in names:
        f.mail.headers = f.mail2.to = ""
    return f


def copy_form(folder: str, id: str) -> Form:
    """複製: a copy with the title `<title> のコピー`."""
    f, titles = get_form(folder, id), {x.title for x in list_forms(folder, [])}
    base = title = f"{f.title} のコピー"
    n = 1
    while title in titles:
        n += 1
        title = f"{base} {n}"
    f.title, f.id, f.path = title, "", ""
    return save_form(folder, f)


def delete_form(folder: str, id: str) -> str:
    """Removes the file of a form. What was saved before stays in the history."""
    f = get_form(folder, id)
    os.remove(os.path.join(ops._site_folder(folder), *f.path.split("/")))
    return f.path


def add_form_page(folder: str, id: str) -> str:
    """A fixed page with the form in it. Returns its path under the site folder."""
    f = get_form(folder, id)
    path = ops.new_page(folder, f.title)
    with open(path, "a", encoding="utf-8", newline="\n") as fh:
        fh.write(f.shortcode + "\n")
    return os.path.relpath(path, ops._site_folder(folder)).replace(os.sep, "/")


# ---------------------------------------------------------------- the form-tags


@dataclass
class Tag:
    type: str
    required: bool = False
    name: str = ""
    options: list = field(default_factory=list)
    values: list = field(default_factory=list)        # what is shown and sent by the browser
    pipes: dict = field(default_factory=dict)         # value -> what the mail has ("営業部|sales@example.com")
    content: str = ""

    def has(self, option: str) -> bool:
        return option in self.options

    def option(self, key: str, pattern: str = r".+") -> str:
        for o in self.options:
            if o.startswith(key + ":") and re.fullmatch(pattern, o[len(key) + 1:]):
                return o[len(key) + 1:]
        return ""

    @property
    def many(self) -> bool:
        return self.type == "checkbox" and not self.has("exclusive") or self.type == "select" and self.has("multiple")

    @property
    def limits(self) -> tuple:
        """(minlength or None, maxlength)"""
        most = self.option("maxlength", r"\d+")
        if not most:
            m = next((m for m in (re.fullmatch(r"(?:\d*(?:x\d*)?)/(\d+)", o) for o in self.options) if m), None)
            most = m.group(1) if m else 2000 if self.type == "textarea" else 400
        least = self.option("minlength", r"\d+")
        if least and int(least) > int(most):
            return None, None
        return int(least) if least else None, int(most)

    def bound(self, key: str) -> str:
        """`min:` or `max:` of a number or a date ("" if there is none)."""
        if self.type == "date":
            v = self.option(key)
            return v if is_date(v) else ""
        v = self.option(key, r"[-+]?\d*\.?\d+")
        return v or ({"min": "0", "max": "100"}[key] if self.type == "range" else "")

    def picked(self) -> list:
        """The choices that `default:2` or `default:1_3` selects."""
        nums = self.option("default", r"\d+(?:_\d+)*")
        got = [self.values[int(n) - 1] for n in nums.split("_") if 0 < int(n) <= len(self.values)] if nums else []
        return got if self.many else got[:1]


def _read_tag(m) -> Tag | None:
    """The form-tag of a match of `_TAG`, or None if it is not written as one."""
    kind, star, attrs, inside = m.group(2), m.group(3), m.group(4) or "", m.group(5) or ""
    a = _ATTS.match(re.sub("[\u00a0\u200b]", " ", attrs).strip())
    if a is None:
        return None
    options = a.group(1).split()
    name = ""
    if kind in _NAMED:
        if not options or not _NAME.match(options[0]):
            return None
        name = options.pop(0).replace(".", "_")
    values, pipes = [], {}
    for q in re.findall(r"\"[^\"]*\"|'[^']*'", a.group(2)):
        before, bar, after = q[1:-1].partition("|")
        values.append(before.strip())
        if bar:
            pipes[before.strip()] = after.strip()
    return Tag(kind, bool(star) or kind == "radio", name, options, values, pipes, inside.strip())


def _scan(text: str) -> tuple:
    """(the text with a token for each tag, the tags). `[[text* a]]` is the text `[text* a]`."""
    tags = []

    def one(m):
        if m.group(1) and m.group(6):
            return m.group(0)[1:-1]
        tag = None if m.group(2) in UNKNOWN_TYPES else _read_tag(m)
        if tag is None and m.group(2) not in UNKNOWN_TYPES:
            return m.group(0)
        if tag:
            tags.append(tag)
        return m.group(1) + (f"\ue000{len(tags) - 1}\ue001" if tag else "") + m.group(6)
    return _TAG.sub(one, text.replace("\ue000", "").replace("\ue001", "")), tags


def form_tags(f: Form) -> list:
    return _scan(f.form)[1]


def check_form(f: Form, mails: bool = True) -> list:
    """What the writer should look at, in words for people. A form with such a line still works.
    `mails` False: the site sends no mails (a site of one person), so they are not looked at."""
    out = []
    text, tags = _scan(f.form)
    names = [t.name for t in tags if t.name]
    if "@example.com" in f.form + f.mail.to + f.mail2.to:
        out.append("見本のメールアドレス(@example.com)が残っています。届く先のアドレスに直してください。")
    if not any(t.type == "submit" for t in tags):
        out.append("送信ボタン [submit] がありません。")
    for n in dict.fromkeys(n for n in names if names.count(n) > 1):
        if any(t.name == n and t.type not in ("checkbox", "radio") for t in tags):
            out.append(f"同じ名前の項目が 2 つあります: {n}")
    for m in _TAG.finditer(f.form):
        if m.group(1) and m.group(6):
            continue
        if m.group(2) in UNKNOWN_TYPES:
            out.append(f"この種類の項目は使えません: [{m.group(2)}]")
        elif _read_tag(m) is None:
            out.append(f"項目の書き方が読めません: {m.group(0)}")
    for t in tags:
        if t.type in _CHOICES and not t.values:
            out.append(f"選択肢がありません: {t.name}")
    if not mails:
        return [n for n in out if "@example.com" not in n]
    if not f.mail.to:
        out.append("メールの「送信先」が空です。お問い合わせは「受信メッセージ」に入りますが、メールは届きません。")
    for label, m in (("メール", f.mail), ("メール (2)", f.mail2)):
        if m is f.mail2 and not m.on:
            continue
        if m is f.mail2 and not m.to:
            out.append("メール (2) の「送信先」が空です。")
        used = [x.group(2) for key, _ja in _MAIL_KEYS for x in _MAIL_TAG.finditer(getattr(m, key)) if not (x.group(1) and x.group(3))]
        for n in dict.fromkeys(used):
            if n.removeprefix("_raw_") not in names and n not in SPECIAL:
                out.append(f"{label}に、フォームに無いメールタグがあります: [{n}]")
        for a in m.to.split(","):
            if not _MAIL_TAG.search(a) and a.strip() and not _EMAIL.match(_address_of(a)):
                out.append(f"{label}の「送信先」がメールアドレスではありません: {a.strip()}")
    unused = [n for n in dict.fromkeys(names) if not re.search(r"\[[\t ]*(?:_raw_)?" + re.escape(n) + r"[\t ]*\]", f.mail.body)]
    if f.mail.to and unused:
        out.append("メールの本文に入っていない項目があります: " + " ".join(f"[{n}]" for n in unused))
    return out


def _address_of(text: str) -> str:
    m = re.search(r"<([^<>]*)>\s*$", text)
    return (m.group(1) if m else text).strip()


# ---------------------------------------------------------------- the HTML


def _e(s) -> str:
    return _html.escape(str(s), quote=True)


def _attrs(pairs) -> str:
    """`pairs`: (name, value); None is left out and True is a name without a value."""
    return "".join(f" {k}" if v is True else f' {k}="{_e(v)}"' for k, v in pairs if v is not None and v is not False)


# Marks in the HTML of a template (`template`): what was typed, the words of an error, a choice
# that is on ("\ue004selected:2\ue005"), the page and the words under the form
_TYPED, _WRONG, _PAGE, _SAID = "\ue002", "\ue003", "\ue006", "\ue007"
_MARKS = re.compile("[\ue002-\ue007]")


def _field_html(t: Tag, given, error: str) -> str:
    """The HTML of one field. `given`: what was sent (a text or a list), None for an empty form,
    `_TYPED` for a template."""
    kind = t.type

    def picked(word: str, i: int, yes: bool) -> tuple:
        return (f"\ue004{word}:{i}\ue005", True) if given == _TYPED else (word, yes)
    classes = ["wpcf7-form-control", f"wpcf7-{'text' if kind in _TEXTS else kind}"]
    if kind in ("email", "url", "tel"):
        classes += [f"wpcf7-{kind}", f"wpcf7-validates-as-{kind}"]
    if kind in _NUMBERS + ("date",):
        classes.append(f"wpcf7-validates-as-{'date' if kind == 'date' else 'number'}")
    if t.required:
        classes.append("wpcf7-validates-as-required")
    if error:
        classes.append("wpcf7-not-valid")
    if kind == "checkbox" and t.has("exclusive"):
        classes.append("wpcf7-exclusive-checkbox")
    if kind == "acceptance":
        classes += [o for o in ("invert", "optional") if t.has(o)]
    classes += [o[6:] for o in t.options if o.startswith("class:")]
    cls = " ".join(classes)
    id_, tab = t.option("id") or None, t.option("tabindex", r"-?\d+") or None
    tip = f"{t.name}-error" if error else None
    state = [("aria-required", "true" if t.required else None), ("aria-invalid", "true" if error else "false"),
             ("aria-describedby", tip)]
    first = t.values[0] if t.values else ""
    hint = None
    if t.has("placeholder") or t.has("watermark"):
        hint, first = first, ""
    text = first if given is None else given if isinstance(given, str) else ""
    common = [("class", cls), ("id", id_), ("tabindex", tab), ("readonly", t.has("readonly")),
              ("autocomplete", t.option("autocomplete") or None)]
    need = [("required", t.required)]

    if kind == "submit":
        return (f'<input type="submit"{_attrs([("class", " ".join(["wpcf7-form-control", "wpcf7-submit", *classes[2:]])), ("id", id_), ("tabindex", tab)])}'
                f' value="{_e(first or "送信")}">')
    if kind == "hidden":
        return f'<input type="hidden"{_attrs([("class", cls), ("id", id_), ("name", t.name), ("value", first)])}>'
    if kind in _TEXTS:
        size = t.option("size", r"\d+") or next((m.group(1) for m in (re.fullmatch(r"(\d+)/\d*", o) for o in t.options) if m), "40")
        least, most = t.limits
        inner = (f'<input type="{kind}"{_attrs([("name", t.name), ("value", text), ("size", size), ("maxlength", most), ("minlength", least), *common, *need, *state, ("placeholder", hint)])}>')
    elif kind == "textarea":
        box = next((m for m in (re.fullmatch(r"(\d*)x(\d*)(?:/\d+)?", o) for o in t.options) if m), None)
        cols = t.option("cols", r"\d+") or (box and box.group(1)) or "40"
        rows = t.option("rows", r"\d+") or (box and box.group(2)) or "10"
        least, most = t.limits
        if given is None and t.content and hint is None:
            text = t.content
        # a line break right after the tag is not part of the text
        inner = (f'<textarea{_attrs([("name", t.name), ("cols", cols), ("rows", rows), ("maxlength", most), ("minlength", least), *common, *need, *state, ("placeholder", hint)])}>'
                 f'\n{_e(text)}</textarea>')
    elif kind in _NUMBERS + ("date",):
        low, high = t.bound("min") or None, t.bound("max") or None
        step = t.option("step", r"\d+" if kind == "date" else r"\d*\.?\d+") or None
        inner = (f'<input type="{kind}"{_attrs([("name", t.name), ("value", text), ("min", low), ("max", high), ("step", step), *common, *need, *state, ("placeholder", hint)])}>')
    elif kind == "select":
        chosen = t.picked() if given is None else given if isinstance(given, list) else [given]
        options = [(v, v) for v in t.values]
        if t.has("first_as_label") and options:
            options[0] = ("", options[0][1])
        elif t.has("include_blank") or not options:
            options.insert(0, ("", "選択してください"))
        size = t.option("size", r"\d+") or None
        inner = f'<select{_attrs([("name", t.name), *common[:3], common[4], ("size", size), ("multiple", t.many), *need, *state])}>' + "".join(
            f'<option value="{_e(v)}"{_attrs([picked("selected", i, v in chosen)])}>{_e(label)}</option>' for i, (v, label) in enumerate(options)) + "</select>"
    elif kind in ("checkbox", "radio"):
        chosen = t.picked() if given is None else given if isinstance(given, list) else [given]
        items = []
        for i, v in enumerate(t.values):
            place = "".join(c for c, yes in ((" first", i == 0), (" last", i == len(t.values) - 1)) if yes)
            box = (f'<input type="{kind}"{_attrs([("name", t.name), ("value", v), ("tabindex", str(int(tab) + i) if tab else None), picked("checked", i, v in chosen), ("required", kind == "radio")])}>')
            label = f'<span class="wpcf7-list-item-label">{_e(v)}</span>'
            pair = label + box if t.has("label_first") else box + label
            # without a <label> a click on the words does nothing: it is always there
            items.append(f'<span class="wpcf7-list-item{place}"><label>{pair}</label></span>')
        role = "radiogroup" if kind == "radio" else "group"
        inner = f'<span{_attrs([("class", cls), ("id", id_), ("role", role), ("aria-describedby", tip)])}>{"".join(items)}</span>'
    else:                                  # acceptance
        on = t.option("default") == "on" if given is None else bool(given)
        words = t.content or first
        must = not t.has("optional") and not t.has("invert")
        box = f'<input type="checkbox"{_attrs([("name", t.name), ("value", "1"), ("class", cls), ("id", id_), ("tabindex", tab), picked("checked", 0, on), ("required", must), *state[1:]])}>'
        label = f'<span class="wpcf7-list-item-label">{words}</span>'
        inner = f'<span class="wpcf7-list-item"><label>{label + box if t.has("label_first") else box + label}</label></span>' if words \
            else f'<span class="wpcf7-list-item">{box}</span>'
    said = f'<span class="wpcf7-not-valid-tip" id="{_e(tip)}">{_e(error)}</span>' if error else ""
    return f'<span class="wpcf7-form-control-wrap" data-name="{_e(t.name)}">{inner}{said}</span>'


# `:where` gives these rules no weight, so that the CSS of the design wins
_STYLE = ("<style>:where(.wpcf7-sent){display:none}:where(.wpcf7-sent:target){display:block}"
          ":where(.wpcf7-response-output){border:2px solid #46b450;padding:.4em 1em;margin:1em 0}"
          ":where(.wpcf7-failed){border-color:#dc3232}"
          ":where(.wpcf7-not-valid-tip){color:#dc3232;display:block}"
          ":where(.wpcf7-form-control-wrap input,.wpcf7-form-control-wrap select,.wpcf7-form-control-wrap textarea)"
          "{max-width:100%;box-sizing:border-box;font:inherit}"
          ":where(.wpcf7-list-item){display:inline-block;margin:0 1em 0 0}</style>")


def anchor(f: Form) -> str:
    return f"wpcf7-{f.id}"


def render(f: Form, action: str, page: str, given: dict | None = None, errors: dict | None = None, said: str = "",
           check: str = "") -> str:
    """The form as HTML. `page`: the page it is on (its path under the output). With `given`
    (name -> what was sent), `errors` (name -> words) and `said` (the words under the form) it is
    the answer to a form that was not accepted. `check`: the words for a visitor who has to confirm
    the mail address (`_mailcheck`)."""
    from ._wpbody import wpautop
    text, tags = _scan(f.form)
    text = wpautop(text)

    def one(m):
        t = tags[int(m.group(1))]
        return _field_html(t, None if given is None or t.type == "hidden" else given.get(t.name, [] if t.many else ""),
                           (errors or {}).get(t.name, ""))
    return _frame(f, re.sub("\ue000(\\d+)\ue001", one, text), action, page, said, check)


def _frame(f: Form, text: str, action: str, page: str, said: str, check: str) -> str:
    a = anchor(f)
    failed = f'<div class="wpcf7-response-output wpcf7-failed" role="alert">{_e(said)}</div>\n' if said else ""
    wait = f'<div class="wpcf7-response-output wpcf7-sent" id="{a}-check" role="status">{_e(check)}</div>\n' if check else ""
    return (f'<!--officepress-form {f.id}--><div class="wpcf7" id="{a}">\n{_STYLE}\n'
            f'<div class="wpcf7-response-output wpcf7-sent" id="{a}-sent" role="status">{_e(f.message("mail_sent_ok"))}</div>\n{wait}'
            f'<form action="{_e(action)}" method="post" class="wpcf7-form{" invalid" if said else ""}" accept-charset="utf-8">\n'
            f'<div style="display:none"><input type="hidden" name="_form" value="{f.id}">'
            f'<input type="hidden" name="_page" value="{_e(page)}">'
            f'<label>この欄は空のままにしてください <input type="text" name="{TRAP}" tabindex="-1" autocomplete="off"></label></div>\n'
            f"{text.strip()}\n{failed}</form>\n</div><!--/officepress-form-->")


def template(f: Form, action: str) -> dict:
    """The form for a program that is not Python (`_cloudforms`): what `render`, `read_sent` and
    `validate` know about it. `html` is the answer to a form that was not accepted, with a mark for each
    field, for the page and for the words; each of `tags` has the HTML of the field in `ok` and `bad`."""
    from ._wpbody import wpautop
    text, tags = _scan(_MARKS.sub("", f.form))
    allowed = _allowed(tags)
    out = []
    for t in tags:
        fixed = t.type in ("hidden", "submit")
        low, high = (t.bound("min"), t.bound("max")) if t.type in _NUMBERS + ("date",) else ("", "")
        least, most = t.limits if t.type in _TEXTS + ("textarea",) else (None, None)
        shown = [""] * (t.type == "select" and (t.has("include_blank") or not t.values) and not t.has("first_as_label")) + t.values
        if t.type == "select" and t.has("first_as_label") and shown:
            shown[0] = ""
        out.append({"name": t.name, "type": t.type, "required": t.required, "values": t.values, "shown": shown,
                    "allowed": sorted(allowed.get(t.name, ())), "many": any(x.many for x in tags if x.name == t.name),
                    "optional": t.has("optional"), "invert": t.has("invert"), "least": least,
                    "most": 65535 if most is None and least is None else most, "low": low, "high": high,
                    "ok": _field_html(t, None if fixed else _TYPED, ""), "bad": _field_html(t, None if fixed else _TYPED, _WRONG)})
    return {"title": f.title, "html": _frame(f, wpautop(text), action, _PAGE, _SAID, ""), "tags": out,
            "messages": {k: f.message(k) for k in MESSAGES}}


def render_box(id: str, inner: str) -> str:
    """Something else in the place of a form, with the classes of a form for the CSS of the design."""
    return f'<div class="wpcf7" id="wpcf7-{_e(id)}">\n{_STYLE}\n{inner}\n</div>'


# the engine writes the shortcode of a page as text: the quotes are `&quot;`
_CODE = re.compile(r"(<p[^>]*>\s*)?(\[?)\[contact-form-7((?:\s+[a-z_]+=(?:&quot;.*?&quot;|\"[^\"]*\"))*)\s*/?\](\]?)(\s*</p>)?")
_VERBATIM = re.compile(r"(<(pre|code|script|style|textarea)\b.*?</\2\s*>)", re.S | re.I)


def fill_shortcodes(body: str, put) -> str:
    """Replaces the shortcodes of the HTML of a page with `put(id, title)`, but not in code."""
    if "[contact-form-7" not in body:
        return body

    def one(m):
        before, extra, attrs, extra2, after = (m.group(1) or "", m.group(2), m.group(3) or "", m.group(4), m.group(5) or "")
        if extra and extra2:
            return before + m.group(0)[len(before) + 1:len(m.group(0)) - len(after) - 1] + after
        a = dict(re.findall(r'([a-z_]+)="([^"]*)"', _html.unescape(attrs)))
        html = put(a.get("id", ""), a.get("title", ""))
        alone = before and after and not extra and not extra2       # a <div> cannot be in a <p>
        return html if alone else before + extra + html + extra2 + after
    parts = _VERBATIM.split(body)
    # split: text, the verbatim part, its tag, text ...
    return "".join(_CODE.sub(one, p) if i % 3 == 0 else p if i % 3 == 1 else "" for i, p in enumerate(parts))


# ---------------------------------------------------------------- the checks of what was sent


def is_date(v: str) -> bool:
    if not re.fullmatch(r"\d{4}-\d{2}-\d{2}", v, re.A):
        return False
    try:
        _dt.date.fromisoformat(v)
        return True
    except ValueError:
        return False


def is_tel(v: str) -> bool:
    v = re.sub(r"[()/.\s-]+", "", re.sub(r"[#*].*$", "", v, flags=re.S))
    if v.startswith(("+", "00")):
        v = "+" + v.lstrip("+0")
    return bool(re.fullmatch(r"\+?[0-9]+", v)) and 5 < len(v) < 16


def is_url(v: str) -> bool:
    return bool(re.fullmatch(r"(?:https?|ftps?|mailto|tel)://?\S+|(?:mailto|tel):\S+", v, re.I))


def is_number(v: str) -> bool:
    return bool(re.fullmatch(r"-?(?:[0-9]+|[0-9]*\.[0-9]+)(?:[eE][+-]?[0-9]+)?", v))


def _units(v: str) -> int:
    """The length as a browser counts it for `maxlength`."""
    return len(v.encode("utf-16-le", "replace")) // 2


def read_sent(f: Form, sent: dict) -> dict:
    """What was sent (name -> list of texts) as the fields of the form: a text, a list for a field
    with several choices. A field that the form does not have is dropped."""
    out: dict = {}
    for t in form_tags(f):
        if not t.name:
            continue
        got = [_no_control(v) for v in sent.get(t.name, [])]
        if t.type in ("checkbox", "radio", "select"):
            new = [v for v in got if v.strip()]
            old = out.get(t.name, [])
            out[t.name] = list(dict.fromkeys((old if isinstance(old, list) else [old]) + new))
            continue
        v = got[0] if got else ""
        if t.type == "acceptance":
            v = "1" if v.strip() else ""
        elif t.type == "hidden":
            v = t.values[0] if t.values else ""       # the visitor cannot change it
        elif t.type == "textarea":
            v = v.replace("\r\n", "\n").replace("\r", "\n").strip()
        else:
            v = " ".join(v.splitlines()).strip()
        if t.type in ("email", "tel") + _NUMBERS + ("date",):
            # people type ０９０－… with a Japanese input method; ー ― − are typed for a hyphen
            v = re.sub("[\u2010-\u2015\u2212\u30fc]", "-", unicodedata.normalize("NFKC", v)) if not v.isascii() else v
        out[t.name] = v
    return out


def _no_control(v: str) -> str:
    return "".join(c for c in v if c in "\n\r\t" or unicodedata.category(c) not in ("Cc", "Cs"))


def _allowed(tags: list) -> dict:
    """name -> the choices that a visitor can send."""
    out: dict = {}
    for t in tags:
        if t.type in _CHOICES:
            out.setdefault(t.name, set()).update(t.values[1:] if t.has("first_as_label") and t.type == "select" else t.values)
    return out


def validate(f: Form, given: dict) -> dict:
    """name -> the key of the message, for each field that is not accepted (`MESSAGES`)."""
    errors: dict = {}
    tags = form_tags(f)
    allowed = _allowed(tags)
    for t in tags:
        if not t.name or t.name in errors or t.type == "hidden":
            continue
        v = given.get(t.name, "")
        code = ""
        if t.type == "acceptance":
            if not t.has("optional") and bool(v) == t.has("invert"):
                code = "accept_terms"
        elif not v:
            code = "invalid_required" if t.required else ""
        elif t.type in _CHOICES:
            if any(x not in allowed[t.name] for x in v):
                code = "invalid_choice"
            elif len(v) > 1 and not any(x.many for x in tags if x.name == t.name):
                code = "too_many_choices"
        else:
            code = _check_text(t, v)
        if code:
            errors[t.name] = code
    return errors


def _check_text(t: Tag, v: str) -> str:
    if t.type == "email" and not _EMAIL.match(v):
        return "invalid_email"
    if t.type == "url" and not is_url(v):
        return "invalid_url"
    if t.type == "tel" and not is_tel(v):
        return "invalid_tel"
    if t.type in _TEXTS + ("textarea",):
        least, most = t.limits
        if most is None and least is None:
            most = 65535
        return "invalid_too_long" if _units(v) > most else "invalid_too_short" if least and _units(v) < least else ""
    low, high = t.bound("min"), t.bound("max")
    if t.type == "date":
        return "invalid_date" if not is_date(v) else "date_too_early" if low and v < low else "date_too_late" if high and v > high else ""
    if not is_number(v) or _units(v) > 100:
        return "invalid_number"
    return "number_too_small" if low and float(v) < float(low) else "number_too_large" if high and float(v) > float(high) else ""


# ---------------------------------------------------------------- the text of the mails

SPECIAL = ("_date", "_time", "_url", "_remote_ip", "_user_agent", "_contact_form_title", "_post_title", "_post_url",
           "_site_title", "_site_description", "_site_url", "_site_domain")


def mail_tags(f: Form) -> list:
    """The mail-tags of the form's own fields."""
    return list(dict.fromkeys(t.name for t in form_tags(f) if t.name))


def mail_values(f: Form, given: dict) -> dict:
    """name -> (the value of the mail-tag as a list or a text, True if the visitor wrote it).
    `[name]` has what is after the `|` of a choice, `[_raw_name]` what is before."""
    out: dict = {}
    for t in form_tags(f):
        if not t.name or t.name in out:
            continue
        v = given.get(t.name, "")
        if t.type in _CHOICES:
            pipes: dict = {}
            for x in form_tags(f):
                if x.name == t.name:
                    pipes.update(x.pipes)
            out[t.name] = ([pipes.get(x, x) for x in v], False)     # only the choices of the form are accepted
            out["_raw_" + t.name] = (list(v), False)
        elif t.type == "acceptance":
            yes = bool(v) != t.has("invert")
            words = _html.unescape(re.sub(r"<[^>]*>", "", t.content or (t.values[0] if t.values else ""))).strip()
            out[t.name] = (("同意する" if yes else "同意しない") + (f": {words}" if words else ""), False)
        else:
            out[t.name] = (v, t.type != "hidden")
    return out


def fill(text: str, values: dict, body: bool = False, address: bool = False, skip_blank: bool = False) -> str:
    """Puts the values into the mail-tags. An unknown tag stays as written. `address`: the text is
    a list of addresses, and what a visitor wrote cannot add another one to it."""
    lines = []
    for line in text.split("\n"):
        seen: list = []

        def one(m):
            if m.group(1) and m.group(3):
                return m.group(0)[1:-1]
            if m.group(2) not in values:
                return m.group(0)
            v, visitor = values[m.group(2)]
            v = v if isinstance(v, str) else ("、" if body else ", ").join(v)
            seen.append(v)
            if not body:
                v = " ".join(v.split())
            if address and visitor and not _EMAIL.match(v):
                v = re.sub(r"[,;:<>@\"()\\\[\]]", " ", v)
            return m.group(1) + v + m.group(3)
        new = _MAIL_TAG.sub(one, line)
        if skip_blank and seen and not any(seen):
            continue
        lines.append(new)
    return "\n".join(lines)


# ---------------------------------------------------------------- the command line


def add_commands(cmd):
    cmd("forms", "the contact forms of the site: the shortcode, and what to look at")
    p = cmd("form-new", "make a contact form (フォーム/), with the fields of a new form of Contact Form 7")
    p.add_argument("title")
    p.add_argument("--kind", choices=list(KINDS), default="contact", help="the form to start from")
    p.add_argument("--to", default="", help="the address that gets the mail")
    p.add_argument("--page", action="store_true", help="also make a fixed page with the form in it")
    p = cmd("form-copy", "copy a contact form")
    p.add_argument("id", help="the id of the form, or its title")
    p = cmd("form-delete", "remove a contact form")
    p.add_argument("id", help="the id of the form, or its title")


def to_dict(f: Form) -> dict:
    return {"id": f.id, "title": f.title, "path": f.path, "shortcode": f.shortcode, "notes": check_form(f)}


def run(a, emit):
    js = getattr(a, "json", False)
    if a.cmd == "forms":
        bad: list = []
        found = [to_dict(f) for f in list_forms(a.folder, bad)]
        lines = [f"{f['title']}  {f['shortcode']}  ({f['path']})" + "".join(f"\n  {n}" for n in f["notes"]) for f in found]
        emit({"forms": found, "problems": bad}, js, "\n".join(lines + bad) or "(no form)")
        return 1 if bad else 0
    if a.cmd == "form-new":
        f = new_form(a.kind)
        f.title, f.mail.to = a.title, a.to or f.mail.to
        d = to_dict(save_form(a.folder, f))
        d["page"] = add_form_page(a.folder, f.id) if a.page else ""
        emit(d, js, f"{d['path']}\n{d['shortcode']}" + (f"\n{d['page']}" if d["page"] else ""))
        return 0
    if a.cmd == "form-copy":
        d = to_dict(copy_form(a.folder, a.id))
        emit(d, js, f"{d['path']}\n{d['shortcode']}")
        return 0
    if a.cmd == "form-delete":
        path = delete_form(a.folder, a.id)
        emit({"path": path}, js, path)
        return 0
    return None
