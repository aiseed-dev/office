"""The edition of aiseed press for the Microsoft Store: the same program with fewer screens.

It is for the site of one person and asks for no key and no token: the site is written into a
folder, and the writer drags that folder to the page of Cloudflare. A site folder is the same in
both, so a writer can go on with the whole aiseed press later. The package says which one it is, in the file
`officepress-app` that `_siteserver.packaged()` looks for.
"""

from __future__ import annotations

import os
import sys

NAME = "aiseed press"
STORE = "store"         # what the file `officepress-app` says in the package of the Store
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


_STORE = _mark() == STORE


def store() -> bool:
    return _STORE


def use_own_office():
    """The package of the Store has aiseed office inside, next to its Python."""
    exe = os.path.join(os.path.dirname(sys.prefix), "office", "aiseed-office.exe")
    if store() and os.path.isfile(exe):
        os.environ["OFFICEWORK_AISEED_OFFICE"] = exe
