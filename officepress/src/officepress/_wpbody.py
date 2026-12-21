"""Turns the body of a WordPress post (the `content:encoded` of a WXR file) into Markdown.

WordPress shows a body through three filters in this order: `do_blocks`, `wpautop`,
`do_shortcode` (src/wp-includes/default-filters.php). A body that has block comments is not
passed through `wpautop` (do_blocks removes the filter). This module follows the same order and
keeps what it cannot turn into Markdown as HTML, which Markdown allows, so nothing is lost.

`wpautop` below follows the steps of `wpautop` in src/wp-includes/formatting.php (behaviour
only; WordPress is GPL and this program is not a copy of its code).
"""

from __future__ import annotations

import re
from dataclasses import dataclass, field

_ALL_BLOCKS = (r"(?:table|thead|tfoot|caption|col|colgroup|tbody|tr|td|th|div|dl|dd|dt|ul|ol|li|pre|form|map|area|"
               r"blockquote|address|style|p|h[1-6]|hr|fieldset|legend|section|article|aside|hgroup|header|footer|nav|"
               r"figure|figcaption|details|menu|summary)")
_HTML_SPLIT = re.compile(r"(<!--.*?(?:-->|$)|<!\[CDATA\[.*?(?:\]\]>|$)|<[^>]*>?)", re.S)


def _replace_in_tags(text: str, old: str, new: str) -> str:
    """`wp_replace_in_html_tags`: `old` is replaced inside the tags only (not in the text between)."""
    parts = _HTML_SPLIT.split(text)
    for i in range(1, len(parts), 2):
        parts[i] = parts[i].replace(old, new)
    return "".join(parts)


def wpautop(text: str, br: bool = True) -> str:
    """Blank lines make paragraphs and a single line break makes `<br />`; block elements are
    not wrapped in `<p>`."""
    if text.strip() == "":
        return ""
    text += "\n"
    pre_tags: dict = {}
    if "<pre" in text:
        parts = text.split("</pre>")
        last = parts.pop()
        text, i = "", 0
        for part in parts:
            start = part.find("<pre")
            if start < 0:
                text += part
                continue
            name = f"<pre wp-pre-tag-{i}></pre>"
            pre_tags[name] = part[start:] + "</pre>"
            text += part[:start] + name
            i += 1
        text += last
    text = re.sub(r"<br\s*/?>\s*<br\s*/?>", "\n\n", text)
    text = re.sub(r"(<" + _ALL_BLOCKS + r"[\s/>])", r"\n\n\1", text)
    text = re.sub(r"(</" + _ALL_BLOCKS + r">)", r"\1\n\n", text)
    text = re.sub(r"(<hr\s*?/?>)", r"\1\n\n", text)
    text = text.replace("\r\n", "\n").replace("\r", "\n")
    text = _replace_in_tags(text, "\n", " <!-- wpnl --> ")
    if "<option" in text:
        text = re.sub(r"\s*<option", "<option", text)
        text = re.sub(r"</option>\s*", "</option>", text)
    if "</object>" in text:
        text = re.sub(r"(<object[^>]*>)\s*", r"\1", text)
        text = re.sub(r"\s*</object>", "</object>", text)
        text = re.sub(r"\s*(</?(?:param|embed)[^>]*>)\s*", r"\1", text)
    if "<source" in text or "<track" in text:
        text = re.sub(r"([<\[](?:audio|video)[^>\]]*[>\]])\s*", r"\1", text)
        text = re.sub(r"\s*([<\[]/(?:audio|video)[>\]])", r"\1", text)
        text = re.sub(r"\s*(<(?:source|track)[^>]*>)\s*", r"\1", text)
    if "<figcaption" in text:
        text = re.sub(r"\s*(<figcaption[^>]*>)", r"\1", text)
        text = re.sub(r"</figcaption>\s*", "</figcaption>", text)
    text = re.sub(r"\n\n+", "\n\n", text)
    paragraphs = [p for p in re.split(r"\n\s*\n", text) if p != ""]
    text = "".join("<p>" + p.strip("\n") + "</p>\n" for p in paragraphs)
    text = re.sub(r"<p>\s*</p>", "", text)
    text = re.sub(r"<p>([^<]+)</(div|address|form)>", r"<p>\1</p></\2>", text)
    text = re.sub(r"<p>\s*(</?" + _ALL_BLOCKS + r"[^>]*>)\s*</p>", r"\1", text)
    text = re.sub(r"<p>(<li.+?)</p>", r"\1", text)
    text = re.sub(r"<p><blockquote((?:[^>\"']|\"[^\"]*\"|'[^']*')*)>", r"<blockquote\1><p>", text, flags=re.I)
    text = text.replace("</blockquote></p>", "</p></blockquote>")
    text = re.sub(r"<p>\s*(</?" + _ALL_BLOCKS + r"[^>]*>)", r"\1", text)
    text = re.sub(r"(</?" + _ALL_BLOCKS + r"[^>]*>)\s*</p>", r"\1", text)
    if br:
        text = re.sub(r"<(script|style|svg|math).*?</\1>", lambda m: m.group(0).replace("\n", "<WPPreserveNewline />"),
                      text, flags=re.S)
        text = text.replace("<br>", "<br />").replace("<br/>", "<br />")
        text = re.sub(r"(?<!<br />)\s*\n", "<br />\n", text)
        text = text.replace("<WPPreserveNewline />", "\n")
    text = re.sub(r"(</?" + _ALL_BLOCKS + r"[^>]*>)\s*<br />", r"\1", text)
    text = re.sub(r"<br />(\s*</?(?:p|li|div|dl|dd|dt|th|pre|td|ul|ol)[^>]*>)", r"\1", text)
    text = re.sub(r"\n</p>$", "</p>", text)
    for name, value in pre_tags.items():
        text = text.replace(name, value)
    if "<!-- wpnl -->" in text:
        text = text.replace(" <!-- wpnl --> ", "\n").replace("<!-- wpnl -->", "\n")
    return text


# ---------------------------------------------------------------- Markdown text


_TAG = re.compile(r"(<!--.*?-->|<[A-Za-z/][^>]*>)", re.S)


def _escape(text: str) -> str:
    """Escapes the characters of plain text that Markdown would read as marks."""
    text = text.replace("\\", "\\\\").replace("*", "\\*").replace("`", "\\`")
    text = re.sub(r"(?<![A-Za-z0-9])_|_(?![A-Za-z0-9])", r"\\_", text)
    return text


def _escape_line_start(line: str) -> str:
    """A line that starts like a heading, a quote or a list is escaped at its first character."""
    m = re.match(r"^(\s*)(#{1,6}(?=\s)|>|[-+](?=\s)|\d+(?=[.)]\s)|={3,}$|-{3,}$)", line)
    if not m:
        return line
    return line[:m.end(1)] + "\\" + line[m.end(1):]


def inline_md(html: str) -> str:
    """Inline HTML to Markdown: strong, em, code, plain links and `<br>`. Any other tag is kept
    as HTML (Markdown allows it), and so is a link that has more than an `href`."""
    out, links = [], []
    in_code = after_br = False
    for i, piece in enumerate(_TAG.split(html)):
        if i % 2 == 0:
            if after_br and piece.startswith("\n"):
                piece = piece[1:]               # the line break of `<br />\n` is written once
            after_br = False
            out.append(piece if in_code else _escape(piece))
            continue
        m = re.match(r"<(/?)([A-Za-z][A-Za-z0-9]*)([^>]*?)/?>$", piece, re.S)
        if not m or piece.startswith("<!--"):
            out.append(piece)
            continue
        closing, name, attrs = m.group(1) == "/", m.group(2).lower(), m.group(3)
        if name in ("strong", "b"):
            out.append("**")
        elif name in ("em", "i"):
            out.append("*")
        elif name == "code":
            in_code = not closing
            out.append("`")
        elif name == "br" and not closing:
            out.append("\\\n")
            after_br = True
        elif name == "a" and not closing:
            h = re.fullmatch(r'\s+href\s*=\s*"([^"\s()<>]*)"\s*', attrs) or re.fullmatch(r"\s+href\s*=\s*'([^'\s()<>]*)'\s*", attrs)
            if h:
                links.append(h.group(1))
                out.append("[")
            else:
                links.append(None)
                out.append(piece)
        elif name == "a":
            href = links.pop() if links else None
            out.append(f"]({href})" if href is not None else piece)
        else:
            out.append(piece)
    s = "".join(out)
    s = re.sub(r"\\\n[ \t]*(?=\n)", "\\\n", s)
    s = re.sub(r"\*\*\*\*|(?<!\\)\*\*\s*\*\*", "", s)       # an empty bold left by `<strong></strong>`
    return "\n".join(_escape_line_start(ln) for ln in s.split("\n"))


_P_UNIT = re.compile(r"^<p>(.*?)</p>[ \t]*$", re.S | re.M)


def autop_to_md(html: str) -> str:
    """The HTML that `wpautop` makes, as Markdown: a `<p>` becomes a paragraph (a `<br />` inside
    it becomes a backslash at the end of the line) and every other element stays HTML."""
    chunks, pos = [], 0
    for m in _P_UNIT.finditer(html):
        rest = html[pos:m.start()].strip()
        if rest:
            chunks.append(rest)
        chunks.append(inline_md(m.group(1).strip("\n")))
        pos = m.end()
    rest = html[pos:].strip()
    if rest:
        chunks.append(rest)
    return "\n\n".join(c for c in chunks if c.strip()) + ("\n" if chunks else "")


def plain_text(html: str) -> str:
    """The words of an HTML fragment on one line (for `summary`)."""
    import html as _h
    return " ".join(_h.unescape(re.sub(r"<[^>]*>", " ", html)).split())


# ---------------------------------------------------------------- the body


@dataclass
class Body:
    md: str = ""
    summary: str = ""          # the part before <!--more--> (plain text)
    notes: list = field(default_factory=list)   # [(kind, text)] for the report


def split_more(content: str) -> tuple:
    """`get_extended`: the part before and after `<!--more-->` ("" and the whole text if absent)."""
    m = re.search(r"<!--more(.*?)?-->", content)
    if not m:
        return content, None
    main, ext = content.split(m.group(0), 1)
    return main.strip(), ext.strip()


def convert(content: str, ctx=None) -> Body:
    """The body of a post as Markdown. `ctx` is None or an object with the methods that the
    later steps use (links to other posts, pictures)."""
    b = Body()
    text = content.replace("\r\n", "\n").replace("\r", "\n")
    if "<!--nextpage-->" in text:
        text = re.sub(r"\s*<!--nextpage-->\s*", "\n\n", text)
        b.notes.append(("nextpage", "<!--nextpage--> was removed and the pages were joined into one"))
    main, ext = split_more(text)
    if ext is not None:
        b.summary = plain_text(main)
        text = main + "\n\n" + ext
    b.md = autop_to_md(wpautop(text))
    return b
