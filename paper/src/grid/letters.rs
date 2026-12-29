//! The text of a drawn shape on paper

use super::*;

/// Turns the pieces of text from number `from` on clockwise by `rot` degrees about a point
pub(super) fn turn_pieces(ink: &mut Ink, from: usize, (cx, cy): (f32, f32), rot: f32) {
    let (s, c) = rot.to_radians().sin_cos();
    for p in &mut ink.leaf.pieces[from..] {
        let (dx, dy) = (p.x_mm - cx, p.y_mm - cy);
        (p.x_mm, p.y_mm) = (cx + dx * c + dy * s, cy - dx * s + dy * c);
        p.rotation -= rot;
    }
}

/// The text of a shape whose box, not turned, has its top left corner at (x, y_top)
pub(super) fn shape_letters(ink: &mut Ink, sp: &book::SheetShape, (x, y_top): (f32, f32), (w, h): (f32, f32), scale: f32, (fonts, kana_palt): (&[String], bool)) {
    let Some(text) = &sp.text else { return };
    let font = sp.text_fmt.font.as_deref();
    let set = Letters {
        sp,
        text,
        scale,
        fonts,
        kana_palt,
        // The face of the shape's text in the list, and the one for the letters it lacks
        own: font.and_then(|n| fonts.iter().position(|x| x == n)).map_or(0, |k| k as u8),
        other: fonts.iter().position(|x| x.chars().eq([SHAPE_FACE])).map_or(0, |k| k as u8),
        ink_of: sp.text_fmt.color.as_deref().and_then(hex_rgb).unwrap_or((0.0, 0.0, 0.0)),
    };
    if sp.text_fmt.upright {
        set.upright(ink, (x, y_top), (w, h));
    } else if sp.text_fmt.vertical {
        // Text turned with its box (`<a:bodyPr vert="vert">`, ECMA-376 20.1.10.83): it is set in
        // a box as wide as the shape is high, and turned clockwise with it; the top of the lines
        // is at the right of the shape
        let mut flat = sp.clone();
        flat.text_fmt.vertical = false;
        let (l, r, tp, b) = sp.text_ins_mm(w, h);
        flat.text_fmt.ins_mm = (tp, b, r, l);
        // (the text rectangle of the form is in the insets now)
        flat.kind = "rect".into();
        let (cx, cy) = (x + w / 2.0, y_top - h / 2.0);
        let from = ink.leaf.pieces.len();
        shape_letters(ink, &flat, (cx - h / 2.0, cy + w / 2.0), (h, w), scale, (fonts, kana_palt));
        turn_pieces(ink, from, (cx, cy), 90.0);
    } else {
        set.lines(ink, (x, y_top), (w, h));
    }
}

/// The text of a shape and the faces it is drawn in (numbers in `fonts`)
struct Letters<'a> {
    sp: &'a book::SheetShape,
    text: &'a str,
    scale: f32,
    fonts: &'a [String],
    /// Whether the names may take `palt` widths (not an ods)
    kana_palt: bool,
    own: u8,
    other: u8,
    /// The colour of the text (black when the shape states none)
    ink_of: (f32, f32, f32),
}

impl Letters<'_> {
    /// Lines from left to right. They break at the line breaks and at the width of the box, whose
    /// insets the document gives (`<a:bodyPr lIns rIns tIns bIns>`)
    fn lines(&self, ink: &mut Ink, (x, y_top): (f32, f32), (w, h): (f32, f32)) {
        let scale = self.scale;
        let font = self.sp.text_fmt.font.as_deref();
        let adv = face_advance_palt(font, Some(self.fonts), self.kana_palt);
        let lay = shape_text_layout_with(self.sp, self.text, w, h, scale, &adv);
        for (g, sg) in lay.lines.iter().flat_map(|g| g.segs.iter().map(move |sg| (g, sg))) {
            if sg.text.trim_end_matches(' ').is_empty() && !sg.look.underline {
                continue;
            }
            let (pt, rise) = sg.look.drawn();
            let (pt, rise) = (pt * scale, rise * scale * 25.4 / 72.0);
            let c = sg.look.color.as_deref().and_then(hex_rgb).unwrap_or(self.ink_of);
            let name = sg.look.font.as_deref().or(font);
            let face = name.and_then(|n| self.face_of(n, &sg.look)).unwrap_or(self.own);
            // Letters the face lacks (Japanese in a Latin face) are pieces of their own in the
            // face for them (`SHAPE_FACE`): a piece is drawn in one face
            let has = |ch: char| name.map_or(ch.is_ascii() || self.other == 0, |n| typeset::font::family_has(n, ch));
            let chars: Vec<char> = sg.text.chars().collect();
            let mut px = x + sg.x_mm;
            for part in chars.chunk_by(|a, b| has(*a) == has(*b)) {
                let pw: f32 = part.iter().map(|ch| adv(&sg.look, *ch) * scale).sum();
                let face = if has(part[0]) { face } else { self.other };
                let part: String = part.iter().collect();
                let y = y_top - g.base_mm + rise;
                ink.text_styled(
                    &part, pt, px, y, c, sg.look.bold, face, pw, sg.look.underline, sg.look.strike, 0.0, sg.look.italic,
                );
                px += pw;
            }
        }
    }

    /// The bold or italic face when the list holds it, as `face_advance_in` measures
    fn face_of(&self, name: &str, look: &book::RunLook) -> Option<u8> {
        let heavy = typeset::font::weight_name(name, look.bold, look.italic);
        let at = |n: &str| self.fonts.iter().position(|x| x == n);
        at(&heavy).or_else(|| at(name)).map(|k| k as u8)
    }

    /// `vert="eaVert"` (ECMA-376 20.1.10.83): East Asian characters stay upright and run down in
    /// columns from right to left; other characters are turned 90 degrees
    fn upright(&self, ink: &mut Ink, (x, y_top): (f32, f32), (w, h): (f32, f32)) {
        let fmt = &self.sp.text_fmt;
        let pt = fmt.size_pt.unwrap_or(11.0) * self.scale;
        let em_mm = pt * 25.4 / 72.0;
        // The advance of one character: its size plus the character spacing
        let adv = em_mm + fmt.char_pt * self.scale * 25.4 / 72.0;
        let (_, ir, it, ib) = self.sp.text_ins_mm(w, h);
        let len = (h - it - ib).max(adv);
        let per_col = ((len / adv + 1e-3).floor() as usize).max(1);
        let pitch = match fmt.line_pt {
            Some(v) => v * self.scale * 25.4 / 72.0,
            None => em_mm * typeset::font::line_em(fmt.font.as_deref()).unwrap_or(1.25),
        };
        let looks = self.looks();
        let look = |k: usize| looks.get(k).copied().unwrap_or((self.ink_of, fmt.bold));
        // The number of the character in the text, and of the column
        let (mut at, mut col) = (0usize, 0usize);
        for para in self.text.split('\n') {
            let cs: Vec<char> = para.chars().collect();
            // (An empty paragraph has a column too)
            let chunks: Vec<&[char]> = if cs.is_empty() { vec![&cs[..]] } else { cs.chunks(per_col).collect() };
            for chunk in chunks {
                let cx = x + w - ir - pitch * (col as f32 + 0.5);
                let n = chunk.len() as f32;
                let (start, step) = match fmt.align {
                    book::HAlign::Center => ((len - n * adv) / 2.0, adv),
                    book::HAlign::Right => (len - n * adv, adv),
                    book::HAlign::Distribute if chunk.len() > 1 => (0.0, ((len - adv) / (n - 1.0)).max(adv)),
                    _ => (0.0, adv),
                };
                self.column(ink, chunk, |k| look(at + k), pt, cx, |k| y_top - it - start - step * k as f32);
                col += 1;
                at += chunk.len();
            }
            // (the end of the paragraph)
            at += 1;
        }
    }

    /// One column of upright text. `cx` is its middle and `top` the upper edge of each character
    fn column(
        &self,
        ink: &mut Ink,
        chars: &[char],
        look: impl Fn(usize) -> ((f32, f32, f32), bool),
        pt: f32,
        cx: f32,
        top: impl Fn(usize) -> f32,
    ) {
        let em_mm = pt * 25.4 / 72.0;
        // An upright character stands in a square cell of one em, not in a line box: its baseline
        // is 0.12 em above the cell's lower edge. The line box's `line_ascent_em` (1.17 em for MS
        // Mincho) put the column 0.27 em low (Word 365, 2026-12-16)
        let ascent = 1.0 - DESCENT_EM_DEFAULT;
        let mut i = 0;
        while i < chars.len() {
            let (c_of, bold) = look(i);
            // A run of ASCII letters and digits is turned as one piece (in one look), its middle
            // on the middle of the column
            let j = (i..chars.len())
                .find(|&k| !(chars[k].is_ascii() && chars[k] != ' ') || look(k) != look(i))
                .unwrap_or(chars.len());
            if j > i {
                let run: String = chars[i..j].iter().collect();
                let wide: f32 = run.chars().map(|_| 0.55 * em_mm).sum();
                let x = cx - em_mm * (0.5 - DESCENT_EM_DEFAULT);
                ink.text_styled(&run, pt, x, top(i), c_of, bold, self.own, wide, false, false, -90.0, false);
                i = j;
                continue;
            }
            let c = typeset::vertical_form(chars[i]);
            if c != ' ' && c != '\u{3000}' {
                ink.text_font(&c.to_string(), pt, cx - em_mm / 2.0, top(i) - em_mm * ascent, c_of, bold, self.face_for(c));
            }
            i += 1;
        }
    }

    /// The face for a character of upright text
    fn face_for(&self, ch: char) -> u8 {
        let lacks = match self.sp.text_fmt.font.as_deref() {
            Some(n) => !typeset::font::family_has(n, ch),
            None => !ch.is_ascii(),
        };
        if lacks { self.other } else { self.own }
    }

    /// The colour and the weight of each character of the text, from its run. Empty when the runs
    /// are not those of the text
    fn looks(&self) -> Vec<((f32, f32, f32), bool)> {
        let Some(paras) = self.sp.rich().filter(|p| book::paras_text(p) == *self.text) else { return Vec::new() };
        let mut out = Vec::new();
        for r in paras.iter().map(|p| &p.runs) {
            for r in r {
                let l = book::RunLook::of(&self.sp.text_fmt, r);
                let c = l.color.as_deref().and_then(hex_rgb).unwrap_or(self.ink_of);
                out.extend(r.text.chars().map(|_| (c, l.bold)));
            }
            // The end of the paragraph
            out.push((self.ink_of, false));
        }
        out
    }
}
