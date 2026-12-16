# flet_sheet — a spreadsheet inside a Flet program

A list of orders is shown as a spreadsheet in a Flet program. The user edits the cells as in a spreadsheet application. Each time a value changes, the program reads the sheet as a polars DataFrame and shows the amount for each customer next to the grid.

The window of the program is aiseed office. The controls around the grid (the button, the texts and the table of amounts) are ordinary Flet controls.

## What to install

1. aiseed office, from the [releases page](https://github.com/aiseed-dev/office/releases): a .deb or Flatpak for Linux, a .dmg for macOS, a setup.exe for Windows.
2. The Python packages:

       pip install officework flet polars

## Run it

    python main.py

The first run writes `orders.xlsx` next to `main.py`.

- Change a quantity or a price and press Enter. The amounts and the total change.
- Write a new order in the first empty row. A row counts when it has a customer, a quantity and a price.
- Press Save. The workbook is written to `orders.xlsx`. The version before the save is kept in the folder `.jo-history` next to it.

## How it works

```python
from officework.flet import Sheet, run

grid = Sheet(src="orders.xlsx", expand=True, on_change=refresh)   # the grid; refresh is called after an edit

async def refresh(e):
    df = await grid.read_df()      # the used range as a polars DataFrame; the first row names the columns
    ...

run(main)                          # in place of ft.run(main): the window is aiseed office
```

The page to read first is [docs/en/flet-start.adoc](../../docs/en/flet-start.adoc) (日本語: [docs/ja/flet-start.adoc](../../docs/ja/flet-start.adoc)). Everything `Sheet` can do is in [docs/en/flet-manual.adoc](../../docs/en/flet-manual.adoc).
