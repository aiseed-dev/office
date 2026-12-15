"""Add conditional formatting: a cell-is rule, a formula rule and a color scale.

Writes <out>/08_conditional_format.xlsx (sheet "成績").
"""
import sys
from openpyxl import Workbook
from openpyxl.formatting.rule import CellIsRule, ColorScaleRule, FormulaRule
from openpyxl.styles import Font, PatternFill

out = sys.argv[1]
wb = Workbook()
ws = wb.active
ws.title = "成績"
ws.append(["氏名", "点数", "前回"])
for row in [("山田", 92, 80), ("佐藤", 58, 70), ("鈴木", 75, 75), ("高橋", 41, 60)]:
    ws.append(row)
red = PatternFill("solid", bgColor="FFC7CE", fgColor="FFC7CE")
ws.conditional_formatting.add(
    "B2:B5", CellIsRule(operator="lessThan", formula=["60"], fill=red,
                        font=Font(color="9C0006")))
ws.conditional_formatting.add(
    "C2:C5", FormulaRule(formula=["C2<B2"], font=Font(bold=True, color="006100")))
ws.conditional_formatting.add(
    "B2:B5", ColorScaleRule(start_type="min", start_color="FFFFFF",
                            end_type="max", end_color="63BE7B"))
wb.save(f"{out}/08_conditional_format.xlsx")
