//! Placement of text in a spreadsheet cell that the screen (calc) and the paper (paper::grid)
//! share: justified and distributed lines, and stacked vertical text (`textRotation="255"`).
//!
//! The amounts follow Microsoft Excel 365 (Windows 11 VM, checked 2026-12-15). ECMA-376 gives
//! none of them (18.18.40 ST_HorizontalAlignment, 18.8.1 alignment/textRotation).
//! All lengths in this file are in one unit chosen by the caller; the vertical layout takes
//! points.

/// One line of a cell's text; `last` is true for the last line of a paragraph.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub text: String,
    pub last: bool,
}

/// Break `text` into lines of at most `avail` wide. Paragraphs end at `\n`. A space that
/// does not fit stays at the end of its line, and a Latin word is moved down whole when a
/// break before it is possible; this is the rule the paper uses for left-aligned text.
pub fn break_lines(text: &str, avail: f32, width: impl Fn(char) -> f32) -> Vec<Line> {
    let mut out = Vec::new();
    for para in text.split('\n') {
        let mut cur: Vec<char> = Vec::new();
        let mut x = 0.0f32;
        for ch in para.chars() {
            let w = width(ch);
            if ch == ' ' && x + w > avail {
                cur.push(ch);
                x += w;
                continue;
            }
            if !cur.is_empty() && x + w > avail {
                let mut tail: Vec<char> = Vec::new();
                if ch.is_ascii() && !ch.is_whitespace() && cur.last().is_some_and(|c| c.is_ascii() && !c.is_whitespace()) {
                    // the start of the Latin word that ends the line
                    let start = cur
                        .iter()
                        .rposition(|c| !(c.is_ascii() && !c.is_whitespace() && *c != '-'))
                        .map_or(0, |i| i + 1);
                    if start > 0 {
                        tail = cur.split_off(start);
                    }
                }
                out.push(Line { text: cur.iter().collect(), last: false });
                x = tail.iter().map(|c| width(*c)).sum();
                cur = tail;
            }
            cur.push(ch);
            x += w;
        }
        out.push(Line { text: cur.iter().collect(), last: true });
    }
    out
}

/// How a line is spread over the width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spread {
    /// not spread (left)
    None,
    /// leftover width goes between the characters; no place for it leaves the line at the left
    Fill,
    /// as `Fill`, and a line with no place for it (one word) is centred
    FillOrCentre,
}

/// The way a line of `align` is spread: justified lines before the last, and every
/// distributed line.
pub fn spread_for(distribute: bool, justify: bool, last: bool) -> Spread {
    match (distribute, justify, last) {
        (true, _, true) => Spread::FillOrCentre,
        (true, _, false) | (_, true, false) => Spread::Fill,
        _ => Spread::None,
    }
}

fn is_slot(a: char, b: char) -> bool {
    // Latin words keep their letters together; the space goes between words
    if a.is_ascii() && b.is_ascii() {
        a == ' ' && b != ' '
    } else {
        true
    }
}

/// Left edge of each character of a line, from the left of the room `avail`.
/// `widths` are the natural widths. Trailing spaces stay out of the spreading.
pub fn spread_line(chars: &[char], widths: &[f32], avail: f32, how: Spread) -> Vec<f32> {
    let n = chars.len();
    let mut xs = Vec::with_capacity(n);
    let mut x = 0.0f32;
    for w in widths.iter().take(n) {
        xs.push(x);
        x += w;
    }
    if how == Spread::None || n == 0 {
        return xs;
    }
    let body = chars.iter().rposition(|c| *c != ' ' && *c != '\u{3000}').map_or(0, |i| i + 1);
    let used: f32 = widths.iter().take(body).sum();
    let slots: Vec<usize> = (0..body.saturating_sub(1)).filter(|&i| is_slot(chars[i], chars[i + 1])).collect();
    let free = avail - used;
    if free <= 0.0 {
        return xs;
    }
    if slots.is_empty() {
        if how == Spread::FillOrCentre {
            let shift = free / 2.0;
            xs.iter_mut().for_each(|v| *v += shift);
        }
        return xs;
    }
    let gap = free / slots.len() as f32;
    let mut add = 0.0f32;
    let mut k = 0usize;
    for i in 0..n {
        xs[i] += add;
        if k < slots.len() && slots[k] == i {
            add += gap;
            k += 1;
        }
    }
    xs
}

// ---- stacked vertical text ----

/// Extra space Excel adds to a character's height when it stacks (pt).
pub const TATE_EXTRA_PT: f32 = 1.2;
/// Where the first character's slot starts under the top edge, in points. The character is
/// centred in its slot, which leaves half of the extra 1.2pt above it.
pub const TATE_PAD_PT: f32 = 0.0;
/// Height of a character's em box over its baseline, in em (a CJK face: ascent 0.88, descent 0.12).
pub const EM_ASCENT: f32 = 0.88;

/// The distance from one stacked character to the next, for a font size in points.
pub fn tate_step(size_pt: f32) -> f32 {
    size_pt + TATE_EXTRA_PT
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Start,
    Center,
    End,
    /// vertical only: characters spread over the height
    Spread,
}

/// What to draw: the character in its vertical form and the top-left of its em box (size by
/// size), from the top-left of the cell, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TateGlyph {
    /// the character in its vertical form (for a screen that cannot turn a glyph)
    pub ch: char,
    /// the character as it was typed, and whether a print turns it 90 degrees clockwise
    /// instead of using `ch` (brackets: a font may have no vertical form of them)
    pub raw: char,
    pub turn: bool,
    pub x: f32,
    pub y: f32,
}

/// The form a character takes in stacked vertical text: brackets and the long vowel mark
/// turn, the rest is as it is. Wraps `crate::vertical_form`.
pub fn tate_form(c: char) -> char {
    match c {
        '（' => '︵',
        '）' => '︶',
        '［' | '〔' => '﹇',
        '］' | '〕' => '﹈',
        '｛' => '︷',
        '｝' => '︸',
        '【' => '︻',
        '】' => '︼',
        '〈' => '︿',
        '〉' => '﹀',
        '《' => '︽',
        '》' => '︾',
        '～' | '〜' => '︴',
        other => crate::vertical_form(other),
    }
}

fn is_bracket(c: char) -> bool {
    "（）［］〔〕｛｝【】〈〉《》()".contains(c)
}

fn small_kana(c: char) -> bool {
    "ぁぃぅぇぉっゃゅょゎゕゖァィゥェォッャュョヮヵヶ".contains(c)
}

/// Lay the text of a cell out in stacked columns. Columns run from right to left; a line
/// break (and, with `wrap`, a full column) starts the next column to the left. `h_align` places
/// the block of columns (General is `Center`), `v_align` each column.
pub fn tate_layout(
    text: &str,
    size_pt: f32,
    w: f32,
    h: f32,
    h_align: Side,
    v_align: Side,
    wrap: bool,
) -> Vec<TateGlyph> {
    let step = tate_step(size_pt);
    let per_col = if wrap { ((h - 2.0 * TATE_PAD_PT) / step + 1e-3).floor().max(1.0) as usize } else { usize::MAX };
    let mut cols: Vec<Vec<char>> = Vec::new();
    for para in text.split('\n') {
        let cs: Vec<char> = para.chars().collect();
        if cs.is_empty() {
            cols.push(Vec::new());
        } else {
            cols.extend(cs.chunks(per_col.min(cs.len())).map(|c| c.to_vec()));
        }
    }
    let width = cols.len() as f32 * step;
    let right = match h_align {
        Side::Start => width + 1.0,
        Side::End => w - 1.0,
        _ => (w + width) / 2.0,
    };
    let mut out = Vec::new();
    for (k, col) in cols.iter().enumerate() {
        let cx = right - step * (k as f32 + 0.5);
        let n = col.len() as f32;
        // `start` is the top of the first slot and `pitch` the step; a character is centred
        // in a slot of `step`. Distributed: one em of room at each end (Excel's amount in
        // the one cell measured), the rest spread between the characters.
        let (start, pitch) = match v_align {
            Side::Spread if n > 1.0 && h - 2.0 * size_pt - size_pt > (n - 1.0) * step => {
                let p = (h - 2.0 * size_pt - size_pt) / (n - 1.0);
                (size_pt - (step - size_pt) / 2.0, p)
            }
            Side::Spread | Side::Center => ((h - n * step) / 2.0, step),
            Side::End => (h - n * step - TATE_PAD_PT, step),
            _ => (TATE_PAD_PT, step),
        };
        for (i, ch) in col.iter().enumerate() {
            if *ch == ' ' || *ch == '\u{3000}' {
                continue;
            }
            let (mut dx, mut dy) = (0.0, 0.0);
            if small_kana(*ch) {
                dx = 0.07 * size_pt;
                dy = -0.2 * size_pt;
            }
            out.push(TateGlyph {
                ch: tate_form(*ch),
                raw: *ch,
                turn: is_bracket(*ch),
                x: cx - size_pt / 2.0 + dx,
                y: start + pitch * i as f32 + (step - size_pt) / 2.0 + dy,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_breaks_before_a_latin_word() {
        let w = |c: char| if c.is_ascii() { 1.0 } else { 2.0 };
        let l = break_lines("ab cdefgh", 7.0, w);
        assert_eq!(l.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["ab ", "cdefgh"]);
        assert!(l[1].last && !l[0].last);
    }

    #[test]
    fn spreading_goes_between_characters_and_words() {
        let cs: Vec<char> = "氏名".chars().collect();
        let xs = spread_line(&cs, &[10.0, 10.0], 50.0, Spread::Fill);
        assert_eq!(xs, vec![0.0, 40.0]);
        let cs: Vec<char> = "ab cd".chars().collect();
        let xs = spread_line(&cs, &[1.0; 5], 15.0, Spread::Fill);
        // one place for the leftover: after the space
        assert_eq!(xs[3] - xs[2], 1.0 + 10.0);
        let one: Vec<char> = "away.".chars().collect();
        assert_eq!(spread_line(&one, &[1.0; 5], 11.0, Spread::FillOrCentre)[0], 3.0);
        assert_eq!(spread_line(&one, &[1.0; 5], 11.0, Spread::Fill)[0], 0.0);
    }

    #[test]
    fn stacked_text_steps_by_size_plus_extra() {
        let g = tate_layout("ab", 10.0, 20.0, 60.0, Side::Center, Side::Start, false);
        assert!((g[1].y - g[0].y - 11.2).abs() < 1e-4);
        let two = tate_layout("a\nb", 10.0, 40.0, 60.0, Side::Center, Side::Start, false);
        assert!(two[1].x < two[0].x);
    }
}
