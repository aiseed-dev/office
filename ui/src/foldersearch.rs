//! **Search in a folder**: the large dialog "Search a folder", shared by the home page and the
//! editors of aiseed-office.
//!
//! What is here:
//! - the text extractors (`extract_doc`, `extract_sheet`, `extract_any`) that give the
//!   search the text of docx, odt, xlsx and the like;
//! - `run`, the walk with the limits;
//! - [`FolderSearchDialog`], the dialog. It is laid out like a page of web search results: a
//!   search box at the top, a line with the counts, and one block for each file (the file name
//!   as a link, its path under it, and a few lines with the found words in bold). The replace
//!   in all files is revealed by the Replace toggle.

use crate::search::{self, FileHits, Match, Query, Tally};
use gpui::{
    div, prelude::*, px, relative, App, Bounds, Context, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, SharedString, UTF16Selection, Window,
};
use typeset::Editor;
use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};

/// The limits of one search. The walk runs on a background thread, and a long folder stops here.
pub const MAX_FILES: usize = 4000;
pub const MAX_HITS: usize = 3000;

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

/// Walks the folder with the limits above.
pub fn run(
    dir: &Path,
    term: &str,
    glob: &str,
    mode: search::Match,
    case: bool,
    extract: &dyn Fn(&Path) -> Option<String>,
) -> (Vec<FileHits>, Tally) {
    let q = Query {
        term: term.to_string(),
        glob: glob.to_string(),
        case,
        mode,
        max_files: MAX_FILES,
        max_hits: MAX_HITS,
        extract,
    };
    search::walk(dir, &q)
}


/// What the dialog asks its owner for.
pub enum SearchEvent {
    /// Open this file; the number is the byte where the first hit is (0: the top)
    Open(PathBuf, usize),
    /// Show the folder picker (the answer comes back with [`FolderSearchDialog::set_dir`])
    ChooseFolder(Option<PathBuf>),
    /// Close the dialog
    Close,
}

/// How many lines of a file are shown before "N more places".
const SNIPPETS: usize = 3;

/// The part of a long line to show: about 150 characters around the first found word.
fn shorten(text: &str, first: Option<usize>) -> String {
    let t = text.trim_start();
    let lead = text.len() - t.len();
    let chars: Vec<char> = t.chars().collect();
    if chars.len() <= 150 {
        return t.to_string();
    }
    let at = first.map(|b| t[..b.saturating_sub(lead).min(t.len())].chars().count()).unwrap_or(0);
    let from = at.saturating_sub(40);
    let to = (from + 150).min(chars.len());
    let mut s = String::new();
    if from > 0 {
        s.push('…');
    }
    s.extend(&chars[from..to]);
    if to < chars.len() {
        s.push('…');
    }
    s
}

/// The large dialog "Search a folder": a search box, the counts, and one block for each file
/// like the page of a web search. It searches the folder it is given with [`Self::set_dir`].
pub struct FolderSearchDialog {
    pub term: Editor,
    pub glob: Editor,
    pub repl: Editor,
    /// 0: the words, 1: the file pattern, 2: the replacement
    pub field: usize,
    pub show_replace: bool,
    /// Fuzzy (the default) or exact; the replace is always exact
    pub mode: Match,
    /// Upper and lower case are different (the exact search)
    pub case: bool,
    pub dir: Option<PathBuf>,
    pub hits: Vec<FileHits>,
    pub tally: Tally,
    pub searched: bool,
    pub busy: bool,
    /// The files whose lines are all shown ("N more places" pressed)
    pub expanded: HashSet<usize>,
    pub plan: Option<crate::replace::Plan>,
    pub status: String,
    /// The words of the last search, for the bold words
    shown: crate::fuzzy::Parsed,
    shown_opt: crate::fuzzy::Opt,
    run_id: u64,
    focus: FocusHandle,
    want_focus: bool,
    look: Option<(crate::theme::Chrome, f32)>,
}

impl EventEmitter<SearchEvent> for FolderSearchDialog {}

impl Focusable for FolderSearchDialog {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl FolderSearchDialog {
    pub fn new(cx: &mut Context<Self>) -> Self {
        FolderSearchDialog {
            term: Editor::new(""),
            glob: Editor::new(""),
            repl: Editor::new(""),
            field: 0,
            show_replace: false,
            mode: Match::Fuzzy,
            case: false,
            dir: None,
            hits: Vec::new(),
            tally: Tally::default(),
            searched: false,
            busy: false,
            expanded: HashSet::new(),
            plan: None,
            status: String::new(),
            shown: Default::default(),
            shown_opt: Default::default(),
            run_id: 0,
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
            self.clear_hits();
        }
    }

    fn clear_hits(&mut self) {
        self.hits.clear();
        self.tally = Tally::default();
        self.searched = false;
        self.expanded.clear();
        self.plan = None;
        self.status.clear();
    }

    /// Asks for the keyboard at the next drawing (when the dialog is opened).
    pub fn want_focus(&mut self) {
        self.want_focus = true;
    }

    /// Switches the replace fields on or off. The replace finds the text exactly, so the
    /// fuzzy search is switched to the exact one while it is shown.
    pub fn toggle_replace(&mut self) {
        self.show_replace = !self.show_replace;
        self.plan = None;
        if self.show_replace {
            // The list was made by the other kind of search
            if self.mode != Match::Exact {
                self.mode = Match::Exact;
                self.clear_hits();
            }
        } else if self.field == 2 {
            self.field = 0;
        }
    }

    /// Searches the folder for the words on a background thread, with the limits of [`run`].
    pub fn search(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = self.dir.clone() else {
            self.status = crate::t!("choose_folder_search").into();
            return;
        };
        let term = self.term.text().to_string();
        if term.trim().is_empty() {
            self.status = crate::t!("search_text_empty").into();
            return;
        }
        self.plan = None;
        self.expanded.clear();
        self.status.clear();
        self.busy = true;
        self.run_id += 1;
        let id = self.run_id;
        let (glob, mode, case) = (self.glob.text().to_string(), self.mode, self.case);
        self.shown_opt = crate::fuzzy::Opt { case, smart: mode == Match::Fuzzy };
        self.shown = crate::fuzzy::parse(&term, self.shown_opt);
        let task = cx
            .background_executor()
            .spawn(async move { run(&dir, &term, &glob, mode, case, &extract_any) });
        cx.spawn(async move |this, cx| {
            let (hits, tally) = task.await;
            let _ = this.update(cx, |t, cx| {
                if t.run_id == id {
                    t.hits = hits;
                    t.tally = tally;
                    t.searched = true;
                    t.busy = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The line under the search box: the counts, and the notes about files not read or the
    /// search stopped early.
    fn summary(&self) -> String {
        if self.busy {
            return crate::t!("fs_searching").to_string();
        }
        if !self.status.is_empty() {
            return self.status.clone();
        }
        if !self.searched {
            return String::new();
        }
        if self.hits.is_empty() {
            return crate::t!("fs_no_hits").to_string();
        }
        let t = &self.tally;
        let mut s = crate::tf!("fs_summary", t.matched, t.hits).to_string();
        if t.unread > 0 {
            s.push_str(&crate::tf!("not_read_2", t.unread));
        }
        if t.cut {
            s.push_str(crate::t!("stopped_early_too_many"));
        }
        s
    }

    /// Replace all, step 1: the plan (nothing is written; the confirmation shows it).
    pub fn replace_plan(&mut self) {
        let Some(dir) = self.dir.clone() else {
            self.status = crate::t!("choose_folder_search").into();
            return;
        };
        let term = self.term.text().to_string();
        if term.trim().is_empty() {
            self.status = crate::t!("search_text_empty").into();
            return;
        }
        // Exact and literal: the text as typed. The old formats (.doc, .xls) are only read
        let plan = odt::replace::plan_folder(
            &dir,
            &term,
            self.glob.text(),
            self.case,
            self.repl.text(),
            &odt::replace::old_format_text,
        );
        if plan.items.is_empty() {
            self.plan = None;
            self.status = crate::t!("replace_nothing").into();
            return;
        }
        self.status.clear();
        self.plan = Some(plan);
    }

    /// Replace all, step 2: the write, after the confirm button.
    pub fn replace_apply(&mut self) {
        let Some(plan) = self.plan.take() else { return };
        let r = odt::replace::apply_plan(&plan);
        let places: usize = r.done.iter().map(|d| d.1).sum();
        let mut msg = crate::tf!("replace_done", r.done.len(), places).to_string();
        if !r.failed.is_empty() {
            msg.push_str(". ");
            msg.push_str(&crate::tf!("replace_failed", r.failed.len()));
        }
        // The list showed the old text
        self.hits.clear();
        self.searched = false;
        self.status = msg;
    }

    fn editor_of(&mut self) -> &mut Editor {
        match self.field {
            0 => &mut self.term,
            2 => &mut self.repl,
            _ => &mut self.glob,
        }
    }

    fn next_field(&mut self, back: bool) {
        let n = if self.show_replace { 3 } else { 2 };
        self.field = if back { (self.field + n - 1) % n } else { (self.field + 1) % n };
    }
}

impl crate::HasEditor for FolderSearchDialog {
    fn editor(&mut self) -> &mut Editor {
        self.editor_of()
    }
    fn editor_ref(&self) -> &Editor {
        match self.field {
            0 => &self.term,
            2 => &self.repl,
            _ => &self.glob,
        }
    }
}

impl EntityInputHandler for FolderSearchDialog {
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

/// Hands the keyboard and the IME to the dialog while it has the focus (an element that draws
/// nothing; the platform needs it in the paint of the window).
struct Sink {
    view: Entity<FolderSearchDialog>,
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

impl gpui::Render for FolderSearchDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.want_focus) {
            window.focus(&self.focus, cx);
        }
        let Some((c, s)) = self.look else { return div().into_any_element() };
        let field = |this: &Self, i: usize, ed: &Editor, big: bool, ph: String, w: Option<f32>, cx: &mut Context<Self>| {
            let mut t = ed.text().to_string();
            if this.field == i && this.focus.is_focused(window) {
                let at = ed.cursor().min(t.len());
                t.insert(at, '|');
            }
            let shown = t.is_empty();
            div()
                .id(SharedString::from(format!("fsd-f{i}")))
                .when(w.is_none(), |d| d.flex_1().min_w(px(0.0)))
                .when(w.is_some(), |d| d.w(px(s * w.unwrap_or(0.0))).flex_none())
                .h(px(s * if big { 40.0 } else { 28.0 }))
                .flex()
                .items_center()
                .px(px(s * if big { 16.0 } else { 8.0 }))
                .rounded(px(s * if big { 20.0 } else { 3.0 }))
                .cursor_text()
                .border_1()
                .border_color(if this.field == i { c.input_focus } else { c.control_border })
                .bg(c.paper)
                .text_color(if shown { c.text3 } else { c.text })
                .text_size(px(s * if big { 15.0 } else { 12.5 }))
                .whitespace_nowrap()
                .overflow_hidden()
                .child(SharedString::from(if shown { ph } else { t }))
                .on_click(cx.listener(move |t, _, window, cx| {
                    t.field = i;
                    window.focus(&t.focus, cx);
                    cx.notify()
                }))
        };
        let push = |id: &'static str, label: SharedString, primary: bool| {
            let hover = c.hover;
            let d = div()
                .id(id)
                .flex_none()
                .px_3()
                .py_1()
                .rounded_sm()
                .cursor_pointer()
                .border_1()
                .border_color(c.primary)
                .text_size(px(s * 12.0));
            if primary {
                let ph = c.primary_hover;
                d.bg(c.primary).text_color(gpui::rgb(0xffffff)).hover(move |x| x.bg(ph)).child(label)
            } else {
                d.text_color(c.primary).hover(move |x| x.bg(hover)).child(label)
            }
        };
        // A choice shown as a small round mark and its label
        let choice = |id: &'static str, label: SharedString, on: bool, enabled: bool| {
            let hover = c.hover;
            div()
                .id(id)
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(s * 5.0))
                .px(px(s * 6.0))
                .py(px(s * 3.0))
                .rounded_sm()
                .text_size(px(s * 12.0))
                .text_color(if enabled { c.text } else { c.text3 })
                .when(enabled, |d| d.cursor_pointer().hover(move |x| x.bg(hover)))
                .child(
                    div()
                        .w(px(s * 12.0))
                        .h(px(s * 12.0))
                        .rounded_full()
                        .border_1()
                        .border_color(if enabled { c.primary } else { c.control_border })
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().when(on, |d| {
                            d.w(px(s * 6.0)).h(px(s * 6.0)).rounded_full().bg(if enabled { c.primary } else { c.text3 })
                        })),
                )
                .child(label)
        };
        let dir_line = match &self.dir {
            Some(d) => crate::tf!("fs_folder_line", d.display()).to_string(),
            None => crate::t!("fs_no_folder").to_string(),
        };
        let exact = self.mode == Match::Exact;
        let summary = self.summary();

        // ---- the results ----
        let body = if let Some(plan) = self.plan.clone() {
            crate::filemenu::replace_confirm(
                &crate::filemenu::ConfirmLook {
                    fg: c.text, dim: c.text2, accent: c.primary, hover: c.hover,
                    edge: c.control_border, bg: c.paper, scale: s,
                },
                &plan,
                cx,
                |t: &mut FolderSearchDialog, _cx| t.replace_apply(),
                |t: &mut FolderSearchDialog, _cx| t.plan = None,
            )
            .into_any_element()
        } else {
            let dir = self.dir.clone().unwrap_or_default();
            let mut list = div()
                .id("fsd-list")
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scroll()
                .rounded_sm()
                .bg(c.paper)
                .border_1()
                .border_color(c.control_border)
                .px(px(s * 16.0))
                .py(px(s * 10.0))
                .flex()
                .flex_col()
                .gap(px(s * 14.0));
            if self.hits.is_empty() && !self.busy {
                let note = if self.searched { crate::t!("fs_no_hits") } else { crate::t!("nothing_searched_yet") };
                list = list.child(div().text_size(px(s * 13.0)).text_color(c.text2).child(note));
            }
            let mut near_head = false;
            for (fi, f) in self.hits.iter().enumerate() {
                if f.near && !near_head {
                    near_head = true;
                    list = list.child(
                        div()
                            .text_size(px(s * 12.0))
                            .text_color(c.text2)
                            .border_b_1()
                            .border_color(c.divider)
                            .pb(px(s * 4.0))
                            .child(crate::t!("fs_near_head")),
                    );
                }
                let name = f.path.file_name().unwrap_or_default().to_string_lossy().to_string();
                // The folder of the file, relative to the searched folder (its own name at the top)
                let rel = match f.path.parent().and_then(|p| p.strip_prefix(&dir).ok()) {
                    Some(r) if !r.as_os_str().is_empty() => r.display().to_string(),
                    _ => dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                };
                let first_at = f.hits.first().map_or(0, |h| h.at);
                let path = f.path.clone();
                let hover = c.hover;
                let mut block = div().flex().flex_col().gap(px(s * 2.0)).child(
                    div()
                        .id(SharedString::from(format!("fsd-t-{fi}")))
                        .self_start()
                        .cursor_pointer()
                        .text_size(px(s * 16.0))
                        .text_color(c.primary)
                        .hover(|x| x.underline())
                        .child(SharedString::from(name))
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(SearchEvent::Open(path.clone(), first_at)))),
                );
                block = block.child(
                    div()
                        .text_size(px(s * 11.0))
                        .text_color(c.text3)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .child(SharedString::from(format!("{rel}   {}", search::human_size(f.size)))),
                );
                let all = self.expanded.contains(&fi);
                let shown_n = if all { f.hits.len() } else { f.hits.len().min(SNIPPETS) };
                for (hi, h) in f.hits.iter().take(shown_n).enumerate() {
                    let ranges = crate::fuzzy::highlights(h.text.trim_start(), &self.shown, self.shown_opt);
                    let first = ranges.first().map(|r| r.start);
                    let text = shorten(&h.text, first.map(|b| b + (h.text.len() - h.text.trim_start().len())));
                    let hl = crate::fuzzy::highlights(&text, &self.shown, self.shown_opt);
                    let style = gpui::HighlightStyle {
                        font_weight: Some(gpui::FontWeight::BOLD),
                        color: Some(c.text.into()),
                        ..Default::default()
                    };
                    let (path, at) = (f.path.clone(), h.at);
                    let styled = gpui::StyledText::new(SharedString::from(text))
                        .with_highlights(hl.into_iter().map(|r| (r, style)));
                    block = block.child(
                        div()
                            .id(SharedString::from(format!("fsd-h-{fi}-{hi}")))
                            .cursor_pointer()
                            .rounded_sm()
                            .px(px(s * 2.0))
                            .text_size(px(s * 12.5))
                            .text_color(c.text2)
                            .hover(move |x| x.bg(hover))
                            .child(styled)
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(SearchEvent::Open(path.clone(), at)))),
                    );
                }
                if f.hits.len() > SNIPPETS {
                    let label: SharedString = if all {
                        crate::t!("fs_fewer").into()
                    } else {
                        crate::tf!("fs_more_hits", f.hits.len() - SNIPPETS).into()
                    };
                    block = block.child(
                        div()
                            .id(SharedString::from(format!("fsd-more-{fi}")))
                            .self_start()
                            .cursor_pointer()
                            .text_size(px(s * 12.0))
                            .text_color(c.primary)
                            .hover(|x| x.underline())
                            .child(label)
                            .on_click(cx.listener(move |t, _, _, cx| {
                                if !t.expanded.remove(&fi) {
                                    t.expanded.insert(fi);
                                }
                                cx.notify()
                            })),
                    );
                }
                list = list.child(block);
            }
            list.into_any_element()
        };

        let mut card = div()
            .id("fsd-card")
            .w(relative(0.8))
            .h(relative(0.8))
            .min_w(px(s * 560.0))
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
            // A press inside the card does not reach the page under it
            .on_click(|_, _, _| {})
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(s * 18.0))
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(crate::t!("search_folder")),
                    )
                    .child(push("fsd-close", crate::t!("close").into(), false).on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(SearchEvent::Close)
                    }))),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(s * 8.0))
                    .child(field(self, 0, &self.term, true, crate::t!("fs_search_ph").to_string(), None, cx))
                    .child(push("fsd-go", crate::t!("search_enter").into(), true).on_click(cx.listener(|t, _, _, cx| {
                        t.search(cx);
                        cx.notify()
                    }))),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(s * 8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_size(px(s * 11.5))
                            .text_color(c.text2)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .child(SharedString::from(dir_line)),
                    )
                    .child(push("fsd-dir", crate::t!("fs_pick_folder").into(), false).on_click(cx.listener(|t, _, _, cx| {
                        cx.emit(SearchEvent::ChooseFolder(t.dir.clone()))
                    }))),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(s * 8.0))
                    .child(choice("fsd-fuzzy", crate::t!("fs_fuzzy").into(), !exact, !self.show_replace).on_click(
                        cx.listener(|t, _, _, cx| {
                            if !t.show_replace {
                                t.mode = Match::Fuzzy;
                            }
                            cx.notify()
                        }),
                    ))
                    .child(choice("fsd-exact", crate::t!("fs_exact").into(), exact, !self.show_replace).on_click(
                        cx.listener(|t, _, _, cx| {
                            if !t.show_replace {
                                t.mode = Match::Exact;
                            }
                            cx.notify()
                        }),
                    ))
                    .child(choice("fsd-case", crate::t!("fs_case").into(), self.case, exact).on_click(cx.listener(
                        |t, _, _, cx| {
                            if t.mode == Match::Exact {
                                t.case = !t.case;
                            }
                            cx.notify()
                        },
                    )))
                    .child(div().flex_1())
                    .child(field(self, 1, &self.glob, false, "*.docx".to_string(), Some(120.0), cx))
                    .child(choice("fsd-repl-toggle", crate::t!("fs_replace_toggle").into(), self.show_replace, true).on_click(
                        cx.listener(|t, _, _, cx| {
                            t.toggle_replace();
                            cx.notify()
                        }),
                    )),
            );
        if self.show_replace {
            card = card
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(s * 8.0))
                        .child(field(self, 2, &self.repl, false, crate::t!("replace_with_ph").to_string(), None, cx))
                        .child(push("fsd-replace", crate::t!("replace_all_files").into(), false).on_click(
                            cx.listener(|t, _, _, cx| {
                                t.replace_plan();
                                cx.notify()
                            }),
                        )),
                )
                .child(div().text_size(px(s * 11.0)).text_color(c.text2).child(crate::t!("fs_replace_exact")));
        }
        card = card
            .child(div().text_size(px(s * 12.5)).text_color(c.text2).child(SharedString::from(summary)))
            .child(body);

        div()
            .id("fsd-root")
            .absolute()
            .inset_0()
            .occlude()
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
                t.next_field(false);
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &crate::ShiftTab, _, cx| {
                t.next_field(true);
                cx.notify();
            }))
            .on_action(cx.listener(|t, _: &crate::Enter, _, cx| {
                t.search(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|_, _: &crate::Cancel, _, cx| cx.emit(SearchEvent::Close)))
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::rgba(0x00000066))
            .child(card)
            .child(Sink { view: cx.entity() })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_line_is_cut_around_the_found_word() {
        let t = format!("{}注文書{}", "あ".repeat(100), "い".repeat(100));
        let at = t.find("注文書").unwrap();
        let s = shorten(&t, Some(at));
        assert!(s.starts_with('…') && s.contains("注文書"), "{s}");
        assert!(s.chars().count() <= 152);
        assert_eq!(shorten("  短い", None), "短い");
    }
}
