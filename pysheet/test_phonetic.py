# The phonetic guide (furigana) from Python: `cell.phonetic` and `cell.set_phonetic()` of
# officework.sheet, and `Range.phonetic` and `Range.set_phonetic()` of officework.app.sheet.
# The part that needs the reading dictionary runs only when it is installed.
#
# By hand:
#   OFFICEWORK_YOMI=/mnt/hdd2/officework/mozc/out/officework-yomi.bin .venv/bin/python pysheet/test_phonetic.py
import os
import sys
import tempfile

import officework
from officework import sheet as ow


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


wb = ow.Workbook()
ws = wb.active
ws["A1"] = "斎藤"
ws["A2"] = 42
ws["A3"] = "sato"
c = ws["A1"]

# A cell with no reading: nothing to show
check(c.phonetic.text is None, c.phonetic.text)
check(c.phonetic.visible is False, "visible before a reading")
check(c.phonetic.character_type == "katakana", c.phonetic.character_type)
check(c.phonetic.alignment == "left", c.phonetic.alignment)
check(c.phonetic.font.size is None, c.phonetic.font.size)

# Showing needs a reading
try:
    c.phonetic.visible = True
except ValueError as e:
    check("no reading" in str(e), str(e))
else:
    check(False, "visible without a reading was accepted")
# A number has no guide
try:
    ws["A2"].phonetic.text = "ヨン"
except ValueError as e:
    check("no text" in str(e), str(e))
else:
    check(False, "a reading on a number was accepted")
check(ws["A2"].phonetic.text is None, "a number answers None")

c.phonetic.text = "サイトウ"
c.phonetic.visible = True
check(c.phonetic.text == "サイトウ", c.phonetic.text)
check(c.phonetic.visible is True, "visible")
c.phonetic.character_type = "hiragana"
c.phonetic.alignment = "center"
c.phonetic.font.size = 7.5
c.phonetic.font.name = "Yu Gothic"
c.phonetic.font.bold = True
c.phonetic.font.color = (255, 0, 0)
check(c.phonetic.character_type == "hiragana", "character_type")
check(c.phonetic.alignment == "center", "alignment")
check(c.phonetic.font.size == 7.5, c.phonetic.font.size)
check(c.phonetic.font.name == "Yu Gothic", c.phonetic.font.name)
check(c.phonetic.font.bold is True and c.phonetic.font.italic is False, "bold/italic")
check(c.phonetic.font.color == (255, 0, 0), c.phonetic.font.color)
try:
    c.phonetic.character_type = "kanji"
except ValueError:
    pass
else:
    check(False, "an unknown character type was accepted")

# It is saved in the file and read again
d = tempfile.mkdtemp(prefix="ow-phonetic-")
path = os.path.join(d, "p.xlsx")
wb.save(path)
c2 = ow.load_workbook(path).active["A1"]
check(c2.phonetic.text == "サイトウ", c2.phonetic.text)
check(c2.phonetic.visible is True, "visible after saving")
check(c2.phonetic.character_type == "hiragana", c2.phonetic.character_type)
check(c2.phonetic.alignment == "center", c2.phonetic.alignment)
check(c2.phonetic.font.size == 7.5 and c2.phonetic.font.name == "Yu Gothic", c2.phonetic.font)

# The row follows the guide: taller by a line of the guide's font, as the file gave it
# without customHeight; hiding the guide gives the height back
ws2 = ow.Workbook().active
ws2["A1"] = "斎藤"
base = ws2.row_dimensions[1].height
ws2["A1"].phonetic.text = "サイトウ"
check(ws2.row_dimensions[1].height == base, "a hidden guide changes no height")
ws2["A1"].phonetic.visible = True
tall = ws2.row_dimensions[1].height
check(tall is not None and (base is None or tall > base), f"the row did not grow: {base} -> {tall}")
ws2["A1"].phonetic.font.size = 20
taller = ws2.row_dimensions[1].height
check(taller > tall, f"a larger guide did not grow the row: {tall} -> {taller}")
ws2["A1"].phonetic.visible = False
check(ws2.row_dimensions[1].height == base, f"the row did not come back: {base} -> {ws2.row_dimensions[1].height}")
# A row with a height of its own stays
ws2.row_dimensions[2].height = 30
ws2["A2"] = "田中"
ws2["A2"].phonetic.text = "タナカ"
ws2["A2"].phonetic.visible = True
check(ws2.row_dimensions[2].height == 30, "a row with its own height changed")

# The reading of the dictionary
if officework._sheet.yomi_path() is None:
    try:
        ws["A1"].set_phonetic()
    except RuntimeError as e:
        check("not installed" in str(e), str(e))
    else:
        check(False, "no error without the dictionary")
    print("the reading dictionary is not installed: only the error was checked")
else:
    wb = ow.Workbook()
    ws = wb.active
    ws["A1"] = "日本語"
    ws["A2"] = "かな"
    ws["A3"] = 5
    check(ws["A1"].set_phonetic(show=True) is True, "set_phonetic")
    check(ws["A1"].phonetic.text == "ニホンゴ", ws["A1"].phonetic.text)
    check(ws["A1"].phonetic.visible is True, "show=True")
    check(ws["A2"].set_phonetic() is False, "a text with no kanji gets none")
    check(ws["A3"].set_phonetic() is False, "a number gets none")
    ws["A1"].phonetic.text = "ニッポンゴ"
    check(ws["A1"].set_phonetic(overwrite=False) is False, "overwrite=False keeps the reading")
    check(ws["A1"].phonetic.text == "ニッポンゴ", ws["A1"].phonetic.text)
    check(ws["A1"].set_phonetic() is True and ws["A1"].phonetic.text == "ニホンゴ", "overwrite")
    print("the readings of the dictionary were checked")
print("ok")
