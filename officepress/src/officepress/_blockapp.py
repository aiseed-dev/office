"""The strip over the editor that puts a block (`_blocks`) into the text."""

from __future__ import annotations

import os
import posixpath

from . import _blocks as blocks
from . import _siteapp as app
from . import _sitecontent as content
from . import _siteops as ops

T = {
    "add_block": "ブロックを追加", "bl_help": "カーソルがある段落の後ろに入ります。", "bl_done": "「{name}」を入れました。文を書き替えてください。",
    "bl_who": "話す人の名前", "bl_before": "前に使った人", "bl_picture": "画像を選ぶ", "bl_no_picture": "画像はありません", "bl_drop": "画像を外す",
    "bl_side": "画像の向き", "bl_left": "左", "bl_right": "右", "bl_put": "入れる",
}


class BlockScreens:
    """The part of `SiteApp` for the blocks of the text."""

    def takes_blocks(self) -> bool:
        return bool(self.current) and self.current.lower().endswith((".md", ".adoc"))

    async def do_blocks(self, _e=None):
        """Shows the strip, or puts it away."""
        self.strip.visible = not self.strip.visible
        if self.strip.visible:
            self.fill_strip()
        self.page.update()

    def fill_strip(self, more=()):
        ft, t = app.ft, app.t
        names = ft.Row([self.small_button(n, self.later(self.do_balloon if n == blocks.BALLOON else self.do_put_block, n))
                        for n in blocks.NAMES], spacing=8)
        self.strip.controls = [names, *(more or [ft.Text(t("bl_help"), size=12, color=app.QUIET)])]

    async def do_balloon(self, _name=None):
        """The fields of a balloon. The people of the balloons of the site can be chosen again."""
        ok, found = await self.work(app.t("p_load"), lambda: blocks.speakers(
            (p, content._read(self.folder, p)) for p in content._pages(self.folder) if p.lower().endswith((".md", ".adoc"))))
        self.people = found if ok else []
        self.balloon_picture = ""        # a path under the site folder
        self.fill_balloon()

    def fill_balloon(self, name: str = "", side: str = "左"):
        ft, t = app.ft, app.t
        self.who = ft.TextField(label=t("bl_who"), value=name, dense=True, width=170, text_size=13)
        self.side = ft.Dropdown(label=t("bl_side"), width=110, dense=True, text_size=13, value=side, on_select=lambda e: None, options=[
            ft.DropdownOption(key="左", text=t("bl_left")), ft.DropdownOption(key="右", text=t("bl_right"))])
        row = [self.who, self.side]
        if self.people:
            async def pick(e):
                who, self.balloon_picture, where = self.people[int(e.control.value)]
                self.fill_balloon(who, "右" if where == "右" else "左")
            row.insert(0, ft.Dropdown(label=t("bl_before"), width=170, dense=True, text_size=13, value=None, on_select=pick, options=[
                ft.DropdownOption(key=str(i), text=p[0] or posixpath.basename(p[1])) for i, p in enumerate(self.people)]))
        shown = ft.Text(posixpath.basename(self.balloon_picture) or t("bl_no_picture"), size=12, color=app.QUIET)
        tools = [] if self.limited else [self.small_button(t("bl_picture"), self.do_balloon_picture)]
        if self.balloon_picture:
            tools.append(self.link(t("bl_drop"), self.do_drop_balloon_picture))
        self.fill_strip([ft.Row(row, spacing=8), ft.Row([*tools, shown, self.blue_button(t("bl_put"), self.do_put_balloon)], spacing=10)])
        self.page.update()

    async def do_balloon_picture(self, _e=None):
        r = await self.pick_image()
        if r:
            self.balloon_picture = r["path"]
            self.say("")
            self.fill_balloon(self.who.value or "", self.side.value)

    async def do_drop_balloon_picture(self, _e=None):
        self.balloon_picture = ""
        self.fill_balloon(self.who.value or "", self.side.value)

    async def do_put_balloon(self, _e=None):
        link = ""
        if self.balloon_picture:
            link = ops._link_text(posixpath.relpath(self.balloon_picture, posixpath.dirname(self.current.replace(os.sep, "/")) or "."))
        await self.do_put_block(blocks.BALLOON, self.who.value or "", link, self.side.value == "右")

    async def do_put_block(self, name: str, who: str = "", picture: str = "", right: bool = False):
        try:
            await self.doc.insert_at_cursor(blocks.new_block(name, who, picture, right))
        except Exception as e:  # the window reports its own failures
            self.say("", app.t("e_prefix") + app.ja(e))
            return
        self.strip.visible = False
        self.say(app.t("bl_done", name=name))
        await self.on_doc_change()
        self.page.update()
