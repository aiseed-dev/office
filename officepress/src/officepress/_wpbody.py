"""Turns the body of a WordPress post (the `content:encoded` of a WXR file) into Markdown.

WordPress shows a body through three filters in this order: `do_blocks`, `wpautop`,
`do_shortcode` (src/wp-includes/default-filters.php). A body that has block comments is not
passed through `wpautop` (do_blocks removes the filter). This module follows the same order and
keeps what it cannot turn into Markdown as HTML, which Markdown allows, so nothing is lost.

`wpautop` below follows the steps of `wpautop` in src/wp-includes/formatting.php (behaviour
only; WordPress is GPL and this program is not a copy of its code).
"""

from __future__ import annotations

import html as _html
import json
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


def _plain_img(attrs: str):
    """`![alt](src)` for an `<img>` that has only `src` and `alt`; None if it has more."""
    found = re.findall(r'\s+([a-zA-Z-]+)\s*=\s*(?:"([^"]*)"|\'([^\']*)\')', attrs)
    rest = re.sub(r'\s+([a-zA-Z-]+)\s*=\s*(?:"[^"]*"|\'[^\']*\')', "", attrs).strip(" /")
    d = {k.lower(): (a or b) for k, a, b in found}
    src = d.get("src", "")
    if rest or set(d) - {"src", "alt"} or not src or re.search(r"[\s()<>]", src):
        return None
    alt = re.sub(r"[\[\]]", "", _html.unescape(d.get("alt", "")))
    return f"![{alt}]({src})"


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
        elif name == "img" and not closing and (im := _plain_img(attrs)) is not None:
            out.append(im)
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


# ---------------------------------------------------------------- context


@dataclass
class Context:
    """What the conversion of one body may ask the importer: the notes for the report, the
    attachments of the export (for `[gallery ids=...]`) and the rewriting of addresses."""
    post_id: str = ""
    notes: list = field(default_factory=list)          # [(kind, text)]
    attachments: dict = field(default_factory=dict)    # id -> {"url", "title", "parent"}
    link: object = None                                # address -> address of the imported file (or None)
    asset: object = None                               # address of a picture or file -> its copy (or None)

    def note(self, kind: str, text: str):
        if (kind, text) not in self.notes:
            self.notes.append((kind, text))

    def children_ids(self) -> list:
        return [i for i, a in self.attachments.items() if a.get("parent") == self.post_id]


# ---------------------------------------------------------------- shortcodes

_KNOWN_SHORTCODES = ("caption", "wp_caption", "gallery", "embed", "audio", "video", "playlist")
_SC_ATTS = re.compile(r'([\w-]+)\s*=\s*"([^"]*)"(?:\s|$)|([\w-]+)\s*=\s*\'([^\']*)\'(?:\s|$)|([\w-]+)\s*=\s*([^\s\'"]+)(?:\s|$)'
                      r'|"([^"]*)"(?:\s|$)|\'([^\']*)\'(?:\s|$)|(\S+)(?:\s|$)')


def parse_atts(text: str) -> dict:
    """`shortcode_parse_atts`: `name="value"`, `name='value'`, `name=value`, and values without a
    name (kept under the numbers 0, 1 ...)."""
    atts: dict = {}
    text = re.sub("[\u00a0\u200b]+", " ", text)

    def dec(v):
        return re.sub(r"\\(.)", r"\1", v, flags=re.S) if "\\" in v else v
    n = 0
    for m in _SC_ATTS.finditer(text):
        g = m.groups()
        if g[0]:
            atts[g[0].lower()] = dec(g[1])
        elif g[2]:
            atts[g[2].lower()] = dec(g[3])
        elif g[4]:
            atts[g[4].lower()] = dec(g[5])
        else:
            v = g[6] if g[6] else g[7] if g[7] else g[8]
            if v is not None and v != "":
                atts[n] = dec(v)
                n += 1
    for k, v in list(atts.items()):
        if isinstance(v, str) and "<" in v and not re.fullmatch(r"[^<]*(?:<[^>]*>[^<]*)*", v):
            atts[k] = ""
    return atts


def shortcode_regex(names) -> re.Pattern:
    """`get_shortcode_regex`: groups are 1 the escape `[`, 2 the name, 3 the attributes, 4 `/` of a
    self-closing tag, 5 the content, 6 the escape `]`."""
    t = "|".join(re.escape(n) for n in names)
    return re.compile(r"\[(\[?)(" + t + r")(?![\w-])([^\]/]*(?:/(?!\])[^\]/]*)*?)(?:(/)\]|\](?:([^\[]*(?:\[(?!/\2\])[^\[]*)*)\[/\2\])?)(\]?)")


def _attr(v) -> str:
    return _html.escape(str(v), quote=True)


def _cls(v: str) -> str:
    return re.sub(r"[^A-Za-z0-9_-]", "", v)


def _caption(atts, content, ctx) -> str:
    """`img_caption_shortcode`, the HTML5 form: `<figure>` with a `<figcaption>`."""
    if "caption" not in atts:
        m = re.match(r"((?:<a [^>]+>\s*)?<img [^>]+>(?:\s*</a>)?)(.*)", content, re.I | re.S)
        if m:
            content, atts["caption"] = m.group(1), m.group(2).strip()
    m = re.match(r"\s*(\d+)", str(atts.get("width", "")))
    width = int(m.group(1)) if m else 0
    cap = atts.get("caption", "")
    if width < 1 or not cap:
        return content
    fid = _cls(atts.get("id", ""))
    cid = _cls(atts.get("caption_id", "")) or (("caption-" + fid.replace("_", "-")) if fid else "")
    cls = " ".join(x for x in ("wp-caption", atts.get("align", "alignnone"), atts.get("class", "")) if x).strip()
    return ("<figure " + (f'id="{_attr(fid)}" ' if fid else "") + (f'aria-describedby="{_attr(cid)}" ' if cid else "")
            + f'style="width: {width}px" class="{_attr(cls)}">' + expand_shortcodes(content, ctx)
            + "<figcaption " + (f'id="{_attr(cid)}" ' if cid else "") + f'class="wp-caption-text">{cap}</figcaption></figure>')


def _attachment(ctx, i):
    return (ctx.attachments or {}).get(str(i).strip())


def _gallery(atts, ctx) -> str:
    ids = [i for i in re.split(r"[\s,]+", str(atts.get("ids", atts.get("include", "")))) if i]
    if not ids:
        ids = ctx.children_ids()
    imgs = []
    for i in ids:
        a = _attachment(ctx, i)
        if a is None:
            ctx.note("shortcode", f"[gallery] names the picture {i}, which is not in the export; it was left out")
            continue
        imgs.append(f'<figure><img src="{_attr(a["url"])}" alt="{_attr(a["title"])}"></figure>')
    if not imgs:
        ctx.note("shortcode", "[gallery] has no pictures in the export")
        return ""
    cols = re.sub(r"\D", "", str(atts.get("columns", "3"))) or "3"
    return f'<div class="gallery" data-columns="{cols}">\n' + "\n".join(imgs) + "\n</div>"


def _playlist(atts, ctx) -> str:
    ids = [i for i in re.split(r"[\s,]+", str(atts.get("ids", ""))) if i] or ctx.children_ids()
    items = []
    for i in ids:
        a = _attachment(ctx, i)
        if a is None:
            ctx.note("shortcode", f"[playlist] names the file {i}, which is not in the export; it was left out")
            continue
        items.append(f'<li><a href="{_attr(a["url"])}">{_html.escape(a["title"] or a["url"])}</a></li>')
    return "<ul>\n" + "\n".join(items) + "\n</ul>" if items else ""


def embed_html(url: str, ctx) -> str:
    """A known service becomes an `<iframe>`; any other address becomes a link."""
    u = url.strip()
    yt = re.match(r"https?://(?:www\.|m\.)?(?:youtube\.com/(?:watch\?(?:[^#]*&)?v=|embed/|shorts/)|youtu\.be/)([\w-]{6,})", u)
    vm = re.match(r"https?://(?:www\.)?vimeo\.com/(?:video/)?(\d+)", u)
    if yt:
        src, title = f"https://www.youtube.com/embed/{yt.group(1)}", "YouTube"
    elif vm:
        src, title = f"https://player.vimeo.com/video/{vm.group(1)}", "Vimeo"
    else:
        ctx.note("embed", f"{u}: the service is not known, so it is a link (WordPress would show it as an embed)")
        return f'<a href="{_attr(u)}">{_html.escape(u)}</a>'
    return (f'<iframe src="{src}" title="{title}" width="560" height="315" loading="lazy" '
            f'allowfullscreen></iframe>')


def _media(tag, atts, content) -> str:
    exts = {"audio": ("src", "mp3", "m4a", "ogg", "wav", "wma"), "video": ("src", "mp4", "m4v", "webm", "ogv", "flv")}[tag]
    src = next((atts[k] for k in exts if atts.get(k)), "")
    a = f' src="{_attr(src)}"' if src else ""
    if tag == "video":
        for k in ("width", "height", "poster"):
            if atts.get(k):
                a += f' {k}="{_attr(atts[k])}"'
    for k in ("loop", "autoplay"):
        if atts.get(k) and atts[k] not in ("off", "0", "false"):
            a += f" {k}"
    pre = atts.get("preload")
    if pre in ("none", "metadata", "auto"):
        a += f' preload="{pre}"'
    return f"<{tag} controls{a}>{content or ''}</{tag}>"


def expand_shortcodes(html: str, ctx: Context) -> str:
    """The shortcodes that WordPress knows (caption, gallery, embed, audio, video, playlist)
    become HTML. `[[name]]` becomes the text `[name]`. The shortcodes of plugins stay as text and
    are counted in the notes."""
    if "[" not in html:
        return html

    def one(m):
        if m.group(1) == "[" and m.group(6) == "]":
            return m.group(0)[1:-1]
        tag, atts, content = m.group(2), parse_atts(m.group(3)), m.group(5)
        if tag in ("caption", "wp_caption"):
            return _caption(atts, content or "", ctx)
        if tag == "gallery":
            return _gallery(atts, ctx)
        if tag == "playlist":
            return _playlist(atts, ctx)
        if tag == "embed":
            url = (content or "").strip() or atts.get(0) or atts.get("src", "")
            return embed_html(re.sub(r"<[^>]*>", "", url), ctx) if url else ""
        if tag in ("audio", "video"):
            return _media(tag, atts, content)
        return m.group(0)
    out = shortcode_regex(_KNOWN_SHORTCODES).sub(one, html)
    count: dict = {}
    for m in re.finditer(r"\[(\[?)([A-Za-z_][\w-]*)(?![\w-])[^\]\[]*\]", out):
        if m.group(1) == "[" or m.group(2) in _KNOWN_SHORTCODES:
            continue
        count[m.group(2)] = count.get(m.group(2), 0) + 1
    for name, n in sorted(count.items()):
        ctx.note("shortcode", f"[{name}] ({n}) is probably a shortcode of a plugin; it was left as text")
    return out


_BLOCK_WRAP = re.compile(r"<p>\s*(<(figure|div|audio|video|ul|ol|iframe|table)\b.*</\2>)\s*</p>", re.S)


def _unwrap_blocks(html: str) -> str:
    """A paragraph that only holds a block that a shortcode made is not a paragraph."""
    return _BLOCK_WRAP.sub(lambda m: m.group(1) if m.group(1).count("<" + m.group(2)) == m.group(1).count("</" + m.group(2) + ">") else m.group(0), html)


_URL_LINE = re.compile(r"^[ \t]*(https?://[^\s\"<>]+)[ \t]*$", re.M)


# ---------------------------------------------------------------- blocks

_DELIM = re.compile(r"<!--\s+(/)?wp:([a-z][a-z0-9_-]*(?:/[a-z][a-z0-9_-]*)?)\s+(?:(\{(?:(?!\}\s+/?-->).)*\})\s+)?(/)?-->", re.S)


def has_blocks(text: str) -> bool:
    return bool(re.search(r"<!--\s+wp:[a-z]", text))


@dataclass
class Block:
    name: str                      # "core/paragraph"; "" for the root
    attrs: dict = field(default_factory=dict)
    parts: list = field(default_factory=list)      # text (str) and inner blocks (Block)
    void: bool = False


def parse_blocks(text: str) -> Block:
    """Reads the block delimiters (`<!-- wp:name {json} -->`, `<!-- /wp:name -->` and
    `<!-- wp:name /-->`). A name without a namespace is `core/`. A block that is not closed is
    closed at the end of its parent; a closing delimiter without an opening one is dropped."""
    root = Block("")
    stack = [root]
    pos = 0
    for m in _DELIM.finditer(text):
        if m.start() > pos:
            stack[-1].parts.append(text[pos:m.start()])
        pos = m.end()
        closer, name, js, void = m.group(1), m.group(2), m.group(3), m.group(4)
        if "/" not in name:
            name = "core/" + name
        if closer:
            for i in range(len(stack) - 1, 0, -1):
                if stack[i].name == name:
                    del stack[i:]
                    break
            continue
        try:
            attrs = json.loads(js) if js else {}
            if not isinstance(attrs, dict):
                attrs = {}
        except ValueError:
            attrs = {}
        b = Block(name, attrs, [], bool(void))
        stack[-1].parts.append(b)
        if not void:
            stack.append(b)
    if pos < len(text):
        stack[-1].parts.append(text[pos:])
    return root


def block_html(b: Block) -> str:
    """The HTML of a block with its inner blocks, the delimiters left out."""
    return "".join(p if isinstance(p, str) else block_html(p) for p in b.parts)


def own_html(b: Block) -> str:
    return "".join(p for p in b.parts if isinstance(p, str))


def _plain_attrs(attrs) -> bool:
    """True if an opening tag has no attribute, or only the class names that the editor adds
    (`wp-block-...`): Markdown can keep what such a tag holds."""
    if not attrs or not attrs.strip():
        return True
    m = re.fullmatch(r'\s+class\s*=\s*"([^"]*)"\s*', attrs)
    return bool(m) and all(c.startswith(("wp-block-", "wp-element-")) for c in m.group(1).split())


def _strip_html(h: str) -> str:
    return re.sub(r"\n{3,}", "\n\n", h.strip())


class _Render:
    def __init__(self, ctx: Context):
        self.ctx = ctx
        self.summary = ""
        self.seen_html: list = []

    # -- helpers

    def raw(self, b: Block) -> str:
        return _strip_html(expand_shortcodes(block_html(b), self.ctx))

    def inline(self, html: str) -> str:
        return inline_md(expand_shortcodes(html, self.ctx).strip())

    def children(self, b: Block) -> list:
        return [x for x in (self.block(c) for c in b.parts if isinstance(c, Block)) if x]

    def text_parts(self, text: str) -> list:
        """Text outside any block (and the HTML of a block we only copy): blank lines separate
        paragraphs; a part that starts with a tag is kept as HTML. `wpautop` is not used here."""
        out = []
        for chunk in re.split(r"\n\s*\n", text):
            c = chunk.strip()
            if not c:
                continue
            out.append(_strip_html(expand_shortcodes(c, self.ctx)) if c.startswith("<") else self.inline(c))
        return out

    # -- the blocks

    def block(self, b: Block) -> str:
        name = b.name
        h = getattr(self, "b_" + name.replace("core/", "").replace("-", "_"), None) if name.startswith("core/") else None
        if h is not None:
            r = h(b)
            if r is not None:
                return r
        html = block_html(b).strip()
        if not html:
            self.ctx.note("block", f"{name} has no saved HTML (a dynamic block); it was left out")
            return ""
        self.ctx.note("block", f"{name} has no Markdown form; its HTML was kept")
        return self.raw(b)

    def b_paragraph(self, b):
        m = re.fullmatch(r"\s*<p(\s[^>]*)?>(.*)</p>\s*", own_html(b), re.S)
        if not m or not _plain_attrs(m.group(1)):
            return None
        inner = expand_shortcodes(m.group(2), self.ctx).strip()
        if re.match(r"<(figure|div|audio|video|ul|ol|iframe)\b", inner):
            return _strip_html(inner)
        return inline_md(inner)

    def b_heading(self, b):
        m = re.fullmatch(r"\s*<h([1-6])(\s[^>]*)?>(.*)</h\1>\s*", own_html(b), re.S)
        if not m or not _plain_attrs(m.group(2)):
            return None
        level = b.attrs.get("level", int(m.group(1)))
        level = level if isinstance(level, int) and 1 <= level <= 6 else int(m.group(1))
        text = " ".join(inline_md(m.group(3)).replace("\\\n", " ").split())
        return "#" * level + " " + text

    def _list_items(self, b: Block, indent: str, ordered: bool, start: int) -> list:
        """The lines of a list; old lists keep their items in the HTML, new ones in `list-item` blocks."""
        kids = [c for c in b.parts if isinstance(c, Block) and c.name == "core/list-item"]
        items = []                 # (inline html, [nested list Block])
        if kids:
            for k in kids:
                txt = re.sub(r"^\s*<li[^>]*>", "", own_html(k)).strip()
                txt = re.sub(r"</li>\s*$", "", txt).strip()
                items.append((txt, [c for c in k.parts if isinstance(c, Block) and c.name == "core/list"]))
        else:
            html = own_html(b)
            if re.search(r"<li[^>]*>(?:(?!</li>).)*<(?:ul|ol)\b", html, re.S):
                return None
            for m in re.finditer(r"<li[^>]*>(.*?)</li>", html, re.S):
                items.append((m.group(1).strip(), []))
        lines, n = [], start
        for txt, nested in items:
            mark = f"{n}." if ordered else "-"
            n += 1
            body = self.inline(txt).replace("\\\n", "\\\n" + indent + " " * (len(mark) + 1))
            lines.append(f"{indent}{mark} {body}")
            for nb in nested:
                sub = self._list_items(nb, indent + " " * (len(mark) + 1), bool(nb.attrs.get("ordered")),
                                       int(nb.attrs.get("start", 1)) if str(nb.attrs.get("start", 1)).lstrip("-").isdigit() else 1)
                if sub is None:
                    return None
                lines += sub
        return lines

    def b_list(self, b):
        if b.attrs.get("reversed"):
            return None
        start = b.attrs.get("start", 1)
        start = start if isinstance(start, int) else 1
        lines = self._list_items(b, "", bool(b.attrs.get("ordered")), start)
        return "\n".join(lines) if lines else None

    def b_list_item(self, b):
        return None

    def b_quote(self, b):
        kids = self.children(b)
        html = own_html(b)
        cite = re.search(r"<cite[^>]*>(.*?)</cite>", html, re.S)
        if not kids:
            kids = [self.inline(m.group(1)) for m in re.finditer(r"<p[^>]*>(.*?)</p>", html, re.S)]
            if not kids:
                return None
        text = "\n\n".join(kids)
        if cite and cite.group(1).strip():
            text += "\n\n— " + self.inline(cite.group(1))
        return "\n".join(("> " + ln) if ln else ">" for ln in text.split("\n"))

    @staticmethod
    def _fence(text: str) -> str:
        mark = "```"
        while mark in text:
            mark += "`"
        return f"{mark}\n{text}\n{mark}"

    def b_code(self, b):
        m = re.search(r"<code[^>]*>(.*)</code>", own_html(b), re.S)
        if not m:
            return None
        return self._fence(_html.unescape(m.group(1)).strip("\n"))

    def b_preformatted(self, b):
        m = re.search(r"<pre[^>]*>(.*)</pre>", own_html(b), re.S)
        if not m:
            return None
        t = re.sub(r"<br\s*/?>", "\n", m.group(1))
        return self._fence(_html.unescape(re.sub(r"<[^>]*>", "", t)).strip("\n"))

    def b_separator(self, b):
        return "---"

    def b_spacer(self, b):
        return None

    def b_more(self, b):
        if not self.summary:
            self.summary = plain_text(" ".join(self.seen_html))
        return ""

    def b_nextpage(self, b):
        self.ctx.note("nextpage", "a page break block was removed and the pages were joined into one")
        return ""

    def b_html(self, b):
        return _strip_html(own_html(b))

    def b_shortcode(self, b):
        t = _strip_html(own_html(b))
        out = expand_shortcodes(t, self.ctx)
        return out if out != t or out.startswith("<") else self.inline(out)

    def b_image(self, b):
        html = own_html(b)
        fig = re.fullmatch(r"\s*<figure([^>]*)>(.*)</figure>\s*", html, re.S)
        if not fig:
            return None
        inner = fig.group(2)
        img = re.search(r"<img\b([^>]*)/?>", inner, re.S)
        if not img or "<figcaption" in inner or re.search(r"<a\b", inner):
            return None
        extra = {k: v for k, v in b.attrs.items() if k not in ("id", "sizeSlug", "linkDestination")}
        if extra or "style=" in fig.group(1):
            return None
        src = re.search(r'\bsrc="([^"]*)"', img.group(1))
        alt = re.search(r'\balt="([^"]*)"', img.group(1))
        if not src or " " in src.group(1) or "(" in src.group(1) or ")" in src.group(1):
            return None
        a = re.sub(r"[\[\]]", "", _html.unescape(alt.group(1) if alt else ""))
        return f"![{a}]({src.group(1)})"

    def b_table(self, b):
        html = own_html(b)
        if re.search(r"colspan|rowspan|<tfoot|<figcaption|align|style=", html):
            return None
        rows = []
        head = re.search(r"<thead[^>]*>(.*?)</thead>", html, re.S)
        for m in re.finditer(r"<tr[^>]*>(.*?)</tr>", html, re.S):
            cells = re.findall(r"<t[hd][^>]*>(.*?)</t[hd]>", m.group(1), re.S)
            rows.append([" ".join(self.inline(re.sub(r"<br\s*/?>", "<br>", c)).replace("\\\n", " ").replace("|", "\\|").split())
                         for c in cells])
        if not rows or len({len(r) for r in rows}) != 1:
            return None
        hdr = rows[0]
        if not head:
            self.ctx.note("table", "a table without a header row: its first row became the header row")
        sep = ["---"] * len(hdr)
        return "\n".join("| " + " | ".join(r) + " |" for r in ([hdr, sep] + rows[1:]))

    def _div(self, cls: str, b: Block, extra: str = "") -> str:
        """A container block: its own wrapper `<div>` tags are replaced by one with the mark class
        (no class when `cls` is empty);
        what is inside is written as Markdown (a blank line after the tag makes it Markdown again)."""
        opens = 0
        parts = []
        for p in b.parts:
            if isinstance(p, str):
                n = len(re.findall(r"<div\b[^>]*\bwp-block-[\w-]*[^>]*>", p))
                opens += n
                p = re.sub(r"<div\b[^>]*\bwp-block-[\w-]*[^>]*>", "", p)
            parts.append(p)
        for i in range(len(parts) - 1, -1, -1):
            while opens and isinstance(parts[i], str) and "</div>" in parts[i]:
                k = parts[i].rfind("</div>")
                parts[i] = parts[i][:k] + parts[i][k + 6:]
                opens -= 1
        inner = []
        for p in parts:
            if isinstance(p, str):
                inner += self.text_parts(p)
            else:
                x = self.block(p)
                if x:
                    inner.append(x)
        body = "\n\n".join(inner)
        attr = f' class="{cls}"' if cls else ""
        return f'<div{attr}{extra}>\n\n{body}\n\n</div>' if body else f'<div{attr}{extra}></div>'

    def b_freeform(self, b):
        return "\n\n".join(self.text_parts(own_html(b)))

    def b_group(self, b):
        return self._div("group", b)

    def b_columns(self, b):
        # The same marks as the HTML editor of aiseed office: `columns columns-<n>`, and one
        # plain <div> per column (DESIGN: columns and galleries as HTML blocks).
        n = sum(1 for c in b.parts if isinstance(c, Block) and c.name == "core/column")
        return self._div(f"columns columns-{n}" if n else "columns", b)

    def b_column(self, b):
        return self._div("", b)

    def b_gallery(self, b):
        html = block_html(b)
        figs = re.findall(r"<figure[^>]*>\s*(?:<a[^>]*>\s*)?(<img\b[^>]*>)", html, re.S)
        if not figs:
            return None
        imgs = []
        for tag in figs:
            src = re.search(r'\bsrc="([^"]*)"', tag)
            alt = re.search(r'\balt="([^"]*)"', tag)
            if src:
                imgs.append(f'<figure><img src="{src.group(1)}" alt="{alt.group(1) if alt else ""}"></figure>')
        cols = b.attrs.get("columns")
        return '<div class="gallery"' + (f' data-columns="{int(cols)}"' if isinstance(cols, int) else "") + ">\n" + "\n".join(imgs) + "\n</div>"

    def b_embed(self, b):
        url = str(b.attrs.get("url", "")).strip()
        if not url:
            m = re.search(r"https?://[^\s<\"]+", block_html(b))
            url = m.group(0) if m else ""
        return embed_html(url, self.ctx) if url else None


def convert_blocks(text: str, ctx: Context) -> tuple:
    """(Markdown, summary) of a body that has block delimiters. The top-level blocks are written
    one after the other, separated by a blank line."""
    root = parse_blocks(text)
    r = _Render(ctx)
    out = []
    for p in root.parts:
        if isinstance(p, str):
            out += r.text_parts(p)
            if p.strip():
                r.seen_html.append(p)
            continue
        md = r.block(p)
        if md:
            out.append(md)
        r.seen_html.append(block_html(p))
    return "\n\n".join(out) + ("\n" if out else ""), r.summary


# ---------------------------------------------------------------- the body


@dataclass
class Body:
    md: str = ""
    summary: str = ""          # the part before <!--more--> (plain text)
    notes: list = field(default_factory=list)   # [(kind, text)] for the report


def split_more(content: str) -> tuple:
    """`get_extended`: the part before and after `<!--more-->` (the whole text and None if absent)."""
    m = re.search(r"<!--more(.*?)?-->", content)
    if not m:
        return content, None
    main, ext = content.split(m.group(0), 1)
    return main.strip(), ext.strip()


_ATTR_URL = re.compile(r'\b(href|src|poster)\s*=\s*(["\'])(.*?)\2', re.S)


def rewrite_addresses(text: str, ctx: Context) -> str:
    """The addresses in `href`, `src` and `poster` that point into the old site become the paths of
    the imported files (`ctx.link`) or of the copied pictures (`ctx.asset`)."""
    if ctx.link is None and ctx.asset is None:
        return text

    def one(m):
        url = _html.unescape(m.group(3))
        new = (ctx.link(url) if ctx.link else None) or (ctx.asset(url) if ctx.asset else None)
        return f"{m.group(1)}={m.group(2)}{_html.escape(new, quote=False) if new else m.group(3)}{m.group(2)}"
    return _ATTR_URL.sub(one, text)


def convert(content: str, ctx: Context | None = None) -> Body:
    """The body of a post as Markdown, in the order of the `the_content` filters: blocks, then
    `wpautop` (only if the body has no block), then the shortcodes."""
    ctx = ctx or Context()
    b = Body()
    text = content.replace("\r\n", "\n").replace("\r", "\n")
    text = rewrite_addresses(text, ctx)
    if has_blocks(text):
        b.md, b.summary = convert_blocks(text, ctx)
    else:
        if "<!--nextpage-->" in text:
            text = re.sub(r"\s*<!--nextpage-->\s*", "\n\n", text)
            ctx.note("nextpage", "<!--nextpage--> was removed and the pages were joined into one")
        main, ext = split_more(text)
        if ext is not None:
            b.summary = plain_text(main)
            text = main + "\n\n" + ext
        for m in _URL_LINE.finditer(text):
            ctx.note("embed", f"{m.group(1)}: a line with only an address is a link (WordPress shows it as an embed)")
        text = _URL_LINE.sub(lambda m: f'<a href="{_html.escape(m.group(1))}">{_html.escape(m.group(1))}</a>', text)
        b.md = autop_to_md(_unwrap_blocks(expand_shortcodes(wpautop(text), ctx)))
    b.md = rewrite_addresses(b.md, ctx)         # the addresses that the shortcodes made (a gallery, a playlist)
    b.notes = list(ctx.notes)
    return b
