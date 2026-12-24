"""Builds a website from a folder of .md, .adoc and .html pages (`officepress`).

    from officepress import site
    report = site.build("~/site")            # writes ~/site/公開/
    print(report)

or `python -m officepress build ~/site`.

The pages are turned into HTML by the engine's own HTML export (the one behind
File > Export as Web (HTML), with the Web format `書式/<name>-web.toml`). This module
only adds what a site needs around them: the common header and menu, the front page,
one page per category, the archive, an RSS feed and the links between the pages.

Nothing here touches the network. The same folder and the same `now` always give the same
bytes. `now` is the time that decides which articles are published: an article dated 60 seconds
or more after `now` is scheduled and is left out until a later build (see `is_scheduled`).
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
# ごみ箱 holds deleted articles and コメント holds the comment files: neither is a page of the site.
SKIP_DIRS = {"書式", "テンプレート", "デザイン", "ごみ箱", "コメント", "__pycache__"}
DESIGN_DIR = "デザイン"
# The templates in the design folder: the kind of page -> file name.
DESIGN_FILES = {"page": "ページ.html", "top": "トップ.html", "category": "カテゴリー.html",
                "archive": "記事一覧.html"}
# The description of the design for AI (made by `officepress design-use`): it is not published.
DESIGN_NOTES = "AI向けの説明.md"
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
    # The site app (`_siteops.py`): the server, the publish target, the article folder.
    "リポジトリー": ("repo", "", str),
    "作業コピー": ("work_copy", "", str),
    "サーバーのPython": ("server_python", "python3", str),
    "公開先": ("target", "folder", str),
    "公開フォルダー": ("target_folder", "", str),
    "Cloudflareのプロジェクト": ("cloudflare_project", "", str),
    "記事のフォルダー": ("article_folder", "記事", str),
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
    repo: str = ""
    work_copy: str = ""
    server_python: str = "python3"
    target: str = "folder"
    target_folder: str = ""
    cloudflare_project: str = ""
    article_folder: str = "記事"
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
    scheduled: bool = False   # not a draft, but dated after the time of the build (`is_scheduled`)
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


SCHEDULE_SECONDS = 60     # WordPress: wp_insert_post makes a post `future` from 60 seconds ahead


def site_now(settings, now=None) -> _dt.datetime:
    """The time of the build as a local time of the site, without a time zone, to compare with
    the dates of the articles (which are local times of the `時差` setting). `now` is a
    `datetime` or None (the present time). A `datetime` with a time zone is converted to the
    site's; one without is taken as the site's local time already."""
    m = re.fullmatch(r"([+-])(\d{2})(\d{2})", settings.timezone or "")
    off = _dt.timedelta(hours=int(m.group(2)), minutes=int(m.group(3))) * (-1 if m and m.group(1) == "-" else 1) \
        if m else _dt.timedelta(0)
    if now is None:
        now = _dt.datetime.now(_dt.timezone.utc)
    if now.tzinfo is not None:
        now = now.astimezone(_dt.timezone(off)).replace(tzinfo=None)
    return now


def is_scheduled(date, now_local: _dt.datetime) -> bool:
    """True if an article dated `date` waits for its time: it is 60 seconds or more after
    `now_local` (the two cases of WordPress's `wpPublishPost.php`: ten million seconds ahead is
    scheduled, 59 seconds ahead is published)."""
    return date is not None and (date - now_local).total_seconds() >= SCHEDULE_SECONDS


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
        self.tmp = tempfile.mkdtemp(prefix="officepress-site-")
        self.dirs: dict = {}
        self.out = os.path.join(self.tmp, "_out")
        os.makedirs(self.out)

    def close(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    def path_of(self, rel: str) -> str:
        return os.path.join(self._dir(posixpath.dirname(rel)), posixpath.basename(rel))

    def _dir(self, d: str) -> str:
        if d not in self.dirs:
            if d:
                self._dir(posixpath.dirname(d))
            self.dirs[d] = self._make(d)
        return self.dirs[d]

    def _make(self, d: str) -> str:
        src = os.path.join(self.folder, *d.split("/")) if d else self.folder
        dst = os.path.join(self.tmp, "src", *d.split("/")) if d else os.path.join(self.tmp, "src")
        # The folder above has a link to this one. Without a folder of its own, the link to
        # `書式` below would be written through it into the source folder
        if os.path.islink(dst):
            os.unlink(dst)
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
            elif os.path.basename(src) == "書式":     # the pages need it to have their look
                shutil.copytree(src, dst)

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
         problems: list | None = None, _stage: _Stage | None = None, now=None) -> list:
    """Reads every page under the folder. Returns the list of `Page` (drafts and scheduled
    articles included; `Page.draft` and `Page.scheduled` tell them, and their bodies are not
    made). `now` is the time of the build (see `site_now`; default the present time). Pages
    are sorted by path."""
    folder = os.path.abspath(os.path.expanduser(folder))
    settings = settings or load_settings(folder)
    problems = problems if problems is not None else []
    out_abs = os.path.abspath(out or os.path.join(folder, settings.output))
    now_local = site_now(settings, now)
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
                    page.scheduled = not page.draft and is_scheduled(page.date, now_local)
                    page.body = _body_of(text)
                else:
                    meta = _front_matter(text)[0] if kind == "md" else _adoc_attributes(text)
                    _apply_meta(page, meta, problems)
                    page.scheduled = not page.draft and is_scheduled(page.date, now_local)
                    if page.draft or page.scheduled:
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
    scheduled: list = field(default_factory=list)   # articles that wait for their date, by date
    next_scheduled: str = ""                        # the nearest of those dates, "YYYY-MM-DD HH:MM:SS" ("" if none)
    broken_links: list = field(default_factory=list)  # (page, link)
    untitled: list = field(default_factory=list)
    copied: list = field(default_factory=list)     # files copied (pictures and other files)
    removed: list = field(default_factory=list)    # files of an earlier build that are gone now
    warnings: list = field(default_factory=list)
    unknown_marks: list = field(default_factory=list)  # "template: {name}" left as written

    def __str__(self) -> str:
        lines = [
            f"{self.folder} -> {self.out}",
            f"  pages {len(self.built)} (articles {self.articles}, fixed pages {self.fixed_pages}), "
            f"categories {len(self.categories)}, files copied {len(self.copied)}",
        ]
        for label, items in (("draft skipped", self.skipped_drafts), ("scheduled", self.scheduled),
                             ("no title", self.untitled),
                             ("removed", self.removed), ("warning", self.warnings),
                             ("unknown mark", self.unknown_marks)):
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


# ---------------------------------------------------------------- design (templates)

# A mark is `{name}` as in the form templates (`engine/src/fill.rs`): a name without white
# space. `{{name}}` is read too. Names with `:` or `;` are CSS, not marks.
_MARK = re.compile(r"\{\{([^{}\s:;]+)\}\}|\{([^{}\s:;]+)\}")
_UNIT_TAGS = ("li", "tr", "article", "section", "div")
_VOID = {"area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr"}
_TAG = re.compile(r"<(/?)([a-zA-Z][a-zA-Z0-9]*)\b[^>]*?(/?)>|<!--.*?-->", re.S)
_RAW = re.compile(r"<(style|script)\b.*?</\1\s*>", re.S | re.I)


def _raw_spans(text: str) -> list:
    return [(m.start(), m.end()) for m in _RAW.finditer(text)]


def _in(spans: list, i: int) -> bool:
    return any(a <= i < b for a, b in spans)


def _find_units(text: str, groups: set) -> list:
    """The parts of the template that repeat: (start, end, group). A part is the nearest
    `<li>`, `<tr>`, `<article>`, `<section>` or `<div>` around a mark `{group.item}`."""
    raw = _raw_spans(text)
    stack: list = []   # (tag, start)
    elements: list = []  # (start, end, tag)
    for m in _TAG.finditer(text):
        if m.group(2) is None or _in(raw, m.start()):
            continue
        tag = m.group(2).lower()
        if tag in _VOID or m.group(3):
            continue
        if not m.group(1):
            stack.append((tag, m.start()))
        else:
            for i in range(len(stack) - 1, -1, -1):
                if stack[i][0] == tag:
                    elements.append((stack[i][1], m.end(), tag))
                    del stack[i:]
                    break
    units: dict = {}
    for m in _MARK.finditer(text):
        name = m.group(1) or m.group(2)
        if "." not in name or _in(raw, m.start()):
            continue
        group = name.split(".", 1)[0]
        if group not in groups:
            continue
        best = None
        for a, b, tag in elements:
            if tag in _UNIT_TAGS and a <= m.start() and m.end() <= b:
                if best is None or a >= best[0]:
                    best = (a, b)
        if best:
            units[best] = group
    out = []
    for (a, b), g in sorted(units.items()):
        if not any(x <= a and b <= y and (x, y) != (a, b) for (x, y) in units):  # outermost only
            out.append((a, b, g))
    return out


def _subst(text: str, lookup, unknown: set) -> str:
    """Puts the values into the marks in one pass (a value is never read as a mark).
    A mark that has no value is left as written and noted."""
    raw = _raw_spans(text)

    def one(m):
        if _in(raw, m.start()):
            return m.group(0)
        name = m.group(1) or m.group(2)
        v = lookup(name)
        if v is None:
            unknown.add(name)
            return m.group(0)
        return v

    return _MARK.sub(one, text)


def _fill_template(text: str, scalars: dict, groups: dict, unknown: set) -> str:
    """`scalars`: name -> text. `groups`: group -> list of {item: text}. The part around
    a `{group.item}` is repeated once for each item (nothing, if the group is empty)."""
    results: list = []
    out, pos = [], 0
    for a, b, g in _find_units(text, set(groups)):
        if a < pos:
            continue
        piece = text[a:b]
        parts = []
        for item in groups[g]:
            def look(name, item=item, g=g):
                if name.startswith(g + "."):
                    return item.get(name.split(".", 1)[1])
                return scalars.get(name)
            parts.append(_subst(piece, look, unknown))
        out.append(text[pos:a])
        out.append(f"\x00{len(results)}\x00")
        results.append("".join(parts))
        pos = b
    out.append(text[pos:])
    filled = _subst("".join(out), scalars.get, unknown)
    return re.sub(r"\x00(\d+)\x00", lambda m: results[int(m.group(1))], filled)


def _root_relative_links(text: str, url: str) -> str:
    """Links in a template are written from the top of the site (`href="style.css"`).
    Makes them work from the page at `url` (a sub-folder page gets `../style.css`)."""
    def fix(m):
        attr, q, link = m.group(1), m.group(2), m.group(3)
        if "{" in link or link == "" or _is_external(link) or link.startswith("/"):
            return m.group(0)
        sp = urlsplit(link)
        path = posixpath.normpath(unquote(sp.path))
        path = re.sub(r"\.(md|adoc)$", ".html", path, flags=re.I)
        new = quote(posixpath.relpath(path, posixpath.dirname(url) or "."), safe="/-_.~")
        frag = "#" + sp.fragment if sp.fragment else ""
        return f"{attr}={q}{new}{frag}{q}"

    raw = _raw_spans(text)
    return re.sub(r'\b(href|src)=(["\'])(.*?)\2',
                  lambda m: m.group(0) if _in(raw, m.start()) else fix(m), text, flags=re.S | re.I)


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
        self.design: dict = {}         # kind -> template text (the folder デザイン/)
        self.css_base = "style"
        self.unknown: set = set()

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
            self.css_files[css] = f"{self.css_base}.css" if n == 0 else f"{self.css_base}-{n + 1}.css"
        return self.css_files[css]

    def _article_item(self, p: Page, url: str) -> dict:
        return {"題名": _esc(p.title), "リンク": _esc(_href(url, p.url)), "日付": p.date.strftime("%Y-%m-%d"),
                "説明": _esc(p.excerpt), "カテゴリー": self._cat_links(p, url)}

    def _cat_links(self, p: Page, url: str) -> str:
        return " ".join(f'<a href="{_esc(_href(url, "category/" + _slug(c) + ".html"))}">{_esc(c)}</a>'
                        for c in p.categories)

    def design_render(self, url, kind, title, content, css, page, description, extra):
        """Fills the template of the design folder for this kind of page, or None."""
        name = DESIGN_FILES.get(kind, DESIGN_FILES["page"])
        tpl = self.design.get(kind) or self.design.get("page")
        if tpl is None:
            return None
        if self.design.get(kind) is None:
            name = DESIGN_FILES["page"]
        w = self.words
        menu = [(label, self._menu_href(url, link)) for label, link in self.menu()]
        full_title = title if not self.s.title or title == self.s.title else f"{title} - {self.s.title}"
        base = self.s.url
        scalars = {
            "サイトの題名": _esc(self.site_title()), "サイトの説明": _esc(self.s.description),
            "ヘッダー": _esc(self.s.header), "フッター": _esc(self.s.footer), "言語": _esc(self.s.language),
            "メニュー": "\n".join(f'<a href="{_esc(h)}">{_esc(l)}</a>' for l, h in menu),
            "題名": _esc(title), "窓の題名": _esc(full_title), "本文": content,
            "日付": page.date.strftime("%Y-%m-%d") if page and page.is_article else "",
            "カテゴリー": self._cat_links(page, url) if page else "",
            "説明": _esc(description),
            "アドレス": _esc((base + quote(url, safe="/-_.~")) if base else _href(url, url)),
            "ルート": _esc(posixpath.relpath(".", posixpath.dirname(url) or ".") + "/"
                          if posixpath.dirname(url) else ""),
            "本文のCSS": _esc(_href(url, self.css_for(css))), "フィードのリンク": _esc(_href(url, "feed.xml")),
        }
        scalars.update(extra.get("scalars", {}))
        latest = self.articles[: max(self.s.front_count, 0)]
        groups = {
            "メニュー": [{"ラベル": _esc(l), "リンク": _esc(h)} for l, h in menu],
            "記事": [self._article_item(p, url) for p in extra.get("posts", latest)],
            "カテゴリー一覧": [{"名前": _esc(c), "リンク": _esc(_href(url, "category/" + _slug(c) + ".html")),
                            "件数": str(len(ps))} for c, ps in self.cats.items()],
        }
        unknown: set = set()
        text = _root_relative_links(tpl, url)
        text = _fill_template(text, scalars, groups, unknown)
        for n in sorted(unknown):
            self.unknown.add(f"{DESIGN_DIR}/{name}: {{{n}}}")
        return text

    def wrap(self, url: str, title: str, inner: str, css: str, description: str = "",
             kind: str = "page", content: str | None = None, page: Page | None = None,
             extra: dict | None = None) -> str:
        done = self.design_render(url, kind, title, inner if content is None else content, css, page,
                                  description, extra or {})
        if done is not None:
            return done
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
        self.files[url] = self.wrap(url, page.title, inner, css, page.excerpt, "page",
                                    self.rewrite(page, page.body), page).encode("utf-8")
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
                "index.html", title, inner, self.default_css, self.s.description, "top",
                extra={"posts": posts}).encode("utf-8")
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
                "archive.html", w["archive"], inner, self.default_css, kind="archive",
                extra={"posts": self.articles}).encode("utf-8")
        # one page per category
        for c, posts in self.cats.items():
            url = f"category/{_slug(c)}.html"
            if url in user_urls or url in self.files:
                self.r.warnings.append(f"{url} already exists; the category {c} has no page")
                continue
            inner = f'<h1>{_esc(w["category"].format(c))}</h1>\n' + self.post_list(url, posts)
            self.files[url] = self.wrap(
                url, w["category"].format(c), inner, self.default_css, kind="category",
                extra={"posts": posts, "scalars": {"カテゴリー": _esc(c)}}).encode("utf-8")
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


def _load_design(folder: str, b: _Builder, r: Report) -> list:
    """Reads the templates of `デザイン/` into the builder. Returns the other files of the
    folder (CSS, pictures...) as (path under the output, source path)."""
    root = os.path.join(folder, DESIGN_DIR)
    if not os.path.isdir(root):
        return []
    for kind, name in DESIGN_FILES.items():
        p = os.path.join(root, name)
        if os.path.isfile(p):
            with open(p, "rb") as f:
                b.design[kind] = f.read().decode("utf-8")
    if b.design and "page" not in b.design:
        r.warnings.append(f"{DESIGN_DIR}/{DESIGN_FILES['page']} is missing: the pages use the built-in layout")
    if "page" in b.design:
        b.css_base = "content"
    files = []
    for rel in _walk(root, ""):
        if rel in DESIGN_FILES.values() or rel == DESIGN_NOTES:
            continue
        files.append((rel, os.path.join(root, *rel.split("/"))))
    return files


def build(folder: str, out: str | None = None, now=None) -> Report:
    """Builds the site in `folder` into `out` (default: the `出力` setting, `公開` under the
    folder). Returns a `Report`. The build reads and writes files only; it never uses
    the network, and building twice without a change gives the same bytes for the same `now`.

    `now` (a `datetime`; default the present time) decides which articles are published: one
    dated 60 seconds or more after `now` is scheduled. It is left out, listed in
    `Report.scheduled`, and the nearest date is `Report.next_scheduled`. A `now` without a time
    zone is a local time of the site (the `時差` setting)."""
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
        pages = scan(folder, s, out_dir, r.warnings, stage, now)
        default_css = _default_css(stage)
    finally:
        stage.close()
    r.skipped_drafts = [p.rel for p in pages if p.draft]
    waiting = sorted((p for p in pages if p.scheduled), key=lambda p: (p.date, p.rel))
    r.scheduled = [p.rel for p in waiting]
    r.next_scheduled = waiting[0].date.strftime("%Y-%m-%d %H:%M:%S") if waiting else ""
    pages = [p for p in pages if not p.draft and not p.scheduled]
    r.untitled = [p.rel for p in pages if p.untitled]
    r.articles = sum(1 for p in pages if p.is_article)
    r.fixed_pages = len(pages) - r.articles

    b = _Builder(folder, s, pages, r)
    b.default_css = default_css
    design_files = _load_design(folder, b, r)
    # build the pages in a fixed order: all css names are decided by it
    b.css_for(default_css)
    for p in pages:
        b.build_page(p)
    b.build_lists()
    b.feed()
    for css, name in b.css_files.items():
        b.files[name] = (css + ("" if "page" in b.design else SITE_CSS)).encode("utf-8")
    for rel, src in design_files:
        if rel in b.files:
            r.warnings.append(f"{DESIGN_DIR}/{rel} replaces the file the build made at the same path")
        with open(src, "rb") as f:
            b.files[rel] = f.read()
        r.copied.append(rel)
    for rel, src in sorted(b.copies.items()):
        if rel in b.files:
            continue
        with open(src, "rb") as f:
            b.files[rel] = f.read()
        r.copied.append(rel)
    r.broken_links = sorted(set(r.broken_links))
    r.unknown_marks = sorted(b.unknown)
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


_OPS = ("Article", "SaveResult", "PublishResult", "Conflict", "SiteError", "new_article", "list_articles",
        "save_draft", "resolve_conflicts", "publish", "serve_publish", "history", "status", "writer",
        "set_writer", "set_article_meta", "preview", "setup", "setup_key", "setup_check", "setup_server", "setup_clone",
        "admin_instructions", "add_writer", "parse_remote", "article_path", "host_fingerprint", "add_image", "image_path",
        "import_wxr", "ImportReport")


def __getattr__(name):
    """The operations of the site app are in `_siteops`; they are loaded when first used."""
    if name in _OPS:
        from . import _siteops
        return getattr(_siteops, name)
    raise AttributeError(f"module {__name__!r} has no attribute {name!r}")


def main(argv: list | None = None) -> int:
    argv = list(sys.argv[1:] if argv is None else argv)
    if argv and argv[0] == "app":
        from . import _siteapp
        return _siteapp.main(argv[1:])
    if not argv or argv[0] != "build":
        from . import _siteops
        return _siteops.main(argv)
    if len(argv) < 2:
        print("usage: python -m officepress build <folder> [--out <folder>] [--now \"YYYY-MM-DD HH:MM\"]",
              file=sys.stderr)
        return 2
    folder, out = argv[1], None
    if "--out" in argv:
        i = argv.index("--out")
        out = argv[i + 1] if i + 1 < len(argv) else None
        if out is None:
            print("--out needs a folder", file=sys.stderr)
            return 2
    now = None
    if "--now" in argv:
        i = argv.index("--now")
        now = _parse_date(argv[i + 1]) if i + 1 < len(argv) else None
        if now is None:
            print("--now needs a time such as \"2026-12-21 09:00\" (the site's local time)", file=sys.stderr)
            return 2
    try:
        report = build(folder, out, now)
    except (OSError, ValueError) as e:
        print(f"error: {e}", file=sys.stderr)
        return 1
    print(report)
    return 0


if __name__ == "__main__":
    sys.exit(main())
