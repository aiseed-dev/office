//! What a laid-out document puts on its pages: the text, the rules, the repeated header rows, the
//! fills, the pictures, and what each page has of its own

use super::*;

/// The pages of a document and where they lie in the scroll
pub(super) struct Pages<'a> {
    sheet: &'a typeset::Sheet,
    full: &'a crate::Pagination,
    dress: &'a crate::PageDress,
    paper: crate::Paper,
    /// The top of the body of each page (the scroll's coordinate), and whether they rise page by
    /// page (then a page is found by halving)
    ues: Vec<f32>,
    ues_rise: bool,
    edges: Vec<(usize, typeset::Rule)>,
}

/// A rule as the page draws it: `y_of` turns the rule's y into the distance from the top of
/// the paper
fn leaf_rule(pp: crate::Paper, r: &typeset::Rule, y_of: &dyn Fn(f32) -> f32) -> Rule {
    Rule {
        x1_mm: pp.margin_mm + r.at[0],
        y1_mm: pp.height_mm - y_of(r.at[1]),
        x2_mm: pp.margin_mm + r.at[2],
        y2_mm: pp.height_mm - y_of(r.at[3]),
        // The width the rule carries, else the 0.5pt Word draws a
        // `w:sz="4"` edge with (ECMA-376 17.3.4)
        w_mm: if r.pt > 0.0 { r.pt * 25.4 / 72.0 } else { 0.2 },
        // The colour the border names (`w:color`, ECMA-376 17.4.67);
        // `auto` is black
        rgb: match r.rgb {
            Some(c) => (c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0),
            None => (0.0, 0.0, 0.0),
        },
        // A dotted or dashed edge (`w:val`, ECMA-376 17.18.2): the pattern is in units of the
        // line's own width, at least 0.25 mm
        dash: crate::dash_pattern(r.dash, if r.pt > 0.0 { r.pt * 25.4 / 72.0 } else { 0.2 }),
        ..Default::default()
    }
}

impl<'a> Pages<'a> {
    pub fn new(sheet: &'a typeset::Sheet, full: &'a crate::Pagination, dress: &'a crate::PageDress, paper: crate::Paper) -> Self {
        let paper_of = |k: usize| full.papers.get(k).copied().unwrap_or(paper);
        let offsets = &full.offsets;
        // The top of the body of each page (the scroll's coordinate), made once
        let ues: Vec<f32> = offsets
            .iter()
            .enumerate()
            // A page that repeats a table's header row starts its body `header_h` lower. Without
            // that, the rules of the last row of the page before reached this page's range and
            // were drawn above its margin
            .map(|(i, off)| off + paper_of(i).top_mm - typeset::BASE_UP_MM + full.header_h.get(i).copied().unwrap_or(0.0))
            .collect();
        // (the tops rise page by page, so the page is found by halving)
        let ues_rise = ues.windows(2).all(|w| w[0] <= w[1]);
        Pages { sheet, full, dress, paper, ues, ues_rise, edges: crate::split_edges(sheet, full) }
    }

    fn paper_of(&self, k: usize) -> crate::Paper {
        self.full.papers.get(k).copied().unwrap_or(self.paper)
    }

    /// Where page `k` begins in the scroll
    fn offset(&self, k: usize) -> f32 {
        self.full.offsets.get(k).copied().unwrap_or(0.0)
    }

    /// (a page that is not made has nothing put on it)
    fn wanted(&self, k: usize) -> bool {
        self.dress.only.as_ref().is_none_or(|o| o.contains(&k))
    }

    /// The page of a rule or a fill whose top is at `y`
    fn part_of(&self, y: f32) -> usize {
        let Pages { ues, ues_rise, .. } = self;
        if *ues_rise {
            ues.partition_point(|top_gap| *top_gap <= y).saturating_sub(1)
        } else {
            ues.iter().rposition(|top_gap| *top_gap <= y).unwrap_or(0)
        }
    }

    /// The upright rules of a cell that goes on over pages stand on each of them. On a page the
    /// cell leaves in the middle of a row they go down to the foot of the body in an odt, as
    /// LibreOffice 26.8.3.1 draws them (2026-12-26), else to where the next page goes on
    /// (page, where the next page goes on, the foot on that page) of each page `a` to `b` leaves
    fn breaks_in(&self, a: f32, b: f32) -> Vec<(usize, f32, f32)> {
        let Pages { sheet, full, ues, edges, .. } = self;
        // Where the body of a page begins in the scroll (`ues` stands higher, for the rules over
        // the first line); less than 1mm beyond it is the slack of a row
        let body = |k: usize| ues.get(k).map(|u| u + typeset::BASE_UP_MM).filter(|top| *top < b - 1.0);
        let mut k = self.part_of(a);
        let mut out = Vec::new();
        while let Some(next) = body(k + 1) {
            let pp = self.paper_of(k);
            let margin = self.offset(k) + pp.height_mm - pp.bottom_mm;
            let foot = if edges.iter().any(|e| e.0 == k) {
                next
            } else if sheet.odf_source && full.notes.get(k).is_none_or(|n| n.is_empty()) {
                margin
            } else {
                next.min(margin)
            };
            out.push((k, next, foot));
            k += 1;
        }
        out
    }

    /// 行を頁へ配ります。**y は上からの mm** なので、PDF の下からの mm に直します
    pub fn text(&self, pages: &mut [Leaf], font_of: &dyn Fn(Option<&str>) -> u8) {
        let (sheet, pages_of) = (self.sheet, &self.full.pages);
        // The letters of the face named last
        let mut letters = None;
        for (i, line) in sheet.lines.iter().enumerate() {
            let k = pages_of.get(i).copied().unwrap_or(1).max(1) - 1;
            if !self.wanted(k) {
                continue;
            }
            let off = self.offset(k);
            let pp = self.paper_of(k);
            let (mx, ph) = (pp.margin_mm, pp.height_mm);
            // **字は行の箱の中の置き場(`dip_mm`)だけ下げて描く**(2026-09-08)。
            // 頁割りやカーソルは `y_mm` のまま(箱の物差し)
            // A vertical page has no baseline drop: its columns run down from the top
            let folded = sheet.vertical && sheet.vert_w.get(i).copied().unwrap_or(0.0) >= 0.0;
            let y_roll = line.y_mm + if folded { 0.0 } else { line.dip_mm } - off;
            let y = ph - y_roll;
            let Some(p) = pages.get_mut(k) else { continue };
            if folded {
                self.vertical_line(p, i, line, (ph, y_roll), font_of);
            } else {
                line_onto(p, line, (mx, y), &mut letters, font_of);
            }
        }
    }

    /// Line `i` of a vertical text, on a page `ph` mm high
    fn vertical_line(&self, p: &mut Leaf, i: usize, line: &typeset::Line, (ph, y_roll): (f32, f32), font_of: &dyn Fn(Option<&str>) -> u8) {
        let sheet = self.sheet;
        // **縦書きは1字ずつ**。列の x(絶対 mm)に正立で置き、
        // 字の腰は「上からの距離 + だいたいの上がり」で合わせます
        // (いまの道と同じ決め)
        // (`vert_x` is the column's left edge, absolute on the page; the glyph is centred in
        // the column, whose width is `vert_w`)
        let colx = sheet.vert_x.get(i).copied().unwrap_or(0.0);
        let colw = sheet.vert_w.get(i).copied().unwrap_or(0.0);
        for c in &line.cells {
            if c.ch == '\n' {
                continue;
            }
            let em = c.size_pt * 0.3528;
            let gx = if colw > 0.0 { colx + (colw - em) / 2.0 } else { colx };
            p.pieces.push(Piece { z: 0,
                x_mm: gx,
                y_mm: ph - (y_roll + c.x_mm + em * 0.85),
                size_pt: c.size_pt,
                text: c.ch.to_string(),
                color: c.fmt.color.clone(),
                w_mm: em,
                underline: c.fmt.underlines(c.ch),
                strike: c.fmt.strike,
                deco: c.fmt.deco(),
                bold: c.fmt.bold,
                highlight: c.fmt.highlight.clone(),
                font: font_of(c.font.as_deref()),
                rotation: 0.0,
                italic: c.fmt.italic,
                tc_pt: c.fmt.spacing_pt,
                tz: c.fmt.w_pct,
                clip: None,
                kana_palt: false,
            });
        }
    }

    /// **罫線は、その線が仕切る行と同じ紙に載せます**(2026-09-01 発注者
    /// 「ページの最後に表の最初の罫線がくるときは、次ページ」)。
    ///
    /// 前は線の y だけで紙を決めていました。行が次の紙へ動いても線は動かず、
    /// 表の頭の線だけが前の紙の最後に残り、次の紙は線の無い表で始まります。
    /// 内閣府の調査票の3枚目は、表の上の線が2枚目の余白の外に出ていました。
    ///
    /// 紙の頭の少し上に来た線は、その紙の物とみなします。表の頭の線は
    /// 1行目より 1行ぶん上に引くので、そのぶんを見ます
    /// 紙 i の中身の上端(巻物の座標)。1行目の箱の頭です。表の頭の線は
    /// 1行目のベースラインより上に引くので、ここまでを紙 i の物とみなします
    pub fn rules(&self, pages: &mut [Leaf]) {
        let (sheet, ues_rise) = (self.sheet, self.ues_rise);
        let ends = crate::table_ends(sheet, self.full);
        for (i, r) in sheet.rules.iter().enumerate() {
            let (a, b) = (r.at[1].min(r.at[3]), r.at[1].max(r.at[3]));
            let breaks = if ues_rise && (r.at[0] - r.at[2]).abs() < 0.01 && b - a > 2.0 { self.breaks_in(a, b) } else { Vec::new() };
            if let Some(&(last, next, _)) = breaks.last() {
                let from = std::iter::once(a).chain(breaks.iter().map(|x| x.1));
                for ((k, _, to), from) in breaks.iter().copied().chain([(last + 1, next, b)]).zip(from) {
                    let off = self.offset(k);
                    if let Some(p) = pages.get_mut(k).filter(|_| self.wanted(k)) {
                        p.rules.push(leaf_rule(self.paper_of(k), &typeset::Rule { at: [r.at[0], from, r.at[2], to], ..*r }, &|y| y - off));
                    }
                }
                continue;
            }
            let k = self.part_of(r.at[1].min(r.at[3]));
            let k = ends.get(&i).copied().filter(|e| e + 1 == k).unwrap_or(k).min(pages.len().saturating_sub(1));
            if !self.wanted(k) {
                continue;
            }
            let off = self.offset(k);
            let pp = self.paper_of(k);
            if let Some(p) = pages.get_mut(k) {
                p.rules.push(leaf_rule(pp, r, &|y| y - off));
            }
        }
    }

    /// A cell that goes on over pages has its bottom border at the foot of each page it leaves and
    /// its top border at the top of each it comes to (LibreOffice 26.8.3.1, 2026-12-26; a docx is
    /// not measured yet)
    pub fn cell_edges(&self, pages: &mut [Leaf]) {
        let Pages { sheet, full, ues_rise, .. } = *self;
        if ues_rise && sheet.odf_source {
            for b in &sheet.cell_boxes {
                let (top, bottom) = (b.top_mm, b.top_mm + b.h_mm);
                for (k, next, foot) in self.breaks_in(top, bottom) {
                    // The rules along the edge at `y`, as far as the cell goes. One can run on over the
                    // next cells; those of a table inside the cell do not fill the edge
                    let (x0, x1) = (b.x_mm, b.x_mm + b.w_mm);
                    let edge = |y: f32| -> Vec<typeset::Rule> {
                        let along: Vec<typeset::Rule> = sheet
                            .rules
                            .iter()
                            .filter(|r| (r.at[1] - r.at[3]).abs() < 0.01 && (r.at[1] - y).abs() < 1.0)
                            .map(|r| typeset::Rule { at: [r.at[0].min(r.at[2]).max(x0), r.at[1], r.at[0].max(r.at[2]).min(x1), r.at[3]], ..*r })
                            .filter(|r| r.at[2] - r.at[0] > 0.6)
                            .collect();
                        let filled: f32 = along.iter().map(|r| r.at[2] - r.at[0]).sum();
                        if filled < 0.9 * b.w_mm { Vec::new() } else { along }
                    };
                    for (page, from, to) in [(k, bottom, foot), (k + 1, top, next)] {
                        // (the header row repeated above it closes it already)
                        if page > k && full.header_h.get(page).is_some_and(|h| *h > 0.0) {
                            continue;
                        }
                        let off = self.offset(page);
                        if let Some(p) = pages.get_mut(page).filter(|_| self.wanted(page)) {
                            p.rules.extend(edge(from).iter().map(|r| leaf_rule(self.paper_of(page), &typeset::Rule { at: [r.at[0], to, r.at[2], to], ..*r }, &|y| y - off)));
                        }
                    }
                }
            }
        }
    }

    /// The rule between two rows of a table that breaks there closes the fragment on the page
    /// before as well (`split_edges`). One that already landed on that page is not drawn twice
    pub fn fragment_edges(&self, pages: &mut [Leaf]) {
        for &(k, r) in &self.edges {
            if !self.wanted(k) {
                continue;
            }
            let pp = self.paper_of(k);
            let Some(p) = pages.get_mut(k) else { continue };
            let here = leaf_rule(pp, &r, &|y| y);
            let same = |a: &Rule| (a.y1_mm - here.y1_mm).abs() < 0.05 && (a.y2_mm - here.y2_mm).abs() < 0.05 && (a.x1_mm - here.x1_mm).abs() < 0.05 && (a.x2_mm - here.x2_mm).abs() < 0.05;
            if !p.rules.iter().any(same) {
                p.rules.push(here);
            }
        }
    }

    /// **表の見出しの行を、2頁目から繰り返します**(2026-08-27)。
    ///
    /// 表が頁をまたぐと、次の頁は見出しの無い数字の並びになります。事務の
    /// 帳票では読めません。頁割りが見出しのぶんだけ頭を下げてあるので、
    /// その空いた所に1頁目の見出しの行を写します。
    pub fn repeated_headers(&self, pages: &mut [Leaf], font_of: &dyn Fn(Option<&str>) -> u8) {
        let Pages { sheet, full, .. } = *self;
        let pages_of = &full.pages;
        // The lines of each table that repeats its header, found in one pass (a pass for each table
        // makes the pages cost as much as the document is long times the number of such tables)
        let mut table_lines: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
        if !sheet.header_tables.is_empty() {
            for (i, line) in sheet.lines.iter().enumerate() {
                if let Some((tn, _, _)) = line.cell {
                    if sheet.header_tables.contains(&tn) {
                        table_lines.entry(tn).or_default().push(i);
                    }
                }
            }
        }
        for &t in &sheet.header_tables {
            // その表の見出しの行(行 0)と、その表が載っている頁
            let mut head: Vec<&typeset::Line> = Vec::new();
            let mut its: Vec<usize> = Vec::new();
            let mut first = usize::MAX;
            let mine: &[usize] = table_lines.get(&t).map_or(&[], |v| v.as_slice());
            for &i in mine {
                let line = &sheet.lines[i];
                let Some((tn, ri, _)) = line.cell else { continue };
                if tn != t {
                    continue;
                }
                let k = pages_of.get(i).copied().unwrap_or(1).max(1) - 1;
                first = first.min(k);
                if !its.contains(&k) {
                    its.push(k);
                }
                if ri == 0 {
                    head.push(line);
                }
            }
            if head.is_empty() {
                continue;
            }
            // The rest is for the pages the header is repeated on; none of them is made
            if !its.iter().any(|&k| k != first && self.wanted(k) && full.header_h.get(k).copied().unwrap_or(0.0) > 0.0) {
                continue;
            }
            let base = head.iter().map(|l| l.y_mm).fold(f32::MAX, f32::min);
            // The box of the header row: its rules and fills lie inside it
            let boxes: Vec<&typeset::CellBox> = sheet.cell_boxes.iter().filter(|b| b.table == t && b.row == 0).collect();
            let (mut top, mut bottom, mut left, mut right) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
            for b in &boxes {
                top = top.min(b.top_mm);
                bottom = bottom.max(b.top_mm + b.h_mm);
                left = left.min(b.x_mm);
                right = right.max(b.x_mm + b.w_mm);
            }
            let inside = |y1: f32, y2: f32, x1: f32, x2: f32| {
                !boxes.is_empty() && y1.min(y2) >= top - 0.6 && y1.max(y2) <= bottom + 0.6 && x1.min(x2) >= left - 0.6 && x1.max(x2) <= right + 0.6
            };
            let head_rules: Vec<typeset::Rule> = sheet.rules.iter().filter(|r| inside(r.at[1], r.at[3], r.at[0], r.at[2])).copied().collect();
            let head_fills: Vec<([f32; 4], String)> = sheet
                .fills
                .iter()
                .filter(|(at, _)| inside(at[1], at[1] + at[3], at[0], at[0] + at[2]))
                .cloned()
                .collect();
            for k in its {
                // **頁割りが場所を空けた頁にだけ**置きます。空いていない頁に
                // 置くと重なります(2026-08-27 に実物で重ねた)
                let space = full.header_h.get(k).copied().unwrap_or(0.0);
                if k == first || space <= 0.0 {
                    continue;
                }
                // (a page that is not made has nothing put on it)
                if !self.wanted(k) {
                    continue;
                }
                let pp = self.paper_of(k);
                let Some(p) = pages.get_mut(k) else { continue };
                // The rules and the fills of the header row go with its text, moved by the same
                // distance, so the repeated row has the borders and the shading of the first one
                // The row is set so that its bottom edge meets the top of the first row of the
                // table on this page; a row that goes on from the page before has no such edge, and
                // the header row stands in the space that was made for it
                let page_of = |i: usize| pages_of.get(i).copied().unwrap_or(1).max(1) - 1;
                let row_of = |i: usize| sheet.lines[i].cell.map_or(0, |c| c.1);
                let body_top = mine
                    .iter()
                    .filter(|&&i| page_of(i) == k && row_of(i) > 0)
                    .map(|&i| row_of(i))
                    .min()
                    .filter(|&r| mine.iter().all(|&i| row_of(i) != r || page_of(i) >= k))
                    .and_then(|r| sheet.cell_boxes.iter().filter(|b| b.table == t && b.row == r).map(|b| b.top_mm).reduce(f32::min));
                let off_k = self.offset(k);
                let dy = match body_top {
                    Some(y) => (y - off_k) - bottom,
                    None if sheet.odf_source && top < bottom => pp.top_mm - top,
                    None => pp.top_mm + typeset::BASE_UP_MM - base,
                };
                for r in &head_rules {
                    // The bottom edge of the header row is also the top edge of the first row here,
                    // which is already on the page
                    let one = leaf_rule(pp, r, &|y| y + dy);
                    let twice = p.rules.iter().any(|a| {
                        (a.y1_mm - one.y1_mm).abs() < 0.05 && (a.y2_mm - one.y2_mm).abs() < 0.05 && (a.x1_mm - one.x1_mm).abs() < 0.05 && (a.x2_mm - one.x2_mm).abs() < 0.05 && (a.w_mm - one.w_mm).abs() < 0.01 && a.rgb == one.rgb
                    });
                    if !twice {
                        p.rules.push(one);
                    }
                }
                for (at, color) in &head_fills {
                    p.fills.push(Fill {
                        x_mm: pp.margin_mm + at[0],
                        y_mm: pp.height_mm - (at[1] + dy) - at[3],
                        w_mm: at[2],
                        h_mm: at[3],
                        rgb: rgb(color),
                        ..Default::default()
                    });
                }
                // As the body draws them: in the faces the runs name, at the same height in the row
                for line in &head {
                    lines_onto(p, std::slice::from_ref(*line), pp.margin_mm, pp.height_mm - dy, font_of, 0);
                }
            }
        }
    }

    /// 塗り。**罫線より先に敷きます**(線を塗り潰さないため)。
    ///
    /// **紙の割り当ては罫線と同じ [`part_of`] を使います**(2026-09-03)。
    /// 前は `page_of` の範囲の判定で、紙の切れ目にかかったセルの塗りだけが
    /// 次の紙へ回り、字と罫線は前の紙に残っていました。表の帯の色が1枚
    /// ずれて出ます
    ///
    /// A fill that goes on over pages is laid on each of them, as the rules of its cell are
    pub fn fills(&self, pages: &mut [Leaf]) {
        let (sheet, ues_rise) = (self.sheet, self.ues_rise);
        for (at, color) in &sheet.fills {
            let (top, bottom) = (at[1], at[1] + at[3]);
            let breaks = if ues_rise { self.breaks_in(top, bottom) } else { Vec::new() };
            let mut parts: Vec<(usize, f32, f32)> = Vec::new();
            let mut from = (self.part_of(top), top);
            for (k, next, foot) in breaks {
                parts.push((k, from.1, foot));
                from = (k + 1, next);
            }
            parts.push((from.0.min(pages.len().saturating_sub(1)), from.1, bottom));
            for (k, from, to) in parts {
                if !self.wanted(k) {
                    continue;
                }
                let pp = self.paper_of(k);
                let off = self.offset(k);
                // Nothing in the upper margin: the top of a row can stand a little above the page
                // its lines went to
                let (from, to) = ((from - off).max(pp.top_mm), to - off);
                if to - from <= 0.01 {
                    continue;
                }
                if let Some(p) = pages.get_mut(k) {
                    p.fills.push(Fill {
                        x_mm: pp.margin_mm + at[0],
                        // (a PDF counts from the foot of the paper)
                        y_mm: pp.height_mm - to,
                        w_mm: at[2],
                        h_mm: to - from,
                        rgb: rgb(color),
                        ..Default::default()
                    });
                }
            }
        }
    }

    /// 画像。どの頁に載るかは上端の y で決めます。返りは出せなかった物
    pub fn pictures(&self, pages: &mut [Leaf]) -> Vec<String> {
        let Pages { sheet, full, paper, .. } = *self;
        let (starts, offsets) = (&full.starts, &full.offsets);
        let mut lost = Vec::new();
        let mut bad = 0;
        let mut wmf_text = 0usize;
        let placed = sheet
            .images
            .iter()
            .map(|(d, a, f)| {
                // An inline picture stretched to its fill rectangle is drawn
                // there and cut to its box; the box decides its page
                let (at, clip) = crate::stretch(*a, *f);
                (d, at, 0i32, true, clip, *a, typeset::Turn::default(), None)
            })
            .chain(sheet.float_images.iter().map(|f| (&f.bytes, f.rect, f.z, false, f.clip, f.clip.unwrap_or(f.rect), f.turn, f.page)));
        for (data, at, z, in_flow, clip, place, turn, paper_list) in placed {
            // **A picture in the text goes on the page its line went to.**
            // Pages overlap in the scroll's own measure once a page pulls its
            // last paragraph down, so picking by the page's origin can put a
            // picture one page late: the icon beside the last row of page 2 of
            // Word's business plan e22e6b47 came out at the top of page 3,
            // above the margin (2026-09-22). A line belongs to the page whose
            // first line (`starts`) is the last one at or above it, and the
            // bottom of an inline picture sits on its line's baseline, so the
            // same lookup puts the two together. A floating picture is placed
            // by its own anchor and keeps the geometric lookup
            let k = if let Some(k) = paper_list {
                // a floating picture that knows its page
                k
            } else if in_flow {
                starts.iter().rposition(|s| place[1] + place[3] >= *s - 0.01).unwrap_or(0)
            } else {
                page_of(offsets, place[1], paper.height_mm)
            };
            let off = self.offset(k);
            let pp = self.paper_of(k);
            // 紙面は上端の y。PDF は左下からなので、高さのぶん下げます
            let (x, y) = (pp.margin_mm + at[0], pp.height_mm - (at[1] - off) - at[3]);
            // **WMF は線と塗りの並びです。** 画素にせず、そのまま道にします
            // (2026-08-31)。内閣府の面談記録の様式が図をこの形で持っています
            // the clip box in the same page measure as the picture
            let clip = clip.map(|c: [f32; 4]| [pp.margin_mm + c[0], pp.height_mm - (c[1] - off) - c[3], c[2], c[3]]);
            if crate::wmf::is_wmf(data) {
                match crate::wmf::to_paths(data, x, y, at[2], at[3]) {
                    Some((mut add_path, left_text)) => {
                        wmf_text += left_text;
                        if let Some(c) = clip {
                            add_path.iter_mut().for_each(|m| m.cut_to(c));
                        }
                        if let Some(p) = pages.get_mut(k) {
                            p.paths.extend(add_path);
                        }
                    }
                    None => bad += 1,
                }
                continue;
            }
            if image::load_from_memory(data).is_err() {
                bad += 1;
                continue;
            }
            if let Some(p) = pages.get_mut(k) {
                p.images.push(Image {
                    within: None,
                    x_mm: x,
                    y_mm: y,
                    w_mm: at[2],
                    h_mm: at[3],
                    data: data.clone(),
                    z,
                    clip,
                    turn,
                });
            }
        }
        if bad > 0 {
            lost.push(format!("読めない画像 {bad} 件"));
        }
        if wmf_text > 0 {
            lost.push(format!("WMF の中の字 {wmf_text} 件"));
        }
        lost
    }

    /// The watermark and the page border
    pub fn dress(&self, k: usize, p: &mut Leaf, wm: &crate::watermark::Vml, setup: Option<typeset::PageSetup>) {
        let Pages { sheet, full, dress, .. } = *self;
        let starts = &full.starts;
        p.watermark = dress.watermark.clone();
        // The page border of the page's section (`w:pgBorders`)
        {
            let sect_of = |y: f32| sheet.sect_pages.iter().take_while(|(at, _)| y >= *at - 0.01).count();
            let y = starts.get(k).copied().unwrap_or(0.0);
            let first = k == 0 || starts.get(k - 1).is_none_or(|py| sect_of(*py) != sect_of(y));
            if let Some(pg) = starts.get(k).and_then(|y| sheet.setup_at(*y)).or(setup) {
                if pg.borders.is_some() {
                    let pp = self.paper_of(k);
                    crate::pgborder::put(p, &pg, pp.width_mm, pp.height_mm, first);
                }
            }
        }
        if p.watermark.is_some() {
            // The page's own setup: its section's, the document's, or one
            // made from the paper with the right margin as the left
            let pp = self.paper_of(k);
            let pg = starts.get(k).and_then(|y| sheet.setup_at(*y)).or(setup).unwrap_or(typeset::PageSetup {
                w_mm: pp.width_mm,
                h_mm: pp.height_mm,
                left_mm: pp.margin_mm,
                right_mm: pp.margin_mm,
                top_mm: pp.top_mm,
                bottom_mm: pp.bottom_mm,
                ..Default::default()
            });
            p.watermark_look = Some(wm.place(&pg));
        }
    }

    /// The lines of the header and the footer
    pub fn header_and_footer(&self, k: usize, p: &mut Leaf, lines: Vec<typeset::Line>, font_of: &dyn Fn(Option<&str>) -> u8) {
        // **飾りの行の y はページの上端からの mm**(巻物の座標ではありません)
        let pp = self.paper_of(k);
        for line in lines {
            char_borders(&line.cells, pp.margin_mm, pp.height_mm - (line.y_mm + line.dip_mm), 0, &mut p.rules);
            for c in &line.cells {
                // **A tab is not a letter.** It carries a width and no
                // shape; a face has no glyph for it, so drawing it leaves a
                // tofu box. The body loop has skipped it since 2026-09-01,
                // and this one did not: the footer of Word's business plan
                // template 8989d4b5 puts a `w:tab` between the company name
                // and the page number, and we drew it (2026-09-21). The
                // line break of a `w:br` has no shape either
                if c.ch == '\t' || c.ch == '\n' {
                    continue;
                }
                p.pieces.push(Piece { z: 0,
                    x_mm: pp.margin_mm + c.x_mm,
                    // **The text is drawn `dip_mm` below `y_mm`**, as the
                    // body is. The header and footer loop ignored it, so
                    // the screen and the print put the same line in two
                    // places (2026-09-21)
                    y_mm: pp.height_mm - (line.y_mm + line.dip_mm),
                    size_pt: c.size_pt,
                    text: c.ch.to_string(),
                    color: c.fmt.color.clone(),
                    w_mm: c.w_mm,
                    underline: c.fmt.underlines(c.ch),
                    strike: c.fmt.strike,
                    deco: c.fmt.deco(),
                    bold: c.fmt.bold,
                    highlight: c.fmt.highlight.clone(),
                    // The face a run of the header or footer names, the same
                    // as the body. Everything here was drawn in the
                    // document's face
                    font: font_of(c.font.as_deref()),
                    rotation: 0.0,
                    italic: c.fmt.italic,
                    tc_pt: c.fmt.spacing_pt,
                    tz: c.fmt.w_pct,
                    clip: None,
                    kana_palt: false,
                });
            }
        }
    }
}

/// The letters of the face named last
type LettersOf = Option<(String, Option<std::sync::Arc<typeset::font::Letters>>)>;

/// **見た目が同じ続きの字だけ**まとめます。1字ずつ置くと PDF が
/// 太りますが、まとめすぎると下線が隣の字まで伸び、太字が普通の字に
/// 掛かります(2026-08-27 に実物を見て気づいた — 題も見出しも
/// 細いままでした)
fn line_onto(p: &mut Leaf, line: &typeset::Line, (mx, y): (f32, f32), letters: &mut LettersOf, font_of: &dyn Fn(Option<&str>) -> u8) {
    char_borders(&line.cells, mx, y, 0, &mut p.rules);
    let mut run: Option<Piece> = None;
    // The last character of `run` was kerned: the next one starts a
    // new stretch at the place the layout gave it, since a stretch is
    // drawn with the face's own advances
    let mut kerned = false;
    // Whether the named face has the letter, for this letter and the one before
    let mut had = true;
    for c in &line.cells {
        let in_named = match c.font.as_deref() {
            Some(n) => {
                if letters.as_ref().is_none_or(|(k, _)| k != n) {
                    *letters = Some((n.to_string(), typeset::font::letters_of(n)));
                }
                letters.as_ref().and_then(|(_, l)| l.as_ref()).is_none_or(|l| l.has(c.ch))
            }
            None => true,
        };
        // **タブは字ではありません。** 幅だけ持たせて、字形は出しません。
        // 書体はタブの字形を持たないので、描くと豆腐(□)になります
        // (2026-09-01、内閣府の調査票の氏名欄で見つけました)。
        // 下線はタブの上にも引きます — 記入欄の下線はこれで出ます
        // 改行の字(段落の中の `w:br`)は幅 0 で行末にあるだけ。字形は出さない
        if c.ch == '\n' {
            continue;
        }
        if c.ch == '\t' {
            if let Some(r) = run.take() {
                p.pieces.push(r);
            }
            if c.fmt.underlines(c.ch) || c.fmt.strike || c.fmt.deco().is_some() {
                p.pieces.push(Piece { z: 0,
                    x_mm: mx + c.x_mm,
                    y_mm: y,
                    size_pt: c.size_pt,
                    text: String::new(),
                    color: c.fmt.color.clone(),
                    w_mm: c.w_mm,
                    underline: c.fmt.underlines(c.ch),
                    strike: c.fmt.strike,
                    deco: c.fmt.deco(),
                    bold: false,
                    highlight: c.fmt.highlight.clone(),
                    font: font_of(c.font.as_deref()),
                    rotation: 0.0,
                    italic: false,
                    tc_pt: 0.0,
                    tz: 0.0,
                    clip: None,
                    kana_palt: false,
                });
            }
            continue;
        }
        let same = run.as_ref().is_some_and(|r: &Piece| {
            (r.size_pt - c.size_pt).abs() < 0.01
                && r.color == c.fmt.color
                && r.bold == c.fmt.bold
                && r.italic == c.fmt.italic
                && r.underline == c.fmt.underlines(c.ch)
                && r.strike == c.fmt.strike
                && r.deco == c.fmt.deco()
                && r.highlight == c.fmt.highlight
                && (r.tc_pt - c.fmt.spacing_pt).abs() < 0.001
                && (r.tz - c.fmt.w_pct).abs() < 0.001
                // A raised or lowered letter sits on its own baseline
                && (r.y_mm - (y + typeset::raised_rise_mm(&c.fmt, c.size_pt))).abs() < 0.001
                // **字が続いている所だけ繋ぎます**(2026-09-03)。
                //
                // 繋いだまとまりは1つの文字列として描くので、字の位置は
                // 書体の送りで決まります。均等割り付け(`distribute` と
                // `w:tcFitText`)は字の間に空きを配るので、繋ぐとその
                // 空きが消えます。前の字の右端と次の字の左端が離れて
                // いれば、そこで切ります
                && (r.x_mm + r.w_mm - (mx + c.x_mm)).abs() < 0.05
                // 書体が変わる所でも切る(run ごとの書体を埋めるため)
                && r.font == font_of(c.font.as_deref())
                // A stretch is drawn in one face (`face_for`). The letters the named face
                // lacks are drawn in another one, so they are a stretch of their own
                && in_named == had
                && !kerned
        });
        had = in_named;
        kerned = c.kern_mm != 0.0;
        match &mut run {
            Some(r) if same => {
                r.text.push(c.ch);
                r.w_mm += c.w_mm;
            }
            _ => {
                if let Some(r) = run.take() {
                    p.pieces.push(r);
                }
                run = Some(Piece { z: 0,
                    x_mm: mx + c.x_mm,
                    // Superscript up, subscript down (`typeset::raised_rise_mm`)
                    y_mm: y + typeset::raised_rise_mm(&c.fmt, c.size_pt),
                    size_pt: c.size_pt,
                    text: c.ch.to_string(),
                    color: c.fmt.color.clone(),
                    w_mm: c.w_mm,
                    underline: c.fmt.underlines(c.ch),
                    strike: c.fmt.strike,
                    deco: c.fmt.deco(),
                    bold: c.fmt.bold,
                    highlight: c.fmt.highlight.clone(),
                    font: font_of(c.font.as_deref()),
                    rotation: 0.0,
                    italic: c.fmt.italic,
                    tc_pt: c.fmt.spacing_pt,
                tz: c.fmt.w_pct,
                clip: None,
                kana_palt: false,
                });
            }
        }
    }
    if let Some(r) = run.take() {
        p.pieces.push(r);
    }
}
