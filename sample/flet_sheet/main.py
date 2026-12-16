"""Orders in a spreadsheet inside a Flet program, with totals worked out by polars.

    python main.py

The window is aiseed office: the grid is edited as in the application, and
this program is told when a value changes. It then reads the sheet as a
DataFrame and shows the amount for each customer next to the grid.

The first run makes orders.xlsx next to this script. README.md says what
has to be installed.
"""
import os

import flet as ft
import polars as pl
from officework import sheet as engine
from officework.flet import Sheet, run

HERE = os.path.dirname(os.path.abspath(__file__))
BOOK = os.path.join(HERE, "orders.xlsx")
ROWS = [
    ["Customer", "Item", "Quantity", "Price"],
    ["Ito", "Paper", 4, 700],
    ["Kato", "Ink", 1, 900],
    ["Ito", "Envelopes", 10, 120],
    ["Sato", "Paper", 2, 700],
]


def make_book():
    """Writes the sample workbook with the engine alone (no window is needed)"""
    book = engine.Workbook()
    ws = book.active
    ws.title = "Orders"
    for row in ROWS:
        ws.append(row)
    book.save(BOOK)


def amounts(df: pl.DataFrame) -> pl.DataFrame:
    """Customer and amount, one row for each customer, in the order of the sheet.
    A row without a customer, or with text where a number belongs, is left out."""
    number = lambda name: pl.col(name).cast(pl.Float64, strict=False)
    return (
        df.select(pl.col("Customer").cast(pl.String), Amount=number("Quantity") * number("Price"))
        .drop_nulls()
        .group_by("Customer", maintain_order=True)
        .agg(pl.col("Amount").sum())
    )


def main(page: ft.Page):
    page.title = "Orders"
    total = ft.Text(size=16)
    status = ft.Text()
    table = ft.DataTable(
        columns=[ft.DataColumn(ft.Text("Customer")), ft.DataColumn(ft.Text("Amount"), numeric=True)],
        rows=[],
    )

    async def refresh(e=None):
        # The used range of the sheet; its first row names the columns
        by = amounts(await grid.read_df())
        table.rows = [
            ft.DataRow([ft.DataCell(ft.Text(customer)), ft.DataCell(ft.Text(f"{amount:,.0f}"))])
            for customer, amount in by.iter_rows()
        ]
        total.value = f"Total: {by['Amount'].sum():,.0f}"
        status.value = f"Changed: {e.data}" if e is not None else ""
        page.update()

    async def save(e):
        status.value = "Saved " + await grid.save()
        page.update()

    grid = Sheet(src=BOOK, expand=True, on_change=refresh)
    page.add(
        ft.Row([ft.Button("Save", on_click=save), total, status]),
        ft.Row([grid, ft.Column([table], width=260)], expand=True, vertical_alignment=ft.CrossAxisAlignment.START),
    )
    page.run_task(refresh)


if __name__ == "__main__":
    if not os.path.exists(BOOK):
        make_book()
    run(main)
