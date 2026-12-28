//! typeset — 組版エンジンの核。Japanese-Office(仮称)の心臓。
//!
//! やること: 文書(段落の列)を、実フォントの字幅で行に組み、
//! 置かれた文字の座標(紙面)を返す。UIにもPDFにも依存しない。
//! 画面も紙も、この紙面を別の面に写すだけ — だから画面と印刷が一致する。
//!
//! v0 の範囲: 横組み。JIS X 4051 のうち
//!   - 行頭禁則(。、」などが行頭に来ない — 追い出しで直す)
//!   - 行末禁則(「(『 などが行末に残らない)
//!   - 欧文の語中で改行しない(語ごと次行へ)
//!
//! 縦書き・ルビ・均等割付・ぶら下げは K4(モデルはそれを妨げない形にする)。
//!
//! **1枚が 3,767 行になったので持ち場で割った**(2026-08-11)。中身は
//! 1行も変えていない — 置き場だけ。仕切りは元から
//! `// ---------- 文書モデル ----------` と書いてあったので、そこで切った:
//!
//! - [`doc`] 文書の模型。段落・ラン・表・文書、そして組み上がった紙面
//! - [`layout`] 組版。字幅・禁則・行分割・段組み・頁割り
//!
//! 型は全部ここから見える(`use typeset::Paragraph` は変わらない)。
//!
//! **セルの模型と式の計算もここにあります**(2026-08-26。DESIGN
//! 「エンジンは3つに分ける」)。前は `sheet` に置いていましたが、
//! `sheet` は xlsx の交換を受け持つエンジンなので、模型と計算の芯は
//! 交換の形式から離してこちらへ移しました。
//!
//! - [`book`] セルの模型。ブック・シート・セル・値・表の定義
//! - [`calc`] 式の計算。**計算の道は1本**(2026-08-19 に測った決め)
//! - [`grid`] 式が表に求める面5つ

pub mod adoc;
pub mod ext_table;
pub mod cellalign;
pub mod anchor_edit;
mod txbx;
/// The look of underlines and of borders round text
pub mod deco;
#[cfg(test)]
mod txbx_tests;
pub use txbx::{text_box_content, text_box_contents, BoxFormat, BoxList, RunChange, BOX_BREAK};
pub use anchor_edit::{each_paragraph, each_paragraph_mut, text_box_lines, InlineDest, odf_group_id, drawing_info, edited_anchor, group_children, edited_child, ChildEdit, ChildInfo, DrawingEdit, DrawingInfo, InlineInfo, WrapKind};
/// 文書をブロックの番号で読み書きする(エージェント・Python・MCP の共通の語彙)
pub mod blocks;
pub(crate) mod inline;
pub mod atomic;
/// ブック ⇄ AsciiDoc(ブックの正本を .sheet.adoc にする)
pub mod book_adoc;
/// シートの、格子に載らない意味を表で持つ(`[.names]` などの印)
pub mod book_meta;
/// `.sheet.adoc` の往復で落ちる持ち物を数える
pub mod holes;
/// ブックの見た目 — テンプレート(`テンプレート.adoc`)
pub mod booktmpl;
/// セルの中の書き方(AsciiDoc)
pub mod cellmark;
pub mod col_fit;
pub mod distill;
/// 表のセルの**見え**を決める(画面と紙が同じ答えを得るための1本)
pub mod look;
/// 表のデザイン(見出しの帯・合計行・縞々)
pub mod tabledesign;
pub mod theme;
pub mod edit;
pub mod table_edit;
pub mod font;
pub mod html;
/// 意味だけの本文 + テンプレート → HTML + CSS(Web・アプリ・帳票の土台)
pub mod html_write;
/// Markdown: the parser (also used by Flet's Markdown control), the reader and the writer of `.md` files
pub mod md;
/// Shapes in a Markdown document: saved as SVG files that open again as shapes
pub mod md_shape;
/// HTML pages as documents that are edited and saved as HTML, where the text of the page is kept
pub mod html_doc;
pub mod html_paste;
pub mod keep;
pub mod keep_fine;
pub mod keep_lines;
pub mod keep_reflow;
mod md_doc;
pub mod md_paste;
#[cfg(test)]
mod md_tests;
#[cfg(test)]
mod md_paste_tests;
#[cfg(test)]
mod keep_tests;
#[cfg(test)]
mod keep_fine_tests;
#[cfg(test)]
mod keep_md_tests;
#[cfg(test)]
mod keep_lines_tests;
#[cfg(test)]
mod keep_reflow_tests;
#[cfg(test)]
mod format_tests;
/// Pours data into a template (the heart of forms)
pub mod fill;
/// 数式を組む(LaTeX → PNG)。typst + mitex
pub mod math;

/// **OMML(docx と xlsx の数式)を LaTeX に読む。**
/// 組むのは [`math`] なので、読んだ物はそのまま紙に出せます
pub mod omml;
pub use edit::{Editor, Splice};

mod bookmark;
mod doc;
mod field;
mod field_update;
mod columns;
mod layout;
pub use layout::nested_table_no;
mod layout_memo;
mod list_num;
mod list_preset;
pub mod wrap;
pub mod verbatim;
pub use verbatim::SrcXml;
pub mod revision;
mod revision_apply;

pub use bookmark::*;
pub use field::*;
pub use field_update::*;
pub use doc::*;
pub use ext_table::fill_external_tables;
pub use columns::*;
pub use layout::*;
pub use layout_memo::{reusable_document, BlockRec, LayoutMemo, Reuse};
pub use list_num::*;
pub use list_preset::*;
pub use revision_apply::{ChangeInfo, ChangeKind, OldProps, Place, Resolved, RevAction, RevScope};
pub use revision::{DelSpan, MarkRpr, ParaRev, RevKind, Revision, TableRev, TableRevAt, REV_MOVE_COLOUR, REV_PALETTE};

#[cfg(test)]
mod holes_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod html_doc_tests;
