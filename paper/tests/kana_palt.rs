//! Kana of a proportional font that this machine lacks take the substitute face's `palt`, and
//! the PDF, the PNG and the draw list draw them at the widths the layout counted
//! (DESIGN.adoc, decided 2026-10-31). The tests skip where the substitute has no `palt`.

use typeset::font::{kana_palt_wanted, KanaPalt};

const UI: &str = "Meiryo UI";
// (no Latin letter right after a Japanese one: the automatic space between them is in the
// width of a piece)
const TEXT: &str = "テストトラック、漢字。ABC";

fn document(font: &str) -> typeset::Document {
    let mut d = typeset::adoc::parse(&format!("{TEXT}\n")).expect("adoc");
    d.font = Some(font.to_string());
    d
}

/// Whether this machine lacks the font and its substitute has `palt`
fn testable() -> bool {
    if !kana_palt_wanted(UI) {
        return false;
    }
    let Ok((family, _)) = typeset::font::for_document(Some(UI)) else { return false };
    let Ok(data) = typeset::font::load_arc(family) else { return false };
    KanaPalt::from_data(&data, 0).is_some()
}

struct Line {
    /// (letter, start and width in mm) of the body text
    letters: Vec<(char, f32, f32)>,
    fonts: Vec<Vec<u8>>,
    leaf: paper::pdfw::Leaf,
    size_mm: (f32, f32),
}

fn line(doc: &typeset::Document) -> Line {
    let pages = paper::doc_pages(doc, None).expect("pages");
    let fonts: Vec<Vec<u8>> = pages.fonts.into_iter().map(|(_, d)| d).collect();
    let leaf = pages.leaves.into_iter().next().expect("a page");
    let mut letters = Vec::new();
    for p in &leaf.pieces {
        let data = &fonts[usize::from(p.font)];
        let face = ttf_parser::Face::parse(data, 0).expect("face");
        let palt = p.kana_palt.then(|| KanaPalt::from_data(data, 0)).flatten();
        // Where the PNG and the draw list put each letter (a start includes the shift of the glyph)
        let offsets = paper::advance::offsets(&face, &p.text, p.size_pt, p.tc_pt, p.tz, palt.as_ref());
        let shift = |c: char| {
            let units = palt.as_ref().map_or(0, |q| q.adjustment(c).0);
            f64::from(units) / f64::from(face.units_per_em()) * f64::from(p.size_pt)
        };
        let origins: Vec<f64> = p.text.chars().zip(&offsets.starts).map(|(c, x)| x - shift(c)).chain([offsets.end]).collect();
        for (k, c) in p.text.chars().enumerate() {
            let mm = |pt: f64| (pt * 25.4 / 72.0) as f32;
            letters.push((c, p.x_mm + mm(origins[k]), mm(origins[k + 1] - origins[k])));
        }
    }
    let size_mm = (pages.paper.width_mm, pages.paper.height_mm);
    Line { letters, fonts, leaf, size_mm }
}

/// The advance of each letter in em, by the text size of the page
fn ems(l: &Line) -> Vec<(char, f32)> {
    let size = l.leaf.pieces[0].size_pt * 25.4 / 72.0;
    l.letters.iter().map(|(c, _, w)| (*c, w / size)).collect()
}

#[test]
fn kana_narrow_and_the_rest_stays() {
    if !testable() {
        return;
    }
    let got = ems(&line(&document(UI)));
    // The same substitute face under a name that is not in the list
    let (family, _) = typeset::font::for_document(Some(UI)).unwrap();
    let plain = ems(&line(&document(&family.name)));
    assert_eq!(got.len(), plain.len());
    for ((c, a), (_, b)) in got.iter().zip(&plain) {
        if "トッョ".contains(*c) {
            assert!(*a < 0.9 && *a < *b, "{c}: {a} {b}");
        } else if !typeset::font::is_kana(*c) {
            assert!((a - b).abs() < 0.01, "{c}: {a} {b}");
        }
    }
}

#[test]
fn a_font_that_is_not_in_the_list_is_unchanged() {
    let l = line(&document("Meiryo"));
    assert!(l.leaf.pieces.iter().all(|p| !p.kana_palt));
}

#[test]
fn an_odf_document_is_unchanged() {
    let mut d = document(UI);
    d.odf_source = true;
    assert!(line(&d).leaf.pieces.iter().all(|p| !p.kana_palt));
}

/// The layout places the letters where the PDF, the PNG and the draw list draw them
#[test]
fn the_width_laid_out_is_the_width_drawn() {
    if !testable() {
        return;
    }
    let d = document(UI);
    let l = line(&d);
    let mut end = 0.0f32;
    let mut at = 0;
    for p in &l.leaf.pieces {
        let drawn: f32 = l.letters[at..at + p.text.chars().count()].iter().map(|(_, _, w)| w).sum();
        at += p.text.chars().count();
        assert!((drawn - p.w_mm).abs() < 0.1, "{:?}: drawn {drawn}, laid out {}", p.text, p.w_mm);
        assert!(p.x_mm >= end - 0.05, "{:?} overlaps", p.text);
        end = p.x_mm + p.w_mm;
    }
    // The draw list places the letters there too
    let files: Vec<paper::drawlist::FontFile> = l
        .fonts
        .iter()
        .map(|d| paper::drawlist::FontFile { name: String::new(), file: String::new(), index: 0, data: d.clone() })
        .collect();
    let list = paper::drawlist::pages(std::slice::from_ref(&l.leaf), l.size_mm, &files).to_string();
    for p in &l.leaf.pieces {
        let width_pt = (p.w_mm * 72.0 / 25.4 * 100.0).round() / 100.0;
        assert!(list.contains(&format!("\"width\":{width_pt}")), "{width_pt}: {list}");
    }
    let data: Vec<&[u8]> = l.fonts.iter().map(Vec::as_slice).collect();
    let mut pdf = Vec::new();
    paper::pdfw::write_pages_fonts(std::slice::from_ref(&l.leaf), l.size_mm.0, l.size_mm.1, &data, &mut pdf).expect("pdf");
    assert!(pdf.starts_with(b"%PDF"));
}
