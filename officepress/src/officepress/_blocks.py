"""The blocks a writer can put into the text of a page: the accordion, the steps, the FAQ and the
balloon of a speaker.

    【FAQ】

    ### 送料はいくらですか

    全国一律 500 円です。

    【/FAQ】

The marks are lines of plain text, so that they are the same in Markdown, AsciiDoc and HTML, and the
editor keeps them as they are. (Square brackets would be escaped in Markdown, and a line of them is
an attribute list in AsciiDoc, which the engine leaves out.) In the accordion, the steps and the FAQ
every heading begins an item. A mark without its partner stays in the page as text and is reported.

The page needs no script: an accordion is the `<details>` of HTML."""

from __future__ import annotations

import html as _html
import re
import unicodedata

ACCORDION, STEPS, FAQ, BALLOON = "アコーディオン", "ステップ", "FAQ", "ふきだし"
NAMES = (ACCORDION, STEPS, FAQ, BALLOON)

_MARK = r"【(/?)[ \u3000]*(アコーディオン|ステップ|(?:FAQ|ＦＡＱ)|ふきだし)([^【】]*)】"
_AT_START = re.compile(r"(?:\s|<br\s*/?>)*" + _MARK + r"(?:\s|<br\s*/?>)*", re.I)
_AT_END = re.compile(r"(?:\s|<br\s*/?>)*" + _MARK + r"(?:\s|<br\s*/?>)*\Z", re.I)
_ANYWHERE = re.compile(_MARK, re.I)
# code stays as it is; the marks are looked for in the paragraphs
_PIECES = re.compile(r"(?P<raw><(pre|script|style|textarea|svg|math)\b.*?</\2\s*>|<!--.*?-->)"
                     r"|<p(?P<attrs>\s[^>]*)?>(?P<text>.*?)</p\s*>", re.S | re.I)
_CODE = re.compile(r"<(pre|code|script|style|textarea)\b.*?</\1\s*>|<!--.*?-->", re.S | re.I)
_TAG = re.compile(r"<!--.*?-->|<(script|style|textarea)\b.*?</\1\s*>|<(/?)([a-zA-Z][\w-]*)\b[^>]*?(/?)>", re.S | re.I)
_VOID = frozenset("area base br col embed hr img input link meta source track wbr".split())
_HEAD = re.compile(r"<h([1-6])\b([^>]*)>(.*?)</h\1\s*>", re.S | re.I)
_ATTR = re.compile(r'([^\s="]+)\s*=\s*"([^"]*)"')
# a balloon in the source of a page (`speakers` and the list of the used pictures)
IN_SOURCE = re.compile(r"【[ \u3000]*ふきだし([^【】\n]*)】")

# `--accent`, `--line` and `--panel` are the colours of the designs that come with aiseed press.
# A rule of the design for `.entry .op-faq` (two names) is stronger than these.
STYLE = """<style>
.op-accordion,.op-steps,.op-faq,.op-balloon{--op-accent:var(--accent,#2271b1);--op-line:var(--line,#d5d9dd);--op-panel:var(--panel,#f4f6f8);margin:1.5rem 0}
.op-accordion details{border:1px solid var(--op-line);margin:0 0 .5rem}
.op-accordion summary{cursor:pointer;padding:.7rem 1rem;font-weight:bold;background:var(--op-panel)}
.op-accordion-body{padding:1rem}
.op-steps{list-style:none;padding:0;counter-reset:op-step}
.op-steps>li{counter-increment:op-step;position:relative;margin:0;padding:0 0 1.6rem 3.4rem}
.op-steps>li::before{content:counter(op-step);position:absolute;left:0;top:0;width:2.2rem;height:2.2rem;border-radius:50%;background:var(--op-accent);color:#fff;font-weight:bold;line-height:2.2rem;text-align:center}
.op-steps>li:not(:last-child)::after{content:"";position:absolute;left:1.1rem;top:2.6rem;bottom:.4rem;border-left:2px solid var(--op-line)}
.op-step-title{font-weight:bold;font-size:1.1em;line-height:1.5;padding:.25rem 0 .5rem}
.op-faq{padding:0}
.op-faq-item{border-bottom:1px solid var(--op-line);padding:1rem 0}
.op-faq-item>dt,.op-faq-item>dd{position:relative;margin:0;padding:0 0 0 2.4rem}
.op-faq-item>dt{font-weight:bold;margin-bottom:.6rem}
.op-faq-item>dt::before,.op-faq-item>dd::before{content:"Q";position:absolute;left:.3rem;top:0;font-weight:bold;color:var(--op-accent)}
.op-faq-item>dd::before{content:"A";color:inherit;opacity:.65}
.op-balloon{display:flex;gap:1.2rem;align-items:flex-start}
.op-balloon-right{flex-direction:row-reverse}
.op-balloon-who{flex:none;width:5rem;text-align:center;font-size:.8rem;line-height:1.4}
.op-balloon-who img{display:block;width:4rem;height:4rem;margin:0 auto .3rem;border-radius:50%;object-fit:cover}
.op-balloon-text{position:relative;max-width:36rem;min-width:0;padding:.8rem 1.1rem;border:1px solid var(--op-line);border-radius:.6rem;background:var(--op-panel)}
.op-balloon-text::before{content:"";position:absolute;top:1.2rem;left:-.45rem;width:.8rem;height:.8rem;background:inherit;border:solid var(--op-line);border-width:0 0 1px 1px;transform:rotate(45deg)}
.op-balloon-right .op-balloon-text::before{left:auto;right:-.45rem;border-width:1px 1px 0 0}
.op-accordion-body>:first-child,.op-step-title+*,.op-faq-item>dd>:first-child,.op-balloon-text>:first-child{margin-top:0}
.op-accordion-body>:last-child,.op-steps>li>:last-child,.op-faq-item>dd>:last-child,.op-balloon-text>:last-child{margin-bottom:0}
</style>
"""


def _name(text: str) -> str:
    return unicodedata.normalize("NFKC", text).upper() if text[0] in "FfＦ" else text


def attributes(text: str) -> dict:
    """`名前="店長" 向き="右"`; the marks a Japanese keyboard gives are read too."""
    return dict(_ATTR.findall(text.translate(str.maketrans("“”＂＝\u3000", '"""= '))))


def _balanced(html: str) -> bool:
    """Every element that begins in `html` ends in it."""
    open_tags = []
    for m in _TAG.finditer(html):
        tag = (m.group(3) or "").lower()
        if not tag or tag in _VOID or m.group(4):
            continue
        if not m.group(2):
            open_tags.append(tag)
        elif not open_tags or open_tags.pop() != tag:
            return False
    return not open_tags


def _tokens(body: str) -> list:
    """The body as ("html", text) and ("mark", text, closes, name, attributes). A mark is at the
    start or at the end of a paragraph (the engine joins the lines that have no empty line between)."""
    out, pos = [], 0

    def mark(m):
        shown = m.group(0).strip()
        shown = re.sub(r"^(?:\s|<br\s*/?>)+|(?:\s|<br\s*/?>)+$", "", shown)
        return ("mark", shown, bool(m.group(1)), _name(m.group(2)), _html.unescape(m.group(3)))

    for p in _PIECES.finditer(body):
        if p.group("raw") or "【" not in p.group("text"):
            continue
        text, first, last = p.group("text"), [], []
        while m := _AT_START.match(text):
            first.append(mark(m))
            text = text[m.end():]
        while m := _AT_END.search(text):
            if not m.group(1):
                break
            last.insert(0, mark(m))
            text = text[:m.start()]
        if not first and not last:
            continue
        out.append(("html", body[pos:p.start()]))
        out += first
        if text.strip():
            out.append(("html", f"<p{p.group('attrs') or ''}>{text}</p>"))
        out += last
        pos = p.end()
        if body[pos:pos + 1] == "\n":
            pos += 1
    out.append(("html", body[pos:]))
    return out


def _items(inner: str) -> tuple:
    """Parts the content of a block at its headings: (what is before, [(attributes, title, text)]).
    Only the highest level of heading that is used parts it, and not inside another element."""
    heads, depth = [], 0
    for m in _TAG.finditer(inner):
        tag = (m.group(3) or "").lower()
        if not tag or tag in _VOID or m.group(4):
            continue
        if m.group(2):
            depth -= 1
            continue
        if depth == 0 and (h := _HEAD.match(inner, m.start())):
            heads.append(h)
        depth += 1
    if not heads:
        return inner, []
    level = min(h.group(1) for h in heads)
    heads = [h for h in heads if h.group(1) == level]
    ends = [h.start() for h in heads[1:]] + [len(inner)]
    return inner[:heads[0].start()], [(h.group(2), h.group(3).strip(), inner[h.end():end].strip("\n") + "\n")
                                      for h, end in zip(heads, ends)]


def _id_of(attrs: str) -> str:
    m = re.search(r"""\bid\s*=\s*("[^"]*"|'[^']*')""", attrs, re.I)
    return f" id={m.group(1)}" if m else ""


def _balloon(inner: str, given: dict, said) -> str:
    for key in given:
        if key not in ("名前", "画像", "向き"):
            said(f"「【{BALLOON}】」の「{key}」は使えません(名前、画像、向き)")
    side = given.get("向き", "左")
    if side not in ("左", "右"):
        said(f"「【{BALLOON}】」の向き「{side}」は使えません(左、右)")
    who = ""
    if given.get("画像"):
        who += f'<img src="{_html.escape(given["画像"])}" alt="" width="64" height="64">'
    if given.get("名前"):
        who += f'<span>{_html.escape(given["名前"])}</span>'
    who = f'<div class="op-balloon-who">{who}</div>\n' if who else ""
    return (f'<div class="op-balloon{" op-balloon-right" if side == "右" else ""}">\n{who}'
            f'<div class="op-balloon-text">\n{inner}</div>\n</div>\n')


def _render(name: str, inner: str, attrs: str, said) -> str:
    inner = inner.strip("\n") + "\n"
    if name == BALLOON:
        return _balloon(inner, attributes(attrs), said)
    before, items = _items(inner)
    if not items:
        said(f"「【{name}】」の中に見出しがありません。見出しが 1 つの項目になります。中の文だけを出します")
        return inner
    if name == ACCORDION:
        return before + '<div class="op-accordion">\n' + "".join(
            f'<details{_id_of(a)}><summary>{title}</summary>\n<div class="op-accordion-body">\n{text}</div></details>\n'
            for a, title, text in items) + "</div>\n"
    if name == STEPS:
        return before + '<ol class="op-steps">\n' + "".join(
            f'<li{_id_of(a)}><div class="op-step-title">{title}</div>\n{text}</li>\n' for a, title, text in items) + "</ol>\n"
    return before + '<dl class="op-faq">\n' + "".join(
        f'<div class="op-faq-item"{_id_of(a)}><dt>{title}</dt>\n<dd>\n{text}</dd></div>\n' for a, title, text in items) + "</dl>\n"


def fill(body: str, said) -> str:
    """The HTML of a page with its blocks. `said` is called with every thing to tell the writer."""
    if not _ANYWHERE.search(body):
        return body
    # each level: the mark that opened it (None for the page), and the HTML so far
    levels: list = [[None, ""]]
    made = False

    def give_up(level):
        """An opening mark without its partner is text again."""
        mark, html = level
        said(f"「{_html.unescape(mark[1])}」を閉じる「【/{mark[3]}】」の行がありません。文字のまま出します")
        levels[-1][1] += f"<p>{mark[1]}</p>\n" + html

    for token in _tokens(body):
        if token[0] == "html":
            levels[-1][1] += token[1]
            continue
        _kind, shown, closes, name, attrs = token
        if not closes:
            levels.append([token, ""])
            continue
        if any(lv[0] and lv[0][3] == name for lv in levels):
            while levels[-1][0][3] != name:
                give_up(levels.pop())
            mark, inner = levels.pop()
            if _balanced(inner):
                levels[-1][1] += _render(name, inner, mark[4], said)
                made = True
                continue
            said(f"「【{name}】」と「【/{name}】」が、箇条書きや引用の中と外に分かれています。文字のまま出します")
            levels[-1][1] += f"<p>{mark[1]}</p>\n{inner}<p>{shown}</p>\n"
            continue
        said(f"「【/{name}】」の前に、始まりの「【{name}】」の行がありません。文字のまま出します")
        levels[-1][1] += f"<p>{shown}</p>\n"
    while len(levels) > 1:
        give_up(levels.pop())
    html = levels[0][1]
    return STYLE + html if made else html


def speakers(sources) -> list:
    """The speakers of the balloons in the pages: (name, picture, side), each once. `sources` gives
    (page, text); the picture is a path under the site folder, or "" if there is none."""
    from ._sitecontent import _resolve

    found: list = []
    for page, text in sources:
        for m in IN_SOURCE.finditer(text):
            a = attributes(m.group(1))
            one = (a.get("名前", ""), _resolve(page, a["画像"]) or "" if a.get("画像") else "", a.get("向き", "左"))
            if (one[0] or one[1]) and one not in found:
                found.append(one)
    return found


# ---------------------------------------------------------------- what the app puts into the text

_FIRST = {
    ACCORDION: (("押すと開く見出し", "開いたときに出す文を書きます。"), ("次の見出し", "見出しと文を足すと、項目が増えます。")),
    STEPS: (("最初にすること", "することの説明を書きます。"), ("次にすること", "見出しと文を足すと、手順が増えます。")),
    FAQ: (("質問を書きます", "答えを書きます。"), ("次の質問", "見出しと文を足すと、質問が増えます。")),
}


def new_block(name: str, who: str = "", picture: str = "", right: bool = False) -> str:
    """A new block as AsciiDoc, which is what the editor takes (it writes the kind of the file)."""
    if name == BALLOON:
        def clean(v):
            return re.sub(r'[\s"“”＂【】]+', " ", v).strip()
        given = "".join(f' {k}="{v}"' for k, v in (("名前", clean(who)), ("画像", picture), ("向き", "右" if right else "")) if v)
        return f"【{BALLOON}{given}】\n\n話す言葉を書きます。\n\n【/{BALLOON}】"
    return f"【{name}】\n\n" + "".join(f"==== {title}\n\n{text}\n\n" for title, text in _FIRST[name]) + f"【/{name}】"
