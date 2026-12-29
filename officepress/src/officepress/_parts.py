"""Parts of a page that the build makes from the other pages of the site: the breadcrumbs, the table
of contents, the articles before and after, the related articles, and the lines in the head that
search engines and social sites read. `b` is the builder of `site.py`.

Everything is made at the build: a visitor gets a finished file, and no script runs for these."""

from __future__ import annotations

import html as _html
import json
import os
import posixpath
import re
from urllib.parse import quote, unquote, urlsplit

from . import site as _site

_esc = _site._esc
_HEADING = re.compile(r"<h([2-6])\b([^>]*)>(.*?)</h\1\s*>", re.S | re.I)
_ID = re.compile(r"""\bid\s*=\s*(["'])(.*?)\1""", re.S | re.I)
_SHOP_PAGES = ("商品/index.html", "特定商取引法.html")       # those of `_shop`
TOC_LEVELS = 3           # a deeper heading is not in the table of contents
DESCRIPTION_MAX = 160    # characters of the text for social sites
# What social sites take as a picture. They do not show an svg
_SOCIAL_PICTURES = (".png", ".jpg", ".jpeg", ".webp", ".gif")


def plain(html: str) -> str:
    return " ".join(_html.unescape(re.sub(r"<[^>]+>", "", html)).split())


# ---------------------------------------------------------------- addresses


def address(b, url: str) -> str:
    """The full address of a built page, as a visitor sees it. The front page is the address of the
    site. Cloudflare Pages shows `a.html` at `a` and sends a visitor of `a.html` there, so the
    address given to search engines is the one without `.html`."""
    if url == "index.html":
        return b.s.url
    if b.s.target.strip().lower().startswith("cloudflare") and url.endswith(".html"):
        url = url[:-5]
        if url.endswith("/index"):
            url = url[:-5]
    return b.s.url + quote(url, safe="/-_.~")


# ---------------------------------------------------------------- headings


def heading_ids(body: str) -> tuple:
    """Gives every heading (h2 to h6) an `id`, made from its words as GitHub does, so that a link to
    a heading works. An id that is written already stays. Returns the body and the headings as
    (level, id, words)."""
    raw = _site._raw_spans(body)
    used = {m.group(2) for m in _ID.finditer(body)}
    found = []

    def one(m):
        if _site._in(raw, m.start()):
            return m.group(0)
        level, attrs, inner = int(m.group(1)), m.group(2), m.group(3)
        words = plain(inner)
        old = _ID.search(attrs)
        if old:
            found.append((level, _html.unescape(old.group(2)), words))
            return m.group(0)
        base = re.sub(r"[^\w\- ]", "", words.lower()).replace(" ", "-") or "section"
        name, n = base, 0
        while name in used:
            n += 1
            name = f"{base}-{n}"
        used.add(name)
        found.append((level, name, words))
        return f'<h{level}{attrs} id="{_esc(name)}">{inner}</h{level}>'

    return _HEADING.sub(one, body), found


def contents(headings: list, title: str) -> str:
    """The table of contents: nested lists of links to the headings."""
    levels = sorted({h[0] for h in headings})[:TOC_LEVELS]
    items = [(levels.index(level), id, words) for level, id, words in headings if level in levels and words]
    if not items:
        return ""
    out, depth = [], -1
    for want, id, words in items:
        want = min(want, depth + 1)          # a level that was jumped over is not a step
        if want > depth:
            out.append("<ul>\n")
        else:
            out.append("</li>\n" + "</ul>\n</li>\n" * (depth - want))
        depth = want
        out.append(f'<li><a href="#{_esc(id)}">{_esc(words)}</a>')
    out.append("</li>\n" + "</ul>\n</li>\n" * depth + "</ul>\n")
    return f'<nav class="toc" aria-label="{_esc(title)}">\n<p class="toc-title">{_esc(title)}</p>\n{"".join(out)}</nav>\n'


def before_first_heading(body: str, part: str) -> str:
    """Puts the table of contents before the first heading after the title."""
    raw = _site._raw_spans(body)
    m = next((m for m in _HEADING.finditer(body) if not _site._in(raw, m.start())), None)
    return body[:m.start()] + part + body[m.start():] if m and part else body


# ---------------------------------------------------------------- the way to the page


def trail(b, url: str, title: str, page) -> list:
    """The pages from the front page to this one: [(label, url)], this page last. Empty for the
    front page."""
    w = b.words
    if url in (b.at("index.html"), b.at(_site.NOT_FOUND)):
        return []
    out = [(w["home"], b.at("index.html"))]
    section = b.section_of(page) if page is not None else next((x for x in b.sections.values() if x.url == url), None)
    if section:
        # the sections above it, and the page of its own
        above = [x for x in b.sections.values() if (section.path + "/").startswith(x.path + "/") and x.url != url]
        out += [(x.title, x.url) for x in sorted(above, key=lambda x: len(x.path))]
    elif page is not None and page.is_article:
        out += [(c, b._cat_url(c)) for c in page.categories[:1] if c in b.cats]
    elif page is not None:
        from . import _shop
        # a fixed page in a folder is under the page of the folder: 会社.md or 会社/index.md
        urls = {p.url: p for p in b.pages}
        if b.shop and page.rel in b.shop.items and _shop.LIST_URL not in urls:
            return out + [(_shop.LIST_TITLE, _shop.LIST_URL), (title, url)]
        parts = posixpath.dirname(url).split("/") if posixpath.dirname(url) else []
        for n in range(1, len(parts) + 1):
            d = "/".join(parts[:n])
            if d + "/" == b.base:
                continue
            above = urls.get(d + ".html") or urls.get(d + "/index.html")
            if above is not None and above.url != url:
                out.append((above.title, above.url))
    elif url not in (b.at("archive.html"), *_SHOP_PAGES):
        out.append((w["archive"], b.at("archive.html")))
        for terms, url_of in ((b.cats, b._cat_url), (b.tags, b._tag_url)):
            title = next((c for c in terms if url_of(c) == url), title)
    return out + [(title, url)]


def breadcrumbs(b, url: str, steps: list) -> str:
    if len(steps) < 2:
        return ""
    sep = ' <span class="sep" aria-hidden="true">›</span> '
    links = [f'<a href="{_esc(_site._href(url, to))}">{_esc(label)}</a>' for label, to in steps[:-1]]
    return (f'<nav class="breadcrumb" aria-label="{_esc(b.words["breadcrumb"])}">'
            + sep.join(links + [f'<span aria-current="page">{_esc(steps[-1][0])}</span>']) + "</nav>")


# ---------------------------------------------------------------- other articles


def neighbours(b, page) -> str:
    """The links to the article before this one (older) and after it (newer). In a folder with a list
    they are the pages beside it in the list."""
    section = b.section_of(page)
    row = b.in_sections[section.path] if section else b.articles
    if section and section.sort == "order":
        row = row[::-1]                  # the first one comes before the second
    if page not in row:
        return ""
    i, w, out = row.index(page), b.words, []
    if i + 1 < len(row):
        p = row[i + 1]
        out.append(f'<a class="prev" rel="prev" href="{_esc(_site._href(page.url, p.url))}">‹ {_esc(w["prev"])}: {_esc(p.title)}</a>')
    if i > 0:
        p = row[i - 1]
        out.append(f'<a class="next" rel="next" href="{_esc(_site._href(page.url, p.url))}">{_esc(w["next"])}: {_esc(p.title)} ›</a>')
    return f'<nav class="post-nav" aria-label="{_esc(w["around"])}">' + " ".join(out) + "</nav>\n" if out else ""


def related(b, page, count: int) -> str:
    """The articles that share the most tags and categories with this one. A tag counts double: it
    says more than a category. The newer one is first when two are equal."""
    if page not in b.articles:
        return ""
    points = [(2 * len(set(p.tags) & set(page.tags)) + len(set(p.categories) & set(page.categories)), p)
              for p in b.articles if p is not page]
    best = [p for n, p in sorted((x for x in points if x[0]), key=lambda x: -x[0])[:count]]
    if not best:
        return ""
    return (f'<section class="related">\n<h2>{_esc(b.words["related"])}</h2>\n<ul>\n'
            + "".join(f'<li><a href="{_esc(_site._href(page.url, p.url))}">{_esc(p.title)}</a> '
                      f"<span>{b._date(p.date)}</span></li>\n" for p in best) + "</ul>\n</section>\n")


# ---------------------------------------------------------------- pictures


def site_file(b, page_rel: str, link: str) -> str:
    """The path under the site folder that a link of a page points at, or ""."""
    sp = urlsplit(link)
    if sp.scheme or sp.netloc or not sp.path:
        return ""
    path = unquote(sp.path)
    top = posixpath.normpath(path.lstrip("/") or ".")
    path = top if path.startswith("/") else posixpath.normpath(posixpath.join(posixpath.dirname(page_rel), path))
    if not os.path.isfile(os.path.join(b.folder, *path.split("/"))) and os.path.isfile(os.path.join(b.folder, *top.split("/"))):
        path = top           # the import of WordPress writes the featured picture from the top of the site
    elif not os.path.isfile(os.path.join(b.folder, *path.split("/"))) and top in b.static:
        path = top
    return "" if path == "." or path.startswith("..") else path


def featured(b, page, url: str) -> str:
    """The featured picture of a page as an `<img>` for the page at `url`, or ""."""
    link = page.image if page else ""
    if not link or page.members:
        return ""
    if _site._is_external(link):
        src = link
    else:
        path = site_file(b, page.rel, link)
        src = _site._href(url, path) if path else ""
    return f'<img class="featured" src="{_esc(src)}" alt="">' if src else ""


def take_picture(b, page):
    """Publishes the featured picture of a page (nothing else may point at it)."""
    if not page.image or _site._is_external(page.image):
        return
    path = site_file(b, page.rel, page.image)
    src = os.path.join(b.folder, *path.split("/")) if path else ""
    if src and os.path.isfile(src):
        (b.private_copies if page.members else b.copies)[path] = src
    elif path not in b.static:
        b.r.broken_links.append((page.rel, page.image))
        page.image = ""


def social_picture(b, page) -> str:
    """The full address of the picture that social sites show: the featured picture of the page, the
    first picture in it, or the one of the site (`SNSの画像`)."""
    found = []
    if page is not None and not page.members:
        found = [page.image] + [_html.unescape(m.group(2)) for m in
                                re.finditer(r"""<img\b[^>]*?\bsrc\s*=\s*(["'])(.*?)\1""", page.body, re.S | re.I)]
    for link in found:
        if not link or not urlsplit(link).path.lower().endswith(_SOCIAL_PICTURES):
            continue
        if urlsplit(link).scheme in ("http", "https"):
            return link
        path = site_file(b, page.rel, link)
        if path in b.copies or path in b.static or path in dict(page.assets):
            return b.s.url + quote(path, safe="/-_.~")
    return b.s.url + quote(b.social_image, safe="/-_.~") if b.social_image else ""


# ---------------------------------------------------------------- the head of the page

_LOCALES = {"ja": "ja_JP", "en": "en_US"}


def head_tags(b, url: str, title: str, description: str, page, html: str) -> str:
    """The lines for search engines and social sites. They have full addresses, so a site without
    `URL` has none. What the design writes itself is not written again."""
    if not b.s.url or url == b.at(_site.NOT_FOUND):
        return ""
    here, out = address(b, url), []

    def meta(kind, name, value):
        if value:
            out.append(f'<meta {kind}="{name}" content="{_esc(value)}">')

    if not re.search(r"""<link\b[^>]*rel=["']canonical["']""", html, re.I):
        out.append(f'<link rel="canonical" href="{_esc(here)}">')
    same = [(x.s.language, there) for x, there, is_it in b.versions(url) if is_it]
    if len(same) > 1 and not re.search(r"""<link\b[^>]*rel=["']alternate["'][^>]*hreflang=""", html, re.I):
        for code, there in same + ([("x-default", same[0][1])] if b.versions(url)[0][2] else []):
            out.append(f'<link rel="alternate" hreflang="{_esc(code)}" href="{_esc(address(b, there))}">')
    if not re.search(r"""<meta\b[^>]*property=["']og:""", html, re.I):
        text = " ".join(description.split())
        picture = social_picture(b, page)
        article = page is not None and page.is_article
        meta("property", "og:type", "article" if article else "website")
        meta("property", "og:title", title)
        meta("property", "og:description", text if len(text) <= DESCRIPTION_MAX else text[:DESCRIPTION_MAX - 1] + "…")
        meta("property", "og:url", here)
        meta("property", "og:site_name", b.site_title())
        meta("property", "og:locale", _LOCALES.get(b.s.language.strip().lower(), ""))
        meta("property", "og:image", picture)
        if article:
            z = b.s.timezone if re.fullmatch(r"[+-]\d{4}", b.s.timezone) else "+0000"
            meta("property", "article:published_time", f"{page.date:%Y-%m-%dT%H:%M:%S}{z[:3]}:{z[3:]}")
        meta("name", "twitter:card", "summary_large_image" if picture else "summary")
    steps = trail(b, url, title, page)
    if len(steps) > 1:
        data = {"@context": "https://schema.org", "@type": "BreadcrumbList", "itemListElement": [
            {"@type": "ListItem", "position": n, "name": label, "item": address(b, to)} for n, (label, to) in enumerate(steps, 1)]}
        out.append('<script type="application/ld+json">' + json.dumps(data, ensure_ascii=False).replace("<", "\\u003c") + "</script>")
    return "\n".join(out) + "\n"


def sitemap(b):
    """sitemap.xml, and the line in robots.txt that names it. Pages that only send a reader on, pages
    for members and the page for a missing address are not in it."""
    if not b.s.url or not b.s.search_engines:
        return
    out = {old for old, _new in b.r.redirects} | {p.url for p in b.pages if p.members} | {_site.NOT_FOUND} | b.made_not_found
    pages = sorted(u for u in b.files if u.endswith(".html") and u not in out)
    b.files.setdefault("sitemap.xml", (
        '<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n'
        + "".join(f"<url><loc>{_esc(address(b, u))}</loc></url>\n" for u in pages) + "</urlset>\n").encode("utf-8"))
    if urlsplit(b.s.url).path == "/":          # it is read at the top of a host only
        b.files.setdefault("robots.txt", f"User-agent: *\nDisallow:\n\nSitemap: {b.s.url}sitemap.xml\n".encode("utf-8"))
