//! **The dialog for a server** (File > Download from Server, File > Upload to Server, and the
//! Get from Server button and Upload to Server item of the folder panel).
//!
//! The address of a folder on the server is typed (or one of the addresses used before is
//! pressed). Then, by what the dialog is for ([`Mode`]):
//!
//! * Download: the folder is listed (a press on a folder opens it, `‹` goes up), a press on a
//!   file asks where to save it (the box holds the local path; Browse… opens the file dialog of
//!   the system; an existing file is asked about before it is replaced).
//! * Get: the same listing, with a check box in every row; Get downloads what is checked into
//!   the folder the folder panel shows. The names that exist there are asked about once.
//! * Upload: only the address of the folder to send to is asked.
//!
//! The dialog only asks. The app that owns it runs `sftp` (`face::sftp`) off the UI thread,
//! and reports the progress and the reason back with [`ServerDialog::set_status`].

use gpui::{
    div, prelude::*, px, App, Bounds, Context, ElementInputHandler, Entity, EntityInputHandler,
    EventEmitter, FocusHandle, Focusable, SharedString, UTF16Selection, Window,
};
use std::ops::Range;
use std::path::PathBuf;
use typeset::Editor;

/// What the dialog is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    /// File > Download from Server: one file, saved where the user says (the folder the save
    /// place starts in), and then opened
    Download(Option<PathBuf>),
    /// Folder panel > Get from Server: files and folders, into this folder
    Get(PathBuf),
    /// Upload: ask the folder on the server to send the named file or folder to
    Upload(String),
}

/// What an editor asks the app that embeds it for (the editor cannot open the dialog itself:
/// the dialog and the `sftp` calls belong to the app). The editor puts it in its
/// `server_ask`, and the app takes it.
#[derive(Clone, Debug)]
pub enum Ask {
    /// File > Download from Server (the folder the save place starts in)
    Download(Option<PathBuf>),
    /// Folder panel > Get from Server (the folder the panel shows)
    Get(PathBuf),
    /// Send this file or folder (File > Upload to Server, once the document is saved, and the
    /// item of the folder panel menu)
    Upload(PathBuf),
    /// A right click on a file or folder of the folder panel: the menu opens at the point
    Menu(PathBuf, gpui::Point<gpui::Pixels>),
}

/// Where the dialog is.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Stage {
    /// The box takes the address of a folder
    Address,
    /// A folder of the server is listed
    Browse,
    /// The box takes the local path to save the chosen file to
    Place,
    /// These files exist already; Enter replaces them
    Replace(Vec<String>),
}

/// What the dialog asks its owner for.
pub enum ServerEvent {
    /// The address was typed (the text as typed): list that folder (download, get), or send to
    /// that folder (upload)
    Open(String),
    /// A folder of the listing was pressed (its address, as `sftp://…`)
    List(String),
    /// Download this file (its address) to this local path
    Download(String, PathBuf),
    /// Get these (address, is a folder)
    Get(Vec<(String, bool)>),
    /// The names that exist were agreed to be replaced: go on with the Get
    ConfirmGet,
    /// Browse… was pressed: the owner opens the file dialog of the system, starting from the
    /// text of the box, and gives the answer back with [`ServerDialog::set_place`]
    BrowsePlace(String),
    /// Close the dialog
    Close,
}

/// The settings key that remembers the addresses (only the addresses, one text, separated
/// by spaces; a space in a path is written `%20`).
pub const SETTINGS_KEY: &str = "sftp_recent";
/// How many addresses are remembered.
const KEEP: usize = 8;

/// The addresses used before, newest first.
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
    mode: Mode,
    stage: Stage,
    /// The folder that is listed (the real path on the server) and what is in it
    listing: Option<(face::sftp::Addr, Vec<face::sftp::Item>)>,
    /// The file that was chosen (Download)
    chosen: Option<face::sftp::Addr>,
    /// What is checked (Get): the address and whether it is a folder
    picked: Vec<(face::sftp::Addr, bool)>,
    /// The place text for which the question about replacing was asked (Download)
    asked_replace: Option<String>,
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
            mode: Mode::Download(None),
            stage: Stage::Address,
            listing: None,
            chosen: None,
            picked: Vec::new(),
            asked_replace: None,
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

    /// Shows the dialog again for `mode`: the remembered addresses are read again and the box
    /// is empty.
    pub fn reopen(&mut self, mode: Mode) {
        self.mode = mode;
        self.stage = Stage::Address;
        self.listing = None;
        self.chosen = None;
        self.picked.clear();
        self.asked_replace = None;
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

    /// The line under the box: what is going on, or why it failed.
    pub fn status_line(&self) -> &str {
        &self.status
    }

    /// Says what is going on (`busy`: a connection is being made) or why it failed.
    pub fn set_status(&mut self, text: String, busy: bool) {
        self.status = text;
        self.busy = busy;
    }

    /// The folder was listed: shows it (Download and Get).
    pub fn show_listing(&mut self, real: face::sftp::Addr, items: Vec<face::sftp::Item>) {
        let mut items: Vec<_> = items.into_iter().filter(|i| !i.name.starts_with('.')).collect();
        items.truncate(crate::filelist::LIST_CAP);
        self.listing = Some((real, items));
        self.stage = Stage::Browse;
        self.status.clear();
        self.busy = false;
    }

    /// The place chosen in the file dialog of the system.
    pub fn set_place(&mut self, p: &std::path::Path) {
        if self.stage == Stage::Place {
            self.put(&p.to_string_lossy());
            self.asked_replace = None;
            self.status.clear();
        }
    }

    /// These files exist below the folder already (Get): asks whether to replace them.
    pub fn ask_replace(&mut self, names: Vec<String>) {
        self.stage = Stage::Replace(names);
        self.status.clear();
        self.busy = false;
    }

    fn put(&mut self, text: &str) {
        self.input = Editor::new(text);
        self.input.move_to(text.len(), false);
    }

    fn go(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        match self.stage.clone() {
            Stage::Address => {
                let t = self.input.text().trim().to_string();
                cx.emit(ServerEvent::Open(t));
            }
            Stage::Browse => self.get(cx),
            Stage::Place => {
                let t = self.input.text().trim().to_string();
                self.download(t, cx);
            }
            Stage::Replace(_) => {
                self.busy = true;
                cx.emit(ServerEvent::ConfirmGet);
            }
        }
    }

    /// Get was pressed (or Enter in the listing of a Get): what is checked is asked for.
    fn get(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.mode, Mode::Get(_)) || self.picked.is_empty() {
            return;
        }
        self.busy = true;
        let v = self.picked.iter().map(|(a, d)| (a.url(), *d)).collect();
        cx.emit(ServerEvent::Get(v));
    }

    /// Enter in the Place stage: a name that exists is asked about once.
    fn download(&mut self, text: String, cx: &mut Context<Self>) {
        let Some(file) = self.chosen.clone() else { return };
        if text.is_empty() {
            return;
        }
        let mut to = PathBuf::from(&text);
        if to.is_dir() {
            to = to.join(face::sftp::local_name(&file));
        }
        let key = to.to_string_lossy().to_string();
        if to.exists() && self.asked_replace.as_deref() != Some(key.as_str()) {
            self.status = crate::tf!("server_replace", to.file_name().unwrap_or_default().to_string_lossy()).to_string();
            self.asked_replace = Some(key);
            return;
        }
        self.busy = true;
        cx.emit(ServerEvent::Download(file.url(), to));
    }

    /// A file of the listing was pressed (Download): the box becomes the place to save it to.
    fn choose(&mut self, file: face::sftp::Addr) {
        let name = face::sftp::local_name(&file);
        let at = match &self.mode {
            Mode::Download(Some(d)) => d.join(&name),
            _ => PathBuf::from(&name),
        };
        self.chosen = Some(file);
        self.stage = Stage::Place;
        self.asked_replace = None;
        self.status.clear();
        self.put(&at.to_string_lossy());
    }

    /// Checks or unchecks an item (Get).
    fn toggle(&mut self, a: face::sftp::Addr, is_dir: bool) {
        let url = a.url();
        if let Some(i) = self.picked.iter().position(|(p, _)| p.url() == url) {
            self.picked.remove(i);
        } else {
            self.picked.push((a, is_dir));
        }
    }

    /// Esc: an open question is only closed; else the dialog closes.
    fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.busy && matches!(self.stage, Stage::Replace(_)) {
            return;
        }
        if matches!(self.stage, Stage::Replace(_)) {
            self.stage = Stage::Browse;
            self.status.clear();
        } else if self.asked_replace.take().is_some() {
            self.status.clear();
        } else {
            cx.emit(ServerEvent::Close);
        }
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
        let input_box = |this: &Self, id: &'static str, hint: SharedString, cx: &mut Context<Self>| {
            let mut shown = this.input.text().to_string();
            let empty = shown.is_empty();
            if this.focus.is_focused(window) {
                let at = this.input.cursor().min(shown.len());
                shown.insert(at, '|');
            }
            div()
                .id(id)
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
                .child(SharedString::from(if empty { hint.to_string() } else { shown }))
                .on_click(cx.listener(|t, _, window, cx| {
                    window.focus(&t.focus, cx);
                    cx.notify()
                }))
        };
        let title = |text: String| div().text_size(px(s * 16.0)).font_weight(gpui::FontWeight::BOLD).child(SharedString::from(text));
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
            .on_click(|_, _, _| {});
        let stage = self.stage.clone();
        match stage {
            Stage::Address => {
                let upload = matches!(self.mode, Mode::Upload(_));
                let head = match &self.mode {
                    Mode::Upload(name) => crate::tf!("server_upload_title", name).to_string(),
                    _ => crate::t!("server_prompt_title").to_string(),
                };
                let go_label: SharedString = if upload { crate::t!("server_upload_button").into() } else { crate::t!("open").into() };
                card = card.child(title(head)).child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(s * 8.0))
                        .child(input_box(self, "srv-input", crate::t!("server_prompt_hint").into(), cx))
                        .child(push("srv-open", go_label, true).on_click(cx.listener(|t, _, _, cx| {
                            t.go(cx);
                            cx.notify()
                        })))
                        .child(push("srv-cancel", crate::t!("cancel").into(), false).on_click(cx.listener(|_, _, _, cx| cx.emit(ServerEvent::Close)))),
                );
                card = card.child(div().text_size(px(s * 11.0)).text_color(c.text2).child(crate::t!("server_prompt_note")));
            }
            Stage::Browse => {
                let many = matches!(self.mode, Mode::Get(_));
                let (here, items) = self.listing.clone().unwrap_or_else(|| (face::sftp::Addr { user: None, host: String::new(), port: None, path: String::new() }, Vec::new()));
                card = card.child(title(here.url())).child(
                    div().text_size(px(s * 11.0)).text_color(c.text2).child(if many { crate::t!("server_get_hint") } else { crate::t!("server_pick_file") }),
                );
                let hover = c.hover;
                let mut list = div().id("srv-list").flex().flex_col().max_h(px(s * 340.0)).overflow_y_scroll();
                if let Some(up) = here.parent() {
                    let name = up.name();
                    let name = if name.is_empty() { "/".to_string() } else { name };
                    list = list.child(
                        div()
                            .id("srv-up")
                            .px(px(s * 6.0))
                            .py(px(s * 3.0))
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(move |x| x.bg(hover))
                            .text_size(px(s * 12.5))
                            .text_color(c.primary)
                            .child(SharedString::from(format!("‹ {}", crate::tf!("up", name))))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(ServerEvent::List(up.url()));
                                cx.notify()
                            })),
                    );
                }
                if items.is_empty() {
                    list = list.child(div().px(px(s * 6.0)).py(px(s * 3.0)).text_size(px(s * 12.0)).text_color(c.text2).child(crate::t!("folder_empty")));
                }
                for (i, it) in items.iter().enumerate() {
                    let at = here.join(&it.name);
                    let is_dir = it.is_dir;
                    let on = self.picked.iter().any(|(p, _)| p.url() == at.url());
                    let at1 = at.clone();
                    let at2 = at.clone();
                    let mut row = div()
                        .id(SharedString::from(format!("srv-item-{i}")))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(s * 6.0))
                        .px(px(s * 6.0))
                        .py(px(s * 3.0))
                        .rounded_sm()
                        .hover(move |x| x.bg(hover));
                    if many {
                        row = row.child(
                            div()
                                .id(SharedString::from(format!("srv-check-{i}")))
                                .flex_none()
                                .w(px(s * 14.0))
                                .h(px(s * 14.0))
                                .border_1()
                                .border_color(c.primary)
                                .rounded(px(s * 2.0))
                                .cursor_pointer()
                                .bg(if on { c.primary } else { c.paper })
                                .text_size(px(s * 10.0))
                                .text_color(gpui::rgb(0xffffff))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(if on { "✓" } else { "" })
                                .on_click(cx.listener(move |t, _, _, cx| {
                                    t.toggle(at1.clone(), is_dir);
                                    cx.notify()
                                })),
                        );
                    }
                    let label = if is_dir { format!("▸ {}", it.name) } else { it.name.clone() };
                    row = row.child(
                        div()
                            .id(SharedString::from(format!("srv-name-{i}")))
                            .flex_1()
                            .min_w(px(0.0))
                            .cursor_pointer()
                            .text_size(px(s * 12.5))
                            .text_color(if is_dir { c.primary } else { c.text })
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .child(SharedString::from(label))
                            .on_click(cx.listener(move |t, _, _, cx| {
                                if is_dir {
                                    cx.emit(ServerEvent::List(at2.url()));
                                } else if many {
                                    t.toggle(at2.clone(), false);
                                } else {
                                    t.choose(at2.clone());
                                }
                                cx.notify()
                            })),
                    );
                    if !is_dir {
                        row = row.child(div().flex_none().text_size(px(s * 11.0)).text_color(c.text3).child(SharedString::from(it.size.to_string())));
                    }
                    list = list.child(row);
                }
                card = card.child(list);
                let mut foot = div().flex().flex_row().items_center().gap(px(s * 8.0));
                if many {
                    let n = self.picked.len();
                    foot = foot.child(
                        push("srv-get", SharedString::from(crate::tf!("server_get_button", n).to_string()), n > 0).on_click(cx.listener(|t, _, _, cx| {
                            t.get(cx);
                            cx.notify()
                        })),
                    );
                }
                foot = foot.child(push("srv-cancel", crate::t!("cancel").into(), false).on_click(cx.listener(|_, _, _, cx| cx.emit(ServerEvent::Close))));
                card = card.child(foot);
            }
            Stage::Place => {
                let name = self.chosen.as_ref().map(|a| a.name()).unwrap_or_default();
                card = card.child(title(crate::tf!("server_place_title", name).to_string())).child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(s * 8.0))
                        .child(input_box(self, "srv-place", "".into(), cx))
                        .child(push("srv-browse", crate::t!("server_browse").into(), false).on_click(cx.listener(|t, _, _, cx| {
                            cx.emit(ServerEvent::BrowsePlace(t.input.text().to_string()));
                            cx.notify()
                        }))),
                );
                card = card.child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(s * 8.0))
                        .child(push("srv-download", crate::t!("server_download_button").into(), true).on_click(cx.listener(|t, _, _, cx| {
                            t.go(cx);
                            cx.notify()
                        })))
                        .child(push("srv-cancel", crate::t!("cancel").into(), false).on_click(cx.listener(|_, _, _, cx| cx.emit(ServerEvent::Close)))),
                );
            }
            Stage::Replace(names) => {
                card = card.child(title(crate::t!("server_replace_title").to_string()));
                let mut list = div().flex().flex_col().text_size(px(s * 12.5));
                for n in names.iter().take(8) {
                    list = list.child(SharedString::from(n.clone()));
                }
                if names.len() > 8 {
                    list = list.child(SharedString::from(crate::tf!("more_not_shown_2", names.len() - 8).to_string()));
                }
                card = card.child(list).child(div().text_size(px(s * 12.0)).text_color(c.text2).child(crate::t!("server_replace_keys"))).child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(s * 8.0))
                        .child(push("srv-replace", crate::t!("server_replace_button").into(), true).on_click(cx.listener(|t, _, _, cx| {
                            t.go(cx);
                            cx.notify()
                        })))
                        .child(push("srv-cancel", crate::t!("cancel").into(), false).on_click(cx.listener(|t, _, _, cx| {
                            t.cancel(cx);
                            cx.notify()
                        }))),
                );
            }
        }
        if !self.status.is_empty() {
            card = card.child(div().id("srv-status").text_size(px(s * 12.0)).text_color(if self.busy { c.text2 } else { gpui::rgb(0xB3261E).into() }).child(SharedString::from(self.status.clone())));
        }
        if self.stage == Stage::Address && !self.recent.is_empty() {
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
            .on_action(cx.listener(|t, _: &crate::Cancel, _, cx| {
                t.cancel(cx);
                cx.notify();
            }))
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::rgba(0x00000066))
            .child(card)
            .child(Sink { view: cx.entity() })
            .into_any_element()
    }
}
