//! **紙面を絵にする。**
//!
//! 2026-08-29 の依頼(DESIGN「チャートと vello の受け持ち」)。
//!
//! # 受け持ちの線
//!
//! **チャートの元は図形の模型のまま**です。ここは「出来上がった紙面
//! ([`crate::pdfw::Leaf`])を画素にする」だけを受け持ちます。
//!
//! * PDF は [`crate::pdfw`] がベクトルのまま書きます
//! * xlsx は本物の図形(prstGeom / custGeom)のまま書きます
//! * ここが作るのは**画素だけ** — 画面の下絵、回帰検査、PNG 書き出し
//!
//! チャートの元を絵にしてしまうと、PDF と xlsx のチャートまで画素に
//! 落ちます。だから絵にするのは末端の1箇所に閉じます。
//!
//! # 呼ぶ側は vello を知りません
//!
//! 裏は `vello_cpu` ですが、この層の外へ型は出しません。alpha の API が
//! 動いても、直す場所はこのファイルだけです。
//!
//! ```no_run
//! let leaf = paper::pdfw::Leaf::default();
//! let e = paper::raster::render_leaf(&leaf, 210.0, 297.0, 4.0);
//! std::fs::write("紙.png", e.png().unwrap()).unwrap();
//! ```

use crate::pdfw::Leaf;
use std::sync::Arc;
use vello_cpu::kurbo::{Affine, BezPath, Cap, Join, Point, Rect, Stroke};
use vello_cpu::peniko::color::{AlphaColor, Srgb};
use vello_cpu::peniko::{Blob, FontData, Gradient, ImageBrush, ImageQuality, ImageSampler};
use vello_cpu::{Glyph, ImageSource, Pixmap, RenderContext, Resources};

/// 出来上がった絵。**画素の並びと大きさ**だけを持ちます
pub struct E {
    /// 横の画素数
    pub w: u32,
    /// 縦の画素数
    pub h: u32,
    /// RGBA(透明度を掛けた形。1画素4バイト)
    pub rgba: Vec<u8>,
}

impl E {
    /// PNG にする。**書き出しと回帰検査**に使います
    pub fn png(&self) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, self.w, self.h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().map_err(|e| e.to_string())?;
        w.write_image_data(&self.rgba).map_err(|e| e.to_string())?;
        w.finish().map_err(|e| e.to_string())?;
        Ok(out)
    }

    /// **絵の指紋。** 回帰検査で「同じ入力なら同じ絵」を見るための物です。
    ///
    /// 画素を全部比べる代わりにこれを比べます。違えば画素を見に行きます。
    pub fn digest(&self) -> String {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in self.rgba.iter().chain(&self.w.to_le_bytes()).chain(&self.h.to_le_bytes()) {
            h ^= *b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        format!("{h:016x}")
    }
}

/// **紙面を絵にする。**
///
/// `w_mm` × `h_mm` が紙の大きさ、`scale` が 1mm 何画素か(4.0 なら
/// A4 が 840×1188 画素)。
///
/// **字は描きません。** 罫線・塗り・好きな形の塗り・紙の色だけです。
/// 字も描くなら [`render_with`] に書体を渡します。
pub fn render_leaf(leaf: &Leaf, w_mm: f32, h_mm: f32, scale: f32) -> E {
    render_with(leaf, w_mm, h_mm, scale, None)
}

/// **書体を渡して、字も描く。**
///
/// `font` は書体の実体(TTF / OTF / TTC のバイト列)です。
/// [`crate::pdfw`] が PDF に埋めるのと**同じ物**を渡してください —
/// 同じ書体で組んだ紙面を、同じ書体で描くためです。
///
/// 字形の番号は**その場で引きます**([`ttf_parser`])。pdfw が作る
/// サブセット後の番号とは別で、こちらは元の書体の番号です。絵は
/// 書体を丸ごと持っているので、番号を詰め直す必要がありません。
pub fn render_with(leaf: &Leaf, w_mm: f32, h_mm: f32, scale: f32, font: Option<&[u8]>) -> E {
    let fonts: Vec<&[u8]> = font.into_iter().collect();
    render_fonts(leaf, w_mm, h_mm, scale, &fonts)
}

/// **Any number of faces** (2026-09-08; the pair of the PDF's
/// `write_pages_fonts`). `Piece::font` names the face a piece is drawn in;
/// the first is the default.
///
/// Only the faces some text of this page is drawn in are made ready, and
/// each of those is copied once for the call. To draw many pages with the
/// same faces without copying them for each page, make [`Faces`] once and
/// call [`render_faces`]
pub fn render_fonts(leaf: &Leaf, w_mm: f32, h_mm: f32, scale: f32, fonts: &[&[u8]]) -> E {
    let mut made: Vec<Option<FontData>> = vec![None; fonts.len()];
    let mut fd = |i: usize| -> FontData {
        made[i].get_or_insert_with(|| FontData::new(Blob::new(Arc::new(fonts[i].to_vec())), 0)).clone()
    };
    render_inner(leaf, w_mm, h_mm, scale, fonts, &mut fd, None, true)
}

/// [`render_fonts`] without the paper, for a picture laid over something else: clear where nothing
/// is drawn, the colours straight (not multiplied by the alpha) as a PNG holds them
pub fn clear_picture(leaf: &Leaf, w_mm: f32, h_mm: f32, scale: f32, fonts: &[&[u8]]) -> E {
    let mut fd = |i: usize| FontData::new(Blob::new(Arc::new(fonts[i].to_vec())), 0);
    let mut e = render_inner(leaf, w_mm, h_mm, scale, fonts, &mut fd, None, false);
    for p in e.rgba.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    e
}

/// **Faces made ready to draw once**, for drawing many pages with them
/// ([`render_faces`]). A face of 10 to 30 MB (the CJK ones) was copied for
/// each page picture before
#[derive(Clone, Default)]
pub struct Faces {
    datas: Vec<FontData>,
}

impl Faces {
    /// Copies each face once
    pub fn new(fonts: &[&[u8]]) -> Faces {
        Faces { datas: fonts.iter().map(|d| FontData::new(Blob::new(Arc::new(d.to_vec())), 0)).collect() }
    }

    /// Shares faces the caller already holds, without copying them
    pub fn shared(fonts: Vec<Arc<Vec<u8>>>) -> Faces {
        Faces { datas: fonts.into_iter().map(|d| FontData::new(Blob::new(d), 0)).collect() }
    }

    pub fn len(&self) -> usize {
        self.datas.len()
    }

    /// The advance of `ch` in face `font`, in em; `None` when the face has no glyph for it. With
    /// `kana_palt` the kana take the `palt` values of the face
    pub fn advance_em(&self, font: usize, ch: char, kana_palt: bool) -> Option<f32> {
        let d = self.datas.get(font)?;
        let face = ttf_parser::Face::parse(d.data.data(), 0).ok()?;
        let gid = face.glyph_index(ch)?;
        let palt = kana_palt.then(|| typeset::font::KanaPalt::from_data(d.data.data(), 0)).flatten();
        let change = palt.map_or(0, |p| p.adjustment(ch).1);
        Some((i32::from(face.glyph_hor_advance(gid)?) + change) as f32 / face.units_per_em() as f32)
    }

    pub fn is_empty(&self) -> bool {
        self.datas.is_empty()
    }
}

/// [`render_fonts`] with faces made ready beforehand ([`Faces`]): nothing is
/// copied
pub fn render_faces(leaf: &Leaf, w_mm: f32, h_mm: f32, scale: f32, faces: &Faces) -> E {
    let fonts: Vec<&[u8]> = faces.datas.iter().map(|d| d.data.data()).collect();
    let mut fd = |i: usize| -> FontData { faces.datas[i].clone() };
    render_inner(leaf, w_mm, h_mm, scale, &fonts, &mut fd, None, true)
}

/// What a page draws, item by item: a hash of each and the box it covers (mm from the top
/// left), so that a page drawn again after a small edit draws only what changed
/// ([`render_again`])
pub struct Items {
    w_mm: f32,
    h_mm: f32,
    scale: f32,
    over_text: bool,
    bg: Option<(f32, f32, f32)>,
    /// Sorted by hash
    v: Vec<(u64, [f32; 4])>,
}

/// The items of a leaf made of letters, rules and fills only; `None` for a page with anything
/// else on it (pictures, shapes, a watermark, turned or clipped text, ink), which is drawn whole
pub fn items_of(leaf: &Leaf, w_mm: f32, h_mm: f32, scale: f32) -> Option<Items> {
    use std::hash::{Hash, Hasher};
    if !leaf.images.is_empty()
        || !leaf.polys.is_empty()
        || !leaf.paths.is_empty()
        || !leaf.rules_top.is_empty()
        || leaf.watermark.is_some()
        || leaf.watermark_look.is_some()
        || !leaf.spots.is_empty()
    {
        return None;
    }
    let bits = |h: &mut std::collections::hash_map::DefaultHasher, v: &[f32]| {
        for x in v {
            x.to_bits().hash(h);
        }
    };
    let mut v: Vec<(u64, [f32; 4])> = Vec::with_capacity(leaf.pieces.len() + leaf.rules.len() + leaf.fills.len());
    for p in &leaf.pieces {
        if p.rotation != 0.0 || p.clip.is_some() {
            return None;
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        0u8.hash(&mut h);
        p.z.hash(&mut h);
        bits(&mut h, &[p.x_mm, p.y_mm, p.size_pt, p.w_mm, p.tc_pt, p.tz]);
        p.text.hash(&mut h);
        p.color.hash(&mut h);
        p.highlight.hash(&mut h);
        (p.underline, p.strike, p.bold, p.italic, p.font).hash(&mut h);
        p.deco.hash(&mut h);
        v.push((h.finish(), piece_box(p, h_mm)));
    }
    for r in &leaf.rules {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        1u8.hash(&mut h);
        r.z.hash(&mut h);
        bits(&mut h, &[r.x1_mm, r.y1_mm, r.x2_mm, r.y2_mm, r.w_mm, r.rgb.0, r.rgb.1, r.rgb.2, r.a]);
        r.dash.as_ref().map(|d| d.iter().map(|x| x.to_bits()).collect::<Vec<_>>()).hash(&mut h);
        v.push((h.finish(), rule_box(r, h_mm)));
    }
    for f in &leaf.fills {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        2u8.hash(&mut h);
        f.z.hash(&mut h);
        bits(&mut h, &[f.x_mm, f.y_mm, f.w_mm, f.h_mm, f.rgb.0, f.rgb.1, f.rgb.2, f.a]);
        v.push((h.finish(), [f.x_mm, h_mm - f.y_mm - f.h_mm, f.x_mm + f.w_mm, h_mm - f.y_mm]));
    }
    v.sort_unstable_by_key(|x| x.0);
    Some(Items { w_mm, h_mm, scale, over_text: leaf.over_text, bg: leaf.bg, v })
}

/// The box a piece of text can reach: generous, so that a letter that overshoots its advance or
/// a line under the text is inside (x0, y0, x1, y1; mm from the top left)
fn piece_box(p: &crate::pdfw::Piece, h_mm: f32) -> [f32; 4] {
    let em = p.size_pt * 25.4 / 72.0;
    let base = h_mm - p.y_mm;
    [p.x_mm - em, base - 1.5 * em, p.x_mm + p.w_mm.max(0.0) * p.tz.max(100.0) / 100.0 + 2.0 * em, base + 0.7 * em]
}

fn rule_box(r: &crate::pdfw::Rule, h_mm: f32) -> [f32; 4] {
    let m = r.w_mm.max(0.05) + 0.5;
    let (ya, yb) = (h_mm - r.y1_mm, h_mm - r.y2_mm);
    [r.x1_mm.min(r.x2_mm) - m, ya.min(yb) - m, r.x1_mm.max(r.x2_mm) + m, ya.max(yb) + m]
}

/// A page drawn again after an edit, on its last picture (`prev`, as drawn from the leaf `old`
/// was made of: BGRA, like gpui keeps it). Only the box that holds the items that differ is drawn
/// again, and everything that touches it is drawn as in a whole page, so the pixels are the
/// ones a whole drawing gives. `None` when the pages cannot be compared or the part that
/// changed is most of the page: the page is drawn whole then
///
/// With `rows` (the stretch of the page that is looked at, in mm from its top), the part to
/// draw is cut to those rows: a key that shifts all the lines below it draws only what is in
/// the window and leaves the rest for later. The last answer says whether the picture is
/// complete; when it is not, the rows outside `rows` are as `prev` has them and the items are
/// not those of the picture, so the caller draws the page again from `prev` and `old`
#[allow(clippy::too_many_arguments)]
pub fn render_again(
    old: &Items,
    prev: &[u8],
    leaf: &Leaf,
    w_mm: f32,
    h_mm: f32,
    scale: f32,
    faces: &Faces,
    rows: Option<(f32, f32)>,
) -> Option<(Vec<u8>, Items, bool)> {
    let new = items_of(leaf, w_mm, h_mm, scale)?;
    if old.w_mm != new.w_mm || old.h_mm != new.h_mm || old.scale != new.scale || old.over_text != new.over_text || old.bg != new.bg {
        return None;
    }
    let (w, h) = (((w_mm * scale).round() as u16).max(1) as usize, ((h_mm * scale).round() as u16).max(1) as usize);
    if prev.len() != w * h * 4 {
        return None;
    }
    // The items that are in one page and not in the other
    let mut b: Option<[f32; 4]> = None;
    let mut grow = |r: &[f32; 4]| {
        b = Some(match b {
            None => *r,
            Some(o) => [o[0].min(r[0]), o[1].min(r[1]), o[2].max(r[2]), o[3].max(r[3])],
        });
    };
    let (mut i, mut j) = (0, 0);
    while i < old.v.len() || j < new.v.len() {
        match (old.v.get(i), new.v.get(j)) {
            (Some(a), Some(c)) if a.0 == c.0 => {
                i += 1;
                j += 1;
            }
            (Some(a), Some(c)) if a.0 < c.0 => {
                grow(&a.1);
                i += 1;
            }
            (Some(_), Some(c)) => {
                grow(&c.1);
                j += 1;
            }
            (Some(a), None) => {
                grow(&a.1);
                i += 1;
            }
            (None, Some(c)) => {
                grow(&c.1);
                j += 1;
            }
            (None, None) => break,
        }
    }
    let Some(b) = b else { return Some((prev.to_vec(), new, true)) };
    let px = |v: f32| v as f64 * scale as f64;
    let x0 = (px(b[0]).floor() - 2.0).max(0.0);
    let mut y0 = (px(b[1]).floor() - 2.0).max(0.0);
    let x1 = (px(b[2]).ceil() + 2.0).min(w as f64);
    let mut y1 = (px(b[3]).ceil() + 2.0).min(h as f64);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let mut complete = true;
    if let Some((top, bottom)) = rows {
        let (r0, r1) = ((px(top).floor() - 2.0).max(0.0), (px(bottom).ceil() + 2.0).min(h as f64));
        if r0 > y0 || r1 < y1 {
            complete = false;
            (y0, y1) = (y0.max(r0), y1.min(r1));
            // Nothing of what changed is in the rows
            if y1 <= y0 {
                return Some((prev.to_vec(), new, false));
            }
        }
    }
    if (x1 - x0) * (y1 - y0) > 0.9 * (w * h) as f64 {
        return None;
    }
    let region = [x0, y0, x1, y1];
    let fonts: Vec<&[u8]> = faces.datas.iter().map(|d| d.data.data()).collect();
    let mut fd = |i: usize| -> FontData { faces.datas[i].clone() };
    let e = render_inner(leaf, w_mm, h_mm, scale, &fonts, &mut fd, Some(region), true);
    if e.w as usize != w || e.h as usize != h {
        return None;
    }
    let mut out = prev.to_vec();
    let (xa, xb, ya, yb) = (x0 as usize, x1 as usize, y0 as usize, y1 as usize);
    for y in ya..yb {
        let at = (y * w + xa) * 4..(y * w + xb) * 4;
        let (dst, src) = (out[at.clone()].as_chunks_mut::<4>().0, e.rgba[at].as_chunks::<4>().0);
        for (d, s) in dst.iter_mut().zip(src) {
            *d = [s[2], s[1], s[0], s[3]];
        }
    }
    Some((out, new, complete))
}

thread_local! {
    static RESOURCES: std::cell::RefCell<Option<Resources>> = const { std::cell::RefCell::new(None) };
}

/// The drawing itself. `fd(i)` hands over face `i` ready for vello; it is
/// asked only for the faces some text is drawn in
fn render_inner(
    leaf: &Leaf,
    w_mm: f32,
    h_mm: f32,
    scale: f32,
    fonts: &[&[u8]],
    fd: &mut dyn FnMut(usize) -> FontData,
    // Only what touches this box (x0, y0, x1, y1 in pixels) is drawn; the pixels outside it are
    // left as the paper
    only: Option<[f64; 4]>,
    // Whether the paper is laid under the page; without it the page is clear where nothing is drawn
    laid: bool,
) -> E {
    // **四捨五入します。** 切り捨てると A4 の 150 dpi が 1754 でなく 1753
    // 画素になり、1画素足りません(297mm × 150 ÷ 25.4 = 1753.94)
    let (w, h) = ((w_mm * scale).round() as u16, (h_mm * scale).round() as u16);
    let (w, h) = (w.max(1), h.max(1));
    let mut lap = crate::timing::Lap::new("render");
    let mut cx = RenderContext::new(w, h);
    // mm を画素に。**y はそのまま下向き**です — Leaf は左下からの y で
    // 持っているので、写すときに紙の高さから引きます
    let mm = scale as f64;

    // **紙は必ず敷きます。** 敷かないと透明のままで、開く道具によっては
    // 黒く見えます(2026-08-29 に PDF と並べて気づきました)。
    // `bg` が無ければ白 — 紙は白い物です
    if laid {
        cx.set_paint(colour(leaf.bg.unwrap_or((1.0, 1.0, 1.0)), 1.0));
        cx.fill_rect(&Rect::new(0.0, 0.0, w as f64, h as f64));
    }

    // The glyph cache of the resources stays from one page to the next: a letter is turned
    // into an outline once, not once for each page picture that is drawn
    let mut res = RESOURCES.with(|r| r.take()).unwrap_or_default();
    // The watermark lies on the paper, under everything else, as the PDF
    // draws it ([`crate::watermark`])
    if let (Some(s), Some(data)) = (&leaf.watermark, fonts.first()) {
        let look = crate::pdfw::watermark_of(leaf, w_mm, h_mm);
        draw_watermark(&mut cx, &mut res, s, &look, h_mm, mm, data, fd);
    }

    // The same order as the PDF writer (`pdfw::write_pages_fonts`), so the
    // screen's pages and the PDF stack things alike: the paper colour, the
    // watermark, then the plain fills, free shapes, paths and pictures by
    // `(z, kind, index)` (a fill first at the same `z`, so a drawing behind
    // the text stays under the cell shading), then the rules, the
    // highlights, the text and the pen strokes
    // Layers as in the PDF writer ([`crate::pdfw::layers`]): the body and
    // what lies behind the text, then the drawings in front of the text,
    // each layer with its own lines and letters
    for &(z_lo, z_hi) in crate::pdfw::layers(leaf.over_text) {
        let mut order: Vec<(i32, u8, usize)> = Vec::new();
        let inz = |z: i32| (z_lo..=z_hi).contains(&z);
        let near = |b: [f32; 4]| -> bool {
            only.is_none_or(|r| (b[0] as f64 * mm) < r[2] && (b[2] as f64 * mm) > r[0] && (b[1] as f64 * mm) < r[3] && (b[3] as f64 * mm) > r[1])
        };
        order.extend(leaf.fills.iter().enumerate().filter(|(_, f)| inz(f.z) && near([f.x_mm, h_mm - f.y_mm - f.h_mm, f.x_mm + f.w_mm, h_mm - f.y_mm])).map(|(k, f)| (f.z, 0u8, k)));
        order.extend(leaf.polys.iter().enumerate().filter(|(_, g)| inz(g.z)).map(|(k, g)| (g.z, 1u8, k)));
        order.extend(leaf.paths.iter().enumerate().filter(|(_, m)| inz(m.z)).map(|(k, m)| (m.z, 2u8, k)));
        order.extend(leaf.images.iter().enumerate().filter(|(_, im)| inz(im.z)).map(|(k, im)| (im.z, 3u8, k)));
        // Rules join the z order, so a shape's outline is drawn after its own fill and
        // under a later shape's fill (as in the PDF writer)
        order.extend(leaf.rules.iter().enumerate().filter(|(_, r)| inz(r.z) && near(rule_box(r, h_mm))).map(|(k, r)| (r.z, 4u8, k)));
        order.sort_unstable();
        for (_, kind, k) in order {
            match kind {
                0 => {
                    let f = &leaf.fills[k];
                    cx.set_paint(colour(f.rgb, f.a));
                    let y = (h_mm - f.y_mm - f.h_mm) as f64 * mm;
                    cx.fill_rect(&Rect::new(
                        f.x_mm as f64 * mm,
                        y,
                        (f.x_mm + f.w_mm) as f64 * mm,
                        y + f.h_mm as f64 * mm,
                    ));
                }
                1 => {
                    let p = &leaf.polys[k];
                    if p.points.len() < 3 {
                        continue;
                    }
                    let mut path = BezPath::new();
                    let ten = |(x, y): (f32, f32)| Point::new(x as f64 * mm, (h_mm - y) as f64 * mm);
                    path.move_to(ten(p.points[0]));
                    for q in &p.points[1..] {
                        path.line_to(ten(*q));
                    }
                    path.close_path();
                    // A gradient piece: the same stops as the PDF's shading, and
                    // the end colours go on beyond the two ends (pad)
                    if let Some(g) = &p.grad {
                        let stops: Vec<(f32, AlphaColor<Srgb>)> = crate::pdfw::grad_stops_a(g)
                            .into_iter()
                            .map(|(t, c, a)| (t, colour(c, p.a * a)))
                            .collect();
                        match g.shape {
                            crate::pdfw::GradShape::Linear => {
                                cx.set_paint(Gradient::new_linear(ten(g.from), ten(g.to)).with_stops(&stops[..]));
                            }
                            crate::pdfw::GradShape::Radial { ax, ay } => {
                                // A unit circle at the origin, turned into the ellipse by the brush
                                // (the paper's y goes up and the screen's down, so the y of the
                                // vectors changes sign)
                                let c = ten(g.from);
                                cx.set_paint_transform(Affine::new([
                                    ax.0 as f64 * mm, -(ax.1 as f64) * mm,
                                    ay.0 as f64 * mm, -(ay.1 as f64) * mm,
                                    c.x, c.y,
                                ]));
                                cx.set_paint(Gradient::new_radial(Point::new(0.0, 0.0), 1.0).with_stops(&stops[..]));
                            }
                        }
                    } else {
                        cx.set_paint(colour(p.rgb, p.a));
                    }
                    cx.fill_path(&path);
                    cx.reset_paint_transform();
                }
                2 => add_path(&mut cx, &leaf.paths[k], h_mm, mm),
                4 => {
                    let r = &leaf.rules[k];
                    let mut path = BezPath::new();
                    path.move_to(Point::new(r.x1_mm as f64 * mm, (h_mm - r.y1_mm) as f64 * mm));
                    path.line_to(Point::new(r.x2_mm as f64 * mm, (h_mm - r.y2_mm) as f64 * mm));
                    let mut stroke = Stroke {
                        width: (r.w_mm.max(0.05) as f64 * mm).max(0.5),
                        join: Join::Miter,
                        start_cap: Cap::Butt,
                        end_cap: Cap::Butt,
                        ..Default::default()
                    };
                    // The dash pattern (mm), as the PDF draws it; the screen's shapes are
                    // drawn through here, so a dashed frame was solid on screen
                    if let Some(d) = &r.dash {
                        stroke = stroke.with_dashes(0.0, d.iter().map(|v| *v as f64 * mm));
                    }
                    cx.set_stroke(stroke);
                    cx.set_paint(colour(r.rgb, r.a));
                    cx.stroke_path(&path);
                }
                _ => place_picture(&mut cx, &leaf.images[k], h_mm, mm),
            }
        }


        // Highlighted text: the box the PDF fills, under the letters
        for p in leaf.pieces.iter().filter(|p| inz(p.z) && near(piece_box(p, h_mm))) {
            if let Some(c) = p.highlight.as_deref().and_then(crate::pdfw::highlight_rgb) {
                let hh = p.size_pt * 25.4 / 72.0;
                let y0 = p.y_mm - hh * 0.22;
                cx.set_paint(colour(c, 1.0));
                cx.fill_rect(&Rect::new(
                    p.x_mm as f64 * mm,
                    (h_mm - y0 - hh) as f64 * mm,
                    (p.x_mm + p.w_mm) as f64 * mm,
                    (h_mm - y0) as f64 * mm,
                ));
            }
        }

        lap.mark("fills+rules");
        // **字はいちばん上。** 塗りと罫線の後に置きます
        if !fonts.is_empty() {
            letters(&mut cx, &mut res, leaf, (z_lo, z_hi), h_mm, mm, fonts, fd, only);
        }
        lap.mark("glyphs");
    }

    // **字の上に引く線**(手描きのペン)。字を書いた後に引きます
    for r in &leaf.rules_top {
        let mut path = BezPath::new();
        path.move_to(Point::new(r.x1_mm as f64 * mm, (h_mm - r.y1_mm) as f64 * mm));
        path.line_to(Point::new(r.x2_mm as f64 * mm, (h_mm - r.y2_mm) as f64 * mm));
        cx.set_stroke(Stroke {
            width: (r.w_mm.max(0.05) as f64 * mm).max(0.5),
            join: Join::Round,
            start_cap: Cap::Round,
            end_cap: Cap::Round,
            ..Default::default()
        });
        cx.set_paint(colour(r.rgb, r.a));
        cx.stroke_path(&path);
    }
    cx.set_transform(Affine::IDENTITY);
    cx.flush();
    lap.mark("flush");
    let mut pix = Pixmap::new(w, h);
    cx.render(&mut pix, &mut res);
    RESOURCES.with(|r| r.replace(Some(res)));
    lap.mark("render");
    let e = E { w: w as u32, h: h as u32, rgba: pix.data_as_u8_slice().to_vec() };
    lap.mark("copy");
    e
}

/// 字を置く。**1つの `Piece` が1つの run** です(同じ大きさ・同じ色)
fn letters(
    cx: &mut RenderContext,
    res: &mut Resources,
    leaf: &Leaf,
    zr: (i32, i32),
    h_mm: f32,
    mm: f64,
    fonts: &[&[u8]],
    fd_of: &mut dyn FnMut(usize) -> FontData,
    only: Option<[f64; 4]>,
) {
    // The letters are drawn the way the PDF writer writes them
    // (`pdfw::write_pages_fonts`): the face that has every letter of the
    // piece (`face_for`), character spacing (Tc) and horizontal scale (Tz)
    // on the advances, rotation, italic shear for a face that is not
    // italic, bold stroked only on a face that is not bold, and the
    // underline and strikethrough lines. The pictures drew none of these,
    // and a run with spacing drifted off the caret (2026-09-29 review)
    let faces: Vec<Option<ttf_parser::Face<'_>>> =
        fonts.iter().map(|data| ttf_parser::Face::parse(data, 0).ok()).collect();
    let all: Option<Vec<ttf_parser::Face<'_>>> = faces.iter().cloned().collect();
    let pt_px = 25.4 / 72.0 * mm;
    for p in leaf.pieces.iter().filter(|p| (zr.0..=zr.1).contains(&p.z)) {
        if p.text.is_empty() {
            continue;
        }
        if let Some(r) = only {
            let b = piece_box(p, h_mm);
            if !((b[0] as f64 * mm) < r[2] && (b[2] as f64 * mm) > r[0] && (b[1] as f64 * mm) < r[3] && (b[3] as f64 * mm) > r[1]) {
                continue;
            }
        }
        let want = (p.font as usize).min(faces.len().saturating_sub(1));
        let fi = match &all {
            Some(ok) => crate::pdfw::face_for(&p.text, p.font, ok),
            None => want,
        };
        let Some(face) = faces.get(fi).and_then(|f| f.as_ref()) else { continue };
        // Text cut to a part of the page, as the PDF clips it
        if let Some([x0, y0, w, h]) = p.clip {
            let top = (h_mm - (y0 + h)) as f64 * mm;
            let r = Rect::new(x0 as f64 * mm, top, (x0 + w) as f64 * mm, top + h as f64 * mm);
            cx.push_clip_layer(&vello_cpu::kurbo::Shape::to_path(&r, 0.1));
        }
        let fd = fd_of(fi);
        let size = p.size_pt as f64 * pt_px;
        let th = if p.tz > 0.0 { p.tz as f64 / 100.0 } else { 1.0 };
        // The same offsets the draw list gives (PDF: tx = (w0 * Tfs + Tc) * Th)
        let palt = p.kana_palt.then(|| typeset::font::KanaPalt::from_data(fonts[fi], 0)).flatten();
        let offs = crate::advance::offsets(face, &p.text, p.size_pt, p.tc_pt, p.tz, palt.as_ref());
        let gs: Vec<Glyph> = offs
            .glyphs
            .iter()
            .zip(&offs.starts)
            .filter_map(|(gid, at)| {
                gid.map(|g| Glyph { id: g.0 as u32, x: (at * pt_px) as f32, y: 0.0 })
            })
            .collect();
        let (r, g, b) = p.color.as_deref().map(crate::pdfw::rgb).unwrap_or((0.0, 0.0, 0.0));
        if !gs.is_empty() {
            // `y_mm` is the baseline, from the bottom of the paper; the
            // rotation turns left (y goes down here, so it is negated)
            let at = Affine::translate((p.x_mm as f64 * mm, (h_mm - p.y_mm) as f64 * mm))
                * Affine::rotate(-(p.rotation as f64).to_radians());
            let sh = crate::pdfw::slant(face, p.italic) as f64;
            let per_glyph = Affine::new([th, 0.0, -sh, 1.0, 0.0, 0.0]);
            cx.set_transform(at);
            cx.set_paint(colour((r, g, b), 1.0));
            cx.glyph_run(res, &fd)
                .font_size(size as f32)
                .glyph_transform(per_glyph)
                .hint(false)
                .fill_glyphs(gs.clone().into_iter());
            // Bold on a face that is not bold: the outline stroked at a
            // thirtieth of the size, as the PDF's `Tr 2`
            if p.bold && !face.is_bold() {
                cx.set_stroke(Stroke { width: p.size_pt as f64 / 30.0 * pt_px, ..Default::default() });
                cx.glyph_run(res, &fd)
                    .font_size(size as f32)
                    .glyph_transform(per_glyph)
                    .hint(false)
                    .stroke_glyphs(gs.into_iter());
            }
            cx.set_transform(Affine::IDENTITY);
        }
        // Underline and strikethrough, the width of the piece
        for l in crate::pdfw::text_lines(p, crate::pdfw::underline_em(faces.get(fi).and_then(|f| f.as_ref()))) {
            let at = |(x, y): (f32, f32)| Point::new(x as f64 * mm, (h_mm - y) as f64 * mm);
            let mut path = BezPath::new();
            path.move_to(at(l.points[0][0]));
            if l.points.len() == 1 {
                path.line_to(at(l.points[0][1]));
            }
            for q in &l.points[1..] {
                path.curve_to(at(q[0]), at(q[1]), at(q[2]));
            }
            cx.set_stroke(Stroke {
                width: l.w_mm as f64 * mm,
                join: Join::Miter,
                start_cap: Cap::Butt,
                end_cap: Cap::Butt,
                dash_pattern: l.dash.iter().map(|d| *d as f64 * mm).collect(),
                ..Default::default()
            });
            cx.set_paint(colour(l.rgb.unwrap_or((r, g, b)), 1.0));
            cx.stroke_path(&path);
        }
        if p.clip.is_some() {
            cx.pop_layer();
        }
    }
}

/// **The watermark**: the text in the first face, stretched to fill its
/// box less the insets and turned, in its colour at its opacity (the same
/// [`crate::watermark::fit`] the PDF uses)
fn draw_watermark(
    cx: &mut RenderContext,
    res: &mut Resources,
    s: &str,
    look: &crate::watermark::Look,
    h_mm: f32,
    mm: f64,
    data: &[u8],
    fd: &mut dyn FnMut(usize) -> FontData,
) {
    let Ok(face) = ttf_parser::Face::parse(data, 0) else { return };
    let Some(f) = crate::watermark::fit(look, s, &face) else { return };
    let em = face.units_per_em() as f64;
    let size = f.size_pt as f64 * 25.4 / 72.0 * mm;
    let th = f.tz as f64 / 100.0;
    let mut line_ems = 0.0f64;
    let mut gs: Vec<Glyph> = Vec::with_capacity(s.chars().count());
    for ch in s.chars() {
        let Some(gid) = face.glyph_index(ch) else { continue };
        gs.push(Glyph { id: gid.0 as u32, x: line_ems as f32, y: 0.0 });
        line_ems += face.glyph_hor_advance(gid).unwrap_or(0) as f64 / em * size * th;
    }
    if gs.is_empty() {
        return;
    }
    // The start of the baseline, from the bottom of the paper; the turn is
    // counterclockwise with y up, so it is negated here where y goes down
    let at = Affine::translate((f.x_mm as f64 * mm, (h_mm - f.y_mm) as f64 * mm))
        * Affine::rotate(-(f.angle as f64).to_radians());
    cx.set_transform(at);
    cx.set_paint(colour(look.rgb, look.a));
    cx.glyph_run(res, &fd(0))
        .font_size(size as f32)
        .glyph_transform(Affine::new([th, 0.0, 0.0, 1.0, 0.0, 0.0]))
        .hint(false)
        .fill_glyphs(gs.into_iter());
    cx.set_transform(Affine::IDENTITY);
}

/// **絵を1枚はめる。** PNG / JPEG を解いて画素にし、紙の場所へ引き伸ばします
fn place_picture(cx: &mut RenderContext, im: &crate::pdfw::Image, h_mm: f32, mm: f64) {
    // **読めない絵は黙って飛ばします。** pdfw も同じで、数えて返す側が
    // 「読めない画像 N 件」と言います
    let Ok(dec) = image::load_from_memory(&im.data) else { return };
    let rgba = dec.to_rgba8();
    let (iw, ih) = (rgba.width(), rgba.height());
    if iw == 0 || ih == 0 || iw > u16::MAX as u32 || ih > u16::MAX as u32 {
        return;
    }
    // vello は**掛けた後の**画素(premultiplied)で持ちます
    let mut pm = Pixmap::new(iw as u16, ih as u16);
    {
        let buf = pm.data_as_u8_slice_mut();
        for (i, p) in rgba.pixels().enumerate() {
            let a = p.0[3] as u32;
            let k = i * 4;
            for j in 0..3 {
                buf[k + j] = ((p.0[j] as u32 * a + 127) / 255) as u8;
            }
            buf[k + 3] = p.0[3];
        }
    }
    // 紙の上の四角(左下からの mm を、上からの画素に直します)
    let x0 = im.x_mm as f64 * mm;
    let y0 = (h_mm - im.y_mm - im.h_mm) as f64 * mm;
    let (w, h) = (im.w_mm as f64 * mm, im.h_mm as f64 * mm);
    if !(w > 0.0 && h > 0.0) {
        return;
    }
    // The turn, then the outline of the shape the picture fills
    if !im.turn.is_none() {
        let (px, py) = im.pivot();
        let (px, py) = (px as f64 * mm, (h_mm - py) as f64 * mm);
        let flip = |f: bool| if f { -1.0 } else { 1.0 };
        cx.set_transform(
            Affine::translate((px, py))
                * Affine::rotate((im.turn.deg as f64).to_radians())
                * Affine::scale_non_uniform(flip(im.turn.flip_h), flip(im.turn.flip_v))
                * Affine::translate((-px, -py)),
        );
    }
    if let Some(w) = &im.within {
        cx.set_fill_rule(vello_cpu::peniko::Fill::NonZero);
        cx.push_clip_layer(&bez(&w.outline, h_mm, mm));
    }
    // 絵の画素の座標から紙の座標へ。**引き伸ばしは筆の側**で掛けます
    cx.set_paint_transform(
        Affine::translate((x0, y0)) * Affine::scale_non_uniform(w / iw as f64, h / ih as f64),
    );
    cx.set_paint(ImageBrush {
        image: ImageSource::Pixmap(Arc::new(pm)),
        sampler: ImageSampler { quality: ImageQuality::High, ..Default::default() },
    });
    // A picture stretched past its shape (a:fillRect) fills only the part
    // inside the shape's box; the brush keeps the whole picture's placement
    let mut r = Rect::new(x0, y0, x0 + w, y0 + h);
    if let Some([cx0, cy0, cw, ch]) = im.clip {
        let c = Rect::new(
            cx0 as f64 * mm,
            (h_mm - cy0 - ch) as f64 * mm,
            (cx0 + cw) as f64 * mm,
            (h_mm - cy0) as f64 * mm,
        );
        r = r.intersect(c);
    }
    if r.width() > 0.0 && r.height() > 0.0 {
        cx.fill_rect(&r);
    }
    cx.reset_paint_transform();
    if im.within.is_some() {
        cx.pop_layer();
    }
    cx.set_transform(Affine::IDENTITY);
}

/// The segments of a path in pixels of the picture
fn bez(steps: &[crate::pdfw::PathStep], h_mm: f32, mm: f64) -> BezPath {
    use crate::pdfw::PathStep;
    let at = |x: f32, y: f32| Point::new(x as f64 * mm, (h_mm - y) as f64 * mm);
    let mut path = BezPath::new();
    for s in steps {
        match *s {
            PathStep::MoveTo(x, y) => path.move_to(at(x, y)),
            PathStep::LineTo(x, y) => path.line_to(at(x, y)),
            PathStep::CurveTo(x1, y1, x2, y2, x, y) => path.curve_to(at(x1, y1), at(x2, y2), at(x, y)),
            PathStep::Close => path.close_path(),
        }
    }
    path
}

/// A path of lines and curves (`pdfw::InkPath`), filled and stroked as
/// `pdfw::write_path` writes it, cut to its clip shape when it has one
fn add_path(cx: &mut RenderContext, m: &crate::pdfw::InkPath, h_mm: f32, mm: f64) {
    use crate::pdfw::PathStep;
    use vello_cpu::peniko::Fill;
    if m.steps.is_empty() {
        return;
    }
    let bez = |steps: &[PathStep]| bez(steps, h_mm, mm);
    let clipped = !m.clip.is_empty();
    if clipped {
        cx.set_fill_rule(Fill::NonZero);
        cx.push_clip_layer(&bez(&m.clip));
    }
    let path = bez(&m.steps);
    if let Some(c) = m.fill {
        cx.set_fill_rule(if m.even_odd { Fill::EvenOdd } else { Fill::NonZero });
        cx.set_paint(colour(c, m.a));
        cx.fill_path(&path);
        cx.set_fill_rule(Fill::NonZero);
    }
    if let Some(c) = m.stroke {
        // The PDF's defaults: mitred joins and butt ends
        let mut stroke = Stroke {
            width: (m.w_mm.max(0.05) as f64 * mm).max(0.5),
            join: Join::Miter,
            start_cap: Cap::Butt,
            end_cap: Cap::Butt,
            ..Default::default()
        };
        if !m.dash.is_empty() {
            stroke = stroke.with_dashes(0.0, m.dash.iter().map(|v| *v as f64 * mm));
        }
        cx.set_stroke(stroke);
        cx.set_paint(colour(c, m.a));
        cx.stroke_path(&path);
    }
    if clipped {
        cx.pop_layer();
    }
}

/// 0〜1 の三つ組を色に
fn colour(c: (f32, f32, f32), a: f32) -> AlphaColor<Srgb> {
    AlphaColor::new([c.0, c.1, c.2, a])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdfw::{Fill, Poly, Rule};

    fn box_page() -> Leaf {
        Leaf {
            bg: Some((1.0, 1.0, 1.0)),
            fills: vec![Fill {
                x_mm: 10.0, y_mm: 10.0, w_mm: 30.0, h_mm: 20.0,
                rgb: (0.87, 0.92, 0.98),
                ..Default::default()
            }],
            rules: vec![Rule {
                x1_mm: 10.0, y1_mm: 10.0, x2_mm: 40.0, y2_mm: 10.0,
                w_mm: 0.3, rgb: (0.2, 0.4, 0.7),
                ..Default::default()
            }],
            polys: vec![Poly {
                points: vec![(50.0, 10.0), (70.0, 10.0), (60.0, 30.0)],
                rgb: (0.9, 0.5, 0.2),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    // A dashed rule is dashed in the picture too, as in the PDF (2026-09-24:
    // the screen drew the dashed frame of a text box as a solid line)
    #[test]
    fn a_dashed_rule_has_gaps() {
        let leaf = Leaf {
            bg: Some((1.0, 1.0, 1.0)),
            rules: vec![Rule {
                x1_mm: 0.0, y1_mm: 5.0, x2_mm: 40.0, y2_mm: 5.0,
                w_mm: 1.0, rgb: (0.0, 0.0, 0.0),
                // sysDash: 3 widths on, 1 off
                dash: Some(vec![3.0, 1.0]),
                ..Default::default()
            }],
            ..Default::default()
        };
        let e = render_leaf(&leaf, 40.0, 10.0, 4.0);
        let y = e.h / 2;
        let dark: Vec<bool> = (0..e.w)
            .map(|x| e.rgba[((y * e.w + x) * 4) as usize] < 128)
            .collect();
        let runs = dark.windows(2).filter(|w| w[0] && !w[1]).count();
        // 40mm of a 4mm pattern: about 10 dashes
        assert!((9..=11).contains(&runs), "{runs} dashes");
    }

    /// A gradient piece changes colour from its top to its bottom, as the
    /// PDF's shading does
    #[test]
    fn a_gradient_piece_changes_colour_along_its_line() {
        let leaf = Leaf {
            bg: Some((1.0, 1.0, 1.0)),
            polys: vec![Poly {
                points: vec![(0.0, 0.0), (40.0, 0.0), (40.0, 40.0), (0.0, 40.0)],
                rgb: (0.5, 0.5, 0.5),
                grad: Some(crate::pdfw::Grad {
                    from: (20.0, 40.0),
                    to: (20.0, 0.0),
                    stops: vec![(0.0, (1.0, 0.0, 0.0)), (1.0, (0.0, 0.0, 1.0))],
                    alphas: Vec::new(),
                    shape: crate::pdfw::GradShape::Linear,
                }),
                ..Default::default()
            }],
            ..Default::default()
        };
        let e = render_leaf(&leaf, 40.0, 40.0, 4.0);
        let px = |y: u32| {
            let i = ((y * e.w + e.w / 2) * 4) as usize;
            (e.rgba[i], e.rgba[i + 1], e.rgba[i + 2])
        };
        let (top, bottom) = (px(1), px(e.h - 2));
        assert!(top.0 > 240 && top.2 < 15, "top is not red: {top:?}");
        assert!(bottom.2 > 240 && bottom.0 < 15, "bottom is not blue: {bottom:?}");
        let mid = px(e.h / 2);
        assert!((100..160).contains(&mid.0) && (100..160).contains(&mid.2), "middle is not mixed: {mid:?}");
    }

    /// The path gradient of a cell goes out from its focus in rectangles, as on the paper: red
    /// at the middle, blue at the sides, mixed in between
    #[test]
    fn a_path_gradient_of_a_cell_is_painted_from_its_focus() {
        let g = book::Gradient {
            degree_c: 0,
            stops: vec![(0, "FF0000".into()), (1000, "0000FF".into())],
            path: Some("path".into()),
            alphas: Vec::new(),
            center: Some((500, 500)),
        };
        let leaf = crate::grid::cell_gradient_leaf(40.0, 20.0, &g);
        let e = render_leaf(&leaf, 40.0, 20.0, 4.0);
        let px = |x: u32, y: u32| {
            let i = ((y * e.w + x) * 4) as usize;
            (e.rgba[i], e.rgba[i + 1], e.rgba[i + 2])
        };
        // (the four wedges meet at the very middle; a few pixels off it the colour is the first one)
        let (centre, side, corner) = (px(e.w / 2 + 4, e.h / 2 + 2), px(e.w - 2, e.h / 2), px(e.w - 2, e.h - 2));
        assert!(centre.0 > 200 && centre.2 < 55, "the focus is not red: {centre:?}");
        assert!(side.2 > 235 && side.0 < 20, "the side is not blue: {side:?}");
        assert!(corner.2 > 235 && corner.0 < 20, "the corner is not blue: {corner:?}");
        let mid = px(e.w * 3 / 4, e.h / 2);
        assert!((90..170).contains(&mid.0) && (90..170).contains(&mid.2), "half way is not mixed: {mid:?}");
        // The focus at the top left corner: red there, blue at the far corner
        let g2 = book::Gradient { center: Some((0, 0)), ..g };
        let e = render_leaf(&crate::grid::cell_gradient_leaf(40.0, 20.0, &g2), 40.0, 20.0, 4.0);
        let px = |x: u32, y: u32| {
            let i = ((y * e.w + x) * 4) as usize;
            (e.rgba[i], e.rgba[i + 2])
        };
        let (near, far) = (px(2, 2), px(e.w - 2, e.h - 2));
        assert!(near.0 > 235 && far.1 > 235 && far.0 < 20, "near {near:?}, far {far:?}");
    }

    /// A radial gradient starts at its centre and goes out in an ellipse
    #[test]
    fn a_radial_gradient_goes_out_from_its_centre() {
        let leaf = Leaf {
            bg: Some((1.0, 1.0, 1.0)),
            polys: vec![Poly {
                points: vec![(0.0, 0.0), (40.0, 0.0), (40.0, 40.0), (0.0, 40.0)],
                rgb: (0.5, 0.5, 0.5),
                grad: Some(crate::pdfw::Grad {
                    from: (20.0, 20.0),
                    to: (20.0, 20.0),
                    stops: vec![(0.0, (1.0, 0.0, 0.0)), (1.0, (0.0, 0.0, 1.0))],
                    alphas: Vec::new(),
                    shape: crate::pdfw::GradShape::Radial { ax: (20.0, 0.0), ay: (0.0, 20.0) },
                }),
                ..Default::default()
            }],
            ..Default::default()
        };
        let e = render_leaf(&leaf, 40.0, 40.0, 4.0);
        let px = |x: u32, y: u32| {
            let i = ((y * e.w + x) * 4) as usize;
            (e.rgba[i], e.rgba[i + 1], e.rgba[i + 2])
        };
        let (centre, edge, corner) = (px(e.w / 2, e.h / 2), px(e.w - 2, e.h / 2), px(e.w - 2, e.h - 2));
        assert!(centre.0 > 240 && centre.2 < 15, "the centre is not red: {centre:?}");
        assert!(edge.2 > 240 && edge.0 < 15, "the edge is not blue: {edge:?}");
        assert!(corner.2 > 240 && corner.0 < 15, "past the circle the last colour goes on: {corner:?}");
        // Half way out it is mixed
        let mid = px(e.w * 3 / 4, e.h / 2);
        assert!((100..160).contains(&mid.0) && (100..160).contains(&mid.2), "not mixed: {mid:?}");
    }

    /// The opacity of the stops: a gradient from opaque red to clear red
    /// lets the white paper show at its clear end, as the PDF's soft mask does
    #[test]
    fn a_gradient_fades_with_the_opacity_of_its_stops() {
        let leaf = Leaf {
            bg: Some((1.0, 1.0, 1.0)),
            polys: vec![Poly {
                points: vec![(0.0, 0.0), (40.0, 0.0), (40.0, 40.0), (0.0, 40.0)],
                rgb: (0.5, 0.5, 0.5),
                grad: Some(crate::pdfw::Grad {
                    from: (20.0, 40.0),
                    to: (20.0, 0.0),
                    stops: vec![(0.0, (1.0, 0.0, 0.0)), (1.0, (1.0, 0.0, 0.0))],
                    alphas: vec![1.0, 0.0],
                    shape: crate::pdfw::GradShape::Linear,
                }),
                ..Default::default()
            }],
            ..Default::default()
        };
        let e = render_leaf(&leaf, 40.0, 40.0, 4.0);
        let px = |y: u32| {
            let i = ((y * e.w + e.w / 2) * 4) as usize;
            (e.rgba[i], e.rgba[i + 1], e.rgba[i + 2])
        };
        let (top, bottom) = (px(1), px(e.h - 2));
        assert!(top.1 < 15 && top.2 < 15, "the opaque end is not red: {top:?}");
        assert!(bottom.1 > 240 && bottom.2 > 240, "the clear end hides the paper: {bottom:?}");
    }

    /// 見本の絵。左半分が赤、右半分が青の PNG
    fn two_colour_png(w: u32, h: u32) -> Vec<u8> {
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..h {
            for x in 0..w {
                let c: [u8; 4] =
                    if x < w / 2 { [230, 40, 40, 255] } else { [40, 40, 230, 255] };
                rgba.extend_from_slice(&c);
            }
        }
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut wr = enc.write_header().expect("頭");
        wr.write_image_data(&rgba).expect("中身");
        wr.finish().expect("締め");
        out
    }

    /// The head of an arrow is drawn on the page, and in the SVG of the shape
    #[test]
    fn a_line_has_its_arrow_head() {
        let look = book::SheetShape {
            kind: "line".into(),
            line: Some("0000FF".into()),
            line_w: 6.0,
            width_px: 151.2,
            ends: book::ends::from_text("none triangle,lg,lg"),
            ..Default::default()
        };
        assert_eq!(look.to_svg().matches("<polygon").count(), 1);
        let sp = typeset::DocShape { page: 0, x_mm: 10.0, y_mm: 20.0, w_mm: 40.0, h_mm: 0.0, look, z: 0, boxed: None };
        let mut leaf = Leaf::default();
        crate::grid::doc_shapes(&mut leaf, &[sp], 40.0, &[]);
        let e = render_leaf(&leaf, 80.0, 40.0, 4.0);
        let blue = |x_mm: f32, y_mm: f32| {
            let i = ((y_mm * 4.0) as usize * 320 + (x_mm * 4.0) as usize) * 4;
            e.rgba[i] < 100 && e.rgba[i + 2] > 200
        };
        // 10.6mm long and wide, its tip on the end of the line
        assert!(blue(40.0, 24.0) && !blue(38.0, 24.0) && !blue(49.0, 24.0) && blue(20.0, 20.0));
        // Beside the tip the line does not show
        assert!(!blue(49.7, 20.8));
    }

    /// A picture that fills a shape is cut to the outline of the shape and turns with it
    #[test]
    fn a_photo_fill_is_cut_to_the_outline_of_its_shape() {
        let look = book::SheetShape {
            kind: "ellipse".into(),
            line: None,
            rot: 180.0,
            photo: Some(book::ShapePhoto { bytes: Arc::new(two_colour_png(20, 10)), at: [0.0, 0.0, 1.0, 1.0], clip: None, upright: false }),
            ..Default::default()
        };
        let sp = typeset::DocShape { page: 0, x_mm: 10.0, y_mm: 10.0, w_mm: 40.0, h_mm: 20.0, look, z: 0, boxed: None };
        let mut leaf = Leaf::default();
        crate::grid::doc_shapes(&mut leaf, std::slice::from_ref(&sp), 40.0, &[]);
        let e = render_leaf(&leaf, 80.0, 40.0, 4.0);
        let at = |x_mm: f32, y_mm: f32| {
            let i = ((y_mm * 4.0) as usize * 320 + (x_mm * 4.0) as usize) * 4;
            (e.rgba[i], e.rgba[i + 2])
        };
        assert!(at(15.0, 20.0).1 > 200 && at(15.0, 20.0).0 < 100, "the left half is the blue one after the turn: {:?}", at(15.0, 20.0));
        assert!(at(45.0, 20.0).0 > 200 && at(45.0, 20.0).1 < 100, "{:?}", at(45.0, 20.0));
        for (x, y) in [(11.0, 11.0), (49.0, 11.0), (11.0, 29.0), (49.0, 29.0)] {
            assert!(at(x, y).0 > 250 && at(x, y).1 > 250, "the corner {x},{y} is outside the ellipse: {:?}", at(x, y));
        }
        // One that stays upright fills the box around the turned shape
        let mut upright = sp.clone();
        upright.look.rot = 90.0;
        upright.look.photo.as_mut().unwrap().upright = true;
        let mut leaf = Leaf::default();
        crate::grid::doc_shapes(&mut leaf, &[upright], 40.0, &[]);
        let im = &leaf.images[0];
        assert!((im.w_mm - 20.0).abs() < 0.01 && (im.h_mm - 40.0).abs() < 0.01 && im.turn.is_none(), "{} {}", im.w_mm, im.h_mm);
    }

    /// **絵が紙の場所に出る。** 長く描かれておらず、紙には出るのに絵からは
    /// 黙って消えていました(2026-08-29)
    #[test]
    fn an_image_lands_where_the_paper_puts_it() {
        let leaf = Leaf {
            images: vec![crate::pdfw::Image {
                within: None,
                x_mm: 10.0,
                y_mm: 10.0,
                w_mm: 40.0,
                h_mm: 20.0,
                data: std::sync::Arc::new(two_colour_png(20, 10)),
                z: 0,
                clip: None,
                turn: Default::default(),
            }],
            ..Default::default()
        };
        let e = render_leaf(&leaf, 80.0, 40.0, 4.0);
        let colour = |x_mm: f32, y_mm: f32| -> (u8, u8, u8) {
            let (px, py) = ((x_mm * 4.0) as usize, ((40.0 - y_mm) * 4.0) as usize);
            let i = (py * 320 + px) * 4;
            (e.rgba[i], e.rgba[i + 1], e.rgba[i + 2])
        };
        // 絵の左寄り(15mm, 20mm)は赤、右寄り(45mm, 20mm)は青
        let (r, _, b) = colour(15.0, 20.0);
        assert!(r > 200 && b < 100, "絵の左が出ていない: {r},{b}");
        let (r, _, b) = colour(45.0, 20.0);
        assert!(b > 200 && r < 100, "絵の右が出ていない: {r},{b}");
        // 絵の外(60mm, 20mm)は白のまま — **引き伸ばしがはみ出していない**
        let (r, g, b) = colour(60.0, 20.0);
        assert!(r > 250 && g > 250 && b > 250, "絵が枠からはみ出した: {r},{g},{b}");
    }

    /// **Shapes, paths and pictures stack by `z`, as the PDF writes them.**
    /// The restaurant brochure's dark box with the logo sits above the
    /// photo; the screen drew every picture last and hid the box, while the
    /// PDF showed it as Word does (2026-09-27)
    #[test]
    fn things_stack_in_the_pdfs_order() {
        use crate::pdfw::{InkPath, PathStep};
        let leaf = Leaf {
            images: vec![crate::pdfw::Image {
                within: None,
                x_mm: 10.0,
                y_mm: 10.0,
                w_mm: 40.0,
                h_mm: 20.0,
                data: std::sync::Arc::new(two_colour_png(20, 10)),
                z: 1,
                clip: None,
                turn: Default::default(),
            }],
            // A dark box drawn after the picture, and a path under it
            polys: vec![Poly {
                points: vec![(12.0, 12.0), (20.0, 12.0), (20.0, 18.0), (12.0, 18.0)],
                rgb: (0.1, 0.1, 0.1),
                z: 2,
                ..Default::default()
            }],
            paths: vec![InkPath {
                steps: vec![
                    PathStep::MoveTo(60.0, 10.0),
                    PathStep::LineTo(70.0, 10.0),
                    PathStep::LineTo(70.0, 20.0),
                    PathStep::Close,
                ],
                fill: Some((0.0, 0.6, 0.0)),
                z: 0,
                ..Default::default()
            }],
            ..Default::default()
        };
        let e = render_leaf(&leaf, 80.0, 40.0, 4.0);
        let colour = |x_mm: f32, y_mm: f32| -> (u8, u8, u8) {
            let (px, py) = ((x_mm * 4.0) as usize, ((40.0 - y_mm) * 4.0) as usize);
            let i = (py * 320 + px) * 4;
            (e.rgba[i], e.rgba[i + 1], e.rgba[i + 2])
        };
        let (r, g, b) = colour(15.0, 15.0);
        assert!(r < 60 && g < 60 && b < 60, "the box went under the picture: {r},{g},{b}");
        let (r, g, b) = colour(68.0, 12.0);
        assert!(g > 120 && r < 60 && b < 60, "the path is not drawn: {r},{g},{b}");
    }

    /// **A highlight named by Word's colour name is drawn in that colour**
    /// (`w:highlight w:val="yellow"`, ECMA-376 17.18.40). The name was read
    /// as hexadecimal and came out black, hiding the letters (2026-09-29)
    #[test]
    fn a_named_highlight_has_its_colour() {
        let leaf = Leaf {
            pieces: vec![crate::pdfw::Piece {
                x_mm: 10.0,
                y_mm: 20.0,
                size_pt: 20.0,
                w_mm: 30.0,
                text: "a".into(),
                highlight: Some("yellow".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let e = render_leaf(&leaf, 80.0, 40.0, 4.0);
        let (px, py) = (20 * 4, ((40.0 - 22.0) * 4.0) as usize);
        let i = (py * 320 + px) * 4;
        let (r, g, b) = (e.rgba[i], e.rgba[i + 1], e.rgba[i + 2]);
        assert!(r > 240 && g > 240 && b < 30, "not yellow: {r},{g},{b}");
    }

    /// A drawing in front of the text (`z` from `FRONT`) covers the text
    /// layer, one behind it lies under it, and two in front keep the order
    /// of their `z` (ECMA-376 20.4.2.3). The highlight box stands for the
    /// text, which is drawn in the same layer
    #[test]
    fn a_drawing_in_front_of_the_text_covers_it_and_one_behind_does_not() {
        let at = |z_red: i32, z_blue: Option<i32>| {
            let mut leaf = Leaf {
                bg: Some((1.0, 1.0, 1.0)),
                pieces: vec![crate::pdfw::Piece {
                    x_mm: 10.0, y_mm: 20.0, size_pt: 20.0, w_mm: 30.0,
                    text: "a".into(), highlight: Some("yellow".into()),
                    ..Default::default()
                }],
                fills: vec![Fill { x_mm: 5.0, y_mm: 10.0, w_mm: 50.0, h_mm: 20.0, rgb: (1.0, 0.0, 0.0), z: z_red, ..Default::default() }],
                ..Default::default()
            };
            if let Some(z) = z_blue {
                leaf.fills.push(Fill { x_mm: 5.0, y_mm: 10.0, w_mm: 50.0, h_mm: 20.0, rgb: (0.0, 0.0, 1.0), z, ..Default::default() });
            }
            let e = render_leaf(&leaf, 80.0, 40.0, 4.0);
            let i = (((40.0 - 22.0) * 4.0) as usize * 320 + 20 * 4) * 4;
            (e.rgba[i], e.rgba[i + 1], e.rgba[i + 2])
        };
        let front = crate::pdfw::FRONT;
        let (r, g, b) = at(front, None);
        assert!(r > 240 && g < 30 && b < 30, "the front drawing does not cover the text: {r},{g},{b}");
        let (r, g, b) = at(-5, None);
        assert!(r > 240 && g > 240 && b < 30, "the drawing behind the text is not under it: {r},{g},{b}");
        let (r, g, b) = at(front + 128, Some(front + 256));
        assert!(b > 240 && r < 30, "the higher of two front drawings is not on top: {r},{g},{b}");
        let (r, g, b) = at(front + 256, Some(front + 128));
        assert!(r > 240 && b < 30 && g < 30, "the lower of two front drawings is on top: {r},{g},{b}");
    }

    /// A page drawn again after one line changed gives the pixels a whole drawing gives, and the
    /// changed line only is drawn (the rest is taken from the last picture)
    #[test]
    fn a_page_drawn_again_after_an_edit_is_the_page_drawn_whole() {
        let (fam, _) = typeset::font::for_text(None, "見本ab".chars()).expect("face");
        let bytes = typeset::font::load_arc(fam).expect("face bytes");
        let faces = Faces::shared(vec![bytes]);
        let line = |k: usize, text: &str| crate::pdfw::Piece {
            x_mm: 20.0, y_mm: 270.0 - 8.0 * k as f32, size_pt: 12.0, w_mm: 100.0, text: text.into(), ..Default::default()
        };
        let page = |third: &str| Leaf {
            bg: Some((1.0, 1.0, 1.0)),
            pieces: (0..30).map(|k| if k == 10 { line(k, third) } else { line(k, "見本の行 abc") }).collect(),
            rules: vec![crate::pdfw::Rule { x1_mm: 20.0, y1_mm: 100.0, x2_mm: 190.0, y2_mm: 100.0, w_mm: 0.3, ..Default::default() }],
            fills: vec![Fill { x_mm: 20.0, y_mm: 120.0, w_mm: 170.0, h_mm: 6.0, rgb: (0.9, 0.9, 0.5), ..Default::default() }],
            ..Default::default()
        };
        let (a, b) = (page("見本の行 abc"), page("見本の行 abcd 変わった"));
        let scale = 2.0;
        let first = render_faces(&a, 210.0, 297.0, scale, &faces);
        let mut bgra = first.rgba.clone();
        for p in bgra.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        let was = items_of(&a, 210.0, 297.0, scale).expect("items");
        let (again, _, complete) = render_again(&was, &bgra, &b, 210.0, 297.0, scale, &faces, None).expect("drawn again");
        assert!(complete);
        let mut whole = render_faces(&b, 210.0, 297.0, scale, &faces).rgba;
        for p in whole.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        assert!(again == whole, "the page drawn again differs from the page drawn whole");
        assert!(again != bgra, "nothing changed");
    }

    /// A line put in above the others moves all of them: drawn again for the rows in view only,
    /// those rows are the ones a whole drawing gives, the rest of the page is left as it was,
    /// and drawing the page again from the same picture and items gives the whole page
    #[test]
    fn a_page_drawn_again_for_the_rows_in_view_gives_those_rows_of_the_whole_page() {
        let (fam, _) = typeset::font::for_text(None, "見本ab".chars()).expect("face");
        let bytes = typeset::font::load_arc(fam).expect("face bytes");
        let faces = Faces::shared(vec![bytes]);
        let line = |k: usize, text: &str| crate::pdfw::Piece {
            x_mm: 20.0, y_mm: 280.0 - 7.0 * k as f32, size_pt: 12.0, w_mm: 100.0, text: text.into(), ..Default::default()
        };
        let page = |added: bool| Leaf {
            bg: Some((1.0, 1.0, 1.0)),
            pieces: (0..36)
                .map(|k| match (added, k) {
                    (true, 3) => line(k, "足した行"),
                    (true, k) if k > 3 => line(k, &format!("見本の行 {}", k - 1)),
                    (_, k) => line(k, &format!("見本の行 {k}")),
                })
                .collect(),
            ..Default::default()
        };
        let (a, b) = (page(false), page(true));
        let scale = 2.0;
        let bgra_of = |l: &Leaf| {
            let mut v = render_faces(l, 210.0, 297.0, scale, &faces).rgba;
            for p in v.as_chunks_mut::<4>().0 {
                p.swap(0, 2);
            }
            v
        };
        let (first, whole) = (bgra_of(&a), bgra_of(&b));
        let was = items_of(&a, 210.0, 297.0, scale).expect("items");
        // The rows from 90 mm to 150 mm of the page, from its top
        let (part, _, complete) = render_again(&was, &first, &b, 210.0, 297.0, scale, &faces, Some((90.0, 150.0))).expect("drawn");
        assert!(!complete, "a page that changed all the way down was said to be complete");
        let row = |v: &[u8], y: usize| v[y * 420 * 4..(y + 1) * 420 * 4].to_vec();
        for y in (90.0 * scale) as usize..(150.0 * scale) as usize {
            assert!(row(&part, y) == row(&whole, y), "row {y} in view differs from the whole page");
        }
        for y in (0..(86.0 * scale) as usize).chain((154.0 * scale) as usize..(297.0 * scale) as usize) {
            assert!(row(&part, y) == row(&first, y), "row {y} out of view was not left as it was");
        }
        // The page is then drawn again from the picture it was made on
        let (full, _, complete) = render_again(&was, &first, &b, 210.0, 297.0, scale, &faces, None).expect("drawn");
        assert!(complete && full == whole, "the page drawn again after the rows in view is not the whole page");
        // When everything that changed is in view, the picture is complete
        let (all, _, complete) = render_again(&was, &first, &b, 210.0, 297.0, scale, &faces, Some((0.0, 297.0))).expect("drawn");
        assert!(complete && all == whole);
    }

    /// **読めない絵は落とすが、他の物は描く。** 1枚のせいで紙面ごと消えない
    #[test]
    fn an_unreadable_image_does_not_take_the_page_with_it() {
        let mut leaf = box_page();
        leaf.images = vec![crate::pdfw::Image {
            within: None,
            x_mm: 10.0,
            y_mm: 10.0,
            w_mm: 20.0,
            h_mm: 10.0,
            data: std::sync::Arc::new("これは PNG ではありません".as_bytes().to_vec()),
            z: 0,
            clip: None,
            turn: Default::default(),
        }];
        let e = render_leaf(&leaf, 80.0, 40.0, 4.0);
        assert_eq!((e.w, e.h), (320, 160));
        // 三角の塗りは残っている
        let i = ((40.0 - 15.0) as usize * 4 * 320 + 60 * 4) * 4;
        assert!(e.rgba[i] > 200, "他の物まで消えた");
    }

    /// **透かしが出る。** 書体を渡したときだけです
    #[test]
    fn a_watermark_appears_only_with_a_font() {
        let leaf = Leaf { watermark: Some("見本".into()), ..Default::default() };
        let without = render_leaf(&leaf, 210.0, 297.0, 2.0);
        // **透かしの字が組める書体を選びます。** 既定の言語は機械の設定に
        // よるので(2026-08-30 から en が落ち先)、`for_document(None)` だと
        // 言語を設定していない機械で仮名の無い書体が返り、何も描かれません
        let (fam, _) = typeset::font::for_text(None, "見本".chars()).expect("書体");
        let data = typeset::font::load(fam).expect("読めない");
        let with_it = render_with(&leaf, 210.0, 297.0, 2.0, Some(&data));
        assert_ne!(without.digest(), with_it.digest(), "透かしが描かれていない");
        // 書体が無ければ紙は白のまま
        assert!(without.rgba.iter().all(|b| *b == 255), "字を描かないのに何か出た");
    }

    /// **The watermark lies under the fills, in its colour at its
    /// opacity**, as the PDF draws it and as Word does (a shape in the
    /// header is drawn before the body)
    #[test]
    fn the_watermark_lies_under_the_body() {
        let (fam, _) = typeset::font::for_text(None, "見本".chars()).expect("書体");
        let data = typeset::font::load(fam).expect("読めない");
        let look = crate::watermark::Look {
            w_mm: 180.0,
            h_mm: 90.0,
            cx_mm: 105.0,
            cy_mm: 148.5,
            rotation: 0.0,
            rgb: (1.0, 0.0, 0.0),
            a: 0.5,
        };
        let mut leaf = Leaf { watermark: Some("見本".into()), watermark_look: Some(look), ..Default::default() };
        let e = render_with(&leaf, 210.0, 297.0, 2.0, Some(&data));
        // The inked letters are the red at half opacity over white
        let red = e.rgba.chunks(4).filter(|p| p[0] > 250 && (120..136).contains(&p[1]) && (120..136).contains(&p[2])).count();
        assert!(red > 1000, "no half-opaque red: {red}");
        assert!(!e.rgba.chunks(4).any(|p| p[0] > 250 && p[1] < 100), "drawn opaque");
        // A black fill over the whole page hides it
        leaf.fills.push(crate::pdfw::Fill { z: 0, x_mm: 0.0, y_mm: 0.0, w_mm: 210.0, h_mm: 297.0, rgb: (0.0, 0.0, 0.0), a: 1.0 });
        let e = render_with(&leaf, 210.0, 297.0, 2.0, Some(&data));
        assert!(e.rgba.chunks(4).all(|p| p[0] < 5), "the watermark was drawn over a fill");
    }

    /// **絵が出る。** 紙の色で塗りつぶされ、置いた物の色が画素に現れます
    #[test]
    fn a_leaf_becomes_pixels() {
        let e = render_leaf(&box_page(), 80.0, 40.0, 4.0);
        assert_eq!((e.w, e.h), (320, 160), "大きさが違う");
        assert_eq!(e.rgba.len(), 320 * 160 * 4, "画素の数が合わない");
        // 塗りの真ん中(25mm, 20mm)は青みがかっている
        let colour = |x_mm: f32, y_mm: f32| -> (u8, u8, u8) {
            let (px, py) = ((x_mm * 4.0) as usize, ((40.0 - y_mm) * 4.0) as usize);
            let i = (py * 320 + px) * 4;
            (e.rgba[i], e.rgba[i + 1], e.rgba[i + 2])
        };
        let (r, g, b) = colour(25.0, 20.0);
        assert!(b > r && b > 200, "塗りが出ていない: {r},{g},{b}");
        // 三角の真ん中(60mm, 15mm)は橙
        let (r, g, b) = colour(60.0, 15.0);
        assert!(r > 200 && b < 100, "好きな形の塗りが出ていない: {r},{g},{b}");
        // 何も置いていない所は白
        let (r, g, b) = colour(78.0, 38.0);
        assert!(r > 250 && g > 250 && b > 250, "紙の色が出ていない: {r},{g},{b}");
    }

    /// **同じ入力なら同じ絵。** 回帰検査はこれに拠ります
    #[test]
    fn the_same_input_gives_the_same_picture() {
        let a = render_leaf(&box_page(), 80.0, 40.0, 4.0);
        let b = render_leaf(&box_page(), 80.0, 40.0, 4.0);
        assert_eq!(a.digest(), b.digest(), "同じ入力で絵が変わった");
        // 違う入力なら指紋も違う
        let mut c = box_page();
        c.fills[0].rgb = (0.2, 0.8, 0.3);
        assert_ne!(a.digest(), render_leaf(&c, 80.0, 40.0, 4.0).digest(), "色を変えても同じ指紋");
    }

    /// **Only the faces some text uses are made ready**, and faces made
    /// once ([`Faces`]) draw the same picture as the bytes passed each time
    #[test]
    fn only_the_faces_in_use_are_made_ready() {
        let (fam, _) = typeset::font::for_text(None, "あ".chars()).expect("書体");
        let data = typeset::font::load(fam).expect("読めない");
        let mut leaf = Leaf { bg: Some((1.0, 1.0, 1.0)), ..Default::default() };
        leaf.pieces.push(crate::pdfw::Piece {
            x_mm: 5.0,
            y_mm: 10.0,
            size_pt: 20.0,
            text: "あ".into(),
            font: 1,
            ..Default::default()
        });
        let fonts: Vec<&[u8]> = vec![&data, &data, &data];
        let mut asked = Vec::new();
        let mut fd = |i: usize| {
            asked.push(i);
            FontData::new(Blob::new(Arc::new(data.to_vec())), 0)
        };
        let a = render_inner(&leaf, 40.0, 20.0, 4.0, &fonts, &mut fd, None, true);
        asked.sort_unstable();
        asked.dedup();
        assert_eq!(asked, vec![1], "a face no text uses was made ready");
        let b = render_faces(&leaf, 40.0, 20.0, 4.0, &Faces::new(&fonts));
        let c = render_fonts(&leaf, 40.0, 20.0, 4.0, &fonts);
        assert_eq!(a.digest(), b.digest());
        assert_eq!(a.digest(), c.digest());
        let one = Arc::new(data.clone());
        let shared = Faces::shared(vec![one.clone(), one.clone(), one]);
        assert_eq!(a.digest(), render_faces(&leaf, 40.0, 20.0, 4.0, &shared).digest());
    }

    /// **字が出る。** 書体を渡したときだけです
    #[test]
    fn glyphs_appear_only_when_a_font_is_given() {
        // 出す字が組める書体を選びます(上の透かしの試験と同じ理由)
        let (fam, _) = typeset::font::for_text(None, "あ".chars()).expect("書体");
        let data = typeset::font::load(fam).expect("読めない");
        let mut leaf = Leaf { bg: Some((1.0, 1.0, 1.0)), ..Default::default() };
        leaf.pieces.push(crate::pdfw::Piece {
            x_mm: 5.0,
            y_mm: 10.0,
            size_pt: 20.0,
            text: "あ".into(),
            ..Default::default()
        });
        // 字の墨が乗った画素を数えます(白でない物)
        let dark_pixels = |e: &E| -> usize {
            e.rgba.chunks(4).filter(|p| p[0] < 200 && p[3] > 0).count()
        };
        let without = render_leaf(&leaf, 40.0, 20.0, 4.0);
        let with_it = render_with(&leaf, 40.0, 20.0, 4.0, Some(&data));
        assert_eq!(dark_pixels(&without), 0, "書体を渡していないのに字が出ている");
        assert!(dark_pixels(&with_it) > 50, "字が出ていない: 墨の画素 {}", dark_pixels(&with_it));
    }

    fn ja_font() -> Vec<u8> {
        let (fam, _) = typeset::font::for_text(None, "あ".chars()).expect("書体");
        typeset::font::load(fam).expect("読めない")
    }

    /// Dark pixels in a box of the picture (mm from the top left)
    fn ink_in(e: &E, scale: f32, x0: f32, x1: f32, y0: f32, y1: f32) -> usize {
        let w = e.w as usize;
        let mut n = 0;
        for y in (y0 * scale) as usize..(y1 * scale) as usize {
            for x in (x0 * scale) as usize..(x1 * scale) as usize {
                let i = (y * w + x) * 4;
                if e.rgba[i] < 128 {
                    n += 1;
                }
            }
        }
        n
    }

    /// **Underline and strikethrough are drawn as in the PDF**: a line the
    /// width of the piece. The pictures drew neither (2026-09-29 review)
    #[test]
    fn underline_and_strike_are_drawn() {
        let data = ja_font();
        let piece = |under: bool, strike: bool| Leaf {
            pieces: vec![crate::pdfw::Piece {
                x_mm: 5.0, y_mm: 10.0, size_pt: 20.0, w_mm: 30.0,
                text: "あ".into(), underline: under, strike, ..Default::default()
            }],
            ..Default::default()
        };
        // Past the letter (7mm wide), where only a line can be
        let (x0, x1) = (20.0, 34.0);
        let h = 20.0 * 25.4 / 72.0;
        let under_y = 20.0 - (10.0 + h * typeset::UNDERLINE_EM);
        let strike_y = 20.0 - (10.0 + h * typeset::STRIKE_EM);
        let plain = render_with(&piece(false, false), 40.0, 20.0, 4.0, Some(&data));
        let lined = render_with(&piece(true, true), 40.0, 20.0, 4.0, Some(&data));
        assert_eq!(ink_in(&plain, 4.0, x0, x1, 0.0, 20.0), 0);
        assert!(ink_in(&lined, 4.0, x0, x1, under_y - 0.5, under_y + 0.5) > 20, "no underline");
        assert!(ink_in(&lined, 4.0, x0, x1, strike_y - 0.5, strike_y + 0.5) > 20, "no strikethrough");
    }

    /// **Character spacing (`Tc`) moves the letters after each one**, as
    /// the layout placed them. It was ignored, so the letters drifted off
    /// the caret and selection
    #[test]
    fn character_spacing_moves_the_letters() {
        let data = ja_font();
        let piece = |tc: f32| Leaf {
            pieces: vec![crate::pdfw::Piece {
                x_mm: 2.0, y_mm: 10.0, size_pt: 20.0, w_mm: 30.0,
                text: "ああ".into(), tc_pt: tc, ..Default::default()
            }],
            ..Default::default()
        };
        let right_edge = |e: &E| -> usize {
            let w = e.w as usize;
            (0..w).rev().find(|&x| (0..e.h as usize).any(|y| e.rgba[(y * w + x) * 4] < 128)).unwrap_or(0)
        };
        let tight = render_with(&piece(0.0), 60.0, 20.0, 4.0, Some(&data));
        let wide = render_with(&piece(20.0), 60.0, 20.0, 4.0, Some(&data));
        // The second letter moves by 20pt = 7.06mm = 28px at 4px/mm
        let moved = right_edge(&wide) as i64 - right_edge(&tight) as i64;
        assert!((moved - 28).abs() <= 2, "moved {moved}px");
    }

    /// **A letter the named face lacks is drawn in the first face**, as the
    /// PDF writer does (`face_for`); it went missing on the pictures
    #[test]
    fn a_letter_the_face_lacks_comes_from_the_first_face() {
        let ja = ja_font();
        // A face on this machine without kana; none found, nothing to test
        let Some(latin) = typeset::font::list().iter().find_map(|f| {
            let d = typeset::font::load(f).ok()?;
            let face = ttf_parser::Face::parse(&d, 0).ok()?;
            (face.glyph_index('A').is_some() && face.glyph_index('あ').is_none()).then_some(d)
        }) else {
            return;
        };
        let leaf = Leaf {
            pieces: vec![crate::pdfw::Piece {
                x_mm: 5.0, y_mm: 10.0, size_pt: 20.0, w_mm: 8.0,
                text: "あ".into(), font: 1, ..Default::default()
            }],
            ..Default::default()
        };
        let e = render_fonts(&leaf, 40.0, 20.0, 4.0, &[&ja, &latin]);
        assert!(ink_in(&e, 4.0, 4.0, 14.0, 2.0, 12.0) > 30, "the letter is missing");
    }

    /// **紙は必ず白く敷きます。** 敷かないと透明のままで、開く道具に
    /// よっては黒く見えます(2026-08-29 に PDF と並べて気づきました)
    #[test]
    fn the_paper_is_always_opaque() {
        let e = render_leaf(&Leaf::default(), 20.0, 10.0, 4.0);
        let dark_pixels = e.rgba.chunks(4).find(|p| p[3] != 255);
        assert!(dark_pixels.is_none(), "透けている画素がある: {dark_pixels:?}");
        assert_eq!(&e.rgba[..4], &[255, 255, 255, 255], "紙が白くない");
    }

    /// PNG として読める物が出る
    #[test]
    fn it_writes_a_png() {
        let png = render_leaf(&box_page(), 40.0, 20.0, 4.0).png().expect("PNG");
        assert!(png.starts_with(&[0x89, b'P', b'N', b'G']), "PNG の頭が違う");
        let (w, h) = ops_image_px(&png).expect("大きさが読めない");
        assert_eq!((w, h), (160, 80), "PNG の大きさが違う");
    }

    /// PNG の頭から大きさを読む(試験のためだけ)
    fn ops_image_px(b: &[u8]) -> Option<(u32, u32)> {
        if b.len() < 24 {
            return None;
        }
        let n = |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        Some((n(16), n(20)))
    }
}
