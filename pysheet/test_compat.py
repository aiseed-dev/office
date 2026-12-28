# 互換層の適合検査 — **書きは定義どおり動作するか**(2026-08-12 発注者確定の合否線)。
#
# 本家(openpyxl / python-docx)が .venv に居れば、同じ手順を両方で動かして
# **結果そのものを突き合わせる**。居なければその節は飛ばす(無いのに失敗と言わない)。
# xlwings は Excel が無いと動かないので、参照の算術は文書の定義値と照合する。
#
# 手で回すなら:
#   .venv/bin/python pysheet/test_compat.py
import os
import sys
import tempfile

from officework import sheet as office_sheet


def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)


# =============================================================== openpyxl の口
try:
    import openpyxl
except ImportError:
    openpyxl = None
    print("openpyxl が無いので突き合わせは飛ばした", file=sys.stderr)

b = office_sheet.Book()
s = b[0]

# --- 空のシートの端(openpyxl の定義: 空でも 1 と "A1:A1")---------------------
check(s.max_row == 1 and s.max_column == 1, f"空の max が 1 でない: {s.max_row},{s.max_column}")
check(s.min_row == 1 and s.min_column == 1, "空の min が 1 でない")
check(s.dimensions == "A1:A1", f"空の dimensions: {s.dimensions}")

# --- append: 使われている範囲の次の行へ。dict は列を選んで書く ------------------
s.append([1, 2])
s.append({"B": 9})          # 列の字で
s.append({3: "う"})         # 列の番号(1起点)でも
check(s["A1"].value == 1 and s["B1"].value == 2, f"append の1行目: {s['A1'].value},{s['B1'].value}")
check(s["B2"].value == 9, f"append の dict(字): {s['B2'].value}")
check(s["C3"].value == "う", f"append の dict(番号): {s['C3'].value}")
check(s.dimensions == "A1:C3", f"append 後の dimensions: {s.dimensions}")

# --- cell(row, column, value=): 書いて、札(座標)が openpyxl と同じ形 ----------
c = s.cell(row=2, column=3, value=7)
check(s["C2"].value == 7, "cell(value=) が書けていない")
check(c.coordinate == "C2" and c.column_letter == "C" and c.col_idx == 3,
      f"Cell の札: {c.coordinate},{c.column_letter},{c.col_idx}")
check(c.data_type == "n", f"数の data_type: {c.data_type}")
check(c.offset(row=1, column=-2).coordinate == "A3", "offset の算術")
check(c.parent is s, "Cell.parent がシートに戻らない")
s["D1"] = "=A1+B1"
check(s.cell(row=1, column=4).data_type == "f", "式の data_type が 'f' でない")
check(s.cell(row=3, column=3).data_type == "s", "字の data_type が 's' でない")

# --- iter_rows / iter_cols / rows / columns ------------------------------------
got = [[cc.coordinate for cc in row] for row in s.iter_rows(min_row=1, max_row=2, max_col=2)]
check(got == [["A1", "B1"], ["A2", "B2"]], f"iter_rows の座標: {got}")
got = list(s.iter_rows(min_row=1, max_row=1, max_col=2, values_only=True))
check(got == [(1, 2)], f"iter_rows(values_only): {got}")
got = [[cc.coordinate for cc in col] for col in s.iter_cols(min_col=2, max_col=3, max_row=2)]
check(got == [["B1", "B2"], ["C1", "C2"]], f"iter_cols の座標: {got}")
check(len(list(s.rows)) == s.max_row, "rows が max_row と食い違う")
check(len(list(s.columns)) == s.max_column, "columns が max_column と食い違う")

# --- Workbook の口 --------------------------------------------------------------
check(b.sheetnames == b.sheet_names, "sheetnames が sheet_names と食い違う")
ws2 = b.create_sheet()
check(ws2.title in b.sheetnames, "create_sheet の既定の名前が一覧に無い")
check(b.index(ws2) == len(b) - 1, "index(ws) が末尾を指さない")
check(ws2.parent is b, "parent がブックに戻らない")
check([w.title for w in b.worksheets] == b.sheetnames, "worksheets の並び")
check(b.active.title == b.sheetnames[0], "active が先頭でない")
check(ws2.title in b and "居ない名前" not in b, "in(__contains__)が効かない")
b.close()  # 何もしないが、呼べること

# --- insert_rows / delete_rows / insert_cols / delete_cols(amount つき)--------
# openpyxl と同じ手順を並べて動かし、**盤面の値が同じになるか**を見る
if openpyxl is not None:
    def grid(rows, cols, at):
        return [[at(i, j) for j in range(1, cols + 1)] for i in range(1, rows + 1)]

    wb_o = openpyxl.Workbook()
    ws_o = wb_o.active
    b_j = office_sheet.Book()
    ws_j = b_j[0]
    for i in range(1, 4):
        for j in range(1, 4):
            ws_o.cell(row=i, column=j, value=i * 10 + j)
            ws_j.cell(row=i, column=j, value=i * 10 + j)
    for ws in (ws_o, ws_j):
        ws.insert_rows(2, amount=2)
        ws.delete_rows(1)
        ws.insert_cols(2, amount=1)
        ws.delete_cols(4, amount=2)
    g_o = grid(4, 2, lambda i, j: ws_o.cell(row=i, column=j).value)
    g_j = grid(4, 2, lambda i, j: ws_j.cell(row=i, column=j).value)
    check(g_o == g_j, f"行・列の出し入れが openpyxl と食い違う:\n  本家 {g_o}\n  うち {g_j}")

    # --- 定数(19個)は openpyxl の実物と同じ値 --------------------------------
    from openpyxl.worksheet.worksheet import Worksheet as _W
    for n in dir(_W):
        if n.split("_")[0] in ("BREAK", "ORIENTATION", "PAPERSIZE", "SHEETSTATE"):
            check(getattr(office_sheet.Sheet, n) == getattr(_W, n),
                  f"定数 {n} が openpyxl と違う")

    # --- 書いた物を本家が読めるか(定義どおりの何よりの証拠)--------------------
    with tempfile.TemporaryDirectory() as t:
        out = os.path.join(t, "gokan.xlsx")
        b2 = office_sheet.Book()
        s2 = b2[0]
        s2.append(["品名", "数", "単価", "金額"])
        s2.append(["ザボガードF", 4, 125000, "=B2*C2"])
        b2.save(out)
        r = openpyxl.load_workbook(out)
        rs = r.active
        check(rs["A1"].value == "品名" and rs["B2"].value == 4,
              "うちが書いた値を openpyxl が読めない")
        check(rs["D2"].value == "=B2*C2", "うちが書いた式を openpyxl が読めない")
        rv = openpyxl.load_workbook(out, data_only=True).active
        check(rv["D2"].value == 500000,
              f"うちが書き込んだ計算済みの値(openpyxl 自身は作れない物): {rv['D2'].value}")

        # **本家が作った字入りのブックを、うちが保存し直しても本家が読める。**
        # openpyxl の原本は共有文字列の関係を持たないので、持ち越しだけだと
        # 索引が外れて開けなくなっていた(2026-08-13 に踏んで直した)
        out_ss = os.path.join(t, "ss_roundtrip.xlsx")
        wb_ss = openpyxl.Workbook()
        ws_ss = wb_ss.active
        ws_ss.append(["品名", "金額"])
        ws_ss.append(["ザボガードF", 125000])
        wb_ss.save(out_ss)
        b_ss = office_sheet.Book.open(out_ss)
        out_ss2 = os.path.join(t, "ss_roundtrip_out.xlsx")
        b_ss.save(out_ss2)
        r_ss = openpyxl.load_workbook(out_ss2).active
        check(r_ss["A1"].value == "品名" and r_ss["A2"].value == "ザボガードF",
              f"字が往復しない(共有文字列の関係): {r_ss['A1'].value!r}")

        # 逆向き: 本家が書いた物をうちが読めるか
        out2 = os.path.join(t, "opx.xlsx")
        wb3 = openpyxl.Workbook()
        ws3 = wb3.active
        ws3.append([1, "あ", True])
        wb3.save(out2)
        b3 = office_sheet.Book.open(out2)
        s3 = b3[0]
        check(s3["A1"].value == 1 and s3["B1"].value == "あ" and s3["C1"].value is True,
              "openpyxl が書いた物をうちが読めない")

# (第1歩では title の代入と create_sheet(index=) は「正直に断る」だったが、
#  第2歩でエンジンに書き口が入った — 下の第2歩の節で本式に検査する)

# --- 書式の書き: うちが書いた書式を本家が読める(定義どおりの何よりの証拠)------
if openpyxl is not None:
    with tempfile.TemporaryDirectory() as t:
        out = os.path.join(t, "fmt.xlsx")
        bf = office_sheet.Book()
        sf = bf[0]
        c = sf.cell(1, 1, value="題")
        c.font = office_sheet.Font(bold=True, size=14, color="FF0000")
        c.border = office_sheet.Border(
            top=office_sheet.Side("thin"),
            bottom=office_sheet.Side("double", office_sheet.Color("0070C0")),
        )
        c.fill = office_sheet.PatternFill("solid", fgColor="FFFF00")
        c.alignment = office_sheet.Alignment(
            horizontal="center", vertical="center", wrap_text=True
        )
        sf["B1"] = 45000
        sf.cell(1, 2).number_format = "yyyy/mm/dd"
        check(sf.cell(1, 2).is_date, "日付の表示形式なのに is_date が False")
        check(not sf.cell(1, 1).is_date, "字のセルまで is_date が True")
        bf.save(out)

        rc = openpyxl.load_workbook(out).active["A1"]
        check(rc.font.bold and rc.font.size == 14, f"font が本家で読めない: {rc.font}")
        check((rc.font.color.rgb or "").endswith("FF0000"), f"文字色: {rc.font.color}")
        check(rc.border.top.style == "thin" and rc.border.bottom.style == "double",
              f"罫線: {rc.border.top.style},{rc.border.bottom.style}")
        check((rc.border.bottom.color.rgb or "").endswith("0070C0"),
              f"罫線の色: {rc.border.bottom.color}")
        check(rc.fill.patternType == "solid"
              and (rc.fill.fgColor.rgb or "").endswith("FFFF00"),
              f"塗り: {rc.fill.patternType},{rc.fill.fgColor}")
        check(rc.alignment.horizontal == "center"
              and rc.alignment.vertical == "center" and rc.alignment.wrap_text,
              f"揃え: {rc.alignment}")
        rb = openpyxl.load_workbook(out).active["B1"]
        check(rb.number_format == "yyyy/mm/dd", f"表示形式: {rb.number_format}")

        # --- 字下げ(indent): 日本の帳票の項目の階層 ---------------------------
        # **書式を触っても消えない**(2026-08-13 に踏んだ穴。据え置きの破れ)
        out_i = os.path.join(t, "indent.xlsx")
        from openpyxl.styles import Alignment as OAlign2
        wb_i = openpyxl.Workbook()
        ws_i = wb_i.active
        ws_i["A1"] = "大項目"
        ws_i["A2"] = "小項目"
        ws_i["A2"].alignment = OAlign2(indent=2)
        wb_i.save(out_i)
        b_i = office_sheet.Book.open(out_i)
        c_i = b_i[0].cell(2, 1)
        check(c_i.alignment.indent == 2, f"本家の字下げが読めない: {c_i.alignment.indent}")
        c_i.font = office_sheet.Font(bold=True)   # **書式を触る**
        check(c_i.alignment.indent == 2, "書式を触ったら字下げが消えた")
        b_i[0].cell(3, 1).value = "孫項目"
        b_i[0].cell(3, 1).alignment = office_sheet.Alignment(indent=4)
        out_i2 = os.path.join(t, "indent_out.xlsx")
        b_i.save(out_i2)
        r_i = openpyxl.load_workbook(out_i2).active
        check(r_i["A2"].alignment.indent == 2 and r_i["A2"].font.bold,
              f"往復で字下げが消えた: {r_i['A2'].alignment.indent}")
        check(r_i["A3"].alignment.indent == 4,
              f"うちが付けた字下げを本家が読めない: {r_i['A3'].alignment.indent}")

        # 逆向き: 本家が書いた書式をうちが読める
        out2 = os.path.join(t, "fmt_opx.xlsx")
        from openpyxl.styles import (Alignment as OAlign, Border as OBorder,
                                     Font as OFont, PatternFill as OFill,
                                     Side as OSide)
        wb4 = openpyxl.Workbook()
        ws4 = wb4.active
        oc = ws4["A1"]
        oc.value = "題"
        oc.font = OFont(bold=True, size=12, color="00B050")
        oc.border = OBorder(left=OSide(style="medium"))
        oc.fill = OFill("solid", fgColor="D9D9D9")
        oc.alignment = OAlign(horizontal="right", wrap_text=True)
        oc.number_format = "#,##0"
        wb4.save(out2)

        b5 = office_sheet.Book.open(out2)
        d = b5[0].fmt("A1")
        check(d.get("bold") and d.get("size") == 12.0, f"本家の font がうちで読めない: {d}")
        check(d.get("color") == "00B050", f"本家の文字色: {d.get('color')}")
        check(d.get("border_left", (None,))[0] == "medium", f"本家の罫線: {d}")
        check(d.get("fill") == "D9D9D9", f"本家の塗り: {d.get('fill')}")
        check(d.get("horizontal") == "right" and d.get("wrap"), f"本家の揃え: {d}")
        check(d.get("number_format") == "#,##0", f"本家の表示形式: {d}")
        # openpyxl の実物の入れ物をそのまま代入しても効く(属性名で受ける)
        c5 = b5[0].cell(2, 1)
        c5.font = OFont(italic=True)
        check(b5[0].fmt("A2").get("italic"), "openpyxl の Font の代入が効かない")

# --- セルの comment / hyperlink / protection(模型に既にある物の口)------------
if openpyxl is not None:
    with tempfile.TemporaryDirectory() as t:
        bc = office_sheet.Book()
        sc = bc[0]
        sc["A1"] = "確認"
        c1 = sc.cell(1, 1)
        c1.comment = "ここを見る"
        c1.hyperlink = "https://example.jp/"
        c1.protection = office_sheet.Protection(locked=False)
        check(c1.comment.text == "ここを見る", f"comment: {c1.comment}")
        check(c1.hyperlink.target == "https://example.jp/", f"hyperlink: {c1.hyperlink}")
        check(c1.protection.locked is False, f"protection: {c1.protection}")
        out_c = os.path.join(t, "cell_extras.xlsx")
        bc.save(out_c)

        rc2 = openpyxl.load_workbook(out_c).active["A1"]
        check(rc2.comment is not None and "ここを見る" in rc2.comment.text,
              f"うちのコメントを本家が読めない: {rc2.comment}")
        check(rc2.hyperlink is not None
              and rc2.hyperlink.target == "https://example.jp/",
              f"うちのリンクを本家が読めない: {rc2.hyperlink}")
        check(rc2.protection.locked is False, "うちの保護を本家が読めない")

        # 逆向き: 本家が書いた物をうちが読める
        from openpyxl.comments import Comment as OComment
        from openpyxl.styles import Protection as OProtection
        wb6 = openpyxl.Workbook()
        ws6 = wb6.active
        ws6["B2"] = 1
        ws6["B2"].comment = OComment("要確認", "甲")
        ws6["B2"].hyperlink = "https://example.jp/b2"
        ws6["B2"].protection = OProtection(locked=False)
        out_c2 = os.path.join(t, "cell_extras_opx.xlsx")
        wb6.save(out_c2)
        b7 = office_sheet.Book.open(out_c2)
        c7 = b7[0].cell(2, 2)
        check(c7.comment is not None and "要確認" in c7.comment.text,
              f"本家のコメント: {c7.comment}")
        check(c7.hyperlink is not None and c7.hyperlink.target.startswith("https://"),
              f"本家のリンク: {c7.hyperlink}")
        check(c7.protection.locked is False, "本家の保護")
        # 本家の Comment の物をそのまま代入しても効く
        c7.comment = OComment("直した", "乙")
        check(c7.comment.text == "直した", "本家の Comment の代入")

# --- move_range: 動かして、外から指す式が付いて動く(上位分)---------------------
if openpyxl is not None:
    def lay(ws, setcell):
        setcell(ws, "A1", 10)
        setcell(ws, "B1", "=A1*2")
        setcell(ws, "D1", "=B1+1")

    bm = office_sheet.Book()
    sm = bm[0]
    lay(sm, lambda w, k, v: w.__setitem__(k, v))
    n = sm.move_range("B1", rows=5)
    check(n == 1, f"動いたセルの数: {n}")
    check(sm.formula("B6") == "=A1*2", f"中の式が勝手に動いた: {sm.formula('B6')}")
    check(sm["B6"].value == 20, "動いた式の答えが違う")
    # **上位分**: 外から指す式が付いて動く(openpyxl は古びたまま)
    check(sm.formula("D1") == "=B6+1", f"外の式が追随しない: {sm.formula('D1')}")
    check(sm["D1"].value == 21, f"追随した式の答え: {sm['D1'].value}")
    check(sm["B1"].value is None, "元の場所が空になっていない")

    # translate=True は本家と同じ定義(中の相対参照がずれる)
    bm2 = office_sheet.Book()
    sm2 = bm2[0]
    lay(sm2, lambda w, k, v: w.__setitem__(k, v))
    sm2.move_range("B1", rows=5, translate=True)
    check(sm2.formula("B6") == "=A6*2", f"translate: {sm2.formula('B6')}")

    # 本家の同じ呼びと突き合わせる(内側の式は同じ結果になる)
    wb_m = openpyxl.Workbook()
    ws_m = wb_m.active
    lay(ws_m, lambda w, k, v: setattr(w[k], "value", v))
    ws_m.move_range("B1", rows=5, translate=True)
    check(ws_m["B6"].value == sm2.formula("B6"),
          f"translate の結果が本家と違う: {ws_m['B6'].value} / {sm2.formula('B6')}")
    # 外の式は本家では古びたまま — うちは追随する(違いを検査で明示)
    check(ws_m["D1"].value == "=B1+1", "(本家の前提の確認)")

    # 紙の外へは動かさない
    try:
        sm.move_range("A1", rows=-5)
        check(False, "紙の外への移動が黙って通った")
    except ValueError:
        pass

# --- グループ化(明細を畳む)と配列式 -------------------------------------------
if openpyxl is not None:
    with tempfile.TemporaryDirectory() as t:
        bg = office_sheet.Book()
        sg = bg[0]
        for i in range(1, 7):
            sg.cell(i, 1, value=i)
        sg.row_dimensions.group(2, 4, outline_level=1)
        sg.row_dimensions.group(5, 6, outline_level=1, hidden=True)  # 畳んだ状態
        sg.column_dimensions.group("B", "C", outline_level=1)
        check([r for r, lv, h in sg.row_groups if lv == 1] == [2, 3, 4, 5, 6],
              f"行グループ: {sg.row_groups}")
        check([h for r, lv, h in sg.row_groups if r == 5] == [True],
              "畳んだ状態が残らない")
        check([c for c, lv, h in sg.column_groups] == ["B", "C"],
              f"列グループ: {sg.column_groups}")
        # 配列式(スピル)は値まで計算されている — openpyxl は式を持つだけ
        sg["C1"] = "=SUM(A1:A3*2)"
        check(sg["C1"].value == 12, f"配列の計算: {sg['C1'].value}")
        out_g = os.path.join(t, "group.xlsx")
        bg.save(out_g)
        rg = openpyxl.load_workbook(out_g).active
        check(rg.row_dimensions[3].outlineLevel == 1,
              f"うちのグループを本家が読めない: {rg.row_dimensions[3].outlineLevel}")
        check(rg.row_dimensions[5].hidden, "畳んだ状態を本家が読めない")
        check(rg.column_dimensions["B"].outlineLevel == 1, "列グループが往復しない")

        # 逆向き: 本家が組んだグループをうちが読む
        wb_g = openpyxl.Workbook()
        wb_g.active["A1"] = 1
        wb_g.active.row_dimensions.group(2, 3, outline_level=2, hidden=True)
        out_g2 = os.path.join(t, "group_opx.xlsx")
        wb_g.save(out_g2)
        s_g2 = office_sheet.Book.open(out_g2)[0]
        check([(r, lv, h) for r, lv, h in s_g2.row_groups] == [(2, 2, True), (3, 2, True)],
              f"本家のグループ: {s_g2.row_groups}")

# --- 列の幅・行の高さ・隠し(帳票の形そのもの)---------------------------------
if openpyxl is not None:
    with tempfile.TemporaryDirectory() as t:
        bw = office_sheet.Book()
        sw = bw[0]
        sw["A1"] = "品名"
        # 指定の無い列は None(openpyxl も同じ — 既定幅は書き出さない)
        check(sw.column_dimensions["A"].width is None,
              f"触っていない列に幅がある: {sw.column_dimensions['A'].width}")
        check(sw.row_dimensions[1].height is None, "触っていない行に高さがある")
        sw.column_dimensions["A"].width = 20.0
        sw.row_dimensions[1].height = 30.0
        sw.column_dimensions["C"].hidden = True
        sw.row_dimensions[3].hidden = True
        check(sw.column_dimensions["A"].width == 20.0,
              f"列幅の読み: {sw.column_dimensions['A'].width}")
        check(sw.row_dimensions[1].height == 30.0, "行の高さの読み")
        check(sw.column_dimensions["C"].hidden and sw.row_dimensions[3].hidden,
              "隠しが残らない")
        # 行に幅・列に高さは無い(黙って別の畑に書かない)
        try:
            sw.row_dimensions[1].width = 5
            check(False, "行に幅を置けてしまう")
        except AttributeError:
            pass
        out_w = os.path.join(t, "haba.xlsx")
        bw.save(out_w)
        rw = openpyxl.load_workbook(out_w).active
        check(abs(rw.column_dimensions["A"].width - 20.0) < 0.01,
              f"うちの列幅を本家が読めない: {rw.column_dimensions['A'].width}")
        check(abs(rw.row_dimensions[1].height - 30.0) < 0.01,
              f"うちの行の高さを本家が読めない: {rw.row_dimensions[1].height}")
        check(rw.column_dimensions["C"].hidden, "列の隠しが往復しない")
        check(rw.row_dimensions[3].hidden, "行の隠しが往復しない")

        # 逆向き: 本家が置いた幅・高さをうちが読む(同じ数が返ること)
        wb_w = openpyxl.Workbook()
        ws_w = wb_w.active
        ws_w["A1"] = 1
        ws_w.column_dimensions["B"].width = 12.5
        ws_w.row_dimensions[2].height = 24.0
        ws_w.column_dimensions["D"].hidden = True
        out_w2 = os.path.join(t, "haba_opx.xlsx")
        wb_w.save(out_w2)
        s_w2 = office_sheet.Book.open(out_w2)[0]
        check(abs(s_w2.column_dimensions["B"].width - 12.5) < 0.01,
              f"本家の列幅: {s_w2.column_dimensions['B'].width}")
        check(abs(s_w2.row_dimensions[2].height - 24.0) < 0.01,
              f"本家の行の高さ: {s_w2.row_dimensions[2].height}")
        check(s_w2.column_dimensions["D"].hidden, "本家の列の隠しを読めない")
        # 幅を消せば「指定なし」に戻る(既定幅で描く)
        s_w2.column_dimensions["B"].width = None
        check(s_w2.column_dimensions["B"].width is None, "幅を消せない")

# --- 名前付きセル様式: 一覧が読め、貼れて、往復で消えない ----------------------
if openpyxl is not None:
    with tempfile.TemporaryDirectory() as t:
        from openpyxl.styles import NamedStyle as ONamed, Font as OFont2, \
            Border as OBorder2, Side as OSide2
        wb_n = openpyxl.Workbook()
        ws_n = wb_n.active
        ns = ONamed(name="見出し行")
        ns.font = OFont2(bold=True, size=12)
        ns.border = OBorder2(bottom=OSide2(style="thin"))
        wb_n.add_named_style(ns)
        ws_n["A1"] = "品名"
        ws_n["A1"].style = "見出し行"
        ws_n["A2"] = "ザボガードF"
        out_n = os.path.join(t, "named.xlsx")
        wb_n.save(out_n)

        b_n = office_sheet.Book.open(out_n)
        s_n = b_n[0]
        check("見出し行" in b_n.named_styles and "見出し行" in b_n.style_names,
              f"名前付き様式の一覧: {b_n.named_styles}")
        # 様式の書式が引ける
        d_n = dict(b_n.named_style_fmt("見出し行"))
        check(d_n.get("bold") and d_n.get("size") == 12.0,
              f"様式の書式: {d_n}")
        # 貼ると見た目が同じになる
        s_n.cell(2, 1).style = "見出し行"
        check(s_n.cell(2, 1).font.bold and s_n.cell(2, 1).font.size == 12,
              "貼った様式の見た目が違う")
        try:
            s_n.cell(3, 1).style = "無い様式"
            check(False, "無い様式が黙って通った")
        except KeyError:
            pass
        # **様式を作る**(2026-08-13)。保存で styles.xml に追記される
        ns2 = ONamed(name="合計行")
        ns2.font = OFont2(bold=True, size=13)
        ns2.fill = OFill("solid", fgColor="FFF2CC")
        b_n.add_named_style(ns2)
        check("合計行" in b_n.named_styles, f"作った様式: {b_n.named_styles}")
        try:
            b_n.add_named_style(ns2)
            check(False, "同じ名前の様式が黙って通った")
        except ValueError:
            pass
        # The class of this package makes one without openpyxl
        from officework.styles import Font as WFont, NamedStyle as WNamed
        b_n.add_named_style(WNamed(name="自前の様式", font=WFont(italic=True)))
        s_n.cell(5, 1).style = "自前の様式"
        check(s_n.cell(5, 1).font.italic, "officework の NamedStyle で作った様式が付かない")
        s_n.cell(4, 1).value = "合計"
        s_n.cell(4, 1).style = "合計行"
        check(s_n.cell(4, 1).font.bold and s_n.cell(4, 1).font.size == 13,
              "作った様式が貼れない")
        out_n2 = os.path.join(t, "named_rt.xlsx")
        b_n.save(out_n2)
        r_n = openpyxl.load_workbook(out_n2)
        check("見出し行" in r_n.style_names, f"往復で様式が消えた: {r_n.style_names}")
        check("合計行" in r_n.style_names,
              f"うちが作った様式を本家が読めない: {r_n.style_names}")
        # **触っていないセルは名前ごと残る**(据え置きの効き目)
        check(r_n.active["A1"].style == "見出し行",
              f"触っていないセルの様式名が消えた: {r_n.active['A1'].style}")
        check(r_n.active["A2"].font.bold and r_n.active["A2"].font.size == 12,
              "貼ったセルの見た目が本家で違う")

# --- 表(テーブル): 作れて・構造化参照が計算されて・本家と往復する ---------------
if openpyxl is not None:
    with tempfile.TemporaryDirectory() as t:
        bt = office_sheet.Book()
        st = bt[0]
        st.append(["品名", "金額"])
        st.append(["ザボガードF", 125000])
        st.append(["F-02", 225000])
        st.add_table(office_sheet.Table(
            displayName="明細", ref="A1:B3",
            tableStyleInfo=office_sheet.TableStyleInfo(name="TableStyleMedium9")))
        check("明細" in st.tables and st.tables["明細"].ref == "A1:B3",
              f"表の一覧: {dict(st.tables)}")
        # **構造化参照が計算まで効く**(openpyxl は式を計算しない = 上位分)
        st["D1"] = "=SUM(明細[金額])"
        check(st["D1"].value == 350000, f"構造化参照の計算: {st['D1'].value}")
        out_t = os.path.join(t, "table.xlsx")
        bt.save(out_t)

        rt = openpyxl.load_workbook(out_t).active
        check("明細" in rt.tables, f"うちの表を本家が読めない: {list(rt.tables)}")
        check(rt.tables["明細"].ref == "A1:B3", f"表の範囲: {rt.tables['明細'].ref}")
        check(rt["D1"].value == "=SUM(明細[金額])", "構造化参照の式が往復しない")

        # 逆向き: 本家が作った表をうちが読み、式が計算できる
        from openpyxl.worksheet.table import Table as OTable, TableStyleInfo as OTSI
        wb_t2 = openpyxl.Workbook()
        ws_t2 = wb_t2.active
        ws_t2.append(["名", "数"])
        ws_t2.append(["甲", 3])
        ws_t2.append(["乙", 4])
        otb = OTable(displayName="在庫", ref="A1:B3")
        otb.tableStyleInfo = OTSI(name="TableStyleLight1", showRowStripes=True)
        ws_t2.add_table(otb)
        out_t2 = os.path.join(t, "table_opx.xlsx")
        wb_t2.save(out_t2)
        b_t2 = office_sheet.Book.open(out_t2)
        s_t2 = b_t2[0]
        check("在庫" in s_t2.tables, f"本家の表: {dict(s_t2.tables)}")
        check(s_t2.tables["在庫"].tableStyleInfo.name == "TableStyleLight1",
              "表の様式の名前が読めない")
        s_t2["D1"] = "=SUM(在庫[数])"
        check(s_t2["D1"].value == 7, f"本家の表への構造化参照: {s_t2['D1'].value}")
        # 本家の実物の Table をそのまま渡しても効く
        s_t2.add_table(OTable(displayName="控え", ref="A1:B2"))
        check("控え" in s_t2.tables, "本家の Table の代入")
        s_t2.remove_table("控え")
        check("控え" not in s_t2.tables, "表が外れない")
        try:
            s_t2.add_table(office_sheet.Table(displayName="悪い 名前", ref="A1:B2"))
            check(False, "空白入りの名前が黙って通った")
        except ValueError:
            pass

# --- 名前付き範囲: 定義して・式で使えて・本家と往復する -------------------------
if openpyxl is not None:
    with tempfile.TemporaryDirectory() as t:
        bn = office_sheet.Book()
        sn = bn[0]
        sn["A1"] = 100
        sn["A2"] = 4
        bn.create_named_range("単価", bn.worksheets[0], "$A$1")
        bn.defined_names["数量"] = office_sheet.DefinedName(
            "数量", attr_text="{}!$A$2".format(sn.title))
        sn["B1"] = "=単価*数量"
        check(sn["B1"].value == 400, f"名前が式で効かない: {sn['B1'].value}")
        check("単価" in bn.defined_names and len(bn.defined_names) == 2,
              f"defined_names: {dict(bn.defined_names)}")
        out_n = os.path.join(t, "names.xlsx")
        bn.save(out_n)

        rn = openpyxl.load_workbook(out_n)
        got = {k: v.attr_text.replace("$", "") for k, v in rn.defined_names.items()}
        check(got.get("単価", "").endswith("!A1"),
              f"うちの名前を本家が読めない: {got}")

        # 逆向き: 本家が定義した名前をうちが読み、式が計算される
        from openpyxl.workbook.defined_name import DefinedName as ODefinedName
        wb8 = openpyxl.Workbook()
        ws8 = wb8.active
        ws8["A1"] = 250
        wb8.defined_names["tanka"] = ODefinedName(
            "tanka", attr_text="{}!$A$1".format(ws8.title))
        out_n2 = os.path.join(t, "names_opx.xlsx")
        wb8.save(out_n2)
        b9 = office_sheet.Book.open(out_n2)
        s9 = b9[0]
        check("tanka" in b9.defined_names, f"本家の名前: {dict(b9.defined_names)}")
        s9["B1"] = "=tanka*2"
        check(s9["B1"].value == 500, f"本家の名前が式で効かない: {s9['B1'].value}")
        del b9.defined_names["tanka"]
        check("tanka" not in b9.defined_names, "名前が消えない")

        # --- 印刷範囲と入力規則 ------------------------------------------------
        bp = office_sheet.Book()
        sp = bp[0]
        sp["A1"] = 1
        sp.print_area = "A1:C10"
        check(sp.print_area == "'{}'!$A$1:$C$10".format(sp.title),
              f"print_area の形: {sp.print_area}")
        dv = office_sheet.DataValidation(type="list", formula1='"甲,乙,丙"')
        dv.add("B1:B5")
        sp.add_data_validation(dv)
        check(sp.validations == [("B1:B5", "list", '"甲,乙,丙"', "", "")],
              f"validations: {sp.validations}")
        out_p = os.path.join(t, "print_dv.xlsx")
        bp.save(out_p)

        rp = openpyxl.load_workbook(out_p).active
        check(rp.print_area.replace("$", "").endswith("!A1:C10"),
              f"うちの印刷範囲を本家が読めない: {rp.print_area}")
        dvs = rp.data_validations.dataValidation
        check(len(dvs) == 1 and dvs[0].type == "list"
              and dvs[0].formula1 == '"甲,乙,丙"'
              and str(dvs[0].sqref) == "B1:B5",
              f"うちの入力規則を本家が読めない: {dvs}")

        # 枠線: 画面と印刷は別の設定
        sp.show_gridlines = False
        sp.print_gridlines = True
        check(sp.show_gridlines is False and sp.print_gridlines is True,
              "枠線の読み書き")

        # 印刷のヘッダー/フッター(三分割。&P は頁番号 — xlsx の印)
        sp.oddHeader.center.text = "見積書"
        sp.oddHeader.right.text = "&D"
        sp.oddFooter.center.text = "&P / &N"
        check(sp.oddHeader.center.text == "見積書"
              and sp.oddHeader.right.text == "&D",
              f"ヘッダーの三分割: {sp.oddHeader._parts()}")
        # 偶数頁・先頭頁のヘッダー(左右で綴じる帳票・表紙)。
        # **持たなかったころは保存で消えていた**(2026-08-13 に踏んだ)
        sp.evenHeader.center.text = "偶数の頁"
        sp.firstHeader.center.text = "表紙"
        check(sp.evenHeader.center.text == "偶数の頁"
              and sp.firstHeader.center.text == "表紙",
              "偶数・先頭のヘッダーの読み書き")

        # 印刷のタイトル行(頁ごとに繰り返す見出し — 複数頁の明細の定番)
        sp.print_title_rows = "1:2"
        check(sp.print_title_rows == "1:2", f"タイトル行: {sp.print_title_rows}")
        check(sp.print_titles == "'{}'!$1:$2".format(sp.title),
              f"print_titles の形: {sp.print_titles}")
        # 列の繰り返し(横に長い台帳で品名の列を毎ページ)。行と一緒に持てる
        sp.print_title_cols = "A:B"
        check(sp.print_title_cols == "A:B", f"タイトル列: {sp.print_title_cols}")
        out_pt = os.path.join(t, "titles.xlsx")
        bp.save(out_pt)
        rpt = openpyxl.load_workbook(out_pt).active
        check(rpt.print_title_rows == "$1:$2",
              f"うちのタイトル行を本家が読めない: {rpt.print_title_rows}")
        check(rpt.print_title_cols == "$A:$B",
              f"うちのタイトル列を本家が読めない: {rpt.print_title_cols}")
        # 逆向き: 本家が行と列の両方を書いた物をうちが読む
        wb_tc = openpyxl.Workbook()
        wb_tc.active["A1"] = 1
        wb_tc.active.print_title_rows = "1:1"
        wb_tc.active.print_title_cols = "A:C"
        out_tc = os.path.join(t, "titles_both.xlsx")
        wb_tc.save(out_tc)
        s_tc = office_sheet.Book.open(out_tc)[0]
        check(s_tc.print_title_rows == "1:1" and s_tc.print_title_cols == "A:C",
              f"本家の行と列: {s_tc.print_title_rows} / {s_tc.print_title_cols}")
        check(rpt.oddHeader.center.text == "見積書"
              and rpt.oddFooter.center.text == "&P / &N",
              f"うちのヘッダー/フッターを本家が読めない: "
              f"{rpt.oddHeader.center.text} / {rpt.oddFooter.center.text}")
        check(rpt.evenHeader.center.text == "偶数の頁"
              and rpt.firstHeader.center.text == "表紙",
              f"偶数・先頭のヘッダーが往復で消えた: "
              f"{rpt.evenHeader.center.text} / {rpt.firstHeader.center.text}")
        # 本家が作った3種のヘッダーを、開いて保存しても落とさない
        wb_e = openpyxl.Workbook()
        wb_e.active["A1"] = 1
        wb_e.active.oddHeader.center.text = "奇数"
        wb_e.active.evenHeader.center.text = "偶数"
        wb_e.active.firstHeader.center.text = "先頭"
        out_e = os.path.join(t, "hf3.xlsx")
        wb_e.save(out_e)
        b_e = office_sheet.Book.open(out_e)
        out_e2 = os.path.join(t, "hf3_rt.xlsx")
        b_e.save(out_e2)
        r_e = openpyxl.load_workbook(out_e2).active
        check(r_e.oddHeader.center.text == "奇数"
              and r_e.evenHeader.center.text == "偶数"
              and r_e.firstHeader.center.text == "先頭",
              f"往復で消えた: {r_e.oddHeader.center.text} / "
              f"{r_e.evenHeader.center.text} / {r_e.firstHeader.center.text}")
        # 逆向き: 本家が書いたヘッダーをうちが読む
        wb_h = openpyxl.Workbook()
        wb_h.active["A1"] = 1
        wb_h.active.oddHeader.left.text = "社外秘"
        out_h = os.path.join(t, "hf_opx.xlsx")
        wb_h.save(out_h)
        s_h = office_sheet.Book.open(out_h)[0]
        check(s_h.oddHeader.left.text == "社外秘",
              f"本家のヘッダー: {s_h.oddHeader._parts()}")
        check(rpt.sheet_view.showGridLines is False,
              "うちの枠線(画面)を本家が読めない")
        check(rpt.print_options.gridLines, "うちの枠線(印刷)を本家が読めない")
        # 逆向き
        wb_t = openpyxl.Workbook()
        wb_t.active["A1"] = 1
        wb_t.active.print_title_rows = "1:3"
        out_pt2 = os.path.join(t, "titles_opx.xlsx")
        wb_t.save(out_pt2)
        check(office_sheet.Book.open(out_pt2)[0].print_title_rows == "1:3",
              "本家のタイトル行がうちで読めない")

        # 逆向き: 本家が書いた物をうちが読める(実物の DataValidation の代入も)
        from openpyxl.worksheet.datavalidation import DataValidation as ODV
        wb10 = openpyxl.Workbook()
        ws10 = wb10.active
        ws10.print_area = "B2:D4"
        odv = ODV(type="list", formula1="$D$2:$D$5")
        ws10.add_data_validation(odv)
        odv.add("A1:A3")
        out_p2 = os.path.join(t, "print_dv_opx.xlsx")
        wb10.save(out_p2)
        b11 = office_sheet.Book.open(out_p2)
        s11 = b11[0]
        check(s11.print_area.replace("$", "").endswith("!B2:D4"),
              f"本家の印刷範囲: {s11.print_area}")
        check(any(v[0] == "A1:A3" and v[1] == "list" for v in s11.validations),
              f"本家の入力規則: {s11.validations}")
        s11.add_data_validation(odv)  # 本家の実物をそのまま渡しても効く
        check(len(s11.validations) == 2, "本家の DataValidation の代入")

# --- 1904 起点: 読めて・計算と表示が正しく・datetime が往復する ----------------
if openpyxl is not None:
    import datetime

    with tempfile.TemporaryDirectory() as t:
        # 本家で 1904 起点のブックを作る
        wb12 = openpyxl.Workbook()
        wb12.epoch = openpyxl.utils.datetime.CALENDAR_MAC_1904
        ws12 = wb12.active
        ws12["A1"] = datetime.date(2026, 8, 13)
        ws12["A1"].number_format = "yyyy/m/d"
        out_e = os.path.join(t, "mac1904.xlsx")
        wb12.save(out_e)

        b13 = office_sheet.Book.open(out_e)
        s13 = b13[0]
        check(b13.epoch.year == 1904, f"起点の読み: {b13.epoch}")
        check(b13.excel_base_date.year == 1904, "excel_base_date(別名)")
        # 表示: 1899 起点で読むと 4 年ずれる — 正しく 2026 で出るか
        check(s13.display("A1").startswith("2026"),
              f"1904 起点の表示が4年ずれている: {s13.display('A1')}")
        # 関数: YEAR も起点どおり
        s13["B1"] = "=YEAR(A1)"
        check(s13["B1"].value == 2026, f"1904 起点の YEAR: {s13['B1'].value}")
        # datetime の書き込みも起点どおりの通し番号になる
        s13["C1"] = datetime.date(2026, 8, 13)
        check(s13["C1"].value == s13["A1"].value, f"datetime の受けが起点とずれる: "
              f"{s13['C1']} vs {s13['A1']}")
        # 往復して本家が同じ日付で読める
        out_e2 = os.path.join(t, "mac1904_rt.xlsx")
        b13.save(out_e2)
        r13 = openpyxl.load_workbook(out_e2)
        check(r13.epoch.year == 1904, "往復で起点が消えた")
        got = r13.active["A1"].value
        check(getattr(got, "year", None) == 2026 and got.month == 8 and got.day == 13,
              f"往復の日付を本家が読めない: {got!r}")

        # 普通のブック(1899)はそのまま
        b14 = office_sheet.Book()
        check(b14.epoch.year == 1899, f"既定の起点: {b14.epoch}")

# ================================================== xlwings の口(参照の算術)
# 橋は動いているアプリが要るので、ソケットに出ない算術だけを定義値と照合する
from officework.app import sheet as xw

r = xw.Range("B2:D5")
check(r.address == "$B$2:$D$5", f"address: {r.address}")
check(r.get_address(False, False) == "B2:D5", "get_address(相対)")
check(r.row == 2 and r.column == 2, f"row,column: {r.row},{r.column}")
check(r.shape == (4, 3) and r.size == 12 and r.count == 12 and len(r) == 12,
      f"shape,size: {r.shape},{r.size}")
check(len(r.rows) == 4 and r.rows[0]._a1() == "B2:D2", "rows の刻み")
check(len(r.columns) == 3 and r.columns[2]._a1() == "D2:D5", "columns の刻み")
check(r.offset(1, 2)._a1() == "D3:F6", f"offset: {r.offset(1, 2)._a1()}")
check(r.resize(2, 2)._a1() == "B2:C3", f"resize: {r.resize(2, 2)._a1()}")
check(r.resize(row_size=1)._a1() == "B2:D2", "resize(片方だけ)")
check(r.last_cell._a1() == "D5", f"last_cell: {r.last_cell._a1()}")
one = xw.Range("A1")
check(one.address == "$A$1" and one.shape == (1, 1), "1マスの算術")
sh = xw.Sheet("見積")
check(sh.cells._a1() == "A1:XFD1048576", "Sheet.cells が全マスでない")
check(sh["B2"]._a1() == "B2", "Sheet の添字")

# =============================================== python-docx の口(表と段落)
try:
    import docx as pydocx
except ImportError:
    pydocx = None
    print("python-docx が無いので突き合わせは飛ばした", file=sys.stderr)

from officework import doc as office_doc

if pydocx is not None:
    with tempfile.TemporaryDirectory() as t:
        # 本家で作った文書を、うちで読んで**同じ添字が同じセルを指す**か
        src = os.path.join(t, "hon.docx")
        d_o = pydocx.Document()
        d_o.add_paragraph("最初の段落")
        tb = d_o.add_table(rows=3, cols=2)
        for i in range(3):
            for j in range(2):
                tb.cell(i, j).text = f"{i}-{j}"
        d_o.save(src)

        d_j = office_doc.Doc.open(src)
        t_j = d_j.tables[0]
        t_o = pydocx.Document(src).tables[0]
        for i in range(3):
            for j in range(2):
                check(t_j.cell(i, j).text == t_o.cell(i, j).text,
                      f"cell({i},{j}) が本家と食い違う")
        check([c.text for c in t_j.row_cells(1)] == [c.text for c in t_o.row_cells(1)],
              "row_cells が本家と食い違う")
        check([c.text for c in t_j.column_cells(1)] == [c.text for c in t_o.column_cells(1)],
              "column_cells が本家と食い違う")
        check(len(t_j.columns) == len(t_o.columns), "columns の数")
        check([c.text for c in t_j.columns[1].cells] == [c.text for c in t_o.columns[1].cells],
              "columns[j].cells が本家と食い違う")

        # clear: 字は消え、段落の性質は残り、自分が返る(本家と同じ定義)
        p_o = pydocx.Document(src).paragraphs[0]
        ret_o = p_o.clear()
        p_j = d_j[0]
        ret_j = p_j.clear()
        check(p_j.text == "" and p_o.text == "", "clear で字が消えない")
        check(ret_j is p_j and ret_o is p_o, "clear が自分を返さない")

        # iter_inner_content: run が順に出る
        d_j2 = office_doc.Doc.open(src)
        p = d_j2[0]
        check([r.text for r in p.iter_inner_content()] == [r.text for r in p.runs],
              "iter_inner_content が runs と食い違う")

        # 書きの往復: うちがセルへ書いた物を本家が読めるか
        t_j2 = d_j2.tables[0]
        t_j2.cell(1, 1).text = "書き換えた"
        out = os.path.join(t, "kaki.docx")
        d_j2.save(out)
        back = pydocx.Document(out)
        check(back.tables[0].cell(1, 1).text == "書き換えた",
              "うちが書いたセルを本家が読めない")

        # font の両対応: 字の比べも .name も通る
        rr = d_j2[0].runs if d_j2[0].runs else None
        if rr:
            f = rr[0].font
            check(isinstance(f, str) and (f.name is None or isinstance(f.name, str)),
                  "font の両対応(str と .name)が崩れている")

        # --- 段落の書式: add_heading・style の書き・paragraph_format ----------
        # うちが書いた物を本家が読める(定義どおりの何よりの証拠)
        d_h = office_doc.Doc()
        h = d_h.add_heading("第1章 概要", level=1)
        check(h.style == "heading1", f"add_heading の役目: {h.style}")
        p_f = d_h.add_paragraph("本文です")
        p_f.paragraph_format.alignment = "center"
        p_f.paragraph_format.line_spacing = 1.5
        p_f.paragraph_format.page_break_before = True
        p2 = d_h.add_paragraph("次の段落")
        p2.style = "Heading 2"          # python-docx の名前でも受ける
        check(p2.style == "heading2", f"style の書き(本家の名前): {p2.style}")
        out_h = os.path.join(t, "heading.docx")
        d_h.save(out_h)

        from docx.enum.text import WD_ALIGN_PARAGRAPH
        back_h = pydocx.Document(out_h)
        check(back_h.paragraphs[0].style.name == "Heading 1",
              f"うちの見出しを本家が読めない: {back_h.paragraphs[0].style.name}")
        bf = back_h.paragraphs[1].paragraph_format
        check(bf.alignment == WD_ALIGN_PARAGRAPH.CENTER,
              f"うちの寄せを本家が読めない: {bf.alignment}")
        check(bf.line_spacing == 1.5, f"うちの行間を本家が読めない: {bf.line_spacing}")
        check(bf.page_break_before, "うちの改ページ前を本家が読めない")
        check(back_h.paragraphs[2].style.name == "Heading 2",
              "style の書きが保存で消えた")

        # 逆向き: 本家が書いた物をうちが読める
        d_o2 = pydocx.Document()
        d_o2.add_heading("題", level=2)
        theirs = d_o2.add_paragraph("中央寄せ")
        theirs.paragraph_format.alignment = WD_ALIGN_PARAGRAPH.CENTER
        theirs.paragraph_format.line_spacing = 2.0
        out_o = os.path.join(t, "heading_opx.docx")
        d_o2.save(out_o)
        d_r = office_doc.Doc.open(out_o)
        check(d_r[0].style == "heading2", f"本家の見出しがうちで読めない: {d_r[0].style}")
        check(d_r[1].paragraph_format.alignment == "center",
              f"本家の寄せ: {d_r[1].paragraph_format.alignment}")
        check(d_r[1].paragraph_format.line_spacing == 2.0,
              f"本家の行間: {d_r[1].paragraph_format.line_spacing}")
        # 本家の enum をそのまま代入しても効く
        d_r[1].alignment = WD_ALIGN_PARAGRAPH.RIGHT
        check(d_r[1].align == "right", "本家の enum の代入が効かない")
        # 段落の前後の余白と字下げは 2026-08-27 に模型へ入りました。
        # 断るのをやめたので、往復するかを見ます
        pf_r = d_r[1].paragraph_format
        pf_r.space_before = 12
        check(pf_r.space_before.pt == 12.0, f"段落前の余白: {pf_r.space_before}")
        pf_r.first_line_indent = 10.5
        check(abs(pf_r.first_line_indent.pt - 10.5) < 0.1,
              f"1行目の字下げ: {pf_r.first_line_indent}")
        # level=0 は文書の表題(python-docx と同じ)
        check(d_h.add_heading("題", level=0).style == "title", "level=0 が表題にならない")

        # --- 表の書式: style(名前だけ運ぶ)・alignment・autofit ---------------
        from docx.enum.table import WD_TABLE_ALIGNMENT
        d_t = pydocx.Document()
        tb2 = d_t.add_table(rows=2, cols=2, style="Table Grid")
        tb2.alignment = WD_TABLE_ALIGNMENT.CENTER
        tb2.autofit = False
        out_t = os.path.join(t, "tbl.docx")
        d_t.save(out_t)

        d_tr = office_doc.Doc.open(out_t)
        t_r = d_tr.tables[0]
        check(t_r.style == "TableGrid", f"本家の表スタイルがうちで読めない: {t_r.style}")
        check(t_r.alignment == "center", f"本家の表の置き方: {t_r.alignment}")
        check(t_r.autofit is False, f"本家の autofit: {t_r.autofit}")

        # うちが書き替えた物を本家が読める(スタイル定義は原本の物が持ち越される)
        t_r.alignment = WD_TABLE_ALIGNMENT.RIGHT  # 本家の enum をそのまま
        t_r.autofit = True
        out_t2 = os.path.join(t, "tbl2.docx")
        d_tr.save(out_t2)
        back_t = pydocx.Document(out_t2).tables[0]
        check(back_t.style.name == "Table Grid",
              f"うちが運んだスタイル名を本家が読めない: {back_t.style.name}")
        check(back_t.alignment == WD_TABLE_ALIGNMENT.RIGHT,
              f"うちの表の置き方を本家が読めない: {back_t.alignment}")
        check(back_t.autofit, "うちの autofit を本家が読めない")

        # --- run の手: add_run・性質ごとの書き・add_text・clear ----------------
        d_run = office_doc.Doc()
        pr = d_run.add_paragraph("請求先: ")
        r2 = pr.add_run("株式会社甲")
        r2.bold = True
        r2.font.size = 12
        r2.add_text(" 御中")
        check(pr.text == "請求先: 株式会社甲 御中", f"add_run/add_text: {pr.text}")
        check(pr.runs[1].bold and pr.runs[1].size_pt == 12, "run の性質の書き")
        d_run.add_page_break()
        p_last = d_run.add_paragraph("次の頁")
        out_r = os.path.join(t, "runs.docx")
        d_run.save(out_r)

        back_r = pydocx.Document(out_r)
        rr2 = back_r.paragraphs[0].runs
        check(len(rr2) == 2 and rr2[1].bold and rr2[1].font.size.pt == 12,
              f"うちの run の書式を本家が読めない: {[(r.text, r.bold) for r in rr2]}")
        check(back_r.paragraphs[0].text == "請求先: 株式会社甲 御中",
              "run の字が本家で崩れる")
        # 改ページはうちの流儀(page_break_before)— 本家でもその形で読める
        check(back_r.paragraphs[1].paragraph_format.page_break_before,
              "add_page_break が本家で読めない")

        # 本家の run の作法(clear が自分を返す・add_text が書式を保つ)と同じか
        d_o3 = pydocx.Document()
        theirs3 = d_o3.add_paragraph("あ")
        ours3 = theirs3.add_run("い")
        ours3.bold = True
        ours3.add_text("う")
        check(theirs3.text == "あいう" and theirs3.runs[1].bold, "(本家の前提の確認)")
        r_mine = office_doc.Doc().add_paragraph("あ").add_run("い")
        r_mine.bold = True
        r_mine.add_text("う")
        check(r_mine.text == "いう" and r_mine.bold, "うちの add_text が書式を落とす")
        check(r_mine.clear() is r_mine and r_mine.text == "" and r_mine.bold,
              "clear が自分を返さない・書式まで消える")

        # --- 文書の順・途中に差す・文書の情報・画像 ----------------------------
        d_mix = office_doc.Doc()
        d_mix.add_paragraph("前")
        d_mix.add_table(1, 1)
        after = d_mix.add_paragraph("後")
        kinds = [type(x).__name__ for x in d_mix.iter_inner_content()]
        check(kinds == ["Paragraph", "Table", "Paragraph"],
              f"iter_inner_content の順: {kinds}")
        after.insert_paragraph_before("間")
        check([p.text for p in d_mix.paragraphs] == ["前", "間", "後"],
              f"insert_paragraph_before: {[p.text for p in d_mix.paragraphs]}")

        d_mix.core_properties.author = "日本不燃 太郎"
        d_mix.core_properties.title = "見積書"
        # A picture (a minimal 2x2 PNG) passed as bytes instead of a path
        png = (b"\x89PNG\r\n\x1a\n" +
               b"\x00\x00\x00\rIHDR\x00\x00\x00\x02\x00\x00\x00\x02"
               b"\x08\x02\x00\x00\x00\xfd\xd4\x9as" +
               b"\x00\x00\x00\x0cIDATx\x9cc\xf8\xff\xff?\x00\x05\xfe\x02\xfe"
               b"\xa75\x81\x84\x00\x00\x00\x00IEND\xaeB`\x82")
        d_mix.add_picture(png, width=30)  # mm。縦横比を保って 30×30
        out_m = os.path.join(t, "mix.docx")
        d_mix.save(out_m)

        back_m = pydocx.Document(out_m)
        check(back_m.core_properties.author == "日本不燃 太郎"
              and back_m.core_properties.title == "見積書",
              f"文書の情報を本家が読めない: {back_m.core_properties.author}")
        check(len(back_m.inline_shapes) == 1, "うちの画像を本家が読めない")
        check(round(back_m.inline_shapes[0].width.mm) == 30,
              f"画像の大きさ: {back_m.inline_shapes[0].width.mm}")
        # 逆向き: 本家の文書の情報をうちが読める
        d_o4 = pydocx.Document()
        d_o4.core_properties.author = "甲"
        d_o4.core_properties.comments = "控え"
        out_o4 = os.path.join(t, "props.docx")
        d_o4.save(out_o4)
        d_r4 = office_doc.Doc.open(out_o4)
        check(d_r4.core_properties.author == "甲"
              and d_r4.core_properties.comments == "控え",
              "本家の文書の情報がうちで読めない")

        # --- リンク・改行・タブ: **保存で黙って消えない** ----------------------
        # (2026-08-13 に踏んだ穴: リンクは読まれず unsupported にも出ず、
        #  保存で消えていた。字だけ残るので気づきにくい)
        from docx.oxml.ns import qn
        from docx.opc.constants import RELATIONSHIP_TYPE as RT
        src_l = os.path.join(t, "link.docx")
        d_l = pydocx.Document()
        par_l = d_l.add_paragraph("見よ: ")
        run_l = par_l.add_run("公式サイト")
        rid = par_l.part.relate_to("https://example.jp/", RT.HYPERLINK, is_external=True)
        hl = par_l._p.makeelement(qn("w:hyperlink"), {qn("r:id"): rid})
        hl.append(run_l._r)
        par_l._p.append(hl)
        d_l.save(src_l)

        d_lr = office_doc.Doc.open(src_l)
        check([(h.text, h.address) for h in d_lr[0].hyperlinks]
              == [("公式サイト", "https://example.jp/")],
              f"本家のリンクが読めない: {d_lr[0].hyperlinks}")
        out_l = os.path.join(t, "link_rt.docx")
        d_lr.save(out_l)
        back_l = pydocx.Document(out_l)
        check([(h.text, h.address) for h in back_l.paragraphs[0].hyperlinks]
              == [("公式サイト", "https://example.jp/")],
              "往復でリンクが消えた")

        # うちが足したリンク・改行・タブを本家が読める
        d_l2 = office_doc.Doc()
        p_l2 = d_l2.add_paragraph("参照: ")
        p_l2.add_hyperlink("うちの頁", "https://aiseed.example/")
        r_l2 = p_l2.add_run("続き")
        r_l2.add_break()
        r_l2.add_tab()
        r_l2.add_text("後")
        out_l2 = os.path.join(t, "link_mine.docx")
        d_l2.save(out_l2)
        back_l2 = pydocx.Document(out_l2)
        check([(h.text, h.address) for h in back_l2.paragraphs[0].hyperlinks]
              == [("うちの頁", "https://aiseed.example/")],
              f"うちのリンクを本家が読めない: {back_l2.paragraphs[0].hyperlinks}")
        xml_l2 = back_l2.paragraphs[0]._p.xml
        check("<w:br/>" in xml_l2 and "<w:tab/>" in xml_l2,
              "改行・タブが要素になっていない")

        # run の中身を順に(字・改行・タブ)
        kinds = [type(x).__name__ if not isinstance(x, str) else "str"
                 for x in r_l2.iter_inner_content()]
        check(kinds == ["str", "Break", "Tab", "str"],
              f"run の中身の順: {kinds}")
        try:
            r_l2.mark_comment_range(r_l2, 1)
            check(False, "コメントの範囲が黙って通った")
        except NotImplementedError:
            pass

        # --- スタイル定義を運ぶ(2026-08-12 発注者確定「持たない主義では無理」)--
        # (1) 知らないスタイル名が保存で消えない — 「書式は据え置き」の穴を塞ぐ
        d_s = pydocx.Document()
        d_s.styles.add_style("社内様式", 1)  # WD_STYLE_TYPE.PARAGRAPH = 1
        ps = d_s.add_paragraph("様式の段落")
        ps.style = d_s.styles["社内様式"]
        out_s = os.path.join(t, "style.docx")
        d_s.save(out_s)

        d_sr = office_doc.Doc.open(out_s)
        check("社内様式" in d_sr.styles, f"本家のスタイルの名乗り: {list(d_sr.styles)}")
        check(d_sr.styles["社内様式"].type == "paragraph", "スタイルの種類")
        check(d_sr[0].style == "社内様式", f"知らないスタイル名の読み: {d_sr[0].style}")
        out_s2 = os.path.join(t, "style_rt.docx")
        d_sr.save(out_s2)  # 開いて保存 — スタイルが消えないか
        back_s = pydocx.Document(out_s2)
        check(back_s.paragraphs[0].style.name == "社内様式",
              f"スタイル名が保存で消えた: {back_s.paragraphs[0].style.name}")

        # (2) うちで足して・張って、本家が読める
        d_a = office_doc.Doc()
        d_a.styles.add_style("引用風", "paragraph")
        d_a.styles.add_style("強調字", "character")
        check("引用風" in d_a.styles and len(d_a.styles) >= 6,  # 最小定義4+2
              f"add_style: {[s.name for s in d_a.styles]}")
        pa = d_a.add_paragraph("引用の段落")
        pa.style = "引用風"
        check(d_a[0].style == "引用風", f"段落スタイルの張り: {d_a[0].style}")
        ra = pa.add_run("大事", style="強調字")
        check(ra.style == "強調字", f"文字スタイルの張り: {ra.style}")
        try:
            pa.style = "無い様式"
            check(False, "無いスタイルが黙って通った")
        except ValueError:
            pass
        out_a = os.path.join(t, "style_add.docx")
        d_a.save(out_a)
        back_a = pydocx.Document(out_a)
        check(back_a.paragraphs[0].style.name == "引用風",
              f"うちの段落スタイルを本家が読めない: {back_a.paragraphs[0].style.name}")
        check(back_a.paragraphs[0].runs[-1].style.name == "強調字",
              f"うちの文字スタイルを本家が読めない: {back_a.paragraphs[0].runs[-1].style}")
        st_names = [s.name for s in back_a.styles]
        check("引用風" in st_names and "強調字" in st_names,
              f"うちの styles.xml 追記を本家が読めない: {st_names}")

        # --- 節(sections): 実物の複数節を読めて・余白の書きが原文に効く --------
        from docx.enum.section import WD_SECTION
        from docx.shared import Mm as OMm
        d_sec = pydocx.Document()
        d_sec.add_paragraph("1節目")
        s2_ = d_sec.add_section(WD_SECTION.NEW_PAGE)
        s2_.page_width = OMm(297)   # 2節目は A4 横
        s2_.page_height = OMm(210)
        d_sec.add_paragraph("2節目")
        out_sec = os.path.join(t, "sections.docx")
        d_sec.save(out_sec)

        d_sr2 = office_doc.Doc.open(out_sec)
        secs = d_sr2.sections
        check(len(secs) == 2, f"節の数: {len(secs)}")
        # 本家の新規文書の既定は Letter(216×279)— A4 ではない
        check(round(secs[0].page_width.mm) == 216 and secs[0].orientation == "portrait",
              f"1節目の紙: {secs[0]}")
        check(round(secs[1].page_width.mm) == 297 and secs[1].orientation == "landscape",
              f"2節目の紙: {secs[1]}")
        # 余白を書き替え → 保存 → 本家が読める(原文の sectPr への属性差し替え)
        secs[1].left_margin = OMm(30)
        check(round(secs[1].left_margin.mm) == 30, "余白の書きが読み戻せない")
        out_sec2 = os.path.join(t, "sections_rt.docx")
        d_sr2.save(out_sec2)
        back_sec = pydocx.Document(out_sec2)
        check(len(back_sec.sections) == 2, "往復で節が消えた")
        check(round(back_sec.sections[1].left_margin.mm) == 30,
              f"うちの余白を本家が読めない: {back_sec.sections[1].left_margin.mm}")
        check(round(back_sec.sections[1].page_width.mm) == 297,
              "差し替えで紙の大きさが崩れた")

        # --- 節を足す: 末尾で切り、前の分が1節目になる(本家と同じ切り方)-------
        d_as = office_doc.Doc()
        d_as.add_paragraph("一節目")
        s_new = d_as.add_section(WD_SECTION.NEW_PAGE)   # 本家の enum をそのまま
        d_as.add_paragraph("二節目")
        check(len(d_as.sections) == 2, f"節の数: {len(d_as.sections)}")
        # 新しい節の紙を変えても、前の節は変わらない(節ごとに効く)
        s_new.page_width = OMm(297)
        s_new.page_height = OMm(210)
        check(d_as.sections[0].orientation == "portrait"
              and d_as.sections[1].orientation == "landscape",
              f"節ごとの紙: {[x.orientation for x in d_as.sections]}")
        out_as = os.path.join(t, "add_section.docx")
        d_as.save(out_as)
        back_as = pydocx.Document(out_as)
        check(len(back_as.sections) == 2,
              f"うちが足した節を本家が読めない: {len(back_as.sections)}")
        check(round(back_as.sections[1].page_width.mm) == 297,
              f"新しい節の紙が本家で違う: {back_as.sections[1].page_width.mm}")
        check([p.text for p in back_as.paragraphs if p.text]
              == ["一節目", "二節目"], "節を足したら字が変わった")
        # 続きの節(改ページしない)も作れる
        d_as.add_section("continuous")
        check(len(d_as.sections) == 3, "続きの節が足せない")
        try:
            d_as.add_section(WD_SECTION.EVEN_PAGE)
            check(False, "偶数頁始まりが黙って通った")
        except ValueError:
            pass

        # --- inline_shapes(画像の読みの対)と コメント -------------------------
        d_m2 = office_doc.Doc.open(out_m)  # さっき画像を入れた文書
        shp = d_m2.inline_shapes
        check(len(shp) == 1 and round(shp[0].width.mm) == 30,
              f"inline_shapes: {shp}")
        p0 = d_m2[0]
        p0.add_comment("この行を確認", author="乙")
        check(d_m2.comments[0].text == "この行を確認"
              and d_m2.comments[0].author == "乙"
              and d_m2.comments[0].paragraph.text == p0.text,
              f"コメントの読み書き: {d_m2.comments}")
        out_c = os.path.join(t, "cmt.docx")
        d_m2.save(out_c)
        d_c = office_doc.Doc.open(out_c)
        check(d_c.comments and d_c.comments[0].text == "この行を確認",
              "コメントが保存で消えた")
        # 本家(1.2 以降)がコメント API を持つなら突き合わせる
        back_c = pydocx.Document(out_c)
        if hasattr(back_c, "comments"):
            check(any(c.text == "この行を確認" for c in back_c.comments),
                  f"うちのコメントを本家が読めない: {[c.text for c in back_c.comments]}")

# ==================== 第2歩(足すの背骨): 結合・固定枠・改名・複製・削除・並べ替え
b = office_sheet.Book()
s = b[0]

# 結合: 家の作法(アプリと同じ)— 左上以外の中身は消え、空の左上へは最初の中身が移る
s["B1"] = "題"
s["C2"] = 9
s.merge_cells("A1:C2")
check(s.merged_cell_ranges == ["A1:C2"], f"結合が台帳に載らない: {s.merged_cell_ranges}")
check(s["A1"].value == "題", "空だった左上へ最初の中身が移っていない")
check(s["B1"].value is None and s["C2"].value is None, "呑まれた中身が消えていない")

# 解除: openpyxl と同じ定義 — その範囲そのものが結合でなければ ValueError
try:
    s.unmerge_cells("A1:B1")
    check(False, "結合でない範囲の解除が黙って通った")
except ValueError:
    pass
s.unmerge_cells("A1:C2")
check(s.merged_cell_ranges == [], "解除できていない")

# openpyxl の数字指定でも
s.merge_cells(start_row=1, start_column=1, end_row=2, end_column=2)
check(s.merged_cell_ranges == ["A1:B2"], "数字指定の結合")
s.unmerge_cells(start_row=1, start_column=1, end_row=2, end_column=2)

# 固定枠: A1 形式(openpyxl と同じ定義)
s.freeze_panes = "B2"
check(s.freeze_panes == "B2", f"固定枠: {s.freeze_panes}")
s.freeze_panes = "A1"  # A1 は「固定なし」
check(s.freeze_panes is None, "A1 で固定が解けない")
s.freeze_panes = "A3"  # 上2行だけ
check(s.freeze_panes == "A3", "行だけの固定")
s.freeze_panes = None

# 改名: 式の参照と名前の定義が追随する(openpyxl は追随しない — うちの上位分)
b2 = office_sheet.Book()
b2[0]["A1"] = 42
w2 = b2.create_sheet("集計")
w2["A1"] = "=Sheet1!A1*2"
check(w2["A1"].value == 84, "他のシートへの式")
b2[0].title = "元データ"
check(b2.sheetnames[0] == "元データ", "改名が一覧に出ない")
check(w2.formula("A1") == "=元データ!A1*2", f"改名に式が追随しない: {w2.formula('A1')}")
check(w2["A1"].value == 84, "改名後の再計算")
try:
    w2.title = "元データ"
    check(False, "同じ名前への改名が通った")
except ValueError:
    pass
try:
    w2.title = "a[b]"
    check(False, "使えない字のシート名が通った")
except ValueError:
    pass

# 複製・削除・並べ替え・途中に差す
w3 = b2.copy_worksheet(b2[0])
check(w3.title == "元データ Copy", f"複製の名前: {w3.title}")
check(w3["A1"].value == 42, "複製に中身が写っていない")
w3["A1"] = 1
check(b2[0]["A1"].value == 42, "複製が元とつながったまま(独立していない)")
b2.remove(w3)
check("元データ Copy" not in b2.sheetnames, "削除できていない")
head = b2.create_sheet("先頭", 0)
check(b2.sheetnames[0] == "先頭" and head.title == "先頭", f"途中に差す: {b2.sheetnames}")
b2.move_sheet("先頭", offset=1)
check(b2.sheetnames[1] == "先頭", f"move_sheet の相対のずらし: {b2.sheetnames}")

# 最後の1枚は抜けない(正直に断る)
b3 = office_sheet.Book()
try:
    b3.remove(b3[0])
    check(False, "最後の1枚が抜けた")
except ValueError:
    pass

# openpyxl と読み合う: うちの結合・固定枠が本家に見え、本家の物がうちに見える
if openpyxl is not None:
    with tempfile.TemporaryDirectory() as t:
        out = os.path.join(t, "gokan2.xlsx")
        b4 = office_sheet.Book()
        s4 = b4[0]
        s4["A1"] = "見出し"
        s4.merge_cells("A1:C1")
        s4.freeze_panes = "A2"
        b4.save(out)
        rs = openpyxl.load_workbook(out).active
        check([str(r) for r in rs.merged_cells.ranges] == ["A1:C1"],
              f"うちの結合を openpyxl が読めない: {list(rs.merged_cells.ranges)}")
        check(rs.freeze_panes == "A2", f"うちの固定枠を openpyxl が読めない: {rs.freeze_panes}")

        out2 = os.path.join(t, "opx2.xlsx")
        wb5 = openpyxl.Workbook()
        ws5 = wb5.active
        ws5["A1"] = "題"
        ws5.merge_cells("A1:B2")
        ws5.freeze_panes = "B2"
        wb5.save(out2)
        s5 = office_sheet.Book.open(out2)[0]
        check(s5.merged_cell_ranges == ["A1:B2"], "本家の結合をうちが読めない")
        check(s5.freeze_panes == "B2", f"本家の固定枠をうちが読めない: {s5.freeze_panes}")

# ==================== 第3歩: 画像(xlsx)・表の書き(docx)・polars

# --- add_image: 貼って・見えて・保存で xl/media に入り・読み直しで戻る -----------
PNG_1x1 = (
    b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01"
    b"\x08\x06\x00\x00\x00\x1f\x15\xc4\x89\x00\x00\x00\nIDATx\x9cc\x00\x01"
    b"\x00\x00\x05\x00\x01\r\n-\xb4\x00\x00\x00\x00IEND\xaeB`\x82"
)
b6 = office_sheet.Book()
s6 = b6[0]
s6["A1"] = "グラフの下じき"
s6.add_image(PNG_1x1, "B2")
check(s6.images == [("B2", 1.0, 1.0)], f"貼った画像が見えない: {s6.images}")
s6.add_image(PNG_1x1, "D4", width_px=200, height_px=100)  # 大きさの上書き
with tempfile.TemporaryDirectory() as t:
    out = os.path.join(t, "img.xlsx")
    b6.save(out)
    s7 = office_sheet.Book.open(out)[0]
    check(("B2", 1.0, 1.0) in s7.images and ("D4", 200.0, 100.0) in s7.images,
          f"画像が往復しない: {s7.images}")
    import zipfile as _zf
    with _zf.ZipFile(out) as z:
        media = [n for n in z.namelist() if n.startswith("xl/media/")]
    check(len(media) == 2, f"xl/media に絵が入っていない: {media}")

    # A path string works too (the output of matplotlib's savefig as it is)
    p = os.path.join(t, "e.png")
    with open(p, "wb") as f:
        f.write(PNG_1x1)
    s6.add_image(p, "F1")
    check(len(s6.images) == 3, "径路の add_image が効かない")

# --- docx: add_table / add_row / add_column ------------------------------------
d_j = office_doc.Doc()
t_j = d_j.add_table(2, 3)
check(t_j.shape == (2, 3), f"add_table の形: {t_j.shape}")
t_j.cell(0, 0).text = "品名"
row = t_j.add_row()
check(t_j.shape == (3, 3) and len(row.cells) == 3, "add_row")
row.cells[0].text = "ザボガードF"
t_j.add_column()
check(t_j.shape == (3, 4), f"add_column: {t_j.shape}")
# 表のスタイルは**名前を運ぶ**ようになりました(2026-08-28)。定義は
# 原本の styles.xml が持つ前提で、こちらは名乗りを落とさないだけです
t_s = d_j.add_table(2, 2, style="Table Grid")
check(t_s.style == "Table Grid", f"add_table の style が運べていない: {t_s.style}")

if pydocx is not None:
    with tempfile.TemporaryDirectory() as t:
        out = os.path.join(t, "hyo.docx")
        d_j.save(out)
        back = pydocx.Document(out)
        bt = back.tables[0]
        check(len(bt.rows) == 3, f"うちが組んだ表を本家が読めない: {len(bt.rows)} 行")
        check(len(bt.rows[0].cells) == 4, f"本家の見た列数: {len(bt.rows[0].cells)}")
        check(bt.cell(0, 0).text == "品名" and bt.cell(2, 0).text == "ザボガードF",
              "うちが書いた中身を本家が読めない")

# --- polars: 第一の変換(ソケットに出ない純関数を直接確かめる)------------------
try:
    import polars as pl
except ImportError:
    pl = None
    print("polars が無いので飛ばした", file=sys.stderr)

if pl is not None:
    grid = [["品名", "数"], ["ザボガードF", 4.0], ["ドリル", 2.0]]
    df = xw._grid_to_frame(grid, pl.DataFrame)
    check(df.columns == ["品名", "数"] and df.shape == (2, 2),
          f"polars への変換: {df.columns} {df.shape}")
    check(df["数"].to_list() == [4.0, 2.0], "polars の中身")
    check(xw._to_grid(df) == grid, f"polars からの往復: {xw._to_grid(df)}")
    check(xw._to_grid(pl.Series([1, 2])) == [[1], [2]], "polars の Series")
    # 見出しなし
    df2 = xw._grid_to_frame([[1, 2], [3, 4]], pl.DataFrame, header=False)
    check(df2.shape == (2, 2), "polars header=False")

try:
    import pandas as pd
except ImportError:
    pd = None
    print("pandas が無いので飛ばした", file=sys.stderr)

if pd is not None:
    grid = [["品名", "数"], ["ザボガードF", 4.0]]
    df3 = xw._grid_to_frame(grid, pd.DataFrame)
    check(list(df3.index) == ["ザボガードF"], "pandas の index(従来どおり)")


# --- openpyxl's page setup, sheet names, conditional formats, alignment and charts ---
# The same steps run with the real openpyxl and with officework.openpyxl; both
# files are read by the real openpyxl and what it sees must be the same.
if openpyxl is not None:
    import importlib

    from openpyxl.worksheet.worksheet import Worksheet as _Ws  # noqa: F401
    opx = importlib.import_module("officework.openpyxl")

    def _color(c):
        if c is None:
            return None
        if c.type == "rgb":
            return str(c.rgb)[-6:]
        return (c.type, getattr(c, c.type, None))

    def _dump(path):
        wb = openpyxl.load_workbook(path)
        ws = wb.worksheets[0]
        ps, pm, theirs = ws.page_setup, ws.page_margins, ws.print_options
        spp = ws.sheet_properties.pageSetUpPr
        cf = []
        for rng, rules in ws.conditional_formatting._cf_rules.items():
            for r in rules:
                cs = r.colorScale
                db = r.dataBar
                ic = r.iconSet
                cf.append((
                    str(rng.sqref), r.type, r.operator, tuple(r.formula or ()), r.rank, r.bottom,
                    r.percent, r.text, r.aboveAverage,
                    bool(r.dxf and r.dxf.fill) and _color(r.dxf.fill.bgColor),
                    bool(r.dxf and r.dxf.font) and _color(r.dxf.font.color),
                    cs and ([(o.type, o.val) for o in cs.cfvo], [_color(c) for c in cs.color]),
                    db and ([(o.type, o.val) for o in db.cfvo], _color(db.color), db.showValue),
                    ic and (ic.iconSet, [(o.type, o.val) for o in ic.cfvo], ic.showValue, ic.reverse),
                ))
        def _text(t):
            if t is None:
                return None
            try:
                return "".join(r.t for p in t.tx.rich.p for r in (p.r or []))
            except AttributeError:
                return None

        def _f(x):
            if x is None:
                return None
            ref = x.numRef or x.strRef
            return ref.f.replace("$", "") if ref is not None else None

        def _chart(c):
            sers = []
            for sr in c.series:
                tx = sr.tx
                name = (tx.strRef.f.replace("$", "") if tx is not None and tx.strRef else
                        tx.v if tx is not None else None)
                sers.append((name, _f(sr.cat), _f(sr.val), _f(sr.xVal), _f(sr.yVal),
                             _f(sr.zVal) if hasattr(sr, "zVal") else None))
            ax = lambda a: _text(a.title) if a is not None else None  # noqa: E731
            return (type(c).__name__, getattr(c, "type", None), getattr(c, "grouping", None),
                    _text(c.title), ax(getattr(c, "x_axis", None)), ax(getattr(c, "y_axis", None)),
                    c.legend.position if c.legend is not None else None,
                    (c.anchor._from.col, c.anchor._from.row),
                    (round(c.anchor.ext.width, -3), round(c.anchor.ext.height, -3)), sers)

        return {
            "rowheight": (ws.sheet_format.defaultRowHeight, bool(ws.sheet_format.customHeight)),
            "charts": [_chart(c) for c in ws._charts],
            "setup": (ps.orientation, ps.paperSize, ps.fitToWidth, ps.fitToHeight, ps.scale,
                      spp.fitToPage if spp else None),
            "margins": tuple(round(getattr(pm, k), 3)
                             for k in ("left", "right", "top", "bottom", "header", "footer")),
            "print": (theirs.horizontalCentered, theirs.verticalCentered, bool(theirs.gridLines),
                      bool(theirs.headings)),
            "tab": _color(ws.sheet_properties.tabColor),
            "names": sorted((k, v.attr_text) for k, v in wb.defined_names.items()),
            "sheetnames": [(w.title, sorted((k, v.attr_text) for k, v in w.defined_names.items()))
                           for w in wb.worksheets],
            "cf": sorted(cf, key=repr),
            "align": [(c.coordinate, c.alignment.textRotation, c.alignment.horizontal,
                       bool(c.alignment.wrap_text), bool(c.alignment.shrink_to_fit),
                       c.alignment.indent)
                      for row in ws.iter_rows() for c in row if c.alignment.textRotation
                      or c.alignment.indent or c.alignment.wrap_text or c.alignment.shrink_to_fit],
        }

    def _steps_setup(m, out):
        from openpyxl.styles import Font as _F  # the module under test is `m`
        wb = m.Workbook()
        ws = wb.active
        ws.title = "S"
        ws.append(["a", "b"])
        ws.page_setup.orientation = "landscape"
        ws.page_setup.paperSize = ws.PAPERSIZE_A4
        ws.page_setup.fitToWidth = 1
        ws.page_setup.fitToHeight = 0
        ws.sheet_properties.pageSetUpPr.fitToPage = True
        ws.print_options.horizontalCentered = True
        ws.print_options.verticalCentered = True
        ws.print_options.gridLines = True
        ws.print_options.headings = True
        ws.page_margins.left = ws.page_margins.right = 0.5
        ws.page_margins.header = 0.2
        ws.sheet_properties.tabColor = "1072BA"
        wb.save(out)

    def _steps_default(m, out):
        wb = m.Workbook()
        wb.active.append([1])
        wb.create_sheet("B")
        wb.save(out)

    def _steps_scale(m, out):
        wb = m.Workbook()
        ws = wb.active
        ws.append([1])
        ws.page_setup.scale = 80
        ws.page_setup.orientation = "portrait"
        wb.save(out)

    def _steps_names(m, out):
        from openpyxl.workbook.defined_name import DefinedName as _DN
        wb = m.Workbook()
        ws = wb.active
        ws.title = "4月"
        ws.append([1, 2])
        wb.create_sheet("5月")
        wb.defined_names["全体"] = _DN("全体", attr_text="'4月'!$A$1")
        ws.defined_names["局所"] = _DN("局所", attr_text="'4月'!$B$1")
        wb.save(out)

    def _steps_align(m, out):
        wb = m.Workbook()
        ws = wb.active
        ws["A1"] = "縦"
        ws["A1"].alignment = m.styles.Alignment(textRotation=255, horizontal="center")
        ws["B1"] = "回"
        ws["B1"].alignment = m.styles.Alignment(text_rotation=45, wrapText=True)
        ws["C1"] = "縮"
        ws["C1"].alignment = m.styles.Alignment(shrinkToFit=True, indent=2, horizontal="left")
        wb.save(out)

    def _steps_charts(m, out):
        wb = m.Workbook()
        ws = wb.active
        ws.title = "売上"
        ws.append(["月", "東", "西"])
        for i, (a, b2) in enumerate([(120, 80), (135, 95), (160, 70), (150, 110)], start=1):
            ws.append([f"{i}月", a, b2])
        data = m.chart.Reference(ws, min_col=2, max_col=3, min_row=1, max_row=5)
        cats = m.chart.Reference(ws, min_col=1, min_row=2, max_row=5)
        spots = ["F1", "F20", "F40", "P1", "P20", "P40"]
        for cls, at in zip(("BarChart", "LineChart", "AreaChart", "PieChart", "DoughnutChart",
                            "RadarChart"), spots):
            ch = getattr(m.chart, cls)()
            ch.title = cls
            ch.add_data(data, titles_from_data=True)
            ch.set_categories(cats)
            if cls == "BarChart":
                ch.type = "bar"
                ch.grouping = "stacked"
                ch.overlap = 100
                ch.x_axis.title = "月"
                ch.y_axis.title = "売上"
                ch.legend.position = "b"
                ch.style = 10
            if cls == "LineChart":
                ch.legend = None
            ws.add_chart(ch, at)
        wb.save(out)

    def _steps_cf(m, out):
        from importlib import import_module
        rule = import_module(m.__name__ + ".formatting.rule")
        styles = import_module(m.__name__ + ".styles")
        wb = m.Workbook()
        ws = wb.active
        for i in range(1, 7):
            ws.append([i * 10, i % 3, f"t{i}"])
        red = styles.PatternFill("solid", bgColor="FFC7CE", fgColor="FFC7CE")
        ws.conditional_formatting.add("A1:A6", rule.CellIsRule(
            operator="lessThan", formula=["30"], fill=red, font=styles.Font(color="9C0006")))
        ws.conditional_formatting.add("A1:A6", rule.CellIsRule(
            operator="between", formula=["20", "40"], font=styles.Font(bold=True)))
        ws.conditional_formatting.add("B1:B6", rule.FormulaRule(
            formula=["B1>A1/20"], font=styles.Font(bold=True, color="006100")))
        ws.conditional_formatting.add("A1:A6", rule.ColorScaleRule(
            start_type="min", start_color="FFFFFF", end_type="max", end_color="63BE7B"))
        ws.conditional_formatting.add("B1:B6", rule.ColorScaleRule(
            start_type="num", start_value=0, start_color="F8696B",
            mid_type="percentile", mid_value=50, mid_color="FFEB84",
            end_type="num", end_value=2, end_color="63BE7B"))
        ws.conditional_formatting.add("A1:A6", rule.DataBarRule(
            start_type="min", end_type="max", color="638EC6", showValue=False))
        ws.conditional_formatting.add("B1:B6", rule.IconSetRule(
            "3Arrows", "percent", [0, 33, 67], reverse=True))
        ws.conditional_formatting.add("A1:A6", rule.Rule(type="top10", rank=2, bottom=True))
        ws.conditional_formatting.add("B1:B6", rule.Rule(type="duplicateValues"))
        # With the formula, as Excel needs it. (Without one, openpyxl writes none; officework does)
        ws.conditional_formatting.add("C1:C6", rule.Rule(type="containsText", operator="containsText",
                                                         text="t2", formula=['NOT(ISERROR(SEARCH("t2",C1)))']))
        wb.save(out)

    with tempfile.TemporaryDirectory() as t:
        for name, fn in (("setup", _steps_setup), ("default", _steps_default),
                         ("scale", _steps_scale), ("names", _steps_names),
                         ("align", _steps_align), ("cf", _steps_cf),
                         ("charts", _steps_charts)):
            a, b = os.path.join(t, name + "_real.xlsx"), os.path.join(t, name + "_ow.xlsx")
            fn(openpyxl, a)
            fn(opx, b)
            da, db_ = _dump(a), _dump(b)
            for k in da:
                check(da[k] == db_[k], f"openpyxl steps '{name}': {k} differs\n  openpyxl  {da[k]}\n  officework {db_[k]}")

        # chart.width and height (cm, openpyxl's unit) set the size of the drawn chart.
        # Saved, a chart is a chart part and the real openpyxl reads it back (above).
        from officework import sheet as _ow
        bk = _ow.Book()
        sh = bk[0]
        sh.append(["m", "v"])
        for i in range(3):
            sh.append([f"{i}", i + 1])
        ch = opx.chart.BarChart()
        ch.add_data(opx.chart.Reference(sh, min_col=2, min_row=1, max_row=4), titles_from_data=True)
        info = ch._draw_args()
        check(abs(info["width"] - 15 / 2.54 * 96) < 1e-6 and abs(info["height"] - 7.5 / 2.54 * 96) < 1e-6,
              f"default chart size 15 x 7.5 cm is not in px at 96 dpi: {info['width']} x {info['height']}")

    # Kinds only officework.openpyxl's facade offers beyond the compared steps: the saved
    # file must still be a chart the real openpyxl reads, of the right type, with refs.
    with tempfile.TemporaryDirectory() as t:
        wb = opx.Workbook()
        ws = wb.active
        ws.title = "D"
        ws.append(["x", "y", "z"])
        for i in range(1, 6):
            ws.append([i, i * i, i + 10])
        ref = opx.chart.Reference(ws, min_col=1, max_col=3, min_row=1, max_row=6)
        for cls, want in (("ScatterChart", "ScatterChart"), ("BubbleChart", "BubbleChart"),
                          ("StockChart", "StockChart"), ("SurfaceChart", "SurfaceChart")):
            ch = getattr(opx.chart, cls)()
            ch.add_data(ref, titles_from_data=True)
            ws.add_chart(ch, "H" + str(1 + 20 * ("ScatterChart", "BubbleChart", "StockChart", "SurfaceChart").index(cls)))
        path = os.path.join(t, "kinds.xlsx")
        wb.save(path)
        got = openpyxl.load_workbook(path).worksheets[0]._charts
        names = [type(c).__name__ for c in got]
        check(names == ["ScatterChart", "BubbleChart", "StockChart", "SurfaceChart"],
              f"chart kinds read back by openpyxl: {names}")
        sc = got[0].series[0]
        check(sc.xVal.numRef.f == "'D'!$A$2:$A$6" and sc.yVal.numRef.f == "'D'!$B$2:$B$6",
              f"scatter refs: {sc.xVal.numRef.f} {sc.yVal.numRef.f}")

    # A chart saved by officework is kept when the file is opened and saved again, and a chart
    # added then does not take the place of the first one.
    with tempfile.TemporaryDirectory() as t:
        wb = opx.Workbook()
        ws = wb.active
        ws.title = "R"
        ws.append(["k", "v"])
        for i in range(1, 4):
            ws.append([f"k{i}", i])
        ch = opx.chart.BarChart()
        ch.title = "first"
        ch.add_data(opx.chart.Reference(ws, min_col=2, min_row=1, max_row=4), titles_from_data=True)
        ch.set_categories(opx.chart.Reference(ws, min_col=1, min_row=2, max_row=4))
        ws.add_chart(ch, "D1")
        p1, p2 = os.path.join(t, "one.xlsx"), os.path.join(t, "two.xlsx")
        wb.save(p1)
        again = office_sheet.Book.open(p1)
        again[0].add_chart("line", data="B1:B4", categories="A2:A4", at="D20", title="second")
        again.save(p2)
        got = openpyxl.load_workbook(p2).worksheets[0]._charts
        check([type(c).__name__ for c in got] == ["BarChart", "LineChart"],
              f"charts after open, add and save: {[type(c).__name__ for c in got]}")
        check(got[0].series[0].val.numRef.f == "'R'!$B$2:$B$4", "first chart's series after the round trip")

    # Rows and columns that come in or go take everything with them: the formulas of the other
    # sheets, the names, the ranges of the charts and the pictures, as in the program.
    with tempfile.TemporaryDirectory() as t:
        wb = openpyxl.Workbook()
        ws = wb.active
        ws.title = "One"
        for r in [["k", "v"], ["a", 1], ["b", 2], ["c", 3]]:
            ws.append(r)
        ch = openpyxl.chart.BarChart()
        ch.add_data(openpyxl.chart.Reference(ws, min_col=2, min_row=1, max_row=4), titles_from_data=True)
        ws.add_chart(ch, "D8")
        wb.create_sheet("Two")["A1"] = "=SUM(One!B2:B4)"
        wb.defined_names["last"] = openpyxl.workbook.defined_name.DefinedName("last", attr_text="One!$B$4")
        p1, p2 = os.path.join(t, "lines.xlsx"), os.path.join(t, "lines2.xlsx")
        wb.save(p1)

        def seen(path):
            b = openpyxl.load_workbook(path)
            c = b["One"]._charts[0]
            return (b["Two"]["A1"].value, b.defined_names["last"].attr_text.replace("'", ""),
                    c.series[0].val.numRef.f.replace("'", ""), c.anchor._from.row)

        bk = office_sheet.Book.open(p1)
        bk["One"].insert_rows(3, 2)
        bk.save(p2)
        got = seen(p2)
        check(got == ("=SUM(One!B2:B6)", "One!$B$6", "One!$B$2:$B$6", 9), f"after insert_rows: {got}")
        check(bk["Two"]["A1"].value == 6 or bk["Two"].value("A1") == 6, "the sum of the other sheet")
        bk["One"].delete_rows(3, 2)
        bk.save(p2)
        got = seen(p2)
        check(got == ("=SUM(One!B2:B4)", "One!$B$4", "One!$B$2:$B$4", 7), f"after delete_rows: {got}")

print("OK")
