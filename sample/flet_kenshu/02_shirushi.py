"""Step 2: put marks into the form, and save it as 請求書.form.xlsx.

    python 02_shirushi.py

A mark is a name in braces. It is the text of the cell where the value goes.
"""
import os

from officework import sheet
from officework.sheet import Alignment, Font, column_index_from_string, get_column_letter

HERE = os.path.dirname(os.path.abspath(__file__))
book = sheet.load_workbook(os.path.join(HERE, "請求書の様式.xlsx"))
ws = book.active


def field(first, last, mark, horizontal="left", size=11):
    """Makes the cells from `first` to `last` one field and writes the mark
    into it. The form is drawn on a grid of narrow cells; a field of one such
    cell would be one character wide on the screen, so the cells the value
    may run over are merged."""
    ws.merge_cells(f"{first}:{last}")
    cell = ws[first]
    cell.value = mark
    cell.font = Font(name="ＭＳ Ｐ明朝", size=size)
    cell.alignment = Alignment(horizontal=horizontal, vertical="center")


# The fields of the form, and the mark for each
field("Z7", "AL7", "{請求日.元号}{請求日.和暦年}年{請求日.月}月{請求日.日}日", horizontal="right", size=12)
field("B9", "T9", "{宛先}　様", size=14)
field("I13", "T13", "　（{郵便番号}）")
field("I15", "AI15", "{住所}")
field("I17", "AI17", "{氏名}")
field("I19", "AI19", "{電話番号}")
field("C22", "J22", "{金融機関}")
field("O22", "T22", "{口座番号}")
field("U22", "AC22", "{口座名義}")
field("I32", "V32", "{工事番号}")
field("I34", "AK34", "{工事名}")

# The amount is written one character in each box: 13 boxes, 桁1 to 桁13.
# A box is two columns wide, so the two cells are merged and the character
# is set in the middle. The last box keeps its second cell: it holds 円
BOXES = "M O Q S U W Y AA AC AE AG AI AK".split()
for i, col in enumerate(BOXES, 1):
    cell = ws[f"{col}30"]
    cell.value = "{桁%d}" % i
    cell.font = Font(name=cell.font.name, size=16)
    if col == BOXES[-1]:
        cell.alignment = Alignment(horizontal="right", vertical="center")
    else:
        right = get_column_letter(column_index_from_string(col) + 1)
        ws.merge_cells(f"{col}30:{right}30")
        cell.alignment = Alignment(horizontal="center", vertical="center")

# The amounts of the breakdown: two rows high in the form, so the cells are
# merged and the number is set at the right
for row, name in ((39, "請負代金額"), (41, "前払金受領額"), (47, "今回請求額")):
    ws[f"M{row}"] = "{%s}" % name
    ws.merge_cells(f"M{row}:AJ{row + 1}")
    ws[f"M{row}"].alignment = Alignment(horizontal="right", vertical="center")

book.save(os.path.join(HERE, "請求書.form.xlsx"))
print("請求書.form.xlsx")
