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

import copy
import datetime as _dt
import html as _html
import json
import os
import posixpath
import re
import shutil
import subprocess
import sys
import tempfile
import unicodedata
from dataclasses import dataclass, field, replace
from html.parser import HTMLParser
from urllib.parse import quote, unquote, urlsplit
from xml.sax.saxutils import escape as _xml_escape

__all__ = ["Settings", "Page", "Report", "load_settings", "scan", "build"]

SETTINGS_NAMES = ("サイト.toml", "site.toml")
DEFAULT_OUT = "公開"
# Folders that hold no pages: the formats, the templates and the output.
# ごみ箱 holds deleted articles, コメント the comment files, フォーム the contact forms, プラグイン the
# settings of the plugins, パターン the pieces of HTML (`_patterns`) and 静的ファイル the files that are
# published as they are: none is a page.
STATIC_DIR = "静的ファイル"
SKIP_DIRS = {"書式", "テンプレート", "デザイン", "ほかのデザイン", "ごみ箱", "コメント", "フォーム", "プラグイン", "パターン",
             STATIC_DIR, "__pycache__"}
DESIGN_DIR = "デザイン"
# The designs that are not in use, one folder each (`_design.switch_design`)
OTHER_DESIGNS_DIR = "ほかのデザイン"
# The templates in the design folder: the kind of page -> file name.
DESIGN_FILES = {"page": "ページ.html", "top": "トップ.html", "category": "カテゴリー.html",
                "archive": "記事一覧.html"}
# The description of the design for AI (made by `officepress design-use`): it is not published.
DESIGN_NOTES = "AI向けの説明.md"
# The picture of the design in the list of the app, as in a theme of WordPress: not published.
DESIGN_SHOT = "screenshot.png"
PAGE_SUFFIXES = (".md", ".adoc", ".html")
# For every `subprocess.run` of a command: the app has no console on Windows, and without this
# each `git` would open a black window for a moment.
NO_CONSOLE = {"creationflags": getattr(subprocess, "CREATE_NO_WINDOW", 0x08000000)} if os.name == "nt" else {}
MANIFEST = ".site-files"
NOT_FOUND = "404.html"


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
    # The site app (`_siteops.py`): how the site is kept, the server, the publish target, the article folder.
    "使い方": ("mode", "", str),
    "リポジトリー": ("repo", "", str),
    "作業コピー": ("work_copy", "", str),
    "サーバーのPython": ("server_python", "", str),
    "公開先": ("target", "folder", str),
    "公開フォルダー": ("target_folder", "", str),
    "Cloudflareのプロジェクト": ("cloudflare_project", "", str),
    "記事のフォルダー": ("article_folder", "記事", str),
    "フィードの記事数": ("feed_count", 10, int),
    "フィードは抜粋だけ": ("feed_excerpt", False, bool),
    "日付の書式": ("date_format", "%Y-%m-%d", str),
    "検索エンジンに載せる": ("search_engines", True, bool),
    # the picture that social sites show for a page without a picture: a path from the top of the site
    "SNSの画像": ("social_image", "", str),
    # comments (WordPress's discussion settings, with its defaults)
    "コメント": ("comment_default", "open", str),
    "名前とメールを必須": ("require_name_email", True, bool),
    "コメントは全部承認する": ("moderate_all", False, bool),
    "前に承認した人は承認": ("previously_approved", True, bool),
    "コメントのリンクの上限": ("max_links", 2, int),
    "保留の語": ("moderation_words", (), list),
    "禁止の語": ("disallowed_words", (), list),
    "コメントを閉じる日数": ("close_days", 0, int),
    "返信の深さ": ("reply_depth", 5, int),
    # the address that the contact forms are sent to (`_inquiries`); empty: DEFAULT_ACTION on the site's own server
    "フォームの送り先": ("form_action", "", str),
    # a site of one person: the database at Cloudflare that keeps what the forms received (`_cloudforms`)
    "フォームのデータベース": ("form_database", "", str),
}
_ALIASES = {en: ja for ja, (en, _d, _t) in _KEYS.items()}
_ALIASES.update({"menu": "メニュー", "categories": "カテゴリー", "menu2": "メニュー2", "sections": "一覧", "words": "文言"})

# What [一覧.<folder>] and [言語.<code>] take: the Japanese key and its English alias -> the name here
_SECTION_KEYS = {"タイトル": "title", "説明": "note", "並べ方": "sort"}
_LANGUAGE_KEYS = {"名前": "label", "タイトル": "title", "説明": "description", "ヘッダー": "header", "フッター": "footer",
                  "日付の書式": "date_format"}
_SORTS = {"日付": "date", "順番": "order", "date": "date", "order": "order"}
# How a language is called in the links that change it
_LANGUAGE_NAMES = {"ja": "日本語", "en": "English", "zh": "中文", "ko": "한국어", "fr": "Français", "de": "Deutsch",
                   "es": "Español", "pt": "Português", "it": "Italiano", "vi": "Tiếng Việt", "th": "ไทย", "id": "Bahasa Indonesia"}


@dataclass
class Section:
    """A folder with a page that lists what is in it (`[一覧.<folder>]`)."""
    path: str                 # the folder, with "/"
    title: str = ""
    note: str = ""
    sort: str = "date"        # "date": the newest first. "order": the number in the head of the pages

    @property
    def url(self) -> str:
        return self.path + "/index.html"


@dataclass
class Language:
    """Another language of the site (`[言語.<code>]`): its pages are in the folder `<code>/`."""
    code: str
    given: dict = field(default_factory=dict)      # attributes of `Settings` with another value
    label: str = ""
    menu: list | None = None
    menu2: list = field(default_factory=list)
    submenus: dict = field(default_factory=dict)
    words: dict = field(default_factory=dict)      # a text of the design -> the text in this language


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
    mode: str = ""      # "個人": one PC, published from it to Cloudflare Pages. "チーム" or "": a server
    repo: str = ""
    work_copy: str = ""
    server_python: str = ""
    target: str = "folder"
    target_folder: str = ""
    cloudflare_project: str = ""
    article_folder: str = "記事"
    feed_count: int = 10
    feed_excerpt: bool = False
    date_format: str = "%Y-%m-%d"    # how a date is shown on the pages
    search_engines: bool = True
    social_image: str = ""
    comment_default: str = "open"
    require_name_email: bool = True
    moderate_all: bool = False
    previously_approved: bool = True
    max_links: int = 2
    moderation_words: list = field(default_factory=list)
    disallowed_words: list = field(default_factory=list)
    close_days: int = 0
    reply_depth: int = 5
    form_action: str = ""
    form_database: str = ""
    submenus: dict = field(default_factory=dict)   # label of an entry of the menu -> [(label, link)]
    menu2: list = field(default_factory=list)      # a second menu ({メニュー2})
    # name of a category -> its description (the table [カテゴリー])
    category_notes: dict = field(default_factory=dict)
    # (label, link) in order. None: the default menu is made from the pages.
    menu: list | None = None
    sections: dict = field(default_factory=dict)   # folder -> Section
    languages: dict = field(default_factory=dict)  # code -> Language (not the language of the site itself)
    problems: list = field(default_factory=list)

    def for_language(self, code: str) -> "Settings":
        """The settings of the pages in another language."""
        lang = self.languages[code]
        return replace(self, language=code, **{"description": "", "header": "", **lang.given},
                       menu=lang.menu, menu2=lang.menu2, submenus=lang.submenus)


def _mini_toml(text: str) -> dict:
    """The part of TOML that a settings file uses: `key = "text" | number`, `[table]`,
    `# comment`. The keys may be Japanese, as in the files of `書式/` (`tomllib` takes
    only ASCII keys, so it is not used)."""
    out: dict = {}
    cur = out
    for _first, _end, table, key, value in _toml_entries(text):
        if key is None:
            cur = out.setdefault(table, {})
        else:
            cur[key] = value
    return out


def _toml_entries(text: str):
    """The tables and the keys of `_mini_toml` in order: (first line, line after the last, name
    of the table, key, value), counted from 0. The line of a table has the key None."""
    table = ""
    lines = text.splitlines()
    i = 0
    while i < len(lines):
        raw, n = lines[i], i + 1
        i += 1
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        if line.startswith("[") and line.endswith("]"):
            table = line[1:-1].strip().strip('"')
            yield n - 1, n, table, None, None
            continue
        if "=" not in line:
            raise ValueError(f"line {n}: not a setting: {raw}")
        k, v = line.split("=", 1)
        k, v = k.strip().strip('"'), v.strip()
        if v.startswith('"""'):
            rest = v[3:]
            body = []
            while '"""' not in rest:
                body.append(rest)
                if i >= len(lines):
                    raise ValueError(f"line {n}: the text is not closed")
                rest, i = lines[i], i + 1
            body.append(rest[:rest.index('"""')])
            value = "\n".join(body).strip("\n")
        elif v.startswith("["):
            while not _strip_comment(v).rstrip().endswith("]"):
                if i >= len(lines):
                    raise ValueError(f"line {n}: the list is not closed")
                v, i = _strip_comment(v) + " " + lines[i].strip(), i + 1
            value = [_unquote_yaml(x) for x in _split_list(_strip_comment(v).strip()[1:-1])]
        elif v[:1] in ('"', "'"):
            q = v[0]
            end = v.find(q, 1)
            if end < 0:
                raise ValueError(f"line {n}: the text is not closed")
            value = v[1:end]
        else:
            v = v.split("#", 1)[0].strip()
            try:
                value = int(v)
            except ValueError:
                value = {"true": True, "false": False}.get(v, v)
        yield n - 1, i, table, k, value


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
        # [メニュー.<label>]: the entries under one entry of the menu (one level)
        head, dot, under = key.partition(".")
        if dot and _ALIASES.get(head, head) in ("一覧", "言語") and isinstance(value, dict):
            take = _take_section if _ALIASES.get(head, head) == "一覧" else _take_language
            s.problems += [f"{os.path.basename(path)}: {x}" for x in take(s, under.strip().strip('"'), value)]
            continue
        if dot and _ALIASES.get(head, head) == "メニュー" and isinstance(value, dict):
            s.submenus[under.strip().strip('"')] = [(str(k), str(v)) for k, v in value.items()]
            continue
        if ja == "メニュー2":
            if isinstance(value, dict):
                s.menu2 = [(str(k), str(v)) for k, v in value.items()]
            else:
                s.problems.append(f"{os.path.basename(path)}: メニュー2 must be a table")
            continue
        if ja == "メニュー":
            if isinstance(value, dict):
                s.menu = [(str(k), str(v)) for k, v in value.items()]
            else:
                s.problems.append(f"{os.path.basename(path)}: メニュー must be a table")
            continue
        if ja == "カテゴリー":
            if isinstance(value, dict):
                s.category_notes = {str(k): str(v) for k, v in value.items()}
            else:
                s.problems.append(f"{os.path.basename(path)}: カテゴリー must be a table")
            continue
        if ja not in _KEYS:
            s.problems.append(f"{os.path.basename(path)}: unknown key {key}")
            continue
        attr, _default, typ = _KEYS[ja]
        try:
            if typ is bool and not isinstance(value, bool):
                if str(value).strip().lower() not in ("true", "false", "yes", "no", "はい", "いいえ", "1", "0"):
                    raise ValueError(value)
                value = _truthy(value)
            if typ is list:           # one word a line, or ["a", "b"]
                value = [str(v).strip() for v in (value if isinstance(value, list) else str(value).split("\n"))
                         if str(v).strip()]
            setattr(s, attr, typ(value))
        except (TypeError, ValueError):
            s.problems.append(f"{os.path.basename(path)}: {key} has a wrong value")
    if "%" not in s.date_format:
        s.problems.append(f"{os.path.basename(path)}: 日付の書式 has a wrong value")
        s.date_format = "%Y-%m-%d"
    if s.submenus:
        labels = {label for label, _link in s.menu or []}
        for label in s.submenus:
            if label not in labels:
                s.problems.append(f"{os.path.basename(path)}: メニュー.{label}: the menu has no entry '{label}'")
    for lang in s.languages.values():
        labels = {label for label, _link in lang.menu or []}
        for label in lang.submenus:
            if label not in labels:
                s.problems.append(f"{os.path.basename(path)}: 言語.{lang.code}.メニュー.{label}: the menu has no entry '{label}'")
    if s.language.strip().lower() in (code.lower() for code in s.languages):
        s.problems.append(f"{os.path.basename(path)}: 言語.{s.language}: this is the language of the site itself")
        s.languages = {c: x for c, x in s.languages.items() if c.lower() != s.language.strip().lower()}
    if s.mode.strip().lower() not in ("", "個人", "チーム", "personal", "team"):
        s.problems.append(f"{os.path.basename(path)}: 使い方 '{s.mode}' is not known (use 個人 or チーム)")
    s.url = s.url.strip()
    if s.url and not s.url.endswith("/"):
        s.url += "/"
    return s


def _table_values(value: dict, keys: dict, where: str, out: list) -> dict:
    """The keys of a table that are known, under their names here."""
    found = {}
    for k, v in value.items():
        name = keys.get(k) or (k if k in keys.values() else None)
        if name is None:
            out.append(f"{where}: unknown key {k}")
        else:
            found[name] = str(v)
    return found


def _take_section(s: Settings, under: str, value: dict) -> list:
    """Reads the table [一覧.<folder>]. Returns what is wrong with it."""
    out: list = []
    path = posixpath.normpath(under.strip().strip("/") or ".")
    if path == "." or path.startswith("..") or path.split("/")[0] in SKIP_DIRS:
        return [f"一覧.{under}: this folder cannot have a list"]
    got = _table_values(value, _SECTION_KEYS, f"一覧.{under}", out)
    sort = _SORTS.get(got.get("sort", "日付").strip())
    if sort is None:
        out.append(f"一覧.{under}: 並べ方 '{got['sort']}' is not known (use 日付 or 順番)")
    s.sections[path] = Section(path, got.get("title", "").strip() or posixpath.basename(path), got.get("note", ""), sort or "date")
    return out


def _take_language(s: Settings, under: str, value: dict) -> list:
    """Reads the tables [言語.<code>], [言語.<code>.メニュー], [言語.<code>.メニュー.<label>] and
    [言語.<code>.メニュー2]. Returns what is wrong with them."""
    code, dot, rest = under.partition(".")
    code, out = code.strip(), []
    if not re.fullmatch(r"[A-Za-z]{2,3}(-[A-Za-z0-9]{2,8})*", code):
        return [f"言語.{under}: '{code}' is not a language code (en, zh-Hant ...)"]
    lang = s.languages.setdefault(code, Language(code, label=_LANGUAGE_NAMES.get(code.split("-")[0].lower(), code)))
    if not dot:
        lang.given = _table_values(value, _LANGUAGE_KEYS, f"言語.{under}", out)
        lang.label = lang.given.pop("label", "").strip() or lang.label
        if "%" not in lang.given.get("date_format", "%"):
            out.append(f"言語.{under}: 日付の書式 has a wrong value")
            del lang.given["date_format"]
        return out
    table, dot, label = rest.partition(".")
    table, items = _ALIASES.get(table, table), [(str(k), str(v)) for k, v in value.items()]
    if table == "メニュー" and dot:
        lang.submenus[label.strip().strip('"')] = items
    elif table == "メニュー":
        lang.menu = items
    elif table == "メニュー2" and not dot:
        lang.menu2 = items
    elif table == "文言" and not dot:
        lang.words = dict(items)
    else:
        out.append(f"言語.{under}: unknown key {rest}")
    return out


# ---------------------------------------------------------------- pages


@dataclass
class Page:
    rel: str                  # path of the source under the folder, with "/"
    kind: str                 # "md" | "adoc" | "html"
    title: str = ""
    date: _dt.datetime | None = None
    categories: list = field(default_factory=list)
    tags: list = field(default_factory=list)
    author: str = ""
    draft: bool = False
    members: bool = False     # only the members of the site can read it (`_members`)
    product_data: dict = field(default_factory=dict)    # what its head says of it as a product (`_shop`)
    order: int = 0            # the place of a fixed page in the default menu
    scheduled: bool = False   # not a draft, but dated after the time of the build (`is_scheduled`)
    body: str = ""            # HTML of the body (title heading included)
    excerpt: str = ""         # the summary, or the first paragraph, as plain text
    summary: str = ""         # what the head of the page gives as its summary
    image: str = ""           # the featured picture: a link as it is written in the page
    toc: bool | None = None   # the page asks for a table of contents (True) or wants none (False)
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


_TAG_NAMES = ("tags", "tag", "タグ")
_SUMMARY_NAMES = ("summary", "抜粋", "description", "説明")


def _as_list(value) -> list:
    if value is None:
        return []
    if isinstance(value, (list, tuple)):
        items = [str(v) for v in value]
    else:
        items = re.split(r"[,、]", str(value))
    return list(dict.fromkeys(i.strip() for i in items if i.strip()))


def _truthy(value) -> bool:
    return str(value).strip().lower() in ("true", "yes", "1", "on", "はい", "真")


def _strip_comment(v: str) -> str:
    """Removes a comment (`# ...`, with a blank after the mark) outside quotes. `#1` is kept:
    people write it in a title or a tag."""
    quote_ch = ""
    for i, c in enumerate(v):
        if quote_ch:
            if c == quote_ch:
                quote_ch = ""
        elif c in "\"'" and (i == 0 or v[:i].rstrip()[-1:] in ("", "[", ",", ":", "-")):
            quote_ch = c
        elif c == "#" and (i == 0 or v[i - 1] in " \t") and v[i + 1:i + 2] in ("", " ", "\t"):
            return v[:i]
    return v


def _split_list(v: str) -> list:
    """The items of `a, "b, c", d`."""
    items = re.findall(r"""\s*("[^"]*"|'[^']*'|[^,]+)\s*(?:,|$)""", v)
    return [i.strip() for i in items if i.strip()]


def _unquote_yaml(v: str):
    v = _strip_comment(v.strip()).strip()
    if len(v) >= 2 and v[0] == v[-1] and v[0] in "\"'":
        return v[1:-1]
    if v.startswith("[") and v.endswith("]"):
        return [_unquote_yaml(x) for x in _split_list(v[1:-1])]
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
    head = lines[1:end]
    i = 0
    while i < len(head):
        line = head[i].rstrip("\r")
        i += 1
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        # a list in brackets may run over several lines
        if re.match(r"^[^:\s][^:]*:\s*\[", line):
            # (only up to the next key: an unclosed bracket must not take the rest of the block)
            while i < len(head) and not _strip_comment(line).rstrip().endswith("]") \
                    and not re.match(r"^[^\s\]][^:\[\]]*:(\s|$)", head[i]):
                line = _strip_comment(line).rstrip() + " " + _strip_comment(head[i].strip())
                i += 1
        m = re.match(r"^\s*-\s+(.*)$", line)          # indented or not: both are YAML
        if m and key is not None:
            if not isinstance(meta.get(key), list):
                meta[key] = []
            meta[key].append(_unquote_yaml(m.group(1)))
            continue
        m = re.match(r"^([^:\s][^:]*):\s*(.*)$", line)
        if m:
            key = m.group(1).strip().strip("\"'")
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


# 商品データ of a product (`_shop`): the key -> its names in the head of a page
PRODUCT_NAMES = {"sku": ("sku",), "regular_price": ("regular_price", "標準価格"), "sale_price": ("sale_price", "セール価格"),
                 "tax_rate": ("tax_rate", "税率"), "manage_stock": ("manage_stock", "在庫を管理"), "free_shipping": ("free_shipping", "送料無料")}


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
    page.tags = _as_list(_meta_value(meta, *_TAG_NAMES))
    author = _meta_value(meta, "author", "著者")
    page.author = ", ".join(_as_list(author)) if isinstance(author, list) else str(author or "").strip()
    page.draft = _truthy(_meta_value(meta, "draft", "下書き") or "")
    page.members = _truthy(_meta_value(meta, "members", "会員だけ") or "")
    page.product_data = {k: str(v).strip() for k, names in PRODUCT_NAMES.items() if (v := _meta_value(meta, *names)) not in (None, "")}
    page.summary = " ".join(str(_meta_value(meta, *_SUMMARY_NAMES) or "").split())
    image = _meta_value(meta, "image", "画像")
    page.image = image.strip() if isinstance(image, str) else ""
    toc = _meta_value(meta, "toc", "目次")
    if toc is not None:
        # `:toc:` of AsciiDoc has no value, or the place (left, macro)
        page.toc = str(toc).strip().lower() not in ("false", "no", "0", "off", "いいえ")
    order = _meta_value(meta, "order", "順番")
    if order not in (None, ""):
        try:
            page.order = int(str(order).strip())
        except ValueError:
            problems.append(f"{page.rel}: order '{order}' is not a number")


def _body_of(doc_html: str) -> str:
    m = re.search(r"<body[^>]*>(.*)</body>", doc_html, re.S | re.I)
    return (m.group(1) if m else doc_html).strip("\n") + "\n"


_INLINE_TAGS = frozenset("a abbr b bdi bdo cite code data del dfn em i img ins kbd label mark q ruby rb rp rt s samp "
                         "small span strike strong sub sup time tt u var".split())


def _line_breaks(body: str, source: str) -> str:
    """The engine writes a line break of the text (" +", two spaces, a backslash, <br>) as a bare
    newline, which a browser shows as a space. Here it becomes <br>. The newlines between the
    blocks stay, and so do those of HTML the writer put into the page (the two lines are in
    the source as they are)."""
    source = source.replace("\r\n", "\n")
    parts = re.split(r"(<(pre|script|style|svg|math|textarea)\b.*?</\2\s*>|<!--.*?-->|<[^>]*>)", body, flags=re.S | re.I)
    # split() gives: text, tag, name of the raw element, text, ...
    texts, tags = parts[0::3], parts[1::3]

    def inline(tag: str) -> bool:
        m = re.match(r"</?([a-zA-Z][\w-]*)", tag)
        return bool(m) and m.group(1).lower() in _INLINE_TAGS

    def text_there(i: int, step: int) -> bool:
        """Is there text next to text `i`, with nothing but inline tags between?"""
        while 0 <= (i if step > 0 else i - 1) < len(tags):
            tag = tags[i if step > 0 else i - 1]
            if not inline(tag):
                return False
            if tag[:4].lower() == "<img":
                return True
            i += step
            if texts[i].strip():
                return True
        return False

    whole = "".join(p for i, p in enumerate(parts) if i % 3 != 2)
    out, at = [], 0
    for i, text in enumerate(texts):
        for m in re.finditer(r"\n|[^\n]+", text):
            if m.group() == "\n":
                k = at + m.start()
                if ((text[:m.start()].strip() or text_there(i, -1)) and (text[m.end():].strip() or text_there(i, 1))
                        and whole[whole.rfind("\n", 0, k) + 1:(whole.find("\n", k + 1) + 1 or len(whole) + 1) - 1] not in source):
                    out.append("<br>")
            out.append(m.group())
        at += len(text)
        if i < len(tags):
            out.append(tags[i])
            at += len(tags[i])
    return "".join(out)


def _excerpt_of(body: str) -> str:
    for m in re.finditer(r"<p[^>]*>(.*?)</p>", body, re.S | re.I):
        text = _html.unescape(re.sub(r"<[^>]+>", "", m.group(1)))
        text = re.sub(r"\s+", " ", text).strip()
        if text and not re.fullmatch(r"\[[^\]]*\]", text):
            return text
    return ""


def _walk(folder: str, *outputs: str):
    """The source files under the folder, sorted: (relative path with "/"). The output folders
    and every folder a build wrote (it holds `.site-files`) are not sources."""
    found = []
    for root, dirs, files in os.walk(folder):
        dirs[:] = sorted(d for d in dirs if not d.startswith(".") and d not in SKIP_DIRS
                         and os.path.abspath(os.path.join(root, d)) not in outputs
                         and not os.path.isfile(os.path.join(root, d, MANIFEST)))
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

    def plain_head(self, rel: str, text: str):
        """Gives the engine a copy of a Markdown page whose front matter it can read: it does not
        take comments or quoted keys (the whole block would show on the page). The source is
        untouched: the link in the stage is replaced by a file."""
        lines = text.split("\n")
        if not lines or lines[0].lstrip("\ufeff").rstrip() != "---":
            return
        end = next((i for i in range(1, len(lines)) if lines[i].rstrip() in ("---", "...")), None)
        if end is None:
            return
        head = []
        for line in lines[1:end]:
            new = _strip_comment(line.rstrip("\r")).rstrip()
            new = re.sub(r"""^(["'])([^"':]+)\1(\s*:)""", r"\2\3", new)
            if new or not line.strip():
                head.append(new)
        if head == [line.rstrip() for line in lines[1:end]]:
            return
        self.give(rel, "\n".join([lines[0].rstrip(), *head, *lines[end:]]))

    def give(self, rel: str, text: str):
        """Gives the engine this text in the place of a page. The source is untouched."""
        path = self.path_of(rel)
        os.unlink(path)
        with open(path, "wb") as f:
            f.write(text.encode("utf-8"))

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
         problems: list | None = None, _stage: _Stage | None = None, now=None,
         _show: str | None = None) -> list:
    """Reads every page under the folder. Returns the list of `Page` (drafts and scheduled
    articles included; `Page.draft` and `Page.scheduled` tell them, and their bodies are not
    made). `now` is the time of the build (see `site_now`; default the present time). Pages
    are sorted by path."""
    from . import _adoc, _blocks, _patterns, _pictures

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
        # the usual output folder too: a build into another folder must not read it
        for rel in _walk(folder, out_abs, os.path.abspath(os.path.join(folder, settings.output))):
            suffix = posixpath.splitext(rel)[1].lower()
            if suffix not in PAGE_SUFFIXES or rel == settings_name:
                continue
            kind = suffix[1:]
            page = Page(rel=rel, kind=kind)
            shown = rel == _show      # the preview shows this page although it is a draft
            try:
                with open(os.path.join(folder, *rel.split("/")), "rb") as f:
                    text = f.read().decode("utf-8", errors="replace")
                if kind == "html":
                    head = _HeadReader()
                    head.feed(text)
                    meta = dict(head.meta)
                    meta["title"] = head.title.strip()
                    _apply_meta(page, meta, problems)
                    page.draft = page.draft and not shown
                    if not page.categories:
                        page.categories = _as_list(head.meta.get("keywords"))
                    page.scheduled = not page.draft and is_scheduled(page.date, now_local)
                    page.body = _body_of(text)
                else:
                    meta = _front_matter(text)[0] if kind == "md" else _adoc_attributes(text)
                    _apply_meta(page, meta, problems)
                    page.draft = page.draft and not shown
                    page.scheduled = not page.draft and is_scheduled(page.date, now_local)
                    if page.draft or page.scheduled:
                        pages.append(page)
                        continue
                    if kind == "md":
                        stage.plain_head(rel, text)
                    else:
                        given = _adoc.for_the_engine(text)
                        if given != text:
                            stage.give(rel, given)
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
                    page.body = _pictures.for_the_web(_line_breaks(_body_of(doc_html), text), text, kind, folder, rel)
                    if kind == "adoc":
                        page.body = _adoc.role_classes(page.body, text)
                    # files the engine wrote beside the page (pictures held inside the file)
                    page_dir = posixpath.dirname(rel)
                    for r, data in extra:
                        page.assets.append((posixpath.join(page_dir, r), data))
            except Exception as e:
                problems.append(f"{rel}: cannot be read: {e}")
                continue
            def said(words, rel=rel):
                problems.append(f"{rel}: {words}")
            page.body = _blocks.fill(_patterns.fill(page.body, folder, page.url, said), said)
            if not page.title:
                page.untitled = True
                page.title = posixpath.splitext(posixpath.basename(rel))[0]
            page.excerpt = page.summary or _excerpt_of(page.body)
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
    tags: list = field(default_factory=list)
    skipped_drafts: list = field(default_factory=list)
    scheduled: list = field(default_factory=list)   # articles that wait for their date, by date
    next_scheduled: str = ""                        # the nearest of those dates, "YYYY-MM-DD HH:MM:SS" ("" if none)
    broken_links: list = field(default_factory=list)  # (page, link)
    untitled: list = field(default_factory=list)
    copied: list = field(default_factory=list)     # files copied (pictures and other files)
    removed: list = field(default_factory=list)    # files of an earlier build that are gone now
    warnings: list = field(default_factory=list)
    unknown_marks: list = field(default_factory=list)  # "template: {name}" left as written
    redirects: list = field(default_factory=list)   # (old address, new address) of renamed pages
    forms: dict = field(default_factory=dict)       # id of a contact form -> the pages with it
    no_alt: list = field(default_factory=list)      # (page, picture) without words for the picture
    members: list = field(default_factory=list)     # pages for members: the site has their title only
    private: dict = field(default_factory=dict, repr=False)     # what only members get: path -> bytes. Not written by `build`
    shop: dict = field(default_factory=dict, repr=False)        # the files of the shop for the server, in the same way (`_shop`)

    def __str__(self) -> str:
        lines = [
            f"{self.folder} -> {self.out}",
            f"  pages {len(self.built)} (articles {self.articles}, fixed pages {self.fixed_pages}), "
            f"categories {len(self.categories)}, tags {len(self.tags)}, files copied {len(self.copied)}",
        ]
        for label, items in (("draft skipped", self.skipped_drafts), ("scheduled", self.scheduled),
                             ("members only", self.members),
                             ("no title", self.untitled),
                             ("removed", self.removed), ("warning", self.warnings),
                             ("unknown mark", self.unknown_marks),
                             ("redirect", [f"{a} -> {b}" for a, b in self.redirects])):
            lines += [f"  {label}: {i}" for i in items]
        lines += [f"  broken link: {p} -> {l}" for p, l in self.broken_links]
        lines += [f"  picture without words: {p} -> {l}" for p, l in self.no_alt]
        return "\n".join(lines)


# ---------------------------------------------------------------- rendering


_TEXT = {
    "ja": {"home": "ホーム", "archive": "記事一覧", "categories": "カテゴリー", "tags": "タグ", "tag": "タグ: {}", "comments": "コメント", "latest": "新着記事",
           "more": "すべての記事", "category": "カテゴリー: {}", "articles": "{} 件", "login": "ログインして読む", "powered": "",
           "missing": "ページが見つかりません", "missing_note": "このアドレスのページはありません。移動したか、削除された可能性があります。",
           "breadcrumb": "パンくずリスト", "languages": "言語", "toc": "目次", "prev": "前の記事", "next": "次の記事", "around": "前後の記事",
           "related": "関連記事"},
    "en": {"home": "Home", "archive": "Archive", "categories": "Categories", "tags": "Tags", "tag": "Tag: {}", "comments": "Comments", "latest": "Latest articles",
           "more": "All articles", "category": "Category: {}", "articles": "{}", "login": "Log in to read", "powered": "",
           "missing": "Page not found", "missing_note": "There is no page at this address. It may have been moved or deleted.",
           "breadcrumb": "Breadcrumbs", "languages": "Languages", "toc": "Contents", "prev": "Previous", "next": "Next", "around": "Other articles",
           "related": "Related articles"},
}

# The fixed texts of the base designs, for the pages that are not in Japanese. A site has its own in
# [言語.<code>.文言].
_DESIGN_WORDS = {"新着記事": "Latest articles", "新着": "Latest", "カテゴリー": "Categories", "すべての記事": "All articles",
                 "お知らせ": "News", "すべてのお知らせ": "All news", "お知らせを見る": "Read the news", "日付": "Date", "題名": "Title"}

SITE_CSS = """
/* the common header, menu and lists of the site */
.site-header { border-bottom: 1px solid #d0d7de; margin-bottom: 1.5em; padding-bottom: .6em }
.site-title { font-size: 1.6em; font-weight: bold }
.site-title a { color: inherit; text-decoration: none }
.site-text { color: #57606a; margin-top: .2em }
.site-nav { margin-top: .6em }
.site-nav a { margin-right: 1.2em }
.menu-item { display: inline-block; vertical-align: top; margin-right: 1.2em }
.sub-menu { display: block; font-size: .9em }
.sub-menu a { margin-right: .8em }
.languages { margin-top: .4em; font-size: .9em }
.languages > * { margin-right: 1em }
.site-nav2 a { margin-right: 1.2em }
.comment-list ol, .comment-list { padding-left: 1.2em }
.comment-meta { color: #57606a; font-size: .9em }
.post-meta { color: #57606a; font-size: .9em }
.post-meta a { margin-left: .5em }
.post-meta a.tag::before { content: "#" }
.post-list { list-style: none; padding: 0 }
.post-list li { margin-bottom: 1.2em }
.post-list .post-title { font-size: 1.15em; font-weight: bold }
.post-list .post-excerpt { margin: .2em 0 0 }
.breadcrumb { font-size: .85em; margin: 0 0 1em }
.featured { display: block; max-width: 100%; height: auto }
.toc { border: 1px solid #d0d7de; padding: .6em 1em; margin: 1em 0; display: inline-block }
.toc-title { font-weight: bold; margin: 0 }
.toc ul { margin: .2em 0; padding-left: 1.4em }
.post-nav { display: flex; flex-wrap: wrap; gap: .3em 1.5em; justify-content: space-between; margin: 2em 0 }
.post-nav .next { margin-left: auto }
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


def term_slugs(names) -> dict:
    """name -> file name of its page; names that would take the same file get -2, -3 ...
    (upper and lower case count as the same: Windows)."""
    out: dict = {}
    taken: set = set()
    for name in sorted(names):
        base = _slug(name)
        slug, n = base, 1
        while slug.lower() in taken:
            n += 1
            slug = f"{base}-{n}"
        taken.add(slug.lower())
        out[name] = slug
    return out


def _same_term_key(name: str) -> str:
    return unicodedata.normalize("NFKC", name).casefold().replace(" ", "")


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

# Characters that XML cannot hold: one in an article would break the whole feed
_XML_BAD = re.compile("[^\t\n\r\x20-\ud7ff\ue000-\ufffd\U00010000-\U0010ffff]")

# A mark is `{name}` as in the form templates (`engine/src/fill.rs`): a name without white
# space. `{{name}}` is read too. Names with `:` or `;` are CSS, not marks.
_MARK = re.compile(r"\{\{([^{}\s:;]+)\}\}|\{([^{}\s:;]+)\}")
_UNIT_TAGS = ("li", "tr", "article", "section", "div")
_VOID = {"area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr"}
_TAG = re.compile(r"<(/?)([a-zA-Z][a-zA-Z0-9]*)\b[^>]*?(/?)>|<!--.*?-->", re.S)
_RAW = re.compile(r"<(style|script)\b.*?</\1\s*>", re.S | re.I)


def _raw_spans(text: str) -> list:
    """What is inside the style and script elements. Their tags are not: `<script src="{ルート}a.js">`."""
    return [(text.index(">", m.start()) + 1, text.rindex("</", m.start(), m.end())) for m in _RAW.finditer(text)]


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


def _root_relative_links(text: str, url: str, base: str = "") -> str:
    """Links in a template are written from the top of the site (`href="style.css"`).
    Makes them work from the page at `url` (a sub-folder page gets `../style.css`). `base` is the
    folder of the language of the page: its front page, archive and feed are there."""
    def fix(m):
        attr, q, link = m.group(1), m.group(2), m.group(3)
        if "{" in link or link == "" or _is_external(link) or link.startswith("/"):
            return m.group(0)
        sp = urlsplit(link)
        path = posixpath.normpath(unquote(sp.path))
        path = re.sub(r"\.(md|adoc)$", ".html", path, flags=re.I)
        if path in ("index.html", "archive.html", "feed.xml"):
            path = base + path
        new = quote(posixpath.relpath(path, posixpath.dirname(url) or "."), safe="/-_.~")
        frag = "#" + sp.fragment if sp.fragment else ""
        return f"{attr}={q}{new}{frag}{q}"

    raw = _raw_spans(text)
    return re.sub(r'\b(href|src|poster)=(["\'])(.*?)\2',
                  lambda m: m.group(0) if _in(raw, m.start()) else fix(m), text, flags=re.S | re.I)


def _parts():
    """The parts made from the other pages (`_parts` uses this module, so it is loaded late)."""
    from . import _parts as m
    return m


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
        self.built_urls = {p.url: p for p in pages}
        self.made_urls: set = set()    # the lists that the build makes, of every language
        self.base = ""                 # the folder of the language of this builder: "" or "en/"
        self.top = self                # the builder of the main language
        self.builders = [self]         # one for each language, the main one first
        self.renamed: dict = {}        # former source path of a renamed page -> its path now
        self.never_public: set = set() # former paths the page only had as a draft
        self.static: dict = {}         # path under the output -> source path, of the files of 静的ファイル/
        self.made_not_found: set = set()    # the 404.html that the build makes (one in each language)
        self.take([p for p in pages if not self._language_of(p.rel)])
        self.css_files: dict = {}      # css text -> file name under the output
        self.design: dict = {}         # kind -> template text (the folder デザイン/)
        self.css_base = "style"
        self.unknown: set = set()
        self.forms = None              # the contact forms (フォーム/), read when a page has one
        self.mail_check = None         # the plugin メールアドレスの本人確認, read with the forms
        self.login = None              # the plugin 会員のログイン, if it works on this site
        self.login_address = ""
        self.shop = None               # the shop of this build (`_shop.Site`)
        self.private: dict = {}        # path of a page or file for members -> bytes
        self.private_copies: dict = {} # like `copies`, for the files that a page for members names
        self.toc = self.related = self.analytics = None     # the settings of these plugins
        self.social_image = ""         # `SNSの画像`, if the file is there
        self.form_pages: dict = {}     # id of a form -> the pages (their paths under the output) with it

    def take(self, pages: list):
        """The pages of this language: the lists, the menu and the feed are made from them."""
        self.articles = sorted((p for p in pages if p.is_article),
                               key=lambda p: (-p.date.timestamp(), p.rel))
        self.fixed = [p for p in pages if not p.is_article]
        cats: dict = {}
        for p in self.articles:
            for c in p.categories:
                cats.setdefault(c, []).append(p)
        self.cats = dict(sorted(cats.items()))
        tags: dict = {}
        for p in self.articles:
            for c in p.tags:
                tags.setdefault(c, []).append(p)
        self.tags = dict(sorted(tags.items()))
        self.cat_slugs, self.tag_slugs = term_slugs(self.cats), term_slugs(self.tags)
        self.sections = {path: x for path, x in self.s.sections.items()
                         if (path + "/").startswith(self.base) and (self.base or not self._language_of(path + "/"))}
        self.in_sections: dict = {path: [] for path in self.sections}
        for p in self.articles + sorted(self.fixed, key=lambda p: (p.order, p.title, p.rel)):
            x = self.section_of(p)
            if x and p.url != x.url:
                self.in_sections[x.path].append(p)
        for path, x in self.sections.items():
            if x.sort == "order":
                self.in_sections[path].sort(key=lambda p: p.order)

    def _language_of(self, rel: str) -> str:
        head, slash, _rest = rel.partition("/")
        return head if slash and head in self.s.languages else ""

    def add_languages(self):
        """A builder for each of the other languages. What they make goes to the same place, so they
        share everything but the pages, the settings and the words."""
        for code in self.s.languages:
            pages = [p for p in self.pages if self._language_of(p.rel) == code]
            if not pages:
                self.r.warnings.append(f"言語.{code}: there is no page in the folder {code}/")
                continue
            b = copy.copy(self)
            b.s, b.base = self.s.for_language(code), code + "/"
            b.words = _words(code)
            b.take(pages)
            self.builders.append(b)
        for b in self.builders:
            self.made_urls |= {b.at("index.html"), b.at("archive.html"), b.at("feed.xml"), *(x.url for x in b.sections.values()),
                               *(b._cat_url(c) for c in b.cats), *(b._tag_url(c) for c in b.tags)}
        if len(self.builders) > 1 and self.design and not any(
                "{言語の切り替え}" in t or "{言語版." in t for t in self.design.values()):
            self.r.warnings.append(f"{DESIGN_DIR}/ has no place for the links to the other languages ({{言語の切り替え}})")

    def at(self, name: str) -> str:
        """The place of the front page, a list or the feed of this language."""
        return self.base + name

    def section_of(self, page: Page):
        """The section a page is in: the one of the nearest folder above it, or None."""
        d = posixpath.dirname(page.rel)
        while d:
            if d in self.sections:
                return self.sections[d]
            d = posixpath.dirname(d)
        return None

    def versions(self, url: str) -> list:
        """The page at `url` in each language: [(builder, its url, True if it is this page and not the
        front page in its place)]. The pages of two languages belong together when they have the same
        path under the folder of the language."""
        rest = url[len(self.base):]
        out = []
        for b in self.builders:
            there = b.at(rest)
            same = there in b.built_urls or rest in ("index.html", "archive.html") or any(x.url == there for x in b.sections.values())
            out.append((b, there if same or b is self else b.at("index.html"), same))
        return out if len(out) > 1 else []

    def language_items(self, url: str) -> list:
        return [{"ラベル": _esc(b.label()), "リンク": _esc(_href(url, there)), "コード": _esc(b.s.language),
                 "現在": "current" if b.base == self.base else ""} for b, there, _same in self.versions(url)]

    def label(self) -> str:
        code = self.s.language.strip()
        lang = self.s.languages.get(code) if self.base else None
        return lang.label if lang else _LANGUAGE_NAMES.get(code.split("-")[0].lower(), code)

    def language_links(self, url: str) -> str:
        """The links to the same page in the other languages."""
        items = [f'<span lang="{x["コード"]}" aria-current="true">{x["ラベル"]}</span>' if x["現在"] else
                 f'<a href="{x["リンク"]}" lang="{x["コード"]}" hreflang="{x["コード"]}">{x["ラベル"]}</a>' for x in self.language_items(url)]
        return f'<nav class="languages" aria-label="{_esc(self.words["languages"])}">{" ".join(items)}</nav>' if items else ""

    # --- shared parts

    def site_title(self) -> str:
        return self.s.title or self.words["home"]

    def menu(self) -> list:
        """(label, target path under the output or external link)."""
        if self.s.menu is not None:
            return list(self.s.menu)
        items = [(self.words["home"], self.at("index.html")), (self.words["archive"], self.at("archive.html"))]
        items += [(x.title, x.url) for x in self.sections.values()]
        for p in sorted(self.fixed, key=lambda p: (p.order, p.title, p.rel)):
            if "/" not in p.rel[len(self.base):] and p.url != self.at("index.html"):
                items.append((p.title, p.url))
        return items

    def take_social_image(self):
        rel = posixpath.normpath(self.s.social_image.strip().lstrip("/")) if self.s.social_image.strip() else ""
        if not rel:
            return
        path = _inside(self.folder, rel)
        if path and os.path.isfile(path):
            self.copies[rel], self.social_image = path, rel
        elif rel in self.static:
            self.social_image = rel
        else:
            self.r.warnings.append(f"{os.path.basename(settings_path(self.folder) or 'サイト.toml')}: SNSの画像: there is no file '{rel}'")

    def css_for(self, css: str) -> str:
        if css not in self.css_files:
            n = len(self.css_files)
            self.css_files[css] = f"{self.css_base}.css" if n == 0 else f"{self.css_base}-{n + 1}.css"
        return self.css_files[css]

    def _article_item(self, p: Page, url: str) -> dict:
        return {"題名": _esc(p.title), "リンク": _esc(_href(url, p.url)), "日付": self._date(p.date) if p.date else "",
                "説明": _esc(p.excerpt), "カテゴリー": self._cat_links(p, url), "タグ": self._tag_links(p, url),
                "画像": _parts().featured(self, p, url)}

    def _date(self, d: _dt.datetime) -> str:
        return _esc(d.strftime(self.s.date_format))

    def _cat_url(self, name: str) -> str:
        return f"{self.base}category/{self.cat_slugs.get(name) or _slug(name)}.html"

    def _tag_url(self, name: str) -> str:
        return f"{self.base}tag/{self.tag_slugs.get(name) or _slug(name)}.html"

    def _cat_links(self, p: Page, url: str) -> str:
        return " ".join(f'<a href="{_esc(_href(url, self._cat_url(c)))}">{_esc(c)}</a>'
                        for c in p.categories if c in self.cats)

    def _tag_links(self, p: Page, url: str) -> str:
        return " ".join(f'<a class="tag" href="{_esc(_href(url, self._tag_url(c)))}">{_esc(c)}</a>'
                        for c in p.tags if c in self.tags)

    def has_mark(self, name: str) -> bool:
        """True if the template of the articles and fixed pages has the place for this part."""
        return "{" + name + "}" in self.design.get("page", "")

    def design_words(self, tpl: str) -> str:
        """The template with its fixed texts in the language of this builder. Only a whole text between
        two tags is changed."""
        code = self.s.language.strip()
        words = {} if code.split("-")[0].lower() == "ja" else dict(_DESIGN_WORDS)
        if self.base:
            words.update(self.s.languages[code].words)
        return re.sub(r">(\s*)([^<>]*[^<>\s])(?=\s*<)", lambda m: f">{m.group(1)}{_esc(words[m.group(2)])}" if m.group(2) in words
                      else m.group(0), tpl) if words else tpl

    def design_render(self, url, kind, title, content, css, page, description, extra, bare=False):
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
            "メニュー": "\n".join(self._menu_entry(url, label, link) for label, link in self.menu()),
            "メニュー2": "\n".join(self._anchor(url, label, link) for label, link in self.s.menu2),
            "題名": _esc(title), "窓の題名": _esc(full_title), "本文": content,
            "日付": self._date(page.date) if page and page.is_article else "",
            "カテゴリー": self._cat_links(page, url) if page else "",
            "タグ": self._tag_links(page, url) if page else "",
            "説明": _esc(description),
            "アドレス": _esc(_parts().address(self, url) if base else _href(url, url)),
            "パンくず": "" if bare else _parts().breadcrumbs(self, url, _parts().trail(self, url, title, page)),
            "画像": _parts().featured(self, page, url), "目次": "", "前後の記事": "", "関連記事": "",
            "ルート": _esc(posixpath.relpath(".", posixpath.dirname(url) or ".") + "/"
                          if posixpath.dirname(url) else ""),
            "本文のCSS": _esc(_href(url, self.css_for(css))), "フィードのリンク": _esc(_href(url, self.at("feed.xml"))),
            "言語の切り替え": self.language_links(url),
        }
        scalars.update(extra.get("scalars", {}))
        latest = self.articles[: max(self.s.front_count, 0)]
        groups = {
            "メニュー": [{"ラベル": _esc(l), "リンク": _esc(h), "下の項目": self._under(url, l),
                      "現在": "current" if h == _href(url, url) else ""} for l, h in menu],
            "メニュー2": [{"ラベル": _esc(l), "リンク": _esc(self._menu_href(url, h))} for l, h in self.s.menu2],
            "新着": [self._article_item(p, url) for p in latest],
            "記事": [self._article_item(p, url) for p in extra.get("posts", latest)],
            "カテゴリー一覧": [{"名前": _esc(c), "リンク": _esc(_href(url, self._cat_url(c))),
                            "件数": str(len(ps))} for c, ps in self.cats.items()],
            "一覧ページ": [{"名前": _esc(x.title), "リンク": _esc(_href(url, x.url)), "説明": _esc(x.note),
                        "件数": str(len(self.in_sections[x.path]))} for x in self.sections.values()],
            "言語版": self.language_items(url),
        }
        unknown: set = set()
        text = _root_relative_links(self.design_words(tpl), url, self.base)
        text = _fill_template(text, scalars, groups, unknown)
        for n in sorted(unknown):
            self.unknown.add(f"{DESIGN_DIR}/{name}: {{{n}}}")
        return text

    def wrap(self, url: str, title: str, inner: str, css: str, description: str = "",
             kind: str = "page", content: str | None = None, page: Page | None = None,
             extra: dict | None = None, bare: bool = False, private: bool = False) -> str:
        """`bare`: the frame of screens that are not a page of the site. `private`: what only members read."""
        html = self.design_render(url, kind, title, inner if content is None else content, css, page,
                                  description, extra or {}, bare)
        if html is None:
            html = self.plain_page(url, title, inner, css, description, page, bare)
        tags = "" if bare else _parts().head_tags(self, url, title, description, page, html)
        if tags:
            html = re.sub(r"(?i)</head>", lambda m: tags + m.group(0), html, count=1)
        count = "" if bare or private or not self.analytics else self._count(html)
        return re.sub(r"(?i)<head\b[^>]*>", lambda m: m.group(0) + "\n" + count.rstrip("\n"), html, count=1) if count else html

    def _count(self, html: str) -> str:
        from . import _analytics
        return _analytics.tag(self.analytics, html)

    def plain_page(self, url: str, title: str, inner: str, css: str, description: str, page, bare: bool) -> str:
        """A page without a design folder: the common header and menu only."""
        w = self.words
        nav = [self._menu_entry(url, label, link) for label, link in self.menu()]
        second = " ".join(self._anchor(url, label, link) for label, link in self.s.menu2)
        head_text = f'<div class="site-text">{_esc(self.s.header)}</div>\n' if self.s.header else ""
        foot = _esc(self.s.footer)
        if second:
            foot = f'<nav class="site-nav2">{second}</nav>' + foot
        foot = f'<footer class="site-footer">{foot}</footer>\n' if foot else ""
        full_title = title if not self.s.title or title == self.s.title else f"{title} - {self.s.title}"
        feed = (f'<link rel="alternate" type="application/rss+xml" title="{_esc(self.site_title())}" '
                f'href="{_esc(_href(url, self.at("feed.xml")))}">\n')
        desc = f'<meta name="description" content="{_esc(description)}">\n' if description else ""
        way = "" if bare else _parts().breadcrumbs(self, url, _parts().trail(self, url, title, page))
        way = way + "\n" if way else ""
        languages = "" if bare else self.language_links(url)
        languages = languages + "\n" if languages else ""
        return (
            f'<!DOCTYPE html>\n<html lang="{_esc(self.s.language)}">\n<head>\n<meta charset="utf-8">\n'
            f'<meta name="viewport" content="width=device-width, initial-scale=1">\n'
            f"<title>{_esc(full_title)}</title>\n{desc}"
            f'<link rel="stylesheet" href="{_esc(_href(url, self.css_for(css)))}">\n{feed}</head>\n<body>\n'
            f'<header class="site-header">\n'
            f'<div class="site-title"><a href="{_esc(_href(url, self.at("index.html")))}">{_esc(self.site_title())}</a></div>\n'
            f'{head_text}<nav class="site-nav">{" ".join(nav)}</nav>\n{languages}</header>\n'
            f"<main>\n{way}{inner}</main>\n{foot}</body>\n</html>\n"
        )

    def _anchor(self, url: str, label: str, link: str) -> str:
        return f'<a href="{_esc(self._menu_href(url, link))}">{_esc(label)}</a>'

    def _under(self, url: str, label: str) -> str:
        entries = self.s.submenus.get(label)
        if not entries:
            return ""
        return '<span class="sub-menu">' + " ".join(self._anchor(url, l, h) for l, h in entries) + "</span>"

    def _menu_entry(self, url: str, label: str, link: str) -> str:
        under = self._under(url, label)
        a = self._anchor(url, label, link)
        return f'<span class="menu-item">{a}{under}</span>' if under else a

    def check_menus(self):
        """A menu entry to a page or file that the site does not have is a broken link."""
        entries = list(self.s.menu or []) + self.s.menu2
        for under in self.s.submenus.values():
            entries += under
        for _label, link in entries:
            link = link.strip()
            if not link or _is_external(link) or link.startswith("/"):
                continue
            path = posixpath.normpath(link.split("#", 1)[0] or "index.html")
            path = re.sub(r"\.(md|adoc)$", ".html", path, flags=re.I)
            if path not in self.files and path not in self.copies and posixpath.join(path, "index.html") not in self.static:
                src = os.path.join(self.folder, *path.split("/"))
                if not path.startswith("..") and os.path.isfile(src) and not path.endswith(".html"):
                    self.copies[path] = src
                else:
                    self.r.broken_links.append((os.path.basename(settings_path(self.folder) or "menu"), link))

    def _menu_href(self, url: str, link: str) -> str:
        link = link.strip()
        if _is_external(link) or link.startswith("/"):
            return link
        path, frag = (link.split("#", 1) + [""])[:2]
        path = re.sub(r"\.(md|adoc)$", ".html", path, flags=re.I)
        return _href(url, posixpath.normpath(path or "index.html"), "#" + frag if frag else "")

    def meta_line(self, page: Page, url: str) -> str:
        cats = self._cat_links(page, url).replace("</a> <a", "</a><a")
        cats += self._tag_links(page, url).replace("</a> <a", "</a><a")
        return (f'<p class="post-meta"><time datetime="{page.date.strftime("%Y-%m-%d")}">'
                f'{self._date(page.date)}</time>{cats}</p>\n')

    def post_list(self, url: str, posts: list, excerpts: bool = True) -> str:
        out = ['<ul class="post-list">\n']
        for p in posts:
            href = _href(url, p.url)
            when = f'<div class="post-meta">{self._date(p.date)}</div>' if p.date else ""
            out.append(f'<li><div class="post-title"><a href="{_esc(href)}">{_esc(p.title)}</a></div>{when}')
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
            if target in self.static or posixpath.join(target, "index.html") in self.static:
                return m.group(0)
            if target in self.top.made_urls and target not in self.built_urls:
                return m.group(0)
            low = target.lower()
            if low.endswith((".md", ".adoc")) or low.endswith((".html", ".htm")):
                # a link to the name a page had before goes to the page
                other = self.page_urls.get(target) or self.page_urls.get(self.renamed.get(target, "")) or self.built_urls.get(target)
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
                (self.private_copies if page.members else self.copies)[target] = src
            elif attr.lower() != "href" or "." in posixpath.basename(target):
                self.r.broken_links.append((page.rel, raw))
            return m.group(0)

        return re.sub(r'\b(href|src|poster)=(["\'])(.*?)\2', fix, body, flags=re.S | re.I)

    def _comments(self, page: Page) -> str:
        """The approved comments of a page (コメント/<page>/), replies under the comment."""
        from . import _comments

        found = _comments.read_comments(self.folder, page.rel)
        if not found:
            return ""
        ids = {c["id"] for c in found}
        under: dict = {}
        for c in found:
            under.setdefault(c["reply_to"] if c["reply_to"] in ids and c["reply_to"] != c["id"] else "", []).append(c)
        depth_max = max(self.s.reply_depth, 1)
        done: set = set()

        def one(c, depth):
            done.add(c["id"])
            name = _esc(c["name"])
            if re.match(r"https?://\S+$", c["url"]):
                name = f'<a href="{_esc(c["url"])}" rel="nofollow ugc">{name}</a>'
            when = _parse_date(c["date"])
            head = f'<p class="comment-meta">{name} {self._date(when) if when else ""}</p>\n'
            replies = [r for r in under.get(c["id"], []) if r["id"] not in done]
            done.update(r["id"] for r in replies)
            inside = "".join(one(r, depth + 1) for r in replies) if depth < depth_max else ""
            after = "" if depth < depth_max else "".join(one(r, depth) for r in replies)
            if inside:
                inside = f"<ol>\n{inside}</ol>\n"
            return f"<li>\n{head}{_comment_html(c['content'])}{inside}</li>\n{after}"

        items = "".join(one(c, 1) for c in under.get("", []))
        return (f'<section class="comments">\n<h2>{_esc(self.words["comments"])}</h2>\n'
                f'<ol class="comment-list">\n{items}</ol>\n</section>\n')

    def form_target(self) -> str:
        """Where the browser sends a form, or "" if nothing on this site can receive it."""
        from . import _cloudforms, _forms, _siteops
        if self.s.form_action.strip():
            return self.s.form_action.strip()
        if _cloudforms.database(self.s):
            return _forms.DEFAULT_ACTION
        if _siteops._personal(self.s) or _siteops._target_kind(self.s) != "folder":
            return ""
        return _forms.DEFAULT_ACTION

    def fill_forms(self, page: Page, body: str, show: bool = True) -> str:
        """Puts the contact forms in the place of their shortcodes (`show` False: takes them out, for
        the feed)."""
        if "[contact-form-7" not in body:
            return body
        from . import _forms, _mailcheck, _siteops
        personal = _siteops._personal(self.s)
        top = self.top
        if top.forms is None:
            top.forms = _forms.list_forms(self.folder, self.r.warnings)
            try:
                top.mail_check = _mailcheck.load(self.folder)
                if top.mail_check.on:
                    self.r.warnings += [f"{_mailcheck.FILE}: {n}" for n in _mailcheck.notes(self.folder)]
            except _forms.SiteError as e:
                self.r.warnings.append(str(e))
                top.mail_check = _mailcheck.MailCheck()
        action = self.form_target()

        def put(id, title):
            if not show:
                return ""
            f = _forms.find_form(top.forms, id, title)
            if f is None:
                self.r.warnings.append(f"{page.rel}: フォーム「{title or id}」がありません。ページには何も出しません")
                return ""
            if page.members:
                self.r.warnings.append(f"{page.rel}: 会員だけのページには、フォームを置けません。ページには出しません")
                return ""
            if not action:
                self.r.warnings.append(f"{page.rel}: フォーム「{f.title}」を受け取る所がないので、ページには出しません"
                                       + ("(「コンタクトフォーム」の画面の「受け取りを始める」)" if personal else "(サイト.toml の「フォームの送り先」)"))
                return ""
            if f.id not in self.form_pages:
                self.r.warnings += [f"{f.path}: {n}" for n in _forms.check_form(f, not personal)]
            if page.url in self.form_pages.setdefault(f.id, []):
                self.r.warnings.append(f"{page.rel}: フォーム「{f.title}」が 2 つあります。1 つだけ出します")
                return ""
            self.form_pages[f.id].append(page.url)
            check = top.mail_check.words if _mailcheck.applies(top.mail_check, self.s, f) else ""
            return _forms.render(f, action, page.url, check=check)
        return _forms.fill_shortcodes(body, put)

    def build_page(self, page: Page):
        url = page.url
        with open(os.path.join(self.folder, *page.rel.split("/")), "rb") as f:
            source = f.read().decode("utf-8", "replace")
        self.r.no_alt += [(page.rel, src) for src in pictures_without_words(source, page.kind)]
        plain, headings = _parts().heading_ids(self.fill_forms(page, self.rewrite(page, page.body)))
        sale = self.shop.product_box(self, page) if self.shop else ""
        if sale:        # under the title
            plain = plain.replace("</h1>", "</h1>\n" + sale, 1) if "</h1>" in plain else sale + plain
        toc = ""
        if self.wants_toc(page, headings):
            toc = _parts().contents(headings, self.words["toc"])
            if not self.has_mark("目次"):
                plain = _parts().before_first_heading(plain, toc)
        body = plain
        if page.is_article:
            meta = self.meta_line(page, url)
            if "</h1>" in body:
                body = body.replace("</h1>", "</h1>\n" + meta.rstrip("\n"), 1)
            else:
                body = meta + body
        said = self._comments(page)
        around = _parts().neighbours(self, page)
        picture = _parts().featured(self, page, url)
        picture = picture + "\n" if picture else ""
        more = _parts().related(self, page, self.related.count) if self.related and self.related.on else ""
        inner = f'<article class="{"post" if page.is_article else "page"}">\n{picture}{body}</article>\n{more}{around}{said}'
        if not self.has_mark("関連記事"):
            plain += more
        css = page.css or self.default_css
        html = self.wrap(url, page.title, inner, css, "" if page.members else page.excerpt, "page", plain + said, page,
                         {"scalars": {"目次": toc, "関連記事": more, "前後の記事": around}}, private=page.members)
        if page.members:
            self.private[url] = html
            self.private.update(page.assets)
            self.files[url] = self.stub(page).encode("utf-8")
            return
        self.files[url] = html.encode("utf-8")
        for rel, data in page.assets:
            self.files.setdefault(rel, data)

    def wants_toc(self, page: Page, headings: list) -> bool:
        """What the page says itself comes first, then the settings of the plugin 目次."""
        if page.toc is not None or not (self.toc and self.toc.on):
            return bool(page.toc and headings)
        return (self.toc.articles if page.is_article else self.toc.pages) and len(headings) >= self.toc.least

    # --- pages for members

    def stub(self, page: Page) -> str:
        """What everybody sees in the place of a page for members: its title, and the way in."""
        url = page.url
        to = self.login_address + "page/" + quote(url, safe="/-_.~")
        head = f'<h1 class="title">{_esc(page.title)}</h1>\n'
        body = f'<p>{_esc(self.login.words)}</p>\n<p><a href="{_esc(to)}">{_esc(self.words["login"])}</a></p>\n'
        meta = self.meta_line(page, url) if page.is_article else ""     # a design writes the date itself
        inner = f'<article class="{"post" if page.is_article else "page"}">\n{head}{meta}{body}</article>\n'
        return self.wrap(url, page.title, inner, self.default_css, self.login.words, "page", head + body, page)

    def private_links(self, url: str, html: str) -> str:
        """A page for members has another address than its place in the site: every link is written out."""
        def fix(m):
            attr, q, link = m.group(1), m.group(2), _html.unescape(m.group(3))
            sp = urlsplit(link)
            if not link or sp.scheme or sp.netloc or link.startswith("/"):
                return m.group(0)
            path = posixpath.normpath(posixpath.join(posixpath.dirname(url), unquote(sp.path))) if sp.path else url
            base = self.login_address + "page/" if path in self.private else self.s.url
            frag = "#" + sp.fragment if sp.fragment else ""
            return f"{attr}={q}{_esc(base + quote(path, safe='/-_.~') + frag)}{q}"
        html = re.sub(r'\b(href|src|poster)=(["\'])(.*?)\2', fix, html, flags=re.S | re.I)
        base = f'<base href="{_esc(self.s.url + quote(url, safe="/-_.~"))}">'       # for what the design writes in other ways
        return re.sub(r"(?i)<head\b[^>]*>", lambda m: m.group(0) + base, html, count=1)

    def frame(self) -> bytes:
        """The look of the site for a screen that the server makes (`_members.FRAME_TITLE` and `FRAME_BODY`)."""
        from . import _members
        html = self.wrap("index.html", _members.FRAME_TITLE, _members.FRAME_BODY + "\n", self.default_css, content=_members.FRAME_BODY, bare=True)
        return self.private_links("index.html", html).encode("utf-8")

    def finish_private(self) -> dict:
        """The files for `_members`: the pages, the files that no public page has, the look of the
        screens of the login, and the list of all this."""
        from . import _members
        for rel, src in sorted(self.private_copies.items()):
            if rel in self.files:
                self.r.warnings.append(f"{rel}: 会員だけのページのファイルですが、公開のページかデザインにもあるので、だれでも読めます")
                continue
            with open(src, "rb") as f:
                self.private[rel] = f.read()
        pages = [p for b in self.builders for p in b.articles + sorted(b.fixed, key=lambda p: (p.order, p.title, p.rel)) if p.members]
        out = {"page/" + rel: self.private_links(rel, data).encode("utf-8") if isinstance(data, str) else data for rel, data in self.private.items()}
        out[_members.FRAME] = self.frame()
        out[_members.LIST] = json.dumps({
            "pages": [{"url": p.url, "title": p.title, "date": p.date.strftime(self.s.date_format) if p.date else ""} for p in pages],
            "files": sorted(self.private)}, ensure_ascii=False).encode("utf-8")
        return out

    def build_lists(self):
        w = self.words
        user_urls = {p.url for p in self.pages if not p.draft}
        title = self.site_title()
        top, archive = self.at("index.html"), self.at("archive.html")
        # the front page
        if top in user_urls:
            self.r.warnings.append(f"{top} comes from the page index; the front page is not made")
        else:
            posts = self.articles[: max(self.s.front_count, 0)]
            inner = ""
            if self.s.description:
                inner += f"<p>{_esc(self.s.description)}</p>\n"
            inner += f'<h2>{_esc(w["latest"])}</h2>\n' + self.post_list(top, posts)
            if len(self.articles) > len(posts):
                inner += f'<p><a href="{_esc(_href(top, archive))}">{_esc(w["more"])}</a></p>\n'
            self.files[top] = self.wrap(
                top, title, inner, self.default_css, self.s.description, "top",
                extra={"posts": posts}).encode("utf-8")
        # the archive
        if archive in user_urls:
            self.r.warnings.append(f"{archive} comes from a page; the archive is not made")
        else:
            inner = f'<h1>{_esc(w["archive"])}</h1>\n'
            if self.cats:
                inner += f'<h2>{_esc(w["categories"])}</h2>\n<ul>\n'
                for c, posts in self.cats.items():
                    inner += (f'<li><a href="{_esc(_href(archive, self._cat_url(c)))}">{_esc(c)}</a> '
                              f'({_esc(w["articles"].format(len(posts)))})</li>\n')
                inner += "</ul>\n"
            if self.tags:
                inner += f'<h2>{_esc(w["tags"])}</h2>\n<ul>\n'
                for c, posts in self.tags.items():
                    inner += (f'<li><a href="{_esc(_href(archive, self._tag_url(c)))}">{_esc(c)}</a> '
                              f'({_esc(w["articles"].format(len(posts)))})</li>\n')
                inner += "</ul>\n"
            years: dict = {}
            for p in self.articles:
                years.setdefault(p.date.year, []).append(p)
            for y in sorted(years, reverse=True):
                inner += f'<h2 class="archive-year">{y}</h2>\n' + self.post_list(archive, years[y], False)
            self.files[archive] = self.wrap(
                archive, w["archive"], inner, self.default_css, kind="archive",
                extra={"posts": self.articles}).encode("utf-8")
        # one page for each folder that has a list ([一覧.<folder>])
        for x in self.sections.values():
            posts = self.in_sections[x.path]
            if x.url in user_urls:
                self.r.warnings.append(f"{x.url} comes from a page; the list of the folder is not made")
                continue
            if not posts:
                self.r.warnings.append(f"一覧.{x.path}: there is no page in the folder")
            inner = f'<h1>{_esc(x.title)}</h1>\n' + (f"<p>{_esc(x.note)}</p>\n" if x.note else "") + self.post_list(x.url, posts)
            self.files[x.url] = self.wrap(
                x.url, x.title, inner, self.default_css, x.note, kind="category",
                extra={"posts": posts, "scalars": {"カテゴリー": _esc(x.title)}}).encode("utf-8")
        # one page per category and per tag (a tag page uses the template of the category pages)
        for what, terms, url_of, words in (("category", self.cats, self._cat_url, w["category"]),
                                           ("tag", self.tags, self._tag_url, w["tag"])):
            for c, posts in terms.items():
                url = url_of(c)
                if url in user_urls or url in self.files:
                    self.r.warnings.append(f"{url} already exists; the {what} {c} has no page")
                    continue
                note = self.s.category_notes.get(c, "") if what == "category" else ""
                inner = f'<h1>{_esc(words.format(c))}</h1>\n' + (f"<p>{_esc(note)}</p>\n" if note else "") \
                    + self.post_list(url, posts)
                self.files[url] = self.wrap(
                    url, words.format(c), inner, self.default_css, note, kind="category",
                    extra={"posts": posts, "scalars": {"カテゴリー": _esc(c)}}).encode("utf-8")
            alike: dict = {}
            for c in terms:
                alike.setdefault(_same_term_key(c), []).append(c)
            for names in alike.values():
                if len(names) > 1:
                    self.r.warnings.append(f"these {what} names differ only in case or width: {', '.join(names)}")
        self.r.categories += [c for c in self.cats if c not in self.r.categories]
        self.r.tags += [c for c in self.tags if c not in self.r.tags]

    def not_found(self):
        """404.html: what the web server shows for an address that has no page.

        Cloudflare Pages answers such an address with the front page (as if it were there) when
        a site has no 404.html. The page is shown at any depth of the site, so its links start
        at the top of the site (`<base>`). A 404.html of the site itself is used as it is."""
        url = self.at(NOT_FOUND)          # Cloudflare Pages shows the nearest one above the address
        if url in self.files:
            return
        w = self.words
        body = (f'<h1 class="title">{_esc(w["missing"])}</h1>\n<p>{_esc(w["missing_note"])}</p>\n'
                f'<p><a href="index.html">{_esc(w["home"])}</a></p>\n')
        html = self.wrap(url, w["missing"], f'<article class="page">\n{body}</article>\n',
                         self.default_css, content=body)
        top = (urlsplit(self.s.url).path or "/") + self.base
        head = f'\n<base href="{_esc(top)}">\n<meta name="robots" content="noindex">'
        html = re.sub(r"(?i)<head\b[^>]*>", lambda m: m.group(0) + head, html, count=1)
        self.files[url] = html.encode("utf-8")
        self.made_not_found.add(url)

    def redirects(self):
        """A page at the old address of every renamed page, that sends the reader on."""
        for old, rel in sorted(self.renamed.items()):
            if old in self.never_public:
                continue
            page = self.page_urls.get(rel)
            url = posixpath.splitext(old)[0] + ".html"
            if page is None or url in self.files or page.url not in self.files:
                continue
            to = _esc(_href(url, page.url))
            canonical = _esc(_parts().address(self, page.url)) if self.s.url else to
            self.files[url] = (
                f'<!DOCTYPE html>\n<html lang="{_esc(self.s.language)}">\n<head>\n<meta charset="utf-8">\n'
                f'<meta http-equiv="refresh" content="0; url={to}">\n<meta name="robots" content="noindex">\n'
                f'<link rel="canonical" href="{canonical}">\n<title>{_esc(page.title)}</title>\n</head>\n'
                f'<body>\n<p><a href="{to}">{_esc(page.title)}</a></p>\n</body>\n</html>\n').encode("utf-8")
            self.r.redirects.append((url, page.url))

    def rfc822(self, d: _dt.datetime) -> str:
        days = ("Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun")
        months = ("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")
        tz = self.s.timezone if re.fullmatch(r"[+-]\d{4}", self.s.timezone) else "+0000"
        return (f"{days[d.weekday()]}, {d.day:02d} {months[d.month - 1]} {d.year} "
                f"{d.hour:02d}:{d.minute:02d}:{d.second:02d} {tz}")

    def _feed_body(self, p: Page) -> str:
        """The body of an article for the feed: without its title, every link from the top."""
        if p.members:
            return f"<p>{_esc(p.excerpt)}</p>"
        body = self.fill_forms(p, self.rewrite(p, p.body), show=False)
        h1 = re.search(r"<h1[^>]*>(.*?)</h1>\s*", body, re.S)
        if h1 and _html.unescape(re.sub(r"<[^>]+>", "", h1.group(1))).strip() == p.title:
            body = body[:h1.start()] + body[h1.end():]

        def fix(m):
            attr, q, link = m.group(1), m.group(2), _html.unescape(m.group(3))
            sp = urlsplit(link)
            if not link or sp.scheme or sp.netloc or link.startswith("/"):
                return m.group(0)
            if link.startswith("#"):
                path = p.url
            else:
                path = posixpath.normpath(posixpath.join(posixpath.dirname(p.url), unquote(sp.path) or "."))
            frag = "#" + sp.fragment if sp.fragment else ""
            return f"{attr}={q}{_esc(self.s.url + quote(path, safe='/-_.~') + frag)}{q}"

        return re.sub(r'\b(href|src|poster)=(["\'])(.*?)\2', fix, body, flags=re.S | re.I).strip()

    def feed(self):
        base = self.s.url
        if not base and self is self.top:
            self.r.warnings.append("URL is not set in the settings: feed.xml has relative links")

        def absolute(path: str) -> str:
            return base + quote(path, safe="/-_.~")

        def x(text: str) -> str:
            return _xml_escape(_XML_BAD.sub("", text))

        def cdata(text: str) -> str:
            return "<![CDATA[" + _XML_BAD.sub("", text).replace("]]>", "]]]]><![CDATA[>") + "]]>"

        lines = ['<?xml version="1.0" encoding="UTF-8"?>',
                 '<rss version="2.0" xmlns:atom="http://www.w3.org/2005/Atom" '
                 'xmlns:content="http://purl.org/rss/1.0/modules/content/" '
                 'xmlns:dc="http://purl.org/dc/elements/1.1/">', "<channel>",
                 f"<title>{x(self.site_title())}</title>",
                 f"<link>{x(base + self.base if base else './')}</link>",
                 f"<description>{x(self.s.description or self.site_title())}</description>",
                 f"<language>{x(self.s.language)}</language>"]
        if base:
            lines.append(f'<atom:link href="{x(absolute(self.at("feed.xml")))}" rel="self" type="application/rss+xml"/>')
        if self.articles:
            lines.append(f"<lastBuildDate>{self.rfc822(self.articles[0].date)}</lastBuildDate>")
        for p in self.articles[: max(self.s.feed_count, 0)]:
            link = absolute(p.url)
            lines += ["<item>", f"<title>{x(p.title)}</title>", f"<link>{x(link)}</link>",
                      f'<guid isPermaLink="true">{x(link)}</guid>',
                      f"<pubDate>{self.rfc822(p.date)}</pubDate>"]
            if p.author:
                lines.append(f"<dc:creator>{x(p.author)}</dc:creator>")
            lines += [f"<category>{x(c)}</category>" for c in dict.fromkeys(p.categories + p.tags)]
            lines.append(f"<description>{x(p.excerpt)}</description>")
            if not self.s.feed_excerpt:
                lines.append(f"<content:encoded>{cdata(self._feed_body(p))}</content:encoded>")
            lines.append("</item>")
        lines += ["</channel>", "</rss>", ""]
        self.files[self.at("feed.xml")] = "\n".join(lines).encode("utf-8")


def pictures_without_words(source: str, kind: str) -> list:
    """The pictures a page puts in without words for them, as written in the source (the
    engine's HTML does not keep the words, so the output cannot tell)."""
    found = []
    if kind == "md":
        source = re.sub(r"^ {0,3}(`{3,}|~{3,}).*?(?:^ {0,3}\1[`~]*[ \t\r]*$|\Z)", " ", source, flags=re.M | re.S)
        source = re.sub(r"(`+)(?!`).*?(?<!`)\1(?!`)", " ", source, flags=re.S)
        found += [m.strip("<>") for m in re.findall(r"!\[\s*\]\(\s*(<[^>\n]*>|[^)\s]+)", source)]
    elif kind == "adoc":
        found += re.findall(r"image::?([^\[\n:][^\[\n]*)\[\s*\]", source)
    for img in re.findall(r"<img\b[^>]*>", _RAW.sub("", source), re.I):
        alt = re.search(r"""\balt\s*=\s*(["'])(.*?)\1""", img, re.S | re.I)
        if not alt or not alt.group(2).strip():
            src = re.search(r"""\bsrc\s*=\s*(["'])(.*?)\1""", img, re.S | re.I)
            found.append(_html.unescape(src.group(2)) if src else "")
    return [f[:80] for f in found]


def _comment_html(text: str) -> str:
    """A reader's words as HTML: everything is text. Blank lines part paragraphs; an address
    (or a Markdown link to one) becomes a link."""
    out = []
    for para in re.split(r"\n[ \t]*\n", text.strip("\n")):
        parts, pos = [], 0
        for m in re.finditer(r"\[([^\]\n]*)\]\((https?://[^\s)]+)\)|(https?://[^\s<>()\"'、。]+)", para):
            url = m.group(2) or m.group(3)
            parts.append(_esc(para[pos:m.start()]))
            parts.append(f'<a href="{_esc(url)}" rel="nofollow ugc">{_esc(m.group(1) or url)}</a>')
            pos = m.end()
        parts.append(_esc(para[pos:]))
        out.append("<p>" + "<br>\n".join(re.sub(r"\\$", "", line) for line in "".join(parts).split("\n")) + "</p>\n")
    return "".join(out)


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


def _load_design(root: str, b: _Builder, r: Report) -> list:
    """Reads the templates of the design folder `root` into the builder. Returns the other files
    of the folder (CSS, pictures...) as (path under the output, source path)."""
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
        if rel in DESIGN_FILES.values() or rel in (DESIGN_NOTES, DESIGN_SHOT):
            continue
        files.append((rel, os.path.join(root, *rel.split("/"))))
    return files


def _former_names(folder: str) -> tuple:
    """(former path of a page -> its path now, the former paths it had while a draft), from the
    renames in the git history of the folder (empty without git). Links written with any former
    name lead to the page; an address it only had as a draft needs no page that sends on."""
    if not os.path.exists(os.path.join(folder, ".git")):
        return {}, set()

    def git(*args, data=None):
        try:
            return subprocess.run(["git", "-c", "core.quotepath=off", "-C", folder, *args], input=data,
                                  capture_output=True, check=False, **NO_CONSOLE).stdout
        except OSError:
            return b""

    log = git("log", "--no-merges", "--topo-order", "--reverse", "-M", "--diff-filter=ADR", "--name-status",
              "-z", "--relative", "--format=%x01%H").decode("utf-8", "replace")
    former: dict = {}      # path now -> {former path: the commit that renamed it}
    tokens = iter(log.split("\0"))
    commit = ""
    for t in tokens:
        t = t.lstrip("\n")
        if t.startswith("\x01"):
            commit, _, t = t[1:].partition("\n")
            if not t:
                continue
        if not t:
            continue
        if t[0] == "R":
            old, new = next(tokens), next(tokens)
            names = former.pop(old, {})
            names[old] = commit
            former[new] = names
        else:
            former.pop(next(tokens), None)      # added or removed: the path starts afresh
    wanted: list = []
    for now_at, names in former.items():
        if posixpath.splitext(now_at)[1].lower() in PAGE_SUFFIXES:
            wanted += [(old, now_at, c) for old, c in names.items()
                       if posixpath.splitext(old)[1].lower() in PAGE_SUFFIXES
                       and old.split("/")[0] not in SKIP_DIRS]
    if not wanted:
        return {}, set()
    # the files as they were under the old names, to leave out drafts (one git process)
    data = git("cat-file", "--batch", data="".join(f"{c}^:./{old}\n" for old, _n, c in wanted).encode("utf-8"))
    out: dict = {}
    drafts: set = set()
    pos = 0
    for old, now_at, _c in wanted:
        end = data.find(b"\n", pos)
        head = data[pos:end].split()
        pos = end + 1
        out[old] = now_at
        if not head or head[-1] in (b"missing", b"ambiguous"):
            continue
        size = int(head[-1])
        text = data[pos:pos + size].decode("utf-8", "replace")
        pos += size + 1
        suffix = posixpath.splitext(old)[1].lower()
        if suffix == ".html":
            reader = _HeadReader()
            reader.feed(text)
            meta = reader.meta
        else:
            meta = _front_matter(text)[0] if suffix == ".md" else _adoc_attributes(text)
        if _truthy(_meta_value(meta, "draft", "下書き") or ""):
            drafts.add(old)
    return out, drafts


def _login_of(folder: str, s: Settings, pages: list, r: Report, show: str | None):
    """The settings of the plugin 会員のログイン if it works on this site, or None: then the pages for
    members are left out. The preview (`show`) has the page itself."""
    from . import _members
    try:
        c = _members.load(folder)
        no = _members.why_not(s) if c.on else "「会員のログイン」のプラグインが無効なので、会員だけのページは公開しません。"
    except _members.SiteError as e:
        c, no = None, str(e)
    ours = [p for p in pages if p.members]
    for p in ours:
        p.members = p.rel != show
        if p.members and c:
            p.excerpt = c.words
    if no and (ours or c is None or c.on):
        r.warnings.append(no + (" " + "、".join(p.rel for p in ours if p.members)).rstrip())
    return None if no else c


def _static_files(folder: str) -> dict:
    """The files of 静的ファイル/: path under the output -> source path. A name with a dot at the start is
    left out (keys and passwords are often kept in one), but not the folder `.well-known`, which the
    owner of a site publishes on purpose."""
    top = os.path.join(folder, STATIC_DIR)
    found = {}
    for root, dirs, files in os.walk(top):
        dirs[:] = sorted(d for d in dirs if not d.startswith(".") or (d == ".well-known" and root == top))
        for name in sorted(files):
            path = os.path.join(root, name)
            rel = os.path.relpath(path, top).replace(os.sep, "/")
            # a link to a file outside the site must not be followed
            if not name.startswith(".") and _inside(folder, f"{STATIC_DIR}/{rel}"):
                found[rel] = path
    return found


def build(folder: str, out: str | None = None, now=None, _show: str | None = None,
          _design: str | None = None, _preview: bool = False) -> Report:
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
        pages = scan(folder, s, out_dir, r.warnings, stage, now, _show)
        default_css = _default_css(stage)
    finally:
        stage.close()
    r.skipped_drafts = [p.rel for p in pages if p.draft]
    waiting = sorted((p for p in pages if p.scheduled), key=lambda p: (p.date, p.rel))
    r.scheduled = [p.rel for p in waiting]
    r.next_scheduled = waiting[0].date.strftime("%Y-%m-%d %H:%M:%S") if waiting else ""
    pages = [p for p in pages if not p.draft and not p.scheduled]
    login = _login_of(folder, s, pages, r, _show)
    pages = [p for p in pages if not p.members or login]
    r.members = [p.rel for p in pages if p.members]
    from . import _shop
    shop = _shop.Site(folder, s, pages, r.warnings)
    r.untitled = [p.rel for p in pages if p.untitled]
    r.articles = sum(1 for p in pages if p.is_article)
    r.fixed_pages = len(pages) - r.articles

    b = _Builder(folder, s, pages, r)
    b.renamed, b.never_public = _former_names(folder)
    b.static = _static_files(folder)
    b.default_css, b.shop = default_css, shop
    if login:
        from . import _members
        b.login, b.login_address = login, _members.address(s)
    # another design folder for a preview ("" for the built-in layout)
    design_files = _load_design(os.path.join(folder, DESIGN_DIR) if _design is None else _design, b, r)
    # build the pages in a fixed order: all css names are decided by it
    b.css_for(default_css)
    from . import _analytics, _related, _toc
    b.toc, b.related = _toc.load(folder), _related.load(folder)
    b.analytics = None if _preview else _analytics.load(folder)
    b.take_social_image()
    for p in pages:
        _parts().take_picture(b, p)
    b.add_languages()
    of_page = {id(p): x for x in b.builders for p in x.articles + x.fixed}
    for p in pages:
        of_page.get(id(p), b).build_page(p)
    for x in b.builders:
        x.build_lists()
    shop.build(b)
    for x in b.builders:
        x.feed()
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
    for rel, src in sorted(b.static.items()):
        if rel in b.files:
            r.warnings.append(f"{STATIC_DIR}/{rel} replaces the file the build made at the same path")
        with open(src, "rb") as f:
            b.files[rel] = f.read()
        r.copied.append(rel)
    for x in b.builders:
        x.check_menus()
    for rel, src in sorted(b.copies.items()):       # files only a menu names
        if rel not in b.files:
            with open(src, "rb") as f:
                b.files[rel] = f.read()
            r.copied.append(rel)
    b.redirects()        # last: a file of the site at the old address wins
    for x in b.builders:
        x.not_found()
    if not s.search_engines:
        noindex = b'<meta name="robots" content="noindex">\n'
        for rel, data in b.files.items():
            if rel.endswith(".html") and noindex not in data:
                b.files[rel] = re.sub(rb"(?i)</head>", lambda m: noindex + m.group(0), data, count=1)
        b.files.setdefault("robots.txt", b"User-agent: *\nDisallow: /\n")
    _parts().sitemap(b)
    if login:
        r.private = b.finish_private()
    r.shop = shop.private(b)
    r.broken_links = sorted(set(r.broken_links))
    r.unknown_marks = sorted(b.unknown)
    r.forms = b.form_pages
    _write(out_dir, b.files, r)
    # the page for a missing address is not one of the pages of the site
    r.built = sorted(k for k in b.files if k.endswith(".html") and k not in b.made_not_found)
    return r


def _inside(folder: str, rel: str) -> str | None:
    """The path of `rel` (with "/") under the folder, or None if it is not in it, also through a link."""
    parts = rel.split("/")
    if any(p in ("", ".", "..") or "\x00" in p or (os.name == "nt" and re.search(r"[\\:]", p)) for p in parts):
        return None
    path, top = os.path.join(folder, *parts), os.path.realpath(folder)
    return path if os.path.realpath(path).startswith(top.rstrip(os.sep) + os.sep) else None


def _write(out_dir: str, files: dict, report: Report, manifest: str | None = None):
    """Writes the files; removes the files of the earlier build that this one did not
    write. Files that the build never wrote are left alone. `manifest`: where the list of the
    files is kept, when it must not be in the folder."""
    os.makedirs(out_dir, exist_ok=True)
    manifest = manifest or os.path.join(out_dir, MANIFEST)
    old = []
    if os.path.isfile(manifest):
        with open(manifest, "r", encoding="utf-8") as f:
            old = [l for l in f.read().split("\n") if l]
    for rel in sorted(files):
        path = _inside(out_dir, rel)
        if path is None:
            report.warnings.append(f"{rel}: 出力のフォルダーの外になるので、書きませんでした")
            del files[rel]          # not a file of the site: not in the list of it either
            continue
        os.makedirs(os.path.dirname(path), exist_ok=True)
        if os.path.isfile(path):
            with open(path, "rb") as f:
                if f.read() == files[rel]:
                    continue  # unchanged: keep the file (and its time) as it is
        with open(path, "wb") as f:
            f.write(files[rel])
    for rel in old:
        if rel not in files:
            path = _inside(out_dir, rel)
            if path and os.path.isfile(path):
                os.remove(path)
                report.removed.append(rel)
                d = os.path.abspath(os.path.dirname(path))
                while d != os.path.abspath(out_dir) and os.path.isdir(d) and not os.listdir(d):
                    os.rmdir(d)
                    d = os.path.dirname(d)
    with open(manifest, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(sorted(files)) + "\n")


_OPS = ("Article", "SaveResult", "PublishResult", "Conflict", "SiteError", "new_article", "list_articles",
        "save_draft", "resolve_conflicts", "publish", "serve_publish", "history", "status", "writer",
        "set_writer", "set_article_meta", "preview", "setup", "setup_key", "setup_check", "setup_server", "setup_clone",
        "setup_personal", "save_cloudflare", "check_cloudflare", "is_personal", "scheduled_due", "publish_refusal", "only_drafts", "fixed_pages", "ask_role", "undo_refused", "Refused", "admin_instructions", "add_writer", "parse_remote", "article_path", "new_page", "host_fingerprint", "add_image", "image_path",
        "import_wxr", "ImportReport")
_CONTENT_OPS = ("add_translation", "translations", "trash", "trash_list", "restore", "empty_trash", "rename_page", "list_terms", "rename_term",
                "diff", "restore_version", "list_images")
_FORM_OPS = ("Form", "Mail", "list_forms", "get_form", "save_form", "copy_form", "delete_form", "add_form_page",
             "check_form")
_INQUIRY_OPS = ("start_forms", "fetch_inquiries", "list_inquiries", "set_inquiries", "delete_inquiries")
_PLUGIN_OPS = ("Plugin", "list_plugins", "set_plugin")
_MEMBER_OPS = ("list_members", "add_members", "set_members", "delete_members")
_SHOP_OPS = ("Product", "list_products", "new_product")
_ORDER_OPS = ("list_orders", "change_order", "resend_order", "delete_orders", "list_stock", "set_stock")
_COMMENT_OPS = ("check_submission", "judge", "read_comments", "review_comments", "moderate_comment")


def __getattr__(name):
    """The operations of the site app are in `_siteops`; they are loaded when first used."""
    if name in _OPS:
        from . import _siteops
        return getattr(_siteops, name)
    if name in _CONTENT_OPS:
        from . import _sitecontent
        return getattr(_sitecontent, name)
    if name in _COMMENT_OPS:
        from . import _comments
        return getattr(_comments, name)
    if name in _FORM_OPS:
        from . import _forms
        return getattr(_forms, name)
    if name in _INQUIRY_OPS:
        from . import _inquiries
        return getattr(_inquiries, name)
    if name in _PLUGIN_OPS:
        from . import _plugins
        return getattr(_plugins, name)
    if name in _MEMBER_OPS:
        from . import _members
        return getattr(_members, name)
    if name in _SHOP_OPS:
        from . import _shop
        return getattr(_shop, name)
    if name in _ORDER_OPS:
        from . import _orders
        return getattr(_orders, name)
    raise AttributeError(f"module {__name__!r} has no attribute {name!r}")


def use_own_git():
    """The package for Windows has a git of its own, next to its Python: Windows comes with none.
    It is the first one on PATH, so that every PC uses the version that was tested."""
    d = os.path.join(os.path.dirname(sys.prefix), "git", "cmd")
    if os.name == "nt" and os.path.isfile(os.path.join(sys.prefix, "officepress-app")) and os.path.isdir(d):
        os.environ["PATH"] = d + os.pathsep + os.environ.get("PATH", "")


def main(argv: list | None = None) -> int:
    argv = list(sys.argv[1:] if argv is None else argv)
    use_own_git()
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
