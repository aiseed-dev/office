"""What a page in AsciiDoc has that the engine's HTML leaves out: the role of a block, videos and
sounds, and diagrams. The engine is given a copy of the page in which these are pass-through blocks
(`++++`) with the HTML that Asciidoctor writes for them. The page itself is not changed.

    [.note-box]            <div class="note-box">
    --                     ...
    text                   </div>
    --

    video::video/a.mp4[]   <div class="videoblock"><video src="video/a.mp4" controls>
    [mermaid] or ```mermaid   <pre class="mermaid">, for a script of the design that draws it"""

from __future__ import annotations

import html as _html
import re

_VERBATIM = re.compile(r"^(-{4,}|\.{4,}|\+{4,}|/{4,}|~{4,}|`{3,})(\w*)\s*$")
_HOLDER = re.compile(r"^(--|={4,}|\*{4,}|_{4,})\s*$")
_TABLE = re.compile(r"^([|,:!]={3,})\s*$")
_ATTRS = re.compile(r"^\[([^\[\]]*)\]\s*$")
_TITLE = re.compile(r"^\.(?![.\s])(.+)$")
_MEDIA = re.compile(r"^(video|audio)::([^\[\s][^\[]*)\[(.*)\]\s*$")
_ROLE = re.compile(r"^\s*([\w-]*)((?:[.#%][\w-]+)+)\s*$")
_NAMED = re.compile(r"""^\s*([\w-]+)\s*=\s*("[^"]*"|'[^']*'|.*?)\s*$""")


def _esc(s: str) -> str:
    return _html.escape(s, quote=True)


def _split(text: str) -> list:
    """The attributes between commas; a comma in quotes does not part them."""
    return re.findall(r"""(?:"[^"]*"|'[^']*'|[^,])+""", text)


def _attributes(text: str) -> tuple:
    """([the values without a name], {name: value})."""
    plain, named = [], {}
    for part in _split(text):
        m = _NAMED.match(part)
        if m:
            value = m.group(2)
            named[m.group(1)] = value[1:-1] if value[:1] in ('"', "'") and value[-1:] == value[:1] else value
        else:
            plain.append(part.strip().strip("\"'"))
    return plain, named


def _roles(text: str) -> tuple:
    """The roles of an attribute line, and the line without them ("" if nothing is left)."""
    roles, kept = [], []
    for i, part in enumerate(_split(text)):
        m = _ROLE.match(part) if i == 0 else None
        named = _NAMED.match(part)
        if m and "." in m.group(2):
            roles += re.findall(r"\.([\w-]+)", m.group(2))
            part = m.group(1) + "".join(re.findall(r"[#%][\w-]+", m.group(2)))
            if part:
                kept.append(part)
        elif named and named.group(1) == "role":
            roles += named.group(2).strip("\"'").split()
        else:
            kept.append(part)
    return roles, ",".join(kept)


def media(kind: str, target: str, text: str, title: str = "") -> str:
    """The HTML of `video::` and `audio::`, as Asciidoctor writes it."""
    plain, a = _attributes(text)
    target = target.strip()
    options = set((a.get("opts", "") + "," + a.get("options", "")).replace(" ", "").split(","))
    size = ""
    if kind == "video":
        given = dict(zip(("poster", "width", "height"), plain))
        a = {**{k: v for k, v in given.items() if v}, **a}
        size = "".join(f' {k}="{_esc(a[k])}"' for k in ("width", "height") if re.fullmatch(r"\d+%?", a.get(k, "")))
    start, end = (a[k] if re.fullmatch(r"[\d.]+", a.get(k, "")) else "" for k in ("start", "end"))
    label = f' title="{_esc(title)}"' if title else ""
    if kind == "video" and a.get("poster") in ("youtube", "vimeo"):
        id = re.sub(r"[^\w-].*$", "", target)
        if a["poster"] == "youtube":
            q = "&amp;".join(["rel=0"] + [f"{k}={int(float(v))}" for k, v in (("start", start), ("end", end)) if v])
            src = f"https://www.youtube-nocookie.com/embed/{id}?{q}"
        else:
            src = f"https://player.vimeo.com/video/{id}" + (f"#t={start}" if start else "")
        inner = f'<iframe{size} src="{src}"{label or " title=" + chr(34) + "video" + chr(34)} loading="lazy" allowfullscreen></iframe>'
    else:
        when = "#t=" + start + ("," + end if end else "") if start or end else ""
        flags = "".join(f" {o}" for o in ("autoplay", "loop", "muted") if o in options)
        flags += "" if "nocontrols" in options else " controls"
        poster = f' poster="{_esc(a["poster"])}"' if a.get("poster") else ""
        inner = (f'<{kind} src="{_esc(target + when)}"{poster}{size}{label.replace(" title", " aria-label")}'
                 f'{flags} preload="metadata"{" playsinline" if kind == "video" else ""}></{kind}>')
    caption = f'\n<div class="title">{_esc(title)}</div>' if title else ""
    return f'<div class="{kind}block">\n{inner}{caption}\n</div>'


def _raw(html: str) -> list:
    return ["++++", *html.split("\n"), "++++", ""]


def for_the_engine(text: str) -> str:
    """The copy of the page for the engine."""
    if not re.search(r"^(\[.*(\.|role=|mermaid).*\]|```+mermaid|(video|audio)::)", text, re.M):
        return text
    lines = text.replace("\r\n", "\n").split("\n")
    out: list = []
    inside = False                # in an open block (`--`) that has a role
    head: list = []               # the title and attribute lines before a block, not written yet
    i, last = 0, ""

    def flush():
        out.extend(head)
        head.clear()

    def roles_of() -> list:
        """Takes the roles out of the lines before the block."""
        found = []
        for n, line in enumerate(head):
            m = _ATTRS.match(line)
            if m:
                roles, rest = _roles(m.group(1))
                if roles:
                    found += roles
                    head[n] = f"[{rest}]" if rest else None
        head[:] = [l for l in head if l is not None]
        return found

    while i < len(lines):
        line = lines[i]
        i += 1
        verbatim, holder, table = _VERBATIM.match(line), _HOLDER.match(line), _TABLE.match(line)
        if inside and line.rstrip() == "--":   # an open block cannot be in another one
            flush()
            out += ["", *_raw("</div>")]
            inside, last = False, ""
            continue
        if _ATTRS.match(line) or _TITLE.match(line):
            head.append(line)
            continue
        in_list = last.strip() == "+"          # a block of a list item: a pass-through block would end the list
        if verbatim or table:
            close = line.rstrip() if not (verbatim and line.startswith("`")) else verbatim.group(1)
            end = next((n for n in range(i, len(lines)) if lines[n].rstrip() == close), None)
            if end is None:                    # not closed: it is text
                flush()
                out.append(line)
                last = line
                continue
            styles = [p.lower() for l in head if (m := _ATTRS.match(l)) for p in _attributes(m.group(1))[0]]
            diagram = verbatim and (verbatim.group(2) == "mermaid" or styles[:1] == ["mermaid"] or styles[:2] == ["source", "mermaid"])
            wrap = roles_of() if not in_list and close[0] != "/" else []
            if diagram and not in_list:
                caption = next((t.group(1) for l in head if (t := _TITLE.match(l))), "")
                html = f'<pre class="{" ".join(["mermaid", *wrap])}">' + _esc("\n".join(lines[i:end])) + "</pre>"
                out += ["", *_raw(html + (f'\n<div class="title">{_esc(caption)}</div>' if caption else ""))]
                head.clear()
            else:
                if wrap:
                    out += ["", *_raw(f'<div class="{" ".join(wrap)}">')]
                flush()
                out += lines[i - 1:end + 1]
                if wrap:
                    out += ["", *_raw("</div>")]
            i, last = end + 1, close
            continue
        if holder:
            close = line.rstrip()
            end = next((n for n in range(i, len(lines)) if lines[n].rstrip() == close), None)
            wrap = roles_of() if not in_list and end is not None else []
            if wrap:
                out += ["", *_raw(f'<div class="{" ".join(wrap)}">')]
            flush()
            if wrap and close == "--":         # the <div> is the block: its content is read on
                inside = True
                last = ""
                continue
            # the engine takes no block in such a block, so nothing in it is changed
            stop = end + 1 if end is not None else i
            out += lines[i - 1:stop]
            if wrap:
                out += ["", *_raw("</div>")]
            i, last = stop, close
            continue
        found = _MEDIA.match(line)
        if found and not in_list:
            wrap = roles_of()
            caption = next((t.group(1) for l in head if (t := _TITLE.match(l))), "")
            html = media(found.group(1), found.group(2), found.group(3), caption)
            out += ["", *_raw(f'<div class="{" ".join(wrap)}">\n{html}\n</div>' if wrap else html)]
            head.clear()
            last = line
            continue
        flush()
        out.append(line)
        last = line
    flush()
    return "\n".join(out)


def role_classes(body: str, text: str) -> str:
    """The engine writes the role of a paragraph as the class `st-<role>`, for the styles of its
    formats. The class that the CSS of a site has, `<role>`, is put beside it."""
    roles = {r for m in re.finditer(r"^\[([^\[\]\n]*)\][ \t]*$", text, re.M) for r in _roles(m.group(1))[0]}
    roles |= {r for m in re.finditer(r"\[((?:\.[\w-]+)+)\](?=[#*_`])", text) for r in m.group(1)[1:].split(".")}
    if not roles:
        return body
    return re.sub(r'(<[a-z][a-z0-9]* class=")st-([\w-]+)"',
                  lambda m: f'{m.group(1)}st-{m.group(2)} {m.group(2)}"' if m.group(2) in roles else m.group(0), body)
