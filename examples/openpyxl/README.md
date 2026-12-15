# openpyxl examples and compatibility check

Twelve short programs written in plain openpyxl, one office task each
(Japanese business data, sample company サンプル商事株式会社). They double as a
compatibility check for `officework.openpyxl`: `run_check.py` runs every
program with the real openpyxl and again with `officework.openpyxl.install()`,
then compares the two workbooks.

| File | Task |
|---|---|
| 01_basic_sum.py | new workbook, values, SUM formula |
| 02_number_formats.py | yen, date, percent and other number formats |
| 03_fonts_fills_borders.py | fonts, fills, borders, alignment (wrap, vertical text) |
| 04_merge_sizes.py | merged cells, column widths, row heights |
| 05_read_sum.py | read templates/在庫台帳.xlsx and total a column |
| 06_append_ledger.py | append rows to templates/問い合わせ台帳.xlsx |
| 07_validation_list.py | data validation (list, whole number) |
| 08_conditional_format.py | conditional formatting (cell-is, formula, color scale) |
| 09_table.py | worksheet table |
| 10_print_setup.py | freeze panes, print titles, A4 landscape fit to width, header/footer |
| 11_bar_chart.py | bar chart |
| 12_copy_sheet_names.py | copy a worksheet, defined names |

Each program takes the output folder as its first argument and writes one xlsx.

## Run

```
.venv/bin/python examples/openpyxl/run_check.py [--out DIR] [NN ...]
```

Default `--out` is `/mnt/hdd2/officework/openpyxl-rei`. The outputs go to
`<out>/real/` and `<out>/officework/`. Both are opened with the real openpyxl
and compared (cell values, formulas, number formats, fonts, fills, borders,
alignment, merges, widths and heights, validations, conditional formats,
tables, print settings, defined names, chart count and type). For the
officework output the script also prints the calculated value of every formula
and writes a PDF beside the xlsx (`Book.to_pdf`). The exit status is 1 when
any example differs.

## Result (2026-12-15)

Font name and size left unset, and the alpha byte of colors, are not counted as
differences. Excel (Windows) opened all 21 outputs without a repair message.

| Example | Result |
|---|---|
| 01, 02, 04, 05, 09 | same except the default page margins (officework writes 0.79 in on all sides, openpyxl 0.75/1.0) |
| 03 | also `textRotation=255` (vertical text) is not kept |
| 06 | same except margins; the template's own custom function shows `#NAME?` when calculated outside the app |
| 07 | validation rules kept; officework turns on the error and input messages (openpyxl leaves them off) |
| 08 | stops: `openpyxl.formatting` does not exist |
| 10 | stops: `ws.page_setup`, `page_margins`, `print_options`, `sheet_properties` do not exist |
| 11 | the chart is drawn as shapes, not saved as a chart part; `ch.width`/`ch.height` are not honored |
| 12 | stops: `ws.defined_names` (sheet-level names) does not exist |

The margins and validation-message differences are on purpose or harmless; the
rest are gaps in `officework.openpyxl`.
