//! Data > Text to Columns as Euro-Office's window (`Common.Views.OpenDialog` in the mode for
//! pasted text): the delimiters as check boxes, Other with a character of its own, the
//! Advanced window (text qualifier, decimal and thousands separators) and a preview of the cut.
//! The pieces stay text, as everywhere in this program (decision of 2026-08-25): the decimal and
//! thousands separators are kept in the window but cut nothing.

use crate::form::{header, with_caret, Form, FormData};
use crate::*;
use book::textcols::split_fields;
use gpui::{div, prelude::*, px, AnyElement, Context, SharedString};
use ui::theme::Chrome;

/// How many lines of the selection the preview shows
const PREVIEW_ROWS: usize = 6;

pub(crate) struct TextColDlg {
    pub(crate) a: Pos,
    pub(crate) b: Pos,
    pub(crate) comma: bool,
    pub(crate) tab: bool,
    pub(crate) semicolon: bool,
    pub(crate) colon: bool,
    pub(crate) space: bool,
    pub(crate) other: bool,
    /// 0 = ", 1 = ', 2 = none
    pub(crate) qualifier: u8,
    /// The Advanced window is showing
    pub(crate) adv: bool,
    /// The settings when the Advanced window opened (Cancel gives them back)
    pub(crate) saved: Option<(u8, String, String)>,
    pub(crate) menu: u8,
}

const QUALIFIERS: [Option<char>; 3] = [Some('"'), Some('\''), None];

impl TextColDlg {
    /// The characters the checked boxes cut at
    pub(crate) fn delims(&self, other: &str) -> Vec<char> {
        let mut v = Vec::new();
        if self.tab { v.push('\t') }
        if self.semicolon { v.push(';') }
        if self.colon { v.push(':') }
        if self.comma { v.push(',') }
        if self.space { v.push(' ') }
        if self.other {
            v.extend(other.chars().take(1));
        }
        v
    }

    pub(crate) fn qualifier_char(&self) -> Option<char> {
        QUALIFIERS[self.qualifier.min(2) as usize]
    }

    pub(crate) fn editor_of(&self, slot: usize) -> usize {
        if self.adv { slot.clamp(1, 2) } else { 0 }
    }

    pub(crate) fn next_slot(&self, now: usize) -> usize {
        if self.adv { if now == 1 { 2 } else { 1 } } else { 0 }
    }
}

impl Calc {
    pub(crate) fn open_text_columns(&mut self) {
        self.commit();
        let (a, b) = self.sel_rect();
        self.close_menus();
        self.form = Some(Form {
            // Other, decimal separator, thousands separator
            eds: vec![Editor::new(""), Editor::new("."), Editor::new(",")],
            focus: 0,
            data: FormData::TextCol(TextColDlg {
                a, b, comma: true, tab: false, semicolon: false, colon: false, space: false, other: false,
                qualifier: 0, adv: false, saved: None, menu: 0,
            }),
        });
    }

    /// The cells of the first column of the selection that hold text
    fn text_col_lines(&self, d: &TextColDlg) -> Vec<(Pos, String)> {
        (d.a.row..=d.b.row)
            .filter_map(|r| {
                let p = Pos::new(r, d.a.col);
                match self.sheet().get(p).map(|c| &c.value) {
                    Some(book::Value::Text(t)) => Some((p, t.clone())),
                    _ => None,
                }
            })
            .collect()
    }

    pub(crate) fn text_col_ok(&mut self, d: TextColDlg, eds: Vec<Editor>) {
        let delims = d.delims(eds[0].text());
        if delims.is_empty() {
            return;
        }
        let q = d.qualifier_char();
        let lines = self.text_col_lines(&d);
        // Cells to the right that hold data are replaced only after the question (Euro-Office:
        // "The destination cell range can contain data")
        let hit = lines.iter().any(|(p, t)| {
            (1..split_fields(t, &delims, q).len() as u32).any(|k| {
                self.sheet().get(Pos::new(p.row, p.col + k)).is_some_and(|c| c.formula.is_some() || c.value != book::Value::Empty)
            })
        });
        self.split_pending = Some((delims, q));
        if hit {
            self.ask(ui::t!("confirm_move_cell_range"), crate::MsgYes::SplitFields(d.a, d.b));
        } else {
            self.split_fields_do(&d.a, &d.b);
        }
    }

    /// Writes the pieces of the first column of `a..=b`, in one step of Undo
    pub(crate) fn split_fields_do(&mut self, a: &Pos, b: &Pos) {
        let Some((delims, q)) = self.split_pending.take() else { return };
        let probe = TextColDlg {
            a: *a, b: *b, comma: false, tab: false, semicolon: false, colon: false, space: false, other: false,
            qualifier: 2, adv: false, saved: None, menu: 0,
        };
        let lines = self.text_col_lines(&probe);
        self.checkpoint();
        let mut n = 0usize;
        for (p, t) in lines {
            let parts = split_fields(&t, &delims, q);
            if parts.len() < 2 && q.is_none() {
                continue;
            }
            for (k, part) in parts.into_iter().enumerate() {
                let at = Pos::new(p.row, p.col + k as u32);
                let fmt = self.sheet().get(at).map(|c| c.fmt.clone()).unwrap_or_default();
                // The pieces stay text (2026-08-25)
                self.sheet_mut().set(at, Cell { formula: None, value: book::Value::Text(part), fmt });
                n += 1;
            }
        }
        recalc_book(&mut self.book, self.active);
        self.dirty = true;
        self.sync_input();
        self.status = ui::tf!("split_into_columns_cells", n).into();
    }

    pub(crate) fn text_col_view(&self, d: &TextColDlg, f: &Form, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        if d.adv {
            return self.text_col_adv_view(d, f, ch, us, cx);
        }
        let ch = *ch;
        let on = |id: &'static str, text: &'static str, v: bool, set: fn(&mut TextColDlg, bool), cx: &mut Context<Self>| {
            ui::ribbonw::check_box(id, text, v, false, &ch, us, cx, move |this, on, _| {
                if let Some(Form { data: FormData::TextCol(d), .. }) = this.form.as_mut() {
                    set(d, on);
                }
            })
        };
        let other_text = if f.focus == 0 && d.other { with_caret(&f.eds[0], true) } else { f.eds[0].text().to_string() };
        let other_field = div().id("tc-other-text").w(px(us * 36.0))
            .child(ui::controls::field(other_text, f.focus == 0 && d.other, true, &ch, us))
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                if let Some(Form { data: FormData::TextCol(d), focus, .. }) = this.form.as_mut() {
                    d.other = true;
                    *focus = 0;
                }
                cx.notify();
            }));
        let advanced = crate::dlg::plain(&ch, us, "tc-adv", ui::t!("tc_advanced"))
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                let (dec, th) = this.form.as_ref().map(|f| (f.eds[1].text().to_string(), f.eds[2].text().to_string())).unwrap_or_default();
                if let Some(Form { data: FormData::TextCol(d), focus, .. }) = this.form.as_mut() {
                    d.saved = Some((d.qualifier, dec, th));
                    d.adv = true;
                    d.menu = 0;
                    *focus = 1;
                }
                cx.notify();
            }));
        let delims = d.delims(f.eds[0].text());
        let q = d.qualifier_char();
        let rows: Vec<Vec<String>> = self.text_col_lines(d).into_iter().take(PREVIEW_ROWS)
            .map(|(_, t)| split_fields(&t, &delims, q)).collect();
        let ncols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        let mut grid = div().flex().flex_row().h_full();
        for c in 0..ncols {
            let w = rows.iter().map(|r| r.get(c).map_or(0, |s| s.chars().count())).max().unwrap_or(0).max(2) as f32;
            let mut col = div().flex().flex_col().flex_none().w(px(us * (w * 6.5 + 10.0))).border_r_1().border_color(ch.divider).px(px(us * 4.0));
            for r in &rows {
                col = col.child(div().h(px(us * 20.0)).flex().items_center().whitespace_nowrap().overflow_hidden()
                    .child(SharedString::from(r.get(c).cloned().unwrap_or_default())));
            }
            grid = grid.child(col);
        }
        let preview = div().w_full().h(px(us * 110.0)).bg(ch.toolbar).border_1().border_color(ch.control_border)
            .text_size(px(us * 10.0)).text_color(ch.text).overflow_hidden().child(grid);
        let body = div().p(px(us * 16.0)).flex().flex_col().gap(px(us * 6.0))
            .child(header(&ch, us, ui::t!("delimiter")))
            .child(div().flex().flex_row().items_start()
                .child(div().flex().flex_col().w(px(us * 110.0))
                    .child(on("tc-comma", ui::t!("comma"), d.comma, |d, v| d.comma = v, cx))
                    .child(on("tc-semi", ui::t!("semicolon"), d.semicolon, |d, v| d.semicolon = v, cx))
                    .child(on("tc-colon", ui::t!("colon"), d.colon, |d, v| d.colon = v, cx)))
                .child(div().flex().flex_col().w(px(us * 150.0))
                    .child(on("tc-tab", ui::t!("tab"), d.tab, |d, v| d.tab = v, cx))
                    .child(on("tc-space", ui::t!("space"), d.space, |d, v| d.space = v, cx))
                    .child(div().flex().flex_row().items_center().gap(px(us * 6.0))
                        .child(on("tc-other", ui::t!("tc_other"), d.other, |d, v| d.other = v, cx))
                        .child(other_field)))
                .child(div().flex_1().flex().flex_row().justify_end().child(advanced)))
            .child(div().h(px(us * 6.0)))
            .child(header(&ch, us, ui::t!("dlg_preview")))
            .child(preview);
        crate::form::dialog_ok(&ch, us, 412.0, ui::t!("cap_text_column"), cx, body, None, !delims.is_empty())
    }

    fn text_col_adv_view(&self, d: &TextColDlg, f: &Form, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        let field = |id: &'static str, slot: usize, cx: &mut Context<Self>| {
            let ed = &f.eds[slot];
            let text = if f.focus == slot { with_caret(ed, true) } else { ed.text().to_string() };
            div().id(id).w(px(us * 60.0)).child(ui::controls::field(text, f.focus == slot, true, &ch, us))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(f) = this.form.as_mut() {
                        f.focus = slot;
                    }
                    cx.notify();
                }))
        };
        let q_text = match d.qualifier {
            0 => "\"".to_string(),
            1 => "'".to_string(),
            _ => ui::t!("tc_none").to_string(),
        };
        let combo = div().w(px(us * 100.0)).child(ui::controls::combo("tc-q", SharedString::from(q_text), false, true, &ch, us, cx, |this, _| {
            if let Some(Form { data: FormData::TextCol(d), .. }) = this.form.as_mut() {
                d.menu = if d.menu == 1 { 0 } else { 1 };
            }
        }));
        let label = |t: &'static str| div().w(px(us * 150.0)).text_size(px(us * 11.0)).text_color(ch.text).child(t);
        let body = div().p(px(us * 16.0)).flex().flex_col().gap(px(us * 8.0))
            .child(div().flex().flex_row().items_center().child(label(ui::t!("tc_qualifier"))).child(combo))
            .child(header(&ch, us, ui::t!("tc_adv_label")))
            .child(div().flex().flex_row().items_center().child(label(ui::t!("tc_decimal"))).child(field("tc-dec", 1, cx)))
            .child(div().flex().flex_row().items_center().child(label(ui::t!("tc_thousands"))).child(field("tc-th", 2, cx)));
        let look = ui::picklist::Look {
            bg: ch.toolbar, border: ch.border, fg: ch.text, dim: ch.text2, ghost: ch.text3,
            hover: ch.hover, accent: ch.accent, scale: us,
        };
        let overlay: Option<AnyElement> = (d.menu != 0).then(|| {
            let items: Vec<(String, String)> = vec![("0".into(), "\"".into()), ("1".into(), "'".into()), ("2".into(), ui::t!("tc_none").to_string())];
            ui::picklist::panel(&look,
                Some(&ui::picklist::Place { x: us * (16.0 + 150.0), at: us * (crate::dlg::HEAD + 16.0 + 22.0), up: false, max_h: 150.0 * us,
                    width: ui::picklist::Width::Fixed(us * 100.0), grid: None }),
                None, None, &items, d.qualifier as usize, |_| ui::picklist::Deco::default(), cx,
                move |this: &mut Calc, key, _| {
                    let Ok(i) = key.parse::<u8>() else { return };
                    if let Some(Form { data: FormData::TextCol(d), .. }) = this.form.as_mut() {
                        d.qualifier = i;
                        d.menu = 0;
                    }
                }).into_any_element()
        });
        crate::form::dialog(&ch, us, 380.0, ui::t!("tc_adv_title"), cx, body, overlay)
    }
}
