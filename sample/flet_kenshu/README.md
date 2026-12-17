# flet_kenshu — the files of the workshop

A workshop in six steps: a company issues its invoices to a prefecture from its ledger of contracts, with Flet and flet-office. The text of the workshop is [docs/en/flet-workshop.adoc](../../docs/en/flet-workshop.adoc) (日本語: [docs/ja/flet-workshop.adoc](../../docs/ja/flet-workshop.adoc)).

| File | What it is |
|---|---|
| `請求書の様式.xlsx` | The invoice form, as it was published (see below) |
| `工事台帳.xlsx` | The ledger of contracts. The contracts are made up. `make_daichou.py` writes it again |
| `会社.sheet.adoc` | The data of the company. The company is made up |
| `kakunin.py` | Checks that the machine is ready. Opens no window |
| `01_miru.py` | Step 1: show the form in a window, as it prints |
| `02_shirushi.py` | Step 2: put marks into the form and save it as `請求書.form.xlsx` |
| `03_umeru.py` | Step 3: fill the form from the ledger and save a PDF |
| `04_gamen.py` | Step 4: the filled form in a window; the user writes into its fields |
| `05_daichou.py` | Step 5: choose a contract from the ledger, see its invoice, save PDFs |
| `06_henshu.py` | Step 6: edit the ledger in the aiseed office window and make the invoices from it |
| `seikyu.py` | Makes the data of one invoice from a row of the ledger. Steps 3 to 6 use it |

## The invoice form

`請求書の様式.xlsx` is 「請求書(様式例)(工事)」 of Hokkaido Prefecture, unchanged. It is used under the terms of the prefecture's website, which ask for the source to be named and for changes to be stated.

- Source: 北海道のホームページ (https://www.pref.hokkaido.lg.jp/)
- Terms: https://www.pref.hokkaido.lg.jp/site-info/sitepolicy.html
- `請求書.form.xlsx`, which step 2 writes, is that form changed: marks are written into its cells and some cells are merged.
