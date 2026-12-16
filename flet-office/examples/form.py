"""Fills a form with data and lets the user write into its fields.

    python form.py [form data]

Without files it fills kaigyou.form.adoc from kaigyou.sheet.adoc, which are
next to this script (kaigyou.tmpl.adoc is the look of the form).

The "PDF" button saves the filled form next to this script.
"""
import os
import sys

import flet as ft
from flet_office import Form


def main(page: ft.Page):
    page.title = "Form"
    page.scroll = ft.ScrollMode.AUTO
    status = ft.Text("Click a field to write into it.")

    def changed(name, value):
        status.value = f"{name}: {value}"
        page.update()

    here = os.path.dirname(os.path.abspath(__file__))
    if len(sys.argv) > 2:
        form_path, data_path = sys.argv[1], sys.argv[2]
    else:
        form_path = os.path.join(here, "kaigyou.form.adoc")
        data_path = os.path.join(here, "kaigyou.sheet.adoc")
    form = Form(form_path, data_path, on_change=changed)

    def to_pdf(e):
        out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "form.pdf")
        form.save(out)
        status.value = f"Saved {out}"
        page.update()

    page.add(ft.Row([ft.Button("PDF", on_click=to_pdf), status]), form)


if __name__ == "__main__":
    ft.run(main)
