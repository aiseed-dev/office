"""The operations of the site app, in Python and on the command line (`officepress`).

    from officepress import site
    path = site.new_article("~/blog", "新製品のお知らせ", categories=["お知らせ"])
    site.save_draft("~/blog")          # record the changes and share them through the server
    site.publish("~/blog")             # save, then build and publish on the server

The site folder is a git repository whose `origin` is a bare repository on the server. The
writers never see git: this module records, merges and sends. Everything goes through the
system `git`, `ssh` and `ssh-keygen`, with the user's own ssh settings (BatchMode, no
passwords). `OFFICEWORK_SSH_CONFIG` names an ssh config file for tests (as in face/src/sftp.rs).

The Flet app only puts a screen on these functions; nothing is done only in the screen.
"""

from __future__ import annotations

import datetime as _dt
import json
import os
import re
import shlex
import shutil
import socket
import subprocess
import sys
import tempfile
import unicodedata
from dataclasses import dataclass, field, fields, is_dataclass

from . import _edition
from . import _siteserver as _server
from . import site as _site

__all__ = ["Article", "SaveResult", "PublishResult", "Conflict", "SiteError", "new_article",
           "article_path", "new_page", "list_articles", "save_draft", "resolve_conflicts", "publish",
           "serve_publish", "history", "status", "writer", "set_writer", "setup", "setup_key",
           "setup_check", "setup_server", "setup_clone", "admin_instructions", "add_writer", "parse_remote",
           "setup_personal", "save_cloudflare", "check_cloudflare", "is_personal", "scheduled_due", "publish_refusal",
           "only_drafts", "fixed_pages", "ask_role", "undo_refused", "Refused",
           "host_fingerprint", "set_article_meta", "preview", "add_image", "image_path", "IMAGE_TYPES", "IMAGE_MAX_SIDE", "import_wxr", "ImportReport"]

CONFIG_ENV = "OFFICEWORK_SSH_CONFIG"
DEFAULT_BRANCH = "main"
# A new key is ECDSA P-384, under the name ssh looks for by itself. An Ed25519 key that is there
# already is used as it is.
NEW_KEY = "~/.ssh/id_ecdsa"
OLD_KEY = "~/.ssh/id_ed25519"
SLUG_MAX = 40


class SiteError(Exception):
    """A failure that the caller can show as it is (the message is for people)."""


# ---------------------------------------------------------------- results


def _jsonable(x):
    if is_dataclass(x) and not isinstance(x, type):
        return {f.name: _jsonable(getattr(x, f.name)) for f in fields(x)}
    if isinstance(x, dict):
        return {str(k): _jsonable(v) for k, v in x.items()}
    if isinstance(x, (list, tuple)):
        return [_jsonable(v) for v in x]
    if isinstance(x, (_dt.datetime, _dt.date)):
        return x.isoformat(sep=" ") if isinstance(x, _dt.datetime) and (x.hour or x.minute) \
            else x.strftime("%Y-%m-%d")
    return x


class _Result:
    def to_dict(self) -> dict:
        return _jsonable(self)


@dataclass
class Article(_Result):
    """One page of the site, as listed by `list_articles`."""
    path: str                 # under the site folder, with "/"
    abs: str = ""
    kind: str = "article"     # "article" (has a date) | "page" (fixed page)
    format: str = "md"        # "md" | "adoc" | "html"
    title: str = ""
    date: _dt.datetime | None = None
    categories: list = field(default_factory=list)
    tags: list = field(default_factory=list)
    author: str = ""
    order: int = 0            # the place of a fixed page in the default menu
    draft: bool = False
    summary: str = ""         # as written in the head of the page
    image: str = ""           # the featured picture: a link as written in the head of the page
    members: bool = False     # only the members of the site can read it (`_members`)
    product_data: dict = field(default_factory=dict)    # the lines of a product (`_shop`), as written
    scheduled: bool = False   # not a draft, but dated later than now: the build leaves it out until then
    changed: bool = False     # not saved yet (new, edited or deleted since the last save)
    state: str = ""           # "" | "new" | "modified" | "deleted"


@dataclass
class Conflict(_Result):
    """A file that git could not merge. `ours` is the writer's text, `theirs` the server's."""
    path: str
    kind: str = "both_modified"   # both_modified | both_added | deleted_by_us | deleted_by_them
    ours: str | None = None       # None: deleted on that side
    theirs: str | None = None
    base: str | None = None
    binary: bool = False
    merged: str = ""              # the merge with <<<<<<< ours / ======= / >>>>>>> theirs marks
    hunks: list = field(default_factory=list)   # [{"ours": str, "theirs": str}] the lines in dispute


@dataclass
class Refused(_Result):
    """A changed file that the server refuses from a writer who may change only their own drafts."""
    path: str
    kind: str = ""      # "draft": it would be all right as a draft; else "server", "place", "author"
    reason: str = ""


@dataclass
class SaveResult(_Result):
    """What `save_draft` did.

    status: "saved" | "nothing" | "needs_name" | "conflict" | "offline" | "refused" | "error"
    """
    status: str = ""
    folder: str = ""
    commit: str = ""              # the commit made by this save ("" if there was nothing to record)
    files: list = field(default_factory=list)     # the files recorded
    merged: bool = False          # the server's changes were taken in
    pushed: bool = False          # sent to the server
    personal: bool = False        # a site of one person: there is no server
    conflicts: list = field(default_factory=list)  # list of Conflict (status "conflict")
    refused: list = field(default_factory=list)    # list of Refused (status "refused"; see `undo_refused`)
    error: str = ""
    message: str = ""             # one line for the writer


@dataclass
class PublishResult(_Result):
    """What `publish` did. status: "published" | "failed", "refused" (the writer's role may not
    publish; what was saved is on the server), or the status of the save that stopped it
    ("needs_name", "conflict", "offline", "refused", "error")."""
    status: str = ""
    target: str = ""              # "folder" | "cloudflare" | "export" (the edition of the Store)
    url: str = ""                 # Cloudflare: the address of the deployment
    commit: str = ""              # the commit that was built on the server
    pages: int = 0
    articles: int = 0
    scheduled: list = field(default_factory=list)   # articles that wait for their date
    next_scheduled: str = ""                        # the nearest of those dates ("" if none)
    warnings: list = field(default_factory=list)
    broken_links: list = field(default_factory=list)
    token_present: bool | None = None   # Cloudflare: the server (or this PC) has the token (never its value)
    personal: bool = False        # built on this PC and sent to Cloudflare Pages
    folder: str = ""              # "export": the folder that the writer publishes by hand
    files: int = 0                # "export": the number of its files
    error: str = ""
    message: str = ""
    save: SaveResult | None = None


# ---------------------------------------------------------------- process helpers


class _R:
    def __init__(self, rc: int, out: bytes, err: bytes):
        self.rc, self.raw, self.err_raw = rc, out, err

    @property
    def out(self) -> str:
        return self.raw.decode("utf-8", "replace")

    @property
    def err(self) -> str:
        return self.err_raw.decode("utf-8", "replace")

    @property
    def ok(self) -> bool:
        return self.rc == 0


def _env(extra: dict | None = None) -> dict:
    env = dict(os.environ)
    env["LC_ALL"] = "C"
    env["GIT_TERMINAL_PROMPT"] = "0"
    env["GIT_MERGE_AUTOEDIT"] = "no"
    cfg = os.environ.get(CONFIG_ENV)
    if cfg:
        env["GIT_SSH_COMMAND"] = "ssh -F " + shlex.quote(cfg) + " -o BatchMode=yes"
    elif not env.get("GIT_SSH_COMMAND"):
        env["GIT_SSH_COMMAND"] = "ssh -o BatchMode=yes"
    if extra:
        env.update(extra)
    return env


def _run(cmd: list, *, input: bytes | None = None, env: dict | None = None, timeout: float = 300,
         cwd: str | None = None) -> _R:
    try:
        cp = subprocess.run(cmd, input=input, capture_output=True, env=env or _env(), timeout=timeout,
                            cwd=cwd, **_site.NO_CONSOLE)
    except FileNotFoundError:
        raise SiteError(f"the command '{cmd[0]}' is not installed")
    except subprocess.TimeoutExpired:
        raise SiteError(f"'{cmd[0]}' did not finish in {int(timeout)} seconds")
    return _R(cp.returncode, cp.stdout, cp.stderr)


def _git(folder: str, *args: str, input: bytes | None = None, check: bool = True,
         extra_env: dict | None = None, timeout: float = 300) -> _R:
    cmd = ["git", "-c", "core.quotepath=off", "-c", "core.autocrlf=false", "-c", "core.safecrlf=false",
           "-C", folder, *args]
    r = _run(cmd, input=input, env=_env(extra_env), timeout=timeout)
    if check and r.rc != 0:
        raise SiteError(f"git {args[0]}: {(r.err or r.out).strip()}")
    return r


# ---------------------------------------------------------------- the server address


@dataclass
class Remote:
    url: str
    host: str | None = None   # None: a path on this PC (tests, or the server itself)
    user: str = ""
    port: int | None = None
    path: str = ""

    @property
    def target(self) -> str:
        return f"{self.user}@{self.host}" if self.user else (self.host or "")


def parse_remote(url: str) -> Remote:
    """`ssh://user@host:port/path`, `user@host:path` or a plain path (a repository on this PC).
    A host or user that ssh would read as an option is refused."""
    u = url.strip()

    def named(r: Remote) -> Remote:
        for name in (r.host, r.user):
            if name.startswith("-") or re.search(r"[\s\x00-\x1f\x7f]", name):
                raise SiteError(f"サーバーのアドレスが正しくありません: {u[:80]!r}(site@example.com:/srv/blog.git の形で書きます)")
        return r
    m = re.match(r"^ssh://(?:([^@/]+)@)?([^:/]+)(?::(\d+))?(/.*)$", u)
    if m:
        return named(Remote(u, m.group(2), m.group(1) or "", int(m.group(3)) if m.group(3) else None, m.group(4)))
    if u.startswith("file://"):
        return Remote(u, None, path=u[7:])
    m = re.match(r"^(?:([^@/:]+)@)?([^/:@]+):(.+)$", u)
    if m and not re.match(r"^[A-Za-z]:[\\/]", u):
        return named(Remote(u, m.group(2), m.group(1) or "", None, m.group(3)))
    return Remote(u, None, path=os.path.expanduser(u))


def _split_command(text: str, windows: bool = os.name == "nt") -> list:
    """`サーバーのPython` as a list of arguments: the path of a program (which may have blanks),
    or a command such as `env A=1 /opt/python`. On Windows a backslash belongs to the path."""
    t = (text or "").strip() or _server.default_python()
    if os.path.isfile(t):
        return [t]
    if not windows:
        return shlex.split(t)
    return [a[1:-1] if len(a) > 1 and a[0] == a[-1] and a[0] in "\"'" else a
            for a in shlex.split(t, posix=False)]


def _default_work_copy(path: str) -> str:
    p = path.rstrip("/")
    return p[:-4] if p.endswith(".git") else p + "-work"


def _ssh_base(remote: Remote, accept_new_host_key: bool = False) -> list:
    cmd = ["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10",
           "-o", "ServerAliveInterval=5", "-o", "ServerAliveCountMax=3"]
    cfg = os.environ.get(CONFIG_ENV)
    if cfg:
        cmd += ["-F", cfg]
    if accept_new_host_key:
        cmd += ["-o", "StrictHostKeyChecking=accept-new"]
    if remote.port:
        cmd += ["-p", str(remote.port)]
    return cmd + ["--", remote.target]       # what follows is the command: ssh reads no more options


def _on_server(remote: Remote, argv: list, *, input: bytes | None = None, timeout: float = 600,
               accept_new_host_key: bool = False) -> _R:
    """Runs a command on the server over ssh. With a path on this PC, runs it here."""
    if remote.host is None:
        env = _env()
        root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
        env["PYTHONPATH"] = root + (os.pathsep + env["PYTHONPATH"] if env.get("PYTHONPATH") else "")
        return _run(argv, input=input, env=env, timeout=timeout)
    cmd = _ssh_base(remote, accept_new_host_key) + [" ".join(shlex.quote(a) for a in argv)]
    return _run(cmd, input=input, timeout=timeout)


def _refusal(r: _R) -> str:
    """The sentence with which the forced command refused ("" if the failure is another one)."""
    if r.rc != 126:
        return ""
    return next((l[len("officepress: "):] for l in r.err.splitlines() if l.startswith("officepress: ")), "")


# ---------------------------------------------------------------- the site folder


def _site_folder(folder: str) -> str:
    f = os.path.abspath(os.path.expanduser(folder))
    if not os.path.isdir(f):
        raise SiteError(f"not a folder: {f}")
    return f


def _repo_folder(folder: str) -> str:
    f = _site_folder(folder)
    if not os.path.exists(os.path.join(f, ".git")):
        raise SiteError(f"{f} is not a site folder from the server (no git repository). "
                        "Make it with setup_clone / `setup-clone`")
    return f


def _branch(folder: str) -> str:
    r = _git(folder, "symbolic-ref", "--short", "-q", "HEAD", check=False)
    return r.out.strip() or DEFAULT_BRANCH


def _born(folder: str) -> bool:
    return _git(folder, "rev-parse", "--verify", "-q", "HEAD", check=False).ok


def _origin(folder: str) -> str | None:
    r = _git(folder, "remote", "get-url", "origin", check=False)
    return r.out.strip() if r.ok and r.out.strip() else None


def _exclude_output(settings) -> list:
    """The pathspecs that are never recorded: the built site, the lock files that an editor
    leaves while a file is open (`.~lock.<name>#`) and the old versions that the editor keeps
    (`.jo-history`)."""
    return [":(exclude)" + settings.output.strip("/"), ":(exclude,glob)**/.~lock.*#",
            ":(exclude,glob)**/.jo-history/**"]


def _changes(folder: str, settings) -> dict:
    """path -> "new" | "modified" | "deleted" for everything not recorded yet."""
    r = _git(folder, "status", "--porcelain", "-z", "-uall", "--", ".", *_exclude_output(settings),
             check=False)
    out = {}
    parts = r.out.split("\0")
    i = 0
    while i < len(parts):
        e = parts[i]
        i += 1
        if len(e) < 4:
            continue
        xy, path = e[:2], e[3:]
        if xy[0] in "RC":
            i += 1   # the old name follows
        if xy == "??" or "A" in xy:
            out[path] = "new"
        elif "D" in xy:
            out[path] = "deleted"
        else:
            out[path] = "modified"
    return out


# ---------------------------------------------------------------- the writer


def writer(folder: str) -> dict:
    """The writer's name and e-mail from git's settings: {"name": str, "email": str}. An empty
    name means that the app has to ask for it (`set_writer`)."""
    f = _repo_folder(folder)
    name = _git(f, "config", "user.name", check=False).out.strip()
    email = _git(f, "config", "user.email", check=False).out.strip()
    return {"name": name, "email": email}


def set_writer(folder: str, name: str, email: str | None = None, role: str | None = None) -> dict:
    """Keeps the writer's name in this site folder's git settings (not in the global ones).
    `role` is what the server's list says; the app then leaves out what the role may not do."""
    f = _repo_folder(folder)
    name = " ".join(name.split())
    if not name:
        raise SiteError("the name is empty")
    _git(f, "config", "user.name", name)
    if email:
        _git(f, "config", "user.email", email.strip())
    if role:
        _git(f, "config", _ROLE, role)
    return writer(f)


_ROLE = "officepress.role"      # what the server said last. The server checks its own list


def only_drafts(folder: str) -> bool:
    """True if the writer's role may change only their own drafts (寄稿者), as far as this PC knows."""
    return _git(_site_folder(folder), "config", _ROLE, check=False).out.strip() in _server.DRAFT_ROLES


def article_base(read) -> str:
    """The folder of the posts. `read(name)` gives the bytes of a settings file, or None."""
    for name in _site.SETTINGS_NAMES:
        data = read(name)
        if data is not None:
            with tempfile.TemporaryDirectory(prefix="ow-settings-") as tmp:
                with open(os.path.join(tmp, name), "wb") as fh:
                    fh.write(data)
                return _article_base(_site.load_settings(tmp))
    return _article_base(_site.Settings())


def _article_base(s) -> str:
    return (s.article_folder or "記事").strip("/")


def fixed_pages(folder: str, articles: list) -> set:
    """The paths of those `Article`s that a writer who may change only their own drafts may not
    change (the server's rule, on the files as they are now)."""
    f = _site_folder(folder)
    name, base = writer(f)["name"], _article_base(_site.load_settings(f))
    return {a.path for a in articles if _server.draft_refusal(a.path, a.author, a.draft, name, base)[0]}


def ask_role(folder: str) -> str:
    """Asks the server for the role of this PC's writer, and keeps the answer. "" if there is no
    server or it did not answer."""
    f = _repo_folder(folder)
    s = _site.load_settings(f)
    url = _origin(f) or s.repo
    if _personal(s) or not url:
        return ""
    remote = parse_remote(url)
    if remote.host is None:
        return ""
    try:
        r = _on_server(remote, ["officepress-whoami"], timeout=60)
        role = str(json.loads(r.out).get("role") or "") if r.ok else ""
    except (SiteError, ValueError, AttributeError):
        return ""
    if role:
        _git(f, "config", _ROLE, role)
    return role


def _commit_env(folder: str) -> dict:
    # A name is required before this runs; the e-mail is not shown anywhere, so a missing one
    # does not stop the writer.
    if not _git(folder, "config", "user.email", check=False).out.strip():
        return {"GIT_AUTHOR_EMAIL": "writer@localhost", "GIT_COMMITTER_EMAIL": "writer@localhost"}
    return {}


# ---------------------------------------------------------------- 1. a new article


# Characters that are dropped, not turned into "-" (WordPress: sanitize_title_with_dashes):
# quotes and accents, (C) (R) degree ellipsis TM, and characters without width.
_DROPPED = dict.fromkeys(map(ord, "'\"`\u00b4\u2018\u2019\u201a\u201b\u201c\u201d\u201e\u201f\u00ab\u00bb\u2039\u203a"
                                  "\u02ca\u02cb\u02bc\u02b9\u02ba\u00a9\u00ae\u00b0\u2026\u2122\u00ad"
                                  "\u200b\u200c\u200d\u200e\u200f\u202a\u202b\u202c\u202d\u202e\u2060\ufeff"))
# Latin letters that have no decomposition (WordPress: remove_accents)
_LATIN = str.maketrans({"ß": "s", "æ": "ae", "œ": "oe", "ø": "o", "đ": "d", "ð": "d", "ł": "l", "þ": "th", "ħ": "h"})


def _plain_latin(t: str) -> str:
    """Removes the accents of Latin letters only (a Japanese voiced mark stays)."""
    out, latin = [], False
    for c in unicodedata.normalize("NFD", t):
        if unicodedata.combining(c):
            if latin:
                continue
        else:
            latin = c.isascii() and c.isalpha()
        out.append(c)
    return unicodedata.normalize("NFC", "".join(out)).translate(_LATIN)


def _slug(title: str) -> str:
    t = re.sub(r"</?[A-Za-z!][^<>]*>", "", unicodedata.normalize("NFC", title))
    t = _plain_latin(t.strip().lower().translate(_DROPPED).replace("×", "x"))
    chars = [c if (unicodedata.category(c)[0] in "LNM" or c == "_") else "-" for c in t]
    s = re.sub(r"-+", "-", "".join(chars)).strip("-")[:SLUG_MAX].rstrip("-")
    return s or "untitled"


def _as_date(date) -> _dt.datetime:
    if date is None:
        d = _dt.date.today()
        return _dt.datetime(d.year, d.month, d.day)
    if isinstance(date, _dt.datetime):
        return date.replace(tzinfo=None, second=0, microsecond=0)
    if isinstance(date, _dt.date):
        return _dt.datetime(date.year, date.month, date.day)
    d = _site._parse_date(date)
    if d is None:
        raise SiteError(f"the date '{date}' cannot be read (write 2026-12-21)")
    return d


def _categories(cats) -> list:
    if cats is None:
        return []
    items = [cats] if isinstance(cats, str) else list(cats)
    items = [p for i in items for p in re.split(r"[,、]", str(i))]   # "a, b" in one item is two
    out = []
    for c in items:
        c = re.sub(r"[\[\]\"'\n]", " ", c).strip()
        c = " ".join(c.split())
        if c and c not in out:
            out.append(c)
    return out


def _fm_list(items: list) -> str:
    """`[a, b]` for front matter; a name that YAML would read otherwise is quoted."""
    return "[" + ", ".join(f'"{c}"' if re.match(r"[#&*!|>%@`{?-]", c) or " #" in c or ": " in c else c
                           for c in items) + "]"


def _fm_text(s: str) -> str:
    s = " ".join(s.split())
    if '"' not in s:
        return f'"{s}"'
    if "'" not in s:
        return f"'{s}'"
    return '"' + s.replace('"', "”") + '"'


def article_path(folder: str, title: str, date=None) -> str:
    """The path (under the site folder, with "/") that `new_article` would use for this title
    and date: `<article folder>/<YYYY>/<YYYY-MM-DD>-<title>.md`.

    The title part keeps letters and digits of any language (Japanese stays Japanese), turns
    every run of other characters into one `-`, is lower-case, and is cut at 40 characters
    (`untitled` if nothing is left). If the file is already there, `-2`, `-3` ... follows."""
    f = _site_folder(folder)
    s = _site.load_settings(f)
    d = _as_date(date)
    base = _article_base(s)
    sub = f"{base}/{d.year:04d}"
    here = os.path.join(f, *sub.split("/"))
    taken = {n.lower() for n in os.listdir(here)} if os.path.isdir(here) else set()
    stem = f"{d:%Y-%m-%d}-{_slug(title)}"
    name, n = stem, 1
    while any(name.lower() + x in taken for x in _site.PAGE_SUFFIXES):
        n += 1
        name = f"{stem}-{n}"
    name += ".md"
    return f"{sub}/{name}"


def new_article(folder: str, title: str, categories=None, date=None, draft: bool = False, tags=None,
                body: str = "") -> str:
    """Makes a new Markdown article with its front matter. Returns the absolute path.

    The file is `<article folder>/<YYYY>/<YYYY-MM-DD>-<title>.md` (see `article_path`). The
    front matter has `title`, `date`, `author` (the writer's name, if this site folder has one),
    `category` and `tags` (if any) and `draft: true` (if asked). `body` is Markdown."""
    title = " ".join(str(title).split())
    if not title:
        raise SiteError("the title is empty")
    f = _site_folder(folder)
    d = _as_date(date)
    rel = article_path(f, title, d)
    cats = _categories(categories)
    when = f"{d:%Y-%m-%d %H:%M}" if (d.hour or d.minute) else f"{d:%Y-%m-%d}"
    lines = ["---", f"title: {_fm_text(title)}", f"date: {when}"]
    author = ""
    if os.path.exists(os.path.join(f, ".git")):
        author = _git(f, "config", "user.name", check=False).out.strip()
    if author:
        lines.append(f"author: {_fm_text(author)}")
    if cats:
        lines.append("category: " + _fm_list(cats))
    if _categories(tags):
        lines.append("tags: " + _fm_list(_categories(tags)))
    if draft:
        lines.append("draft: true")
    lines += ["---", "", ""]
    text = str(body).replace("\r\n", "\n").strip("\n")
    path = os.path.join(f, *rel.split("/"))
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "x", encoding="utf-8", newline="\n") as fh:
        fh.write("\n".join(lines) + (text + "\n" if text.strip() else ""))
    return path


# Names the build or Windows keeps for itself, for a fixed page (WordPress keeps the names of
# the feeds free in the same way)
_RESERVED_PAGES = ("index", "archive", "feed", "category", "tag")
_WINDOWS_NAMES = re.compile(r"^(con|prn|aux|nul|com\d|lpt\d)$")


def check_page_name(slug: str, folder_rel: str = ""):
    """Refuses the name of a fixed page that the build makes itself."""
    if not folder_rel and slug in _RESERVED_PAGES:
        raise SiteError(f"「{slug}」は、ビルドが作るページの名前です。別のタイトルにしてください")


def new_page(folder: str, title: str, parent: str = "", order: int | None = None, draft: bool = False) -> str:
    """Makes a new fixed page (no date) as `<parent folder>/<title>.md`; -2, -3 ... if the name
    is taken. `order` sets the place in the default menu. Returns the absolute path."""
    title = " ".join(str(title).split())
    if not title:
        raise SiteError("the title is empty")
    f = _site_folder(folder)
    parent = parent.replace(os.sep, "/").strip("/")
    parts = parent.split("/") if parent else []
    if any(p.startswith(".") or p in _site.SKIP_DIRS or p == IMAGE_DIR for p in parts):
        raise SiteError(f"a page cannot be put in this folder: {parent}")
    slug = _slug(title)
    check_page_name(slug, parent)
    here = os.path.join(f, *parts)
    taken = {n.lower() for n in os.listdir(here)} if os.path.isdir(here) else set()
    name, n = slug, 1
    # a name is taken in any page format: a.md and a.html would build the same page
    while _WINDOWS_NAMES.match(name) or any(name + x in taken for x in _site.PAGE_SUFFIXES):
        n += 1
        name = f"{slug}-{n}"
    lines = ["---", f"title: {_fm_text(title)}"]
    if order is not None:
        lines.append(f"order: {int(order)}")
    if draft:
        lines.append("draft: true")
    lines += ["---", "", ""]
    os.makedirs(here, exist_ok=True)
    path = os.path.join(here, name + ".md")
    with open(path, "x", encoding="utf-8", newline="\n") as fh:
        fh.write("\n".join(lines))
    return path


# ---------------------------------------------------------------- 2. the list


def _read_info(folder: str, rel: str) -> Article:
    path = os.path.join(folder, *rel.split("/"))
    try:
        with open(path, "rb") as fh:
            text = fh.read().decode("utf-8", "replace")
    except OSError:
        text = ""
    a = _info_of(rel, text)
    a.abs = path
    return a


def _info_of(rel: str, text: str) -> Article:
    """What the head of a page says, read as the build reads it."""
    a = Article(path=rel)
    suffix = rel.rsplit(".", 1)[-1].lower()
    a.format = suffix
    page = _site.Page(rel=rel, kind=suffix)
    if suffix == "html":
        head = _site._HeadReader()
        head.feed(text)
        meta = dict(head.meta)
        meta["title"] = head.title.strip()
        _site._apply_meta(page, meta, [])
        if not page.categories:
            page.categories = _site._as_list(head.meta.get("keywords"))
    else:
        meta = _site._front_matter(text)[0] if suffix == "md" else _site._adoc_attributes(text)
        _site._apply_meta(page, meta, [])
        if not page.title and suffix == "md":
            h = re.search(r"^#[ \t]+(.+?)[ \t#]*$", _site._front_matter(text)[1], re.M)
            if h:
                page.title = h.group(1).strip()
    a.title = page.title or rel.rsplit("/", 1)[-1].rsplit(".", 1)[0]
    a.date, a.categories, a.draft, a.tags = page.date, page.categories, page.draft, page.tags
    a.author, a.order, a.members = page.author, page.order, page.members
    a.summary, a.image, a.product_data = page.summary, page.image, page.product_data
    a.kind = "article" if page.date else "page"
    return a


def list_articles(folder: str, include_pages: bool = True, now=None) -> list:
    """The pages of the site as a list of `Article`: articles first (newest first), then the
    fixed pages by path. `changed` tells that the file is not recorded yet; `scheduled` that a
    published article is dated later than `now` (default the present time; see `site.build`).
    Reads the file heads only, so it is fast."""
    f = _site_folder(folder)
    s = _site.load_settings(f)
    now_local = _site.site_now(s, now)
    changes = _changes(f, s) if os.path.exists(os.path.join(f, ".git")) else {}
    out_abs = os.path.abspath(os.path.join(f, s.output))
    settings_name = os.path.basename(_site.settings_path(f) or "")
    items = []
    for rel in _site._walk(f, out_abs):
        suffix = os.path.splitext(rel)[1].lower()
        if suffix not in _site.PAGE_SUFFIXES or rel == settings_name:
            continue
        a = _read_info(f, rel)
        a.state = changes.get(rel, "")
        a.changed = bool(a.state)
        a.scheduled = not a.draft and _site.is_scheduled(a.date, now_local)
        if a.kind == "page" and not include_pages:
            continue
        items.append(a)
    arts = sorted((a for a in items if a.kind == "article"), key=lambda a: (a.date, a.path), reverse=True)
    pages = sorted((a for a in items if a.kind == "page"), key=lambda a: a.path)
    return arts + pages


_FM_KEYS = {"title": ("title", "タイトル", "題名"), "date": ("date", "日付"),
            "category": ("category", "categories", "カテゴリー", "カテゴリ", "分類"),
            "tags": ("tags", "tag", "タグ"),
            "draft": ("draft", "下書き"), "members": ("members", "会員だけ"),
            "author": ("author", "著者"), "summary": _site._SUMMARY_NAMES, "image": ("image", "画像"), **_site.PRODUCT_NAMES}


def set_article_meta(folder: str, path: str, title: str | None = None, categories=None,
                     date=None, draft: bool | None = None, tags=None, members: bool | None = None,
                     author: str | None = None, summary: str | None = None, image: str | None = None,
                     product: dict | None = None) -> Article:
    """Writes the title, categories, tags, date, draft mark, mark for members, author, summary and featured picture of a Markdown article
    into its front matter. An argument that is None is left as it is. Only the lines of those keys change; the
    other lines of the file are kept byte for byte, and a file without front matter gets one.
    `product` has lines of 商品データ (the keys of `site.PRODUCT_NAMES`); "" takes a line out.
    `path` is under the site folder (as `Article.path`). Returns the article as listed."""
    f = _site_folder(folder)
    rel = path.replace(os.sep, "/")
    full = os.path.join(f, *rel.split("/"))
    if not rel.lower().endswith(".md"):
        raise SiteError("only a Markdown article keeps these in its front matter")
    if not os.path.isfile(full):
        raise SiteError(f"no such article: {rel}")
    with open(full, "rb") as fh:
        raw = fh.read().decode("utf-8")
    bom = "\ufeff" if raw.startswith("\ufeff") else ""
    lines = raw[len(bom):].split("\n")
    has_fm = lines[0].rstrip() == "---"
    end = next((i for i in range(1, len(lines)) if lines[i].rstrip() in ("---", "...")), None) if has_fm else None
    has_fm = has_fm and end is not None
    cr = "\r" if "\r\n" in raw else ""
    new: dict = {}
    if title is not None:
        t = " ".join(str(title).split())
        if not t:
            raise SiteError("the title is empty")
        new["title"] = f"title: {_fm_text(t)}"
    if date is not None:
        d = _as_date(date)
        new["date"] = "date: " + (f"{d:%Y-%m-%d %H:%M}" if (d.hour or d.minute) else f"{d:%Y-%m-%d}")
    if categories is not None:
        cats = _categories(categories)
        new["category"] = ("category: " + _fm_list(cats)) if cats else ""
    if tags is not None:
        names = _categories(tags)
        new["tags"] = ("tags: " + _fm_list(names)) if names else ""
    if draft is not None:
        new["draft"] = "draft: true" if draft else ""
    if members is not None:
        new["members"] = "members: true" if members else ""
    for name, value in (("author", author), ("summary", summary), ("image", image)):
        if value is not None:
            new[name] = f"{name}: {_fm_text(str(value))}" if str(value).strip() else ""
    for name, value in (product or {}).items():
        if name not in _site.PRODUCT_NAMES or not re.fullmatch(r"[\w.,-]*", str(value)):
            raise SiteError(f"商品データの形が正しくありません: {name}")
        new[name] = f"{name}: {value}" if value else ""
    head = lines[1:end] if has_fm else []
    rest = lines[end + 1:] if has_fm else lines
    out: list = []
    done: set = set()
    skip_items = False
    open_list = False
    for line in head:
        if open_list:
            if not re.match(r"^[^\s\]][^:\[\]]*:(\s|$)", line):
                open_list = not _site._strip_comment(line).rstrip().endswith("]")
                continue
            open_list = False
        m = re.match(r"^([^:\s#-][^:]*):", line)
        if m:
            skip_items = False
            value = _site._strip_comment(line[m.end():].strip()).rstrip()
            name = next((k for k, names in _FM_KEYS.items() if m.group(1).strip().strip("\"'").lower() in
                         [n.lower() for n in names]), None)
            if name in new:
                done.add(name)
                skip_items = True        # a list written as `- item` lines goes with its key
                open_list = value.startswith("[") and not value.endswith("]")
                if new[name]:
                    out.append(new[name] + cr)
                continue
        elif skip_items and re.match(r"^\s*-(\s+|\s*$)", line):
            continue
        else:
            skip_items = False
        out.append(line)
    for name in _FM_KEYS:
        if name in new and name not in done and new[name]:
            out.append(new[name] + cr)
    if has_fm or out:
        body_lines = ["---" + cr, *out, "---" + cr] + ([] if has_fm else [cr]) + rest
    else:
        body_lines = lines
    result = bom + "\n".join(body_lines)
    if result != raw:
        with open(full, "wb") as fh:
            fh.write(result.encode("utf-8"))
    return _read_info(f, rel)


IMAGE_DIR = "画像"
IMAGE_TYPES = {"png": "png", "jpg": "jpg", "jpeg": "jpg", "gif": "gif", "webp": "webp", "svg": "svg"}
IMAGE_MAX_SIDE = 1600
_RESIZABLE = {"png", "jpg", "webp"}     # a gif may move and an svg has no pixels: both are copied as they are


def image_path(folder: str, article: str, ext: str, date=None) -> str:
    """The path (under the site folder, with "/") that `add_image` would use for the next
    picture of an article: `画像/<YYYY>/<article file name>-<n>.<ext>`.

    The year is the year of the article's date (this year if it has none). `n` starts at 1 and
    goes up until the name is free, so a picture is never overwritten (the number is free for every file type). Blanks in the article's
    file name become `-`."""
    f = _site_folder(folder)
    rel = article.replace(os.sep, "/")
    if date is None:
        try:
            date = _read_info(f, rel).date
        except OSError:
            date = None
    year = (date or _dt.date.today()).year
    stem = re.sub(r"\s+", "-", rel.rsplit("/", 1)[-1].rsplit(".", 1)[0]) or "article"
    sub = f"{IMAGE_DIR}/{year:04d}"
    here = os.path.join(f, *sub.split("/"))
    taken = {n.lower().rsplit(".", 1)[0]
             for d in (here, os.path.join(f, "ごみ箱", *sub.split("/")))
             if os.path.isdir(d) for n in os.listdir(d)}
    n = 1
    while f"{stem}-{n}".lower() in taken:      # the number is free for every file type
        n += 1
    return f"{sub}/{stem}-{n}.{ext}"


def _link_text(link: str) -> str:
    """A path written into a link: only the characters that end a link early are escaped."""
    return re.sub(r"[ ()\[\]<>%#?]", lambda m: f"%{ord(m.group()):02X}", link)


def _shrink(src: str, dst: str, ext: str, max_side: int) -> bool:
    """Writes the picture to `dst` with its long side at most `max_side` pixels. Returns True if
    it was made smaller. Without Pillow, or for a picture that is small enough or moves, the file
    is copied as it is and False is returned."""
    try:
        from PIL import Image, ImageOps
    except ImportError:
        Image = None
    if Image is not None and max_side and ext in _RESIZABLE:
        try:
            # the picture is the writer's own: a photo of 200 million pixels is no attack
            Image.MAX_IMAGE_PIXELS = 300_000_000
            with Image.open(src) as im:
                if max(im.size) > max_side and not getattr(im, "is_animated", False):
                    colours = im.info.get("icc_profile")        # phones do not use sRGB; a JPEG does not keep it by itself
                    im = ImageOps.exif_transpose(im)
                    im.thumbnail((max_side, max_side), Image.LANCZOS)
                    if ext == "jpg" and im.mode not in ("RGB", "L"):
                        if im.mode == "CMYK":
                            colours = None          # it describes the four inks
                        im = im.convert("RGB")
                    im.save(dst, {"jpg": "JPEG", "png": "PNG", "webp": "WEBP"}[ext],
                            icc_profile=colours, **({"quality": 88, "optimize": True} if ext == "jpg" else
                               {"optimize": True} if ext == "png" else {"quality": 88}))
                    return True
        except (OSError, Image.DecompressionBombError) as e:
            raise SiteError(f"the picture cannot be read: {e}")
    shutil.copyfile(src, dst)
    return False


def add_image(folder: str, article: str, image: str, alt: str | None = None,
              max_side: int = IMAGE_MAX_SIDE, insert: bool = True) -> dict:
    """Puts a picture into an article: copies the file to the picture folder of the site (the
    rule is in `image_path`) and, if `insert` is True, appends the picture to the end of the
    article file. The caller that edits the article in a window passes `insert=False` and puts
    `markup` into the document itself.

    A png, jpg or webp picture whose long side is more than `max_side` pixels (1600; 0 keeps
    every picture as it is) is made smaller when Pillow is installed; the others are copied as
    they are. Returns `path` (the copy, under the site folder), `abs`, `link` (the path from the
    article, as it is written in the article), `alt`, `markup` (the Markdown or AsciiDoc line),
    `format`, `resized` and `inserted`."""
    f = _site_folder(folder)
    rel = article.replace(os.sep, "/")
    full = os.path.join(f, *rel.split("/"))
    fmt = rel.rsplit(".", 1)[-1].lower()
    if fmt not in ("md", "adoc"):
        raise SiteError("a picture can be put into a Markdown or AsciiDoc article only")
    if not os.path.isfile(full):
        raise SiteError(f"no such article: {rel}")
    src = os.path.abspath(os.path.expanduser(image))
    if not os.path.isfile(src):
        raise SiteError(f"no such picture: {image}")
    ext = IMAGE_TYPES.get(src.rsplit(".", 1)[-1].lower() if "." in os.path.basename(src) else "")
    if ext is None:
        raise SiteError("the picture must be png, jpg, gif, webp or svg")
    dest = image_path(f, rel, ext)
    dest_abs = os.path.join(f, *dest.split("/"))
    os.makedirs(os.path.dirname(dest_abs), exist_ok=True)
    resized = _shrink(src, dest_abs, ext, max_side)
    link = _link_text(os.path.relpath(dest_abs, os.path.dirname(full)).replace(os.sep, "/"))
    # a file name of a Mac may have its marks apart from the letters (か + ゛)
    text = " ".join(unicodedata.normalize("NFC", alt if alt is not None else
                                          os.path.splitext(os.path.basename(src))[0]).split())
    if fmt == "md":
        plain = re.sub(r"[\[\]]", "", text)
        markup = f"![{plain}]({link})"
    else:
        markup = f"image::{link}[{text.replace(']', '')}]"
    if insert:
        with open(full, "rb") as fh:
            raw = fh.read().decode("utf-8")
        nl = "\r\n" if "\r\n" in raw else "\n"
        sep = "" if not raw or raw.endswith(nl * 2) else nl if raw.endswith("\n") else nl * 2
        with open(full, "wb") as fh:
            fh.write((raw + sep + markup + nl).encode("utf-8"))
    return {"path": dest, "abs": dest_abs, "link": link, "alt": text, "markup": markup,
            "format": fmt, "resized": resized, "inserted": bool(insert)}


def preview(folder: str, path: str | None = None, out: str | None = None, now=None, design: str | None = None) -> dict:
    """Builds the site into a temporary folder (no network, nothing is published) so that the
    writer can look at the pages with the design. Returns `out` (the folder, which the caller
    removes with `shutil.rmtree`), `page` (the built page of `path`, as a file path, or the
    top page), `draft` (the article is a draft: this build has it, a published site does not),
    `members` (only members will be able to read it: this build shows it),
    `built`, `warnings` and `broken_links`. An article that is dated later is shown as it will
    look at its date (`scheduled` is true), so the build is made for that time. `design` is the
    `id` of a design of `site_designs`: the site is shown with it, without changing to it."""
    f = _site_folder(folder)
    look = None
    if design is not None:
        from . import _design
        try:
            look = _design.design_folder(f, design)
        except ValueError as e:
            raise SiteError(str(e))
    out_dir = out or tempfile.mkdtemp(prefix="ow-preview-")
    scheduled = draft = members = False
    rel = path.replace(os.sep, "/") if path else None
    if rel:
        art = _read_info(f, rel)
        draft, members = bool(art.draft), art.members
        if _site.is_scheduled(art.date, _site.site_now(_site.load_settings(f), now)):
            scheduled, now = True, art.date
    try:
        rep = _site.build(f, out_dir, now, rel, look, _preview=True)
    except (OSError, ValueError) as e:
        raise SiteError(str(e))
    page = None
    if rel:
        cand = os.path.join(out_dir, *(_site.posixpath.splitext(rel)[0] + ".html").split("/"))
        if os.path.isfile(cand):
            page = cand
    if page is None:
        top = os.path.join(out_dir, "index.html")
        page = top if os.path.isfile(top) else (os.path.join(out_dir, *rep.built[0].split("/")) if rep.built else None)
    return {"out": out_dir, "page": page, "draft": draft, "members": members, "scheduled": scheduled, "built": list(rep.built),
            "warnings": list(rep.warnings), "broken_links": [list(b) for b in rep.broken_links]}


def status(folder: str) -> dict:
    """The state of the site folder: the writer, the server, the branch and the changed files."""
    f = _repo_folder(folder)
    s = _site.load_settings(f)
    ch = _changes(f, s)
    return {"folder": f, "branch": _branch(f), "server": _origin(f) or s.repo or "",
            "writer": writer(f), "changed": [{"path": p, "state": st} for p, st in sorted(ch.items())],
            "target": _target_kind(s), "settings_problems": s.problems}


# ---------------------------------------------------------------- 3. save a draft


def _stages(folder: str) -> dict:
    """path -> {1: blob, 2: blob, 3: blob} for the files that the merge left unmerged."""
    r = _git(folder, "ls-files", "-u", "-z", check=False)
    out: dict = {}
    for e in r.out.split("\0"):
        m = re.match(r"^\d+ ([0-9a-f]+) (\d)\t(.*)$", e, re.S)
        if m:
            out.setdefault(m.group(3), {})[int(m.group(2))] = m.group(1)
    return out


def _blob(folder: str, sha: str | None) -> bytes | None:
    if sha is None:
        return None
    return _git(folder, "cat-file", "blob", sha).raw


def _merge_text(ours: bytes, base: bytes | None, theirs: bytes, mode: str | None = None) -> tuple:
    """`git merge-file` on three texts: (merged bytes, number of conflicts). `mode` is
    "--ours", "--theirs" or "--union" to settle the disputed lines."""
    with tempfile.TemporaryDirectory(prefix="ow-merge-") as d:
        paths = []
        for n, data in (("ours", ours), ("base", base or b""), ("theirs", theirs)):
            p = os.path.join(d, n)
            with open(p, "wb") as fh:
                fh.write(data)
            paths.append(p)
        cmd = ["git", "merge-file", "-p", "-L", "ours", "-L", "base", "-L", "theirs"]
        if mode:
            cmd.append(mode)
        r = _run(cmd + paths)
        if r.rc < 0 or r.rc > 127:
            raise SiteError("git merge-file failed: " + r.err.strip())
        return r.raw, r.rc


def _hunks(merged: str) -> list:
    out, cur, side = [], None, None
    for line in merged.split("\n"):
        if line.startswith("<<<<<<< "):
            cur, side = {"ours": [], "theirs": []}, "ours"
        elif line.startswith("=======") and cur is not None:
            side = "theirs"
        elif line.startswith(">>>>>>> ") and cur is not None:
            out.append({"ours": "\n".join(cur["ours"]), "theirs": "\n".join(cur["theirs"])})
            cur = None
        elif cur is not None:
            cur[side].append(line)
    return out


def _conflicts(folder: str) -> list:
    out = []
    for path, st in sorted(_stages(folder).items()):
        b1, b2, b3 = (_blob(folder, st.get(i)) for i in (1, 2, 3))
        binary = any(b is not None and b"\0" in b for b in (b1, b2, b3))
        kind = ("both_added" if 1 not in st else "deleted_by_us" if 2 not in st
                else "deleted_by_them" if 3 not in st else "both_modified")
        c = Conflict(path=path, kind=kind, binary=binary)
        dec = lambda b: None if b is None else b.decode("utf-8", "replace")
        if not binary:
            c.ours, c.theirs, c.base = dec(b2), dec(b3), dec(b1)
            if b2 is not None and b3 is not None:
                merged, _n = _merge_text(b2, b1, b3)
                c.merged = merged.decode("utf-8", "replace")
                c.hunks = _hunks(c.merged)
        out.append(c)
    return out


def _settle(folder: str, path: str, choice, st: dict):
    """Writes the choice for one unmerged file into the working tree and the index."""
    full = os.path.join(folder, *path.split("/"))
    b1, b2, b3 = (_blob(folder, st.get(i)) for i in (1, 2, 3))
    data: bytes | None
    if isinstance(choice, dict) and "text" in choice:
        data = str(choice["text"]).encode("utf-8")
    elif choice in ("ours", "theirs", "both"):
        if b2 is None or b3 is None:
            exists = {"ours": b2 is not None, "theirs": b3 is not None,
                      "both": b2 is not None or b3 is not None}[choice]
            data = (b2 if b2 is not None else b3) if exists else None
        elif b"\0" in b2 or b"\0" in b3:
            data = b3 if choice == "theirs" else b2
        else:
            mode = {"ours": "--ours", "theirs": "--theirs", "both": "--union"}[choice]
            data, _n = _merge_text(b2, b1, b3, mode)
    else:
        raise SiteError(f"{path}: the choice must be 'ours', 'theirs', 'both' or {{'text': ...}}")
    if data is None:
        _git(folder, "rm", "-q", "-f", "--", path)
        return
    os.makedirs(os.path.dirname(full), exist_ok=True)
    with open(full, "wb") as fh:
        fh.write(data)
    _git(folder, "add", "--", path)


def _short(files: list, language: str) -> str:
    names = [p.rsplit("/", 1)[-1] for p in files]
    head = ", ".join(names[:3]) + (f" +{len(names) - 3}" if len(names) > 3 else "")
    return ("下書き保存: " if language == "ja" else "Save draft: ") + head


def save_draft(folder: str, message: str | None = None, choices: dict | None = None) -> SaveResult:
    """Records the local changes and shares them through the server.

    1. The writer's name must be in git's settings (else status "needs_name"; ask and call
       `set_writer`).
    2. Every change (not the output folder) is recorded in one commit.
    3. The server's changes are fetched and merged first, then everything is pushed.
       Two writers who changed different lines are merged by git. If the same lines were
       changed, nothing is lost and nothing is half done: the result has status "conflict"
       and `conflicts` (each with both texts). Let the writer choose, then call
       `resolve_conflicts` (or pass `choices` here).
    4. If the server cannot be reached, the changes stay recorded on this PC (status
       "offline"); the next save sends them.

    `choices` maps a path to "ours", "theirs", "both" or {"text": "..."}; see `resolve_conflicts`."""
    f = _repo_folder(folder)
    s = _site.load_settings(f)
    res = SaveResult(folder=f, personal=_personal(s))
    try:
        if not writer(f)["name"]:
            res.status, res.message = "needs_name", "Ask for the writer's name, then call set_writer"
            return res
        if os.path.exists(os.path.join(f, ".git", "MERGE_HEAD")):
            _git(f, "merge", "--abort", check=False)
        env = _commit_env(f)
        skip = _exclude_output(s)
        # `git add` fails when an exclusion names a folder that .gitignore leaves out already
        if _git(f, "check-ignore", "-q", "--", s.output.strip("/"), check=False).ok:
            skip = skip[1:]
        _git(f, "add", "-A", "--", ".", *skip)
        staged = [p for p in _git(f, "diff", "--cached", "--name-only", "-z").out.split("\0") if p]
        if staged:
            _git(f, "commit", "-q", "-m", message or _short(staged, s.language), extra_env=env)
            res.commit = _git(f, "rev-parse", "HEAD").out.strip()
            res.files = staged
        _sync(f, res, s, choices, env)
    except SiteError as e:
        res.status, res.error, res.message = "error", str(e), str(e)
    return res


def resolve_conflicts(folder: str, choices: dict, message: str | None = None) -> SaveResult:
    """Applies the writer's choices to the conflicts that `save_draft` returned, records the
    result and sends it. `choices` maps each conflicting path to:

    * "ours": the writer's lines where the two texts disagree (the other changes of the server
      in the same file are kept)
    * "theirs": the server's lines where they disagree
    * "both": both, the writer's first
    * {"text": "..."}: this text as the whole file

    It merges the server's current state again, so a change that arrived meanwhile is taken in;
    a conflict without a choice is returned again (status "conflict")."""
    return save_draft(folder, message=message, choices=dict(choices or {}))


def _sync(f: str, res: SaveResult, s, choices: dict | None, env: dict):
    if _origin(f) is None:
        res.status = "saved" if res.commit else "nothing"
        res.message = ("Recorded on this PC" if res.personal else
                       "Recorded on this PC only: no server is set (the site folder has no origin)")
        return
    branch = _branch(f)
    for _attempt in range(4):
        fetch = _git(f, "fetch", "-q", "origin", check=False)
        if not fetch.ok:
            res.status = "offline"
            res.error = fetch.err.strip()
            res.message = ("The changes are recorded on this PC. The server could not be reached; "
                           "save again later")
            return
        remote_ref = f"refs/remotes/origin/{branch}"
        has_remote = _git(f, "rev-parse", "--verify", "-q", remote_ref, check=False).ok
        if has_remote:
            if not _born(f):
                _git(f, "reset", "-q", "--hard", remote_ref)
                res.merged = True
            elif not _git(f, "merge-base", "--is-ancestor", remote_ref, "HEAD", check=False).ok:
                words = "サーバーの変更を取り込む" if s.language == "ja" else "Merge the changes of the server"
                m = _git(f, "merge", "--no-edit", "-m", words, remote_ref, check=False, extra_env=env)
                if not m.ok:
                    conflicts = _conflicts(f)
                    if not conflicts:
                        _git(f, "merge", "--abort", check=False)
                        raise SiteError("the merge failed: " + (m.err or m.out).strip())
                    stages = _stages(f)
                    choices = choices or {}
                    open_ = [c for c in conflicts if c.path not in choices]
                    if open_:
                        _git(f, "merge", "--abort", check=False)
                        res.status, res.conflicts = "conflict", open_
                        res.message = ("The same lines were changed by someone else. Nothing is lost; "
                                       "choose which to keep and call resolve_conflicts")
                        return
                    try:
                        for c in conflicts:
                            _settle(f, c.path, choices[c.path], stages[c.path])
                        _git(f, "commit", "-q", "--no-edit", extra_env=env)
                    except SiteError:
                        _git(f, "merge", "--abort", check=False)
                        raise
                    res.files = sorted(set(res.files) | {c.path for c in conflicts})
                res.merged = True
        if not _born(f):
            res.status, res.message = "nothing", "There is nothing to save yet"
            return
        head = _git(f, "rev-parse", "HEAD").out.strip()
        remote_head = _git(f, "rev-parse", "-q", "--verify", remote_ref, check=False).out.strip()
        if head != remote_head:
            p = _git(f, "push", "-q", "origin", f"HEAD:refs/heads/{branch}", check=False)
            if not p.ok:
                if "hook declined" in p.err or "pre-receive" in p.err:
                    res.status, res.error = "refused", "\n".join(
                        l[len("remote: "):] if l.startswith("remote: ") else l
                        for l in p.err.strip().splitlines() if l.startswith("remote:")) or p.err.strip()
                    res.message = "The server refused the changes. They are recorded on this PC"
                    ask_role(f)
                    if only_drafts(f):
                        res.refused = [Refused(*x) for x in _server.draft_problems(
                            f, remote_head, head, writer(f)["name"])]
                    return
                if re.search(r"rejected|non-fast-forward|fetch first", p.err):
                    continue   # somebody saved between our fetch and push: merge again
                res.status, res.error = "offline", p.err.strip()
                res.message = "The changes are recorded on this PC. They could not be sent to the server"
                return
            res.pushed = True
            if only_drafts(f):
                ask_role(f)         # the administrator may have given another role
        res.status = "saved" if (res.commit or res.merged or res.pushed) else "nothing"
        res.message = "Saved and shared" if res.status == "saved" else "Nothing has changed"
        return
    res.status, res.error = "offline", "the server changed again and again while saving"
    res.message = "The changes are recorded on this PC. Save again"


def on_server(folder: str, path: str) -> bool:
    """True if the server had this file at the last save or fetch."""
    f = _repo_folder(folder)
    return _git(f, "cat-file", "-e", f"refs/remotes/origin/{_branch(f)}:{path}", check=False).ok


def undo_refused(folder: str, paths: list | None = None) -> dict:
    """Takes back the changes that the server refuses from a writer who may change only their own
    drafts, so that the next save goes through. A post of the writer that is only not a draft
    becomes a draft. Every other file gets the content of the server again; one that is not on
    the server is removed. The state before is recorded first, so the git history keeps it.
    `paths`: only these files. Returns `drafts`, `restored`, `removed` (paths) and `commit`."""
    from . import _sitecontent
    f = _repo_folder(folder)
    name = writer(f)["name"]
    out: dict = {"drafts": [], "restored": [], "removed": [], "commit": ""}
    if not name or not _born(f):
        return out
    ref = f"refs/remotes/origin/{_branch(f)}"
    ref = ref if _git(f, "rev-parse", "--verify", "-q", ref, check=False).ok else ""
    # what the server has now may be ahead of this PC: compare from where the two parted
    base = _git(f, "merge-base", ref, "HEAD", check=False).out.strip() if ref else ""
    found = [x for x in _server.draft_problems(f, base, "HEAD", name) if paths is None or x[0] in paths]
    if not found:
        return out
    files = [p for p, _k, _w in found]
    there = [p for p in files if os.path.lexists(os.path.join(f, *p.split("/")))]
    _sitecontent._commit_files(f, there, "取り消す前の内容")
    for path, kind, _why in found:
        if kind == "draft":
            _sitecontent._set_draft(f, path)
            _git(f, "add", "--", path)
            out["drafts"].append(path)
        elif on_server(f, path):
            _git(f, "checkout", "-q", ref, "--", path)
            out["restored"].append(path)
        else:
            _git(f, "rm", "-q", "-f", "--ignore-unmatch", "--", path)
            out["removed"].append(path)
    if not _git(f, "diff", "--cached", "--quiet", "--", *files, check=False).ok:
        _git(f, "commit", "-q", "-m", "サーバーが断った変更を取り消す", "--", *files, extra_env=_commit_env(f))
        out["commit"] = _git(f, "rev-parse", "HEAD").out.strip()
    return out


# ---------------------------------------------------------------- 4. publish


def _target_kind(s) -> str:
    t = s.target.strip().lower()
    if t in ("folder", "フォルダー", "フォルダ", "sftp", "server", "サーバー"):
        return "folder"
    if t.startswith("cloudflare"):
        return "cloudflare"
    return t


def _personal(s) -> bool:
    return s.mode.strip().lower() in ("個人", "personal")


def is_personal(folder: str) -> bool:
    """True if the site is kept by one person (`使い方 = "個人"`): there is no server, and this PC
    builds the site and sends it to Cloudflare Pages."""
    return _personal(_site.load_settings(_site_folder(folder)))


def _cloudflare_present() -> bool:
    """True if both CLOUDFLARE_API_TOKEN and CLOUDFLARE_ACCOUNT_ID are set in the environment
    or in ~/.config/cloudflare/pages.env. Only the names are looked at; the values are not
    kept or shown."""
    names = ("CLOUDFLARE_API_TOKEN", "CLOUDFLARE_ACCOUNT_ID")
    have = {n for n in names if os.environ.get(n)}
    env_file = _env_file()
    if len(have) < 2 and os.path.isfile(env_file):
        try:
            with open(env_file, encoding="utf-8") as fh:
                for line in fh:
                    k, eq, v = line.strip().partition("=")
                    if eq and k.strip() in names and v.strip():
                        have.add(k.strip())
        except OSError:
            pass
    return len(have) == 2


def publish(folder: str, message: str | None = None, choices: dict | None = None) -> PublishResult:
    """Saves (as `save_draft`), then asks the server to build and publish.

    The server updates its own working copy to what was just sent, builds the site and writes
    it to the target of サイト.toml (`公開先`: a folder of the server, or Cloudflare Pages). It
    is run over ssh as `officepress-publish`, which the writer's forced command (`officepress shell`)
    turns into `serve_publish` on the server's working copy. A repository on this PC is run as
    `<サーバーのPython> -m officepress serve-publish <作業コピー> --json`.
    If the save did not finish (name, conflict, server down), nothing is published and the
    result carries the status of the save.

    A site of one person (`使い方 = "個人"`) has no server: this PC builds it and sends it to
    Cloudflare Pages."""
    f = _repo_folder(folder)
    s = _site.load_settings(f)
    save = save_draft(f, message=message, choices=choices)
    res = PublishResult(status=save.status, save=save, message=save.message, error=save.error,
                        personal=_personal(s))
    if save.status not in ("saved", "nothing"):
        return res
    if res.personal:
        return _publish_personal(f, s, res)
    url = _origin(f) or s.repo
    if not url:
        res.status, res.error = "error", "no server: the site folder has no origin"
        res.message = res.error
        return res
    remote = parse_remote(url)
    work = s.work_copy or _default_work_copy(remote.path)
    if remote.host is None:
        argv = _split_command(s.server_python) + ["-m", "officepress", "serve-publish", work, "--json"]
    else:
        # the server's forced command (`officepress shell`) knows the Python and the working copy
        argv = ["officepress-publish"]
    try:
        r = _on_server(remote, argv)
    except SiteError as e:
        res.status, res.error, res.message = "failed", str(e), str(e)
        return res
    if _refusal(r):
        res.status, res.error = "refused", _refusal(r)
        res.message = "The server does not let this writer publish. The changes are saved: " + res.error
        return res
    data = None
    for line in reversed(r.out.strip().splitlines()):
        if line.startswith("{"):
            try:
                data = json.loads(line)
            except ValueError:
                pass
            break
    if data is None:
        res.status = "failed"
        res.error = (r.err.strip() or r.out.strip() or f"the server returned {r.rc}")[-800:]
        res.message = "The server could not publish: " + res.error
        return res
    _take(res, data)
    res.message = "Published" if res.status == "published" else "The server could not publish: " + res.error
    return res


def publish_refusal(folder: str) -> str:
    """Asks the server for the role of this PC's writer. Returns why the writer may not publish,
    or "" (also when the server could not be asked: `publish` then says what is wrong)."""
    role = ask_role(folder)
    return _server.publish_refusal(role) if role else ""


def _take(res: PublishResult, data: dict):
    """Copies what `serve_publish` returned into the result."""
    for k in ("target", "url", "commit", "pages", "articles", "scheduled", "next_scheduled", "warnings",
              "broken_links", "token_present", "error"):
        if k in data:
            setattr(res, k, data[k])
    res.status = "published" if data.get("status") == "published" else "failed"


def _pages_address(project: str) -> str:
    return f"https://{project}.pages.dev/"


def export_folder(folder: str) -> str:
    """Where `export_site` writes the site: beside the site folder ("サイト" -> "サイト-公開用")."""
    return os.path.abspath(os.path.expanduser(folder)).rstrip(os.sep) + "-公開用"


# What the page of Cloudflare takes when a folder is dragged to it
DRAG_FILES, DRAG_BYTES = 1000, 25 * 1024 * 1024
_EXPORT_LIST = "officepress-exported"


def export_site(folder: str, now=None) -> dict:
    """Builds the site and writes it into `export_folder`, to be published by hand. The folder
    has only the files of the site: the list of what was written is kept in `.git`. A folder of
    that name that this did not make is not touched. Returns a dict as `serve_publish` does,
    with `folder` and `files`."""
    f = _repo_folder(folder)
    dest = export_folder(f)
    out = {"status": "failed", "target": "export", "error": "", "folder": dest, "files": 0}
    listed = os.path.join(f, ".git", _EXPORT_LIST)
    try:
        if os.path.exists(dest) and not os.path.isfile(listed) and (not os.path.isdir(dest) or os.listdir(dest)):
            raise SiteError(f"{dest} is not empty")
        s = _site.load_settings(f)
        built = os.path.abspath(os.path.join(f, s.output))
        report = _site.build(f, built, now)
        files = {}
        for rel in _manifest(built):
            with open(os.path.join(built, *rel.split("/")), "rb") as fh:
                files[rel] = fh.read()
        written = _site.Report()
        _site._write(dest, files, written, manifest=listed)
        out.update(commit=_git(f, "rev-parse", "HEAD", check=False).out.strip(), files=len(files),
                   pages=len(report.built), articles=report.articles, scheduled=list(report.scheduled),
                   next_scheduled=report.next_scheduled, warnings=list(report.warnings) + written.warnings,
                   broken_links=[f"{p} -> {l}" for p, l in report.broken_links])
        if len(files) > DRAG_FILES:
            out["warnings"].append(f"ファイルが {len(files)} 個あります。Cloudflare の画面から公開できるのは、{DRAG_FILES} 個までです")
        out["warnings"] += [f"{rel} は 25MB を超えるので、Cloudflare の画面から公開できません"
                            for rel, data in files.items() if len(data) > DRAG_BYTES]
        if report.forms and not s.form_action.strip():
            out["warnings"].append("フォームを受け取る所がありません。ページのフォームから送っても届きません")
        out["status"] = "published"
        with open(os.path.join(f, ".git", _STATE_FILE), "w", encoding="utf-8") as fh:
            json.dump({"commit": out["commit"], "next_scheduled": report.next_scheduled}, fh)
    except (SiteError, OSError) as e:
        out["error"] = str(e)
    return out


def set_address(folder: str, address: str) -> str:
    """Changes `URL` in サイト.toml to the address that Cloudflare gave. Returns the address."""
    f = _repo_folder(folder)
    m = re.fullmatch(r"(https://[a-z0-9][a-z0-9.-]*\.[a-z]{2,})/?", (address or "").strip().lower())
    if not m:
        raise SiteError("the address is https:// and the name of the site")
    new, old = m.group(1) + "/", _site.load_settings(f).url
    if new != old and not _replace_url(f, old, new):
        raise SiteError("サイト.toml: URL is not set")
    return new


def _publish_personal(f: str, s, res: PublishResult) -> PublishResult:
    """Builds the site folder on this PC and sends it to Cloudflare Pages.

    Cloudflare gives a project the address `<project>.pages.dev`, or a longer one when that is
    taken. The address is in the feed and in サイト.toml (`URL`), and it is known only after the
    first publish. If it is not the one that the setup wrote, the setting is corrected and the
    site is sent once more."""
    if _edition.store():
        data = export_site(f)
        _take(res, data)
        res.folder, res.files = data["folder"], data["files"]
        res.message = "Written" if res.status == "published" else "The site could not be written: " + res.error
        return res
    if _target_kind(s) != "cloudflare":
        res.status = "failed"
        res.error = "サイト.toml: a site of one person (使い方 = \"個人\") is published to cloudflare (公開先)"
        res.message = res.error
        return res
    data = serve_publish(f, update=False)
    m = re.match(r"^https://[^./]+\.([^/]+\.pages\.dev)/?$", data.get("url", ""))
    if data["status"] == "published" and m:
        real, expected = f"https://{m.group(1)}/", _pages_address(s.cloudflare_project.strip())
        if real != expected and s.url == expected and _replace_url(f, expected, real):
            again = save_draft(f, message="URL: " + real)
            if again.status == "saved":
                data = serve_publish(f, update=False)
        if data["status"] == "published":
            # the address of the site, not of this one deployment
            data["url"] = _site.load_settings(f).url or real
    _take(res, data)
    res.message = "Published" if res.status == "published" else "The site could not be published: " + res.error
    return res


def _replace_url(f: str, old: str, new: str) -> bool:
    p = _site.settings_path(f)
    with open(p, "rb") as fh:
        raw = fh.read()
    changed = re.sub(rb'(?m)^(URL[ \t]*=[ \t]*")' + re.escape(old.rstrip("/").encode()) + rb'/?(")',
                     lambda m: m.group(1) + new.encode() + m.group(2), raw, count=1)
    if changed == raw:
        return False
    with open(p, "wb") as fh:
        fh.write(changed)
    return True


def scheduled_due(folder: str, now=None) -> bool:
    """For a site of one person: True if an article that was scheduled at the last publish has
    come due. There is no server that publishes it, so the app tells the writer to publish."""
    f = _repo_folder(folder)
    s = _site.load_settings(f)
    nxt = _read_state(f).get("next_scheduled", "")
    return bool(_personal(s) and nxt and _site.site_now(s, now) >= _site._parse_date(nxt))


def serve_publish(work_copy: str, update: bool = True, now=None, if_due: bool = False) -> dict:
    """Runs on the server. Updates the server's working copy to the repository's latest state,
    builds the site (for the time `now`, default the present time) and writes it to the target.
    Returns a dict (see `PublishResult`).

    `if_due` is for a timer: the working copy is not updated (what the writers saved but did not
    publish stays unpublished), and the site is built only if the last publish left a scheduled
    article whose date has come. Otherwise the status is "unchanged" and nothing is done.

    The working copy is only for builds: it is reset to `origin/<branch>`, so nothing in it is
    kept. Two publishes at once wait for each other."""
    w = os.path.abspath(os.path.expanduser(work_copy))
    out: dict = {"status": "failed", "target": "", "error": ""}
    try:
        if not os.path.exists(os.path.join(w, ".git")):
            raise SiteError(f"{w} is not the server's working copy of the site (no git repository)")
        lock = open(os.path.join(w, ".git", "officepress-publish.lock"), "w")
        try:
            import fcntl
            fcntl.flock(lock, fcntl.LOCK_EX)
        except ImportError:
            pass
        try:
            _serve_publish(w, update and not if_due, out, now, if_due)
        finally:
            lock.close()
    except SiteError as e:
        out["error"] = str(e)
    except Exception as e:  # the caller reads the text; the traceback is not for the writer
        out["error"] = f"{type(e).__name__}: {e}"
    return out


_STATE_FILE = "officepress-published.json"


def _read_state(w: str) -> dict:
    try:
        with open(os.path.join(w, ".git", _STATE_FILE), encoding="utf-8") as f:
            return json.load(f)
    except (OSError, ValueError):
        return {}


def _serve_publish(w: str, update: bool, out: dict, now=None, if_due: bool = False):
    if update:
        _git(w, "fetch", "-q", "origin")
        branch = _branch(w)
        ref = f"refs/remotes/origin/{branch}"
        if not _git(w, "rev-parse", "--verify", "-q", ref, check=False).ok:
            raise SiteError("nothing has been saved to the server yet")
        if _git(w, "config", "core.symlinks", check=False).out.strip() != "false":
            # a copy made before server_init set this: the links in it become files with the reset below
            _git(w, "config", "core.symlinks", "false")
            for line in _git(w, "ls-files", "-s", "-z").out.split("\0"):
                p = os.path.join(w, line.partition("\t")[2])
                if line.startswith("120000 ") and os.path.islink(p):
                    os.remove(p)
        _git(w, "reset", "-q", "--hard", ref)
        _git(w, "clean", "-q", "-fd")
    out["commit"] = _git(w, "rev-parse", "HEAD", check=False).out.strip()
    s = _site.load_settings(w)
    where = "this PC" if _personal(s) else "the server"
    if if_due and _personal(s):
        # the folder is the one the writer works in: it also holds what is not to be published yet
        raise SiteError("--if-due is for a server; a site of one person is published with `publish`")
    if if_due:
        last = _read_state(w)
        nxt = last.get("next_scheduled", "")
        due = (not last or last.get("commit") != out["commit"]
               or (nxt and _site.site_now(s, now) >= _site._parse_date(nxt)))
        if not due:
            out["status"], out["next_scheduled"] = "unchanged", nxt
            return
    kind = _target_kind(s)
    out["target"] = kind
    if kind not in ("folder", "cloudflare"):
        raise SiteError(f"サイト.toml: 公開先 '{s.target}' is not known (use folder or cloudflare)")
    if kind == "folder" and not s.target_folder.strip():
        raise SiteError("サイト.toml: 公開フォルダー is not set")
    if kind == "cloudflare":
        out["token_present"] = _cloudflare_present()
        if not s.cloudflare_project.strip():
            raise SiteError("サイト.toml: Cloudflareのプロジェクト is not set")
        if not out["token_present"]:
            raise SiteError(f"the Cloudflare token is not on {where} (CLOUDFLARE_API_TOKEN and "
                            "CLOUDFLARE_ACCOUNT_ID in the environment or ~/.config/cloudflare/pages.env)")
        try:
            import cf_publish
        except ImportError:
            raise SiteError(f"cf-publish is not installed on {where}: pip install 'officepress[cloudflare]'")
    out_dir = os.path.abspath(os.path.join(w, s.output))
    report = _site.build(w, out_dir, now)
    out["pages"], out["articles"] = len(report.built), report.articles
    out["scheduled"], out["next_scheduled"] = list(report.scheduled), report.next_scheduled
    out["warnings"] = list(report.warnings)
    if report.forms and not _personal(s) and not s.form_action.strip():
        from . import _chat, _inquiries
        origin = _origin(w)
        if origin and not os.path.isdir(_inquiries.store_path(parse_remote(origin).path)):
            out["warnings"].append("フォームを受け取るプログラム(officepress receive)が、サーバーでまだ動いていません。"
                                   "ページのフォームから送っても届きません")
        out["warnings"] += _inquiries.not_ready(w) + _chat.not_ready(w)
    if not _personal(s):
        from . import _members
        _members.keep(w, report.private)
        out["warnings"] += _members.not_ready(w)
        from . import _shop
        _members.keep(w, report.shop, _shop.PRIVATE_DIR)
        out["warnings"] += _shop.not_ready(w)
    out["broken_links"] = [f"{p} -> {l}" for p, l in report.broken_links]
    from . import _cloudforms
    if kind == "folder":
        dest = os.path.abspath(os.path.expanduser(s.target_folder.strip()))
        if dest in (os.sep, w) or w.startswith(dest.rstrip(os.sep) + os.sep) \
                or dest.startswith(os.path.join(w, ".git")):
            raise SiteError(f"the publish folder {dest} must not hold the working copy")
        files = {}
        for rel in _manifest(out_dir):
            p = os.path.join(out_dir, *rel.split("/"))
            if os.path.isfile(p):
                with open(p, "rb") as fh:
                    files[rel] = fh.read()
        written = _site.Report()
        _site._write(dest, files, written)
        out["warnings"] += written.warnings
        out["url"] = ""
    elif report.forms and _cloudforms.database(s):
        out["url"] = _cloudforms.deploy(w, out_dir, s, report.forms)
    else:
        r = cf_publish.deploy(out_dir, s.cloudflare_project.strip(), branch="main", create=True,
                              exclude=[_site.MANIFEST])
        out["url"] = getattr(r, "url", "") or ""
    out["status"] = "published"
    with open(os.path.join(w, ".git", _STATE_FILE), "w", encoding="utf-8") as f:
        json.dump({"commit": out["commit"], "next_scheduled": report.next_scheduled}, f)


def _manifest(out_dir: str) -> list:
    p = os.path.join(out_dir, _site.MANIFEST)
    if not os.path.isfile(p):
        return []
    with open(p, encoding="utf-8") as fh:
        return [l for l in fh.read().split("\n") if l]


# ---------------------------------------------------------------- 5. history


def history(folder: str, path: str | None = None, limit: int = 50) -> list:
    """Who changed what and when, newest first: a list of dicts with `commit`, `author`,
    `email`, `date` (ISO 8601), `message` and `files`. With `path` (under the site folder), only
    the changes of that file (renames are followed). Merges are left out."""
    f = _repo_folder(folder)
    if not _born(f):
        return []
    s = _site.load_settings(f)
    fmt = "--format=%x1e%H%x1f%an%x1f%ae%x1f%aI%x1f%s"
    paths: dict = {}
    if path:
        found = file_versions(f, path.replace(os.sep, "/"))[: max(int(limit), 0)]
        if not found:
            return []
        paths = {commit: p for commit, p in found}
        args = ["log", "--no-walk=unsorted", fmt, *paths]
    else:
        args = ["log", "--no-merges", "-n", str(int(limit)), "--name-only", fmt, "--", ".", *_exclude_output(s)]
    out = []
    for chunk in _git(f, *args).out.split("\x1e"):
        if not chunk.strip():
            continue
        head, _, rest = chunk.partition("\n")
        h = head.split("\x1f")
        if len(h) < 5:
            continue
        out.append({"commit": h[0], "author": h[1], "email": h[2], "date": h[3], "message": h[4],
                    "files": [paths[h[0]]] if path else [l for l in rest.split("\n") if l.strip()]})
    return out


def file_versions(folder: str, rel: str) -> list:
    """(commit, path of the file in it), the latest first, of every commit that wrote the file,
    also under the names it had. Renames are followed, copies are not: `git log --follow` would
    take the history of another page that reads alike."""
    log = _git(folder, "log", "--no-merges", "--topo-order", "-M", "--diff-filter=ADMRT", "--name-status", "-z",
               "--relative", "--format=%x01%H").out
    out: list = []
    current, commit = rel, ""
    tokens = iter(log.split("\0"))
    for t in tokens:
        t = t.lstrip("\n")
        if t.startswith("\x01"):
            commit, _, t = t[1:].partition("\n")
        if not t:
            continue
        old = path = next(tokens)
        if t[0] == "R":
            path = next(tokens)
        if path != current:
            continue
        if t[0] != "D":
            out.append((commit, path))
        current = old
        # an added file starts its history: what had the name before was another file
        if t[0] == "A":
            break
    return out


# ---------------------------------------------------------------- 6. first setup


def _keygen(args: list, passphrase: str | None = None) -> _R:
    """Runs `ssh-keygen` with `args`. A passphrase is given to it through ssh's askpass
    mechanism (SSH_ASKPASS_REQUIRE=force): a small program that reads the passphrase from a
    pipe that only this process and ssh-keygen hold. It never appears in the arguments of any
    process (`ps` shows them to every user of the PC) or in the environment."""
    if not passphrase:
        return _run(["ssh-keygen", *args])
    if os.name == "nt":
        raise SiteError("a passphrase is not supported on Windows yet: make the key without one")
    if re.search(r"[\r\n\x00]", passphrase):
        raise SiteError("パスフレーズに改行は使えません")
    r_fd, w_fd = os.pipe()
    askpass = None
    try:
        os.write(w_fd, (passphrase + "\n").encode("utf-8") * 2)   # asked twice when a key is made
        os.close(w_fd)
        w_fd = -1
        d = tempfile.mkdtemp(prefix="ow-askpass-")
        askpass = os.path.join(d, "askpass")
        with open(askpass + ".py", "w", encoding="utf-8") as fh:
            fh.write("import os, sys\nb = b''\n"
                     f"while True:\n    c = os.read({r_fd}, 1)\n"
                     "    if not c or c == b'\\n':\n        break\n    b += c\n"
                     "sys.stdout.buffer.write(b + b'\\n')\n")
        with open(askpass, "w", encoding="utf-8") as fh:       # a `#!` line cannot name a path with a blank
            fh.write(f"#!/bin/sh\nexec {shlex.quote(sys.executable)} -I {shlex.quote(askpass + '.py')}\n")
        os.chmod(askpass, 0o700)
        env = _env({"SSH_ASKPASS": askpass, "SSH_ASKPASS_REQUIRE": "force"})
        env.setdefault("DISPLAY", "none:0")          # older ssh-keygen wants a DISPLAY
        try:
            cp = subprocess.run(["ssh-keygen", *args], capture_output=True, env=env, timeout=120,
                                pass_fds=(r_fd,), start_new_session=True)
        except FileNotFoundError:
            raise SiteError("the command 'ssh-keygen' is not installed")
        except subprocess.TimeoutExpired:
            raise SiteError("'ssh-keygen' did not finish in 120 seconds")
        return _R(cp.returncode, cp.stdout, cp.stderr)
    finally:
        os.close(r_fd)
        if w_fd >= 0:
            os.close(w_fd)
        if askpass:
            shutil.rmtree(os.path.dirname(askpass), ignore_errors=True)


def setup_key(key_path: str | None = None, passphrase: str | None = None,
              comment: str | None = None) -> dict:
    """The writer's ssh key on this PC. A new one is ECDSA P-384 in `~/.ssh/id_ecdsa`; without
    `key_path`, an `id_ed25519` that is there is used. An existing key is used as it is, so this is
    safe to run again. The private key is never read, shown or moved. Returns `path`,
    `public_key_path`, `public_key` (the line for the server's administrator), `fingerprint`
    and `created`.

    With a passphrase, ssh needs an agent (`ssh-add`) to work without asking: the app uses
    BatchMode. The passphrase is given to `ssh-keygen` through a pipe (see `_keygen`), never as
    an argument."""
    if not key_path:
        key_path = OLD_KEY if os.path.exists(os.path.expanduser(OLD_KEY)) else NEW_KEY
    key = os.path.abspath(os.path.expanduser(key_path))
    pub = key + ".pub"
    created = False
    if not os.path.exists(key):
        os.makedirs(os.path.dirname(key), mode=0o700, exist_ok=True)
        c = comment or f"officepress@{socket.gethostname()}"
        r = _keygen(["-q", "-t", "ecdsa", "-b", "384", "-C", c, "-f", key] + ([] if passphrase else ["-N", ""]),
                    passphrase)
        if not r.ok:
            raise SiteError("ssh-keygen: " + (r.err or r.out).strip())
        # ssh-keygen makes a key without a passphrase, and says nothing, when it could not read one
        if passphrase and _run(["ssh-keygen", "-y", "-P", "", "-f", key]).ok:
            for p in (key, pub):
                if os.path.exists(p):
                    os.remove(p)
            raise SiteError("パスフレーズを付けて鍵を作れませんでした。鍵は残していません")
        created = True
    if not os.path.exists(pub):
        r = _keygen(["-y", "-f", key], passphrase)
        if not r.ok:
            raise SiteError("the public key could not be made from the key (passphrase?): " + r.err.strip())
        with open(pub, "w", encoding="utf-8") as fh:
            fh.write(r.out.strip() + "\n")
    with open(pub, encoding="utf-8") as fh:
        line = fh.read().strip()
    fp = _run(["ssh-keygen", "-l", "-f", pub]).out.strip()
    return {"path": key, "public_key_path": pub, "public_key": line, "fingerprint": fp, "created": created}


def add_writer(public_key: str, writer_id: str, repo: str, name: str, email: str, role: str | None = None,
               python: str | None = None, work: str | None = None, record: bool = False,
               append_to: str | None = None) -> dict:
    """The `authorized_keys` line for a writer's public key (see `_siteserver`), and with
    `record` the entry in the server's list of writers. Run it on the server, as the shared
    account. Returns `id`, `fingerprint`, `role`, `line`, `recorded` and `writers_file`."""
    try:
        return _server.add_writer(public_key, writer_id, repo, name, email, role, python, work, record,
                                  append_to)
    except _server.ServerError as e:
        raise SiteError(str(e))


def host_fingerprint(server: str) -> str:
    """The fingerprint of the server's host key (for example `256 SHA256:... host (ED25519)`),
    so that the writer can compare it with what the administrator says before accepting a new
    host key. Of several keys it is the one that ssh takes (Ed25519, then ECDSA, then RSA). ""
    if it cannot be read. Nothing is remembered."""
    remote = parse_remote(server)
    if remote.host is None:
        return ""
    cmd = ["ssh-keyscan", "-T", "10", "-t", "ed25519,ecdsa,rsa"] + (["-p", str(remote.port)] if remote.port else []) \
        + [remote.host]
    try:
        scan = _run(cmd, timeout=30)
        keys = [l for l in scan.out.splitlines() if len(l.split()) == 3 and not l.startswith("#")]
        if not keys:
            return ""
        order = ("ssh-ed25519", "ecdsa-", "ssh-rsa")
        key = min(keys, key=lambda l: next((i for i, k in enumerate(order) if l.split()[1].startswith(k)), 9))
        return _run(["ssh-keygen", "-l", "-f", "-"], input=(key + "\n").encode(), timeout=30).out.strip()
    except SiteError:
        return ""


RELEASES = "https://github.com/aiseed-dev/office/releases"


def admin_instructions(public_key: str, server: str | None = None, language: str = "ja",
                       writer_id: str | None = None, name: str | None = None,
                       email: str | None = None) -> str:
    """The steps for the server's administrator, with the writer's public key in them. The
    command `add-writer` writes the writer in the server's list and adds the key to
    `authorized_keys` with a forced command (see `_siteserver`). The steps are for a server
    with the aiseed press package (`.deb`)."""
    user, repo = "site", "/srv/blog.git"
    if server:
        r = parse_remote(server)
        user = r.user or user
        repo = r.path or repo
    wid = writer_id or re.sub(r"[^a-z0-9_-]", "", (os.environ.get("USER") or "writer").lower()) or "writer"
    key = " ".join(public_key.strip().split()[:2])
    who = shlex.quote(name or "山田 花子" if language == "ja" else name or "Hanako Yamada")
    mail = shlex.quote(email or "hanako@example.com")
    cmd = (f"officepress add-writer {wid} --repo {shlex.quote(repo)} --name {who} --email {mail} "
           f"--record --append-to ~/.ssh/authorized_keys --key {shlex.quote(key)}")
    line = _server.authorized_line(public_key, wid, repo, _server.PACKAGE_PYTHON)
    if language == "ja":
        return (
            "サーバーの管理者に、次の手順をお願いしてください。\n\n"
            f"1. サーバー(Debian か Ubuntu)に aiseed press を入れます。{RELEASES} から .deb をダウンロードし、"
            "`sudo apt install --no-install-recommends ./aiseed-press_<版>_amd64.deb` を動かします。git も一緒に入ります。"
            f"サイトを管理する共用のアカウント(例: {user})を作ります。\n"
            "2. 書く人の公開鍵を登録します。そのアカウントで次のコマンドを動かします。名前とメールアドレスは書く人のものに、"
            "ID は英小文字・数字・- と _ で書く人ごとに変えます。\n\n"
            f"   {cmd}\n\n"
            "   このコマンドは、書く人の一覧(リポジトリーの隣の「…書く人.toml」)に書く人を書き、"
            "authorized_keys に次の形の 1 行を足します。ssh は、この鍵では、サイトの git とアプリの決まった操作だけを動かします。"
            "送られた記録の名前は、この一覧と同じかを確かめます。\n\n"
            f"   {line}\n\n"
            "   最初の 1 人は管理者になります。役割は --role で変えられます。サーバーにサイトを作れるのは管理者だけ、"
            "受信メッセージを読めるのは管理者と編集者だけです。寄稿者は自分の下書きだけを保存でき、公開できません。\n"
            "3. パスワードでの ssh ログインを止めます。/etc/ssh/sshd_config.d/50-officepress.conf に次の 2 行を書き、"
            "`sshd -t` で確かめてから、ssh を再読み込みします。\n\n"
            "   PasswordAuthentication no\n"
            "   KbdInteractiveAuthentication no\n\n"
            "4. 書く人が増えるときは、その人の公開鍵を 2 の手順で足します。1 人に 1 つの鍵にし、秘密の鍵は誰にも渡しません。\n")
    return (
        "Ask the server's administrator to do the following.\n\n"
        f"1. Install aiseed press on the server (Debian or Ubuntu): download the .deb from {RELEASES} and run "
        "`sudo apt install --no-install-recommends ./aiseed-press_<version>_amd64.deb`. It brings git with it. "
        f"Then make one shared account for the site (for example {user}).\n"
        "2. Register the writer's public key. As that account, run the command below with the writer's name and "
        "e-mail address. The ID is made of lowercase letters, digits, - and _, one for each writer.\n\n"
        f"   {cmd}\n\n"
        "   The command writes the writer in the server's list (the file `...書く人.toml` next to the repository) "
        "and adds a line of this form to authorized_keys. With this key, ssh runs only the site's git and the "
        "few operations of the app. Each pushed record must carry the same name and e-mail as the list.\n\n"
        f"   {line}\n\n"
        "   The first writer becomes an administrator. --role changes the role. Only 管理者 can make the site on the "
        "server, only 管理者 and 編集者 can read the messages of the contact forms, and 寄稿者 can save only their own drafts and cannot publish.\n"
        "3. Turn off password login for ssh. Put these two lines in /etc/ssh/sshd_config.d/50-officepress.conf, "
        "check with `sshd -t`, then reload ssh:\n\n"
        "   PasswordAuthentication no\n"
        "   KbdInteractiveAuthentication no\n\n"
        "4. For each new writer, add their public key as in step 2. One key for one person; a private key is "
        "never handed to anyone.\n")


def setup_check(server: str, accept_new_host_key: bool = False) -> dict:
    """Tries to log in to the server with the writer's key. Returns `ok`, `kind` ("ok",
    "key_not_registered", "writer_not_listed", "host_key", "unreachable", "no_git", "failed"),
    `detail`, and `writer` (the server's record of this key's writer: id, name, email, role).
    A server that is new to this PC is refused unless `accept_new_host_key` is set (the
    host key is then remembered in the writer's known_hosts)."""
    remote = parse_remote(server)
    if remote.host is None:
        ok = shutil.which("git") is not None
        return {"ok": ok, "kind": "ok" if ok else "no_git", "detail": "a folder on this PC"}
    r = _on_server(remote, ["officepress-check"], timeout=60, accept_new_host_key=accept_new_host_key)
    err = r.err
    if r.ok and "git-ok" in r.out:
        me = {}
        for line in r.out.splitlines():
            if line.startswith("{"):
                try:
                    me = json.loads(line)
                except ValueError:
                    pass
        return {"ok": True, "kind": "ok", "detail": "", "writer": me}
    if r.ok:
        return {"ok": False, "kind": "no_git", "detail": "git is not installed on the server"}
    if "Permission denied" in err:
        kind = "key_not_registered"
    elif "書く人の一覧にありません" in err:
        kind = "writer_not_listed"
    elif "Host key verification failed" in err or "REMOTE HOST IDENTIFICATION" in err:
        kind = "host_key"
    elif re.search(r"Could not resolve|timed out|refused|No route|unreachable", err):
        kind = "unreachable"
    else:
        kind = "failed"
    return {"ok": False, "kind": kind, "detail": err.strip()[-400:]}


def setup_server(server: str, work_copy: str | None = None, branch: str = DEFAULT_BRANCH,
                 accept_new_host_key: bool = False) -> dict:
    """Makes the site's bare git repository on the server and the server's working copy that
    the build uses. Safe to run again: what is there is left as it is. Only an administrator can
    make them; for the other writers, a site that is there is reported and nothing is changed. `server` is the address
    of the bare repository (`site@host:/srv/blog.git`). Returns `bare` and `work`
    ("created" or "exists"), and `work_copy`."""
    remote = parse_remote(server)
    if not remote.path:
        raise SiteError("the address has no path (write site@host:/srv/blog.git)")
    work = work_copy or _default_work_copy(remote.path)
    if remote.host is None:
        try:
            st = _server.server_init(remote.path, work, branch)
        except _server.ServerError as e:
            raise SiteError("the server could not make the repository: " + str(e))
    else:
        # the forced command knows the repository and the working copy; they are checked, not chosen
        argv = ["officepress-setup-server", branch] + ([work_copy] if work_copy else [])
        r = _on_server(remote, argv, timeout=120, accept_new_host_key=accept_new_host_key)
        if _refusal(r):
            raise SiteError(_refusal(r))
        if not r.ok:
            raise SiteError("the server could not make the repository: " + (r.err or r.out).strip()[-400:])
        st = dict(l.split(": ", 1) for l in r.out.splitlines() if ": " in l)
        work = st.get("work_copy", work)
    return {"bare": st.get("bare", ""), "work": st.get("work", ""), "hook": st.get("hook", ""),
            "work_copy": work, "repository": remote.path}


def setup_clone(server: str, folder: str, title: str | None = None, branch: str = DEFAULT_BRANCH) -> dict:
    """Clones the site repository to this PC. Safe to run again: a folder that is already a
    clone of this server is left as it is. A new, empty repository gets `.gitignore` (the
    output folder) and a small サイト.toml in the folder (they are sent by the first save).
    Returns `folder`, `status` ("created" | "exists") and `empty`."""
    f = os.path.abspath(os.path.expanduser(folder))
    if os.path.exists(os.path.join(f, ".git")):
        o = _origin(f)
        if o != server:
            raise SiteError(f"{f} is a different repository ({o})")
        return {"folder": f, "status": "exists", "empty": not _born(f)}
    if os.path.exists(f) and os.listdir(f):
        raise SiteError(f"{f} is not empty")
    parse_remote(server)
    os.makedirs(os.path.dirname(f), exist_ok=True)
    # Git for Windows changes the line ends of a checkout by default. The files would then be
    # saved with every line changed, and clash with the other writers' changes
    r = _run(["git", "clone", "-q", "-c", "core.autocrlf=false", "--", server, f])
    if not r.ok:
        raise SiteError("git clone: " + r.err.strip())
    empty = not _born(f)
    if empty:
        _git(f, "symbolic-ref", "HEAD", f"refs/heads/{branch}")
        s_out = _site.DEFAULT_OUT
        with open(os.path.join(f, ".gitignore"), "w", encoding="utf-8", newline="\n") as fh:
            fh.write(f"{s_out}/\n")
        if not _site.settings_path(f):
            t = (title or os.path.basename(f.rstrip("/"))).replace('"', "”")
            with open(os.path.join(f, "サイト.toml"), "w", encoding="utf-8", newline="\n") as fh:
                fh.write(f'タイトル = "{t}"\nリポジトリー = "{server}"\n公開先 = "folder"\n'
                         "# 公開フォルダー = \"/var/www/blog\"\n")
    return {"folder": f, "status": "created", "empty": empty}


# Cloudflare: lowercase letters, digits and hyphens, not at the ends, up to 58
_PROJECT = re.compile(r"^[a-z0-9](?:[a-z0-9-]{0,56}[a-z0-9])?$")


def _env_file() -> str:
    return os.path.join(os.path.expanduser("~"), ".config", "cloudflare", "pages.env")


def setup_personal(folder: str, title: str, name: str, project: str) -> dict:
    """Makes the site folder of one person: a git repository on this PC (for the history), with
    サイト.toml set to publish to the Cloudflare Pages project `project`. Safe to run again: a
    folder that is already such a site is left as it is. The folder must be new or empty.
    Returns `folder`, `status` ("created" | "exists"), `project` and `url`."""
    f = os.path.abspath(os.path.expanduser(folder))
    if os.path.exists(os.path.join(f, ".git")):
        s = _site.load_settings(f)
        if not _personal(s):
            raise SiteError(f"{f} is another repository (not a site of one person)")
        return {"folder": f, "status": "exists", "project": s.cloudflare_project.strip(), "url": s.url}
    if os.path.exists(f) and (not os.path.isdir(f) or os.listdir(f)):
        raise SiteError(f"{f} is not empty")
    project = (project or "").strip()
    if not _PROJECT.match(project):
        raise SiteError("the project name is made of lowercase letters, digits and - (up to 58)")
    title, name = " ".join((title or "").split()), " ".join((name or "").split())
    if not title or not name:
        raise SiteError("the title of the site and the writer's name are needed")
    os.makedirs(f, exist_ok=True)
    url = _pages_address(project)
    with open(os.path.join(f, ".gitignore"), "w", encoding="utf-8", newline="\n") as fh:
        fh.write(f"{_site.DEFAULT_OUT}/\n")
    t = title.replace("\\", "＼").replace('"', "”")
    with open(os.path.join(f, "サイト.toml"), "w", encoding="utf-8", newline="\n") as fh:
        fh.write(f'タイトル = "{t}"\nURL = "{url}"\n使い方 = "個人"\n公開先 = "cloudflare"\n'
                 f'Cloudflareのプロジェクト = "{project}"\n')
    # last: a folder with .git counts as made
    _git(f, "init", "-q", "-b", DEFAULT_BRANCH)
    _git(f, "config", "core.autocrlf", "false")
    set_writer(f, name)
    return {"folder": f, "status": "created", "project": project, "url": url}


def save_cloudflare(account_id: str, token: str) -> str:
    """Keeps the Cloudflare account ID and API token of a site of one person in
    ~/.config/cloudflare/pages.env (readable by this user only), where `cf-publish` looks for
    them. Other lines of the file are kept. Returns the path; the values are never returned,
    shown or put into the site folder."""
    account_id, token = (account_id or "").strip(), (token or "").strip()
    if not re.match(r"^[0-9a-fA-F]{32}$", account_id):
        raise SiteError("the account ID is 32 letters and digits (0-9, a-f)")
    if not re.match(r"^[\x21-\x7e]{20,}$", token):
        raise SiteError("this is not an API token")
    new = {"CLOUDFLARE_API_TOKEN": token, "CLOUDFLARE_ACCOUNT_ID": account_id}
    p = _env_file()
    os.makedirs(os.path.dirname(p), mode=0o700, exist_ok=True)
    kept = []
    if os.path.isfile(p):
        with open(p, encoding="utf-8") as fh:
            kept = [l for l in fh.read().splitlines() if l.partition("=")[0].strip() not in new]
    tmp = p + ".new"
    if os.path.exists(tmp):
        os.remove(tmp)
    with os.fdopen(os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w", encoding="utf-8",
                   newline="\n") as fh:
        fh.write("".join(l + "\n" for l in kept + [f"{k}={v}" for k, v in new.items()]))
    os.replace(tmp, p)
    for k in new:       # a publish before this one put the old values here
        os.environ.pop(k, None)
    return p


def check_cloudflare(project: str) -> dict:
    """Asks Cloudflare whether the kept token works, and whether the project is there already.
    Nothing is made or sent. Returns `ok`, `kind` ("ok", "no_token", "refused", "unreachable",
    "no_module"), `exists` and `detail`."""
    if not _cloudflare_present():
        return {"ok": False, "kind": "no_token", "exists": False, "detail": ""}
    try:
        from cf_publish import pages
    except ImportError as e:
        return {"ok": False, "kind": "no_module", "exists": False, "detail": str(e)}
    pages.load_env_file()
    api = pages.Pages(os.environ["CLOUDFLARE_ACCOUNT_ID"], os.environ["CLOUDFLARE_API_TOKEN"])
    try:
        pages._ok(pages._request(api.client, "GET", f"{api.base}/projects"))
        return {"ok": True, "kind": "ok", "exists": bool(api.project_exists(project)), "detail": ""}
    except pages.PagesError as e:
        # the text of an API error has the address with the account ID: only its last line is kept
        kind = "refused" if str(e).startswith("API error") else "unreachable"
        return {"ok": False, "kind": kind, "exists": False,
                "detail": str(e).splitlines()[-1][:300] if kind == "refused" else ""}


def setup(server: str, folder: str, key_path: str | None = None, passphrase: str | None = None,
          title: str | None = None, accept_new_host_key: bool = False, language: str = "ja") -> dict:
    """All the first-setup steps in order, each safe to run again:

    1. `key`: the writer's key (`setup_key`)
    2. `connection`: a login test (`setup_check`). If the key is not on the server yet, the
       setup stops here with `status` "need_admin" and `instructions` for the administrator;
       run it again after the administrator has registered the key.
    3. `server`: the repository and working copy on the server (`setup_server`)
    4. `clone`: the copy on this PC (`setup_clone`)

    Returns `status` ("done" | "need_admin" | "failed"), `steps` (each with `step`, `status`,
    `detail`), `public_key` and `instructions`."""
    steps: list = []
    out = {"status": "failed", "steps": steps, "public_key": "", "instructions": ""}

    def step(name, status, detail=""):
        steps.append({"step": name, "status": status, "detail": detail})

    try:
        k = setup_key(key_path, passphrase)
    except SiteError as e:
        step("key", "failed", str(e))
        return out
    out["public_key"] = k["public_key"]
    wr = writer(folder) if os.path.exists(os.path.join(os.path.expanduser(folder), ".git")) else {}
    out["instructions"] = admin_instructions(k["public_key"], server, language, None, wr.get("name"),
                                             wr.get("email"))
    step("key", "done" if k["created"] else "exists", k["path"])
    c = setup_check(server, accept_new_host_key)
    if not c["ok"]:
        step("connection", "failed", f"{c['kind']}: {c['detail']}")
        out["status"] = "need_admin" if c["kind"] in ("key_not_registered", "writer_not_listed", "host_key",
                                                      "no_git") else "failed"
        return out
    step("connection", "done")
    try:
        sv = setup_server(server, accept_new_host_key=accept_new_host_key)
        step("server", "done" if "created" in (sv["bare"], sv["work"]) else "exists",
             f"repository {sv['repository']}, working copy {sv['work_copy']}")
        cl = setup_clone(server, folder, title)
        step("clone", cl["status"], cl["folder"])
        me = c.get("writer") or {}
        if me.get("name"):
            # the server's list says who this key is: the records must carry that name and e-mail
            set_writer(folder, me["name"], me.get("email"), me.get("role"))
    except SiteError as e:
        step("server" if len(steps) < 4 else "clone", "failed", str(e))
        return out
    out["status"] = "done"
    return out


# ---------------------------------------------------------------- the command line

_OK_EXIT = {"renamed": 0, "trashed": 0, "restored": 0, "emptied": 0, "imported": 0, "saved": 0, "nothing": 0, "published": 0, "done": 0, "exists": 0, "created": 0}
_ASK_EXIT = {"needs_name": 3, "conflict": 3, "need_admin": 3, "confirm": 3}


def __getattr__(name):
    """`import_wxr` and `ImportReport` are in `_wpimport` (loaded when first used)."""
    if name in ("import_wxr", "ImportReport"):
        from . import _wpimport
        return getattr(_wpimport, name)
    raise AttributeError(f"module {__name__!r} has no attribute {name!r}")


def _exit_code(status: str) -> int:
    return _OK_EXIT.get(status, _ASK_EXIT.get(status, 1))


def _emit(obj, as_json: bool, text: str | None = None):
    if as_json:
        print(json.dumps(_jsonable(obj), ensure_ascii=False, indent=2))
    elif text is not None:
        print(text)


def _save_text(r) -> str:
    lines = [f"{r.status}: {r.message}"]
    if r.commit:
        lines.append(f"  recorded {r.commit[:8]}: " + ", ".join(r.files))
    for c in r.conflicts:
        lines.append(f"  conflict: {c.path} ({c.kind}, {len(c.hunks)} place(s))")
    if r.error and r.status != "conflict":
        lines.append(f"  {r.error}")
    return "\n".join(lines)


def _parse_choices(a) -> dict:
    ch: dict = {}
    for kind in ("ours", "theirs", "both"):
        for p in getattr(a, kind) or []:
            ch[p] = kind
    for item in a.text or []:
        path, _, src = item.partition("=")
        with open(os.path.expanduser(src), encoding="utf-8") as fh:
            ch[path] = {"text": fh.read()}
    return ch


def main(argv: list | None = None) -> int:
    import argparse
    ap = argparse.ArgumentParser(prog="officepress",
                                 description="Build and manage a website kept in git on a server.")
    sub = ap.add_subparsers(dest="cmd", required=True)

    def cmd(name, help, folder=True, json_opt=True):
        p = sub.add_parser(name, help=help)
        if folder:
            p.add_argument("folder", help="the site folder")
        if json_opt:
            p.add_argument("--json", action="store_true", help="print the result as JSON")
        return p

    p = cmd("build", "build the site into the output folder", json_opt=False)
    p.add_argument("--out")
    p.add_argument("--now", help="the time of the build, the site's local time (default: the present time)")
    p = cmd("new", "make a new article")
    p.add_argument("title")
    p.add_argument("--category", "-c", action="append", default=[], help="a category (repeat or use commas)")
    p.add_argument("--tag", "-t", action="append", default=[], help="a tag (repeat or use commas)")
    p.add_argument("--date", help="YYYY-MM-DD (default: today)")
    p.add_argument("--draft", action="store_true")
    p = cmd("new-page", "make a new fixed page")
    p.add_argument("title")
    p.add_argument("--parent", default="", help="the folder of the page, under the site folder")
    p.add_argument("--order", type=int, help="the place in the default menu")
    p.add_argument("--draft", action="store_true")
    p = cmd("list", "list the articles and pages")
    p.add_argument("--articles-only", action="store_true")
    p = cmd("meta", "set the title, categories, date or draft mark in an article's front matter")
    p.add_argument("path", help="the article, under the site folder")
    p.add_argument("--title")
    p.add_argument("--category", "-c", action="append", help="a category (repeat)")
    p.add_argument("--no-category", action="store_true", help="remove the categories")
    p.add_argument("--tag", "-t", action="append", help="a tag (repeat)")
    p.add_argument("--no-tag", action="store_true", help="remove the tags")
    p.add_argument("--date", help="YYYY-MM-DD")
    p.add_argument("--draft", choices=["on", "off"], help="mark or unmark as a draft")
    p.add_argument("--summary", help="the summary for the lists and social sites (empty: none)")
    p.add_argument("--image", help="the featured picture, as a path from the article (empty: none)")
    p = cmd("image", "put a picture into an article (the copy goes to 画像/<year>/)")
    p.add_argument("path", help="the article, under the site folder")
    p.add_argument("file", help="the picture file (png, jpg, gif, webp or svg)")
    p.add_argument("--alt", help="the words for the picture (default: the file name)")
    p.add_argument("--max-size", type=int, default=IMAGE_MAX_SIDE, metavar="PIXELS",
                   help=f"make a larger png, jpg or webp picture smaller than this on its long side "
                        f"(default {IMAGE_MAX_SIDE}, 0 keeps it as it is; needs Pillow)")
    p.add_argument("--no-insert", action="store_true", help="only copy the picture, do not write it into the article")
    p = cmd("import-wxr", "read a WordPress export (WXR) into the site folder (one commit, no network)", folder=False)
    p.add_argument("file", help="the export file (Tools > Export of WordPress)")
    p.add_argument("folder", help="the site folder (made if it is not there)")
    p.add_argument("--uploads", help="the WordPress wp-content/uploads folder; the pictures are copied only with it")
    p = cmd("preview", "build the site in a temporary folder to look at it (nothing is published)")
    p.add_argument("--path", help="the article to show, under the site folder")
    p.add_argument("--design", help="show the site with this design (see design-list <folder>), without changing to it")
    p.add_argument("--out", help="the folder to build into (default: a new temporary folder)")
    cmd("status", "the writer, the server and the changed files")
    p = cmd("writer", "show or set the writer's name (kept in this site folder)")
    p.add_argument("--name")
    p.add_argument("--email")
    p = cmd("save", "record the changes and share them through the server")
    p.add_argument("--message", "-m")
    for name, help in (("resolve", "apply the choices for the conflicts of a save, then continue"),
                       ("publish", "save, then build and publish on the server")):
        p = cmd(name, help)
        p.add_argument("--message", "-m")
        p.add_argument("--ours", action="append", metavar="PATH", help="keep the writer's lines in PATH")
        p.add_argument("--theirs", action="append", metavar="PATH", help="keep the server's lines in PATH")
        p.add_argument("--both", action="append", metavar="PATH", help="keep both, the writer's first")
        p.add_argument("--text", action="append", metavar="PATH=FILE", help="use the text of FILE for PATH")
    cmd("undo-refused", "take back the changes that the server refuses from a 寄稿者, who can save only their own drafts")
    p = cmd("history", "who changed what and when")
    p.add_argument("--path", help="only this file (under the site folder)")
    p.add_argument("--limit", type=int, default=50)
    p = cmd("serve-publish", "on the server: update the working copy, build, publish")
    p.add_argument("--no-update", action="store_true", help="build the working copy as it is")
    p.add_argument("--if-due", action="store_true",
                   help="for a timer: build the working copy as it is, only if a scheduled article has come due")
    p.add_argument("--now", help="the time of the build, the site's local time (default: the present time)")
    p = cmd("add-writer", "on the server: the authorized_keys line for a writer's public key (and the list of writers)",
            folder=False)
    p.add_argument("id", help="the writer's ID (lowercase letters, digits, - and _)")
    p.add_argument("--repo", required=True, help="the bare repository on the server (an absolute path)")
    p.add_argument("--key", help="the public key (one line)")
    p.add_argument("--key-file", help="a file with the public key")
    p.add_argument("--name", required=True)
    p.add_argument("--email", required=True)
    p.add_argument("--role", choices=_server.ROLES, help="default: administrator for the first writer, then 投稿者")
    p.add_argument("--python", help="the server's Python, as the forced command runs it (default: the Python of the "
                                    "aiseed press package, or python3)")
    p.add_argument("--work", help="the server's working copy (default: next to the repository)")
    p.add_argument("--record", action="store_true", help="write the writer in the server's list")
    p.add_argument("--append-to", metavar="FILE", help="add the line to this authorized_keys file")
    p = sub.add_parser("shell", help="the forced command of a writer's key (set in authorized_keys)")
    p.add_argument("id")
    p.add_argument("--repo", required=True)
    p.add_argument("--work")
    p = sub.add_parser("hook", help="the git hooks of the server's repository")
    p.add_argument("name", choices=["pre-receive"])
    p = cmd("setup-key", "make the writer's ssh key (or show the one there is)", folder=False)
    p.add_argument("--key", help=f"the key file (default {OLD_KEY} if it is there, else {NEW_KEY})")
    p.add_argument("--server", help="the repository address, for the administrator's steps")
    p.add_argument("--language", default="ja")
    p = cmd("setup-check", "try to log in to the server", folder=False)
    p.add_argument("server")
    p.add_argument("--accept-new-host-key", action="store_true")
    p = cmd("setup-server", "make the repository and the working copy on the server", folder=False)
    p.add_argument("server", help="the address of the bare repository, such as site@host:/srv/blog.git")
    p.add_argument("--work-copy")
    p.add_argument("--accept-new-host-key", action="store_true")
    p = cmd("setup-clone", "clone the site repository to this PC", folder=False)
    p.add_argument("server")
    p.add_argument("folder")
    p.add_argument("--title")
    p = cmd("setup-personal", "make the site folder of one person (no server; published to Cloudflare Pages)")
    p.add_argument("--title", required=True, help="the title of the site")
    p.add_argument("--name", required=True, help="the writer's name (for the history)")
    p.add_argument("--project", required=True, help="the Cloudflare Pages project: the site is at <project>.pages.dev")
    p = cmd("cloudflare", "for a site of one person: keep the Cloudflare token on this PC, or check it")
    p.add_argument("--account-id", help="keep this account ID and the API token (one line of the standard input)")
    p = cmd("setup", "all the first-setup steps", folder=False)
    p.add_argument("server")
    p.add_argument("folder", help="where the site folder is made on this PC")
    p.add_argument("--key")
    p.add_argument("--title")
    p.add_argument("--language", default="ja")
    p.add_argument("--accept-new-host-key", action="store_true")

    from . import _comments, _design, _forms, _inquiries, _members, _menus, _orders, _plugins, _sitecontent
    _sitecontent.add_commands(cmd)
    _menus.add_commands(cmd)
    _comments.add_commands(cmd)
    _design.add_commands(cmd)
    _forms.add_commands(cmd)
    _inquiries.add_commands(cmd)
    _plugins.add_commands(cmd)
    _members.add_commands(cmd)
    _orders.add_commands(cmd)

    a = ap.parse_args(argv)
    js = getattr(a, "json", False)
    if a.cmd == "shell":
        return _server.shell(a.id, a.repo, a.work)
    if a.cmd == "hook":
        return _server.hook_pre_receive(sys.stdin.read().splitlines())
    try:
        rc = _design.run(a, _emit)
        if rc is None:
            rc = _menus.run(a, _emit)
        if rc is None:
            rc = _sitecontent.run(a, _emit)
        if rc is None:
            rc = _comments.run(a, _emit)
        if rc is None:
            rc = _forms.run(a, _emit)
        if rc is None:
            rc = _inquiries.run(a, _emit)
        if rc is None:
            rc = _plugins.run(a, _emit)
        if rc is None:
            rc = _members.run(a, _emit)
        if rc is None:
            rc = _orders.run(a, _emit)
        if rc is not None:
            return rc
        if a.cmd == "add-writer":
            key = a.key
            if a.key_file:
                with open(os.path.expanduser(a.key_file), encoding="utf-8") as fh:
                    key = fh.read().strip()
            if not key:
                raise SiteError("give the public key with --key or --key-file")
            r = add_writer(key, a.id, a.repo, a.name, a.email, a.role, a.python, a.work, a.record, a.append_to)
            _emit(r, js, r["line"])
            return 0
        if a.cmd == "build":
            print(_site.build(a.folder, a.out, _site._parse_date(a.now) if a.now else None))
            return 0
        if a.cmd == "new":
            path = new_article(a.folder, a.title, a.category, a.date, a.draft, a.tag)
            rel = os.path.relpath(path, _site_folder(a.folder)).replace(os.sep, "/")
            _emit({"path": path, "rel": rel}, js, path)
            return 0
        if a.cmd == "new-page":
            path = new_page(a.folder, a.title, a.parent, a.order, a.draft)
            rel = os.path.relpath(path, _site_folder(a.folder)).replace(os.sep, "/")
            _emit({"path": path, "rel": rel}, js, path)
            return 0
        if a.cmd == "list":
            items = list_articles(a.folder, include_pages=not a.articles_only)
            text = "\n".join(
                f"{'*' if i.changed else ' '} {i.date.strftime('%Y-%m-%d') if i.date else '          '} "
                f"{'[draft] ' if i.draft else ''}{'[scheduled] ' if i.scheduled else ''}{i.title}  ({i.path})" for i in items)
            _emit(items, js, text)
            return 0
        if a.cmd == "meta":
            cats = [] if a.no_category else a.category
            art = set_article_meta(a.folder, a.path, a.title, cats, a.date,
                                   None if a.draft is None else a.draft == "on", [] if a.no_tag else a.tag,
                                   summary=a.summary, image=a.image)
            _emit(art, js, f"{art.path}: {art.title} {art.date and art.date.strftime('%Y-%m-%d')} "
                           f"{art.categories}{' [draft]' if art.draft else ''}")
            return 0
        if a.cmd == "image":
            r = add_image(a.folder, a.path, a.file, a.alt, a.max_size, not a.no_insert)
            _emit(r, js, f"{r['path']}" + (" (made smaller)" if r["resized"] else "")
                  + (f"\n  written into {a.path}: {r['markup']}" if r["inserted"] else f"\n  {r['markup']}"))
            return 0
        if a.cmd == "import-wxr":
            from . import _wpimport
            r = _wpimport.import_wxr(a.file, a.folder, a.uploads)
            _emit(r, js, str(r))
            return _exit_code(r.status)
        if a.cmd == "preview":
            r = preview(a.folder, a.path, a.out, design=a.design)
            _emit(r, js, f"{r['page']}\n  built {len(r['built'])} pages in {r['out']}"
                  + ("\n  this article is a draft, so it is left out" if r["draft"] else ""))
            return 0
        if a.cmd == "status":
            st = status(a.folder)
            text = f"{st['folder']}\n  writer: {st['writer']['name'] or '(not set)'}\n  server: {st['server']}\n" + \
                "\n".join(f"  {c['state']}: {c['path']}" for c in st["changed"])
            _emit(st, js, text)
            return 0
        if a.cmd == "writer":
            w = set_writer(a.folder, a.name, a.email) if a.name else writer(a.folder)
            _emit(w, js, f"{w['name'] or '(not set)'} <{w['email']}>")
            return 0
        if a.cmd == "save":
            r = save_draft(a.folder, a.message)
            _emit(r, js, _save_text(r))
            return _exit_code(r.status)
        if a.cmd == "resolve":
            r = resolve_conflicts(a.folder, _parse_choices(a), a.message)
            _emit(r, js, _save_text(r))
            return _exit_code(r.status)
        if a.cmd == "undo-refused":
            r = undo_refused(a.folder)
            _emit(r, js, "\n".join(f"{k}: {p}" for k in ("drafts", "restored", "removed") for p in r[k]) or "nothing")
            return 0
        if a.cmd == "publish":
            r = publish(a.folder, a.message, _parse_choices(a))
            _emit(r, js, r.status + ": " + r.message + (f"\n  {r.url}" if r.url else "")
                  + ("\n" + _save_text(r.save) if r.save and r.save.status not in ("saved", "nothing") else ""))
            return _exit_code(r.status)
        if a.cmd == "history":
            h = history(a.folder, a.path, a.limit)
            _emit(h, js, "\n".join(f"{e['date'][:16]}  {e['author']}  {e['message']}  [{', '.join(e['files'])}]"
                                   for e in h))
            return 0
        if a.cmd == "serve-publish":
            now = _site._parse_date(a.now) if a.now else None
            if a.now and now is None:
                raise SiteError("--now needs a time such as \"2026-12-21 09:00\"")
            r = serve_publish(a.folder, update=not a.no_update, now=now, if_due=a.if_due)
            print(json.dumps(r, ensure_ascii=False) if js else
                  f"{r['status']}: {r.get('error') or r.get('target', '')} {r.get('url', '')}")
            return 0 if r["status"] in ("published", "unchanged") else 1
        if a.cmd == "setup-key":
            k = setup_key(a.key, os.environ.get("OFFICEWORK_KEY_PASSPHRASE") or None)
            k["instructions"] = admin_instructions(k["public_key"], a.server, a.language)
            _emit(k, js, f"{'made' if k['created'] else 'found'}: {k['path']}\n{k['fingerprint']}\n\n"
                         f"{k['public_key']}\n\n{k['instructions']}")
            return 0
        if a.cmd == "setup-check":
            c = setup_check(a.server, a.accept_new_host_key)
            _emit(c, js, f"{c['kind']}: {c['detail']}")
            return 0 if c["ok"] else 1
        if a.cmd == "setup-server":
            r = setup_server(a.server, a.work_copy, accept_new_host_key=a.accept_new_host_key)
            _emit(r, js, f"repository {r['bare']}, working copy {r['work']} ({r['work_copy']})")
            return 0
        if a.cmd == "setup-clone":
            r = setup_clone(a.server, a.folder, a.title)
            _emit(r, js, f"{r['status']}: {r['folder']}")
            return 0
        if a.cmd == "setup-personal":
            r = setup_personal(a.folder, a.title, a.name, a.project)
            _emit(r, js, f"{r['status']}: {r['folder']}\n  {r['url']}")
            return 0
        if a.cmd == "cloudflare":
            if a.account_id:
                import getpass
                token = getpass.getpass("API token: ") if sys.stdin.isatty() else sys.stdin.readline()
                save_cloudflare(a.account_id, token)
            r = check_cloudflare(_site.load_settings(_site_folder(a.folder)).cloudflare_project.strip())
            _emit(r, js, f"{r['kind']}: " + ("the project is there" if r["exists"] else r["detail"]))
            return 0 if r["ok"] else 1
        if a.cmd == "setup":
            r = setup(a.server, a.folder, a.key, os.environ.get("OFFICEWORK_KEY_PASSPHRASE") or None,
                      a.title, a.accept_new_host_key, a.language)
            text = "\n".join(f"{s['step']}: {s['status']} {s['detail']}" for s in r["steps"])
            if r["status"] == "need_admin":
                text += "\n\n" + r["instructions"] + "\n" + r["public_key"]
            _emit(r, js, text)
            return _exit_code(r["status"])
    except SiteError as e:
        if js:
            print(json.dumps({"status": "error", "error": str(e)}, ensure_ascii=False))
        else:
            print(f"error: {e}", file=sys.stderr)
        return 1
    except (OSError, ValueError) as e:
        print(f"error: {e}", file=sys.stderr)
        return 1
    return 2


if __name__ == "__main__":
    sys.exit(main())
