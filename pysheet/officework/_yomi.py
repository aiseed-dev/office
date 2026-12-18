"""The readings of a Japanese text, from the Mozc dictionary.

    import officework
    officework.yomi("日本語を読む")        # "にほんごをよむ"
    officework.yomi_parts("日本語を読む")  # [("日本語", "にほんご"), ("を", "を"), ("読む", "よむ")]

The dictionary is a separate package, ``officework-yomi``, or the file
``officework-yomi.bin`` in ``~/.local/share/officework/yomi/``. Without it the
functions raise ``RuntimeError``. In ``yomi_parts`` a kanji that the dictionary
does not know has the reading ``""``; in ``yomi`` it stays as it is.
"""
import os

from . import _sheet


def _find_package():
    # The data package puts the file in its own folder. Tell the engine where
    if os.environ.get("OFFICEWORK_YOMI"):
        return
    try:
        import officework_yomi
    except ImportError:
        return
    path = officework_yomi.path()
    if path:
        os.environ["OFFICEWORK_YOMI"] = str(path)


def yomi(text):
    """The reading of ``text`` in hiragana."""
    if _sheet.yomi_path() is None:
        _find_package()
    return _sheet.yomi(text)


def yomi_parts(text):
    """The pieces of ``text`` as ``(surface, reading)`` pairs."""
    if _sheet.yomi_path() is None:
        _find_package()
    return _sheet.yomi_parts(text)
