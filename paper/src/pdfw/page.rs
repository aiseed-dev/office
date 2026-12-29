//! What is drawn on one page: the page colour and the watermark, then each layer with its fills,
//! drawings, rules, pictures and text

use super::*;
use typeset::font::KanaPalt;

type Rgb = (f32, f32, f32);

pub(super) struct PageContent<'a> {
    pub c: Content,
    pub page: &'a Leaf,
    pub faces: &'a [ttf_parser::Face<'a>],
    /// The numbers of the glyphs in the embedded part of each face
    pub gids: &'a [BTreeMap<char, u16>],
    /// The names of the faces in the resources
    pub f_names: &'a [String],
    pub images: &'a [(Ref, &'a Image)],
    /// The soft masks of the gradients of this page
    pub masks: &'a [SoftMask],
    /// The size of the page (mm)
    pub size: (f32, f32),
    /// The opacity, fill colour, pen and dashes that are set now (`None`: not set in this layer)
    pub alpha: Option<u8>,
    pub fill: Option<Rgb>,
    pub pen: Option<(Rgb, f32)>,
    pub dash: Option<Vec<f32>>,
}

impl PageContent<'_> {
    pub fn draw(mut self) -> Content {
        self.background();
        // **Layers** ([`layers`]): the order the screen draws in as well
        for &(from, to) in layers(self.page.over_text) {
            self.layer(from, to);
        }
        self.rules_on_top();
        self.c
    }

    /// **The watermark lies on the page colour, under everything the
    /// body draws.** Word draws a header's shapes before the body, also
    /// one whose `z-index` is positive (measured 2026-09-30), so the
    /// letters it crosses stay black ([`crate::watermark`])
    fn background(&mut self) {
        let face = &self.faces[0];
        let (pw, ph) = self.size;
        let c = &mut self.c;
        // **紙の色はいちばん下**。全部の上に敷き直すと字が消えます
        if let Some((r, g, b)) = self.page.bg {
            c.set_fill_rgb(r, g, b);
            c.rect(0.0, 0.0, pt(pw), pt(ph));
            c.fill_nonzero();
        }
        let Some(w) = &self.page.watermark else { return };
        let look = watermark_of(self.page, self.size.0, self.size.1);
        if let Some(f) = crate::watermark::fit(&look, w, face) {
            let mut bytes = Vec::with_capacity(w.chars().count() * 2);
            for ch in w.chars().filter(|ch| face.glyph_index(*ch).is_some()) {
                // The first face draws the watermark (its letters were
                // gathered into it above)
                bytes.extend_from_slice(&self.gids[0].get(&ch).copied().unwrap_or(0).to_be_bytes());
            }
            let (sin, cos) = f.angle.to_radians().sin_cos();
            faint(c, &mut self.alpha, look.a);
            c.begin_text();
            c.set_fill_rgb(look.rgb.0, look.rgb.1, look.rgb.2);
            c.set_font(Name(self.f_names[0].as_bytes()), f.size_pt);
            c.set_horizontal_scaling(f.tz);
            c.set_text_matrix([cos, sin, -sin, cos, pt(f.x_mm), pt(f.y_mm)]);
            c.show(Str(&bytes));
            c.set_horizontal_scaling(100.0);
            c.end_text();
            c.set_fill_rgb(0.0, 0.0, 0.0);
            faint(c, &mut self.alpha, 1.0);
        }
    }

    /// **塗りは絵の下、紙の色の上。** 罫線より先に敷いて線を潰しません
    /// **色と太さは変わったときだけ書きます。** セルごとに書き直すと、
    /// 90 行の表で中身が 10 倍に膨れます(2026-08-27 に実物で測りました)
    /// **透明度は資源の名前で切り替えます**(PDF は色に透明度を持てず、
    /// ExtGState という別の入れ物に置く決まりです)。使った濃さだけ
    /// 資源に並べ、変わったときだけ名前を書きます
    ///
    /// **The fills go in the same order as the rest** (below), first
    /// at the same `z`. Drawn before everything, they were covered by
    /// the drawings behind the text (`z` below 0): the cell shading of
    /// Word's financial agenda lay under its page-sized background
    /// (2026-10-17)
    fn layer(&mut self, from: i32, to: i32) {
        (self.fill, self.pen, self.dash) = (None, None, None);
        for (_, kind, k) in self.order(from, to) {
            match kind {
                0 => self.rect(k),
                1 => self.polygon(k),
                2 => self.path(k),
                4 => self.rule(k),
                _ => self.picture(k),
            }
        }
        let inz = |z: i32| (from..=to).contains(&z);
        let c = &mut self.c;
        if self.dash.is_some() {
            c.set_dash_pattern([], 0.0);
        }
        // A path is drawn inside `q`/`Q`, which puts back the colours it set.
        // Its alpha is set outside (just before `write_path`), so `Q` keeps
        // it and the tracked alpha stays right: forgetting it here made the
        // writer skip putting the page back to opaque, and every rule and
        // letter after a see-through shape came out see-through (2026-09-29)
        // Text highlights go under the letters, opaque (Word draws them so)
        faint(c, &mut self.alpha, 1.0);
        for p in self.page.pieces.iter().filter(|p| inz(p.z)) {
            if let Some((r, g, b)) = p.highlight.as_deref().and_then(highlight_rgb) {
                c.set_fill_rgb(r, g, b);
                // 字の高さのぶん。下に少し出して本家の見え方に寄せます
                let h_mm = p.size_pt * 25.4 / 72.0;
                c.rect(pt(p.x_mm), pt(p.y_mm - h_mm * 0.22), pt(p.w_mm), pt(h_mm));
                c.fill_nonzero();
            }
        }
        // **字を書く前に不透明へ戻します。** 戻さないと、直前に敷いた
        // 薄い物(蛍光ペン・図形の影)の濃さが字にも掛かります。
        // 2026-08-29 に PDF を開いて字が灰色なのを見て気づきました —
        // 絵の側は色ごとに濃さを持つので、そちらには出ません
        faint(c, &mut self.alpha, 1.0);
        let page = self.page;
        for p in page.pieces.iter().filter(|p| inz(p.z)) {
            self.text(p);
        }
    }

    /// What a layer draws before its text: (`z`, kind, index), in drawing order
    fn order(&self, from: i32, to: i32) -> Vec<(i32, u8, usize)> {
        // **Free shapes, paths and pictures, in one order.**
        //
        // A group draws its children in the order the file lists them, and
        // that order is the z order (ECMA-376 20.1.2.2.x). Sorting by
        // `(z, kind, index)` leaves everything the body makes (`z` 0) in
        // the order it had — free fills, then paths, then pictures — and
        // puts a group's children between the pictures of the same group.
        // Word's ticket template draws three stars after the scroll
        // picture, and drawing every picture last hid them (2026-09-20)
        let inz = |z: i32| (from..=to).contains(&z);
        let mut order: Vec<(i32, u8, usize)> = Vec::new();
        order.extend(self.page.fills.iter().enumerate().filter(|(_, f)| inz(f.z)).map(|(k, f)| (f.z, 0u8, k)));
        order.extend(self.page.polys.iter().enumerate().filter(|(_, g)| inz(g.z)).map(|(k, g)| (g.z, 1u8, k)));
        order.extend(self.page.paths.iter().enumerate().filter(|(_, m)| inz(m.z)).map(|(k, m)| (m.z, 2u8, k)));
        order.extend(self.images.iter().enumerate().filter(|(_, (_, im))| inz(im.z)).map(|(k, (_, im))| (im.z, 3u8, k)));
        // Rules join the same z order (after the fills and pictures of their z), so
        // a shape's outline is drawn right after its own fill and a later shape's
        // fill covers it (Word's manuscript-paper grid hides row lines with white strips)
        order.extend(self.page.rules.iter().enumerate().filter(|(_, r)| inz(r.z)).map(|(k, r)| (r.z, 4u8, k)));
        order.sort_unstable();
        order
    }

    /// 四角の塗り
    fn rect(&mut self, k: usize) {
        let c = &mut self.c;
        let f = &self.page.fills[k];
        faint(c, &mut self.alpha, f.a);
        if self.fill != Some(f.rgb) {
            c.set_fill_rgb(f.rgb.0, f.rgb.1, f.rgb.2);
            self.fill = Some(f.rgb);
        }
        c.rect(pt(f.x_mm), pt(f.y_mm), pt(f.w_mm), pt(f.h_mm));
        c.fill_nonzero();
    }

    /// 好きな形の塗り。四角の塗りと同じ層です
    fn polygon(&mut self, k: usize) {
        let c = &mut self.c;
        let g = &self.page.polys[k];
        let Some(((x0, y0), rest)) = g.points.split_first() else { return };
        if rest.is_empty() {
            return;
        }
        faint(c, &mut self.alpha, g.a);
        // A gradient paints the shading inside the piece's outline.
        // `Q` puts the fill colour back, so `self.fill` stays right
        if g.grad.is_some() {
            c.save_state();
            c.move_to(pt(*x0), pt(*y0));
            for (x, y) in rest {
                c.line_to(pt(*x), pt(*y));
            }
            c.close_path();
            c.clip_nonzero();
            c.end_path();
            if self.masks.iter().any(|m| m.0 == k) {
                c.set_parameters(Name(format!("M{k}").as_bytes()));
            }
            // A radial gradient is defined on the unit circle, and a matrix
            // turns the circle into the ellipse
            if let Some(m) = g.grad.as_ref().and_then(grad_matrix) {
                c.transform(m);
            }
            c.shading(Name(format!("S{k}").as_bytes()));
            c.restore_state();
            return;
        }
        if self.fill != Some(g.rgb) {
            c.set_fill_rgb(g.rgb.0, g.rgb.1, g.rgb.2);
            self.fill = Some(g.rgb);
        }
        c.move_to(pt(*x0), pt(*y0));
        for (x, y) in rest {
            c.line_to(pt(*x), pt(*y));
        }
        c.close_path();
        c.fill_nonzero();
    }

    /// **曲がる線と切り抜きのある形**([`InkPath`])。塗りと同じ層です。
    /// 色も太さも道ごとに書き直すので、上の `fill_now`/`pen` の控えは
    /// 当てにならなくなります — 書いた後で消しておきます
    fn path(&mut self, k: usize) {
        let c = &mut self.c;
        faint(c, &mut self.alpha, self.page.paths[k].a);
        // (the dashes of the rule before do not go on in the path)
        if self.dash.take().is_some() {
            c.set_dash_pattern([], 0.0);
        }
        write_path(c, &self.page.paths[k], pt);
        self.fill = None;
    }

    /// A rule (cell border, outline of a shape, underline)
    fn rule(&mut self, k: usize) {
        let c = &mut self.c;
        let r = &self.page.rules[k];
        faint(c, &mut self.alpha, r.a);
        if self.pen != Some((r.rgb, r.w_mm)) {
            c.set_stroke_rgb(r.rgb.0, r.rgb.1, r.rgb.2);
            c.set_line_width(pt(r.w_mm));
            self.pen = Some((r.rgb, r.w_mm));
        }
        if self.dash != r.dash {
            match &r.dash {
                Some(d) => { c.set_dash_pattern(d.iter().map(|v| pt(*v)), 0.0); }
                None => { c.set_dash_pattern([], 0.0); }
            }
            self.dash = r.dash.clone();
        }
        c.move_to(pt(r.x1_mm), pt(r.y1_mm));
        c.line_to(pt(r.x2_mm), pt(r.y2_mm));
        c.stroke();
    }

    /// 置いた絵
    fn picture(&mut self, k: usize) {
        let c = &mut self.c;
        let im = self.images[k].1;
        // (a see-through shape before it leaves its opacity set)
        faint(c, &mut self.alpha, 1.0);
        c.save_state();
        // A turned picture turns about the centre of its box
        // (the clip box when it has one: the picture may be
        // stretched or cropped past it), clip and all
        if !im.turn.is_none() {
            let (cx, cy) = im.pivot();
            c.transform(turn_matrix(pt(cx), pt(cy), im.turn));
        }
        if let Some(w) = &im.within {
            outline(c, &w.outline, pt);
            c.clip_nonzero();
            c.end_path();
        }
        if let Some([cx0, cy0, cw, ch]) = im.clip {
            c.rect(pt(cx0), pt(cy0), pt(cw), pt(ch));
            c.clip_nonzero();
            c.end_path();
        }
        // 置き方の行列。大きさをそのまま使います
        c.transform([pt(im.w_mm), 0.0, 0.0, pt(im.h_mm), pt(im.x_mm), pt(im.y_mm)]);
        c.x_object(Name(format!("I{k}").as_bytes()));
        c.restore_state();
    }

    /// A piece of text with its underline and strikethrough
    fn text(&mut self, p: &Piece) {
        // Text cut to a part of the page: its letters and lines are
        // drawn inside `q`/`Q` with that part as the clip
        if let Some([cx0, cy0, cw, ch]) = p.clip {
            self.c.save_state();
            self.c.rect(pt(cx0), pt(cy0), pt(cw), pt(ch));
            self.c.clip_nonzero();
            self.c.end_path();
        }
        let fi = self.letters(p);
        self.text_lines(p, fi);
        if p.clip.is_some() {
            self.c.restore_state();
        }
    }

    /// The letters. Returns the face they are drawn in
    fn letters(&mut self, p: &Piece) -> usize {
        let c = &mut self.c;
        // **字形の番号を2バイトで並べます。** CID フォントなので、
        // 字そのものではなく番号を書きます
        // **その字を持っている書体で描きます**(2026-08-31)。
        // 名指しの書体に無い字は1本目に落とします — 無い書体で描くと
        // その字だけ消えます
        let fi = face_for(&p.text, p.font, self.faces);
        let mut bytes = Vec::with_capacity(p.text.chars().count() * 2);
        for ch in p.text.chars() {
            let g = self.gids[fi].get(&ch).copied().unwrap_or(0);
            bytes.extend_from_slice(&g.to_be_bytes());
        }
        let (r, g, b) = p.color.as_deref().map(rgb).unwrap_or((0.0, 0.0, 0.0));
        c.begin_text();
        c.set_fill_rgb(r, g, b);
        c.set_font(Name(self.f_names[fi].as_bytes()), p.size_pt);
        // 傾き(度。左回り)。0 のときはいままでと同じ行列です。
        //
        // PDF has no order for "italic", so the letters are sheared here
        // when the face does not draw them slanted itself ([`slant`]).
        let (sin, cos) = p.rotation.to_radians().sin_cos();
        let sh = slant(&self.faces[fi], p.italic);
        // [a b c d] = 回転 × 剪断。剪断は [1 0; sh 1]
        //
        // **名前は `m0`〜`m3` です。** 前は `a b cc d` と書いていて、
        // `b` が**色の青**を隠していました(上の `let (r, g, b)`)。
        // 塗りは隠れる前に済んでいたので気づきにくく、太字のときだけ
        // 輪郭が青 0 の色で描かれていました。`#17365D` の題が
        // `#173600` で出ます(2026-09-03、python-docx の見本で発見)
        let (m0, m1) = (cos, sin);
        let (m2, m3) = (-sin + cos * sh, cos + sin * sh);
        // **太字は輪郭を重ねて作ります。**
        //
        // 前は同じ字を 0.12mm ずらして2度打っていました。見た目は太く
        // なりますが、**PDF の中には字が2つ並びます** — 選んで写すと
        // 「TotalTotal」になり、語をまたぐ検索も当たりません。読み上げも
        // 2度読みます(2026-09-01、国税庁の課税状況の PDF で気づきました)。
        //
        // PDF には塗りと線の両方で字を描く指示(`Tr 2`)があります。
        // 線の太さのぶんだけ字が太り、字は1つのままです。
        // **A face that is already bold is not stroked.** The run
        // resolves to the family's bold face when the machine has one
        // (see `paper::resolve_run_fonts`), and stroking it again made
        // it heavier than Word's (2026-09-20)
        let embolden = p.bold && !self.faces[fi].is_bold();
        if embolden {
            c.set_text_rendering_mode(TextRenderingMode::FillStroke);
            c.set_stroke_rgb(r, g, b);
            // **太さは字の高さの 30 分の1**(2026-09-03)。
            // LibreOffice の PDF の書き手と同じ数です
            // (`vcl/source/pdf/pdfwriter_impl.cxx`、artificial bold:
            // `double fW = GetFontHeight() / 30.0;`)。
            // 前は 0.12mm の決め打ちで、16pt の見出しでは 0.34pt にしか
            // ならず、太字に見えていませんでした(内閣府の面談の記録の
            // 「議論項目」)。大きい字ほど太らせる量も要ります
            c.set_line_width(p.size_pt / 30.0);
        }
        // **字間**(`Tc`)。組む側が詰めた分を紙にも伝えます。
        // 単位は字送りと同じ text space(ここでは pt)です
        if p.tc_pt.abs() > 0.001 {
            c.set_char_spacing(p.tc_pt);
        }
        // **文字の横倍率**(`Tz`)。組む側の字送りと同じ倍率で字形も伸縮する
        let stretched = p.tz > 0.0 && (p.tz - 100.0).abs() > 0.001;
        if stretched {
            c.set_horizontal_scaling(p.tz);
        }
        c.set_text_matrix([m0, m1, m2, m3, pt(p.x_mm), pt(p.y_mm)]);
        // (The faces of the PDF are one face each, so their number is 0)
        match p.kana_palt.then(|| KanaPalt::from_data(self.faces[fi].raw_face().data, 0)).flatten() {
            Some(palt) => show_with_palt(c, self.faces[fi].units_per_em(), &palt, &p.text, &bytes),
            None => {
                c.show(Str(&bytes));
            }
        }
        if stretched {
            c.set_horizontal_scaling(100.0);
        }
        if p.tc_pt.abs() > 0.001 {
            c.set_char_spacing(0.0);
        }
        if embolden {
            c.set_text_rendering_mode(TextRenderingMode::Fill);
        }
        c.end_text();
        fi
    }

    fn text_lines(&mut self, p: &Piece, fi: usize) {
        let c = &mut self.c;
        let own = p.color.as_deref().map(rgb).unwrap_or((0.0, 0.0, 0.0));
        // 下線と取り消し線。**字の下に引く線**なので、字を書いた後に
        let face = self.faces.get(fi);
        for l in text_lines(p, underline_em(face)) {
            let (r, g, b) = l.rgb.unwrap_or(own);
            c.set_stroke_rgb(r, g, b);
            c.set_line_width(pt(l.w_mm));
            if !l.dash.is_empty() {
                c.set_dash_pattern(l.dash.iter().map(|d| pt(*d)), 0.0);
            }
            for (k, at) in l.points.iter().enumerate() {
                if k == 0 {
                    c.move_to(pt(at[0].0), pt(at[0].1));
                } else {
                    c.cubic_to(pt(at[0].0), pt(at[0].1), pt(at[1].0), pt(at[1].1), pt(at[2].0), pt(at[2].1));
                }
            }
            if let [from, ..] = l.points.as_slice() {
                if l.points.len() == 1 {
                    c.line_to(pt(from[1].0), pt(from[1].1));
                }
            }
            c.stroke();
            if !l.dash.is_empty() {
                c.set_dash_pattern([], 0.0);
            }
        }
    }

    /// 字の上の線(手描きのペン)。字を書いた後に引きます
    fn rules_on_top(&mut self) {
        let c = &mut self.c;
        if !self.page.rules_top.is_empty() {
            let mut pen2: Option<((f32, f32, f32), f32)> = None;
            for r in &self.page.rules_top {
                faint(c, &mut self.alpha, r.a);
                if pen2 != Some((r.rgb, r.w_mm)) {
                    c.set_stroke_rgb(r.rgb.0, r.rgb.1, r.rgb.2);
                    c.set_line_width(pt(r.w_mm));
                    pen2 = Some((r.rgb, r.w_mm));
                }
                c.move_to(pt(r.x1_mm), pt(r.y1_mm));
                c.line_to(pt(r.x2_mm), pt(r.y2_mm));
                c.stroke();
            }
        }
    }
}

/// **Writes glyphs whose places and advances `palt` changes** (`TJ`, PDF 32000 9.4.3): the
/// widths of the font keep the face's own advances, since a glyph is shared with text set
/// without `palt`. A number in the array moves left by that many thousandths of the size.
/// `bytes` holds two bytes for each letter of `text`
fn show_with_palt(c: &mut Content, units_per_em: u16, palt: &KanaPalt, text: &str, bytes: &[u8]) {
    let units = f32::from(units_per_em);
    let thousandths = |v: i32| v as f32 * 1000.0 / units;
    let mut show = c.show_positioned();
    let mut items = show.items();
    // What is still to be moved before the next glyph
    let mut pending = 0.0f32;
    for (ch, code) in text.chars().zip(bytes.chunks(2)) {
        let (shift, change) = palt.adjustment(ch);
        let before = pending - thousandths(shift);
        if before != 0.0 {
            items.adjust(before);
        }
        items.show(Str(code));
        pending = thousandths(shift - change);
    }
    if pending != 0.0 {
        items.adjust(pending);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The glyphs of the PDF end where the advances with `palt` put them
    #[test]
    fn a_palt_run_of_the_pdf_is_as_wide_as_its_advances() {
        let Ok((family, _)) = typeset::font::for_document(Some("Meiryo UI")) else { return };
        let Ok(data) = typeset::font::load_arc(family) else { return };
        let face = ttf_parser::Face::parse(&data, 0).expect("face");
        let Some(palt) = KanaPalt::from_data(&data, 0) else { return };
        let text = "テストトラック";
        let units = face.units_per_em();
        let bytes: Vec<u8> = text.chars().flat_map(|c| face.glyph_index(c).map_or(0, |g| g.0).to_be_bytes()).collect();
        let mut content = Content::new();
        show_with_palt(&mut content, units, &palt, text, &bytes);
        let written = String::from_utf8_lossy(&content.finish()).into_owned();
        // The numbers of the TJ array stand outside the strings (`<..>` or `(..)`)
        let mut in_string = 0;
        let mut escaped = false;
        let outside: String = written
            .chars()
            .map(|c| {
                match c {
                    _ if escaped => escaped = false,
                    '\\' => escaped = true,
                    '(' | '<' => in_string += 1,
                    ')' | '>' => in_string -= 1,
                    _ if in_string == 0 => return c,
                    _ => {}
                }
                ' '
            })
            .collect();
        let moved: f32 = outside.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-')).filter_map(|n| n.parse::<f32>().ok()).sum();
        let advances: f32 = text
            .chars()
            .map(|c| f32::from(face.glyph_index(c).and_then(|g| face.glyph_hor_advance(g)).unwrap_or(0)))
            .sum();
        let changes: i32 = text.chars().map(|c| palt.adjustment(c).1).sum();
        let drawn = advances * 1000.0 / f32::from(units) - moved;
        let laid = (advances + changes as f32) * 1000.0 / f32::from(units);
        assert!((drawn - laid).abs() < 0.5, "drawn {drawn}, laid out {laid}: {written}");
    }
}
