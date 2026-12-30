"""The plugins that come with aiseed press. Each is a module of its own, is off until it is turned on,
and keeps its settings in one file of `プラグイン/`, which is in git with the site."""

from __future__ import annotations

import json
import os
from dataclasses import dataclass

from . import _edition
from . import _siteops as ops
from . import site as _site

PLUGIN_DIR = "プラグイン"


@dataclass
class Plugin:
    id: str
    title: str
    about: str
    on: bool = False


_KNOWN = (
    ("toc", "目次", "見出しへのリンクの一覧を、本文の最初の見出しの前に出します。"),
    ("related", "関連記事", "同じタグやカテゴリーの投稿へのリンクを、投稿の後に出します。"),
    ("analytics", "Google アナリティクス", "サイトを見た人の数や、見られたページを、Google アナリティクスで調べられるようにします。見た人のアクセスの情報を Google に送ります。"),
    ("mail-check", "メールアドレスの本人確認",
     "お問い合わせのフォームに書かれたメールアドレスが、本人の物かを確かめます。確かめるまで、メッセージは担当者に送りません。"),
    ("members", "会員のログイン",
     "会員だけが読めるページを作れます。会員は、パスワードを使わず、メールに届くアドレスでログインします。"),
    ("shop", "ショップ",
     "商品のページとお買い物カゴを作り、銀行振込の注文を受け取ります。"),
    ("chat", "チャットへの通知",
     "お問い合わせのフォームにメッセージが届いたことを、Slack や LINE などのチャットで担当者に知らせます。書かれた内容は送りません。"),
)


def read(folder: str, name: str) -> dict:
    """The settings file of a plugin; {} if there is none."""
    path = os.path.join(ops._site_folder(folder), *name.split("/"))
    if not os.path.isfile(path):
        return {}
    try:
        return _site._read_toml(path)
    except (ValueError, OSError) as e:
        raise ops.SiteError(f"{name}: {e}")


def write(folder: str, name: str, values: dict):
    """Writes a settings file: numbers, true or false, and short texts."""
    path = os.path.join(ops._site_folder(folder), *name.split("/"))
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as fh:
        fh.write("".join(f"{k} = {json.dumps(v, ensure_ascii=False)}\n" for k, v in values.items()))


def truthy(raw: dict, key: str, default: bool) -> bool:
    return _site._truthy(raw[key]) if key in raw else default


def number(raw: dict, key: str, default: int, least: int, most: int) -> int:
    v = raw.get(key, default)
    return min(max(v, least), most) if isinstance(v, int) and not isinstance(v, bool) else default


def _module(id: str):
    if id == "toc":
        from . import _toc
        return _toc
    if id == "related":
        from . import _related
        return _related
    if id == "analytics":
        from . import _analytics
        return _analytics
    if id == "mail-check":
        from . import _mailcheck
        return _mailcheck
    if id == "members":
        from . import _members
        return _members
    if id == "shop":
        from . import _shop
        return _shop
    if id == "chat":
        from . import _chat
        return _chat
    raise ops.SiteError(f"プラグインがありません: {id}")


def list_plugins(folder: str) -> list:
    return [Plugin(id, title, about, _module(id).load(folder).on) for id, title, about in _KNOWN
            if not (_edition.store() and id in _edition.NO_PLUGINS)]


def set_plugin(folder: str, id: str, on: bool) -> None:
    """Turns a plugin on or off. The site changes with the next publish."""
    m = _module(id)
    c = m.load(folder)
    c.on = bool(on)
    m.save(folder, c)


# ---------------------------------------------------------------- the command line


def add_commands(cmd):
    cmd("plugins", "the plugins, and what to look at")
    p = cmd("plugin", "turn a plugin on or off (the site changes with the next publish)")
    p.add_argument("id", choices=[k[0] for k in _KNOWN])
    p.add_argument("state", choices=("on", "off"))


def run(a, emit):
    js = getattr(a, "json", False)
    if a.cmd == "plugin":
        set_plugin(a.folder, a.id, a.state == "on")
    elif a.cmd != "plugins":
        return None
    found = [{"id": p.id, "title": p.title, "on": p.on, "notes": _module(p.id).notes(a.folder) if p.on else []}
             for p in list_plugins(a.folder)]
    emit(found, js, "\n".join(f"{p['id']}  {'on ' if p['on'] else 'off'}  {p['title']}" + "".join(f"\n  {n}" for n in p["notes"])
                              for p in found))
    return 0
