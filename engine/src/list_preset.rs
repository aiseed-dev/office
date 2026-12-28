//! The list presets of Euro-Office's bullet, numbering and multilevel galleries
//! (`DE.Views.Toolbar`: `_markersArr`, `_numbersArr`, `_multilevelArr` and `multilevel-lists.json`).
//!
//! A preset is one `w:abstractNum` (ECMA-376 17.9.1): a level has `w:numFmt` (17.9.17,
//! ST_NumberFormat 17.18.59), `w:lvlText` (17.9.11), `w:lvlJc` (17.9.7), `w:suff` (17.9.28),
//! `w:pPr/w:ind` (17.9.23) and, for a bullet of a symbol face, `w:rPr/w:rFonts` (17.3.2.26).
//!
//! The bullets and the numbers are one level: a paragraph keeps the mark in `list_text`,
//! `list_fmt` and `list_font`, as the paragraphs of a file do. The multilevel presets give each
//! level its own mark, so a paragraph names the preset in `list_id` instead
//! ([`preset_list_id`]); no file has a `w:numId` as large as those.

use crate::{ListNumFmt, ListKind, Paragraph};

/// What stands between the mark and the text (`w:suff`, 17.9.28)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Suff {
    Tab,
    Space,
    Nothing,
}

/// One level of a preset
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PresetLevel {
    pub fmt: ListNumFmt,
    /// `w:numFmt w:val="none"`: the level shows no mark
    pub none: bool,
    /// The mark as the screen draws it; `%1` to `%9` are the numbers of the levels
    pub text: &'static str,
    /// The mark as `w:lvlText` holds it: a bullet of a symbol face is a private-use code
    /// (U+F000 and the code of the face)
    pub file_text: &'static str,
    /// `w:rFonts` of the mark
    pub font: Option<&'static str>,
    /// `w:ind w:left` and `w:hanging`, in twips
    pub left: i32,
    pub hang: i32,
    /// `w:lvlJc w:val="right"`
    pub right: bool,
    pub suff: Suff,
}

/// Which gallery a preset belongs to
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetKind {
    Bullet,
    Number,
    Multi,
    /// The numbered list of a pasted text, which is in no gallery: every level counts 1, 2, 3 on
    /// its own, as a page of the Web and Markdown show them
    Pasted,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ListPreset {
    /// 1 and up; 0 is "none". Bullets 1 to 8, numbers 9 to 15, multilevel 16 to 22, pasted 40
    pub id: u8,
    pub kind: PresetKind,
    /// The levels are tied to the heading styles (Euro-Office's `Headings`)
    pub headings: bool,
    /// One level for a bullet and a number, nine for a multilevel preset
    pub levels: Vec<PresetLevel>,
}

type L = PresetLevel;
type F = ListNumFmt;
type S = Suff;

const fn one(fmt: F, text: &'static str, file_text: &'static str, font: Option<&'static str>, right: bool) -> L {
    L { fmt, none: false, text, file_text, font, left: 360, hang: 360, right, suff: S::Tab }
}

/// The bullets of Euro-Office's library, in its order: `(mark, mark in the file, face)`.
/// Euro-Office draws "Symbol" 0xB7 as a round dot, "Wingdings" 0xA7, 0x76, 0xD8 and 0xFC as a
/// small square, four diamonds, an arrow head and a check mark (the arrow head is held as U+25B6,
/// which the common fonts have; Euro-Office's tile shows U+27A2), and "Symbol" 0xA8 as a diamond
const BULLETS: [(&str, &str, Option<&str>); 8] = [
    ("\u{2022}", "\u{f0b7}", Some("Symbol")),
    ("o", "o", Some("Courier New")),
    ("\u{25aa}", "\u{f0a7}", Some("Wingdings")),
    ("\u{2756}", "\u{f076}", Some("Wingdings")),
    ("\u{25b6}", "\u{f0d8}", Some("Wingdings")),
    ("\u{2713}", "\u{f0fc}", Some("Wingdings")),
    ("\u{2666}", "\u{f0a8}", Some("Symbol")),
    ("\u{2013}", "\u{2013}", Some("Arial")),
];

/// The numbers of Euro-Office's library, in its order
const NUMBERS: [(F, &str, bool); 7] = [
    (F::UpperLetter, "%1.", false),
    (F::LowerLetter, "%1)", false),
    (F::LowerLetter, "%1.", false),
    (F::Decimal, "%1.", true),
    (F::Decimal, "%1)", true),
    (F::UpperRoman, "%1.", true),
    (F::LowerRoman, "%1.", true),
];

/// `(bullet, headings, levels)` of the multilevel presets: the six of Euro-Office's code and
/// the two of its `multilevel-lists.json` for English (Japanese uses the English ones)
const MULTI: &[(bool, bool, &[L])] = &[
    (false, false, &[
        L { fmt: F::Decimal, none: false, text: "%1)", file_text: "%1)", font: None, left: 360, hang: 360, right: false, suff: S::Tab },
        L { fmt: F::LowerLetter, none: false, text: "%2)", file_text: "%2)", font: None, left: 720, hang: 360, right: false, suff: S::Tab },
        L { fmt: F::LowerRoman, none: false, text: "%3)", file_text: "%3)", font: None, left: 1080, hang: 360, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "%4)", file_text: "%4)", font: None, left: 1440, hang: 360, right: false, suff: S::Tab },
        L { fmt: F::LowerLetter, none: false, text: "%5)", file_text: "%5)", font: None, left: 1800, hang: 360, right: false, suff: S::Tab },
        L { fmt: F::LowerRoman, none: false, text: "%6)", file_text: "%6)", font: None, left: 2160, hang: 360, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "%7)", file_text: "%7)", font: None, left: 2520, hang: 360, right: false, suff: S::Tab },
        L { fmt: F::LowerLetter, none: false, text: "%8)", file_text: "%8)", font: None, left: 2880, hang: 360, right: false, suff: S::Tab },
        L { fmt: F::LowerRoman, none: false, text: "%9)", file_text: "%9)", font: None, left: 3240, hang: 360, right: false, suff: S::Tab },
    ]),
    (false, false, &[
        L { fmt: F::Decimal, none: false, text: "%1.", file_text: "%1.", font: None, left: 360, hang: 360, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "%1.%2.", file_text: "%1.%2.", font: None, left: 792, hang: 432, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "%1.%2.%3.", file_text: "%1.%2.%3.", font: None, left: 1224, hang: 504, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "%1.%2.%3.%4.", file_text: "%1.%2.%3.%4.", font: None, left: 1728, hang: 648, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "%1.%2.%3.%4.%5.", file_text: "%1.%2.%3.%4.%5.", font: None, left: 2232, hang: 792, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "%1.%2.%3.%4.%5.%6.", file_text: "%1.%2.%3.%4.%5.%6.", font: None, left: 2736, hang: 936, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "%1.%2.%3.%4.%5.%6.%7.", file_text: "%1.%2.%3.%4.%5.%6.%7.", font: None, left: 3240, hang: 1080, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "%1.%2.%3.%4.%5.%6.%7.%8.", file_text: "%1.%2.%3.%4.%5.%6.%7.%8.", font: None, left: 3744, hang: 1224, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "%1.%2.%3.%4.%5.%6.%7.%8.%9.", file_text: "%1.%2.%3.%4.%5.%6.%7.%8.%9.", font: None, left: 4320, hang: 1440, right: false, suff: S::Tab },
    ]),
    (true, false, &[
        L { fmt: F::Decimal, none: false, text: "❖", file_text: "\u{f076}", font: Some("Wingdings"), left: 360, hang: 360, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "\u{25b6}", file_text: "\u{f0d8}", font: Some("Wingdings"), left: 720, hang: 360, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "▪", file_text: "\u{f0a7}", font: Some("Wingdings"), left: 1080, hang: 360, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "•", file_text: "\u{f0b7}", font: Some("Symbol"), left: 1440, hang: 360, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "♦", file_text: "\u{f0a8}", font: Some("Symbol"), left: 1800, hang: 360, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "\u{25b6}", file_text: "\u{f0d8}", font: Some("Wingdings"), left: 2160, hang: 360, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "▪", file_text: "\u{f0a7}", font: Some("Wingdings"), left: 2520, hang: 360, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "•", file_text: "\u{f0b7}", font: Some("Symbol"), left: 2880, hang: 360, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "♦", file_text: "\u{f0a8}", font: Some("Symbol"), left: 3240, hang: 360, right: false, suff: S::Tab },
    ]),
    (false, true, &[
        L { fmt: F::UpperRoman, none: false, text: "%1.", file_text: "%1.", font: None, left: 0, hang: 0, right: false, suff: S::Tab },
        L { fmt: F::UpperLetter, none: false, text: "%2.", file_text: "%2.", font: None, left: 720, hang: 0, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "%3.", file_text: "%3.", font: None, left: 1440, hang: 0, right: false, suff: S::Tab },
        L { fmt: F::LowerLetter, none: false, text: "%4)", file_text: "%4)", font: None, left: 2160, hang: 0, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "(%5)", file_text: "(%5)", font: None, left: 2880, hang: 0, right: false, suff: S::Tab },
        L { fmt: F::LowerLetter, none: false, text: "(%6)", file_text: "(%6)", font: None, left: 3600, hang: 0, right: false, suff: S::Tab },
        L { fmt: F::LowerRoman, none: false, text: "(%7)", file_text: "(%7)", font: None, left: 4320, hang: 0, right: false, suff: S::Tab },
        L { fmt: F::LowerLetter, none: false, text: "(%8)", file_text: "(%8)", font: None, left: 5040, hang: 0, right: false, suff: S::Tab },
        L { fmt: F::LowerRoman, none: false, text: "(%9)", file_text: "(%9)", font: None, left: 5760, hang: 0, right: false, suff: S::Tab },
    ]),
    (false, true, &[
        L { fmt: F::Decimal, none: false, text: "%1.", file_text: "%1.", font: None, left: 432, hang: 432, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "%1.%2.", file_text: "%1.%2.", font: None, left: 576, hang: 576, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "%1.%2.%3.", file_text: "%1.%2.%3.", font: None, left: 720, hang: 720, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "%1.%2.%3.%4.", file_text: "%1.%2.%3.%4.", font: None, left: 864, hang: 864, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "%1.%2.%3.%4.%5.", file_text: "%1.%2.%3.%4.%5.", font: None, left: 1008, hang: 1008, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "%1.%2.%3.%4.%5.%6.", file_text: "%1.%2.%3.%4.%5.%6.", font: None, left: 1152, hang: 1152, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "%1.%2.%3.%4.%5.%6.%7.", file_text: "%1.%2.%3.%4.%5.%6.%7.", font: None, left: 1296, hang: 1296, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "%1.%2.%3.%4.%5.%6.%7.%8.", file_text: "%1.%2.%3.%4.%5.%6.%7.%8.", font: None, left: 1440, hang: 1440, right: false, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "%1.%2.%3.%4.%5.%6.%7.%8.%9.", file_text: "%1.%2.%3.%4.%5.%6.%7.%8.%9.", font: None, left: 1584, hang: 1584, right: false, suff: S::Tab },
    ]),
    (false, true, &[
        L { fmt: F::UpperRoman, none: false, text: "Article %1.", file_text: "Article %1.", font: None, left: 0, hang: 0, right: false, suff: S::Tab },
        L { fmt: F::DecimalZero, none: false, text: "Section %1.%2", file_text: "Section %1.%2", font: None, left: 0, hang: 0, right: false, suff: S::Tab },
        L { fmt: F::LowerLetter, none: false, text: "(%3)", file_text: "(%3)", font: None, left: 720, hang: 432, right: false, suff: S::Tab },
        L { fmt: F::LowerRoman, none: false, text: "(%4)", file_text: "(%4)", font: None, left: 864, hang: 144, right: true, suff: S::Tab },
        L { fmt: F::Decimal, none: false, text: "%5)", file_text: "%5)", font: None, left: 1008, hang: 432, right: false, suff: S::Tab },
        L { fmt: F::LowerLetter, none: false, text: "%6)", file_text: "%6)", font: None, left: 1152, hang: 432, right: false, suff: S::Tab },
        L { fmt: F::LowerRoman, none: false, text: "%7)", file_text: "%7)", font: None, left: 1296, hang: 288, right: true, suff: S::Tab },
        L { fmt: F::LowerLetter, none: false, text: "%8.", file_text: "%8.", font: None, left: 1440, hang: 432, right: false, suff: S::Tab },
        L { fmt: F::LowerRoman, none: false, text: "%9.", file_text: "%9.", font: None, left: 1584, hang: 144, right: true, suff: S::Tab },
    ]),
    (false, true, &[
        L { fmt: F::Decimal, none: false, text: "Chapter %1", file_text: "Chapter %1", font: None, left: 0, hang: 0, right: false, suff: S::Space },
        L { fmt: F::Decimal, none: true, text: "", file_text: "", font: None, left: 0, hang: 0, right: false, suff: S::Nothing },
        L { fmt: F::Decimal, none: true, text: "", file_text: "", font: None, left: 0, hang: 0, right: false, suff: S::Nothing },
        L { fmt: F::Decimal, none: true, text: "", file_text: "", font: None, left: 0, hang: 0, right: false, suff: S::Nothing },
        L { fmt: F::Decimal, none: true, text: "", file_text: "", font: None, left: 0, hang: 0, right: false, suff: S::Nothing },
        L { fmt: F::Decimal, none: true, text: "", file_text: "", font: None, left: 0, hang: 0, right: false, suff: S::Nothing },
        L { fmt: F::Decimal, none: true, text: "", file_text: "", font: None, left: 0, hang: 0, right: false, suff: S::Nothing },
        L { fmt: F::Decimal, none: true, text: "", file_text: "", font: None, left: 0, hang: 0, right: false, suff: S::Nothing },
        L { fmt: F::Decimal, none: true, text: "", file_text: "", font: None, left: 0, hang: 0, right: false, suff: S::Nothing },
    ]),
];

/// All presets, bullets first
pub fn presets() -> &'static [ListPreset] {
    static ALL: std::sync::OnceLock<Vec<ListPreset>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        let mut v = Vec::new();
        for (i, (t, f, font)) in BULLETS.iter().enumerate() {
            v.push(ListPreset { id: 1 + i as u8, kind: PresetKind::Bullet, headings: false, levels: vec![one(F::Decimal, t, f, *font, false)] });
        }
        for (i, (fmt, t, right)) in NUMBERS.iter().enumerate() {
            v.push(ListPreset { id: 9 + i as u8, kind: PresetKind::Number, headings: false, levels: vec![one(*fmt, t, t, None, *right)] });
        }
        for (i, (_, headings, lv)) in MULTI.iter().enumerate() {
            v.push(ListPreset { id: 16 + i as u8, kind: PresetKind::Multi, headings: *headings, levels: lv.to_vec() });
        }
        const MARKS: [&str; 9] = ["%1.", "%2.", "%3.", "%4.", "%5.", "%6.", "%7.", "%8.", "%9."];
        let levels = MARKS.iter().enumerate().map(|(i, t)| L { left: 420 * (i as i32 + 1), hang: 420, ..one(F::Decimal, t, t, None, false) });
        v.push(ListPreset { id: PASTED_NUMBERS, kind: PresetKind::Pasted, headings: false, levels: levels.collect() });
        v
    })
}

/// The preset of [`PresetKind::Pasted`]
pub const PASTED_NUMBERS: u8 = 40;

pub fn preset(id: u8) -> Option<&'static ListPreset> {
    presets().iter().find(|p| p.id == id)
}

pub fn presets_of(kind: PresetKind) -> impl Iterator<Item = &'static ListPreset> {
    presets().iter().filter(move |p| p.kind == kind)
}

/// `list_id` values from here up to [`PRESET_ID_BASE`] name a list made here, not one of the file
/// (`w:num`): numbering started again, a list pasted from another document. A saved docx gets a
/// definition of its own for each
pub const OWN_LIST_BASE: u32 = 0x2000_0000;

/// A `list_id` that no list of any open document has
pub fn new_list_id() -> u32 {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    OWN_LIST_BASE + NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % (PRESET_ID_BASE - OWN_LIST_BASE)
}

pub fn is_own_list_id(list_id: u32) -> bool {
    (OWN_LIST_BASE..PRESET_ID_BASE).contains(&list_id)
}

/// `w:numId` values from here on name a multilevel preset: `BASE + instance * 64 + id`. Each
/// time a preset is applied to a new run of paragraphs it gets a new instance, so the numbers
/// start again at 1 (the lists of a file are numbered by their `w:num`, 17.9.15)
pub const PRESET_ID_BASE: u32 = 0x4000_0000;

pub fn preset_list_id(id: u8, instance: u32) -> u32 {
    PRESET_ID_BASE + instance * 64 + id as u32
}

/// The preset and the instance a `list_id` names
pub fn preset_of_list_id(list_id: u32) -> Option<(&'static ListPreset, u32)> {
    let rest = list_id.checked_sub(PRESET_ID_BASE)?;
    preset((rest % 64) as u8).map(|p| (p, rest / 64))
}

impl PresetLevel {
    /// The face the screen draws the mark in: the faces of the symbol fonts are left out, since
    /// the mark is held as the character it looks like (the file's private-use code belongs to
    /// the face, which the screen does not have)
    pub fn screen_font(&self) -> Option<&'static str> {
        self.font.filter(|f| !matches!(*f, "Symbol" | "Wingdings"))
    }
}

impl ListPreset {
    /// The level a paragraph at `level` (0 to 8) shows; a one-level preset repeats its level
    pub fn level(&self, level: usize) -> PresetLevel {
        let mut l = self.levels[level.min(self.levels.len() - 1)];
        if self.levels.len() == 1 {
            // The mark of the deeper levels counts that level (`%1` becomes `%2` and so on)
            l.left = 360 * (level as i32 + 1);
        }
        l
    }

    /// The mark of a paragraph at `level` when the levels count as `counters` (the number each
    /// level has now, 0 for a level not used yet, which shows as its first). `None` when the
    /// level shows no mark
    pub fn mark(&self, counters: &[usize], level: usize) -> Option<String> {
        let def = self.level(level);
        if def.none || def.text.is_empty() {
            return None;
        }
        let mut out = String::new();
        let mut it = def.text.chars().peekable();
        while let Some(c) = it.next() {
            match (c, it.peek().copied()) {
                ('%', Some(d)) if d.is_ascii_digit() && d != '0' => {
                    it.next();
                    let k = d as usize - '1' as usize;
                    let n = counters.get(k).copied().unwrap_or(0).max(1);
                    out.push_str(&self.level(k).fmt.text_of(n));
                }
                _ => out.push(c),
            }
        }
        Some(out)
    }
}

impl Paragraph {
    /// The multilevel preset this paragraph is a list item of, and its level
    pub fn list_preset(&self) -> Option<(&'static ListPreset, usize)> {
        if self.list == ListKind::None {
            return None;
        }
        let (p, _) = preset_of_list_id(self.list_id?)?;
        Some((p, (self.indent as usize).min(8)))
    }

    /// The paragraph as the layout draws it when it belongs to a multilevel preset: the mark's
    /// face and the indent of its level (unless the paragraph states its own indent)
    pub fn list_preset_view(&self) -> Option<Paragraph> {
        let (p, level) = self.list_preset()?;
        let def = p.level(level);
        let mut v = self.clone();
        v.list_font = def.screen_font().map(str::to_string);
        v.list_no_tab = def.suff != S::Tab;
        v.list_jc = if def.right { 1.0 } else { 0.0 };
        // A level with no hanging indent sends the text on to the next tab stop of the page; the
        // screen leaves a gap of that order after the mark
        if def.hang == 0 && def.suff == S::Tab {
            v.list_gap_pt = 6.0;
        }
        if self.ind_open(0) {
            v.left_twips = def.left;
        }
        if self.ind_open(2) {
            v.first_line_twips = -def.hang;
        }
        Some(v)
    }

    /// Which preset's mark this paragraph shows, for marking the tile of the open gallery
    pub fn list_preset_id(&self) -> Option<u8> {
        if let Some((p, _)) = self.list_id.and_then(preset_of_list_id) {
            return (self.list != ListKind::None).then_some(p.id);
        }
        match self.list {
            ListKind::None => None,
            ListKind::Bullet => {
                // A bullet of Symbol 0xB7 is also written as the middle dot of Latin-1
                let t = self.list_text.as_deref().map(|t| if t == "\u{b7}" { "\u{2022}" } else { t })?;
                presets_of(PresetKind::Bullet).find(|p| p.levels[0].text == t).map(|p| p.id)
            }
            ListKind::Number => {
                let fmt = self.list_fmt.unwrap_or_default();
                let t = self.list_text.as_deref().filter(|t| !t.is_empty()).unwrap_or("%1.");
                presets_of(PresetKind::Number).find(|p| p.levels[0].fmt == fmt && p.levels[0].text == t).map(|p| p.id)
            }
        }
    }
}

/// Whether the face draws signs at the codes of letters
pub fn symbol_face(face: &str) -> bool {
    let face = face.to_ascii_lowercase();
    face == "symbol" || face.contains("dings") || face == "monotype sorts"
}

/// **The bullets of a symbol face as the characters they look like.** A bullet is a private-use code
/// (U+F000 and the code of the face) with its face, and the mark is set in the face of the text.
///
/// The characters are ones that Japanese faces have. A code that is not in the table is a
/// character of the face when that has the letters of Latin (Courier New); the pictures of the
/// other symbol faces become a round dot, not the letter of the same code
pub fn symbol_marks(text: &str, face: &str) -> String {
    let own = |c: char| ('\u{f000}'..='\u{f0ff}').contains(&c);
    if !text.chars().any(own) {
        return text.to_string();
    }
    let pictures = symbol_face(face) && !face.eq_ignore_ascii_case("symbol");
    let face = face.to_ascii_lowercase();
    text.chars()
        .map(|c| {
            if !own(c) {
                return c;
            }
            let code = (c as u32 - 0xf000) as u8;
            match (face.as_str(), code) {
                ("symbol", 0xb7) => '•',
                ("symbol", 0xa7) => '▪',
                ("symbol", 0xa8) => '♦',
                ("symbol", 0xae) => '→',
                ("symbol", 0xde) => '⇒',
                ("wingdings", 0x46) => '☞',
                ("wingdings", 0x6c) => '●',
                ("wingdings", 0x6d | 0xa1) => '○',
                ("wingdings", 0x6e) => '■',
                ("wingdings", 0x6f..=0x72 | 0xa8) => '□',
                ("wingdings", 0x73..=0x75 | 0x77) => '◆',
                ("wingdings", 0x76) => '❖',
                ("wingdings", 0x78 | 0xfd) => '☒',
                ("wingdings", 0x81..=0x8a) => char::from_u32(0x2460 + (code - 0x81) as u32).unwrap_or('•'),
                ("wingdings", 0x8c..=0x95) => char::from_u32(0x2776 + (code - 0x8c) as u32).unwrap_or('•'),
                ("wingdings", 0xa7) => '▪',
                ("wingdings", 0xab) => '★',
                // (an arrow head in the face; the faces of Japanese have no U+27A2)
                ("wingdings", 0xd8) => '▶',
                ("wingdings", 0xe0 | 0xe8) => '→',
                ("wingdings", 0xf0) => '⇒',
                ("wingdings", 0xfb) => '×',
                ("wingdings", 0xfc) => '✓',
                ("wingdings", 0xfe) => '☑',
                _ if code.is_ascii_graphic() && !pictures => code as char,
                _ => '•',
            }
        })
        .collect()
}
