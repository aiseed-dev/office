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
import posixpath
import shutil
from urllib.parse import unquote, urlsplit

from . import _wpbody
from . import _wxr
from . import site as _site
from ._siteops import IMAGE_TYPES, SiteError, _commit_env, _fm_text, _git, _link_text, _Result, _site_folder, _slug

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
    comments: list = field(default_factory=list)      # the comment files that were written
    redirects: list = field(default_factory=list)     # [{"from", "to"}] the old addresses and the pages that replace them
    images: list = field(default_factory=list)        # the picture list: [{"id", "title", "url", "file", "post", "copied", "to", "reason"}]
    menus: list = field(default_factory=list)         # [{"label", "link"}] written to the [メニュー] table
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
        self.path_of: dict = {}              # post_id -> (rel path of the file, in the trash)
        self.plans: list = []
        self.by_link: dict = {}              # normalised permalink -> post_id
        self.attachments: dict = {}
        self.unresolved: set = set()
        self.uploads_real = os.path.realpath(uploads) if uploads else None
        self.att_by_id: dict = {}            # attachment id -> {"id", "title", "url", "file", "parent", "date", "alt"}
        self.att_by_file: dict = {}          # file under uploads -> attachment id
        self.copies: dict = {}               # file under uploads -> the copy under the site folder
        self.img_taken: set = set()
        self.img_rows: dict = {}             # file under uploads (or the address) -> its row of the list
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
        self.attachments = {it.post_id: {"url": it.attachment_url or it.link, "title": it.title, "parent": it.parent}
                            for it in w.items if it.type == "attachment"}
        self._prepare_attachments()
        pages = {it.post_id: it for it in w.items if it.type == "page"}
        for it in w.items:                    # first all the names, then the bodies (a body links to other files)
            if it.type == "post":
                self._plan(it, False, pages)
            elif it.type == "page":
                self._plan(it, True, pages)
            elif it.type in ("attachment", "nav_menu_item", "revision"):
                continue                      # the later steps (pictures, menus)
            else:
                rep.note("type", it.title or it.post_id, f"the post type '{it.type}' is not imported")
        for pl in self.plans:
            self._emit(pl)
        self._loose_images()
        if rep.redirects:
            rep.note("redirect", f"{len(rep.redirects)} old addresses", "the site has no redirect pages yet, so none was made; the list is in the report (redirects)")
        self._links_report()
        self._terms_report()
        self._site_settings()
        self._menus()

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

    def _plan(self, it: _wxr.Item, is_page: bool, pages: dict):
        """Decides the file of a post or a page (nothing is written yet)."""
        rep = self.rep
        draft, trash, why = self._status(it, is_page)
        label = it.title or it.post_id
        d = None
        if is_page:
            uri = self._page_uri(it, pages)
            if uri.split("/")[0] in RESERVED_TOP:
                top = uri.split("/")[0]
                uri = top + "-2" + uri[len(top):]
                rep.note("name", label, "the name is used by the site itself; the page got a number")
            rel = f"{TRASH_DIR + '/' if trash else ''}{uri}.md"
        else:
            d = self._date(it)
            if d is None:
                d = _rfc_date(self.w.pub_date)
                if d is None:
                    rep.note("date", label, "the post has no date and the export has none either; not imported")
                    return
                rep.note("date", label, "the post has no date; the date of the export is used")
            folder = (self.settings.article_folder or "記事").strip("/")
            rel = f"{TRASH_DIR + '/' if trash else ''}{folder}/{d.year:04d}/{d:%Y-%m-%d}-{_clean_slug(it)}.md"
        rel = self._free(rel)
        if rel is None:
            rep.note("exists", label, "the file is in the site folder already; it was not changed")
            return
        self.path_of[it.post_id] = (rel, trash)
        self.plans.append({"it": it, "page": is_page, "rel": rel, "date": d, "draft": draft, "trash": trash, "why": why})
        key = _norm_url(it.link)
        if key and not it.link.endswith(("?p=" + it.post_id, "?page_id=" + it.post_id)):
            self.by_link[key] = it.post_id

    # -- addresses in a body

    def _is_internal(self, url: str) -> bool:
        if url.startswith(("?", "/")) and not url.startswith("//"):
            return True
        host = urlsplit(url).netloc.lower()
        return bool(host) and host in {urlsplit(b).netloc.lower() for b in (self.w.base_site_url, self.w.base_blog_url) if b}

    def _link_resolver(self, from_rel: str, ctx: _wpbody.Context):
        base = posixpath.dirname(from_rel)

        def link(url: str):
            u = url.strip()
            if not u or u.startswith("#") or not self._is_internal(u):
                return None
            sp = urlsplit(u)
            m = re.search(r"(?:^|&)(?:p|page_id)=(\d+)(?:&|$)", sp.query)
            pid = m.group(1) if m else self.by_link.get(_norm_url(u))
            if pid is None or pid not in self.path_of:
                return None if self.asset_hook(u) else self._unresolved(u)
            target, trash = self.path_of[pid]
            if trash:
                ctx.note("link", f"{u} points to a post that is in the trash, so the link was not changed")
                return None
            rel = posixpath.relpath(target, base or ".")
            return _link_text(rel) + (("#" + sp.fragment) if sp.fragment else "")
        return link

    # -- pictures

    def _uploads_rel(self, url: str):
        """The path under wp-content/uploads of an address of the old site, or None."""
        u = url.strip()
        if not u or not self._is_internal(u):
            return None
        path = unquote(urlsplit(u).path)
        if "/wp-content/uploads/" not in path:
            return None
        rel = path.split("/wp-content/uploads/", 1)[1].lstrip("/")
        return rel or None

    def asset_hook(self, url: str) -> bool:
        """True if the address is a file of the uploads (the picture step handles it)."""
        return self._uploads_rel(url) is not None

    def _prepare_attachments(self):
        for it in self.w.items:
            if it.type != "attachment":
                continue
            url = it.attachment_url or it.link
            rel = unquote(it.meta1("_wp_attached_file").strip()).lstrip("/") or self._uploads_rel(url) or ""
            a = {"id": it.post_id, "title": it.title, "url": url, "file": rel, "parent": it.parent,
                 "date": self._date(it), "alt": it.meta1("_wp_attachment_image_alt")}
            self.att_by_id[it.post_id] = a
            if rel:
                self.att_by_file.setdefault(rel, it.post_id)

    @staticmethod
    def _originals(rel: str) -> list:
        """The file itself and the names a resized copy comes from (`a-300x200.jpg` is made from `a.jpg`)."""
        out = [rel]
        stem, dot, ext = rel.rpartition(".")
        for pat in (r"-\d+x\d+$", r"-scaled$", r"-e\d+$"):
            m = re.search(pat, stem)
            if m:
                out.append(stem[:m.start()] + dot + ext)
                stem = stem[:m.start()]
        return out

    def _safe_source(self, rel: str):
        if self.uploads_real is None or not rel or rel.startswith("/") or ".." in rel.split("/"):
            return None
        full = os.path.realpath(os.path.join(self.uploads_real, *rel.split("/")))
        if not full.startswith(self.uploads_real + os.sep) or not os.path.isfile(full):
            return None
        return full

    def _row(self, key: str, **kw) -> dict:
        row = self.img_rows.get(key)
        if row is None:
            row = {"id": "", "title": "", "url": "", "file": "", "post": "", "copied": False, "to": "", "reason": ""}
            self.img_rows[key] = row
            self.rep.images.append(row)
        row.update({k: v for k, v in kw.items() if v not in ("", None)})
        return row

    def _dest(self, pc: dict, ext: str) -> str:
        base = f"{TRASH_DIR + '/' if pc['trash'] else ''}画像/{pc['year']:04d}"
        if "dir:" + base not in self.img_taken:
            here = os.path.join(self.folder, *base.split("/"))
            self.img_taken.add("dir:" + base)
            if os.path.isdir(here):
                self.img_taken |= {f"{base}/{n.lower().rsplit('.', 1)[0]}" for n in os.listdir(here)}
        stem = re.sub(r"\s+", "-", pc["stem"]) or "image"
        n = 1
        while f"{base}/{stem}-{n}".lower() in self.img_taken:
            n += 1
        self.img_taken.add(f"{base}/{stem}-{n}".lower())
        return f"{base}/{stem}-{n}.{ext}"

    def _copy(self, rel: str, pc: dict, row: dict) -> str | None:
        """Copies a file of the uploads to 画像/<year>/<name of the file of the post>-<n>.<type>
        (once; a second use gets the same copy). Returns the path under the site folder or None."""
        for cand in self._originals(rel):
            if cand in self.copies:
                row.update(copied=True, to=self.copies[cand])
                return self.copies[cand]
        if self.uploads_real is None:
            row["reason"] = "the uploads folder was not given (--uploads), so the file was not copied"
            return None
        for cand in self._originals(rel):
            src = self._safe_source(cand)
            if src is None:
                continue
            ext = IMAGE_TYPES.get(cand.rsplit(".", 1)[-1].lower()) if "." in cand else None
            if ext is None:
                row["reason"] = "it is not a picture (png, jpg, gif, webp or svg), so it was not copied"
                return None
            dest = self._dest(pc, ext)
            full = os.path.join(self.folder, *dest.split("/"))
            os.makedirs(os.path.dirname(full), exist_ok=True)
            shutil.copyfile(src, full)
            self.copies[cand] = dest
            self.rep.files.append(dest)
            row.update(copied=True, to=dest, file=cand)
            return dest
        row["reason"] = "the file is not in the uploads folder"
        return None

    def _post_pc(self, pl: dict) -> dict:
        it = pl["it"]
        d = pl["date"] or self._date(it) or _rfc_date(self.w.pub_date) or _dt.datetime(1970, 1, 1)
        return {"year": d.year, "stem": posixpath.basename(pl["rel"]).rsplit(".", 1)[0], "trash": pl["trash"]}

    def _att_row(self, a: dict) -> dict:
        return self._row("att:" + a["id"], id=a["id"], title=a["title"], url=a["url"], file=a["file"],
                         post=(self.by_id[a["parent"]].title if a["parent"] in self.by_id else ""))

    def _att_copy(self, a: dict, pc: dict) -> str | None:
        row = self._att_row(a)
        if not a["file"]:
            row["reason"] = "the address is not in wp-content/uploads"
            return None
        return self._copy(a["file"], pc, row)

    def _asset_resolver(self, from_rel: str, pc: dict):
        base = posixpath.dirname(from_rel)

        def asset(url: str):
            rel = self._uploads_rel(url)
            if rel is None:
                return None
            known = next((self.att_by_file[c] for c in self._originals(rel) if c in self.att_by_file), None)
            row = self._att_row(self.att_by_id[known]) if known else self._row("file:" + self._originals(rel)[-1], url=url, file=rel)
            dest = self._copy(rel, pc, row)
            if dest is None:
                return None
            return _link_text(posixpath.relpath(dest, base or "."))
        return asset

    def _loose_images(self):
        """The attachments that no post owns or uses are copied with the name of the file."""
        for a in self.att_by_id.values():
            if "att:" + a["id"] in self.img_rows:
                continue
            d = a["date"] or _dt.datetime(1970, 1, 1)
            stem = posixpath.basename(a["file"]).rsplit(".", 1)[0] if a["file"] else (a["title"] or "image")
            self._att_copy(a, {"year": d.year, "stem": stem, "trash": False})

    def _unresolved(self, url: str):
        self.unresolved.add(url)
        return None

    def _links_report(self):
        if self.unresolved:
            urls = sorted(self.unresolved)
            more = f" and {len(urls) - 10} more" if len(urls) > 10 else ""
            self.rep.note("link", f"{len(urls)} addresses", "they point into the old site and were left as they are: " + ", ".join(urls[:10]) + more)

    def _emit(self, pl: dict):
        """Writes the file of one planned post or page."""
        rep, it, rel = self.rep, pl["it"], pl["rel"]
        label = it.title or rel
        pc = self._post_pc(pl)
        for a in self.att_by_id.values():                    # the pictures that belong to this post
            if a["parent"] == it.post_id:
                self._att_copy(a, pc)
        thumb = None
        tid = it.meta1("_thumbnail_id").strip()
        if tid and tid != "0":
            a = self.att_by_id.get(tid)
            if a is None:
                rep.note("image", label, f"its featured picture {tid} is not in the export, so no 'image' was written")
            else:
                thumb = self._att_copy(a, pc)
                if thumb is None:
                    rep.note("image", label, "its featured picture was not copied, so no 'image' was written (see the picture list)")
        ctx = _wpbody.Context(post_id=it.post_id, attachments=self.attachments)
        ctx.link = self._link_resolver(rel, ctx)
        ctx.asset = self._asset_resolver(rel, pc)
        body = _wpbody.convert(it.content, ctx)
        f = [("title", _fm_text(_wpbody.plain_text(it.title) or "untitled"))]
        if not pl["page"]:
            f.append(("date", _when(pl["date"])))
        f += self._meta_fields(it, not pl["page"])
        if pl["page"] and it.menu_order:
            f.append(("order", str(it.menu_order)))
        if self._author(it):
            f.append(("author", _fm_text(self._author(it))))
        if thumb:
            f.append(("image", _fm_text(thumb)))
        summary = _wpbody.plain_text(it.excerpt) or body.summary
        if summary:
            f.append(("summary", _fm_text(summary)))
        if not pl["page"] and it.comment_status == "closed":
            f.append(("comments", "closed"))
        if pl["draft"]:
            f.append(("draft", "true"))
        if pl["why"]:
            rep.note("status", label, pl["why"])
        for kind, text in body.notes:
            rep.note(kind, label, text)
        if it.sticky and not pl["page"]:
            rep.note("sticky", label, "the post was sticky (fixed at the top); a static site has no such mark")
        text = self._front(f) + body.md
        _write(self.folder, rel, text)
        self.written[rel] = text
        rep.files.append(rel)
        (rep.pages if pl["page"] else rep.articles).append(rel)
        if pl["trash"]:
            rep.trashed.append(rel)
        else:
            if pl["draft"]:
                rep.drafts.append(rel)
            if it.status == "future" and not pl["page"]:
                rep.scheduled.append(rel)
        self._old_addresses(pl)
        self._comments(pl)

    def _old_addresses(self, pl: dict):
        """The address a post had (`link`) and the slugs it had before (`_wp_old_slug`) are listed
        with the page that replaces them. The site has no redirect pages yet, so none is made."""
        it = pl["it"]
        if pl["trash"] or pl["draft"]:
            return
        new = pl["rel"].rsplit(".", 1)[0] + ".html"
        sp = urlsplit(it.link)
        if sp.path.strip("/") and not sp.query:
            self.rep.redirects.append({"from": unquote(sp.path), "to": new})
        for slug in it.meta.get("_wp_old_slug", []):
            if slug.strip():
                self.rep.redirects.append({"from": f"old name '{slug.strip()}' of {unquote(sp.path) or it.link}", "to": new})

    # -- comments

    def _comments(self, pl: dict):
        """The approved comments of a post become one file each under コメント/<path of the post>/;
        the e-mail address and the IP address are never read. The other comments are reported."""
        rep, it = self.rep, pl["it"]
        if not it.comments:
            return
        label = it.title or pl["rel"]
        orig = pl["rel"][len(TRASH_DIR) + 1:] if pl["trash"] else pl["rel"]
        base = f"{COMMENT_DIR}/{orig.rsplit('.', 1)[0]}"
        stems: dict = {}                      # comment id -> file name without .md
        todo = []
        for c in it.comments:
            who = f"{label}: {c.author or '(no name)'}, {c.date}"
            if c.type in ("pingback", "trackback"):
                rep.note("comment", who, f"a {c.type} is not imported")
            elif c.type not in ("", "comment"):
                rep.note("comment", who, f"the comment type '{c.type}' is not imported")
            elif c.approved == "0":
                rep.note("comment", who, "it waits for approval, so it was not written; the site has no place for comments that are not approved")
            elif c.approved != "1":
                rep.note("comment", who, f"its state is '{c.approved}', so it was not written")
            elif _site._parse_date(c.date) is None or c.date.startswith("0000"):
                rep.note("comment", who, "it has no usable date, so it was not written")
            elif not c.content.strip():
                rep.note("comment", who, "it has no text, so it was not written")
            else:
                d = _site._parse_date(c.date)
                stems[c.id] = f"{d:%Y%m%d-%H%M%S}-{c.id or len(stems) + 1}"
                todo.append((c, d))
        for c, d in todo:
            f = [("name", _fm_text(c.author or "")), ("date", f"{d:%Y-%m-%d %H:%M:%S}")]
            if re.match(r"https?://\S+$", c.url):
                f.append(("url", _fm_text(c.url)))
            if c.parent not in ("", "0"):
                if c.parent in stems:
                    f.append(("reply-to", _fm_text(stems[c.parent])))
                else:
                    rep.note("comment", f"{label}: {c.author or '(no name)'}, {c.date}",
                             f"it answers the comment {c.parent}, which was not written, so the link to it was dropped")
            text = self._front(f) + _wpbody.autop_to_md(_wpbody.wpautop(c.content.replace("\r\n", "\n")))
            rel = f"{TRASH_DIR + '/' if pl['trash'] else ''}{base}/{stems[c.id]}.md"
            if os.path.exists(os.path.join(self.folder, *rel.split("/"))):
                rep.note("exists", rel, "the file is in the site folder already; it was not changed")
                continue
            _write(self.folder, rel, text)
            rep.files.append(rel)
            rep.comments.append(rel)

    def _site_settings(self):
        w = self.w
        lang = re.split(r"[-_]", w.language or "")[0].lower()
        added = _set_toml_keys(self.folder, {"タイトル": w.title, "説明": w.description, "言語": lang})
        if added:
            self.rep.files.append(os.path.basename(_site.settings_path(self.folder) or "サイト.toml"))


    # -- menus

    def _menu_target(self, it: _wxr.Item, ctx: _wpbody.Context) -> tuple:
        """(label, address, problem) of a menu item. The address is a path under the output folder
        (`会社/沿革.html`) or an address outside the site."""
        kind = it.meta1("_menu_item_type") or "custom"
        obj_id = it.meta1("_menu_item_object_id")
        label = " ".join(_wpbody.plain_text(it.title).split())
        if kind == "post_type":
            target = self.by_id.get(obj_id)
            if target is None or obj_id not in self.path_of:
                return label, None, f"the {it.meta1('_menu_item_object') or 'post'} {obj_id} is not in the export or was not imported"
            rel, trash = self.path_of[obj_id]
            if trash:
                return label, None, "it points to a post in the trash"
            return label or _wpbody.plain_text(target.title), rel.rsplit(".", 1)[0] + ".html", ""
        if kind == "taxonomy":
            obj = it.meta1("_menu_item_object")
            if obj == "category":
                c = next((c for c in self.w.categories if c["id"] == obj_id), None)
                if c is None:
                    return label, None, f"the category {obj_id} is not in the export"
                return label or c["name"], f"category/{_site._slug(self._term_name(c['name'], 'category', 'menu'))}.html", ""
            return label, None, f"the {obj} archive has no page on the site"
        if kind == "post_type_archive":
            return label, None, "an archive of a post type has no page on the site"
        url = it.meta1("_menu_item_url").strip()
        if not url:
            return label, None, "it has no address"
        u = urlsplit(url)
        if self._is_internal(url) and not (u.path.strip("/") or u.query):
            return label, "index.html", ""                       # the home page
        done = self._link_resolver("", ctx)(url)
        if done:
            return label, done.rsplit(".", 1)[0] + ".html" if done.endswith(".md") else done, ""
        return label, url, ""

    def _menus(self):
        """The first menu of the export becomes the table `[メニュー]` of サイト.toml; the others,
        and the nesting, are reported. A menu table that is already there is not changed."""
        w, rep = self.w, self.rep
        items = [it for it in w.items if it.type == "nav_menu_item"]
        if not items:
            return
        menus: dict = {}                      # slug -> [Item]
        for it in items:
            slug = next((n for d, n, _t in it.terms if d == "nav_menu"), "")
            menus.setdefault(slug, []).append(it)
        names = {t["slug"]: t["name"] for t in w.terms if t["taxonomy"] == "nav_menu"}
        order = [t["slug"] for t in w.terms if t["taxonomy"] == "nav_menu" and t["slug"] in menus]
        order += [s for s in menus if s not in order]
        first = order[0]
        for slug in order[1:]:
            rep.note("menu", names.get(slug, slug) or "(no name)",
                     f"only the first menu is written to サイト.toml; this menu with {len(menus[slug])} items was not imported")
        if self.settings.menu is not None:
            rep.note("menu", names.get(first, first) or "(no name)", "サイト.toml has a menu already; it was not changed")
            return
        its = sorted(menus[first], key=lambda i: (i.menu_order, int(i.post_id) if i.post_id.isdigit() else 0))
        kids: dict = {}
        for it in its:
            kids.setdefault(it.meta1("_menu_item_menu_item_parent") or "0", []).append(it)
        ids = {it.post_id for it in its}
        flat, seen = [], set()

        def walk(parent, depth):
            for it in kids.get(parent, []):
                if it.post_id in seen:
                    continue
                seen.add(it.post_id)
                flat.append((it, depth))
                walk(it.post_id, depth + 1)
        walk("0", 0)
        for p in [k for k in kids if k != "0" and k not in ids]:          # a parent that is not in the menu
            for it in kids[p]:
                if it.post_id not in seen:
                    seen.add(it.post_id)
                    flat.append((it, 0))
        ctx = _wpbody.Context()
        ctx.link = self._link_resolver("", ctx)
        rows, used = [], set()
        for it, depth in flat:
            label, addr, problem = self._menu_target(it, ctx)
            if addr is None:
                rep.note("menu", label or it.title or it.post_id, problem + "; the item was not written")
                continue
            label = " ".join(label.replace('"', "”").replace("=", "＝").split()) or addr
            n = 2
            while label in used:
                label = f"{label} ({n})"
                n += 1
            used.add(label)
            addr = addr.replace('"', "%22")
            rows.append((label, addr))
            if depth:
                rep.note("menu", label, "it was a sub item; the menu of the site has one level, so it is listed after its parent")
        if not rows:
            rep.note("menu", names.get(first, first) or "(no name)", "no item could be written")
            return
        path = _site.settings_path(self.folder) or os.path.join(self.folder, "サイト.toml")
        text = ""
        if os.path.exists(path):
            with open(path, "rb") as fh:
                text = fh.read().decode("utf-8")
        text += ("" if not text or text.endswith("\n") else "\n") + ("\n" if text else "") + "[メニュー]\n" + "".join(f'"{l}" = "{a}"\n' for l, a in rows)
        with open(path, "wb") as fh:
            fh.write(text.encode("utf-8"))
        rep.files.append(os.path.basename(path))
        rep.menus = [{"label": l, "link": a} for l, a in rows]


def _norm_url(u: str) -> str:
    """An address without the scheme, the fragment and the last slash, to compare permalinks."""
    sp = urlsplit(u.strip())
    return (sp.netloc.lower() + sp.path.rstrip("/") + ("?" + sp.query if sp.query else "")) if sp.netloc else ""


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
