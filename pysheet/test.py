# officework.sheet(pysheet)の検査。Rust 側の tests/python_smoke.rs から呼ばれる。
# 手で回すなら:
#   cargo build -p pysheet
#   mkdir -p /tmp/os/officework && cp target/debug/lib_sheet.so /tmp/os/officework/_sheet.so
#   PYTHONPATH=/tmp/os python3 pysheet/test.py
import os
import sys
import tempfile

from officework import sheet as office_sheet

def check(cond, msg):
    if not cond:
        print(f"NG: {msg}", file=sys.stderr)
        sys.exit(1)

# --- 作って・計算して・保存して・読み直す -----------------------------------
b = office_sheet.Book()
s = b[0]
s["A1"] = "ザボガードF F-02"
s["B1"] = 4
s["C1"] = 125000
s["D1"] = "=B1*C1"
s["D2"] = "=ROUND(D1*0.1,0)"
s["D3"] = "=D1+D2"
check(s["D3"].value == 550000, f"式が計算されない: {s['D3'].value}")
check(s.formula("D3") == "=D1+D2", "編集欄に式が戻らない")
# **整数は int、小数は float**(2026-08-15 に openpyxl に合わせた)。
# 前は何でも float で返していたので、340 が 340.0 になり、品番や個数を
# 見せる前に毎回 int() が要った。中は f64 のまま
check(isinstance(s["B1"].value, int) and s["B1"].value == 4, "整数が int で返らない")
s["B2"] = 4.5
check(isinstance(s["B2"].value, float) and s["B2"].value == 4.5, "小数が float で返らない")
check(s["Z9"].value is None, "空セルが None でない")

with tempfile.TemporaryDirectory() as d:
    out = os.path.join(d, "round.xlsx")
    b.save(out)
    b2 = office_sheet.Book.open(out)
    s2 = b2[0]
    check(s2["A1"].value == "ザボガードF F-02", "日本語が往復しない")
    check(s2["D3"].value == 550000, "式が保存されず再計算できない")
    check(s2.formula("D1") == "=B1*C1", "式そのものが往復しない")

# --- 型: bool は bool のまま、None は消す ------------------------------------
s["E1"] = True
check(s["E1"].value is True, "bool が bool で返らない")
s["A1"] = None
check(s["A1"].value is None, "None で消えない")

# --- 文字列は**そのまま置く**(2026-08-15 に「打ったのと同じ解釈」から改めた)--
#
# 前の決めは「Python から置く字も calc で打った字と同じに読む」で、
# `"123"` は数の 123 に、`"0001"` は数の 1 になっていた。**改めた理由**:
# この package は「openpyxl の代替」と名乗っており、openpyxl は文字を文字の
# まま置く。そして品番・郵便番号・電話番号・会員番号は**頭の 0 が意味を持つ**
# ので、数にされると壊れる(種苗の会の見本で実際に踏んだ)。
# 打鍵の側は変えていない — calc で 0001 と打てば今までどおり数の 1 になる
# (それは Excel と同じで正しい)。**ファイルの口と打鍵の口を分けた**という
# 改めで、経緯は docs/design/python.ja.md
s["F1"] = "123"
check(s["F1"].value == "123", "数字に見える字が数にされた(openpyxl は字のまま)")
s["F2"] = "0001"
check(s["F2"].value == "0001", "品番の頭の 0 が落ちた")
s["F3"] = 123
check(s["F3"].value == 123 and isinstance(s["F3"].value, int), "数を置いたら数で返るべき")

# --- datetime は Excel の通し番号で持ち、読むと datetime で返る ---------------
#
# **中では通し番号、読むと日付**です(openpyxl と同じ)。生の通し番号は
# `ws.raw_value("G1")` で見られます。2026-08-27 に読む側を本家に合わせました
import datetime
EPOCH = datetime.date(1899, 12, 30)   # Excel の通し番号の起点
d = datetime.date(2026, 8, 5)
s["G1"] = d
check(s.raw_value("G1") == (d - EPOCH).days, f"date が通し番号にならない: {s.raw_value('G1')}")
check(s["G1"].value == d, f"日付が date で返らない: {s['G1'].value!r}")
s["G2"] = "=YEAR(G1)"
s["G3"] = "=MONTH(G1)"
check((s["G2"].value, s["G3"].value) == (2026, 8),
      f"通し番号が DATE 関数の規約とずれている: YEAR={s['G2'].value} MONTH={s['G3'].value}")
s["G4"] = datetime.datetime(2026, 8, 5, 18, 0, 0)
check(abs(s.raw_value("G4") - ((d - EPOCH).days + 0.75)) < 1e-9,
      f"datetime の時刻が日の割合にならない: {s.raw_value('G4')}")
check(s["G4"].value == datetime.datetime(2026, 8, 5, 18, 0, 0),
      f"日時が datetime で返らない: {s['G4'].value!r}")
s["G5"] = datetime.time(6, 0)
check(abs(s.raw_value("G5") - 0.25) < 1e-9, f"time が日の割合にならない: {s.raw_value('G5')}")
check(s.nama("G5") == s.raw_value("G5"), "the name of before 0.24 is gone")
check(s["G5"].value == datetime.time(6, 0), f"時刻が time で返らない: {s['G5'].value!r}")
try:
    s["G6"] = object()
    check(False, "置けない型を黙って受けた")
except TypeError:
    pass

# --- 行の出し入れで式の参照も動く(明細行を増やす操作)------------------------
b3 = office_sheet.Book()
t = b3[0]
for i, n in enumerate([100, 200, 300], start=1):
    t[f"A{i}"] = n
t["A4"] = "=SUM(A1:A3)"
t.insert_row(2)                       # 2行目に空行 → 明細が1行増える
check(t.formula("A5") == "=SUM(A1:A4)", f"行を挿しても参照が伸びない: {t.formula('A5')}")
t["A2"] = 50
check(t["A5"].value == 650, f"挿した行に打った値が合計に入らない: {t['A5'].value}")
t.remove_row(2)
check(t["A4"].value == 600, f"行を抜いた後の合計が違う: {t['A4'].value}")

# --- 表示形式は据え置き(値を差し替えても書式が残るのが存在理由)--------------
# 書式は Python からは作れない(作るのは calc の仕事)ので、実物で確かめる
real = "/mnt/sdb/home/dev/ドキュメント/機構/yoryou-yoshiki/実施要領様式7_提案見積書.xlsx"
if os.path.exists(real):
    rb = office_sheet.Book.open(real)
    rs = rb[0]
    check(rs["B1"].value == "（様式７）", f"実物の中身が読めない: {rs['B1'].value}")
    merges = rs.merges
    check(len(merges) > 0, "実物の様式にセル結合が無いことになっている")
    rows, cols = rs.shape
    check(rows > 0 and cols > 0, "実物の範囲が取れない")
    rs["A30"] = "サンプル商事株式会社"
    rs["C30"] = "=B30*100"
    rs["B30"] = 3
    check(rs["C30"].value == 300, "実物の上で式が効かない")
    with tempfile.TemporaryDirectory() as d:
        out = os.path.join(d, "様式7_差込.xlsx")
        rb.save(out)
        rb2 = office_sheet.Book.open(out)
        rs2 = rb2[0]
        check(rs2["A30"].value == "サンプル商事株式会社", "差し込んだ値が保存されない")
        check(rs2["B1"].value == "（様式７）", "元の内容が壊れた")
        check(rs2.merges == merges, "保存でセル結合が崩れた(帳票の枠が壊れた)")
        import zipfile
        with zipfile.ZipFile(out) as z:
            names = z.namelist()
        check("xl/styles.xml" in names, "書式ごと消えた")
else:
    print("実物の様式が無いので、その分の検査は飛ばした", file=sys.stderr)

# --- polars 連携(polars がある環境でだけ回る)--------------------------------
# 集計は polars、枠は sheet — 分業の橋そのものの検査。
# 開発機では .venv(miniforge)+ abi3 の .so で:
#   cargo build -p pysheet --release --features extension-module
#   mkdir -p /tmp/os && cp target/release/liboffice_sheet.so /tmp/os/office_sheet.so
#   PYTHONPATH=/tmp/os .venv/bin/python pysheet/test.py
try:
    import polars as pl
except ImportError:
    print("polars が無いので、その分の検査は飛ばした", file=sys.stderr)
else:
    df = pl.DataFrame({"品名": ["甲", "甲", "乙"], "金額": [100, 150, 40]})
    g = df.group_by("品名").agg(pl.col("金額").sum()).sort("品名")
    pb = office_sheet.Book()
    ps = pb[0]
    for i, (name, total) in enumerate(g.iter_rows(), start=1):
        ps[f"A{i}"] = name
        ps[f"B{i}"] = float(total)
    ps["B3"] = "=SUM(B1:B2)"
    check(ps["B3"].value == 290, f"polars の集計が差し込めない: {ps['B3'].value}")
    back = pl.DataFrame(ps.values(), orient="row")
    check(back.shape == (3, 2), f"values() が DataFrame にならない: {back.shape}")
    # docs/ja/df-manual.adoc「Python で書くと」の例。=df(売上[金額] = 売上[単価] * 売上[数量])
    # と =df(税率 = 0.1, 売上[税額] = 売上[金額] * 税率) を polars で書いた物
    売上 = pl.DataFrame({
        "品名": ["A4 コピー用紙", "トナー", "ファイル"],
        "単価": [420, 8900, 180],
        "数量": [30, 2, 50],
    })
    売上 = 売上.with_columns((pl.col("単価") * pl.col("数量")).alias("金額"))
    税率 = 0.1
    売上 = 売上.with_columns((pl.col("金額") * 税率).alias("税額"))
    check(売上["金額"].to_list() == [12600, 17800, 9000], f"df の手引きの金額が違う: {売上['金額'].to_list()}")
    check([round(x) for x in 売上["税額"].to_list()] == [1260, 1780, 900], f"df の手引きの税額が違う: {売上['税額'].to_list()}")

    # write_df / read_df — 表を 1 回で置き、1 回で読む(Arrow の
    # __arrow_c_stream__。DESIGN「決め: Python との表のやり取りは Arrow」2026-10-17)
    import datetime as _dt
    df = pl.DataFrame({
        "品名": ["甲", "乙", None, ""],
        "数量": [1, 2, None, 4],
        "単価": [1.5, 2.5, 3.5, None],
        "納品": [_dt.date(2026, 10, 17), _dt.date(2026, 1, 1), None, _dt.date(1999, 12, 31)],
        "更新": [_dt.datetime(2026, 10, 17, 9, 30), None, _dt.datetime(2000, 2, 29, 23, 59, 59), _dt.datetime(2026, 1, 1)],
        "済": [True, False, None, True],
        "区分": pl.Series(["a", "b", "a", None], dtype=pl.Categorical),
    })
    wb = office_sheet.Book()
    ws = wb[0]
    ws["A1"].number_format = "#,##0"           # 書式は据え置かれる
    ws["B2"].number_format = "0.0"
    rows, cols = ws.write_df(df, "A1")
    check((rows, cols) == (5, 7), f"write_df の返りが違う: {(rows, cols)}")
    check(ws["A1"].value == "品名" and ws["G1"].value == "区分", "列の名前が 1 行目に無い")
    check(ws["B2"].value == 1 and ws["B2"].number_format == "0.0", f"数量と書式: {ws['B2'].value} {ws['B2'].number_format}")
    check(ws["A4"].value is None and ws["A5"].value is None, "null と空の文字が空のセルにならない")
    check(ws["D2"].number_format == "yyyy/m/d" and ws.display("D2") == "2026/10/17", f"日付: {ws['D2'].number_format} {ws.display('D2')}")
    check(ws.display("E4") == "2000/2/29 23:59", f"日時: {ws.display('E4')}")
    check(ws["F2"].value is True and ws["F3"].value is False, "論理値が置けない")
    check(ws["G2"].value == "a" and ws["G3"].value == "b" and ws["G5"].value is None, f"Categorical: {ws['G2'].value} {ws['G5'].value}")
    ws["H1"] = "金額"
    for r in range(2, 6):
        ws[f"H{r}"] = f"=B{r}*C{r}"
    back = ws.read_df()
    check(back.shape == (4, 8), f"read_df の形: {back.shape}")
    check(back.columns == ["品名", "数量", "単価", "納品", "更新", "済", "区分", "金額"], f"列の名前: {back.columns}")
    check(back["数量"].dtype == pl.Int64 and back["数量"].to_list() == [1, 2, None, 4], f"数量: {back['数量']}")
    check(back["単価"].dtype == pl.Float64, f"単価の型: {back['単価'].dtype}")
    check(back["納品"].dtype == pl.Date and back["納品"][0] == _dt.date(2026, 10, 17), f"納品: {back['納品']}")
    check(back["更新"].dtype == pl.Datetime("us") and back["更新"][2] == _dt.datetime(2000, 2, 29, 23, 59, 59), f"更新: {back['更新']}")
    check(back["済"].dtype == pl.Boolean and back["済"].to_list() == [True, False, None, True], f"済: {back['済']}")
    check(back["区分"].dtype == pl.String and back["区分"].to_list() == ["a", "b", "a", None], f"区分: {back['区分']}")
    check(back["金額"].to_list() == [1.5, 5.0, 0.0, 0.0], f"数式の結果(空のセルは 0): {back['金額'].to_list()}")
    # 見出し無しで置き、範囲で読む
    ws2 = wb.create_sheet("値だけ")
    ws2.write_df(df.select("品名", "数量"), "B3", header=False)
    check(ws2["B3"].value == "甲" and ws2["C6"].value == 4, "見出し無しの置き方")
    part = ws2.read_df("B3:C6", header=False)
    check(part.columns == ["column_0", "column_1"] and part["column_1"].to_list() == [1, 2, None, 4], f"範囲の読み: {part}")
    # 混ざった列は文字で返る
    ws3 = wb.create_sheet("混在")
    ws3["A1"] = "x"
    ws3["A2"] = 12
    ws3["A3"] = True
    mixed = ws3.read_df(header=False)
    check(mixed["column_0"].dtype == pl.String and mixed["column_0"].to_list() == ["x", "12", "TRUE"], f"混ざった列: {mixed}")

# ── シートの名前は文字列でも渡せる(remove / copy_worksheet)────────────
# 前は Sheet しか受けず、名前を渡すと `.title` が無くて TypeError で
# 止まっていました。openpyxl の見本は Sheet を渡しますが、手引きは名前で
# 書いている所があります
b = office_sheet.Book()
b.create_sheet("控え")
c = b.copy_worksheet("控え")
check(c.title == "控え Copy", f"名前で写した物の名前が違う: {c.title}")
b.remove("控え Copy")
check(b.sheetnames == ["Sheet1", "控え"], f"名前で抜けない: {b.sheetnames}")
b.remove(b["控え"])
check(b.sheetnames == ["Sheet1"], f"Sheet で抜けない: {b.sheetnames}")

# ── 入力規則の文言(入力メッセージ・エラーメッセージ)が xlsx に残る ──────
# 前は add_data_validation が promptTitle / prompt / errorTitle / error を
# 渡していなかったので、Excel で開いても文言が出ませんでした
with tempfile.TemporaryDirectory() as t:
    b = office_sheet.Book()
    s = b[0]
    dv = office_sheet.DataValidation(type="list", formula1='"見積,注文"', allow_blank=True)
    dv.promptTitle = "区分"
    dv.prompt = "一覧から選びます"
    dv.errorTitle = "区分が違います"
    dv.error = "見積か注文にしてください"
    dv.add("B2:B10")
    s.add_data_validation(dv)
    out = os.path.join(t, "規則.xlsx")
    b.save(out)
    import zipfile
    with zipfile.ZipFile(out) as z:
        x = z.read("xl/worksheets/sheet1.xml").decode("utf-8")
    for k in ('promptTitle="区分"', 'prompt="一覧から選びます"',
              'errorTitle="区分が違います"', 'error="見積か注文にしてください"',
              'errorStyle="stop"'):
        check(k in x, f"入力規則の文言が xlsx に無い: {k}")
    m = office_sheet.load_workbook(out)[0]._s.validation_messages
    check(m == [("B2:B10", "区分", "一覧から選びます", "stop", "区分が違います", "見積か注文にしてください")],
          f"読み直した入力規則の文言が違う: {m}")

# **エンジンの側にある名前は、包みからも代入できる。** 読む側は前から
# 通していたのに代入だけ断っていたので、`ws.paper_size = ws.PAPERSIZE_A4` が
# 「項目はありません」で止まりました(2026-09-08、受け入れ試験の5枚で)
b = office_sheet.Book()
s = b[0]
s.paper_size = s.PAPERSIZE_A4
check(s.paper_size == 9, f"paper_size が入らない: {s.paper_size!r}")
s.orientation = "landscape"
check(s.orientation == "landscape", f"orientation が入らない: {s.orientation!r}")
try:
    s.paper_size_e = 9
    check(False, "打ち間違いの代入が通った")
except AttributeError as e:
    check("paper_size" in str(e), f"近い名前を添えていない: {e}")

# **入力規則は、シートに足した後で範囲を決めてもよい**(openpyxl の順。
# `ws.add_data_validation(dv)` → `dv.add("D12")`。2026-09-08、受け入れ試験の申込書で)
b = office_sheet.Book()
s = b[0]
dv = office_sheet.DataValidation(type="list", formula1='"はい,いいえ"')
s.add_data_validation(dv)
dv.add("D12")
check(any(r == "D12" for r, *_ in s._s.validation_messages), "後から足した範囲に入力規則が付かない")
# 1マスだけの結合は何もしない(openpyxl は "D12:D12" を受ける)
s.merge_cells("D12:D12")

# The draw list of a filled form: fields by data item, placed on the page,
# and a new value written back into the data (docs/design/drawlist.ja.adoc)
with tempfile.TemporaryDirectory() as d:
    with open(os.path.join(d, "f.form.adoc"), "w", encoding="utf-8") as f:
        f.write("= 様式\n\n.様式\n|===\n|{氏名} |{日付.年}年{日付.月}月\n|{本人希望.1} |\n|{本人希望.2} |\n|===\n")
    with open(os.path.join(d, "d.sheet.adoc"), "w", encoding="utf-8") as f:
        f.write("= データ\n\n.基本\n|===\n|氏名 |山田 太郎\n|日付 |2026-09-24\n|本人希望 |一 +\n二\n|===\n")
    form = office_sheet.Book.open(os.path.join(d, "f.form.adoc"))
    data = office_sheet.Book.open(os.path.join(d, "d.sheet.adoc"))
    dl = office_sheet.Book.fill(form, data).draw_list()
    check(dl["version"] == "0.2", f"描画一覧の版が違う: {dl['version']}")
    page = dl["pages"][0]
    fields = {f["name"]: f for f in page["fields"]}
    check(sorted(fields) == ["日付", "本人希望", "氏名"], f"欄の名前が違う: {sorted(fields)}")
    check(fields["日付"]["kind"] == "date" and fields["日付"]["value"] == "2026-09-24", f"日付の欄: {fields['日付']}")
    check(fields["本人希望"]["kind"] == "multiline", f"本人希望の欄: {fields['本人希望']}")
    x, y, w, h = fields["本人希望"]["rect"]
    _, y1, _, h1 = fields["氏名"]["rect"]
    check(abs(y - (y1 + h1)) < 0.05 and h > h1 * 1.5, f"本人希望の四角が 2 行を含まない: {fields['本人希望']['rect']}")
    texts = [it["text"] for it in page["items"] if it["type"] == "text"]
    check("山田 太郎" in texts, f"字が描画一覧に無い: {texts}")
    check(all(it["baseline"] > it["top"] for it in page["items"] if it["type"] == "text"), "上端がベースラインより下にある")
    data.set_field("氏名", "山田 花子")
    texts = [it["text"] for it in office_sheet.Book.fill(form, data).draw_list()["pages"][0]["items"] if it["type"] == "text"]
    check("山田 花子" in texts, f"直した値で描き直されない: {texts}")
    check(office_sheet.Book.fill(form, data).missing == [], "全部ある名前を無いと言った")
    # A name the data lacks altogether is filled with nothing and said
    with open(os.path.join(d, "g.form.adoc"), "w", encoding="utf-8") as f:
        f.write("= 様式\n\n.様式\n|===\n|{氏名} |{電話}\n|===\n")
    import warnings
    with warnings.catch_warnings(record=True) as w:
        warnings.simplefilter("always")
        g = office_sheet.Book.fill(office_sheet.Book.open(os.path.join(d, "g.form.adoc")), data)
    check(g.missing == ["電話"], f"データに無い名前: {g.missing}")
    check(any("電話" in str(x.message) for x in w), f"警告が出ない: {[str(x.message) for x in w]}")
    check(g.draw_list()["missing"] == ["電話"], "描画一覧に missing が無い")
    # Rows that do not fit the form go on to a 別紙
    with open(os.path.join(d, "t.form.adoc"), "w", encoding="utf-8") as f:
        f.write("= 様式\n\n.様式\n|===\n|{経歴.1.年} |{経歴.1.内容}\n|===\n")
    with open(os.path.join(d, "t.sheet.adoc"), "w", encoding="utf-8") as f:
        f.write("= データ\n\n.経歴\n|===\n|年 |内容\n\n|2009 |入学\n|2013 |卒業\n|2013 |入社\n|===\n")
    tb = office_sheet.Book.fill(office_sheet.Book.open(os.path.join(d, "t.form.adoc")),
                                office_sheet.Book.open(os.path.join(d, "t.sheet.adoc")))
    check(tb.overflow == [("経歴", 2, 3)], f"別紙に回った表: {tb.overflow}")
    check(tb.sheet_names[-1] == "別紙", f"別紙のシートが無い: {tb.sheet_names}")
    vals = [c.value for row in tb["別紙"].iter_rows() for c in row if c.value]
    check("卒業" in vals and "入社" in vals and "入学" not in vals, f"別紙の中身: {vals}")
    # A choice: the options are shown, and the chosen one is circled
    with open(os.path.join(d, "c.form.adoc"), "w", encoding="utf-8") as f:
        f.write("= 様式\n\n.様式\n|===\n|{氏名} |※ {性別:男 ・ 女}\n|===\n")
    data.set_field("性別", "女")
    c = office_sheet.Book.fill(office_sheet.Book.open(os.path.join(d, "c.form.adoc")), data)
    check(c[0]["B1"].value == "※ 男 ・ 女", f"選択肢の字: {c[0]['B1'].value!r}")
    dl = c.draw_list()
    fc = [f for f in dl["pages"][0]["fields"] if f["name"] == "性別"]
    check(fc and fc[0]["kind"] == "choice" and fc[0]["options"] == ["男", "女"] and fc[0]["value"] == "女",
          f"選択肢の欄: {fc}")
    plain = office_sheet.Book.fill(office_sheet.Book.open(os.path.join(d, "g.form.adoc")), data).draw_list()
    # The circle is one outline: a path with a stroke
    drawn = lambda x: sum(1 for it in x["pages"][0]["items"] if it["type"] == "path" and it["stroke"])
    check(drawn(dl) == drawn(plain) + 1, "選んだ字を囲む丸が無い")

# A book written as adoc with its look apart, fonts replaced, a shape made a field
with tempfile.TemporaryDirectory() as d:
    b = office_sheet.Book()
    s = b[0]
    s["A1"] = "{氏名}"
    s._s.set_fmt("A1", font="ＭＳ 明朝", size=12)
    s._s.set_row_height(1, 20.0)
    s._s.margins_mm = (15.0, 10.0, 19.0, 10.0)
    s._s.print_scale = 90
    s._s.add_shape("rect", "C3", 120, 160, line="000000", text="写真をはる位置")
    check(b.fonts_used()[0] == "ＭＳ 明朝", f"使っている書体: {b.fonts_used()}")
    check(b.replace_fonts({"ＭＳ 明朝": "BIZ UD明朝"}) == 1, "書体を置き換えない")
    check(s._s.fmt("A1")["font"] == "BIZ UD明朝", f"置き換えた書体: {s._s.fmt('A1')}")
    s._s.set_shape(0, field="写真")
    check(s._s.shapes[0]["field"] == "写真", f"図形の欄: {s._s.shapes[0]}")
    check((s._s.margins_mm, s._s.print_scale) == ((15.0, 10.0, 19.0, 10.0), 90), "余白と倍率")
    b.set_default_font("BIZ UD明朝", 11.0)
    form = os.path.join(d, "x.form.adoc")
    b.save(form, attributes=[("template", "x"), ("出典", "見本")])
    b.save_look(os.path.join(d, "x.tmpl.adoc"))
    text = open(form, encoding="utf-8").read()
    check(":template: x\n:出典: 見本\n" in text, f"属性が書かれない: {text[:80]!r}")
    back = office_sheet.Book.open(form)
    check(back[0]["A1"].value == "{氏名}", "adoc から読み戻せない")
    check(back[0]._s.fmt("A1").get("size") == 12.0, f"見た目がテンプレートから戻らない: {back[0]._s.fmt('A1')}")
    check(back[0]._s.shapes[0]["field"] == "写真", "図形の欄が戻らない")
    # The new form: `:書式: y` and `書式/y.tmpl.adoc` in the folder of the book
    form2 = os.path.join(d, "y.form.adoc")
    b.save(form2, attributes=[("書式", "y")])
    b.save_look(os.path.join(d, "書式", "y.tmpl.adoc"))
    back2 = office_sheet.Book.open(form2)
    check(back2[0]._s.fmt("A1").get("size") == 12.0, f"見た目が書式から戻らない: {back2[0]._s.fmt('A1')}")

# A shape can be named: the name is kept in an xlsx (a 角印 box of a form)
with tempfile.TemporaryDirectory() as d:
    b = office_sheet.Book()
    ws = b[0]
    ws.add_shape("rect", "E1", 80, 80, line="C00000", text="角印", name="角印")
    x = os.path.join(d, "named.xlsx")
    b.save(x)
    names = [sp["name"] for sp in office_sheet.Book.open(x)[0].shapes]
    check("角印" in names, f"the shape's name is not kept: {names}")

# A shape of a received xlsx is carried by the original drawing part, so the save
# would drop an edit of it: it is refused. A shape made in the app, and a shape of
# a book with no original (the adoc form above), can be edited
with tempfile.TemporaryDirectory() as d:
    b = office_sheet.Book()
    b[0]._s.add_shape("rect", "C3", 120, 160, line="000000", text="受け取る図形")
    x0 = os.path.join(d, "shape0.xlsx")
    b.save(x0)
    # A shape this program wrote comes back as its own; take the mark out so that it is
    # read as a shape of another program
    import zipfile
    x = os.path.join(d, "shape.xlsx")
    with zipfile.ZipFile(x0) as zip_in, zipfile.ZipFile(x, "w", zipfile.ZIP_DEFLATED) as zip_out:
        for it in zip_in.infolist():
            data = zip_in.read(it.filename)
            if it.filename.startswith("xl/drawings/") and it.filename.endswith(".xml"):
                data = data.replace(b"<!--aiseed-office:own-->", b"")
            zip_out.writestr(it, data)
    r = office_sheet.Book.open(x)
    try:
        r[0]._s.set_shape(0, text="変える")
        check(False, "受け取った図形の編集が通った")
    except ValueError as e:
        check("受け取った図形 0" in str(e), f"断りの文: {e}")
    check(r[0]._s.shapes[0]["text"] == "受け取る図形", "断ったのに図形が変わった")
    r[0]._s.add_shape("rect", "E5", 50, 50, text="新しい")
    r[0]._s.set_shape(1, text="新しい図形は変えられる")
    check(r[0]._s.shapes[1]["text"] == "新しい図形は変えられる", "挿した図形が変わらない")


# --- numpy の配列(numpy がある環境でだけ回る)---------------------------------
# DESIGN「決め: 部品へのデータとコードの入り口は 3 つ」(2026-10-17)の 2 つ目
try:
    import numpy as np
except ImportError:
    print("numpy が無いので、その分の検査は飛ばした", file=sys.stderr)
else:
    nb = office_sheet.Book()
    ns = nb[0]
    ns["A1"].number_format = "0.0"
    rows, cols = ns.write_array(np.array([[1.5, 2.0], [3.0, np.nan]]), "A1")
    check((rows, cols) == (2, 2), f"write_array の返り: {(rows, cols)}")
    check(ns["A1"].value == 1.5 and ns["A1"].number_format == "0.0", "数の配列が置けない、書式が消えた")
    check(ns["B2"].value is None, "NaN が空のセルにならない")
    ns.write_array(np.arange(3, dtype=np.int64), "D1")                     # 1 次元は縦
    check(ns["D3"].value == 2 and ns["E1"].value is None, "1 次元の配列が縦 1 列にならない")
    ns.write_array(np.array([True, False]), "F1")
    check(ns["F1"].value is True and ns["F2"].value is False, "bool の配列が置けない")
    ns.write_array(np.array(["甲", "乙"]), "G1")
    check(ns["G2"].value == "乙", "文字の配列が置けない")
    ns.write_array(np.array(["2026-10-17"], dtype="datetime64[D]"), "H1")
    check(ns.display("H1") == "2026/10/17", f"datetime64 の配列: {ns.display('H1')}")
    ns.write_array([[1, "x"], [None, 2.5]], "A5")
    check(ns["B5"].value == "x" and ns["A6"].value is None and ns["B6"].value == 2.5, "list の list が置けない")
    back = ns.read_array("A1:B2")
    check(back.dtype == np.float64 and back.shape == (2, 2) and back[0, 0] == 1.5 and np.isnan(back[1, 1]), f"read_array float: {back!r}")
    ints = ns.read_array("D1:D3")
    check(ints.dtype == np.int64 and ints.tolist() == [[0], [1], [2]], f"read_array int: {ints!r}")
    bl = ns.read_array("F1:F2")
    check(bl.dtype == np.bool_ and bl.tolist() == [[True], [False]], f"read_array bool: {bl!r}")
    mixed = ns.read_array("A5:B6")
    check(mixed.shape == (2, 2) and mixed[0, 1] == "x", f"read_array 混在: {mixed!r}")

# --- Python のセル関数(sheet.register)------------------------------------------
# 3 つ目の入り口。登録した関数を =名前(…) で呼ぶ
def 倍(x):
    return x * 2

def 連結(*xs):
    return "".join(str(x) for x in xs if x is not None)

def 割る(x):
    return 1 / x

check(office_sheet.register(倍) == "倍", "register が名前を返さない")
office_sheet.register(連結)
office_sheet.register(割る)
check("倍" in office_sheet.functions(), f"functions に無い: {office_sheet.functions()}")
ub = office_sheet.Book()
us = ub[0]
us["A1"] = 21
us["B1"] = "=倍(A1)"
check(us["B1"].value == 42, f"セル関数が呼ばれない: {us['B1'].value}")
us["A1"] = 5
check(us["B1"].value == 10, f"引数が変わっても計算し直されない: {us['B1'].value}")
us["A2"] = "甲"
us["A3"] = "乙"
us["B2"] = '=連結(A2:A3, "!")'
check(us["B2"].value == "甲乙!", f"範囲が平らに渡らない: {us['B2'].value}")
us["B3"] = "=割る(0)"
check(str(us["B3"].value).startswith("#PY!"), f"例外が #PY! にならない: {us['B3'].value}")
us["B4"] = "=倍(A1)+1"
check(us["B4"].value == 11, f"式の中で使えない: {us['B4'].value}")
check(office_sheet.unregister("倍") and not office_sheet.unregister("倍"), "unregister の返り")
ub.recalc()
check(us["B1"].value == "#NAME?", f"外した後も呼ばれる: {us['B1'].value}")

# --- ods: 開く・直す・保存する(LibreOffice が作った物と、LibreOffice が読む物) --------
import shutil
import subprocess


def lo_convert(src, fmt, outdir, work):
    """LibreOffice で変換する(別の設定フォルダーを使う)。無ければ None"""
    exe = shutil.which("soffice") or shutil.which("libreoffice")
    if not exe:
        return None
    r = subprocess.run(
        [exe, f"-env:UserInstallation=file://{work}/lo", "--headless", "--convert-to", fmt, "--outdir", outdir, src],
        capture_output=True, timeout=180,
    )
    base = os.path.splitext(os.path.basename(src))[0]
    out = os.path.join(outdir, base + "." + fmt.split(":")[0])
    return out if os.path.exists(out) else None


with tempfile.TemporaryDirectory() as d:
    seed = office_sheet.Book()
    ss = seed[0]
    ss["A1"] = "品名"
    ss["B1"] = 3
    ss["C1"] = 250
    ss["D1"] = "=B1*C1"
    ss["A1"].font = office_sheet.Font(bold=True)
    seed.save(os.path.join(d, "seed.xlsx"))
    ods = lo_convert(os.path.join(d, "seed.xlsx"), "ods", d, d)
    if ods is None:
        print("NOTE: soffice が無いので、LibreOffice の ods を使う検査は飛ばしました", file=sys.stderr)
    else:
        ob = office_sheet.Book.open(ods)
        os_ = ob[0]
        check(os_["A1"].value == "品名" and os_["B1"].value == 3, f"ods の値: {os_['A1'].value} {os_['B1'].value}")
        check(os_.formula("D1") == "=B1*C1" and os_["D1"].value == 750, f"ods の式: {os_.formula('D1')} {os_['D1'].value}")
        check(os_["A1"].font.bold, "ods の太字が読めない")
        os_["B1"] = 4
        os_["E1"] = "追加"
        back = os.path.join(d, "back.ods")
        ob.save(back)
        again = office_sheet.Book.open(back)
        check(again[0]["D1"].value == 1000 and again[0]["E1"].value == "追加", "ods を保存して開き直した値")
        check(again[0]["A1"].font.bold, "ods の太字が保存で消えた")
        csv = lo_convert(back, "csv", d, d)
        check(csv is not None and open(csv, encoding="utf-8").read().strip().split(",")[:4] == ["品名", "4", "250", "1000"],
              "LibreOffice が保存した ods を読めない")
        # ods -> xlsx and xlsx -> ods
        ob.save(os.path.join(d, "conv.xlsx"))
        x = office_sheet.Book.open(os.path.join(d, "conv.xlsx"))
        check(x[0]["D1"].value == 1000 and x[0].formula("D1") == "=B1*C1" and x[0]["A1"].font.bold, "ods から xlsx")
        x[0]["B1"] = 5
        x.save(os.path.join(d, "conv2.ods"))
        y = office_sheet.Book.open(os.path.join(d, "conv2.ods"))
        check(y[0]["D1"].value == 1250 and y[0]["A1"].value == "品名", "xlsx から ods")

# --- officework.openpyxl — openpyxl のプログラムをそのまま動かす ----------------
import officework.openpyxl as _ox
_ox.install()
import openpyxl  # noqa: E402  これは officework です
from openpyxl.styles import Font  # noqa: E402
from openpyxl.utils import get_column_letter  # noqa: E402
from openpyxl.worksheet.table import Table  # noqa: E402
check(openpyxl is _ox, "install() の後の import openpyxl が officework でない")
owb = openpyxl.Workbook()
ows = owb.active
ows["A1"] = "見出し"
ows["A1"].font = Font(bold=True)
check(get_column_letter(27) == "AA", "openpyxl.utils の名前が無い")
check(Table is office_sheet.Table, "openpyxl.worksheet.table の名前が違う")
with tempfile.TemporaryDirectory() as d:
    path = os.path.join(d, "ox.xlsx")
    owb.save(path)
    again = openpyxl.load_workbook(path)
    check(again.active["A1"].value == "見出し" and again.active["A1"].font.bold, "openpyxl の名前で往復できない")
_ox.uninstall()
check("openpyxl" not in sys.modules, "uninstall で外れない")

print("OK")

# VBA is kept when saving to .xlsm, byte for byte, and never run
import zipfile
with tempfile.TemporaryDirectory() as td:
    b = office_sheet.Book()
    b.active["A1"].value = "x"
    base = os.path.join(td, "base.xlsx")
    b.save(base)
    blob = bytes(range(256)) * 3
    xlsm = os.path.join(td, "a.xlsm")
    with zipfile.ZipFile(base) as zip_in, zipfile.ZipFile(xlsm, "w", zipfile.ZIP_DEFLATED) as zip_out:
        for n in zip_in.namelist():
            data = zip_in.read(n)
            if n == "[Content_Types].xml":
                data = data.decode().replace(
                    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
                    "application/vnd.ms-excel.sheet.macroEnabled.main+xml").replace(
                    "</Types>", '<Default Extension="bin" ContentType="application/vnd.ms-office.vbaProject"/></Types>').encode()
            if n == "xl/_rels/workbook.xml.rels":
                data = data.decode().replace(
                    "</Relationships>",
                    '<Relationship Id="rIdVba" Type="http://schemas.microsoft.com/office/2006/relationships/vbaProject" Target="vbaProject.bin"/></Relationships>').encode()
            zip_out.writestr(n, data)
        zip_out.writestr("xl/vbaProject.bin", blob)
    b2 = office_sheet.Book.open(xlsm)
    b2.active["A2"].value = "y"
    b2.save(os.path.join(td, "b.xlsm"))
    with zipfile.ZipFile(os.path.join(td, "b.xlsm")) as z:
        check(z.read("xl/vbaProject.bin") == blob, "xlsm saved as xlsm lost or changed vbaProject.bin")
        check("macroEnabled.main+xml" in z.read("[Content_Types].xml").decode(), "xlsm lost the macro-enabled type")
    b2.save(os.path.join(td, "c.xlsx"))
    with zipfile.ZipFile(os.path.join(td, "c.xlsx")) as z:
        check("xl/vbaProject.bin" not in z.namelist(), "xlsm saved as xlsx carried the project")
        check("macroEnabled" not in z.read("[Content_Types].xml").decode(), "xlsx got the macro-enabled type")
print("vba kept for xlsm: ok")

# --- A `table::` table in a text document (docs/design/large-table.ja.adoc, step 9) ------------
# The Parquet file is made by saving a large-table sheet; the document names it and opens with
# its rows. Saving as adoc writes the line only, and a long paragraph or table warns.
import warnings
from officework import doc as office_doc

with tempfile.TemporaryDirectory() as td:
    wb = office_sheet.Book()
    ws = wb[0]
    ws.title = "売上"
    ws["A1"], ws["B1"] = "品名", "金額"
    for r in range(2, 302):
        ws.cell(r, 1, f"品{r - 1}")
        ws.cell(r, 2, (r - 1) * 1000)
        ws.cell(r, 2).number_format = "#,##0"
    ws.to_large_table()
    ws.large_table_file = "売上.parquet"
    with warnings.catch_warnings():
        warnings.simplefilter("ignore")
        wb.save(os.path.join(td, "決算.sheet.adoc"))
    check(os.path.exists(os.path.join(td, "売上.parquet")), "the Parquet file was not written")

    src = "= 報告\n\n前の文です。\n\ntable::売上.parquet[]\n\n後の文です。\n"
    path = os.path.join(td, "報告.adoc")
    with open(path, "w", encoding="utf-8") as f:
        f.write(src)
    d = office_doc.Doc.open(path)
    check(d.adoc() == src, f"the text of a table:: document changed: {d.adoc()!r}")
    check(not d.unsupported, f"unsupported: {d.unsupported}")
    out_docx = os.path.join(td, "報告.docx")
    d.save(out_docx)
    import zipfile
    with zipfile.ZipFile(out_docx) as z:
        x = z.read("word/document.xml").decode("utf-8")
    check(x.count("<w:tr>") + x.count("<w:tr ") == 202, f"rows of the docx table: {x.count('<w:tr')}")
    check("全 300 行のうち 200 行を表示しています" in x, "the line that says how many rows are shown is not in the docx")
    # The file holds no number formats (they are in the `[.columns]` table of a .sheet.adoc), so
    # a number shows as General does
    check(">1000<" in x and ">200000<" in x and ">201000<" not in x, "the values of the rows")
    # Saving as adoc writes the line only
    out_adoc = os.path.join(td, "out.adoc")
    with warnings.catch_warnings():
        warnings.simplefilter("error")
        d.save(out_adoc)
    with open(out_adoc, encoding="utf-8") as f:
        check(f.read() == src, "saving as adoc wrote more than the table:: line")

    # rows=all, and a file that is not there
    with open(path, "w", encoding="utf-8") as f:
        f.write(src.replace("[]", "[rows=all]"))
    x = os.path.join(td, "all.docx")
    office_doc.Doc.open(path).save(x)
    with zipfile.ZipFile(x) as z:
        y = z.read("word/document.xml").decode("utf-8")
    check(y.count("<w:tr>") + y.count("<w:tr ") == 301 and "を表示しています" not in y, "rows=all")
    with open(path, "w", encoding="utf-8") as f:
        f.write(src.replace("売上.parquet", "無い.parquet"))
    d = office_doc.Doc.open(path)
    check(any("ファイルがありません: 無い.parquet" in n for n, _ in d.unsupported), f"the open report: {d.unsupported}")
    d.save(os.path.join(td, "none.docx"))
    with open(path, "w", encoding="utf-8") as f:
        f.write(src.replace("売上.parquet", "../売上.parquet"))
    d = office_doc.Doc.open(path)
    check(len(d.unsupported) == 1, f"a path outside the folder: {d.unsupported}")

    # A paragraph whose formatting changes more than 1,000 times, and a table of more than 180 rows
    many = "".join(("*a*" if i % 2 else "b") + " " for i in range(1100))
    long_table = "|===\n|番号 |品\n\n" + "".join(f"|{i} |x\n" for i in range(181)) + "|===\n"
    with open(path, "w", encoding="utf-8") as f:
        f.write(f"= 報告\n\n{many}\n\n{long_table}")
    # A file that is saved as it was read keeps its text and writes nothing new, so the
    # warnings are for a document that is written from the model (here through a docx)
    office_doc.Doc.open(path).save(os.path.join(td, "long-src.docx"))
    d = office_doc.Doc.open(os.path.join(td, "long-src.docx"))
    with warnings.catch_warnings(record=True) as w:
        warnings.simplefilter("always")
        d.save(os.path.join(td, "long.adoc"))
    msgs = [str(m.message) for m in w if issubclass(m.category, UserWarning)]
    check(len(msgs) == 2, f"two warnings were expected: {msgs}")
    check(any("文字だけ" in m for m in msgs) and any("181 行" in m for m in msgs), f"warnings: {msgs}")
    # A short document does not warn
    with open(path, "w", encoding="utf-8") as f:
        f.write("= 報告\n\n本文です。\n")
    d = office_doc.Doc.open(path)
    with warnings.catch_warnings():
        warnings.simplefilter("error")
        d.save(os.path.join(td, "short.adoc"))
print("table:: in a text document: ok")
