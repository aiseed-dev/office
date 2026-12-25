//! **How a wrapped cell breaks into lines.** The drawing of a page (`paper`)
//! and the fit of a row to its text ([`crate::row_fit`]) call the same
//! routine, [`line_ranges`], so that the lines a cell is drawn in and the
//! lines its row is made tall for are the same lines.
//!
//! ECMA-376 (18.8.1 `alignment`, `wrapText`) says that the text wraps at the
//! cell's width and gives no rule for where. Excel's behaviour decides:
//!
//! * a break may come before any full-width character, and after a space, a
//!   hyphen, or a full-width character next to a Latin word; a Latin word is
//!   not split when an earlier break exists in the line;
//! * a space that does not fit stays at the end of its line;
//! * a line does not begin with a character of [`NO_START`] (such as "、",
//!   "）", a small kana or "ー"), nor end with one of [`NO_END`] (such as
//!   "（"): the character before it goes down to the next line with it
//!   (oidashi). The sets are the ones measured in Excel
//!   ([`crate::kinsoku::EXCEL_CELL_NO_START`]), not those of documents.

use std::ops::Range;
use std::sync::OnceLock;

use crate::kinsoku::{EXCEL_CELL_NO_END as NO_END, EXCEL_CELL_NO_START as NO_START};

/// The width of a character in em in a font, when the program can measure it
pub type Measure = fn(font: &str, c: char) -> Option<f32>;

static MEASURE: OnceLock<Measure> = OnceLock::new();

/// **Tell the book how wide a character of an installed font is**, so that a
/// row is fitted with the widths the page is drawn with. Set once (`paper`
/// does it); without it the row fit counts with a rough width per character.
pub fn set_measure(m: Measure) {
    let _ = MEASURE.set(m);
}

/// The width of a character in em: the measure when it knows the font, else a
/// rough width (full-width one em, a digit 0.556, a narrow letter 0.3, ...)
pub fn char_em(font: &str, c: char) -> f32 {
    MEASURE.get().and_then(|m| m(font, c)).unwrap_or_else(|| rough_em(c))
}

/// The height of a line of text in a font and size, in points, as the page
/// draws it: (the height of the last line, the step from one line to the next)
pub type LinePitch = fn(font: &str, pt: f32, windows: bool) -> Option<(f32, f32)>;

static PITCH: OnceLock<LinePitch> = OnceLock::new();

/// **Tell the book how tall the lines of an installed font are drawn**, for the
/// fonts Excel's row heights were not measured for (`row_fit.txt`). Set once
pub fn set_line_pitch(m: LinePitch) {
    let _ = PITCH.set(m);
}

/// The line height the page draws a font in, when `paper` told the book
pub fn line_pitch(font: &str, pt: f32, windows: bool) -> Option<(f32, f32)> {
    PITCH.get().and_then(|m| m(font, pt, windows))
}

/// Whether a measure is set
pub fn has_measure() -> bool {
    MEASURE.get().is_some()
}

/// How wide a character is, in em, when no font was measured
pub(crate) fn rough_em(c: char) -> f32 {
    let u = c as u32;
    match u {
        0xFF61..=0xFF9F => 0.5,
        0x1100..=0x11FF | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE6F
        | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x20000..=0x3FFFF => 1.0,
        0x20 => 0.3,
        0x30..=0x39 => 0.556,
        0x2C | 0x2E | 0x3A | 0x3B | 0x27 | 0x21 | 0x7C | 0x69 | 0x6A | 0x6C | 0x49 => 0.3,
        0x41..=0x5A => 0.65,
        _ => 0.52,
    }
}

/// Where a line may be broken inside its Latin word: the index the next line
/// starts at, or None when the line has no earlier break (it is one word, so
/// it is cut at a letter). A break is after a space or a hyphen and next to a
/// letter that is not ASCII
pub fn word_break(line: &[char]) -> Option<usize> {
    let mut at = None;
    for i in 1..line.len() {
        let (p, c) = (line[i - 1], line[i]);
        let after_space = p == ' ' || p == '\u{3000}';
        let after_hyphen = p == '-' && c.is_ascii_alphanumeric();
        if (after_space && c != ' ') || after_hyphen || !p.is_ascii() || !c.is_ascii() {
            at = Some(i);
        }
    }
    at
}

/// [`word_break`] of a string, as a byte index
pub fn word_break_str(line: &str) -> Option<usize> {
    let cs: Vec<(usize, char)> = line.char_indices().collect();
    let chars: Vec<char> = cs.iter().map(|c| c.1).collect();
    word_break(&chars).map(|i| cs[i].0)
}

/// **The lines of one paragraph** (no newline in it), as ranges of `chars`
/// whose widths are given with them, wrapped at `avail` (same unit as the
/// widths). The first line is always kept; a later line that holds only
/// spaces is dropped. An empty paragraph is one empty range.
pub fn line_ranges(chars: &[(char, f32)], avail: f32) -> Vec<Range<usize>> {
    let n = chars.len();
    let mut starts: Vec<usize> = vec![0];
    let (mut start, mut x, mut i) = (0usize, 0.0f32, 0usize);
    while i < n {
        let (c, w) = chars[i];
        // A space that does not fit stays at the end of its line
        if c == ' ' && i > start && x + w > avail {
            x += w;
            i += 1;
            continue;
        }
        if i > start && x + w > avail {
            let mut at = i;
            // A Latin word is not split when a break before it is possible
            if c.is_ascii() && !c.is_whitespace() && chars[i - 1].0.is_ascii() && !chars[i - 1].0.is_whitespace() {
                let line: Vec<char> = chars[start..i].iter().map(|p| p.0).collect();
                if let Some(k) = word_break(&line) {
                    at = start + k;
                }
            }
            // Line-start and line-end prohibition: the character before goes down too
            // Excel does not push a character down when it is itself one that may
            // not begin a line (a run of small kana or "ー・" stays as it falls).
            while at > start + 1
                && ((NO_START.contains(chars[at].0) && !NO_START.contains(chars[at - 1].0)) || NO_END.contains(chars[at - 1].0))
            {
                at -= 1;
            }
            starts.push(at);
            start = at;
            x = chars[start..i].iter().map(|p| p.1).sum();
        }
        x += w;
        i += 1;
    }
    let mut out = Vec::new();
    for (k, &s) in starts.iter().enumerate() {
        let e = starts.get(k + 1).copied().unwrap_or(n);
        if k == 0 || chars[s..e].iter().any(|(c, _)| !c.is_whitespace()) {
            out.push(s..e);
        }
    }
    out
}

/// **The lines of a cell's text**, newlines included: the characters of each line and whether it
/// ends a paragraph. A line of spaces that [`line_ranges`] drops stays with the line before it,
/// so every character but the newlines belongs to a line
pub fn cell_lines(chars: &[(char, f32)], avail: f32) -> Vec<(Range<usize>, bool)> {
    let mut out: Vec<(Range<usize>, bool)> = Vec::new();
    let mut at = 0;
    for para in chars.split(|c| c.0 == '\n') {
        let end = at + para.len();
        let starts: Vec<usize> = line_ranges(para, avail).iter().map(|r| at + r.start).collect();
        for (k, &s) in starts.iter().enumerate() {
            let next = starts.get(k + 1).copied();
            out.push((s..next.unwrap_or(end), next.is_none()));
        }
        at = end + 1;
    }
    out
}

/// The number of lines a text takes: each paragraph (a newline ends one)
/// wrapped by [`line_ranges`]; `width` is a character's width
pub fn count_lines(text: &str, avail: f32, width: impl Fn(char) -> f32) -> usize {
    let mut total = 0;
    for para in text.split('\n') {
        let cs: Vec<(char, f32)> = para.chars().map(|c| (c, width(c))).collect();
        total += line_ranges(&cs, avail).len();
    }
    total.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str, avail_em: f32) -> Vec<String> {
        let cs: Vec<(char, f32)> = text.chars().map(|c| (c, rough_em(c))).collect();
        line_ranges(&cs, avail_em).into_iter().map(|r| cs[r].iter().map(|p| p.0).collect()).collect()
    }

    #[test]
    fn the_lines_of_a_cell_hold_every_character() {
        let cs: Vec<(char, f32)> = "あいうえお、か\n\nきく（け".chars().map(|c| (c, 1.0)).collect();
        let got: Vec<(String, bool)> = cell_lines(&cs, 5.0).into_iter().map(|(r, last)| (cs[r].iter().map(|p| p.0).collect(), last)).collect();
        let want = [("あいうえ", false), ("お、か", true), ("", true), ("きく（け", true)];
        assert_eq!(got.iter().map(|(t, l)| (t.as_str(), *l)).collect::<Vec<_>>(), want);
        // Two words with spaces that do not fit between them
        let cs: Vec<(char, f32)> = "abc     d".chars().map(|c| (c, 1.0)).collect();
        assert_eq!(cell_lines(&cs, 3.0).iter().map(|(r, _)| r.len()).sum::<usize>(), 9);
    }

    #[test]
    fn a_line_does_not_begin_with_a_prohibited_character() {
        // Five em wide: the break would fall right before "、"
        let l = lines("あいうえお、かきくけこ", 5.0);
        assert_eq!(l, vec!["あいうえ", "お、かきく", "けこ"]);
        assert!(l.iter().all(|s| !s.starts_with('、')));
    }

    #[test]
    fn a_line_does_not_end_with_an_opening_bracket() {
        let l = lines("あいうえ（かきくけ", 5.0);
        assert_eq!(l, vec!["あいうえ", "（かきくけ"]);
    }

    #[test]
    fn a_small_kana_and_the_long_vowel_mark_do_not_begin_a_line() {
        let l = lines("あいうえおーかきくけこ", 5.0);
        assert_eq!(l, vec!["あいうえ", "おーかきく", "けこ"]);
        let l = lines("あいうえおっかきくけこ", 5.0);
        assert_eq!(l, vec!["あいうえ", "おっかきく", "けこ"]);
    }

    #[test]
    fn a_yen_sign_may_end_a_line() {
        // Excel lets the half-width yen sign end a line; the full-width one goes down
        let l = lines("あいうえ¥かきくけ", 5.0);
        assert_eq!(l, vec!["あいうえ¥", "かきくけ"]);
        let l = lines("あいうえ￥かきくけ", 5.0);
        assert_eq!(l, vec!["あいうえ", "￥かきくけ"]);
    }

    #[test]
    fn a_word_is_not_split_and_a_space_at_the_end_stays() {
        let l = lines("ab cdef ghij", 6.0 * 0.52);
        assert_eq!(l.concat(), "ab cdef ghij");
    }
}
