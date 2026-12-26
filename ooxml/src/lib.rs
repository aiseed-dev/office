//! docx ⇄ typeset の文書モデル。
//!
//! 方針(DESIGN.md「互換は書式の境界で守る」):
//!   - エンジンは継がない。**書式(docx)だけを読み書きする**
//!   - **全部は実装しない。読めないものは読めないと言う** —
//!     解釈できなかった要素は捨てずに `Report` に積んで返す。
//!     黙って落とすのが一番悪い(利用者は失われたことに気づけない)
//!
//! v0 の範囲: 本文の段落・ラン・文字サイズ・改行、そして**表**(w:tbl、
//! セル結合 gridSpan/vMerge を含む)。
//! 表は日本の事務様式の本体なので、v0 から入れる(実物8件すべてに表があった)。
//! 画像・ヘッダ/フッタ・スタイル定義は**未対応として報告する**。
//!
//! **1枚が 4,837 行になったので持ち場で割った**(2026-08-11)。中身は
//! 1行も変えていない — 置き場だけ。仕切りは元から
//! `// ---------- 書く ----------` と書いてあったので、そこで切った:
//!
//! - [`read`] docx を読む。読めなかったものは `Report` に積む
//! - [`write`] docx を書く。**原本の部品は据え置く**
//!
//! 型は `typeset` のもの。ここは書式の層だけを持つ。

pub mod crypt;

/// Word 97-2003 binary documents (.doc), read only
pub mod word97;

/// Filling a Word template in place, the other parts as they were
pub mod patch;
/// Replacing text in a docx or an xlsx, the other parts as they were
pub mod replace;
/// SmartArt drawn from the drawing part Word saved
mod vml_text;
mod diagram;
pub mod group;
mod fieldread;
mod read;
mod read_lists;
/// Tracked changes (ECMA-376 17.13.5)
mod revision;
/// `theme1.xml` — 役ごとの書体(見出しはゴシック、本文は明朝)
pub mod theme;
/// The limit on what a zip archive may expand to
pub mod zipguard;
mod write;
mod write_hf;
mod write_lists;
mod write_notes;
mod write_settings;
mod write_styles;

pub use diagram::{diagram_data_id, diagram_display, diagram_swap};
pub use vml_text::vml_text_art;
pub use revision::DocxProps;
pub use read::{text_box_reader, gradient_fill, fill_rect_of, shown_of, src_rect_of, foreign_shape, foreign_shape_with, foreign_shapes_in, shape_has_picture_fill, ink_anchor_run, ink_anchor_xml, shape_anchor_run, shape_anchor_xml, shape_group_anchor_run, shape_group_anchor_xml, doc_shape_kind_lost, size_shares, parse_document_with, parse_document_xml, read, read_damaged, xml_has_tracked_changes, ForeignShape, Report};
pub use write::{
    sdt_pr_of_field,
    sect_xml, style_names, write, write_box_parts, write_document_parts, write_document_xml, write_with,
    write_with_theme, write_with_report, WriteReport, iso_now,
};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_macros;
#[cfg(test)]
mod tests_damaged;
