"""The site app: a screen on the operations of `officepress`.

    python -m officepress app [folder]

It is a Flet program that runs in the aiseed office window (`officework.flet.run`), because
Flet's own window cannot edit a document: the body of an article is a `Doc`, with the Markdown
panel. Nothing is done only here. Every button calls a function of `officepress`
(`new_article`, `list_articles`, `set_article_meta`, `save_draft`, `resolve_conflicts`,
`preview`, `publish`, `history`, `setup_key`, `setup_check`, `setup_server`, `setup_clone`,
`set_writer`), so the same work can be done from Python or the command line.

The first part of this module is the screen model: plain functions that decide what the
screen shows (the list filter, the new-article form, the choices for a conflict, the words for
a result). It does not import Flet, so it is tested without a window (`test_site_app.py`).
The second part is the Flet program. `flet` is imported only when the app starts.

The labels are Japanese in one table (`T`): officework.flet has no translation of its own.
"""

from __future__ import annotations

import asyncio
import datetime as _dt
import html
import os
import re
import shutil
import subprocess
import sys
import webbrowser
from dataclasses import dataclass, field

from . import _comments as comments
from . import _sitecontent as content
from . import _siteops as ops
from . import site as _site

SiteError = ops.SiteError

# ---------------------------------------------------------------- the words

T = {
    "title": "サイトの管理",
    "nav_list": "記事の一覧", "nav_history": "履歴", "nav_setup": "最初の準備",
    "writer": "書く人", "no_writer": "(名前が未設定)",
    "new_article": "新しい記事", "open": "開く", "history": "履歴", "publish": "公開",
    "save_draft": "下書きで保存", "reload": "一覧を更新", "preview": "ページを見る",
    "category": "カテゴリー", "all_categories": "すべて", "only_changed": "未保存だけ",
    "col_title": "題名", "col_date": "日付", "col_category": "カテゴリー", "col_state": "状態",
    "mark_draft": "下書き", "mark_scheduled": "予約", "mark_changed": "未保存", "mark_new": "新規", "mark_deleted": "削除",
    "empty_list": "記事がありません。「新しい記事」から書き始めます。",
    "select_first": "先に、一覧から記事を選んでください。",
    # new article
    "new_title": "新しい記事", "f_title": "題名", "f_date": "日付(例: 2026-12-21)",
    "f_categories": "カテゴリー(「,」で区切って入力)", "f_pick": "いまあるカテゴリーから選ぶ",
    "create": "作って書き始める", "cancel": "やめる", "back": "戻る",
    "err_title": "題名を入れてください。",
    "err_date": "日付が読めません。2026-12-21 のように書いてください。",
    # editor
    "f_draft": "下書き", "f_tags": "タグ(「,」で区切って入力)",
    "nav_terms": "分類", "terms_title": "カテゴリーとタグ", "f_new_name": "新しい名前", "rename": "名前を変える",
    "terms_help": "名前を変えると、その名前を持つ記事をすべて書き換えて記録します。使っている名前に変えると、2 つが 1 つになります。",
    "no_terms": "カテゴリーもタグもまだありません。", "term_row": "{kind}: {name}({n} 件)",
    "renamed_ok": "{n} 個のファイルを書き換えました。", "p_rename": "書き換えています…", "editor_hint": "題名・日付・カテゴリー・下書きは、保存のときに記事の先頭に書き込みます。下書きの記事は、公開しても載りません。",
    "unsaved": "本文を直しました。まだ保存していません。",
    "to_list": "一覧へ",
    # preview
    "preview_title": "公開の前に確かめる", "open_browser": "ブラウザーで開く",
    "do_publish": "この内容で公開する", "preview_pages": "作ったページ: {n} 枚",
    "preview_draft": "この記事は下書きなので、公開しても載りません。下書きの印を外すと、ページに出ます。",
    "preview_scheduled": "この記事は予約です。日付が来るまでは、公開しても載りません。ここには、日付になったときの見た目を出しています。",
    "preview_broken": "つながらないリンクが {n} 件あります。",
    "preview_text": "ページの文字(デザインを当てた見た目は、ブラウザーで開くと見られます)",
    # conflict
    "conflict_title": "同じ所が直されています",
    "conflict_help": "別の人が、同じ記事の同じ行を直していました。どちらの文を残すか、場所ごとに選んでください。",
    "ours": "自分の文", "theirs": "サーバーの文", "both": "両方", "continue": "この選択で続ける",
    "place": "{i} か所め", "file_choice": "このファイルは",
    "kind_deleted_by_us": "自分は削除しましたが、サーバーでは直されています。",
    "kind_deleted_by_them": "サーバーでは削除されましたが、自分は直しています。",
    "kind_both_added": "同じ名前の記事を、両方が新しく作りました。",
    "kind_binary": "画像などのファイルです。どちらかを選びます。",
    "choose_all": "すべての場所で、残す文を選んでください。",
    "raw_md": "Markdown のまま見る", "raw_adoc": "AsciiDoc のまま見る", "empty_side": "(空)",
    # history
    "history_title": "履歴", "history_site": "サイト全体", "history_article": "この記事だけ",
    "no_history": "まだ履歴がありません。",
    "compare": "今との違い", "go_back": "この版に戻す", "diff_title": "今の内容との違い",
    "diff_old": "この版", "diff_new": "今", "diff_none": "違いはありません。",
    "reverted_ok": "前の版に戻しました。戻したことも履歴に残ります。", "p_diff": "比べています…", "p_revert": "戻しています…",
    "nav_images": "画像", "images_title": "画像の一覧", "no_images": "画像はまだありません。",
    "used_by": "使っている記事: {names}", "not_used": "どの記事も使っていません。", "used_design": "デザインか設定で使っています。",
    # the trash
    "to_trash": "ごみ箱へ", "nav_trash": "ごみ箱", "trash_title": "ごみ箱", "restore": "下書きに戻す",
    "trash_empty_list": "ごみ箱は空です。", "trash_help": "戻した記事は下書きになります。公開するときは、下書きの印を外します。",
    "trashed_ok": "ごみ箱に移しました。「ごみ箱」の画面から戻せます。サーバーには、次の保存で送ります。",
    "restored_ok": "下書きとして戻しました({path})。",
    "empty_trash": "ごみ箱を空にする", "empty_title": "ごみ箱を空にしますか",
    "empty_ask": "ごみ箱の {n} 件の記事を完全に削除します。アプリからは戻せません。",
    "empty_do": "完全に削除する", "emptied_ok": "{n} 件の記事を削除しました。",
    "p_trash": "ごみ箱に移しています…", "p_restore": "戻しています…", "p_empty": "削除しています…",
    # comments
    "nav_comments": "コメント", "comments_title": "コメントの承認",
    "comments_help": "受け付けたコメントのファイル(JSON)の場所を入れます。このファイルはサイトのフォルダーの外に置きます。"
                     "「承認」したコメントだけが、次の公開でページに載ります。",
    "queue": "受け付けたコメントのファイル", "queue_open": "読み込む", "no_comments": "コメントはありません。",
    "approve": "承認", "unapprove": "保留", "spam": "スパム", "comment_trash": "ごみ箱へ",
    "st_pending": "承認待ち", "st_approved": "承認済み", "st_spam": "スパム", "st_trash": "ごみ箱",
    "st_rejected": "受け付けません", "proposed_approved": "承認待ち(承認の条件に合っています)",
    "proposed_trash": "禁止の語があります", "p_moderate": "記録しています…",
    # name
    "name_title": "書く人の名前", "name_help": "履歴に出る名前です。この PC のこのサイトだけに記録します。サーバーに登録された名前と同じにします(違うと、保存を断られます)。",
    "name_label": "名前", "name_ok": "決める", "err_name": "名前を入れてください。",
    # setup
    "setup_title": "最初の準備",
    "setup_intro": "サーバーとつなぐ準備を、上から順に進めます。済んだ所は、やり直しても安全です。",
    "s_server": "サーバーのアドレス(例: site@example.com:/srv/blog.git)",
    "s_folder": "この PC に写す場所", "s_passphrase": "鍵のパスフレーズ(省略できます)",
    "s1": "1. 自分の鍵を作る", "s1_btn": "鍵を作る",
    "s1_help": "鍵はこの PC の中で作り、秘密の鍵は外に出しません。パスフレーズは、ssh-agent に鍵を登録して使います。",
    "s2": "2. サーバーの管理者に公開鍵を渡す", "s2_copy_key": "公開鍵をコピー",
    "s2_copy_steps": "管理者の手順をコピー",
    "s2_help": "公開鍵は人に見せてかまいません。管理者が 1 回だけ、書く人の名前とメールアドレスといっしょにサーバーに登録します。",
    "s3": "3. 接続を確かめる", "s3_btn": "接続を確かめる",
    "s3_accept": "新しいサーバーの鍵を受け入れる",
    "s4": "4. サーバーにサイトを作る", "s4_btn": "サイトを作る",
    "s5": "5. この PC に写す", "s5_btn": "写す",
    "s6": "6. 書く人の名前を決める", "s6_btn": "名前を決める",
    "s_done": "準備ができました。", "go_list": "記事の一覧へ",
    "ok_mark": "済", "todo_mark": "未", "need_server": "サーバーのアドレスを入れてください。",
    "need_folder": "写す場所を入れてください。",
    "key_made": "鍵を作りました。", "key_found": "この PC の鍵を使います。",
    "server_ok": "サーバーにサイトを作りました。", "server_exists": "サーバーにはもうサイトがあります。",
    "clone_ok": "この PC に写しました。", "clone_exists": "この PC にはもう写してあります。",
    "fingerprint": "サーバーの鍵の指紋",
    "copied": "コピーしました。", "copy_failed": "コピーできませんでした。選んでコピーしてください。",
    # progress
    "p_save": "保存して、サーバーに送っています…", "p_publish": "公開しています…",
    "p_preview": "公開の前のページを作っています…", "p_load": "読み込んでいます…",
    "p_key": "鍵を作っています…", "p_check": "サーバーにつないでいます…",
    "p_server": "サーバーにサイトを作っています…", "p_clone": "この PC に写しています…",
    "p_resolve": "選んだ文で保存しています…", "p_history": "履歴を読んでいます…",
    "p_create": "記事を作っています…", "p_image": "画像を入れています…",
    # pictures
    "add_image": "画像を入れる", "image_pick_title": "入れる画像を選んでください",
    "image_done": "画像を入れました({name})。カーソルがあった段落の後ろに入っています。",
    "image_resized": "大きい画像なので、長い辺を {n} ピクセルに小さくしました。",
    "image_cancel": "画像は選ばれませんでした。",
    "e_prefix": "うまくいきませんでした: ",
    "not_a_site": "このフォルダーは、サイトの写しではありません。最初の準備を進めてください。",
}


def t(key: str, **kw) -> str:
    s = T[key]
    return s.format(**kw) if kw else s


# ---------------------------------------------------------------- the list


def all_categories(articles: list) -> list:
    """The categories used by the articles, in the order they first appear."""
    seen: list = []
    for a in articles:
        for c in a.categories:
            if c not in seen:
                seen.append(c)
    return seen


def filter_articles(articles: list, category: str | None = None, only_changed: bool = False,
                    query: str = "") -> list:
    """The articles to show: those of one category (None or "" shows all), only the ones that
    are not saved yet, and whose title contains `query`."""
    out = []
    q = query.strip().lower()
    for a in articles:
        if category and category not in a.categories:
            continue
        if only_changed and not a.changed:
            continue
        if q and q not in a.title.lower():
            continue
        out.append(a)
    return out


def comment_state(item: dict) -> str:
    """The words for the state of a comment of `review_comments`."""
    if not item["decided"] and item["state"] in ("approved", "trash"):
        return t("proposed_" + item["state"])
    text = t("st_" + item["state"])
    return f"{text}: {item['reason']}" if item["reason"] else text


def state_marks(a) -> str:
    """The marks of one row: draft, not saved (new, edited, deleted)."""
    marks = []
    if a.draft:
        marks.append(t("mark_draft"))
    if getattr(a, "scheduled", False):
        marks.append(t("mark_scheduled"))
    if a.changed:
        marks.append({"new": t("mark_new"), "deleted": t("mark_deleted")}.get(a.state, t("mark_changed")))
    return " ".join(marks)


def date_text(d) -> str:
    return d.strftime("%Y-%m-%d") if d else ""


# ---------------------------------------------------------------- the new-article form


@dataclass
class NewArticle:
    ok: bool = False
    title: str = ""
    categories: list = field(default_factory=list)
    date: _dt.datetime | None = None
    errors: dict = field(default_factory=dict)     # field name -> message


def split_categories(text: str) -> list:
    """Categories typed with "," or "、" between them, without blanks and repeats."""
    out: list = []
    for c in re.split(r"[,、]", text or ""):
        c = " ".join(c.split())
        if c and c not in out:
            out.append(c)
    return out


def validate_new_article(title: str, typed: str = "", picked: list | None = None,
                         date: str = "", today: _dt.date | None = None) -> NewArticle:
    """Checks the new-article form. The categories are the picked ones and the typed ones. An
    empty date is today."""
    r = NewArticle()
    r.title = " ".join((title or "").split())
    if not r.title:
        r.errors["title"] = t("err_title")
    for c in list(picked or []) + split_categories(typed):
        c = " ".join(str(c).split())
        if c and c not in r.categories:
            r.categories.append(c)
    if (date or "").strip():
        r.date = _site._parse_date(date.strip())
        if r.date is None:
            r.errors["date"] = t("err_date")
    else:
        d = today or _dt.date.today()
        r.date = _dt.datetime(d.year, d.month, d.day)
    r.ok = not r.errors
    return r


# ---------------------------------------------------------------- conflicts


def _blocks(merged: str) -> list:
    """The merged text as a list of ("text", lines) and ("hunk", ours, theirs)."""
    out: list = []
    cur = None
    side = None
    plain: list = []
    for line in merged.split("\n"):
        if line.startswith("<<<<<<< ") and cur is None:
            out.append(("text", plain))
            plain = []
            cur, side = ([], []), 0
        elif line.startswith("=======") and cur is not None and side == 0:
            side = 1
        elif line.startswith(">>>>>>> ") and cur is not None:
            out.append(("hunk", cur[0], cur[1]))
            cur = None
        elif cur is not None:
            cur[side].append(line)
        else:
            plain.append(line)
    out.append(("text", plain))
    return out


def compose_conflict(merged: str, picks: list) -> str:
    """The text of a file when each disputed place has a choice: `picks[i]` is "ours",
    "theirs" or "both" for the i-th place. The lines that did not clash stay as merged."""
    lines: list = []
    i = 0
    for b in _blocks(merged):
        if b[0] == "text":
            lines += b[1]
        else:
            p = picks[i]
            i += 1
            lines += b[1] if p == "ours" else b[2] if p == "theirs" else b[1] + b[2]
    return "\n".join(lines)


def conflict_choice(c, picks: list):
    """What `resolve_conflicts` takes for one conflicting file, from the writer's picks.

    Each place of the file has one pick. If all picks are the same, the short form is used
    ("ours", "theirs" or "both"). If they differ, the text is composed here and given as
    {"text": ...}. A file without places (deleted on one side, a picture) has one pick for the
    whole file."""
    if not c.hunks:
        return picks[0]
    if len(picks) != len(c.hunks) or any(p not in ("ours", "theirs", "both") for p in picks):
        raise ValueError("every place needs a choice")
    if len(set(picks)) == 1:
        return picks[0]
    return {"text": compose_conflict(c.merged, picks)}


def conflict_choices(conflicts: list, picks: dict) -> dict:
    """The `choices` argument of `resolve_conflicts`: path -> choice. `picks[path]` is the list
    of the picks of that file; a file with a missing pick raises ValueError."""
    out = {}
    for c in conflicts:
        p = picks.get(c.path)
        if not p or any(x is None for x in p):
            raise ValueError(t("choose_all"))
        out[c.path] = conflict_choice(c, list(p))
    return out


def source_format(path: str) -> str:
    """"md" or "adoc" for a file that is shown as a document in the conflict screen, else ""."""
    low = (path or "").lower()
    return "md" if low.endswith(".md") else "adoc" if low.endswith(".adoc") else ""


def hunk_in_front_matter(merged: str, index: int) -> bool:
    """True if the `index`-th disputed place of a Markdown file lies in its front matter (the
    lines between the two `---` at the top), which is shown as it is written."""
    lines = merged.split("\n")
    if not lines or lines[0].rstrip() != "---":
        return False
    seen = -1
    inside = False
    for line in lines[1:]:
        if line.startswith("<<<<<<< "):
            seen += 1
            inside = True
            if seen == index:
                return True
        elif line.startswith(">>>>>>> "):
            inside = False
        elif not inside and line.rstrip() in ("---", "..."):
            return False
    return False


def rendered_markdown(text: str, fmt: str) -> str:
    """A piece of an article as Markdown, for the Markdown control. A Markdown piece is as it
    is. An AsciiDoc piece goes through the engine (AsciiDoc to docx to Markdown), so that bold,
    links and lists show as they will on the page. If the engine cannot read it, the text is
    returned as it is."""
    if fmt != "adoc" or not text.strip():
        return text
    import tempfile
    d = tempfile.mkdtemp(prefix="ow-conflict-")
    try:
        from officework import Document
        src = os.path.join(d, "a.adoc")
        with open(src, "w", encoding="utf-8", newline="\n") as fh:
            fh.write(text if text.endswith("\n") else text + "\n")
        Document(src).save(os.path.join(d, "a.docx"))
        Document(os.path.join(d, "a.docx")).save(os.path.join(d, "a.md"))
        with open(os.path.join(d, "a.md"), encoding="utf-8") as fh:
            return fh.read().strip("\n")
    except Exception:
        return text
    finally:
        shutil.rmtree(d, ignore_errors=True)


def image_adoc(r: dict) -> str:
    """The piece of AsciiDoc that puts the picture of `add_image` into the open document (the
    document turns it into its own picture block, whatever the article's format is)."""
    return f"image::{r['link']}[{r['alt']}]\n"


def pick_slots(c) -> int:
    """How many choices a conflicting file needs."""
    return len(c.hunks) if c.hunks else 1


def pick_options(c) -> list:
    """The choices that make sense for the file: both is offered for text only."""
    if c.hunks or (not c.binary and c.ours is not None and c.theirs is not None):
        return ["ours", "theirs", "both"]
    return ["ours", "theirs"]


# ---------------------------------------------------------------- results in plain words


def explain_check(c: dict) -> str:
    """What a login test (`setup_check`) means, for the writer."""
    k = c.get("kind", "")
    detail = (c.get("detail") or "").strip()
    return {
        "ok": "サーバーにつながりました。",
        "key_not_registered": "サーバーが、この PC の鍵を受け付けませんでした。サーバーの管理者に、上の公開鍵を登録してもらってください。"
                              "登録が済んだら、もう一度「接続を確かめる」を押します。",
        "writer_not_listed": "この鍵の書く人が、サーバーの書く人の一覧にありません。サーバーの管理者に、上の手順で登録してもらってください。"
                             "登録が済んだら、もう一度「接続を確かめる」を押します。",
        "host_key": "このサーバーには、この PC から初めてつなぎます。サーバーの鍵の指紋を管理者に確かめてから、"
                    "「新しいサーバーの鍵を受け入れる」を押してください。",
        "unreachable": "サーバーにつながりません。アドレスと、ネットワークの接続を確かめてください。",
        "no_git": "サーバーに git が入っていません。サーバーの管理者に、git を入れてもらってください。",
    }.get(k, "つながりませんでした。" + (f" ({detail})" if detail else ""))


def explain_save(r) -> str:
    """One sentence for the result of a save (`SaveResult`)."""
    s = r.status
    if s == "saved":
        if r.pushed:
            return "保存して、サーバーに送りました。"
        return "保存しました。このサイトにはサーバーの設定がないので、この PC だけに記録しています。"
    if s == "nothing":
        return "変わった所がないので、保存しませんでした。"
    if s == "offline":
        return "サーバーにつながりません。この PC には保存しました。つながるときに、もう一度保存すると送れます。"
    if s == "needs_name":
        return "書く人の名前が決まっていません。"
    if s == "refused":
        return "サーバーが、送った変更を断りました。この PC には保存しました。" + (f" {r.error}" if r.error else "")
    if s == "conflict":
        return "同じ所が直されています。どちらの文を残すか選んでください。"
    return "保存できませんでした。" + (f" ({r.error})" if r.error else "")


def explain_publish(r) -> str:
    """One sentence for the result of `publish`."""
    if r.status == "published":
        where = "Cloudflare Pages" if r.target == "cloudflare" else "サーバー"
        s = f"公開しました({where}に記事 {r.articles} 件、ページ {r.pages} 枚)。"
        return s + (f" {r.url}" if r.url else "")
    if r.status == "failed":
        return "サーバーで公開できませんでした。" + (f" ({r.error})" if r.error else "")
    if r.save is not None:
        return explain_save(r.save)
    return r.message or r.error or "公開できませんでした。"


def history_rows(entries: list) -> list:
    """The rows of the history screen: (date, who, message, files)."""
    rows = []
    for e in entries:
        d = e.get("date", "")
        rows.append((d[:16].replace("T", " "), e.get("author", ""), e.get("message", ""),
                     ", ".join(e.get("files", []))))
    return rows


def page_text(html_text: str, limit: int = 4000) -> str:
    """The words of a built page, for a quick look in the window."""
    m = re.search(r"<body[^>]*>(.*)</body>", html_text, re.S | re.I)
    body = m.group(1) if m else html_text
    body = re.sub(r"<(script|style)[^>]*>.*?</\1>", "", body, flags=re.S | re.I)
    body = re.sub(r"</(p|div|h[1-6]|li|tr|section|article|header|footer|nav)>|<br\s*/?>", "\n", body, flags=re.I)
    body = re.sub(r"</(a|span|time|td|th)>", " ", body, flags=re.I)
    body = re.sub(r"<[^>]+>", "", body)
    lines = [" ".join(l.split()) for l in html.unescape(body).split("\n")]
    text = "\n".join(l for l in lines if l)
    return text if len(text) <= limit else text[:limit] + "…"


def is_site_clone(folder: str) -> bool:
    """True if the folder is a copy of a site repository: a git repository with a server set
    and a site settings file (サイト.toml)."""
    f = os.path.abspath(os.path.expanduser(folder or ""))
    if not os.path.isdir(os.path.join(f, ".git")) or _site.settings_path(f) is None:
        return False
    try:
        return ops._origin(f) is not None
    except SiteError:
        return False


def copy_text(text: str) -> bool:
    """Puts `text` on the clipboard with the tool of the system. False if there is none."""
    if sys.platform == "darwin":
        tools = [["pbcopy"]]
    elif sys.platform == "win32":
        tools = [["clip"]]
    else:
        tools = [["wl-copy"], ["xclip", "-selection", "clipboard"], ["xsel", "--clipboard", "--input"]]
    data = text.encode("utf-16-le" if sys.platform == "win32" else "utf-8")
    for cmd in tools:
        if shutil.which(cmd[0]):
            try:
                cp = subprocess.run(cmd, input=data, capture_output=True, timeout=10)
            except (OSError, subprocess.TimeoutExpired):
                continue
            if cp.returncode == 0:
                return True
    return False


def default_folder() -> str:
    return os.path.join(os.path.expanduser("~"), "サイト")


# ---------------------------------------------------------------- the Flet program

ft = None   # the flet module, imported by `run_app`


class SiteApp:
    """The screens. One page; the body is replaced when the screen changes."""

    def __init__(self, page, folder: str | None):
        self.page = page
        self.folder = os.path.abspath(os.path.expanduser(folder)) if folder else None
        self.server = ""
        self.key = None             # the result of setup_key
        self.accepted = False       # the new host key was accepted
        self.check = None
        self.steps_done: dict = {}
        self.msgs = {}
        self.articles: list = []
        self.selected: str | None = None
        self.category = ""
        self.only_changed = False
        self.current: str | None = None    # the article in the editor (path under the folder)
        self.applied: dict = {}            # title/date/categories/draft as written in the file
        self.doc = None
        self.holder = None
        self.fields: dict = {}
        self.dirty = False
        self.pending = None                # what to do after the name or a conflict
        self.conflicts: list = []
        self.preview_out = None
        self.picker = None                 # the file dialog (a FilePicker service)
        self.sides: list = []
        self.queue = ""                    # the file of received comments

    # -- the frame ----------------------------------------------------------

    def start(self):
        p = self.page
        p.title = t("title")
        p.padding = 12
        p.spacing = 6
        self.status = ft.Text("", size=13, visible=False)
        self.error = ft.Text("", size=13, color=ft.Colors.RED_700, selectable=True, visible=False)
        self.body = ft.Column(expand=True, spacing=8, scroll=ft.ScrollMode.AUTO)
        self.nav = ft.Row(spacing=6, wrap=True)
        self.head = ft.Text(t("title"), size=20, weight=ft.FontWeight.W_600)
        self.who = ft.Text("", size=12, color=ft.Colors.GREY_700)
        p.add(ft.Row([self.head, self.who], spacing=16), self.nav, self.status, self.error, self.body)
        if self.folder and is_site_clone(self.folder):
            self.show_list()
        else:
            if self.folder and os.path.isdir(self.folder) and os.listdir(self.folder):
                self.error.value = t("not_a_site")
            self.show_setup()

    def btn(self, label, on_click, icon=None, **kw):
        return ft.Button(content=label, icon=icon, on_click=on_click, **kw)

    def set_body(self, *controls):
        self.body.controls = list(controls)
        self.page.update()

    @staticmethod
    def later(fn, *args):
        """A click handler that runs the coroutine function `fn` with `args`."""
        async def handler(_e=None):
            await fn(*args)
        return handler

    def set_nav(self, items: list):
        self.nav.controls = [self.btn(label, fn) for label, fn in items]

    def say(self, text: str = "", error: str = ""):
        self.status.value = text
        self.error.value = error
        self.status.visible = bool(text)
        self.error.visible = bool(error)
        self.page.update()

    def refresh_who(self):
        name = ""
        if self.folder and is_site_clone(self.folder):
            try:
                name = ops.writer(self.folder)["name"]
            except SiteError:
                name = ""
        self.who.value = f"{t('writer')}: {name or t('no_writer')}  ·  {self.folder or ''}"

    async def work(self, progress: str, fn, *args, **kw):
        """Runs `fn` off the screen's thread with a progress line. Returns (ok, value); an error
        of the operation is shown in plain words."""
        self.say(progress)
        try:
            value = await asyncio.to_thread(fn, *args, **kw)
        except SiteError as e:
            self.say("", t("e_prefix") + str(e))
            return False, None
        except (OSError, ValueError) as e:
            self.say("", t("e_prefix") + str(e))
            return False, None
        self.say("")
        return True, value

    def field(self, label, value="", **kw):
        return ft.TextField(label=label, value=value, dense=True, **kw)

    # -- first setup -------------------------------------------------------------

    def show_setup(self, _e=None):
        self.set_nav([(t("nav_list"), self.go_list)] if self.folder and is_site_clone(self.folder) else [])
        self.head.value = t("setup_title")
        self.refresh_who()
        f = self.fields = {}
        f["server"] = self.field(t("s_server"), self.server, width=520)
        f["folder"] = self.field(t("s_folder"), self.folder_text or self.folder or default_folder(), width=520)
        f["pass"] = self.field(t("s_passphrase"), "", password=True, can_reveal_password=True, width=520)
        self.setup_msg = {i: ft.Text(self.msgs.get(i, ("", None))[0], size=13, selectable=True,
                                     color=self.msgs.get(i, ("", None))[1]) for i in range(1, 7)}
        self.marks = {}
        k = self.key
        cards = [ft.Text(t("setup_intro")), f["server"], f["folder"], f["pass"]]

        def mark(n):
            m = self.marks[n] = ft.Text("", size=13, weight=ft.FontWeight.W_600)
            self.set_mark(n)
            return m

        def card(n, title, body_controls):
            return ft.Card(width=760, content=ft.Container(padding=10, content=ft.Column(
                [ft.Row([mark(n), ft.Text(title, weight=ft.FontWeight.W_600)])] + body_controls, spacing=6)))

        cards.append(card(1, t("s1"), [ft.Text(t("s1_help"), size=12),
                                       ft.Row([self.btn(t("s1_btn"), self.do_key)]), self.setup_msg[1]]))
        pub_box = ft.TextField(value=k["public_key"] if k else "", read_only=True, multiline=True,
                               min_lines=2, max_lines=3, dense=True, width=700,
                               visible=bool(k))
        self.pub_box = pub_box
        self.steps_box = ft.TextField(value=self.instructions or "", read_only=True, multiline=True,
                                      min_lines=6, max_lines=14, dense=True, width=700, text_size=12,
                                      visible=bool(self.instructions))
        cards.append(card(2, t("s2"), [
            ft.Text(t("s2_help"), size=12), pub_box, self.steps_box,
            ft.Row([self.btn(t("s2_copy_key"), self.do_copy_key), self.btn(t("s2_copy_steps"), self.do_copy_steps)]),
            self.setup_msg[2]]))
        self.accept_btn = self.btn(t("s3_accept"), self.do_accept,
                                   visible=bool(self.check and self.check.get("kind") == "host_key"))
        self.finger = ft.Text("", size=12, selectable=True)
        cards.append(card(3, t("s3"), [ft.Row([self.btn(t("s3_btn"), self.do_check), self.accept_btn]),
                                       self.setup_msg[3], self.finger]))
        cards.append(card(4, t("s4"), [ft.Row([self.btn(t("s4_btn"), self.do_server)]), self.setup_msg[4]]))
        cards.append(card(5, t("s5"), [ft.Row([self.btn(t("s5_btn"), self.do_clone)]), self.setup_msg[5]]))
        self.name_field = self.field(t("name_label"), "", width=320)
        cards.append(card(6, t("s6"), [ft.Text(t("name_help"), size=12), self.name_field,
                                       ft.Row([self.btn(t("s6_btn"), self.do_setup_name)]), self.setup_msg[6]]))
        if all(self.steps_done.get(n) for n in (5, 6)):
            cards.append(ft.Row([ft.Text(t("s_done"), weight=ft.FontWeight.W_600),
                                 self.btn(t("go_list"), self.go_list)]))
        self.set_body(*cards)

    instructions = ""
    folder_text = ""
    msgs: dict = {}

    def set_mark(self, n: int):
        done = bool(self.steps_done.get(n))
        m = self.marks[n]
        m.value = t("ok_mark") if done else t("todo_mark")
        m.color = ft.Colors.GREEN_700 if done else ft.Colors.GREY_600

    def step_msg(self, n: int, text: str, color=None, done: bool | None = None):
        """Shows the result of a step under its button, keeps it when the screen is built
        again, and sets the mark."""
        self.msgs[n] = (text, color)
        self.setup_msg[n].value, self.setup_msg[n].color = text, color
        if done is not None:
            self.steps_done[n] = done
        self.set_mark(n)
        self.page.update()

    def keep_fields(self):
        """Keeps what was typed, because the screen is built again after each step."""
        f = self.fields
        if "server" in f:
            self.server = f["server"].value.strip()
            self.folder_text = f["folder"].value.strip()

    def _server(self):
        self.keep_fields()
        v = self.server
        if not v:
            self.say("", t("need_server"))
            return None
        return v

    async def do_key(self, _e=None):
        self.keep_fields()
        passphrase = self.fields["pass"].value
        ok, k = await self.work(t("p_key"), ops.setup_key, None, passphrase or None)
        self.fields["pass"].value = ""      # the passphrase is not kept
        if not ok:
            return
        self.key = k
        self.instructions = ops.admin_instructions(k["public_key"], self.server or None)
        self.msgs[1] = ((t("key_made") if k["created"] else t("key_found")) + "  " + k["fingerprint"], None)
        self.steps_done[1] = True
        self.show_setup()

    async def do_copy_key(self, _e=None):
        if not self.key:
            return
        self.step_msg(2, t("copied") if copy_text(self.key["public_key"]) else t("copy_failed"))

    async def do_copy_steps(self, _e=None):
        if not self.key:
            return
        self.step_msg(2, t("copied") if copy_text(self.instructions) else t("copy_failed"))

    async def do_check(self, _e=None, accept=False):
        server = self._server()
        if not server:
            return
        ok, c = await self.work(t("p_check"), ops.setup_check, server, accept)
        if not ok:
            return
        self.check = c
        self.step_msg(3, explain_check(c), ft.Colors.GREEN_700 if c["ok"] else ft.Colors.RED_700, bool(c["ok"]))
        self.accept_btn.visible = c["kind"] == "host_key"
        self.finger.value = ""
        if c["kind"] == "host_key":
            fp = await asyncio.to_thread(ops.host_fingerprint, server)
            self.finger.value = f"{t('fingerprint')}: {fp}" if fp else ""
        if c["ok"] and accept:
            self.accepted = True
        self.page.update()

    async def do_accept(self, _e=None):
        await self.do_check(accept=True)

    async def do_server(self, _e=None):
        server = self._server()
        if not server:
            return
        ok, r = await self.work(t("p_server"), ops.setup_server, server, None, "main", self.accepted)
        if not ok:
            return
        self.step_msg(4, t("server_ok") if "created" in (r["bare"], r["work"]) else t("server_exists"),
                      None, True)

    async def do_clone(self, _e=None):
        server = self._server()
        folder = self.folder_text
        if not server:
            return
        if not folder:
            self.say("", t("need_folder"))
            return
        ok, r = await self.work(t("p_clone"), ops.setup_clone, server, folder, None)
        if not ok:
            return
        self.folder = r["folder"]
        self.step_msg(5, (t("clone_ok") if r["status"] == "created" else t("clone_exists")) + "  " + r["folder"],
                      None, True)
        me = (self.check or {}).get("writer") or {}
        if me.get("name"):
            # the server's list says who this key is: the records must carry that name and e-mail
            await asyncio.to_thread(ops.set_writer, self.folder, me["name"], me.get("email"))
        self.refresh_who()
        try:
            if ops.writer(self.folder)["name"]:
                self.step_msg(6, "", None, True)
        except SiteError:
            pass
        self.show_setup()

    async def do_setup_name(self, _e=None):
        if not self.folder or not is_site_clone(self.folder):
            self.say("", t("not_a_site"))
            return
        name = self.name_field.value.strip()
        if not name:
            self.say("", t("err_name"))
            return
        ok, _w = await self.work(t("p_load"), ops.set_writer, self.folder, name)
        if ok:
            self.steps_done[6] = True
            self.refresh_who()
            self.show_setup()

    # -- the list -----------------------------------------------------------

    async def go_list(self, _e=None):
        self.show_list()

    def show_list(self, _e=None):
        self.head.value = t("nav_list")
        self.set_nav([(t("new_article"), self.show_new), (t("open"), self.do_open_selected),
                      (t("history"), self.go_history), (t("save_draft"), self.do_save),
                      (t("publish"), self.do_publish_site), (t("to_trash"), self.do_trash_selected),
                      (t("nav_trash"), self.go_trash), (t("nav_terms"), self.go_terms),
                      (t("nav_images"), self.go_images), (t("nav_comments"), self.go_comments), (t("nav_setup"), self.go_setup)])
        self.refresh_who()
        self.fields = {}
        try:
            self.articles = ops.list_articles(self.folder, include_pages=False)
        except SiteError as e:
            self.articles = []
            self.error.value = t("e_prefix") + str(e)
        cats = all_categories(self.articles)
        dd = ft.Dropdown(label=t("category"), width=240, dense=True, value=self.category or "",
                         options=[ft.DropdownOption(key="", text=t("all_categories"))] +
                                 [ft.DropdownOption(key=c, text=c) for c in cats],
                         on_select=self.on_category)
        sw = ft.Checkbox(label=t("only_changed"), value=self.only_changed, on_change=self.on_only_changed)
        self.list_view = ft.ListView(expand=True, spacing=0)
        self.fill_list()
        self.say("")
        self.body.controls = [ft.Row([dd, sw]), ft.Container(content=self.list_view, expand=True,
                              border=ft.Border.all(1, ft.Colors.GREY_400))]
        self.page.update()

    def fill_list(self):
        items = filter_articles(self.articles, self.category or None, self.only_changed)
        tiles = []
        for a in items:
            sub = "  ".join(x for x in (date_text(a.date), ", ".join(a.categories)) if x)
            tiles.append(ft.ListTile(
                title=ft.Text(a.title), subtitle=ft.Text(sub) if sub else None,
                trailing=ft.Text(state_marks(a), size=12, color=ft.Colors.ORANGE_800),
                selected=a.path == self.selected, dense=True,
                on_click=lambda e, p=a.path: self.on_select(p)))
        if not tiles:
            tiles.append(ft.Container(padding=16, content=ft.Text(t("empty_list"))))
        self.list_view.controls = tiles

    def on_select(self, path):
        self.selected = path
        self.fill_list()
        self.page.update()

    def on_category(self, e):
        self.category = e.control.value or ""
        self.fill_list()
        self.page.update()

    def on_only_changed(self, e):
        self.only_changed = bool(e.control.value)
        self.fill_list()
        self.page.update()

    async def go_setup(self, _e=None):
        self.show_setup()

    async def do_open_selected(self, _e=None):
        if not self.selected:
            self.say("", t("select_first"))
            return
        await self.open_article(self.selected)

    # -- comments -------------------------------------------------------------

    async def go_comments(self, _e=None):
        await self.show_comments()

    async def show_comments(self):
        self.head.value = t("comments_title")
        self.set_nav([(t("to_list"), self.go_list)])
        self.say("")
        self.queue_field = self.field(t("queue"), self.queue, width=520)
        items = [ft.Text(t("comments_help"), size=12, color=ft.Colors.GREY_700),
                 ft.Row([self.queue_field, self.btn(t("queue_open"), self.do_open_queue)])]
        if self.queue:
            ok, found = await self.work(t("p_load"), comments.review_comments, self.folder, self.queue)
            if ok:
                items += [self.comment_card(i) for i in found] or [ft.Text(t("no_comments"))]
        self.body.scroll = ft.ScrollMode.AUTO
        self.set_body(*items)

    def comment_card(self, i: dict):
        buttons = [self.btn(t(label), self.later(self.do_moderate, str(i["id"]), state))
                   for label, state in (("approve", "approved"), ("unapprove", "pending"), ("spam", "spam"),
                                        ("comment_trash", "trash"))
                   if not (i["decided"] and i["state"] == state)]
        return ft.Container(padding=8, border=ft.Border.all(1, ft.Colors.GREY_400), content=ft.Column([
            ft.Text(f"{i.get('name', '')}  {i.get('date', '')}  {i.get('article', '')}", size=12,
                    weight=ft.FontWeight.W_600),
            ft.Text(str(i.get("content", "")), selectable=True),
            ft.Text(comment_state(i), size=12, color=ft.Colors.ORANGE_800),
            ft.Row(buttons, wrap=True)], spacing=4))

    async def do_open_queue(self, _e=None):
        self.queue = (self.queue_field.value or "").strip()
        await self.show_comments()

    async def do_moderate(self, comment_id: str, state: str):
        if not await self.ensure_name(lambda: self.do_moderate(comment_id, state)):
            return
        ok, _r = await self.work(t("p_moderate"), comments.moderate_comment, self.folder, self.queue,
                                 comment_id, state)
        if ok:
            await self.show_comments()

    # -- categories and tags --------------------------------------------------

    async def go_terms(self, _e=None):
        self.show_terms()

    def show_terms(self):
        self.head.value = t("terms_title")
        self.set_nav([(t("to_list"), self.go_list)])
        self.say("")
        try:
            terms = content.list_terms(self.folder)
        except SiteError as e:
            self.say("", t("e_prefix") + str(e))
            return
        rows = []
        for kind, key, label in (("category", "categories", t("category")), ("tag", "tags", "タグ")):
            for i in terms[key]:
                box = self.field(t("f_new_name"), "", width=240)
                rows.append(ft.Row([ft.Text(t("term_row", kind=label, name=i["name"], n=i["count"]), width=360),
                                    box, self.btn(t("rename"),
                                                  self.later(self.do_rename_term, kind, i["name"], box))]))
        if not rows:
            rows = [ft.Text(t("no_terms"))]
        self.body.scroll = ft.ScrollMode.AUTO
        self.set_body(ft.Text(t("terms_help"), size=12, color=ft.Colors.GREY_700), *rows)

    async def do_rename_term(self, kind, old, box):
        new = (box.value or "").strip()
        if not new or not await self.ensure_name(lambda: self.do_rename_term(kind, old, box)):
            return
        ok, r = await self.work(t("p_rename"), content.rename_term, self.folder, kind, old, new)
        if not ok:
            return
        self.show_terms()
        self.say(t("renamed_ok", n=len(r["files"])))

    # -- the trash ------------------------------------------------------------

    async def do_trash_selected(self, _e=None):
        if not self.selected:
            self.say("", t("select_first"))
            return
        await self.do_trash(self.selected)

    async def do_trash_current(self, _e=None):
        if self.current and await self.write_article():
            await self.do_trash(self.current)

    async def do_trash(self, path: str):
        if not await self.ensure_name(lambda: self.do_trash(path)):
            return
        ok, r = await self.work(t("p_trash"), content.trash, self.folder, path)
        if not ok:
            return
        self.current = self.selected = None
        self.doc = None
        self.body.scroll = ft.ScrollMode.AUTO
        self.show_list()
        self.say(t("trashed_ok"))

    async def go_trash(self, _e=None):
        self.show_trash()

    def show_trash(self):
        self.head.value = t("trash_title")
        self.set_nav([(t("to_list"), self.go_list), (t("empty_trash"), self.ask_empty)])
        self.say("")
        try:
            items = content.trash_list(self.folder)
        except SiteError as e:
            self.say("", t("e_prefix") + str(e))
            return
        tiles = [ft.ListTile(title=ft.Text(i["title"]), subtitle=ft.Text(i["original"]), dense=True,
                             trailing=self.btn(t("restore"), self.later(self.do_restore, i["path"])))
                 for i in items]
        if not tiles:
            tiles = [ft.Container(padding=16, content=ft.Text(t("trash_empty_list")))]
        self.body.scroll = ft.ScrollMode.AUTO
        self.set_body(ft.Text(t("trash_help"), size=12, color=ft.Colors.GREY_700), *tiles)

    async def do_restore(self, path: str):
        if not await self.ensure_name(lambda: self.do_restore(path)):
            return
        ok, r = await self.work(t("p_restore"), content.restore, self.folder, path)
        if not ok:
            return
        self.show_trash()
        self.say(t("restored_ok", path=r["path"]))

    async def ask_empty(self, _e=None):
        """Emptying removes for good: say how many articles, and wait for the second button."""
        ok, r = await self.work(t("p_load"), content.empty_trash, self.folder)
        if not ok:
            return
        if r["status"] == "nothing":
            self.say(t("trash_empty_list"))
            return
        self.head.value = t("empty_title")
        self.set_nav([(t("cancel"), self.go_trash)])
        self.set_body(ft.Text(t("empty_ask", n=r["articles"])),
                      ft.Row([self.btn(t("empty_do"), self.do_empty), self.btn(t("cancel"), self.go_trash)]))

    async def do_empty(self, _e=None):
        if not await self.ensure_name(self.do_empty):
            return
        ok, r = await self.work(t("p_empty"), content.empty_trash, self.folder, True)
        if not ok:
            return
        self.show_trash()
        self.say(t("emptied_ok", n=r["articles"]))

    # -- a new article --------------------------------------------------------

    async def show_new(self, _e=None):
        self.head.value = t("new_title")
        self.set_nav([(t("cancel"), self.go_list)])
        self.say("")
        cats = all_categories(self.articles or ops.list_articles(self.folder, include_pages=False))
        f = self.fields = {}
        f["title"] = self.field(t("f_title"), "", width=520, autofocus=True)
        f["date"] = self.field(t("f_date"), date_text(_dt.date.today()), width=260)
        f["typed"] = self.field(t("f_categories"), "", width=520)
        self.picked: list = []
        self.picked_row = ft.Row(wrap=True, spacing=4)
        pick = ft.Dropdown(label=t("f_pick"), width=300, dense=True,
                           options=[ft.DropdownOption(key=c, text=c) for c in cats], on_select=self.on_pick)
        self.pick_dd = pick
        self.set_body(f["title"], f["date"], pick if cats else ft.Container(), self.picked_row, f["typed"],
                      ft.Row([self.btn(t("create"), self.do_create), self.btn(t("cancel"), self.go_list)]))

    def on_pick(self, e):
        c = e.control.value
        if c and c not in self.picked:
            self.picked.append(c)
        self.picked_row.controls = [ft.Text(", ".join(self.picked))]
        self.page.update()

    async def do_create(self, _e=None):
        f = self.fields
        r = validate_new_article(f["title"].value, f["typed"].value, self.picked, f["date"].value)
        f["title"].error_text = r.errors.get("title")
        f["date"].error_text = r.errors.get("date")
        self.page.update()
        if not r.ok:
            return
        ok, path = await self.work(t("p_create"), ops.new_article, self.folder, r.title, r.categories, r.date)
        if not ok:
            return
        rel = os.path.relpath(path, self.folder).replace(os.sep, "/")
        await self.open_article(rel)

    # -- the editor -----------------------------------------------------------

    async def open_article(self, rel: str):
        art = next((a for a in ops.list_articles(self.folder, include_pages=True) if a.path == rel), None)
        if art is None:
            self.say("", t("e_prefix") + rel)
            return
        self.current = self.selected = rel
        self.applied = {"title": art.title, "date": date_text(art.date), "categories": ", ".join(art.categories),
                        "tags": ", ".join(art.tags), "draft": art.draft}
        self.dirty = False
        self.head.value = art.title
        self.set_nav([(t("save_draft"), self.do_save_article), (t("add_image"), self.do_add_image),
                      (t("preview"), self.do_preview_article),
                      (t("publish"), self.do_publish_article), (t("history"), self.go_history_article),
                      (t("to_trash"), self.do_trash_current), (t("to_list"), self.back_to_list)])
        self.say("")
        f = self.fields = {}
        f["title"] = self.field(t("f_title"), self.applied["title"], width=360)
        f["date"] = self.field(t("f_date"), self.applied["date"], width=200)
        f["categories"] = self.field(t("f_categories"), self.applied["categories"], width=360)
        f["tags"] = self.field(t("f_tags"), self.applied["tags"], width=360)
        f["draft"] = ft.Switch(label=t("f_draft"), value=art.draft)
        self.hint = ft.Text(t("editor_hint"), size=12, color=ft.Colors.GREY_700)
        self.holder = ft.Container(expand=True, border=ft.Border.all(1, ft.Colors.GREY_400))
        self.make_doc()
        self.body.scroll = None
        self.body.controls = [ft.Row([f["title"], f["date"], f["categories"], f["tags"], f["draft"]], wrap=True),
                              self.hint, self.holder]
        self.page.update()

    def make_doc(self):
        from officework.flet import Doc
        self.doc = Doc(src=os.path.join(self.folder, *self.current.split("/")), ribbon=True, expand=True,
                       history=False, on_change=self.on_doc_change)
        self.holder.content = self.doc

    async def on_doc_change(self, _e=None):
        if not self.dirty:
            self.dirty = True
            self.hint.value = t("unsaved")
            self.page.update()

    async def do_add_image(self, _e=None):
        """Asks for a picture, copies it into the site (`add_image`) and puts it into the
        document, after the block the cursor is in."""
        if self.doc is None or not self.current:
            return
        if self.picker is None:
            self.picker = ft.FilePicker()       # a service is made inside the page's task
        files = await self.picker.pick_files(
            dialog_title=t("image_pick_title"), file_type=ft.FilePickerFileType.CUSTOM,
            allowed_extensions=sorted(ops.IMAGE_TYPES))
        if not files or not files[0].path:
            self.say(t("image_cancel"))
            return
        ok, r = await self.work(t("p_image"), ops.add_image, self.folder, self.current, files[0].path,
                                None, ops.IMAGE_MAX_SIDE, False)
        if not ok:
            return
        try:
            await self.doc.insert_at_cursor(image_adoc(r))
        except Exception as e:  # the window reports its own failures
            self.say("", t("e_prefix") + str(e))
            return
        # The document does not draw a picture put in this way until it reads the file again,
        # so the article is written (the same write as a save, nothing is sent) and opened again.
        if not await self.write_article():
            return
        self.make_doc()
        self.page.update()
        note = t("image_resized", n=ops.IMAGE_MAX_SIDE) if r["resized"] else ""
        self.say(" ".join(x for x in (t("image_done", name=os.path.basename(r["path"])), note) if x))

    async def back_to_list(self, _e=None):
        # what was typed is written into the file (not sent to the server) before the editor goes
        if self.doc is not None and not await self.write_article():
            return
        self.body.scroll = ft.ScrollMode.AUTO
        self.current = None
        self.doc = None
        self.show_list()

    def changed_meta(self) -> dict:
        """The fields of the form that differ from what is in the file."""
        f, a = self.fields, self.applied
        out = {}
        if f["title"].value.strip() != a["title"]:
            out["title"] = f["title"].value
        if f["date"].value.strip() != a["date"]:
            out["date"] = f["date"].value.strip()
        if split_categories(f["categories"].value) != split_categories(a["categories"]):
            out["categories"] = split_categories(f["categories"].value)
        if split_categories(f["tags"].value) != split_categories(a.get("tags", "")):
            out["tags"] = split_categories(f["tags"].value)
        if bool(f["draft"].value) != bool(a["draft"]):
            out["draft"] = bool(f["draft"].value)
        return out

    async def write_article(self) -> bool:
        """Writes the body (the document) and then the fields of the form into the file."""
        if self.doc is not None and self.current:
            try:
                await self.doc.save()
            except Exception as e:  # the window reports its own failures
                self.say("", t("e_prefix") + str(e))
                return False
            self.dirty = False
            self.hint.value = t("editor_hint")
        meta = self.changed_meta()
        if meta:
            if "date" in meta and _site._parse_date(meta["date"]) is None:
                self.fields["date"].error_text = t("err_date")
                self.say("", t("err_date"))
                return False
            if "title" in meta and not " ".join(meta["title"].split()):
                self.fields["title"].error_text = t("err_title")
                self.say("", t("err_title"))
                return False
            ok, art = await self.work(t("p_save"), ops.set_article_meta, self.folder, self.current, **meta)
            if not ok:
                return False
            for k in ("title", "date", "categories", "tags", "draft"):
                self.fields[k].error_text = None
            self.applied = {"title": art.title, "date": date_text(art.date),
                            "categories": ", ".join(art.categories), "tags": ", ".join(art.tags),
                            "draft": art.draft}
            self.head.value = art.title
            self.make_doc()          # the document held the old front matter: read the file again
            self.page.update()
        return True

    async def ensure_name(self, then) -> bool:
        """The save needs the writer's name. Ask for it once, then do `then`."""
        try:
            if ops.writer(self.folder)["name"]:
                return True
        except SiteError:
            pass
        self.pending = then
        self.show_name()
        return False

    def show_name(self):
        self.head.value = t("name_title")
        self.set_nav([(t("cancel"), self.after_cancel)])
        self.name_field = self.field(t("name_label"), "", width=320, autofocus=True)
        self.set_body(ft.Text(t("name_help")), self.name_field,
                      ft.Row([self.btn(t("name_ok"), self.do_name)]))

    async def after_cancel(self, _e=None):
        self.pending = None
        if self.current:
            await self.open_article(self.current)
        else:
            self.show_list()

    async def do_name(self, _e=None):
        name = self.name_field.value.strip()
        if not name:
            self.say("", t("err_name"))
            return
        ok, _w = await self.work(t("p_load"), ops.set_writer, self.folder, name)
        if not ok:
            return
        then, self.pending = self.pending, None
        if self.current:
            await self.open_article(self.current)
        else:
            self.show_list()
        if then:
            await then()

    async def do_save_article(self, _e=None):
        if not await self.ensure_name(self.do_save_article):
            return
        if not await self.write_article():
            return
        await self.save_and_report(self.current)

    async def do_save(self, _e=None):
        """The save button of the list."""
        if not await self.ensure_name(self.do_save):
            return
        await self.save_and_report(None)

    async def save_and_report(self, stay):
        ok, r = await self.work(t("p_save"), ops.save_draft, self.folder)
        if not ok:
            return
        if r.status == "conflict":
            self.pending = ("save", stay)
            self.show_conflicts(r.conflicts)
            return
        self.say(explain_save(r), "" if r.status in ("saved", "nothing") else explain_save(r))
        if not stay:
            self.show_list()
            self.say(explain_save(r), "" if r.status in ("saved", "nothing") else explain_save(r))

    # -- preview and publish --------------------------------------------------

    async def do_preview_article(self, _e=None):
        if not await self.write_article():
            return
        await self.show_preview(self.current, publish_after=False)

    async def do_publish_article(self, _e=None):
        if not await self.ensure_name(self.do_publish_article):
            return
        if not await self.write_article():
            return
        await self.show_preview(self.current, publish_after=True)

    async def do_publish_site(self, _e=None):
        if not await self.ensure_name(self.do_publish_site):
            return
        await self.show_preview(None, publish_after=True)

    async def show_preview(self, rel: str | None, publish_after: bool):
        self.clear_preview()
        ok, r = await self.work(t("p_preview"), ops.preview, self.folder, rel)
        if not ok:
            return
        self.preview_out = r["out"]
        self.head.value = t("preview_title")
        back = self.open_article_cb(rel) if rel else self.go_list
        self.set_nav([(t("back"), back)])
        text = ""
        if r["page"] and os.path.isfile(r["page"]):
            with open(r["page"], encoding="utf-8", errors="replace") as fh:
                text = page_text(fh.read())
        items = [ft.Text(t("preview_pages", n=len(r["built"])))]
        if r["draft"]:
            items.append(ft.Text(t("preview_draft"), color=ft.Colors.ORANGE_800))
        if r.get("scheduled"):
            items.append(ft.Text(t("preview_scheduled"), color=ft.Colors.ORANGE_800))
        if r["broken_links"]:
            items.append(ft.Text(t("preview_broken", n=len(r["broken_links"])), color=ft.Colors.ORANGE_800))
        for w in r["warnings"][:5]:
            items.append(ft.Text(w, size=12, color=ft.Colors.ORANGE_800))
        row = []
        if r["page"]:
            row.append(self.btn(t("open_browser"), lambda e, p=r["page"]: self.open_browser(p)))
        if publish_after:
            row.append(self.btn(t("do_publish"), self.later(self.do_publish_now, rel)))
        items.append(ft.Row(row))
        items.append(ft.Text(t("preview_text"), size=12, color=ft.Colors.GREY_700))
        items.append(ft.Container(padding=10, width=760, border=ft.Border.all(1, ft.Colors.GREY_400),
                                  content=ft.Text(text, selectable=True)))
        self.body.scroll = ft.ScrollMode.AUTO
        self.set_body(*items)

    def open_article_cb(self, rel):
        async def go(_e=None):
            self.body.scroll = ft.ScrollMode.AUTO
            await self.open_article(rel)
        return go

    def open_browser(self, path: str):
        webbrowser.open("file://" + path)

    def clear_preview(self):
        if self.preview_out:
            shutil.rmtree(self.preview_out, ignore_errors=True)
            self.preview_out = None

    async def do_publish_now(self, rel):
        ok, r = await self.work(t("p_publish"), ops.publish, self.folder)
        if not ok:
            return
        if r.status == "conflict" and r.save:
            self.pending = ("publish", rel)
            self.show_conflicts(r.save.conflicts)
            return
        self.clear_preview()
        if r.status == "needs_name":
            self.pending = lambda: self.do_publish_now(rel)
            self.show_name()
            return
        good = r.status == "published"
        self.show_list()
        self.say(explain_publish(r) if good else "", "" if good else explain_publish(r))

    # -- a conflict ------------------------------------------------------------

    def show_conflicts(self, conflicts: list):
        self.conflicts = conflicts
        self.picks = {c.path: [None] * pick_slots(c) for c in conflicts}
        self.head.value = t("conflict_title")
        self.set_nav([(t("cancel"), self.after_conflict_cancel)])
        self.say("")
        items = [ft.Text(t("conflict_help"))]
        for c in conflicts:
            items.append(ft.Text(c.path, weight=ft.FontWeight.W_600))
            fmt = source_format(c.path) if not c.binary else ""
            self.sides: list = []              # (rendered, raw) controls of this file
            if fmt:
                items.append(ft.Checkbox(label=t("raw_" + fmt), value=False,
                                         on_change=self.on_raw(self.sides)))
            if c.hunks:
                for i, h in enumerate(c.hunks):
                    shown = fmt and not (fmt == "md" and hunk_in_front_matter(c.merged, i))
                    items.append(self.hunk_card(c, i, h["ours"], h["theirs"], t("place", i=i + 1),
                                                fmt if shown else ""))
            else:
                note = t("kind_binary") if c.binary else t("kind_" + c.kind) if ("kind_" + c.kind) in T else ""
                items.append(self.hunk_card(c, 0, c.ours or "", c.theirs or "", note, fmt))
        items.append(ft.Row([self.btn(t("continue"), self.do_resolve)]))
        self.body.scroll = ft.ScrollMode.AUTO
        self.set_body(*items)

    def on_raw(self, sides: list):
        """The check box that shows the pieces of a file as they are written (or rendered)."""
        def changed(e):
            raw = bool(e.control.value)
            for rendered, plain in sides:
                rendered.visible, plain.visible = not raw, raw
            self.page.update()
        return changed

    def hunk_card(self, c, index, ours: str, theirs: str, caption: str, fmt: str = ""):
        """One disputed place: both sides side by side, the radio buttons under them. With `fmt`
        ("md" or "adoc") each side is shown as it will look on the page (the written form is one
        check box away); without it the text is shown as it is."""
        def box(label, text):
            plain = ft.Text(text if text else t("empty_side"), selectable=True, visible=not (fmt and text))
            body = [ft.Text(label, size=12, weight=ft.FontWeight.W_600), plain]
            if fmt and text:
                md = ft.Markdown(rendered_markdown(text, fmt), selectable=True,
                                 extension_set=ft.MarkdownExtensionSet.GITHUB_WEB)
                body.insert(1, md)
                self.sides.append((md, plain))
            return ft.Container(expand=True, padding=8, border=ft.Border.all(1, ft.Colors.GREY_400),
                                content=ft.Column(body, spacing=2))

        def chosen(e, path=c.path, i=index):
            self.picks[path][i] = e.control.value

        radios = [ft.Radio(value=o, label=t(o)) for o in pick_options(c)]
        return ft.Column([ft.Text(caption, size=12) if caption else ft.Container(),
                          ft.Row([box(t("ours"), ours), box(t("theirs"), theirs)], spacing=8),
                          ft.RadioGroup(content=ft.Row(radios), on_change=chosen)], spacing=4)

    async def do_resolve(self, _e=None):
        try:
            choices = conflict_choices(self.conflicts, self.picks)
        except ValueError as e:
            self.say("", str(e))
            return
        ok, r = await self.work(t("p_resolve"), ops.resolve_conflicts, self.folder, choices)
        if not ok:
            return
        if r.status == "conflict":
            self.show_conflicts(r.conflicts)
            return
        then, self.pending = self.pending, None
        if r.status not in ("saved", "nothing"):
            self.show_list()
            self.say("", explain_save(r))
            return
        if then and then[0] == "publish":
            await self.do_publish_now(then[1])
            return
        stay = then[1] if then else None
        if stay:
            await self.open_article(stay)
        else:
            self.show_list()
        self.say(explain_save(r))

    async def after_conflict_cancel(self, _e=None):
        self.pending = None
        if self.current:
            await self.open_article(self.current)
        else:
            self.show_list()

    # -- history ----------------------------------------------------------------

    async def go_history(self, _e=None):
        await self.show_history(self.selected if self.selected else None, whole=True)

    async def go_history_article(self, _e=None):
        if self.doc is not None and not await self.write_article():
            return
        await self.show_history(self.current, whole=False)

    async def show_history(self, path: str | None, whole: bool):
        ok, entries = await self.work(t("p_history"), ops.history, self.folder, None if whole else path)
        if not ok:
            return
        self.head.value = t("history_title")
        nav = [(t("history_site"), self.later(self.show_history, path, True))]
        if path:
            nav.append((t("history_article"), self.later(self.show_history, path, False)))
        nav.append((t("back"), self.back_from_history))
        self.set_nav(nav)
        rows = history_rows(entries)
        tiles = [ft.ListTile(title=ft.Text(m or "(説明なし)"), subtitle=ft.Text(f"{d}  {who}"),
                             trailing=ft.Text(files, size=11, color=ft.Colors.GREY_700), dense=True)
                 for d, who, m, files in rows]
        if path and not whole:          # one article: each version can be compared and taken back
            tiles = [ft.Column([tile, ft.Row([
                self.btn(t("compare"), self.later(self.show_diff, path, e["commit"])),
                self.btn(t("go_back"), self.later(self.do_revert, path, e["commit"]))])], spacing=0)
                for tile, e in zip(tiles, entries)]
        if not tiles:
            tiles = [ft.Container(padding=16, content=ft.Text(t("no_history")))]
        self.body.scroll = None
        self.body.controls = [ft.Container(expand=True, border=ft.Border.all(1, ft.Colors.GREY_400),
                                           content=ft.ListView(controls=tiles, expand=True, spacing=0))]
        self.page.update()

    async def show_diff(self, path: str, commit: str):
        ok, r = await self.work(t("p_diff"), content.diff, self.folder, path, commit)
        if not ok:
            return
        self.head.value = t("diff_title")
        self.set_nav([(t("back"), self.later(self.show_history, path, False))])

        def box(label, text):
            return ft.Container(expand=True, padding=8, border=ft.Border.all(1, ft.Colors.GREY_400),
                                content=ft.Column([ft.Text(label, size=12, weight=ft.FontWeight.W_600),
                                                   ft.Text(text or t("empty_side"), selectable=True)], spacing=2))

        items = [ft.Row([box(t("diff_old"), p["old"]), box(t("diff_new"), p["new"])], spacing=8)
                 for p in r["parts"] if p["kind"] != "same"]
        self.body.scroll = ft.ScrollMode.AUTO
        self.set_body(*(items or [ft.Text(t("diff_none"))]))

    async def do_revert(self, path: str, commit: str):
        if not await self.ensure_name(lambda: self.do_revert(path, commit)):
            return
        ok, r = await self.work(t("p_revert"), content.restore_version, self.folder, path, commit)
        if not ok:
            return
        self.body.scroll = ft.ScrollMode.AUTO
        if self.current:
            await self.open_article(self.current)
        else:
            self.show_list()
        self.say(t("reverted_ok"))

    # -- pictures ---------------------------------------------------------------

    async def go_images(self, _e=None):
        ok, items = await self.work(t("p_load"), content.list_images, self.folder)
        if not ok:
            return
        self.head.value = t("images_title")
        self.set_nav([(t("to_list"), self.go_list)])
        tiles = []
        for i in items:
            use = t("used_by", names=", ".join(i["used_by"])) if i["used_by"] else \
                t("used_design") if i["in_design"] else t("not_used")
            tiles.append(ft.ListTile(title=ft.Text(i["path"]), subtitle=ft.Text(use), dense=True))
        self.body.scroll = ft.ScrollMode.AUTO
        self.set_body(*(tiles or [ft.Text(t("no_images"))]))

    async def back_from_history(self, _e=None):
        self.body.scroll = ft.ScrollMode.AUTO
        if self.current:
            await self.open_article(self.current)
        else:
            self.show_list()


def run_app(folder: str | None = None):
    """Starts the app in the aiseed office window."""
    global ft
    import flet as _ft
    ft = _ft
    from officework import flet as ow

    def main(page):
        SiteApp(page, folder).start()

    ow.run(main)


def main(argv: list | None = None) -> int:
    argv = list(sys.argv[1:] if argv is None else argv)
    if argv and argv[0] in ("-h", "--help"):
        print("usage: python -m officepress app [folder]\n\n"
              "The site app, in the aiseed office window. Without a folder, the app starts at the\n"
              "first setup (the current folder is used if it is a copy of a site).")
        return 0
    folder = argv[0] if argv else (os.getcwd() if is_site_clone(os.getcwd()) else None)
    run_app(folder)
    return 0


if __name__ == "__main__":
    sys.exit(main())
