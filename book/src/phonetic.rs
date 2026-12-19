//! The phonetic guide (furigana) of a cell, as the screen and the printer both draw it.
//!
//! The numbers come from the one real Excel file with `ph="1"` that was at hand
//! (jsite.mhlw.go.jp 001758327): a cell in 10pt, `phoneticPr fontId` of a 6pt font, and a row of
//! `ht="22.15" customHeight` against a default row of 12. So the guide is 0.6 of the text, and
//! the row is taller by about the text size (6pt x 1.69 = 10.15pt).

use crate::{Pos, Sheet, Value};
use std::borrow::Cow;

/// The size of the guide, as a part of the size of the text
pub const GUIDE_SCALE: f32 = 0.6;
/// How much taller a row is with the guide, as a part of the size of the text
pub const GUIDE_ROW_EXTRA: f32 = 1.0;

/// Where the guide stands over the text (`phoneticPr alignment`, ECMA-376 18.4.3)
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum GuideAlign {
    /// `noControl` (Excel's "General"): the guide is drawn from the left edge of the text
    NoControl,
    /// `left`, the default of the attribute
    #[default]
    Left,
    Center,
    /// The characters are spread over the width of the text
    Distributed,
}

impl GuideAlign {
    /// The value of the `alignment` attribute (ST_PhoneticAlignment)
    pub fn xml(self) -> &'static str {
        match self {
            GuideAlign::NoControl => "noControl",
            GuideAlign::Left => "left",
            GuideAlign::Center => "center",
            GuideAlign::Distributed => "distributed",
        }
    }

    pub fn from_xml(v: &str) -> Option<Self> {
        Some(match v {
            "noControl" => GuideAlign::NoControl,
            "left" => GuideAlign::Left,
            "center" => GuideAlign::Center,
            "distributed" => GuideAlign::Distributed,
            _ => return None,
        })
    }
}

/// The kind of characters the guide is shown in (`phoneticPr type`, ECMA-376 18.4.3)
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PhoneticType {
    Hiragana,
    /// `fullwidthKatakana`, the default of the attribute
    #[default]
    FullKatakana,
    HalfKatakana,
    /// `noConversion`: the reading is shown as it is kept
    NoConversion,
}

impl PhoneticType {
    /// The value of the `type` attribute (ST_PhoneticType)
    pub fn xml(self) -> &'static str {
        match self {
            PhoneticType::Hiragana => "Hiragana",
            PhoneticType::FullKatakana => "fullwidthKatakana",
            PhoneticType::HalfKatakana => "halfwidthKatakana",
            PhoneticType::NoConversion => "noConversion",
        }
    }

    pub fn from_xml(v: &str) -> Option<Self> {
        Some(match v {
            "Hiragana" => PhoneticType::Hiragana,
            "fullwidthKatakana" => PhoneticType::FullKatakana,
            "halfwidthKatakana" => PhoneticType::HalfKatakana,
            "noConversion" => PhoneticType::NoConversion,
            _ => return None,
        })
    }
}

/// The font of a guide: what the `font` that `phoneticPr fontId` points at says. A part that is
/// `None` follows the text of the cell.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GuideFont {
    pub name: Option<String>,
    /// Size in points
    pub size_pt: Option<f32>,
    pub bold: bool,
    pub italic: bool,
    /// `RRGGBB`
    pub color: Option<String>,
}

/// The phonetic settings of a cell (Excel's Phonetic Settings dialog; `phoneticPr` of the string)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PhoneticLook {
    pub kind: PhoneticType,
    pub align: GuideAlign,
    pub font: Option<GuideFont>,
    /// The `fontId` the file had, for the writer to point at again when the font is unchanged
    pub font_id: Option<u32>,
}

/// The settings the sheet's own `phoneticPr` gives to a cell that has none of its own
pub fn sheet_default(sh: &Sheet) -> PhoneticLook {
    let pr = sh.phonetic_pr.as_deref().unwrap_or("");
    let get = |k: &str| {
        let pat = format!("{k}=\"");
        let a = pr.find(&pat)? + pat.len();
        let z = pr[a..].find('"')?;
        Some(&pr[a..a + z])
    };
    PhoneticLook {
        kind: get("type").and_then(PhoneticType::from_xml).unwrap_or_default(),
        align: get("alignment").and_then(GuideAlign::from_xml).unwrap_or_default(),
        font: None,
        font_id: None,
    }
}

/// The settings that apply to the cell at `p`: its own, or else the sheet's
pub fn look_of(sh: &Sheet, p: Pos) -> PhoneticLook {
    sh.phonetic_look.get(&p).cloned().unwrap_or_else(|| sheet_default(sh))
}

/// The guide of a cell that shows one
pub struct Guide<'a> {
    /// The reading as it is drawn (converted to the type of the settings)
    pub text: String,
    /// `NoControl` is drawn as `Left`
    pub align: GuideAlign,
    pub font: Option<&'a GuideFont>,
}

impl Guide<'_> {
    /// The characters of the guide as it is spread: a half-width voiced mark stays with the
    /// character before it (ﾀﾞ is one)
    pub fn clusters(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        let mut start = 0;
        for (i, c) in self.text.char_indices() {
            if i > 0 && !matches!(c, 'ﾞ' | 'ﾟ') {
                out.push(&self.text[start..i]);
                start = i;
            }
        }
        if start < self.text.len() {
            out.push(&self.text[start..]);
        }
        out
    }

    /// The size of the guide (points) over a text of `text_pt`
    pub fn size_pt(&self, text_pt: f32) -> f32 {
        self.font.and_then(|f| f.size_pt).unwrap_or(text_pt * GUIDE_SCALE)
    }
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
    let (kind, align) = match sh.phonetic_look.get(&p) {
        Some(l) => (l.kind, l.align),
        None => {
            let d = sheet_default(sh);
            (d.kind, d.align)
        }
    };
    let align = if align == GuideAlign::NoControl { GuideAlign::Left } else { align };
    Some(Guide {
        text: convert_reading(reading, kind).into_owned(),
        align,
        font: sh.phonetic_look.get(&p).and_then(|l| l.font.as_ref()),
    })
}

/// The height of a row (points) that holds a cell of `size_pt` with its guide, for a row that
/// would be `base_pt` high without it
pub fn row_height_with_guide(base_pt: f32, size_pt: f32) -> f32 {
    base_pt + size_pt * GUIDE_ROW_EXTRA
}

/// Half-width katakana (U+FF61..U+FF9F) with the full-width character of each. The voiced and
/// semi-voiced marks are handled by [`to_full_kata`] and [`to_half_kata`].
const HALF: &str = "｡。｢「｣」､、･・ｦヲｧァｨィｩゥｪェｫォｬャｭュｮョｯッｰーｱアｲイｳウｴエｵオ\
ｶカｷキｸクｹケｺコｻサｼシｽスｾセｿソﾀタﾁチﾂツﾃテﾄトﾅナﾆニﾇヌﾈネﾉノ\
ﾊハﾋヒﾌフﾍヘﾎホﾏマﾐミﾑムﾒメﾓモﾔヤﾕユﾖヨﾗラﾘリﾙルﾚレﾛロﾜワﾝン";

fn half_pairs() -> impl Iterator<Item = (char, char)> {
    let cs: Vec<char> = HALF.chars().filter(|c| *c != '\n').collect();
    (0..cs.len() / 2).map(move |i| (cs[2 * i], cs[2 * i + 1])).collect::<Vec<_>>().into_iter()
}

const PLAIN: &str = "カキクケコサシスセソタチツテトハヒフヘホウ";
const VOICED: &str = "ガギグゲゴザジズゼゾダヂヅデドバビブベボヴ";
const SEMI_PLAIN: &str = "ハヒフヘホ";
const SEMI: &str = "パピプペポ";

/// The character of the same row in another list of the same length
fn swap(c: char, from: &str, to: &str) -> Option<char> {
    let i = from.chars().position(|x| x == c)?;
    to.chars().nth(i)
}

fn voiced(c: char) -> Option<char> {
    swap(c, PLAIN, VOICED)
}

fn semi_voiced(c: char) -> Option<char> {
    swap(c, SEMI_PLAIN, SEMI)
}

/// Half-width katakana and hiragana to full-width katakana (the form the reading is kept in)
pub fn to_full_kata(s: &str) -> String {
    let pairs: Vec<(char, char)> = half_pairs().collect();
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if let Some(&(_, full)) = pairs.iter().find(|(h, _)| *h == c) {
            match it.peek() {
                Some('ﾞ') if voiced(full).is_some() => {
                    out.push(voiced(full).unwrap_or(full));
                    it.next();
                }
                Some('ﾟ') if semi_voiced(full).is_some() => {
                    out.push(semi_voiced(full).unwrap_or(full));
                    it.next();
                }
                _ => out.push(full),
            }
        } else {
            out.push(hira_to_kata_char(c));
        }
    }
    out
}

fn hira_to_kata_char(c: char) -> char {
    match c {
        'ぁ'..='ゖ' | 'ゝ' | 'ゞ' => char::from_u32(c as u32 + 0x60).unwrap_or(c),
        _ => c,
    }
}

/// Full-width katakana (and hiragana) to hiragana
pub fn to_hira(s: &str) -> String {
    to_full_kata(s)
        .chars()
        .map(|c| match c {
            'ァ'..='ヶ' | 'ヽ' | 'ヾ' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
            _ => c,
        })
        .collect()
}

/// Full-width katakana (and hiragana) to half-width katakana; a voiced character becomes the
/// base character and the mark
pub fn to_half_kata(s: &str) -> String {
    let pairs: Vec<(char, char)> = half_pairs().collect();
    let mut out = String::with_capacity(s.len() * 2);
    for c in to_full_kata(s).chars() {
        if let Some(&(h, _)) = pairs.iter().find(|(_, f)| *f == c) {
            out.push(h);
            continue;
        }
        // A voiced or semi-voiced character: the base one, then the mark
        let split = swap(c, VOICED, PLAIN)
            .map(|b| (b, 'ﾞ'))
            .or_else(|| swap(c, SEMI, SEMI_PLAIN).map(|b| (b, 'ﾟ')));
        match split.and_then(|(b, m)| pairs.iter().find(|(_, f)| *f == b).map(|(h, _)| (*h, m))) {
            Some((h, m)) => {
                out.push(h);
                out.push(m);
            }
            None => out.push(c),
        }
    }
    out
}

/// The reading as the settings show it
pub fn convert_reading(reading: &str, kind: PhoneticType) -> Cow<'_, str> {
    match kind {
        PhoneticType::NoConversion => Cow::Borrowed(reading),
        PhoneticType::FullKatakana => Cow::Owned(to_full_kata(reading)),
        PhoneticType::Hiragana => Cow::Owned(to_hira(reading)),
        PhoneticType::HalfKatakana => Cow::Owned(to_half_kata(reading)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reading_is_shown_in_the_chosen_kind_of_characters() {
        assert_eq!(convert_reading("サイトウ", PhoneticType::Hiragana), "さいとう");
        assert_eq!(convert_reading("サイトウ", PhoneticType::FullKatakana), "サイトウ");
        assert_eq!(convert_reading("サイトウ", PhoneticType::HalfKatakana), "ｻｲﾄｳ");
        assert_eq!(convert_reading("さいとう", PhoneticType::FullKatakana), "サイトウ");
        assert_eq!(convert_reading("ｻｲﾄｳ", PhoneticType::Hiragana), "さいとう");
    }

    #[test]
    fn voiced_and_small_characters_convert_both_ways() {
        let full = "ガギグゲゴザジズゼゾダヂヅデドバビブベボパピプペポヴッャュョー、。「」・ヲン";
        let half = to_half_kata(full);
        assert_eq!(half, "ｶﾞｷﾞｸﾞｹﾞｺﾞｻﾞｼﾞｽﾞｾﾞｿﾞﾀﾞﾁﾞﾂﾞﾃﾞﾄﾞﾊﾞﾋﾞﾌﾞﾍﾞﾎﾞﾊﾟﾋﾟﾌﾟﾍﾟﾎﾟｳﾞｯｬｭｮｰ､｡｢｣･ｦﾝ");
        assert_eq!(to_full_kata(&half), full);
        assert_eq!(to_hira("ガッコウ"), "がっこう");
    }

    #[test]
    fn a_voiced_mark_stays_with_its_character_when_the_guide_is_spread() {
        let g = Guide { text: "ｶﾞｷﾞ ﾊﾟ".into(), align: GuideAlign::Distributed, font: None };
        assert_eq!(g.clusters(), vec!["ｶﾞ", "ｷﾞ", " ", "ﾊﾟ"]);
        let g = Guide { text: "サイトウ".into(), align: GuideAlign::Distributed, font: None };
        assert_eq!(g.clusters().len(), 4);
    }

    #[test]
    fn text_that_is_not_kana_stays() {
        assert_eq!(convert_reading("No.サイトウ", PhoneticType::HalfKatakana), "No.ｻｲﾄｳ");
        assert_eq!(convert_reading("ABC", PhoneticType::Hiragana), "ABC");
    }
}
