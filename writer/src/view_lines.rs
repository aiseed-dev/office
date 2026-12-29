//! The lines of the text on the paper

use crate::*;
use crate::view::*;

impl Writer {
    /// The lines of the text with the selection, the hits of a search and the notes
    pub(crate) fn paper_lines(&self, mut paper: gpui::Div, shown: Shown, marked: Option<std::ops::Range<usize>>) -> gpui::Div {
        let Shown { pxmm, win_from, win_to, open_above, open_below, pics } = shown;
        // 未確定(変換中)の下線は、行が持つバイト位置(byte0)で結ぶ
        // What a selection across texts takes: the body range, drawn on the
        // body lines, and whole cells, drawn as boxes (Word's way)
        let range_of = self.range_of();
        if let Some(h) = &range_of {
            for b in &self.page.cell_boxes {
                if crate::keys::Span::covers(h, b.table, b.row, b.col) {
                    paper = paper.child(div().absolute()
                        .left(px((self.left_at(b.top_mm) + b.x_mm) * pxmm)).top(px(b.top_mm * pxmm))
                        .w(px(b.w_mm * pxmm)).h(px(b.h_mm * pxmm))
                        .bg(gpui::Rgba { r: 0.40, g: 0.60, b: 0.85, a: 0.35 }));
                }
            }
        }
        // The hits of the search panel, all marked (Euro-Office marks every match yellow)
        let hits = if self.find_open && self.nav_open && self.nav_tab == 2 { self.find_hits() } else { Vec::new() };
        // A match in a note is marked where the note is printed
        let note_hit = self.find_note.clone().and_then(|(p, s, e)| match p {
            crate::findall::Place::Note(i) => Some((self.note_block(i)?, s, e)),
            _ => None,
        }).or_else(|| {
            // and so is the selection in the note that is edited
            let sel = self.hf_ed.selection();
            Some((self.note_block(self.note_here()?)?, sel.start, sel.end)).filter(|(_, s, e)| s < e)
        });
        for (li, line) in self.page.lines.iter().enumerate() {
            // (a line out of the window is not looked at, not even for its characters)
            if !self.page.vertical && (line.y_mm < win_from || line.y_mm > win_to) {
                continue;
            }
            if line.cells.is_empty() {
                continue;
            }
            if line.y_mm < open_above - 0.01 || line.y_mm > open_below {
                continue;
            }
            if self.page.vertical && self.page.vert_w.get(li).copied().unwrap_or(0.0) >= 0.0 {
                // 縦書き: 列の x に1字ずつ正立で置く。選択は縦の下地、
                // キャレットは横棒(変換下線は初版では出さない)
                let colx = self.page.vert_x.get(li).copied().unwrap_or(0.0);
                let mine = match self.target {
                    Target::Body => line.from_body,
                    Target::Cell { table, row, col } => {
                        line.cell == Some((table, row, col))
                    }
                };
                let (ls, le) = (line.byte0, line.byte_end());
                let yr = |upto: usize| -> f32 { line.x_at(upto) };
                let selr = self.ed.selection();
                if mine && !selr.is_empty() && selr.start < le && selr.end > ls {
                    let a = selr.start.max(ls) - ls;
                    let b = selr.end.min(le) - ls;
                    paper = paper.child(div().absolute()
                        .left(px(colx * pxmm))
                        .top(px((line.y_mm + yr(a)) * pxmm))
                        .w(px(LINE_MM * 0.9 * pxmm))
                        .h(px((yr(b) - yr(a)).max(1.5) * pxmm))
                        .bg(gpui::Rgba { r: 0.40, g: 0.60, b: 0.85, a: 0.35 }));
                }
                if mine {
                    let cur = self.ed.cursor();
                    if cur >= ls && cur <= le {
                        paper = paper.child(div().absolute()
                            .left(px(colx * pxmm))
                            .top(px((line.y_mm + yr(cur - ls)) * pxmm))
                            .w(px(LINE_MM * 0.9 * pxmm))
                            .h(px(1.5))
                            .bg(crate::dk::lc(0x165E83)));
                    }
                }
                for c in &line.cells {
                    let spt = c.size_pt * 96.0 / 72.0 * self.zoom;
                    let (family, weight) = self.screen_face(c.font.as_deref(), c.fmt.bold, false);
                    let mut d = div().absolute()
                        .left(px(colx * pxmm))
                        .top(px((line.y_mm + c.x_mm) * pxmm))
                        .text_size(px(spt))
                        .font_family(family)
                        .font_weight(weight)
                        .whitespace_nowrap()
                        .child(SharedString::from(c.ch.to_string()));
                    d = match &c.fmt.color {
                        Some(cl) => d.text_color(gpui::Rgba {
                            r: hex(cl, 0), g: hex(cl, 1), b: hex(cl, 2), a: if self.hf_open().is_some() { 0.4 } else { 1.0 },
                        }),
                        None => d.text_color({ let mut c: gpui::Rgba = crate::dk::lc(0x1B1B1B).into(); if self.hf_open().is_some() { c.a = 0.4; } c }),
                    };
                    paper = paper.child(d);
                }
                continue;
            }
            let pt = line.cells[0].size_pt;
            let sz = pt * 96.0 / 72.0 * self.zoom;
            let x0 = self.left_at(line.y_mm) + line.cells[0].x_mm;
            // 字は行の箱の中の置き場(`dip_mm`)だけ下げて描く(紙と同じ。2026-09-08)
            let top = (line.y_mm + line.dip_mm) * pxmm - sz * 0.88;

            if let Some(m) = &marked {
                let mine = match self.target {
                    Target::Body => line.from_body,
                    Target::Cell { table, row, col } => line.cell == Some((table, row, col)),
                };
                if !mine {
                    // 編集していない行に変換下線は出さない
                } else {
                let (ls, le) = (line.byte0, line.byte_end());
                if m.start < le && m.end > ls {
                    let a = m.start.max(ls) - ls;
                    let b = m.end.min(le) - ls;
                    // 幅は x 位置から出す(均等割付で字間が広がってもずれない)。
                    // 頭の印は飛ばす(2026-09-11)
                    let xr = |upto: usize| -> f32 { line.x_at(upto) - line.cells[0].x_mm };
                    paper = paper.child(div().absolute()
                        .left(px((x0 + xr(a)) * pxmm))
                        .top(px(top + sz * (1.05 + if pics { 0.0 } else { HALF_LEADING })))
                        .w(px((xr(b) - xr(a)).max(1.0) * pxmm))
                        .h(px(2.0)).bg(crate::dk::lc(0x165E83)));
                }
                }
            }
            // 選択の色。**選択が見えないと、コピーも切り取りも信用できない**
            // (ドラッグで選べるようにしても、色が出なければ「できない」に見える)
            // A selection across texts is drawn instead of the plain one
            let (selr, multiply) = match &range_of {
                Some(h) if line.from_body => (h.body.clone(), true),
                Some(_) => (0..0, false),
                None => (self.ed.selection(), false),
            };
            if !hits.is_empty() && (line.from_body || line.cell.is_some()) {
                let (ls, le) = (line.byte0, line.byte_end());
                let here = match line.cell {
                    Some((t, r, c)) => crate::findall::Place::Cell(t, r, c),
                    None => crate::findall::Place::Body,
                };
                for h in hits.iter().filter(|h| h.place == here && h.start < le && h.end > ls) {
                    let (a, b) = (h.start.max(ls) - ls, h.end.min(le) - ls);
                    let xr = |upto: usize| -> f32 { line.x_at(upto) - line.cells[0].x_mm };
                    paper = paper.child(div().absolute()
                        .left(px((x0 + xr(a)) * pxmm))
                        .top(px(top + sz * if pics { SEL_DROP_PIC } else { SEL_DROP }))
                        .w(px((xr(b) - xr(a)).max(1.5) * pxmm))
                        .h(px(sz * 1.2))
                        .bg(gpui::Rgba { r: 1.0, g: 0.93, b: 0.0, a: 0.55 }));
                }
            }
            if !selr.is_empty() {
                let mine = multiply || match self.target {
                    Target::Body => line.from_body,
                    Target::Cell { table, row, col } => line.cell == Some((table, row, col)),
                };
                let (ls, le) = (line.byte0, line.byte_end());
                if mine && selr.start < le && selr.end > ls {
                    let a = selr.start.max(ls) - ls;
                    let b = selr.end.min(le) - ls;
                    let xr = |upto: usize| -> f32 { line.x_at(upto) - line.cells[0].x_mm };
                    paper = paper.child(div().absolute()
                        .left(px((x0 + xr(a)) * pxmm))
                        .top(px(top + sz * if pics { SEL_DROP_PIC } else { SEL_DROP }))
                        .w(px((xr(b) - xr(a)).max(1.5) * pxmm))
                        .h(px(sz * 1.2))
                        // 半透明の青。文字より下・蛍光ペンより上に敷く
                        .bg(gpui::Rgba { r: 0.40, g: 0.60, b: 0.85, a: 0.35 }));
                }
            }
            // 文字は**同じ書式の連なり**ごとに描く(部分書式。太字・大きさ・
            // 書体・色が行の中で混ざっても、その通りに出る)
            if !pics {
                let mut i = 0usize;
                while i < line.cells.len() {
                    // **タブと改行は描きません。** 字の並びは gpui が書体の幅で
                    // 置くので、タブを混ぜるとその幅で後ろが全部ずれます。目次の
                    // 行は「見出し + タブ + 点線 + 頁番号」で、点線が頁番号を
                    // 追い越して紙の外まで伸びていました(2026-09-22)。
                    // 紙の側は 1 字ずつ置くので、ここだけの違いでした
                    if matches!(line.cells[i].ch, '\t' | '\n') {
                        i += 1;
                        continue;
                    }
                    let c0 = &line.cells[i];
                    let j = run_end(&line.cells, i);
                    let seg = &line.cells[i..j];
                    let text: String = seg.iter().map(|c| c.ch).collect();
                    let w_mm: f32 = seg.iter().map(|c| c.w_mm).sum();
                    let f = &c0.fmt;
                    let sx = self.left_at(line.y_mm) + c0.x_mm;
                    let spt = c0.size_pt * 96.0 / 72.0 * self.zoom;
                    // A superscript or subscript letter is already set smaller
                    // by the layout; it is moved by the same amount as on
                    // paper (`typeset::raised_rise_mm`)
                    let stop = (line.y_mm + line.dip_mm - typeset::raised_rise_mm(f, c0.size_pt)) * pxmm
                        - spt * 0.88;
                    // (A content control is framed only while it has the caret: `form_overlay`)
                    // 参照(フィールド)はうっすら網掛け(Word の作法)。
                    // 「ここは計算された値」と分かるように
                    if f.field.is_some() {
                        paper = paper.child(div().absolute()
                            .left(px(sx * pxmm)).top(px(stop + spt * HALF_LEADING))
                            .w(px(w_mm * pxmm)).h(px(spt * 1.15))
                            .bg(gpui::Rgba { r: 0.55, g: 0.6, b: 0.65, a: 0.16 }));
                    }
                    // 蛍光ペン。字の下に色を敷く
                    if let Some(h) = &f.highlight {
                        let bg = match h.as_str() {
                            "green" => rgb(0xC9F0C9),
                            "cyan" => rgb(0xC9EEF0),
                            _ => rgb(0xF7EFA8),
                        };
                        paper = paper.child(div().absolute()
                            .left(px(sx * pxmm)).top(px(stop + spt * HALF_LEADING))
                            .w(px(w_mm * pxmm)).h(px(spt * 1.15))
                            .bg(bg));
                    }
                    let (family, weight) = self.screen_face(c0.font.as_deref(), f.bold, f.italic);
                    let mut d = div().absolute()
                        .left(px(sx * pxmm)).top(px(stop))
                        .text_size(px(spt))
                        .font_family(family)
                        .font_weight(weight)
                        .whitespace_nowrap()
                        .child(ui::kanatext::text(text, self.screen_palt(c0.font.as_deref())));
                    if f.italic {
                        d = d.italic();
                    }
                    d = match &f.color {
                        Some(c) => d.text_color(gpui::Rgba {
                            r: hex(c, 0), g: hex(c, 1), b: hex(c, 2), a: if self.hf_open().is_some() { 0.4 } else { 1.0 },
                        }),
                        None => d.text_color({ let mut c: gpui::Rgba = crate::dk::lc(0x1B1B1B).into(); if self.hf_open().is_some() { c.a = 0.4; } c }),
                    };
                    paper = paper.child(d);
                    // 下線・取り消し線は連なりごとに引く(gpui の text に無い)
                    // 位置は紙と同じ定数(ベースラインは `stop` から 0.88 字下)
                    for (on, dy) in [
                        (f.underline, spt * (0.88 - typeset::UNDERLINE_EM + HALF_LEADING)),
                        (f.strike, spt * (0.88 - typeset::STRIKE_EM + HALF_LEADING)),
                    ] {
                        if on {
                            paper = paper.child(div().absolute()
                                .left(px(sx * pxmm)).top(px(stop + dy))
                                .w(px(w_mm * pxmm)).h(px(1.0))
                                .bg(crate::dk::lc(0x1B1B1B)));
                        }
                    }
                    i = j;
                }
            }

            // Nonprinting characters (the view only, the document is not changed): a dot at each
            // space and the paragraph mark at the end of the last line of a paragraph, as Euro-Office
            // draws them. A wrapped line has no mark at its end
            if self.show_marks && line.from_body {
                let ink = rgb(0x5A6B7B);
                for c in &line.cells {
                    if c.ch == ' ' {
                        let d = (sz * 0.13).max(2.0);
                        paper = paper.child(div().absolute()
                            .left(px((self.left_at(line.y_mm) + c.x_mm + c.w_mm * 0.5) * pxmm - d / 2.0))
                            .top(px(top + sz * 0.72 - d / 2.0))
                            .w(px(d)).h(px(d)).rounded_full().bg(ink));
                    } else if c.ch == '\u{3000}' {
                        paper = paper.child(div().absolute()
                            .left(px((self.left_at(line.y_mm) + c.x_mm + c.w_mm * 0.3) * pxmm))
                            .top(px(top + sz * 0.35))
                            .text_size(px(sz * 0.6)).text_color(ink)
                            .child("□"));
                    }
                }
                if is_paragraph_end(&self.page.lines, li) {
                    let end_x = line.cells.last().map(|c| c.x_mm + c.w_mm).unwrap_or(0.0);
                    paper = paper.child(div().absolute()
                        .left(px((self.left_at(line.y_mm) + end_x) * pxmm)).top(px(top))
                        .text_size(px(sz * 0.9)).text_color(ink)
                        .child("\u{b6}"));
                }
            }
        }
        {
            // ヘッダー・フッター。画面の紙は巻物なので、ヘッダーは紙の頭、
            // フッターは紙の末尾の頁の位置に出す(番号は1ページ目のもの。
            // 各ページの本当の番号は PDF で入る)。編集中は青、普段は灰色
            //
            // **頁ごとに、その頁の部品を出します**(2026-09-21 発注者)。行の
            // `y_mm` はその紙の中の位置なので、紙の上端(`page_tops`)を足します
            for (pages, footer) in [(&self.header_lines, false), (&self.footer_lines, true)] {
                let active = self.hf_open() == Some(footer);
                for (k, lines) in pages.iter().enumerate() {
                    let dy = self
                        .page_tops
                        .get(k)
                        .or_else(|| self.page_offsets.get(k))
                        .copied()
                        .unwrap_or(0.0);
                    // The left edge of the page: the right page of a spread stands to the right
                    let dx = self.page_lefts.get(k).copied().unwrap_or(0.0);
                    let kind = self.hf_kinds.get(k);
                    for line in lines.iter() {
                        let slot = kind.map(|h| crate::findall::Place::HeadFoot { key: h.key, part: h.part, footer, cell: line.cell });
                        // The matches of the search, and the selection while it is edited
                        let (ls, le) = (line.byte0, line.byte_end());
                        let top = (line.y_mm + line.dip_mm + dy) * pxmm;
                        let mark = |from: usize, to: usize, color: gpui::Rgba| {
                            let (a, b) = (from.max(ls) - ls, to.min(le) - ls);
                            let size = line.cells.first().map_or(SIZE_PT, |c| c.size_pt) * 96.0 / 72.0 * self.zoom;
                            let (xa, xb) = (line.x_at(a), line.x_at(b));
                            div().absolute()
                                .left(px((dx + self.left_at(dy) + xa) * pxmm))
                                .top(px(top - size * 0.9))
                                .w(px((xb - xa).max(0.3) * pxmm))
                                .h(px(size * 1.2))
                                .bg(color)
                        };
                        for h in hits.iter().filter(|h| Some(&h.place) == slot.as_ref() && h.start < le && h.end > ls) {
                            paper = paper.child(mark(h.start, h.end, gpui::Rgba { r: 1.0, g: 0.93, b: 0.0, a: 0.55 }));
                        }
                        let sel = self.hf_ed.selection();
                        if active && k == self.hf_page && line.cell == self.hf_cell && sel.start < le && sel.end > ls {
                            paper = paper.child(mark(sel.start, sel.end, gpui::Rgba { r: 0.40, g: 0.60, b: 0.85, a: 0.35 }));
                        }
                        // **A line is drawn in pieces, as the body is.** One
                        // string from the first cell's x lost everything a tab
                        // does: the page number of Word's business plan
                        // template sits at a right stop and came out right
                        // after the company name (2026-09-21). A piece ends at
                        // a tab and where the face or the size changes
                        // With page pictures the letters are in the picture already
                        let mut i = 0usize;
                        while !pics && i < line.cells.len() {
                            let c0 = &line.cells[i];
                            if c0.ch == '\t' || c0.ch == '\n' {
                                i += 1;
                                continue;
                            }
                            let mut j = i + 1;
                            while j < line.cells.len() {
                                let c = &line.cells[j];
                                if c.ch == '\t'
                                    || c.ch == '\n'
                                    || c.font != c0.font
                                    || c.fmt.bold != c0.fmt.bold
                                    || c.fmt.italic != c0.fmt.italic
                                    || (c.size_pt - c0.size_pt).abs() > 0.01
                                {
                                    break;
                                }
                                j += 1;
                            }
                            let sz = c0.size_pt * 96.0 / 72.0 * self.zoom;
                            let x0 = dx + self.left_at(dy) + c0.x_mm;
                            let top = (line.y_mm + line.dip_mm + dy) * pxmm - sz * 0.88;
                            let (family, weight) =
                                self.screen_face(c0.font.as_deref(), c0.fmt.bold, c0.fmt.italic);
                            let text: String = line.cells[i..j].iter().map(|c| c.ch).collect();
                            paper = paper.child(div().absolute()
                                .left(px(x0 * pxmm)).top(px(top))
                                .text_size(px(sz))
                                .font_family(family)
                                .font_weight(weight)
                                .whitespace_nowrap()
                                .text_color(if active { crate::dk::lc(0x165E83) } else { rgb(0x8899A6) })
                                .child(ui::kanatext::text(text, self.screen_palt(c0.font.as_deref()))));
                            i = j;
                        }
                    }
                }
            }
            // 脚注。**紙(PDF)と同じ割り当て**で、そのページの下に仕切り線とともに出す。
            // 割り当ては paginate_full から受け取っているので、画面と紙で
            // 脚注の出るページが食い違わない
            for (k, idx) in self.page_notes.iter().enumerate() {
                if idx.is_empty() {
                    continue;
                }
                // The corner of the page the notes belong to: the paper's top (`page_tops`) and, in
                // the spread, its left edge, and the paper that page is made on, as the header
                // lines of the page are placed
                if k >= self.page_offsets.len() {
                    continue;
                }
                let (dx, off, q) = self.page_corner(k);
                let tops = self.note_tops(k);
                // The line above the notes, a third of their width as on paper
                if !pics {
                    let bottom = off + q.height_mm - q.bottom_mm;
                    for (x, up, w) in self.page.note_places(idx).seps {
                        paper = paper.child(div().absolute()
                            .left(px((dx + q.margin_mm + x) * pxmm))
                            .top(px((bottom - up) * pxmm))
                            .w(px(w / 3.0 * pxmm))
                            .h(px(1.0))
                            .bg(rgb(0x99A5AE)));
                    }
                }
                for (i, note_top) in &tops {
                    let Some(nb) = self.page.notes.get(*i) else { continue };
                    for nl in &nb.lines {
                        if nl.cells.is_empty() {
                            continue;
                        }
                        let pt = nl.cells[0].size_pt;
                        let sz = pt * 96.0 / 72.0 * self.zoom;
                        let y = off + note_top + nl.y_mm;
                        // The match of the search in this note
                        let (ls, le) = (nl.byte0, nl.byte_end());
                        if let Some(&(_, s, e)) = note_hit.as_ref().filter(|(n, s, e)| n == i && *s < le && *e > ls) {
                            let (xa, xb) = (nl.x_at(s.max(ls) - ls), nl.x_at(e.min(le) - ls));
                            paper = paper.child(div().absolute()
                                .left(px((dx + q.margin_mm + nb.x_mm + xa) * pxmm))
                                .top(px(y * pxmm - sz * 0.9))
                                .w(px((xb - xa).max(0.3) * pxmm))
                                .h(px(sz * 1.2))
                                .bg(gpui::Rgba { r: 0.40, g: 0.60, b: 0.85, a: 0.35 }));
                        }
                        if !pics {
                            paper = paper.child(div().absolute()
                                .left(px((dx + q.margin_mm + nb.x_mm + nl.cells[0].x_mm) * pxmm))
                                .top(px(y * pxmm - sz * 0.88))
                                .text_size(px(sz))
                                .font_family(self.font_name.clone())
                                .whitespace_nowrap()
                                .text_color(rgb(0x1C1C1C))
                                .child(ui::kanatext::text(
                                    nl.cells.iter().map(|c| c.ch).collect::<String>(),
                                    self.screen_palt(nl.cells[0].font.as_deref()))));
                        }
                    }
                }
            }
        }
        paper
    }
}
