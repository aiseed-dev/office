//! Italic text of the sheet in a font that has no italic face, or that lacks some of the letters.
//!
//! GPUI draws the upright letters for such a font. The print leans them
//! (`paper::pdfw::slant`), as Word does, so here they are drawn as a picture with
//! the same lean. The place and the width of the text stay those GPUI measures.

use gpui::{
    App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement, LayoutId,
    Pixels, RenderImage, SharedString, Style, Window, point, px, size,
};
use std::collections::HashMap;
use std::sync::Arc;
use ui::kanatext::Line;

/// Whether italic text in the font `name` has to be leaned here, and whether it has to be
/// thickened too. `None` when the family has an italic face.
fn made_look(name: Option<&str>, bold: bool) -> Option<bool> {
    let (fam, _) = typeset::font::for_document(name).ok()?;
    let face = typeset::font::face_for_weight(&fam.name, bold, true).unwrap_or(fam);
    (!face.italic).then_some(bold && !face.bold)
}

/// The family the letters `name` lacks are drawn in: the one the document's text takes for
/// Japanese next to that font. `None` when the font has Japanese letters itself.
pub(crate) fn stand_in(name: &str) -> Option<String> {
    thread_local! {
        static SEEN: std::cell::RefCell<HashMap<String, Option<String>>> = Default::default();
    }
    if let Some(v) = SEEN.with_borrow(|m| m.get(name).cloned()) {
        return v;
    }
    let v = (|| {
        let (own, _) = typeset::font::for_document(Some(name)).ok()?;
        let has = typeset::font::letters_of(&own.name).is_some_and(|l| l.has('あ') && l.has('漢'));
        let (other, _) = typeset::font::for_text(Some(name), "あ漢".chars()).ok()?;
        (!has && other.name != own.name).then(|| other.name.clone())
    })();
    SEEN.with_borrow_mut(|m| m.insert(name.to_string(), v.clone()));
    v
}

/// Whether the font `name` has no letter for `c`
fn lacks(name: &str, c: char) -> bool {
    !c.is_whitespace()
        && typeset::font::for_document(Some(name).filter(|n| !n.is_empty()))
            .ok()
            .and_then(|(f, _)| typeset::font::letters_of(&f.name))
            .is_some_and(|l| !l.has(c))
}

/// Whether text with this look is leaned here
pub(crate) fn leans(italic: bool, bold: bool, font: Option<&str>) -> bool {
    italic && made_look(font, bold).is_some()
}

/// The text of a cell or of a part of it. Italic text in a font without an italic face
/// leans; any other text is the plain text element.
pub(crate) fn text(s: impl Into<SharedString>, italic: bool, font: Option<&str>) -> gpui::AnyElement {
    let s: SharedString = s.into();
    // (a name marked by `Calc::draw_face` has its kana shaped with `palt`)
    let palt = font.is_some_and(typeset::font::has_palt_mark);
    let unmarked = font.map(typeset::font::without_palt_mark);
    let font = unmarked.as_deref();
    // (The weight is known only when the text is drawn)
    if italic
        && !s.is_empty()
        && (leans(true, false, font)
            || leans(true, true, font)
            || (!s.is_ascii() && font.is_some_and(|n| stand_in(n).is_some() && s.chars().any(|c| lacks(n, c)))))
    {
        return Slanted { text: s, font: font.unwrap_or_default().to_string(), palt }.into_any_element();
    }
    ui::kanatext::text(s, palt)
}

struct Slanted {
    text: SharedString,
    font: String,
    /// The kana are shaped with `palt`
    palt: bool,
}

impl IntoElement for Slanted {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for Slanted {
    type RequestLayoutState = Line;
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
    ) -> (LayoutId, Line) {
        let look = window.text_style();
        let run = look.to_run(self.text.len());
        let line = Line::shape(window, &self.text, look.font_size.to_pixels(window.rem_size()), &[run], self.palt);
        let mut style = Style::default();
        style.size = size(line.width.into(), window.line_height().into());
        style.flex_shrink = 0.0;
        (window.request_layout(style, [], cx), line)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Line,
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        line: &mut Line,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let look = window.text_style();
        let height = window.line_height();
        let bold = look.font_weight >= gpui::FontWeight::SEMIBOLD;
        let own = Some(self.font.as_str()).filter(|n| !n.is_empty());
        let other = own.and_then(stand_in);
        // The letters drawn here, by the font they are drawn in: those the font lacks, and its
        // own ones when it has no italic face. GPUI draws the rest
        let away: Vec<bool> = self.text.chars().map(|c| other.is_some() && lacks(&self.font, c)).collect();
        let mut parts: Vec<(&str, bool, bool)> = Vec::new();
        if let Some(thicken) = made_look(own, bold) {
            parts.push((&self.font, thicken, false));
        }
        if let Some(o) = other.as_deref().filter(|_| away.contains(&true)) {
            if let Some(thicken) = made_look(Some(o), bold) {
                parts.push((o, thicken, true));
            }
        }
        // The baseline, where GPUI puts it (`gpui::text_system::line::paint_line`)
        let base = (height - line.ascent - line.descent) / 2.0 + line.ascent;
        let k = window.scale_factor();
        let em = f32::from(line.font_size) * k;
        // Room for the letters that reach over their advance width
        let (left, right) = ((em * 0.5).ceil(), em * 0.8);
        let (up, down) = ((em * 1.2).ceil(), em * 0.5);
        let xs: Vec<f32> = self.text.char_indices().map(|(i, _)| f32::from(line.x_for_index(i)) * k).collect();
        let (w, h) = ((left + f32::from(line.width) * k + right).ceil(), (up + down).ceil());
        let c = gpui::Rgba::from(look.color);
        let at = point(
            window.pixel_snap(bounds.origin.x) - px(left / k),
            window.pixel_snap(bounds.origin.y + base) - px(up / k),
        );
        let place = Bounds::new(at, size(px(w / k), px(h / k)));
        let mut drawn: Vec<bool> = vec![false; away.len()];
        for (font, thicken, of_away) in parts {
            let letters: Vec<(char, f32)> =
                self.text.chars().zip(&xs).zip(&away).filter(|(_, a)| **a == of_away).map(|((c, x), _)| (c, *x)).collect();
            if let Some(p) = picture(&letters, font, bold, thicken, em, (left, up), (w, h), c, window) {
                let _ = window.paint_image(place, place, Default::default(), p, 0, false);
                drawn.iter_mut().zip(&away).filter(|(_, a)| **a == of_away).for_each(|(d, _)| *d = true);
            }
        }
        if !drawn.contains(&true) {
            line.paint(bounds.origin, height, window, cx);
            return;
        }
        if drawn.contains(&false) {
            // The letters GPUI draws, with those drawn above in no colour
            let mut runs: Vec<gpui::TextRun> = Vec::new();
            let mut last = None;
            for (ch, d) in self.text.chars().zip(&drawn) {
                if last == Some(*d) {
                    runs.last_mut().expect("a run").len += ch.len_utf8();
                    continue;
                }
                last = Some(*d);
                let mut run = look.to_run(ch.len_utf8());
                (run.underline, run.strikethrough) = (None, None);
                if *d {
                    run.color = gpui::transparent_black();
                }
                runs.push(run);
            }
            Line::shape(window, &self.text, line.font_size, &runs, self.palt).paint(bounds.origin, height, window, cx);
        }
        // The lines under and through the text stay straight. They are drawn as the lines of
        // the same text in no colour
        if look.underline.is_some() || look.strikethrough.is_some() {
            let mut run = look.to_run(self.text.len());
            let ink = Some(look.color);
            run.color = gpui::transparent_black();
            if let Some(u) = &mut run.underline {
                u.color = u.color.or(ink);
            }
            if let Some(s) = &mut run.strikethrough {
                s.color = s.color.or(ink);
            }
            Line::shape(window, &self.text, line.font_size, &[run], self.palt).paint(bounds.origin, height, window, cx);
        }
    }
}

/// Pictures of the text drawn lately. When the first map is full it becomes the second one,
/// and the pictures of the old second map leave the graphics memory.
#[derive(Default)]
struct Pictures {
    now: HashMap<String, Arc<RenderImage>>,
    before: HashMap<String, Arc<RenderImage>>,
}

const KEEP: usize = 1500;

thread_local! {
    static PICTURES: std::cell::RefCell<Pictures> = Default::default();
}

#[allow(clippy::too_many_arguments)]
fn picture(
    letters: &[(char, f32)],
    font: &str,
    bold: bool,
    thicken: bool,
    em: f32,
    origin: (f32, f32),
    size: (f32, f32),
    color: gpui::Rgba,
    window: &mut Window,
) -> Option<Arc<RenderImage>> {
    let ink = u32::from(color);
    let text: String = letters.iter().map(|l| l.0).collect();
    let first = letters.first().map_or(0.0, |l| l.1);
    let key = format!("{text}\u{1}{first:.1}\u{1}{font}\u{1}{bold}\u{1}{em:.2}\u{1}{:.0}\u{1}{ink:08x}", size.0);
    let hit = PICTURES.with_borrow_mut(|p| {
        p.now.get(&key).cloned().or_else(|| {
            let i = p.before.remove(&key)?;
            p.now.insert(key.clone(), i.clone());
            Some(i)
        })
    });
    if hit.is_some() {
        return hit;
    }
    let svg = svg_of(letters, thicken, em, origin, size, ink);
    let (w, h, mut pixels) = paper::svg::rgba_of_font(svg.as_bytes(), Some((font, bold, true)))?;
    // GPUI keeps blue first
    for p in pixels.chunks_exact_mut(4) {
        p.swap(0, 2);
    }
    let made = Arc::new(RenderImage::new(vec![image::Frame::new(image::RgbaImage::from_raw(w, h, pixels)?)]));
    let gone = PICTURES.with_borrow_mut(|p| {
        p.now.insert(key, made.clone());
        if p.now.len() <= KEEP {
            return HashMap::new();
        }
        let full = std::mem::take(&mut p.now);
        std::mem::replace(&mut p.before, full)
    });
    for (_, i) in gone {
        let _ = window.drop_image(i);
    }
    Some(made)
}

/// The letters as an SVG picture, each at its own x, leaning about the baseline
fn svg_of(text: &[(char, f32)], thicken: bool, em: f32, origin: (f32, f32), size: (f32, f32), ink: u32) -> String {
    let mut letters = String::new();
    for &(c, x) in text {
        if c.is_whitespace() || c.is_control() {
            continue;
        }
        letters.push_str(&format!("<text x=\"{x:.2}\">{}</text>", escape(c)));
    }
    let stroke = if thicken {
        // As thick as the print makes it (a thirtieth of the size)
        format!(" stroke=\"#{:06x}\" stroke-width=\"{:.3}\"", ink >> 8, em / 30.0)
    } else {
        String::new()
    };
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\"><g transform=\"matrix(1 0 {:.4} 1 {} {})\" \
         font-size=\"{em:.2}\" fill=\"#{:06x}\" opacity=\"{:.3}\"{stroke}>{letters}</g></svg>",
        size.0, size.1, -paper::pdfw::MADE_SLANT, origin.0, origin.1, ink >> 8, (ink & 0xFF) as f32 / 255.0,
    )
}

fn escape(c: char) -> String {
    match c {
        '<' => "&lt;".into(),
        '>' => "&gt;".into(),
        '&' => "&amp;".into(),
        c => c.to_string(),
    }
}

#[cfg(test)]
mod tests {
    /// A Latin font names the font its Japanese letters are drawn in; a Japanese one needs none
    #[test]
    fn a_latin_font_has_a_stand_in_for_japanese() {
        let latin = typeset::font::list().iter().find(|f| f.regular && f.latin && !f.han && typeset::font::letters_of(&f.name).is_some_and(|l| l.has('A') && !l.has('漢')));
        if let Some(f) = latin {
            assert!(super::lacks(&f.name, '漢') && !super::lacks(&f.name, 'A'));
            let other = super::stand_in(&f.name).expect("a font with Japanese letters");
            assert!(!super::lacks(&other, '漢'), "{other}");
        }
        let (ja, _) = typeset::font::for_text(None, "あ漢".chars()).expect("a Japanese font");
        assert_eq!(super::stand_in(&ja.name), None);
    }
}
