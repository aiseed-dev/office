# add_pivot writes the pivot table of SpreadsheetML (ECMA-376 Part 1, 18.10), and a table that
# was read and not changed is saved as it was
import os
import tempfile
import zipfile

from officework import sheet

folder = tempfile.mkdtemp()
out = os.path.join(folder, "pivot.xlsx")
wb = sheet.Workbook()
ws = wb.active
for r in [["部署", "係", "金額"], ["営業", "一", 100], ["営業", "二", 50], ["総務", "一", 30]]:
    ws.append(r)
size = ws.add_pivot("A1:C4", "E1", ["部署", "係"], "金額", subtotals=True,
                    grand_label="総計", subtotal_label="{} 小計")
assert size == (7, 3), size
wb.save(out)
with zipfile.ZipFile(out) as z:
    names = z.namelist()
    assert "xl/joPivot.xml" not in names, names
    table = z.read("xl/pivotTables/pivotTable1.xml").decode()
    assert 'ref="E1:G7"' in table and 'grandTotalCaption="総計"' in table, table
    assert "xl/pivotCache/pivotCacheRecords1.xml" in names, names
again = os.path.join(folder, "again.xlsx")
sheet.load_workbook(out).save(again)
with zipfile.ZipFile(out) as a, zipfile.ZipFile(again) as b:
    for n in a.namelist():
        if "pivot" in n:
            assert a.read(n) == b.read(n), n
print("ok")
