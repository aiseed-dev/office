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
differences. Excel (Windows) opened all outputs without a repair message, and example 10 prints 2 pages as the real openpyxl's does.

| Example | Result |
|---|---|
| 01, 02, 03, 04, 05, 08, 09, 10, 12 | same |
| 06 | same except margins: the template has no `pageMargins`, so officework reads Excel's 0.7/0.75 and openpyxl its own 0.75/1.0; the template's own custom function shows `#NAME?` when calculated outside the app |
| 07 | validation rules kept; officework turns on the error and input messages (openpyxl leaves them off) |
| 11 | same: the chart is saved as a chart part (`xl/charts/chartN.xml`) that Excel and openpyxl read as a bar chart with the same series refs and titles; the app and PDF still draw it; `ch.width`/`ch.height` (cm) are honored |

A workbook made by `officework.openpyxl.Workbook()` gets openpyxl's page margins
(0.75/0.75/1/1, header and footer 0.5 in), its default row height (15 pt, saved
as a hint without `customHeight`) and its standard font (Calibri 11) unless the
program sets its own. The remaining difference is the validation messages, which
are on purpose.

Charts made with `ws.add_chart` are saved as bar, column (clustered, stacked,
percent stacked), line, area, pie, doughnut, scatter, bubble, radar, stock and
surface chart parts. Data labels, a secondary axis and trendlines are not saved.
