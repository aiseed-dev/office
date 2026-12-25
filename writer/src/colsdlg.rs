//! The columns of the section at the caret: the items of the Columns list (one, two, three, left,
//! right) and the Custom Columns window, as Euro-Office has them (Toolbar.js `onColumnsSelect`,
//! CustomColumnsDialog.js). The layout, the file and the line between columns are in
//! `typeset::PageSetup` (ECMA-376 17.6.4 `w:cols`, 17.6.3 `w:col`).

use crate::dialogs::{Dlg, DlgKind};
use crate::*;

const CW: [&str; 8] = ["d-cw0", "d-cw1", "d-cw2", "d-cw3", "d-cw4", "d-cw5", "d-cw6", "d-cw7"];
const CG: [&str; 8] = ["d-cg0", "d-cg1", "d-cg2", "d-cg3", "d-cg4", "d-cg5", "d-cg6", "d-cg7"];
/// Euro-Office's space between columns (1.25 cm)
const GAP_MM: f32 = 12.5;

pub(crate) fn field_order(n: usize) -> Vec<&'static str> {
    let mut v = vec!["d-cn"];
    for k in 0..n.clamp(1, 8) {
        v.push(CW[k]);
        if k + 1 < n {
            v.push(CG[k]);
        }
    }
    v
}

/// The setup with `n` equal columns (Euro-Office: one, two or three columns, 1.25 cm apart)
fn equal(pg: &mut typeset::PageSetup, n: u8) {
    pg.columns = n;
    pg.col_spec.widths_mm = [0.0; 8];
    pg.col_spec.gaps_mm = [0.0; 8];
    // The space the file gave stays; without one, Euro-Office's
    if pg.col_spec.gap_mm <= 0.0 {
        pg.col_spec.gap_mm = GAP_MM;
    }
}

/// Two columns of different width as Euro-Office's Left and Right: the narrow one is a third of
/// the text width less the space
fn two_unequal(pg: &mut typeset::PageSetup, narrow_first: bool) {
    let total = pg.measure_mm();
    let narrow = (total - GAP_MM) / 3.0;
    let wide = total - GAP_MM - narrow;
    pg.columns = 2;
    pg.col_spec.widths_mm = [0.0; 8];
    pg.col_spec.gaps_mm = [0.0; 8];
    pg.col_spec.widths_mm[..2].copy_from_slice(&if narrow_first { [narrow, wide] } else { [wide, narrow] });
    pg.col_spec.gaps_mm[0] = GAP_MM;
}

impl Writer {
    /// A choice of the Columns list: 1, 2, 3, "left", "right" or "advanced"
    pub(crate) fn columns_choose(&mut self, key: &str) {
        match key {
            "advanced" => self.dlg_open_columns(),
            "left" => self.set_columns(|pg| two_unequal(pg, true)),
            "right" => self.set_columns(|pg| two_unequal(pg, false)),
            _ => {
                let n: u8 = key.parse().unwrap_or(1);
                self.set_columns(move |pg| equal(pg, n.clamp(1, 3)));
            }
        }
    }

    /// The item of the Columns list that says what the section at the caret has
    pub(crate) fn columns_checked(&self) -> Option<&'static str> {
        let pg = self.page_at_caret();
        let n = pg.cols();
        if pg.uneven_columns() {
            let [a, b] = [pg.col_spec.widths_mm[0], pg.col_spec.widths_mm[1]];
            let gap = pg.col_spec.gaps_mm[0];
            let (narrow, wide) = ((pg.measure_mm() - GAP_MM) / 3.0, pg.measure_mm() - GAP_MM - (pg.measure_mm() - GAP_MM) / 3.0);
            let is = |x: f32, y: f32| (x - y).abs() < 0.2;
            if n == 2 && is(gap, GAP_MM) && is(a, narrow) && is(b, wide) {
                return Some("left");
            }
            if n == 2 && is(gap, GAP_MM) && is(a, wide) && is(b, narrow) {
                return Some("right");
            }
            return None;
        }
        match n {
            1 => Some("1"),
            2 => Some("2"),
            3 => Some("3"),
            _ => None,
        }
    }

    /// "Custom columns": the number, the width and the space of each column, the line between
    pub(crate) fn dlg_open_columns(&mut self) {
        let pg = self.page_at_caret();
        let mut d = Dlg::new(DlgKind::Columns);
        let n = pg.cols();
        d.n.insert("d-cn", n as f32);
        d.n.insert("d-ceq", (!pg.uneven_columns()) as u8 as f32);
        d.n.insert("d-csep", pg.col_spec.sep as u8 as f32);
        d.n.insert("d-ctotal", pg.measure_mm() / 10.0);
        for k in 0..8 {
            d.n.insert(CW[k], pg.column_measure_at(k.min(n - 1)) / 10.0);
            d.n.insert(CG[k], if k + 1 < n { pg.column_gap_after(k) / 10.0 } else { 0.0 });
        }
        self.dlg_show(d);
    }

    /// The window keeps the widths and the spaces together after one of them (or the number, or
    /// the equal widths) was changed
    pub(crate) fn cols_dlg_edit(&mut self, id: &str) {
        if !matches!(self.dlg.as_ref().map(|d| d.kind), Some(DlgKind::Columns)) {
            return;
        }
        let total = self.dn("d-ctotal");
        let n = (self.dn("d-cn") as usize).clamp(1, 8);
        let eq = self.dn("d-ceq") > 0.5;
        let min = 1.0f32.min(total / n as f32);
        let get = |this: &Self, ids: &[&'static str; 8]| -> Vec<f32> { (0..n).map(|k| this.dn(ids[k])).collect() };
        let (mut w, mut g) = (get(self, &CW), get(self, &CG));
        // Equal columns: the same space `gap` after all but the last
        let even = |gap: f32, w: &mut Vec<f32>, g: &mut Vec<f32>| {
            let gap = gap.clamp(0.0, ((total - n as f32 * min) / (n.max(2) - 1) as f32).max(0.0));
            let each = if n > 1 { (total - gap * (n - 1) as f32) / n as f32 } else { total };
            for k in 0..n {
                w[k] = each;
                g[k] = if k + 1 < n { gap } else { 0.0 };
            }
        };
        let gap0 = if n > 1 && g[0] > 0.0 { g[0] } else { GAP_MM / 10.0 };
        match id {
            "d-cn" => even(gap0, &mut w, &mut g),
            "d-ceq" if eq => even(gap0, &mut w, &mut g),
            "d-ceq" | "d-csep" => return,
            _ => {
                let Some(i) = CW.iter().position(|c| *c == id).or_else(|| CG.iter().position(|c| *c == id)) else { return };
                let is_width = CW.contains(&id);
                if i >= n {
                    return;
                }
                if eq {
                    if is_width {
                        let each = w[i].clamp(min, total / n as f32);
                        let gap = if n > 1 { (total - each * n as f32) / (n - 1) as f32 } else { 0.0 };
                        even(gap, &mut w, &mut g);
                    } else {
                        even(g[i], &mut w, &mut g);
                    }
                } else if n > 1 {
                    // The last column takes what the others leave; when the edited one is
                    // the last, the one before it gives way
                    let gaps: f32 = g[..n - 1].iter().sum();
                    if i + 1 == n {
                        let room = total - gaps - w[..n - 2].iter().sum::<f32>();
                        w[n - 1] = w[n - 1].clamp(min, (room - min).max(min));
                        w[n - 2] = room - w[n - 1];
                    } else {
                        let others: f32 = (0..n - 1).filter(|k| *k != i).map(|k| w[k]).sum();
                        w[i] = w[i].clamp(min, (total - gaps - others - min).max(min));
                        w[n - 1] = (total - gaps - others - w[i]).max(min);
                    }
                }
            }
        }
        for k in 0..n {
            self.dset(CW[k], w[k]);
            self.dset(CG[k], g[k]);
        }
    }

    /// OK of the window: the section at the caret gets the columns
    pub(crate) fn cols_dlg_apply(&mut self, d: &Dlg) {
        let n = (d.n["d-cn"] as usize).clamp(1, 8);
        let eq = d.n["d-ceq"] > 0.5 || n == 1;
        let sep = d.n["d-csep"] > 0.5;
        let mm = |id: &str| (d.n[id] * 10.0 * 100.0).round() / 100.0;
        let widths: Vec<f32> = (0..n).map(|k| mm(CW[k])).collect();
        let gaps: Vec<f32> = (0..n).map(|k| mm(CG[k])).collect();
        self.set_columns(move |pg| {
            pg.columns = n as u8;
            pg.col_spec.sep = sep;
            pg.col_spec.widths_mm = [0.0; 8];
            pg.col_spec.gaps_mm = [0.0; 8];
            if eq {
                pg.col_spec.gap_mm = if n > 1 { gaps[0] } else { pg.col_spec.gap_mm };
            } else {
                pg.col_spec.gap_mm = gaps[0];
                for k in 0..n {
                    pg.col_spec.widths_mm[k] = widths[k];
                    pg.col_spec.gaps_mm[k] = if k + 1 < n { gaps[k] } else { 0.0 };
                }
            }
        });
    }

    pub(crate) fn dlg_columns_window(&self, cx: &mut Context<Self>, look: &crate::rpanel::Look) -> gpui::Div {
        let us = look.us;
        let n = (self.dn("d-cn") as usize).clamp(1, 8);
        let eq = self.dn("d-ceq") > 0.5;
        let mut b = div().flex().flex_col().gap(px(us * 8.0));
        b = b.child(div().flex().flex_row().items_center().justify_between()
            .child(div().w(px(us * 110.0)).child(look.dlabel(ui::t!("dlg_col_count"))))
            .child(self.rp_spin(cx, look, "d-cn", Some(64.0))));
        let mut head = div().flex().flex_row().gap(px(us * 8.0)).child(div().w(px(us * 24.0)));
        head = head.child(div().flex_1().child(look.dlabel(ui::t!("cols_width")))).child(div().flex_1().child(look.dlabel(ui::t!("col_spacing"))));
        b = b.child(head);
        for k in 0..n {
            let mut row = div().flex().flex_row().items_center().gap(px(us * 8.0))
                .child(div().w(px(us * 24.0)).child(look.dlabel(&(k + 1).to_string())))
                .child(div().flex_1().child(self.rp_spin(cx, look, CW[k], None)));
            row = row.child(if k + 1 < n { div().flex_1().child(self.rp_spin(cx, look, CG[k], None)) } else { div().flex_1() });
            b = b.child(row);
        }
        let _ = eq;
        b = b.child(self.rp_check(cx, look, "d-ceq", ui::t!("col_equal")));
        b = b.child(self.rp_check(cx, look, "d-csep", ui::t!("col_sep")));
        self.dlg_window_pub(cx, look, ui::t!("col_dlg_title"), 300.0, 210.0 + 30.0 * n as f32, b)
    }
}

impl Writer {
    /// The section a paragraph-ending block `end` closes (`None`: the last section of the
    /// document): the text of its `w:sectPr` and its page setup with the columns it says
    fn section_raw_page(&self, end: Option<usize>) -> (String, typeset::PageSetup) {
        let (raw, mut pg) = match end.and_then(|k| match &self.doc.blocks[k] {
            typeset::Block::Para(p) => p.sect.as_ref(),
            _ => None,
        }) {
            Some(sb) => (sb.raw.clone(), sb.page),
            None => (self.doc.sect_raw.clone().unwrap_or_default(), self.pg),
        };
        Self::columns_from_raw(&mut pg, Some(&raw));
        (raw, pg)
    }

    /// `f` on the setup of the section that ends at `end` (`None`: the last section)
    fn change_section(&mut self, end: Option<usize>, f: &impl Fn(&mut typeset::PageSetup)) {
        let (raw, mut pg) = self.section_raw_page(end);
        f(&mut pg);
        let raw = Self::sect_raw_with(Some(&raw), &pg);
        match end {
            Some(k) => {
                if let typeset::Block::Para(p) = &mut self.doc.blocks[k] {
                    if let Some(sb) = p.sect.as_mut() {
                        sb.page = pg;
                        sb.raw = raw;
                    }
                }
            }
            None => {
                self.pg = pg;
                self.doc.page = Some(pg);
                self.doc.sect_raw = Some(raw);
            }
        }
    }

    /// The section that ends at `end` starts on the same page as the one before it
    /// (`w:type` `continuous`, ECMA-376 17.6.22)
    fn start_continuous(&mut self, end: Option<usize>) {
        match end {
            Some(k) => {
                if let typeset::Block::Para(p) = &mut self.doc.blocks[k] {
                    if let Some(sb) = p.sect.as_mut() {
                        sb.raw = crate::sectraw::with_start_type(&sb.raw, Some("continuous"));
                    }
                }
            }
            None => {
                if let Some(r) = self.doc.sect_raw.as_deref() {
                    self.doc.sect_raw = Some(crate::sectraw::with_start_type(r, Some("continuous")));
                }
            }
        }
    }

    /// A change of the columns. With a selection it is done as Euro-Office does
    /// (Document.js `SetColumnProps`): the paragraphs that are selected, also the ones that are
    /// selected in part, become sections of their own. An empty paragraph with the section
    /// break goes before them when no break stands there, the last selected paragraph gets
    /// the break when it has none, and the parts around start on the same page
    /// (`w:type` `continuous`, ECMA-376 17.6.22). Without a selection the section at the caret
    /// changes.
    pub(crate) fn set_columns(&mut self, f: impl Fn(&mut typeset::PageSetup)) {
        if self.target != Target::Body || self.shape_text.is_some() || !self.ed.has_selection() {
            self.set_page(f);
            return;
        }
        let sel = self.ed.selection();
        let at = |this: &Self, off: usize| -> usize {
            let (mut pi, mut at) = (0usize, 0usize);
            for (i, p) in this.doc.paragraphs().enumerate() {
                if at <= off {
                    pi = i;
                }
                at += p.runs.iter().map(|r| r.text.len()).sum::<usize>() + 1;
            }
            pi
        };
        self.doc.set_body_text_at(self.ed.text(), self.ed.last_splice());
        let (a, b) = (at(self, sel.start), at(self, sel.end));
        let (Some(ia), Some(ib)) = (self.para_block_index(a), self.para_block_index(b)) else {
            self.set_page(f);
            return;
        };
        let (ea, eb) = (self.section_end_block(a), self.section_end_block(b));
        let (_, now) = self.section_raw_page(ea);
        let mut want = now;
        f(&mut want);
        if ea == eb && want.columns == now.columns && want.col_spec == now.col_spec {
            return;
        }
        self.checkpoint(false); // columns
        // The sections as they are before anything changes: the parts around the selection are
        // copies of them
        let (start_copy, end_copy) = (self.section_raw_page(ea), self.section_raw_page(eb));
        let mut shift = 0usize;
        // The end: the last selected paragraph ends a section of its own, unless it is the last
        // block of the document or ends one already
        let end_has_break = matches!(&self.doc.blocks[ib], typeset::Block::Para(p) if p.sect.is_some());
        let mut ib = ib;
        let mut ea = ea;
        let mut eb = eb;
        if ib + 1 < self.doc.blocks.len() && !end_has_break {
            let (raw, page) = end_copy.clone();
            let raw = Self::sect_raw_with(Some(&raw), &page);
            let hf = self.doc.hf_key_for_break(ib);
            if let typeset::Block::Para(p) = &mut self.doc.blocks[ib] {
                p.sect = Some(typeset::SectionBreak { raw, page, continuous: true, hf });
            }
            self.start_continuous(eb);
        }
        // The start: an empty paragraph with the break of the first part, when no break
        // stands before the first selected paragraph
        let before_has_break = ia == 0 || matches!(&self.doc.blocks[ia - 1], typeset::Block::Para(p) if p.sect.is_some());
        if !before_has_break {
            let (raw, page) = start_copy.clone();
            let raw = Self::sect_raw_with(Some(&raw), &page);
            let mut first = match &self.doc.blocks[ia] {
                typeset::Block::Para(p) => typeset::Paragraph { align: p.align, line_spacing: p.line_spacing, ..Default::default() },
                _ => typeset::Paragraph::default(),
            };
            first.sect = Some(typeset::SectionBreak { raw, page, continuous: true, hf: self.doc.hf_key_for_break(ia) });
            self.doc.insert_block(ia, typeset::Block::Para(first));
            shift = 1;
            // the section that held the first selected paragraph starts on the same page now
            ea = ea.map(|k| k + 1);
            eb = eb.map(|k| k + 1);
            ib += 1;
            self.start_continuous(ea);
        }
        let _ = eb;
        // The sections from the first to the last selected paragraph get the columns
        let from = ia + shift;
        let ends: Vec<usize> = (from..=ib)
            .filter(|k| matches!(&self.doc.blocks[*k], typeset::Block::Para(p) if p.sect.is_some()))
            .collect();
        for k in ends {
            self.change_section(Some(k), &f);
        }
        // The last section of the document: when the selection ends in it and no break was put
        if ib + 1 == self.doc.blocks.len() && !matches!(&self.doc.blocks[ib], typeset::Block::Para(p) if p.sect.is_some()) {
            self.change_section(None, &f);
        }
        self.ed = Editor::new(&self.doc.body_text());
        self.ed.move_to(sel.start + shift, false);
        self.ed.move_to(sel.end + shift, true);
        self.dirty = true;
        self.relayout_keep();
    }
}
