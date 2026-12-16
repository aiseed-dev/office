"""Shows a document or a workbook.

    python view.py [file.docx|file.odt|file.adoc|file.xlsx|file.ods] [zoom]

Without a file it shows notice.adoc, which is next to this script.
"""
import os
import sys

import flet as ft
from flet_office import Doc, Sheet


def main(page: ft.Page):
    here = os.path.dirname(os.path.abspath(__file__))
    path = sys.argv[1] if len(sys.argv) > 1 else os.path.join(here, "notice.adoc")
    zoom = float(sys.argv[2]) if len(sys.argv) > 2 else 1.0
    page.title = path
    name = path.lower()
    is_doc = name.endswith((".docx", ".odt", ".adoc")) and not name.endswith(".sheet.adoc")
    cls = Doc if is_doc else Sheet
    # The control scrolls by itself, so only the pages near the visible
    # part are drawn: a long document opens as fast as a short one
    page.add(cls(path, zoom=zoom, scroll=ft.ScrollMode.AUTO, expand=True))


if __name__ == "__main__":
    ft.run(main)
