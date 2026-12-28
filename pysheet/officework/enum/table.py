# -*- coding: utf-8 -*-
"""表の揃え。本家の `docx.enum.table` と同じ名前です。"""

from ._values import EnumTable, EnumValue

WD_TABLE_ALIGNMENT = EnumTable(
    "WD_TABLE_ALIGNMENT",
    LEFT=EnumValue("left", 0),
    CENTER=EnumValue("center", 1),
    RIGHT=EnumValue("right", 2),
)

WD_ALIGN_VERTICAL = EnumTable(
    "WD_ALIGN_VERTICAL",
    TOP=EnumValue("top", 0),
    CENTER=EnumValue("center", 1),
    BOTTOM=EnumValue("bottom", 3),
)
WD_CELL_VERTICAL_ALIGNMENT = WD_ALIGN_VERTICAL

__all__ = ["WD_TABLE_ALIGNMENT", "WD_ALIGN_VERTICAL", "WD_CELL_VERTICAL_ALIGNMENT"]
