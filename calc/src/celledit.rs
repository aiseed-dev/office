//! The text editor box of a cell and of the formula bar.
//!
//! Both draw the text being edited with the same routine: the lines come from
//! `typeset::cellalign::break_lines` (the rule the paper breaks a cell's text by), the line
//! step is the font's own (`paper::grid`'s `cell_line_step_mm`), and the caret, the selection and
//! the marked (not yet converted) text of an input method are drawn from one [`Layout`].
//! The layout is kept from the last frame so that a click, the Up and Down keys and the
//! candidate window of the input method find the same places the user sees.
//!
//! Euro-Office's cell editor grows to the right as text is typed past the cell, and when it
//! reaches the edge of the sheet it wraps and grows downward; a wrapped cell (or text with a
//! line break) keeps the cell's width and grows downward from the start.

use crate::view::AUTO_CELL_TEXT;
use crate::*;

/// How the text of the editor box stands in it
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Al {
    #[default]
    Left,
    Center,
    Right,
}

/// The line breaks of a text and where each character stands in its line
#[derive(Debug, Clone, Default)]
pub(crate) struct Layout {
    /// Byte range of each line, without the line break
    pub lines: Vec<Range<usize>>,
    /// For each line, the byte offset of every character boundary (the last is the line's end)
    pub bounds: Vec<Vec<usize>>,
    /// For each line, the x of every character boundary (starts at 0)
    pub xs: Vec<Vec<f32>>,
}

impl Layout {
    /// `avail` is the width the lines may fill; None keeps a line until a line break
    #[cfg(test)]
    pub(crate) fn new(text: &str, avail: Option<f32>, width: &dyn Fn(char) -> f32) -> Layout {
        Layout::new_at(text, avail, width, &|_, c| width(c))
    }

    /// Like `new`, with the width of a character that depends on where it stands (the bold
    /// parts of rich text are wider). The lines are broken with `width`, the plain width.
    pub(crate) fn new_at(text: &str, avail: Option<f32>, width: &dyn Fn(char) -> f32, width_at: &dyn Fn(usize, char) -> f32) -> Layout {
        let mut lines = Vec::new();
        match avail {
            None => {
                let mut at = 0;
                for p in text.split('\n') {
                    lines.push(at..at + p.len());
                    at += p.len() + 1;
                }
            }
            Some(a) => {
                let chars: Vec<(char, f32)> = text.chars().map(|c| (c, if c == '\n' { 0.0 } else { width(c) })).collect();
                let mut at = 0;
                for (r, last) in book::cell_wrap::cell_lines(&chars, a) {
                    let end = at + chars[r].iter().map(|c| c.0.len_utf8()).sum::<usize>();
                    lines.push(at..end);
                    at = end + usize::from(last); // the line break
                }
            }
        }
        let mut bounds = Vec::with_capacity(lines.len());
        let mut xs = Vec::with_capacity(lines.len());
        for r in &lines {
            let mut b = vec![r.start];
            let mut x = vec![0.0f32];
            let mut acc = 0.0;
            for (i, c) in text[r.clone()].char_indices() {
                acc += width_at(r.start + i, c);
                b.push(r.start + i + c.len_utf8());
                x.push(acc);
            }
            bounds.push(b);
            xs.push(x);
        }
        Layout { lines, bounds, xs }
    }

    /// The line a byte position is on and the index of its boundary in that line. A position
    /// where a line was broken for width belongs to the start of the next line.
    pub(crate) fn locate(&self, byte: usize) -> (usize, usize) {
        for (i, r) in self.lines.iter().enumerate() {
            let next_starts_here = self.lines.get(i + 1).is_some_and(|n| n.start == byte);
            if byte < r.end || (byte == r.end && !next_starts_here) {
                let idx = self.bounds[i].iter().position(|b| *b >= byte).unwrap_or(0);
                return (i, idx);
            }
        }
        let i = self.lines.len().saturating_sub(1);
        (i, self.bounds.get(i).map_or(0, |b| b.len().saturating_sub(1)))
    }

    /// The line and the x of a byte position
    pub(crate) fn caret(&self, byte: usize) -> (usize, f32) {
        let (i, idx) = self.locate(byte);
        (i, self.xs.get(i).and_then(|x| x.get(idx)).copied().unwrap_or(0.0))
    }

    /// The width of one line
    pub(crate) fn line_width(&self, line: usize) -> f32 {
        self.xs.get(line).and_then(|x| x.last()).copied().unwrap_or(0.0)
    }

    /// How far a line is moved right inside `inner_w` for the alignment (Euro-Office keeps the
    /// alignment of the cell while it is edited, line by line)
    pub(crate) fn line_dx(&self, line: usize, inner_w: f32, al: Al) -> f32 {
        let lw = self.line_width(line);
        match al {
            Al::Left => 0.0,
            Al::Center => ((inner_w - lw) / 2.0).max(0.0),
            Al::Right => (inner_w - lw - 1.0).max(0.0),
        }
    }

    /// The widest line
    pub(crate) fn width(&self) -> f32 {
        self.xs.iter().filter_map(|x| x.last()).copied().fold(0.0, f32::max)
    }

    /// The byte position on `line` whose x is the nearest to `x`
    pub(crate) fn nearest(&self, line: usize, x: f32) -> usize {
        let line = line.min(self.lines.len().saturating_sub(1));
        let (Some(xs), Some(bs)) = (self.xs.get(line), self.bounds.get(line)) else { return 0 };
        let mut best = 0;
        for (k, v) in xs.iter().enumerate() {
            if (v - x).abs() < (xs[best] - x).abs() {
                best = k;
            }
        }
        // The end of a line broken for width is the start of the next line: a click there
        // puts the caret before the last character instead, so that it stays on this line
        let soft = self.lines.get(line + 1).is_some_and(|n| n.start == self.lines[line].end);
        if soft && best + 1 == xs.len() && best > 0 {
            best -= 1;
        }
        bs[best]
    }

    /// The position one line up or down at about the same x (None on the first or last line)
    pub(crate) fn vertical(&self, byte: usize, up: bool) -> Option<usize> {
        let (i, x) = self.caret(byte);
        let to = if up { i.checked_sub(1)? } else { i + 1 };
        if to >= self.lines.len() {
            return None;
        }
        Some(self.nearest(to, x))
    }
}

/// Where the editor box of the cell stands (in the grid's coordinates) and its layout,
/// kept from the last frame
#[derive(Debug, Clone)]
pub(crate) struct EditHit {
    pub x0: f32,
    pub y0: f32,
    pub w: f32,
    pub h: f32,
    /// Space between the box and its text, left and top of the first line
    pub pad: f32,
    pub top: f32,
    pub line_h: f32,
    pub layout: Layout,
    pub align: Al,
}

/// The formula bar's text box, in window coordinates, kept from the last frame
#[derive(Debug, Clone)]
pub(crate) struct BarHit {
    pub x0: f32,
    pub y0: f32,
    pub pad: f32,
    pub line_h: f32,
    pub scroll: f32,
    pub layout: Layout,
}

/// The colours Euro-Office gives the references of a formula being edited
/// (`c_oAscFormulaRangeBorderColor` in sdkjs/cell/apiDefines.js), in its order
pub(crate) const REF_COLORS: [(u8, u8, u8); 7] = [
    (95, 140, 237),
    (235, 94, 96),
    (141, 97, 194),
    (45, 150, 57),
    (191, 76, 145),
    (227, 130, 34),
    (55, 127, 158),
];

/// A reference (cell or range, with or without a sheet name) found in the text of a formula
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FormulaRef {
    /// Where the reference is in the text, sheet name included
    pub range: Range<usize>,
    /// The sheet name, unquoted, when the text names one
    pub sheet: Option<String>,
    /// The first and last cell (rows and columns of a whole-row or whole-column reference
    /// run to the end of the sheet)
    pub a: Pos,
    pub b: Pos,
    /// Index into [`REF_COLORS`]: the same reference gets the same colour, a new one the
    /// next (Euro-Office's `getUniqueRangeColor`)
    pub color: usize,
}

enum Part {
    Cell(Pos),
    Col(u32),
    Row(u32),
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '.'
}

/// One `$?A$?1`, `$?A` or `$?1` at the start of `s`: the part and its length
fn scan_part(s: &str) -> Option<(Part, usize)> {
    let b = s.as_bytes();
    let mut i = 0;
    if b.get(i) == Some(&b'$') {
        i += 1;
    }
    let l0 = i;
    while i < b.len() && b[i].is_ascii_alphabetic() {
        i += 1;
    }
    let letters = &s[l0..i];
    let mut j = i;
    if !letters.is_empty() && b.get(j) == Some(&b'$') {
        j += 1;
    }
    let d0 = j;
    while j < b.len() && b[j].is_ascii_digit() {
        j += 1;
    }
    let digits = &s[d0..j];
    let col = |l: &str| -> Option<u32> {
        if l.len() > 3 {
            return None;
        }
        let c = l.bytes().fold(0u32, |a, c| a * 26 + (c.to_ascii_uppercase() - b'A') as u32 + 1);
        (c >= 1 && c <= LAST_COL + 1).then(|| c - 1)
    };
    let row = |d: &str| -> Option<u32> {
        let r: u32 = d.parse().ok()?;
        (r >= 1 && r <= LAST_ROW + 1).then(|| r - 1)
    };
    match (letters.is_empty(), digits.is_empty()) {
        (false, false) => Some((Part::Cell(Pos::new(row(digits)?, col(letters)?)), j)),
        (false, true) if j == i => Some((Part::Col(col(letters)?), i)),
        (true, false) if d0 == l0 => Some((Part::Row(row(digits)?), j)),
        _ => None,
    }
}

/// The references in the text of a formula, with the colour of each. Strings and function
/// names are passed over. Only A1 references are found.
pub(crate) fn formula_refs(text: &str) -> Vec<FormulaRef> {
    let mut out: Vec<FormulaRef> = Vec::new();
    if !text.starts_with('=') {
        return out;
    }
    let mut i = 1;
    let mut seen: Vec<(Option<String>, Pos, Pos)> = Vec::new();
    while i < text.len() {
        let c = text[i..].chars().next().unwrap();
        if c == '"' {
            // A string: up to the closing quote ("" is a quote inside)
            let mut j = i + 1;
            while j < text.len() {
                if text[j..].starts_with("\"\"") {
                    j += 2;
                } else if text[j..].starts_with('"') {
                    j += 1;
                    break;
                } else {
                    j += text[j..].chars().next().unwrap().len_utf8();
                }
            }
            i = j;
            continue;
        }
        if !(is_ident(c) || c == '$' || c == '\'') {
            i += c.len_utf8();
            continue;
        }
        // A sheet name in front?
        let mut j = i;
        let mut sheet = None;
        if c == '\'' {
            let mut k = i + 1;
            let mut name = String::new();
            let mut closed = false;
            while k < text.len() {
                if text[k..].starts_with("''") {
                    name.push('\'');
                    k += 2;
                } else if text[k..].starts_with('\'') {
                    k += 1;
                    closed = true;
                    break;
                } else {
                    let ch = text[k..].chars().next().unwrap();
                    name.push(ch);
                    k += ch.len_utf8();
                }
            }
            if closed && text[k..].starts_with('!') {
                sheet = Some(name);
                j = k + 1;
            } else {
                i = k.max(i + 1);
                continue;
            }
        } else {
            let mut k = i;
            while k < text.len() {
                let ch = text[k..].chars().next().unwrap();
                if is_ident(ch) {
                    k += ch.len_utf8();
                } else {
                    break;
                }
            }
            if k > i && text[k..].starts_with('!') {
                sheet = Some(text[i..k].to_string());
                j = k + 1;
            }
        }
        let found = scan_part(&text[j..]).and_then(|(p1, n1)| {
            let mut end = j + n1;
            let (a, b) = match p1 {
                Part::Cell(a) => {
                    if text[end..].starts_with(':') {
                        match scan_part(&text[end + 1..]) {
                            Some((Part::Cell(b), n2)) => {
                                end += 1 + n2;
                                (a, b)
                            }
                            _ => (a, a),
                        }
                    } else {
                        (a, a)
                    }
                }
                Part::Col(c1) => match text[end..].starts_with(':').then(|| scan_part(&text[end + 1..])).flatten() {
                    Some((Part::Col(c2), n2)) => {
                        end += 1 + n2;
                        (Pos::new(0, c1), Pos::new(LAST_ROW, c2))
                    }
                    _ => return None,
                },
                Part::Row(r1) => match text[end..].starts_with(':').then(|| scan_part(&text[end + 1..])).flatten() {
                    Some((Part::Row(r2), n2)) => {
                        end += 1 + n2;
                        (Pos::new(r1, 0), Pos::new(r2, LAST_COL))
                    }
                    _ => return None,
                },
            };
            // A function name or a longer word is not a reference
            let next = text[end..].chars().next();
            if next.map_or(false, |n| is_ident(n) || n == '(' || n == '!') {
                return None;
            }
            Some((end, a, b))
        });
        match found {
            Some((end, a, b)) => {
                let (a, b) = (
                    Pos::new(a.row.min(b.row), a.col.min(b.col)),
                    Pos::new(a.row.max(b.row), a.col.max(b.col)),
                );
                let key = (sheet.as_ref().map(|s| s.to_lowercase()), a, b);
                let color = match seen.iter().position(|k| *k == key) {
                    Some(n) => n,
                    None => {
                        seen.push(key);
                        seen.len() - 1
                    }
                };
                out.push(FormulaRef { range: i..end, sheet, a, b, color: color % REF_COLORS.len() });
                i = end;
            }
            None => {
                // Pass over the whole word
                let mut k = i;
                while k < text.len() {
                    let ch = text[k..].chars().next().unwrap();
                    if is_ident(ch) || (k == i && (ch == '$' || ch == '\'')) {
                        k += ch.len_utf8();
                    } else {
                        break;
                    }
                }
                i = k.max(i + c.len_utf8());
            }
        }
    }
    out
}

fn ref_rgba(i: usize) -> gpui::Rgba {
    let (r, g, b) = REF_COLORS[i % REF_COLORS.len()];
    gpui::Rgba { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: 1.0 }
}

pub(crate) const SELECTION: gpui::Rgba = gpui::Rgba { r: 0.70, g: 0.83, b: 0.98, a: 1.0 };

/// Draws the lines of a layout: selection behind, then the text, the underline of the marked
/// text and the caret. `style` sets the font on the returned box.
fn draw_lines(
    text: &str,
    ed: &Editor,
    lay: &Layout,
    line_h: f32,
    ink: gpui::Rgba,
    active: bool,
    caret_on: bool,
    align: Al,
    inner_w: Option<f32>,
    colors: &[(Range<usize>, gpui::Rgba)],
    styles: &[(Range<usize>, book::RichRun)],
    (italic, font): (bool, Option<&str>),
) -> gpui::Div {
    let show_caret = active && caret_on;
    let sel = if active { ed.selection() } else { 0..0 };
    let marked = if active { ed.marked_range() } else { None };
    let mut boxx = div().relative().w(px(inner_w.unwrap_or(lay.width() + 2.0))).h(px(line_h * lay.lines.len() as f32));
    let dx_of = |i: usize| inner_w.map_or(0.0, |w| lay.line_dx(i, w, align));
    let span = |r: &Range<usize>, from: usize, to: usize, i: usize| -> Option<(f32, f32)> {
        let (a, b) = (from.max(r.start), to.min(r.end));
        if a >= b {
            return None;
        }
        let xa = lay.xs[i][lay.bounds[i].iter().position(|x| *x >= a)?];
        let xb = lay.xs[i][lay.bounds[i].iter().position(|x| *x >= b)?];
        Some((xa, xb))
    };
    for (i, r) in lay.lines.iter().enumerate() {
        let y = i as f32 * line_h;
        let dx = dx_of(i);
        if sel.start < sel.end {
            if let Some((xa, xb)) = span(r, sel.start, sel.end, i) {
                boxx = boxx.child(div().absolute().left(px(xa + dx)).top(px(y)).w(px(xb - xa)).h(px(line_h)).bg(SELECTION));
            }
        }
        // The text goes out in pieces, one for each stretch of one colour (the references of
        // a formula), each put at the place the layout gives it
        let mut at = r.start;
        let mut pieces: Vec<(usize, usize, Option<gpui::Rgba>)> = Vec::new();
        for (cr, col) in colors {
            let (a, b) = (cr.start.max(r.start), cr.end.min(r.end));
            if a >= b || a < at {
                continue;
            }
            if a > at {
                pieces.push((at, a, None));
            }
            pieces.push((a, b, Some(*col)));
            at = b;
        }
        if at < r.end || pieces.is_empty() {
            pieces.push((at, r.end, None));
        }
        // The pieces are cut again where the look of rich text changes
        let mut cut: Vec<(usize, usize, Option<gpui::Rgba>, Option<&book::RichRun>)> = Vec::new();
        for (a, b, col) in pieces {
            let mut from = a;
            for (sr, run) in styles {
                let (s0, s1) = (sr.start.max(a), sr.end.min(b));
                if s0 >= s1 || s0 < from {
                    continue;
                }
                if s0 > from {
                    cut.push((from, s0, col, None));
                }
                cut.push((s0, s1, col, Some(run)));
                from = s1;
            }
            if from < b || (a == b) {
                cut.push((from, b, col, None));
            }
        }
        for (a, b, col, run) in cut {
            let xa = lay.bounds[i].iter().position(|x| *x >= a).map_or(0.0, |k| lay.xs[i][k]);
            let mut d = div().absolute().left(px(dx + xa)).top(px(y)).h(px(line_h)).line_height(px(line_h))
                .whitespace_nowrap();
            if let Some(c) = col {
                d = d.text_color(c);
            }
            if let Some(r) = run {
                match r.bold {
                    Some(true) => d = d.font_weight(gpui::FontWeight::BOLD),
                    Some(false) => d = d.font_weight(gpui::FontWeight::NORMAL),
                    None => {}
                }
                match r.italic {
                    Some(true) => d = d.italic(),
                    Some(false) => d = d.not_italic(),
                    None => {}
                }
                if r.underline == Some(true) {
                    d = d.underline();
                }
                if r.strike == Some(true) {
                    d = d.line_through();
                }
                if let Some(c) = &r.color {
                    d = d.text_color(hex(c));
                }
                // Raised or lowered letters: smaller, moved up or down (the layout of the line
                // is the one of the whole size, as for the other looks of the run)
                if let Some((k, rise)) = r.vert.map(|v| v.size_and_rise()).filter(|(k, _)| *k < 1.0) {
                    d = d.text_size(px(line_h * 0.8 * k)).top(px(y - rise * line_h * 0.8 + line_h * (1.0 - k) * 0.4));
                }
            }
            let italic = run.and_then(|r| r.italic).unwrap_or(italic);
            boxx = boxx.child(d.child(crate::slant::text(text[a..b].to_string(), italic, font)));
        }
        if let Some(m) = &marked {
            if let Some((xa, xb)) = span(r, m.start, m.end, i) {
                boxx = boxx.child(div().absolute().left(px(xa + dx)).top(px(y + line_h - 2.0)).w(px(xb - xa)).h(px(1.0)).bg(ink));
            }
        }
    }
    if show_caret && sel.start >= sel.end {
        let (i, x) = lay.caret(ed.cursor());
        boxx = boxx.child(div().absolute().left(px(x + dx_of(i))).top(px(i as f32 * line_h + 1.0)).w(px(1.0)).h(px(line_h - 2.0)).bg(ink));
    }
    boxx
}

impl Calc {
    /// Rotated cell text as a picture, drawn by the routine the paper uses for pictures
    /// (`paper::svg`, resvg): the lines stand where the page has them (`book::turned`) and each
    /// character is turned with its line, in the cell's own font (resolved as the paper does,
    /// with its bold and italic face). `right` is a number without an alignment of its own.
    /// Cached per cell text, format and size. None when it cannot be drawn (the caller falls
    /// back to upright characters on the slant).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn rot_image(&self, window: &Window, f: &book::CellFormat, text: &str, w_px: f32, h_px: f32, deg: f32, right: bool)
        -> Option<gpui::AnyElement>
    {
        let size = cell_font_px(f.size_c, self.zoom);
        let pad = 2.0 * self.zoom;
        let color = f.color.clone().unwrap_or_else(|| "000000".to_string());
        let align = if right { book::HAlign::Right } else { f.align };
        let key = format!("{text}\u{1}{}\u{1}{size:.1}\u{1}{deg}\u{1}{w_px:.0}x{h_px:.0}\u{1}{color}\u{1}{}{}{}\u{1}{align:?}{:?}{}",
            self.eff_font(f).unwrap_or_default(), f.bold, f.italic, f.underline, f.valign, f.wrap);
        let cached = self.rot_cache.borrow().get(&key).cloned();
        let img = match cached {
            Some(i) => i,
            None => {
                let (sin, cos) = deg.to_radians().sin_cos();
                let mut body = String::new();
                // A font without an italic face leans as in print
                let lean = if crate::slant::leans(f.italic, f.bold, self.eff_font(f).as_deref()) {
                    format!(" matrix(1 0 {:.4} 1 0 0)", -paper::pdfw::MADE_SLANT)
                } else {
                    String::new()
                };
                let chars: Vec<(char, f32)> = text
                    .chars()
                    .map(|c| (c, if c == '\n' { 0.0 } else { self.text_width(window, f, &c.to_string()) }))
                    .collect();
                // Upright text wraps at the height of the cell; a slanted one has no edge
                let room = if f.wrap && deg.abs() > 89.9 { (h_px - 2.0 * pad).max(size) } else { f32::INFINITY };
                let pitch = self.cell_line_px(f);
                let lines: Vec<&[(char, f32)]> = book::cell_wrap::cell_lines(&chars, room).into_iter().map(|(r, _)| &chars[r]).collect();
                let sizes: Vec<(f32, f32)> = lines
                    .iter()
                    .enumerate()
                    .map(|(i, l)| (l.iter().map(|c| c.1).sum(), pitch * i as f32 + pitch - size * 0.2))
                    .collect();
                let cell = book::turned::Cell { x: 0.0, y: 0.0, w: w_px, h: h_px, pad, align, valign: f.valign };
                for (l, (x0, y0)) in lines.iter().zip(book::turned::places(cell, deg, &sizes, pitch * lines.len() as f32)) {
                    let mut d = 0.0f32;
                    for &(ch, w) in l.iter().filter(|c| c.0 != '\n') {
                        if ch != ' ' {
                            let esc = match ch { '<' => "&lt;".to_string(), '>' => "&gt;".to_string(), '&' => "&amp;".to_string(), c => c.to_string() };
                            body.push_str(&format!(
                                "<text transform=\"translate({:.2} {:.2}) rotate({:.2}){lean}\" font-size=\"{size:.2}\" fill=\"#{color}\"{}{}{}>{esc}</text>",
                                x0 + d * cos, h_px - (y0 + d * sin), -deg,
                                if f.bold { " font-weight=\"bold\"" } else { "" },
                                if f.italic { " font-style=\"italic\"" } else { "" },
                                if f.underline { " text-decoration=\"underline\"" } else { "" },
                            ));
                        }
                        d += w;
                    }
                }
                let svg = format!(
                    "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w_px:.2}\" height=\"{h_px:.2}\" viewBox=\"0 0 {w_px:.2} {h_px:.2}\">{body}</svg>");
                let png = paper::svg::png_of_font(
                    svg.as_bytes(), w_px * 25.4 / 96.0, h_px * 25.4 / 96.0,
                    Some((self.eff_font(f).unwrap_or_default().as_str(), f.bold, f.italic)))?;
                let img = std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, png));
                self.rot_cache.borrow_mut().insert(key, img.clone());
                img
            }
        };
        Some(gpui::img(img).absolute().left(px(0.0)).top(px(0.0)).w(px(w_px)).h(px(h_px)).into_any_element())
    }

    /// A character's width in the font of the cell format `f`, measured once per frame
    fn char_width_fn<'a>(&'a self, window: &'a Window, f: &'a book::CellFormat) -> impl Fn(char) -> f32 + 'a {
        let cache: std::cell::RefCell<HashMap<char, f32>> = Default::default();
        move |c: char| -> f32 {
            if let Some(w) = cache.borrow().get(&c) {
                return *w;
            }
            let w = if c == '\n' { 0.0 } else { self.text_width(window, f, &c.to_string()) };
            cache.borrow_mut().insert(c, w);
            w
        }
    }

    /// The step from one line of a cell to the next: the font's own line height, with the
    /// rule the paper uses (`paper::grid::cell_line_step_mm`)
    pub(crate) fn cell_line_px(&self, f: &book::CellFormat) -> f32 {
        let pt = f.size_c.map_or(11.0, |c| c as f32 / 100.0);
        let em = paper::grid::font_line_em(self.eff_font(f).as_deref());
        let windows = self.book.col_basis.dpi == 96.0;
        let mm = paper::grid::cell_line_step_mm(em * pt * 25.4 / 72.0, pt, windows, 1.0);
        mm * 96.0 / 25.4 * self.zoom
    }

    /// The height of a line in a row of `row_px` (the grid line included): the step of the lines,
    /// and no more than the row, so that a text larger than its row is not cut at the top
    pub(crate) fn row_line_px(&self, f: &book::CellFormat, row_px: f32) -> f32 {
        self.cell_line_px(f).min(row_px - self.zoom)
    }

    /// The runs of the rich text of the cell being edited, as byte ranges of the text in the
    /// editor, for drawing the bold, italic, underlined, struck and coloured parts while the
    /// cell is edited. Empty for a cell without rich text and for a formula.
    pub(crate) fn edit_styles(&self, text: &str) -> Vec<(Range<usize>, book::RichRun)> {
        let at = self.active_cell();
        let Some((si, p, r)) = &self.edit_rich else { return Vec::new() };
        if *si != self.active || *p != at || text.starts_with('=') {
            return Vec::new();
        }
        let mut r = r.clone();
        r.reconcile(text);
        let mut out = Vec::new();
        let mut at = 0;
        for run in &r.runs {
            let end = at + run.text.len();
            out.push((at..end, book::RichRun { text: String::new(), ..run.clone() }));
            at = end;
        }
        out
    }

    /// The editor box of the cell being edited, drawn over the grid. None while no cell is
    /// being edited or the cell is not in view.
    pub(crate) fn cell_editor_overlay(&self, window: &Window) -> Option<gpui::AnyElement> {
        if !(self.edit_armed || self.editing()) {
            *self.edit_hit.borrow_mut() = None;
            return None;
        }
        let p = self.cursor;
        let (a, b) = self.merge_of(p).unwrap_or((p, p));
        let Some((x0, y0, x1, y1)) = self.range_px(a, b) else {
            *self.edit_hit.borrow_mut() = None;
            return None;
        };
        let f = self.shown_cell(a).map(|c| c.fmt.clone()).unwrap_or_default();
        let chrome = ui::theme::chrome(self.dark, ui::theme::App::Sheet);
        let text = self.input.text().to_string();
        let size = cell_font_px(f.size_c, self.zoom);
        let line_h = self.cell_line_px(&f);
        let pad = 2.0 * self.zoom;
        let (mut x0, x1) = (x0, x1);
        let (cw, ch) = (x1 - x0, y1 - y0);
        let pane_w = self.pane_box.get().2;
        let right = if pane_w > 0.0 { pane_w } else { self.view_w_px } - 2.0;
        let left_edge = self.head_w();
        let width = self.char_width_fn(window, &f);
        let styles = self.edit_styles(&text);
        let bold_f = book::CellFormat { bold: true, ..f.clone() };
        let width_b = self.char_width_fn(window, &bold_f);
        let (base_bold, ranges) = (f.bold, &styles);
        let width_at = |i: usize, c: char| -> f32 {
            let bold = ranges.iter().find(|(r, _)| r.contains(&i)).and_then(|(_, run)| run.bold).unwrap_or(base_bold);
            if bold { width_b(c) } else { width(c) }
        };
        let al = self.edit_align(&f, a, &text);
        // Wrapped cells and text with line breaks keep the cell's width
        let fixed = f.wrap || text.contains('\n');
        let mut avail = fixed.then(|| (cw - 2.0 * pad).max(size));
        let mut lay = Layout::new_at(&text, avail, &width, &width_at);
        let mut w = cw;
        if !fixed {
            let need = (lay.width() + 2.0 * pad + 2.0).max(cw);
            // The box grows the way the text is aligned (Euro-Office's _expandWidth): left
            // aligned to the right, right aligned to the left, centred to both sides
            let (room_l, room_r) = ((x0 - left_edge).max(0.0), (right - x1).max(0.0));
            let (grow_l, grow_r) = match al {
                Al::Left => (0.0, need - cw),
                Al::Right => (need - cw, 0.0),
                Al::Center => ((need - cw) / 2.0, (need - cw) / 2.0),
            };
            if grow_l <= room_l && grow_r <= room_r {
                x0 -= grow_l;
                w = cw + grow_l + grow_r;
            } else {
                // The edge of the sheet: wrap, and grow downward
                let (gl, gr) = match al {
                    Al::Left => (0.0, room_r),
                    Al::Right => (room_l, 0.0),
                    Al::Center => (room_l.min(room_r), room_l.min(room_r)),
                };
                x0 -= gl;
                w = cw + gl + gr;
                avail = Some((w - 2.0 * pad).max(size));
                lay = Layout::new_at(&text, avail, &width, &width_at);
            }
        }
        let inner_w = (w - 2.0 * pad).max(0.0);
        let content_h = lay.lines.len() as f32 * line_h;
        let h = ch.max(content_h + 2.0 * pad);
        let top = match f.valign {
            book::VAlign::Top | book::VAlign::Distribute => pad,
            book::VAlign::Middle => ((h - content_h) / 2.0).max(pad),
            // The place the text has when it is not edited
            // (over the grid line, a pixel)
            book::VAlign::Bottom => (h - content_h - self.zoom - 1.0).max(0.0),
        };
        let fill = f.fill.as_deref().map(hex).unwrap_or(gpui::Rgba { r: 1.0, g: 1.0, b: 1.0, a: 1.0 });
        let ink = f.color.as_deref().map(hex).unwrap_or(AUTO_CELL_TEXT);
        let mut box_ = div().absolute().left(px(x0)).top(px(y0)).w(px(w)).h(px(h)).bg(fill)
            .overflow_hidden()
            .text_size(px(size)).font_family(self.font_name.clone()).text_color(ink);
        if let Some(n) = self.eff_font(&f) {
            box_ = self.in_face(box_, &n);
        }
        if f.bold {
            box_ = box_.font_weight(gpui::FontWeight::BOLD);
        }
        if f.italic {
            box_ = box_.italic();
        }
        let colors = self.ref_text_colors();
        let lines = draw_lines(&text, &self.input, &lay, line_h, ink, !self.bar_edit, self.caret_on, al, Some(inner_w), &colors, &styles,
            (f.italic, self.draw_face(self.eff_font(&f).as_deref()).as_deref()));
        box_ = box_
            .child(div().absolute().left(px(pad)).top(px(top)).child(lines))
            .child(div().absolute().left(px(0.0)).top(px(0.0)).size_full().border_2().border_color(chrome.accent));
        *self.edit_hit.borrow_mut() = Some(EditHit { x0, y0, w, h, pad, top, line_h, layout: lay, align: al });
        Some(box_.into_any_element())
    }

    /// The formula bar's text layout at its own font size: (layout, padding, line step, size)
    pub(crate) fn bar_layout(&self, window: &Window) -> (Layout, f32, f32, f32) {
        let us = self.ui_scale;
        let (size, pad) = (us * 12.0, 8.0); // the bar's text area has 8px padding (px_2)
        let inner_w = if self.bar_box.get().2 > 0.0 { self.bar_box.get().2 } else { us * 400.0 };
        // The width of a character is measured as a cell format of the same pixel size
        let f = book::CellFormat {
            size_c: Some((size / (96.0 / 72.0) / self.zoom.max(0.01) * 100.0).round() as u32),
            ..Default::default()
        };
        let width = |c: char| -> f32 {
            if c == '\n' { 0.0 } else { self.plain_text_width(window, &f, &c.to_string()) }
        };
        let line_h = size * 1.3;
        let avail = self.fbar_expand.then(|| (inner_w - 2.0 * pad).max(size));
        let text = self.input.text().to_string();
        let styles = self.edit_styles(&text);
        let bold_f = book::CellFormat { bold: true, ..f.clone() };
        let width_b = |c: char| -> f32 {
            if c == '\n' { 0.0 } else { self.plain_text_width(window, &bold_f, &c.to_string()) }
        };
        let width_at = |i: usize, c: char| -> f32 {
            if styles.iter().any(|(r, run)| r.contains(&i) && run.bold == Some(true)) { width_b(c) } else { width(c) }
        };
        (Layout::new_at(&text, avail, &width, &width_at), pad, line_h, size)
    }

    /// The text of the formula bar while a cell is being edited: the same lines as the editor
    /// box, with the caret and the selection.
    pub(crate) fn bar_editor(&self, window: &Window, ink: gpui::Rgba) -> gpui::AnyElement {
        let (lay, pad, line_h, _) = self.bar_layout(window);
        let inner_w = if self.bar_box.get().2 > 0.0 { self.bar_box.get().2 } else { self.ui_scale * 400.0 };
        let text = self.input.text().to_string();
        let (_, cx) = lay.caret(self.input.cursor());
        // One line: keep the caret in view by sliding the text left
        let room = (inner_w - 2.0 * pad - 4.0).max(0.0);
        let scroll = if !self.fbar_expand && cx > room { cx - room } else { 0.0 };
        let colors = self.ref_text_colors();
        let styles = self.edit_styles(&text);
        let lines = draw_lines(&text, &self.input, &lay, line_h, ink, self.bar_edit, self.caret_on, Al::Left, None, &colors, &styles, (false, None));
        let el = div().relative().w_full().h(px(line_h * lay.lines.len() as f32))
            .overflow_hidden()
            .child(div().absolute().left(px(-scroll)).top(px(0.0)).child(lines));
        let (ox, oy, _, _) = self.bar_box.get();
        *self.bar_hit.borrow_mut() = Some(BarHit { x0: ox, y0: oy + self.ui_scale * 2.0, pad, line_h, scroll, layout: lay });
        el.into_any_element()
    }

    /// The candidate window of the input method goes under the caret of the cell editor or of
    /// the formula bar. The rectangle is one pixel wide at the caret and as high as a line:
    /// X11 puts the window at its bottom right corner, macOS under it.
    pub(crate) fn caret_rect(&self) -> Option<(f32, f32, f32)> {
        if self.bar_edit {
            let h = self.bar_hit.borrow();
            let h = h.as_ref()?;
            let (i, x) = h.layout.caret(self.input.cursor());
            return Some((h.x0 + h.pad + x - h.scroll, h.y0 + i as f32 * h.line_h, h.line_h));
        }
        let h = self.edit_hit.borrow();
        let h = h.as_ref()?;
        let (i, x) = h.layout.caret(self.input.cursor());
        let dx = h.layout.line_dx(i, h.w - 2.0 * h.pad, h.align);
        Some((h.x0 + h.pad + x + dx, h.y0 + h.top + i as f32 * h.line_h, h.line_h))
    }

    /// The byte position in the editor box of the cell nearest to a point (grid coordinates).
    /// `inside` asks for the point to be in the box; a drag goes on outside it.
    fn edit_pos_at(&self, x: f32, y: f32, inside: bool) -> Option<usize> {
        let h = self.edit_hit.borrow();
        let h = h.as_ref()?;
        if inside && (x < h.x0 || x > h.x0 + h.w || y < h.y0 || y > h.y0 + h.h) {
            return None;
        }
        let line = ((y - h.y0 - h.top) / h.line_h).floor().max(0.0) as usize;
        let line = line.min(h.layout.lines.len().saturating_sub(1));
        let dx = h.layout.line_dx(line, h.w - 2.0 * h.pad, h.align);
        Some(h.layout.nearest(line, x - h.x0 - h.pad - dx))
    }

    /// A click on the editor box of the cell puts the caret there (a click with Shift
    /// extends the selection, a double click selects the word, a triple click all the text).
    /// `x` and `y` are in the grid's coordinates. True when the click was inside the box.
    pub(crate) fn edit_click(&mut self, x: f32, y: f32, shift: bool, clicks: usize) -> bool {
        if !(self.edit_armed || self.editing()) {
            return false;
        }
        let Some(at) = self.edit_pos_at(x, y, true) else { return false };
        self.edit_press(at, shift, clicks);
        self.edit_drag = 1;
        true
    }

    /// The part of a press in the editor (box or formula bar) that is the same for both
    pub(crate) fn edit_press(&mut self, at: usize, shift: bool, clicks: usize) {
        self.input.move_to(at, shift);
        match clicks {
            2 => {
                self.input.select_word();
            }
            n if n >= 3 => self.input.select_all(),
            _ => {}
        }
        self.edit_enter = false;
        self.caret_on = true;
        self.ref_kb = None;
    }

    /// The mouse moved with the button down after a press in the editor: the selection
    /// follows. `x` and `y` are in the grid's coordinates for the box, in the window's for the
    /// formula bar.
    pub(crate) fn edit_drag_to(&mut self, x: f32, y: f32) {
        // The text of a shape: the selection follows the pointer over its lines
        if self.edit_drag == 3 {
            let at = self.shape_hit.borrow().as_ref().map(|h| h.byte_at(x, y));
            if let (Some(at), Some((_, ed))) = (at, &mut self.prompt) {
                let at = at.min(ed.text().len());
                if at != ed.cursor() {
                    ed.move_to(at, true);
                    self.caret_on = true;
                }
            }
            return;
        }
        let at = if self.edit_drag == 2 {
            let h = self.bar_hit.borrow();
            h.as_ref().map(|h| {
                let line = ((y - h.y0) / h.line_h).floor().max(0.0) as usize;
                h.layout.nearest(line.min(h.layout.lines.len().saturating_sub(1)), x - h.x0 - h.pad + h.scroll)
            })
        } else {
            self.edit_pos_at(x, y, false)
        };
        if let Some(at) = at {
            if at != self.input.cursor() {
                self.input.move_to(at, true);
                self.caret_on = true;
            }
        }
    }

    /// A press in the formula bar's text: the caret goes there as in the editor box
    pub(crate) fn bar_press(&mut self, window: &Window, x: f32, y: f32, shift: bool, clicks: usize) {
        if !(self.editing() || self.edit_armed) {
            self.edit_armed = true;
        }
        self.bar_edit = true;
        let (ox, oy, _, _) = self.bar_box.get();
        let (lay, pad, line_h, scroll) = match self.bar_hit.borrow().as_ref() {
            Some(h) => (h.layout.clone(), h.pad, h.line_h, h.scroll),
            None => {
                let (l, pad, lh, _) = self.bar_layout(window);
                (l, pad, lh, 0.0)
            }
        };
        let line = ((y - oy - self.ui_scale * 2.0) / line_h).floor().max(0.0) as usize;
        let at = lay.nearest(line, x - ox - pad + scroll);
        self.edit_press(at, shift, clicks);
        self.edit_drag = 2;
    }

    /// How the text of the cell being edited is aligned in the editor: the cell's own
    /// alignment (General: text left, numbers right, logical values and errors centred, as
    /// Euro-Office takes it from the stored value); a formula and justified text go left.
    pub(crate) fn edit_align(&self, f: &book::CellFormat, a: Pos, text: &str) -> Al {
        if text.starts_with('=') {
            return Al::Left;
        }
        match f.align {
            HAlign::Center | HAlign::CenterContinuous => Al::Center,
            HAlign::Right => Al::Right,
            HAlign::General => match self.shown_cell(a).as_deref().map(|c| &c.value) {
                Some(Value::Number(_)) | Some(Value::Zoned { .. }) => Al::Right,
                Some(Value::Bool(_)) | Some(Value::Error(_)) => Al::Center,
                _ => Al::Left,
            },
            _ => Al::Left,
        }
    }

    /// Blinks the caret of the editor every 530 ms (writer's interval). While the text, the
    /// caret or the selection changes the caret stays shown, so that it does not blink while
    /// typing. `OFFICEWORK_NO_BLINK` keeps it shown (for pictures that must be equal).
    pub(crate) fn start_caret_blink(&self, cx: &mut Context<Self>) {
        if cfg!(test) || std::env::var_os("OFFICEWORK_NO_BLINK").is_some() {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(530)).await;
                if this.update(cx, |this, cx| this.caret_tick(cx)).is_err() {
                    break; // the window was closed
                }
            }
        })
        .detach();
    }

    /// One step of the blink
    pub(crate) fn caret_tick(&mut self, cx: &mut Context<Self>) {
        if !(self.edit_armed || self.editing()) {
            self.caret_on = true;
            return;
        }
        let sig = (self.input.text().to_string(), self.input.cursor(), self.input.selection());
        let moved = sig != self.caret_sig;
        self.caret_sig = sig;
        self.caret_on = if moved { true } else { !self.caret_on };
        cx.notify();
    }

    /// Whether a reference may be put at the caret of a formula being typed: right after `=`,
    /// an operator, a comma or an open parenthesis
    pub(crate) fn ref_expected(&self) -> bool {
        let t = self.input.text();
        let cur = self.input.cursor().min(t.len());
        t.starts_with('=')
            && matches!(
                t[..cur].trim_end().chars().last(),
                Some('=' | '(' | ',' | '+' | '-' | '*' | '/' | ':' | '^' | '&' | '<' | '>' | '%' | ';')
            )
    }

    /// The reference text for a pick from `a` to `b`
    fn ref_text(&self, a: Pos, b: Pos) -> String {
        if a == b {
            return self.ref_disp(a);
        }
        let (r0, r1) = (a.row.min(b.row), a.row.max(b.row));
        let (c0, c1) = (a.col.min(b.col), a.col.max(b.col));
        format!("{}:{}", self.ref_disp(Pos::new(r0, c0)), self.ref_disp(Pos::new(r1, c1)))
    }

    /// The reference the arrow keys are moving, when the text still holds it at the caret
    fn ref_kb_live(&self) -> Option<(Pos, Pos, Range<usize>)> {
        let (a, b, r) = self.ref_kb.clone()?;
        let t = self.input.text();
        (r.end == self.input.cursor() && t.get(r.clone()) == Some(self.ref_text(a, b).as_str()))
            .then_some((a, b, r))
    }

    /// The text range of the reference being picked, if there is one
    pub(crate) fn ref_kb_live_range(&self) -> Option<Range<usize>> {
        self.ref_kb_live().map(|(_, _, r)| r)
    }

    /// An arrow key while a formula is typed in enter mode (Euro-Office: the editor has not
    /// the focus): where a reference can go, the key moves a reference cursor over the sheet
    /// and puts (or updates) the reference in the formula; with Shift it grows a range from
    /// the first cell. True when the key was taken. Elsewhere (edit mode, or after a
    /// complete reference) the arrow keys move the caret as before.
    pub(crate) fn pick_by_key(&mut self, dr: i32, dc: i32, extend: bool) -> bool {
        if !(self.edit_armed || self.editing())
            || !self.edit_enter
            || self.bar_edit
            || !self.input.text().starts_with('=')
            || self.input.marked_range().is_some()
            || self.input.has_selection()
        {
            return false;
        }
        let live = self.ref_kb_live();
        if live.is_none() && !self.ref_expected() {
            return false;
        }
        let (from, to, range) = match live {
            Some((a, b, r)) => (a, b, r),
            None => {
                let (a, _) = self.merge_of(self.cursor).unwrap_or((self.cursor, self.cursor));
                let c = self.input.cursor();
                (a, a, c..c)
            }
        };
        let step = |p: Pos| {
            Pos::new(
                (p.row as i32 + dr).clamp(0, LAST_ROW as i32) as u32,
                (p.col as i32 + dc).clamp(0, LAST_COL as i32) as u32,
            )
        };
        let to = step(to);
        let from = if extend { from } else { to };
        let text = self.ref_text(from, to);
        let mut t = self.input.text().to_string();
        t.replace_range(range.clone(), &text);
        self.input = Editor::new(&t);
        let end = range.start + text.len();
        self.input.move_to(end, false);
        self.ref_kb = Some((from, to, range.start..end));
        self.caret_on = true;
        // The sheet scrolls to the reference cursor
        let keep = self.cursor;
        self.cursor = to;
        self.follow();
        self.cursor = keep;
        true
    }

    /// The references of the formula being edited (none when the text is not a formula or the
    /// workbook shows R1C1 references)
    fn edit_refs(&self) -> Vec<FormulaRef> {
        if !(self.edit_armed || self.editing()) || self.book.r1c1 {
            return Vec::new();
        }
        formula_refs(self.input.text())
    }

    /// The colour of each reference in the text of the editor and of the formula bar
    pub(crate) fn ref_text_colors(&self) -> Vec<(Range<usize>, gpui::Rgba)> {
        self.edit_refs().into_iter().map(|r| (r.range, ref_rgba(r.color))).collect()
    }

    /// The boxes of the references of the formula being edited that lie on the sheet shown:
    /// a solid border and a light fill in the colour of the reference, and a square at each
    /// corner (Euro-Office's `_drawFormulaRanges`). The reference the arrow keys are moving
    /// has its dashed box instead.
    pub(crate) fn ref_color_overlays(&self) -> Vec<gpui::AnyElement> {
        let live = self.ref_kb_live_range();
        let here = self.sheet().name.to_lowercase();
        let mut out = Vec::new();
        for r in self.edit_refs() {
            if r.sheet.as_ref().map_or(false, |s| s.to_lowercase() != here) || live.as_ref() == Some(&r.range) {
                continue;
            }
            let Some((x0, y0, x1, y1)) = self.range_px(r.a, r.b) else { continue };
            let col = ref_rgba(r.color);
            let (w, h) = ((x1 - x0).max(2.0), (y1 - y0).max(2.0));
            let mut fill = col;
            fill.a = 0.15;
            let white = gpui::Rgba { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
            out.push(
                div().absolute().left(px(x0)).top(px(y0)).w(px(w)).h(px(h)).bg(fill)
                    .border_2().border_color(col)
                    .child(div().absolute().left(px(0.0)).top(px(0.0)).size_full().border_1().border_color(white))
                    .into_any_element(),
            );
            // Euro-Office: 5 px squares on a 7 px white square, centred on the corners
            for (cx_, cy_) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
                out.push(
                    div().absolute().left(px(cx_ - 4.0)).top(px(cy_ - 4.0)).w(px(7.0)).h(px(7.0)).bg(white)
                        .child(div().absolute().left(px(1.0)).top(px(1.0)).w(px(5.0)).h(px(5.0)).bg(col))
                        .into_any_element(),
                );
            }
        }
        out
    }

    /// The box around the cells the reference being picked stands for, drawn over the grid
    pub(crate) fn ref_pick_overlay(&self) -> Option<gpui::AnyElement> {
        if !(self.edit_armed || self.editing()) {
            return None;
        }
        let (a, b, _) = self.ref_kb_live()?;
        let (r0, r1) = (a.row.min(b.row), a.row.max(b.row));
        let (c0, c1) = (a.col.min(b.col), a.col.max(b.col));
        let (x0, y0, x1, y1) = self.range_px(Pos::new(r0, c0), Pos::new(r1, c1))?;
        let chrome = ui::theme::chrome(self.dark, ui::theme::App::Sheet);
        Some(
            div().absolute().left(px(x0)).top(px(y0)).w(px((x1 - x0).max(2.0))).h(px((y1 - y0).max(2.0)))
                .border_2().border_dashed().border_color(chrome.accent)
                .into_any_element(),
        )
    }

    /// Up and Down in the editor move the caret between its lines, as Euro-Office's editor
    /// does. True when the key was taken (the caret moved, or stays on a one-line text).
    pub(crate) fn edit_vertical(&mut self, up: bool, extend: bool) -> bool {
        let lay = if self.bar_edit {
            self.bar_hit.borrow().as_ref().map(|h| h.layout.clone())
        } else {
            self.edit_hit.borrow().as_ref().map(|h| h.layout.clone())
        };
        let Some(lay) = lay else { return false };
        if let Some(to) = lay.vertical(self.input.cursor(), up) {
            self.input.move_to(to, extend);
        } else {
            // On the first or last line, the caret goes to the start or the end of the text
            let end = if up { 0 } else { self.input.text().len() };
            self.input.move_to(end, extend);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(c: char) -> f32 {
        if (c as u32) < 0x2E80 { 5.0 } else { 10.0 }
    }

    #[test]
    fn references_in_a_formula_get_euro_office_colours() {
        let t = "=A1+B2:C3+Sheet2!A1+$A$1+SUM(LOG10(D4),\"E5\")+'My Sheet'!F6";
        let refs = formula_refs(t);
        let got: Vec<(&str, usize)> = refs.iter().map(|r| (&t[r.range.clone()], r.color)).collect();
        assert_eq!(
            got,
            vec![("A1", 0), ("B2:C3", 1), ("Sheet2!A1", 2), ("$A$1", 0), ("D4", 3), ("'My Sheet'!F6", 4)]
        );
        assert_eq!(refs[2].sheet.as_deref(), Some("Sheet2"));
        assert_eq!(refs[1].b, Pos::new(2, 2));
        assert!(formula_refs("A1+B2").is_empty());
        let cols = formula_refs("=SUM(A:B)+1:2");
        assert_eq!(cols.len(), 2);
        assert_eq!(cols[0].b, Pos::new(LAST_ROW, 1));
    }

    #[test]
    fn one_line_until_a_line_break() {
        let l = Layout::new("ab\ncd", None, &w);
        assert_eq!(l.lines, vec![0..2, 3..5]);
        assert_eq!(l.caret(0), (0, 0.0));
        assert_eq!(l.caret(2), (0, 10.0));
        assert_eq!(l.caret(3), (1, 0.0));
        assert_eq!(l.width(), 10.0);
    }

    #[test]
    fn japanese_text_wraps_by_width_and_the_caret_follows() {
        // Each kana is 10 wide; 25 allows two per line
        let t = "あいうえお";
        let l = Layout::new(t, Some(25.0), &w);
        assert_eq!(l.lines.len(), 3);
        assert_eq!(l.lines[0], 0..6);
        // A position at a soft break is the start of the next line
        assert_eq!(l.caret(6), (1, 0.0));
        assert_eq!(l.caret(t.len()), (2, 10.0));
        assert_eq!(l.caret(3), (0, 10.0));
    }

    #[test]
    fn up_and_down_keep_the_column() {
        let l = Layout::new("あいうえお", Some(25.0), &w);
        // From the end of the third line (x = 10) up to the second line at x = 10
        let up = l.vertical(15, true).unwrap();
        assert_eq!(up, 9);
        assert_eq!(l.vertical(0, true), None);
        assert_eq!(l.vertical(15, false), None);
        assert_eq!(l.vertical(0, false), Some(6));
    }

    #[test]
    fn a_click_picks_the_nearest_boundary() {
        let l = Layout::new("abc", None, &w);
        assert_eq!(l.nearest(0, 6.0), 1);
        assert_eq!(l.nearest(0, 99.0), 3);
        assert_eq!(l.nearest(0, -4.0), 0);
        // A line below the last takes the last
        assert_eq!(l.nearest(5, 0.0), 0);
    }

    #[test]
    fn an_empty_text_has_one_line() {
        let l = Layout::new("", None, &w);
        assert_eq!(l.lines, vec![0..0]);
        assert_eq!(l.caret(0), (0, 0.0));
    }
}
