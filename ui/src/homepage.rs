//! The home page of the desktop app, as Euro-Office's start page draws it: a list at the left
//! (Home, Open local file, plus our Open folder), and at the right the tiles that create a new
//! document or spreadsheet and the recent files. Once a folder is chosen the side strips appear and
//! the files of the folder are listed in the files panel at the right.
//!
//! The page holds no state and does not know what a tab is. The shell passes what to show and
//! gets back an [`Act`] for every press.
//!
//! ```text
//! ui::homepage::page(&chrome, scale, &Data { recent, folder, entries, rest }, cx,
//!     |v, act, cx| v.home_act(act, cx))
//! ```

use crate::folder;
use crate::glyph::{tab_icon, TabIcon};
use crate::theme::Chrome;
use gpui::{div, prelude::*, px, Context, Div, SharedString, Stateful};
use std::path::{Path, PathBuf};

/// What a press on the page asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// A native (adoc) document
    NewDoc,
    /// A Markdown document that saves as `.md`
    NewMd,
    /// The Home view of the right side (the New tiles and the recent files)
    ShowHome,
    /// The Templates view of the right side
    ShowTemplates,
    /// The `i`-th template of the Templates view
    Template(usize),
    /// A workbook that saves as `.sheet.adoc`
    NewSheet,
    /// A Word document: the compatible mode, Save proposes `.docx`
    NewDocx,
    /// An Excel workbook: Save proposes `.xlsx`
    NewXlsx,
    /// The file dialog
    OpenLocal,
    /// The folder dialog
    OpenFolder,
    /// The `i`-th recent file
    Recent(usize),
    /// The `i`-th entry of the folder list (a file opens, a folder is entered)
    Entry(usize),
    /// The parent of the shown folder
    FolderUp,
    /// The folder files button of the right strip: opens or closes the files panel
    ToggleFiles,
    /// "Search a folder" of the left list: opens the large search dialog
    SearchFolder,
    /// "Download from Server" of the left list: opens the dialog of the File page's item
    Download,
    /// The copies of documents and workbooks that ended without being saved
    ShowRecover,
    /// The `i`-th copy of that list
    Recover(usize),
    /// The advanced settings of the app
    ShowSettings,
    /// The version, the license and the components
    ShowAbout,
}

/// What the right side of the page shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    /// The New tiles and the recent files
    #[default]
    Home,
    Templates,
    Recover,
    Settings,
    About,
}

/// What the page shows.
pub struct Data<'a> {
    /// The recent files, newest first
    pub recent: &'a [PathBuf],
    /// The remembered folder, when there is one
    pub folder: Option<&'a Path>,
    /// Its entries (already capped)
    pub entries: &'a [folder::Entry],
    /// How many entries were cut off by the cap
    pub rest: usize,
    /// Whether the files panel at the right is open
    pub files_open: bool,
    /// What the right side shows
    pub view: View,
    /// The templates of the Templates view
    pub templates: &'a [PathBuf],
    /// The copies that can be opened again: the name of the original and the copy. The left
    /// list has "Recover" only when there are some
    pub recover: &'a [(String, PathBuf)],
}

/// Width of the left list and of one tile (px at 100%; the sizes of Euro-Office's start page).
pub const SIDE_W: f32 = 288.0;
pub const TILE: f32 = 172.0;

const BADGE_DOC: u32 = 0x3d8ebf;
const BADGE_SHEET: u32 = 0x52a527;

/// The kind of tab icon for a file name.
pub fn icon_of(p: &Path) -> TabIcon {
    match p.file_name().map(|n| folder::kind_of(&n.to_string_lossy())) {
        Some(k) if k.is_sheet() => TabIcon::Sheet,
        _ => TabIcon::Doc,
    }
}

fn pressed<V: 'static>(
    d: Stateful<Div>,
    act: Act,
    cx: &mut Context<V>,
    on: &std::rc::Rc<dyn Fn(&mut V, Act, &mut Context<V>)>,
) -> Stateful<Div> {
    let on = on.clone();
    d.cursor_pointer().on_click(cx.listener(move |v, _, _, cx| {
        on(v, act, cx);
        cx.notify();
    }))
}

/// A line of the left list: an icon in a 32 px square and the label.
fn side_item(c: &Chrome, s: f32, id: &'static str, on: bool, icon: impl IntoElement, label: SharedString) -> Stateful<Div> {
    let (hover, border, fg) = (c.hover, c.control_border, c.text);
    div()
        .id(id)
        .h(px(s * 48.0))
        .mx(px(s * 16.0))
        .px(px(s * 8.0))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(s * 8.0))
        .rounded(px(s * 4.0))
        .text_size(px(s * 14.0))
        .text_color(fg)
        .when(on, |d| d.bg(c.pressed))
        .hover(move |x| x.bg(hover))
        .child(
            div()
                .w(px(s * 32.0))
                .h(px(s * 32.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(s * 4.0))
                .border_1()
                .border_color(border)
                .child(icon),
        )
        .child(label)
}

fn svg_icon(name: &str, size: f32, color: gpui::Rgba) -> gpui::Svg {
    gpui::svg().path(SharedString::from(format!("icons/{name}.svg"))).size(px(size)).text_color(color)
}

/// One tile that creates a document: the page picture with its badge, and the label.
fn tile(c: &Chrome, s: f32, id: impl Into<gpui::ElementId>, sheet: bool, badge_text: impl Into<SharedString>, label: SharedString) -> Stateful<Div> {
    let badge_text: SharedString = badge_text.into();
    let (hover, pane) = (c.pressed, c.hover);
    let badge = gpui::rgb(if sheet { BADGE_SHEET } else { BADGE_DOC });
    let line = gpui::rgb(if sheet { 0xc9e3bd } else { 0xb9d3e6 });
    let picture = if sheet {
        // A white sheet with a grid of green cells
        let mut g = div().w(px(s * 108.0)).h(px(s * 80.0)).bg(gpui::rgb(0xffffff)).p(px(s * 4.0)).flex().flex_col().gap(px(s * 2.0));
        for _ in 0..5 {
            let mut r = div().flex().flex_row().gap(px(s * 2.0));
            for _ in 0..6 {
                r = r.child(div().w(px(s * 14.0)).h(px(s * 11.0)).bg(line));
            }
            g = g.child(r);
        }
        g
    } else {
        // A white page with blue lines
        let mut p = div().w(px(s * 80.0)).h(px(s * 100.0)).bg(gpui::rgb(0xffffff)).p(px(s * 10.0)).flex().flex_col().gap(px(s * 4.0));
        for k in 0..7 {
            p = p.child(div().w(px(s * if k == 0 { 40.0 } else { 60.0 })).h(px(s * 8.0)).bg(line));
        }
        p
    };
    div()
        .id(id)
        .w(px(s * TILE))
        .h(px(s * TILE))
        .flex_none()
        .relative()
        .flex()
        .flex_col()
        .items_center()
        .justify_between()
        .pt(px(s * 24.0))
        .pb(px(s * 14.0))
        .rounded(px(s * 4.0))
        .bg(pane)
        .hover(move |x| x.bg(hover))
        .text_size(px(s * 14.0))
        .text_color(c.text)
        .child(div().h(px(s * 100.0)).flex().items_end().child(picture))
        .child(
            div()
                .absolute()
                .top(px(s * 14.0))
                .left(px(s * 10.0))
                .px(px(s * 6.0))
                .h(px(s * 28.0))
                .flex()
                .items_center()
                .rounded(px(s * 5.0))
                .bg(badge)
                .text_size(px(s * 15.0))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(gpui::rgb(0xffffff))
                .child(badge_text),
        )
        .child(div().max_w(px(s * (TILE - 16.0))).whitespace_nowrap().overflow_hidden().child(label))
}

/// The tiles of a template list, as Euro-Office's File > New shows them: a blank document (or
/// spreadsheet, `blank_sheet`) first, then one tile for every template. Home and the File page of
/// both editors draw them with this. `on` gets `None` for the blank tile and `Some(i)` for the
/// `i`-th template of `list`. The tile ids are `<id>-blank` and `<id>-<i>`.
pub fn template_tiles<V: 'static>(
    c: &Chrome,
    s: f32,
    list: &[PathBuf],
    blank_sheet: bool,
    id: &'static str,
    cx: &mut Context<V>,
    on: impl Fn(&mut V, Option<usize>, &mut Context<V>) + 'static,
) -> Div {
    let on: std::rc::Rc<dyn Fn(&mut V, Option<usize>, &mut Context<V>)> = std::rc::Rc::new(on);
    let press = |d: Stateful<Div>, pick: Option<usize>, cx: &mut Context<V>| {
        let on = on.clone();
        d.cursor_pointer().on_click(cx.listener(move |v, _, _, cx| {
            on(v, pick, cx);
            cx.notify();
        }))
    };
    let label = if blank_sheet { crate::t!("home_blank_sheet") } else { crate::t!("home_blank_doc") };
    let mut tiles = div().flex().flex_row().flex_wrap().gap(px(s * 32.0)).child(press(
        tile(c, s, SharedString::from(format!("{id}-blank")), blank_sheet, "ADOC", label.into()),
        None,
        cx,
    ));
    for (i, p) in list.iter().enumerate() {
        let stem = p.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let sheet = p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
            crate::template::SHEET.iter().any(|x| e.eq_ignore_ascii_case(x))
        });
        let t = tile(c, s, SharedString::from(format!("{id}-{i}")), sheet, badge_of(p), stem.into());
        tiles = tiles.child(press(t, Some(i), cx));
    }
    tiles
}

/// The badge of a template tile: its extension in capitals
fn badge_of(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default()
}

fn heading(c: &Chrome, s: f32, text: SharedString) -> Div {
    div().mt(px(s * 28.0)).mb(px(s * 8.0)).text_size(px(s * 14.0)).font_weight(gpui::FontWeight::BOLD).text_color(c.text).child(text)
}

/// A line of a file list: the icon of its kind, the name and (dimmed) where it is.
fn file_row(c: &Chrome, s: f32, id: SharedString, kind: TabIcon, name: String, place: Option<String>) -> Stateful<Div> {
    let hover = c.hover;
    let (fill, ink) = match kind {
        TabIcon::Sheet => (gpui::rgb(0x3a8056), gpui::rgb(0xffffff)),
        _ => (gpui::rgb(0x446995), gpui::rgb(0xffffff)),
    };
    div()
        .id(id)
        .h(px(s * 32.0))
        .px(px(s * 8.0))
        .flex_none()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(s * 10.0))
        .rounded(px(s * 4.0))
        .text_size(px(s * 12.0))
        .text_color(c.text)
        .hover(move |x| x.bg(hover))
        .child(tab_icon(kind, s * 18.0, fill, ink))
        .child(div().min_w(px(s * 200.0)).max_w(px(s * 320.0)).whitespace_nowrap().overflow_hidden().child(SharedString::from(name)))
        .children(place.map(|p| {
            div().flex_1().min_w(px(0.0)).whitespace_nowrap().overflow_hidden().text_color(c.text3).child(SharedString::from(p))
        }))
}

/// The whole page (the left list and the scrolling right side).
pub fn page<V: 'static>(
    c: &Chrome,
    s: f32,
    data: &Data,
    // The right side of the Settings and About views, which the caller makes
    body: Option<gpui::AnyElement>,
    cx: &mut Context<V>,
    on: impl Fn(&mut V, Act, &mut Context<V>) + 'static,
) -> Stateful<Div> {
    let on: std::rc::Rc<dyn Fn(&mut V, Act, &mut Context<V>)> = std::rc::Rc::new(on);
    let side = div()
        .w(px(s * SIDE_W))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .pt(px(s * 8.0))
        .bg(c.tab_bar)
        .child(pressed(
            side_item(c, s, "home-side-home", data.view == View::Home, tab_icon(TabIcon::Home, s * 18.0, c.text, c.text), crate::t!("home_home").into()),
            Act::ShowHome,
            cx,
            &on,
        ))
        .child(pressed(
            side_item(c, s, "home-side-templates", data.view == View::Templates, svg_icon("home-templates", s * 18.0, c.text), crate::t!("home_templates").into()),
            Act::ShowTemplates,
            cx,
            &on,
        ))
        .child(pressed(
            side_item(c, s, "home-side-open", false, svg_icon("fm-open", s * 18.0, c.text), crate::t!("home_open_local").into()),
            Act::OpenLocal,
            cx,
            &on,
        ))
        .child(pressed(
            side_item(c, s, "home-side-folder", false, svg_icon("py-folder", s * 18.0, c.text), crate::t!("open_folder").into()),
            Act::OpenFolder,
            cx,
            &on,
        ))
        .child(pressed(
            side_item(c, s, "home-side-search", false, svg_icon("rail-search", s * 18.0, c.text), crate::t!("search_folder").into()),
            Act::SearchFolder,
            cx,
            &on,
        ))
        .child(pressed(
            side_item(c, s, "home-side-download", false, svg_icon("home-download", s * 18.0, c.text), crate::t!("download_from_server").into()),
            Act::Download,
            cx,
            &on,
        ))
        .children((!data.recover.is_empty() || data.view == View::Recover).then(|| {
            pressed(
                side_item(c, s, "home-side-recover", data.view == View::Recover, svg_icon("recover", s * 18.0, c.text), crate::t!("recover").into()),
                Act::ShowRecover,
                cx,
                &on,
            )
        }))
        // What is about the app and not about files, at the bottom
        .child(div().flex_1())
        .child(pressed(
            side_item(c, s, "home-side-settings", data.view == View::Settings, svg_icon("fm-opts", s * 18.0, c.text), crate::t!("advanced_settings").into()),
            Act::ShowSettings,
            cx,
            &on,
        ))
        .child(
            pressed(
                side_item(c, s, "home-side-about", data.view == View::About, svg_icon("fm-info", s * 18.0, c.text), crate::t!("about").into()),
                Act::ShowAbout,
                cx,
                &on,
            )
            .mb(px(s * 8.0)),
        );

    let tiles = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(s * 32.0))
        .child(pressed(tile(c, s, "home-new-doc", false, "ADOC", crate::t!("home_new_doc").into()), Act::NewDoc, cx, &on))
        .child(pressed(tile(c, s, "home-new-md", false, "MD", crate::t!("home_new_md").into()), Act::NewMd, cx, &on))
        .child(pressed(tile(c, s, "home-new-docx", false, "DOCX", crate::t!("home_new_docx").into()), Act::NewDocx, cx, &on))
        .child(pressed(tile(c, s, "home-new-sheet", true, "ADOC", crate::t!("home_new_sheet").into()), Act::NewSheet, cx, &on))
        .child(pressed(tile(c, s, "home-new-xlsx", true, "XLSX", crate::t!("home_new_xlsx").into()), Act::NewXlsx, cx, &on));

    let mut main = div()
        .id("home-main")
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .overflow_y_scroll()
        .bg(c.toolbar)
        .px(px(s * 48.0))
        .pt(px(s * 32.0))
        .pb(px(s * 32.0))
        .flex()
        .flex_col();

    if data.view == View::Templates {
        let list = data.templates;
        // The Templates view: a blank document first, then the templates, as tiles
        let on2 = on.clone();
        let tiles = template_tiles(c, s, list, false, "home-tpl", cx, move |v: &mut V, pick, cx| match pick {
            None => on2(v, Act::NewDoc, cx),
            Some(i) => on2(v, Act::Template(i), cx),
        });
        main = main
            .child(div().mb(px(s * 12.0)).text_size(px(s * 14.0)).font_weight(gpui::FontWeight::BOLD).text_color(c.text).child(crate::t!("home_templates")))
            .child(tiles);
        if list.is_empty() {
            main = main.child(div().mt(px(s * 16.0)).text_size(px(s * 12.0)).text_color(c.text3).child(crate::t!("no_templates")));
        }
    } else if data.view == View::Recover {
        main = main
            .child(div().mb(px(s * 12.0)).text_size(px(s * 14.0)).font_weight(gpui::FontWeight::BOLD).text_color(c.text).child(crate::t!("recover")))
            .child(div().mb(px(s * 12.0)).text_size(px(s * 12.0)).text_color(c.text2).child(crate::t!("home_recover_note")));
        for (i, (name, copy)) in data.recover.iter().enumerate() {
            // The name of the original, and the kind of the copy (a workbook's copy is an xlsx)
            let p = Path::new(name);
            let icon = if copy.extension().is_some_and(|e| e == "xlsx") { TabIcon::Sheet } else { TabIcon::Doc };
            let shown = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| name.clone());
            let place = p.parent().map(|d| d.display().to_string()).filter(|d| !d.is_empty());
            let row = file_row(c, s, SharedString::from(format!("home-recover-{i}")), icon, shown, place);
            main = main.child(pressed(row, Act::Recover(i), cx, &on));
        }
    } else {
        main = main
            .child(div().mb(px(s * 12.0)).text_size(px(s * 14.0)).font_weight(gpui::FontWeight::BOLD).text_color(c.text).child(crate::t!("home_create_new")))
            .child(tiles)
            .child(heading(c, s, crate::t!("home_recent_files").into()));
        if data.recent.is_empty() {
            main = main.child(div().text_size(px(s * 12.0)).text_color(c.text3).child(crate::t!("home_no_files")));
        }
        for (i, p) in data.recent.iter().enumerate() {
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let place = p.parent().map(|d| d.display().to_string());
            let row = file_row(c, s, SharedString::from(format!("home-recent-{i}")), icon_of(p), name, place);
            main = main.child(pressed(row, Act::Recent(i), cx, &on));
        }
    }

    // Our own part: the button that chooses a folder, until one is chosen
    match data.folder {
        _ if data.view != View::Home => {}
        None => {
            main = main
                .child(div().h(px(s * 24.0)))
                .child(pressed(
                    div()
                        .id("home-folder-btn")
                        .w(px(s * 170.0))
                        .h(px(s * 36.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(s * 2.0))
                        .bg(c.primary)
                        .hover({
                            let h = c.primary_hover;
                            move |x| x.bg(h)
                        })
                        .text_size(px(s * 12.0))
                        .text_color(gpui::rgb(0xffffff))
                        .child(crate::t!("open_folder")),
                    Act::OpenFolder,
                    cx,
                    &on,
                ));
        }
        // The files of the folder are listed in the files panel at the right
        Some(_) => {}
    }

    // The strips of icons at both edges, as the editors draw them (shown only with a folder). Only the folder files button
    // works without a document; the others are drawn dimmed.
    let strip_l = crate::sidestrip::strip(false, c, s)
        .child(crate::sidestrip::button("ls-find", "rail-search", &crate::t!("side_find"), false, false, c, s))
        .child(crate::sidestrip::button("ls-comments", "rail-comments", &crate::t!("lp_comments"), false, false, c, s));
    let strip_r = crate::sidestrip::strip(true, c, s)
        .child(crate::sidestrip::button("rs-cell", "side-cell", &crate::t!("side_cell"), false, false, c, s))
        .child(crate::sidestrip::button("rs-shape", "side-shape", &crate::t!("rp_shape_settings"), false, false, c, s))
        .child(crate::sidestrip::button("rs-image", "side-image", &crate::t!("rp_image_settings"), false, false, c, s))
        .child(div().flex_none().w(px(s * 20.0)).h(px(1.0)).bg(c.divider))
        .child(crate::sidestrip::button("rs-table", "instable", &crate::t!("table_settings"), false, false, c, s))
        .child(pressed(
            crate::sidestrip::button("rs-files", "py-folder", &crate::t!("files_what_folder"), data.files_open, true, c, s),
            Act::ToggleFiles,
            cx,
            &on,
        ));

    // The files panel: the same list as the editors' folder panel (ui::filelist), in a card
    // 220 px wide on the pane colour, as the editors draw their right panel.
    let panel = (data.files_open && data.folder.is_some()).then(|| {
        let look = crate::filelist::Look { fg: c.text, dim: c.text2, hover: c.hover, scale: s };
        let mut d = div()
            .id("home-files-panel")
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .overflow_y_scroll()
            .p(px(s * 8.0))
            .flex()
            .flex_col()
            .gap(px(s * 2.0))
            .child(div().text_size(px(s * 12.5)).font_weight(gpui::FontWeight::BOLD).text_color(c.text).child(crate::t!("files_what_folder")))
            .child(crate::filelist::header(&look, data.folder));
        if let Some(dir) = data.folder {
            if let Some(top) = crate::filelist::up_row(&look, dir) {
                d = d.child(pressed(top, Act::FolderUp, cx, &on));
            }
            if data.entries.is_empty() {
                d = d.child(crate::filelist::empty(&look));
            }
            for (i, e) in data.entries.iter().enumerate() {
                let row = crate::filelist::row(&look, i, e, false);
                let can = e.kind.can_open() || e.kind == folder::Kind::Folder;
                d = d.child(if can { pressed(row, Act::Entry(i), cx, &on) } else { row });
            }
            if let Some(note) = crate::filelist::rest_note(&look, data.rest) {
                d = d.child(note);
            }
        }
        div()
            .flex_none()
            .w(px(s * (220.0 + 6.0)))
            .h_full()
            .bg(c.pane)
            .pl(px(s * 4.0))
            .pr(px(s * 2.0))
            .pt(px(s * 4.0))
            .pb(px(s * 8.0))
            .child(div().w_full().h_full().rounded(px(crate::theme::size::RADIUS_TOOLBAR)).bg(c.toolbar).flex().flex_row().child(d))
    });

    // The strips appear once a folder is chosen: the project folder is then decided.
    let with_strips = data.folder.is_some();
    div()
        .id("home-page")
        .flex_1()
        .min_h(px(0.0))
        .flex()
        .flex_row()
        .children(with_strips.then_some(strip_l))
        .child(side)
        .child(match body {
            Some(b) => div().flex_1().min_w(px(0.0)).h_full().flex().flex_col().child(b).into_any_element(),
            None => main.into_any_element(),
        })
        .children(panel)
        .children(with_strips.then_some(strip_r))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sheet_name_gets_the_sheet_icon() {
        assert_eq!(icon_of(Path::new("/a/台帳.sheet.adoc")), TabIcon::Sheet);
        assert_eq!(icon_of(Path::new("/a/報告.adoc")), TabIcon::Doc);
    }
}
