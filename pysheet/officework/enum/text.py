# -*- coding: utf-8 -*-
"""段落の揃えなど。本家の `docx.enum.text` と同じ名前です。"""

from ._values import EnumTable, EnumValue

WD_ALIGN_PARAGRAPH = EnumTable(
    "WD_ALIGN_PARAGRAPH",
    LEFT=EnumValue("left", 0),
    CENTER=EnumValue("center", 1),
    RIGHT=EnumValue("right", 2),
    JUSTIFY=EnumValue("justify", 3),
    DISTRIBUTE=EnumValue("distribute", 4),
)

# 本家は同じ物に2つの名前を持ちます
WD_PARAGRAPH_ALIGNMENT = WD_ALIGN_PARAGRAPH

WD_BREAK = EnumTable("WD_BREAK", LINE=EnumValue("line", 6), PAGE=EnumValue("page", 7))
WD_BREAK_TYPE = WD_BREAK

WD_UNDERLINE = EnumTable(
    "WD_UNDERLINE",
    NONE=EnumValue("none", 0),
    SINGLE=EnumValue("single", 1),
    DOUBLE=EnumValue("double", 3),
)

WD_LINE_SPACING = EnumTable(
    "WD_LINE_SPACING",
    SINGLE=EnumValue("single", 0),
    ONE_POINT_FIVE=EnumValue("one_point_five", 1),
    DOUBLE=EnumValue("double", 2),
    AT_LEAST=EnumValue("at_least", 3),
    EXACTLY=EnumValue("exactly", 4),
    MULTIPLE=EnumValue("multiple", 5),
)

__all__ = [
    "WD_ALIGN_PARAGRAPH", "WD_PARAGRAPH_ALIGNMENT", "WD_BREAK",
    "WD_BREAK_TYPE", "WD_UNDERLINE", "WD_LINE_SPACING",
]
