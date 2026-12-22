//! The one place the dialogs of Euro-Office's kind hang on: a dialog is a [`Form`] with the
//! text fields it owns, the field that has the keys, and its own state in [`FormData`]. The
//! keys (typing, Backspace, Delete, the arrows, Tab, Enter, Esc) are routed here once, so a new
//! dialog only draws itself and says what OK does.

use crate::*;
use gpui::{div, prelude::*, px, AnyElement, Context, SharedString};
use ui::theme::Chrome;

/// What kind of dialog is open and its state.
pub(crate) enum FormData {
    NumFmt(crate::numdlg::NumFmtDlg),
    Custom(crate::filt::CustomFilterDlg),
    Top10(crate::filt::Top10Dlg),
    CfEdit(crate::cfdlg::CfEdit),
    CfManager(crate::cfdlg::CfManager),
    NameMgr(crate::namedlg::NameMgr),
    NameEdit(crate::namedlg::NameEdit),
    NamePaste(crate::namedlg::NamePaste),
    Margins(crate::margdlg::MarginsDlg),
    Link(crate::linkdlg::LinkDlg),
    Dedup(crate::linkdlg::DedupDlg),
    MoveCopy(crate::movedlg::MoveCopy),
    PageSetup(crate::printdlg::PageSetup),
    HeaderFooter(crate::printdlg::HeaderFooter),
    PasteSpecial(crate::pastedlg::PasteDlg),
    Color(crate::colordlg::ColorDlg),
    Protect(crate::protdlg::ProtDlg),
    Symbol(crate::symboldlg::SymCalc),
    NewFormat(crate::format_ui::NewFormat),
    Phonetic(crate::phoneticdlg::PhoneticDlg),
    Series(crate::seriesdlg::SeriesDlg),
    Subtotal(crate::subtotal::SubtotalDlg),
    Group(crate::groupdlg::GroupDlg),
    TextCol(crate::textcoldlg::TextColDlg),
    CreateTable(crate::tblfmt::CreateTableDlg),
    /// The question before a sheet is deleted (the sheet's number)
    DeleteSheet(usize),
}

/// An open dialog.
pub(crate) struct Form {
    /// The text fields of the dialog. The last one takes the keys when the focus is on
    /// something that is not a text field, so that typing there does nothing.
    pub(crate) eds: Vec<Editor>,
    /// The element with the keys; the dialog says which text field it is (see
    /// [`Form::focused_ed`])
    pub(crate) focus: usize,
    pub(crate) data: FormData,
}

impl Form {
    /// Index in `eds` of the text field the focus is on.
    pub(crate) fn focused_ed(&self) -> usize {
        match &self.data {
            FormData::NumFmt(d) => d.editor_of(self.focus).min(self.eds.len() - 1),
            FormData::Custom(d) => d.editor_of(self.focus).min(self.eds.len() - 1),
            FormData::Top10(d) => d.editor_of(self.focus).min(self.eds.len() - 1),
            FormData::CfEdit(d) => d.editor_of(self.focus).min(self.eds.len() - 1),
            FormData::NameEdit(d) => d.editor_of(self.focus).min(self.eds.len() - 1),
            FormData::Link(d) => d.editor_of(self.focus).min(self.eds.len() - 1),
            FormData::Margins(d) => d.editor_of(self.focus).min(self.eds.len() - 1),
            FormData::PageSetup(d) => d.editor_of(self.focus).min(self.eds.len() - 1),
            FormData::HeaderFooter(d) => d.editor_of(self.focus).min(self.eds.len() - 1),
            FormData::Color(d) => d.editor_of(self.focus).min(self.eds.len() - 1),
            FormData::Protect(d) => d.editor_of(self.focus).min(self.eds.len() - 1),
            FormData::Symbol(d) => d.editor_of(self.focus).min(self.eds.len() - 1),
            FormData::NewFormat(d) => d.editor_of(self.focus).min(self.eds.len() - 1),
            FormData::Series(d) => d.editor_of(self.focus).min(self.eds.len() - 1),
            FormData::TextCol(d) => d.editor_of(self.focus).min(self.eds.len() - 1),
            FormData::CreateTable(d) => d.editor_of(self.focus).min(self.eds.len() - 1),
            FormData::DeleteSheet(_) | FormData::Dedup(_) | FormData::MoveCopy(_) | FormData::CfManager(_) | FormData::NameMgr(_) | FormData::NamePaste(_) | FormData::PasteSpecial(_) | FormData::Phonetic(_) | FormData::Subtotal(_) | FormData::Group(_) => 0,
        }
    }

    /// The open drop-down list of the dialog (0 when none).
    pub(crate) fn menu_mut(&mut self) -> Option<&mut u8> {
        match &mut self.data {
            FormData::NumFmt(d) => Some(&mut d.menu),
            FormData::Custom(d) => Some(&mut d.menu),
            FormData::Top10(d) => Some(&mut d.menu),
            FormData::CfEdit(d) => Some(&mut d.menu),
            FormData::CfManager(d) => Some(&mut d.menu),
            FormData::NameEdit(d) => Some(&mut d.menu),
            FormData::Link(d) => Some(&mut d.menu),
            FormData::PageSetup(d) => Some(&mut d.menu),
            FormData::Symbol(d) => Some(&mut d.dlg.menu),
            FormData::Series(d) => Some(&mut d.menu),
            FormData::Subtotal(d) => Some(&mut d.menu),
            FormData::Group(_) => None,
            FormData::TextCol(d) => Some(&mut d.menu),
            FormData::CreateTable(_) => None,
            FormData::HeaderFooter(_) | FormData::Color(_) | FormData::Margins(_) | FormData::Protect(_) | FormData::NewFormat(_) => None,
            FormData::NameMgr(_) | FormData::NamePaste(_) | FormData::DeleteSheet(_) | FormData::Dedup(_) | FormData::MoveCopy(_) | FormData::PasteSpecial(_) | FormData::Phonetic(_) => None,
        }
    }
}

/// A label above a control (Euro-Office's `label.header`: bold).
pub(crate) fn header(ch: &Chrome, us: f32, text: impl Into<SharedString>) -> gpui::Div {
    div().h(px(us * 16.0)).flex().items_center().text_size(px(us * 11.0))
        .font_weight(gpui::FontWeight::BOLD).text_color(ch.text).child(text.into())
}

/// The text of a field, with the caret drawn as a bar when the field has the keys.
pub(crate) fn with_caret(ed: &Editor, on: bool) -> String {
    let mut t = ed.text().to_string();
    if on {
        let at = ed.cursor().min(t.len());
        t.insert(at, '|');
    }
    t
}

impl Calc {
    pub(crate) fn form_editor(&mut self) -> Option<&mut Editor> {
        let f = self.form.as_mut()?;
        let i = f.focused_ed();
        f.eds.get_mut(i)
    }

    /// The editor behind the keys while a form is open.
    pub(crate) fn form_editor_ref(&self) -> Option<&Editor> {
        let f = self.form.as_ref()?;
        f.eds.get(f.focused_ed())
    }

    /// The text of a field changed.
    pub(crate) fn form_edited(&mut self) {
        if matches!(self.form, Some(Form { data: FormData::Symbol(_), .. })) {
            self.symbol_edited();
            return;
        }
        let Some(f) = self.form.as_mut() else { return };
        let i = f.focused_ed();
        match &mut f.data {
            FormData::NumFmt(d) => d.edited(&mut f.eds, i),
            FormData::Top10(d) => d.edited(&mut f.eds, i),
            FormData::TextCol(d) => {
                // Typing in the field of Other checks it
                if i == 0 && !d.adv {
                    d.other = !f.eds[0].text().is_empty();
                }
            }
            FormData::Color(d) => d.edited(&mut f.eds, i),
            FormData::CfManager(m) => {
                // Typing goes to the range only once its box has been pressed
                if m.range_edit {
                    let t = f.eds[0].text().to_string();
                    m.range_edited(&t);
                } else {
                    m.sync_range(&mut f.eds);
                }
            }
            _ => {}
        }
    }

    /// Enter: closes the list that is open, else OK.
    pub(crate) fn form_enter(&mut self, cx: &mut Context<Self>) {
        // The Symbol window stays open after an insert
        if self.symbol_enter(cx) {
            return;
        }
        if let Some(f) = self.form.as_mut() {
            if let Some(m) = f.menu_mut().filter(|m| **m != 0) {
                *m = 0;
                return;
            }
        }
        self.form_ok(cx);
    }

    /// Esc: closes the list that is open, else the dialog.
    pub(crate) fn form_esc(&mut self) {
        if let Some(f) = self.form.as_mut() {
            if let Some(m) = f.menu_mut().filter(|m| **m != 0) {
                *m = 0;
                return;
            }
        }
        self.form_cancel();
    }

    /// Cancel: closes the dialog. A rule editor opened from the manager gives the manager back.
    pub(crate) fn form_cancel(&mut self) {
        // Cancel of the Advanced window of Text to Columns gives the settings back
        if let Some(Form { data: FormData::TextCol(d), eds, focus }) = self.form.as_mut() {
            if d.adv {
                if let Some((q, dec, th)) = d.saved.take() {
                    d.qualifier = q;
                    eds[1] = Editor::new(&dec);
                    eds[2] = Editor::new(&th);
                }
                d.adv = false;
                d.menu = 0;
                *focus = 0;
                return;
            }
        }
        match self.form.take() {
            Some(Form { data: FormData::CfEdit(d), .. }) => self.cf_edit_cancel(d),
            Some(Form { data: FormData::NameEdit(d), .. }) => self.name_edit_cancel(d),
            Some(Form { data: FormData::HeaderFooter(d), .. }) => self.back_to_setup(d.parent),
            // The colour window opened from the rule window gives it back
            Some(Form { data: FormData::Color(d), .. }) => {
                if let Some(b) = d.back {
                    let (mut f, _) = *b;
                    if let FormData::CfEdit(e) = &mut f.data {
                        e.menu = 0;
                    }
                    self.form = Some(f);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn form_tab(&mut self, back: bool) {
        let Some(f) = self.form.as_mut() else { return };
        match &mut f.data {
            FormData::NumFmt(d) => {
                d.menu = 0;
                f.focus = d.next_slot(f.focus, back);
            }
            FormData::Custom(d) => {
                d.menu = 0;
                f.focus = d.next_slot(f.focus, back);
            }
            FormData::Top10(d) => {
                d.menu = 0;
                f.focus = d.next_slot(f.focus, back);
            }
            FormData::CfEdit(d) => {
                d.menu = 0;
                f.focus = d.next_slot(f.focus, back);
            }
            FormData::NameEdit(d) => f.focus = d.next_slot(f.focus, back),
            FormData::Link(d) => {
                d.menu = 0;
                f.focus = d.next_slot(f.focus, back);
            }
            FormData::PageSetup(d) => {
                d.menu = 0;
                f.focus = d.next_slot(f.focus, back);
            }
            FormData::HeaderFooter(d) => f.focus = d.next_slot(f.focus, back),
            FormData::Margins(d) => f.focus = d.next_slot(f.focus, back),
            FormData::Color(d) => f.focus = d.next_slot(f.focus, back),
            FormData::Protect(d) => f.focus = d.next_slot(f.focus, back),
            FormData::Symbol(d) => f.focus = d.next_slot(f.focus, back),
            FormData::NewFormat(_) | FormData::CreateTable(_) => {}
            FormData::Series(d) => f.focus = d.next_slot(f.focus, back),
            FormData::TextCol(d) => {
                d.menu = 0;
                f.focus = d.next_slot(f.focus);
            }
            FormData::CfManager(_) | FormData::NameMgr(_) | FormData::NamePaste(_) | FormData::DeleteSheet(_) | FormData::Dedup(_) | FormData::MoveCopy(_) | FormData::PasteSpecial(_) | FormData::Phonetic(_) | FormData::Subtotal(_) | FormData::Group(_) => {}
        }
    }

    /// Up and Down.
    pub(crate) fn form_updown(&mut self, down: bool) {
        if self.symbol_key(if down { face::symbols::Move::Down } else { face::symbols::Move::Up }) {
            return;
        }
        let sheets = self.book.sheets.len();
        let Some(f) = self.form.as_mut() else { return };
        match &mut f.data {
            FormData::NumFmt(d) => d.step(f.focus, down, &mut f.eds),
            FormData::Custom(d) => d.step(f.focus, down),
            FormData::Top10(d) => d.step(f.focus, down, &mut f.eds),
            FormData::CfEdit(d) => d.step(f.focus, down, &mut f.eds),
            FormData::CfManager(d) => d.step(down),
            FormData::NameMgr(d) => d.step(down),
            FormData::NamePaste(d) => d.step(down),
            FormData::Dedup(d) => d.step(down),
            FormData::MoveCopy(d) => d.step(down, sheets),
            FormData::PageSetup(d) => d.step(f.focus, down),
            FormData::HeaderFooter(_) => {}
            FormData::Margins(d) => d.step(f.focus, down, &mut f.eds),
            FormData::PasteSpecial(d) => d.step(down),
            FormData::DeleteSheet(_) | FormData::Protect(_) | FormData::Symbol(_) | FormData::NewFormat(_) | FormData::Phonetic(_) | FormData::Series(_) | FormData::Subtotal(_) | FormData::Group(_) | FormData::TextCol(_) | FormData::CreateTable(_) => {}
            FormData::Color(d) => d.step(f.focus, down, &mut f.eds),
            FormData::Link(d) => d.step(f.focus, down, sheets),
            FormData::NameEdit(d) => d.step(f.focus, down, sheets),
        }
    }

    pub(crate) fn form_ok(&mut self, cx: &mut Context<Self>) {
        // A hyperlink needs an address: OK is dimmed and Enter does nothing while it is empty
        if let Some(Form { data: FormData::Link(d), eds, .. }) = self.form.as_ref() {
            if !d.internal && eds[0].text().trim().is_empty() {
                return;
            }
        }
        // A new format needs a name the folder does not have yet: OK is dimmed and Enter does
        // nothing until then
        if let Some(Form { data: FormData::NewFormat(_), eds, .. }) = self.form.as_ref() {
            let typed = eds[0].text().to_string();
            if typed.trim().is_empty() || self.fmt_name_taken(&typed) {
                return;
            }
        }
        // OK of the Advanced window of Text to Columns goes back to the main window
        if let Some(Form { data: FormData::TextCol(d), focus, .. }) = self.form.as_mut() {
            if d.adv {
                d.adv = false;
                d.menu = 0;
                d.saved = None;
                *focus = 0;
                return;
            }
        }
        let Some(f) = self.form.take() else { return };
        match f.data {
            FormData::NewFormat(_) => {
                let name = f.eds[0].text().to_string();
                self.fmt_new_apply(&name);
            }
            FormData::NumFmt(d) => self.numfmt_ok(d, f.eds, cx),
            FormData::Custom(d) => self.custom_filter_ok(d, f.eds),
            FormData::Top10(d) => self.top10_ok(d, f.eds),
            FormData::CfEdit(d) => self.cf_edit_ok(d, f.eds),
            FormData::CfManager(d) => self.cf_manager_ok(d),
            FormData::NameMgr(_) => {}
            FormData::NameEdit(d) => self.name_edit_ok(d, f.eds),
            FormData::NamePaste(d) => self.name_paste_ok(d),
            FormData::Link(d) => self.link_ok(d, f.eds),
            FormData::Dedup(d) => self.dedup_ok(d, f.eds),
            FormData::MoveCopy(d) => self.move_copy_ok(d),
            FormData::DeleteSheet(t) => self.delete_sheet_ok(t),
            FormData::PageSetup(d) => self.page_setup_ok(d, f.eds),
            FormData::HeaderFooter(d) => self.header_footer_ok(d, f.eds),
            FormData::Margins(d) => self.margins_ok(d, f.eds),
            FormData::PasteSpecial(d) => self.paste_special_ok(d, cx),
            FormData::Color(d) => self.color_dlg_ok(d, f.eds, cx),
            FormData::Protect(d) => self.protect_ok(d, f.eds),
            FormData::Phonetic(d) => self.phonetic_dlg_ok(d),
            FormData::Series(d) => self.series_ok(d, f.eds, cx),
            FormData::Subtotal(d) => self.subtotal_ok(d),
            FormData::Group(d) => self.group_ok(d),
            FormData::TextCol(d) => self.text_col_ok(d, f.eds),
            FormData::CreateTable(d) => self.create_table_ok(d, f.eds),
            // OK does not close it: Enter inserts (see `symbol_enter`)
            FormData::Symbol(_) => {}
        }
        // The Print page shows the page setup that was just set
        if self.file_view == 6 && self.print.is_some() && self.tab == 0 {
            self.print_rebuild();
        }
    }

    pub(crate) fn form_view(&self, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.form.as_ref()?;
        match &f.data {
            FormData::NumFmt(d) => Some(self.numfmt_view(d, f, ch, us, cx)),
            FormData::Custom(d) => Some(self.custom_filter_view(d, f, ch, us, cx)),
            FormData::Top10(d) => Some(self.top10_view(d, f, ch, us, cx)),
            FormData::CfEdit(d) => Some(self.cf_edit_view(d, f, ch, us, cx)),
            FormData::CfManager(d) => Some(self.cf_manager_view(d, f, ch, us, cx)),
            FormData::NameMgr(d) => Some(self.name_manager_view(d, ch, us, cx)),
            FormData::NameEdit(d) => Some(self.name_edit_view(d, f, ch, us, cx)),
            FormData::NamePaste(d) => Some(self.name_paste_view(d, ch, us, cx)),
            FormData::Link(d) => Some(self.link_view(d, f, ch, us, cx)),
            FormData::Dedup(d) => Some(self.dedup_view(d, ch, us, cx)),
            FormData::MoveCopy(d) => Some(self.move_copy_view(d, ch, us, cx)),
            FormData::DeleteSheet(_) => Some(self.delete_sheet_view(ch, us, cx)),
            FormData::PageSetup(d) => Some(self.page_setup_view(d, f, ch, us, cx)),
            FormData::HeaderFooter(_) => Some(self.header_footer_view(f, ch, us, cx)),
            FormData::Margins(d) => Some(self.margins_view(d, f, ch, us, cx)),
            FormData::PasteSpecial(d) => Some(self.paste_special_view(d, ch, us, cx)),
            FormData::Color(d) => Some(self.color_dlg_view(d, f, ch, us, cx)),
            FormData::Protect(d) => Some(self.protect_view(d, f, ch, us, cx)),
            FormData::Symbol(d) => Some(self.symbol_view(d, f, ch, us, cx)),
            FormData::NewFormat(_) => Some(self.new_format_view(f, ch, us, cx)),
            FormData::Phonetic(d) => Some(self.phonetic_dlg_view(d, ch, us, cx)),
            FormData::Series(d) => Some(self.series_view(d, f, ch, us, cx)),
            FormData::Subtotal(d) => Some(self.subtotal_view(d, ch, us, cx)),
            FormData::Group(d) => Some(self.group_view(d, ch, us, cx)),
            FormData::TextCol(d) => Some(self.text_col_view(d, f, ch, us, cx)),
            FormData::CreateTable(d) => Some(self.create_table_view(d, f, ch, us, cx)),
        }
    }
}

/// A list with a border and rows that can be picked, as Euro-Office's list views are. Only
/// the `rows` rows from `top` are drawn; the wheel moves `top`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn list_box(
    ch: &Chrome,
    us: f32,
    id: &'static str,
    items: &[String],
    sel: Option<usize>,
    top: usize,
    rows: usize,
    row_h: f32,
    focused: bool,
    cx: &mut Context<Calc>,
    on_pick: impl Fn(&mut Calc, usize) + Clone + 'static,
    on_wheel: impl Fn(&mut Calc, bool) + 'static,
) -> gpui::Stateful<gpui::Div> {
    let ch = *ch;
    let mut b = div().id(id).w_full().h(px(us * (row_h * rows as f32 + 2.0)))
        .flex().flex_col().overflow_hidden()
        .bg(ch.toolbar).border_1()
        .border_color(if focused { ch.input_focus } else { ch.control_border })
        .rounded(px(4.0)).text_size(px(us * 11.0)).text_color(ch.text);
    for (i, t) in items.iter().enumerate().skip(top).take(rows) {
        let on = sel == Some(i);
        let pick = on_pick.clone();
        let hover = ch.hover;
        b = b.child(
            div().id(SharedString::from(format!("{id}-{i}"))).h(px(us * row_h)).px(px(us * 6.0))
                .flex().items_center().flex_none().whitespace_nowrap().overflow_hidden().cursor_pointer()
                .border_b_1().border_color(ch.divider)
                .when(on, |d| d.bg(ch.pressed))
                .when(!on, |d| d.hover(move |s| s.bg(hover)))
                .child(SharedString::from(t.clone()))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    pick(this, i);
                    cx.notify();
                })),
        );
    }
    b.on_scroll_wheel(cx.listener(move |this, ev: &gpui::ScrollWheelEvent, _, cx| {
        let (_, dy) = ui::scrollbar::wheel(ev, 1.0);
        if dy != 0.0 {
            on_wheel(this, dy > 0.0);
            cx.notify();
        }
    }))
}

/// Keeps the selected row inside the rows that show.
pub(crate) fn keep_in_view(top: &mut usize, sel: usize, rows: usize) {
    if sel < *top {
        *top = sel;
    } else if sel >= *top + rows {
        *top = sel + 1 - rows;
    }
}

/// The window of a dialog: the header with the title and the close mark, the body, OK and
/// Cancel, and the open list over it. The body is built by the dialog.
pub(crate) fn dialog(
    ch: &Chrome,
    us: f32,
    width: f32,
    title: &'static str,
    cx: &mut Context<Calc>,
    body: gpui::Div,
    overlay: Option<AnyElement>,
) -> AnyElement {
    dialog_ok(ch, us, width, title, cx, body, overlay, true)
}

/// [`dialog`] whose OK button is dimmed and does nothing while `ok_on` is false.
#[allow(clippy::too_many_arguments)]
pub(crate) fn dialog_ok(
    ch: &Chrome,
    us: f32,
    width: f32,
    title: &'static str,
    cx: &mut Context<Calc>,
    body: gpui::Div,
    overlay: Option<AnyElement>,
    ok_on: bool,
) -> AnyElement {
    dialog_labelled(ch, us, width, title, ui::t!("ok"), cx, body, overlay, ok_on)
}

/// [`dialog_ok`] with a word of its own on the OK button (Euro-Office's "Protect").
#[allow(clippy::too_many_arguments)]
pub(crate) fn dialog_labelled(
    ch: &Chrome,
    us: f32,
    width: f32,
    title: &'static str,
    ok_label: &'static str,
    cx: &mut Context<Calc>,
    body: gpui::Div,
    overlay: Option<AnyElement>,
    ok_on: bool,
) -> AnyElement {
    dialog_full(ch, us, width, title, ok_label, cx, body, overlay, ok_on, false)
}

/// [`dialog`] of an Euro-Office advanced settings window (the Format Cells dialog): a thin
/// line stands between the content and the buttons, with 15 px above and below the buttons.
pub(crate) fn dialog_separated(
    ch: &Chrome,
    us: f32,
    width: f32,
    title: &'static str,
    cx: &mut Context<Calc>,
    body: gpui::Div,
    overlay: Option<AnyElement>,
) -> AnyElement {
    dialog_full(ch, us, width, title, ui::t!("ok"), cx, body, overlay, true, true)
}

#[allow(clippy::too_many_arguments)]
fn dialog_full(
    ch: &Chrome,
    us: f32,
    width: f32,
    title: &'static str,
    ok_label: &'static str,
    cx: &mut Context<Calc>,
    body: gpui::Div,
    overlay: Option<AnyElement>,
    ok_on: bool,
    separated: bool,
) -> AnyElement {
    let ch = *ch;
    let close_x = div().id("frm-x").on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
        cx.stop_propagation();
        this.form_cancel();
        cx.notify();
    }));
    let ok = if ok_on {
        crate::dlg::primary(&ch, us, "frm-ok", ok_label).on_mouse_down(gpui::MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.form_ok(cx);
                cx.notify();
            }))
    } else {
        crate::dlg::primary_look(&ch, us, "frm-ok", ok_label).opacity(ch.disabled_opacity).cursor_default()
    };
    let cancel = crate::dlg::plain(&ch, us, "frm-cancel", ui::t!("cancel")).on_mouse_down(gpui::MouseButton::Left,
        cx.listener(|this, _, _, cx| {
            cx.stop_propagation();
            this.form_cancel();
            cx.notify();
        }));
    crate::dlg::overlay()
        .child(crate::dlg::frame(&ch, us, width, title, close_x).relative()
            .child(body)
            .child(if separated {
                crate::dlg::footer_separated(&ch, us, ok, cancel)
            } else {
                crate::dlg::footer(us, ok, cancel)
            })
            .children(overlay))
        .into_any_element()
}
