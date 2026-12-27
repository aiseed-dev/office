"""The settings of the plugin 関連記事 (the list is made in `_parts`)."""

from __future__ import annotations

from dataclasses import dataclass

from . import _plugins as plugins

FILE = f"{plugins.PLUGIN_DIR}/関連記事.toml"
MAX = 20


@dataclass
class Related:
    on: bool = False
    count: int = 4


def load(folder: str) -> Related:
    raw = plugins.read(folder, FILE)
    return Related(on=plugins.truthy(raw, "使う", False), count=plugins.number(raw, "件数", 4, 1, MAX))


def save(folder: str, c: Related) -> Related:
    plugins.write(folder, FILE, {"使う": c.on, "件数": c.count})
    return c


def notes(folder: str) -> list:
    return []
