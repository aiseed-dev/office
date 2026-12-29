//! **Kana of a proportional font that this machine lacks, on the screen**: the text is shaped
//! with `palt` on its kana only, as the paper sets them (`typeset::font::kana_palt_wanted`,
//! DESIGN.adoc, decided 2026-10-31). Punctuation and brackets keep their full width.

use gpui::{
    App, Bounds, Element, ElementId, FontFeatures, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, Point, ShapedLine, SharedString, Style, TextAlign, TextRun, Window, point, px, size,
};
use std::ops::Range;
use std::sync::Arc;

/// `palt` alone: the paper does not kern with it
fn kana_features() -> FontFeatures {
    FontFeatures(Arc::new(vec![("palt".into(), 1), ("kern".into(), 0)]))
}

/// The stretches of `text` that are all kana or have none: (byte range, kana)
fn stretches(text: &str) -> Vec<(Range<usize>, bool)> {
    let mut out: Vec<(Range<usize>, bool)> = Vec::new();
    for (i, c) in text.char_indices() {
        let kana = typeset::font::is_kana(c);
        match out.last_mut() {
            Some((r, k)) if *k == kana => r.end = i + c.len_utf8(),
            _ => out.push((i..i + c.len_utf8(), kana)),
        }
    }
    out
}

/// The part of `runs` that covers the bytes of `range`
fn runs_of(runs: &[TextRun], range: &Range<usize>) -> Vec<TextRun> {
    let mut at = 0;
    let mut out = Vec::new();
    for r in runs {
        let (from, to) = (at.max(range.start), (at + r.len).min(range.end));
        at += r.len;
        if from < to {
            out.push(TextRun { len: to - from, ..r.clone() });
        }
    }
    out
}

/// **One line shaped for the screen.** With `palt` each stretch of kana is shaped apart from the
/// rest: GPUI's text system on Linux takes the features of the first letter for a whole word,
/// so runs alone would give `palt` to the punctuation that follows kana.
pub struct Line {
    /// (byte where the part starts, x where it starts, the part)
    parts: Vec<(usize, Pixels, ShapedLine)>,
    pub width: Pixels,
    pub ascent: Pixels,
    pub descent: Pixels,
    pub font_size: Pixels,
}

impl Line {
    pub fn shape(window: &Window, text: &str, font_size: Pixels, runs: &[TextRun], palt: bool) -> Line {
        let cut = if palt { stretches(text) } else { Vec::new() };
        let cut = if cut.is_empty() { vec![(0..text.len(), false)] } else { cut };
        let mut line = Line { parts: Vec::new(), width: px(0.0), ascent: px(0.0), descent: px(0.0), font_size };
        for (range, kana) in cut {
            let mut own = runs_of(runs, &range);
            if kana {
                own.iter_mut().for_each(|r| r.font.features = kana_features());
            }
            let part = window.text_system().shape_line(SharedString::from(text[range.clone()].to_string()), font_size, &own, None);
            line.ascent = line.ascent.max(part.ascent);
            line.descent = line.descent.max(part.descent);
            let x = line.width;
            line.width += part.width;
            line.parts.push((range.start, x, part));
        }
        line
    }

    /// Where the letter at byte `index` starts
    pub fn x_for_index(&self, index: usize) -> Pixels {
        let part = self.parts.iter().rev().find(|(start, ..)| *start <= index);
        part.map_or(px(0.0), |(start, x, l)| *x + l.x_for_index(index - start))
    }

    pub fn paint(&self, origin: Point<Pixels>, height: Pixels, window: &mut Window, cx: &mut App) {
        for (_, x, part) in &self.parts {
            let _ = part.paint(point(origin.x + *x, origin.y), height, TextAlign::Left, None, window, cx);
        }
    }
}

/// A text that does not wrap (a line feed still starts a new line). With `palt`, and only when
/// it has kana, the kana are shaped with `palt`; else it is the plain text element
pub fn text(s: impl Into<SharedString>, palt: bool) -> gpui::AnyElement {
    let s: SharedString = s.into();
    if palt && s.chars().any(typeset::font::is_kana) {
        KanaText(s).into_any_element()
    } else {
        s.into_any_element()
    }
}

struct KanaText(SharedString);

impl IntoElement for KanaText {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for KanaText {
    type RequestLayoutState = Vec<Line>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Vec<Line>) {
        let look = window.text_style();
        let font_size = look.font_size.to_pixels(window.rem_size());
        let lines: Vec<Line> =
            self.0.split('\n').map(|t| Line::shape(window, t, font_size, &[look.to_run(t.len())], true)).collect();
        let width = lines.iter().map(|l| l.width).fold(px(0.0), Pixels::max);
        let mut style = Style::default();
        style.size = size(width.into(), (window.line_height() * lines.len() as f32).into());
        style.flex_shrink = 0.0;
        (window.request_layout(style, [], cx), lines)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Vec<Line>,
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        lines: &mut Vec<Line>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let height = window.line_height();
        for (k, line) in lines.iter().enumerate() {
            let at = point(bounds.origin.x, bounds.origin.y + height * k as f32);
            line.paint(at, height, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kana_are_cut_from_the_punctuation_that_follows_them() {
        let text = "ショップ。AB";
        let cut: Vec<(&str, bool)> = stretches(text).into_iter().map(|(r, k)| (&text[r], k)).collect();
        assert_eq!(cut, [("ショップ", true), ("。AB", false)]);
        assert!(stretches("").is_empty());
    }
}
