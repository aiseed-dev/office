"""Operations on the content of a site folder: the trash, file names, terms, revisions, pictures.

Every operation works on the files of the folder. In a git site folder, each one is recorded
as its own commit that holds only the files it touched; other unsaved edits stay unsaved.
The server gets the commit at the next save.
"""

from __future__ import annotations

import difflib
import html as _html
import os
import posixpath
import re
import shutil
import tempfile
from urllib.parse import quote, unquote, urlsplit

from . import _blocks, _patterns
from . import _siteops as ops
from . import site as _site

SiteError = ops.SiteError

TRASH_DIR = "ごみ箱"
COMMENT_DIR = "コメント"


# ---------------------------------------------------------------- paths and links


def _rel(folder: str, path: str) -> str:
    """`path` as a path under the folder with "/"; refuses anything that leaves it."""
    p = str(path).replace(os.sep, "/")
    if os.path.isabs(path):
        try:
            p = os.path.relpath(path, folder).replace(os.sep, "/")
        except ValueError:      # on another drive of Windows
            raise SiteError(f"not a file of the site: {path}") from None
    p = posixpath.normpath(p)
    if p in (".", "..") or p.startswith("../") or p.startswith("/"):
        raise SiteError(f"not a file of the site: {path}")
    return p


def _abs(folder: str, rel: str) -> str:
    return os.path.join(folder, *rel.split("/"))


def _read(folder: str, rel: str) -> str:
    with open(_abs(folder, rel), "rb") as f:
        return f.read().decode("utf-8", "replace")


def _pages(folder: str) -> list:
    """The page files of the site (not the trash, the comments, the design or the output)."""
    s = _site.load_settings(folder)
    out_abs = os.path.abspath(os.path.join(folder, s.output))
    settings_name = os.path.basename(_site.settings_path(folder) or "")
    return [r for r in _site._walk(folder, out_abs)
            if posixpath.splitext(r)[1].lower() in _site.PAGE_SUFFIXES and r != settings_name]


_MD_FENCE = re.compile(r"^ {0,3}(`{3,}|~{3,}).*?(?:^ {0,3}\1[`~]*[ \t\r]*$|\Z)", re.M | re.S)
_MD_CODE = re.compile(r"(`+)(?!`).*?(?<!`)\1(?!`)", re.S)
_MD_LINK = re.compile(r"\]\(\s*(<[^>\n]*>|(?:[^()\s]|\([^()\s]*\))+)")
_MD_REF = re.compile(r"^ {0,3}\[[^\]\n]+\]:[ \t]*(<[^>\n]*>|\S+)", re.M)
_ATTR_LINK = re.compile(r"\b(?:src|href|poster)\s*=\s*([\"'])(.*?)\1", re.I | re.S)
_ADOC_LINK = re.compile(r"(?:image::|image:(?!:)|video::|audio::|link:|include::|xref:)([^\[\n]+)\[")
_ADOC_LISTING = re.compile(r"^(-{4,}|\.{4,})[ \t\r]*$.*?^\1[ \t\r]*$", re.M | re.S)


def _resolve(page: str, link: str) -> str | None:
    """The path under the site folder that `link` (written in `page`) points at, or None."""
    link = link.strip().strip("<>").strip()
    sp = urlsplit(link)
    if sp.scheme or sp.netloc or not sp.path:
        return None
    path = unquote(sp.path)
    if path.startswith("/"):
        target = posixpath.normpath(path.lstrip("/") or ".")
    else:
        target = posixpath.normpath(posixpath.join(posixpath.dirname(page), path))
    return None if target in (".", "..") or target.startswith("../") else target


def page_links(folder: str, rel: str, text: str | None = None) -> list:
    """The files of the site that the page points at (paths under the folder), in order."""
    if text is None:
        text = _read(folder, rel)
    suffix = posixpath.splitext(rel)[1].lower()
    links: list = []
    if suffix == ".md":
        meta, body = _site._front_matter(text)
        body = _MD_CODE.sub(" ", _MD_FENCE.sub(" ", body))
        links += _MD_LINK.findall(body) + _MD_REF.findall(body)
        links += [m[1] for m in _ATTR_LINK.findall(body)]
    elif suffix == ".adoc":
        meta = _site._adoc_attributes(text)
        base = str(meta.get("imagesdir", "")).strip()
        body = _ADOC_LISTING.sub(" ", text)
        for m in _ADOC_LINK.finditer(body):
            link = m.group(1)
            if base and m.group(0).startswith("image"):
                link = posixpath.join(base, link)
            links.append(link)
        links += [m[1] for m in _ATTR_LINK.findall(body)]
    else:
        links += [m[1] for m in _ATTR_LINK.findall(text)]
    for given in _blocks.IN_SOURCE.findall(text if suffix not in (".md", ".adoc") else body):
        links.append(_blocks.attributes(_html.unescape(given)).get("画像", ""))
    image = ops._info_of(rel, text).image
    if image:       # written from the page, or from the top of the site (the WordPress import)
        from_page = _resolve(rel, image)
        links.insert(0, image if from_page is None or os.path.isfile(_abs(folder, from_page)) else "/" + image.lstrip("/"))
    out: list = []
    for link in links:
        t = _resolve(rel, link)
        if t and t not in out:
            out.append(t)
    return out


def _other_texts(folder: str) -> str:
    """The settings, the design files and the patterns as one text (they may name a picture)."""
    texts = []
    p = _site.settings_path(folder)
    paths = [p] if p else []
    for name in (_site.DESIGN_DIR, _site.OTHER_DESIGNS_DIR, _patterns.FOLDER):
        for root, _dirs, files in os.walk(os.path.join(folder, name)):
            paths += [os.path.join(root, n) for n in files if n.lower().endswith((".html", ".css"))]
    for p in paths:
        with open(p, "rb") as f:
            texts.append(unquote(f.read().decode("utf-8", "replace")))
    return "\n".join(texts)


# ---------------------------------------------------------------- recording


def _is_repo(folder: str) -> bool:
    return os.path.exists(os.path.join(folder, ".git"))


def _needs_name(folder: str) -> bool:
    return _is_repo(folder) and not ops.writer(folder)["name"]


def _record(folder: str, moves: list, message: str) -> str:
    """Records moves [(old, new)] (new None: removed) that are done in the working folder, as
    one commit that holds nothing else. A tracked file moves with the content of the last
    commit, so git sees a pure rename and unsaved edits stay unsaved. Returns the commit."""
    if not _is_repo(folder) or not moves:
        return ""
    born = ops._born(folder)
    head: dict = {}
    if born:
        r = ops._git(folder, "ls-tree", "-r", "-z", "--full-tree", "HEAD")
        for e in r.out.split("\0"):
            if "\t" in e:
                info, path = e.split("\t", 1)
                mode, _type, sha = info.split()
                head[path] = (mode, sha)
    info: list = []          # lines for `update-index --index-info`
    for old, new in moves:
        entry = head.get(old)
        info.append(f"0 {'0' * 40}\t{old}")
        if new is None:
            continue
        if entry is None:    # not recorded yet: take the file as it is
            sha = ops._git(folder, "hash-object", "-w", "--no-filters", "--", _abs(folder, new)).out.strip()
            entry = ("100644", sha)
        info.append(f"{entry[0]} {entry[1]}\t{new}")
    data = ("\0".join(info) + "\0").encode("utf-8")
    env = ops._commit_env(folder)
    commit = ""
    with tempfile.TemporaryDirectory(prefix="ow-index-") as tmp:
        tenv = dict(env, GIT_INDEX_FILE=os.path.join(tmp, "index"))
        if born:
            ops._git(folder, "read-tree", "HEAD", extra_env=tenv)
        ops._git(folder, "update-index", "-z", "--index-info", input=data, extra_env=tenv)
        tree = ops._git(folder, "write-tree", extra_env=tenv).out.strip()
        if not born or tree != ops._git(folder, "rev-parse", "HEAD^{tree}").out.strip():
            parent = ["-p", "HEAD"] if born else []
            commit = ops._git(folder, "commit-tree", tree, *parent, "-m", message, extra_env=env).out.strip()
            ops._git(folder, "update-ref", "HEAD", commit)
    ops._git(folder, "update-index", "-z", "--index-info", input=data)
    return commit


def _commit_files(folder: str, paths: list, message: str) -> str:
    """Records these files as they are now, and nothing else. Returns the commit ("" if unchanged)."""
    if not _is_repo(folder) or not paths:
        return ""
    ops._git(folder, "add", "--", *paths)
    if ops._born(folder) and ops._git(folder, "diff", "--cached", "--quiet", "--", *paths, check=False).ok:
        return ""
    ops._git(folder, "commit", "-q", "-m", message, "--", *paths, extra_env=ops._commit_env(folder))
    return ops._git(folder, "rev-parse", "HEAD").out.strip()


def _move(folder: str, old: str, new: str):
    dst = _abs(folder, new)
    if os.path.lexists(dst):
        raise SiteError(f"there is a file already: {new}")
    os.makedirs(os.path.dirname(dst), exist_ok=True)
    os.rename(_abs(folder, old), dst)
    _drop_empty(folder, posixpath.dirname(old))


def _drop_empty(folder: str, rel: str):
    while rel:
        d = _abs(folder, rel)
        if not os.path.isdir(d) or os.listdir(d):
            return
        os.rmdir(d)
        rel = posixpath.dirname(rel)


def _files_under(folder: str, rel: str) -> list:
    out = []
    for root, dirs, files in os.walk(_abs(folder, rel)):
        dirs.sort()
        out += [os.path.relpath(os.path.join(root, n), folder).replace(os.sep, "/") for n in sorted(files)]
    return out


def _free_name(folder: str, rel: str) -> str:
    """`rel`, or `rel` with -2, -3 ... before the suffix if that name is taken (in any case)."""
    d, name = posixpath.split(rel)
    stem, ext = posixpath.splitext(name)
    here = _abs(folder, d) if d else folder
    taken = {n.lower() for n in os.listdir(here)} if os.path.isdir(here) else set()
    new, n = name, 1
    while new.lower() in taken:
        n += 1
        new = f"{stem}-{n}{ext}"
    return posixpath.join(d, new)


def _comment_dir(page: str) -> str:
    return f"{COMMENT_DIR}/{posixpath.splitext(page)[0]}"


def _comment_moves(folder: str, old_dir: str, new_dir: str) -> list:
    """The comment files of one page (only the files directly in the folder)."""
    d = _abs(folder, old_dir)
    if old_dir == new_dir or not os.path.isdir(d):
        return []
    return [(f"{old_dir}/{n}", f"{new_dir}/{n}") for n in sorted(os.listdir(d))
            if os.path.isfile(os.path.join(d, n))]


# ---------------------------------------------------------------- a copy of a page


def image_file(folder: str, rel: str, link: str) -> str:
    """The path of the file that the featured picture of a page points at, or ""."""
    for t in (_resolve(rel, link), _resolve(rel, "/" + link.lstrip("/"))):
        if t and os.path.isfile(_abs(folder, t)):
            return _abs(folder, t)
    return ""


def picture_size(data: bytes) -> tuple:
    """The width and height in the head of a png, gif, jpg or webp picture; (0, 0) if it cannot be read."""
    if data[:8] == b"\x89PNG\r\n\x1a\n" and len(data) >= 24:
        return int.from_bytes(data[16:20], "big"), int.from_bytes(data[20:24], "big")
    if data[:4] == b"GIF8" and len(data) >= 10:
        return int.from_bytes(data[6:8], "little"), int.from_bytes(data[8:10], "little")
    if data[:4] == b"RIFF" and data[8:12] == b"WEBP" and len(data) >= 30:
        if data[12:16] == b"VP8X":
            return int.from_bytes(data[24:27], "little") + 1, int.from_bytes(data[27:30], "little") + 1
        if data[12:16] == b"VP8L":
            bits = int.from_bytes(data[21:25], "little")
            return (bits & 0x3FFF) + 1, (bits >> 14 & 0x3FFF) + 1
        return int.from_bytes(data[26:28], "little") & 0x3FFF, int.from_bytes(data[28:30], "little") & 0x3FFF
    i = 2
    while data[:2] == b"\xff\xd8" and i + 9 <= len(data) and data[i] == 0xFF:
        if 0xC0 <= data[i + 1] <= 0xCF and data[i + 1] not in (0xC4, 0xC8, 0xCC):
            return int.from_bytes(data[i + 7:i + 9], "big"), int.from_bytes(data[i + 5:i + 7], "big")
        i += 2 + int.from_bytes(data[i + 2:i + 4], "big")
    return 0, 0


def _set_line(folder: str, rel: str, names: tuple, value: str):
    """Changes the value of a line in the head of an AsciiDoc or HTML page, if there is one."""
    with open(_abs(folder, rel), "rb") as f:
        text = f.read().decode("utf-8")
    keys = "|".join(names)
    if rel.lower().endswith(".adoc"):
        text = re.sub(rf"^(:(?:{keys}):)[^\r\n]*", lambda m: f"{m.group(1)} {value}", text, count=1, flags=re.M | re.I)
    else:
        text = re.sub(rf"<meta\s[^>]*name\s*=\s*([\"'])({keys})\1[^>]*>",
                      lambda m: f'<meta name="{m.group(2)}" content="{_site._esc(value)}">', text, count=1, flags=re.I)
    with open(_abs(folder, rel), "wb") as f:
        f.write(text.encode("utf-8"))


def duplicate_page(folder: str, path: str, now=None):
    """Makes a copy of an article or a fixed page, as a draft with the same title. An article gets the
    date of today and the name of this writer. The pictures are shared with the first page; the comments
    are not copied. Returns the copy as listed."""
    f = ops._site_folder(folder)
    rel = _rel(f, path)
    if rel not in _pages(f):
        raise SiteError(f"no such page: {rel}")
    a = ops._read_info(f, rel)
    d, name = posixpath.split(rel)
    stem, ext = posixpath.splitext(name)
    today = _site.site_now(_site.load_settings(f), now)
    if a.date:
        there, name = posixpath.split(ops.article_path(f, a.title, today))
        with open(_abs(f, rel), "rb") as fh:
            text = fh.read().decode("utf-8", "replace")
        # a copy in the folder of another year stays beside the first one if a link would break
        if page_links(f, rel, text) != page_links(f, posixpath.join(there, name), text):
            there = d
        d, stem = there, posixpath.splitext(name)[0]
    here = _abs(f, d) if d else f
    os.makedirs(here, exist_ok=True)
    taken = {posixpath.splitext(n)[0].lower() for n in os.listdir(here)}
    base, n = re.sub(r"-\d+$", "", stem) if re.sub(r"-\d+$", "", stem).lower() in taken and not a.date else stem, 1
    stem = base
    while stem.lower() in taken:
        n += 1
        stem = f"{base}-{n}"
    new = posixpath.join(d, stem + ext)
    shutil.copyfile(_abs(f, rel), _abs(f, new))
    _set_draft(f, new)
    if a.date:
        day, who = f"{today:%Y-%m-%d}", ops.writer(f)["name"] if os.path.exists(os.path.join(f, ".git")) else ""
        if ext.lower() == ".md":
            ops.set_article_meta(f, new, date=day, author=who or None)
        else:
            _set_line(f, new, ("date", "日付"), day)
            if who:
                _set_line(f, new, ("author", "著者"), who)
    return ops._read_info(f, new)


# ---------------------------------------------------------------- a page in another language


def _moved_links(folder: str, rel: str, new: str, text: str, prefix: str) -> str:
    """The text of the page `rel` for the place `new`: its links lead to the same files, or to the
    page in the other language where there is one (`prefix` is the folder of the language)."""
    suffix = posixpath.splitext(rel)[1].lower()
    own = _language_folder(folder, rel)

    def moved(link: str) -> str:
        bare = link.strip()
        inner = bare[1:-1] if bare.startswith("<") and bare.endswith(">") else bare
        to = _resolve(rel, inner)
        if to is None or inner.startswith("/"):
            return link
        path = urlsplit(inner).path
        there = prefix + to[len(own):]
        made = to[len(own):] in ("index.html", "archive.html")        # each language has these, made by the build
        if to.startswith(own) and to.lower().endswith(_site.PAGE_SUFFIXES) and (made or there == new or os.path.isfile(_abs(folder, there))):
            to = there
        path_new = posixpath.relpath(to, posixpath.dirname(new) or ".")
        if unquote(path) != path:
            path_new = quote(path_new, safe="/-_.~")
        return bare.replace(path, path_new, 1)

    def in_match(m, group):
        a, b = m.start(group) - m.start(), m.end(group) - m.start()
        return m.group(0)[:a] + moved(m.group(group)) + m.group(0)[b:]

    code = [(m.start(), m.end()) for rx in ((_MD_FENCE, _MD_CODE) if suffix == ".md" else (_ADOC_LISTING,) if suffix == ".adoc" else ())
            for m in rx.finditer(text)]
    rules = [(_ATTR_LINK, 2), (re.compile(r'(【[ \u3000]*ふきだし[^【】\n]*画像\s*[=＝]\s*["“”＂])([^"“”＂]+)'), 2)]
    rules += [(_MD_LINK, 1), (_MD_REF, 1), (re.compile(r"^(?:image|画像)[ \t]*:[ \t]*[\"']?([^\"'\n]+)", re.M), 1)] if suffix == ".md" else []
    rules += [(_ADOC_LINK, 1), (re.compile(r"^:(?:image|画像):[ \t]*(\S.*)$", re.M), 1)] if suffix == ".adoc" else []
    spans: dict = {}
    for rx, group in rules:
        for m in rx.finditer(text):
            if not any(a <= m.start() < b for a, b in code):
                spans.setdefault((m.start(group), m.end(group)), moved(m.group(group)))
    out, pos = [], 0
    for (a, b), words in sorted(spans.items()):
        if a >= pos:
            out += [text[pos:a], words]
            pos = b
    return "".join(out) + text[pos:]


def _language_folder(folder: str, rel: str) -> str:
    head, slash, _rest = rel.partition("/")
    return head + "/" if slash and head in _site.load_settings(folder).languages else ""


def translations(folder: str, path: str, paths=None) -> dict:
    """The page in the other languages of the site: {code: path, or "" if there is none}. `paths` are
    the pages of the site, if they are known."""
    f = ops._site_folder(folder)
    s = _site.load_settings(f)
    rel = _rel(f, path)
    own = _language_folder(f, rel)
    stem = posixpath.splitext(rel[len(own):])[0]
    found = {posixpath.splitext(p)[0]: p for p in (_pages(f) if paths is None else paths)}
    return {code: found.get(prefix + stem, "") for code, prefix in [(s.language, "")] + [(c, c + "/") for c in s.languages] if prefix != own}


def add_translation(folder: str, path: str, language: str):
    """Makes the page in another language, as a draft that begins with the text of this one. It has the
    same path under the folder of the language, which is what joins the two. The date stays, and the
    author is this writer. A page that is there already is not changed. Returns the page as listed."""
    f = ops._site_folder(folder)
    rel = _rel(f, path)
    if rel not in _pages(f):
        raise SiteError(f"no such page: {rel}")
    s = _site.load_settings(f)
    if language != s.language and language not in s.languages:
        raise SiteError(f"the site has no language {language} (サイト.toml: [言語.{language}])")
    known = translations(f, rel)
    if language not in known:
        raise SiteError("this page is in that language already")
    if known[language]:
        return ops._read_info(f, known[language])
    prefix = "" if language == s.language else language + "/"
    new = prefix + rel[len(_language_folder(f, rel)):]
    text = _moved_links(f, rel, new, _read(f, rel), prefix)
    os.makedirs(os.path.dirname(_abs(f, new)), exist_ok=True)
    with open(_abs(f, new), "wb") as fh:
        fh.write(text.encode("utf-8"))
    _set_draft(f, new)
    who = ops.writer(f)["name"] if os.path.exists(os.path.join(f, ".git")) else ""
    if who and ops._read_info(f, rel).author:
        if new.lower().endswith(".md"):
            ops.set_article_meta(f, new, author=who)
        else:
            _set_line(f, new, ("author", "著者"), who)
    return ops._read_info(f, new)


# ---------------------------------------------------------------- the trash


def trash(folder: str, path: str) -> dict:
    """Moves a page to `ごみ箱/<its path>`, with the pictures only it uses and its comments, and
    records the move. Returns `status` ("trashed" | "needs_name"), `path`, `to`, `files` (the
    other files moved with it) and `commit`."""
    f = ops._site_folder(folder)
    rel = _rel(f, path)
    pages = _pages(f)
    if rel not in pages:
        raise SiteError(f"no such page: {rel}")
    if _needs_name(f):
        return {"status": "needs_name", "path": rel, "to": "", "files": [], "commit": ""}
    s = _site.load_settings(f)
    # a writer who may change only their own drafts moves the draft alone
    alone = ops.only_drafts(f)
    mine = [t for t in page_links(f, rel) if not alone
            and t.startswith(ops.IMAGE_DIR + "/") and os.path.isfile(_abs(f, t))]
    if mine:
        used: set = set()
        for other in pages:
            if other != rel:
                used.update(page_links(f, other))
        texts = _other_texts(f) if s else ""
        mine = [t for t in mine if t not in used and posixpath.basename(t) not in texts]
    dest = _free_name(f, f"{TRASH_DIR}/{rel}")
    moves = [(rel, dest)]
    for pic in mine:
        moves.append((pic, _free_name(f, f"{TRASH_DIR}/{pic}")))
    # comments of a page with the same name in another format stay
    stem = posixpath.splitext(rel)[0]
    if not alone and not any(p != rel and posixpath.splitext(p)[0] == stem for p in pages):
        moves += _comment_moves(f, _comment_dir(rel), f"{TRASH_DIR}/{_comment_dir(dest[len(TRASH_DIR) + 1:])}")
    for old, new in moves:
        _move(f, old, new)
    commit = _record(f, moves, f"ごみ箱へ: {posixpath.basename(rel)}")
    return {"status": "trashed", "path": rel, "to": dest, "files": [n for _o, n in moves[1:]], "commit": commit}


def _trash_pages(folder: str) -> list:
    return [r for r in _files_under(folder, TRASH_DIR)
            if posixpath.splitext(r)[1].lower() in _site.PAGE_SUFFIXES
            and not r.startswith(f"{TRASH_DIR}/{COMMENT_DIR}/")]


def trash_list(folder: str) -> list:
    """The pages in the trash, the latest first: `path` (in the trash), `original`, `title`,
    `date` (of the article), `trashed` (when it was put there, ISO 8601) and `by`."""
    f = ops._site_folder(folder)
    out = []
    for rel in _trash_pages(f):
        a = ops._read_info(f, rel)
        when = who = ""
        if _is_repo(f) and ops._born(f):
            r = ops._git(f, "log", "-1", "--format=%aI%x1f%an", "--", rel, check=False)
            when, _, who = r.out.strip().partition("\x1f")
        out.append({"path": rel, "original": rel[len(TRASH_DIR) + 1:], "title": a.title,
                    "date": a.date.strftime("%Y-%m-%d") if a.date else "", "trashed": when, "by": who})
    return sorted(out, key=lambda x: (x["trashed"], x["path"]), reverse=True)


def _set_draft(folder: str, rel: str):
    """Marks the page as a draft; only the line of the mark changes."""
    suffix = posixpath.splitext(rel)[1].lower()
    if suffix == ".md":
        ops.set_article_meta(folder, rel, draft=True)
        return
    with open(_abs(folder, rel), "rb") as f:
        raw = f.read().decode("utf-8")
    nl = "\r\n" if "\r\n" in raw else "\n"
    bom = "\ufeff" if raw.startswith("\ufeff") else ""
    text = raw[len(bom):]
    if suffix == ".adoc":
        text, n = re.subn(r"^:(?:draft|下書き):[^\r\n]*", ":draft: true", text, count=1, flags=re.M)
        if not n:
            m = re.match(r"((?:[ \t]*(?://[^\n]*)?\r?\n)*=[ \t]+[^\n]*)(\n|\Z)", text)
            if m:
                head = m.group(1).rstrip("\r")
                text = head + nl + ":draft: true" + nl + text[m.end():]
            else:
                text = ":draft: true" + nl + ("" if re.match(r":[^:\n]+:", text) else nl) + text
    else:
        mark = '<meta name="draft" content="true">'
        text, n = re.subn(r"<meta\s[^>]*name\s*=\s*[\"'](?:draft|下書き)[\"'][^>]*>", mark, text, count=1, flags=re.I)
        if not n:
            m = re.search(r"<head[^>]*>", text, re.I)
            if m:
                text = text[:m.end()] + nl + mark + text[m.end():]
            else:
                text = mark + nl + text
    with open(_abs(folder, rel), "wb") as f:
        f.write((bom + text).encode("utf-8"))


def restore(folder: str, path: str) -> dict:
    """Puts a page of the trash back as a draft, with its pictures and comments. `path` is the
    path in the trash or the path it had. If that name is used now, -2 is added. Returns
    `status` ("restored" | "needs_name"), `path` (where it is now), `from`, `files`, `commit`."""
    f = ops._site_folder(folder)
    rel = _rel(f, path)
    if not rel.startswith(TRASH_DIR + "/"):
        rel = f"{TRASH_DIR}/{rel}"
    if rel not in _trash_pages(f):
        raise SiteError(f"not in the trash: {path}")
    if _needs_name(f):
        return {"status": "needs_name", "path": "", "from": rel, "files": [], "commit": ""}
    original = rel[len(TRASH_DIR) + 1:]
    dest = _free_name(f, original)
    moves = [(rel, dest)]
    alone = ops.only_drafts(f)
    for target in [] if alone else page_links(f, original, _read(f, rel)):
        held = f"{TRASH_DIR}/{target}"
        if target.startswith(ops.IMAGE_DIR + "/") and os.path.isfile(_abs(f, held)) \
                and not os.path.lexists(_abs(f, target)):
            moves.append((held, target))
    if not alone:
        moves += _comment_moves(f, f"{TRASH_DIR}/{_comment_dir(original)}", _comment_dir(dest))
    for old, new in moves:
        _move(f, old, new)
    commit = _record(f, moves, f"ごみ箱から戻す: {posixpath.basename(dest)}")
    _set_draft(f, dest)
    commit = _commit_files(f, [dest], f"下書きにする: {posixpath.basename(dest)}") or commit
    return {"status": "restored", "path": dest, "from": rel, "files": [n for _o, n in moves[1:]], "commit": commit}


def empty_trash(folder: str, confirmed: bool = False) -> dict:
    """Removes every file of the trash and records it. It cannot be undone from the app, so
    without `confirmed` nothing is removed: `status` is "confirm" and `articles` says how many
    pages would go. Returns `status` ("confirm" | "emptied" | "nothing" | "needs_name"),
    `articles`, `files` and `commit`."""
    f = ops._site_folder(folder)
    files = _files_under(f, TRASH_DIR)
    res = {"status": "nothing", "articles": len(_trash_pages(f)), "files": len(files), "commit": ""}
    if not files:
        return res
    if not confirmed:
        res["status"] = "confirm"
        return res
    if _needs_name(f):
        res["status"] = "needs_name"
        return res
    for rel in files:
        os.remove(_abs(f, rel))
    for root, _dirs, _files in os.walk(_abs(f, TRASH_DIR), topdown=False):
        if not os.listdir(root):
            os.rmdir(root)
    res["commit"] = _record(f, [(rel, None) for rel in files], f"ごみ箱を空にする: {res['articles']} 件")
    res["status"] = "emptied"
    return res


# ---------------------------------------------------------------- file names


def rename_page(folder: str, path: str, name: str) -> dict:
    """Gives a page another file name in the same folder, by the rule of `new_article`. An
    article keeps the date in front of its name. The comments move with it, the move is recorded
    on its own, and the next build sends readers from the old address to the new one.
    Returns `status` ("renamed" | "nothing" | "needs_name"), `path`, `from`, `commit`."""
    f = ops._site_folder(folder)
    rel = _rel(f, path)
    pages = _pages(f)
    if rel not in pages:
        raise SiteError(f"no such page: {rel}")
    d, base = posixpath.split(rel)
    stem, ext = posixpath.splitext(base)
    name = " ".join(str(name).split())
    if name.lower().endswith(ext.lower()):
        name = name[:-len(ext)]
    if not name:
        raise SiteError("the name is empty")
    dated = re.match(r"\d{4}-\d{2}-\d{2}-", stem)
    prefix = ""
    if re.match(r"\d{4}-\d{2}-\d{2}-", name):
        prefix, name = name[:11], name[11:]
    elif dated:
        prefix = dated.group(0)
    slug = ops._slug(name)
    if not prefix:
        ops.check_page_name(slug, d)
        if ops._WINDOWS_NAMES.match(slug):
            raise SiteError(f"Windows keeps the name {slug} for itself")
    new = posixpath.join(d, prefix + slug + ext)
    res = {"status": "nothing", "path": rel, "from": rel, "commit": ""}
    if new == rel:
        return res
    wanted = posixpath.splitext(new)[0].lower()
    if any(p != rel and posixpath.splitext(p)[0].lower() == wanted for p in pages) \
            or (os.path.lexists(_abs(f, new)) and not os.path.samefile(_abs(f, new), _abs(f, rel))):
        raise SiteError(f"there is a page with that name already: {new}")
    if _needs_name(f):
        res["status"] = "needs_name"
        return res
    moves = [(rel, new)] + _comment_moves(f, _comment_dir(rel), _comment_dir(new))
    for old, to in moves:
        if old.lower() == to.lower():      # only the case of letters: allowed on every system
            os.rename(_abs(f, old), _abs(f, to))
        else:
            _move(f, old, to)
    res["commit"] = _record(f, moves, f"ファイル名を変える: {base} → {posixpath.basename(new)}")
    res["status"], res["path"] = "renamed", new
    return res


# ---------------------------------------------------------------- categories and tags


_TERMS = {"category": ("categories", ("category", "categories", "カテゴリー", "カテゴリ", "分類")),
          "tag": ("tags", _site._TAG_NAMES)}


def list_terms(folder: str) -> dict:
    """The categories and tags of the pages (drafts too): {"categories": [...], "tags": [...]},
    each {"name", "count", "description", "pages"}."""
    f = ops._site_folder(folder)
    notes = _site.load_settings(f).category_notes
    found: dict = {"categories": {}, "tags": {}}
    for rel in _pages(f):
        a = ops._read_info(f, rel)
        for key, names in (("categories", a.categories), ("tags", a.tags)):
            for n in names:
                found[key].setdefault(n, []).append(rel)
    return {key: [{"name": n, "count": len(p), "description": notes.get(n, "") if key == "categories" else "",
                   "pages": p} for n, p in sorted(terms.items())] for key, terms in found.items()}


def _write_terms(folder: str, rel: str, kind: str, values: list):
    """Writes the categories or tags of one page; only the lines of that key change."""
    attr, keys = _TERMS[kind]
    suffix = posixpath.splitext(rel)[1].lower()
    if suffix == ".md":
        ops.set_article_meta(folder, rel, **{attr: values})
        return
    with open(_abs(folder, rel), "rb") as f:
        text = f.read().decode("utf-8")
    joined = ", ".join(values)
    names = "|".join(keys)
    if suffix == ".adoc":
        text = re.sub(rf"^(:(?:{names}):)[^\r\n]*", lambda m: f"{m.group(1)} {joined}", text, count=1,
                      flags=re.M | re.I)
    else:
        if kind == "category" and not re.search(rf"name\s*=\s*[\"'](?:{names})[\"']", text, re.I):
            names = "keywords"
        esc = _site._esc(joined)
        text = re.sub(rf"<meta\s[^>]*name\s*=\s*([\"'])({names})\1[^>]*>",
                      lambda m: f'<meta name="{m.group(2)}" content="{esc}">', text, count=1, flags=re.I)
    with open(_abs(folder, rel), "wb") as f:
        f.write(text.encode("utf-8"))


def _rename_note(folder: str, old: str, new: str) -> str:
    """Renames the line of a description in the table [カテゴリー]; returns the file changed."""
    path = _site.settings_path(folder)
    if path is None:
        return ""
    with open(path, "rb") as f:
        lines = f.read().decode("utf-8").split("\n")
    have_new = new in _site.load_settings(folder).category_notes
    inside, changed = False, False
    for i, line in enumerate(lines):
        s = line.strip()
        if s.startswith("["):
            inside = s.strip("[]").strip().strip('"') in ("カテゴリー", "categories")
        elif inside and "=" in s and s.split("=", 1)[0].strip().strip('"') == old:
            value = line.split("=", 1)[1]
            lines[i] = None if have_new else f'"{new}" ={value}'
            changed = True
    if not changed:
        return ""
    with open(path, "wb") as f:
        f.write("\n".join(l for l in lines if l is not None).encode("utf-8"))
    return os.path.basename(path)


def rename_term(folder: str, kind: str, old: str, new: str) -> dict:
    """Renames a category or a tag (`kind`) in every page that has it, as one record. If `new`
    is used already, the two become one. Returns `status` ("renamed" | "nothing" |
    "needs_name"), `files`, `merged` and `commit`."""
    f = ops._site_folder(folder)
    if kind not in _TERMS:
        raise SiteError("kind is 'category' or 'tag'")
    new_names = ops._categories(new)
    if len(new_names) != 1:
        raise SiteError("write one name (without commas)")
    new = new_names[0]
    attr = _TERMS[kind][0]
    terms = {t["name"]: t for t in list_terms(f)[attr]}
    res = {"status": "nothing", "files": [], "merged": new in terms and new != old, "commit": ""}
    if old not in terms or old == new:
        return res
    if _needs_name(f):
        res["status"] = "needs_name"
        return res
    for rel in terms[old]["pages"]:
        a = ops._read_info(f, rel)
        values = list(dict.fromkeys(new if n == old else n for n in getattr(a, attr)))
        _write_terms(f, rel, kind, values)
        if old in getattr(ops._read_info(f, rel), attr):
            raise SiteError(f"{rel}: the {kind} could not be rewritten; change it in the file")
        res["files"].append(rel)
    if kind == "category":
        settings = _rename_note(f, old, new)
        if settings:
            res["files"].append(settings)
    label = "カテゴリー" if kind == "category" else "タグ"
    res["commit"] = _commit_files(f, res["files"], f"{label}の名前を変える: {old} → {new}")
    res["status"] = "renamed"
    return res


# ---------------------------------------------------------------- revisions


def _version(folder: str, rel: str, commit: str) -> bytes:
    """The file as it was in `commit` (a hash from `history`, or the start of one)."""
    found = [(c, p) for c, p in ops.file_versions(folder, rel) if len(commit) >= 4 and c.startswith(commit)]
    if len(found) != 1:
        raise SiteError(f"{rel} has no version {commit}")
    c, path = found[0]
    return ops._git(folder, "cat-file", "blob", f"{c}:{path}").raw


def _paragraphs(text: str) -> list:
    """Blocks of lines separated by blank lines."""
    return [p.strip("\n") for p in re.split(r"\n[ \t]*\n", text.replace("\r\n", "\n")) if p.strip()]


def diff(folder: str, path: str, old: str, new: str | None = None) -> dict:
    """The difference of two versions of a file, paragraph by paragraph. `old` and `new` are
    commits of `history`; without `new` it is the file as it is now. Returns `path`, `changed`
    (the number of places) and `parts`: each {"kind": "same" | "removed" | "added" | "changed",
    "old": text, "new": text}."""
    f = ops._repo_folder(folder)
    rel = _rel(f, path)
    a = _version(f, rel, old).decode("utf-8", "replace")
    if new:
        b = _version(f, rel, new).decode("utf-8", "replace")
    else:
        if not os.path.isfile(_abs(f, rel)):
            raise SiteError(f"no such file: {rel}")
        b = _read(f, rel)
    pa, pb = _paragraphs(a), _paragraphs(b)
    kinds = {"equal": "same", "delete": "removed", "insert": "added", "replace": "changed"}
    parts = [{"kind": kinds[tag], "old": "\n\n".join(pa[i1:i2]), "new": "\n\n".join(pb[j1:j2])}
             for tag, i1, i2, j1, j2 in difflib.SequenceMatcher(a=pa, b=pb, autojunk=False).get_opcodes()]
    return {"path": rel, "changed": sum(1 for p in parts if p["kind"] != "same"), "parts": parts}


def restore_version(folder: str, path: str, commit: str) -> dict:
    """Puts the file back as it was in `commit` and records that as a new version (the history
    keeps both). Unsaved edits are recorded first, so nothing is lost. Returns `status`
    ("restored" | "nothing" | "needs_name"), `path` and `commit`."""
    f = ops._repo_folder(folder)
    rel = _rel(f, path)
    if not os.path.isfile(_abs(f, rel)):
        raise SiteError(f"no such file: {rel}")
    data = _version(f, rel, commit)
    res = {"status": "nothing", "path": rel, "commit": ""}
    with open(_abs(f, rel), "rb") as fh:
        if fh.read() == data:
            return res
    if _needs_name(f):
        res["status"] = "needs_name"
        return res
    name = posixpath.basename(rel)
    _commit_files(f, [rel], f"戻す前の内容: {name}")
    with open(_abs(f, rel), "wb") as fh:
        fh.write(data)
    res["commit"] = _commit_files(f, [rel], f"前の版に戻す: {name}")
    res["status"] = "restored"
    return res


# ---------------------------------------------------------------- pictures


_PICTURES = tuple("." + e for e in ops.IMAGE_TYPES)


def list_images(folder: str) -> list:
    """The pictures under 画像/ with the pages that use them: `path`, `size`, `used_by` (paths
    of pages, drafts too) and `in_design` (named by the design or the settings)."""
    f = ops._site_folder(folder)
    used: dict = {}
    for page in _pages(f):
        for t in page_links(f, page):
            used.setdefault(t, []).append(page)
    texts = _other_texts(f)
    return [{"path": p, "size": os.path.getsize(_abs(f, p)), "used_by": used.get(p, []),
             "in_design": posixpath.basename(p) in texts}
            for p in _files_under(f, ops.IMAGE_DIR) if p.lower().endswith(_PICTURES)]


# ---------------------------------------------------------------- the command line


def add_commands(cmd):
    p = cmd("trash", "move a page to the trash (ごみ箱/)")
    p.add_argument("path", help="the page, under the site folder")
    p = cmd("duplicate", "copy an article or a fixed page, as a draft")
    p.add_argument("path", help="the page, under the site folder")
    p = cmd("translate", "make a page in another language of the site, as a draft")
    p.add_argument("path", help="the page, under the site folder")
    p.add_argument("language", help="the code of the language, as in サイト.toml (en)")
    p = cmd("rename", "give a page another file name (readers of the old address are sent on)")
    p.add_argument("path", help="the page, under the site folder")
    p.add_argument("name", help="the new name (a date in front of an article name is kept)")
    cmd("terms", "list the categories and tags")
    p = cmd("rename-term", "rename a category or tag in every page (into a used name: the two become one)")
    p.add_argument("kind", choices=["category", "tag"])
    p.add_argument("old")
    p.add_argument("new")
    p = cmd("diff", "what changed in a file between two versions, paragraph by paragraph")
    p.add_argument("path", help="the file, under the site folder")
    p.add_argument("old", help="a commit of `history`")
    p.add_argument("new", nargs="?", help="a commit of `history` (default: the file as it is now)")
    p = cmd("restore-version", "put a file back as it was in a version (recorded as a new version)")
    p.add_argument("path", help="the file, under the site folder")
    p.add_argument("commit", help="a commit of `history`")
    cmd("images", "list the pictures and the pages that use them")
    cmd("trash-list", "list the pages in the trash")
    p = cmd("restore", "put a page of the trash back, as a draft")
    p.add_argument("path", help="the path in the trash, or the path the page had")
    p = cmd("trash-empty", "remove everything in the trash for good")
    p.add_argument("--yes", action="store_true", help="really remove (without it, only the number is shown)")


def run(a, emit):
    """Runs one of the commands above; None if `a.cmd` is not one of them."""
    js = getattr(a, "json", False)
    if a.cmd == "trash":
        r = trash(a.folder, a.path)
        emit(r, js, f"{r['status']}: {r['path']}" + (f" -> {r['to']}" if r["to"] else ""))
    elif a.cmd == "duplicate":
        r = duplicate_page(a.folder, a.path)
        emit(r, js, f"duplicated: {a.path} -> {r.path}")
        return 0
    elif a.cmd == "translate":
        r = add_translation(a.folder, a.path, a.language)
        emit(r, js, f"translation: {a.path} -> {r.path}")
        return 0
    elif a.cmd == "rename":
        r = rename_page(a.folder, a.path, a.name)
        emit(r, js, f"{r['status']}: {r['from']} -> {r['path']}")
    elif a.cmd == "terms":
        t = list_terms(a.folder)
        emit(t, js, "\n".join(f"{key}: {i['name']} ({i['count']})" for key in t for i in t[key]))
        return 0
    elif a.cmd == "rename-term":
        r = rename_term(a.folder, a.kind, a.old, a.new)
        emit(r, js, f"{r['status']}: {len(r['files'])} file(s)")
    elif a.cmd == "diff":
        r = diff(a.folder, a.path, a.old, a.new)
        text = []
        for p in r["parts"]:
            if p["kind"] != "same":
                text += [f"- {line}" for line in p["old"].split("\n") if p["old"]]
                text += [f"+ {line}" for line in p["new"].split("\n") if p["new"]]
                text.append("")
        emit(r, js, "\n".join(text) if text else "no difference")
        return 0
    elif a.cmd == "restore-version":
        r = restore_version(a.folder, a.path, a.commit)
        emit(r, js, f"{r['status']}: {r['path']}")
    elif a.cmd == "images":
        items = list_images(a.folder)
        emit(items, js, "\n".join(f"{i['path']}  " + (", ".join(i["used_by"]) or
                                    ("(design)" if i["in_design"] else "(not used)")) for i in items))
        return 0
    elif a.cmd == "trash-list":
        items = trash_list(a.folder)
        emit(items, js, "\n".join(f"{i['trashed'][:16]}  {i['title']}  ({i['path']})" for i in items))
        return 0
    elif a.cmd == "restore":
        r = restore(a.folder, a.path)
        emit(r, js, f"{r['status']}: {r['path']}")
    elif a.cmd == "trash-empty":
        r = empty_trash(a.folder, a.yes)
        emit(r, js, f"{r['status']}: {r['articles']} page(s), {r['files']} file(s)"
             + ("\n  nothing was removed; add --yes to remove them for good" if r["status"] == "confirm" else ""))
    else:
        return None
    return ops._exit_code(r["status"])
