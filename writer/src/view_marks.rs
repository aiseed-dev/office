//! The marks over the paper: changes, comments, open cell edges, carets, handles and drags

use crate::*;
use crate::view::*;

impl Writer {
    /// The bars beside the changed paragraphs
    pub(crate) fn paper_change_bars(&self, mut paper: gpui::Div, shown: Shown) -> gpui::Div {
        let Shown { pxmm, .. } = shown;
        // 変更履歴の記録中: 変わった段落の左に橙の棒(Word の変更バー)。
        // Final and Original show a copy of the document, which is not an edit
        if self.track && !self.review_locked() {
            // A paragraph with a recorded change of its own (an insertion, a deletion or a
            // changed paragraph mark) has the bar; the changes stand in the model at once
            {
                let mut starts: Vec<(usize, bool)> = Vec::new();
                let mut at = 0usize;
                for p in self.doc.paragraphs() {
                    let t = para_text(p);
                    let changed = !p.rev.deleted.is_empty()
                        || !p.rev.mark.is_empty()
                        || p.runs.iter().any(|r| r.fmt.rev.is_some() || r.fmt.rpr_change.is_some());
                    starts.push((at, changed));
                    at += t.len() + 1;
                }
                for line in self.page.lines.iter().filter(|l| l.from_body) {
                    let changed = starts
                        .iter()
                        .rev()
                        .find(|(b, _)| *b <= line.byte0)
                        .map(|(_, c)| *c)
                        .unwrap_or(false);
                    if changed {
                        paper = paper.child(div().absolute()
                            .left(px((self.left_at(line.y_mm) - 5.0).max(0.5) * pxmm))
                            .top(px((line.y_mm - LINE_MM * 0.7) * pxmm))
                            .w(px(2.0)).h(px(LINE_MM * pxmm))
                            .bg(rgb(0xE08A00)));
                    }
                }
            }
        }
        paper
    }

    /// The marks of the paragraphs with a comment
    pub(crate) fn paper_comment_marks(&self, mut paper: gpui::Div, shown: Shown) -> gpui::Div {
        let Shown { pxmm, .. } = shown;
        // コメントの印。付いた段落の1行目の右余白にオレンジの角を出す
        if self.show_comments {
            let mut at = 0usize;
            let mut heads: Vec<usize> = Vec::new(); // コメント付き段落の頭のバイト
            for p in self.doc.paragraphs() {
                let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
                if !p.comments.is_empty() {
                    heads.push(at);
                }
                at += len + 1;
            }
            for s0 in heads {
                if let Some(line) = self.page.lines.iter()
                    .filter(|l| l.from_body)
                    .find(|l| l.byte0 == s0)
                {
                    paper = paper.child(div().absolute()
                        .left(px((self.pg.w_mm - self.pg.right_mm + 2.0) * pxmm))
                        .top(px(line.y_mm * pxmm - 8.0))
                        .w(px(6.0)).h(px(6.0)).rounded_sm()
                        .bg(rgb(0xE08A00)));
                }
            }
        }
        paper
    }

    /// The dotted edges of the table cells without a border
    pub(crate) fn paper_hidden_borders(&self, mut paper: gpui::Div, shown: Shown) -> gpui::Div {
        let Shown { pxmm, win_from, win_to, .. } = shown;
        // The edges of table cells that have no border, dashed on the screen only (Euro-Office's
        // "Hidden table borders", which it draws by default). A cell edge is open when no rule
        // lies along it
        if self.show_table_lines && !self.page.vertical {
            let near = |a: f32, b: f32| (a - b).abs() < 0.6;
            // Only the rules near the cells that are looked at can lie along their edges
            let rules: Vec<&typeset::Rule> = self
                .page
                .rules
                .iter()
                .filter(|r| r.at[1].max(r.at[3]) >= win_from - 1.0 && r.at[1].min(r.at[3]) <= win_to + 1.0)
                .collect();
            let h_rule = |y: f32, xm: f32| rules.iter().any(|r| near(r.at[1], y) && near(r.at[3], y) && r.at[0].min(r.at[2]) - 0.6 <= xm && xm <= r.at[0].max(r.at[2]) + 0.6);
            let v_rule = |x: f32, ym: f32| rules.iter().any(|r| near(r.at[0], x) && near(r.at[2], x) && r.at[1].min(r.at[3]) - 0.6 <= ym && ym <= r.at[1].max(r.at[3]) + 0.6);
            // Euro-Office's dots: 2 px on, 2 px off, in a grey-blue. Each dot is a small box, so a
            // very large table is not dotted (the cap keeps the frame time bounded)
            let ink = gpui::Rgba { r: 0.541, g: 0.635, b: 0.749, a: 1.0 };
            let mut dots = 0usize;
                'cells: for b in &self.page.cell_boxes {
                if b.top_mm + b.h_mm < win_from || b.top_mm > win_to {
                    continue;
                }
                let lm = self.left_at(b.top_mm);
                let (x0, y0, x1, y1) = (b.x_mm, b.top_mm, b.x_mm + b.w_mm, b.top_mm + b.h_mm);
                let (xm, ym) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
                for (open, horizontal, left, top, len) in [
                    (!h_rule(y0, xm), true, x0, y0, x1 - x0),
                    (!h_rule(y1, xm), true, x0, y1, x1 - x0),
                    (!v_rule(x0, ym), false, x0, y0, y1 - y0),
                    (!v_rule(x1, ym), false, x1, y0, y1 - y0),
                ] {
                    if !open {
                        continue;
                    }
                    let n = (len * pxmm / 4.0) as usize;
                    dots += n;
                    if dots > 6000 {
                        break 'cells;
                    }
                    let (px0, py0) = ((lm + left) * pxmm, top * pxmm);
                    for k in 0..n {
                        let o = k as f32 * 4.0;
                        let d = div().absolute().bg(ink);
                        paper = paper.child(if horizontal {
                            d.left(px(px0 + o)).top(px(py0)).w(px(2.0)).h(px(1.0))
                        } else {
                            d.left(px(px0)).top(px(py0 + o)).w(px(1.0)).h(px(2.0))
                        });
                    }
                }
            }
        }
        paper
    }

    /// What is composed and what is selected in the text of a shape
    pub(crate) fn paper_shape_text_marks(&self, mut paper: gpui::Div, shown: Shown) -> gpui::Div {
        let Shown { pxmm, .. } = shown;
        // The text being composed in a shape is underlined
        for [x, y, w, h] in self.shape_marked_rects() {
            paper = paper.child(div().absolute()
                .left(px(x * pxmm)).top(px((y + h) * pxmm - 1.0)).w(px(w * pxmm)).h(px(1.0))
                .bg(crate::dk::lc(0x165E83)));
        }
        // The selected part of the text typed in a shape
        for [x, y, w, h] in self.shape_sel_rects() {
            paper = paper.child(div().absolute()
                .left(px(x * pxmm)).top(px(y * pxmm)).w(px(w * pxmm)).h(px(h * pxmm))
                .bg(gpui::Rgba { r: 0.40, g: 0.60, b: 0.85, a: 0.35 }));
        }
        paper
    }

    /// The caret
    pub(crate) fn paper_caret(&self, mut paper: gpui::Div, shown: Shown, (cx_mm, cy_mm, caret_pt): (f32, f32, f32)) -> gpui::Div {
        let Shown { pxmm, pics, .. } = shown;
        // カーソル。その場の文字の大きさに合わせて描きます(縦書きは行の側)。
        //
        // **位置は実際に画面で測って決めました**(2026-08-17。発注者
        // 「カーソルの位置が上すぎる」)。文字を描く箱の上端は
        // `y_mm - 0.88 * 大きさ` ですが、gpui はその箱の中で文字をさらに下に
        // 置くので、同じ式をカーソルに使うと上へ 0.4 文字ぶんずれます。
        // 実測では上端が 16px 高く、下端が 7px 足りませんでした。
        //
        // 点滅は 530 ミリ秒ごと(Windows の既定と同じ間隔)。打っている間は
        // 消しません — 消えると打ち間違いに気づきにくくなります。
        // A docx shown only takes no typing, so it shows no caret
        if !self.page.vertical && self.caret_on && !self.view_only && self.hf_edit.is_none() {
            let sz = caret_pt * 96.0 / 72.0 * self.zoom;
            paper = paper.child(div().absolute()
                .left(px(cx_mm * pxmm))
                .top(px(cy_mm * pxmm - sz * if pics { CARET_TOP_PIC } else { CARET_TOP }))
                .w(px(1.5)).h(px(sz * if pics { CARET_H_PIC } else { CARET_H }))
                .bg(match self.shape_caret_rgb() { Some(c) => gpui::rgb(c).into(), None => crate::dk::lc(0x165E83) }));
        }
        paper
    }

    /// The marks of the header and the footer: faint when closed, a line and a label when edited
    pub(crate) fn paper_head_foot(&self, mut paper: gpui::Div, shown: Shown) -> gpui::Div {
        let Shown { pxmm, open_above, open_below, pics, .. } = shown;
        // **The header or the footer is edited where it stands on the page**, as in Euro-Office
        // (no panel over the page): a dashed line under the header (over the footer) on every
        // page, a small label at its left end in the margin, and the caret in the text. The
        // body shows no caret then, because the typing goes to the header or the footer
        // The header and the footer of a page are drawn faint while they are not edited, as in
        // Euro-Office. A page picture cannot be drawn faint, so a white veil of 55% goes over
        // each band that holds text
        if pics && self.hf_open().is_none() {
            let pages = if self.sheets() || !self.page_lefts.is_empty() { self.page_tops.len() } else { 1 };
            for k in 0..pages {
                let (page_left_mm, top, q) = self.page_corner(k);
                if self.sheets() && (top < open_above - 0.01 || top >= open_below) {
                    continue;
                }
                let (band_top, band_bottom) = self.hf_band(k);
                let veil = |y0: f32, y1: f32| div().absolute().left(px(page_left_mm * pxmm)).top(px(y0 * pxmm))
                    .w(px(q.width_mm * pxmm)).h(px(((y1 - y0) * pxmm).max(0.0)))
                    .bg(gpui::Rgba { r: 1.0, g: 1.0, b: 1.0, a: 0.55 });
                if self.header_lines.get(k).is_some_and(|l| !l.is_empty()) {
                    paper = paper.child(veil(top, top + band_top));
                }
                if self.footer_lines.get(k).is_some_and(|l| !l.is_empty()) {
                    paper = paper.child(veil(top + band_bottom, top + q.height_mm));
                }
            }
        }
        if let Some(footer) = self.hf_open() {
            // (The spread is one long sheet, but its pages have corners of their own)
            let pages = if self.sheets() || !self.page_lefts.is_empty() { self.page_tops.len() } else { 1 };
            for k in 0..pages {
                let (page_left_mm, top, q) = self.page_corner(k);
                if self.sheets() && (top < open_above - 0.01 || top >= open_below) {
                    continue;
                }
                let (band_top, band_bottom) = self.hf_band(k);
                let y = (top + if footer { band_bottom } else { band_top }) * pxmm;
                // The left edge of the page: the right page of a spread stands to the right
                let page_left = page_left_mm * pxmm;
                // The rest of the page is shown at 40% as Euro-Office draws it. A page picture
                // cannot be drawn faint, so a white veil of 60% goes over the part that is not edited
                if pics {
                    let (y0, y1) = if footer { (top * pxmm, y) } else { (y, (top + q.height_mm) * pxmm) };
                    paper = paper.child(div().absolute().left(px(page_left)).top(px(y0))
                        .w(px(q.width_mm * pxmm)).h(px((y1 - y0).max(0.0)))
                        .bg(gpui::Rgba { r: 1.0, g: 1.0, b: 1.0, a: 0.6 }));
                }
                // Dashes of 6px with gaps of 3px, in the grey of the ruler's outline, as Euro-Office
                // draws the line
                let mut dx = 0.0f32;
                let full = q.width_mm * pxmm;
                while dx < full {
                    paper = paper.child(div().absolute().left(px(page_left + dx)).top(px(y))
                        .w(px(6.0f32.min(full - dx))).h(px(1.0)).bg(rgb(0xCBCBCB)));
                    dx += 9.0;
                }
                // The label is a box with a grey fill and an outline, 2mm from the page's left
                // edge, hanging from the line of a header and standing on the line of a footer.
                // Euro-Office's measures about 69 x 25 px with 12 px text in the interface face
                // and 11 px of room on each side, whatever the zoom is. The box is always drawn
                // in this one place, also when it is longer than the margin and so covers the
                // first letters of the body, as Euro-Office does
                let h = 25.0;
                let label = self.hf_label(footer, k);
                let left = page_left + 2.0 * pxmm;
                let below = !footer;
                paper = paper.child(div().absolute().left(px(left))
                    .top(px(if below { y } else { y - h }))
                    .h(px(h)).px(px(11.0)).bg(rgb(0xE1E1E1)).border_1().border_color(rgb(0xCBCBCB))
                    .text_size(px(11.0)).text_color(rgb(0x000000)).whitespace_nowrap()
                    .flex().items_center()
                    .child(SharedString::from(label)));
            }
        }
        paper
    }

    /// The caret in the header, the footer or the note being edited
    pub(crate) fn paper_head_foot_caret(&self, mut paper: gpui::Div, shown: Shown) -> gpui::Div {
        let Shown { pxmm, pics, .. } = shown;
        // The caret in the header, the footer or the note being edited
        if let Some((x, y, pt)) = self.hf_caret().filter(|_| self.caret_on) {
            let sz = pt * 96.0 / 72.0 * self.zoom;
            let left = self.page_corner(self.hf_page.min(self.page_offsets.len().max(1) - 1)).2.margin_mm;
            paper = paper.child(div().absolute()
                .left(px((left + x) * pxmm))
                .top(px(y * pxmm - sz * if pics { CARET_TOP_PIC } else { CARET_TOP }))
                .w(px(1.5)).h(px(sz * if pics { CARET_H_PIC } else { CARET_H }))
                .bg(crate::dk::lc(0x165E83)));
        }
        paper
    }

    /// The frame and the handles of the selected drawing
    pub(crate) fn paper_selected_drawing(&self, mut paper: gpui::Div, shown: Shown) -> gpui::Div {
        let Shown { pxmm, .. } = shown;
        // The drawing that stands on a paragraph and is selected: a frame with handles. While
        // it is held the frame is where it would be put, and its old place stays as a thin line
        if let Some(b) = self.selection_box().filter(|b| !matches!(b.kind, paper::BoxKind::HeadFoot(f, _) if self.hf_open() != Some(f))) {
            let b = &b;
            let here = self.drawing_rect(b);
            let held = self.draw_drag.as_ref().filter(|d| (d.kind, d.index) == (b.kind, b.index));
            let rect = held.map_or(here, |d| self.drawing_drag_rect(d));
            // Euro-Office draws a 1 px grey (#939393) frame and 9 px white squares with a grey
            // border (the tracking overlay of sdkjs); there is no rotation handle because the
            // model cannot rotate a picture
            let grey = crate::dk::lc(0x939393);
            let edge = |r: [f32; 4], wide: bool| {
                let f = div()
                    .absolute()
                    .left(px(r[0] * pxmm))
                    .top(px(r[1] * pxmm))
                    .w(px(r[2] * pxmm))
                    .h(px(r[3] * pxmm))
                    .border_1()
                    .border_color(grey);
                if wide { f } else { f.opacity(0.6) }
            };
            if held.is_some() {
                paper = paper.child(edge(here, false));
            }
            paper = paper.child(edge(rect, true));
            for (hx, hy) in Self::handle_points(rect) {
                let half = 4.5;
                paper = paper.child(
                    div()
                        .absolute()
                        .left(px(hx * pxmm - half))
                        .top(px(hy * pxmm - half))
                        .w(px(half * 2.0))
                        .h(px(half * 2.0))
                        .bg(crate::dk::lc(0xFFFFFF))
                        .border_1()
                        .border_color(grey),
                );
            }
        }
        paper
    }

    /// The line of a table that is dragged and the outline of the shape that is drawn
    pub(crate) fn paper_drags(&self, mut paper: gpui::Div, shown: Shown) -> gpui::Div {
        let Shown { pxmm, .. } = shown;
        // The line of a table that is dragged
        if let Some(d) = self.table_drag {
            let line = div().absolute().bg(crate::dk::lc(0x7F7F7F));
            match d.spot {
                tablemouse::Spot::Col { .. } => {
                    let left = self.left_at(self.scroll_mm);
                    paper = paper.child(line.left(px((d.now + left) * pxmm)).top_0().w(px(1.0)).h_full());
                }
                tablemouse::Spot::Row { .. } => paper = paper.child(line.left_0().top(px(d.now * pxmm)).h(px(1.0)).w_full()),
                _ => {}
            }
        }

        // The outline of the shape that is being drawn
        if let Some((_, x0, y0, x1, y1, oy)) = self.shape_draw_rect {
            paper = paper.child(
                div().absolute().left(px(x0.min(x1) * pxmm)).top(px((y0.min(y1) + oy) * pxmm))
                    .w(px((x1 - x0).abs() * pxmm)).h(px((y1 - y0).abs() * pxmm))
                    .border_1().border_color(crate::dk::lc(0x165E83)),
            );
        }
        paper
    }
}
