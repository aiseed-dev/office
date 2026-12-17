//! Euro-Office's Number Format dialog (FormatSettingsDialog.js): the category list, the sample
//! of the active cell, and the options of the category (decimals, 1000 separator, symbols,
//! negative numbers, the type list or the format code). The codes come from [`crate::numfmt`].

use crate::form::{header, keep_in_view, list_box, with_caret, Form};
use crate::numfmt::{self, Cat, Opts, CATS};
use crate::*;
use gpui::{div, prelude::*, px, AnyElement, Context, SharedString};
use ui::theme::Chrome;

/// The keys that go to the dialog's elements, in the order of Tab
const SLOT_CAT: usize = 0;
const SLOT_DEC: usize = 1;
const SLOT_SEP: usize = 2;
const SLOT_SYM: usize = 3;
const SLOT_NEG: usize = 4;
const SLOT_TYPE: usize = 5;
const SLOT_CODE: usize = 6;
const SLOT_LIST: usize = 7;

/// Rows that show in the type list and in the list of codes
const TYPE_ROWS: usize = 4;
const CODE_ROWS: usize = 5;

pub(crate) struct NumFmtDlg {
    pub(crate) cat: usize,
    pub(crate) opts: Opts,
    /// Selected entry of the negative numbers list
    pub(crate) neg: usize,
    /// Selected entry of the type list (Date, Time, Fraction)
    pub(crate) ty: usize,
    pub(crate) ty_top: usize,
    /// The symbols: (label, symbol)
    pub(crate) symbols: Vec<(String, String)>,
    pub(crate) sym_i: usize,
    /// Which drop-down list is open: 0 none, 1 category, 2 symbols, 3 negative numbers
    pub(crate) menu: u8,
    /// The codes of the list under the code field
    pub(crate) custom: Vec<String>,
    pub(crate) list_sel: Option<usize>,
    pub(crate) list_top: usize,
    /// The code that OK applies (None is General)
    pub(crate) code: Option<String>,
    /// The value of the active cell, for the sample
    pub(crate) sample: Value,
    pub(crate) date1904: bool,
    /// The warning about custom codes has been shown (it comes with the first key typed)
    pub(crate) warned: bool,
}

impl NumFmtDlg {
    fn cat(&self) -> Cat {
        CATS[self.cat]
    }

    pub(crate) fn editor_of(&self, slot: usize) -> usize {
        match slot {
            SLOT_DEC => 0,
            SLOT_CODE => 1,
            _ => 2,
        }
    }

    fn slots(&self) -> Vec<usize> {
        let c = self.cat();
        let mut v = vec![SLOT_CAT];
        if c.has_decimal() { v.push(SLOT_DEC) }
        if c.has_separator() { v.push(SLOT_SEP) }
        if c.has_symbols() { v.push(SLOT_SYM) }
        if c.has_negative() { v.push(SLOT_NEG) }
        if c.has_type() { v.push(SLOT_TYPE) }
        if c == Cat::Custom { v.push(SLOT_CODE); v.push(SLOT_LIST) }
        v
    }

    pub(crate) fn next_slot(&self, now: usize, back: bool) -> usize {
        let s = self.slots();
        let i = s.iter().position(|x| *x == now).unwrap_or(0);
        s[if back { (i + s.len() - 1) % s.len() } else { (i + 1) % s.len() }]
    }

    fn negs(&self) -> Vec<String> {
        numfmt::negatives(self.cat(), &self.opts)
    }

    /// Works the code out from the category and the options.
    pub(crate) fn rebuild(&mut self) {
        let c = self.cat();
        self.code = match c {
            Cat::General => None,
            Cat::Number | Cat::Currency | Cat::Accounting => {
                let l = self.negs();
                let i = self.neg.min(l.len().saturating_sub(1));
                l.get(i).cloned()
            }
            Cat::Date | Cat::Time | Cat::Fraction => {
                let t = numfmt::types(c);
                t.get(self.ty.min(t.len().saturating_sub(1))).map(|x| x.1.clone())
            }
            Cat::Custom => self.code.clone(),
            _ => numfmt::code_for(c, &self.opts),
        };
    }

    pub(crate) fn set_cat(&mut self, i: usize, eds: &mut [Editor]) {
        let keep = self.code.clone();
        self.cat = i.min(CATS.len() - 1);
        self.neg = 0;
        self.ty = 0;
        self.ty_top = 0;
        self.menu = 0;
        if self.cat() == Cat::Custom {
            let t = keep.unwrap_or_else(|| "General".to_string());
            eds[1] = Editor::new(&t);
            self.code = Some(t);
            self.sync_list();
        }
        self.rebuild();
        if self.cat().has_decimal() {
            eds[0] = Editor::new(&self.opts.decimals.to_string());
        }
    }

    /// Makes the list of codes hold the code and selects it.
    fn sync_list(&mut self) {
        let Some(code) = self.code.clone() else { return };
        let at = self.custom.iter().position(|c| *c == code);
        self.list_sel = at;
        if let Some(i) = at {
            keep_in_view(&mut self.list_top, i, CODE_ROWS);
        }
    }

    /// A text field was typed in.
    pub(crate) fn edited(&mut self, eds: &mut [Editor], i: usize) {
        match i {
            0 => {
                let t = eds[0].text().to_string();
                let digits: String = t.chars().filter(|c| c.is_ascii_digit()).take(2).collect();
                if digits != t {
                    eds[0] = Editor::new(&digits);
                }
                self.opts.decimals = digits.parse::<usize>().unwrap_or(0).min(30);
                self.rebuild();
            }
            1 => {
                let t = eds[1].text().to_string();
                self.code = Some(t.clone());
                self.list_sel = self.custom.iter().position(|c| *c == t);
                self.warned = true;
            }
            _ => {}
        }
    }

    fn set_decimals(&mut self, n: usize, eds: &mut [Editor]) {
        self.opts.decimals = n.min(30);
        eds[0] = Editor::new(&self.opts.decimals.to_string());
        self.rebuild();
    }

    /// Up and Down on the element with the keys.
    pub(crate) fn step(&mut self, slot: usize, down: bool, eds: &mut [Editor]) {
        let nudge = |v: usize, n: usize| -> usize {
            if down { (v + 1).min(n.saturating_sub(1)) } else { v.saturating_sub(1) }
        };
        match slot {
            SLOT_CAT => {
                let i = nudge(self.cat, CATS.len());
                self.set_cat(i, eds);
            }
            SLOT_DEC => {
                let n = if down { self.opts.decimals.saturating_sub(1) } else { self.opts.decimals + 1 };
                self.set_decimals(n, eds);
            }
            SLOT_SYM => self.pick_symbol(nudge(self.sym_i, self.symbols.len())),
            SLOT_NEG => {
                self.neg = nudge(self.neg, self.negs().len());
                self.rebuild();
            }
            SLOT_TYPE => self.pick_type(nudge(self.ty, numfmt::types(self.cat()).len())),
            SLOT_LIST => self.pick_code(nudge(self.list_sel.unwrap_or(0), self.custom.len()), eds),
            _ => {}
        }
    }

    pub(crate) fn pick_symbol(&mut self, i: usize) {
        self.sym_i = i.min(self.symbols.len().saturating_sub(1));
        self.opts.symbol = self.symbols[self.sym_i].1.clone();
        self.neg = self.neg.min(self.negs().len().saturating_sub(1));
        self.menu = 0;
        self.rebuild();
    }

    pub(crate) fn pick_type(&mut self, i: usize) {
        self.ty = i;
        keep_in_view(&mut self.ty_top, i, TYPE_ROWS);
        self.rebuild();
    }

    pub(crate) fn pick_code(&mut self, i: usize, eds: &mut [Editor]) {
        let Some(c) = self.custom.get(i).cloned() else { return };
        self.list_sel = Some(i);
        keep_in_view(&mut self.list_top, i, CODE_ROWS);
        eds[1] = Editor::new(&c);
        self.code = Some(c);
        self.warned = false;
    }
}

/// The three things a handler of the dialog works on.
type Parts<'a> = (&'a mut NumFmtDlg, &'a mut Vec<Editor>, &'a mut usize);

impl Calc {
    fn nf(&mut self) -> Option<Parts<'_>> {
        let f = self.form.as_mut()?;
        match &mut f.data {
            crate::form::FormData::NumFmt(d) => Some((d, &mut f.eds, &mut f.focus)),
            _ => None,
        }
    }

    /// Opens the Number Format dialog on the active cell.
    pub(crate) fn open_numfmt(&mut self) {
        let cell = self.shown_cell(self.cursor).map(|c| c.into_owned());
        let code = cell.as_ref().and_then(|c| c.fmt.number_format.clone());
        let symbols: Vec<(String, String)> = util::currencies()
            .iter()
            .map(|(_, label, sym, _)| (label.to_string(), sym.to_string()))
            .collect();
        let mut uniq: Vec<String> = Vec::new();
        for (_, s) in &symbols {
            if !s.is_empty() && !uniq.contains(s) {
                uniq.push(s.clone());
            }
        }
        let cls = numfmt::classify(code.as_deref(), &uniq);
        let mut opts = cls.opts.clone();
        let sym_i = symbols.iter().position(|s| s.1 == opts.symbol && !opts.symbol.is_empty()).unwrap_or(0);
        if !cls.cat.has_symbols() {
            opts.symbol = symbols[0].1.clone();
        }
        let mut custom = numfmt::custom_codes();
        if cls.cat == Cat::Custom {
            if let Some(c) = &code {
                if !custom.contains(c) {
                    custom.push(c.clone());
                }
            }
        }
        let mut d = NumFmtDlg {
            cat: CATS.iter().position(|c| *c == cls.cat).unwrap_or(0),
            opts,
            neg: if cls.cat.has_negative() { cls.pick } else { 0 },
            ty: if cls.cat.has_type() { cls.pick } else { 0 },
            ty_top: 0,
            symbols,
            sym_i,
            menu: 0,
            custom,
            list_sel: None,
            list_top: 0,
            code: code.clone(),
            sample: cell.map(|c| c.value).unwrap_or(Value::Empty),
            date1904: self.book.date1904,
            warned: false,
        };
        keep_in_view(&mut d.ty_top, d.ty, TYPE_ROWS);
        let decimals = d.opts.decimals.to_string();
        let text = code.unwrap_or_else(|| "General".to_string());
        if d.cat() == Cat::Custom {
            d.sync_list();
        } else {
            d.rebuild();
        }
        self.close_menus();
        self.form = Some(Form {
            eds: vec![Editor::new(&decimals), Editor::new(&text), Editor::new("")],
            focus: SLOT_CAT,
            data: crate::form::FormData::NumFmt(d),
        });
    }

    pub(crate) fn numfmt_ok(&mut self, d: NumFmtDlg, eds: Vec<Editor>, _cx: &mut Context<Self>) {
        let code = if d.cat() == Cat::Custom {
            let t = eds[1].text().trim().to_string();
            (!t.is_empty() && !t.eq_ignore_ascii_case("general")).then_some(t)
        } else {
            d.code.clone()
        };
        let shown = code.clone();
        self.fmt(move |f| f.number_format = code.clone());
        self.status = match shown {
            Some(c) => ui::tf!("number_format_code_set", c).into(),
            None => ui::t!("number_format_reset_general").into(),
        };
        self.sync_input();
    }

    pub(crate) fn numfmt_view(&self, d: &NumFmtDlg, f: &Form, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        let focus = f.focus;
        let cat = d.cat();
        let gap = 8.0;
        // The y of the bottom of the combo boxes, to put the open list under them
        let mut y = crate::dlg::HEAD + 5.0;
        let mut menu_at = [0.0f32; 4];
        // Euro-Office's content panel: 5 px above, the sides 15 px, 265 px high in all
        let mut body = div().px(px(us * 16.0)).pt(px(us * 5.0)).min_h(px(us * 263.0)).flex().flex_col().gap(px(us * gap));

        // Category
        let cat_label: SharedString = CATS[d.cat].label().into();
        y += 16.0 + 22.0;
        menu_at[1] = y;
        y += gap;
        body = body.child(div().flex().flex_col().gap(px(us * 1.0))
            .child(header(&ch, us, ui::t!("nf_category")))
            .child(ui::controls::combo("nf-cat", cat_label, focus == SLOT_CAT, true, &ch, us, cx, |this, cx| {
                let _ = cx;
                if let Some((d, _, focus)) = this.nf() {
                    *focus = SLOT_CAT;
                    d.menu = if d.menu == 1 { 0 } else { 1 };
                }
            })));

        // Sample
        let shown = {
            let v = match (&d.sample, cat) {
                (Value::Number(_), _) => d.sample.clone(),
                (Value::Empty, Cat::Date) => Value::Number(38822.0),
                (Value::Empty, Cat::Time) => Value::Number(1.534),
                // Euro-Office shows no sample for General on an empty cell
                (Value::Empty, Cat::General) => Value::Empty,
                (Value::Empty, _) => Value::Number(100.0),
                (v, _) => v.clone(),
            };
            book::format_value(&v, d.code.as_deref(), d.date1904)
        };
        y += 18.0 + gap;
        // Euro-Office's category row has 3 px under it, not the 8 px gap of the body
        body = body.child(div().h(px(us * 18.0)).mt(px(-us * 5.0)).mb(px(us * 15.0)).flex().flex_row().items_center().gap(px(us * 4.0))
            .text_size(px(us * 12.0)).text_color(ch.text)
            .child(ui::t!("nf_sample"))
            .child(SharedString::from(shown)));

        // Decimals
        if cat.has_decimal() {
            y += 16.0 + 22.0 + gap;
            body = body.child(div().flex().flex_col().mb(px(us * 6.0))
                .child(header(&ch, us, ui::t!("nf_decimal")))
                .child(div().id("nf-dec").w(px(us * 45.0))
                    .child(ui::controls::spinner("nf-dec-sp", with_caret(&f.eds[0], focus == SLOT_DEC), focus == SLOT_DEC,
                        &ch, us, cx, |this, up, _| {
                            if let Some((d, eds, focus)) = this.nf() {
                                *focus = SLOT_DEC;
                                d.step(SLOT_DEC, !up, eds);
                            }
                        }))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        if let Some((d, _, focus)) = this.nf() {
                            *focus = SLOT_DEC;
                            d.menu = 0;
                        }
                        cx.notify();
                    }))));
        }

        // 1000 separator
        if cat.has_separator() {
            y += 18.0 + gap;
            body = body.child(div().mb(px(us * 6.0)).child(ui::ribbonw::check_box("nf-sep", ui::t!("nf_separator"), d.opts.separator, false, &ch, us, cx,
                |this, on, _| {
                    if let Some((d, _, focus)) = this.nf() {
                        *focus = SLOT_SEP;
                        d.opts.separator = on;
                        d.neg = d.neg.min(d.negs().len().saturating_sub(1));
                        d.rebuild();
                    }
                })));
        }

        // Symbols
        if cat.has_symbols() {
            y += 16.0 + 22.0;
            menu_at[2] = y;
            y += gap;
            let t = d.symbols.get(d.sym_i).map(|s| s.0.clone()).unwrap_or_default();
            body = body.child(div().flex().flex_col()
                .child(header(&ch, us, ui::t!("nf_symbols")))
                .child(ui::controls::combo("nf-sym", t, focus == SLOT_SYM, true, &ch, us, cx, |this, _| {
                    if let Some((d, _, focus)) = this.nf() {
                        *focus = SLOT_SYM;
                        d.menu = if d.menu == 2 { 0 } else { 2 };
                    }
                })));
        }

        // Negative numbers
        let negs: Vec<(String, String)> = if cat.has_negative() {
            d.negs().iter().enumerate().map(|(i, c)| {
                (i.to_string(), book::format_value(&Value::Number(-1234.12345678901234567890), Some(c), d.date1904))
            }).collect()
        } else {
            vec![]
        };
        if cat.has_negative() {
            y += 16.0 + 22.0;
            menu_at[3] = y;
            y += gap;
            let t = negs.get(d.neg).map(|x| x.1.clone()).unwrap_or_default();
            body = body.child(div().flex().flex_col()
                .child(header(&ch, us, ui::t!("nf_format")))
                .child(ui::controls::combo("nf-neg", t, focus == SLOT_NEG, true, &ch, us, cx, |this, _| {
                    if let Some((d, _, focus)) = this.nf() {
                        *focus = SLOT_NEG;
                        d.menu = if d.menu == 3 { 0 } else { 3 };
                    }
                })));
        }
        let _ = y;

        // Types (Date, Time, Fraction)
        if cat.has_type() {
            let sample = match cat {
                Cat::Date => 38822.0,
                Cat::Time => 1.534,
                _ => 1.25,
            };
            let items: Vec<String> = numfmt::types(cat).into_iter().map(|(k, code)| {
                if k.is_empty() {
                    book::format_value(&Value::Number(sample), Some(&code), d.date1904)
                } else {
                    k.to_string()
                }
            }).collect();
            body = body.child(div().flex().flex_col()
                .child(header(&ch, us, ui::t!("nf_format")))
                .child(list_box(&ch, us, "nf-types", &items, Some(d.ty), d.ty_top, TYPE_ROWS, 22.0, focus == SLOT_TYPE, cx,
                    |this, i| {
                        if let Some((d, _, focus)) = this.nf() {
                            *focus = SLOT_TYPE;
                            d.menu = 0;
                            d.pick_type(i);
                        }
                    },
                    |this, down| {
                        if let Some((d, _, _)) = this.nf() {
                            let n = numfmt::types(d.cat()).len();
                            d.ty_top = if down { (d.ty_top + 1).min(n.saturating_sub(TYPE_ROWS)) } else { d.ty_top.saturating_sub(1) };
                        }
                    })));
        }

        // Custom: the code and the list of codes
        if cat == Cat::Custom {
            let warn = d.warned;
            body = body.child(div().flex().flex_col().gap(px(us * 6.0))
                .child(header(&ch, us, ui::t!("nf_format")))
                .child(div().id("nf-code")
                    .child(ui::controls::field(with_caret(&f.eds[1], focus == SLOT_CODE), focus == SLOT_CODE, true, &ch, us))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        if let Some((d, _, focus)) = this.nf() {
                            *focus = SLOT_CODE;
                            d.menu = 0;
                        }
                        cx.notify();
                    })))
                .child(list_box(&ch, us, "nf-codes", &d.custom, d.list_sel, d.list_top, CODE_ROWS, 22.0, focus == SLOT_LIST, cx,
                    |this, i| {
                        if let Some((d, eds, focus)) = this.nf() {
                            *focus = SLOT_LIST;
                            d.menu = 0;
                            d.pick_code(i, eds);
                        }
                    },
                    |this, down| {
                        if let Some((d, _, _)) = this.nf() {
                            let n = d.custom.len();
                            d.list_top = if down { (d.list_top + 1).min(n.saturating_sub(CODE_ROWS)) } else { d.list_top.saturating_sub(1) };
                        }
                    }))
                .children(warn.then(|| div().text_size(px(us * 10.0)).text_color(ch.text2).child(ui::t!("nf_custom_warning")))));
        }

        // The open drop-down list, over the dialog
        let look = ui::picklist::Look {
            bg: ch.toolbar, border: ch.border, fg: ch.text, dim: ch.text2, ghost: ch.text3,
            hover: ch.hover, accent: ch.accent, scale: us,
        };
        let overlay: Option<AnyElement> = match d.menu {
            1 | 2 | 3 => {
                let (items, sel): (Vec<(String, String)>, usize) = match d.menu {
                    1 => (CATS.iter().enumerate().map(|(i, c)| (i.to_string(), c.label().to_string())).collect(), d.cat),
                    2 => (d.symbols.iter().enumerate().map(|(i, s)| (i.to_string(), s.0.clone())).collect(), d.sym_i),
                    _ => (negs.clone(), d.neg),
                };
                let kind = d.menu;
                Some(ui::picklist::panel(&look,
                    Some(&ui::picklist::Place { x: us * 17.0, at: us * menu_at[kind as usize], up: false,
                        max_h: 300.0 * us, width: ui::picklist::Width::Fixed(us * 264.0), grid: None }),
                    None, None, &items, sel, |_| ui::picklist::Deco::default(), cx,
                    move |this: &mut Calc, key, _| {
                        let Ok(i) = key.parse::<usize>() else { return };
                        if let Some((d, eds, _)) = this.nf() {
                            match kind {
                                1 => d.set_cat(i, eds),
                                2 => d.pick_symbol(i),
                                _ => {
                                    d.neg = i;
                                    d.menu = 0;
                                    d.rebuild();
                                }
                            }
                        }
                    }).into_any_element())
            }
            _ => None,
        };

        crate::form::dialog_separated(&ch, us, 298.0, ui::t!("nf_title"), cx, body, overlay)
    }
}
