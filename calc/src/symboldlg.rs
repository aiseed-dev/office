//! Euro-Office's "Symbol" window in the sheet editor (`SymbolTableDialog.js` with `type: 1`,
//! `special: true`, no shortcut column). The window is modal and stays open after an insert.
//! The drawing is `ui::symboldlg` and the model is `face::symbols`; this file hosts them: the
//! form with its text fields, the keys, and the insert into the cell editor.
//!
//! The cell editor holds plain text, so the font only changes how the grid is drawn: the
//! character is inserted without a font. The ribbon button opens the quick menu of the 25
//! symbols used last (`quick_menu`) and its item "More symbols" opens this window.

use crate::form::{with_caret, Form, FormData};
use crate::*;
use face::symbols::{self, Ev, Move, Out, SymbolDlg};
use gpui::{AnyElement, Context};
use ui::scrollbar::BarState;
use ui::symboldlg::Host;
use ui::theme::Chrome;

/// The text field of the code, the filter of an open drop-down, and a scratch field that
/// takes what is typed while the grid has the keys (a typed character jumps to it)
const E_CODE: usize = 0;
const E_FILTER: usize = 1;
const E_KEYS: usize = 2;
/// The slots of the focus: the grid or the code field
const F_GRID: usize = 0;
const F_CODE: usize = 1;

pub(crate) struct SymCalc {
    pub(crate) dlg: SymbolDlg,
    /// The families of the font combo
    pub(crate) fonts: Vec<String>,
    pub(crate) bar: Rc<BarState>,
}

impl SymCalc {
    pub(crate) fn editor_of(&self, slot: usize) -> usize {
        if self.dlg.menu != 0 {
            E_FILTER
        } else if slot == F_CODE {
            E_CODE
        } else {
            E_KEYS
        }
    }

    pub(crate) fn next_slot(&self, now: usize, _back: bool) -> usize {
        if now == F_GRID { F_CODE } else { F_GRID }
    }
}

/// The families the font combo lists: one entry per name, a regular face, sorted without case
pub(crate) fn font_names() -> Vec<String> {
    let mut v: Vec<String> = kumihan::font::list().iter().filter(|f| f.regular).map(|f| f.name.clone()).collect();
    v.sort_by_key(|n| n.to_lowercase());
    v.dedup();
    v
}

/// The cmap codes of a font by its name
pub(crate) fn codes_of(name: &str) -> Vec<u32> {
    kumihan::font::resolve(name).map(|f| kumihan::font::codepoints(f).to_vec()).unwrap_or_default()
}

/// The font the window starts with: the latest symbol's font, else Cambria Math, Asana-Math,
/// a font of the UI language (a Japanese machine rarely has Cambria Math), the first font
pub(crate) fn initial_font(recents: &[symbols::Recent], fonts: &[String]) -> String {
    if let Some(r) = recents.iter().find(|r| fonts.contains(&r.font)) {
        return r.font.clone();
    }
    let has = |n: &str| fonts.iter().any(|f| f == n);
    if ui::language() == "ja" {
        if let Some(f) = kumihan::font::default_family("ja") {
            return f.name.clone();
        }
    }
    ["Cambria Math", "Asana-Math"].iter().find(|n| has(n)).map(|n| n.to_string()).or_else(|| fonts.first().cloned()).unwrap_or_default()
}

impl Calc {
    /// The window of the symbols. Not while the cell is locked by the sheet's protection.
    pub(crate) fn open_symbol_dialog(&mut self) {
        self.close_menus();
        if self.cell_locked(self.cursor) {
            self.status = Self::protected_msg().into();
            return;
        }
        let lang = ui::language();
        let recents = symbols::load(symbols::Kind::Recent, "calc", &lang);
        let fonts = font_names();
        let font = initial_font(&recents, &fonts);
        let mut dlg = SymbolDlg::new(false, recents.clone());
        let keep = recents.first().filter(|r| r.font == font).map(|r| r.code);
        dlg.set_font(&font, &codes_of(&font), keep);
        dlg.keep_in_view(dlg.cols(), dlg.rows());
        let mut eds = vec![Editor::new(&dlg.code_field_text()), Editor::new(""), Editor::new("")];
        let n = eds[E_CODE].text().len();
        eds[E_CODE].move_to(n, false);
        self.form = Some(Form { eds, focus: F_GRID, data: FormData::Symbol(SymCalc { dlg, fonts, bar: BarState::new() }) });
    }

    /// A symbol goes into the cell editor at its end when the cell is not being edited. The
    /// text stays uncommitted until Enter. A symbol from the window or the menu goes to the
    /// front of the recent and quick lists, which are kept in settings.toml.
    pub(crate) fn symbol_insert(&mut self, code: u32, font: &str, remember: bool) {
        let Some(ch) = char::from_u32(code) else { return };
        if self.cell_locked(self.cursor) {
            self.status = Self::protected_msg().into();
            return;
        }
        if !self.editing() {
            let n = self.input.text().len();
            self.input.move_to(n, false);
        }
        let s = ch.to_string();
        self.input.insert(&s);
        self.dirty = true;
        if remember {
            let (recent, quick) = symbols::remember("calc", &ui::language(), code, font);
            self.sym_quick = quick;
            if let Some(Form { data: FormData::Symbol(d), .. }) = self.form.as_mut() {
                d.dlg.recents = recent;
            }
        }
        self.status = ui::tf!("inserted_enter_commits", s).into();
    }

    /// The ribbon button: the quick menu under it
    pub(crate) fn open_symbol_menu(&mut self) {
        let at = self.pop_anchor();
        self.sym_quick = symbols::load(symbols::Kind::Quick, "calc", &ui::language());
        self.sym_menu = Some(at);
    }

    pub(crate) fn symbol_menu_view(&self, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (x, y) = self.sym_menu?;
        let menu = ui::symboldlg::quick_menu(&self.sym_quick, ch, us, cx);
        let x = x.min(self.view_w_px - us * 170.0).max(0.0);
        Some(div().absolute().left(px(x)).top(px(y)).child(menu).into_any_element())
    }

    /// The keys of the grid and of the special list. False when the key belongs to the field.
    pub(crate) fn symbol_key(&mut self, mv: Move) -> bool {
        let Some(Form { eds, focus, data: FormData::Symbol(d), .. }) = self.form.as_mut() else { return false };
        // In the code field the caret keys edit the field; Up and Down always move the grid
        if *focus == F_CODE && d.dlg.menu == 0 && matches!(mv, Move::Left | Move::Right | Move::Home | Move::End) {
            return false;
        }
        if d.dlg.menu != 0 {
            return true;
        }
        let (cols, rows) = (d.dlg.cols(), d.dlg.rows());
        if d.dlg.special_tab {
            d.dlg.special_key(mv);
        } else {
            d.dlg.key(mv, cols, rows);
            sync_code(&d.dlg, eds);
        }
        true
    }

    /// Enter: picks the first row of an open drop-down, else inserts
    pub(crate) fn symbol_enter(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(Form { data: FormData::Symbol(d), .. }) = self.form.as_ref() else { return false };
        let ev = match d.dlg.menu {
            1 => d.fonts.iter().find(|n| n.to_lowercase().contains(&d.dlg.menu_filter.to_lowercase())).cloned().map(Ev::PickFont),
            2 => d
                .dlg
                .glyphs
                .blocks()
                .iter()
                .position(|&(b, _)| face::unicode_blocks::BLOCKS[b].2.to_lowercase().contains(&d.dlg.menu_filter.to_lowercase()))
                .map(Ev::PickRange),
            _ => Some(Ev::Insert),
        };
        if let Some(ev) = ev {
            self.sym_event(ev, cx);
        }
        true
    }

    /// Typing: the filter of a drop-down, the code field, or a character to jump to
    pub(crate) fn symbol_edited(&mut self) {
        let Some(Form { eds, focus, data: FormData::Symbol(d), .. }) = self.form.as_mut() else { return };
        if d.dlg.menu != 0 {
            d.dlg.menu_filter = eds[E_FILTER].text().to_string();
            d.dlg.menu_top = 0;
        } else if *focus == F_CODE {
            let t = eds[E_CODE].text().to_string();
            d.dlg.type_hex(&t);
            d.dlg.keep_in_view(d.dlg.cols(), d.dlg.rows());
        } else {
            let typed = eds[E_KEYS].text().to_string();
            eds[E_KEYS] = Editor::new("");
            for c in typed.chars() {
                d.dlg.type_char(c, d.dlg.cols(), d.dlg.rows());
            }
            sync_code(&d.dlg, eds);
        }
    }

    pub(crate) fn symbol_view(&self, d: &SymCalc, f: &Form, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let hex = with_caret(&f.eds[E_CODE], f.focus == F_CODE && d.dlg.menu == 0);
        let filter = with_caret(&f.eds[E_FILTER], true);
        let args = ui::symboldlg::Args { dlg: &d.dlg, hex, hex_focus: f.focus == F_CODE, filter, fonts: &d.fonts, c: ch, us, bar: &d.bar };
        let (dx, dy) = d.dlg.pos;
        crate::dlg::overlay()
            .child(div().relative().left(px(dx)).top(px(dy)).child(ui::symboldlg::window(&args, cx)))
            .into_any_element()
    }
}

/// The code field shows the selected code
fn sync_code(dlg: &SymbolDlg, eds: &mut [Editor]) {
    let t = dlg.code_field_text();
    if eds[E_CODE].text() != t {
        eds[E_CODE] = Editor::new(&t);
        let n = t.len();
        eds[E_CODE].move_to(n, false);
    }
}

impl Host for Calc {
    fn sym_event(&mut self, ev: Ev, cx: &mut Context<Self>) {
        match ev {
            Ev::Quick(i) => {
                if let Some(r) = self.sym_quick.get(i).cloned() {
                    self.sym_menu = None;
                    self.symbol_insert(r.code, &r.font, true);
                }
                return;
            }
            Ev::More => {
                self.sym_menu = None;
                self.open_symbol_dialog();
                return;
            }
            _ => {}
        }
        let Some(Form { eds, focus, data: FormData::Symbol(d), .. }) = self.form.as_mut() else { return };
        match &ev {
            Ev::Cell(..) | Ev::Special(..) | Ev::Tab(_) => *focus = F_GRID,
            Ev::FocusCode => *focus = F_CODE,
            _ => {}
        }
        let out = d.dlg.apply(ev.clone(), &codes_of);
        match &ev {
            // A drop-down opens with an empty filter
            Ev::OpenMenu(_) => eds[E_FILTER] = Editor::new(""),
            Ev::PickFont(_) | Ev::PickRange(_) | Ev::Cell(..) => sync_code(&d.dlg, eds),
            _ => {}
        }
        match out {
            Out::Insert { code, font, remember } => {
                let font = font.unwrap_or_default();
                self.symbol_insert(code, &font, remember);
            }
            Out::Close => self.form = None,
            Out::FocusCode | Out::Changed | Out::Nothing => {}
        }
        cx.notify();
    }
}
