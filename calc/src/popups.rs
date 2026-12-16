//! Drop-downs and panels that float over the sheet: closing on an outside press and on Esc, and
//! keeping one open at a time (Euro-Office closes the old one when another opens).

use crate::Calc;
use gpui::Context;

/// Which drop-downs are open.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) struct PopState {
    rib: bool,
    pick: bool,
    pal: bool,
    gallery: bool,
    zoom: bool,
    sym: bool,
}

impl PopState {
    fn count(&self) -> u8 {
        self.rib as u8 + self.pick as u8 + self.pal as u8 + self.gallery as u8 + self.zoom as u8 + self.sym as u8
    }
}

impl Calc {
    fn pop_state(&self) -> PopState {
        PopState {
            rib: self.menu_rib.is_some(),
            pick: self.pick.is_some(),
            pal: self.border_pal.is_some(),
            gallery: self.gallery_open,
            zoom: self.zoom_open,
            sym: self.sym_menu.is_some(),
        }
    }

    fn pop_set(&mut self, st: PopState) {
        if !st.rib {
            self.menu_rib = None;
            self.menu_sub = None;
        }
        if !st.pick && self.pick.is_some() {
            self.close_pick();
        }
        if !st.pal {
            self.border_pal = None;
        }
        self.gallery_open = st.gallery;
        self.zoom_open = st.zoom;
        if !st.sym {
            self.sym_menu = None;
        }
    }

    /// Esc: closes every drop-down; true when one was open.
    pub(crate) fn popups_close_all(&mut self) -> bool {
        let was = self.pop_state().count() > 0 || self.more_open;
        if was {
            self.pop_set(PopState::default());
            self.more_open = false;
        }
        was
    }

    /// Capture phase of a press: remember what is open.
    pub(crate) fn popups_note_press(&mut self) {
        let st = self.pop_state();
        self.pop_press = (st.count() > 0 || self.more_open).then_some((st, self.more_open));
    }

    /// Bubble phase of a press nobody handled: close what was open at the press.
    pub(crate) fn popups_press_outside(&mut self, cx: &mut Context<Self>) {
        if let Some((st, more)) = self.pop_press.take() {
            if st == self.pop_state() && more == self.more_open {
                self.pop_set(PopState::default());
                self.more_open = false;
                cx.notify();
            }
        }
    }

    /// Before a frame: when a drop-down opened while another was open, the older ones close.
    pub(crate) fn popups_settle(&mut self) {
        let cur = self.pop_state();
        let prev = self.pop_prev;
        if cur.count() > 1 {
            let fresh = PopState {
                rib: cur.rib && !prev.rib,
                pick: cur.pick && !prev.pick,
                pal: cur.pal && !prev.pal,
                gallery: cur.gallery && !prev.gallery,
                zoom: cur.zoom && !prev.zoom,
                sym: cur.sym && !prev.sym,
            };
            if fresh.count() > 0 {
                self.pop_set(fresh);
            }
        }
        self.pop_prev = self.pop_state();
    }
}
