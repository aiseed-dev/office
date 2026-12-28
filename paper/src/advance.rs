//! Where each character of a text run starts along its baseline.
//!
//! The PNG renderer (`raster::letters`) and the draw list (`drawlist`) both use this
//! one routine, so a drawer outside this program places every character
//! where the engine puts it in its own picture and PDF.

use ttf_parser::{Face, GlyphId};

/// The characters of a run, one entry per `char` of the text.
pub struct Offsets {
    /// The glyph of each character, `None` when the face has none
    pub glyphs: Vec<Option<GlyphId>>,
    /// The start of each character in points from the start of the run
    pub starts: Vec<f64>,
    /// The end of the run in points: the total advance
    pub end: f64,
}

/// Where each character of a run starts, from the run's start along its
/// baseline, in points. The rule is the PDF's: each glyph advances by
/// `(w0 * size + Tc) * Th`, where `Th` is `tz / 100` (`tz <= 0` means 100).
/// A character without a glyph starts at the current offset and does not
/// advance, as the PDF does with its default width of 0.
pub fn offsets(face: &Face, text: &str, size_pt: f32, tc_pt: f32, tz: f32) -> Offsets {
    let em = face.units_per_em() as f64;
    let th = if tz > 0.0 { tz as f64 / 100.0 } else { 1.0 };
    let (size, tc) = (size_pt as f64, tc_pt as f64);
    let mut glyphs = Vec::new();
    let mut starts = Vec::new();
    let mut at = 0.0f64;
    for ch in text.chars() {
        let gid = face.glyph_index(ch);
        glyphs.push(gid);
        starts.push(at);
        if let Some(gid) = gid {
            let adv = face.glyph_hor_advance(gid).unwrap_or(0) as f64;
            at += (adv / em * size + tc) * th;
        }
    }
    Offsets { glyphs, starts, end: at }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_face(text: &str, f: impl FnOnce(&Face)) {
        let (fam, _) = typeset::font::for_text(None, text.chars()).expect("face");
        let data = typeset::font::load(fam).expect("not loaded");
        let face = Face::parse(&data, 0).expect("parse");
        f(&face);
    }

    fn adv(face: &Face, ch: char, size: f64) -> f64 {
        let gid = face.glyph_index(ch).expect("glyph");
        face.glyph_hor_advance(gid).unwrap() as f64 / face.units_per_em() as f64 * size
    }

    #[test]
    fn plain_advances_add_up() {
        with_face("見本", |face| {
            let o = offsets(face, "見本", 10.0, 0.0, 0.0);
            assert_eq!(o.starts.len(), 2);
            assert_eq!(o.starts[0], 0.0);
            assert!((o.starts[1] - adv(face, '見', 10.0)).abs() < 1e-9);
            assert!((o.end - (adv(face, '見', 10.0) + adv(face, '本', 10.0))).abs() < 1e-9);
        });
    }

    #[test]
    fn letter_spacing_and_scale_apply_to_each_character() {
        with_face("見本", |face| {
            let o = offsets(face, "見本", 10.0, 2.0, 50.0);
            let first = (adv(face, '見', 10.0) + 2.0) * 0.5;
            assert!((o.starts[1] - first).abs() < 1e-9);
            assert!((o.end - first - (adv(face, '本', 10.0) + 2.0) * 0.5).abs() < 1e-9);
        });
    }

    #[test]
    fn a_character_without_a_glyph_does_not_advance() {
        with_face("見本", |face| {
            // U+10FFFF is not in any font
            let o = offsets(face, "見\u{10FFFF}本", 10.0, 2.0, 0.0);
            assert!(o.glyphs[1].is_none());
            assert_eq!(o.starts[1], o.starts[2]);
            assert!((o.starts[2] - (adv(face, '見', 10.0) + 2.0)).abs() < 1e-9);
        });
    }
}
