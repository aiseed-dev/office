//! **The prompt for a folder on a server** (Home and File > Open Server Folder): one box for
//! the address (`sftp://user@host:port/path` or `user@host:path`), the addresses opened
//! before below it, and a line for the reason when the server cannot be reached.
//!
//! The dialog only asks. The app that owns it runs `sftp` (`face::sftp`) off the UI thread,
//! and reports the progress and the reason back with [`ServerDialog::set_status`].

use gpui::{
    div, prelude::*, px, App, Bounds, Context, ElementInputHandler, Entity, EntityInputHandler,
    EventEmitter, FocusHandle, Focusable, SharedString, UTF16Selection, Window,
};
use std::ops::Range;
use typeset::Editor;

/// What the dialog asks its owner for.
pub enum ServerEvent {
    /// Open the folder at this address (the text as typed)
    Open(String),
    /// Close the dialog
    Close,
}

/// The settings key that remembers the addresses (only the addresses, one text, separated
/// by spaces; a space in a path is written `%20`).
pub const SETTINGS_KEY: &str = "sftp_recent";
/// How many addresses are remembered.
const KEEP: usize = 8;

/// The addresses opened before, newest first.
pub fn remembered() -> Vec<String> {
    crate::settings::get(SETTINGS_KEY)
        .map(|s| s.split_whitespace().map(str::to_string).collect())
        .unwrap_or_default()
}

/// Remembers an address (the newest first; the same address moves up).
pub fn remember(url: &str) {
    let mut v = remembered();
    v.retain(|a| a != url);
    v.insert(0, url.to_string());
    v.truncate(KEEP);
    crate::settings::set(SETTINGS_KEY, &v.join(" "));
}

pub struct ServerDialog {
    input: Editor,
    recent: Vec<String>,
    /// The line under the box: the progress, or the reason of the last failure
    status: String,
    /// A connection is being made: the box takes no second request
    busy: bool,
    focus: FocusHandle,
    want_focus: bool,
    look: Option<(crate::theme::Chrome, f32)>,
}

impl EventEmitter<ServerEvent> for ServerDialog {}

impl Focusable for ServerDialog {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl crate::HasEditor for ServerDialog {
    fn editor(&mut self) -> &mut Editor {
        &mut self.input
    }
    fn editor_ref(&self) -> &Editor {
        &self.input
    }
}

impl ServerDialog {
    pub fn new(cx: &mut Context<Self>) -> Self {
        ServerDialog {
            input: Editor::new(""),
            recent: remembered(),
            status: String::new(),
            busy: false,
            focus: cx.focus_handle(),
            want_focus: true,
            look: None,
        }
    }

    /// The colours and the scale for the next drawing.
    pub fn set_look(&mut self, chrome: crate::theme::Chrome, scale: f32) {
        self.look = Some((chrome, scale));
    }

    /// Shows the dialog again: the remembered addresses are read again and the box is empty.
    pub fn reopen(&mut self) {
        self.input = Editor::new("");
        self.recent = remembered();
        self.status.clear();
        self.busy = false;
        self.want_focus = true;
    }

    /// The text of the box.
    pub fn text(&self) -> &str {
        self.input.text()
    }

    /// Says what is going on (`busy`: a connection is being made) or why it failed.
    pub fn set_status(&mut self, text: String, busy: bool) {
        self.status = text;
        self.busy = busy;
    }

    fn put(&mut self, text: &str) {
        self.input = Editor::new(text);
        self.input.move_to(text.len(), false);
    }

    fn go(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let t = self.input.text().trim().to_string();
        cx.emit(ServerEvent::Open(t));
    }
}

impl EntityInputHandler for ServerDialog {
    fn text_for_range(&mut self, r: Range<usize>, actual: &mut Option<Range<usize>>, _w: &mut Window, _cx: &mut Context<Self>) -> Option<String> {
        crate::handler::text_for_range(self, r, actual)
    }
    fn selected_text_range(&mut self, _i: bool, _w: &mut Window, _cx: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: crate::handler::selected_range_utf16(self), reversed: false })
    }
    fn marked_text_range(&self, _w: &mut Window, _cx: &mut Context<Self>) -> Option<Range<usize>> {
        crate::handler::marked_range_utf16(self)
    }
    fn unmark_text(&mut self, _w: &mut Window, _cx: &mut Context<Self>) {
        crate::handler::unmark(self);
    }
    fn replace_text_in_range(&mut self, r: Option<Range<usize>>, text: &str, _w: &mut Window, cx: &mut Context<Self>) {
        crate::handler::replace(self, r, text);
        cx.notify();
    }
    fn replace_and_mark_text_in_range(&mut self, r: Option<Range<usize>>, text: &str, sel: Option<Range<usize>>, _w: &mut Window, cx: &mut Context<Self>) {
        crate::handler::replace_and_mark(self, r, text, sel);
        cx.notify();
    }
    fn bounds_for_range(&mut self, _r: Range<usize>, bounds: Bounds<gpui::Pixels>, _w: &mut Window, _cx: &mut Context<Self>) -> Option<Bounds<gpui::Pixels>> {
        Some(bounds)
    }
    fn character_index_for_point(&mut self, _p: gpui::Point<gpui::Pixels>, _w: &mut Window, _cx: &mut Context<Self>) -> Option<usize> {
        None
    }
}

/// Hands the keyboard and the IME to the dialog while it has the focus.
struct Sink {
    view: Entity<ServerDialog>,
}

impl IntoElement for Sink {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl gpui::Element for Sink {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<gpui::ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(&mut self, _: Option<&gpui::GlobalElementId>, _: Option<&gpui::InspectorElementId>, window: &mut Window, cx: &mut App) -> (gpui::LayoutId, ()) {
        let mut s = gpui::Style { position: gpui::Position::Absolute, ..Default::default() };
        s.inset.top = px(0.0).into();
        s.inset.left = px(0.0).into();
        s.size.width = gpui::relative(1.0).into();
        s.size.height = gpui::relative(1.0).into();
        (window.request_layout(s, [], cx), ())
    }
    fn prepaint(&mut self, _: Option<&gpui::GlobalElementId>, _: Option<&gpui::InspectorElementId>, _: Bounds<gpui::Pixels>, _: &mut (), _: &mut Window, _: &mut App) {}
    fn paint(&mut self, _: Option<&gpui::GlobalElementId>, _: Option<&gpui::InspectorElementId>, bounds: Bounds<gpui::Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
        let focus = self.view.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.view.clone()), cx);
    }
}

impl gpui::Render for ServerDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.want_focus) {
            window.focus(&self.focus, cx);
        }
        let Some((c, s)) = self.look else { return div().into_any_element() };
        let mut shown = self.input.text().to_string();
        let empty = shown.is_empty();
        if self.focus.is_focused(window) {
            let at = self.input.cursor().min(shown.len());
            shown.insert(at, '|');
        }
        let push = |id: &'static str, label: SharedString, primary: bool| {
            let hover = c.hover;
            let d = div().id(id).flex_none().px_3().py_1().rounded_sm().cursor_pointer().border_1().border_color(c.primary).text_size(px(s * 12.0));
            if primary {
                let ph = c.primary_hover;
                d.bg(c.primary).text_color(gpui::rgb(0xffffff)).hover(move |x| x.bg(ph)).child(label)
            } else {
                d.text_color(c.primary).hover(move |x| x.bg(hover)).child(label)
            }
        };
        let mut card = div()
            .id("srv-card")
            .w(px(s * 620.0))
            .bg(c.toolbar)
            .rounded(px(s * 6.0))
            .border_1()
            .border_color(c.border)
            .shadow_lg()
            .p(px(s * 20.0))
            .flex()
            .flex_col()
            .gap(px(s * 10.0))
            .text_color(c.text)
            .on_click(|_, _, _| {})
            .child(div().text_size(px(s * 16.0)).font_weight(gpui::FontWeight::BOLD).child(crate::t!("server_prompt_title")))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(s * 8.0))
                    .child(
                        div()
                            .id("srv-input")
                            .flex_1()
                            .min_w(px(0.0))
                            .h(px(s * 32.0))
                            .flex()
                            .items_center()
                            .px(px(s * 10.0))
                            .rounded(px(s * 3.0))
                            .cursor_text()
                            .border_1()
                            .border_color(c.input_focus)
                            .bg(c.paper)
                            .text_color(if empty { c.text3 } else { c.text })
                            .text_size(px(s * 13.0))
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .child(SharedString::from(if empty { crate::t!("server_prompt_hint").to_string() } else { shown }))
                            .on_click(cx.listener(|t, _, window, cx| {
                                window.focus(&t.focus, cx);
                                cx.notify()
                            })),
                    )
                    .child(push("srv-open", crate::t!("open").into(), true).on_click(cx.listener(|t, _, _, cx| {
                        t.go(cx);
                        cx.notify()
                    })))
                    .child(push("srv-cancel", crate::t!("cancel").into(), false).on_click(cx.listener(|_, _, _, cx| cx.emit(ServerEvent::Close)))),
            )
            .child(div().text_size(px(s * 11.0)).text_color(c.text2).child(crate::t!("server_prompt_note")));
        if !self.status.is_empty() {
            card = card.child(div().id("srv-status").text_size(px(s * 12.0)).text_color(if self.busy { c.text2 } else { gpui::rgb(0xB3261E).into() }).child(SharedString::from(self.status.clone())));
        }
        if !self.recent.is_empty() {
            let mut list = div().flex().flex_col().child(
                div().text_size(px(s * 11.0)).text_color(c.text2).pb(px(s * 2.0)).child(crate::t!("server_recent_heading")),
            );
            for (i, a) in self.recent.iter().enumerate() {
                let (a1, hover) = (a.clone(), c.hover);
                list = list.child(
                    div()
                        .id(SharedString::from(format!("srv-recent-{i}")))
                        .px(px(s * 6.0))
                        .py(px(s * 3.0))
                        .rounded_sm()
                        .cursor_pointer()
                        .hover(move |x| x.bg(hover))
                        .text_size(px(s * 12.5))
                        .text_color(c.primary)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .child(SharedString::from(a.clone()))
                        .on_click(cx.listener(move |t, _, _, cx| {
                            t.put(&a1);
                            t.go(cx);
                            cx.notify()
                        })),
                );
            }
            card = card.child(list);
        }
        div()
            .id("srv-root")
            .absolute()
            .inset_0()
            .occlude()
            .key_context("jo_doc")
            .track_focus(&self.focus)
            .on_action(cx.listener(|t, _: &crate::Backspace, _, cx| {
                t.input.backspace();
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &crate::Delete, _, cx| {
                t.input.delete();
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &crate::Left, _, cx| {
                t.input.move_char(false, false);
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &crate::Right, _, cx| {
                t.input.move_char(true, false);
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &crate::SelectLeft, _, cx| {
                t.input.move_char(false, true);
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &crate::SelectRight, _, cx| {
                t.input.move_char(true, true);
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &crate::SelectAll, _, cx| {
                t.input.select_all();
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &crate::Home, _, cx| {
                t.input.move_to(0, false);
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &crate::End, _, cx| {
                let n = t.input.text().len();
                t.input.move_to(n, false);
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &crate::Paste, _, cx| {
                if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    let one_line = text.replace(['\r', '\n'], "");
                    crate::handler::replace(t, None, &one_line);
                }
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &crate::Enter, _, cx| {
                t.go(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|_, _: &crate::Cancel, _, cx| cx.emit(ServerEvent::Close)))
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::rgba(0x00000066))
            .child(card)
            .child(Sink { view: cx.entity() })
            .into_any_element()
    }
}
