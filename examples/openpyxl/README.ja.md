# openpyxl の例と互換の確認

openpyxl の普通の書き方で書いた短いプログラムが12本あります。1本が1つの
事務作業です(日本語の業務データ、会社名はサンプル商事株式会社)。
`officework.openpyxl` の互換の確認にも使います。`run_check.py` は、各プログラムを
本物の openpyxl で動かし、次に `officework.openpyxl.install()` をしてから動かして、
2つのブックを比べます。

| ファイル | 作業 |
|---|---|
| 01_basic_sum.py | 新しいブック、値、SUM の数式 |
| 02_number_formats.py | 円・日付・パーセントなどの表示形式 |
| 03_fonts_fills_borders.py | フォント、塗りつぶし、罫線、配置(折り返し、縦書き) |
| 04_merge_sizes.py | セルの結合、列幅、行の高さ |
| 05_read_sum.py | templates/在庫台帳.xlsx を読んで列を合計 |
| 06_append_ledger.py | templates/問い合わせ台帳.xlsx に行を追加 |
| 07_validation_list.py | データの入力規則(リスト、整数) |
| 08_conditional_format.py | 条件付き書式(セルの値、数式、カラースケール) |
| 09_table.py | テーブル |
| 10_print_setup.py | ウィンドウ枠の固定、印刷タイトル、A4 横・1ページ幅、ヘッダー/フッター |
| 11_bar_chart.py | 棒グラフ |
| 12_copy_sheet_names.py | シートのコピー、名前の定義 |

各プログラムは、出力先のフォルダーを最初の引数に取り、xlsx を1つ書きます。

## 動かし方

```
.venv/bin/python examples/openpyxl/run_check.py [--out フォルダー] [NN ...]
```

`--out` の既定は `/mnt/hdd2/officework/openpyxl-rei` です。出力は `<out>/real/` と
`<out>/officework/` に入ります。2つを本物の openpyxl で開いて比べます(セルの値、
数式、表示形式、フォント、塗りつぶし、罫線、配置、結合、列幅と行の高さ、データの
入力規則、条件付き書式、テーブル、印刷設定、名前の定義、グラフの数と種類)。
officework の出力については、数式の計算結果も表示し、xlsx の隣に PDF
(`Book.to_pdf`)も書きます。違いがあると終了コードは 1 です。

## 結果(2026-12-15)

フォント名・サイズの未指定と、色のアルファ値は、違いに数えません。
Excel(Windows)は 21 個の出力をすべて修復の表示なしで開きました。

| 例 | 結果 |
|---|---|
| 01, 02, 04, 05, 09 | 既定のページ余白だけが違います(officework は上下左右 0.79 インチ、openpyxl は 0.75 と 1.0) |
| 03 | 余白に加えて、`textRotation=255`(縦書き)が残りません |
| 06 | 余白だけが違います。テンプレート自身のカスタム関数は、アプリの外で計算すると `#NAME?` になります |
| 07 | 入力規則は残ります。officework はエラーと入力時のメッセージを有効にします(openpyxl は無効のままです) |
| 08 | 止まります。`openpyxl.formatting` がありません |
| 10 | 止まります。`ws.page_setup`・`page_margins`・`print_options`・`sheet_properties` がありません |
| 11 | グラフは図形として描かれ、グラフ部品としては保存されません。`ch.width`・`ch.height` は効きません |
| 12 | 止まります。`ws.defined_names`(シート単位の名前)がありません |

余白と入力規則のメッセージの違いは、意図したものか害のないものです。
残りは `officework.openpyxl` の不足です。
