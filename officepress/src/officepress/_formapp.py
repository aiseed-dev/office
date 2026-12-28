"""The screens of the contact forms in the site app: コンタクトフォーム (the list and the editor, with
the tabs of Contact Form 7) and 受信メッセージ (the messages on the server, as in Flamingo)."""

from __future__ import annotations

import re
from urllib.parse import unquote

from . import _cloudforms as cloudforms
from . import _forms as forms
from . import _inquiries as inquiries
from . import _mailcheck as mailcheck
from . import _sitecontent as content
from . import _siteapp as app
from . import _siteops as ops
from . import site as _site

T = {
    "m_contact": "お問い合わせ", "m_forms": "コンタクトフォーム", "m_new_form": "コンタクトフォームを追加", "menu_new_form": "フォームを追加", "m_inquiries": "受信メッセージ",
    # the list of forms
    "forms_help": "フォームは、ページにショートコードを書いて入れます。「ページを作る」を押すと、フォームの入った固定ページを作ります。"
                  "送られた内容は、自社のサーバーで動かすプログラム(officepress receive)が受け取ります。",
    "forms_personal": "フォームは、ページにショートコードを書いて入れます。「ページを作る」を押すと、フォームの入った固定ページを作ります。"
                      "送られた内容は Cloudflare に入り、「受信メッセージ」を開いたときに、この PC に移します。メールは送りません。",
    "forms_start_help": "フォームを受け取る準備が、まだできていません。「受け取りを始める」を押すと、自分の Cloudflare のアカウントに、"
                        "送られた内容を入れるデータベース(D1)を作ります。無料のアカウントで使えます。"
                        "API トークンには、「Cloudflare Pages」のほかに「D1」の「編集」(Edit)の権限が要ります。",
    "forms_start": "受け取りを始める", "p_forms_start": "Cloudflare にデータベースを作っています…",
    "forms_started": "フォームを受け取る準備ができました。「公開」を押すと、サイトにフォームが出ます。",
    "col_shortcode": "ショートコード", "col_pages": "ページ", "copy": "コピー", "duplicate": "複製", "make_page": "ページを作る",
    "no_forms": "コンタクトフォームはまだありません。", "form_made_page": "固定ページ「{path}」を作りました。「公開」を押すと、サイトに載ります。",
    "form_deleted": "「{name}」を削除しました。", "form_delete_ask": "「{name}」を削除します。もう一度「削除」を押すと、削除します。",
    "form_copied": "複製しました。",
    # a new form
    "kinds_help": "ひな形を選びます。項目と文は、後で自由に変えられます。", "use_kind": "このひな形で作る",
    # the editor
    "to_forms": "‹ コンタクトフォーム", "edit_form": "コンタクトフォームの編集", "tab_form": "フォーム", "tab_mail": "メール",
    "tab_messages": "メッセージ", "save_form": "保存", "form_saved": "フォームを保存しました。「公開」を押すと、サイトのフォームが変わります。",
    "form_unsaved": "フォームの変更を、まだ保存していません。「保存」を押してください。もう一度押すと、変更を捨てて移ります。",
    "form_notes": "確かめること", "form_text": "フォームの内容(HTML と、[ ] で囲んだ項目)",
    "add_item": "項目を追加", "f_kind": "種類", "f_label": "ラベル", "f_required": "必須", "f_choices": "選択肢(「,」で区切って入力)",
    "item_added": "項目「{name}」を、送信ボタンの前に足しました。メールの本文にも足しました。",
    "err_label": "ラベルを入れてください。", "err_choices": "選択肢を入れてください。",
    "tags_help": "[ ] で囲んだ名前(メールタグ)の所に、送られた内容が入ります。使えるメールタグ:",
    "mail_1": "メール", "mail_2": "メール (2)", "use_mail_2": "メール (2) を使用",
    "mail_2_help": "メール (2) は、送った人への自動返信などに使います。",
    "f_to": "送信先", "f_from": "送信元", "f_subject": "題名", "f_headers": "追加ヘッダー", "f_body": "メッセージ本文",
    "to_hint": "名前 <mail@example.com>。「,」で区切ると、何人にも送れます", "from_hint": "空のときは、サーバーのメールの設定の差出人になります",
    "f_skip_blank": "内容が空のメールタグだけの行を、メールに入れない",
    "messages_help": "フォームを送った人に出す文です。空にすると、元の文に戻ります。",
    # the messages
    "inq_help": "サーバーに届いたお問い合わせです。氏名や連絡先が入っているので、サイトのフォルダーと履歴には入りません。",
    "inq_personal": "この PC に移したお問い合わせです。氏名や連絡先が入っているので、サイトのフォルダーと履歴には入りません。置き場所: {folder}",
    "inq_fetched": "新しいメッセージが {n} 件あります。", "p_fetch": "Cloudflare から移しています…",
    "inq_inbox": "受信トレイ", "inq_spam": "スパム", "inq_trash": "ゴミ箱", "inq_waiting": "確認待ち", "inq_to_inbox": "受信トレイへ移動",
    "waiting_help": "メールアドレスの本人確認が、まだ済んでいないメッセージです。フォームのメールは、まだ送っていません。{days} 日たつと消えます。",
    "meta_check": "メールアドレス", "check_yes": "本人の物と確認しました({by}、{date})", "check_no": "本人の物か、確認していません",
    "col_subject": "件名", "col_from": "送信者", "col_channel": "経路",
    "no_inquiries": "メッセージはありません。", "reload": "読み込み直す", "p_inquiries": "サーバーから読んでいます…",
    "inq_fields": "項目", "inq_meta": "メタ情報", "to_inquiries": "‹ 受信メッセージ",
    "to_spam": "スパム", "not_spam": "非スパム", "inq_to_trash": "ゴミ箱へ移動", "inq_restore": "復元", "inq_delete": "完全に削除する",
    "inq_delete_ask": "{n} 件を完全に削除します。元には戻せません。もう一度「適用」か「完全に削除する」を押すと、削除します。",
    "inq_moved": "{n} 件を移しました。", "inq_deleted": "{n} 件を完全に削除しました。", "p_inq": "サーバーに伝えています…",
    "meta_form": "フォーム", "meta_page": "ページ", "meta_date": "日付", "meta_ip": "IP アドレス", "meta_agent": "ブラウザー", "meta_mail": "メールと通知",
    "mail_sent": "送りました", "mail_none": "送信先がないので、送っていません", "mail_failed": "送れませんでした({why})", "mail_never": "送っていません",
    "select_messages": "先に、行の左のチェックボックスで選んでください。",
}

# The kinds of 項目を追加: the type of the form-tag and its name on the screen
ITEMS = [("text", "テキスト"), ("email", "メールアドレス"), ("url", "URL"), ("tel", "電話番号"), ("number", "数値"), ("date", "日付"),
         ("textarea", "テキストエリア"), ("select", "ドロップダウンメニュー"), ("checkbox", "チェックボックス"), ("radio", "ラジオボタン"),
         ("acceptance", "承諾確認")]

WHEN = {
    "mail_sent_ok": "送信できたとき", "mail_sent_ng": "送信できなかったとき", "validation_error": "入力に問題があるとき",
    "spam": "スパムと見なしたとき", "accept_terms": "承諾していないとき", "invalid_required": "必須の項目が空のとき",
    "invalid_too_long": "長すぎるとき", "invalid_too_short": "短すぎるとき", "invalid_email": "メールアドレスの形でないとき",
    "invalid_url": "URL の形でないとき", "invalid_tel": "電話番号の形でないとき", "invalid_number": "数値でないとき",
    "number_too_small": "数値が小さすぎるとき", "number_too_large": "数値が大きすぎるとき", "invalid_date": "日付の形でないとき",
    "date_too_early": "日付が早すぎるとき", "date_too_late": "日付が遅すぎるとき", "invalid_choice": "選択肢に無い値のとき",
    "too_many_choices": "1 つだけの項目で、2 つ以上選んだとき",
}


# What can be done with a message in each view of 受信メッセージ: (the new state, the label)
ACTIONS = {"inbox": [("spam", "to_spam"), ("trash", "inq_to_trash")], "waiting": [("inbox", "inq_to_inbox"), ("trash", "inq_to_trash")],
           "spam": [("inbox", "not_spam"), ("delete", "inq_delete")], "trash": [("inbox", "inq_restore"), ("delete", "inq_delete")]}


def new_item(f, kind: str, label: str, required: bool = False, choices: list = ()) -> str:
    """Adds a field to a form before its submit button, and to the text of its mails. Returns the name."""
    label = re.sub(r"[\[\]<>]", " ", label).strip()
    taken, n = forms.mail_tags(f), 1
    while f"{kind}-{n}" in taken:
        n += 1
    name, star = f"{kind}-{n}", "*" if required and kind != "radio" else ""
    quoted = "".join(' "' + re.sub(r'["|\[\]]', " ", c).strip() + '"' for c in choices)
    if kind == "acceptance":
        item = f"[acceptance {name}{'' if required else ' optional'}]{label}[/acceptance]"
    elif kind in ("checkbox", "radio"):
        item = f"{label}\n[{kind}{star} {name}{quoted}]"
    else:
        blank = " include_blank" if kind == "select" else ""
        item = f"<label> {label}\n    [{kind}{star} {name}{blank}{quoted}] </label>"
    at = re.search(r"^.*\[submit\b", f.form, re.M)
    i = at.start() if at else len(f.form)
    f.form = (f.form[:i].rstrip("\n") + "\n\n" + item + "\n\n" + f.form[i:]).strip("\n")
    line = f"{label}: [{name}]"
    for m in (f.mail, f.mail2):
        # after the lines at the top (氏名: [your-name] ...), before the long text
        head, gap, rest = m.body.partition("\n\n")
        m.body = f"{head}\n{line}{gap}{rest}" if re.search(r": *\[", head) else f"{line}\n\n{m.body}" if m.body else line
    return name


def pages_with(folder: str, found: list) -> dict:
    """id of a form -> [(path, title)] of the pages that have its shortcode."""
    out: dict = {f.id: [] for f in found}
    for a in ops.list_articles(folder):
        for id, title in shortcodes(content._read(folder, a.path)):
            f = forms.find_form(found, id, title)
            if f and (a.path, a.title) not in out[f.id]:
                out[f.id].append((a.path, a.title))
    return out


def shortcodes(text: str) -> list:
    """(id, title) of the shortcodes in the source of a page."""
    out = []
    for m in re.finditer(r"\[contact-form-7\s([^\]]*)\]", text.replace("\\", "").replace("&quot;", '"')):
        a = dict(re.findall(r'([a-z_]+)="([^"]*)"', m.group(1)))
        out.append((a.get("id", ""), a.get("title", "")))
    return out


def subject_of(i: dict) -> str:
    """The words of a message in the list: its subject, or the first words of what was written."""
    if i.get("subject"):
        return i["subject"]
    texts = [v if isinstance(v, str) else "、".join(v) for n, v in i.get("fields", []) if n not in ("your-name", "your-email")]
    text = " ".join(max(texts, key=len, default="").split())
    return (text[:40] + ("…" if len(text) > 40 else "")) or i.get("form", "")


def mail_state(value: str) -> str:
    return {"sent": app.t("mail_sent"), "none": app.t("mail_none")}.get(value) or app.t("mail_failed", why=value)


class FormScreens:
    """The part of `SiteApp` for the forms."""

    def init_forms(self):
        self.form = None                   # the form in the editor
        self.form_tab = "form"
        self.form_dirty = self.form_warned = False
        self.form_delete = ""              # the form whose 削除 was pressed once
        self.inq_items: list = []
        self.inq_view = "inbox"
        self.inq_page = 1
        self.inq_table = self.inq_wide = False     # the list is shown, and with all of its columns
        self.inq_picks: set = set()
        self.inq_ask: list = []            # the messages whose 完全に削除する was pressed once

    # -- the list ---------------------------------------------------------------

    async def go_forms(self, _e=None):
        def load():
            bad: list = []
            found = forms.list_forms(self.folder, bad)
            return found, pages_with(self.folder, found), bad
        ok, r = await self.work(app.t("p_load"), load)
        if not ok:
            return
        ft, t = app.ft, app.t
        found, pages, bad = r
        self.form = None
        self.form_dirty = self.form_warned = False
        self.open_screen("forms", t("m_forms"), [(t("m_new_form"), self.go("new_form"))])
        personal = app.is_personal_site(self.folder)
        items = [ft.Text(t("forms_personal" if personal else "forms_help"), size=12, color=app.QUIET)]
        if personal and self.forms_wait():
            items.append(self.white_box([ft.Text(t("forms_start_help"), size=13), ft.Row([self.blue_button(t("forms_start"), self.do_forms_start)])]))
        items += [ft.Text(b, size=12, color=ft.Colors.RED_700, selectable=True) for b in bad]
        items += [self.form_card(f, pages[f.id]) for f in found] or [ft.Text(t("no_forms"))]
        self.set_body(*items)

    def forms_wait(self) -> bool:
        """True if this site of one person does not receive forms yet."""
        s = _site.load_settings(self.folder)
        return not (cloudforms.database(s) or s.form_action.strip())

    async def do_forms_start(self, _e=None):
        ok, _r = await self.work(app.t("p_forms_start"), inquiries.start_forms, self.folder)
        if ok:
            await self.go_forms()
            self.say(app.t("forms_started"))

    def form_card(self, f, pages: list):
        ft, t = app.ft, app.t
        acts = [self.link(t("edit"), self.later(self.open_form, f.id)), self.link(t("duplicate"), self.later(self.do_form_copy, f.id)),
                self.link(t("remove"), self.later(self.do_form_delete, f.id, f.title), app.TRASH_INK)]
        where = [ft.Text(t("col_pages") + ":", size=12, color=app.QUIET)]
        where += [self.link(title, self.later(self.open_article, path), size=12) for path, title in pages[:4]]
        if not pages:
            where.append(self.link(t("make_page"), self.later(self.do_form_page, f.id), size=12))
        notes = forms.check_form(f, not app.is_personal_site(self.folder))
        lines = [self.link(f.title, self.later(self.open_form, f.id), size=14, bold=True), self.shortcode_row(f), ft.Row(where, spacing=10)]
        lines += [ft.Text(n, size=12, color=ft.Colors.ORANGE_800) for n in notes[:3]]
        return self.white_box([*lines, ft.Row(acts, spacing=12)])

    def white_box(self, controls):
        ft = app.ft
        return ft.Container(bgcolor="#ffffff", border=ft.Border.all(1, app.LINE), padding=12, content=ft.Column(controls, spacing=8))

    def shortcode_row(self, f):
        ft = app.ft
        return ft.Row([ft.Text(f.shortcode, size=12, color=app.PAGE_INK, selectable=True),
                       self.small_button(app.t("copy"), self.later(self.do_copy_shortcode, f.shortcode))], spacing=10)

    async def do_copy_shortcode(self, text: str):
        if app.copy_text(text):
            self.say(app.t("copied"))
        else:
            self.say("", app.t("copy_failed"))

    async def do_form_copy(self, id: str):
        ok, _f = await self.work(app.t("p_load"), forms.copy_form, self.folder, id)
        if ok:
            await self.go_forms()
            self.say(app.t("form_copied"))

    async def do_form_delete(self, id: str, title: str):
        if self.form_delete != id:
            self.form_delete = id
            self.say(app.t("form_delete_ask", name=title))
            return
        self.form_delete = ""
        ok, _p = await self.work(app.t("p_empty"), forms.delete_form, self.folder, id)
        if ok:
            await self.go_forms()
            self.say(app.t("form_deleted", name=title))

    async def do_form_page(self, id: str):
        ok, path = await self.work(app.t("p_create"), forms.add_form_page, self.folder, id)
        if ok:
            await self.go_forms()
            self.say(app.t("form_made_page", path=path))

    # -- a new form -------------------------------------------------------------

    async def go_new_form(self, _e=None):
        ft, t = app.ft, app.t
        self.form = None
        self.form_dirty = self.form_warned = False
        self.open_screen("new_form", t("m_new_form"))
        # "department" chooses who gets the mail, and a site of one person sends no mail
        kinds = {k: v for k, v in forms.KINDS.items() if k != "department" or not app.is_personal_site(self.folder)}
        self.set_body(ft.Text(t("kinds_help"), size=12, color=app.QUIET), *[self.white_box([
            ft.Text(title, size=14, weight=ft.FontWeight.W_600, color=app.PAGE_INK), ft.Text(about, size=12, color=app.QUIET),
            ft.Row([self.small_button(t("use_kind"), self.later(self.do_new_form, kind))])])
            for kind, (title, about, _form) in kinds.items()])

    async def do_new_form(self, kind: str):
        f = forms.new_form(kind)
        titles, base, n = {x.title for x in forms.list_forms(self.folder, [])}, f.title, 1
        while f.title in titles:
            n += 1
            f.title = f"{base} {n}"
        self.edit_form(f)
        self.form_dirty = True

    # -- the editor ---------------------------------------------------------------

    async def open_form(self, id: str):
        ok, f = await self.work(app.t("p_load"), forms.get_form, self.folder, id)
        if ok:
            self.edit_form(f)

    def edit_form(self, f):
        self.form, self.form_tab = f, "form"
        self.form_dirty = self.form_warned = False
        self.open_screen("forms", app.t("edit_form"), nav=[(app.t("to_forms"), self.go("forms"))])
        self.fill_form()
        self.page.update()

    def typed(self, obj, key: str):
        async def handler(e):
            setattr(obj, key, e.control.value if isinstance(e.control.value, bool) else e.control.value or "")
            self.form_dirty, self.form_warned = True, False
        return handler

    def fill_form(self):
        ft, t, f = app.ft, app.t, self.form
        tabs = [self.link(t("tab_" + k), self.later(self.do_form_tab, k), app.PAGE_INK if k == self.form_tab else app.LINK, size=14,
                          bold=k == self.form_tab) for k in ("form", "mail", "messages") if k != "mail" or not app.is_personal_site(self.folder)]
        rows = [ft.Row([self.field(t("f_title"), f.title, expand=True, on_change=self.typed(f, "title"))])]
        if f.path:
            rows.append(self.shortcode_row(f))
        rows.append(ft.Row(tabs, spacing=18))
        rows.append(self.white_box({"form": self.tab_form, "mail": self.tab_mail, "messages": self.tab_messages}[self.form_tab]()))
        notes = forms.check_form(f, not app.is_personal_site(self.folder))
        if notes:
            rows += [ft.Text(t("form_notes"), size=13, weight=ft.FontWeight.W_600)]
            rows += [ft.Text(n, size=12, color=ft.Colors.ORANGE_800, selectable=True) for n in notes]
        rows.append(ft.Row([self.blue_button(t("save_form"), self.do_form_save)]))
        self.body.controls = [ft.Container(height=1), *rows]

    async def do_form_tab(self, tab: str):
        self.form_tab = tab
        self.say("")
        self.fill_form()
        self.page.update()

    def tab_form(self) -> list:
        ft, t, f = app.ft, app.t, self.form
        self.item_kind = ft.Dropdown(width=200, dense=True, text_size=13, value="text", on_select=lambda e: None,
                                     options=[ft.DropdownOption(key=k, text=name) for k, name in ITEMS])
        self.item_label = self.field(t("f_label"), expand=True)
        self.item_choices = self.field(t("f_choices"), expand=True)
        self.item_required = ft.Checkbox(label=t("f_required"), value=False)
        return [ft.Text(t("add_item"), size=13, weight=ft.FontWeight.W_600), ft.Row([self.item_kind, self.item_label], spacing=8),
                ft.Row([self.item_choices, self.item_required, self.small_button(t("add"), self.do_add_item)], spacing=8),
                ft.Row([self.field(t("form_text"), f.form, expand=True, multiline=True, min_lines=14, max_lines=22, text_size=13,
                                   on_change=self.typed(f, "form"))])]

    async def do_add_item(self, _e=None):
        t, kind = app.t, self.item_kind.value or "text"
        label = " ".join((self.item_label.value or "").split())
        choices = [c.strip() for c in re.split(r"[,、，]", self.item_choices.value or "") if c.strip()]
        if not label or kind in ("select", "checkbox", "radio") and not choices:
            self.say("", t("err_choices" if label else "err_label"))
            return
        new_item(self.form, kind, label, bool(self.item_required.value), choices if kind in ("select", "checkbox", "radio") else [])
        self.form_dirty, self.form_warned = True, False
        self.fill_form()
        self.say(t("item_added", name=label))

    def tab_mail(self) -> list:
        ft, t, f = app.ft, app.t, self.form

        def fields(m):
            def one(key, label, **kw):
                return ft.Row([self.field(t(label), getattr(m, key), expand=True, on_change=self.typed(m, key), **kw)])
            return [one("to", "f_to", hint_text=t("to_hint")), one("sender", "f_from", hint_text=t("from_hint")), one("subject", "f_subject"),
                    one("headers", "f_headers", multiline=True, min_lines=2, max_lines=5),
                    one("body", "f_body", multiline=True, min_lines=8, max_lines=18),
                    ft.Checkbox(label=t("f_skip_blank"), value=m.skip_blank, on_change=self.typed(m, "skip_blank"))]

        async def use(e):
            f.mail2.on = bool(e.control.value)
            self.form_dirty, self.form_warned = True, False
            self.fill_form()
            self.page.update()
        rows = [ft.Text(t("tags_help"), size=12, color=app.QUIET),
                ft.Text(" ".join(f"[{n}]" for n in forms.mail_tags(f)), size=12, selectable=True),
                ft.Text(t("mail_1"), size=13, weight=ft.FontWeight.W_600), *fields(f.mail), ft.Divider(height=1, color=app.LINE),
                ft.Checkbox(label=t("use_mail_2"), value=f.mail2.on, on_change=use), ft.Text(t("mail_2_help"), size=12, color=app.QUIET)]
        return rows + (fields(f.mail2) if f.mail2.on else [])

    def tab_messages(self) -> list:
        ft, f = app.ft, self.form

        def typed(key):
            async def handler(e):
                f.messages[key] = e.control.value or ""
                self.form_dirty, self.form_warned = True, False
            return handler
        return [ft.Text(app.t("messages_help"), size=12, color=app.QUIET)] + [
            ft.Row([self.field(WHEN[k], f.message(k), expand=True, on_change=typed(k))]) for k in forms.MESSAGES]

    def stay_for_form(self) -> bool:
        """True the first time the writer leaves the editor with changes that are not saved."""
        if self.form is None or not self.form_dirty or self.form_warned:
            return False
        self.form_warned = True
        self.say("", app.t("form_unsaved"))
        return True

    async def write_form(self) -> bool:
        ok, f = await self.work(app.t("p_load"), forms.save_form, self.folder, self.form)
        if ok:
            self.form, self.form_dirty, self.form_warned = f, False, False
        return ok

    async def keep_form(self) -> bool:
        """Before the site is saved or published from the bar: writes the open form if it was changed."""
        return self.form is None or not self.form_dirty or await self.write_form()

    async def do_form_save(self, _e=None):
        if await self.write_form():
            self.fill_form()
            self.say(app.t("form_saved"))

    # -- 受信メッセージ -------------------------------------------------------------

    async def go_inquiries(self, _e=None):
        self.inq_view, self.inq_page = "inbox", 1
        await self.load_inquiries()

    async def load_inquiries(self, _e=None, fetch: bool = True):
        """`fetch` False: only what is on this PC, for a site of one person."""
        ft, t = app.ft, app.t
        self.form = None
        self.inq_picks, self.inq_ask, self.inq_table = set(), [], False
        self.open_screen("inquiries", t("m_inquiries"), [(t("reload"), self.load_inquiries)])
        self.set_body()
        new, why = 0, ""
        if fetch and app.is_personal_site(self.folder) and not self.forms_wait():
            ok, new = await self.work(t("p_fetch"), inquiries.fetch_inquiries, self.folder)
            why = "" if ok else self.error.value       # those of this PC are still shown
        ok, found = await self.work(t("p_inquiries"), inquiries.list_inquiries, self.folder)
        self.inq_items = found if ok else []
        if self.screen == "inquiries" and ok:
            self.fill_inquiries()
            if why or new:
                self.say(t("inq_fetched", n=new) if new else "", why)
            self.page.update()

    def fill_inquiries(self):
        ft, t = app.ft, app.t
        states = ["inbox", inquiries.WAITING, "spam", "trash"]
        counts = {s: sum(1 for i in self.inq_items if i["state"] == s) for s in states}
        if not counts[inquiries.WAITING] and self.inq_view != inquiries.WAITING:
            states.remove(inquiries.WAITING)        # only the sites with the plugin have such messages
        views = [self.link(f"{t('inq_' + s)}({counts[s]})", self.later(self.do_inq_view, s), app.PAGE_INK if s == self.inq_view else app.LINK,
                           bold=s == self.inq_view) for s in states]
        shown, page, last = app.list_page([i for i in self.inq_items if i["state"] == self.inq_view], self.inq_page)
        self.inq_page = page
        ids = {i["id"] for i in shown}
        self.inq_picks &= ids
        actions = ACTIONS[self.inq_view]
        self.inq_bulk = ft.Dropdown(width=180, height=40, text_size=13, dense=True, value="", on_select=lambda e: None, options=[
            ft.DropdownOption(key="", text=t("bulk")), *[ft.DropdownOption(key=k, text=t(label)) for k, label in actions]])
        bar = [self.inq_bulk, self.small_button(t("apply"), self.do_inq_bulk), ft.Text(t("n_items", n=counts[self.inq_view]), size=13)]
        if last > 1:
            bar += [self.link("‹", self.later(self.do_inq_page, page - 1)), ft.Text(t("page_of", i=page, n=last), size=13),
                    self.link("›", self.later(self.do_inq_page, page + 1))]
        self.inq_table, wide = True, self.room() >= app.INQ_WIDE
        self.inq_wide = wide
        cells = [(150, "from"), (110, "channel"), (130, "date")] if wide else [(130, "from")]

        async def check_all(e):
            self.inq_picks = set(ids) if e.control.value else set()
            self.fill_inquiries()
            self.page.update()
        rows = [self.cells(ft.Checkbox(value=bool(ids) and self.inq_picks == ids, on_change=check_all), ft.Text(t("col_subject"), size=14),
                           [(w, ft.Text(t("col_" + k), size=14)) for w, k in cells], border=ft.Border(bottom=ft.BorderSide(1, app.LINE)))]
        for n, i in enumerate(shown):
            text = {"from": i.get("name") or i.get("email") or t("none"), "channel": i.get("form", ""), "date": i["date"][:16]}
            rows.append(self.cells(self.inq_box(i["id"]), self.link(subject_of(i), self.later(self.show_inquiry, i["id"]), size=14, bold=True),
                                   [(w, ft.Text(text[k], size=13, color=app.PAGE_INK)) for w, k in cells],
                                   bgcolor=app.STRIPE if n % 2 == 0 else "#ffffff"))
        table = ft.Container(bgcolor="#ffffff", border=ft.Border.all(1, app.LINE), content=ft.Column(rows, spacing=0))
        self.body.controls = [ft.Container(height=1), ft.Text(t("waiting_help", days=mailcheck.KEEP_DAYS) if self.inq_view == inquiries.WAITING
                                                               else t("inq_personal", folder=inquiries.store_path(self.folder)) if app.is_personal_site(self.folder)
                                                               else t("inq_help"), size=12, color=app.QUIET, selectable=True),
                              *([ft.Text(t("forms_start_help"), size=13), ft.Row([self.small_button(t("m_forms"), self.go("forms"))])]
                                if app.is_personal_site(self.folder) and self.forms_wait() else []), ft.Row(views, spacing=14),
                              ft.Row(bar, spacing=10), table if shown else ft.Text(t("no_inquiries"))]

    def inq_box(self, id: str):
        def changed(e):
            (self.inq_picks.add if e.control.value else self.inq_picks.discard)(id)
        return app.ft.Checkbox(value=id in self.inq_picks, on_change=changed)

    async def do_inq_view(self, state: str):
        self.inq_view, self.inq_page, self.inq_picks, self.inq_ask = state, 1, set(), []
        self.say("")
        self.fill_inquiries()
        self.page.update()

    async def do_inq_page(self, n: int):
        self.inq_page = n
        self.fill_inquiries()
        self.page.update()

    async def do_inq_bulk(self, _e=None):
        action, ids = self.inq_bulk.value or "", sorted(self.inq_picks)
        if not action or not ids:
            self.say("", app.t("select_messages" if action else "select_action"))
            return
        await self.do_inq(action, ids)

    async def do_inq(self, action: str, ids: list):
        t = app.t
        if action == "delete" and self.inq_ask != ids:
            self.inq_ask = ids
            self.say(t("inq_delete_ask", n=len(ids)))
            return
        self.inq_ask = []
        fn, args = (inquiries.delete_inquiries, (ids,)) if action == "delete" else (inquiries.set_inquiries, (ids, action))
        ok, n = await self.work(t("p_inq"), fn, self.folder, *args)
        if not ok:
            return
        await self.load_inquiries(fetch=False)
        if not self.error.value:
            self.say(t("inq_deleted" if action == "delete" else "inq_moved", n=n))

    async def show_inquiry(self, id: str):
        """One message: what was written, and where it came from."""
        ft, t = app.ft, app.t
        i = next(x for x in self.inq_items if x["id"] == id)
        self.inq_ask, self.inq_table = [], False
        self.say("")
        self.open_screen("inquiries", subject_of(i), nav=[(t("to_inquiries"), self.back_to_inquiries)])

        def table(pairs):
            return self.white_box([ft.Row([ft.Container(width=150, content=ft.Text(k, size=13, color=app.QUIET)),
                                           ft.Container(expand=True, content=ft.Text(v or t("none"), size=13, selectable=True))],
                                          vertical_alignment=ft.CrossAxisAlignment.START) for k, v in pairs])
        fields = [(n, v if isinstance(v, str) else "、".join(v)) for n, v in i["fields"]]
        mail = "\n".join(f"{k}: {mail_state(v)}" for k, v in i.get("mail", {}).items()) or t("mail_never")
        meta = [(t("meta_form"), i["form"]), (t("meta_page"), unquote(i.get("url", ""))), (t("meta_date"), i["date"]), (t("meta_mail"), mail),
                (t("meta_ip"), i.get("ip", "")), (t("meta_agent"), i.get("agent", ""))]
        if "verified" in i:
            meta.insert(3, (t("meta_check"), t("check_yes", by=i["verified_by"], date=i["verified"][:16]) if i["verified"] else t("check_no")))
        acts = ACTIONS[i["state"]]
        self.set_body(ft.Text(t("inq_fields"), size=14, weight=ft.FontWeight.W_600), table(fields),
                      ft.Text(t("inq_meta"), size=14, weight=ft.FontWeight.W_600), table(meta),
                      ft.Row([self.small_button(t(label), self.later(self.do_inq, a, [id])) for a, label in acts], spacing=8))

    async def back_to_inquiries(self, _e=None):
        self.say("")
        self.open_screen("inquiries", app.t("m_inquiries"), [(app.t("reload"), self.load_inquiries)])
        self.fill_inquiries()
        self.page.update()
