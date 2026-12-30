"""The plugin Google アナリティクス: puts the Google tag (gtag.js) into the published pages.

It is off until the writer turns it on and gives the measurement ID. Only then does the site load
something from Google, and only in the browser of a visitor: aiseed press itself never does. A preview
has no tag, so the writer's own looks are not counted. Pages for members have none either: Google
Analytics records the links and files that a visitor opens, and these would tell what is in the page."""

from __future__ import annotations

import json
import re
from dataclasses import dataclass

from . import _plugins as plugins
from . import _siteops as ops

FILE = f"{plugins.PLUGIN_DIR}/Googleアナリティクス.toml"
_ID = re.compile(r"(?:G|GT)-[A-Z0-9]{4,20}")
_LOADED = re.compile(r"googletagmanager\.com/gtag/js", re.I)


@dataclass
class Analytics:
    on: bool = False
    id: str = ""


def load(folder: str) -> Analytics:
    raw = plugins.read(folder, FILE)
    return Analytics(on=plugins.truthy(raw, "使う", False), id=str(raw.get("測定ID", "")).strip())


def save(folder: str, c: Analytics) -> Analytics:
    c.id = c.id.strip().upper()
    if c.id and not _ID.fullmatch(c.id):
        raise ops.SiteError("測定 ID は、G-XXXXXXXXXX の形で書いてください。")
    plugins.write(folder, FILE, {"使う": c.on, "測定ID": c.id})
    return c


def notes(folder: str) -> list:
    c = load(folder)
    if not c.id:
        return ["測定 ID がありません。「設定」で入れるまで、アクセスは記録されません。"]
    return [] if _ID.fullmatch(c.id) else [f"測定 ID を読めません: {c.id}"]


def tag(c: Analytics, html: str) -> str:
    """The Google tag for the head of a page, as Google writes it. "" if the design has one already:
    two of them would count every visit twice."""
    if not (c and c.on and _ID.fullmatch(c.id)) or _LOADED.search(html):
        return ""
    return (f'<script async src="https://www.googletagmanager.com/gtag/js?id={c.id}"></script>\n<script>\n'
            "window.dataLayer = window.dataLayer || [];\nfunction gtag(){dataLayer.push(arguments);}\n"
            f"gtag('js', new Date());\ngtag('config', {json.dumps(c.id)});\n</script>\n")
