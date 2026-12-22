//! Pieces of the ribbon that need the sheet's state: which format buttons are pressed, the
//! name the number format combo box shows, and the cell styles gallery.

use crate::*;
use book::{CellFormat, HAlign, VAlign};
use gpui::{div, prelude::*, AnyElement, Context};

/// One style of the gallery: the key that `cell-style` picks by, the name shown, and the
/// format that applying it gives.
pub(crate) struct StyleEntry {
    pub(crate) key: String,
    pub(crate) label: String,
    /// The look of the style (the colours worked out against the theme of the book)
    pub(crate) fmt: CellFormat,
    /// The group of Euro-Office's list: 0 Good, Bad and Neutral, 1 Data and Model, 2 Titles and
    /// Headings, 3 Themed Cell Styles, 4 Number Format; 5 the styles the book has of its own
    /// (Euro-Office lists them first, under Custom)
    pub(crate) group: u8,
    /// The name of the style in the file
    pub(crate) name: String,
}

impl Calc {
    /// Whether the format button `id` is pressed for the cell with format `f`
    /// (Euro-Office shows Bold, the alignments and Wrap text pressed for the active cell).
    pub(crate) fn fmt_is_on(id: &str, f: &CellFormat) -> bool {
        match id {
            "bold" => f.bold,
            "italic" => f.italic,
            "underline" => f.underline,
            "strikeout" => f.strike,
            "subscript" => f.subscript || f.superscript,
            "wrap" => f.wrap,
            "align-left" => f.align == HAlign::Left,
            "align-center" => f.align == HAlign::Center,
            "align-right" => f.align == HAlign::Right,
            "align-just" => f.align == HAlign::Justify,
            "top" => f.valign == VAlign::Top,
            "middle" => f.valign == VAlign::Middle,
            "bottom" => f.valign == VAlign::Bottom,
            _ => false,
        }
    }

    /// The name of the number format of the active cell for the combo box: the category name
    /// (General, Number, Date ...) as Euro-Office shows it.
    /// The rows of Euro-Office's number format list (Toolbar.js `numFormatData`): key, label
    /// and the code the row applies (None is General). The currency and accounting rows use
    /// the first currency of the list, which is the one the screen language names first
    pub(crate) fn eo_numfmts() -> Vec<(&'static str, String, Option<String>)> {
        use crate::numfmt::{code_for, types, Cat, Opts};
        let cur = util::currencies();
        let (sym, dec) = cur.first().map(|c| (c.2.to_string(), c.3)).unwrap_or_default();
        let money = Opts { decimals: dec, separator: false, symbol: sym };
        let plain = Opts { decimals: 2, separator: false, symbol: String::new() };
        let date = types(Cat::Date);
        vec![
            ("nl-general", Cat::General.label().to_string(), None),
            ("nl-number", ui::t!("nfl_number").to_string(), Some("0.00".to_string())),
            ("nl-scientific", ui::t!("nfl_scientific").to_string(), Some("0.00E+00".to_string())),
            ("nl-accounting", Cat::Accounting.label().to_string(), code_for(Cat::Accounting, &money)),
            ("nl-currency", Cat::Currency.label().to_string(), code_for(Cat::Currency, &money)),
            ("nl-date-short", ui::t!("nfl_date_short").to_string(), date.first().map(|t| t.1.clone())),
            ("nl-date-long", ui::t!("nfl_date_long").to_string(), date.get(1).map(|t| t.1.clone())),
            ("nl-time", ui::t!("nfl_time").to_string(), Some("h:mm:ss".to_string())),
            ("nl-percent", Cat::Percent.label().to_string(), code_for(Cat::Percent, &plain)),
            ("nl-fraction", Cat::Fraction.label().to_string(), Some("# ?/?".to_string())),
            ("nl-text", Cat::Text.label().to_string(), Some("@".to_string())),
        ]
    }

    /// The grey sample on the right of a row of that list: the active cell's value drawn with
    /// the row's format (Euro-Office: `asc_getLocaleExample`)
    pub(crate) fn numfmt_sample(&self, code: Option<&str>) -> String {
        let Some(cell) = self.shown_cell(self.cursor) else { return String::new() };
        book::format_value(&cell.value, code, self.book.date1904)
    }

    pub(crate) fn numfmt_label(&self) -> String {
        let cur = self.shown_cell(self.cursor).and_then(|c| c.fmt.number_format.clone());
        let Some(code) = cur else {
            return crate::numfmt::Cat::General.label().to_string();
        };
        thread_local! {
            static CACHE: std::cell::RefCell<Option<(String, String)>> = const { std::cell::RefCell::new(None) };
        }
        if let Some(l) = CACHE.with(|c| c.borrow().as_ref().filter(|(k, _)| *k == code).map(|(_, l)| l.clone())) {
            return l;
        }
        let mut syms: Vec<String> = Vec::new();
        for (_, _, sym, _) in util::currencies().iter() {
            if !sym.is_empty() && !syms.iter().any(|s| s == sym) {
                syms.push(sym.to_string());
            }
        }
        // The box names the category as the rows of the list under it do (Euro-Office takes both
        // from numFormatData); the dialog's own names differ for these three
        use crate::numfmt::Cat;
        let cat = crate::numfmt::classify(Some(&code), &syms).cat;
        let label = match cat {
            Cat::Number => ui::t!("nfl_number"),
            Cat::Scientific => ui::t!("nfl_scientific"),
            Cat::Time => ui::t!("nfl_time"),
            other => other.label(),
        }
        .to_string();
        CACHE.with(|c| *c.borrow_mut() = Some((code, label.clone())));
        label
    }

    /// What the formula bar shows for the active cell when it holds a plain number with a date,
    /// time or percentage format: the value as Excel writes it there (the stored value stays
    /// the number). None for other cells.
    pub(crate) fn bar_value_text(&self) -> Option<String> {
        self.value_text_at(self.cursor)
    }

    /// The text the editor shows for the cell at `p`: the formula, or the value as it is typed
    /// (a date as a date, 10% as 10%), as Euro-Office's `getValueForEdit2` does
    pub(crate) fn edit_text(&self, p: Pos) -> String {
        if let Some(t) = self.value_text_at(p) {
            return t;
        }
        let Some(c) = self.shown_cell(p) else { return String::new() };
        // Text that would be read as a number or a date when typed shows with the apostrophe
        // that makes it text (Excel keeps this as the cell's quote prefix)
        if let (None, book::Value::Text(t)) = (&c.formula, &c.value) {
            let text_fmt = c.fmt.number_format.as_deref() == Some("@");
            if !text_fmt
                && (t.starts_with('\'') || book::calc::typed::interpret(t, self.book.date1904).is_some())
            {
                return format!("'{t}");
            }
        }
        c.editable()
    }

    fn value_text_at(&self, p: Pos) -> Option<String> {
        let cell = self.shown_cell(p)?;
        if cell.formula.is_some() {
            return None;
        }
        let book::Value::Number(n) = cell.value else { return None };
        let code = cell.fmt.number_format.as_deref()?;
        if let Some((has_date, _)) = book::date_time_parts(code) {
            let names = book::datetime_names::names(ui::language());
            // Excel writes the short date of the locale; Japanese has no zero padding there
            let short = if names.short_date == "yyyy/mm/dd" { "yyyy/m/d" } else { names.short_date };
            let shown = if !has_date {
                "h:mm:ss".to_string()
            } else if n.fract() == 0.0 {
                short.to_string()
            } else {
                format!("{short} h:mm:ss")
            };
            return Some(book::format_value(&book::Value::Number(n), Some(&shown), self.book.date1904));
        }
        if code.contains('%') && !code.contains('@') {
            let mut t = format!("{:.10}", n * 100.0);
            while t.ends_with('0') { t.pop(); }
            if t.ends_with('.') { t.pop(); }
            return Some(format!("{t}%"));
        }
        None
    }

    /// The rows of the ribbon menu that is open (Format, Paste or AutoSum).
    #[allow(clippy::type_complexity)]
    pub(crate) fn rib_menu_entries(&self) -> Vec<(&'static str, &'static str, &'static str, bool, bool)> {
        match self.menu_rib {
            Some("paste-menu") => vec![
                ("paste", ui::t!("paste"), "Ctrl+V", true, false),
                ("", "", "", false, false),
                // Euro-Office's groups: formulas, values, the rest (Paste link and Picture are not made)
                ("#f", ui::t!("pm_group_formulas"), "", false, false),
                ("ps-w1", ui::t!("pm_formulas"), "", true, false),
                ("ps-w9", ui::t!("ps_formulas_numfmt"), "", true, false),
                ("ps-w7", ui::t!("ps_formulas_formats"), "", true, false),
                ("ps-w6", ui::t!("ps_no_borders"), "", true, false),
                ("ps-w8", ui::t!("ps_formulas_colwidths"), "", true, false),
                ("", "", "", false, false),
                ("#v", ui::t!("pm_group_values"), "", false, false),
                ("ps-w2", ui::t!("pm_values"), "", true, false),
                ("ps-w10", ui::t!("ps_values_numfmt"), "", true, false),
                ("ps-w11", ui::t!("ps_values_formats"), "", true, false),
                ("", "", "", false, false),
                ("#o", ui::t!("pm_group_other"), "", false, false),
                ("ps-w3", ui::t!("pm_format"), "", self.clip_cells.is_some(), false),
                ("ps-transpose", ui::t!("pm_transpose"), "", true, false),
                ("", "", "", false, false),
                ("ps-dialog", ui::t!("paste_special"), "", true, false),
            ],
            Some("sum-menu") => vec![
                ("sum", ui::t!("sum"), "", true, false),
                ("average", ui::t!("average"), "", true, false),
                ("count", ui::t!("count"), "", true, false),
                ("max", ui::t!("maximum"), "", true, false),
                ("min", ui::t!("minimum"), "", true, false),
                ("", "", "", false, false),
                ("insert-function", ui::t!("ctx_insert_function"), "", true, false),
            ],
            // Euro-Office's Fill menu: Down, Right, Up, Left, a line, Series
            Some("fill-menu") => {
                // Euro-Office (asc_CSeriesSettings.prepare): with one column selected, Right is
                // off in column A and Left in the last column; with one row, Down is off in the
                // first row and Up in the last
                let (a, b) = self.sel_rect();
                let one_col = a.col == b.col;
                let one_row = a.row == b.row;
                vec![
                    ("fill-down", ui::t!("fill_dn"), "Ctrl+D", !(one_row && a.row == 0), false),
                    ("fill-right", ui::t!("fill_rt"), "Ctrl+R", !(one_col && a.col == 0), false),
                    ("fill-up", ui::t!("fill_up"), "", !(one_row && a.row == 1_048_575), false),
                    ("fill-left", ui::t!("fill_lt"), "", !(one_col && a.col == 16_383), false),
                    ("", "", "", false, false),
                    ("fill-series", ui::t!("fill_series"), "", true, false),
                ]
            }
            // Excel's Phonetic Guide button: show or hide, edit, and the settings window
            Some("phonetic-menu") => vec![
                ("phonetic-show", ui::t!("phonetic_show"), "", true, false),
                ("phonetic-edit", ui::t!("phonetic_edit"), "", true, false),
                ("phonetic-dlg", ui::t!("phonetic_settings_menu"), "", true, false),
            ],
            // Euro-Office's text direction menu (it also has Context, which calc lacks)
            Some("dir-menu") => vec![
                ("dir-ltr", ui::t!("dir_ltr"), "", true, false),
                ("dir-rtl", ui::t!("dir_rtl"), "", true, false),
                ("", "", "", false, false),
                ("dir-sheet", ui::t!("dir_rtl_sheet"), "", true, false),
            ],
            // Euro-Office's Conditional Formatting menu (Toolbar.js `btnCondFormat`)
            Some("cond-menu") => vec![
                ("cf-val", ui::t!("cfc_value"), "", true, true),
                ("cf-tb", ui::t!("cfc_topbottom"), "", true, true),
                ("cf-avg", ui::t!("cfc_average"), "", true, true),
                ("cf-txt", ui::t!("cfc_text"), "", true, true),
                ("cf-date", ui::t!("cfm_date"), "", true, true),
                ("cf-blank", ui::t!("cfm_blank"), "", true, true),
                ("cf-dup", ui::t!("cfc_dup"), "", true, true),
                ("", "", "", false, false),
                ("cfq-bar", ui::t!("cfm_data_bars"), "", true, true),
                ("cfq-scale", ui::t!("cfm_color_scales"), "", true, true),
                ("cfq-icons", ui::t!("cfm_icon_sets"), "", true, true),
                ("", "", "", false, false),
                ("cfq-formula", ui::t!("cfm_formula"), "", true, false),
                ("", "", "", false, false),
                ("cond-new", ui::t!("cfm_new"), "", true, false),
                ("cf-clr", ui::t!("cfm_clear"), "", true, true),
                ("cond-manage", ui::t!("cfm_manage"), "", true, false),
            ],
            _ => self.format_menu_entries(),
        }
    }

    /// The rows of the Format button's menu, in Euro-Office's order (Toolbar.js
    /// `btnFormatCell`): row height, column width, hide, show, rename sheet, move or copy
    /// sheet, tab colour, protect sheet, locked cell, format cells.
    #[allow(clippy::type_complexity)]
    pub(crate) fn format_menu_entries(&self) -> Vec<(&'static str, &'static str, &'static str, bool, bool)> {
        let sep = ("", "", "", false, false);
        let locked = self.book.lock_structure;
        let protected = self.sheet().protected;
        vec![
            ("rowh-sub", ui::t!("ctx_row_height"), "", true, true),
            ("colw-sub", ui::t!("ctx_col_width"), "", true, true),
            sep,
            ("fm-hide", ui::t!("ctx_hide"), "", true, true),
            ("fm-show", ui::t!("ctx_show"), "", true, true),
            sep,
            ("fm-rename", ui::t!("tabm_rename"), "", !locked, false),
            ("fm-move", ui::t!("tabm_move_copy"), "", !locked, false),
            ("fm-tabcolor", ui::t!("tabm_tab_color"), "", true, false),
            ("fm-protect", if protected { ui::t!("unprotect_sheet") } else { ui::t!("tabm_protect") }, "", true, false),
            sep,
            ("fm-lock", ui::t!("fm_locked_cell"), "", true, false),
            sep,
            ("fm-cells", ui::t!("ctx_format_cells"), "", true, false),
        ]
    }

    /// The rows of a menu as `ui::menu` items: `(id, label, shortcut, enabled, has a submenu)`;
    /// an empty id and label is a divider.
    #[allow(clippy::type_complexity)]
    pub(crate) fn entries_to_items(
        &self,
        entries: &[(&'static str, &'static str, &'static str, bool, bool)],
    ) -> Vec<ui::menu::Item> {
        let mut items = Vec::new();
        for (id, label, hint, ready, is_sub) in entries {
            if id.is_empty() && label.is_empty() {
                items.push(ui::menu::Item::separator());
                continue;
            }
            if id.starts_with('#') {
                // A group heading (bold, not pressed)
                items.push(ui::menu::Item::heading(*label));
                continue;
            }
            let mut it = ui::menu::Item::new(*id, *label);
            if let Some(ic) = crate::view::menu_icon(id, false) {
                it = it.icon(ic);
            }
            if !hint.is_empty() {
                it = it.shortcut(*hint);
            }
            if !*ready {
                it = it.disabled();
            }
            if *id == "fm-tabcolor" {
                // The colour grid of Euro-Office's menu: the colour of the shown sheet's tab is on
                let cur = self.sheet().tab_color.as_deref().map(|h| h.trim_start_matches("FF").to_uppercase());
                it = it.palette(ui::menu::PaletteSub {
                    top: Some((ui::t!("pal_no_fill").into(), None)),
                    theme: self.book.theme.clone(),
                    recent: self.recent_colors.clone(),
                    selected: cur,
                    extra: Vec::new(),
                    labels: ui::palette::Labels {
                        theme: ui::t!("pal_theme_colours").into(),
                        standard: ui::t!("pal_standard_colours").into(),
                        recent: ui::t!("pal_recent_colours").into(),
                        more: ui::t!("pal_more_colours").into(),
                    },
                });
            } else if matches!(*id, "cfq-bar" | "cfq-scale" | "cfq-icons") {
                // The presets of Euro-Office are galleries of samples, not rows
                it = it.submenu(vec![ui::menu::Item::gallery(format!("{id}-g"), crate::cfdlg::gallery_groups(&id[4..]))]);
            } else if *is_sub {
                let subs = self.menu_sub_entries(id).into_iter().map(|(sid, sl, sr)| {
                    let x = ui::menu::Item::new(sid, sl);
                    if sr { x } else { x.disabled() }
                });
                it = it.submenu(subs.collect());
            }
            items.push(it);
        }
        items
    }

    /// The cell styles the gallery lists, in the order and the groups of Euro-Office's list: the
    /// styles the book has of its own first (Custom), then the 47 built-in ones (ECMA-376 18.8.7,
    /// `book::cellstyle`). A built-in style that the book defines itself (`cellStyles` of the
    /// file, matched by `builtinId` or by name) is listed once under the translated name with the
    /// definition of the file; its file name stays the key and the saved name.
    pub(crate) fn style_entries(&self) -> Vec<StyleEntry> {
        let book = &self.book;
        let defined: Vec<(&String, Option<u32>, &CellFormat)> = book
            .named_styles
            .iter()
            .map(|(n, id, f)| (n, *id, f))
            .chain(book.named_styles_new.iter().map(|(n, f)| (n, None, f)))
            .collect();
        let builtin_of = |n: &str, id: Option<u32>| {
            id.and_then(book::cellstyle::by_id).or_else(|| book::cellstyle::by_name(n))
        };
        let mut out: Vec<StyleEntry> = Vec::new();
        for (name, id, f) in &defined {
            if builtin_of(name, *id).is_some() || *name == "Normal" {
                continue;
            }
            out.push(StyleEntry { key: format!("book:{name}"), label: (*name).clone(), fmt: (*f).clone(), group: 5, name: (*name).clone() });
        }
        for b in book::cellstyle::all() {
            let mine = defined.iter().find(|(n, id, _)| builtin_of(n, *id).is_some_and(|x| x.id == b.id));
            let (key, fmt, name) = match mine {
                Some((n, _, f)) => (format!("book:{n}"), (*f).clone(), (*n).clone()),
                None => {
                    let mut f = b.fmt.clone();
                    book::theme::follow(&mut f, &book.theme);
                    (b.key.to_string(), f, b.name.to_string())
                }
            };
            out.push(StyleEntry { key, label: ui::tr(b.key).to_string(), fmt, group: b.group, name });
        }
        out
    }

    /// Gives the selected cells the gallery style `key`. The cells point to the style (they save
    /// as cells of that style, ECMA-376 18.8.45 `xfId`); a built-in style that the book does not
    /// have yet is added to it. A format set afterwards stays on top of the style.
    pub(crate) fn apply_style(&mut self, key: &str) {
        let Some(e) = self.style_entries().into_iter().find(|e| e.key == key) else { return };
        let mut f = e.fmt.clone();
        let normal = book::cellstyle::by_name(&e.name).is_some_and(|b| b.id == 0);
        if !normal {
            // The saved file lists the style when a cell points to it
            f.style = Some(e.name.clone());
        } else {
            f = CellFormat::default();
        }
        let label = e.label;
        self.fmt(|c| *c = f.clone());
        self.status = ui::tf!("cell_style_applied", label).into();
    }

    /// The cell styles gallery of the Home tab (Euro-Office: 3 x 2 samples of 105 x 22 px and
    /// the arrow that opens all of them). Returns the element and its width.
    pub(crate) fn cell_styles_gallery(
        &self,
        chrome: &ui::theme::Chrome,
        us: f32,
        cx: &mut Context<Self>,
    ) -> (AnyElement, f32) {
        let shape = ui::ribbonw::GalleryShape::CELL_STYLES;
        let entries = self.style_entries();
        let rgba = |v: u32| hex(&format!("{v:06X}"));
        let samples: Vec<ui::ribbonw::Sample> = entries
            .iter()
            .map(|e| ui::ribbonw::Sample {
                id: e.key.clone().into(),
                label: e.label.clone().into(),
                bg: e.fmt.fill.as_deref().map(hex),
                fg: e.fmt.color.as_deref().map(hex).unwrap_or(chrome.text),
                // Euro-Office draws the name at the size of the style, in px (11 pt is 14.67 px)
                size: e.fmt.size_c.map(|c| c as f32 / 100.0).unwrap_or(11.0).clamp(11.0, 18.0) * 4.0 / 3.0,
                bold: e.fmt.bold,
                border: None,
            })
            .collect();
        let looks: Vec<ui::ribbonw::SampleLook> = entries
            .iter()
            .map(|e| ui::ribbonw::SampleLook { italic: e.fmt.italic, underline: e.fmt.underline, font: None })
            .collect();
        // The lines of the edges of the style, as the sheet draws them
        let edges: Vec<ui::ribbonw::Edges> = entries
            .iter()
            .map(|e| {
                let b = &e.fmt.borders;
                let side = |x: book::Edge| {
                    x.on.then(|| {
                        let w = match x.style {
                            book::BStyle::Thick => 3.0,
                            book::BStyle::Double => 3.0,
                            book::BStyle::Medium => 2.0,
                            _ => 1.0,
                        };
                        (x.color.map(rgba).unwrap_or(chrome.text), w)
                    })
                };
                [side(b.top), side(b.bottom), side(b.left), side(b.right)]
            })
            .collect();
        let names = [
            ui::t!("cs_group_custom"),
            ui::t!("cs_group_good"),
            ui::t!("cs_group_model"),
            ui::t!("cs_group_titles"),
            ui::t!("cs_group_themed"),
            ui::t!("cs_group_number"),
        ];
        let mut groups: Vec<(gpui::SharedString, usize)> = Vec::new();
        for (g, name) in [(5u8, names[0]), (0, names[1]), (1, names[2]), (2, names[3]), (3, names[4]), (4, names[5])] {
            let n = entries.iter().filter(|e| e.group == g).count();
            if n > 0 {
                groups.push((name.into(), n));
            }
        }
        // The panel lists the book's own styles first: the samples follow that order
        let mut order: Vec<usize> = Vec::new();
        for g in [5u8, 0, 1, 2, 3, 4] {
            order.extend((0..entries.len()).filter(|i| entries[*i].group == g));
        }
        let samples: Vec<_> = order.iter().map(|i| samples[*i].clone()).collect();
        let looks: Vec<_> = order.iter().map(|i| looks[*i].clone()).collect();
        let edges: Vec<_> = order.iter().map(|i| edges[*i]).collect();
        let selected = self
            .sheet()
            .get(self.cursor)
            .and_then(|c| c.fmt.style.clone())
            .and_then(|n| entries.iter().find(|e| e.name == n))
            .map(|e| e.key.clone())
            .or_else(|| entries.iter().find(|e| e.name == "Normal").map(|e| e.key.clone()));
        let w = us * (shape.item_w * shape.cols as f32 + 2.0 * (shape.cols as f32 - 1.0) + 2.0 + 16.0);
        let el = ui::ribbonw::gallery_grouped(
            "styles",
            &samples,
            &looks,
            &edges,
            &groups,
            selected.as_deref(),
            shape,
            self.gallery_open,
            chrome,
            us,
            cx,
            |this: &mut Calc, id, _cx| {
                this.gallery_open = false;
                this.apply_style(id);
            },
            |this: &mut Calc, open, _cx| this.gallery_open = open,
        );
        (div().child(el).into_any_element(), w)
    }
}
