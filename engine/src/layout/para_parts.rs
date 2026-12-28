//! The parts of laying out a paragraph that stand by themselves: its number, its dropped capital, the
//! ruby over it, its borders and its shading, and the end of a section

use super::*;

/// The numbers of the list items and of the headings, from paragraph to paragraph
#[derive(Default)]
pub(super) struct Numbers {
    /// 段落番号は「何番目の箇条書きか」で決まる。段落の位置ではない。
    /// レベル(インデント)ごとに数え、浅い番号が進んだら深い数えは振り出しへ
    pub(super) counters: Vec<usize>,
    /// The number each outline level has now (an odt's outline numbering of the headings)
    pub(super) outline_counts: [u32; 10],
    /// **普通の段落を挟んだ後の番号の続き具合。** docx の箇条書き(`list_id`
    /// あり)は、同じ `numId` なら間に段落を挟んでも番号が続きます(Word の
    /// 約束。手順書の「1. 2. 3.」の間の説明文)。AsciiDoc の箇条書き
    /// (`list_id` なし)は今までどおり数え直します(2026-09-08、Word と
    /// 並べて見つけた。1. 1. 1. と出ていた)
    pub(super) last_list_id: Option<u32>,
    /// The counters of the docx lists that are not running now, per `w:num`
    pub(super) parked: std::collections::BTreeMap<u32, (Vec<usize>, Vec<ListKind>)>,
    pub(super) list_interrupted: bool,
    /// 表の中の番号(numId ごとに文書全体で続く)
    pub(super) list_counts: CellCounts,
    /// **段ごとの種類**(箇条書きか番号付きか)。種類が変われば別のリストなので
    /// 番号は1から振り直す。前は種類を見ていなかったので、箇条書き2つの後の
    /// 番号付きが「3.」から始まっていた(2026-08-18 に実機で見つけた)
    pub(super) kinds: Vec<ListKind>,
}

impl Numbers {
    /// The mark of a paragraph: the number or the bullet of a list item, the number of a heading, or
    /// the word of an admonition
    pub(super) fn mark(&mut self, doc: &Document, para: &Paragraph) -> Option<String> {
        match para.list {
            ListKind::None => {
                // A heading restarts the numbering of a list without a `list_id`
                // (AsciiDoc, Markdown). A docx list goes on across a heading and
                // any other paragraph: its counters belong to the `w:num` and only
                // an override or a restart rule resets them (ECMA-376 17.9.3,
                // 17.9.10), so it is only remembered as interrupted.
                if matches!(para.style, ParaStyle::Heading(_)) && self.last_list_id.is_none() {
                    self.counters.clear();
                    self.kinds.clear();
                } else {
                    self.list_interrupted = true;
                }
                match (para.outline_num, para.style) {
                    (true, ParaStyle::Heading(lv)) if !doc.outline_num.is_empty() => {
                        // A heading counts one more in its level, the levels above it
                        // that were not used yet count as their first, and the levels
                        // below start again (checked with LibreOffice 25.2: a level 3
                        // heading after a level 1 one shows 1.1.1)
                        let lv = (lv as usize).clamp(1, 10);
                        let start = |k: usize| doc.outline_num.get(k - 1).map_or(1, OutlineLevel::start_value);
                        for k in 1..lv {
                            if self.outline_counts[k - 1] == 0 {
                                self.outline_counts[k - 1] = start(k);
                            }
                        }
                        self.outline_counts[lv - 1] = if self.outline_counts[lv - 1] == 0 { start(lv) } else { self.outline_counts[lv - 1] + 1 };
                        self.outline_counts[lv..].fill(0);
                        outline_label(&doc.outline_num, &self.outline_counts, lv)
                    }
                    // **註記は印を紙にも出します。** 読むときに
                    // `NOTE: ` を字から外しているので、ここで戻さないと
                    // 紙の上では普通の段落と見分けが付きません
                    _ => admon_heading(para.style_id.as_deref()).map(str::to_string),
                }
            }
            _ => {
                let continues = para.list_id.is_some() && para.list_id == self.last_list_id;
                if para.list_id.is_some() && !continues {
                    // Another `w:num`: park the counters of the one that was running
                    // and take up the ones of this list (they are kept per `w:num`,
                    // so a bullet list between two numbered items does not restart
                    // them, ECMA-376 17.9.15)
                    if let Some(old) = self.last_list_id {
                        self.parked.insert(old, (std::mem::take(&mut self.counters), std::mem::take(&mut self.kinds)));
                    }
                    let (c, k) = self.parked.remove(&para.list_id.unwrap_or(0)).unwrap_or_default();
                    self.counters = c;
                    self.kinds = k;
                } else if (self.list_interrupted || self.last_list_id.is_some()) && !continues {
                    // An item without a `w:num` of its own (a list made here) between
                    // the items of a numbered one is another list as well: the numbers
                    // of the first are kept for its next item
                    if let Some(old) = self.last_list_id {
                        self.parked.insert(old, (std::mem::take(&mut self.counters), std::mem::take(&mut self.kinds)));
                    }
                    self.counters.clear();
                    self.kinds.clear();
                }
                self.list_interrupted = false;
                self.last_list_id = para.list_id;
                let l = para.indent as usize;
                self.counters.truncate(l + 1);
                self.kinds.truncate(l + 1);
                while self.counters.len() <= l {
                    self.counters.push(0);
                    self.kinds.push(ListKind::None);
                }
                if self.kinds[l] != para.list {
                    self.counters[l] = 0;
                    self.kinds[l] = para.list;
                }
                self.counters[l] += 1;
                match (para.list_preset(), list_def(doc, para)) {
                    // An empty paragraph that only ends a section has no number (Euro-Office
                    // `CDocumentNumberingInfoEngine.CheckParagraph`; LibreOffice does the same)
                    _ if para.sect.is_some() && !paragraph_prints(para) => None,
                    (Some((preset, lv)), _) => preset.mark(&self.counters, lv),
                    (_, Some((id, def))) => docx_mark(&mut self.list_counts, para, id, def),
                    _ => para.marker_at(&self.counters),
                }
            }
        }
    }
}

/// A paragraph and what its lines are laid out with
#[derive(Clone, Copy)]
pub(super) struct ParaLook<'a> {
    pub(super) para: &'a Paragraph,
    pub(super) frame: &'a Frame,
    pub(super) base: f32,
    pub(super) pfont: Option<&'a str>,
    pub(super) pitch: f32,
}

/// The dropped capital of a paragraph
pub(super) struct DropCap {
    /// The bytes of its letters
    pub(super) len: usize,
    /// How far the text beside it moves to the right (mm)
    pub(super) shift: f32,
    /// The lines it covers, 0 when the file does not say
    pub(super) rows: usize,
    pub(super) line: Line,
    /// The paragraph without its letters
    pub(super) rest: Paragraph,
}

/// The dropped capital of a paragraph that has one. `cap_override`: the lines it covers when the
/// paragraph has fewer of them. `at`: its left edge and the y of the first line
pub(super) fn drop_cap(m: &Metrics, look: &ParaLook, cap_override: Option<u8>, at: [f32; 2], para_byte0: usize) -> Option<DropCap> {
    let ParaLook { para, frame, base, pfont, pitch } = *look;
    let [indent_mm, y] = at;
    let first = para.runs.first();
    let odf = para.dropcap_odf.clone().map(|d| DropCapOdf { lines: cap_override.unwrap_or(d.lines), ..d });
    let take = odf.as_ref().map_or(1, |d| d.length.max(1) as usize);
    let letters: Vec<char> = first.map(|r| r.text.chars().take(take).collect()).unwrap_or_default();
    if letters.is_empty() {
        return None;
    }
    let size0 = first.and_then(|r| r.size_pt).unwrap_or(base);
    let lh = lh_of(para, frame, base, pfont, pitch);
    let (cap_pt, rows, gap) = match &odf {
        Some(d) => {
            let n = d.lines.max(1) as f32;
            // One line: the capital is the size of the text, set apart
            // by the distance (what LibreOffice does with a paragraph of
            // one line)
            let cap = if n <= 1.0 { size0 } else { ((n - 1.0) * lh / PT_TO_MM + 0.88 * size0) / 0.66 };
            (cap, n as usize, d.distance_mm)
        }
        None => (size0 * 2.8, 0, 1.0),
    };
    // The capital is set in its character style when it names one: the
    // format it states goes over the run's own
    let mut cap_fmt = first.map(|r| r.fmt.clone()).unwrap_or_default();
    let mut cap_font = first.and_then(|r| r.font.clone());
    if let Some(st) = odf.as_ref().and_then(|d| d.style.as_ref()) {
        let sf = &st.fmt;
        cap_fmt.bold |= sf.bold;
        cap_fmt.italic |= sf.italic;
        cap_fmt.underline |= sf.underline;
        cap_fmt.strike |= sf.strike;
        if sf.color.is_some() {
            cap_fmt.color = sf.color.clone();
        }
        if st.font.is_some() {
            cap_font = st.font.clone();
        }
    }
    let mut cells = Vec::new();
    let mut x = indent_mm;
    for &ch in &letters {
        let w = m.advance_mm(ch, cap_pt);
        cells.push(Cell { kern_mm: 0.0,
            ch,
            x_mm: x,
            w_mm: w,
            size_pt: cap_pt,
            fmt: cap_fmt.clone(),
            font: cap_font.clone(),
            off: letters.iter().take(cells.len()).map(|c| c.len_utf8()).sum::<usize>(),
        });
        x += w;
    }
    let cap_len: usize = letters.iter().map(|c| c.len_utf8()).sum();
                            // The baseline of the last line it covers (the second line when the
    // number is not stated)
    let down = if rows > 0 { rows - 1 } else { 1 };
    let line = Line {
        cells: cells.into(),
        y_mm: y + lh * down as f32,
        from_body: true,
        x0_mm: indent_mm,
        para0: para_byte0,
        keep_next: para.keep_next == Some(true), keep_lines: para.keep_lines == Some(true), widow: para.widow_control != Some(false),
        byte0: para_byte0,
        cell: None,
        // On the baseline of the text beside it
        dip_mm: if odf.is_some() { dip_of(para, frame, base, pfont, size0, pitch) } else { 0.0 },
        foot_mm: None, before_mm: 0.0,
        head: 0,
    };
    let mut rest = para.clone();
    if let Some(r0) = rest.runs.first_mut() {
        r0.text = r0.text[cap_len.min(r0.text.len())..].to_string();
    }
    // The offsets of the pictures refer to the whole text, so they
    // move back by the dropped capital; one right after it
    // becomes the head picture of the first line
    for im in rest.images.iter_mut().chain(rest.images_new.iter_mut()) {
        if im.off != 0 && im.off != usize::MAX {
            im.off = im.off.saturating_sub(cap_len);
        }
    }
    Some(DropCap { len: cap_len, shift: x - indent_mm + gap, rows, line, rest })
}

/// ルビ。同じ読みの連なりの上に、半分の大きさの行を置く。
/// 基底より狭ければ中付き(字間を等配)、広ければ中央から
/// はみ出す(v1 — 基底を広げる詰めはまだしない)
pub(super) fn ruby_lines(sheet: &mut Sheet, m: &Metrics, cells: &[Cell], at: [f32; 2], para_byte0: usize) {
    let [x, y] = at;
    let mut i = 0usize;
    while i < cells.len() {
        let Some(rt) = cells[i].fmt.ruby.clone() else {
            i += 1;
            continue;
        };
        let mut j = i + 1;
        while j < cells.len()
            && cells[j].fmt.ruby.as_deref() == Some(rt.as_str())
        {
            j += 1;
        }
        let x0 = cells[i].x_mm;
        let x1 = cells[j - 1].x_mm + cells[j - 1].w_mm;
        let pt = cells[i].size_pt / 2.0;
        let rw: f32 =
            rt.chars().map(|c| m.advance_mm(c, pt)).sum();
        let n = rt.chars().count();
        let gap = if n >= 1 && rw < (x1 - x0) {
            ((x1 - x0) - rw) / (n as f32 + 1.0)
        } else {
            0.0
        };
        let mut rx = if gap > 0.0 {
            x0 + gap
        } else {
            (x0 + x1 - rw) / 2.0
        };
        let mut rcells = Vec::new();
        for ch in rt.chars() {
            let w = m.advance_mm(ch, pt);
            rcells.push(Cell { kern_mm: 0.0,
                ch,
                x_mm: rx,
                w_mm: w,
                size_pt: pt,
                off: cells[i].off,
                fmt: CharFormat::default(),
                font: cells[i].font.clone(),
            });
            rx += w + gap;
        }
        sheet.lines.push(Line {
            cells: rcells.into(),
            // 行送りの空き(黄金比の余白)の中、基底の頭の上
            y_mm: y,
            from_body: false,
            x0_mm: x,
            para0: usize::MAX,
            keep_next: false, keep_lines: false,
            widow: false,
            byte0: para_byte0 + cells[i].off,
            cell: None,
            dip_mm: 0.0,
            foot_mm: None, before_mm: 0.0,
            head: 0,
        });
        i = j;
    }
}

/// **The change bar** of tracked changes ([`crate::revision`]): a
/// vertical line in the left margin along the lines that hold a
/// change, as Word draws it. The paper and the screen draw the
/// rule as they draw any other, so they agree
pub(super) fn change_bars(sheet: &mut Sheet, para: &Paragraph, first_line_no: usize, lh: f32) {
    let head = !para.rev.mark.is_empty()
        || para.rev.ppr_change.is_some()
        || !para.rev.num.is_empty();
    let mut run: Option<(f32, f32)> = None;
    let lines = &sheet.lines[first_line_no.min(sheet.lines.len())..];
    let mut bars: Vec<(f32, f32)> = Vec::new();
    for (k, ln) in lines.iter().enumerate() {
        let changed = (k == 0 && head)
            || ln.cells.iter().any(|c| c.fmt.rev.is_some() || c.fmt.rpr_change.is_some());
        let (top, bottom) = (ln.y_mm - lh * 0.8, ln.y_mm + lh * 0.2);
        match (&mut run, changed) {
            (Some(r), true) => r.1 = bottom,
            (None, true) => run = Some((top, bottom)),
            (Some(_), false) => bars.extend(run.take()),
            (None, false) => {}
        }
    }
    bars.extend(run.take());
    for (top, bottom) in bars {
        sheet.rules.push(Rule { at: [-REV_BAR_MM, top, -REV_BAR_MM, bottom], pt: 1.0, rgb: None, dash: 0 });
    }
}

/// Where a paragraph with borders or a shading stands
pub(super) struct ParaBox {
    pub(super) indent_mm: f32,
    pub(super) measure: f32,
    pub(super) shade_top: f32,
    /// Where the space between it and the paragraph before it begins
    pub(super) gap_top: f32,
    /// The space above it (mm)
    pub(super) space_above_mm: f32,
    /// Whether the paragraph before it, and the one after it, are in the same box
    pub(super) box_prev: bool,
    pub(super) box_next: bool,
}

/// Draws the borders of a paragraph; `y` is under its last line, and what comes back is under them
pub(super) fn para_rules(sheet: &mut Sheet, look: &ParaLook, at: &ParaBox, mut y: f32) -> f32 {
    let ParaLook { para, frame, base, pfont, pitch } = *look;
    let ParaBox { indent_mm, measure, shade_top, gap_top, box_prev, box_next, .. } = *at;
    // The box stands outside the text as Euro-Office draws it
    // (`Paragraph.js`, the side lines and `drawHorizontalBorder`): the left line
    // is 0.5 mm, its `w:space` and its own width left of the text, the right
    // line the same to the right, whatever the space is, 0 as well. The top
    // and bottom rules run between the outer edges of these two lines
    let hang = (para.first_line_twips.min(0) as f32) * 25.4 / 1440.0;
    let (tx0, tx1) = (indent_mm + hang, indent_mm + measure);
    let pen_w = |side: usize| para.border.width_of(side);
    let pen_sp = |side: usize| para.border.space_of(side);
    let out_l = if para.border.left { (0.5 + (pen_w(1) + pen_sp(1)) * PT_TO_MM, 0.5 + (pen_sp(1) + pen_w(1) / 2.0) * PT_TO_MM) } else { (0.0, 0.0) };
    let out_r = if para.border.right { (0.5 + (pen_w(3) + pen_sp(3)) * PT_TO_MM, 0.5 + (pen_sp(3) + pen_w(3) / 2.0) * PT_TO_MM) } else { (0.0, 0.0) };
    let (x0, x1) = (tx0 - out_l.0, tx1 + out_r.0);
    let (vx0, vx1) = (tx0 - out_l.1, tx1 + out_r.1);
    // **The rules make the paragraph taller** (2026-09-01): the top rule's
    // width and `w:space` were added above the first line when it was laid
    // (see `shade_top`), the bottom ones are added here.
    //
    // **The bottom rule stands under the last line's box.** `y` is the top
    // of the line that would follow, and a line's `y_mm` is its box top plus
    // [`BASE_UP_MM`], so the box ends at `y - BASE_UP_MM`. The rule's centre is
    // `w:space` and half its width below that, whatever the size of the
    // text. (Before, the descent was taken in proportion to the line height,
    // which drew the rule through the lower half of the glyphs of a 26pt
    // title.)
    let below = y - BASE_UP_MM + (pen_sp(2) + pen_w(2) / 2.0) * PT_TO_MM;
    // A paragraph that goes on in the same box without a `between` rule takes
    // no room for a bottom rule
    if !box_next || para.border.between {
        y += para.border.bottom_pt() * PT_TO_MM;
    }
    // The top rule's centre is half its width below the top of the first
    // line's box
    let above = if para.border.top && !box_prev {
        shade_top - BASE_UP_MM + pen_w(0) * PT_TO_MM / 2.0
    } else {
        // The rule between two paragraphs, drawn above the second one
        // inside the space the first one left below itself (measured
        // against LibreOffice, see below)
        shade_top - lh_of(para, frame, base, pfont, pitch) * 0.8
    };
    // **`w:between` is the line between paragraphs of one box.**
    //
    // LibreOffice's reader treats it so (`DomainMapper.cxx`,
    // `LN_CT_PBdr_between` and `DomainMapper_Impl::
    // handlePreviousParagraphBorderInBetween`): the line is drawn
    // **above the second paragraph** and the first one's bottom line
    // is not drawn. (Measured on the Cabinet Office's questionnaire,
    // 2026-09-03: the answer fields.)
    //
    // The left and right lines run through the space between the paragraphs of
    // the box: this paragraph's lines start where the space after the one before
    // ended and end after its own space after when another paragraph follows
    let v_top = if box_prev { gap_top - BASE_UP_MM } else { above };
    let v_bottom = if box_next { y + space_after_mm(para, base) - BASE_UP_MM } else { below };
    // Each side is drawn with the width and the colour of its own
    // pen when the file stated one (`w:sz` and `w:color` of
    // `w:top`, ..., ECMA-376 17.3.1.24); without one, as before
    let draw = |sheet: &mut Sheet, side: usize, at: [f32; 4]| match para.border.pens[side] {
        Some(p) if !p.is_none() => {
            let n = p.lines();
            let pt = p.line_pt() * (2 * n as usize - 1) as f32;
            sheet.rules.extend(Rule { at, pt, rgb: p.rgb(), dash: p.dash() }.expand(n));
        }
        _ => sheet.rules.push(Rule::new(at)),
    };
    if box_prev {
        if para.border.between {
            draw(sheet, 4, [x0, above, x1, above]);
        }
    } else if para.border.top {
        draw(sheet, 0, [x0, above, x1, above]);
    }
    if para.border.bottom && !box_next {
        draw(sheet, 2, [x0, below, x1, below]);
    }
    if para.border.left {
        draw(sheet, 1, [vx0, v_top, vx0, v_bottom]);
    }
    if para.border.right {
        draw(sheet, 3, [vx1, v_top, vx1, v_bottom]);
    }
    y
}

/// **段落の背景色**(2026-08-27)。模型に在り、画面は塗って
/// いたのに、組む所で落としていたので紙と PDF に出ていません
/// でした。註記の帯も見出しの背景も印刷で消えます
///
/// `joined`: whether the shading goes on in the paragraph before and in the one after
pub(super) fn para_shade(sheet: &mut Sheet, look: &ParaLook, at: &ParaBox, y: f32, joined: (bool, bool), ruled: bool) {
    let ParaLook { para, frame, base, pfont, pitch } = *look;
    let ParaBox { indent_mm, measure, shade_top, space_above_mm, .. } = *at;
    if let Some(c) = para.shade.as_deref() {
        let mut h = (y - shade_top).max(lh_of(para, frame, base, pfont, pitch));
        // Paragraphs that are one box and all have a shading are filled through the
        // space between them: this one down to the next (Euro-Office,
        // `Paragraph.js` shading: the space after is filled when the next paragraph
        // is in the group and has a shading too)
        if joined.1 {
            h += space_after_mm(para, base);
        }
        // A box with a left or right line is filled out to the lines
        let (fl, fr) = if para.border.present() && ruled {
            let side = |on: bool, i: usize| if on { 0.5 + (para.border.width_of(i) + para.border.space_of(i)) * PT_TO_MM } else { 0.0 };
            (side(para.border.left, 1), side(para.border.right, 3))
        } else {
            (0.0, 0.0)
        };
        let up = if joined.0 { space_above_mm } else { 0.0 };
        h += up;
        sheet.fills.push((
            [indent_mm - fl, shade_top - up - lh_of(para, frame, base, pfont, pitch) * 0.8, measure + fl + fr, h],
            c.to_string(),
        ));
    }
}

/// The section ends with this block (`at`, and whether the next one is continuous): the next page or
/// column and its setup
pub(super) fn section_end(sheet: &mut Sheet, doc: &Document, at: (usize, bool), geo: (PageSetup, PageSetup), mut y: f32, floating_band: &mut Option<(f32, f32)>) -> f32 {
    let (bi, continuous) = at;
    let (here, next) = geo;
    // **紙の大きさが同じなら、continuous は頁を割らない。**
    // 段組みを変えるためだけの節がそれで、割ると見た目が変わる。
    // 大きさが違えば割るしかない — 1枚の紙は1つの大きさしか
    // 取れないので、continuous でも従えない
    let same = (here.w_mm - next.w_mm).abs() < 0.01
        && (here.h_mm - next.h_mm).abs() < 0.01;
    // The section after this one numbers its pages from here, also
    // when it goes on in the same page: the number it states is
    // carried by the first page that starts in it (17.6.12)
    let hf_next = section_hf_at(doc, bi + 1);
    let num = NumSect {
        at: y,
        start: match &hf_next {
            Some(h) => h.page_start,
            // The last section: the body's own `w:sectPr`
            None => doc.page_start,
        },
        fmt: next.page_fmt,
        new_page: !(continuous && same),
        page: next,
    };
    if !(continuous && same) {
        if let Some((_, below)) = floating_band.take() {
            y = y.max(below);
        }
        drop_break_over_empty(sheet, y);
        sheet.breaks.push(y);
        sheet.sect_pages.push((y, next));
        sheet.sect_hfs.push(section_hf_at(doc, bi + 1));
        sheet.sect_hf_keys.push(section_hf_key_at(doc, bi + 1));
        sheet.num_sects.push(NumSect { at: y, ..num });
    } else {
        sheet.num_sects.push(num);
    }
    y
}

/// The columns of different widths while a document is laid out
#[derive(Default)]
pub(super) struct Uneven {
    /// Columns of different widths: the column the lines laid so far end in and the height of its
    /// first line, counted the way `fold_columns_at` cuts them (see `column_floats`); the lines of
    /// `done` on are not counted yet, and the key tells that a page or section began
    pub(super) state: Option<(usize, f32, f32)>,
    pub(super) done: usize,
    pub(super) key: (usize, usize),
    pub(super) breaks: Vec<usize>,
    /// The lines (by number) that start a column earlier than its height asks, to leave no single
    /// line of their paragraph behind (`w:widowControl`)
    pub(super) cuts: Vec<usize>,
}

impl Uneven {
    /// The column a block begins in: its number, the y it is counted from, its height, and the height
    /// of the ones after it. `at`: the top of the first page, the y of the block and the size of the text
    pub(super) fn column(&mut self, sheet: &Sheet, doc: &Document, block: &Block, pg: &PageSetup, at: (f32, f32, f32), para_byte0: usize) -> (usize, f32, f32, f32) {
        let (y0_mm, y, base) = at;
        let span = (pg.h_mm - pg.bottom_mm - y0_mm).max(10.0);
        let n = pg.cols();
        if let Block::Para(pp) = block {
            if pp.column_break_before {
                self.breaks.push(para_byte0);
            }
        }
        if self.key != (sheet.breaks.len(), sheet.num_sects.len()) {
            self.key = (sheet.breaks.len(), sheet.num_sects.len());
            self.state = None;
            self.done = sheet.lines.len();
        }
        // The height of the columns of the page the section begins in: a continuous section
        // that begins below the text of another one has less of it (`fold_sections`)
        let top_base = sheet.breaks.last().copied().unwrap_or(y0_mm);
        let first_cap = |y: f32| span - (y - top_base).rem_euclid(span);
        let foot = |l: &Line| if l.cells.is_empty() { 0.0 } else { foot_mm(sheet, l) };
        for i in self.done..sheet.lines.len() {
            let l = &sheet.lines[i];
            let forced = l.from_body && self.breaks.contains(&l.para0) && (i == 0 || sheet.lines[i - 1].para0 != l.para0) || self.cuts.contains(&i);
            self.state = Some(match self.state {
                None => (0, l.y_mm, first_cap(l.y_mm)),
                Some((c, y0, cap)) if (forced && l.y_mm > y0 + 0.01) || l.y_mm - y0 > cap - foot(l) => if c + 1 >= n { (0, l.y_mm, span) } else { (c + 1, l.y_mm, cap) },
                st => st.unwrap(),
            });
        }
        self.done = sheet.lines.len();
        // the column the paragraph's first line is in
        let forced = self.breaks.last() == Some(&para_byte0);
        let my_foot = match block {
            Block::Para(p) if p.runs.iter().any(|r| !r.text.is_empty()) => {
                let base = doc.style_pt(p.style_id.as_deref()).unwrap_or(base);
                0.28 * PT_TO_MM * p.runs.iter().map(|r| r.size_pt.unwrap_or(base)).fold(0.0, f32::max)
            }
            _ => 0.0,
        };
        let (k, y0, cap) = match self.state {
            None => (0, y, first_cap(y)),
            Some((c, y0, cap)) if (forced && y > y0 + 0.01) || y - y0 > cap - my_foot => if c + 1 >= n { (0, y, span) } else { (c + 1, y, cap) },
            Some(st) => st,
        };
        (k, y0, cap, span)
    }
}
