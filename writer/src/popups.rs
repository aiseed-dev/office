//! Drop-downs and panels that float over the page: closing on an outside press or Esc, and
//! keeping one open at a time (Euro-Office closes the old one when another opens).

use crate::Writer;
use gpui::Context;

/// Which drop-downs are open.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) struct PopState {
    list: Option<&'static str>,
    gallery: bool,
    more: bool,
    combo: Option<&'static str>,
    zoom: bool,
    wc: bool,
    form: bool,
}

impl PopState {
    fn any(&self) -> bool {
        self.list.is_some() || self.gallery || self.more || self.combo.is_some() || self.zoom || self.wc || self.form
    }
}

impl Writer {
    fn pop_state(&self) -> PopState {
        PopState {
            list: self.open_list,
            gallery: self.gallery_open,
            more: self.more_open,
            combo: self.rp_combo,
            zoom: self.zoom_menu_open,
            wc: self.wc_open,
            form: self.form_pop.is_some(),
        }
    }

    fn pop_set(&mut self, st: PopState) {
        if st.list.is_none() && self.open_list.is_some() {
            self.font_filter = None;
            self.pick_sel = 0;
        }
        self.open_list = st.list;
        self.gallery_open = st.gallery;
        self.more_open = st.more;
        self.rp_combo = st.combo;
        self.zoom_menu_open = st.zoom;
        self.wc_open = st.wc;
        if !st.form {
            self.form_pop = None;
        }
    }

    /// Closes every drop-down; true when one was open.
    pub(crate) fn popups_close_all(&mut self) -> bool {
        let was = self.pop_state().any();
        if was {
            self.pop_set(PopState::default());
        }
        was
    }

    /// Capture phase of a press: remember what is open.
    pub(crate) fn popups_note_press(&mut self) {
        // A press anywhere takes the keys from the Symbol window unless the window answers it
        if let Some(w) = self.sym.as_mut() {
            w.pending_blur = true;
        }
        let st = self.pop_state();
        self.pop_press = st.any().then_some(st);
    }

    /// Bubble phase of a press nobody handled: close what was open at the press.
    pub(crate) fn popups_press_outside(&mut self, cx: &mut Context<Self>) {
        if let Some(st) = self.pop_press.take() {
            if st == self.pop_state() {
                self.pop_set(PopState::default());
                cx.notify();
            }
        }
    }

    /// Before a frame: when a drop-down opened while another was open, the older ones close.
    /// The "more" panel stays, because the buttons inside it open their own lists.
    pub(crate) fn popups_settle(&mut self) {
        let cur = self.pop_state();
        let prev = self.pop_prev;
        let open = (cur.list.is_some() as u8) + cur.gallery as u8 + cur.combo.is_some() as u8 + cur.zoom as u8 + cur.wc as u8;
        if open > 1 {
            let mut keep = cur;
            if prev.list == cur.list && prev.list.is_some() && (cur.gallery != prev.gallery || cur.combo != prev.combo || cur.zoom != prev.zoom || cur.wc != prev.wc) {
                keep.list = None;
            }
            if prev.gallery && cur.gallery && (cur.list != prev.list || cur.combo != prev.combo || cur.zoom != prev.zoom || cur.wc != prev.wc) {
                keep.gallery = false;
            }
            if prev.combo == cur.combo && prev.combo.is_some() && (cur.list != prev.list || cur.gallery != prev.gallery || cur.zoom != prev.zoom || cur.wc != prev.wc) {
                keep.combo = None;
            }
            if prev.zoom && cur.zoom && (cur.list != prev.list || cur.gallery != prev.gallery || cur.combo != prev.combo || cur.wc != prev.wc) {
                keep.zoom = false;
            }
            if prev.wc && cur.wc && (cur.list != prev.list || cur.gallery != prev.gallery || cur.combo != prev.combo || cur.zoom != prev.zoom) {
                keep.wc = false;
            }
            self.pop_set(keep);
        }
        // Opening the "more" panel closes the drop-downs that were open before
        let cur = self.pop_state();
        if cur.more && !prev.more && (cur.list.is_some() || cur.gallery || cur.combo.is_some()) && prev.any() {
            self.pop_set(PopState { more: true, ..Default::default() });
        }
        // A list that has just opened shows no chosen row until an arrow key
        if self.open_list != prev.list {
            // The text field belongs to the font name list and the font size list only
            if !matches!(self.open_list, Some("fontname" | "fontsize")) {
                self.font_filter = None;
            }
            self.pick_kbd = false;
        }
        self.pop_prev = self.pop_state();
        ui::theme::set_tips_hidden(self.pop_prev.any());
        // The ribbon button whose list is open shows its caret turned up
        ui::ribbonw::set_open_menu(self.open_list.map(|k| format!("rb-{}", k.strip_prefix("sp-").unwrap_or(k))));
    }
}
