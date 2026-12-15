"""`openpyxl.styles.differential`: the look a conditional format puts on a cell."""


class DifferentialStyle:
    """The font, number format, fill, alignment, border and protection of a rule's
    `dxf`. The engine keeps font colour and decoration and the fill for a
    conditional format; the others are refused when the rule is added."""

    def __init__(self, font=None, numFmt=None, fill=None, alignment=None,
                 border=None, protection=None, extLst=None):
        self.font = font
        self.numFmt = numFmt
        self.fill = fill
        self.alignment = alignment
        self.border = border
        self.protection = protection

    def __repr__(self):
        return "<DifferentialStyle font={!r} fill={!r}>".format(self.font, self.fill)
