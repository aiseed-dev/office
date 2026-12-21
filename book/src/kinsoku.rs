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
