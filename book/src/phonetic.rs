//! The phonetic guide (furigana) of a cell, as the screen and the printer both draw it.
//!
//! The numbers come from the one real Excel file with `ph="1"` that was at hand
//! (jsite.mhlw.go.jp 001758327): a cell in 10pt, `phoneticPr fontId` of a 6pt font, and a row of
//! `ht="22.15" customHeight` against a default row of 12. So the guide is 0.6 of the text, and
//! the row is taller by about the text size (6pt x 1.69 = 10.15pt).

use crate::{Pos, Sheet, Value};

/// The size of the guide, as a part of the size of the text
pub const GUIDE_SCALE: f32 = 0.6;
/// How much taller a row is with the guide, as a part of the size of the text
pub const GUIDE_ROW_EXTRA: f32 = 1.0;

/// Where the guide stands over the text (`phoneticPr alignment`, ECMA-376 18.4.3)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GuideAlign {
    Left,
    Center,
    /// The characters are spread over the width of the text
    Distributed,
}

/// The guide of a cell that shows one
pub struct Guide<'a> {
    pub reading: &'a str,
    pub align: GuideAlign,
}

/// The guide of the cell at `p`, if it shows one: a text cell with a reading and `ph="1"`
pub fn guide(sh: &Sheet, p: Pos) -> Option<Guide<'_>> {
    if !sh.phonetic_show.contains(&p) {
        return None;
    }
    let reading = sh.phonetics.get(&p).filter(|r| !r.is_empty())?;
    if !matches!(sh.get(p)?.value, Value::Text(_)) {
        return None;
    }
    let pr = sh.phonetic_pr.as_deref().unwrap_or("");
    let align = if pr.contains("alignment=\"center\"") {
        GuideAlign::Center
    } else if pr.contains("alignment=\"distributed\"") {
        GuideAlign::Distributed
    } else {
        GuideAlign::Left
    };
    Some(Guide { reading, align })
}

/// The height of a row (points) that holds a cell of `size_pt` with its guide, for a row that
/// would be `base_pt` high without it
pub fn row_height_with_guide(base_pt: f32, size_pt: f32) -> f32 {
    base_pt + size_pt * GUIDE_ROW_EXTRA
}
