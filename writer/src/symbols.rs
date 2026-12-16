//! Euro-Office's "Symbol" window in the document editor (`SymbolTableDialog.js` with
//! `type: 1`, `modal: false`, `special: true`, `showShortcutKey: true`). It is a floating
//! window that the document does not wait for: the caret and the document keep working while it
//! is open, and it stays open after an insert. The drawing is `ui::symboldlg` and the model is
//! `face::symbols`; this file hosts them. Writer inserts a symbol with the font that the grid
//! (or the recent cell) shows; a special character takes the font of the text.
//!
//! The ribbon button opens the menu of the 25 quick symbols (`ui::symboldlg::quick_menu`); its
//! item "More symbols" opens this window.

use crate::*;
use face::symbols::{self, Ev, Move, Out, SymbolDlg};
use gpui::Context;
use std::rc::Rc;
use ui::scrollbar::BarState;
use ui::symboldlg::{codes_of, font_names, initial_font, Host};

/// Who has the keys: the document, the grid, or the field of the code
pub(crate) const F_DOC: u8 = 0;
pub(crate) const F_GRID: u8 = 1;
pub(crate) const F_CODE: u8 = 2;

pub(crate) struct SymWin {
    pub(crate) dlg: SymbolDlg,
    pub(crate) fonts: Vec<String>,
    pub(crate) bar: Rc<BarState>,
    pub(crate) focus: u8,
    /// The code field, the filter of an open drop-down, and what is typed while the grid has the keys
    pub(crate) code: Editor,
    pub(crate) filter: Editor,
    pub(crate) keys: Editor,
    /// A press somewhere else was seen; the keys go back to the document unless the window
    /// answers the same press
    pub(crate) pending_blur: bool,
    /// An insert is running: the edit it makes belongs to the document
    pub(crate) inserting: bool,
}

impl SymWin {
    /// Whether this window has the keys
    pub(crate) fn typing(&self) -> bool {
        self.focus != F_DOC && !self.inserting
    }

    /// The field that takes what is typed: the filter of an open drop-down, the code field, or
    /// the scratch field behind the grid
    pub(crate) fn editor_mut(&mut self) -> &mut Editor {
        if self.dlg.menu != 0 {
            &mut self.filter
        } else if self.focus == F_CODE {
            &mut self.code
        } else {
            &mut self.keys
        }
    }

    pub(crate) fn editor_ref(&self) -> &Editor {
        if self.dlg.menu != 0 {
            &self.filter
        } else if self.focus == F_CODE {
            &self.code
        } else {
            &self.keys
        }
    }
}

impl Writer {
    /// The keys go to the window (the grid or a field of it)
    pub(crate) fn sym_typing(&self) -> bool {
        self.sym.as_ref().is_some_and(|s| s.focus != F_DOC && !s.inserting)
    }

    /// Opens the window (a second call only gives it the keys). The font and the symbol come
    /// from the selection: its font and its first character; else from the latest recent
    /// symbol.
    pub(crate) fn open_symbol_window(&mut self) {
        self.open_list = None;
        if let Some(s) = self.sym.as_mut() {
            s.focus = F_GRID;
            return;
        }
        let lang = ui::language();
        let recents = symbols::load(symbols::Kind::Recent, "writer", &lang);
        let fonts = font_names();
        let sel = self.ed.selection();
        let first = self.ed.text().get(sel.clone()).and_then(|t| t.chars().next()).filter(|c| (*c as u32) > 0x1F);
        let sel_font = (!sel.is_empty()).then(|| self.doc.font_at(sel.clone())).flatten().filter(|f| fonts.contains(f));
        let font = sel_font.unwrap_or_else(|| initial_font(&recents, &fonts));
        let mut dlg = SymbolDlg::new(true, recents.clone());
        let keep = first.map(|c| c as u32).or_else(|| recents.first().filter(|r| r.font == font).map(|r| r.code));
        dlg.set_font(&font, &codes_of(&font), keep);
        dlg.keep_in_view(dlg.cols(), dlg.rows());
        let mut code = Editor::new(&dlg.code_field_text());
        let n = code.text().len();
        code.move_to(n, false);
        self.sym = Some(SymWin {
            dlg,
            fonts,
            bar: BarState::new(),
            focus: F_GRID,
            code,
            filter: Editor::new(""),
            keys: Editor::new(""),
            pending_blur: false,
            inserting: false,
        });
    }

    pub(crate) fn close_symbol_window(&mut self) {
        self.sym = None;
    }

    /// The ribbon button: the quick menu under it
    pub(crate) fn open_symbol_menu(&mut self) {
        self.sym_quick = symbols::load(symbols::Kind::Quick, "writer", &ui::language());
    }

    /// Inserts a symbol at the caret. A symbol of the grid or the quick menu takes its font; a
    /// special character (`font` empty) takes the font of the text. One step of undo.
    pub(crate) fn symbol_insert(&mut self, code: u32, font: &str, remember: bool) {
        let Some(ch) = char::from_u32(code) else { return };
        let s = ch.to_string();
        if let Some(w) = self.sym.as_mut() {
            w.inserting = true;
        }
        // One insert is one step of undo: the flag that says "this step took its checkpoint"
        // goes down before and after, as `run_cmd` does
        self.acted = false;
        self.checkpoint(false);
        if self.hf_edit.is_some() {
            self.hf_ed.insert(&s);
            self.on_edited();
        } else {
            self.ed.insert(&s);
            self.on_edited();
            if !font.is_empty() {
                // The inserted bytes are the ones just before the caret
                let at = self.ed.cursor();
                let sel = at.saturating_sub(s.len())..at;
                self.flush_target();
                self.doc.apply_font(sel, Some(font.to_string()));
                self.dirty = true;
                self.relayout_keep();
            }
        }
        self.acted = false;
        if let Some(w) = self.sym.as_mut() {
            w.inserting = false;
        }
        if remember {
            let (recent, quick) = symbols::remember("writer", &ui::language(), code, font);
            self.sym_quick = quick;
            if let Some(w) = self.sym.as_mut() {
                w.dlg.recents = recent;
            }
        }
        self.status = "".into();
    }

    /// The keys of the grid and of the special list. False when the key belongs to a field.
    pub(crate) fn symbol_key(&mut self, mv: Move) -> bool {
        let Some(w) = self.sym.as_mut().filter(|w| w.focus != F_DOC) else { return false };
        if w.focus == F_CODE && w.dlg.menu == 0 && matches!(mv, Move::Left | Move::Right | Move::Home | Move::End) {
            return false;
        }
        if w.dlg.menu != 0 {
            return true;
        }
        let (cols, rows) = (w.dlg.cols(), w.dlg.rows());
        if w.dlg.special_tab {
            w.dlg.special_key(mv);
        } else {
            w.dlg.key(mv, cols, rows);
            sync_code(w);
        }
        true
    }

    /// Enter: picks the first row of an open drop-down, else inserts. True when it was taken.
    pub(crate) fn symbol_enter(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(w) = self.sym.as_ref().filter(|w| w.focus != F_DOC) else { return false };
        let f = w.dlg.menu_filter.to_lowercase();
        let ev = match w.dlg.menu {
            1 => w.fonts.iter().find(|n| n.to_lowercase().contains(&f)).cloned().map(Ev::PickFont),
            2 => w
                .dlg
                .glyphs
                .blocks()
                .iter()
                .position(|&(b, _)| face::unicode_blocks::BLOCKS[b].2.to_lowercase().contains(&f))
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
        let Some(w) = self.sym.as_mut() else { return };
        if w.dlg.menu != 0 {
            w.dlg.menu_filter = w.filter.text().to_string();
            w.dlg.menu_top = 0;
        } else if w.focus == F_CODE {
            let t = w.code.text().to_string();
            w.dlg.type_hex(&t);
            w.dlg.keep_in_view(w.dlg.cols(), w.dlg.rows());
        } else {
            let typed = w.keys.text().to_string();
            w.keys = Editor::new("");
            for c in typed.chars() {
                w.dlg.type_char(c, w.dlg.cols(), w.dlg.rows());
            }
            sync_code(w);
        }
    }

    /// The window and the quick menu, drawn over the document
    pub(crate) fn symbol_panels(&mut self, dk: bool, cx: &mut Context<Self>) -> (Option<gpui::Div>, Option<gpui::Div>) {
        let c = self.rp_look(dk).c;
        let us = self.ui_scale;
        let menu = (self.open_list == Some("inssymbol")).then(|| {
            let (bx, by, _bw, bh) = self.btn_box.borrow().get("inssymbol").copied().unwrap_or((16.0, 8.0, 0.0, 0.0));
            let x = ui::combo::pop_x_w(bx, self.view_w_px, us * 170.0);
            div().absolute().left(px(x)).top(px(by + bh)).child(ui::symboldlg::quick_menu(&self.sym_quick, &c, us, cx))
        });
        if let Some(w) = self.sym.as_mut() {
            // A press elsewhere in the window took the keys back
            if w.pending_blur {
                w.pending_blur = false;
                w.focus = F_DOC;
            }
        }
        let win = self.sym.as_ref().map(|w| {
            let hex = with_caret(&w.code, w.focus == F_CODE && w.dlg.menu == 0);
            let filter = with_caret(&w.filter, true);
            let args = ui::symboldlg::Args { dlg: &w.dlg, hex, hex_focus: w.focus == F_CODE, filter, fonts: &w.fonts, c: &c, us, bar: &w.bar };
            let (dx, dy) = w.dlg.pos;
            let ww = us * w.dlg.w;
            let wh = us * w.dlg.h;
            let left = ((self.view_w_px - ww) / 2.0 + dx).max(0.0);
            let top = ((self.view_h_px - wh) / 2.0 + dy).max(0.0);
            div().absolute().left(px(left)).top(px(top)).child(ui::symboldlg::window(&args, cx))
        });
        (win, menu)
    }
}

/// The text of a field with the caret as a bar
fn with_caret(ed: &Editor, on: bool) -> String {
    let mut t = ed.text().to_string();
    if on {
        let at = ed.cursor().min(t.len());
        t.insert(at, '|');
    }
    t
}

fn sync_code(w: &mut SymWin) {
    let t = w.dlg.code_field_text();
    if w.code.text() != t {
        w.code = Editor::new(&t);
        let n = t.len();
        w.code.move_to(n, false);
    }
}

impl Host for Writer {
    fn sym_event(&mut self, ev: Ev, cx: &mut Context<Self>) {
        match ev {
            Ev::Quick(i) => {
                if let Some(r) = self.sym_quick.get(i).cloned() {
                    self.open_list = None;
                    self.symbol_insert(r.code, &r.font, true);
                }
                return;
            }
            Ev::More => {
                self.open_list = None;
                self.open_symbol_window();
                return;
            }
            _ => {}
        }
        let Some(w) = self.sym.as_mut() else { return };
        w.pending_blur = false;
        match &ev {
            Ev::Cell(..) | Ev::Special(..) | Ev::Tab(_) => w.focus = F_GRID,
            Ev::FocusCode => w.focus = F_CODE,
            Ev::OpenMenu(_) | Ev::PickFont(_) | Ev::PickRange(_) | Ev::Insert | Ev::ScrollTo(_) | Ev::ScrollRows(_) | Ev::MenuScroll(_) => {
                if w.focus == F_DOC {
                    w.focus = F_GRID;
                }
            }
            _ => {}
        }
        let out = w.dlg.apply(ev.clone(), &codes_of);
        match &ev {
            Ev::OpenMenu(_) => w.filter = Editor::new(""),
            Ev::PickFont(_) | Ev::PickRange(_) | Ev::Cell(..) => sync_code(w),
            _ => {}
        }
        match out {
            Out::Insert { code, font, remember } => {
                let font = font.unwrap_or_default();
                self.symbol_insert(code, &font, remember);
            }
            Out::Close => self.sym = None,
            Out::FocusCode | Out::Changed | Out::Nothing => {}
        }
        cx.notify();
    }
}
