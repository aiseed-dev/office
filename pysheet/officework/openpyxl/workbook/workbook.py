"""`openpyxl.workbook.workbook.Workbook`.

A workbook made by `Workbook()` gives every new sheet openpyxl's own page
margins (0.75 in left and right, 1 in top and bottom, 0.5 in header and
footer), so that a program written for openpyxl saves the same margins with
either library. The app's own new workbook keeps the default margins of the
app; a workbook that is opened keeps what the file says.
"""
from ...sheet import Book, load_workbook  # noqa: F401
from ..._opxl import apply_openpyxl_margins


class Workbook(Book):
    def __init__(self, lang=None):
        super().__init__(lang)
        self[0].title = "Sheet"  # openpyxl's name for the first sheet
        apply_openpyxl_margins(self[0]._s)

    def add_sheet(self, name):
        sheet = super().add_sheet(name)
        apply_openpyxl_margins(sheet._s)
        return sheet

    def copy_worksheet(self, worksheet):
        sheet = super().copy_worksheet(worksheet)
        apply_openpyxl_margins(sheet._s)
        return sheet
