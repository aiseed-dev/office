//! "Press everything" sweeps of the writer, beyond the ribbon buttons: every entry of every list
//! and gallery, every entry of every context menu, every dialog, and every page of the File menu
//! (the owner asked for these on 2026-12-13).
//!
//! Each sweep is one test, so a failure names the entry (label and id) in its message. The
//! entries are read from the same data the screen draws (`list_items`, `menu_items`,
//! `file_menu`, `ribbon::WRITER`), so a new entry is covered without touching this file. The
//! coverage tests at the end fail when something exists that no sweep reached, unless it is
//! listed in a skip list with the reason.
//!
//! Nothing here needs a display. Settings live in a temp HOME (`book::lang::home`), and
//! anything that would open a file dialog, start a process, print or write outside a temp
//! folder is in a skip list.

use crate::*;
use std::collections::BTreeSet;

/// Ribbon ids that open a native file dialog or write into the folder of the document
/// (the same ones `menu_run_tests::DIALOG` leaves out).
const EXTERNAL: &[&str] = &[
    "open", "save", "pdf", "plug-macros", "insimage", "text-from-file", "inschart", "macros-record",
];

/// List entries that start an external action (a file dialog, a settings write) and are
/// not pressed: (list kind, key or "*" for all, reason).
const LIST_SKIP: &[(&str, &str, &str)] = &[
    ("insimage", "file", "opens a native file dialog"),
    ("f-export", "*", "writes a file through a native save dialog"),
    ("user-font", "*", "writes the user's settings.toml"),
];

fn skipped(kind: &str, key: &str) -> Option<&'static str> {
    LIST_SKIP.iter().find(|(k, e, _)| *k == kind && (*e == "*" || *e == key)).map(|(_, _, why)| *why)
}

struct Blank;
impl gpui::Render for Blank {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        gpui::div()
    }
}

/// A window (for the handlers that take one) and a writer.
fn setup(cx: &mut gpui::TestAppContext) -> (gpui::WindowHandle<Blank>, gpui::Entity<Writer>) {
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    let win = cx.add_window(|_, _| Blank);
    (win, w)
}

/// Runs `f` with the writer, its context and a window.
fn with<R>(
    win: &gpui::WindowHandle<Blank>,
    w: &gpui::Entity<Writer>,
    cx: &mut gpui::TestAppContext,
    f: impl FnOnce(&mut Writer, &mut gpui::Window, &mut gpui::Context<Writer>) -> R,
) -> R {
    win.update(cx, |_, window, app| w.update(app, |this, cx| f(this, window, cx))).unwrap()
}

/// Something that takes the keyboard or dims the screen is open: a dialog, a panel, a menu, a
/// list, the File page.
pub(crate) fn anything_open(this: &Writer) -> bool {
    this.in_panel()
        || this.dialog_open()
        || this.menu_at.is_some()
        || this.gallery_open
        || this.more_open
        || this.zoom_menu_open
        || this.wc_open
        || this.rp_combo.is_some()
        || this.quit_ask
        || this.xr_open
        || this.lk_open
        || this.fm_open
        || this.tab == 0
        || this.macro_dlg.is_some()
        || this.painter.is_some()
        || this.shape_draw.is_some()
        || this.tool.is_some()
        || this.hf_edit.is_some()
}

/// Presses Esc until nothing is open. Returns how many presses it took, or an error text.
pub(crate) fn close_with_esc(this: &mut Writer, cx: &mut gpui::Context<Writer>) -> Result<usize, String> {
    for n in 0..12 {
        if !anything_open(this) {
            return Ok(n);
        }
        this.cancel_now(cx);
    }
    Err("still open after 12 presses of Esc".into())
}

/// A small document with a heading, a paragraph and a table, in the compatible (docx) form, so
/// that the look buttons act directly.
fn seed(this: &mut Writer, cx: &mut gpui::Context<Writer>) {
    let _ = close_with_esc(this, cx);
    this.native = false;
    this.switch_target(Target::Body);
    this.draw_sel = None;
    this.shape_sel = None;
    this.set_doc(Document::plain("見出し\n本文の字。"));
    this.ed.select_all();
}

/// The text being edited is the text of the place of the caret. When it is not, the next key
/// writes the one over the other (the whole body into a cell).
fn editor_holds_its_place(this: &Writer) -> Result<(), String> {
    let there = this.target_text(this.target);
    if there.as_deref() == Some(this.ed.text()) {
        return Ok(());
    }
    Err(format!("{:?}: the editor has {:?}, the document {there:?}", this.target, this.ed.text()))
}

/// Every button of the ribbon with the caret in a cell of a table, in a docx and in an adoc.
#[gpui::test]
fn every_button_in_a_cell_leaves_the_editor_at_its_place(cx: &mut gpui::TestAppContext) {
    let (win, w) = setup(cx);
    let (mut bad, mut pressed) = (Vec::new(), 0);
    let ids: BTreeSet<&str> =
        face::ribbon::base().iter().flat_map(|t| t.cmds.iter()).filter(|c| c.ready && c.apps.doc && !EXTERNAL.contains(&c.id)).map(|c| c.id).collect();
    for native in [false, true] {
        for id in &ids {
            with(&win, &w, cx, |this, _, cx| {
                prepare_scene(this, Scene::Table, cx);
                this.native = native;
                assert!(matches!(this.target, Target::Cell { .. }));
                editor_holds_its_place(this).expect("the scene");
                this.run_cmd(id, cx);
                if let Err(e) = editor_holds_its_place(this) {
                    bad.push(format!("{id} (adoc: {native}): {e}"));
                }
                let _ = close_with_esc(this, cx);
            });
            pressed += 1;
        }
    }
    assert!(pressed > 100, "only {pressed} buttons");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A dialog or panel that asks for an OK is open (Enter confirms it).
fn modal(this: &Writer) -> bool {
    // The panels of `dialog_open` (watermark, comment, bookmarks ...) are edited in place and
    // close with Esc or their own buttons: Enter there is a newline or "add", not an OK
    this.dlg.is_some()
        || this.url_open
        || this.tbl_open
        || this.fl_job.is_some()
        || this.style_new.is_some()
        || this.quit_ask
}

/// Something other than a list is open (a dialog, a panel, the File page, a mode).
pub(crate) fn opened_something(this: &Writer) -> bool {
    this.open_list.is_none() && anything_open(this)
}

/// Tab, Shift+Tab and typed letters while a dialog, a prompt or a panel is open: the document
/// behind it (its text and everything the paragraphs hold) stays as it was. What was open may
/// close or change; the keys are not for the page.
fn keys_stay_out_of_document(this: &mut Writer, window: &mut gpui::Window, cx: &mut gpui::Context<Writer>, what: &str) {
    this.flush_target();
    let before = (this.doc.clone(), this.ed.text().to_string());
    for (name, step) in [("Tab", 0), ("Shift+Tab", 1), ("letters", 2), ("Tab again", 0)] {
        if !opened_something(this) {
            return;
        }
        match step {
            0 => this.a_tab(&ui::Tab, window, cx),
            1 => this.a_shift_tab(&ui::ShiftTab, window, cx),
            _ => {
                // Typing in the header or footer is editing the document
                // and in a mode (pen, format painter, drawing a shape) the typing goes back to
                // the text, as it did
                if this.hf_edit.is_some()
                    || this.wm_edit
                    || this.cmt_edit
                    || this.tool.is_some()
                    || this.painter.is_some()
                    || this.shape_draw.is_some()
                    || this.pen.is_some()
                {
                    return;
                }
                this.replace_text_in_range(None, "xq", window, cx)
            }
        }
        this.flush_target();
        let now = (this.doc.clone(), this.ed.text().to_string());
        // In the header or footer Tab puts a tab there; the body stays as it was
        if this.hf_edit.is_some() {
            assert!(now.0.blocks == before.0.blocks, "{what}: {name} in the header or footer changed the body");
            continue;
        }
        // The text of the document editor is what the dialog edits when it has a field
        let editing_elsewhere = this.in_panel() || this.macro_dlg.is_some();
        assert!(
            now.0 == before.0 && (editing_elsewhere || now.1 == before.1),
            "{what}: {name} reached the document (text {:?} -> {:?})",
            before.1.chars().take(40).collect::<String>(),
            now.1.chars().take(40).collect::<String>()
        );
    }
}

/// Dialogs that were opened by the sweeps: what -> opened with OK default confirmed
type Dialogs = std::collections::BTreeMap<String, &'static str>;

/// Dialogs where Enter with the values the dialog shows does not close it, or does not apply:
/// (a part of `what`, reason). Each one is a bug or a design that was looked at.
const ENTER_SKIP: &[(&str, &str)] = &[];

/// Checks what `act` opened. The first run has left something open: Esc must close it. Then
/// `act` runs again; when a dialog that asks for OK is open, Enter must confirm it with the
/// values it shows, without a panic, and close it.
fn dialog_probe(
    win: &gpui::WindowHandle<Blank>,
    w: &gpui::Entity<Writer>,
    cx: &mut gpui::TestAppContext,
    what: &str,
    act: &dyn Fn(&mut Writer, &mut gpui::Window, &mut gpui::Context<Writer>),
    seen: &mut Dialogs,
) {
    // The thing is open (`act` ran): the keys that belong to it never reach the document
    with(win, w, cx, |this, window, cx| {
        // The macro window is a code editor of its own: Tab indents there
        if opened_something(this) && this.macro_dlg.is_none() {
            keys_stay_out_of_document(this, window, cx, what);
        }
    });
    with(win, w, cx, |this, _, cx| {
        if let Some(d) = &this.dlg {
            seen.insert(format!("dlgkind:{:?}", d.kind), "");
        }
        if let Err(e) = close_with_esc(this, cx) {
            panic!("{what}: Esc: {e}");
        }
    });
    let how = with(win, w, cx, |this, window, cx| {
        act(this, window, cx);
        if !modal(this) {
            // A panel or a mode: closes with Esc (checked above), Enter is a plain key there
            let _ = close_with_esc(this, cx);
            return "esc";
        }
        let skip = ENTER_SKIP.iter().any(|(k, _)| what.contains(k));
        // The first Enter may only commit the field that has the keyboard
        this.enter(&ui::Enter, window, cx);
        if modal(this) {
            this.enter(&ui::Enter, window, cx);
        }
        let mut how = "esc+enter";
        if modal(this) {
            if this.dlg.is_some() && !this.dlg_can_ok() {
                // The OK button is greyed with the default values (an address is needed)
                how = "esc, OK is disabled with the defaults";
            } else if !skip {
                panic!("{what}: still open after Enter with the default values: {}", this.status);
            }
        }
        no_unwired(this, what);
        if let Err(e) = close_with_esc(this, cx) {
            panic!("{what}: after Enter: {e}");
        }
        how
    });
    seen.insert(what.to_string(), how);
}

fn leak(s: &str) -> &'static str {
    Box::leak(s.to_string().into_boxed_str())
}

/// At most this many entries of a long list are pressed (the font list has hundreds, and the
/// number depends on the machine): the first, the last and evenly spaced ones between.
const LONG_LIST: usize = 30;

fn sample<T: Clone>(v: Vec<T>) -> Vec<T> {
    if v.len() <= LONG_LIST {
        return v;
    }
    (0..LONG_LIST).map(|i| v[i * (v.len() - 1) / (LONG_LIST - 1)].clone()).collect()
}

fn no_unwired(this: &Writer, what: &str) {
    let st = this.status.to_string();
    assert!(!st.contains("未配線"), "{what}: unwired: {st}");
}

// The sweeps are slow, and the coverage test needs what each of them saw, so each runs once
// per test binary and the other tests wait for it and read the result.
fn run_list_sweep(cx: &mut gpui::TestAppContext) -> &'static ListSeen {
    static R: std::sync::OnceLock<ListSeen> = std::sync::OnceLock::new();
    R.get_or_init(|| run_list_sweep_once(cx))
}
fn run_ctx_sweep(cx: &mut gpui::TestAppContext) -> &'static CtxSeen {
    static R: std::sync::OnceLock<CtxSeen> = std::sync::OnceLock::new();
    R.get_or_init(|| run_ctx_sweep_once(cx))
}
fn run_dialog_sweep(cx: &mut gpui::TestAppContext) -> &'static Dialogs {
    static R: std::sync::OnceLock<Dialogs> = std::sync::OnceLock::new();
    R.get_or_init(|| run_dialog_sweep_once(cx))
}

// ---- lists -----------------------------------------------------------------------------

/// The ids that open a list: the ribbon buttons, the arrows of the split buttons and the zoom
/// box. All of them are derived from the ribbon table and the split table.
fn list_openers() -> Vec<(String, &'static str)> {
    let mut v: Vec<(String, &'static str)> = Vec::new();
    for tab in ui::ribbon::WRITER {
        for cmd in tab.cmds {
            if cmd.ready && (cmd.id == "insimage" || !EXTERNAL.contains(&cmd.id)) {
                v.push((cmd.id.to_string(), cmd.label));
            }
        }
    }
    for id in Writer::SPLIT_IDS {
        v.push((format!("sp-{id}"), "split arrow"));
    }
    v.push(("sp-zoom".into(), "zoom box"));
    for id in Writer::MENU_IDS {
        if !v.iter().any(|(i, _)| i == id) {
            v.push((id.to_string(), "menu id"));
        }
    }
    v
}

/// What the sweep of the lists saw: kind -> number of entries pressed
#[derive(Default)]
struct ListSeen {
    kinds: std::collections::BTreeMap<&'static str, usize>,
    skipped: Vec<String>,
    opened_by: std::collections::BTreeMap<String, &'static str>,
    dialogs: Dialogs,
}

fn run_list_sweep_once(cx: &mut gpui::TestAppContext) -> ListSeen {
    let (win, w) = setup(cx);
    let mut seen = ListSeen::default();
    // (opener id, entries chosen on the way, kind to sweep)
    let mut work: Vec<(String, Vec<(&'static str, String)>, Scene)> = Vec::new();
    for scene in LIST_SCENES {
        for (id, _) in list_openers() {
            work.push((id, Vec::new(), *scene));
        }
    }
    let mut guard = 0;
    while let Some((opener, path, scene)) = work.pop() {
        guard += 1;
        assert!(guard < 5000, "the list sweep does not end");
        // Open the list (replaying the chain of entries chosen before)
        let kind = with(&win, &w, cx, |this, _, cx| {
            prepare_scene(this, scene, cx);
            this.run_from_ribbon(leak(&opener), cx);
            for (k, key) in &path {
                assert_eq!(this.open_list, Some(*k), "{opener}: replay of {k}/{key} lost the list");
                this.choose_list(k, key, cx);
            }
            this.open_list
        });
        let Some(kind) = kind else { continue };
        // The colour of the borders is a palette: palette_sweep presses it
        if kind == "sp-bdcolour" {
            seen.opened_by.entry(opener.clone()).or_insert(kind);
            *seen.kinds.entry(kind).or_insert(0) += 1;
            continue;
        }
        seen.opened_by.entry(opener.clone()).or_insert(kind);
        // The list of a table grid is a picker, not a list of entries
        let items: Vec<(String, String)> = if kind == "instable" {
            let mut v: Vec<(String, String)> = Vec::new();
            // Every cell of the 8 x 10 grid in the plain text; the corners elsewhere
            for r in 1..=8 {
                for c in 1..=10 {
                    if scene == Scene::Text || ((r == 1 || r == 8) && (c == 1 || c == 10)) {
                        v.push((format!("{r}x{c}"), format!("{c} x {r}")));
                    }
                }
            }
            v.push(("custom".into(), "Custom".into()));
            v
        } else {
            with(&win, &w, cx, |this, _, _| this.list_items(kind))
        };
        assert!(!items.is_empty(), "list {kind} (opened by {opener}) has no entries");
        for (key, label) in sample(items) {
            if let Some(why) = skipped(kind, &key) {
                seen.skipped.push(format!("{kind}/{key}: {why}"));
                continue;
            }
            let what = format!("list {kind} entry 「{label}」({key}), opened by {opener} in {scene:?}");
            if std::env::var_os("ZEN_TRACE").is_some() {
                eprintln!("TRACE {what}");
            }
            let act = |this: &mut Writer, _: &mut gpui::Window, cx: &mut gpui::Context<Writer>| {
                prepare_scene(this, scene, cx);
                this.run_from_ribbon(leak(&opener), cx);
                for (k, pk) in &path {
                    this.choose_list(k, pk, cx);
                }
                assert_eq!(this.open_list, Some(kind), "{what}: the list is not open before the pick");
                if kind == "instable" {
                    this.open_list = None;
                    if key == "custom" {
                        this.run_cmd("instable", cx);
                    } else {
                        let (r, c) = key.split_once('x').unwrap();
                        this.table_size = (r.parse().unwrap(), c.parse().unwrap());
                        this.run_cmd("instable-go", cx);
                    }
                } else {
                    this.choose_list(kind, &key, cx);
                }
                no_unwired(this, &what);
            };
            let (follow, opened) = with(&win, &w, cx, |this, window, cx| {
                act(this, window, cx);
                // The shape categories open the shapes of the category. Every other list closes.
                let next = this.open_list;
                match (kind, next) {
                    ("insshape", Some("insshape-2")) => {}
                    // The border list opens the lists of the width and of the colour
                    ("sp-borders", Some("sp-bdwidth" | "sp-bdcolour")) => {}
                    // Inside and Inside Vertical are greyed outside a table: the pick does nothing
                    ("sp-borders", Some("sp-borders")) if matches!(key.as_str(), "inner" | "innerv") => {}
                    (_, None) => {}
                    (_, Some(n)) => panic!("{what}: the list {n} is open after the pick"),
                }
                (next, opened_something(this))
            });
            if opened {
                dialog_probe(&win, &w, cx, &what, &act, &mut seen.dialogs);
            } else {
                with(&win, &w, cx, |this, _, cx| {
                    if let Err(e) = close_with_esc(this, cx) {
                        panic!("{what}: {e}");
                    }
                });
            }
            if let Some(next) = follow {
                if next != kind {
                    let mut p = path.clone();
                    p.push((kind, key.clone()));
                    work.push((opener.clone(), p, scene));
                }
            }
            *seen.kinds.entry(kind).or_insert(0) += 1;
        }
    }
    palette_sweep(&win, &w, cx, &mut seen);
    seen
}

/// The three colour lists of the ribbon draw a palette (not a list of entries): the first
/// row, the theme colours with their tints, the standard colours and "More colors".
fn palette_sweep(win: &gpui::WindowHandle<Blank>, w: &gpui::Entity<Writer>, cx: &mut gpui::TestAppContext, seen: &mut ListSeen) {
    use ui::palette::Pick;
    for kind in ["sp-fontcolor", "sp-highlight", "sp-paracolor", "sp-bdcolour"] {
        let mut picks: Vec<(String, Pick)> = vec![("top".into(), Pick::Top), ("more".into(), Pick::More)];
        for h in ui::palette::STANDARD {
            picks.push((format!("standard {h}"), Pick::Color(h.to_string())));
        }
        let theme = with(win, w, cx, |this, _, _| {
            // The theme colours of a document that has none are the Office ones
            this.doc.theme_colors = ["000000", "FFFFFF", "44546A", "E7E6E6", "4472C4", "ED7D31", "A5A5A5", "FFC000", "5B9BD5", "70AD47"]
                .iter().map(|c| c.to_string()).collect();
            this.pal_theme()
        });
        for base in theme {
            for t in ui::palette::tints(&base) {
                picks.push((format!("theme {base} tint {t}"), Pick::Color(t)));
            }
            picks.push((format!("theme {base}"), Pick::Color(base)));
        }
        for (name, pick) in picks {
            let what = format!("palette {kind} pick {name}");
            let more = pick == Pick::More;
            let act = |this: &mut Writer, _: &mut gpui::Window, cx: &mut gpui::Context<Writer>| {
                prepare_scene(this, Scene::Text, cx);
                if kind == "sp-bdcolour" {
                    // The palette of the border colour is an entry of the border list
                    this.run_from_ribbon("sp-borders", cx);
                    this.choose_list("sp-borders", "color", cx);
                } else {
                    this.run_from_ribbon(kind, cx);
                }
                assert_eq!(this.open_list, Some(kind), "{what}: the palette is not open");
                this.palette_pick(kind, pick.clone());
                no_unwired(this, &what);
            };
            let opened = with(win, w, cx, |this, window, cx| {
                act(this, window, cx);
                assert!(this.open_list.is_none(), "{what}: the palette stays open");
                opened_something(this)
            });
            if opened {
                assert!(more, "{what}: opened something that is not the colour window");
                dialog_probe(win, w, cx, &what, &act, &mut seen.dialogs);
            } else {
                assert!(!more, "{what}: More colors opened nothing");
                with(win, w, cx, |this, _, cx| {
                    if let Err(e) = close_with_esc(this, cx) {
                        panic!("{what}: {e}");
                    }
                });
            }
        }
    }
}

#[gpui::test]
fn every_entry_of_every_list_runs(cx: &mut gpui::TestAppContext) {
    let seen = run_list_sweep(cx);
    let total: usize = seen.kinds.values().sum();
    eprintln!("writer lists: {} kinds, {} entries pressed, skipped {:?}", seen.kinds.len(), total, seen.skipped);
    // The ribbon has these lists; a number far below means the sweep stopped reaching them
    assert!(seen.kinds.len() >= 20, "only {} lists reached: {:?}", seen.kinds.len(), seen.kinds);
    assert!(total >= 200, "only {total} list entries pressed");
}

// ---- context menus ---------------------------------------------------------------------

/// The scenarios a context menu opens in, with how to prepare them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Scene {
    Text,
    TextInList,
    Table,
    Picture,
    Shape,
    Header,
    Footer,
    /// A document of the meaning-only form (adoc), which has the style entries
    NativeText,
}

const SCENES: &[Scene] =
    &[Scene::Text, Scene::NativeText, Scene::TextInList, Scene::Table, Scene::Picture, Scene::Shape, Scene::Header, Scene::Footer];

/// The scenes in which the lists are swept (the header and footer have no lists of their own)
const LIST_SCENES: &[Scene] = &[Scene::Text, Scene::NativeText, Scene::Table, Scene::Picture, Scene::Shape];

fn png_file() -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("zen-writer-{}.png", std::process::id()));
    image::RgbaImage::new(10, 10).save(&p).expect("a picture");
    p
}

/// Puts the writer into the scene.
fn prepare_scene(this: &mut Writer, scene: Scene, cx: &mut gpui::Context<Writer>) {
    seed(this, cx);
    match scene {
        Scene::Text => {}
        Scene::NativeText => this.native = true,
        Scene::TextInList => {
            this.run_cmd("markers", cx);
        }
        Scene::Table => {
            this.table_size = (2, 2);
            this.run_cmd("instable-go", cx);
            this.switch_target(Target::Cell { table: 0, row: 0, col: 0 });
        }
        Scene::Picture => {
            let p = png_file();
            this.ed.move_to(3, false);
            this.insert_image_sized(&p, None, Some((40.0, 20.0)), true);
            this.relayout();
            if std::env::var_os("ZEN_TRACE").is_some() {
                eprintln!("TRACE picture: {} inline, new {}, protected {}, status {}", this.doc.inline_drawings().len(), this.doc.paragraphs().map(|p| p.images_new.len()).sum::<usize>(), this.protected(), this.status);
            }
            this.draw_sel = Some((paper::BoxKind::Inline, 0));
        }
        Scene::Shape => {
            this.doc.shapes = vec![typeset::DocShape {
                page: 0,
                x_mm: 25.0,
                y_mm: 60.0,
                w_mm: 40.0,
                h_mm: 25.0,
                look: book::SheetShape { kind: "rect".into(), line_w: 1.0, alpha: 1.0, ..Default::default() },
                z: 0, boxed: None }];
            this.shape_sel = Some(0);
        }
        Scene::Header | Scene::Footer => {}
    }
}

/// Puts the writer into the scene and opens the context menu there.
fn open_menu(this: &mut Writer, scene: Scene, cx: &mut gpui::Context<Writer>) {
    prepare_scene(this, scene, cx);
    let body_y = this.page_box().px_y(this.pg.top_mm + 30.0);
    // The header and footer areas are found by looking for the pointer height the menu
    // takes them from (the page geometry is not laid out on a screen here)
    let find = |this: &mut Writer, footer: bool| {
        (0..4000).map(|i| i as f32 * 2.0).find(|y| {
            this.menu_at = Some((40.0, *y));
            this.menu_kind() == crate::ctxmenu::MenuKind::Header(footer)
        })
    };
    let y = match scene {
        Scene::Header => find(this, false).unwrap_or(body_y),
        Scene::Footer => find(this, true).unwrap_or(body_y),
        _ => body_y,
    };
    this.menu_at = Some((40.0, y));
}

/// Entries of a menu that act (leaves), with their path of ids, in order
fn leaves(items: &[crate::ctxmenu::MenuEntry], out: &mut Vec<(&'static str, &'static str, bool)>) {
    for m in items {
        if m.is_sep() {
            continue;
        }
        if m.sub.is_empty() {
            out.push((m.id, m.label, m.enabled));
        } else {
            leaves(&m.sub, out);
        }
    }
}

/// Context menu entries that open an external dialog or start a process.
const CTX_SKIP: &[(&str, &str)] = &[
    ("f-print-sel", "writes a PDF and opens the system viewer"),
];

/// What the context menu sweep saw
struct CtxSeen {
    /// Every id of every menu entry that was drawn, parents and disabled ones included
    ids: BTreeSet<String>,
    pressed: usize,
    disabled: usize,
    kinds: BTreeSet<String>,
    dialogs: Dialogs,
}

fn all_ids(items: &[crate::ctxmenu::MenuEntry], out: &mut BTreeSet<String>) {
    for m in items {
        if !m.is_sep() {
            out.insert(m.id.to_string());
        }
        all_ids(&m.sub, out);
    }
}

fn run_ctx_sweep_once(cx: &mut gpui::TestAppContext) -> CtxSeen {
    let (win, w) = setup(cx);
    let mut ids = BTreeSet::new();
    let mut pressed = 0usize;
    let mut disabled = 0usize;
    let mut kinds_seen: BTreeSet<String> = BTreeSet::new();
    let mut dialogs = Dialogs::new();
    for scene in SCENES {
        let entries = with(&win, &w, cx, |this, _, cx| {
            open_menu(this, *scene, cx);
            kinds_seen.insert(format!("{:?}", this.menu_kind()));
            if std::env::var_os("ZEN_TRACE").is_some() {
                eprintln!("TRACE scene {scene:?} -> {:?}, draw_sel {:?}", this.menu_kind(), this.draw_sel);
            }
            let mut v = Vec::new();
            leaves(&this.menu_items(), &mut v);
            all_ids(&this.menu_items(), &mut ids);
            v
        });
        assert!(!entries.is_empty(), "{scene:?}: the context menu is empty");
        for (id, label, enabled) in entries {
            if !enabled {
                disabled += 1;
                continue;
            }
            if let Some((_, why)) = CTX_SKIP.iter().find(|(i, _)| *i == id) {
                eprintln!("skip ctx {scene:?}/{id}: {why}");
                continue;
            }
            let what = format!("context menu {scene:?} entry 「{label}」({id})");
            let act = |this: &mut Writer, window: &mut gpui::Window, cx: &mut gpui::Context<Writer>| {
                open_menu(this, *scene, cx);
                this.menu_action(id, window, cx);
                assert!(this.menu_at.is_none(), "{what}: the menu stays open");
                no_unwired(this, &what);
                editor_holds_its_place(this).unwrap_or_else(|e| panic!("{what}: {e}"));
            };
            let opened = with(&win, &w, cx, |this, window, cx| {
                act(this, window, cx);
                opened_something(this)
            });
            if opened {
                dialog_probe(&win, &w, cx, &what, &act, &mut dialogs);
            } else {
                with(&win, &w, cx, |this, _, cx| {
                    if let Err(e) = close_with_esc(this, cx) {
                        panic!("{what}: {e}");
                    }
                });
            }
            pressed += 1;
        }
    }
    CtxSeen { ids, pressed, disabled, kinds: kinds_seen, dialogs }
}

#[gpui::test]
fn every_entry_of_every_context_menu_runs(cx: &mut gpui::TestAppContext) {
    let c = run_ctx_sweep(cx);
    eprintln!("writer context menus: {} entries pressed, {} disabled, kinds {:?}, dialogs {:?}", c.pressed, c.disabled, c.kinds, c.dialogs);
    // The five menus of crate::ctxmenu::MenuKind must all have been reached
    for k in ["Text", "Table", "Picture", "Shape", "Header"] {
        assert!(c.kinds.iter().any(|s| s.starts_with(k)), "the {k} menu was never reached: {:?}", c.kinds);
    }
    assert!(c.pressed >= 40, "only {} context entries pressed", c.pressed);
}

// ---- dialogs ---------------------------------------------------------------------------

/// Ribbon buttons that open a dialog or panel only in a situation the sweep does not make
/// (the reason is the comment).
const DIALOG_NEEDS: &[(&str, &str)] = &[
    // The form field names are edited on a form field of a document
    ("form-name", "needs the caret in a form field"),
];

fn run_dialog_sweep_once(cx: &mut gpui::TestAppContext) -> Dialogs {
    let (win, w) = setup(cx);
    let mut dialogs = Dialogs::new();
    let mut plain = 0usize;
    for tab in ui::ribbon::WRITER {
        for cmd in tab.cmds {
            if !cmd.ready || EXTERNAL.contains(&cmd.id) {
                continue;
            }
            let (id, label) = (cmd.id, cmd.label);
            let what = format!("ribbon 「{label}」({id})");
            let act = |this: &mut Writer, _: &mut gpui::Window, cx: &mut gpui::Context<Writer>| {
                seed(this, cx);
                this.run_from_ribbon(id, cx);
                // Something typed would have the same effect as the default
            };
            let opened = with(&win, &w, cx, |this, window, cx| {
                act(this, window, cx);
                opened_something(this)
            });
            if opened {
                dialog_probe(&win, &w, cx, &what, &act, &mut dialogs);
            } else {
                plain += 1;
                with(&win, &w, cx, |this, _, cx| {
                    if let Err(e) = close_with_esc(this, cx) {
                        panic!("{what}: {e}");
                    }
                });
            }
        }
    }
    eprintln!("writer dialogs from ribbon buttons: {} ({plain} buttons open none): {dialogs:?}", dialogs.len());
    dialogs
}

#[gpui::test]
fn every_dialog_opens_closes_and_confirms(cx: &mut gpui::TestAppContext) {
    let dialogs = run_dialog_sweep(cx);
    for id in Writer::DIALOG_IDS {
        let hit = dialogs.keys().any(|k| k.ends_with(&format!("({id})")));
        let needs = DIALOG_NEEDS.iter().any(|(i, _)| i == id);
        assert!(hit || needs, "the dialog button {id} opened nothing and is not in DIALOG_NEEDS");
    }
}

// ---- the File menu ---------------------------------------------------------------------

/// Entries of the File menu that are not pressed: (id, reason).
const FILE_SKIP: &[(&str, &str)] = &[
    ("f-open", "opens a native file dialog"),
    ("f-save", "a new document asks for a name in a native file dialog"),
    ("f-saveas", "opens a native file dialog"),
    ("f-folder", "opens a native folder dialog"),
    ("f-quit", "quits the program"),
    ("f-place", "starts the file manager of the machine"),
    ("f-html", "writes a file through a native save dialog"),
    ("f-merge", "opens a native file dialog"),
    ("f-protect", "leaves the File page for the Protection tab (covered by the ribbon sweep)"),
    ("f-help", "greyed out in the menu"),
    ("f-req", "greyed out in the menu"),
];

/// Rows of the Advanced settings page that are not pressed: (id prefix, reason).
const OPTION_SKIP: &[(&str, &str)] = &[
    ("set-lang", "changes the language of the whole process, which other tests read"),
    ("set-python", "starts the Pythons of the machine to find their versions"),
    ("python:", "sets the Python of the whole process"),
    ("set-yomi", "opens a native file dialog"),
];

/// What the File sweep saw: ids of the menu pressed, of the option rows pressed and of the
/// print page picks made
#[derive(Default)]
struct FileSeen {
    items: Vec<String>,
    options: Vec<String>,
    picks: Vec<String>,
}

fn run_file_sweep_once(cx: &mut gpui::TestAppContext) -> FileSeen {
    let (win, w) = setup(cx);
    let mut seen = FileSeen::default();
    let items = with(&win, &w, cx, |this, _, _| this.file_menu());
    for it in items {
        let (id, label) = (it.id, it.label.clone());
        if let Some((_, why)) = FILE_SKIP.iter().find(|(i, _)| *i == id) {
            eprintln!("skip File {id}: {why}");
            continue;
        }
        let what = format!("File menu 「{label}」({id})");
        with(&win, &w, cx, |this, window, cx| {
            seed(this, cx);
            this.tab = 0;
            this.file_menu_click(id, cx);
            no_unwired(this, &what);
            // The url panel would fetch the address it shows on Enter: Esc only
            if id == "f-url" {
                assert!(this.url_open, "{what}: the address box is not open");
            }
            let _ = window;
            if let Err(e) = close_with_esc(this, cx) {
                panic!("{what}: {e}");
            }
        });
        seen.items.push(id.to_string());
    }
    // The rows of the Advanced settings page
    let rows = with(&win, &w, cx, |this, _, _| this.option_rows());
    for row in rows {
        for cell in &row.cells {
            let id = match cell {
                ui::filemenu::OptCell::Button { id, .. } => id.clone(),
                ui::filemenu::OptCell::Check { id, .. } => id.clone(),
                _ => continue,
            };
            if let Some((_, why)) = OPTION_SKIP.iter().find(|(p, _)| id.starts_with(p)) {
                eprintln!("skip option {id}: {why}");
                continue;
            }
            let what = format!("Advanced settings 「{}」({id})", row.label);
            with(&win, &w, cx, |this, _, cx| {
                seed(this, cx);
                this.tab = 0;
                this.file_view = 2;
                // Pressed twice: the second press puts a toggle back
                for _ in 0..2 {
                    this.option_click(&id, cx);
                    no_unwired(this, &what);
                }
                if let Err(e) = close_with_esc(this, cx) {
                    panic!("{what}: {e}");
                }
            });
            seen.options.push(id);
        }
    }
    // The Print page: the range and the three lists of layout presets
    let mut picks: Vec<String> = ["range:all", "range:current", "range:custom"].iter().map(|s| s.to_string()).collect();
    for (prefix, kind) in [("size", "pagesize"), ("margins", "pagemargins"), ("orient", "pageorient")] {
        let keys = with(&win, &w, cx, |this, _, _| this.list_items(kind));
        picks.extend(keys.into_iter().map(|(k, _)| format!("{prefix}:{k}")));
    }
    for id in picks {
        let what = format!("Print page pick {id}");
        with(&win, &w, cx, |this, _, cx| {
            seed(this, cx);
            this.tab = 0;
            this.file_view = 6;
            this.print_pick(&id);
            no_unwired(this, &what);
            if let Err(e) = close_with_esc(this, cx) {
                panic!("{what}: {e}");
            }
        });
        seen.picks.push(id);
    }
    seen
}

#[gpui::test]
fn every_page_of_the_file_menu_opens_and_closes(cx: &mut gpui::TestAppContext) {
    let seen = run_file_sweep_once(cx);
    eprintln!("writer File menu: {} items, {} option cells, {} print picks", seen.items.len(), seen.options.len(), seen.picks.len());
    assert!(seen.items.len() >= 10, "{:?}", seen.items);
    assert!(seen.options.len() >= 5, "{:?}", seen.options);
    assert!(seen.picks.len() >= 8, "{:?}", seen.picks);
}

// ---- coverage --------------------------------------------------------------------------

/// Lists of the File page that the sweep of the lists cannot press, with the reason.
const LIST_KIND_SKIP: &[(&str, &str)] = &[
    ("f-export", "Download as: every entry writes a file through a native save dialog"),
    ("user-font", "File > Formatting defaults: writes the user's settings"),
];

/// Context menu entries that no scene of the sweep draws: (id, reason).
const CTX_UNREACHED: &[(&str, &str)] = &[
    ("update-field", "drawn only on a field that can be updated"),
];

/// Dialog kinds the sweeps do not open: (kind, reason).
const DLG_UNREACHED: &[(&str, &str)] = &[
    ("NewFormat", "opened from the list of formats of the right panel; format_ui.rs tests it"),
    ("SaveTemplate", "opened from the File page; format_ui.rs tests it"),
];

/// Fails to compile when a dialog kind is added, so that the list below is looked at.
fn all_dlg_kinds() -> Vec<&'static str> {
    use crate::dialogs::DlgKind::*;
    fn name(k: crate::dialogs::DlgKind) -> &'static str {
        match k {
            ParaAdv => "ParaAdv",
            Hyperlink => "Hyperlink",
            TableAdv => "TableAdv",
            ImageAdv => "ImageAdv",
            Colour => "Colour",
            PageSize => "PageSize",
            PageMargins => "PageMargins",
            SplitCells => "SplitCells",
            Columns => "Columns",
            LineNumbers => "LineNumbers",
            NewFormat => "NewFormat",
            SaveTemplate => "SaveTemplate",
        }
    }
    [ParaAdv, Hyperlink, TableAdv, ImageAdv, Colour, PageSize, PageMargins, SplitCells, Columns, LineNumbers, NewFormat, SaveTemplate].map(name).to_vec()
}

/// The strings `open_list` is set to in the sources: `open_list = ... Some("x")` and
/// `then_some("x")` on a line that names `open_list`
fn open_list_literals() -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for src in [
        include_str!("cmds.rs"), include_str!("cmd_format.rs"), include_str!("cmd_forms.rs"),
        include_str!("cmd_insert.rs"), include_str!("cmd_review.rs"),
        include_str!("keys.rs"), include_str!("review.rs"),
        include_str!("filepage.rs"), include_str!("panels.rs"), include_str!("colours.rs"),
        include_str!("panel_boxes.rs"), include_str!("panel_sides.rs"), include_str!("panel_small.rs"),
    ] {
        for line in src.lines() {
            if !line.contains("open_list") || line.trim_start().starts_with("//") {
                continue;
            }
            for pat in ["then_some(\"", "Some(\""] {
                let mut rest = line;
                while let Some(i) = rest.find(pat) {
                    rest = &rest[i + pat.len()..];
                    if let Some(j) = rest.find('"') {
                        // `self.open_list == Some("x")` compares; only assignments count
                        let before = &line[..line.len() - rest.len()];
                        if !before.contains("== Some(\"") && !before.contains("!= Some(\"") && !before.contains("matches!") {
                            out.insert(rest[..j].to_string());
                        }
                    }
                }
            }
        }
    }
    out
}

/// Ids of `MenuEntry::new("x"` in the context menu source
fn ctx_ids_in_source() -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for line in include_str!("ctxmenu.rs").lines() {
        let mut rest = line;
        while let Some(i) = rest.find("Mi::new(\"") {
            rest = &rest[i + 9..];
            if let Some(j) = rest.find('"') {
                out.insert(rest[..j].to_string());
            }
        }
    }
    out
}

#[gpui::test]
fn nothing_in_the_writer_is_left_out_of_the_sweeps(cx: &mut gpui::TestAppContext) {
    let lists = run_list_sweep(cx);
    let ctx = run_ctx_sweep(cx);
    let dlg = run_dialog_sweep(cx);
    let mut problems: Vec<String> = Vec::new();

    // Lists: every kind named in the sources, every id of MENU_IDS
    for lit in open_list_literals() {
        if !lists.kinds.contains_key(lit.as_str())
            && !LIST_KIND_SKIP.iter().any(|(k, _)| *k == lit)
        {
            problems.push(format!("list kind {lit} is set in the sources but no sweep opened it (add it to LIST_KIND_SKIP with the reason, or fix the sweep)"));
        }
    }
    for id in Writer::MENU_IDS {
        if !lists.opened_by.contains_key(*id) {
            problems.push(format!("MENU_IDS button {id} opened no list in the sweep"));
        }
    }
    for (k, _) in LIST_KIND_SKIP {
        if lists.kinds.contains_key(k) {
            problems.push(format!("LIST_KIND_SKIP names {k}, which the sweep reaches: remove it"));
        }
    }

    // Context menus: every id written in ctxmenu.rs was drawn
    for id in ctx_ids_in_source() {
        if !ctx.ids.contains(&id) && !CTX_UNREACHED.iter().any(|(i, _)| *i == id) {
            problems.push(format!("context menu entry {id} is in ctxmenu.rs but no scene draws it (CTX_UNREACHED)"));
        }
    }

    // Dialogs: every kind of the dialog frame was opened by some sweep
    let mut kinds: BTreeSet<String> = BTreeSet::new();
    for d in [dlg, &ctx.dialogs, &lists.dialogs] {
        for k in d.keys() {
            if let Some(n) = k.strip_prefix("dlgkind:") {
                kinds.insert(n.to_string());
            }
        }
    }
    for k in all_dlg_kinds() {
        if !kinds.contains(k) && !DLG_UNREACHED.iter().any(|(i, _)| *i == k) {
            problems.push(format!("dialog kind {k} was never opened (DLG_UNREACHED)"));
        }
    }

    // The File menu: the skip list names real entries
    let ids: Vec<&str> = with_ids(cx);
    for (id, _) in FILE_SKIP {
        if !ids.contains(id) {
            problems.push(format!("FILE_SKIP names {id}, which the File menu no longer has"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

fn with_ids(cx: &mut gpui::TestAppContext) -> Vec<&'static str> {
    let (win, w) = setup(cx);
    with(&win, &w, cx, |this, _, _| this.file_menu().into_iter().map(|i| i.id).collect())
}
