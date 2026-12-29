"""The menus of the site: the tables `[メニュー]`, `[メニュー.<label>]` and `[メニュー2]` of サイト.toml.

A menu is a list of items in the order of the page: {"label", "link", "sub"}. An item with `sub`
is under the last item before it without `sub` (one level). `read_menu` reads one, `write_menu`
writes one. Only the lines of the items that changed are changed in サイト.toml: its other lines,
the comments among them, stay as they are. Nothing is recorded; the next save does that.

`move_item`, `nest_item`, `lift_item` and `remove_item` are what the buttons of the app do to such
a list. They return a new list and touch no file.
"""

from __future__ import annotations

import os
import posixpath
import re

from . import _siteops as ops
from . import site as _site

SiteError = ops.SiteError

FIRST, SECOND = 1, 2
_TABLE = {FIRST: "メニュー", SECOND: "メニュー2"}


# ---------------------------------------------------------------- a list of items


def _end(items: list, i: int) -> int:
    """The index after the item and the items under it."""
    n = i + 1
    if not items[i].get("sub"):
        while n < len(items) and items[n].get("sub"):
            n += 1
    return n


def _above(items: list, i: int) -> int | None:
    """The item of the same level that `i` can change places with, going up."""
    if items[i].get("sub"):
        return i - 1 if i and items[i - 1].get("sub") else None
    return next((k for k in range(i - 1, -1, -1) if not items[k].get("sub")), None)


def move_item(items: list, i: int, down: bool = False) -> list:
    """Moves the item, with the items under it, one place among those of its level."""
    if down:
        n = _end(items, i)
        if n >= len(items) or bool(items[n].get("sub")) != bool(items[i].get("sub")):
            return list(items)
        i = n
    up = _above(items, i)
    if up is None:
        return list(items)
    return items[:up] + items[i:_end(items, i)] + items[up:i] + items[_end(items, i):]


def can_move(items: list, i: int, down: bool = False) -> bool:
    return move_item(items, i, down) != list(items)


def parent_of(items: list, i: int) -> int | None:
    """The item that `i` is under, or that it would be under after `nest_item`."""
    return next((k for k in range(i - 1, -1, -1) if not items[k].get("sub")), None)


def nest_item(items: list, i: int) -> list:
    """Puts the item under the one before it. What was under it comes along on the same level."""
    if items[i].get("sub") or parent_of(items, i) is None:
        return list(items)
    return [dict(x, sub=True) if k == i else dict(x) for k, x in enumerate(items)]


def lift_item(items: list, i: int) -> list:
    """Takes the item out from under its parent, to the place after the parent's other items."""
    if not items[i].get("sub"):
        return list(items)
    end = _end(items, parent_of(items, i))
    return items[:i] + items[i + 1:end] + [dict(items[i], sub=False)] + items[end:]


def remove_item(items: list, i: int) -> list:
    """Removes the item; the items under it move up a level, as in WordPress."""
    end = _end(items, i)
    under = [dict(x, sub=bool(items[i].get("sub"))) for x in items[i + 1:end]]
    return items[:i] + under + items[end:]


def clean(text) -> str:
    """A label as it can be written in サイト.toml (as `import-wxr` writes it)."""
    return " ".join(str(text or "").replace('"', "”").replace("=", "＝").split())


def clean_link(text) -> str:
    return " ".join(str(text or "").split()).replace('"', "%22")


def problems(items: list) -> list:
    """What keeps the list from being written: (index, "label" | "link" | "twice" | "parent")."""
    out = []
    seen: dict = {}
    parent = None
    for i, x in enumerate(items):
        label = clean(x.get("label"))
        if x.get("sub"):
            if parent is None:
                out.append((i, "parent"))
        else:
            parent = i
        if not label:
            out.append((i, "label"))
        elif label in seen.setdefault(parent if x.get("sub") else None, set()):
            out.append((i, "twice"))
        seen.setdefault(parent if x.get("sub") else None, set()).add(label)
        if not clean_link(x.get("link")):
            out.append((i, "link"))
    return out


# ---------------------------------------------------------------- what a menu can lead to


def _published(folder: str) -> list:
    return [a for a in ops.list_articles(folder) if not a.draft and not a.scheduled and a.state != "deleted"]


def _html(path: str) -> str:
    return re.sub(r"\.(md|adoc)$", ".html", path, flags=re.I)


def _slugs(arts: list, attr: str) -> dict:
    return _site.term_slugs({n for a in arts if a.kind == "article" for n in getattr(a, attr)})


def menu_choices(folder: str) -> dict:
    """What the site has for a menu: {"pages": [...], "categories": [...]}, each {"label", "link"}.
    The pages are the top page, the list of the articles and the published fixed pages."""
    f = ops._site_folder(folder)
    arts = _published(f)
    s = _site.load_settings(f)
    words = _site._words(s.language)
    pages = [{"label": words["home"], "link": "index.html"}, {"label": words["archive"], "link": "archive.html"}]
    pages += [{"label": x.title, "link": x.url} for x in s.sections.values()]
    for a in sorted((a for a in arts if a.kind == "page"), key=lambda a: (a.order, a.title, a.path)):
        if _html(a.path) != "index.html":
            pages.append({"label": a.title, "link": a.path})
    return {"pages": pages, "categories": [{"label": n, "link": f"category/{s}.html"}
                                           for n, s in sorted(_slugs(arts, "categories").items())]}


def _mark_missing(folder: str, items: list):
    """Sets `missing` on the items that lead to a page the published site does not have."""
    arts = _published(folder)
    known = {"index.html", "archive.html", "feed.xml"} | {_html(a.path) for a in arts}
    given = _site.load_settings(folder)
    known |= {x.url for x in given.sections.values()} | set(_site._static_files(folder))
    known |= {f"{code}/{name}" for code in given.languages for name in ("index.html", "archive.html")}
    known |= {f"category/{s}.html" for s in _slugs(arts, "categories").values()}
    known |= {f"tag/{s}.html" for s in _slugs(arts, "tags").values()}
    for x in items:
        link = x["link"].strip()
        x["missing"] = False
        if not link or link.startswith(("#", "/")) or _site._is_external(link):
            continue
        path = _html(posixpath.normpath(link.split("#", 1)[0]))
        if path in known or os.path.isfile(os.path.join(folder, _site.DESIGN_DIR, *path.split("/"))):
            continue
        x["missing"] = path.endswith(".html") or path.startswith("..") \
            or not os.path.isfile(os.path.join(folder, *path.split("/")))


# ---------------------------------------------------------------- reading


def read_menu(folder: str, which: int = FIRST) -> dict:
    """{"items": [{"label", "link", "sub", "missing"}], "default": bool}. `default` is true when
    サイト.toml has no such table: the first menu is then made from the pages by the build (the
    items are those), and the second one is empty."""
    f = ops._site_folder(folder)
    s = _site.load_settings(f)
    items = []
    if which == SECOND:
        default = not s.menu2 and not _has_table(f, SECOND)
        items = [{"label": l, "link": h, "sub": False} for l, h in s.menu2]
    elif s.menu is None:
        default = True
        lists = {x.url for x in s.sections.values() if x.path.split("/")[0] not in s.languages}
        items = [dict(x, sub=False) for x in menu_choices(f)["pages"] if "/" not in x["link"] or x["link"] in lists]
    else:
        default = False
        for label, link in s.menu:
            items.append({"label": label, "link": link, "sub": False})
            items += [{"label": l, "link": h, "sub": True} for l, h in s.submenus.get(label, [])]
    _mark_missing(f, items)
    return {"items": items, "default": default}


def _read_text(folder: str) -> tuple:
    path = _site.settings_path(folder) or os.path.join(folder, _site.SETTINGS_NAMES[0])
    if not os.path.exists(path):
        return path, ""
    with open(path, "rb") as f:
        return path, f.read().decode("utf-8")


def _kind(table: str) -> tuple | None:
    """(which menu, label of the parent) of a table of サイト.toml, or None."""
    head, dot, under = table.partition(".")
    ja = _site._ALIASES.get(head, head)
    if dot and ja == _TABLE[FIRST]:
        return FIRST, under.strip().strip('"')
    if not dot and ja in _TABLE.values():
        return (FIRST if ja == _TABLE[FIRST] else SECOND), None
    return None


def _has_table(folder: str, which: int) -> bool:
    try:
        return any(key is None and _kind(table) == (which, None)
                   for _a, _b, table, key, _v in _site._toml_entries(_read_text(folder)[1]))
    except ValueError:
        return False


# ---------------------------------------------------------------- writing


class _Table:
    """One table of a menu as it is in the file: its lines from `start` to `end` (after its last
    item; what follows belongs to the next table) and its items."""

    def __init__(self, label, start: int):
        self.label, self.start, self.end = label, start, start + 1
        self.items: list = []           # (label, link, lines of the comments before it, line)
        self.used = False


def _tables(lines: list, text: str, which: int) -> list:
    out: list = []
    cur = None
    for a, b, table, key, value in _site._toml_entries(text):
        if key is None:
            kind = _kind(table)
            cur = _Table(kind[1], a) if kind and kind[0] == which else None
            if cur:
                out.append(cur)
        elif cur:
            cur.items.append((key, str(value), lines[cur.end:a], "".join(lines[a:b])))
            cur.end = b
    return out


_ITEM = re.compile(r"""^(\s*)([^=]*?)(\s*=\s*)(["'])(.*?)\4(.*)$""", re.S)


def _table_lines(old: _Table | None, header: str, items: list, eol: str) -> list:
    """The lines of a table. An item that is there already keeps its line and the comments before
    it; one with another label or link keeps what else is in the line."""
    left = list(old.items) if old else []
    out = [header]

    def take(test):
        for k, x in enumerate(left):
            if test(x):
                return left.pop(k)
        return None

    found = [take(lambda x: (x[0], x[1]) == item) for item in items]
    for k, (label, link) in enumerate(items):
        found[k] = found[k] or take(lambda x: x[0] == label)
    for k, (label, link) in enumerate(items):
        found[k] = found[k] or take(lambda x: x[1] == link)
    for (label, link), was in zip(items, found):
        line = f'"{label}" = "{link}"{eol}'
        if was:
            out += was[2]
            m = _ITEM.match(was[3])
            if (was[0], was[1]) == (label, link):
                line = was[3] if was[3].endswith(("\n", "\r")) else was[3] + eol
            elif m:
                key = m[2] if was[0] == label else f'"{label}"'
                line = f'{m[1]}{key}{m[3]}"{link}"{m[6].rstrip()}{eol}'
        out.append(line)
    for x in left:                      # the comments of the items that are gone
        out += [c for c in x[2] if c.strip()]
    return out


def _compose(text: str, which: int, items: list | None) -> str:
    """The text of サイト.toml with the menu `which`; None removes it."""
    eol = "\r\n" if "\r\n" in text else "\n"
    lines = text.splitlines(keepends=True)
    last = lines[-1] if lines and not lines[-1].endswith(("\n", "\r")) else ""
    if last:                            # the file ends without the end of a line
        lines[-1] += eol
    old = _tables(lines, text, which)
    new: dict = {}                      # the first line of an old table -> its new lines
    added: list = []                    # the lines of the tables that are new
    if items is not None:
        want = [(None, [(x["label"], x["link"]) for x in items if not x["sub"]])]
        for x in items:
            if x["sub"]:
                want[-1][1].append((x["label"], x["link"]))
            else:
                want.append((x["label"], []))
        want = [w for w in want if w[1] or w[0] is None]
        labels = {w[0] for w in want}
        for label, entries in want:
            t = next((t for t in old if not t.used and t.label == label), None)
            if t is None and label is not None:     # the parent has a new name
                t = next((t for t in old if not t.used and t.label is not None and t.label not in labels
                          and {i[:2] for i in t.items} & set(entries)), None)
            name = _TABLE[which] + (f".{label}" if label is not None else "")
            if t:
                t.used = True
                header = lines[t.start] if t.label == label else f"[{name}]{eol}"
                new[t.start] = _table_lines(t, header, entries, eol)
            else:
                added.append(_table_lines(None, f"[{name}]{eol}", entries, eol))
    after = max((t.end for t in old if t.used), default=None)
    out: list = []

    def add(part):
        for block in part:
            if out and out[-1].strip():
                out.append(eol)
            out.extend(block)

    starts = {t.start: t for t in old}
    i = 0
    while i < len(lines):
        t = starts.get(i)
        if t is None:
            # two empty lines meet where a table is gone
            if not (not lines[i].strip() and i and any(t.end == i and not t.used for t in old)
                    and (not out or not out[-1].strip())):
                out.append(lines[i])
            i += 1
        else:
            out += new.get(i, [])
            i = t.end
        if i == after:
            add(added)
            added = []
    add(added)
    if last and out and out[-1] == last + eol:
        out[-1] = last
    return "".join(out)


def _others(text: str) -> tuple:
    """What サイト.toml says besides the menus, to be sure that a change of a menu keeps it."""
    raw = _site._mini_toml(text)
    return [(k, v) for k, v in raw.items() if not (isinstance(v, dict) and _kind(k))]


def _write(folder: str, which: int, items: list | None):
    f = ops._site_folder(folder)
    path, text = _read_text(f)
    try:
        new = _compose(text, which, items)
        kept = _others(text) == _others(new)
    except ValueError as e:
        raise SiteError(f"{os.path.basename(path)}: {e}")
    if new == text:
        return
    if not kept:
        raise SiteError(f"{os.path.basename(path)}: the menu cannot be written without changing another setting")
    with open(path, "wb") as fh:
        fh.write(new.encode("utf-8"))
    got = read_menu(f, which)
    if items is not None and [(x["label"], x["link"], x["sub"]) for x in got["items"]] != \
            [(x["label"], x["link"], x["sub"]) for x in items]:
        with open(path, "wb") as fh:
            fh.write(text.encode("utf-8"))
        raise SiteError(f"{os.path.basename(path)}: the menu cannot be written with these labels")


def write_menu(folder: str, items: list, which: int = FIRST) -> dict:
    """Writes a menu into サイト.toml and returns it as `read_menu` does. The second menu has one
    level only. An empty list is a menu without items; `delete_menu` goes back to the default."""
    items = [{"label": clean(x.get("label")), "link": clean_link(x.get("link")), "sub": bool(x.get("sub"))} for x in items]
    if which == SECOND and any(x["sub"] for x in items):
        raise SiteError("the second menu has one level only")
    for i, what in problems(items):
        name = items[i]["label"] or items[i]["link"] or str(i + 1)
        raise SiteError({"label": f"an item of the menu has no label: {name}", "link": f"an item of the menu has no link: {name}",
                         "twice": f"two items of the menu have the same label: {name}",
                         "parent": f"the first item cannot be under another one: {name}"}[what])
    _write(folder, which, items)
    return read_menu(folder, which)


def delete_menu(folder: str, which: int = FIRST) -> dict:
    """Removes a menu from サイト.toml. The first menu is then made from the pages again."""
    _write(folder, which, None)
    return read_menu(folder, which)


# ---------------------------------------------------------------- the command line


def add_commands(cmd):
    p = cmd("menu", "show the menu of the site, and which items lead to a page that is not there")
    p.add_argument("--second", action="store_true", help="the second menu ([メニュー2])")


def run(a, emit):
    if a.cmd != "menu":
        return None
    r = read_menu(a.folder, SECOND if a.second else FIRST)
    lines = ["(made from the pages: サイト.toml has no menu)"] if r["default"] and r["items"] else []
    lines += [f"{'  ' if x['sub'] else ''}{x['label']}: {x['link']}" + (" (not on the site)" if x["missing"] else "")
              for x in r["items"]]
    emit(r, getattr(a, "json", False), "\n".join(lines) or "(no menu)")
    return 0
