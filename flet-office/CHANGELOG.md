# Changes in flet-office

日本語: [CHANGELOG.ja.md](https://github.com/aiseed-dev/office/blob/main/flet-office/CHANGELOG.ja.md)

## 0.3.0a3

Released together with officework 0.17.0, and it needs officework 0.17 or later (officework 0.16 does not have the code). Publish officework 0.17 on PyPI first, then this package: the publishing workflow installs the built wheel, which pulls officework 0.17 from PyPI.

- `Doc`, `Sheet` and `Form` are now the same controls as those of `officework.flet`, and the code that draws the pages lives in officework (`officework/_flet_draw.py`, `_flet_fonts.py`, `_flet_dates.py`, `_flet_view.py`). This package only gives them under the name `flet_office`: `pip install flet-office` and `from flet_office import Doc, Sheet, Form` work as before.
- A control looks at the window when it is placed on the page. In Flet's own window (`ft.run`) it works as in 0.3.0a2. In the aiseed office window (a program started with `officework.flet.run`) `Doc` and `Sheet` are the editable spreadsheet and document of aiseed office, and `Form` is drawn as pages, with the pale-blue fields, that take typing, as in Flet's own window (aiseed office now draws Flet's `Stack` and `flet.canvas.Canvas`, which the pages are made of, and `GestureDetector`, `KeyboardListener` and `FilePicker`). Before, a control of this package in that window was shown as a dashed box with "Stack(未対応)".
- One list of arguments. `read_only`, `pages`, `history`, `ribbon`, `sheet`, `watch`, `show_headers`, `show_grid`, `on_change`, `on_select` and `on_warning` of `officework.flet` are accepted here and work in the aiseed office window only; `scroll` and `spacing` of `Doc` and `Sheet` work in Flet's own window only (`show_fields` and `Form`'s `on_change(name, value)` work in both). `src` can be left out (an empty document or workbook). `save(path)` returns the path, which can also be awaited.
- The tests of the drawing code moved with it: `pysheet/test_flet_draw.py`, and `pysheet/test_flet_windows.py` for the two windows.

## 0.3.0a2

Released together with officework 0.15.0. It still needs officework 0.14 or later, and the code of the package is the same as in 0.3.0a1.

- The page on PyPI shows a picture of an app made with flet-office, and links to [What flet-office is](https://github.com/aiseed-dev/office/blob/main/docs/en/flet-office-intro.adoc), a new page that explains Flet and this package in pictures for people who have not used Flet. It also shows the two ways to put documents into a Flet app: the controls of this package, and `officework.flet` with the app's own editing (whose `Sheet` and `Doc` can show the ribbon from officework 0.15).

## 0.3.0a1

Released together with officework 0.14.0, and it needs officework 0.14 or later. The code of the package is the same as in 0.2.0a2; what changes comes from the engine.

- A document whose font the machine replaces is drawn in the font the engine laid it out in. With officework 0.13 the engine's list named another font file when the layout had marked the font's name (half-width letters, bold), and every line was drawn about one point too high. A form in MS Mincho, laid out in Ume Mincho, differed from the engine's own picture in 3.65% of the pixels, and differs in 0.90% now. This was the known problem of 0.2.0a2.
- A sheet that holds a large table (`ws.write_df(df, large_table=True)` in officework 0.14) is shown by `Sheet` as its printed pages, like any other sheet. A table of 280 rows saved as `.sheet.adoc` with its Parquet file was shown: 8 pages, and the first two differ from the engine's picture in 0.52% and 0.71% of the pixels.
- Checked on Debian 13 in the window of Flet 1.1.0 with the engine built from the source of 0.14.0: 4 documents and 3 workbooks of government offices compared with the engine's picture (0.17% to 0.90% of the pixels), and steps 1 to 5 of the workshop with real clicks and keys.

## 0.2.0a2

It needs officework 0.13 or later, as before. It was checked with officework 0.13.2.

- A line is drawn at least one pixel wide. Forms rule their boxes with lines of 0.12 point, which the print shows and the window drew as a pale trace. With the invoice form of a prefecture, the window and the engine's own picture differed in 0.90% of the pixels before and in 0.29% after.
- Real forms were shown in the window and compared with the engine's own picture: 8 documents and 7 workbooks that government offices, a university and public bodies publish, on Debian 13 with Flet 1.1.0. The pictures differ in 0.17% to 1.21% of the pixels.
- A workshop text and its files are in the repository: an app that issues invoices from a ledger, in six steps ([flet-workshop.adoc](https://github.com/aiseed-dev/office/blob/main/docs/en/flet-workshop.adoc)).

Known, and fixed in the engine after officework 0.13.2, not in this package: a document whose font the machine replaces is drawn about one point too high when the layout marked the font's name (half-width letters, bold). The engine's list named another font file for such a document (a form in MS Mincho, laid out in Ume Mincho: 3.65% of the pixels differed, and 0.90% with the fixed engine).

## 0.2.0a1

Released together with officework 0.13.0, and it needs officework 0.13 or later.

- A date field of a `Form` has a calendar, and a picture field the file dialog of the system. A click on the right end of the field opens it. The icon of the button is shown next to the open box of the field, and on a picture field also with the pale blue marks. A picture in the folder of the data file, or below it, is written as its path from that folder; a picture from elsewhere as its full path.
- A long document is drawn only near the visible part also when the page scrolls (`page.scroll`) or a `Column` with `scroll` around the control scrolls. Before, this was done only when the control scrolled by itself. A document of 38 pages on a page that scrolls took 0.07 seconds to draw, and the Flet window gained about 230 MB; with every page drawn it takes 1.1 seconds and about 400 MB. An `on_scroll` handler of the app is still called.
- The pages are laid out by the engine of officework 0.13, so they follow its changes in vertical text boxes, vertical sections and rotated cell text.
- Vertical writing (a letter, a section, a text box, a table cell) and rotated cell text were compared with the engine's own picture, on Linux in the window of Flet 1.1.0. The pictures differ in 0.01% to 0.17% of the pixels.
- The calendar and the file dialog were checked with clicks and keys on Linux (Flet 1.1.0) and on Windows 11 (Flet 1.1.4); the drawing while the page scrolls on Linux.
- The look of the sample form (`examples/kaigyou.tmpl.adoc`) names its font once, in the default style. officework 0.13 reads that font; 0.12 did not.

## 0.1.0a1

The first version. It needs officework 0.12 or later and Flet 1.0 or later.

- `Doc` shows the pages of a document (docx, odt, adoc). `Sheet` shows the printed pages of a workbook (xlsx, ods, csv). Both draw the layout of the officework engine on Flet's own Canvas, so the screen and the PDF have the same line breaks and positions.
- `Form` shows a form filled from data, and the user writes into its fields.
  - A click on a field opens an input box as large as the field. Enter or a click outside writes the value; the form is filled again and drawn again.
  - Tab writes the value and opens the next field, Shift+Tab the field before, Esc closes the box and writes nothing.
  - A date may be typed as `2026-09-05`, `2026/9/5`, `2026年9月5日`, `令和8年9月5日` or `R8.9.5`; it is written as `2026-09-05`. A text that is not a date is not written, and the box stays open with a red border.
  - A field that is a choice opens a list of its options; a click on an option writes it, and the last row clears the choice.
  - Every field has a pale blue mark on the screen (`show_fields=False` turns the marks off). The marks are not in the saved file.
  - A value that did not change is not written, and `on_change` is not called.
- The fonts the engine chose for the layout are loaded by Flet from their files; the program registers nothing. A font that is a later one in a font collection (.ttc) is written once as a file of its own in the user's cache folder, because Flet loads only the first font of a collection.
- A control that scrolls by itself (`scroll=...`, `expand=True`) draws only the pages near the visible part. A document of 38 pages then took 0.07 seconds to draw, against 1.4 seconds for all pages.
- Two examples run as they are, `examples/form.py` and `examples/view.py`, with a sample form, its data and a sample document next to them.
- Checked on Linux in the window of Flet 1.1.0 and on Windows 11 in the window of Flet 1.1.4: the pages against the engine's own picture, the form with clicks and keys. With Flet 1.0.4 only the tests that need no window were run. macOS has not been checked.
