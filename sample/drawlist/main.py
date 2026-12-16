"""A form filled from data, shown in a plain Flet window by flet-office.

    pip install flet-office
    python main.py 履歴書-厚労省.form.adoc 履歴書.sheet.adoc

The resume forms and their sample data are in the aiai repository's
rirekisho folder.

Click a field to edit it; Enter or clicking elsewhere puts the value in the
data and draws the page again. "PDF に書き出す" saves the same pages as a
PDF next to this file.
"""
import pathlib
import sys

import flet as ft
from flet_office import Form

HERE = pathlib.Path(__file__).resolve().parent
FORM, DATA = (sys.argv[1:3] + [None, None])[:2]


def main(page: ft.Page):
    page.title = "履歴書"
    page.scroll = ft.ScrollMode.AUTO
    page.window.width = 820
    page.window.height = 1000
    status = ft.Text("")

    def changed(name, value):
        status.value = f"{name} を直しました"
        page.update()

    form = Form(FORM, DATA, zoom=1.2, on_change=changed)

    def to_pdf(e):
        out = HERE / (pathlib.Path(FORM).name.split(".")[0] + ".pdf")
        form.save(out)
        status.value = f"{out.name} に書き出しました"
        page.update()

    page.add(ft.Row([ft.Button("PDF に書き出す", on_click=to_pdf), status]), form)


if __name__ == "__main__":
    if not DATA:
        sys.exit("様式とデータのファイルを渡してください: python main.py 様式.form.adoc データ.sheet.adoc")
    ft.run(main)
