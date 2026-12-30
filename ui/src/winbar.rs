//! The top of the window as the Euro-Office desktop editors draw it:
//!
//! 1. The tab bar (28 px): the item of the home page with the application's name and a page icon, the tabs of
//!    the open documents (a small blue document icon or a green sheet icon, the name, a close
//!    button on the shown one), and at the right end the three round window buttons. A 6 px line
//!    in the accent colour of the shown editor stands under it.
//! 2. The title row (28 px): the quick buttons at the left, the document name in the middle and
//!    the user's initial at the right.
//!
//! The shell (aiseed-office) draws the tab bar with the window buttons in it. When it does, the
//! editors' own title rows must not draw window buttons: they ask [`shell_has_controls`].
//!
//! ```text
//! // aiseed-office, at the top of the window (always, also with one document)
//! ui::winbar::tab_bar(&tabs, shown, home_shown, "aiseed office", &chrome, scale,
//!     ui::winbar::draws_controls(window), window.is_maximized(), cx,
//!     |v, cx| v.go_home(cx),               // the home page's item
//!     |v, i, cx| v.pick(i, cx),            // a tab
//!     |v, i, cx| v.close(i, cx),           // its close button
//!     |v, window, cx| v.request_quit(window, cx)) // the window's close button
//!
//! // the editor, as its first row (writer and calc), instead of the hand-built row
//! ui::winbar::title_row(&[("save", "save"), ("print", "print"), ("undo", "undo"), ("redo", "redo")],
//!     &name, dirty, "D", &chrome, scale, cx, |v, id, cx| v.run_cmd(id, cx),
//!     (!ui::winbar::shell_has_controls()).then(|| Box::new(|v: &mut Self, w, cx| v.request_quit(w, cx)) as _))
//! ```

use crate::glyph::{glyph, tab_icon, Glyph, TabIcon};
use crate::theme::{size, Chrome};
use gpui::{div, prelude::*, px, Context, Div, ElementId, MouseButton, SharedString, Window};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

static SHELL_CONTROLS: AtomicBool = AtomicBool::new(false);

/// The shell says that its tab bar carries the window buttons, so the editors leave theirs out.
pub fn set_shell_has_controls(on: bool) {
    SHELL_CONTROLS.store(on, Ordering::Relaxed);
}

/// Whether the shell's tab bar carries the window buttons (see [`set_shell_has_controls`]).
pub fn shell_has_controls() -> bool {
    SHELL_CONTROLS.load(Ordering::Relaxed)
}

/// Whether the app has to draw the window buttons. The system draws them in its own title bar on
/// Windows and on the Mac, and on Linux where the desktop frames the windows.
pub fn draws_controls(window: &Window) -> bool {
    matches!(window.window_decorations(), gpui::Decorations::Client { .. })
}

/// What the tab bar needs to know about one open document.
#[derive(Clone, Debug)]
pub struct Tab {
    pub title: SharedString,
    pub kind: TabIcon,
    /// Unsaved changes: the title gets a `*`
    pub draft: bool,
}

/// Width of one document tab and of the home tab (px at 100%; Euro-Office's are about 140 and 158).
pub const TAB_W: f32 = 140.0;
pub const HOME_W: f32 = 158.0;
/// The accent line under the tab bar.
pub const LINE_H: f32 = 6.0;

type OnWindow<V> = Rc<dyn Fn(&mut V, &mut Window, &mut Context<V>)>;

/// The three round window buttons (minimize, maximize or restore, close). `on_close` runs when the
/// close button is pressed (the view decides whether to quit).
pub fn window_controls<V: 'static>(
    c: &Chrome,
    scale: f32,
    maximized: bool,
    cx: &mut Context<V>,
    on_close: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
) -> Div {
    let (c, s) = (*c, scale);
    let on_close: OnWindow<V> = Rc::new(on_close);
    let round = |id: &'static str, g: Glyph| {
        div()
            .id(id)
            .w(px(s * 24.0))
            .h(px(s * 24.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .bg(c.header_pressed)
            .hover(move |x| x.bg(c.control_border))
            .active(move |x| x.bg(c.header_hover))
            .child(glyph(g, s * 14.0, c.header_fg))
            // The tab bar moves the window; a press on a button does not
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    };
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(s * 6.0))
        .px(px(s * 8.0))
        .child(round("win-min", Glyph::Minimize).on_click(cx.listener(|_, _, window, _| window.minimize_window())))
        .child(
            round("win-max", if maximized { Glyph::Restore } else { Glyph::Maximize })
                .on_click(cx.listener(|_, _, window, _| window.zoom_window())),
        )
        .child(round("win-close", Glyph::Cross).on_click(cx.listener(move |v, _, window, cx| on_close(v, window, cx))))
}

/// The tab bar. `home_shown` marks the home tab as the shown one (the start page is open);
/// otherwise the tab `shown` is. `app_name` is the home tab's label. `controls` is whether the
/// window buttons stand at the right end ([`draws_controls`]).
#[allow(clippy::too_many_arguments)]
pub fn tab_bar<V: 'static>(
    tabs: &[Tab],
    shown: usize,
    home_shown: bool,
    app_name: &str,
    c: &Chrome,
    scale: f32,
    controls: bool,
    maximized: bool,
    cx: &mut Context<V>,
    on_home: impl Fn(&mut V, &mut Context<V>) + 'static,
    on_pick: impl Fn(&mut V, usize, &mut Context<V>) + 'static,
    on_close_tab: impl Fn(&mut V, usize, &mut Context<V>) + 'static,
    on_close_window: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
) -> gpui::Stateful<Div> {
    let (c, s) = (*c, scale);
    let (on_home, on_pick, on_close_tab) = (Rc::new(on_home), Rc::new(on_pick), Rc::new(on_close_tab));
    let sep = |x: gpui::Stateful<Div>| x.border_r_1().border_color(c.border);
    let mut row = div()
        .id("tab-bar")
        .flex()
        .flex_row()
        .items_center()
        .h(px(s * size::TAB_BAR_H + s * LINE_H))
        .bg(c.tab_bar)
        .border_b(px(s * LINE_H))
        .border_color(c.accent)
        // The empty part of the bar moves the window, a double press maximizes it
        .on_mouse_down(MouseButton::Left, cx.listener(|_, e: &gpui::MouseDownEvent, window, _| {
            if e.click_count >= 2 {
                window.zoom_window();
            } else {
                window.start_window_move();
            }
        }));
    // The home tab
    let on = home_shown;
    let h = on_home.clone();
    row = row.child(sep(
        div()
            .id("tab-home")
            .w(px(s * HOME_W))
            .h_full()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(s * 8.0))
            .px(px(s * 10.0))
            .cursor_pointer()
            .when(on, |d| d.bg(c.header_bg))
            .hover(move |x| if on { x } else { x.bg(c.hover) })
            .text_size(px(s * 11.0))
            .font_weight(gpui::FontWeight::BOLD)
            .text_color(c.header_fg)
            .child(tab_icon(TabIcon::Home, s * 16.0, c.header_fg, c.header_fg))
            .child(SharedString::from(app_name.to_string()))
            .on_mouse_down(MouseButton::Left, cx.listener(move |v, _, _, cx| {
                cx.stop_propagation();
                h(v, cx);
                cx.notify();
            })),
    ));
    for (i, t) in tabs.iter().enumerate() {
        let on = !home_shown && i == shown;
        let (pk, cl) = (on_pick.clone(), on_close_tab.clone());
        let (icon_fill, ink) = match (t.kind, on) {
            (_, false) => (c.text3, c.tab_bar),
            (TabIcon::Sheet, true) => (gpui::rgb(0x3a8056), gpui::rgb(0xffffff)),
            (_, true) => (gpui::rgb(0x446995), gpui::rgb(0xffffff)),
        };
        let name = if t.draft { format!("{}*", t.title) } else { t.title.to_string() };
        row = row.child(sep(
            div()
                .id(ElementId::Name(format!("tab-{i}").into()))
                .w(px(s * TAB_W))
                .h_full()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(s * 8.0))
                .pl(px(s * 10.0))
                .pr(px(s * 4.0))
                .cursor_pointer()
                .when(on, |d| d.bg(c.header_bg))
                .hover(move |x| if on { x } else { x.bg(c.hover) })
                .text_size(px(s * 11.0))
                .text_color(if on { c.header_fg } else { c.text2 })
                .child(tab_icon(t.kind, s * 16.0, icon_fill, ink))
                .child(div().flex_1().min_w(px(0.0)).whitespace_nowrap().overflow_hidden().child(SharedString::from(name)))
                .child(
                    div()
                        .id(ElementId::Name(format!("tab-x-{i}").into()))
                        .w(px(s * 20.0))
                        .h(px(s * 20.0))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .when(!on, |d| d.opacity(0.0))
                        .hover(move |x| x.bg(c.header_hover))
                        .child(glyph(Glyph::Cross, s * 12.0, c.header_fg))
                        .on_mouse_down(MouseButton::Left, cx.listener(move |v, _, _, cx| {
                            cx.stop_propagation();
                            cl(v, i, cx);
                            cx.notify();
                        })),
                )
                .on_mouse_down(MouseButton::Left, cx.listener(move |v, _, _, cx| {
                    cx.stop_propagation();
                    pk(v, i, cx);
                    cx.notify();
                })),
        ));
    }
    row = row.child(div().flex_1());
    if controls {
        row = row.child(window_controls(&c, s, maximized, cx, on_close_window));
    }
    row
}

type OnQuick<V> = Rc<dyn Fn(&mut V, &str, &mut Context<V>)>;

/// The title row of an editor: `quick` buttons as `(command id, icon name)`, the document name
/// in the middle (with `*` when `dirty`), the user's initial in a dark circle at the right, and,
/// when `close_window` is given, the window buttons at the very right (an editor that runs on
/// its own; the shell's tab bar has them otherwise). A press on the row moves the window.
#[allow(clippy::too_many_arguments)]
pub fn title_row<V: 'static>(
    quick: &[(&'static str, &'static str)],
    title: &str,
    dirty: bool,
    user: &str,
    c: &Chrome,
    scale: f32,
    cx: &mut Context<V>,
    on_quick: impl Fn(&mut V, &str, &mut Context<V>) + 'static,
    close_window: Option<Box<dyn Fn(&mut V, &mut Window, &mut Context<V>)>>,
) -> gpui::Stateful<Div> {
    title_row_with(quick, &[], title, dirty, user, c, scale, cx, on_quick, close_window)
}

/// [`title_row`] with the quick buttons named in `dimmed` drawn dimmed and not pressable
/// (undo and redo with an empty history).
#[allow(clippy::too_many_arguments)]
pub fn title_row_with<V: 'static>(
    quick: &[(&'static str, &'static str)],
    dimmed: &[&str],
    title: &str,
    dirty: bool,
    user: &str,
    c: &Chrome,
    scale: f32,
    cx: &mut Context<V>,
    on_quick: impl Fn(&mut V, &str, &mut Context<V>) + 'static,
    close_window: Option<Box<dyn Fn(&mut V, &mut Window, &mut Context<V>)>>,
) -> gpui::Stateful<Div> {
    let (c, s) = (*c, scale);
    let on_quick: OnQuick<V> = Rc::new(on_quick);
    let mut row = div()
        .id("titlebar")
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .h(px(s * size::HEADER_H))
        .px(px(s * 8.0))
        .bg(c.header_bg)
        .on_mouse_down(MouseButton::Left, cx.listener(|_, e: &gpui::MouseDownEvent, window, _| {
            if e.click_count >= 2 {
                window.zoom_window();
            } else {
                window.start_window_move();
            }
        }));
    for (id, icon) in quick {
        let (id, on) = (*id, on_quick.clone());
        let off = dimmed.contains(&id);
        let mut b = div()
            .id(id)
            .w(px(s * size::BTN))
            .h(px(s * size::BTN))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(3.0))
            .child(gpui::svg().path(SharedString::from(format!("icons/{icon}.svg"))).size(px(s * 16.0)).text_color(c.header_fg));
        b = if off {
            b.opacity(c.disabled_opacity)
        } else {
            b.cursor_pointer()
                .hover(move |x| x.bg(c.header_hover))
                .active(move |x| x.bg(c.header_pressed))
                .on_mouse_down(MouseButton::Left, cx.listener(move |v, _, _, cx| {
                    cx.stop_propagation();
                    on(v, id, cx);
                    cx.notify();
                }))
        };
        row = row.child(b);
    }
    // The name stands in the middle of the row whatever the buttons take at the sides
    row = row.child(
        div()
            .absolute()
            .left(px(0.0))
            .right(px(0.0))
            .top(px(0.0))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(s * 12.0))
            .text_color(c.header_fg)
            .whitespace_nowrap()
            .child(SharedString::from(format!("{}{title}", if dirty { "*" } else { "" }))),
    );
    row = row.child(div().flex_1());
    if !user.is_empty() {
        row = row.child(
            div()
                .w(px(s * 20.0))
                .h(px(s * 20.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(if c.dark { gpui::rgb(0x585858) } else { gpui::rgb(0x333333) })
                .text_size(px(s * 11.0))
                .text_color(gpui::rgb(0xffffff))
                .child(SharedString::from(user.to_string())),
        );
    }
    if let Some(close) = close_window {
        let close: Rc<dyn Fn(&mut V, &mut Window, &mut Context<V>)> = Rc::from(close);
        row = row.child(window_controls(&c, s, false, cx, move |v, w, cx| close(v, w, cx)));
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shell_flag_starts_off() {
        set_shell_has_controls(false);
        assert!(!shell_has_controls());
        set_shell_has_controls(true);
        assert!(shell_has_controls());
        set_shell_has_controls(false);
    }
}
