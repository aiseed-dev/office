"""Step 6: edit the ledger as a spreadsheet, and make the invoices from it.

    python 06_henshu.py

This step needs aiseed office on the machine and polars in the environment:
the window of this program is aiseed office, and the ledger is edited in it
as in a spreadsheet application. "請求書を PDF に" saves the ledger and
writes one PDF for each contract.
"""
import os

import flet as ft
import polars as pl
from officework import sheet
from officework.flet import Sheet, run

from seikyu import HERE, data_for

LEDGER = os.path.join(HERE, "工事台帳.xlsx")
FORM = os.path.join(HERE, "請求書.form.xlsx")
OUT = os.path.join(HERE, "pdf")


def main(page: ft.Page):
    page.title = "工事台帳"
    total = ft.Text(size=16)
    status = ft.Text()

    async def contracts():
        # The used range as a DataFrame; its first row names the columns.
        # A row without a contract number is left out
        df = await grid.read_df()
        return df.filter(pl.col("工事番号").is_not_null())

    async def refresh(e=None):
        df = await contracts()
        amount = df["今回請求額"].cast(pl.Float64, strict=False).sum()
        total.value = f"{df.height} 件　今回請求額の合計 {amount:,.0f} 円"
        page.update()

    async def to_pdf(e):
        await grid.save()
        os.makedirs(OUT, exist_ok=True)
        form = sheet.Book.open(FORM)
        df = await contracts()
        for row in df.iter_rows(named=True):
            sheet.Book.fill(form, data_for(row)).save(os.path.join(OUT, f"請求書-{row['工事番号']}.pdf"))
        status.value = f"{df.height} 件を保存しました: {OUT}"
        page.update()

    grid = Sheet(src=LEDGER, expand=True, on_change=refresh)
    page.add(ft.Row([ft.Button("請求書を PDF に", on_click=to_pdf), total, status]), grid)
    page.run_task(refresh)


if __name__ == "__main__":
    run(main)
