"""Reads the date a person typed into a form's date field."""

import datetime
import re
import unicodedata

# The year of the era is added to this to get the Gregorian year
_ERAS = {"令和": 2018, "平成": 1988, "昭和": 1925, "大正": 1911, "明治": 1867}
_LETTERS = {"R": 2018, "H": 1988, "S": 1925, "T": 1911, "M": 1867}

_PLAIN = re.compile(r"(\d{4})[-/.](\d{1,2})[-/.](\d{1,2})")
_KANJI = re.compile(r"(\d{4})年(\d{1,2})月(\d{1,2})日?")
_ERA = re.compile(r"(令和|平成|昭和|大正|明治)(元|\d{1,2})年(\d{1,2})月(\d{1,2})日?")
_LETTER = re.compile(r"([RHSTM])(\d{1,2})[-/.](\d{1,2})[-/.](\d{1,2})", re.IGNORECASE)


def read_date(text):
    """The date a person typed, as "YYYY-MM-DD"; "" for an empty text; None when it is not a date."""
    s = re.sub(r"\s+", "", unicodedata.normalize("NFKC", text or ""))
    if not s:
        return ""
    if m := _PLAIN.fullmatch(s) or _KANJI.fullmatch(s):
        y, mon, d = m.groups()
    elif m := _ERA.fullmatch(s):
        era, n, mon, d = m.groups()
        y = _ERAS[era] + (1 if n == "元" else int(n))
    elif m := _LETTER.fullmatch(s):
        era, n, mon, d = m.groups()
        y = _LETTERS[era.upper()] + int(n)
    else:
        return None
    try:
        date = datetime.date(int(y), int(mon), int(d))
    except ValueError:
        return None
    return f"{date.year:04d}-{date.month:02d}-{date.day:02d}"
