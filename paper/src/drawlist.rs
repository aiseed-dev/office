//! **The draw list as data** for drawers outside this program, such as the
//! Flet component (docs/design/drawlist.ja.adoc).
//!
//! The pages ([`Leaf`]) are turned into plain values: points (pt) from the
//! top left of the page with y growing downwards, one list of items in the
//! order the PDF draws them, and the fonts by name and file. The drawer only
//! draws what it is told where it is told; every position is worked out
//! here.

use crate::pdfw::{face_for, Leaf, InkPath, PathStep};
pub use serde_json;
use serde_json::{json, Value};

/// The shape of the draw list. It is 0.x and may change.
pub const VERSION: &str = "0.2";

/// A font handed to the draw list: the name cells use, where its file is,
/// and its bytes (to measure it and to pick the face a text falls back to).
pub struct FontFile {
    pub name: String,
    pub file: String,
    /// The face inside a collection (.ttc); 0 for a single font
    pub index: u32,
    pub data: Vec<u8>,
}

fn pt(mm: f32) -> f32 {
    mm * 72.0 / 25.4
}

/// Two decimals are well under a printer dot and keep the list small
fn r2(v: f32) -> f64 {
    ((v as f64) * 100.0).round() / 100.0
}

fn hex(c: (f32, f32, f32)) -> String {
    hex_str(Some(&crate::pdfw::to_hex(c)))
}

/// The colour as written on a piece (RRGGBB, with or without `#`)
fn hex_str(s: Option<&str>) -> String {
    match s {
        Some(h) => format!("#{}", h.trim_start_matches('#').to_uppercase()),
        None => "#000000".to_string(),
    }
}

/// Standard base64 (RFC 4648) for the picture bytes
pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

fn mime(data: &[u8]) -> &'static str {
    if data.starts_with(&[0xFF, 0xD8]) { "image/jpeg" } else { "image/png" }
}

/// What a clip does to the ink of a run
#[derive(PartialEq, Debug)]
enum Cut {
    /// The ink lies inside the clip: cutting changes nothing
    Nothing,
    /// The clip cuts through the ink
    Part,
    /// The ink lies outside the clip: nothing of the run shows
    All,
}

/// What `clip` ([x, y, w, h] in points from the top left of the page, y
/// down) does to the ink of a run. `x` and `base` are the run's start and
/// baseline in the same points. The ink box is the union of the glyph
/// bounding boxes, grown by `grow` on every side (synthesized bold strokes
/// outside the outline). A run without any ink is cut by no clip.
fn ink_cut(face: &ttf_parser::Face, offs: &crate::advance::Offsets, size: f64, tz: f32,
           grow: f64, x: f64, base: f64, clip: [f64; 4]) -> Cut {
    const TOL: f64 = 0.01;
    let em = face.units_per_em() as f64;
    let th = if tz > 0.0 { tz as f64 / 100.0 } else { 1.0 };
    let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for (g, start) in offs.glyphs.iter().zip(&offs.starts) {
        let Some(bb) = g.and_then(|g| face.glyph_bounding_box(g)) else { continue };
        x0 = x0.min(x + start + bb.x_min as f64 / em * size * th - grow);
        x1 = x1.max(x + start + bb.x_max as f64 / em * size * th + grow);
        y0 = y0.min(base - bb.y_max as f64 / em * size - grow);
        y1 = y1.max(base - bb.y_min as f64 / em * size + grow);
    }
    if x0 > x1 {
        return Cut::Nothing;
    }
    let [cx, cy, cw, ch] = clip;
    if x0 >= cx - TOL && x1 <= cx + cw + TOL && y0 >= cy - TOL && y1 <= cy + ch + TOL {
        Cut::Nothing
    } else if x1 <= cx || x0 >= cx + cw || y1 <= cy || y0 >= cy + ch {
        Cut::All
    } else {
        Cut::Part
    }
}

/// **The pages as a draw list.** `size_mm` is the page size for a page
/// that does not carry its own. Only the fonts some text is set in are
/// listed; a text's `font` is the index in `fonts`.
pub fn pages(pages: &[Leaf], size_mm: (f32, f32), fonts: &[FontFile]) -> Value {
    // `index` names the face in the file. The bytes are often that one face
    // already: `typeset::font::load` cuts it out of a collection. Read that
    // way first, since a collection's face 0 is another font; the index is
    // for bytes that are still the whole collection
    let faces: Vec<ttf_parser::Face> = fonts
        .iter()
        .filter_map(|f| {
            let whole = ttf_parser::fonts_in_collection(&f.data).is_some();
            ttf_parser::Face::parse(&f.data, if whole { f.index } else { 0 }).ok()
        })
        .collect();
    let usable = faces.len() == fonts.len() && !faces.is_empty();
    let face_of = |text: &str, want: u8| if usable { face_for(text, want, &faces) } else { 0 };
    let ascent = |i: usize| -> (f32, f32) {
        faces.get(i).map(|f| {
            let em = f.units_per_em() as f32;
            (f.ascender() as f32 / em, -(f.descender() as f32) / em)
        }).unwrap_or((0.88, 0.12))
    };
    let mut in_use = vec![false; fonts.len().max(1)];
    let mut out_pages = Vec::new();
    for page in pages {
        let (wmm, hmm) = page.size_mm.unwrap_or(size_mm);
        let h = pt(hmm);
        let y = |mm: f32| r2(h - pt(mm));
        let rect = |x: f32, y0: f32, w: f32, hh: f32| json!([r2(pt(x)), r2(h - pt(y0 + hh)), r2(pt(w)), r2(pt(hh))]);
        let mut items: Vec<Value> = Vec::new();
        if let Some(c) = page.bg {
            items.push(json!({"type": "fill", "rect": [0, 0, r2(pt(wmm)), r2(h)], "color": hex(c), "alpha": 1}));
        }
        // The watermark lies on the page colour, under everything else, as
        // the PDF draws it: its text stretched to its box and turned
        // (crate::watermark)
        if let (Some(w), Some(face)) = (&page.watermark, faces.first().filter(|_| usable)) {
            let look = crate::pdfw::watermark_of(page, wmm, hmm);
            if let Some(f) = crate::watermark::fit(&look, w, face) {
                in_use[0] = true;
                let (asc, _) = ascent(0);
                let base = h - pt(f.y_mm);
                let text: String = w.chars().filter(|c| face.glyph_index(*c).is_some()).collect();
                items.push(json!({"type": "text", "x": r2(pt(f.x_mm)), "baseline": r2(base),
                                  "top": r2(base - asc * f.size_pt), "text": text, "font": 0,
                                  "size": r2(f.size_pt), "width": 0, "color": hex(look.rgb),
                                  "bold": false, "rotation": r2(f.angle), "scale_x": r2(f.tz / 100.0),
                                  "alpha": r2(look.a)}));
            }
        }
        for f in &page.fills {
            items.push(json!({"type": "fill", "rect": rect(f.x_mm, f.y_mm, f.w_mm, f.h_mm),
                              "color": hex(f.rgb), "alpha": r2(f.a)}));
        }
        // Shapes, paths and pictures in the order of their z, as the PDF does
        let mut order: Vec<(i32, u8, usize)> = Vec::new();
        order.extend(page.polys.iter().enumerate().map(|(k, g)| (g.z, 0u8, k)));
        order.extend(page.paths.iter().enumerate().map(|(k, m)| (m.z, 1u8, k)));
        order.extend(page.images.iter().enumerate().map(|(k, im)| (im.z, 2u8, k)));
        order.sort_unstable();
        let d_of = |steps: &[PathStep]| -> Value {
            Value::Array(steps.iter().map(|s| match *s {
                PathStep::MoveTo(a, b) => json!(["M", r2(pt(a)), y(b)]),
                PathStep::LineTo(a, b) => json!(["L", r2(pt(a)), y(b)]),
                PathStep::CurveTo(a, b, c, d, e, f) => json!(["C", r2(pt(a)), y(b), r2(pt(c)), y(d), r2(pt(e)), y(f)]),
                PathStep::Close => json!(["Z"]),
            }).collect())
        };
        for (_, kind, k) in order {
            match kind {
                0 => {
                    let g = &page.polys[k];
                    if g.points.len() < 3 {
                        continue;
                    }
                    let mut d: Vec<Value> = Vec::new();
                    for (i, (a, b)) in g.points.iter().enumerate() {
                        d.push(json!([if i == 0 { "M" } else { "L" }, r2(pt(*a)), y(*b)]));
                    }
                    d.push(json!(["Z"]));
                    items.push(json!({"type": "path", "d": d, "fill": hex(g.rgb), "even_odd": false,
                                      "stroke": null, "width": 0, "dash": [], "alpha": r2(g.a), "clip": []}));
                }
                1 => {
                    let m: &InkPath = &page.paths[k];
                    if m.steps.is_empty() {
                        continue;
                    }
                    items.push(json!({
                        "type": "path", "d": d_of(&m.steps),
                        "fill": m.fill.map(hex), "even_odd": m.even_odd,
                        "stroke": m.stroke.map(hex),
                        "width": if m.stroke.is_some() { r2(pt(m.w_mm)) } else { 0.0 },
                        "dash": m.dash.iter().map(|v| r2(pt(*v))).collect::<Vec<_>>(),
                        "alpha": r2(m.a), "clip": d_of(&m.clip),
                    }));
                }
                _ => {
                    let im = &page.images[k];
                    let mut it = json!({"type": "image", "rect": rect(im.x_mm, im.y_mm, im.w_mm, im.h_mm),
                                        "mime": mime(&im.data), "base64": base64(&im.data)});
                    // The box to cut a stretched picture to (a:fillRect)
                    if let Some([cx0, cy0, cw, ch]) = im.clip {
                        it["clip"] = rect(cx0, cy0, cw, ch);
                    }
                    items.push(it);
                }
            }
        }
        let line = |r: &crate::pdfw::Rule| json!({
            "type": "line", "from": [r2(pt(r.x1_mm)), y(r.y1_mm)], "to": [r2(pt(r.x2_mm)), y(r.y2_mm)],
            "width": r2(pt(r.w_mm)), "color": hex(r.rgb), "alpha": r2(r.a),
            "dash": r.dash.as_deref().unwrap_or(&[]).iter().map(|v| r2(pt(*v))).collect::<Vec<_>>(),
        });
        items.extend(page.rules.iter().map(line));
        for p in &page.pieces {
            if let Some(hl) = &p.highlight {
                let h_mm = p.size_pt * 25.4 / 72.0;
                items.push(json!({"type": "fill", "rect": rect(p.x_mm, p.y_mm - h_mm * 0.22, p.w_mm, h_mm),
                                  "color": hex_str(Some(hl)), "alpha": 1}));
            }
        }
        for p in &page.pieces {
            let fi = face_of(&p.text, p.font);
            if let Some(u) = in_use.get_mut(fi) {
                *u = true;
            }
            let (asc, _) = ascent(fi);
            let base = h - pt(p.y_mm);
            let mut t = json!({
                "type": "text", "x": r2(pt(p.x_mm)), "baseline": r2(base),
                "top": r2(base - asc * p.size_pt), "text": p.text, "font": fi,
                "size": r2(p.size_pt), "width": r2(pt(p.w_mm)),
                "color": hex_str(p.color.as_deref()), "bold": p.bold,
            });
            let o = t.as_object_mut().expect("an object");
            if p.italic {
                o.insert("italic".into(), json!(true));
            }
            if p.rotation.abs() > 0.001 {
                // Degrees, turning left (counterclockwise) about (x, baseline)
                o.insert("rotation".into(), json!(r2(p.rotation)));
            }
            if p.tc_pt.abs() > 0.001 {
                o.insert("letter_spacing".into(), json!(r2(p.tc_pt)));
            }
            if p.tz > 0.0 && (p.tz - 100.0).abs() > 0.001 {
                o.insert("scale_x".into(), json!(r2(p.tz / 100.0)));
            }
            // Where each character starts, in points from `x` along the
            // baseline: letter spacing and horizontal scale are in it
            let palt = (usable && p.kana_palt).then(|| {
                // (the bytes are one face already, or a whole collection with the number in it)
                let whole = ttf_parser::fonts_in_collection(&fonts[fi].data).is_some();
                typeset::font::KanaPalt::from_data(&fonts[fi].data, if whole { fonts[fi].index } else { 0 })
            }).flatten();
            let offs = usable.then(|| crate::advance::offsets(&faces[fi], &p.text, p.size_pt, p.tc_pt, p.tz, palt.as_ref()));
            // The part of the page the text is cut to, [x, y, w, h] like a
            // fill. It is left out when the ink of an upright run lies inside
            // it, since the cut would change nothing; when unsure it stays.
            // A run whose ink lies outside it is not listed: nothing of it
            // shows (a long wrapped text in a low row gives hundreds of them).
            if let Some([cx0, cy0, cw, ch]) = p.clip {
                let plain = p.rotation.abs() <= 0.001 && !(p.italic && usable && !faces[fi].is_italic());
                let grow = if usable && p.bold && !faces[fi].is_bold() { p.size_pt as f64 / 60.0 } else { 0.0 };
                let clip = [pt(cx0) as f64, (h - pt(cy0 + ch)) as f64, pt(cw) as f64, pt(ch) as f64];
                let cut = match &offs {
                    Some(offs) if plain => ink_cut(&faces[fi], offs, p.size_pt as f64, p.tz, grow,
                                                   pt(p.x_mm) as f64, base as f64, clip),
                    _ => Cut::Part,
                };
                if cut == Cut::All {
                    continue;
                }
                if cut == Cut::Part {
                    let o = t.as_object_mut().expect("an object");
                    o.insert("clip".into(), rect(cx0, cy0, cw, ch));
                }
            }
            if let Some(offs) = &offs {
                let o = t.as_object_mut().expect("an object");
                o.insert("xs".into(), json!(offs.starts.iter().map(|v| r2(*v as f32)).collect::<Vec<_>>()));
            }
            items.push(t);
            // Underline and strike-through as lines, placed as the PDF does
            let (ul_at, ul_w) = crate::pdfw::underline_em(faces.get(fi));
            for (on, at, w) in [(p.underline, ul_at, ul_w), (p.strike, typeset::STRIKE_EM, 0.05)] {
                if !on || p.w_mm <= 0.0 {
                    continue;
                }
                let h_mm = p.size_pt * 25.4 / 72.0;
                let yy = y(p.y_mm + h_mm * at);
                items.push(json!({"type": "line", "from": [r2(pt(p.x_mm)), yy], "to": [r2(pt(p.x_mm + p.w_mm)), yy],
                                  "width": r2(pt(h_mm * w).max(0.3)), "color": hex_str(p.color.as_deref()),
                                  "alpha": 1, "dash": []}));
            }
        }
        items.extend(page.rules_top.iter().map(line));
        let spots: Vec<Value> = page.spots.iter().map(|s| json!({
            "key": s.key, "rect": rect(s.x_mm, s.y_mm, s.w_mm, s.h_mm),
        })).collect();
        out_pages.push(json!({"size": [r2(pt(wmm)), r2(h)], "items": items, "spots": spots}));
    }
    let fonts_out: Vec<Value> = fonts
        .iter()
        .enumerate()
        .filter(|(i, _)| in_use.get(*i).copied().unwrap_or(false))
        .map(|(i, f)| {
            let (a, d) = ascent(i);
            json!({"id": i, "name": f.name, "file": f.file, "index": f.index,
                   "ascent": r2(a * 1000.0) / 1000.0, "descent": r2(d * 1000.0) / 1000.0})
        })
        .collect();
    json!({"version": VERSION, "fonts": fonts_out, "pages": out_pages})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdfw::{Fill, Piece, Rule, Spot};

    /// The watermark comes right after the page colour, under the body,
    /// stretched and turned as the PDF draws it
    #[test]
    fn the_watermark_lies_under_the_body() {
        let (fam, _) = typeset::font::for_text(None, "見本".chars()).expect("face");
        let data = typeset::font::load(fam).expect("not loaded");
        let page = Leaf {
            size_mm: Some((210.0, 297.0)),
            bg: Some((1.0, 1.0, 1.0)),
            watermark: Some("見本".into()),
            fills: vec![Fill { x_mm: 0.0, y_mm: 0.0, w_mm: 10.0, h_mm: 10.0, ..Default::default() }],
            ..Default::default()
        };
        let fonts = [FontFile { name: "f".into(), file: String::new(), index: 0, data }];
        let v = pages(&[page], (210.0, 297.0), &fonts);
        let items = v["pages"][0]["items"].as_array().unwrap();
        let kinds: Vec<&str> = items.iter().map(|i| i["type"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["fill", "text", "fill"]);
        let w = &items[1];
        assert_eq!(w["rotation"].as_f64(), Some(45.0));
        assert_eq!(w["alpha"].as_f64(), Some(0.5));
        assert_eq!(w["color"], "#D8D8D8");
        assert!(w["scale_x"].as_f64().is_some());
    }

    /// Each text item gives where its characters start
    #[test]
    fn a_text_gives_the_start_of_each_character() {
        let (fam, _) = typeset::font::for_text(None, "見本".chars()).expect("face");
        let data = typeset::font::load(fam).expect("not loaded");
        let fonts = [FontFile { name: "f".into(), file: String::new(), index: 0, data }];
        let at = |tc: f32| {
            let page = Leaf {
                size_mm: Some((210.0, 297.0)),
                pieces: vec![Piece { x_mm: 10.0, y_mm: 100.0, size_pt: 10.0, text: "見本字".into(),
                                     tc_pt: tc, ..Default::default() }],
                ..Default::default()
            };
            let v = pages(&[page], (210.0, 297.0), &fonts);
            let xs = v["pages"][0]["items"][0]["xs"].as_array().unwrap().clone();
            xs.iter().map(|n| n.as_f64().unwrap()).collect::<Vec<_>>()
        };
        let (a, b) = (at(0.0), at(3.0));
        assert_eq!(a.len(), 3);
        assert_eq!(a[0], 0.0);
        assert!(a[1] > a[0] && a[2] > a[1]);
        assert!((b[1] - a[1] - 3.0).abs() < 0.02);
        assert!((b[2] - a[2] - 6.0).abs() < 0.03);
    }

    /// A font of a collection comes as the bytes of its one face, with the
    /// index it has in the file (MS PGothic is face 2 of msgothic.ttc). The
    /// list reads those bytes as face 0 and still gives `xs`
    #[test]
    fn a_face_cut_out_of_a_collection_is_read() {
        let (fam, _) = typeset::font::for_text(None, "見本".chars()).expect("face");
        let mut data = typeset::font::load(fam).expect("not loaded");
        if ttf_parser::fonts_in_collection(&data).is_some() {
            data = typeset::font::face_bytes(&data, fam.index).expect("one face");
        }
        let fonts = [FontFile { name: "f".into(), file: "c.ttc".into(), index: 2, data }];
        let page = Leaf {
            size_mm: Some((210.0, 297.0)),
            pieces: vec![Piece { x_mm: 50.0, y_mm: 100.0, size_pt: 20.0, text: "見本".into(), ..Default::default() }],
            ..Default::default()
        };
        let list = pages(&[page], (210.0, 297.0), &fonts);
        assert_eq!(list["pages"][0]["items"][0]["xs"].as_array().map(|a| a.len()), Some(2));
        assert_eq!(list["fonts"][0]["index"], 2);
    }

    /// A one-piece page with a clip box, for the clip tests
    fn clipped(rot: f32, clip: [f32; 4]) -> Value {
        let (fam, _) = typeset::font::for_text(None, "見本".chars()).expect("face");
        let data = typeset::font::load(fam).expect("not loaded");
        let fonts = [FontFile { name: "f".into(), file: String::new(), index: 0, data }];
        let page = Leaf {
            size_mm: Some((210.0, 297.0)),
            pieces: vec![Piece { x_mm: 50.0, y_mm: 100.0, size_pt: 20.0, text: "見本字".into(),
                                 rotation: rot, clip: Some(clip), ..Default::default() }],
            ..Default::default()
        };
        pages(&[page], (210.0, 297.0), &fonts)["pages"][0]["items"][0].clone()
    }

    /// Clip boxes in mm from the bottom left: the text is 20 pt (7 mm) high and
    /// about 21 mm wide, starting at x = 50 mm on the baseline y = 100 mm
    #[test]
    fn a_clip_that_cuts_no_ink_is_left_out() {
        assert!(clipped(0.0, [40.0, 90.0, 60.0, 30.0]).get("clip").is_none());
    }

    #[test]
    fn a_clip_narrower_than_the_run_stays() {
        assert!(clipped(0.0, [50.0, 90.0, 10.0, 30.0]).get("clip").is_some());
    }

    #[test]
    fn a_clip_lower_than_the_ink_stays() {
        assert!(clipped(0.0, [40.0, 98.0, 60.0, 5.0]).get("clip").is_some());
    }

    #[test]
    fn a_text_outside_its_clip_is_not_listed() {
        let (fam, _) = typeset::font::for_text(None, "見本".chars()).expect("face");
        let data = typeset::font::load(fam).expect("not loaded");
        let fonts = [FontFile { name: "f".into(), file: String::new(), index: 0, data }];
        let piece = |y_mm: f32| Piece { x_mm: 50.0, y_mm, w_mm: 21.0, size_pt: 20.0, text: "見本字".into(), underline: true,
                                        clip: Some([40.0, 90.0, 60.0, 30.0]), ..Default::default() };
        let page = Leaf { size_mm: Some((210.0, 297.0)), pieces: vec![piece(200.0), piece(100.0)],
                          ..Default::default() };
        let list = pages(&[page], (210.0, 297.0), &fonts);
        let items = list["pages"][0]["items"].as_array().expect("items");
        // The run at y = 200 mm lies above the clip (90 to 120 mm): neither
        // it nor its underline is listed. The run at y = 100 mm is.
        assert_eq!(items.iter().filter(|i| i["type"] == "text").count(), 1);
        assert_eq!(items.iter().filter(|i| i["type"] == "line").count(), 1);
    }

    #[test]
    fn a_turned_text_keeps_its_clip() {
        assert!(clipped(30.0, [40.0, 90.0, 60.0, 30.0]).get("clip").is_some());
    }

    /// Points from the top left, in the PDF's order, with the spots
    #[test]
    fn a_page_becomes_items_from_the_top_left() {
        let page = Leaf {
            size_mm: Some((210.0, 297.0)),
            // added last but drawn first, as in the PDF
            pieces: vec![Piece { x_mm: 25.4, y_mm: 297.0 - 25.4, size_pt: 10.0, text: "字".into(),
                                 w_mm: 10.0 * 25.4 / 72.0, ..Default::default() }],
            rules: vec![Rule { x1_mm: 0.0, y1_mm: 297.0, x2_mm: 25.4, y2_mm: 297.0, w_mm: 25.4 / 72.0,
                               dash: Some(vec![25.4 / 72.0 * 3.0, 25.4 / 72.0]), ..Default::default() }],
            fills: vec![Fill { x_mm: 0.0, y_mm: 297.0 - 25.4, w_mm: 25.4, h_mm: 25.4,
                               rgb: (1.0, 0.0, 0.0), ..Default::default() }],
            spots: vec![Spot { key: "0".into(), x_mm: 25.4, y_mm: 297.0 - 50.8, w_mm: 25.4, h_mm: 25.4 }],
            ..Default::default()
        };
        let v = pages(&[page], (210.0, 297.0), &[]);
        let p = &v["pages"][0];
        assert_eq!(p["size"], json!([595.28, 841.89]));
        let kinds: Vec<&str> = p["items"].as_array().unwrap().iter().map(|i| i["type"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["fill", "line", "text"]);
        assert_eq!(p["items"][0]["rect"], json!([0.0, 0.0, 72.0, 72.0]));
        assert_eq!(p["items"][0]["color"], "#FF0000");
        assert_eq!(p["items"][1]["from"], json!([0.0, 0.0]));
        assert_eq!(p["items"][1]["dash"], json!([3.0, 1.0]));
        let t = &p["items"][2];
        assert_eq!((t["x"].as_f64(), t["baseline"].as_f64()), (Some(72.0), Some(72.0)));
        assert!(t["top"].as_f64().unwrap() < 72.0, "the top is above the baseline");
        assert_eq!(t["width"].as_f64(), Some(10.0));
        assert_eq!(p["spots"][0]["rect"], json!([72.0, 72.0, 72.0, 72.0]));
    }

    #[test]
    fn base64_is_the_standard_one() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
    }
}
