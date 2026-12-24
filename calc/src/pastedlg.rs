//! Euro-Office's Paste Special window (SpecialPasteDialog.js): what to paste (all, formulas,
//! values, formats, comments, column widths, formulas or values with number formats, all except
//! borders), the operation with the cells that are there (none, add, subtract, multiply,
//! divide), skip blanks and transpose.
//!
//! What the window cannot do: pasting what came from outside this book as formats, comments or
//! column widths (the clipboard holds text only), and transposing formulas (they become values).

use crate::form::{header, Form, FormData};
use crate::*;
use gpui::{div, prelude::*, px, AnyElement, Context};
use ui::theme::Chrome;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum What {
    All,
    Formulas,
    Values,
    Formats,
    Comments,
    ColWidths,
    FormulasNumFmt,
    ValuesNumFmt,
    NoBorders,
    FormulasFormats,
    FormulasColWidths,
    ValuesFormats,
}

/// In Euro-Office's order: the first six are its left column, the other six its right column
pub(crate) const WHATS: [What; 12] = [
    What::All, What::Formulas, What::Values, What::Formats, What::Comments, What::ColWidths,
    What::NoBorders, What::FormulasFormats, What::FormulasColWidths, What::FormulasNumFmt,
    What::ValuesNumFmt, What::ValuesFormats,
];

impl What {
    fn label(self) -> &'static str {
        match self {
            What::All => ui::t!("all"),
            What::Formulas => ui::t!("ps_formulas"),
            What::Values => ui::t!("sd_values"),
            What::Formats => ui::t!("formats"),
            What::Comments => ui::t!("lp_comments"),
            What::ColWidths => ui::t!("ps_colwidths"),
            What::FormulasNumFmt => ui::t!("ps_formulas_numfmt"),
            What::ValuesNumFmt => ui::t!("ps_values_numfmt"),
            What::NoBorders => ui::t!("ps_no_borders"),
            What::FormulasFormats => ui::t!("ps_formulas_formats"),
            What::FormulasColWidths => ui::t!("ps_formulas_colwidths"),
            What::ValuesFormats => ui::t!("ps_values_formats"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Op {
    None,
    Add,
    Sub,
    Mul,
    Div,
}

pub(crate) const OPS: [Op; 5] = [Op::None, Op::Add, Op::Sub, Op::Mul, Op::Div];

impl Op {
    fn label(self) -> &'static str {
        match self {
            Op::None => ui::t!("none"),
            Op::Add => ui::t!("add"),
            Op::Sub => ui::t!("subtract"),
            Op::Mul => ui::t!("ps_multiply"),
            Op::Div => ui::t!("ps_divide"),
        }
    }
}

pub(crate) struct PasteDlg {
    pub(crate) what: usize,
    pub(crate) op: usize,
    pub(crate) skip_blanks: bool,
    pub(crate) transpose: bool,
}

impl PasteDlg {
    pub(crate) fn step(&mut self, down: bool) {
        self.what = if down { (self.what + 1).min(WHATS.len() - 1) } else { self.what.saturating_sub(1) };
    }
}

/// The cell that results from pasting `src` onto `dest`, or `None` when the cell stays as it is.
/// `shift` moves the relative references of a formula that comes from the copied range.
pub(crate) fn special_cell(
    dest: Option<&Cell>,
    src: Option<&Cell>,
    what: What,
    op: Op,
    skip_blanks: bool,
    shift: Option<(i64, i64)>,
) -> Option<Cell> {
    let blank = src.is_none_or(|c| c.value.is_empty() && c.formula.is_none());
    if skip_blanks && blank {
        return None;
    }
    let dest_cell = dest.cloned().unwrap_or_default();
    // What of the source goes in
    let moved = |c: &Cell| -> (Option<String>, book::Value) {
        let f = match (shift, c.formula.as_deref()) {
            (Some((r, k)), Some(f)) => Some(book::offset_refs(f, r, k)),
            (None, Some(f)) => Some(f.to_string()),
            _ => None,
        };
        (f, c.value.clone())
    };
    let empty = Cell::default();
    let s = src.unwrap_or(&empty);
    let mut out = dest_cell.clone();
    match what {
        What::All | What::NoBorders | What::FormulasFormats => {
            let (f, v) = moved(s);
            out.formula = f;
            out.value = v;
            let borders = out.fmt.borders.clone();
            out.fmt = s.fmt.clone();
            if what == What::NoBorders {
                out.fmt.borders = borders;
            }
        }
        What::Formulas | What::FormulasNumFmt | What::FormulasColWidths => {
            let (f, v) = moved(s);
            out.formula = f;
            out.value = v;
            if what == What::FormulasNumFmt {
                out.fmt.number_format = s.fmt.number_format.clone();
            }
        }
        What::Values | What::ValuesNumFmt | What::ValuesFormats => {
            out.formula = None;
            out.value = s.value.clone();
            if what == What::ValuesNumFmt {
                out.fmt.number_format = s.fmt.number_format.clone();
            }
            if what == What::ValuesFormats {
                out.fmt = s.fmt.clone();
            }
        }
        What::Formats => out.fmt = s.fmt.clone(),
        What::Comments | What::ColWidths => return None,
    }
    // The operation works on the number in the cell that is there (an empty cell counts as 0)
    if op != Op::None && !matches!(what, What::Formats | What::Comments | What::ColWidths) {
        let n = match &s.value {
            book::Value::Number(n) => *n,
            _ => return Some(dest_cell),
        };
        let sym = match op {
            Op::Add => '+',
            Op::Sub => '-',
            Op::Mul => '*',
            _ => '/',
        };
        match (&dest_cell.formula, &dest_cell.value) {
            (Some(f), _) => {
                out.formula = Some(format!("({f}){sym}{n}"));
                out.value = dest_cell.value.clone();
            }
            (None, book::Value::Number(_) | book::Value::Empty) => {
                let d = if let book::Value::Number(d) = dest_cell.value { d } else { 0.0 };
                out.formula = None;
                out.value = match op {
                    Op::Add => book::Value::Number(d + n),
                    Op::Sub => book::Value::Number(d - n),
                    Op::Mul => book::Value::Number(d * n),
                    _ if n == 0.0 => book::Value::Error("#DIV/0!".into()),
                    _ => book::Value::Number(d / n),
                };
            }
            _ => return Some(dest_cell),
        }
    }
    Some(out)
}

impl Calc {
    pub(crate) fn open_paste_special(&mut self) {
        self.close_menus();
        self.form = Some(Form {
            eds: vec![Editor::new("")],
            focus: 0,
            data: FormData::PasteSpecial(PasteDlg { what: 0, op: 0, skip_blanks: false, transpose: false }),
        });
    }

    pub(crate) fn paste_special_ok(&mut self, d: PasteDlg, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) else {
            self.status = ui::t!("nothing_paste").into();
            return;
        };
        let what = WHATS[d.what];
        let op = OPS[d.op];
        let internal = matches!(&self.clip, Some((_, t)) if *t == text) && self.clip_cells.is_some();
        let mut grid: Vec<Vec<Option<Cell>>> = if internal {
            self.clip_cells.clone().unwrap_or_default()
        } else {
            if matches!(what, What::Formats | What::Comments | What::ColWidths) {
                self.status = ui::t!("formatting_cant_come_another").into();
                return;
            }
            tsv_grid(&text)
                .into_iter()
                .map(|r| r.into_iter().map(|t| (!t.is_empty()).then(|| Cell::input(&t))).collect())
                .collect()
        };
        let src_range = self.clip_range.filter(|_| internal);
        if d.transpose {
            // Formulas come across as the values they work out to
            for row in grid.iter_mut() {
                for c in row.iter_mut().flatten() {
                    c.formula = None;
                }
            }
            grid = transpose(&grid);
        }
        if self.paste_blocked(grid.len(), grid.iter().map(|r| r.len()).max().unwrap_or(0)) {
            return;
        }
        let at = self.cursor;
        let shift = match src_range {
            Some((_, a, _)) if !d.transpose => Some((at.row as i64 - a.row as i64, at.col as i64 - a.col as i64)),
            _ => None,
        };
        self.commit();
        if self.is_large() {
            self.large_paste_special_ok(&grid, what, op, d.skip_blanks, shift, (src_range, d.transpose), at);
            return;
        }
        self.checkpoint();
        let mut n = 0usize;
        match what {
            What::Comments => {
                if let Some((si, a, _)) = src_range {
                    let src = self.book.sheets[si].comments.clone();
                    for (dr, row) in grid.iter().enumerate() {
                        for dc in 0..row.len() {
                            let (sr, sc) = if d.transpose { (dc, dr) } else { (dr, dc) };
                            let from = Pos::new(a.row + sr as u32, a.col + sc as u32);
                            let to = Pos::new(at.row + dr as u32, at.col + dc as u32);
                            if let Some(t) = src.get(&from) {
                                self.book.sheets[self.active].comments.insert(to, t.clone());
                                n += 1;
                            } else if !d.skip_blanks {
                                self.book.sheets[self.active].comments.remove(&to);
                            }
                        }
                    }
                }
            }
            What::ColWidths => self.paste_col_widths(src_range, d.transpose, at, &mut n),
            _ => {
                for (dr, row) in grid.iter().enumerate() {
                    for (dc, src) in row.iter().enumerate() {
                        let p = Pos::new(at.row + dr as u32, at.col + dc as u32);
                        let dest = self.book.sheets[self.active].get(p).cloned();
                        if let Some(c) = special_cell(dest.as_ref(), src.as_ref(), what, op, d.skip_blanks, shift) {
                            // The reading goes with the contents: pasted from the copied cell
                            // when everything is pasted, dropped when only the contents change
                            if what != What::Formats {
                                let carried = matches!(what, What::All | What::NoBorders | What::FormulasFormats)
                                    && op == Op::None
                                    && !d.transpose;
                                let ph = if carried { self.clip_ph.get(dr).and_then(|r| r.get(dc)).cloned().flatten() } else { None };
                                self.book.sheets[self.active].ph_set(p, ph);
                            }
                            self.book.sheets[self.active].set(p, c);
                            n += 1;
                        }
                    }
                }
                if what == What::FormulasColWidths {
                    let mut widths = 0;
                    self.paste_col_widths(src_range, d.transpose, at, &mut widths);
                }
            }
        }
        recalc_book(&mut self.book, self.active);
        self.dirty = true;
        self.sync_input();
        self.status = ui::tf!("values_pasted_into_cells", n).into();
    }

    /// The Paste Special window on a large table. Formats and comments belong to cells, which
    /// a large table does not have, so they are refused; the other kinds put values, all or
    /// nothing, and the widths go to the columns as on any sheet.
    #[allow(clippy::too_many_arguments)]
    fn large_paste_special_ok(
        &mut self,
        grid: &[Vec<Option<Cell>>],
        what: What,
        op: Op,
        skip_blanks: bool,
        shift: Option<(i64, i64)>,
        (src_range, transpose): (Option<(usize, Pos, Pos)>, bool),
        at: Pos,
    ) {
        if matches!(what, What::Formats | What::Comments) {
            self.large_refuse();
            return;
        }
        if what == What::ColWidths {
            self.checkpoint();
            let mut n = 0usize;
            self.paste_col_widths(src_range, transpose, at, &mut n);
            self.dirty = true;
            self.status = ui::tf!("values_pasted_into_cells", n).into();
            return;
        }
        let mut items = Vec::new();
        for (dr, row) in grid.iter().enumerate() {
            for (dc, src) in row.iter().enumerate() {
                let p = Pos::new(at.row + dr as u32, at.col + dc as u32);
                let dest = self.shown_cell(p).map(|c| c.into_owned());
                if let Some(c) = special_cell(dest.as_ref(), src.as_ref(), what, op, skip_blanks, shift) {
                    items.push((p, c));
                }
            }
        }
        match self.large_apply(items) {
            Ok(n) => {
                if what == What::FormulasColWidths {
                    let mut widths = 0;
                    self.paste_col_widths(src_range, transpose, at, &mut widths);
                }
                self.status = ui::tf!("values_pasted_into_cells", n).into();
            }
            Err(why) => self.status = why.into(),
        }
    }

    /// The widths of the columns the copied range came from go to the columns of the target
    fn paste_col_widths(&mut self, src_range: Option<(usize, Pos, Pos)>, transpose: bool, at: Pos, n: &mut usize) {
        if let (Some((si, a, b)), false) = (src_range, transpose) {
            for k in 0..=(b.col - a.col) {
                let w = self.book.sheets[si].col_mm.get(&(a.col + k)).copied();
                let sh = &mut self.book.sheets[self.active];
                match w {
                    Some(w) => {
                        sh.col_mm.insert(at.col + k, w);
                    }
                    None => {
                        sh.col_mm.remove(&(at.col + k));
                    }
                }
                sh.col_xlsx.remove(&(at.col + k));
                *n += 1;
            }
        }
    }

    pub(crate) fn paste_special_view(&self, d: &PasteDlg, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        let radio = |id: String, text: &'static str, on: bool, pick: fn(&mut PasteDlg, usize), k: usize, cx: &mut Context<Self>| {
            div().id(gpui::SharedString::from(id)).flex().flex_row().items_center().gap(px(us * 6.0)).h(px(us * 26.0)).cursor_pointer()
                .text_size(px(us * 11.0)).text_color(ch.text)
                .child(ui::controls::radio(on, true, &ch, us))
                .child(text)
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(Form { data: FormData::PasteSpecial(d), .. }) = this.form.as_mut() {
                        pick(d, k);
                    }
                    cx.notify();
                }))
        };
        // Euro-Office's grid: two columns of 143 px, 26 px to a row
        let col = |items: &[(usize, &'static str, bool)], kind: char, cx: &mut Context<Self>| {
            let mut c = div().flex().flex_col().w(px(us * 143.0));
            for (k, text, on) in items {
                let pick: fn(&mut PasteDlg, usize) = if kind == 'w' { |d, k| d.what = k } else { |d, k| d.op = k };
                c = c.child(radio(format!("ps-{kind}{k}"), text, *on, pick, *k, cx));
            }
            c
        };
        let whats: Vec<(usize, &'static str, bool)> = WHATS.iter().enumerate().map(|(k, w)| (k, w.label(), d.what == k)).collect();
        let ops: Vec<(usize, &'static str, bool)> = OPS.iter().enumerate().map(|(k, o)| (k, o.label(), d.op == k)).collect();
        let body = div().px(px(us * 15.0)).pt(px(us * 3.0)).pb(px(us * 21.0)).flex().flex_col().gap(px(us * 6.0))
            .child(header(&ch, us, ui::t!("paste")))
            .child(div().flex().flex_row().child(col(&whats[..6], 'w', cx)).child(col(&whats[6..], 'w', cx)))
            .child(div().mt(px(us * 6.0)).child(header(&ch, us, ui::t!("ps_operation"))))
            .child(div().flex().flex_row().child(col(&ops[..3], 'o', cx)).child(col(&ops[3..], 'o', cx)))
            .child(div().h(px(1.0)).w_full().bg(ch.border))
            .child(div().flex().flex_row().items_center()
                .child(div().w(px(us * 143.0)).child(ui::ribbonw::check_box("ps-transpose", ui::t!("pm_transpose"), d.transpose, false, &ch, us, cx, |this, on, _| {
                    if let Some(Form { data: FormData::PasteSpecial(d), .. }) = this.form.as_mut() {
                        d.transpose = on;
                    }
                })))
                .child(ui::ribbonw::check_box("ps-skip", ui::t!("ps_skip_blanks"), d.skip_blanks, false, &ch, us, cx, |this, on, _| {
                    if let Some(Form { data: FormData::PasteSpecial(d), .. }) = this.form.as_mut() {
                        d.skip_blanks = on;
                    }
                })));
        crate::form::dialog(&ch, us, 362.0, ui::t!("paste_special"), cx, body, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use book::Value;

    fn num(n: f64) -> Cell {
        Cell { value: Value::Number(n), ..Default::default() }
    }

    #[test]
    fn operations_work_on_the_cells_that_are_there() {
        let d = num(10.0);
        let s = num(4.0);
        let r = |op| special_cell(Some(&d), Some(&s), What::Values, op, false, None).unwrap().value;
        assert_eq!(r(Op::Add), Value::Number(14.0));
        assert_eq!(r(Op::Sub), Value::Number(6.0));
        assert_eq!(r(Op::Mul), Value::Number(40.0));
        assert_eq!(r(Op::Div), Value::Number(2.5));
        // A formula under the cell is wrapped; text stays
        let f = Cell { formula: Some("A1+1".into()), value: Value::Number(3.0), ..Default::default() };
        let w = special_cell(Some(&f), Some(&s), What::Values, Op::Add, false, None).unwrap();
        assert_eq!(w.formula.as_deref(), Some("(A1+1)+4"));
        let t = Cell { value: Value::Text("x".into()), ..Default::default() };
        assert_eq!(special_cell(Some(&t), Some(&s), What::Values, Op::Add, false, None).unwrap().value, Value::Text("x".into()));
    }

    #[test]
    fn skip_blanks_and_the_kinds_keep_what_they_should() {
        let d = num(1.0);
        assert!(special_cell(Some(&d), None, What::All, Op::None, true, None).is_none());
        // Without skipping, a blank empties the cell
        assert_eq!(special_cell(Some(&d), None, What::Values, Op::None, false, None).unwrap().value, Value::Empty);
        // Formats only: the value stays
        let mut s = num(9.0);
        s.fmt.bold = true;
        let r = special_cell(Some(&d), Some(&s), What::Formats, Op::None, false, None).unwrap();
        assert_eq!((r.value, r.fmt.bold), (Value::Number(1.0), true));
        // Values with the number format
        s.fmt.number_format = Some("0.00".into());
        let r = special_cell(Some(&d), Some(&s), What::ValuesNumFmt, Op::None, false, None).unwrap();
        assert_eq!((r.value, r.fmt.number_format.as_deref(), r.fmt.bold), (Value::Number(9.0), Some("0.00"), false));
        // A formula keeps its place relative to where it goes
        let f = Cell { formula: Some("A1".into()), value: Value::Number(1.0), ..Default::default() };
        let r = special_cell(None, Some(&f), What::Formulas, Op::None, false, Some((1, 1))).unwrap();
        assert_eq!(r.formula.as_deref(), Some("B2"));
    }
}
