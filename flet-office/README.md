# flet-office

Documents and spreadsheets as parts of a Flet app. The pages are drawn exactly as they print, by the [officework](https://github.com/aiseed-dev/office) engine.

![An app with a list of contracts at the left and an invoice form at the right](https://raw.githubusercontent.com/aiseed-dev/office/main/docs/images/flet-office/app.png)

New to Flet? [What flet-office is](https://github.com/aiseed-dev/office/blob/main/docs/en/flet-office-intro.adoc) explains Flet and this package in pictures (日本語: [flet-office とは](https://github.com/aiseed-dev/office/blob/main/docs/ja/flet-office-intro.adoc)).

The controls are the ones of `officework.flet`, and the code is in the officework package (0.17 or later); this package gives them under the name `flet_office`. The package is written in Python only. It uses Flet's own Canvas, Stack, Container and TextField, so `flet build` needs nothing extra.

It has been checked on Linux and on Windows 11, in Flet's desktop window.

## Install

    pip install flet-office

Pillow is optional. It is used only to cut a stretched picture to its clip: `pip install "flet-office[pillow]"`.

## The three controls

`Doc` shows the pages of a document (docx, odt, adoc). `Sheet` shows the printed pages of a workbook (xlsx, ods, csv). `Form` fills a form with data and lets the user write into its fields.

```python
import flet as ft
from flet_office import Doc, Sheet, Form

def main(page: ft.Page):
    page.scroll = ft.ScrollMode.AUTO
    page.add(Doc("notice.docx", zoom=1.2))
    page.add(Sheet("report.xlsx"))
    page.add(Form("resume.xlsx", "data.xlsx", on_change=lambda name, value: print(name, value)))

ft.run(main)
```

A long document is drawn only near the visible part: when the page scrolls, when a `Column` around the control scrolls, or when the control scrolls by itself (`Doc("manual.docx", scroll=ft.ScrollMode.AUTO, expand=True)`).

Every control has `src`, `zoom` (1 draws one point as one pixel), `spacing`, `reload()`, `page_count` and `save(path)`. `src` is a path or an object opened by officework. `Form` also has `missing` and `data_book`. A `Form` marks its fields in pale blue on the screen (`show_fields=False` turns the marks off), a choice field opens a list of its options, a date field has a calendar and a picture field the file dialog of the system.

The same three controls also work in the aiseed office window (a program started with `run` of `officework.flet`), where `Doc` and `Sheet` are editable and `Form` is drawn as pages whose fields take typing, as in Flet's own window. Each control looks at the window when it is placed on the page, so one program runs in both. What they do in each window is in [docs/en/flet-start.adoc](https://github.com/aiseed-dev/office/blob/main/docs/en/flet-start.adoc) first (日本語: [docs/ja/flet-start.adoc](https://github.com/aiseed-dev/office/blob/main/docs/ja/flet-start.adoc)).

The manual is in the repository: [docs/en/flet-office-manual.adoc](https://github.com/aiseed-dev/office/blob/main/docs/en/flet-office-manual.adoc) (日本語: [docs/ja/flet-office-manual.adoc](https://github.com/aiseed-dev/office/blob/main/docs/ja/flet-office-manual.adoc)).

The repository has two examples that run as they are, with a sample form, its data and a sample document next to them: [flet-office/examples](https://github.com/aiseed-dev/office/tree/main/flet-office/examples) (`python form.py`, `python view.py`).

What changed in each version: [CHANGELOG.md](https://github.com/aiseed-dev/office/blob/main/flet-office/CHANGELOG.md) (日本語: [CHANGELOG.ja.md](https://github.com/aiseed-dev/office/blob/main/flet-office/CHANGELOG.ja.md)).

## Not done yet

- Clips of shapes and the even-odd fill rule of paths.
- The shape of characters with a horizontal scale. Their positions are right.
- macOS, browsers and phones.
- Editing a table as a grid in Flet's own window. Start the program with `run` of `officework.flet` for that: the same `Sheet` is then the grid of aiseed office.

## Licence

AGPL-3.0-or-later.
