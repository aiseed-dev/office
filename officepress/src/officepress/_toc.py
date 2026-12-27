"""The settings of the plugin 目次 (the table of contents is made in `_parts`)."""

from __future__ import annotations

from dataclasses import dataclass

from . import _plugins as plugins

FILE = f"{plugins.PLUGIN_DIR}/目次.toml"
MAX = 20


@dataclass
class Toc:
    on: bool = False
    least: int = 3            # a page with fewer headings has none
    articles: bool = True
    pages: bool = True


def load(folder: str) -> Toc:
    raw = plugins.read(folder, FILE)
    return Toc(on=plugins.truthy(raw, "使う", False), least=plugins.number(raw, "見出しの数", 3, 1, MAX),
               articles=plugins.truthy(raw, "投稿", True), pages=plugins.truthy(raw, "固定ページ", True))


def save(folder: str, c: Toc) -> Toc:
    plugins.write(folder, FILE, {"使う": c.on, "見出しの数": c.least, "投稿": c.articles, "固定ページ": c.pages})
    return c


def notes(folder: str) -> list:
    c = load(folder)
    return [] if c.articles or c.pages else ["目次を出すページが選ばれていません。「設定」で選んでください。"]
