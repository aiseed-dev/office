//! The zoom control of the status bar, as Euro-Office draws it (documenteditor and
//! spreadsheeteditor `statusbar.less`): the fit-page and fit-width buttons (the document
//! editor only), a minus button, the label "Zoom 100%" that opens a menu of the usual
//! percentages above it, and a plus button. The buttons are 24 px square with a 16 px icon,
//! hover and pressed as two shades; the label is the normal 11 px text.
//!
//! The control keeps no state: the view owns the percentage and whether the menu is open.
//!
//! ```text
//! // at the right end of the status bar
//! ui::zoom::control("zoom", self.zoom, self.zoom_menu, true, &chrome, scale, cx,
//!     |v, a, cx| v.zoom_action(a, cx),   // ZoomAction::{Set, In, Out, FitPage, FitWidth}
//!     |v, open, cx| v.zoom_menu = open)
//! ```

use crate::theme::Chrome;
use gpui::{div, prelude::*, px, Context, Div, ElementId, MouseButton, SharedString};
use std::rc::Rc;

/// The percentages of the menu, and the steps of the plus and minus buttons.
pub const STEPS: [u32; 10] = [50, 75, 100, 125, 150, 175, 200, 300, 400, 500];

/// The values that the plus and minus buttons and Ctrl+wheel walk through in the document
/// editor (`zoom_values` of the editor's page control): 50 to 500 %.
pub const DOC_STEPS: [u32; 35] = [
    50, 60, 70, 80, 90, 100, 110, 120, 130, 140, 150, 160, 170, 180, 190, 200, 210, 220, 230, 240, 250, 260, 270,
    280, 290, 300, 320, 340, 360, 380, 400, 425, 450, 475, 500,
];

/// The next percentage up or down from `percent` in the document editor (it stays at the ends
/// of the list).
pub fn step(percent: u32, up: bool) -> u32 {
    if up {
        DOC_STEPS.iter().copied().find(|s| *s > percent).unwrap_or(DOC_STEPS[DOC_STEPS.len() - 1])
    } else {
        DOC_STEPS.iter().rev().copied().find(|s| *s < percent).unwrap_or(DOC_STEPS[0])
    }
}

/// The spreadsheet editor's rule (`zoomDocument` of its status bar): round to a multiple of
/// 10 %, then move by 10 %, between 10 % and 500 %.
pub fn step_sheet(percent: u32, up: bool) -> u32 {
    if up {
        (percent / 10 * 10 + 10).min(500)
    } else {
        ((percent + 9) / 10 * 10).saturating_sub(10).max(10)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ZoomAction {
    Set(u32),
    In,
    Out,
    FitPage,
    FitWidth,
}

impl ZoomAction {
    /// The percentage this action gives from `percent`; the fit actions need the view's
    /// own measure, so they give `None`.
    pub fn apply(self, percent: u32) -> Option<u32> {
        match self {
            ZoomAction::Set(p) => Some(p),
            ZoomAction::In => Some(step(percent, true)),
            ZoomAction::Out => Some(step(percent, false)),
            ZoomAction::FitPage | ZoomAction::FitWidth => None,
        }
    }
}

type OnAction<V> = Rc<dyn Fn(&mut V, ZoomAction, &mut Context<V>)>;

fn button<V: 'static>(
    id: &SharedString,
    name: &'static str,
    icon: &'static str,
    c: &Chrome,
    s: f32,
    cx: &mut Context<V>,
    on: OnAction<V>,
    act: ZoomAction,
) -> gpui::Stateful<Div> {
    let c = *c;
    div()
        .id(ElementId::Name(format!("{id}-{name}").into()))
        .w(px(s * 24.0))
        .h(px(s * 24.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3.0))
        .cursor_pointer()
        .hover(move |x| x.bg(c.hover))
        .active(move |x| x.bg(c.pressed))
        .child(crate::icon(icon, s * 24.0, &c))
        .on_mouse_down(MouseButton::Left, cx.listener(move |v, _, _, cx| {
            on(v, act, cx);
            cx.notify();
        }))
}

/// The control. `fit_buttons` adds fit page and fit width (the document editor).
#[allow(clippy::too_many_arguments)]
pub fn control<V: 'static>(
    id: impl Into<SharedString>,
    percent: u32,
    menu_open: bool,
    fit_buttons: bool,
    c: &Chrome,
    scale: f32,
    cx: &mut Context<V>,
    on_action: impl Fn(&mut V, ZoomAction, &mut Context<V>) + 'static,
    on_menu: impl Fn(&mut V, bool, &mut Context<V>) + 'static,
) -> Div {
    let id: SharedString = id.into();
    let (c, s) = (*c, scale);
    let on: OnAction<V> = Rc::new(on_action);
    let on_menu = Rc::new(on_menu);
    let mut row = div().relative().flex().flex_row().items_center().gap(px(s * 4.0));
    if fit_buttons {
        row = row
            .child(button(&id, "page", "fit-page", &c, s, cx, on.clone(), ZoomAction::FitPage))
            .child(button(&id, "width", "fit-width", &c, s, cx, on.clone(), ZoomAction::FitWidth))
            .child(div().w(px(s * 4.0)));
    }
    row = row.child(button(&id, "out", "sb-zoom-out", &c, s, cx, on.clone(), ZoomAction::Out));
    let m2 = on_menu.clone();
    row = row.child(
        div()
            .id(ElementId::Name(format!("{id}-label").into()))
            .h(px(s * 24.0))
            .px(px(s * 4.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .text_size(px(s * 12.0))
            .text_color(c.text)
            .whitespace_nowrap()
            .child(SharedString::from(crate::tf!("sb_zoom", percent)))
            .on_mouse_down(MouseButton::Left, cx.listener(move |v, _, _, cx| {
                cx.stop_propagation();
                m2(v, !menu_open, cx);
                cx.notify();
            })),
    );
    row = row.child(button(&id, "in", "sb-zoom-in", &c, s, cx, on.clone(), ZoomAction::In)).child(div().w(px(s * 6.0)));
    if menu_open {
        // The menu stands above the label, 80 px wide, with centred items (`.cnt-zoom`)
        let mut list = div()
            .absolute()
            .bottom(px(s * 30.0))
            .right(px(s * 34.0))
            .w(px(s * 80.0))
            .py(px(s * 5.0))
            .rounded(px(s * 8.0))
            .bg(c.toolbar)
            .border_1()
            .border_color(c.control_border)
            .shadow_md()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        for p in STEPS {
            let (on, m3) = (on.clone(), on_menu.clone());
            list = list.child(
                div()
                    .id(ElementId::Name(format!("{id}-m{p}").into()))
                    .h(px(s * 26.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(s * 11.0))
                    .text_color(c.text)
                    .when(p == percent, |d| d.bg(c.hover))
                    .cursor_pointer()
                    .hover(move |x| x.bg(c.hover))
                    .child(SharedString::from(format!("{p}%")))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |v, _, _, cx| {
                        cx.stop_propagation();
                        on(v, ZoomAction::Set(p), cx);
                        m3(v, false, cx);
                        cx.notify();
                    })),
            );
        }
        row = row.child(gpui::deferred(list).with_priority(2));
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plus_and_minus_move_along_the_menu_values() {
        assert_eq!(step(100, true), 110);
        assert_eq!(step(100, false), 90);
        assert_eq!(step(105, true), 110);
        assert_eq!(step(105, false), 100);
        assert_eq!(step(300, true), 320);
        assert_eq!(step(400, true), 425);
        assert_eq!(step(500, true), 500);
        assert_eq!(step(50, false), 50);
    }

    #[test]
    fn the_sheet_rule_goes_by_ten_between_ten_and_five_hundred() {
        assert_eq!(step_sheet(100, true), 110);
        assert_eq!(step_sheet(105, true), 110);
        assert_eq!(step_sheet(105, false), 100);
        assert_eq!(step_sheet(100, false), 90);
        assert_eq!(step_sheet(10, false), 10);
        assert_eq!(step_sheet(500, true), 500);
        assert_eq!(step_sheet(495, true), 500);
    }

    #[test]
    fn actions_give_the_new_percentage_or_ask_the_view_to_measure() {
        assert_eq!(ZoomAction::Set(75).apply(100), Some(75));
        assert_eq!(ZoomAction::In.apply(200), Some(210));
        assert_eq!(ZoomAction::FitPage.apply(100), None);
    }
}
