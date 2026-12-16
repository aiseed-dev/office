"""Shows a document or a workbook.

    python view.py <file.docx|file.odt|file.xlsx|file.ods> [zoom]
"""
import sys

import flet as ft
from flet_office import Doc, Sheet


def main(page: ft.Page):
    path = sys.argv[1]
    zoom = float(sys.argv[2]) if len(sys.argv) > 2 else 1.0
    page.title = path
    page.scroll = ft.ScrollMode.AUTO
    cls = Doc if path.lower().endswith((".docx", ".odt")) else Sheet
    page.add(cls(path, zoom=zoom))


if __name__ == "__main__":
    ft.run(main)
