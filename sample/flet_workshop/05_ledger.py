"""Step 5: the ledger on the left, the invoice of the chosen contract on the right.

    python 05_ledger.py

Click a contract to see its invoice. "PDF" saves the invoice that is shown,
with what was written into its fields. "全部を PDF" saves one PDF for each
contract of the ledger, without opening them.
"""
import os

import flet as ft
from flet_office import Form
from officework import sheet

from invoice import HERE, data_for, ledger, set_amount

FORM = os.path.join(HERE, "請求書.form.xlsx")
OUT = os.path.join(HERE, "pdf")


def main(page: ft.Page):
    page.title = "請求書の発行"
    rows = ledger()
    status = ft.Text("")
    shown = {"row": None, "form": None}
    place = ft.Container(expand=True)

    def changed(name, value):
        if name == "今回請求額":
            set_amount(shown["form"].data_book, value)
            shown["form"].reload()

    def show(row):
        shown["row"] = row
        shown["form"] = Form(FORM, data_for(row), on_change=changed, scroll=ft.ScrollMode.AUTO, expand=True)
        place.content = shown["form"]
        for tile in tiles:
            tile.selected = tile.data is row
        status.value = ""
        page.update()

    def one_pdf(e):
        os.makedirs(OUT, exist_ok=True)
        out = os.path.join(OUT, f"請求書-{shown['row']['工事番号']}.pdf")
        shown["form"].save(out)
        status.value = f"保存しました: {out}"
        page.update()

    def all_pdf(e):
        os.makedirs(OUT, exist_ok=True)
        form = sheet.Book.open(FORM)
        for row in rows:
            sheet.Book.fill(form, data_for(row)).save(os.path.join(OUT, f"請求書-{row['工事番号']}.pdf"))
        status.value = f"{len(rows)} 件を保存しました: {OUT}"
        page.update()

    tiles = [
        ft.ListTile(title=ft.Text(row["工事名"]), data=row, on_click=lambda e, row=row: show(row),
                    subtitle=ft.Text(f"{row['工事番号']}　{row['宛先']}　{int(row['今回請求額']):,} 円"))
        for row in rows
    ]
    page.add(
        ft.Row([ft.Button("PDF", on_click=one_pdf), ft.Button("全部を PDF", on_click=all_pdf), status]),
        ft.Row([ft.Column(tiles, width=360, scroll=ft.ScrollMode.AUTO), place],
               expand=True, vertical_alignment=ft.CrossAxisAlignment.START),
    )
    show(rows[0])


ft.run(main)
