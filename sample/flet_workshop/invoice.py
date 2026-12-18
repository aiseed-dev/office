"""The data of one invoice, made from a row of the ledger and the company's data.

Used by steps 3 to 6.
"""
import os

from officework import sheet

HERE = os.path.dirname(os.path.abspath(__file__))
BOXES = 13


def ledger(path=None):
    """The rows of the ledger as dicts, keyed by the headings of its first row"""
    ws = sheet.load_workbook(path or os.path.join(HERE, "工事台帳.xlsx")).active
    rows = [[c.value for c in row] for row in ws.iter_rows()]
    return [dict(zip(rows[0], row)) for row in rows[1:] if row[0]]


def data_for(row):
    """The data book that fills the invoice form for one row of the ledger"""
    data = sheet.Book.open(os.path.join(HERE, "会社.sheet.adoc"))
    for name in ("工事番号", "工事名", "宛先", "請求日"):
        data.set_field(name, str(row[name] or ""))
    for name in ("請負代金額", "前払金受領額"):
        data.set_field(name, f"{int(row[name] or 0):,}")
    set_amount(data, row["今回請求額"])
    return data


def set_amount(data, amount):
    """Writes the amount of this invoice into the data: with commas in the
    breakdown, and one character in each of the 13 boxes (a yen sign, then
    the digits, set at the right). `amount` is a number or a text such as
    7590000 or 7,590,000; a text without digits empties both."""
    digits = "".join(ch for ch in str(amount) if ch.isdigit())
    data.set_field("今回請求額", f"{int(digits):,}" if digits else "")
    text = ("￥" + digits if digits else "").rjust(BOXES)[-BOXES:]
    for i, ch in enumerate(text, 1):
        data.set_field(f"桁{i}", ch.strip())
