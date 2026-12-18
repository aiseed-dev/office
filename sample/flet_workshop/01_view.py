"""Step 1: show the form in a window, as it prints.

    python 01_view.py
"""
import os

import flet as ft
from flet_office import Sheet

HERE = os.path.dirname(os.path.abspath(__file__))


def main(page: ft.Page):
    page.title = "請求書の様式"
    # zoom 1 draws one point as one pixel; the control scrolls by itself
    page.add(Sheet(os.path.join(HERE, "請求書の様式.xlsx"), zoom=1.2, scroll=ft.ScrollMode.AUTO, expand=True))


ft.run(main)
