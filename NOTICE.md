# 同梱・派生しているものと、その免許

このソフト本体は **AGPL-3.0-or-later**(`LICENSE`)。
**配りたい人が配れる**ようにするために、由来をここに書いておく。
表示を省くと、受け取った人が配れなくなる。

## 本体

| | |
|---|---|
| aiseed office | AGPL-3.0-or-later |

AGPL を選んだのは意図的で、**これはクラウドの月額に対する立場そのもの**である。
GPL では、誰かがこれを取り込んで**クラウドサービスとして提供**したとき、
利用者に原本を渡す義務が生じない。AGPL はそこを塞ぐ。
このソフトが反対しているのが「手元で動くはずのものを、月額の役務にすること」
である以上、そこを塞がない免許では筋が通らない。

**代償は承知の上**: AGPL は大手のソフトに取り込まれない。
hunspell が macOS・Chrome・Adobe に入れたのは、もっと緩い免許だったからで、
その道はこちらには無い。**取り込まれることではなく、置き換えることを狙う。**

## 取り込んでいるもの

| もの | ライセンス | どこ |
|---|---|---|
| **GPUI**(zed-industries) | Apache-2.0 | `vendor/zed/crates/gpui` |
| **hyphenation**(crate)+ TeX の分綴パターン(hyph-en-us) | コードは Apache-2.0/MIT。パターンは各言語の自由なライセンス(crate の patterns/ に原文) | `engine` の依存。英語のハイフネーションに使う |
| **resvg / usvg / tiny-skia**(crate) | MIT / Apache-2.0 | `ui` の依存。SVG を高精細の画像に直して貼るのに使う |
| **cfb / aes / sha1**(crate) | MIT / Apache-2.0 | `ooxml` の依存。docx の暗号化(ECMA-376 Standard)に使う |
| **encoding_rs**(crate) | MIT / Apache-2.0 | `writer` の依存。CP932 の HTML を読むのに使う |
| **Material Icons**(Google。Flutter の `MaterialIcons-Regular.otf`) | CC BY 4.0(`fletview/fonts/MaterialIcons_LICENSE.txt`) | `fletview/fonts/`。Flet のプログラムのアイコンを描くのに使う |
| **Mozc の辞書**(google/mozc、`src/data/dictionary_oss`、コミット 63b631a4)。IPAdic(2.7.0)と沖縄辞書の人名・地名などを含む | Mozc の BSD の免許(下の `LICENSE`)、IPAdic の使用許諾、沖縄辞書の使用許諾。全文は `office-yomi-gen` が `LICENSE-mozc-dictionary.txt` に書き、辞書のファイルの中にも入れる | 追加で入れる部品 `officework-yomi.bin`(読みの辞書。リポジトリーには入れない)。ふりがなの読みを作るのに使う |
| **GridCraft** の関数(ArtCraft Team と GridCraft の貢献者。`storytold/gridcraft`、コミット 11a5711) | MIT または Apache-2.0(MIT で受け取る。全文は下の節) | `book/src/calc/gc/` と `book/src/xlfn.rs`(xlsx で接頭辞 `_xlfn.` を付ける関数の名前の一覧)。回帰・検定・行列・債券の関数(LINEST・T.TEST・MMULT・PRICE など)の計算のコードと、その試験 |

Apache-2.0 は GPLv3 系へ一方向に両立するので、AGPL-3.0 の本体に取り込める
(逆はできない)。

## フォントは配らない

**本文のフォントは同梱していない。** 実行ファイルに埋め込むと、
それはフォントを配っていることになり、免許の表示義務が付いてくる。
ただし、Flet のアイコンの書体(Material Icons)は、作者と免許を上の表に書いて
同梱する(2026-10-17)。アイコンは文書の書体ではなく、Flet のプログラムが番号で
指定する絵なので、同じ書体が無いと描けない。
**書体は文書の設定**であって、アプリの好みではない。
docx の `w:rFonts`、xlsx の `<font><name>` に名前が入っているので、それに従う。
`typeset::font` がやるのは2つだけ:

  1. この機械にどんな書体があるか数える(リボンのフォント一覧になる)
  2. 名前から実体を引く(文書が指定した書体を出す)

名前はファイル名ではなく**フォント自身が名乗っている書体名**から取る
(`ipaexg.ttf` → 「IPAexゴシック」)。同名なら太字ではなく素の字面を採る。

文書の指定がこの機械に無いときは日本語が組めるものに落ちるが、
**落ちたことは黙らない。** 英字フォントで代用して、
日本語が豆腐になった画面を「動いている」と見せない。

## 派生しているもの

| もの | ライセンス | 何を |
|---|---|---|
| **Euro-Office / ONLYOFFICE web-apps** | AGPL-3.0 | `ui/src/ribbon.rs` の**タブ名とボタン名** |
| **同上** | AGPL-3.0 | `ui/icons/*.svg` の**アイコン**(88個) |

アイコンは `vendor/web-apps/apps/*/main/resources/img/toolbar/` から
使う分だけ取り出した(`ui/extract_icons.py`)。**単体配布なので実行ファイルに埋め込む。**
こちらも AGPL-3.0 なので取り込めるが、由来を書かずには配れない。

`ui/gen_ribbon.py` は `vendor/web-apps/apps/*/main/locale/<lang>.json` から
言葉を取り、`apps/*/main/app/template/Toolbar.template` から並び順を取って
`ribbon.rs` を起こす。**つまり `ribbon.rs` は Euro-Office の翻訳の派生物**である。

こちらも AGPL-3.0 なので両立するが、**由来を書かずに配ることはできない**。
リボンを Euro-Office に合わせているのは乗り換えのため
(使う人が場所を覚え直さずに済む)であって、翻訳を黙って使うためではない。

## 検査に使っているもの(配布物には入らない)

| もの | ライセンス・条件 |
|---|---|
| **python-docx** の受け入れ仕様(`features/*.feature`) | MIT。`pysheet/test_spec.py` は**そこに書かれた約束**を officework の口で確かめる検査。写したのは「利用者から見た約束」であって向こうのコードではない。原文は sdist(PyPI)に入っている |
| **openpyxl / python-docx** 本体 | MIT。`.venv` に居れば `pysheet/test_compat.py` が**同じ手順を両方で動かして結果を突き合わせる**。同梱はしない — 居なければその節を飛ばす |
| **青空文庫** のテキスト | 著作権消滅の作品のみ。`lang/corpus/fetch.py` が目録の `作品著作権フラグ` を見て、「あり」の928作品を除外する |
| **SCOWL / Moby / WordNet**(`/usr/share/dict/words`) | OS 側の `hunspell-en-us` などを読むだけ。同梱しない |

コーパスは `lang/corpus/txt/` に落ちるが、**版管理にも配布物にも入れない**
(`.gitignore`)。作品IDから誰でも同じものを取り直せる。

## GridCraft の MIT ライセンス

`book/src/calc/gc/` のファイルは、GridCraft(https://github.com/storytold/gridcraft、
コミット 11a5711、2026-11-20)のソースを、officework に合わせて変えて取り込んだものです。
各ファイルの先頭に、由来と著作権表示を書いてあります。GridCraft は MIT または Apache-2.0 の
どちらかを選べる条件で配られていて、ここでは MIT を選びます。次が、その著作権表示と許諾の全文です。

```
MIT License

Copyright (c) 2026 ArtCraft Team and the GridCraft contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

GridCraft の名前とロゴの権利は、このライセンスに含まれません。このソフトでは、著作権表示以外に
その名前とロゴを使いません。
