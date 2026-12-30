"""aiseed press Personal: the same program with fewer screens, for the Microsoft Store.

It is for the site of one person and asks for no key and no token: the site is written into a
folder, and the writer drags that folder to the page of Cloudflare. A site folder is the same in
both, so a writer can go on with OfficePress later. The package says which one it is, in the file
`officepress-app` that `_siteserver.packaged()` looks for.
"""

from __future__ import annotations

import os
import sys

PRESS = "aiseed press Personal"
# What needs a server or a token
NO_SECTIONS = ("comments", "contact", "products", "orders")
NO_SCREENS = ("members",)
NO_PLUGINS = ("members", "shop", "mail-check", "chat")


def _mark() -> str:
    try:
        with open(os.path.join(sys.prefix, "officepress-app"), encoding="utf-8") as f:
            return f.read().strip()
    except (OSError, ValueError):
        return ""


_PRESS = _mark() == PRESS


def press() -> bool:
    return _PRESS


def name() -> str:
    return PRESS if press() else "OfficePress"


def use_own_office():
    """The package of the Store has aiseed office inside, next to its Python."""
    exe = os.path.join(os.path.dirname(sys.prefix), "office", "aiseed-office.exe")
    if press() and os.path.isfile(exe):
        os.environ["OFFICEWORK_AISEED_OFFICE"] = exe
