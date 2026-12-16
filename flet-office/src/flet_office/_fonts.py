"""Registers the fonts of a draw list in `page.fonts`.

The Flet desktop client reads a font from an existing absolute file path
directly, so no assets folder is needed. This does not work in a browser.

Flet loads only the first face of a font collection (.ttc). A font that is
a later face (MS PGothic is face 2 of msgothic.ttc) is therefore written
once as a file of its own, in the user's cache folder, and that file is
registered.
"""

import hashlib
import os
import struct
import sys
import tempfile


def one_face(data, index):
    """Face `index` of a font collection as the bytes of a standalone font.

    None when `data` is not a collection or has no such face. The tables are
    copied as they are; only their offsets in the directory change. This is
    the engine's `face_bytes`, so the client gets the bytes the layout used.
    """
    try:
        if data[:4] != b"ttcf":
            return None
        (count,) = struct.unpack_from(">I", data, 8)
        if index >= count:
            return None
        (off,) = struct.unpack_from(">I", data, 12 + 4 * index)
        (tables,) = struct.unpack_from(">H", data, off + 4)
        base = 12 + 16 * tables
        directory, body = bytearray(), bytearray()
        for i in range(tables):
            e = off + 12 + 16 * i
            t_off, t_len = struct.unpack_from(">II", data, e + 8)
            if t_off + t_len > len(data):
                return None
            directory += data[e:e + 8]  # tag and checksum
            directory += struct.pack(">II", base + len(body), t_len)
            body += data[t_off:t_off + t_len]
            body += b"\0" * (-len(body) % 4)
        return bytes(data[off:off + 12]) + bytes(directory) + bytes(body)
    except struct.error:
        return None


def cache_dir():
    """The folder the faces cut out of collections are kept in."""
    if sys.platform == "win32":
        base = os.environ.get("LOCALAPPDATA") or tempfile.gettempdir()
    elif sys.platform == "darwin":
        base = os.path.expanduser("~/Library/Caches")
    else:
        base = os.environ.get("XDG_CACHE_HOME") or os.path.expanduser("~/.cache")
    return os.path.join(base, "flet-office", "fonts")


def face_file(file, index):
    """The path of a file that holds face `index` of the collection `file`.

    The file is written the first time and found again after that; its name
    comes from the collection's path, size and time, so a font that was
    updated is cut out again. None when it cannot be made (not a collection,
    or the cache folder cannot be written); the caller then registers the
    collection itself, and Flet draws with its first face.
    """
    try:
        st = os.stat(file)
        key = f"{os.path.abspath(file)}#{index}#{st.st_size}#{st.st_mtime_ns}".encode()
        folder = cache_dir()
        stem = os.path.join(folder, hashlib.sha1(key).hexdigest()[:16])
        for ext in (".otf", ".ttf"):
            if os.path.isfile(stem + ext):
                return stem + ext
        with open(file, "rb") as f:
            face = one_face(f.read(), index)
        if face is None:
            return None
        path = stem + (".otf" if face[:4] == b"OTTO" else ".ttf")
        os.makedirs(folder, exist_ok=True)
        fd, tmp = tempfile.mkstemp(dir=folder)
        with os.fdopen(fd, "wb") as f:
            f.write(face)
        os.replace(tmp, path)
        return path
    except OSError:
        return None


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
        if f.get("index", 0) > 0:
            path = face_file(path, f["index"]) or path
        family_of[f["id"]] = family
        if fonts.get(family) != path:
            fonts[family] = path
            added = True
    if added:
        page.fonts = fonts
    return family_of
