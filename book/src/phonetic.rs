//! The phonetic guide (furigana) of a cell, as the screen and the printer both draw it.
//!
//! The numbers come from the one real Excel file with `ph="1"` that was at hand
//! (jsite.mhlw.go.jp 001758327): a cell in 10pt, `phoneticPr fontId` of a 6pt font, and a row of
//! `ht="22.15" customHeight` against a default row of 12. So the guide is 0.6 of the text, and
//! the row is taller by about the text size (6pt x 1.69 = 10.15pt).
//!
//! ECMA-376 18.3.1.73 says only that `ht` is the height of the row in points and that
//! `customHeight` means it was set by hand; it gives no amount for a guide. A row without
//! `customHeight` therefore follows the guide: it is the height of the text plus one line of
//! the guide's font ([`GUIDE_LINE`]). That number comes from the one file above and has not been
//! compared with Excel for other sizes.

use crate::{Pos, Sheet, Value};
use std::borrow::Cow;

/// The size of the guide, as a part of the size of the text
pub const GUIDE_SCALE: f32 = 0.6;
/// How much taller a row is with the guide, as a part of the size of the guide's font
/// (10.15pt for a guide of 6pt in the file above)
pub const GUIDE_LINE: f32 = 1.69;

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

/// The height of a row (points) that holds a cell of `size_pt` with its guide at the default
/// size, for a row that would be `base_pt` high without it
pub fn row_height_with_guide(base_pt: f32, size_pt: f32) -> f32 {
    base_pt + size_pt * GUIDE_SCALE * GUIDE_LINE
}

/// The size of the text of a cell, as the screen and the printer draw the guide over it
fn text_pt_of(sh: &Sheet, p: Pos) -> f32 {
    sh.get(p).and_then(|c| c.fmt.size_c).map_or(11.0, |c| c as f32 / 100.0)
}

/// The height (points) that the guide of the cell at `p` adds to its row; 0 when it shows none
pub fn guide_extra_pt(sh: &Sheet, p: Pos) -> f32 {
    if sh.covered_by_merge(p) {
        return 0.0;
    }
    guide(sh, p).map_or(0.0, |g| g.size_pt(text_pt_of(sh, p)) * GUIDE_LINE)
}

impl Sheet {
    /// The height (points) that the guides of a row add to it: the tallest of its cells
    pub fn guide_extra_of_row(&self, row: u32) -> f32 {
        self.phonetic_show
            .range(Pos::new(row, 0)..=Pos::new(row, u32::MAX))
            .map(|p| guide_extra_pt(self, *p))
            .fold(0.0, f32::max)
    }

    /// Whether the height of a row follows its content: it has none, or it is the height the
    /// file gave without `customHeight` (or the one this program fitted)
    fn row_follows_content(&self, row: u32) -> bool {
        match self.row_height.get(&row) {
            None => true,
            Some(h) => self.row_height_auto.get(&row) == Some(h),
        }
    }

    /// Runs `change` on the guide of the cell at `p`, and moves the height of its row by what the
    /// guide added before and what it adds after. A row with a height of its own is left as it is.
    pub fn regrow_for_guide<R>(&mut self, p: Pos, change: impl FnOnce(&mut Sheet) -> R) -> R {
        let before = self.guide_extra_of_row(p.row);
        let out = change(self);
        let after = self.guide_extra_of_row(p.row);
        if (after - before).abs() > 0.001 && self.row_follows_content(p.row) {
            let base = self.default_row_height.unwrap_or(crate::DEFAULT_ROW_PT);
            let now = self.row_height.get(&p.row).copied().unwrap_or(base);
            let want = (now - before + after).max(base);
            if (want - base).abs() < 0.01 {
                self.row_height.remove(&p.row);
                self.row_height_auto.remove(&p.row);
            } else {
                self.row_height.insert(p.row, want);
                self.row_height_auto.insert(p.row, want);
            }
        }
        out
    }
}

impl GuideAlign {
    /// The name a macro uses (Excel's `xlPhoneticAlignment…`)
    pub fn name(self) -> &'static str {
        match self {
            GuideAlign::NoControl => "no_control",
            GuideAlign::Left => "left",
            GuideAlign::Center => "center",
            GuideAlign::Distributed => "distributed",
        }
    }

    pub fn from_name(v: &str) -> Option<Self> {
        Some(match v {
            "no_control" | "general" | "noControl" => GuideAlign::NoControl,
            "left" => GuideAlign::Left,
            "center" => GuideAlign::Center,
            "distributed" => GuideAlign::Distributed,
            _ => return None,
        })
    }
}

impl PhoneticType {
    /// The name a macro uses (Excel's `xlHiragana`, `xlKatakana`, `xlKatakanaHalf`, `xlNoConversion`)
    pub fn name(self) -> &'static str {
        match self {
            PhoneticType::Hiragana => "hiragana",
            PhoneticType::FullKatakana => "katakana",
            PhoneticType::HalfKatakana => "katakana_half",
            PhoneticType::NoConversion => "no_conversion",
        }
    }

    pub fn from_name(v: &str) -> Option<Self> {
        Some(match v {
            "hiragana" => PhoneticType::Hiragana,
            "katakana" | "fullwidth_katakana" => PhoneticType::FullKatakana,
            "katakana_half" | "halfwidth_katakana" => PhoneticType::HalfKatakana,
            "no_conversion" => PhoneticType::NoConversion,
            _ => return None,
        })
    }
}

/// What a macro sees of the phonetic guide of a text cell
#[derive(Clone, Debug, PartialEq)]
pub struct PhoneticState {
    /// The reading as it is kept
    pub reading: Option<String>,
    /// Whether the cell shows the guide
    pub visible: bool,
    /// The settings that apply: the cell's own, or else the sheet's
    pub look: PhoneticLook,
}

/// What a macro changes in the phonetic guide of a text cell. A part that is `None` stays.
#[derive(Clone, Debug, Default)]
pub struct PhoneticChange {
    /// The reading; `Some(None)` removes it (and hides the guide)
    pub reading: Option<Option<String>>,
    pub visible: Option<bool>,
    pub kind: Option<PhoneticType>,
    pub align: Option<GuideAlign>,
    /// The font of the guide; `Some(None)` makes it follow the text
    pub font: Option<Option<GuideFont>>,
}

/// Why a cell was left as it is
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhoneticSkip {
    /// The cell holds no text (a number, a formula or nothing)
    NotText,
    /// The guide was asked to show, but the cell has no reading
    NoReading,
}

impl Sheet {
    fn is_plain_text(&self, p: Pos) -> bool {
        self.get(p).is_some_and(|c| c.formula.is_none() && matches!(&c.value, Value::Text(t) if !t.is_empty()))
    }

    /// The phonetic guide of a cell with text (`None` for any other cell)
    pub fn phonetic_state(&self, p: Pos) -> Option<PhoneticState> {
        if !self.is_plain_text(p) {
            return None;
        }
        Some(PhoneticState {
            reading: self.phonetics.get(&p).cloned(),
            visible: guide(self, p).is_some(),
            look: look_of(self, p),
        })
    }

    /// Changes the phonetic guide of a cell with text. The row of the cell follows the guide
    /// ([`Self::regrow_for_guide`]).
    pub fn change_phonetic(&mut self, p: Pos, ch: &PhoneticChange) -> Result<(), PhoneticSkip> {
        if !self.is_plain_text(p) {
            return Err(PhoneticSkip::NotText);
        }
        let has_reading = match &ch.reading {
            Some(r) => r.as_deref().is_some_and(|r| !r.is_empty()),
            None => self.phonetics.get(&p).is_some_and(|r| !r.is_empty()),
        };
        if ch.visible == Some(true) && !has_reading {
            return Err(PhoneticSkip::NoReading);
        }
        self.regrow_for_guide(p, |sh| {
            match &ch.reading {
                Some(Some(r)) if !r.is_empty() => {
                    sh.phonetics.insert(p, r.clone());
                    sh.phonetic_seg.remove(&p);
                }
                Some(_) => {
                    sh.phonetics.remove(&p);
                    sh.phonetic_seg.remove(&p);
                    sh.phonetic_show.remove(&p);
                }
                None => {}
            }
            match ch.visible {
                Some(true) => {
                    sh.phonetic_show.insert(p);
                }
                Some(false) => {
                    sh.phonetic_show.remove(&p);
                }
                None => {}
            }
            if ch.kind.is_some() || ch.align.is_some() || ch.font.is_some() {
                let mut look = look_of(sh, p);
                if let Some(k) = ch.kind {
                    look.kind = k;
                }
                if let Some(a) = ch.align {
                    look.align = a;
                }
                if let Some(f) = &ch.font {
                    look.font = f.clone();
                    look.font_id = None;
                }
                sh.phonetic_look.insert(p, look);
            }
        });
        Ok(())
    }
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

    fn sheet_with_text() -> (Sheet, Pos) {
        let mut sh = Sheet::default();
        let p = Pos::new(0, 0);
        sh.set(p, crate::Cell::input("斎藤"));
        (sh, p)
    }

    #[test]
    fn a_row_without_a_height_of_its_own_follows_the_guide() {
        let (mut sh, p) = sheet_with_text();
        let base = sh.default_row_height.unwrap_or(crate::DEFAULT_ROW_PT);
        let show = PhoneticChange { reading: Some(Some("サイトウ".into())), visible: Some(true), ..Default::default() };
        sh.change_phonetic(p, &show).unwrap();
        // 11pt text: the guide is 6.6pt, a line of it 6.6 x 1.69
        let h = sh.row_height[&p.row];
        assert!((h - (base + 6.6 * GUIDE_LINE)).abs() < 0.01, "{h}");
        // Saved without customHeight
        assert_eq!(sh.row_height_auto.get(&0), Some(&h));
        // A larger guide makes the row taller, and a smaller one lower
        let font = |pt| PhoneticChange { font: Some(Some(GuideFont { size_pt: Some(pt), ..Default::default() })), ..Default::default() };
        sh.change_phonetic(p, &font(20.0)).unwrap();
        assert!((sh.row_height[&0] - (base + 20.0 * GUIDE_LINE)).abs() < 0.01);
        sh.change_phonetic(p, &font(4.0)).unwrap();
        assert!((sh.row_height[&0] - (base + 4.0 * GUIDE_LINE)).abs() < 0.01);
        // Hiding the guide gives the height back, and the row has none of its own again
        sh.change_phonetic(p, &PhoneticChange { visible: Some(false), ..Default::default() }).unwrap();
        assert!(sh.row_height.is_empty() && sh.row_height_auto.is_empty());
    }

    #[test]
    fn a_row_with_a_custom_height_stays() {
        let (mut sh, p) = sheet_with_text();
        sh.row_height.insert(0, 40.0);
        let show = PhoneticChange { reading: Some(Some("サイトウ".into())), visible: Some(true), ..Default::default() };
        sh.change_phonetic(p, &show).unwrap();
        assert_eq!(sh.row_height[&0], 40.0);
        assert!(sh.row_height_auto.is_empty());
    }

    #[test]
    fn showing_needs_a_reading_and_a_text_cell() {
        let (mut sh, p) = sheet_with_text();
        let show = PhoneticChange { visible: Some(true), ..Default::default() };
        assert_eq!(sh.change_phonetic(p, &show), Err(PhoneticSkip::NoReading));
        sh.set(Pos::new(1, 0), crate::Cell::input("42"));
        assert_eq!(sh.change_phonetic(Pos::new(1, 0), &show), Err(PhoneticSkip::NotText));
        assert!(sh.phonetic_state(Pos::new(1, 0)).is_none());
        // Removing the reading hides the guide
        let set = PhoneticChange { reading: Some(Some("サイトウ".into())), visible: Some(true), ..Default::default() };
        sh.change_phonetic(p, &set).unwrap();
        assert!(sh.phonetic_state(p).unwrap().visible);
        sh.change_phonetic(p, &PhoneticChange { reading: Some(None), ..Default::default() }).unwrap();
        let st = sh.phonetic_state(p).unwrap();
        assert!(st.reading.is_none() && !st.visible);
    }

    #[test]
    fn text_that_is_not_kana_stays() {
        assert_eq!(convert_reading("No.サイトウ", PhoneticType::HalfKatakana), "No.ｻｲﾄｳ");
        assert_eq!(convert_reading("ABC", PhoneticType::Hiragana), "ABC");
    }
}
