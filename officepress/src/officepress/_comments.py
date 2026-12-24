"""Comments of readers: the checks WordPress makes, the files of approved comments, moderation.

The program that receives comments from the web is not part of this module. It (or a person)
gives the comments as a queue file: a JSON list of objects with `id`, `article` (the page, under
the site folder), `name`, `email`, `url`, `content`, `date` ("2026-12-24 10:00:00") and, if
there is one, `parent` (the id of the comment it answers), `ip`, `agent` and `status`
("pending", "approved", "spam", "trash"). The queue holds e-mail and IP addresses, so it stays
outside the site folder. An approved comment becomes one file under `コメント/<page>/`, without
those two, and the build shows it under its page.
"""

from __future__ import annotations

import json
import os
import posixpath
import re

from . import _sitecontent as content
from . import _siteops as ops
from . import site as _site

SiteError = ops.SiteError

STATES = ("pending", "approved", "spam", "trash")
# WordPress: wp_get_comment_fields_max_lengths, in bytes
_LIMITS = (("name", 245, "comment_author_column_length"), ("email", 100, "comment_author_email_column_length"),
           ("url", 200, "comment_author_url_column_length"), ("content", 65525, "comment_content_column_length"))
_EMAIL = re.compile(r"^[^\s@<>\"]+@[^\s@<>\"]+\.[^\s@<>\"]+$")

REASONS = {
    "comment_reply_to_unapproved_comment": "返信の先のコメントが無いか、承認していません",
    "comment_id_not_found": "記事がありません",
    "comment_closed": "この記事はコメントを受け付けていません",
    "comment_on_trash": "記事はごみ箱にあります",
    "comment_on_draft": "記事は公開されていません",
    "require_name_email": "名前とメールアドレスが必要です",
    "require_valid_email": "メールアドレスの形が違います",
    "require_valid_comment": "本文がありません",
    "comment_author_column_length": "名前が長すぎます",
    "comment_author_email_column_length": "メールアドレスが長すぎます",
    "comment_author_url_column_length": "URL が長すぎます",
    "comment_content_column_length": "本文が長すぎます",
    "comment_duplicate": "同じコメントがもうあります",
    "comment_flood": "短い間に続けて送られました",
}


# ---------------------------------------------------------------- the page and its comments


def _page(folder: str, article: str) -> tuple:
    """(path of the page or "", "trash" or ""): `article` may be a former name of the page."""
    rel = str(article or "").replace(os.sep, "/")
    pages = content._pages(folder)
    if rel in pages:
        return rel, ""
    moved = _site._former_names(folder)[0].get(rel, "")
    if moved in pages:
        return moved, ""
    if moved.startswith(content.TRASH_DIR + "/") or os.path.isfile(content._abs(folder, f"{content.TRASH_DIR}/{rel}")):
        return "", "trash"
    return "", ""


def _comments_open(folder: str, rel: str, settings, now) -> tuple:
    """(published, open) of a page."""
    with open(content._abs(folder, rel), "rb") as f:
        text = f.read().decode("utf-8", "replace")
    suffix = posixpath.splitext(rel)[1].lower()
    if suffix == ".html":
        head = _site._HeadReader()
        head.feed(text)
        meta = head.meta
    else:
        meta = _site._front_matter(text)[0] if suffix == ".md" else _site._adoc_attributes(text)
    info = ops._read_info(folder, rel)
    today = _site.site_now(settings, now)
    published = not info.draft and not _site.is_scheduled(info.date, today)
    mark = str(_site._meta_value(meta, "comments", "コメント") or "").strip().lower()
    if not mark:
        # WordPress: a fixed page is closed, an article follows the setting
        mark = settings.comment_default.strip().lower() if info.date else "closed"
    is_open = mark not in ("closed", "false", "no", "off", "閉じる")
    if is_open and info.date and settings.close_days > 0 and (today - info.date).days > settings.close_days:
        is_open = False
    return published, is_open


def read_comments(folder: str, page: str) -> list:
    """The approved comments of a page, the oldest first: {"id", "name", "date", "url",
    "reply_to", "content", "file"}."""
    d = content._comment_dir(page)
    full = content._abs(folder, d)
    if not os.path.isdir(full):
        return []
    out = []
    for n in sorted(os.listdir(full)):
        path = os.path.join(full, n)
        if not n.endswith(".md") or not os.path.isfile(path):
            continue
        with open(path, "rb") as f:
            meta, body = _site._front_matter(f.read().decode("utf-8", "replace"))
        out.append({"id": n[:-3], "name": str(meta.get("name", "")), "date": str(meta.get("date", "")),
                    "url": str(meta.get("url", "")), "reply_to": str(meta.get("reply-to", "")),
                    "content": body.replace("\r\n", "\n").strip("\n"), "file": f"{d}/{n}"})
    return sorted(out, key=lambda c: (str(_site._parse_date(c["date"]) or ""), c["id"]))


# ---------------------------------------------------------------- the checks


def _text(sub: dict, key: str) -> str:
    return str(sub.get(key) or "").strip()


def _when(sub: dict):
    return _site._parse_date(sub.get("date") or "")


def _same_text(a: str, b: str) -> bool:
    return a.replace("\r\n", "\n").strip() == b.replace("\r\n", "\n").strip()


def check_submission(folder: str, sub: dict, queue: list | None = None, manager: bool = False, now=None) -> str:
    """The checks of WordPress's wp_handle_comment_submission and wp_allow_comment, in order.
    `queue` holds the comments received before. Returns "" or WordPress's code of the refusal
    (`REASONS` has the words). `manager`: the sender may moderate (no flood check)."""
    f = ops._site_folder(folder)
    s = _site.load_settings(f)
    queue = [q for q in (queue or []) if q is not sub]
    page, where = _page(f, sub.get("article"))
    parent = _text(sub, "parent")
    if parent:
        approved = {c["id"] for c in read_comments(f, page)} if page else set()
        approved |= {str(q.get("id")) for q in queue if q.get("status") == "approved"
                     and _page(f, q.get("article"))[0] == page}
        if parent not in approved:
            return "comment_reply_to_unapproved_comment"
    if not page:
        return "comment_on_trash" if where == "trash" else "comment_id_not_found"
    published, is_open = _comments_open(f, page, s, now)
    if not is_open:
        return "comment_closed"
    if not published:
        return "comment_on_draft"
    name, email, body = _text(sub, "name"), _text(sub, "email"), _text(sub, "content")
    if s.require_name_email:
        if not name or not email:
            return "require_name_email"
        if not _EMAIL.match(email):
            return "require_valid_email"
    if not body:
        return "require_valid_comment"
    for key, limit, code in _LIMITS:
        if len(_text(sub, key).encode("utf-8")) > limit:
            return code
    mine = sub.get("id")
    kept = [q for q in queue if q.get("status") != "trash" and (mine is None or q.get("id") != mine)]
    for q in kept:
        if (_page(f, q.get("article"))[0] == page and _text(q, "parent") == parent and _text(q, "name") == name
                and (not email or _text(q, "email") == email) and _same_text(_text(q, "content"), body)):
            return "comment_duplicate"
    known = {q.get("file") for q in queue}
    for c in read_comments(f, page):
        if c["file"] not in known and c["reply_to"] == parent and c["name"] == name and _same_text(c["content"], body):
            return "comment_duplicate"
    when = _when(sub)
    if not manager and when is not None:
        ip = _text(sub, "ip")
        for q in queue:
            before = _when(q)
            if before is None or before > when or (mine is not None and q.get("id") == mine):
                continue
            if ((ip and _text(q, "ip") == ip) or (email and _text(q, "email") == email)) \
                    and (when - before).total_seconds() < 15:
                return "comment_flood"
    return ""


def _words(text: str) -> list:
    return [w.strip() for w in text if w.strip()]


def judge(folder: str, sub: dict, queue: list | None = None, manager: bool = False) -> str:
    """The first state of an accepted comment (WordPress: check_comment and the disallowed
    list): "approved", "pending" or "trash"."""
    s = _site.load_settings(ops._site_folder(folder))
    if manager:
        return "approved"
    fields = [_text(sub, k) for k in ("name", "email", "url", "content", "ip", "agent")]
    fields.append(re.sub(r"<[^>]*>", "", _text(sub, "content")))
    haystack = "\n".join(fields).casefold()
    if any(w.casefold() in haystack for w in _words(s.disallowed_words)):
        return "trash"
    if s.moderate_all:
        return "pending"
    body = _text(sub, "content")
    # a written link, or an address that the page shows as a link
    links = len(re.findall(r"<a\s[^>]*href", body, re.I))
    links += len(re.findall(r"https?://", re.sub(r"<a\s[^>]*>.*?</a>", "", body, flags=re.I | re.S)))
    if s.max_links and links >= s.max_links:
        return "pending"
    if any(w.casefold() in haystack for w in _words(s.moderation_words)):
        return "pending"
    if s.previously_approved:
        name, email = _text(sub, "name"), _text(sub, "email")
        if not (name and email and any(
                q is not sub and q.get("status") == "approved" and _text(q, "name") == name
                and _text(q, "email") == email for q in queue or [])):
            return "pending"
    return "approved"


# ---------------------------------------------------------------- the queue


def _queue_path(folder: str, queue: str) -> str:
    p = os.path.realpath(os.path.expanduser(queue))
    if p.startswith(os.path.realpath(folder) + os.sep):
        raise SiteError("受け付けたコメントのファイルは、サイトのフォルダーの外に置きます"
                        "(メールアドレスと IP アドレスが入っているためです)")
    return p


def _load(path: str) -> list:
    try:
        with open(path, encoding="utf-8-sig") as f:
            data = json.load(f)
    except (OSError, ValueError) as e:
        raise SiteError(f"the file of comments cannot be read: {e}")
    if not isinstance(data, list) or not all(isinstance(q, dict) and q.get("id") not in (None, "") for q in data):
        raise SiteError("the file of comments must be a list of objects, each with an id")
    if len({str(q["id"]) for q in data}) != len(data):
        raise SiteError("two comments of the file have the same id")
    return data


def _save(path: str, queue: list):
    tmp = path + ".tmp"
    with open(tmp, "w", encoding="utf-8", newline="\n") as f:
        json.dump(queue, f, ensure_ascii=False, indent=2)
        f.write("\n")
    os.replace(tmp, path)


def review_comments(folder: str, queue: str, now=None) -> list:
    """The comments of the queue file, the oldest first, for a person to decide. Each is the
    object of the file with `state` (its `status`, or what the checks say: "pending",
    "approved" as a proposal, "trash" or "rejected"), `decided` (a person has chosen) and
    `reason` (why it is rejected). Nothing is written."""
    f = ops._site_folder(folder)
    items = sorted(_load(_queue_path(f, queue)), key=lambda q: (str(_when(q) or ""), str(q["id"])))
    out, before = [], []
    for q in items:
        if q.get("status") in STATES:
            out.append(dict(q, state=q["status"], decided=True, reason=""))
            before.append(q)
            continue
        code = check_submission(f, q, before, now=now)
        state = "rejected" if code else judge(f, q, items)
        out.append(dict(q, state=state, decided=False, reason=REASONS.get(code, "")))
        if not code:
            before.append(q)
    return out


def moderate_comment(folder: str, queue: str, comment_id: str, state: str) -> dict:
    """A person's decision on one comment of the queue: "approved" writes its file and records
    it; "pending", "spam" and "trash" remove the file if there is one. The queue file keeps the
    decision. Returns `status` ("done" | "nothing" | "needs_name"), `state`, `file`, `commit`."""
    f = ops._site_folder(folder)
    if state not in STATES:
        raise SiteError("the state is approved, pending, spam or trash")
    path = _queue_path(f, queue)
    items = _load(path)
    q = next((x for x in items if str(x["id"]) == str(comment_id)), None)
    if q is None:
        raise SiteError(f"no comment {comment_id} in the file")
    old = str(q.get("file") or "")
    have = bool(old) and old.startswith(content.COMMENT_DIR + "/") and ".." not in old.split("/") \
        and os.path.isfile(content._abs(f, old))
    res = {"status": "done", "state": state, "file": "", "commit": ""}
    if q.get("status") == state and (state != "approved" or have):
        res.update(status="nothing", file=old if have else "")
        return res
    if content._needs_name(f):
        res["status"] = "needs_name"
        return res
    if state == "approved":
        if not have:
            res["file"], res["commit"] = _write_comment(f, q, items)
            q["file"] = res["file"]
        else:
            res["file"] = old
    elif have:
        os.remove(content._abs(f, old))
        content._drop_empty(f, posixpath.dirname(old))
        res["commit"] = content._record(f, [(old, None)], f"コメントの承認を取り消す: {posixpath.basename(old)}")
        q.pop("file", None)
    q["status"] = state
    _save(path, items)
    return res


def _write_comment(f: str, q: dict, items: list) -> tuple:
    page, _where = _page(f, q.get("article"))
    if not page:
        raise SiteError(f"記事がありません: {q.get('article')}")
    if not _text(q, "content"):
        raise SiteError(REASONS["require_valid_comment"])
    reply = _text(q, "parent")
    if reply:
        parent = next((x for x in items if str(x["id"]) == reply), None)
        if parent is not None and parent is not q:
            if parent.get("status") != "approved" or not parent.get("file"):
                raise SiteError("先に、返信の先のコメントを承認してください")
            reply = posixpath.basename(str(parent["file"]))[:-3]
        if reply not in {c["id"] for c in read_comments(f, page)}:
            raise SiteError(REASONS["comment_reply_to_unapproved_comment"])
    when = _when(q) or _site.site_now(_site.load_settings(f))
    d = content._comment_dir(page)
    full = content._abs(f, d)
    os.makedirs(full, exist_ok=True)
    taken = {n.rsplit("-", 1)[-1] for n in os.listdir(full)}
    n = 1
    while f"{n}.md" in taken:
        n += 1
    rel = f"{d}/{when:%Y%m%d-%H%M%S}-{n}.md"
    lines = ["---", f"name: {ops._fm_text(_text(q, 'name'))}", f"date: {when:%Y-%m-%d %H:%M:%S}"]
    if re.match(r"https?://\S+$", _text(q, "url")):
        lines.append(f"url: {ops._fm_text(_text(q, 'url'))}")
    if reply:
        lines.append(f"reply-to: {ops._fm_text(reply)}")
    body = _text(q, "content").replace("\r\n", "\n")
    with open(content._abs(f, rel), "x", encoding="utf-8", newline="\n") as fh:
        fh.write("\n".join(lines + ["---", "", body, ""]))
    return rel, content._commit_files(f, [rel], f"コメントを承認する: {posixpath.basename(page)}")


# ---------------------------------------------------------------- the command line


def add_commands(cmd):
    p = cmd("comments", "the comments of a queue file, with what the checks say (nothing is written)")
    p.add_argument("queue", help="the JSON file of received comments, outside the site folder")
    p = cmd("comment", "approve a comment of a queue file, or put it back, as spam or in the trash")
    p.add_argument("queue", help="the JSON file of received comments, outside the site folder")
    p.add_argument("id")
    p.add_argument("state", choices=STATES)


def run(a, emit):
    js = getattr(a, "json", False)
    if a.cmd == "comments":
        items = review_comments(a.folder, a.queue)
        emit(items, js, "\n".join(f"{i['id']}  {i['state']}{'' if i['decided'] else '?'}  {i.get('name', '')}  "
                                  f"{i.get('article', '')}  {i['reason']}" for i in items))
        return 0
    if a.cmd == "comment":
        r = moderate_comment(a.folder, a.queue, a.id, a.state)
        emit(r, js, f"{r['status']}: {r['state']} {r['file']}")
        return 0 if r["status"] == "nothing" else ops._exit_code(r["status"])
    return None
