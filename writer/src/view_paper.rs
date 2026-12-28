//! What stands on the paper: drawings, pictures, shapes, the watermark and ink

use crate::*;

/// Where the paper is drawn: pixels for a millimetre, the stretch of the scroll that is made (mm),
/// the section that is shown (mm), and whether the pages are shown as pictures
#[derive(Clone, Copy)]
pub(crate) struct Shown {
    pub pxmm: f32,
    pub win_from: f32,
    pub win_to: f32,
    pub open_above: f32,
    pub open_below: f32,
    pub pics: bool,
}

impl Writer {
    /// The drawings and pictures of the page, where it is not shown as a picture
    pub(crate) fn paper_own_content(&mut self, mut paper: gpui::Div, shown: Shown) -> gpui::Div {
        let Shown { pxmm, open_above, open_below, pics, .. } = shown;
        // Shown as page pictures (src/pages.rs), the page's own content is in the picture
        if !pics {
            // The document's own drawings without text (page-wide bands, rules
            // under headings) and the pictures, in one order.
            //
            // A group draws its children in the order the file lists them, and
            // that order is the z order (ECMA-376 20.1.2.2.x). The print sorts
            // the same way: by z first, and within one z the shapes' fills
            // before the pictures. Everything the body makes carries 0, so a
            // band still goes under the body pictures (2026-09-20)
            let bands = self.foreign_images(pxmm, false);
            // (picture, box in px, z, the box to cut it to in px)
            let mut drawn_pictures: Vec<(std::sync::Arc<gpui::Image>, [f32; 4], i32, Option<[f32; 4]>)> = Vec::new();
            // The pictures that fill shapes, in the box of the shape
            type Photo = (std::sync::Arc<Vec<u8>>, [f32; 4], i32, Option<[f32; 4]>);
            let photos: Vec<Photo> = self
                .foreign
                .iter()
                .filter_map(|sp| {
                    let photo = sp.look.photo.as_ref()?;
                    let y0 = sp.y_mm + self.page_top(sp.page);
                    let x0 = sp.x_mm - self.left_at(y0);
                    let at = |[x, y, w, h]: [f32; 4]| [x0 + x * sp.w_mm, y0 + y * sp.h_mm, w * sp.w_mm, h * sp.h_mm];
                    Some((photo.bytes.clone(), at(photo.at), sp.z, photo.clip.map(at)))
                })
                .collect();
            for (bytes, [x, top, w_mm, h_mm], z, clip) in self
                .page
                .images
                .iter()
                .map(|(b, a, f)| {
                    // An inline picture stretched to its fill rectangle
                    // (a:fillRect) is drawn there and cut to its box
                    let [x, y, w, h] = *a;
                    match f {
                        Some([l, t, r, bo]) => (
                            b,
                            [x + w * l, y + h * t, w * (1.0 - l - r), h * (1.0 - t - bo)],
                            0i32,
                            Some(*a),
                        ),
                        None => (b, *a, 0i32, None),
                    }
                })
                .chain(self.page.float_images.iter().map(|f| (&f.bytes, f.rect, f.z, f.clip)))
                .chain(photos.iter().map(|(b, a, z, c)| (b, *a, *z, *c)))
            {
                let src = self.image_cache.entry(std::sync::Arc::as_ptr(bytes) as usize)
                    .or_insert_with(|| {
                        let format = match bytes.get(..4) {
                            Some([0x89, b'P', b'N', b'G']) => gpui::ImageFormat::Png,
                            Some([0xFF, 0xD8, ..]) => gpui::ImageFormat::Jpeg,
                            _ => gpui::ImageFormat::Png,
                        };
                        std::sync::Arc::new(gpui::Image::from_bytes(format, bytes.to_vec()))
                    })
                    .clone();
                let at = [
                    (self.left_at(top) + x) * pxmm,
                    top * pxmm,
                    w_mm * pxmm,
                    h_mm * pxmm,
                ];
                let clip = clip.map(|[cx0, ct, cw, ch]: [f32; 4]| {
                    [(self.left_at(top) + cx0) * pxmm, ct * pxmm, cw * pxmm, ch * pxmm]
                });
                drawn_pictures.push((src, at, z, clip));
            }
            let mut order: Vec<(i32, u8, usize)> =
                bands.iter().enumerate().map(|(k, (_, _, z))| (*z, 0u8, k)).collect();
            order.extend(drawn_pictures.iter().enumerate().map(|(k, (_, _, z, _))| (*z, 2u8, k)));
            order.sort_unstable();
            for (_, kind, k) in order {
                let (src, at, clip) = if kind == 0 {
                    (bands[k].0.clone(), bands[k].1, None)
                } else {
                    (drawn_pictures[k].0.clone(), drawn_pictures[k].1, drawn_pictures[k].3)
                };
                let top = clip.map_or(at[1], |c| c[1]);
                if top / pxmm < open_above - 0.01 || top / pxmm > open_below { continue; }
                paper = match clip {
                    // A picture stretched past its shape (a:fillRect) is cut to
                    // the shape's box
                    Some(c) => paper.child(
                        div().absolute().left(px(c[0])).top(px(c[1])).w(px(c[2])).h(px(c[3])).overflow_hidden().child(
                            gpui::img(src)
                                .absolute()
                                .left(px(at[0] - c[0]))
                                .top(px(at[1] - c[1]))
                                .w(px(at[2]))
                                .h(px(at[3])),
                        ),
                    ),
                    None => paper.child(
                        gpui::img(src).absolute().left(px(at[0])).top(px(at[1])).w(px(at[2])).h(px(at[3])),
                    ),
                };
            }

            // **セルの塗り**(組んだ紙の fills)。前は PDF だけが描き、画面は
            // 落としていた — 表スタイルの帯もセルの塗りも紙にだけ出ていた
            // (2026-09-04、的の順で writer の表にセルの塗りを入れて気づいた)。
            // 罫線と文字より先に敷く
            for (at, c) in &self.page.fills {
                let [x, y, w, h] = *at;
                paper = paper.child(div().absolute()
                    .left(px((self.left_at(y) + x) * pxmm)).top(px(y * pxmm))
                    .w(px(w * pxmm)).h(px(h * pxmm))
                    .bg(gpui::Rgba { r: hex(c, 0), g: hex(c, 1), b: hex(c, 2), a: 1.0 }));
            }

            // 表の罫線。紙面の座標をそのまま引く
            for r in &self.page.rules {
                let [x1, y1, x2, y2] = r.at;
                let lm = self.left_at(y1);
                let (x1, y1) = ((lm + x1) * pxmm, y1 * pxmm);
                let (x2, y2) = ((lm + x2) * pxmm, y2 * pxmm);
                // The width the rule carries, else the 0.5pt of an ordinary edge
                let w = if r.pt > 0.0 { (r.pt * 25.4 / 72.0) * pxmm } else { 1.0 };
                // The colour the border names; `auto` keeps the screen's grey
                let colour = match r.rgb {
                    Some(c) => gpui::Rgba {
                        r: c[0] as f32 / 255.0,
                        g: c[1] as f32 / 255.0,
                        b: c[2] as f32 / 255.0,
                        a: 1.0,
                    },
                    None => gpui::Rgba { r: 0.266, g: 0.294, b: 0.322, a: 1.0 },
                };
                paper = paper.child(div().absolute()
                    .left(px(x1.min(x2))).top(px(y1.min(y2)))
                    .w(px((x2 - x1).abs().max(w))).h(px((y2 - y1).abs().max(w)))
                    .bg(colour));
            }

            // 段落の背景色と囲み枠。行の下地として敷く(文字より下に来るよう先に描く)。
            // 元は `lay` が合成後の段落から控えた `para_deco`(テンプレートの背景も含む)
            {
                let deco = &self.para_deco;
                if !deco.is_empty() {
                    let (bx0, bx1) = (self.pg.left_mm, self.pg.w_mm - self.pg.right_mm);
                    for line in self.page.lines.iter().filter(|l| l.from_body) {
                        let Some((r, shade, boxed)) = deco
                            .iter()
                            .find(|(r, ..)| r.start <= line.byte0 && line.byte0 <= r.end)
                            .map(|(r, sh, b)| (r.clone(), sh.clone(), *b))
                        else {
                            continue;
                        };
                        let band_top = (line.y_mm - LINE_MM * 0.75) * pxmm;
                        let band_h = LINE_MM * pxmm;
                        if let Some(c) = &shade {
                            paper = paper.child(div().absolute()
                                .left(px(bx0 * pxmm)).top(px(band_top))
                                .w(px((bx1 - bx0) * pxmm)).h(px(band_h))
                                .bg(gpui::Rgba {
                                    r: hex(c, 0), g: hex(c, 1), b: hex(c, 2), a: 1.0,
                                }));
                        }
                        if boxed {
                            let ink = rgb(0x444B52);
                            for x in [bx0, bx1] {
                                paper = paper.child(div().absolute()
                                    .left(px(x * pxmm)).top(px(band_top))
                                    .w(px(1.0)).h(px(band_h)).bg(ink));
                            }
                            if line.byte0 == r.start {
                                paper = paper.child(div().absolute()
                                    .left(px(bx0 * pxmm)).top(px(band_top))
                                    .w(px((bx1 - bx0) * pxmm)).h(px(1.0)).bg(ink));
                            }
                            if line.byte_end() >= r.end {
                                paper = paper.child(div().absolute()
                                    .left(px(bx0 * pxmm)).top(px(band_top + band_h))
                                    .w(px((bx1 - bx0) * pxmm)).h(px(1.0)).bg(ink));
                            }
                        }
                    }
                }
            }
        }
        paper
    }

    /// The lines between the pages of one long sheet
    pub(crate) fn paper_page_lines(&self, mut paper: gpui::Div, shown: Shown) -> gpui::Div {
        let Shown { pxmm, .. } = shown;
        // **紙を 1 枚ずつ積む表示では、境の線は引きません。** 紙どうしの
        // 間が空いていて、影も付いているので切れ目は見えます。線は「どの紙も
        // 同じ高さ」として引いていたので、節で紙が変わる文書では紙の途中を
        // 横切っていました(2026-09-21 発注者「フッターの上に横線があるのは
        // おかしくないか」。Word の PDF にもうちの PDF にも線はありません)
        if !self.sheets() {
            let mut pno = 1;
            loop {
                let y = pno as f32 * self.pg.h_mm;
                if y >= self.content_mm() {
                    break;
                }
                paper = paper.child(div().absolute()
                    .left(px(0.0)).top(px(y * pxmm))
                    .w(px(self.pg.w_mm * pxmm)).h(px(1.0))
                    .bg(crate::dk::lc(0xD5DBE0)));
                pno += 1;
            }
        }
        paper
    }

    /// The watermark
    pub(crate) fn paper_watermark(&self, mut paper: gpui::Div, shown: Shown) -> gpui::Div {
        let Shown { pxmm, pics, .. } = shown;
        // 透かし。1字ずつ対角線に沿って置く(画面の近似。紙は回転した字)
        if let Some(text) = self.dress_page.0.as_deref().filter(|t| !t.is_empty() && !pics) {
            let n = text.chars().count().max(1) as f32;
            let wpt = (520.0 / n).clamp(36.0, 120.0);
            let em_mm = wpt * 25.4 / 72.0;
            let k = std::f32::consts::FRAC_1_SQRT_2;
            let (cx0, cy0) = (self.pg.w_mm / 2.0, self.pg.h_mm / 2.0);
            for (i, ch) in text.chars().enumerate() {
                let t = (i as f32 - (n - 1.0) / 2.0) * em_mm;
                let x = cx0 + t * k - em_mm / 2.0;
                let y = cy0 - t * k - em_mm / 2.0;
                paper = paper.child(div().absolute()
                    .left(px(x * pxmm)).top(px(y * pxmm))
                    .text_size(px(wpt * 96.0 / 72.0 * self.zoom))
                    .font_family(self.font_name.clone())
                    .text_color(gpui::Rgba { r: 0.62, g: 0.62, b: 0.62, a: 0.5 })
                    .child(SharedString::from(ch.to_string())));
            }
        }
        paper
    }

    /// The text boxes of the document and the shapes on the page
    pub(crate) fn paper_shapes(&self, mut paper: gpui::Div, shown: Shown) -> gpui::Div {
        let Shown { pxmm, pics, .. } = shown;
        // **ページに貼り付く図形**(2026-08-30)。calc と同じ SVG の道です —
        // 大きさを織り込んで作るので、拡げても鮮明です。
        // 選んでいる図形には枠を出します
        // The document's own text boxes, over the body text as the print
        // puts them. The plain bands went under the text, further up
        if !pics {
            for (src, at, _) in self.foreign_images(pxmm, true) {
                paper = paper.child(
                    gpui::img(src).absolute().left(px(at[0])).top(px(at[1])).w(px(at[2])).h(px(at[3])),
                );
            }
        }
        for (i, sp) in self.doc.shapes.iter().enumerate() {
            let oy = self.page_top(sp.page);
            // 模型は mm、画面は px。図形の見た目は px で作るので直します
            let mut look = sp.look.clone();
            look.width_px = sp.w_mm * PX_PER_MM;
            look.height_px = sp.h_mm * PX_PER_MM;
            let pad = look.pad();
            let svg = look.to_svg();
            let key = {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                svg.hash(&mut h);
                h.finish() as usize
            };
            let src = self
                .shape_cache
                .borrow_mut()
                .entry(key)
                .or_insert_with(|| {
                    std::sync::Arc::new(gpui::Image::from_bytes(
                        gpui::ImageFormat::Svg,
                        svg.into_bytes(),
                    ))
                })
                .clone();
            let (x, y) = (sp.x_mm * pxmm, (sp.y_mm + oy) * pxmm);
            let (w, h) = (sp.w_mm * pxmm, sp.h_mm * pxmm);
            let pd = pad / PX_PER_MM * pxmm;
            // In the page pictures the shape is already drawn; its frame stays
            if !pics {
                paper = paper.child(
                    gpui::img(src)
                        .absolute()
                        .left(px(x - pd))
                        .top(px(y - pd))
                        .w(px(w + pd * 2.0))
                        .h(px(h + pd * 2.0)),
                );
            }
            // 選んでいる図形には枠を出します。Ctrl+クリックで足した図形も
            // 同じ枠で、主(最後に押した図形)だけ太くします
            let picked = self.shape_pick.contains(&i);
            if self.shape_sel == Some(i) || picked {
                let frame = div()
                    .absolute()
                    .left(px(x - 2.0))
                    .top(px(y - 2.0))
                    .w(px(w + 4.0))
                    .h(px(h + 4.0))
                    .border_color(crate::dk::lc(0x1B6E3C));
                paper = paper.child(if self.shape_sel == Some(i) {
                    frame.border_2()
                } else {
                    frame.border_1()
                });
            }
        }
        paper
    }

    /// The strokes of the pen
    pub(crate) fn paper_ink(&self, mut paper: gpui::Div, shown: Shown) -> gpui::Div {
        let Shown { pxmm, .. } = shown;
        // 手描きの線。gpui の Path は「塗り」なので、折れ線を
        // 幅のある四角形の連なりとして塗る(画面も紙も同じ座標)
        {
            let mut strokes: Vec<(bool, Vec<(f32, f32)>)> = Vec::new();
            // Strokes already made are in the page pictures when those are drawn; only the one being
            // drawn is put over them
            let in_pictures = self.pictures_on() && self.pic_leaves.is_some();
            let made: &[typeset::Stroke] = if in_pictures { &[] } else { &self.doc.ink };
            for st in made.iter().chain(self.ink_cur.iter()) {
                let oy = self.page_top(st.page);
                strokes.push((
                    st.highlighter,
                    st.points.iter().map(|(x, y)| (x * pxmm, (y + oy) * pxmm)).collect(),
                ));
            }
            if !strokes.is_empty() {
                let pxmm2 = pxmm;
                paper = paper.child(
                    gpui::canvas(|_, _, _| (), move |bounds, _, window, _| {
                        for (hl, pts) in &strokes {
                            let w_px = if *hl { 3.0 } else { 0.45 } * pxmm2;
                            let color = if *hl {
                                gpui::Rgba { r: 1.0, g: 0.9, b: 0.35, a: 0.35 }
                            } else {
                                gpui::Rgba { r: 0.11, g: 0.23, b: 0.32, a: 1.0 }
                            };
                            let o = bounds.origin;
                            let mut path: Option<gpui::Path<gpui::Pixels>> = None;
                            for seg in pts.windows(2) {
                                let (x1, y1) = seg[0];
                                let (x2, y2) = seg[1];
                                let (dx, dy) = (x2 - x1, y2 - y1);
                                let len = (dx * dx + dy * dy).sqrt().max(0.01);
                                let (nx, ny) = (-dy / len * w_px / 2.0, dx / len * w_px / 2.0);
                                let a = gpui::point(o.x + px(x1 + nx), o.y + px(y1 + ny));
                                let b = gpui::point(o.x + px(x2 + nx), o.y + px(y2 + ny));
                                let c = gpui::point(o.x + px(x2 - nx), o.y + px(y2 - ny));
                                let d = gpui::point(o.x + px(x1 - nx), o.y + px(y1 - ny));
                                let p = path.get_or_insert_with(|| gpui::Path::new(a));
                                p.move_to(a);
                                p.line_to(b);
                                p.line_to(c);
                                p.line_to(d);
                            }
                            if let Some(p) = path {
                                window.paint_path(p, color);
                            }
                        }
                    })
                    .absolute()
                    .left(px(0.0))
                    .top(px(0.0))
                    .size_full(),
                );
            }
        }
        paper
    }
}
