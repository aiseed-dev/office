#!/usr/bin/env python3
"""メニュー・API・python-docx・openpyxl の対応表を起こす。

発注者 2026-08-24「メニュー、API、python-docx、openpyxl の関係をまとめた
一覧表を作れ」。

1行が1つの操作です。画面のボタン、`officework` の呼び方、そして本家
(python-docx / openpyxl)の呼び方が横に並びます。

*引くための表なので、独立した1枚に置きます*(2026-08-24 発注者
「これが、インデックスの一つになるから、独立させないとダメでしょう」)。
手引きの中に埋めると、引きたい人が手引きを読む羽目になります。

    python3 tools/api_coverage.py             # 揃っているか見る(CI の検査)
    python3 tools/api_coverage.py --write     # 手引きの節を書き直す
    python3 tools/api_coverage.py --self-test # まとまりの検査が効いているか見る

対応は下の表が持ちます。**本家の側は実際に呼んで確かめた名前**です
(python-docx 1.2.0 / openpyxl 3.1.5)。無い所は空です。
"""
import os
import re
import sys as _sys
_sys.path.insert(0, str(__import__('pathlib').Path(__file__).resolve().parent))
import i18n_ja  # noqa: E402  英語の鍵 → 日本語の札
import sys
from pathlib import Path
from typing import NamedTuple

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(Path(__file__).parent))
import ribbon_parse  # noqa: E402

# **日本語のリボンを読みます**(2026-08-30)。
# 土台の `face/src/ribbon.rs` は 2026-08-26 の段2で札が英語になりました。
# そのまま読むと、日本語の手引きなのに段もボタンも英語で出ます。しかも
# 検査は落ちません(生成する道具なので、黙って英語の表を書きます)。
# id・並び・絵は ja 版でも同じです(`ribbon_ja.rs` の頭に書いてあります)。
RIBBON_JA = ROOT / "face/src/ribbon_ja.rs"

# 1行の中身。**ボタンの名前は英語と日本語の2つ**です(2026-08-30 発注者
# 「オブジェクトを廃止して、ボタンの項目に英語名と日本語名の2列にして」)。
#
# オブジェクトの列は廃止しました。`p.align` の `p` が段落だと右の列が
# 言っているので、203 行のうち 125 行は同じことを2度書いていました。
class Row(NamedTuple):
    tab: str        # 段(ホーム・挿入…)
    en: str         # 画面の英語の名前
    ja: str         # 画面の日本語の名前
    icon: str       # 絵の名前(無ければ空)
    mark: str       # 印(✅ ✍ ❌ 空)
    ow: str         # officework の書き方
    pd: str         # python-docx の書き方
    op: str         # openpyxl の書き方
    group: str = ""  # まとまりの名前(下の GROUPS。無ければ空)
    id: str = ""     # ボタンの id。**同じ名前で別の操作**を見分けるのに要ります
                     # (図形の「グループ化」と行の「グループ化」など)


# **同じことをするボタンのまとまり**(2026-08-30 発注者「こういうのは、
# ボタングループとして処理すべきでは」)。表では1行にまとめて出します。
#
# **まとまりは中身から計算できません。** 2つ試して両方だめでした。
#
# 「右の列が同じ行をまとめる」と、ファイルの段の 戻る・フォルダーを開く・
# 最近開いた・復旧・終了・ヘルプなど 10 個が1行になります。同じなのは
# 「まだ API が無い」ことだけで、別々の操作です。まとめると「同じ操作です」
# と嘘を書きます。
#
# 「隣り合っていて右の列も同じならまとめる」だと、減るのは 20 行だけで、
# しかも揃えが割れます。表の中で両端揃えだけ書き方を変えて持っていたのが
# 理由で、画面の並びとは関係がありません。
#
# だから、まとまりはここに書きます。**画面の並びは崩しません** — 隣り
# 合って並んでいる分だけをまとめるので、間に別のボタンが挟まっていれば
# そこで切れます。
#
# (まとまりの名前, [ボタンの id], officework, python-docx, openpyxl)
GROUPS = [
    ("貼り付け", ["copy", "cut", "paste"],
     "p.text = 値 / s['A1'] = 値 / c.text = 値", "p.text = 値", "ws['A1'] = 値"),
    ("フォントの大きさ", ["fontsize", "incfont", "decfont"],
     "r.size_pt / c.font", "r.font.size", "c.font = Font(size=…)"),
    ("箇条書きと番号", ["markers", "numbering"],
     "p.style = '箇条書き' / '番号付き'", "p.style = 'List Bullet' / 'List Number'", ""),
    ("字下げ", ["decoffset", "incoffset"],
     "p.paragraph_format.left_indent", "p.paragraph_format.left_indent", ""),
    # **揃えは1つの属性に5つの値**です(`pysheet/src/doc.rs` の p.align)。
    # 5行に割っていたときは、左揃えのときに何を入れるのかを一度も
    # 書いていませんでした
    ("揃え", ["align-left", "align-center", "align-right", "align-just", "align-dist"],
     "p.align = 'left' / 'center' / 'right' / 'justify' / 'distribute'",
     "p.alignment", "c.alignment = Alignment(…)"),
    # 縦の揃えは1つの属性に3つの値です(Alignment(vertical=…))
    ("縦の揃え", ["top", "middle", "bottom"],
     "c.alignment = Alignment(vertical='top' / 'center' / 'bottom')", "",
     "c.alignment = Alignment(vertical=…)"),
    ("小数点の桁", ["digit-inc", "digit-dec"],
     "c.number_format = '0.00'", "", "c.number_format = '0.00'"),
    ("数値の見せ方", ["format", "currency", "percents", "comma"],
     "c.number_format", "", "c.number_format"),
    ("並べ替え", ["sort-desc", "sort-asc"], "", "", ""),
    ("フィルター", ["setfilter", "clear-filter"], "", "", "ws.auto_filter"),
    ("ヘッダーとフッター", ["edit-header", "edit-footer"],
     "d.header / d.footer", "section.header / section.footer", "ws.oddHeader"),
    ("グループ化", ["group", "ungroup"],
     "s.row_dimensions.group(始, 終)", "", "ws.column_dimensions[…].outline_level"),
    ("手書き", ["draw-select", "pen", "highlighter", "eraser"], "", "", ""),
    # 記入欄は種類が違っても、値の出し入れは名前で引くので呼び方が同じです。
    # 画像と署名はまだ置けないので、この中に入れません
    ("記入欄", ["form-text", "form-combo", "form-dropdown", "form-checkbox",
              "form-radio", "form-email", "form-phone", "form-complex"],
     "mcp.doc_fill({member: 値})", "", ""),
    ("表の見た目", ["td-band-row", "td-first", "td-last", "td-band-col"],
     "", "", "ws.tables[…].tableStyleInfo"),
]

GROUP_OF = {i: g for g in GROUPS for i in g[1]}


# ボタンの id → (officework, python-docx, openpyxl)。
# **officework は `.adoc` を触る1つの模型なので、文書と表で列を割りません**
# (2026-08-24 発注者)。
# `A / B` は、いま2つの呼び方がある物です(寄せる仕事が残っています)。
WAYS = {
    # 描画 — 手書き。**docx だけの機能**で、adoc には居場所がありません
    # マクロ — Python を動かす側。**プログラムからは自分で書けば済みます**
    # 表のデザイン — テーブルの見た目。openpyxl は tables で持ちます
    "td-header": ('', '', 'ws.tables[…].tableStyleInfo'),
    "td-total": ('', '', 'ws.tables[…].totalsRowCount'),
    "td-filter": ('', '', 'ws.auto_filter'),
    "td-torange": ('', '', 'del ws.tables[…]'),
    "td-resize": ('', '', 'ws.tables[…].ref'),

    # **ダイアログのパラメータの台帳にあるのに、表に載っていなかった物**
    # (2026-08-25。docs/design/dialog-parameters.ja.adoc から)。
    # 手引きにパラメータを書くには、まず表に行が要ります
    "table-tpl": ('', '', 'ws.add_table(…)'),
    "fit-pages": ('', '', 'ws.page_setup.fitToWidth'),
    "prot-allow": ('', '', 'ws.protection'),
    "scenario": ('', '', ''),
    "inssparkline": ('', '', ''),
    "insslicer": ('', '', ''),
    "paste-name": ('', '', 'wb.defined_names'),
    "watermark": ('', '', ''),
    "co-history": ('', '', ''),
    "changecase": ('', '', ''),
    "inssymbol": ('', '', ''),
    "datetime": ('', '', ''),
    "selectall": ('', '', ''),
    "text-from-file": ('', '', ''),
    "rem-duplicates": ('', '', ''),
    "flash-fill": ('', '', ''),
    "text-column": ('', '', ''),
    "subtotal": ('', '', ''),
    "trace-prec": ('', '', ''),
    "show-formulas": ('', '', ''),
    "fill-num": ('', '', ''),
    "numpages": ('', '', ''),
    "pagenum": ('', '', ''),
    "insrecommend": ('', '', ''),
    "csv-kind": ('', '', ''),
    "data-from-text": ('', '', ''),
    "open": ('Doc.open(パス) / Book.open(パス)', 'docx.Document(パス)', 'load_workbook(パス)'),
    "save": ('d.save(パス) / b.save(パス)', 'd.save(パス)', 'wb.save(パス)'),
    "pdf": ('', '', ''),
    "clear": ("r.clear() / s['A1'] = None", 'r.clear()', "ws['A1'] = None"),
    "bold": ('r.bold / c.font', 'r.bold', 'c.font = Font(bold=True)'),
    "italic": ('r.italic / c.font', 'r.italic', 'c.font = Font(italic=True)'),
    "underline": ('r.underline / c.font', 'r.underline', 'c.font = Font(underline=…)'),
    "strikeout": ('r.strike', 'r.font.strike', ''),
    "fontname": ('r.font / c.font', 'r.font.name', 'c.font = Font(name=…)'),
    "fontcolor": ('r.color / c.font', 'r.font.color.rgb', 'c.font = Font(color=…)'),
    "superscript": ('', 'r.font.superscript', ''),
    "subscript": ('', 'r.font.subscript', 'c.font = Font(vertAlign=…)'),
    "ruby": ('', '', ''),
    "phonetic-show": ('c.phonetic.visible / c.set_phonetic(show=True)', '', ''),
    "phonetic-edit": ('c.phonetic.text', '', ''),
    "fillparag": ('c.fill', '', 'c.fill = PatternFill(…)'),
    # **文書とセルで掛かる相手が違います。** writer は段落を枠で囲み
    # (p.boxed)、calc はセルに線を引きます。段落の枠にはまだ呼び方が
    # ありません(2026-08-25 本家のマニュアルと突き合わせて分かった)
    "borders": ('c.border', '', 'c.border = Border(…)'),
    "wrap": ('c.alignment', '', 'c.alignment = Alignment(wrap_text=True)'),
    # 書式を外す専用の呼び方はありません(書き方は WITH_CONDITION)。r.clear() は字を消す物です
    "clearstyle": ('', '', ''),
    "merge": ("cell.merge(相手) / s.merge_cells('A1:B2')", 'cell.merge(相手)', "ws.merge_cells('A1:B2')"),
    "parastyle": ('p.style', 'p.style', ''),
    "multilevels": ('', '', ''),
    "linespace": ('p.paragraph_format.line_spacing', 'p.paragraph_format.line_spacing', ''),
    "replace": ('d.replace(前, 後)', '', ''),
    "cell-ins": ('t.add_row() / s.insert_rows(行)', 't.add_row()', 'ws.insert_rows(行)'),
    "cell-del": ('s.delete_rows(行)', '', 'ws.delete_rows(行)'),
    "condformat": ('', '', 'ws.conditional_formatting.add(…)'),
    "sum": ("s['A1'] = '=SUM(…)'", '', "ws['A1'] = '=SUM(…)'"),
    "defname": ('b.create_named_range(名前, …)', '', 'wb.defined_names'),
    "instable": ('d.add_table(行, 列) / s.add_table(…)', 'd.add_table(行, 列)', 'ws.add_table(…)'),
    "insimage": ('d.add_picture(パス)', 'd.add_picture(パス)', 'ws.add_image(…)'),
    "inschart": ('', '', 'ws.add_chart(…)'),
    "blankpage": ('d.add_page_break()', 'd.add_page_break()', ''),
    "pagebreak": ('d.add_page_break()', 'd.add_page_break()', 'ws.row_breaks'),
    "controls": ('mcp.doc_fields()', '', ''),
    "insequation": ('', '', ''),
    "inshyperlink": ('c.hyperlink', '', 'c.hyperlink'),
    "pivot-insert": ('', '', 'ws.add_pivot(…)'),
    "large-table": ('s.write_df(df, large_table=True) / s.to_large_table()', '', ''),
    "pagemargins": ('d.sections[0]', 'section.left_margin', 'ws.page_margins'),
    "pageorient": ('d.sections[0]', 'section.orientation', 'ws.page_setup.orientation'),
    "pagesize": ('d.sections[0]', 'section.page_width', 'ws.page_setup.paperSize'),
    "printarea": ('s.print_area', '', 'ws.print_area'),
    "printtitles": ('s.print_title_rows', '', 'ws.print_title_rows'),
    "print-gridlines": ('s.print_gridlines', '', 'ws.print_options.gridLines'),
    "insert-function": ("s['A1'] = '=…'", '', "ws['A1'] = '=…'"),
    "calc-mode": ('b.recalc()', '', 'wb.calculation'),
    "data-validation": ('s.add_data_validation(…)', '', 'ws.add_data_validation(…)'),
    "toc": ('', '', ''),
    "bookmarks": ('', '', ''),
    "crossref": ('', '', ''),
    "footnote": ('', '', ''),
    "caption": ('', '', ''),
    # 記入欄。**事務の様式の中心**なので、11 個のボタンを全部載せます
    # (2026-08-25 まで、テキストフィールドと名前の2つしか載っていませんでした)。
    # 種類は docx の w:sdt に往復します。値の出し入れは名前で引くので、
    # どの種類でも呼び方は同じです
    "form-name": ('mcp.doc_fields()', '', ''),
    "form-image": ('', '', ''),
    "form-signature": ('', '', ''),
    "co-addcomment": ('p.add_comment(文, author="", date=None) / p.comments / d.comments / c.comment', 'p.add_comment(文)', 'c.comment = Comment(…)'),
    "co-showcomment": ('d.comments / c.comment', 'd.comments', 'c.comment'),
    "prot-doc": ('', '', 'ws.protection'),
    "prot-encrypt": ('', '', 'wb.security'),
    # 表示 — 画面の見え方だけを変える物。**文書もファイルも変わりません**
    "zoom-in": ("", "", ""),
    "zoom-out": ("", "", ""),
    "zoom100": ("", "", ""),
    "fit-page": ("", "", ""),
    "fit-width": ("", "", ""),
    "multipage": ("", "", ""),
    "darkmode": ("", "", ""),
    "ui-bigger": ("", "", ""),
    "ui-smaller": ("", "", ""),
    "show-toolbar": ("", "", ""),
    "show-statusbar": ("", "", ""),
    "formula-bar": ("", "", ""),
    "ruler": ("", "", ""),
    "nav": ("", "", ""),
    "split": ("", "", ""),
    "code-view": ("", "", ""),
    "printview": ("", "", ""),
    "view-normal": ("", "", ""),
    "view-pagebreak": ("", "", ""),
    "sheet-view": ("", "", ""),
    "show-headings": ("", "", ""),
    "show-zeros": ("", "", ""),
    # レイアウト(2026-08-31)。図形の並び替え・ページの色・段組みなどは
    # 文書やファイルを変えますが、officework の口はまだありません(空)。
    # openpyxl に相当がある物は op に書きます
    "printarea-add": ('s.print_area', '', 'ws.print_area'),
    "scale": ('', '', 'ws.page_setup.scale / fitToWidth'),
    "rtl-sheet": ('', '', 'ws.sheet_view.rightToLeft'),
    "print-headings": ('', '', 'ws.print_options.headings'),
    "hyphenation": ('', '', ''),
    "columns": ('', '', ''),
    "pagecolor": ('', '', ''),
    "colorschemas": ('', '', ''),
    "img-group": ('', '', ''),
    "img-movefrwd": ('', '', ''),
    "img-movebkwd": ('', '', ''),
    "img-align": ('', '', ''),
    "shapes-merge": ('', '', ''),
    "show-breaks": ('', '', ''),
    "line-numbers": ('', '', ''),
    # ホーム(2026-08-31)
    "text-orient": ('c.alignment = Alignment(text_rotation=角度)', '', 'c.alignment = Alignment(text_rotation=角度)'),
    "highlight": ("r.highlight = '色'", 'r.font.highlight_color', ''),
    "cell-styles": ('b.add_named_style(スタイル)', '', 'wb.add_named_style(NamedStyle(…))'),
    "cell-format": ('c.font / c.alignment / c.border / c.fill', '', 'c.font / c.alignment / c.border / c.fill'),
    "direction": ('', '', ''),
    "paracolor": ('', '', ''),
    "copystyle": ('', '', ''),
    "ai-furigana": ('', '', ''),
    "hidenchars": ('', '', ''),
    # ピボットテーブル・数式・データ(2026-08-31)
    "pivot-totals": ('s.add_pivot(…, totals=True)', '', ''),
    "pivot-subtotals": ('s.add_pivot(…, subtotals=True)', '', ''),
    "pivot-showas": ("s.add_pivot(…, agg='sum' / 'mean' / 'count')", '', ''),
    "pivot-refresh": ('', '', ''),
    "pivot-refresh-all": ('', '', ''),
    "pivot-source": ('', '', ''),
    "pivot-fields": ('', '', ''),
    "pivot-select": ('', '', ''),
    "pivot-chart": ('', '', ''),
    "pivot-layout": ('', '', ''),
    "pivot-blank": ('', '', ''),
    "pivot-style": ('', '', ''),
    "fn-recent": ('', '', ''),
    "fn-financial": ('', '', ''),
    "fn-logical": ('', '', ''),
    "fn-text": ('', '', ''),
    "fn-datetime": ('', '', ''),
    "fn-lookup": ('', '', ''),
    "fn-math": ('', '', ''),
    "fn-more": ('', '', ''),
    "trace-dep": ('', '', ''),
    "remove-arrows": ('', '', ''),
    "watch": ('', '', ''),
    "custom-sort": ('', '', ''),
    "show-details": ('s.row_dimensions.group(始, 終, hidden=False)', '', 'ws.column_dimensions[…].outline_level'),
    "hide-details": ('s.row_dimensions.group(始, 終, hidden=True)', '', 'ws.column_dimensions[…].outline_level'),
    "goal-seek": ('', '', ''),
    "datatable": ('', '', ''),
    "forecast": ('', '', ''),
    "dv-mark": ('', '', ''),
    "data-external-links": ('', '', ''),
    "python": ('', '', ''),
    # 保護・共同編集・参考資料・挿入(2026-08-31)
    "cell-lock": ('c.protection = Protection(locked=…)', '', 'c.protection = Protection(locked=…)'),
    "prot-book": ('', '', 'wb.security'),
    "prot-range": ('', '', 'ws.protection'),
    "prot-sign": ('', '', ''),
    "recover": ('', '', ''),
    "recover-every": ('', '', ''),
    "read-only-rec": ('', '', 'wb.security'),
    "co-delcomment": ('', '', ''),
    "co-chat": ('', '', ''),
    "coauth-mode": ('', '', ''),
    "track-changes": ('', '', ''),
    # The review commands of Euro-Office's review tab (2026-11-04)
    "review-view": ('d.text / d.original_text', '', ''),
    "review-prev": ('d.changes', '', ''),
    "review-next": ('d.changes', '', ''),
    "review-accept": ('d.accept_all_changes() / d.changes[0].accept()', '', ''),
    "review-reject": ('d.reject_all_changes() / d.changes[0].reject()', '', ''),
    "add-text": ('', '', ''),
    "tof": ('', '', ''),
    "tof-update": ('', '', ''),
    "toc-update": ('', '', ''),
    "insshape": ('', '', ''),
    "instext": ('', '', ''),
    "dropcap": ('', '', ''),
    "inscheckbox": ('', '', ''),
    "freeze": ('s.freeze_panes', '', 'ws.freeze_panes'),
    "show-gridlines": ('s.show_gridlines', '', 'ws.sheet_view.showGridLines'),
    # **左右のパネルを出すボタン**(2026-08-30)。
    # `show-right` はファイルのページの表に入れてありましたが、あちらは
    # `f-` で始まる id しか読まないので、行が1つも出ていませんでした。
    # 表示の段のボタンなので、こちらが居場所です
    "show-left": ('', '', ''),
    "show-right": ('', '', ''),
    # 端末のパネル(2026-09-08)。画面だけの物
    "terminal": ('', '', ''),
    # View > Macros, Record macro and Pause recording (2026-11-24): the dialog
    # and the recording are of the screen. Python runs a macro with
    # `xw.run_macro(name)` and writes one as a file of the folder; a macro of a
    # document attaches to the open document with `doc.Doc.attach()`
    "macros": ('', '', ''),
    "macros-record": ('', '', ''),
    "macros-pause": ('', '', ''),
}

# **実装しないと決めた物**(id → 理由)。
# *ここに載せるのは、決めが記録されている物だけ*です。
# 決めていない空欄は「未実装」— 作らないと決めたのではなく、まだ作っていません。
NOT_MADE = {
    # 共同編集の、画面だけの物(2026-08-31)
    "co-chat": "画面の会話です。文書は変わりません",
    "coauth-mode": "共同編集の入切です。文書は変わりません",
    # 数式タブの、画面だけの物(2026-08-31)。関数の族は小窓の絞り込みで、
    # 押しても文書は変わりません。トレースの矢印とウォッチも画面の印です
    "fn-recent": "関数の挿入の小窓を、この族で絞り込みます。文書は変わりません",
    "fn-financial": "関数の挿入の小窓を、この族で絞り込みます。文書は変わりません",
    "fn-logical": "関数の挿入の小窓を、この族で絞り込みます。文書は変わりません",
    "fn-text": "関数の挿入の小窓を、この族で絞り込みます。文書は変わりません",
    "fn-datetime": "関数の挿入の小窓を、この族で絞り込みます。文書は変わりません",
    "fn-lookup": "関数の挿入の小窓を、この族で絞り込みます。文書は変わりません",
    "fn-math": "関数の挿入の小窓を、この族で絞り込みます。文書は変わりません",
    "fn-more": "関数の挿入の小窓を、この族で絞り込みます。文書は変わりません",
    "trace-dep": "参照先を矢印で画面に出します。文書は変わりません",
    "remove-arrows": "画面の矢印を消します。文書は変わりません",
    "watch": "見張る値を画面に並べます。文書は変わりません",
    "pivot-fields": "フィールドの一覧を画面に出します",
    "pivot-select": "画面の選択です",
    # ホームタブの、画面だけの1つ(2026-08-31)
    "hidenchars": "編集記号を画面に出すだけです。文書には入りません",
    # レイアウトタブの、画面だけの2つ(2026-08-31)
    "show-breaks": "紙の切れ目の線を画面に出すだけです。文書は変わりません",
    "line-numbers": "行番号を画面に出すだけです。文書には入りません",
    # 表示タブ(2026-08-31)。画面の見え方だけで、文書もファイルも変わりません
    "zoom-in": "画面の表示です。文書は変わりません",
    "zoom-out": "画面の表示です。文書は変わりません",
    "zoom100": "画面の表示です。文書は変わりません",
    "fit-page": "画面の表示です。文書は変わりません",
    "fit-width": "画面の表示です。文書は変わりません",
    "multipage": "画面の表示です。文書は変わりません",
    "darkmode": "画面の色を切り替えます。文書は変わりません",
    "ui-bigger": "画面の文字を大きくします。文書の文字は変わりません",
    "ui-smaller": "画面の文字を小さくします。文書の文字は変わりません",
    "show-toolbar": "ツールバーの出し入れです",
    "show-statusbar": "ステータスバーの出し入れです",
    "formula-bar": "数式バーの出し入れです",
    "ruler": "ルーラーの出し入れです",
    "nav": "左パネルの出し入れです",
    "split": "画面を分けて表示します。文書は変わりません",
    "printview": "画面の表示の切り替えです",
    "view-normal": "画面の表示の切り替えです",
    "view-pagebreak": "画面の表示の切り替えです",
    "sheet-view": "画面の表示の切り替えです",
    "show-headings": "行と列の見出しの出し入れです。画面だけの表示です",
    "show-zeros": "画面の表示です。0 を隠しても、xlsx には 0 が残ります",
    # 描画(手書き)。docx だけの機能で、adoc には居場所がありません
    # マクロ(Python を動かす側)
    # ファイルのページの、画面だけの物。**文書は変わりません**
}


# **書けば済む物**(id → 書き方)。専用の口は作りません。
#
# 発注者 2026-08-24「別にマクロ等で書けたらいいので、すべて操作できるように
# するのは難しくない」。*そのとおりで、いまある口を組み合わせれば書ける物が
# たくさんあります*。専用の口を足すより、書き方を1行見せるほうが早いのです。
WITH_CONDITION = {
    "clearstyle": "r.bold = None  # 書式を1つずつ None にする",
    "changecase": "r.text = r.text.upper()",
    "inssymbol": "r.text += '※'",
    "datetime": "p.text = date.today().strftime('%Y年%m月%d日')",
    "selectall": "for p in d.paragraphs: …",
    "text-from-file": "d.add_paragraph(open('メモ.txt').read())",
    "rem-duplicates": "見た = set() で行を選り分ける",
    "flash-fill": "s['B2'] = s['A2'].value.split()[0]",
    "text-column": "s['B2'], s['C2'] = s['A2'].value.split(',')",
    "subtotal": "s['A9'] = '=SUBTOTAL(9,A2:A8)'",
    "trace-prec": "s.formula('A1') で参照を読む",
    "show-formulas": "s.formula('A1')",
    "fill-num": "for i in range(10): s[f'A{i+2}'] = i + 1",
    "numpages": "(ヘッダーの `##`)",
    "pagenum": "(ヘッダーの `#`)",
    "insrecommend": "s.values を polars に渡して選ぶ",
    "csv-kind": "csv モジュールで読む",
    "data-from-text": "csv モジュールで読んで s['A1'] へ",
}


# 画面の飾り。ボタンには付いていますが、*コマンドの名前ではありません*
DECORATION = re.compile(r"^[‹›<>]\s*|\s*[((][^))]*[))]\s*$")


def command_name(label: str) -> str:
    """画面のラベルから、コマンドの名前を取り出す。

    ファイル名も見出しも*これ*にします(2026-08-25 発注者「ファイル名や
    タイトルはコマンド名にする」)。画面の「‹ 戻る」は戻る、
    「データを差し込む(CSV)」はデータを差し込むです。
    括弧の中は形式の断り書きで、名前の一部ではありません。

    対応表のほうは*画面のまま*にします。あちらは画面を引くための表なので、
    押しているボタンの字がそのまま出ていないと引けません。

    **句点があるときは、その前までが名前です**(2026-08-30)。右パネルの
    見出しは「ページ設定。文書全体に掛かります」のように、名前と説明を
    並べて出しています。手引きの名前に要るのは前の方だけです。
    """
    return DECORATION.sub("", label.split("。")[0]).strip() or label


# ファイル名に使えない字。`/` は制約で置き換えるだけで、名前の一部です
FNAME_NG = re.compile(r'[/\\:*?"<>|]')
_manual_table = None


def manual_link(label: str) -> str:
    """Return the button name as a link to the manual.

    This lets a reader jump from the table to the manual. The owner decided on
    2026-08-25 that the table should carry links. The table is something people
    look things up in, so if the reader who finds the right row cannot go straight
    to the detailed explanation, they stop there.

    For a button that has no manual page yet, the name is returned as is, with no
    link.

    The path is relative to this document (`docs/ja/api-coverage.adoc`). Counting
    from `docs` gives `ja/commands/…`, which points at `docs/ja/ja/commands/…` and
    breaks every link. That is what happened with the move to per-language folders
    on 2026-08-26.
    """
    global _manual_table
    if _manual_table is None:
        _manual_table = {}
        ahead = ROOT / "docs/ja/commands"
        # **同じ名前の頁が2つのタブにあるときは、全部に繋ぐ**(2026-08-31
        # 発注者「リンク先を複数かけばいいだけ」)。どれか1つを選ぶと、
        # 選び方がファイルシステムの順任せになって CI と手元で表が
        # 揺れていた。並べるのは、出る順を機械によらず同じにするため
        for q in sorted(ahead.rglob("*.adoc")):
            if q.name != "README.ja.adoc":
                _manual_table.setdefault(q.stem, []).append(
                    q.relative_to(ROOT / "docs/ja").as_posix())
    name = FNAME_NG.sub("_", command_name(label)).strip()
    tos = _manual_table.get(name)
    if not tos:
        return label
    # 1つ目はボタンの名前で、2つ目からはタブの名前で(オートSUM・数式)
    tos = [t.replace(" ", "%20") for t in tos]
    out = [f"link:{tos[0]}[{label}]"]
    out += [f"link:{t}[{t.split('/')[-2].replace('%20', ' ')}]" for t in tos[1:]]
    return "・".join(out)


def state(id_: str, ow: str) -> str:
    """印を返す(2026-08-24 発注者「実装できたら ✅、実装しないは ❌」)。

    印が言うのは*プログラムから呼べるか*だけです。ボタンのほうは、
    印が何であっても画面から使えます。

    * `✅` 実装した — 専用の呼び方があります
    * `✍` 書けば済む — 専用の呼び方は作りません。書き方をその行に出します
    * `❌` 呼ぶ相手が無い — *画面の見え方が変わるだけ*の操作です
    * *空* まだ — 呼べるようにしていない物。**ここが仕事の一覧**です

    **`❌` を付ける前に確かめること**(2026-08-25 発注者「フォルダから探すを
    ❌にしたらダメでしょう。api がないというだけでしょう」)。
    その操作で*文書かファイルが変わるなら* `❌` ではありません。
    API が無いだけなら*空*です。この間違いで、フォルダの検索・ピボット・
    最近開いた・描画など 23 件が「作らない」に見えていました。
    """
    if ow:
        return "✅"
    if id_ in NOT_MADE:
        return "❌"
    if id_ in WITH_CONDITION:
        return "✍"
    return ""


# Where the icons live (a path relative to this document).
# The document is in `docs/ja/` (it moved to a per-language folder on 2026-08-26).
# If this stays `../face/icons` it points at `docs/face/icons` and no icon shows up.
ICON_DIR = "../../face/icons"

ICONS_RS = ROOT / "face/src/icons.rs"


def _icon_file() -> dict:
    """**絵の名前 → ファイル名。** `icons.rs` が繋いでいる対応を読みます。

    名前とファイル名が違う物があります(`insertimage` の実体は
    `insimage.svg`)。画面は `icons.rs` を通るので出ますが、文書から
    直に指すと届きません — 2026-08-24 にこの表で1件踏みました。
    """
    out = {}
    try:
        src = ICONS_RS.read_text(encoding="utf-8")
    except OSError:
        return out
    for m in re.finditer(r'\("([a-z0-9-]+)",\s*include_bytes!\("\.\./icons/([^"]+)\.svg"\)\)', src):
        if m.group(1) != m.group(2):
            out[m.group(1)] = m.group(2)
    return out


ICON_FILE = _icon_file()

MARK_S = "// api:taiou:start"
MARK_E = "// api:taiou:end"
TARGET = ROOT / "docs/ja/api-coverage.adoc"
TARGET_EN = ROOT / "docs/en/api-coverage.adoc"


def tab_layout(tabs):
    """**揃えた並び**(`face::tabs::merged` と同じ規則)。
    文章を軸にして、表だけの段をレイアウトの後ろへ入れます。"""
    w = [t.name for t in tabs["WRITER"]]
    c = [t.name for t in tabs["CALC"]]
    out = list(w)
    at = out.index("レイアウト") + 1 if "レイアウト" in out else len(out)
    for n in c:
        if n not in w:
            out.insert(at, n)
            at += 1
    return out


# **リボンにもファイルのページにも無い操作**(2026-08-24 発注者
# 「左右のサイドバーやクイックアクセスツールバーにあるものも入れろ」)。
#
# クイックアクセスは窓の1段目、左右のパネルは表示タブから開きます。
# *どちらもリボンの表に載っていない*ので、読むだけでは表に出てきません。
#
# **名前は画面の鍵で書きます**(2026-08-30)。鍵を書けば英語と日本語の
# 両方が `ui/i18n` から出るので、画面と揃います。ここを手で書いていた
# あいだ、シート見出しの右クリックは7行と書いてありましたが、画面には
# 10項目あって、6つは名前も違っていました。
#
# 画面に文言が無いボタンだけ、`(英語, 日本語)` の組を手で書きます。
# 絵だけのボタンと、コードに日本語を直に書いてあるメニューです。
# 英語が無いものは英語の欄を空にします — 無い物を作りません。
#
# (段, 名前, officework, python-docx, openpyxl)
OTHER_PLACES = [
    # The Phonetic Settings window (the arrow of the phonetic guide button); no ribbon button
    ("ホーム", "phonetic_settings", "r.phonetic.character_type / .alignment / .font", "", ""),
    # クイックアクセスは絵だけのボタンです。名前はその命令の名前を借ります
    ("クイックアクセス", "save", "d.save(パス) / b.save(パス)", "d.save(パス)", "wb.save(パス)"),
    ("クイックアクセス", "print", "", "", ""),
    # 元に戻す・やり直しは、画面のどこにも文言がありません(絵だけで、
    # 命令の側にも訳がありません)。よく知られた名前を手で書きます
    ("クイックアクセス", ("Undo", "元に戻す"), "", "", ""),
    ("クイックアクセス", ("Redo", "やり直し"), "", "", ""),
    ("左パネル", "lp_headings", "p.style で拾う", "p.style", ""),
    ("左パネル", "comment", "d.comments", "d.comments", "c.comment"),
    ("左パネル", "find", "d.find(字)", "", ""),
    # **右パネルは3つのボタンです**(`writer/src/panels.rs`)。
    # 「設定・ページ・スタイル」と1行にまとめてありましたが、3つ目は
    # スタイルではなくフォルダの中身でした
    ("右パネル", "settings_adjust_where_cursor", "", "", ""),
    ("右パネル", "styles_edit_template", "p.style", "p.style", ""),
    ("右パネル", "files_what_folder", "", "", ""),
    # 窓の下端(ステータスバー)。数を入れる所は名前から外します
    ("下端", "page", "d.page_count()", "", ""),
    ("下端", "sb_wordcount", "len(d.text)", "len(d.text)", ""),
    ("下端", "spell", "", "", ""),
    ("下端", "zoom", "", "", ""),
    # 形式と状態はコードに直に書いた字で、鍵がありません
    ("下端", ("", "ファイルの形式"), "", "", ""),
    ("下端", ("", "状態の文言"), "", "", ""),
    ("下端", ("", "選んだ範囲の合計・平均・個数"), "sum(…) / len(…)(値を読んで数える)", "", ""),
    # 右クリックのメニュー。**ほとんどがリボンと同じ命令**で、
    # ここにしか無い物だけを挙げます
    # Euro-Office's "Update field" (F9). Only a field of the cursor shows it
    ("右クリック", "update_field", "d.update_fields()", "", ""),
    # 読み飛ばした部品の一覧は officework だけの物です。
    # 本家の2つには同じ物がありません(2026-08-25 api_param_check が見つけた)
    ("ファイル", "skipped_version", "d.unsupported", "", ""),
    # 下の4つは `calc/src/view.rs` に日本語を直に書いてあるメニューです。
    # 英語の画面でも日本語のまま出るので、英語の名前がありません
    ("右クリック", ("", "形式を選択して貼り付け"), "", "", ""),
    ("右クリック", ("", "返信を追加"), "", "", ""),
    ("右クリック", ("", "マクロの割り当て"), "", "", ""),
    ("右クリック", ("", "画像として保存(SVG)"), "", "", ""),
    # シート見出しの右クリック(`calc/src/picks.rs` の 8 項目)
    ("シート見出しの右クリック", "tabm_insert", "b.add_sheet(名前)", "", "wb.create_sheet(名前)"),
    ("シート見出しの右クリック", "tabm_delete", "b.remove(名前)", "", "del wb[名前]"),
    ("シート見出しの右クリック", "tabm_rename", "s.title = 名前", "", "ws.title = 名前"),
    ("シート見出しの右クリック", "tabm_move_copy", "b.move_sheet(名前, 新しい位置) / b.copy_worksheet(名前)", "", "wb.move_sheet(ws, offset=ずれ) / wb.copy_worksheet(ws)"),
    ("シート見出しの右クリック", "tabm_hide", "", "", "ws.sheet_state"),
    ("シート見出しの右クリック", "tabm_hidden", "", "", "ws.sheet_state"),
    ("シート見出しの右クリック", "tabm_protect", "s.protect()", "", "ws.protection.sheet = True"),
    ("シート見出しの右クリック", "tabm_tab_color", "", "", "ws.sheet_properties.tabColor"),
    # Large table: the same item as the Insert tab's; on a large table the menu also has the
    # file name and Convert to cells, written on the same page
    ("シート見出しの右クリック", "large_table", "s.to_large_table() / s.large_table_file / s.to_cells()", "", ""),
]

# 文言の中の `{}`(数が入る所)を落として、名前だけにします。
# 画面は「{}/{} ページ」「ズーム {}%」と出しますが、表に要るのは
# 「ページ」「ズーム」です
_COUNT = re.compile(r"\{\}")


def _name_of(text: str) -> str:
    # **短くしません。** 右パネルは「設定 — いる場所を直す」の形で、
    # ダッシュの前だけ取ると「設定」「ページ」「ファイル」になります。
    # 下端にも「ページ」があるので、別のボタンが同じ名前になって
    # 「同じものです」と嘘を書きました(2026-08-30 に実際に出た)
    return re.sub(r"\s+", " ", _COUNT.sub("", text)).strip(" /%,")


def other_name(spec) -> tuple:
    """OTHER_PLACES の名前を (英語, 日本語) にします。

    鍵のときは `ui/i18n` から両方を引きます。組のときはそのまま返します。
    """
    if isinstance(spec, tuple):
        return spec
    return (_name_of(i18n_ja.english(spec)), _name_of(i18n_ja.japanese(spec)))

# 上の物のうち、専用の口を作らないと決めた物(理由つき)
# **リボンに無いボタンで、いま動くもの。**
# リボンのボタンは `face/src/ribbon.rs` の `ready` が状態を持ちますが、
# ファイルのページ・右クリック・シート見出しのボタンはそこに載りません。
# ここは*1つずつ実物を読んで確かめた*控えです(2026-08-25)。
# 手引きの状態(実装済み / 未実装)がこれで決まります。
OTHER_THAT_WORK = {
    # ファイルのページ — ui/src/filemenu.rs と writer/src/cmds.rs の分岐
    "‹ 戻る", "最近開いた", "フォルダーから探す", "ファイルの場所を開く", "終了",
    # **フォルダーを開く**(2026-08-25 に足した口。`ui/src/filemenu.rs` の
    # `f-folder` → 各アプリの `folder_dialog_now`)。入れ忘れていたので、
    # 実装したのに手引きが「未実装」と出ていました
    "フォルダーを開く",
    # File > Download from Server / Upload to Server (`f-download`, `f-upload` in
    # ui/src/filemenu.rs; the dialog is ui/src/serverdlg.rs, the SFTP calls are face/src/sftp.rs)
    "サーバーからダウンロード", "サーバーにアップロード",
    "詳細設定",
    # File > About (`f-about` in ui/src/filemenu.rs, the page is ui/src/about.rs)
    "バージョン情報",
    # Help and Feature request are grey (`.grey()` in writer/src/cmds.rs) and are not listed.
    # New from template works since 2026-12-13 (`f-tpl` in writer/src/cmds.rs and the
    # file pages of writer and calc, `new_from_template`)
    "テンプレートから作成",
    # Save as template (`f-savetpl` in writer/src/cmds.rs, writer/src/format_ui.rs)
    "テンプレートとして保存",
    "Web の形で書き出す(HTML)", "adoc 形式にする(本文と書式を分ける)", "保護する",
    # 右クリックとシート見出し
    "返信を追加",                       # calc/src/view.rs の comment-reply
    "フィールドの更新",                 # writer/src/view.rs の update-field(F9 も同じ)
    "画像として保存(SVG)",              # calc/src/view.rs の sh-save
    # **隠すと戻すは別のボタンです**(`calc/src/picks.rs` の hide / unhide)。
    # 「非表示・再表示」と1つに書いてありましたが、画面では2項目です
    "表示しない", "非表示",
    "シート見出しの色",
    # **パネルの面**(2026-08-30)。専用の呼び方はありませんが、画面では
    # どれも使えます。印だけで決めると「未実装」と出ます
    "設定", "フォルダーパネル", "エージェントパネル",
}
# **マクロの割り当ては、まだ入っていません。** 図形やボタンにマクロを
# 結び付ける仕組みそのものがこれからです

OTHER_NOT_MADE = {
    "形式を選択して貼り付け": "画面の貼り付けです。プログラムは入れる値を自分で選べます",
    "ファイルの形式": "画面の表示です。パスの拡張子を見れば分かります",
    "状態の文言": "画面の表示です。プログラムは返り値と unsupported を見ます",
    "スペル": "画面の表示の切り替えです",
    "ズーム": "画面の表示です。文書は変わりません",
    # **「AI と相談する」と「設定・ページ・スタイル」は消しました**
    # (2026-08-30)。前者はエージェントパネル、後者は4つのパネルに
    # 名前が変わりました。パネルは命令ではないので、ここには入れません
    "元に戻す": "画面の操作です。プログラムは保存する前の写しを持てます",
    "やり直し": "同じく画面の操作です",
}

FILE_SRC = ROOT / "writer/src/cmds.rs"

# ファイルのページの項目 → (オブジェクト, officework, python-docx, openpyxl)。
# **リボンのファイルタブは3つしかありません**(開く・保存・印刷)。
# 実体は全面のページで、`writer/src/cmds.rs` の `file_menu()` にあります。
# リボンだけを読むと、*ファイルの仕事がほとんど表に出ません*
# (2026-08-24 発注者「どうして対応表を変更しないのだ」)
FILE_WAYS = {
    "f-new": ('Doc() / Book()', 'docx.Document()', 'Workbook()'),
    "f-tpl": ('', 'docx.Document(雛形)', 'load_workbook(雛形)'),
    "f-open": ('Doc.open(パス) / Book.open(パス)', 'docx.Document(パス)', 'load_workbook(パス)'),
    # Open another folder. The owner asked on 2026-08-25 why there was no command
    # for opening a folder. A project is a folder, so moving to different work means
    # switching folder. A program can write the path directly, so it needs no
    # dedicated call for this.
    "f-folder": ('', '', ''),
    # **形を選んで書き出す1つの入り口**。形ごとの呼び方は save に寄せます
    "f-export": ('d.save(パス) / b.save(パス)', 'd.save(パス)', 'wb.save(パス)'),
    "f-url": ('', '', ''),
    "f-recent": ('', '', ''),
    "f-find": ('', '', ''),
    "f-download": ('', '', ''),
    "f-upload": ('', '', ''),
    "f-recover": ('', '', ''),
    "f-save": ('d.save(パス) / b.save(パス)', 'd.save(パス)', 'wb.save(パス)'),
    "f-saveas": ('d.save(別のパス)', 'd.save(別のパス)', 'wb.save(別のパス)'),
    "f-print": ('', '', ''),
    "f-merge": ('mcp.doc_merge_fields() / mcp.doc_fill(1行分)', '', ''),
    "f-html": ('', '', ''),
    "f-protect": ('', '', 'wb.security'),
    "f-distill": ('', '', ''),
    # 言語と既定の書体・大きさを見せるページ(writer/src/filepage.rs)
    "f-style": ('d.format / doc.formats(フォルダー) / doc.make_variant(…)', 'd.styles["Normal"].font', ''),
    "f-savetpl": ('d.save("テンプレート/名前.adoc")', '', ''),
    "f-info": ('d.core_properties', 'd.core_properties', 'wb.properties'),
    "f-place": ('', '', ''),
    "f-quit": ('', '', ''),
    "f-opts": ('', '', ''),
    "f-about": ('', '', ''),
    "f-help": ('', '', ''),
    "f-req": ('', '', ''),
    "f-back": ('', '', ''),
}


def file_menu():
    """ファイルのページの項目を `writer/src/cmds.rs` から読みます。手で写しません。

    **鍵は英語なので、日本語に直してから返します**(2026-08-26 の移行)。
    この表は日本語のマニュアルで、手引きの頁の名前も日本語です。直さずに
    出すと、表だけ英語になって手引きへのリンクが全部切れます — しかも
    検査は落ちません(生成する道具なので、黙って英語の表を書きます)。
    """
    src = FILE_SRC.read_text(encoding="utf-8")
    body = src[src.index("fn file_menu"):]
    body = body[: body.index("\n    }")]
    out = re.findall(r'I::new\("(f-[a-z]+)",\s*ui::t!\("([^"]+)"\)\)', body)
    return [(i, i18n_ja.english(keys), i18n_ja.japanese(keys)) for i, keys in out]


def rows():
    """`Row` の並び。**並びはメニューのまま**です(2026-08-24 発注者)。

    ボタンの名前は英語と日本語の2つを持ちます。リボンは英語の
    `ribbon.rs` と日本語の `ribbon_ja.rs` を id で突き合わせます
    (2つのファイルは id も並びも同じで、`ribbon_locale_check` が見張ります)。
    """
    ja = ribbon_parse.tables_or_die(RIBBON_JA)
    en = ribbon_parse.tables_or_die(ribbon_parse.RIBBON)
    en_labels = {c.id: c.label for app in en for t in en[app] for c in t.cmds if c.id}
    order = tab_layout(ja)
    w = {t.name: t for t in ja["WRITER"]}
    c = {t.name: t for t in ja["CALC"]}
    out = []
    for tab in order:
        if tab == "ファイル":
            # **リボンの3つではなく、全面のページの一覧を出します**
            for i, e, j in file_menu():
                if i not in FILE_WAYS:
                    continue
                ow, pd, op = FILE_WAYS[i]
                _label_lookup[i] = j
                out.append(Row(tab, e, j, "", state(i, ow), ow, pd, op, "", i))
            continue
        seen = set()
        for t in (w.get(tab), c.get(tab)):
            if t is None:
                continue
            for cmd in t.cmds:
                if not cmd.id or cmd.id in seen:
                    continue
                g = GROUP_OF.get(cmd.id)
                if g is None and cmd.id not in WAYS:
                    continue
                seen.add(cmd.id)
                name, _ids, ow, pd, op = g if g else ("", None, *WAYS[cmd.id])
                _label_lookup[cmd.id] = cmd.label
                out.append(Row(tab, en_labels.get(cmd.id, ""), cmd.label, cmd.icon,
                               state(cmd.id, ow), ow, pd, op, name, cmd.id))
    for tab, spec, ow, pd, op in OTHER_PLACES:
        e, j = other_name(spec)
        mark = "✅" if ow else ("❌" if j in OTHER_NOT_MADE else "")
        _label_lookup[j] = j
        out.append(Row(tab, e, j, "", mark, ow, pd, op, "", spec if isinstance(spec, str) else j))
    return out


_label_lookup: dict = {}


def reason(id_: str, label: str, st: str):
    """「実装しない」「書けば済む」の理由。表の中で読めるようにします。

    **引き当ては id です。名前ではありません**(2026-08-31)。
    挿入の「日付/時刻」(datetime)と数式の「日付/時刻」(fn-datetime)は
    名前が同じなので、名前で引くと後から見つかった方の理由が出ます。
    実際、挿入の行に「関数の挿入の小窓を絞り込みます」と出ていました。
    """
    if st not in ("❌", "✍"):
        return None
    for table in (NOT_MADE, WITH_CONDITION):
        if id_ in table:
            return table[id_]
    # 画面に無いボタン(パネル・右クリック)は、鍵か名前で引きます
    return OTHER_NOT_MADE.get(id_) or OTHER_NOT_MADE.get(label)


def overlap(r):
    """**同じ操作が2か所以上に出ている物**を見つけます。

    発注者 2026-08-24「全部出したうえで、重複するものはそう書いておく」。
    *隠さずに出して、同じ物だと言う* — 画面には本当に両方あるからです。
    返りは (段, ボタン) → 最初に出た段。
    """
    first_seen, came_out = {}, {}
    for row in r:
        if row.ja in first_seen:
            came_out[(row.tab, row.ja)] = first_seen[row.ja]
        else:
            first_seen[row.ja] = row.tab
    return came_out


def grouped(r):
    """**まとまりの行を1本にたたむ。**

    隣り合っていて、同じ段の、同じまとまりの行だけをまとめます。間に別の
    ボタンが挟まっていればそこで切れます — 画面の並びを崩さないためです
    (記入欄は画像と署名が間に入るので、2本に分かれます)。

    返りは (代表の行, [その行に入るボタンの行]) の並び。
    """
    out = []
    for row in r:
        if (out and row.group and out[-1][0].group == row.group
                and out[-1][0].tab == row.tab):
            out[-1][1].append(row)
            continue
        out.append((row, [row]))
    return out


# 段の名前の日本語 → 英語。英語版の見出しに要ります(2026-08-31)。
# 行の中身は英語名を持っているのに、段の見出しだけ日本語では引けません
def tab_english() -> dict:
    ja = ribbon_parse.tables_or_die(RIBBON_JA)
    en = ribbon_parse.tables_or_die(ribbon_parse.RIBBON)
    out = {}
    for app in ("WRITER", "CALC"):
        for a, b in zip(ja[app], en[app]):
            out.setdefault(a.name, b.name)
    # リボンに無い段(クイックアクセス・パネル・下端・右クリック)は手で
    out.update({
        "クイックアクセス": "Quick access", "左パネル": "Left panel",
        "右パネル": "Right panel", "下端": "Status bar",
        "右クリック": "Right-click", "シート見出しの右クリック": "Sheet tab right-click",
    })
    return out


# 表の見出しと断りの文言。言語ごとに1組
_tab_en: dict = {}

HEADINGS = {
    "ja": "|英語の名前 |日本語の名前 |印 |officework |python-docx |openpyxl\n",
    "en": "|Name in English |Name in Japanese |Mark |officework |python-docx |openpyxl\n",
}


def table(lang: str = "ja") -> str:
    global _tab_en
    _tab_en = tab_english() if lang != "ja" else {}
    r = rows()
    dup_of = overlap(r)
    o = []
    # **この節に説明を書きません。** 読み方はこの文書の頭にあります。
    # 利用者が読む物なので、作る側の話(生成の仕組み・作業の残り)は入れません
    o.append("")
    current = None
    for row, members in grouped(r):
        if row.tab != current:
            if current is not None:
                o.append("|===\n")
            # **見出しは `==`。** `===` にすると本家が「段が飛んでいる」と
            # 警告します(この節の前に `==` が無いため。2026-08-24 に実際に出た)
            o.append(f"== {row.tab if lang == 'ja' else _tab_en.get(row.tab, row.tab)}")
            o.append("")
            o.append('[cols="2,2,^1,3,3,3"]')
            o.append("|===")
            o.append(HEADINGS[lang])
            current = row.tab
        f = lambda x: x if x else "—"
        inner = row.ow if row.ow else (reason(row.id, row.ja, row.mark) or "—")
        if (row.tab, row.ja) in dup_of:
            source = dup_of[(row.tab, row.ja)]
            inner = ((f"*{source}と同じ*" if lang == "ja"
                      else f"*Same as {_tab_en.get(source, source)}*")
                     + (f" — {inner}" if inner != "—" else ""))
        # Put the icon before the name. The owner decided this on 2026-08-24. It is
        # the same icon the reader sees on screen, so it catches the eye before the
        # name does. The path is relative from `face/icons` to where this document
        # sits.
        # The icon name and the file name are not always the same.
        # `face/src/icons.rs` links the name to the file (for example the file behind
        # `insertimage` is `insimage.svg`). The screen goes through that mapping, so
        # it works there, but pointing straight at it from the document does not
        # reach the file. The name is resolved here before it is written out.
        #
        # Leave the icon's alt text empty (2026-08-30). The name is right next to it,
        # so filling it in makes both a screen reader and a copy of the text say the
        # name twice.
        #
        # For a row that stands for a group, list every button it contains
        # (2026-08-30). Shortening it to a single name means a reader cannot look it
        # up from the button they are pressing on screen.
        def one_entry(x):
            name = ICON_FILE.get(x.icon, x.icon)
            tag = f'image:{ICON_DIR}/{name}.svg[,16,16] ' if name else ""
            return tag + f(x.en)

        # **ボタンの名前から手引きへ飛ばします**(2026-08-25 発注者
        # 「一覧からのリンクをつける」)。この表は引くための1枚なので、
        # 引き当てた行からそのまま詳しい説明へ行けないと途中で止まります
        eng = " / ".join(one_entry(x) for x in members)
        ja_text = " / ".join((manual_link(x.ja) if lang == "ja" else x.ja)
                           for x in members)
        o.append(f"|{eng} |{ja_text} |{row.mark} "
                 f"|{inner} |{f(row.pd)} |{f(row.op)}")
    if current is not None:
        o.append("|===\n")
    return "\n".join(o)


def group_check():
    """**まとまりの宣言を見張る**(2026-08-30)。落ちる条件を返します。

    まとまりは手で書くので、リボンが変われば黙って古びます。3つ見ます。

    1. 同じ id が2つのまとまりに入っていないか
    2. まとまりに書いた id がリボンに実在するか(綴りの誤りと消えたボタン)
    3. まとまりと `WAYS` の両方に入っている id がないか(どちらが効くか
       読んで分からなくなります)
    """
    tabs = ribbon_parse.tables_or_die(RIBBON_JA)
    n_have = {c.id for app in tabs for t in tabs[app] for c in t.cmds if c.id}
    bad = []
    seen_names = {}
    for name, ids, *_ in GROUPS:
        for i in ids:
            if i in seen_names:
                bad.append(f"{i} が「{seen_names[i]}」と「{name}」の両方に入っています")
            seen_names[i] = name
            if i not in n_have:
                bad.append(f"「{name}」の {i} がリボンにありません")
            if i in WAYS:
                bad.append(f"{i} が「{name}」と WAYS の両方にあります")
    return bad


def group_self_test() -> int:
    """**信じる前に、落ちる所を見る**(`ribbon_parse` の自己試験と同じ作法)。

    3つの崩し方それぞれで `group_check` が言うことを確かめます。
    言わなくなったら、検査が効いていません。

        python3 tools/api_coverage.py --self-test
    """
    global GROUPS, GROUP_OF
    source = list(GROUPS)
    ways_to_break = [
        ("2つのまとまりに同じ id", ("試し", ["copy"], "", "", "")),
        ("リボンに無い id", ("試し", ["arienai-id"], "", "", "")),
        ("まとまりと WAYS の両方", ("試し", ["bold"], "", "", "")),
    ]
    bad = []
    for case_name, added in ways_to_break:
        GROUPS = source + [added]
        GROUP_OF = {i: g for g in GROUPS for i in g[1]}
        said = group_check()
        print(f"  {case_name}: {said[0] if said else '**何も言いません**'}")
        if not said:
            bad.append(case_name)
    GROUPS = source
    GROUP_OF = {i: g for g in GROUPS for i in g[1]}
    left = group_check()
    print(f"  崩していないとき: {left or '何も言いません(正しい)'}")
    if bad or left:
        print("::error::まとまりの検査が効いていません", file=sys.stderr)
        return 1
    print("まとまりの検査は3つの崩し方すべてで落ちます")
    return 0


def cover():
    """**この表がどれだけ覆っているか**(2026-08-24)。

    「Python ですべて操作できる」と言うには、*表が全部のボタンを載せている*
    必要があります。載っていないボタンは、状態すら分かりません。
    """
    tabs = ribbon_parse.tables_or_die(RIBBON_JA)
    whole = {}
    for app in ("WRITER", "CALC"):
        for tab in tabs[app]:
            for c in tab.cmds:
                if c.id:
                    whole.setdefault(c.id, (tab.name, c.label))
    # **ファイルのページも数えます**(リボンのファイルタブは3つだけで、
    # 実際の仕事は全面のページにあります)
    for i, _e, j in file_menu():
        whole.setdefault(i, ("ファイル", j))
    # クイックアクセスと左右のパネル(リボンにもページにも無い物)
    others_ja = {other_name(spec)[1] for _tab, spec, *_ in OTHER_PLACES}
    for tab, spec, *_ in OTHER_PLACES:
        j = other_name(spec)[1]
        whole.setdefault(j, (tab, j))
    has_row = lambda k: k in WAYS or k in FILE_WAYS or k in others_ja or k in GROUP_OF
    listed = [k for k in whole if has_row(k)]
    return len(listed), len(whole), sorted(
        (v[0], v[1], k) for k, v in whole.items() if not has_row(k)
    )


def main() -> int:
    if "--self-test" in sys.argv:
        return group_self_test()
    # **まとまりの宣言を先に見ます。** ここが崩れていると、まとめた行が
    # 静かに嘘になります(消えたボタンを名前に並べる・二重に数える)
    bad = group_check()
    if bad:
        print(f"::error::まとまりの宣言が実物と合っていません({len(bad)} 件)",
              file=sys.stderr)
        for w in bad:
            print(f"  {w}", file=sys.stderr)
        return 1
    # **英語版も同じ道で作ります**(2026-08-31)。日本語だけ作っていた
    # ときは、英語版が無いこと自体が見えませんでした
    for target, lang in ((TARGET_EN, "en"),):
        if not target.exists():
            continue
        s = target.read_text(encoding="utf-8")
        mm = re.search(rf"({re.escape(MARK_S)}[^\n]*\n)(.*?)(\n?{re.escape(MARK_E)})", s, re.S)
        if mm and mm.group(2).strip() != table(lang).strip():
            target.write_text(s[: mm.start(2)] + table(lang) + s[mm.end(2):], encoding="utf-8")
    src = TARGET.read_text(encoding="utf-8")
    m = re.search(rf"({re.escape(MARK_S)}[^\n]*\n)(.*?)(\n?{re.escape(MARK_E)})", src, re.S)
    if not m:
        print(f"::error::{TARGET.name} に {MARK_S} の印がありません", file=sys.stderr)
        return 1
    should_be = table()
    if "--write" in sys.argv:
        TARGET.write_text(src[: m.start(2)] + should_be + src[m.end(2):], encoding="utf-8")
        print(f"{TARGET.name} を書き直しました({len(rows())} 行)")
        return 0
    if m.group(2).strip() != should_be.strip():
        # **手元では直します。落とすのは CI だけ**(2026-08-24 発注者
        # 「このような修正で検査が落ちないようにしろ」)。
        #
        # 生成物と道具がずれるのは、道具を直して `--write` を忘れたときです。
        # *それは機械が直せる*ので、手元では直して先へ進みます。
        # CI では直せません(直しても誰もコミットしない)ので、落として言います
        if os.environ.get("CI") or os.environ.get("GITHUB_ACTIONS"):
            print(f"::error::{TARGET.name} の対応表が実物とずれています"
                  "(python3 tools/api_coverage.py --write で直してコミットしてください)",
                  file=sys.stderr)
            return 1
        TARGET.write_text(src[: m.start(2)] + should_be + src[m.end(2):], encoding="utf-8")
        print(f"{TARGET.name} がずれていたので直しました({len(rows())} 行)。"
              "コミットに入れてください")
        return 0
    listed, whole, gaps = cover()
    if "--todo" in sys.argv:
        print(f"対応表に載っていないボタン {len(gaps)} 種:")
        for tab, l, i in gaps:
            print(f"  {tab:<12} {l:<24} {i}")
        return 0
    print(f"対応表は実物と揃っています({len(rows())} 行)。"
          f"押せるボタン {whole} 種のうち {listed} 種を載せています"
          f"(--todo で残りが出ます)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
