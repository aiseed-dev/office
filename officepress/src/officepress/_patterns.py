"""The patterns of a site: pieces of HTML that a designer makes once and a writer puts into any page
by name, as the synced patterns of WordPress. A figure that is drawn with HTML and CSS, or a video
with its caption, is one.

    パターン/通信の流れ.html        the piece
    【パターン 通信の流れ】         the line in a page (Markdown, AsciiDoc or HTML)

The links of a pattern are written from the top of the site, as in a design."""

from __future__ import annotations

import html as _html
import os
import re

from . import site as _site

FOLDER = "パターン"

_MARK = r"【[ \u3000]*パターン[ \u3000]+([^【】]*?)[ \u3000]*】"
_LINE = re.compile(r"(?P<raw><(pre|script|style|textarea|svg|math)\b.*?</\2\s*>|<!--.*?-->)"
                   r"|<p(?:\s[^>]*)?>\s*(?P<marks>(?:" + _MARK.replace("(", "(?:", 1) + r"(?:\s|<br\s*/?>)*)+)</p\s*>\n?", re.S | re.I)
_ONE = re.compile(_MARK)


def path_of(folder: str, name: str) -> str | None:
    """The file of a pattern, or None if the site has no such pattern."""
    path = _site._inside(os.path.join(folder, FOLDER), f"{name}.html") if name else None
    return path if path and os.path.isfile(path) else None


def names(folder: str) -> list:
    top = os.path.join(folder, FOLDER)
    if not os.path.isdir(top):
        return []
    return [rel[:-5] for rel in _site._walk(top) if rel.endswith(".html")]


def fill(body: str, folder: str, url: str, said) -> str:
    """The HTML of the page at `url` with its patterns. A line that names no pattern of the site stays
    as text, and `said` is called with the words for the writer."""
    if "パターン" not in body:
        return body

    def one(m):
        name = _html.unescape(m.group(1))
        path = path_of(folder, name)
        if path is None:
            said(f"パターン「{name}」がありません({FOLDER}/{name}.html)。文字のまま出します")
            return f"<p>{m.group(0)}</p>\n"
        with open(path, "rb") as f:
            text = f.read().decode("utf-8", "replace").lstrip("\ufeff").replace("\r\n", "\n")
        return _site._root_relative_links(text.strip("\n") + "\n", url)

    return _LINE.sub(lambda m: m.group(0) if m.group("raw") else
                     "".join(one(x) for x in _ONE.finditer(m.group("marks"))), body)
