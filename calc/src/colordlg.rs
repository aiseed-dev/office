//! Euro-Office's "More colors" window (`ExtendedColorDialog.js`): the square of saturation and
//! brightness with the hue bar, the preview of the new and the current colour, the fields R, G,
//! B and #, and the buttons Add and Cancel. The picker and the preview are `ui::colordlg`.
//!
//! The window has no title. Add hands the colour as `RRGGBB` to the prompt of the same colour
//! (`font-color-rgb` and the like), so that the colour is applied by the code that applied the
//! typed one before.

use crate::form::{Form, FormData};
use crate::*;
use gpui::{div, px, AnyElement, Context, SharedString};
use std::rc::Rc;
use ui::colordlg::{Hsb, PickerState};
use ui::theme::Chrome;

const S_R: usize = 0;
const S_G: usize = 1;
const S_B: usize = 2;
const S_HEX: usize = 3;

pub(crate) struct ColorDlg {
    /// The prompt that takes the colour (`font-color-rgb`, ...)
    pub(crate) kind: &'static str,
    pub(crate) hsb: Hsb,
    /// The colour that is on now, `RRGGBB`
    pub(crate) current: Option<String>,
    pub(crate) picker: Rc<PickerState>,
    /// The window this one was opened over (the rule window) and the colour list it asked from
    pub(crate) back: Option<Box<(Form, u8)>>,
}

impl ColorDlg {
    pub(crate) fn editor_of(&self, slot: usize) -> usize {
        slot.min(S_HEX)
    }

    pub(crate) fn next_slot(&self, now: usize, back: bool) -> usize {
        if back { (now + 4 - 1) % 4 } else { (now + 1) % 4 }
    }

    /// The text of the fields for the colour: R, G, B and the six digits.
    fn texts(&self) -> [String; 4] {
        let (r, g, b) = self.hsb.to_rgb();
        [r.to_string(), g.to_string(), b.to_string(), self.hsb.hex()]
    }

    /// Writes the colour into all the fields.
    pub(crate) fn sync(&self, eds: &mut [Editor]) {
        for (e, t) in eds.iter_mut().zip(self.texts()) {
            if e.text() != t {
                *e = Editor::new(&t);
                let n = e.text().len();
                e.move_to(n, false);
            }
        }
    }

    /// Up and Down in R, G and B change the number by 1 (Euro-Office's spin boxes).
    pub(crate) fn step(&mut self, slot: usize, down: bool, eds: &mut [Editor]) {
        if slot > S_B {
            return;
        }
        let (mut r, mut g, mut b) = self.hsb.to_rgb();
        let v = [&mut r, &mut g, &mut b];
        let x = v.into_iter().nth(slot).unwrap();
        *x = if down { x.saturating_sub(1) } else { x.saturating_add(1) };
        self.hsb = Hsb::from_rgb(r, g, b, self.hsb.h);
        self.sync(eds);
    }

    /// A key changed the field `i`: the colour and the other fields follow it. A field that is
    /// being typed in keeps what it has (an empty field counts 0), and the hex field takes only
    /// hex digits, six at most, in capitals.
    pub(crate) fn edited(&mut self, eds: &mut [Editor], i: usize) {
        if i == S_HEX {
            let t: String = eds[S_HEX].text().chars().filter(|c| c.is_ascii_hexdigit()).take(6).collect::<String>().to_uppercase();
            if t != eds[S_HEX].text() {
                eds[S_HEX] = Editor::new(&t);
                let n = t.len();
                eds[S_HEX].move_to(n, false);
            }
            let padded = format!("{t:0>6}");
            if let Some(h) = Hsb::from_hex(&padded, self.hsb.h) {
                self.hsb = h;
            }
            for k in 0..3 {
                let v = u8::from_str_radix(&padded[k * 2..k * 2 + 2], 16).unwrap_or(0).to_string();
                if eds[k].text() != v {
                    eds[k] = Editor::new(&v);
                    let n = v.len();
                    eds[k].move_to(n, false);
                }
            }
        } else if i < 3 {
            let t: String = eds[i].text().chars().filter(|c| c.is_ascii_digit()).take(3).collect();
            let n = t.parse::<u32>().unwrap_or(0).min(255);
            let t = if t.is_empty() { t } else { n.to_string() };
            if t != eds[i].text() {
                eds[i] = Editor::new(&t);
                let m = t.len();
                eds[i].move_to(m, false);
            }
            let val = |k: usize| eds[k].text().parse::<u32>().unwrap_or(0).min(255) as u8;
            self.hsb = Hsb::from_rgb(val(0), val(1), val(2), self.hsb.h);
            let hex = self.hsb.hex();
            if eds[S_HEX].text() != hex {
                eds[S_HEX] = Editor::new(&hex);
                eds[S_HEX].move_to(6, false);
            }
        }
    }
}

impl Calc {
    /// Opens the window for the prompt `kind`; `current` is the colour that is on now.
    pub(crate) fn open_color_dlg(&mut self, kind: &'static str, current: Option<String>) {
        self.close_menus();
        let start = current.clone().unwrap_or_else(|| "FF0000".to_string());
        let hsb = Hsb::from_hex(&start, 0.0).unwrap_or(Hsb { h: 0.0, s: 100.0, b: 100.0 });
        let d = ColorDlg { kind, hsb, current: current.filter(|c| Hsb::from_hex(c, 0.0).is_some()), picker: PickerState::new(), back: None };
        let mut eds: Vec<Editor> = d.texts().iter().map(|t| Editor::new(t)).collect();
        for e in eds.iter_mut() {
            let n = e.text().len();
            e.move_to(n, false);
        }
        eds[S_HEX].select_all();
        self.form = Some(Form { eds, focus: S_HEX, data: FormData::Color(d) });
    }

    pub(crate) fn color_dlg_ok(&mut self, d: ColorDlg, eds: Vec<Editor>, cx: &mut Context<Self>) {
        let t = eds[S_HEX].text();
        let hex = format!("{t:0>6}");
        let hex = if Hsb::from_hex(&hex, 0.0).is_some() { hex } else { d.hsb.hex() };
        if let Some(b) = d.back {
            let (mut f, which) = *b;
            if let FormData::CfEdit(e) = &mut f.data {
                e.menu = 0;
                e.set_colour_pub(which, Some(hex.clone()));
            }
            self.add_recent_color(&hex);
            self.form = Some(f);
            return;
        }
        self.prompt = Some((d.kind, Editor::new(&hex)));
        self.finish_prompt(cx);
    }

    pub(crate) fn color_dlg_view(&self, d: &ColorDlg, f: &Form, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        let focus = f.focus;
        let new_hex = d.hsb.hex();
        let label = |t: &'static str| div().w(px(us * 12.0)).flex_none().text_size(px(us * 12.0)).text_color(ch.text).child(t);
        // A field of the right column: the number or the six digits, 67 px wide
        let field = |slot: usize, id: &'static str, cx: &mut Context<Self>| {
            let on = focus == slot;
            let t = crate::form::with_caret(&f.eds[slot], on);
            let inner = if slot == S_HEX {
                ui::controls::field(t, on, true, &ch, us)
            } else {
                ui::controls::spinner(id, t, on, &ch, us, cx, move |this: &mut Calc, up, _| {
                    if let Some(Form { eds, focus, data: FormData::Color(d) }) = this.form.as_mut() {
                        *focus = slot;
                        d.step(slot, !up, eds);
                    }
                })
            };
            div().id(id).w(px(us * 67.0)).child(inner).on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(Form { focus, .. }) = this.form.as_mut() {
                        *focus = slot;
                    }
                    cx.notify();
                }),
            )
        };
        let row = |lab: &'static str, slot: usize, id: &'static str, top: f32, cx: &mut Context<Self>| {
            div().flex().flex_row().items_center().pt(px(us * top)).pb(px(us * 2.0)).child(label(lab)).child(field(slot, id, cx))
        };
        let picker = ui::colordlg::picker("cd", &d.picker, d.hsb, &ch, us, cx, |this: &mut Calc, n, _| {
            if let Some(Form { eds, data: FormData::Color(d), .. }) = this.form.as_mut() {
                d.hsb = n;
                d.sync(eds);
            }
        });
        let side = div()
            .ml(px(us * 17.0))
            .flex()
            .flex_col()
            .child(
                div()
                    .ml(px(us * 15.0))
                    .w(px(us * 67.0))
                    .flex()
                    .flex_col()
                    .child(ui::colordlg::caption(ui::t!("cd_new"), &ch, us))
                    .child(div().h(px(us * 4.0)))
                    .child(ui::colordlg::preview(&new_hex, d.current.as_deref(), &ch, us))
                    .child(div().h(px(us * 1.0)))
                    .child(ui::colordlg::caption(ui::t!("cd_current"), &ch, us)),
            )
            .child(row("R", S_R, "cd-r", 12.0, cx))
            .child(row("G", S_G, "cd-g", 3.0, cx))
            .child(row("B", S_B, "cd-b", 3.0, cx))
            .child(row("#", S_HEX, "cd-hex", 13.0, cx));
        let ok = crate::dlg::primary(&ch, us, "cd-ok", ui::t!("cd_add")).on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.form_ok(cx);
                cx.notify();
            }),
        );
        let cancel = crate::dlg::plain(&ch, us, "cd-cancel", ui::t!("cancel")).on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.form_cancel();
                cx.notify();
            }),
        );
        let _: Option<SharedString> = None;
        crate::dlg::overlay()
            .child(
                div()
                    .w(px(us * ui::colordlg::WIDTH))
                    .flex()
                    .flex_col()
                    .bg(ch.toolbar)
                    .border_1()
                    .border_color(ch.border)
                    .rounded(px(8.0))
                    .shadow_lg()
                    .text_color(ch.text)
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(div().px(px(us * 16.0)).pt(px(us * 16.0)).flex().flex_row().items_start().child(picker).child(side))
                    .child(div().pt(px(us * 18.0)).child(crate::dlg::footer(us, ok, cancel))),
            )
            .into_any_element()
    }
}
