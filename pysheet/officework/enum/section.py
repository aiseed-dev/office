# -*- coding: utf-8 -*-
"""紙の向きなど。本家の `docx.enum.section` と同じ名前です。"""

from ._values import EnumTable, EnumValue

WD_ORIENT = EnumTable(
    "WD_ORIENT",
    PORTRAIT=EnumValue("portrait", 0),
    LANDSCAPE=EnumValue("landscape", 1),
)
WD_ORIENTATION = WD_ORIENT

WD_SECTION = EnumTable(
    "WD_SECTION",
    CONTINUOUS=EnumValue("continuous", 0),
    NEW_PAGE=EnumValue("new_page", 2),
)
WD_SECTION_START = WD_SECTION

__all__ = ["WD_ORIENT", "WD_ORIENTATION", "WD_SECTION", "WD_SECTION_START"]
