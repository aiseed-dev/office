//! The Margins window of Euro-Office's spreadsheet editor (`PageMarginsDialog.js`): the four
//! margins in centimetres and the two check boxes that centre the print on the page. The Layout
//! tab's Margins list and File > Print open it through "Custom margins".

use crate::form::{with_caret, Form, FormData};
use crate::*;
use gpui::{div, px, AnyElement, Context, SharedString};
use ui::theme::Chrome;

const M_TOP: usize = 0;
const M_BOTTOM: usize = 1;
const M_LEFT: usize = 2;
const M_RIGHT: usize = 3;
const M_VERT: usize = 4;
const M_HOR: usize = 5;

pub(crate) struct MarginsDlg {
    pub(crate) vert: bool,
    pub(crate) hor: bool,
    pub(crate) warn: bool,
}

fn cm(mm: f32) -> String {
    ui::papers::cm(mm)
}

impl MarginsDlg {
    pub(crate) fn editor_of(&self, slot: usize) -> usize {
        slot.min(M_RIGHT)
    }

    pub(crate) fn next_slot(&self, now: usize, back: bool) -> usize {
        if back { (now + 5) % 6 } else { (now + 1) % 6 }
    }

    /// Up and Down on a field change it by 0.1 cm; on a check box they switch it.
    pub(crate) fn step(&mut self, slot: usize, down: bool, eds: &mut [Editor]) {
        match slot {
            M_VERT => self.vert = !down,
            M_HOR => self.hor = !down,
            s => {
                let v = eds[s].text().trim().replace(',', ".").parse::<f32>().unwrap_or(0.0);
                let v = ((v * 10.0).round() + if down { -1.0 } else { 1.0 }).clamp(0.0, 482.5) / 10.0;
                eds[s] = Editor::new(&format!("{v:.2}").trim_end_matches('0').trim_end_matches('.').to_string());
            }
        }
        self.warn = false;
    }
}

impl Calc {
    pub(crate) fn open_margins_dlg(&mut self) {
        self.commit();
        let sh = self.sheet();
        let (l, r, t, b) = sh.margins_mm.unwrap_or((20.0, 20.0, 20.0, 20.0));
        let d = MarginsDlg { vert: sh.v_centered, hor: sh.h_centered, warn: false };
        self.close_menus();
        self.form = Some(Form {
            eds: vec![Editor::new(&cm(t)), Editor::new(&cm(b)), Editor::new(&cm(l)), Editor::new(&cm(r))],
            focus: M_TOP,
            data: FormData::Margins(d),
        });
    }

    pub(crate) fn margins_ok(&mut self, mut d: MarginsDlg, eds: Vec<Editor>) {
        let num = |i: usize| eds[i].text().trim().replace(',', ".").parse::<f32>().ok().map(|v| v * 10.0);
        let (t, b, l, r) = (num(M_TOP), num(M_BOTTOM), num(M_LEFT), num(M_RIGHT));
        let (Some(t), Some(b), Some(l), Some(r)) = (t, b, l, r) else {
            d.warn = true;
            self.form = Some(Form { eds, focus: M_TOP, data: FormData::Margins(d) });
            return;
        };
        // As Euro-Office does: each margin must leave room on the page
        let sh = self.sheet();
        let (pw, ph, _) = crate::util::paper_mm(sh.paper_size.unwrap_or(9)).unwrap_or((210.0, 297.0, "A4"));
        let (pw, ph) = if sh.landscape { (pw.max(ph), pw.min(ph)) } else { (pw.min(ph), pw.max(ph)) };
        if l < 0.0 || r < 0.0 || t < 0.0 || b < 0.0 || l > pw || r > pw - l || t > ph || b > ph - t {
            d.warn = true;
            self.form = Some(Form { eds, focus: M_TOP, data: FormData::Margins(d) });
            return;
        }
        self.checkpoint();
        let sh = self.sheet_mut();
        let m = (l, r, t, b);
        sh.margins_mm = (m != (20.0, 20.0, 20.0, 20.0)).then_some(m);
        sh.h_centered = d.hor;
        sh.v_centered = d.vert;
        self.dirty = true;
        self.status = ui::t!("ps_saved").into();
    }

    pub(crate) fn margins_view(&self, d: &MarginsDlg, f: &Form, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        let focus = f.focus;
        // A labelled field with Euro-Office's spinner (0.1 cm steps)
        let spin = |id: &'static str, label: &'static str, slot: usize, cx: &mut Context<Self>| {
            div().flex().flex_col().w(px(us * 86.0)).child(crate::linkdlg::plain(&ch, us, label))
                .child(div().id(id)
                    .child(ui::controls::spinner(format!("{id}-sp"), format!("{} {}", with_caret(&f.eds[slot], focus == slot), ui::t!("rp_cm")), focus == slot, &ch, us, cx,
                        move |this: &mut Calc, up, _| {
                            if let Some(Form { data: FormData::Margins(d), eds, focus, .. }) = this.form.as_mut() {
                                *focus = slot;
                                d.step(slot, !up, eds);
                            }
                        }))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(Form { focus, .. }) = this.form.as_mut() {
                            *focus = slot;
                        }
                        cx.notify();
                    })))
        };
        let check = |id: &'static str, label: &'static str, on: bool, slot: usize, cx: &mut Context<Self>| {
            ui::ribbonw::check_box(id, label, on, false, &ch, us, cx, move |this, v, _| {
                if let Some(Form { data: FormData::Margins(d), focus, .. }) = this.form.as_mut() {
                    *focus = slot;
                    if slot == M_VERT { d.vert = v } else { d.hor = v }
                }
            })
        };
        let mut body = div().p(px(us * 16.0)).flex().flex_col().gap(px(us * 8.0))
            .child(div().flex().flex_row().gap(px(us * 10.0))
                .child(spin("mg-top", ui::t!("rp_top"), M_TOP, cx))
                .child(spin("mg-bottom", ui::t!("rp_bottom"), M_BOTTOM, cx)))
            .child(div().flex().flex_row().gap(px(us * 10.0)).pb(px(us * 8.0))
                .child(spin("mg-left", ui::t!("rp_left"), M_LEFT, cx))
                .child(spin("mg-right", ui::t!("rp_right"), M_RIGHT, cx)))
            .child(crate::linkdlg::plain(&ch, us, ui::t!("mg_center")))
            .child(check("mg-vert", ui::t!("mg_vertically"), d.vert, M_VERT, cx))
            .child(check("mg-hor", ui::t!("mg_horizontally"), d.hor, M_HOR, cx));
        if d.warn {
            body = body.child(div().text_size(px(us * 11.0)).text_color(ch.primary).child(SharedString::from(ui::t!("mg_incorrect"))));
        }
        crate::form::dialog(&ch, us, 215.0, ui::t!("mg_title"), cx, body, None)
    }
}
