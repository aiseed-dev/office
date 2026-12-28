//! book — **表計算のブックの模型と、式の計算。**
//!
//! ここは**どのエンジンの持ち物でもありません**(2026-08-26 発注者
//! 「計算のメインの置き場が、どのエンジンの持ち物でもない共通ライブラリ」)。
//!
//! 3つのエンジン(`sheet` = xlsx、`ooxml` = docx、`typeset` = adoc)は
//! どれも、開く・保存の境でこの模型と行き来します。計算の芯をどれか1つの
//! エンジンに置くと、他の2つがそのエンジンを引きずります。
//!
//! - [`types`] 型そのもの。`Pos` `Value` `Cell` `Sheet` `Book` と付随の実装
//! - [`fmt`] 表示形式。`#,##0` や `yyyy年m月d日` を値に当てる
//! - [`refs`] 式の中の参照を動かす。行の挿入・R1C1・オフセット
//! - [`ops`] シートの操作。行列の出し入れ・並べ替え
//! - [`calc`] 式の計算。**計算の道は1本**(2026-08-19 に測った決め)
//! - [`grid`] 式が表に求める面5つ
//!
//! 型は全部ここから見えます(`use book::Cell`)。
//!
//! **交換の形式は知りません。** xlsx の索引も adoc の綴りもここには
//! 出てきません。それは各エンジンの持ち場です。

/// Macros a file carries (never run, never written)
pub mod macros;
pub mod pivot;
pub use pivot::named_range as pivot_named_range;
/// The limit on what a zip archive may expand to
pub mod zipguard;
/// Whether the XML parts of a docx or xlsx are well formed
pub mod package;
/// 式の計算。表に求める面は [`grid::Grid`] の5つだけ
pub mod calc;
/// The prefixes `_xlfn.` `_xlws.` `_xlpm.` of newer functions in xlsx files
pub mod xlfn;
/// 暦の名前(月・曜日)を言語ごとに引く
pub mod datetime_names;
/// Filling a form (a workbook with {marks}) from data
pub mod form;
/// Time zones: the workbook's zone and the offset from UTC at a moment
pub mod tz;
/// 値を引ける表 — 式の計算が表に求める面はこれだけ
pub mod grid;
/// どの言語で組むかを決める、1本の規則(環境変数 → 設定 → OS → en)
pub mod lang;
pub mod locale_fmt;
/// テーマ色の組と、番号+明るさの加減から色を解く
pub mod protect;
pub use protect::ProtectKey;
pub mod theme;
pub mod cellstyle;
pub mod table_style;
pub mod tablemake;

pub mod sparkline;
/// The points of free forms
pub mod freeform;
/// Arrow heads and the other ends of lines
pub mod ends;
/// The file type of a picture, from its first bytes
pub mod image_format;
/// The size of text art (Fontwork) shown as plain text
pub mod fontwork;
pub use fontwork::fontwork_size_pt;
pub use image_format::{image_format, ImageFormat};
/// How tall Excel makes a row that has no height
pub mod row_fit;
/// The lists of characters that may not begin or end a line
pub mod kinsoku;
/// Line breaking of a wrapped cell, shared by the drawing and the row fit
pub mod cell_wrap;
pub mod turned;
/// How many pixels wide Excel counts a digit of a font
mod phonetic;
pub mod kana_order;
pub use phonetic::{
    convert_reading, guide as phonetic_guide, look_of as phonetic_look_of, row_height_with_guide,
    guide_extra_pt, sheet_default as phonetic_sheet_default, Guide, GuideAlign, GuideFont, PhoneticChange,
    PhoneticLook, PhoneticSkip, PhoneticState, PhoneticType, GUIDE_LINE, GUIDE_SCALE,
};
mod mdw;
pub use mdw::mdw_of;

/// A table with many rows, kept in columns
pub mod datatable;
pub use datatable::{ColumnKind, ColumnSpec, ColumnValues, DataTable, DataFile, check_data_path, default_data_path};
mod fmt;
mod lineedit;
mod rawnames;
pub use rawnames::{keep_raw_names, raw_names, RawName};
mod tabledel;
mod ops;
mod follow;
pub use follow::LineFollow;
pub use ops::PhData;
/// OOXML の図形の定義(187種)。生成物 — 手で直さない
mod preset_gen;
/// その定義を点の列にする解釈器
mod preset_spec;
pub mod isodate;
pub mod round15;
pub mod series;
pub mod textcols;
mod refs;
mod sheetlist;
mod types;
/// The text of a shape as paragraphs with runs
pub mod shaperuns;
pub use shaperuns::*;
mod validate;

pub use preset_spec::{shaded, spec_adj, spec_adj_values, spec_has, spec_names, spec_polys, spec_text_ins, Poly};

pub use fmt::{date_time_parts, format_color, format_spaced, Spaced, shift_decimals, format_value, format_value_plain, general_candidates, NUMBER_LOCALE_TAG};
pub use refs::{
    formula_from_r1c1, formula_to_r1c1, map_refs, offset_refs, offset_refs_local, quote_sheet, rename_refs_in,
    move_refs_in, rename_sheet_refs, retarget_refs, shift_refs, MapRef, MoveSpec,
};
pub use lineedit::{map_chart_refs, shift_line_refs_in, LineEdit};
pub use sheetlist::{drop_refs_in, fill_sheet_ids};
pub use types::*;

mod boolops;
pub use boolops::{combine, flatten, outline, to_points, BoolOp};

/// **`=` で始まる字が式か、セルの中の見出しか。**
///
/// 見分けるのは*空白*です。式は `=` の後ろに空白を置きません
/// (`=SUM(A1)` は式、`= 見出し` は見出し)。
///
/// **決めはこの1つだけ**です。打ち込みも `.adoc` の読み書きも同じ字を
/// 同じ意味に取ります — 2箇所に書くと必ずずれます(2026-08-19 に踏んだ)。
pub fn is_formula_cell(s: &str) -> bool {
    let t = s.trim_start();
    t.len() > 1 && t.starts_with('=') && !t.trim_start_matches('=').starts_with(' ')
}

#[cfg(test)]
mod tests;
