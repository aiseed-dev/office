"""Add a drop-down list (data validation) and a whole-number rule.

Writes <out>/07_validation_list.xlsx (sheet "申込").
"""
import sys
from openpyxl import Workbook
from openpyxl.worksheet.datavalidation import DataValidation

out = sys.argv[1]
wb = Workbook()
ws = wb.active
ws.title = "申込"
ws.append(["氏名", "区分", "人数"])
dv = DataValidation(type="list", formula1='"会員,一般,学生"', allow_blank=True)
dv.error = "一覧から選んでください"
dv.errorTitle = "入力エラー"
dv.prompt = "区分を選びます"
dv.promptTitle = "区分"
ws.add_data_validation(dv)
dv.add("B2:B20")
dn = DataValidation(type="whole", operator="between", formula1="1", formula2="10")
dn.error = "1 から 10 の整数で入力してください"
ws.add_data_validation(dn)
dn.add("C2:C20")
ws.append(["山田花子", "会員", 2])
wb.save(f"{out}/07_validation_list.xlsx")
