"""Builds a website from a folder of .md, .adoc and .html pages (`officework.site`).

    from officework import site
    report = site.build("~/site")            # writes ~/site/公開/
    print(report)

or `python -m officework.site build ~/site`.

The pages are turned into HTML by the engine's own HTML export (the one behind
File > Export as Web (HTML), with the Web format `書式/<name>-web.toml`). This module
only adds what a site needs around them: the common header and menu, the front page,
one page per category, the archive, an RSS feed and the links between the pages.

Nothing here touches the network, and nothing depends on the time of the build: the
same folder always gives the same bytes.
"""

from __future__ import annotations

import datetime as _dt
import html as _html
import os
import posixpath
import re
import shutil
import sys
import tempfile
from dataclasses import dataclass, field
from html.parser import HTMLParser
from urllib.parse import quote, unquote, urlsplit
from xml.sax.saxutils import escape as _xml_escape

__all__ = ["Settings", "Page", "Report", "load_settings", "scan", "build"]

SETTINGS_NAMES = ("サイト.toml", "site.toml")
DEFAULT_OUT = "公開"
# Folders that hold no pages: the formats, the templates and the output.
SKIP_DIRS = {"書式", "テンプレート", "__pycache__"}
PAGE_SUFFIXES = (".md", ".adoc", ".html")
MANIFEST = ".site-files"


# ---------------------------------------------------------------- settings


# Every key of the settings file: the Japanese key, its English alias, the default.
_KEYS = {
    "タイトル": ("title", "", str),
    "説明": ("description", "", str),
    "URL": ("url", "", str),
    "言語": ("language", "ja", str),
    "ヘッダー": ("header", "", str),
    "フッター": ("footer", "", str),
    "トップの記事数": ("front_count", 10, int),
    "出力": ("output", DEFAULT_OUT, str),
    "時差": ("timezone", "+0900", str),
}
_ALIASES = {en: ja for ja, (en, _d, _t) in _KEYS.items()}
_ALIASES.update({"menu": "メニュー"})


@dataclass
class Settings:
    title: str = ""
    description: str = ""
    url: str = ""
    language: str = "ja"
    header: str = ""
    footer: str = ""
    front_count: int = 10
    output: str = DEFAULT_OUT
    timezone: str = "+0900"
    # (label, link) in order. None: the default menu is made from the pages.
    menu: list | None = None
    problems: list = field(default_factory=list)


def _mini_toml(text: str) -> dict:
    """The part of TOML that a settings file uses: `key = "text" | number`, `[table]`,
    `# comment`. The keys may be Japanese, as in the files of `書式/` (`tomllib` takes
    only ASCII keys, so it is not used)."""
    out: dict = {}
    cur = out
    for n, raw in enumerate(text.splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        if line.startswith("[") and line.endswith("]"):
            cur = out.setdefault(line[1:-1].strip().strip('"'), {})
            continue
        if "=" not in line:
            raise ValueError(f"line {n}: not a setting: {raw}")
        k, v = line.split("=", 1)
        k, v = k.strip().strip('"'), v.strip()
        if v[:1] in "\"'":
            q = v[0]
            end = v.find(q, 1)
            if end < 0:
                raise ValueError(f"line {n}: the text is not closed")
            cur[k] = v[1:end]
        else:
            v = v.split("#", 1)[0].strip()
            try:
                cur[k] = int(v)
            except ValueError:
                cur[k] = {"true": True, "false": False}.get(v, v)
    return out


def _read_toml(path: str) -> dict:
    with open(path, "rb") as f:
        data = f.read().decode("utf-8")
    return _mini_toml(data)


def settings_path(folder: str) -> str | None:
    for name in SETTINGS_NAMES:
        p = os.path.join(folder, name)
        if os.path.isfile(p):
            return p
    return None


def load_settings(folder: str) -> Settings:
    """Reads `サイト.toml` (or `site.toml`) at the top of the folder. A missing file or a
    missing key gives the default; an unreadable file is reported in `problems`."""
    s = Settings()
    path = settings_path(folder)
    if path is None:
        return s
    try:
        raw = _read_toml(path)
    except Exception as e:  # a broken file must not stop the build
        s.problems.append(f"{os.path.basename(path)}: {e}")
        return s
    for key, value in raw.items():
        ja = _ALIASES.get(key, key)
        if ja == "メニュー":
            if isinstance(value, dict):
                s.menu = [(str(k), str(v)) for k, v in value.items()]
            else:
                s.problems.append(f"{os.path.basename(path)}: メニュー must be a table")
            continue
        if ja not in _KEYS:
            s.problems.append(f"{os.path.basename(path)}: unknown key {key}")
            continue
        attr, _default, typ = _KEYS[ja]
        try:
            setattr(s, attr, typ(value))
        except (TypeError, ValueError):
            s.problems.append(f"{os.path.basename(path)}: {key} has a wrong value")
    s.url = s.url.strip()
    if s.url and not s.url.endswith("/"):
        s.url += "/"
    return s


# ---------------------------------------------------------------- pages


@dataclass
class Page:
    rel: str                  # path of the source under the folder, with "/"
    kind: str                 # "md" | "adoc" | "html"
    title: str = ""
    date: _dt.datetime | None = None
    categories: list = field(default_factory=list)
    draft: bool = False
    body: str = ""            # HTML of the body (title heading included)
    excerpt: str = ""         # the first paragraph, as plain text
    css: str = ""             # the CSS the engine wrote for this page
    untitled: bool = False
    assets: list = field(default_factory=list)  # (path under the folder, bytes) the engine wrote

    @property
    def url(self) -> str:
        """Path of the built page under the output folder."""
        return posixpath.splitext(self.rel)[0] + ".html"

    @property
    def is_article(self) -> bool:
        return self.date is not None


def _parse_date(value) -> _dt.datetime | None:
    if isinstance(value, _dt.datetime):
        return value.replace(tzinfo=None)
    if isinstance(value, _dt.date):
        return _dt.datetime(value.year, value.month, value.day)
    m = re.match(
        r"^\s*(\d{4})[-/.](\d{1,2})[-/.](\d{1,2})(?:[ T]+(\d{1,2}):(\d{2})(?::(\d{2}))?)?", str(value))
    if not m:
        return None
    y, mo, d, h, mi, se = (int(x) if x else 0 for x in m.groups())
    try:
        return _dt.datetime(y, mo, d, h, mi, se)
    except ValueError:
        return None


def _as_list(value) -> list:
    if value is None:
        return []
    if isinstance(value, (list, tuple)):
        items = [str(v) for v in value]
    else:
        items = re.split(r"[,、]", str(value))
    return [i.strip() for i in items if i.strip()]


def _truthy(value) -> bool:
    return str(value).strip().lower() in ("true", "yes", "1", "on", "はい", "真")


def _unquote_yaml(v: str):
    v = v.strip()
    if len(v) >= 2 and v[0] == v[-1] and v[0] in "\"'":
        return v[1:-1]
    if v.startswith("[") and v.endswith("]"):
        return [_unquote_yaml(x) for x in v[1:-1].split(",") if x.strip()]
    return v


def _front_matter(text: str) -> tuple[dict, str]:
    """The `---` block at the top of a Markdown file: (keys, rest). A small subset of YAML:
    `key: value`, `key: [a, b]` and `key:` followed by `- item` lines."""
    if text.startswith("\ufeff"):
        text = text[1:]
    lines = text.split("\n")
    if not lines or lines[0].rstrip() != "---":
        return {}, text
    end = next((i for i in range(1, len(lines)) if lines[i].rstrip() in ("---", "...")), None)
    if end is None:
        return {}, text
    meta: dict = {}
    key = None
    for line in lines[1:end]:
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        m = re.match(r"^\s+-\s+(.*)$", line)
        if m and key is not None:
            if not isinstance(meta.get(key), list):
                meta[key] = []
            meta[key].append(_unquote_yaml(m.group(1)))
            continue
        m = re.match(r"^([^:\s][^:]*):\s*(.*)$", line)
        if m:
            key = m.group(1).strip()
            meta[key] = _unquote_yaml(m.group(2)) if m.group(2).strip() else ""
    return meta, "\n".join(lines[end + 1:])


def _adoc_attributes(text: str) -> dict:
    """The header of an AsciiDoc file: `= Title` and the `:name: value` lines under it."""
    meta: dict = {}
    seen_title = False
    for line in text.lstrip("\ufeff").split("\n"):
        s = line.strip()
        if not s:
            if seen_title or meta:
                break
            continue
        if s.startswith("//"):
            continue
        m = re.match(r"^=\s+(.+)$", s)
        if m and not seen_title and not meta:
            meta["title"] = m.group(1).strip()
            seen_title = True
            continue
        m = re.match(r"^:([^:!]+):\s*(.*)$", s)
        if m:
            meta[m.group(1).strip()] = m.group(2).strip()
            continue
        if not seen_title:
            break  # the text starts without a header
        # otherwise an author or revision line: skip it
    return meta


class _HeadReader(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.title = ""
        self.meta: dict = {}
        self._in_title = False

    def handle_starttag(self, tag, attrs):
        a = dict(attrs)
        if tag == "title":
            self._in_title = True
        elif tag == "meta" and a.get("name") and "content" in a:
            self.meta.setdefault(a["name"].lower(), a["content"])

    def handle_endtag(self, tag):
        if tag == "title":
            self._in_title = False

    def handle_data(self, data):
        if self._in_title:
            self.title += data


def _meta_value(meta: dict, *names):
    lowered = {str(k).lower(): v for k, v in meta.items()}
    for n in names:
        if n.lower() in lowered:
            return lowered[n.lower()]
    return None


def _apply_meta(page: Page, meta: dict, problems: list):
    t = _meta_value(meta, "title", "タイトル", "題名")
    if t:
        page.title = str(t).strip()
    d = _meta_value(meta, "date", "日付")
    if d not in (None, ""):
        page.date = _parse_date(d)
        if page.date is None:
            problems.append(f"{page.rel}: the date '{d}' cannot be read, so the page is a fixed page")
    page.categories = _as_list(_meta_value(meta, "category", "categories", "カテゴリー", "カテゴリ", "分類"))
    page.draft = _truthy(_meta_value(meta, "draft", "下書き") or "")


def _body_of(doc_html: str) -> str:
    m = re.search(r"<body[^>]*>(.*)</body>", doc_html, re.S | re.I)
    return (m.group(1) if m else doc_html).strip("\n") + "\n"


def _excerpt_of(body: str) -> str:
    for m in re.finditer(r"<p[^>]*>(.*?)</p>", body, re.S | re.I):
        text = _html.unescape(re.sub(r"<[^>]+>", "", m.group(1)))
        text = re.sub(r"\s+", " ", text).strip()
        if text and not re.fullmatch(r"\[[^\]]*\]", text):
            return text
    return ""


def _walk(folder: str, out_abs: str):
    """The source files under the folder, sorted: (relative path with "/")."""
    found = []
    for root, dirs, files in os.walk(folder):
        dirs[:] = sorted(d for d in dirs if not d.startswith(".") and d not in SKIP_DIRS
                         and os.path.abspath(os.path.join(root, d)) != out_abs)
        for name in sorted(files):
            if name.startswith("."):
                continue
            rel = os.path.relpath(os.path.join(root, name), folder).replace(os.sep, "/")
            found.append(rel)
    return sorted(found)


class _Stage:
    """A temporary copy of the folder's layout (links to the files) in which the engine
    opens the pages. Pages in a sub-folder see the top `書式` folder in it, so the format
    is found for every page, and the source folder is never written to."""

    def __init__(self, folder: str):
        self.folder = os.path.abspath(folder)
        self.tmp = tempfile.mkdtemp(prefix="officework-site-")
        self.dirs: dict = {}
        self.out = os.path.join(self.tmp, "_out")
        os.makedirs(self.out)

    def close(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    def path_of(self, rel: str) -> str:
        d = posixpath.dirname(rel)
        if d not in self.dirs:
            self.dirs[d] = self._make(d)
        return os.path.join(self.dirs[d], posixpath.basename(rel))

    def _make(self, d: str) -> str:
        src = os.path.join(self.folder, *d.split("/")) if d else self.folder
        dst = os.path.join(self.tmp, "src", *d.split("/")) if d else os.path.join(self.tmp, "src")
        os.makedirs(dst, exist_ok=True)
        for name in os.listdir(src):
            to = os.path.join(dst, name)
            if os.path.lexists(to):
                continue
            self._link(os.path.join(src, name), to)
        fmt = os.path.join(self.folder, "書式")
        to = os.path.join(dst, "書式")
        if os.path.isdir(fmt) and not os.path.lexists(to):
            self._link(fmt, to)
        return dst

    @staticmethod
    def _link(src: str, dst: str):
        try:
            os.symlink(src, dst)
        except OSError:  # no links (Windows without the right): copy a file, skip a folder
            if os.path.isfile(src):
                shutil.copy2(src, dst)

    def to_html(self, rel: str) -> tuple[str, list]:
        """Opens the page with the engine and writes it as the Web format. Returns the
        HTML document and the files the engine wrote beside it (path, bytes)."""
        from officework import Document

        out = os.path.join(self.out, "p")
        shutil.rmtree(out, ignore_errors=True)
        os.makedirs(out)
        target = os.path.join(out, "page.html")
        Document(self.path_of(rel)).save(target)
        with open(target, "rb") as f:
            text = f.read().decode("utf-8")
        extra = []
        for root, _dirs, files in os.walk(out):
            for name in sorted(files):
                p = os.path.join(root, name)
                r = os.path.relpath(p, out).replace(os.sep, "/")
                if r != "page.html":
                    with open(p, "rb") as f:
                        extra.append((r, f.read()))
        return text, extra


def scan(folder: str, settings: Settings | None = None, out: str | None = None,
         problems: list | None = None, _stage: _Stage | None = None) -> list:
    """Reads every page under the folder. Returns the list of `Page` (drafts included;
    `Page.draft` tells them). Pages are sorted by path."""
    folder = os.path.abspath(os.path.expanduser(folder))
    settings = settings or load_settings(folder)
    problems = problems if problems is not None else []
    out_abs = os.path.abspath(out or os.path.join(folder, settings.output))
    own = _stage is None
    stage = _stage or _Stage(folder)
    pages = []
    try:
        settings_name = os.path.basename(settings_path(folder) or "")
        for rel in _walk(folder, out_abs):
            suffix = posixpath.splitext(rel)[1].lower()
            if suffix not in PAGE_SUFFIXES or rel == settings_name:
                continue
            kind = suffix[1:]
            page = Page(rel=rel, kind=kind)
            try:
                with open(os.path.join(folder, *rel.split("/")), "rb") as f:
                    text = f.read().decode("utf-8", errors="replace")
                if kind == "html":
                    head = _HeadReader()
                    head.feed(text)
                    meta = dict(head.meta)
                    meta["title"] = head.title.strip()
                    _apply_meta(page, meta, problems)
                    if not page.categories:
                        page.categories = _as_list(head.meta.get("keywords"))
                    page.body = _body_of(text)
                else:
                    meta = _front_matter(text)[0] if kind == "md" else _adoc_attributes(text)
                    _apply_meta(page, meta, problems)
                    if page.draft:
                        pages.append(page)
                        continue
                    doc_html, extra = stage.to_html(rel)
                    head = _HeadReader()
                    head.feed(doc_html)
                    if not page.title and head.title.strip() and head.title.strip() != "officework":
                        page.title = head.title.strip()
                    if not page.title and kind == "md":
                        h = re.search(r"^#[ \t]+(.+?)[ \t#]*$", _front_matter(text)[1], re.M)
                        if h:
                            page.title = h.group(1).strip()
                    css = re.search(r"<style>\n(.*?)</style>", doc_html, re.S)
                    page.css = css.group(1) if css else ""
                    page.body = _body_of(doc_html)
                    # files the engine wrote beside the page (pictures held inside the file)
                    page_dir = posixpath.dirname(rel)
                    for r, data in extra:
                        page.assets.append((posixpath.join(page_dir, r), data))
            except Exception as e:
                problems.append(f"{rel}: cannot be read: {e}")
                continue
            if not page.title:
                page.untitled = True
                page.title = posixpath.splitext(posixpath.basename(rel))[0]
            page.excerpt = _excerpt_of(page.body)
            pages.append(page)
    finally:
        if own:
            stage.close()
    return pages


# ---------------------------------------------------------------- report


@dataclass
class Report:
    folder: str = ""
    out: str = ""
    built: list = field(default_factory=list)      # paths under out, in the order written
    articles: int = 0
    fixed_pages: int = 0
    categories: list = field(default_factory=list)
    skipped_drafts: list = field(default_factory=list)
    broken_links: list = field(default_factory=list)  # (page, link)
    untitled: list = field(default_factory=list)
    copied: list = field(default_factory=list)     # files copied (pictures and other files)
    removed: list = field(default_factory=list)    # files of an earlier build that are gone now
    warnings: list = field(default_factory=list)

    def __str__(self) -> str:
        lines = [
            f"{self.folder} -> {self.out}",
            f"  pages {len(self.built)} (articles {self.articles}, fixed pages {self.fixed_pages}), "
            f"categories {len(self.categories)}, files copied {len(self.copied)}",
        ]
        for label, items in (("draft skipped", self.skipped_drafts), ("no title", self.untitled),
                             ("removed", self.removed), ("warning", self.warnings)):
            lines += [f"  {label}: {i}" for i in items]
        lines += [f"  broken link: {p} -> {l}" for p, l in self.broken_links]
        return "\n".join(lines)


# ---------------------------------------------------------------- rendering


_TEXT = {
    "ja": {"home": "ホーム", "archive": "記事一覧", "categories": "カテゴリー", "latest": "新着記事",
           "more": "すべての記事", "category": "カテゴリー: {}", "articles": "{} 件", "powered": ""},
    "en": {"home": "Home", "archive": "Archive", "categories": "Categories", "latest": "Latest articles",
           "more": "All articles", "category": "Category: {}", "articles": "{}", "powered": ""},
}

SITE_CSS = """
/* the common header, menu and lists of the site */
.site-header { border-bottom: 1px solid #d0d7de; margin-bottom: 1.5em; padding-bottom: .6em }
.site-title { font-size: 1.6em; font-weight: bold }
.site-title a { color: inherit; text-decoration: none }
.site-text { color: #57606a; margin-top: .2em }
.site-nav { margin-top: .6em }
.site-nav a { margin-right: 1.2em }
.post-meta { color: #57606a; font-size: .9em }
.post-meta a { margin-left: .5em }
.post-list { list-style: none; padding: 0 }
.post-list li { margin-bottom: 1.2em }
.post-list .post-title { font-size: 1.15em; font-weight: bold }
.post-list .post-excerpt { margin: .2em 0 0 }
.archive-year { margin-top: 1.5em }
.site-footer { border-top: 1px solid #d0d7de; margin-top: 2em; padding-top: .6em; color: #57606a; font-size: .9em }
body { max-width: 52em; margin: 0 auto; padding: 1em }
"""


def _words(language: str) -> dict:
    return _TEXT["ja"] if language.lower().startswith("ja") else _TEXT["en"]


def _esc(s: str) -> str:
    return _html.escape(s, quote=True)


def _href(page_url: str, target: str, fragment: str = "") -> str:
    """The link from the page at `page_url` to `target` (both paths under the output)."""
    rel = posixpath.relpath(target, posixpath.dirname(page_url) or ".")
    return quote(rel, safe="/-_.~") + fragment


def _slug(name: str) -> str:
    return re.sub(r"[\\/:*?\"<>|\s]+", "-", name).strip("-") or "_"


def _is_external(link: str) -> bool:
    """A link that leaves the site (or stays in the page). The engine writes a link to
    another file as `#name.adoc`; that one is not external."""
    sp = urlsplit(link)
    if sp.scheme or sp.netloc:
        return True
    if link.startswith("#"):
        return not re.match(r"^#.+\.(md|adoc|html?)$", link)
    return False


class _Builder:
    def __init__(self, folder: str, settings: Settings, pages: list, report: Report):
        self.folder = folder
        self.s = settings
        self.pages = pages
        self.r = report
        self.words = _words(settings.language)
        self.files: dict = {}          # path under the output -> bytes
        self.copies: dict = {}         # path under the output -> source path
        self.page_urls = {p.rel: p for p in pages}
        self.articles = sorted((p for p in pages if p.is_article),
                               key=lambda p: (-p.date.timestamp(), p.rel))
        self.fixed = [p for p in pages if not p.is_article]
        cats: dict = {}
        for p in self.articles:
            for c in p.categories:
                cats.setdefault(c, []).append(p)
        self.cats = dict(sorted(cats.items()))
        self.css_files: dict = {}      # css text -> file name under the output

    # --- shared parts

    def site_title(self) -> str:
        return self.s.title or self.words["home"]

    def menu(self) -> list:
        """(label, target path under the output or external link)."""
        if self.s.menu is not None:
            return list(self.s.menu)
        items = [(self.words["home"], "index.html"), (self.words["archive"], "archive.html")]
        for p in self.fixed:
            if "/" not in p.rel and p.url != "index.html":
                items.append((p.title, p.url))
        return items

    def css_for(self, css: str) -> str:
        if css not in self.css_files:
            n = len(self.css_files)
            self.css_files[css] = "style.css" if n == 0 else f"style-{n + 1}.css"
        return self.css_files[css]

    def wrap(self, url: str, title: str, inner: str, css: str, description: str = "") -> str:
        w = self.words
        nav = []
        for label, link in self.menu():
            nav.append(f'<a href="{_esc(self._menu_href(url, link))}">{_esc(label)}</a>')
        head_text = f'<div class="site-text">{_esc(self.s.header)}</div>\n' if self.s.header else ""
        foot = f'<footer class="site-footer">{_esc(self.s.footer)}</footer>\n' if self.s.footer else ""
        full_title = title if not self.s.title or title == self.s.title else f"{title} - {self.s.title}"
        feed = (f'<link rel="alternate" type="application/rss+xml" title="{_esc(self.site_title())}" '
                f'href="{_esc(_href(url, "feed.xml"))}">\n')
        desc = f'<meta name="description" content="{_esc(description)}">\n' if description else ""
        return (
            f'<!DOCTYPE html>\n<html lang="{_esc(self.s.language)}">\n<head>\n<meta charset="utf-8">\n'
            f'<meta name="viewport" content="width=device-width, initial-scale=1">\n'
            f"<title>{_esc(full_title)}</title>\n{desc}"
            f'<link rel="stylesheet" href="{_esc(_href(url, self.css_for(css)))}">\n{feed}</head>\n<body>\n'
            f'<header class="site-header">\n'
            f'<div class="site-title"><a href="{_esc(_href(url, "index.html"))}">{_esc(self.site_title())}</a></div>\n'
            f'{head_text}<nav class="site-nav">{" ".join(nav)}</nav>\n</header>\n'
            f"<main>\n{inner}</main>\n{foot}</body>\n</html>\n"
        )

    def _menu_href(self, url: str, link: str) -> str:
        link = link.strip()
        if _is_external(link) or link.startswith("/"):
            return link
        path, frag = (link.split("#", 1) + [""])[:2]
        path = re.sub(r"\.(md|adoc)$", ".html", path, flags=re.I)
        return _href(url, posixpath.normpath(path or "index.html"), "#" + frag if frag else "")

    def meta_line(self, page: Page, url: str) -> str:
        cats = "".join(
            f'<a href="{_esc(_href(url, "category/" + _slug(c) + ".html"))}">{_esc(c)}</a>'
            for c in page.categories)
        return (f'<p class="post-meta"><time datetime="{page.date.strftime("%Y-%m-%d")}">'
                f'{page.date.strftime("%Y-%m-%d")}</time>{cats}</p>\n')

    def post_list(self, url: str, posts: list, excerpts: bool = True) -> str:
        out = ['<ul class="post-list">\n']
        for p in posts:
            href = _href(url, p.url)
            cats = ""
            out.append(
                f'<li><div class="post-title"><a href="{_esc(href)}">{_esc(p.title)}</a></div>'
                f'<div class="post-meta">{p.date.strftime("%Y-%m-%d")}{cats}</div>')
            if excerpts and p.excerpt:
                out.append(f'<p class="post-excerpt">{_esc(p.excerpt)}</p>')
            out.append("</li>\n")
        out.append("</ul>\n")
        return "".join(out)

    # --- pages

    def rewrite(self, page: Page, body: str) -> str:
        """Rewrites the links of a page to `.html` and notes the files it points at."""
        base_dir = posixpath.dirname(page.rel)

        def fix(m):
            attr, quote_ch, link = m.group(1), m.group(2), m.group(3)
            raw = _html.unescape(link)
            if raw == "" or (_is_external(raw)):
                return m.group(0)
            if raw.startswith("#"):
                # the engine writes the xref to another file as `#name.adoc`
                if not re.match(r"^#.+\.(md|adoc|html?)$", raw):
                    return m.group(0)
                raw = raw[1:]
            sp = urlsplit(raw)
            path = unquote(sp.path)
            frag = "#" + sp.fragment if sp.fragment else ""
            if path.startswith("/"):
                return m.group(0)
            target = posixpath.normpath(posixpath.join(base_dir, path))
            if target.startswith(".."):
                self.r.broken_links.append((page.rel, raw))
                return m.group(0)
            low = target.lower()
            if low.endswith((".md", ".adoc")) or low.endswith((".html", ".htm")):
                other = self.page_urls.get(target)
                if other is not None and not other.draft:
                    new = posixpath.relpath(other.url, base_dir or ".")
                    return f'{attr}={quote_ch}{_esc(quote(new, safe="/-_.~"))}{frag}{quote_ch}'
                if other is not None and other.draft:
                    self.r.broken_links.append((page.rel, raw + " (draft)"))
                else:
                    self.r.broken_links.append((page.rel, raw))
                return m.group(0)
            src = os.path.join(self.folder, *target.split("/"))
            if os.path.isfile(src):
                self.copies[target] = src
            elif attr.lower() == "src" or "." in posixpath.basename(target):
                self.r.broken_links.append((page.rel, raw))
            return m.group(0)

        return re.sub(r'\b(href|src)=(["\'])(.*?)\2', fix, body, flags=re.S | re.I)

    def build_page(self, page: Page):
        url = page.url
        body = self.rewrite(page, page.body)
        if page.is_article:
            meta = self.meta_line(page, url)
            if "</h1>" in body:
                body = body.replace("</h1>", "</h1>\n" + meta.rstrip("\n"), 1)
            else:
                body = meta + body
        inner = f'<article class="{"post" if page.is_article else "page"}">\n{body}</article>\n'
        css = page.css or self.default_css
        self.files[url] = self.wrap(url, page.title, inner, css, page.excerpt).encode("utf-8")
        for rel, data in page.assets:
            self.files.setdefault(rel, data)

    def build_lists(self):
        w = self.words
        user_urls = {p.url for p in self.pages if not p.draft}
        title = self.site_title()
        # the front page
        if "index.html" in user_urls:
            self.r.warnings.append("index.html comes from the page index; the front page is not made")
        else:
            posts = self.articles[: max(self.s.front_count, 0)]
            inner = ""
            if self.s.description:
                inner += f"<p>{_esc(self.s.description)}</p>\n"
            inner += f'<h2>{_esc(w["latest"])}</h2>\n' + self.post_list("index.html", posts)
            if len(self.articles) > len(posts):
                inner += f'<p><a href="archive.html">{_esc(w["more"])}</a></p>\n'
            self.files["index.html"] = self.wrap(
                "index.html", title, inner, self.default_css, self.s.description).encode("utf-8")
        # the archive
        if "archive.html" in user_urls:
            self.r.warnings.append("archive.html comes from a page; the archive is not made")
        else:
            inner = f'<h1>{_esc(w["archive"])}</h1>\n'
            if self.cats:
                inner += f'<h2>{_esc(w["categories"])}</h2>\n<ul>\n'
                for c, posts in self.cats.items():
                    inner += (f'<li><a href="{_esc("category/" + quote(_slug(c)) + ".html")}">{_esc(c)}</a> '
                              f'({_esc(w["articles"].format(len(posts)))})</li>\n')
                inner += "</ul>\n"
            years: dict = {}
            for p in self.articles:
                years.setdefault(p.date.year, []).append(p)
            for y in sorted(years, reverse=True):
                inner += f'<h2 class="archive-year">{y}</h2>\n' + self.post_list("archive.html", years[y], False)
            self.files["archive.html"] = self.wrap(
                "archive.html", w["archive"], inner, self.default_css).encode("utf-8")
        # one page per category
        for c, posts in self.cats.items():
            url = f"category/{_slug(c)}.html"
            if url in user_urls or url in self.files:
                self.r.warnings.append(f"{url} already exists; the category {c} has no page")
                continue
            inner = f'<h1>{_esc(w["category"].format(c))}</h1>\n' + self.post_list(url, posts)
            self.files[url] = self.wrap(url, w["category"].format(c), inner, self.default_css).encode("utf-8")
        self.r.categories = list(self.cats)

    def rfc822(self, d: _dt.datetime) -> str:
        days = ("Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun")
        months = ("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")
        tz = self.s.timezone if re.fullmatch(r"[+-]\d{4}", self.s.timezone) else "+0000"
        return (f"{days[d.weekday()]}, {d.day:02d} {months[d.month - 1]} {d.year} "
                f"{d.hour:02d}:{d.minute:02d}:{d.second:02d} {tz}")

    def feed(self):
        base = self.s.url
        if not base:
            self.r.warnings.append("URL is not set in the settings: feed.xml has relative links")

        def absolute(path: str) -> str:
            return base + quote(path, safe="/-_.~")

        x = _xml_escape
        lines = ['<?xml version="1.0" encoding="UTF-8"?>',
                 '<rss version="2.0" xmlns:atom="http://www.w3.org/2005/Atom">', "<channel>",
                 f"<title>{x(self.site_title())}</title>",
                 f"<link>{x(base or './')}</link>",
                 f"<description>{x(self.s.description or self.site_title())}</description>",
                 f"<language>{x(self.s.language)}</language>"]
        if base:
            lines.append(f'<atom:link href="{x(absolute("feed.xml"))}" rel="self" type="application/rss+xml"/>')
        if self.articles:
            lines.append(f"<lastBuildDate>{self.rfc822(self.articles[0].date)}</lastBuildDate>")
        for p in self.articles[: max(self.s.front_count, 20)]:
            link = absolute(p.url)
            lines += ["<item>", f"<title>{x(p.title)}</title>", f"<link>{x(link)}</link>",
                      f'<guid isPermaLink="true">{x(link)}</guid>',
                      f"<pubDate>{self.rfc822(p.date)}</pubDate>"]
            lines += [f"<category>{x(c)}</category>" for c in p.categories]
            lines += [f"<description>{x(p.excerpt)}</description>", "</item>"]
        lines += ["</channel>", "</rss>", ""]
        self.files["feed.xml"] = "\n".join(lines).encode("utf-8")


def _default_css(stage: _Stage) -> str:
    """The CSS of the Web format a page gets when it names no format of its own."""
    from officework import Document

    d = os.path.join(stage.tmp, "src", "_default")
    os.makedirs(d, exist_ok=True)
    fmt = os.path.join(stage.folder, "書式")
    if os.path.isdir(fmt) and not os.path.lexists(os.path.join(d, "書式")):
        stage._link(fmt, os.path.join(d, "書式"))
    src = os.path.join(d, "default.md")
    with open(src, "w", encoding="utf-8") as f:
        f.write("---\ntitle: x\n---\ntext\n")
    target = os.path.join(stage.out, "default.html")
    Document(src).save(target)
    with open(target, "rb") as f:
        m = re.search(r"<style>\n(.*?)</style>", f.read().decode("utf-8"), re.S)
    return m.group(1) if m else ""


def build(folder: str, out: str | None = None) -> Report:
    """Builds the site in `folder` into `out` (default: the `出力` setting, `公開` under the
    folder). Returns a `Report`. The build reads and writes files only; it never uses
    the network, and building twice without a change gives the same bytes."""
    folder = os.path.abspath(os.path.expanduser(folder))
    if not os.path.isdir(folder):
        raise NotADirectoryError(folder)
    s = load_settings(folder)
    out_dir = os.path.abspath(os.path.expanduser(out)) if out else os.path.abspath(
        os.path.join(folder, s.output))
    if out_dir == folder:
        raise ValueError("the output folder must not be the site folder itself")
    r = Report(folder=folder, out=out_dir)
    r.warnings += s.problems
    stage = _Stage(folder)
    try:
        pages = scan(folder, s, out_dir, r.warnings, stage)
        default_css = _default_css(stage)
    finally:
        stage.close()
    r.skipped_drafts = [p.rel for p in pages if p.draft]
    pages = [p for p in pages if not p.draft]
    r.untitled = [p.rel for p in pages if p.untitled]
    r.articles = sum(1 for p in pages if p.is_article)
    r.fixed_pages = len(pages) - r.articles

    b = _Builder(folder, s, pages, r)
    b.default_css = default_css
    # build the pages in a fixed order: all css names are decided by it
    b.css_for(default_css)
    for p in pages:
        b.build_page(p)
    b.build_lists()
    b.feed()
    for css, name in b.css_files.items():
        b.files[name] = (css + SITE_CSS).encode("utf-8")
    for rel, src in sorted(b.copies.items()):
        if rel in b.files:
            continue
        with open(src, "rb") as f:
            b.files[rel] = f.read()
        r.copied.append(rel)
    r.broken_links = sorted(set(r.broken_links))
    _write(out_dir, b.files, r)
    r.built = sorted(k for k in b.files if k.endswith(".html"))
    return r


def _write(out_dir: str, files: dict, report: Report):
    """Writes the files; removes the files of the earlier build that this one did not
    write. Files that the build never wrote are left alone."""
    os.makedirs(out_dir, exist_ok=True)
    manifest = os.path.join(out_dir, MANIFEST)
    old = []
    if os.path.isfile(manifest):
        with open(manifest, "r", encoding="utf-8") as f:
            old = [l for l in f.read().split("\n") if l]
    for rel in sorted(files):
        path = os.path.join(out_dir, *rel.split("/"))
        os.makedirs(os.path.dirname(path), exist_ok=True)
        if os.path.isfile(path):
            with open(path, "rb") as f:
                if f.read() == files[rel]:
                    continue  # unchanged: keep the file (and its time) as it is
        with open(path, "wb") as f:
            f.write(files[rel])
    for rel in old:
        if rel not in files:
            path = os.path.join(out_dir, *rel.split("/"))
            if os.path.isfile(path) and os.path.abspath(path).startswith(os.path.abspath(out_dir)):
                os.remove(path)
                report.removed.append(rel)
                d = os.path.dirname(path)
                while d != os.path.abspath(out_dir) and os.path.isdir(d) and not os.listdir(d):
                    os.rmdir(d)
                    d = os.path.dirname(d)
    with open(manifest, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(sorted(files)) + "\n")


def main(argv: list | None = None) -> int:
    argv = list(sys.argv[1:] if argv is None else argv)
    if len(argv) < 2 or argv[0] != "build":
        print("usage: python -m officework.site build <folder> [--out <folder>]", file=sys.stderr)
        return 2
    folder, out = argv[1], None
    if "--out" in argv:
        i = argv.index("--out")
        out = argv[i + 1] if i + 1 < len(argv) else None
        if out is None:
            print("--out needs a folder", file=sys.stderr)
            return 2
    try:
        report = build(folder, out)
    except (OSError, ValueError) as e:
        print(f"error: {e}", file=sys.stderr)
        return 1
    print(report)
    return 0


if __name__ == "__main__":
    sys.exit(main())
