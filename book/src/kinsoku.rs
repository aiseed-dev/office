//! The lists of characters that may not begin or end a line (Japanese line
//! breaking rules), kept here so that the document typesetter (`typeset`)
//! and the wrapping of spreadsheet cells ([`crate::cell_wrap`]) use one table.

/// The characters that may not begin a line: Japanese, the standard setting
/// (ECMA-376 Part 1, 17.3.1.16, what applies to Japanese text by default).
///
/// Small kana and the long vowel mark are not in it: the standard setting
/// lets them begin a line.
pub const KINSOKU_NO_START: &str =
    "!%),.:;?]}¢°’”‰′″℃、。々〉》」』】〕゛゜ゝゞ・ヽヾ！％），．：；？］｝｡｣､･ﾞﾟ￠";

/// The same with `w:strictFirstAndLastChars` (17.15.1.82): the small kana,
/// ヵ, ヶ and the long vowel mark (full and half width) are added
pub const KINSOKU_NO_START_STRICT: &str =
    "!%),.:;?]}¢°’”‰′″℃、。々〉》」』】〕ぁぃぅぇぉっゃゅょゎ゛゜ゝゞァィゥェォッャュョヮヵヶ・ーヽヾ！％），．：；？］｝｡｣､･ｧｨｩｪｫｬｭｮｯｰﾞﾟ￠";

/// The characters that may not end a line: Japanese (17.3.1.16). The
/// standard and the strict setting agree here.
pub const KINSOKU_NO_END: &str = "$([\\{£¥‘“〈《「『【〔＄（［｛｢￡￥";

/// The characters that may not begin a line in a wrapped spreadsheet cell.
///
/// OOXML defines no line breaking set for cells. This one was measured in
/// Excel 16.0.20625 on Windows 11 on 2026-12-22 (MS Gothic 11pt, the text
/// "あX" repeated in wrapped cells at three widths, 79 characters tried).
/// Excel keeps the small kana, ヵ, ヶ and the long vowel mark (full and half
/// width) off the start of a line, as the strict setting does, and it lets
/// "¢" and "‰" begin a line.
pub const EXCEL_CELL_NO_START: &str =
    "!%),.:;?]}°’”′″℃、。々〉》」』】〕ぁぃぅぇぉっゃゅょゎ゛゜ゝゞァィゥェォッャュョヮヵヶ・ーヽヾ！％），．：；？］｝｡｣､･ｧｨｩｪｫｬｭｮｯｰﾞﾟ￠";

/// The characters that may not end a line in a wrapped spreadsheet cell
/// (measured with [`EXCEL_CELL_NO_START`]). Excel lets "£", "¥", "｢" and "￡"
/// end a line.
pub const EXCEL_CELL_NO_END: &str = "$([\\{‘“〈《「『【〔＄（［｛￥";
