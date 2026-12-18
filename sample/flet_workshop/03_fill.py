"""Step 3: fill the form from the ledger and save a PDF. No window is opened.

    python 03_fill.py
"""
import os

from officework import sheet

from invoice import HERE, data_for, ledger

form = sheet.Book.open(os.path.join(HERE, "請求書.form.xlsx"))
row = ledger()[0]                       # the first contract of the ledger
filled = sheet.Book.fill(form, data_for(row))
print("names the data does not have:", filled.missing)
out = os.path.join(HERE, f"請求書-{row['工事番号']}.pdf")
filled.save(out)
print(out)
