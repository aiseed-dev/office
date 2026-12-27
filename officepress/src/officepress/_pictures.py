"""The pictures in the body of a page, as a website needs them.

The engine writes HTML for documents on paper. A picture that stands alone gets its size in
millimetres and loses the words written for it, a picture whose size the engine cannot read (an svg,
a picture of another site) gets the size 0, and a picture inside a line, a link or a table stays as
the text `image:path[words]`. `for_the_web` turns all of them into a plain `<img>` with the words
of the source."""

from __future__ import annotations

import html as _html
import os
import posixpath
import re
from urllib.parse import unquote, urlsplit

_CODE_MD = (re.compile(r"^ {0,3}(`{3,}|~{3,}).*?(?:^ {0,3}\1[`~]*[ \t\r]*$|\Z)", re.M | re.S),
            re.compile(r"(`+)(?!`).*?(?<!`)\1(?!`)", re.S))
_CODE_ADOC = re.compile(r"^(-{4,}|\.{4,})[ \t\r]*$.*?(?:^\1[ \t\r]*$|\Z)", re.M | re.S)
_IN_MD = re.compile(r"""!\[((?:[^\[\]\\]|\\.|\[[^\[\]]*\])*)\]\(\s*(<[^>\n]*>|(?:[^()\s]|\([^()\s]*\))+)""")
_IN_ADOC = re.compile(r"image::?([^\[\s:][^\[\n]*)\[((?:[^\]\\\n]|\\.)*)\]")
# in the HTML of the engine: code (left alone), a picture that stands alone, a picture left as text
_IN_HTML = re.compile(
    r"(?P<code><(pre|code|script|style)\b.*?</\2\s*>|<!--.*?-->)"
    r"|(?P<open><p class=\"st-画像の代わりの文字\">)"
    r"|<img src=\"(?P<src>[^\"]*)\" alt=\"\" style=\"width:[\d.]+mm;height:[\d.]+mm\">(?P<instead>\[図: [^\]<]*\])?"
    r"|(?P<tag><[^>]*>)"
    r"|image:(?P<path>[^\s\[\]<>:][^\[\]<>\n]*?)\[(?P<words>[^\]<\n]*)\]", re.S)


def _same(link: str) -> str:
    return unquote(_html.unescape(link)).strip()


def in_source(source: str, kind: str) -> list:
    """The pictures of a Markdown or AsciiDoc page in their order: (link, words)."""
    found = []
    if kind == "md":
        for r in _CODE_MD:
            source = r.sub(" ", source)
        for m in _IN_MD.finditer(source):
            words = re.sub(r"\\(.)", r"\1", re.sub(r"(?<!\\)(\*\*|\*|`)", "", m.group(1)))
            found.append((_same(m.group(2).strip("<>")), " ".join(words.split())))
    elif kind == "adoc":
        for m in _IN_ADOC.finditer(_CODE_ADOC.sub(" ", source)):
            named = re.search(r"""(?:^|,)\s*alt\s*=\s*(?:"([^"]*)"|([^,]*))""", m.group(2))
            if named:
                words = named.group(1) or named.group(2) or ""
            else:
                first = re.match(r"""\s*(?:"([^"]*)"|([^,]*))""", m.group(2))
                words = first.group(1) or first.group(2) or ""
                words = "" if re.match(r"[\w-]+\s*=", words) else words
            found.append((_same(m.group(1)), words.strip()))
    return found


def _size(folder: str, rel: str, link: str) -> str:
    """` width=".." height=".."` for a picture of the site, so that the text does not jump when it is loaded."""
    from ._sitecontent import picture_size

    sp = urlsplit(link)
    path = posixpath.normpath(posixpath.join(posixpath.dirname(rel), sp.path))
    if sp.scheme or sp.netloc or not sp.path or path.startswith(("..", "/")):
        return ""
    try:
        with open(os.path.join(folder, *path.split("/")), "rb") as f:
            w, h = picture_size(f.read(262144))
    except OSError:
        return ""
    return f' width="{w}" height="{h}" style="height:auto"' if w and h else ""


def for_the_web(body: str, source: str, kind: str, folder: str, rel: str) -> str:
    """The body of the page `rel` with its pictures as `<img src alt>`."""
    left = in_source(source, kind)

    def words_of(link):
        for i, (other, words) in enumerate(left):
            if other == link:
                del left[i]
                return words
        return None

    def img(src, words):
        return f'<img src="{src}" alt="{_html.escape(words)}"{_size(folder, rel, _same(src))}>'

    def one(m):
        if m.group("open"):
            return "<p>"
        if m.group("src") is not None:
            return img(m.group("src"), words_of(_same(m.group("src"))) or "")
        if m.group("path") is not None:
            words = words_of(_same(m.group("path")))
            if words is not None:           # else it is text that only looks like a picture
                return img(m.group("path").replace('"', "&quot;"), words)
        return m.group(0)

    return _IN_HTML.sub(one, body)
