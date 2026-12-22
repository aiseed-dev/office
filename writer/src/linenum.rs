//! Layout > Line Numbers as Euro-Office has it (Toolbar.js `onLineNumbersSelect`,
//! LineNumbersDialog.js): None, Continuous, Restart Each Page, Restart Each Section, Suppress for
//! Current Paragraph and the options window. The setting is the `w:lnNumType` of the section
//! (ECMA-376 17.6.8) and `w:suppressLineNumbers` of the paragraph (17.3.1.35); the numbers are
//! counted and placed by `typeset::number_lines`, so the screen, the print and the PDF have the
//! same ones.

use crate::dialogs::{Dlg, DlgKind};
use crate::*;

impl Writer {
    /// The numbering of the section the caret is in
    fn line_num_at_caret(&self) -> typeset::LineNum {
        self.page_at_caret().line_num
    }

    /// Applies `f` to the setup of the section at the caret (`which` 0), of this one and the
    /// ones after it (1) or of every section (2), in one step of Undo
    pub(crate) fn set_page_in(&mut self, which: u8, f: impl Fn(&mut typeset::PageSetup)) {
        if which == 0 {
            self.set_page(f);
            return;
        }
        self.checkpoint(false); // line numbers
        let (pi, _) = self.cursor_para();
        let here = self.section_end_block(pi);
        for k in 0..self.doc.blocks.len() {
            let after_caret = match here {
                Some(h) => k >= h,
                None => false,
            };
            if which == 1 && !after_caret {
                continue;
            }
            if let typeset::Block::Para(p) = &mut self.doc.blocks[k] {
                if let Some(sb) = p.sect.as_mut() {
                    let mut pg = sb.page;
                    Self::columns_from_raw(&mut pg, Some(&sb.raw));
                    f(&mut pg);
                    sb.page = pg;
                    sb.raw = Self::sect_raw_with(Some(&sb.raw), &pg);
                }
            }
        }
        // The last section has no break of its own: the setup of the document
        Self::columns_from_raw(&mut self.pg, self.doc.sect_raw.as_deref());
        f(&mut self.pg);
        self.doc.page = Some(self.pg);
        self.doc.sect_raw = Some(Self::sect_raw_with(self.doc.sect_raw.as_deref(), &self.pg));
        self.dirty = true;
        self.relayout_keep();
    }

    /// A choice of the Line Numbers list
    pub(crate) fn line_numbers_choose(&mut self, key: &str) {
        match key {
            "none" => self.set_page(|pg| pg.line_num = typeset::LineNum::NONE),
            "continuous" | "page" | "section" => {
                let restart = match key {
                    "continuous" => 2,
                    "section" => 1,
                    _ => 0,
                };
                // The other values of the section stay; a section without numbers counts by 1
                self.set_page(move |pg| {
                    pg.line_num.restart = restart;
                    if pg.line_num.count_by == 0 {
                        pg.line_num.count_by = 1;
                    }
                });
            }
            "suppress" => {
                let on = !self.rp_para().is_some_and(|p| p.flags.suppress_line_numbers == Some(true));
                self.para(move |p| p.flags.suppress_line_numbers = on.then_some(true));
            }
            "advanced" => self.dlg_open_line_numbers(),
            _ => {}
        }
    }

    /// The items of the list that say what the caret has
    pub(crate) fn line_numbers_checked(&self) -> Vec<String> {
        let ln = self.line_num_at_caret();
        let mut v = vec![match (ln.count_by, ln.restart) {
            (0, _) => "none",
            (_, 2) => "continuous",
            (_, 1) => "section",
            _ => "page",
        }
        .to_string()];
        if self.rp_para().is_some_and(|p| p.flags.suppress_line_numbers == Some(true)) {
            v.push("suppress".into());
        }
        v
    }

    /// "Line numbering options": what the section at the caret has
    pub(crate) fn dlg_open_line_numbers(&mut self) {
        let ln = self.line_num_at_caret();
        let mut d = Dlg::new(DlgKind::LineNumbers);
        d.n.insert("d-lnon", (ln.count_by > 0) as u8 as f32);
        d.n.insert("d-lns", (ln.start + 1) as f32);
        d.n.insert("d-lnd", ln.distance_mm / 10.0);
        d.n.insert("d-lnc", ln.count_by.max(1) as f32);
        d.n.insert("d-lnr", ln.restart as f32);
        d.n.insert("d-lna", 0.0);
        self.dlg_show(d);
    }

    /// OK of the window
    pub(crate) fn ln_dlg_apply(&mut self, d: &Dlg) {
        let on = d.n["d-lnon"] > 0.5;
        let ln = typeset::LineNum {
            count_by: if on { d.n["d-lnc"].round().max(1.0) as u16 } else { 0 },
            start: (d.n["d-lns"].round().max(1.0) as u32) - 1,
            distance_mm: (d.n["d-lnd"] * 10.0 * 100.0).round() / 100.0,
            restart: (d.n["d-lnr"] as u8).min(2),
        };
        let which = (d.n["d-lna"] as u8).min(2);
        self.set_page_in(which, move |pg| pg.line_num = if ln.count_by == 0 { typeset::LineNum::NONE } else { ln });
    }

    pub(crate) fn dlg_line_numbers_window(&self, cx: &mut Context<Self>, look: &crate::rpanel::Look) -> gpui::Div {
        let us = look.us;
        let row = |this: &Self, cx: &mut Context<Self>, label: &str, id: &'static str| {
            div().flex().flex_row().items_center().justify_between()
                .child(div().w(px(us * 110.0)).child(look.dlabel(label)))
                .child(this.rp_spin(cx, look, id, Some(110.0)))
        };
        let combo = |this: &Self, cx: &mut Context<Self>, label: &str, id: &'static str| {
            div().flex().flex_row().items_center().justify_between()
                .child(div().w(px(us * 110.0)).child(look.dlabel(label)))
                .child(div().w(px(us * 110.0)).child(this.rp_combo_box(cx, look, id, None)))
        };
        let mut b = div().flex().flex_col().gap(px(us * 8.0));
        b = b.child(self.rp_check(cx, look, "d-lnon", ui::t!("ln_add")));
        b = b.child(row(self, cx, ui::t!("ln_start"), "d-lns"));
        b = b.child(row(self, cx, ui::t!("ln_from_text"), "d-lnd"));
        b = b.child(row(self, cx, ui::t!("ln_count_by"), "d-lnc"));
        b = b.child(combo(self, cx, ui::t!("ln_numbering"), "d-lnr"));
        b = b.child(combo(self, cx, ui::t!("ln_apply_to"), "d-lna"));
        self.dlg_window_pub(cx, look, ui::t!("ln_dlg_title"), 300.0, 270.0, b)
    }
}
