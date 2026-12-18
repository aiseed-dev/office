# 描画一覧の見本

officework のエンジンが組んだページを、描画一覧(`Book.draw_list()`)として受け取り、
ほかの仕組みで描く見本です。形の決まりは `docs/design/drawlist.ja.adoc` にあります。

| ファイル | 内容 |
|---|---|
| `pil_draw.py` | 描画一覧を Pillow で PNG に描きます。位置や大きさを計算せず、一覧のとおりに描きます |
| `main.py` | 様式とデータを、普通の Flet のウィンドウに表示する見本のアプリです。描くのは `flet-office`(このリポジトリの `flet-office/`)です |

## Pillow で描く

```
python pil_draw.py drawlist.json out.png 96
```

最後の数は解像度(dpi)です。Raqm の無い Pillow は字の送りを 1 字ずつ整数の画素に
丸めるので、長い字の並びでは後ろの字ほどずれます。PDF と比べるときは、4 倍の
解像度で描いてから縮めてください。

## Flet のウィンドウに表示する

```
pip install flet-office
python main.py 履歴書-厚労省.form.adoc 履歴書.sheet.adoc
```

履歴書の様式と見本のデータは、aiai リポジトリの `rirekisho` フォルダーにあります。

欄をクリックすると入力欄が出ます。Enter を押すか、ほかの所をクリックすると、
値がデータに入り、ページを描き直します。「PDF に書き出す」は同じページを PDF に
します。

描画一覧を Flet の Canvas に描くコードは、`flet-office/src/flet_office/_draw.py` にあります。
使い方は `docs/ja/flet-office-manual.adoc` に、作りは `docs/design/flet-office.ja.adoc` にあります。
