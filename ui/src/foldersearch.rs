//! **Search in a folder**, shared by writer, calc and the home page of the app.
//!
//! What is here:
//! - the text extractors (`extract_doc`, `extract_sheet`, `extract_any`) that give the
//!   search the text of docx, odt, xlsx and the like;
//! - `run` (the walk with the limits) and `peek_text` (the lines around a hit);
//! - the drawing of the hit list and of the peek box (`hit_list`, `peek_box`);
//! - [`FolderSearch`], a panel with its own fields that the home page of the app shows. The
//!   editors keep their own fields (they also hold the replace), and draw with the same pieces.

use crate::search::{self, FileHits, Query, Tally};
use gpui::{
    div, prelude::*, px, App, Bounds, Context, ElementInputHandler, Entity, EntityInputHandler,
    EventEmitter, FocusHandle, Focusable, Rgba, SharedString, Stateful, UTF16Selection, Window,
};
use typeset::Editor;
use std::ops::Range;
use std::path::{Path, PathBuf};

/// The limits of one search. The walk runs on the thread that asks, so a long folder stops here.
pub const MAX_FILES: usize = 4000;
pub const MAX_HITS: usize = 3000;

/// Where the hit rows were drawn (index of file, index of hit, x, y, w, h): for the checks
/// that press a row by its place.
pub type ListBox = std::rc::Rc<std::cell::RefCell<Vec<(usize, usize, f32, f32, f32, f32)>>>;

/// The text of a word-processor file: docx and doc through ooxml, the rest as the folder-wide
/// replace reads them, so that the search finds every file the replace changes.
pub fn extract_doc(p: &Path) -> Option<String> {
    let e = p.extension().and_then(|x| x.to_str())?.to_ascii_lowercase();
    if e != "docx" && e != "doc" {
        return odt::replace::text_of(p);
    }
    let bytes = std::fs::read(p).ok()?;
    let (doc, _) = if e == "doc" {
        ooxml::word97::read(std::io::Cursor::new(bytes)).ok()?
    } else {
        ooxml::read(std::io::Cursor::new(bytes)).ok()?
    };
    Some(doc.body_text())
}

/// The text of a workbook, one line for each row of a sheet (so that the line number of a hit
/// is near the row of the cell). Other files (docx, odt) are read as the replace reads them.
pub fn extract_sheet(p: &Path) -> Option<String> {
    let e = p.extension().and_then(|x| x.to_str())?.to_ascii_lowercase();
    let f = std::fs::File::open(p).ok()?;
    let f = std::io::BufReader::new(f);
    let book = match e.as_str() {
        "xlsx" => sheet::xlsx::read(f).ok()?.0,
        "xls" => sheet::xls::read(f).ok()?.0,
        "ods" => sheet::ods::read(f).ok()?.0,
        _ => return odt::replace::text_of(p),
    };
    let mut out = String::new();
    for sh in &book.sheets {
        out.push_str(&format!("[{}]\n", sh.name));
        let (rows, cols) = sh.extent();
        for r in 0..rows {
            let mut line = String::new();
            for c in 0..cols {
                let v = sh.get(book::Pos::new(r, c)).map(|x| x.value.display()).unwrap_or_default();
                if !line.is_empty() {
                    line.push('\t');
                }
                line.push_str(&v);
            }
            out.push_str(line.trim_end());
            out.push('\n');
        }
    }
    Some(out)
}

/// A workbook is read as cells, any other file as a document.
pub fn extract_any(p: &Path) -> Option<String> {
    let e = p.extension().and_then(|x| x.to_str()).map(|x| x.to_ascii_lowercase());
    match e.as_deref() {
        Some("xlsx" | "xls" | "ods") => extract_sheet(p),
        _ => extract_doc(p),
    }
}

/// Walks the folder with the limits above. Case is ignored.
pub fn run(
    dir: &Path,
    term: &str,
    glob: &str,
    extract: &dyn Fn(&Path) -> Option<String>,
) -> (Vec<FileHits>, Tally) {
    let q = Query {
        term: term.to_string(),
        glob: glob.to_string(),
        case: false,
        max_files: MAX_FILES,
        max_hits: MAX_HITS,
        extract,
    };
    search::walk(dir, &q)
}

/// The lines around a hit, with line numbers. A file that cannot be read as text (a workbook)
/// shows the line of the hit only.
pub fn peek_text(path: &Path, line: u32, text: &str) -> String {
    match std::fs::read_to_string(path).ok() {
        Some(b) => {
            let lines: Vec<&str> = b.split('\n').collect();
            let i = (line as usize).saturating_sub(1);
            let from = i.saturating_sub(6);
            let to = (i + 7).min(lines.len());
            lines[from..to]
                .iter()
                .enumerate()
                .map(|(k, l)| format!("{:05} {l}", from + k + 1))
                .collect::<Vec<_>>()
                .join("\n")
        }
        None => format!("{line:05} {text}"),
    }
}

/// The colours of the pieces below.
#[derive(Clone, Copy)]
pub struct Look {
    pub fg: Rgba,
    pub dim: Rgba,
    /// The colour of the buttons and of a file's heading
    pub accent: Rgba,
    pub hover: Rgba,
    pub edge: Rgba,
    pub bg: Rgba,
    pub scale: f32,
}

/// The list of hits: a heading for each file and a row for each hit. `on` is told which hit was
/// pressed. `rec` takes the place of every row when it is given.
pub fn hit_list<V: 'static>(
    look: &Look,
    hits: &[FileHits],
    at: Option<(usize, usize)>,
    height: Option<f32>,
    rec: Option<ListBox>,
    cx: &mut Context<V>,
    on: impl Fn(&mut V, usize, usize, &mut Context<V>) + 'static,
) -> Stateful<gpui::Div> {
    let s = look.scale;
    let on = std::rc::Rc::new(on);
    let mut list = div()
        .id("fd-list")
        .overflow_y_scroll()
        .p_2()
        .rounded_sm()
        .bg(look.bg)
        .border_1()
        .border_color(look.edge)
        .flex()
        .flex_col()
        .gap_0p5()
        .text_size(px(s * 12.0));
    list = match height {
        Some(h) => list.flex_none().h(px(s * h)),
        None => list.flex_1().min_h(px(s * 60.0)),
    };
    if hits.is_empty() {
        list = list.child(div().text_color(look.dim).child(crate::t!("nothing_searched_yet")));
    }
    for (fi, f) in hits.iter().enumerate() {
        list = list.child(
            div().mt_1().text_color(look.accent).child(SharedString::from(format!(
                "{}   {}   {}",
                f.path.file_name().unwrap_or_default().to_string_lossy(),
                search::human_size(f.size),
                f.path.parent().map(|d| d.display().to_string()).unwrap_or_default()
            ))),
        );
        for (hi, h) in f.hits.iter().enumerate() {
            let line: String = h.text.chars().take(120).collect();
            let hover = look.hover;
            let on = on.clone();
            let mut row = div()
                .id(SharedString::from(format!("fd-h-{fi}-{hi}")))
                .relative()
                .px_1()
                .rounded_sm()
                .cursor_pointer()
                .bg(if at == Some((fi, hi)) { hover } else { gpui::rgba(0) })
                .hover(move |x| x.bg(hover))
                .whitespace_nowrap()
                .overflow_hidden()
                .child(SharedString::from(format!("{:05} {line}", h.line)))
                .on_click(cx.listener(move |v, _, _, cx| {
                    on(v, fi, hi, cx);
                    cx.notify()
                }));
            if let Some(rec) = rec.clone() {
                row = row.child(
                    gpui::canvas(
                        move |b: Bounds<gpui::Pixels>, _, _| {
                            rec.borrow_mut().push((
                                fi,
                                hi,
                                f32::from(b.origin.x),
                                f32::from(b.origin.y),
                                f32::from(b.size.width),
                                f32::from(b.size.height),
                            ));
                        },
                        |_, _: (), _, _| {},
                    )
                    .absolute()
                    .size_full(),
                );
            }
            list = list.child(row);
        }
    }
    list
}

/// The box under the list: the lines around the chosen hit.
pub fn peek_box(look: &Look, peek: &str, mono: Option<&'static str>, min_h: f32) -> Stateful<gpui::Div> {
    let s = look.scale;
    let b = div()
        .id("fd-peek")
        .flex_1()
        .min_h(px(s * min_h))
        .overflow_y_scroll()
        .p_2()
        .rounded_sm()
        .bg(look.bg)
        .border_1()
        .border_color(look.edge)
        .text_size(px(s * 12.0));
    let b = match mono {
        Some(f) => b.font_family(f),
        None => b,
    };
    b.child(SharedString::from(if peek.is_empty() {
        crate::t!("pick_hit_surroundings_appear").to_string()
    } else {
        peek.to_string()
    }))
}

/// A press of the panel that the owner has to carry out.
pub enum SearchEvent {
    /// Open this file (the Load button)
    Open(PathBuf),
}

/// The search panel of the home page: two fields (the text and the file pattern), the list of
/// hits, the Load button and the lines around the chosen hit. It searches the folder it is
/// given with [`FolderSearch::set_dir`].
pub struct FolderSearch {
    pub term: Editor,
    pub glob: Editor,
    /// 0 for the text, 1 for the file pattern
    pub field: usize,
    pub dir: Option<PathBuf>,
    pub hits: Vec<FileHits>,
    pub tally: Tally,
    pub at: Option<(usize, usize)>,
    pub peek: String,
    pub status: String,
    focus: FocusHandle,
    want_focus: bool,
    look: Option<(crate::theme::Chrome, f32)>,
}

impl EventEmitter<SearchEvent> for FolderSearch {}

impl Focusable for FolderSearch {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl FolderSearch {
    pub fn new(cx: &mut Context<Self>) -> Self {
        FolderSearch {
            term: Editor::new(""),
            glob: Editor::new(""),
            field: 0,
            dir: None,
            hits: Vec::new(),
            tally: Tally::default(),
            at: None,
            peek: String::new(),
            status: String::new(),
            focus: cx.focus_handle(),
            want_focus: true,
            look: None,
        }
    }

    /// The colours and the scale for the next drawing.
    pub fn set_look(&mut self, chrome: crate::theme::Chrome, scale: f32) {
        self.look = Some((chrome, scale));
    }

    /// The folder to search. A different folder clears the hits of the old one.
    pub fn set_dir(&mut self, dir: Option<&Path>) {
        if self.dir.as_deref() != dir {
            self.dir = dir.map(|d| d.to_path_buf());
            self.hits.clear();
            self.tally = Tally::default();
            self.at = None;
            self.peek.clear();
            self.status.clear();
        }
    }

    /// Asks for the keyboard at the next drawing (when the panel is opened).
    pub fn want_focus(&mut self) {
        self.want_focus = true;
    }

    /// Searches the folder for the text, on this thread, with the limits of [`run`].
    pub fn search(&mut self) {
        let Some(dir) = self.dir.clone() else {
            self.status = crate::t!("choose_folder_search").into();
            return;
        };
        let term = self.term.text().to_string();
        if term.trim().is_empty() {
            self.status = crate::t!("search_text_empty").into();
            return;
        }
        self.at = None;
        self.peek.clear();
        let (hits, tally) = run(&dir, &term, self.glob.text(), &extract_any);
        self.hits = hits;
        self.tally = tally;
        self.status = search::tally_message(&tally);
    }

    /// Chooses a hit. Nothing is opened: the lines around it are shown.
    pub fn choose(&mut self, fi: usize, hi: usize) {
        let Some(f) = self.hits.get(fi) else { return };
        let Some(h) = f.hits.get(hi) else { return };
        self.at = Some((fi, hi));
        self.peek = peek_text(&f.path, h.line, &h.text);
        self.status = crate::tf!(
            "line_load_below_opens",
            f.path.file_name().unwrap_or_default().to_string_lossy().to_string(),
            h.line.to_string()
        )
        .to_string();
    }

    /// The Load button: asks the owner to open the file of the chosen hit.
    pub fn load(&mut self, cx: &mut Context<Self>) {
        let Some((fi, _)) = self.at else {
            self.status = crate::t!("pick_hit_first_load").into();
            return;
        };
        if let Some(f) = self.hits.get(fi) {
            cx.emit(SearchEvent::Open(f.path.clone()));
        }
    }

    fn editor_of(&mut self) -> &mut Editor {
        if self.field == 0 { &mut self.term } else { &mut self.glob }
    }
}

impl crate::HasEditor for FolderSearch {
    fn editor(&mut self) -> &mut Editor {
        self.editor_of()
    }
    fn editor_ref(&self) -> &Editor {
        if self.field == 0 { &self.term } else { &self.glob }
    }
}

impl EntityInputHandler for FolderSearch {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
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
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        sel: Option<Range<usize>>,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

/// Hands the keyboard and the IME to the panel while it has the focus (an element that draws
/// nothing; the platform needs it in the paint of the window).
struct Sink {
    view: Entity<FolderSearch>,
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
    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, ()) {
        let mut s = gpui::Style { position: gpui::Position::Absolute, ..Default::default() };
        s.inset.top = px(0.0).into();
        s.inset.left = px(0.0).into();
        s.size.width = gpui::relative(1.0).into();
        s.size.height = gpui::relative(1.0).into();
        (window.request_layout(s, [], cx), ())
    }
    fn prepaint(&mut self, _: Option<&gpui::GlobalElementId>, _: Option<&gpui::InspectorElementId>, _: Bounds<gpui::Pixels>, _: &mut (), _: &mut Window, _: &mut App) {}
    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<gpui::Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.view.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.view.clone()), cx);
    }
}

impl gpui::Render for FolderSearch {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.want_focus) {
            window.focus(&self.focus, cx);
        }
        let Some((c, s)) = self.look else { return div().into_any_element() };
        let look = Look { fg: c.text, dim: c.text2, accent: c.primary, hover: c.hover, edge: c.control_border, bg: c.toolbar, scale: s };
        let field = |this: &Self, i: usize, ed: &Editor, grow: bool, ph: &'static str| {
            let mut t = ed.text().to_string();
            if this.field == i && this.focus.is_focused(window) {
                let at = ed.cursor().min(t.len());
                t.insert(at, '|');
            }
            let shown = t.is_empty();
            div()
                .id(SharedString::from(format!("fds-{i}")))
                .when(grow, |d| d.flex_1().min_w(px(0.0)))
                .when(!grow, |d| d.w(px(s * 90.0)).flex_none())
                .px_2()
                .py_1()
                .rounded_sm()
                .cursor_text()
                .border_1()
                .border_color(if this.field == i { c.input_focus } else { c.control_border })
                .bg(c.paper)
                .text_color(if shown { c.text3 } else { c.text })
                .text_size(px(s * 12.5))
                .whitespace_nowrap()
                .overflow_hidden()
                .child(SharedString::from(if shown { ph.to_string() } else { t }))
                .on_click(cx.listener(move |t, _, window, cx| {
                    t.field = i;
                    window.focus(&t.focus, cx);
                    cx.notify()
                }))
        };
        let push = |id: &'static str, label: SharedString| {
            let hover = look.hover;
            div()
                .id(id)
                .flex_none()
                .px_3()
                .py_1()
                .rounded_sm()
                .cursor_pointer()
                .border_1()
                .border_color(look.accent)
                .text_color(look.accent)
                .text_size(px(s * 12.0))
                .hover(move |x| x.bg(hover))
                .child(label)
        };
        let folder_note = match &self.dir {
            Some(d) => crate::tf!("folder_2", d.display()).to_string(),
            None => crate::t!("no_folder_chosen_yet").to_string(),
        };
        let f0 = field(self, 0, &self.term, true, crate::t!("side_find"));
        let f1 = field(self, 1, &self.glob, false, "*.docx");
        let list = hit_list(&look, &self.hits, self.at, None, None, cx, |t: &mut FolderSearch, fi, hi, _| t.choose(fi, hi));
        div()
            .id("home-search-panel")
            .relative()
            .key_context("jo_doc")
            .track_focus(&self.focus)
            .on_action(cx.listener(|t, _: &crate::Backspace, _, cx| {
                t.editor_of().backspace();
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &crate::Delete, _, cx| {
                t.editor_of().delete();
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &crate::Left, _, cx| {
                t.editor_of().move_char(false, false);
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &crate::Right, _, cx| {
                t.editor_of().move_char(true, false);
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &crate::SelectLeft, _, cx| {
                t.editor_of().move_char(false, true);
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &crate::SelectRight, _, cx| {
                t.editor_of().move_char(true, true);
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &crate::SelectAll, _, cx| {
                t.editor_of().select_all();
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &crate::Home, _, cx| {
                t.editor_of().move_to(0, false);
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &crate::End, _, cx| {
                let n = t.editor_of().text().len();
                t.editor_of().move_to(n, false);
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &crate::Paste, _, cx| {
                if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    let one_line = text.replace(['\r', '\n'], " ");
                    crate::handler::replace(t, None, &one_line);
                }
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &crate::Tab, _, cx| {
                t.field = 1 - t.field;
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &crate::ShiftTab, _, cx| {
                t.field = 1 - t.field;
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &crate::Enter, _, cx| {
                t.search();
                cx.notify();
            }))
            .flex_none()
            .w(px(s * 340.0))
            .h_full()
            .bg(c.pane)
            .p(px(s * 8.0))
            .flex()
            .flex_col()
            .gap(px(s * 6.0))
            .text_color(c.text)
            .child(div().text_size(px(s * 12.5)).font_weight(gpui::FontWeight::BOLD).child(crate::t!("search_folder")))
            .child(div().flex().flex_row().gap(px(s * 6.0)).child(f0).child(f1))
            .child(push("fds-go", crate::t!("search_enter").into()).on_click(cx.listener(|t, _, _, cx| {
                t.search();
                cx.notify()
            })))
            .child(div().text_size(px(s * 11.0)).text_color(c.text2).whitespace_nowrap().overflow_hidden().child(SharedString::from(folder_note)))
            .child(div().text_size(px(s * 11.0)).text_color(c.text2).child(SharedString::from(self.status.clone())))
            .child(list)
            .child(div().flex().flex_row().items_center().gap_2().child(push("fds-load", crate::t!("load").into()).on_click(cx.listener(|t, _, _, cx| {
                t.load(cx);
                cx.notify()
            }))))
            .child(peek_box(&look, &self.peek, None, 80.0))
            .child(Sink { view: cx.entity() })
            .into_any_element()
    }
}
