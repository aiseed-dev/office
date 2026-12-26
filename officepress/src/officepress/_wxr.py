"""Reads a WordPress export file (WXR) into plain Python objects.

The element names are the ones that `export_wp` of WordPress writes (src/wp-admin/includes/
export.php); only the format is taken from there. Versions 1.0, 1.1 and 1.2 are accepted. A file
that is not well-formed XML, has no `wp:wxr_version` or has an unknown version is refused.

Nothing here reads an e-mail address or an IP address: those elements are not looked at.
"""

from __future__ import annotations

import re
import xml.etree.ElementTree as ET
from dataclasses import dataclass, field
from xml.parsers import expat

KNOWN_VERSIONS = ("1.0", "1.1", "1.2")
_WP_NS = "http://wordpress.org/export/"
_CONTENT = "{http://purl.org/rss/1.0/modules/content/}encoded"
_DC_CREATOR = "{http://purl.org/dc/elements/1.1/}creator"


class WxrError(Exception):
    """The file cannot be read as a WXR export (the message is for people)."""


@dataclass
class Comment:
    id: str = ""
    author: str = ""
    url: str = ""
    date: str = ""
    content: str = ""
    approved: str = ""
    type: str = ""
    parent: str = ""


@dataclass
class Item:
    post_id: str = ""
    title: str = ""
    link: str = ""
    creator: str = ""
    content: str = ""
    excerpt: str = ""
    date: str = ""
    date_gmt: str = ""
    name: str = ""
    status: str = ""
    type: str = ""
    parent: str = ""
    menu_order: int = 0
    password: str = ""
    sticky: bool = False
    comment_status: str = ""
    attachment_url: str = ""
    terms: list = field(default_factory=list)      # (domain, nicename, name)
    meta: dict = field(default_factory=dict)       # key -> [values]
    comments: list = field(default_factory=list)   # [Comment]

    def meta1(self, key: str) -> str:
        v = self.meta.get(key)
        return v[0] if v else ""


@dataclass
class Wxr:
    version: str = ""
    title: str = ""
    description: str = ""
    language: str = ""
    pub_date: str = ""
    base_site_url: str = ""
    base_blog_url: str = ""
    authors: dict = field(default_factory=dict)       # login -> display name (no e-mail is read)
    categories: list = field(default_factory=list)    # {"slug", "name", "parent", "description"}
    tags: list = field(default_factory=list)          # {"slug", "name", "description"}
    terms: list = field(default_factory=list)         # {"taxonomy", "slug", "name", "parent"} (wp:term)
    items: list = field(default_factory=list)


def _local(tag) -> tuple:
    """(namespace, local name) of an ElementTree tag."""
    if not isinstance(tag, str):
        return "", ""
    if tag.startswith("{"):
        ns, _, name = tag[1:].partition("}")
        return ns, name
    return "", tag


def _is_wp(ns: str) -> bool:
    return ns.startswith(_WP_NS) and not ns.rstrip("/").endswith("excerpt")


def _text(e) -> str:
    return e.text or ""


class _Stop(Exception):
    pass


def _has_doctype(raw: bytes) -> bool:
    """Asks the XML parser, so that the encoding and what stands before the DOCTYPE do not matter. An
    entity can be declared only in a DOCTYPE, and that only before the first element: it stops there."""
    found = []

    def doctype(*_a):
        found.append(True)
        raise _Stop

    def element(*_a):
        raise _Stop
    p = expat.ParserCreate()
    p.StartDoctypeDeclHandler, p.StartElementHandler = doctype, element
    try:
        p.Parse(raw, True)
    except (_Stop, expat.ExpatError):        # what is not XML is reported by the parser below
        pass
    return bool(found)


def parse(data) -> Wxr:
    """Reads the bytes (or text) of a WXR file."""
    raw = data.encode("utf-8") if isinstance(data, str) else bytes(data)
    if _has_doctype(raw):
        raise WxrError("the file has a DOCTYPE or an entity declaration, which an export never has")
    try:
        root = ET.fromstring(raw)
    except ET.ParseError as e:
        raise WxrError(f"the file cannot be read as XML: {e}") from None
    channel = root.find("channel") if _local(root.tag)[1] == "rss" else None
    if channel is None:
        raise WxrError("this is not a WordPress export (no rss/channel)")
    w = Wxr()
    for e in channel:
        ns, name = _local(e.tag)
        if _is_wp(ns):
            if name == "wxr_version":
                w.version = _text(e).strip()
            elif name == "base_site_url":
                w.base_site_url = _text(e).strip()
            elif name == "base_blog_url":
                w.base_blog_url = _text(e).strip()
            elif name == "author":
                d = {_local(c.tag)[1]: _text(c) for c in e}
                login = d.get("author_login", "").strip()
                if login:
                    w.authors[login] = d.get("author_display_name", "").strip() or login
            elif name == "category":
                d = {_local(c.tag)[1]: _text(c) for c in e}
                w.categories.append({"id": d.get("term_id", "").strip(), "slug": d.get("category_nicename", "").strip(), "name": d.get("cat_name", "").strip(),
                                     "parent": d.get("category_parent", "").strip(),
                                     "description": d.get("category_description", "").strip()})
            elif name == "tag":
                d = {_local(c.tag)[1]: _text(c) for c in e}
                w.tags.append({"id": d.get("term_id", "").strip(), "slug": d.get("tag_slug", "").strip(), "name": d.get("tag_name", "").strip(),
                               "description": d.get("tag_description", "").strip()})
            elif name == "term":
                d = {_local(c.tag)[1]: _text(c) for c in e}
                w.terms.append({"id": d.get("term_id", "").strip(), "taxonomy": d.get("term_taxonomy", "").strip(), "slug": d.get("term_slug", "").strip(),
                                "name": d.get("term_name", "").strip(), "parent": d.get("term_parent", "").strip()})
        elif ns == "" and name in ("title", "description", "language", "pubDate"):
            setattr(w, {"pubDate": "pub_date"}.get(name, name), _text(e).strip())
        elif ns == "" and name == "item":
            w.items.append(_item(e))
    if not w.version:
        raise WxrError("the file has no wp:wxr_version, so it is not a WordPress export")
    if w.version not in KNOWN_VERSIONS:
        raise WxrError(f"the WXR version '{w.version}' is not known (1.0, 1.1 and 1.2 can be read)")
    return w


def _item(e) -> Item:
    it = Item()
    for c in e:
        ns, name = _local(c.tag)
        t = _text(c)
        if c.tag == _CONTENT:
            it.content = t
        elif ns.startswith(_WP_NS) and ns.rstrip("/").endswith("excerpt") and name == "encoded":
            it.excerpt = t
        elif c.tag == _DC_CREATOR:
            it.creator = t.strip()
        elif ns == "":
            if name == "title":
                it.title = t
            elif name == "link":
                it.link = t.strip()
            elif name == "category":
                it.terms.append((c.get("domain", ""), c.get("nicename", ""), t.strip()))
        elif _is_wp(ns):
            if name == "post_id":
                it.post_id = t.strip()
            elif name == "post_date":
                it.date = t.strip()
            elif name == "post_date_gmt":
                it.date_gmt = t.strip()
            elif name == "post_name":
                it.name = t.strip()
            elif name == "status":
                it.status = t.strip()
            elif name == "post_type":
                it.type = t.strip()
            elif name == "post_parent":
                it.parent = t.strip()
            elif name == "menu_order":
                it.menu_order = int(t.strip()) if re.fullmatch(r"-?\d+", t.strip()) else 0
            elif name == "post_password":
                it.password = t
            elif name == "is_sticky":
                it.sticky = t.strip() == "1"
            elif name == "comment_status":
                it.comment_status = t.strip()
            elif name == "attachment_url":
                it.attachment_url = t.strip()
            elif name == "postmeta":
                d = {_local(m.tag)[1]: _text(m) for m in c}
                key = d.get("meta_key", "")
                if key:
                    it.meta.setdefault(key, []).append(d.get("meta_value", ""))
            elif name == "comment":
                d = {_local(m.tag)[1]: _text(m) for m in c}       # the e-mail and the IP address are not read
                it.comments.append(Comment(
                    id=d.get("comment_id", "").strip(), author=d.get("comment_author", "").strip(),
                    url=d.get("comment_author_url", "").strip(), date=d.get("comment_date", "").strip(),
                    content=d.get("comment_content", ""), approved=d.get("comment_approved", "").strip(),
                    type=d.get("comment_type", "").strip(), parent=d.get("comment_parent", "").strip()))
    return it
