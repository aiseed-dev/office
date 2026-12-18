"""Step 4: the filled form in a window. The user writes into its fields.

    python 04_screen.py

Click a pale blue field, write, and press Enter. The PDF button saves what
the window shows.
"""
import os

import flet as ft
from flet_office import Form

from invoice import HERE, data_for, ledger, set_amount


def main(page: ft.Page):
    page.title = "請求書"
    row = ledger()[0]
    status = ft.Text("欄をクリックして書き込めます。")

    def changed(name, value):
        if name == "今回請求額":
            # The amount gets its commas, and the boxes of the amount follow it
            set_amount(form.data_book, value)
            form.reload()
        status.value = f"{name}: {value}"
        page.update()

    form = Form(os.path.join(HERE, "請求書.form.xlsx"), data_for(row), on_change=changed,
                zoom=1.2, scroll=ft.ScrollMode.AUTO, expand=True)

    def to_pdf(e):
        out = os.path.join(HERE, f"請求書-{row['工事番号']}.pdf")
        form.save(out)
        status.value = f"保存しました: {out}"
        page.update()

    page.add(ft.Row([ft.Button("PDF", on_click=to_pdf), status]), form)


ft.run(main)
