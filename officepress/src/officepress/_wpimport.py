"""Reads a WordPress export (WXR) into a site folder: `officepress import-wxr`.

    from officepress import import_wxr
    report = import_wxr("export.xml", "~/blog", uploads="~/old-site/wp-content/uploads")

The result is one git commit in the site folder. It touches no network. Pictures are copied only
when the WordPress `wp-content/uploads` folder is given; otherwise they are listed in the report.
Everything that is not read or not copied is in `ImportReport.reported`, with the reason.

The elements and the way they are turned into files are in docs/design/officepress-wordpress.ja.adoc
(the section "WXR の読み込み"). The element names are those of `export_wp` of WordPress.
"""

from __future__ import annotations

import datetime as _dt
import os
import re
import sys
from dataclasses import dataclass, field
from urllib.parse import unquote

from . import _wpbody
from . import _wxr
from . import site as _site
from ._siteops import SiteError, _commit_env, _fm_text, _git, _Result, _site_folder, _slug

__all__ = ["ImportReport", "import_wxr", "SiteError"]

TRASH_DIR = "ごみ箱"
COMMENT_DIR = "コメント"
# Names at the top of a site folder that a fixed page must not take.
RESERVED_TOP = {"index", "archive", "feed", "category", "tag", "記事", "画像", "ごみ箱", "コメント", "デザイン", "書式",
                "テンプレート", "公開", ".git"}


@dataclass
class ImportReport(_Result):
    """What `import_wxr` did. status: "imported" | "nothing"."""
    status: str = ""
    folder: str = ""
    commit: str = ""
    source: str = ""
    wxr_version: str = ""
    files: list = field(default_factory=list)         # written, under the site folder
    articles: list = field(default_factory=list)      # the paths of the articles
    pages: list = field(default_factory=list)         # the paths of the fixed pages
    trashed: list = field(default_factory=list)       # the files put in ごみ箱/
    drafts: list = field(default_factory=list)        # files that became drafts (draft, pending, private, password)
    scheduled: list = field(default_factory=list)     # articles dated in the future
    reported: list = field(default_factory=list)      # [{"kind", "item", "reason"}]: not read or not copied
    message: str = ""

    def note(self, kind: str, item: str, reason: str):
        self.reported.append({"kind": kind, "item": item, "reason": reason})

    def __str__(self) -> str:
        lines = [f"{self.status}: {self.message}"]
        if self.commit:
            lines.append(f"  commit {self.commit[:8]}")
        lines.append(f"  articles {len(self.articles)}, pages {len(self.pages)}, trashed {len(self.trashed)}, "
                     f"drafts {len(self.drafts)}, scheduled {len(self.scheduled)}")
        lines += [f"  not imported [{r['kind']}] {r['item']}: {r['reason']}" for r in self.reported]
        return "\n".join(lines)


# ---------------------------------------------------------------- small helpers


def _read(path: str) -> bytes:
    try:
        with open(path, "rb") as fh:
            return fh.read()
    except OSError as e:
        raise SiteError(f"the export file cannot be read: {e}") from None


def _write(folder: str, rel: str, text: str):
    full = os.path.join(folder, *rel.split("/"))
    os.makedirs(os.path.dirname(full), exist_ok=True)
    with open(full, "wb") as fh:
        fh.write(text.encode("utf-8"))


def _when(d: _dt.datetime) -> str:
    return f"{d:%Y-%m-%d %H:%M:%S}" if d.second else f"{d:%Y-%m-%d %H:%M}"


def _clean_slug(it: _wxr.Item) -> str:
    name = unquote(it.name or "")
    name = re.sub(r"__trashed(?:-\d+)?$", "", name)
    return _slug(name or _wpbody.plain_text(it.title) or "")


def _set_toml_keys(folder: str, values: dict) -> list:
    """Adds the settings that are not in the file yet (a key already there is never changed).
    Returns the keys that were added."""
    path = _site.settings_path(folder) or os.path.join(folder, "サイト.toml")
    text = ""
    if os.path.exists(path):
        with open(path, "rb") as fh:
            text = fh.read().decode("utf-8")
    present = set()
    for line in text.splitlines():
        s = line.strip()
        if s.startswith("["):
            break
        if "=" in s and not s.startswith("#"):
            present.add(s.split("=", 1)[0].strip().strip('"'))
    add = {k: v for k, v in values.items() if v and k not in present and _site._ALIASES.get(k, k) not in present}
    if not add:
        return []
    new = "".join(f'{k} = "{str(v).replace(chr(34), chr(0x201d))}"\n' for k, v in add.items())
    m = re.search(r"^\[", text, re.M)
    if m:
        text = text[:m.start()] + new + ("\n" if not text[:m.start()].endswith("\n\n") and m.start() else "") + text[m.start():]
    else:
        text = text + ("" if not text or text.endswith("\n") else "\n") + new
    with open(path, "wb") as fh:
        fh.write(text.encode("utf-8"))
    return list(add)


# ---------------------------------------------------------------- the import


class _Importer:
    def __init__(self, w: _wxr.Wxr, folder: str, uploads: str | None, rep: ImportReport):
        self.w, self.folder, self.uploads, self.rep = w, folder, uploads, rep
        self.settings = _site.load_settings(folder)
        self.written: dict = {}              # rel path -> text (this run)
        self.by_id: dict = {}                # post_id -> Item
        self.path_of: dict = {}              # post_id -> rel path of the file
        self.taken: set = set()              # lower-case rel paths used by this run
        self.used_cats: set = set()
        self.used_tags: set = set()
        self.skipped_default = 0
        self.other_tax: dict = {}
        self.formats: set = set()

    # -- names

    def _free(self, rel: str) -> str | None:
        """`rel` if it is free; None if the file is already in the site folder (it is never
        overwritten). A name that this run took already gets `-2`, `-3` ..."""
        stem, dot, ext = rel.rpartition(".")
        n, cand = 1, rel
        while cand.lower() in self.taken:
            n += 1
            cand = f"{stem}-{n}{dot}{ext}"
        if os.path.exists(os.path.join(self.folder, *cand.split("/"))):
            return None
        self.taken.add(cand.lower())
        return cand

    def _date(self, it: _wxr.Item):
        d = _site._parse_date(it.date) if not it.date.startswith("0000") else None
        if d is None and it.date_gmt and not it.date_gmt.startswith("0000"):
            d = _site._parse_date(it.date_gmt)
        return d

    def _page_uri(self, it: _wxr.Item, pages: dict) -> str:
        """The path of a fixed page: the slugs of the parents and its own (`get_page_uri`)."""
        parts, seen, cur = [], set(), it
        while cur is not None and cur.post_id not in seen:
            seen.add(cur.post_id)
            parts.append(_clean_slug(cur) or "page")
            nxt = pages.get(cur.parent) if cur.parent not in ("", "0") else None
            if cur.parent not in ("", "0") and nxt is None:
                self.rep.note("parent", it.title, f"the parent page {cur.parent} is not in the file, so the page is at the top")
            cur = nxt
        parts.reverse()
        return "/".join(parts)

    # -- front matter

    def _front(self, f: list) -> str:
        return "---\n" + "".join(f"{k}: {v}\n" for k, v in f) + "---\n\n"

    def _author(self, it: _wxr.Item) -> str:
        return self.w.authors.get(it.creator, it.creator)

    def _term_name(self, name: str, what: str, owner: str) -> str:
        """A category or tag name as it is written in the front matter: no brackets or quotes,
        no comma (a comma separates names there)."""
        out = " ".join(re.sub(r"[\[\]\"'\n]", " ", name).split())
        out = out.replace(",", "，").replace("、", "，")
        if out != " ".join(name.split()):
            self.rep.note(what, name, f"the name was changed to '{out}' because of its marks ([ ] quotes comma); first seen in '{owner}'")
        return out

    def _meta_fields(self, it: _wxr.Item, is_post: bool) -> list:
        """The front matter keys of the terms of a post (`category`, `tags`)."""
        cats, tags = [], []
        cat_names = {c["slug"]: c["name"] for c in self.w.categories}
        tag_names = {t["slug"]: t["name"] for t in self.w.tags}
        for domain, nice, name in it.terms:
            if domain == "category":
                if nice == "uncategorized":
                    self.skipped_default += 1
                    continue
                n = self._term_name(name or cat_names.get(nice, nice), "category", it.title)
                if n and n not in cats:
                    cats.append(n)
                self.used_cats.add(nice)
            elif domain == "post_tag":
                n = self._term_name(name or tag_names.get(nice, nice), "tag", it.title)
                if n and n not in tags:
                    tags.append(n)
                self.used_tags.add(nice)
            elif domain != "post_format":
                self.other_tax.setdefault(domain, set()).add(name or nice)
            elif name:
                self.formats.add(name)
        if not is_post:
            if cats or tags:
                self.rep.note("terms", it.title, "a fixed page has no categories or tags; they were not written")
            return []
        f = []
        if cats:
            f.append(("category", "[" + ", ".join(cats) + "]"))
        if tags:
            f.append(("tags", "[" + ", ".join(tags) + "]"))
        return f

    def _terms_report(self):
        """What of the categories and tags is not kept: a parent, a description, a term that no
        post uses, the default category, the post formats and the other taxonomies."""
        rep, w = self.rep, self.w
        by_slug = {c["slug"]: c for c in w.categories}
        for c in w.categories:
            if c["slug"] == "uncategorized":
                continue
            if c["parent"]:
                parent = by_slug.get(c["parent"], {}).get("name", c["parent"])
                rep.note("category", c["name"], f"its parent '{parent}' is not kept: the categories of the site have no levels")
            if c["description"]:
                rep.note("category", c["name"], "its description is not kept: the site has no place for it")
            if c["slug"] not in self.used_cats:
                rep.note("category", c["name"], "no imported post uses it, and a category exists only through the posts that name it")
        for t in w.tags:
            if t["description"]:
                rep.note("tag", t["name"], "its description is not kept: the site has no place for it")
            if t["slug"] not in self.used_tags:
                rep.note("tag", t["name"], "no imported post uses it, and a tag exists only through the posts that name it")
        if self.skipped_default:
            rep.note("category", "uncategorized", f"the default category was not written ({self.skipped_default} posts); a post without a category only stays out of the category pages")
        if self.used_tags:
            rep.note("tag", f"{len(self.used_tags)} tags", "the tags are in the front matter (tags: [...]); the build makes no tag pages yet")
        for dom, names in sorted(self.other_tax.items()):
            rep.note("taxonomy", dom, "this taxonomy is not imported: " + ", ".join(sorted(names)))
        if self.formats:
            rep.note("taxonomy", "post_format", "the post formats are not imported: " + ", ".join(sorted(self.formats)))

    # -- the items

    def run(self):
        w, rep = self.w, self.rep
        for it in w.items:
            self.by_id[it.post_id] = it
        pages = {it.post_id: it for it in w.items if it.type == "page"}
        for it in w.items:
            if it.type == "post":
                self._post(it)
            elif it.type == "page":
                self._page(it, pages)
            elif it.type in ("attachment", "nav_menu_item"):
                continue                      # the later steps (pictures, menus)
            elif it.type == "revision":
                continue
            else:
                rep.note("type", it.title or it.post_id, f"the post type '{it.type}' is not imported")
        self._terms_report()
        self._site_settings()

    def _status(self, it: _wxr.Item, is_page: bool) -> tuple:
        """(draft, trash, reason) for the status of an item."""
        st = it.status
        if st == "trash":
            return False, True, ""
        if st in ("publish", "future") and not it.password:
            if st == "future" and is_page:
                return True, False, "a fixed page has no date, so a scheduled page became a draft"
            return False, False, ""
        if it.password:
            return True, False, "it is protected by a password, which a static site cannot check; it became a draft"
        if st == "private":
            return True, False, "it was private (a static site has no login); it became a draft"
        if st in ("draft", "pending"):
            return True, False, ""
        if st == "auto-draft":
            return True, False, "it was an automatic draft"
        return True, False, f"the status '{st}' is not known; it became a draft"

    def _post(self, it: _wxr.Item):
        rep = self.rep
        draft, trash, why = self._status(it, False)
        d = self._date(it)
        if d is None:
            d = _rfc_date(self.w.pub_date)
            if d is None:
                rep.note("date", it.title or it.post_id, "the post has no date and the export has none either; not imported")
                return
            rep.note("date", it.title or it.post_id, "the post has no date; the date of the export is used")
        slug = _clean_slug(it)
        rel = f"{'' if not trash else TRASH_DIR + '/'}{(self.settings.article_folder or '記事').strip('/')}/{d.year:04d}/{d:%Y-%m-%d}-{slug}.md"
        rel = self._free(rel)
        if rel is None:
            rep.note("exists", it.title or it.post_id, "the file is in the site folder already; it was not changed")
            return
        body = _wpbody.convert(it.content)
        f = [("title", _fm_text(_wpbody.plain_text(it.title) or "untitled")), ("date", _when(d))]
        f += self._meta_fields(it, True)
        if self._author(it):
            f.append(("author", _fm_text(self._author(it))))
        if it.comment_status == "closed":
            f.append(("comments", "closed"))
        if draft:
            f.append(("draft", "true"))
        if why:
            rep.note("status", it.title or rel, why)
        for kind, text in body.notes:
            rep.note(kind, it.title or rel, text)
        if it.sticky:
            rep.note("sticky", it.title or rel, "the post was sticky (fixed at the top); a static site has no such mark")
        text = self._front(f) + body.md
        _write(self.folder, rel, text)
        self.written[rel] = text
        self.path_of[it.post_id] = rel
        rep.files.append(rel)
        rep.articles.append(rel)
        if trash:
            rep.trashed.append(rel)
        else:
            if draft:
                rep.drafts.append(rel)
            if it.status == "future":
                rep.scheduled.append(rel)

    def _page(self, it: _wxr.Item, pages: dict):
        rep = self.rep
        draft, trash, why = self._status(it, True)
        uri = self._page_uri(it, pages)
        if uri.split("/")[0] in RESERVED_TOP:
            uri = uri.split("/")[0] + "-2" + uri[len(uri.split("/")[0]):]
            rep.note("name", it.title or uri, "the name is used by the site itself; the page got a number")
        rel = f"{TRASH_DIR + '/' if trash else ''}{uri}.md"
        rel = self._free(rel)
        if rel is None:
            rep.note("exists", it.title or it.post_id, "the file is in the site folder already; it was not changed")
            return
        body = _wpbody.convert(it.content)
        f = [("title", _fm_text(_wpbody.plain_text(it.title) or "untitled"))]
        f += self._meta_fields(it, False)
        if it.menu_order:
            f.append(("order", str(it.menu_order)))
        if self._author(it):
            f.append(("author", _fm_text(self._author(it))))
        if draft:
            f.append(("draft", "true"))
        if why:
            rep.note("status", it.title or rel, why)
        for kind, text in body.notes:
            rep.note(kind, it.title or rel, text)
        text = self._front(f) + body.md
        _write(self.folder, rel, text)
        self.written[rel] = text
        self.path_of[it.post_id] = rel
        rep.files.append(rel)
        rep.pages.append(rel)
        if trash:
            rep.trashed.append(rel)
        elif draft:
            rep.drafts.append(rel)

    def _site_settings(self):
        w = self.w
        lang = re.split(r"[-_]", w.language or "")[0].lower()
        added = _set_toml_keys(self.folder, {"タイトル": w.title, "説明": w.description, "言語": lang})
        if added:
            self.rep.files.append(os.path.basename(_site.settings_path(self.folder) or "サイト.toml"))


def _rfc_date(s: str):
    """The date of a `pubDate` (RFC 822) as the local time of the export, or None."""
    try:
        return _dt.datetime.strptime(s, "%a, %d %b %Y %H:%M:%S %z").replace(tzinfo=None)
    except ValueError:
        return None


def import_wxr(wxr: str, folder: str, uploads: str | None = None, message: str | None = None) -> ImportReport:
    """Reads the WXR file `wxr` and writes the site files into `folder` (made if it is not
    there), then records them in one git commit. Nothing already in the folder is changed: a
    file that would be overwritten is skipped and reported.

    `uploads` is the WordPress `wp-content/uploads` folder; without it, pictures are only listed.
    Returns an `ImportReport`; raises `SiteError` if the file cannot be read as a WXR export."""
    src = os.path.abspath(os.path.expanduser(wxr))
    try:
        w = _wxr.parse(_read(src))
    except _wxr.WxrError as e:
        raise SiteError(str(e)) from None
    f = os.path.abspath(os.path.expanduser(folder))
    os.makedirs(f, exist_ok=True)
    f = _site_folder(f)
    up = None
    if uploads:
        up = os.path.abspath(os.path.expanduser(uploads))
        if not os.path.isdir(up):
            raise SiteError(f"not a folder: {up}")
    rep = ImportReport(folder=f, source=src, wxr_version=w.version)
    if not os.path.exists(os.path.join(f, ".git")):
        _git(f, "init", "-q", "-b", "main")
    _Importer(w, f, up, rep).run()
    files = list(dict.fromkeys(rep.files))
    rep.files = files
    if not files:
        rep.status, rep.message = "nothing", "nothing was written"
        return rep
    env = _commit_env(f)
    if not _git(f, "config", "user.name", check=False).out.strip():
        env.update(GIT_AUTHOR_NAME="OfficePress import", GIT_COMMITTER_NAME="OfficePress import")
        env.setdefault("GIT_AUTHOR_EMAIL", "import@localhost")
        env.setdefault("GIT_COMMITTER_EMAIL", "import@localhost")
    _git(f, "add", "--", *files)
    msg = message or (f"Import from WordPress: {len(rep.articles)} posts, {len(rep.pages)} pages")
    _git(f, "commit", "-q", "-m", msg, "--", *files, extra_env=env)
    rep.commit = _git(f, "rev-parse", "HEAD").out.strip()
    rep.status = "imported"
    rep.message = f"{len(rep.articles)} articles and {len(rep.pages)} pages were written and recorded"
    return rep
