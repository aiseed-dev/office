"""Registers the fonts of a draw list in `page.fonts`.

The Flet desktop client reads a font from an existing absolute file path
directly, so nothing is copied and no assets folder is needed. This does
not work in a browser.
"""

import hashlib
import os


def family_name(font):
    """The family name of a font of the list.

    It comes from the file and the face index, not from the font `id`, which
    is only a number inside one list. Two documents on one page therefore
    never clash.
    """
    key = (font.get("file", "") + "#" + str(font.get("index", 0))).encode()
    return "ow-" + hashlib.sha1(key).hexdigest()[:12]


def register(page, draw_list):
    """Adds every font of the list to `page.fonts`.

    Returns a dict from font id to family name. A font without a file, or
    whose file is missing, maps to None; the text then uses Flet's default
    font. Entries already in `page.fonts` stay. `page.fonts` is assigned only
    when something was added, so an unchanged page is not updated.
    """
    fonts = dict(page.fonts or {})
    added = False
    family_of = {}
    for f in draw_list.get("fonts", []):
        file = f.get("file") or ""
        if not file or not os.path.isfile(file):
            family_of[f["id"]] = None
            continue
        family = family_name(f)
        path = os.path.abspath(file)
        family_of[f["id"]] = family
        if fonts.get(family) != path:
            fonts[family] = path
            added = True
    if added:
        page.fonts = fonts
    return family_of
