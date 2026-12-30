//! "Press everything" sweeps of the calc, beyond the ribbon buttons: every entry of every list,
//! gallery and menu a button opens, every entry of the context menus, every dialog, and every
//! page of the File menu (the owner asked for these on 2026-12-13). The writer has the same
//! sweeps in `writer/src/sweep_tests.rs`.
//!
//! Each sweep is one test, so a failure names the entry (label and id). The entries come from
//! the data the screen draws (`pick`, `rib_menu_entries`, `ctx_menu_entries`,
//! `menu_sub_entries`, `border_palette_items`, `style_entries`, `file_menu`, `option_rows`),
//! so a new entry is covered without touching this file. The coverage test at the end fails
//! when something exists that no sweep reached, unless it is in a skip list with the reason.
//!
//! Nothing here needs a display. Settings live in a temp HOME (`book::lang::home`), and what
//! would open a file dialog, start a process, print or write outside a temp folder is skipped.

use crate::*;
use std::collections::BTreeSet;

/// Ribbon ids that open a native file dialog or write into the folder of the document
/// (the same ones `menu_run_tests::DIALOG` leaves out, and the macro recorder).
const EXTERNAL: &[&str] = &[
    "open", "save", "pdf", "plug-macros", "insimage", "data-from-text", "data-external-links", "macros-record",
];

struct Blank;
impl gpui::Render for Blank {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        gpui::div()
    }
}

fn setup(cx: &mut gpui::TestAppContext) -> (gpui::WindowHandle<Blank>, gpui::Entity<Calc>) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    let win = cx.add_window(|_, _| Blank);
    (win, c)
}

/// A new calc: what a button toggles (panels, the ribbon) stays in the instance, so every
/// opener starts from a fresh one.
fn fresh(cx: &mut gpui::TestAppContext) -> gpui::Entity<Calc> {
    cx.update(|cx| cx.new(|cx| Calc::new(None, cx)))
}

fn with<R>(
    win: &gpui::WindowHandle<Blank>,
    c: &gpui::Entity<Calc>,
    cx: &mut gpui::TestAppContext,
    f: impl FnOnce(&mut Calc, &mut gpui::Window, &mut gpui::Context<Calc>) -> R,
) -> R {
    win.update(cx, |_, window, app| c.update(app, |this, cx| f(this, window, cx))).unwrap()
}

/// A list, menu, dialog, panel or the File page is open.
fn anything_open(this: &Calc) -> bool {
    this.dialog_open()
        || this.list_open()
        || this.menu_at.is_some()
        || this.menu_sub.is_some()
        || this.name_edit.is_some()
        || this.macro_dlg.is_some()
        || this.quit_ask
        || this.tab == 0
        || this.filter_panel.is_some()
        || this.key_hint.is_some()
        || this.shape_pending.is_some()
        || this.tool.is_some()
        || this.sp_focus
        || this.fn_args.is_some()
        || this.slicer_cfg
}

fn close_with_esc(this: &mut Calc, window: &mut gpui::Window, cx: &mut gpui::Context<Calc>) -> Result<usize, String> {
    for n in 0..12 {
        if !anything_open(this) {
            return Ok(n);
        }
        this.a_cancel(&ui::Cancel, window, cx);
    }
    Err(format!(
        "still open after 12 presses of Esc (dialog {}, list {}, menu_at {}, menu_sub {:?}, sheet_menu_at {:?}, tab {}, pick {})",
        this.dialog_open(), this.list_open(), this.menu_at.is_some(), this.menu_sub, this.sheet_menu_at, this.tab, this.pick_kind
    ))
}

/// An OK dialog is open (Enter confirms it).
fn modal(this: &Calc) -> bool {
    this.prompt.is_some()
        || this.fn_dlg.is_some()
        || this.fn_args.is_some()
        || this.fmt_panel.is_some()
        || this.dv_dlg.is_some()
        || this.sort_dlg.is_some()
        || this.form.is_some()
        || this.msg_box.is_some()
}

/// Something other than a list is open.
fn opened_something(this: &Calc) -> bool {
    !this.list_open() && anything_open(this)
}

fn seed(this: &mut Calc, window: &mut gpui::Window, cx: &mut gpui::Context<Calc>) {
    let _ = close_with_esc(this, window, cx);
    this.shape_sel = None;
    this.img_sel = None;
    this.menu_head = None;
    this.menu_shape = false;
    // The tab a tab menu was opened on stays set after a press on the Format menu's colour
    // row; it is not an open window (only the rename box reads it)
    this.sheet_menu_at = None;
    this.pick_kind = "value";
    crate::tests::menu_run_tests::seed(this);
}

fn no_unwired(this: &Calc, what: &str) {
    let st = this.status.to_string();
    assert!(!st.contains("未配線"), "{what}: unwired: {st}");
}

/// At most this many entries of a long list are pressed (fonts, functions ...): the first, the
/// last and evenly spaced ones between.
const LONG_LIST: usize = 30;

fn sample<T: Clone>(v: Vec<T>) -> Vec<T> {
    if v.len() <= LONG_LIST {
        return v;
    }
    (0..LONG_LIST).map(|i| v[i * (v.len() - 1) / (LONG_LIST - 1)].clone()).collect()
}

/// Dialogs that were opened by the sweeps: what -> how it was closed
type Dialogs = std::collections::BTreeMap<String, &'static str>;

/// Dialogs where Enter with the values the dialog shows does not close it (a part of `what`,
/// reason).
const ENTER_SKIP: &[(&str, &str)] = &[];

/// Checks what `act` opened. The first run has left something open: Esc must close it. Then
/// `act` runs again; when an OK dialog is open, Enter (up to three times: a dialog may have a
/// second page) must close it with the values it shows, without a panic.
fn dialog_probe(
    win: &gpui::WindowHandle<Blank>,
    c: &gpui::Entity<Calc>,
    cx: &mut gpui::TestAppContext,
    what: &str,
    act: &dyn Fn(&mut Calc, &mut gpui::Window, &mut gpui::Context<Calc>),
    seen: &mut Dialogs,
) {
    with(win, c, cx, |this, window, cx| {
        if let Err(e) = close_with_esc(this, window, cx) {
            panic!("{what}: Esc: {e}");
        }
    });
    let how = with(win, c, cx, |this, window, cx| {
        act(this, window, cx);
        if !modal(this) {
            let _ = close_with_esc(this, window, cx);
            return "esc";
        }
        let skip = ENTER_SKIP.iter().any(|(k, _)| what.contains(k));
        for _ in 0..3 {
            if !modal(this) {
                break;
            }
            this.a_enter(&ui::Enter, window, cx);
        }
        let mut how = "esc+enter";
        if modal(this) {
            // A box that asks for a name or a number has no valid default: it stays open
            let empty = this.prompt.as_ref().is_some_and(|(_, ed)| ed.text().trim().is_empty());
            if empty {
                how = "esc, OK needs an input (the box is empty)";
            } else if this.form.is_some() && !this.prompt.is_some() && !this.dv_dlg.is_some() && !this.fn_dlg.is_some() {
                // A form (name definition, scenario ...) whose required fields are empty
                // keeps itself open on OK
                how = "esc, OK needs an input (form fields are empty)";
            } else if !skip {
                panic!(
                    "{what}: still open after Enter with the default values: status {}; prompt {:?}, fn_dlg {}, fn_args {}, fmt_panel {}, dv {}, sort {}, form {}, msg {}",
                    this.status,
                    this.prompt.as_ref().map(|(k, e)| (*k, e.text().to_string())),
                    this.fn_dlg.is_some(), this.fn_args.is_some(), this.fmt_panel.is_some(), this.dv_dlg.is_some(),
                    this.sort_dlg.is_some(), this.form.is_some(), this.msg_box.is_some()
                );
            }
        }
        no_unwired(this, what);
        if let Err(e) = close_with_esc(this, window, cx) {
            panic!("{what}: after Enter: {e}");
        }
        how
    });
    seen.insert(what.to_string(), how);
}

// ---- lists, menus, galleries -----------------------------------------------------------

/// Buttons whose arrow or main part opens a list and that the ribbon table does not list
/// under that id (the ribbon draws them from a different id: see `mk_btn_ex` in view.rs).
const EXTRA_OPENERS: &[&str] = &[
    "format-menu", "paste-menu", "sum-menu", "fill-menu", "dir-menu", "margins-menu", "orient-menu",
    "size-menu", "area-menu", "chart-menu", "names-menu", "condformat", "phonetic-menu",
    // Commands that only the context menus and the status bar use
    "datefmt", "numfmt", "zoom-menu",
    // Lists that a click on a part of the window opens (the name stands for the method):
    // the tab of a sheet, the sheet list, the name box list and the status bar menu
    "@sheet-menu", "@sheet-list", "@name-list", "@status-menu",
];

fn list_openers() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = Vec::new();
    for tab in ui::ribbon::CALC {
        for cmd in tab.cmds {
            if cmd.ready && !cmd.id.is_empty() && !EXTERNAL.contains(&cmd.id) {
                v.push(cmd.id);
            }
        }
    }
    v.extend(ui::tabs::TITLEBAR.iter().filter(|i| !EXTERNAL.contains(i)).copied());
    v.extend(EXTRA_OPENERS.iter().copied());
    v.extend(Calc::MENU_IDS.iter().copied());
    v.sort_unstable();
    v.dedup();
    v
}

/// One step into a chain of lists.
#[derive(Clone, Debug)]
enum Step {
    /// An entry of a `pick` list
    Pick(String),
    /// An entry of a menu (`menu_action`)
    Menu(String),
    /// A row of the Borders menu
    Border(String),
    /// A cell style of the gallery
    Style(String),
    /// A cell of the quick symbol menu (its number) or "more" (opens the Symbol window)
    Sym(String),
}

/// What is open after an opener and some steps.
enum Shown {
    Pick(&'static str, Vec<(String, String)>),
    /// A ribbon menu: (kind, entries (id, label, ready, is_sub))
    Rib(&'static str, Vec<(String, String, bool, bool)>),
    Border(Vec<(String, String)>),
    Gallery(Vec<(String, String)>),
    /// The quick symbol menu of the Insert symbol button
    Sym(Vec<(String, String)>),
    Nothing,
}

fn shown(this: &Calc) -> Shown {
    if let Some(k) = this.menu_rib {
        let e = this
            .rib_menu_entries()
            .into_iter()
            .filter(|(id, label, ..)| !(id.is_empty() && label.is_empty()) && !id.starts_with('#'))
            .map(|(i, l, _, ready, sub)| (i.to_string(), l.to_string(), ready, sub))
            .collect();
        return Shown::Rib(k, e);
    }
    if this.border_pal.is_some() {
        return Shown::Border(this.border_palette_items());
    }
    if this.gallery_open {
        return Shown::Gallery(this.style_entries().into_iter().map(|e| (e.key, e.label)).collect());
    }
    if this.sym_menu.is_some() {
        let mut v: Vec<(String, String)> = (0..this.sym_quick.len()).map(|i| (i.to_string(), format!("quick symbol {i}"))).collect();
        v.push(("more".into(), "More symbols".into()));
        return Shown::Sym(v);
    }
    if this.pick.is_some() {
        return Shown::Pick(this.pick_kind, this.pick_visible());
    }
    Shown::Nothing
}

fn apply_step(this: &mut Calc, window: &mut gpui::Window, cx: &mut gpui::Context<Calc>, step: &Step) {
    match step {
        Step::Pick(k) => {
            this.close_pick();
            this.apply_pick(k, cx);
        }
        Step::Menu(id) => this.menu_action(id, window, cx),
        Step::Border(k) => this.border_pal_pick(k, cx),
        Step::Sym(k) => {
            use ui::symboldlg::Host;
            let _one = crate::symboldlg::RECENT_IN_TESTS.lock().unwrap_or_else(|e| e.into_inner());
            this.sym_event(if k == "more" { face::symbols::Ev::More } else { face::symbols::Ev::Quick(k.parse().unwrap_or(0)) }, cx);
        }
        Step::Style(k) => {
            this.gallery_open = false;
            this.apply_style(k);
        }
    }
}

/// Opens the list of `opener` on a fresh sheet and walks the chain of steps.
fn replay(this: &mut Calc, window: &mut gpui::Window, cx: &mut gpui::Context<Calc>, opener: &'static str, path: &[Step]) {
    seed(this, window, cx);
    match opener {
        "@sheet-menu" => this.open_sheet_menu(0, 100.0),
        "@sheet-list" => this.open_sheet_list(100.0),
        "@name-list" => this.open_name_list(100.0),
        "@status-menu" => this.open_status_menu(100.0),
        _ => this.run_from_ribbon(opener, 0.0, cx),
    }
    for s in path {
        apply_step(this, window, cx, s);
    }
}

#[derive(Default)]
struct ListSeen {
    /// Names of the lists reached ("pick:<kind>", "menu:<kind>", "border", "styles") -> entries pressed
    kinds: std::collections::BTreeMap<String, usize>,
    /// Openers that opened a list, with the first kind
    opened_by: std::collections::BTreeMap<&'static str, String>,
    dialogs: Dialogs,
    skipped: Vec<String>,
}

/// Entries that start an external action and are not pressed: (list kind or "*", key, reason).
const LIST_SKIP: &[(&str, &str, &str)] = &[
    ("f-export", "*", "Download as: every entry writes a file through a native save dialog"),
    ("*", "sh-save", "saves the picture through a native file dialog"),
];

fn skipped(kind: &str, key: &str) -> Option<&'static str> {
    LIST_SKIP.iter().find(|(k, e, _)| (*k == "*" || *k == kind) && (*e == "*" || *e == key)).map(|(_, _, why)| *why)
}

fn run_list_sweep_once(cx: &mut gpui::TestAppContext) -> ListSeen {
    let _g = crate::tests::BINDER_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    pyrun::set_work_dir(None);
    let (win, _) = setup(cx);
    let mut seen = ListSeen::default();
    let mut work: Vec<(&'static str, Vec<Step>)> = list_openers().into_iter().map(|o| (o, Vec::new())).collect();
    let mut guard = 0;
    while let Some((opener, path)) = work.pop() {
        guard += 1;
        assert!(guard < 6000, "the list sweep does not end");
        let c = fresh(cx);
        let state = with(&win, &c, cx, |this, window, cx| {
            replay(this, window, cx, opener, &path);
            shown(this)
        });
        let (name, entries): (String, Vec<(String, String, bool, bool)>) = match state {
            Shown::Nothing => {
                if std::env::var_os("ZEN_TRACE").is_some() {
                    eprintln!("TRACE nothing opened by {opener} after {path:?}");
                }
                continue;
            }
            Shown::Pick(k, v) => (format!("pick:{k}"), v.into_iter().map(|(a, b)| (a, b, true, false)).collect()),
            Shown::Rib(k, v) => (format!("menu:{k}"), v),
            Shown::Border(v) => ("border".into(), v.into_iter().map(|(a, b)| (a, b, true, false)).collect()),
            Shown::Gallery(v) => ("styles".into(), v.into_iter().map(|(a, b)| (a, b, true, false)).collect()),
            Shown::Sym(v) => ("sym".into(), v.into_iter().map(|(a, b)| (a, b, true, false)).collect()),
        };
        seen.opened_by.entry(opener).or_insert_with(|| name.clone());
        let kind_only = name.split_once(':').map(|(_, k)| k.to_string()).unwrap_or_else(|| name.clone());
        // Entries of a menu with a submenu: the submenu entries are the ones to press
        let mut flat: Vec<(Step, String, String, bool)> = Vec::new();
        for (id, label, ready, sub) in entries {
            let mk = |sid: &str| -> Step {
                if name.starts_with("pick:") {
                    Step::Pick(sid.to_string())
                } else if name.starts_with("menu:") {
                    Step::Menu(sid.to_string())
                } else if name == "border" {
                    Step::Border(sid.to_string())
                } else if name == "sym" {
                    Step::Sym(sid.to_string())
                } else {
                    Step::Style(sid.to_string())
                }
            };
            if sub {
                let subs = with(&win, &c, cx, |this, _, _| this.menu_sub_entries(&id));
                for (sid, slabel, sready) in subs {
                    flat.push((mk(sid), sid.to_string(), format!("{label} > {slabel}"), sready));
                }
            } else {
                flat.push((mk(&id), id, label, ready));
            }
        }
        for (step, key, label, ready) in sample(flat) {
            if !ready {
                continue;
            }
            if let Some(why) = skipped(&kind_only, &key) {
                seen.skipped.push(format!("{kind_only}/{key}: {why}"));
                continue;
            }
            let what = format!("list {name} entry 「{label}」({key}), opened by {opener}");
            if std::env::var_os("ZEN_TRACE").is_some() {
                eprintln!("TRACE {what}");
            }
            let act = |this: &mut Calc, window: &mut gpui::Window, cx: &mut gpui::Context<Calc>| {
                replay(this, window, cx, opener, &path);
                apply_step(this, window, cx, &step);
                no_unwired(this, &what);
            };
            let c = fresh(cx);
            let (follow, opened) = with(&win, &c, cx, |this, window, cx| {
                act(this, window, cx);
                let again = this.pick.is_some() || this.menu_rib.is_some() || this.border_pal.is_some() || this.gallery_open || this.sym_menu.is_some();
                (again, opened_something(this))
            });
            if follow && path.len() < 3 {
                let mut p = path.clone();
                p.push(step.clone());
                work.push((opener, p));
            }
            if opened {
                dialog_probe(&win, &c, cx, &what, &act, &mut seen.dialogs);
            } else {
                with(&win, &c, cx, |this, window, cx| {
                    if let Err(e) = close_with_esc(this, window, cx) {
                        panic!("{what}: {e}");
                    }
                });
            }
            *seen.kinds.entry(name.clone()).or_insert(0) += 1;
        }
    }
    pyrun::set_work_dir(None);
    seen
}

fn run_list_sweep(cx: &mut gpui::TestAppContext) -> &'static ListSeen {
    static R: std::sync::OnceLock<ListSeen> = std::sync::OnceLock::new();
    R.get_or_init(|| run_list_sweep_once(cx))
}

#[gpui::test]
fn every_entry_of_every_list_runs(cx: &mut gpui::TestAppContext) {
    let seen = run_list_sweep(cx);
    let total: usize = seen.kinds.values().sum();
    eprintln!("calc lists: {} kinds, {} entries pressed, skipped {:?}, {} dialogs", seen.kinds.len(), total, seen.skipped, seen.dialogs.len());
    assert!(seen.kinds.len() >= 25, "only {} lists reached: {:?}", seen.kinds.len(), seen.kinds);
    assert!(total >= 200, "only {total} list entries pressed");
}

// ---- context menus ---------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Scene {
    Cell,
    CellWithFormulaAndComment,
    CellInTable,
    ColumnHeader,
    RowHeader,
    Shape,
}

const SCENES: &[Scene] =
    &[Scene::Cell, Scene::CellWithFormulaAndComment, Scene::CellInTable, Scene::ColumnHeader, Scene::RowHeader, Scene::Shape];

/// Prepares the scene and opens its context menu.
fn open_menu(this: &mut Calc, window: &mut gpui::Window, cx: &mut gpui::Context<Calc>, scene: Scene) {
    seed(this, window, cx);
    this.menu_at = Some((120.0, 120.0));
    this.menu_sub = None;
    match scene {
        Scene::Cell => {}
        Scene::CellWithFormulaAndComment => {
            let p = Pos::parse("E2").unwrap();
            this.sheet_mut().set(p, book::Cell::input("=SUM(B2:B3)"));
            recalc(this.sheet_mut());
            this.cursor = p;
            this.anchor = None;
            this.sync_input();
            this.sheet_mut().comments.insert(p, Default::default());
        }
        Scene::CellInTable => {
            this.sheet_mut().tables.push(book::TableDef {
                name: "T".into(),
                a: Pos::new(0, 0),
                b: Pos::new(2, 2),
                ..Default::default()
            });
            this.cursor = Pos::new(1, 1);
            this.anchor = None;
            this.sync_input();
        }
        Scene::ColumnHeader => this.menu_head = Some(true),
        Scene::RowHeader => this.menu_head = Some(false),
        Scene::Shape => {
            this.sheet_mut().shapes_new.push(book::SheetShape {
                kind: "rect".into(),
                line_w: 1.0,
                alpha: 1.0,
                ..Default::default()
            });
            this.shape_sel = Some(0);
            this.menu_shape = true;
        }
    }
}

type CtxEntry = (&'static str, &'static str, &'static str, bool, bool);

struct CtxSeen {
    ids: BTreeSet<String>,
    pressed: usize,
    disabled: usize,
    dialogs: Dialogs,
}

fn run_ctx_sweep_once(cx: &mut gpui::TestAppContext) -> CtxSeen {
    let _g = crate::tests::BINDER_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    pyrun::set_work_dir(None);
    let (win, c) = setup(cx);
    let mut seen = CtxSeen { ids: BTreeSet::new(), pressed: 0, disabled: 0, dialogs: Dialogs::new() };
    for scene in SCENES {
        let entries: Vec<CtxEntry> = with(&win, &c, cx, |this, window, cx| {
            open_menu(this, window, cx, *scene);
            this.ctx_menu_entries()
        });
        // Leaves: entries with a submenu are replaced by the entries of the submenu
        let mut leaves: Vec<(String, String, bool)> = Vec::new();
        for (id, label, _hint, ready, sub) in entries {
            if id.is_empty() {
                continue;
            }
            seen.ids.insert(id.to_string());
            if sub {
                let subs = with(&win, &c, cx, |this, _, _| this.menu_sub_entries(id));
                for (sid, slabel, sready) in subs {
                    seen.ids.insert(sid.to_string());
                    leaves.push((sid.to_string(), format!("{label} > {slabel}"), ready && sready));
                }
            } else {
                leaves.push((id.to_string(), label.to_string(), ready));
            }
        }
        assert!(!leaves.is_empty(), "{scene:?}: the context menu is empty");
        for (id, label, ready) in leaves {
            if !ready {
                seen.disabled += 1;
                continue;
            }
            if let Some(why) = skipped("ctx", &id) {
                eprintln!("skip ctx {scene:?}/{id}: {why}");
                continue;
            }
            let what = format!("context menu {scene:?} entry 「{label}」({id})");
            if std::env::var_os("ZEN_TRACE").is_some() {
                eprintln!("TRACE {what}");
            }
            let c = fresh(cx);
            let act = |this: &mut Calc, window: &mut gpui::Window, cx: &mut gpui::Context<Calc>| {
                open_menu(this, window, cx, *scene);
                this.menu_action(&id, window, cx);
                no_unwired(this, &what);
            };
            let opened = with(&win, &c, cx, |this, window, cx| {
                act(this, window, cx);
                opened_something(this)
            });
            if opened {
                dialog_probe(&win, &c, cx, &what, &act, &mut seen.dialogs);
            } else {
                with(&win, &c, cx, |this, window, cx| {
                    if let Err(e) = close_with_esc(this, window, cx) {
                        panic!("{what}: {e}");
                    }
                });
            }
            seen.pressed += 1;
        }
    }
    pyrun::set_work_dir(None);
    seen
}

fn run_ctx_sweep(cx: &mut gpui::TestAppContext) -> &'static CtxSeen {
    static R: std::sync::OnceLock<CtxSeen> = std::sync::OnceLock::new();
    R.get_or_init(|| run_ctx_sweep_once(cx))
}

#[gpui::test]
fn every_entry_of_every_context_menu_runs(cx: &mut gpui::TestAppContext) {
    let s = run_ctx_sweep(cx);
    eprintln!("calc context menus: {} entries pressed, {} disabled, {} dialogs", s.pressed, s.disabled, s.dialogs.len());
    assert!(s.pressed >= 40, "only {} context entries pressed", s.pressed);
}

// ---- dialogs ---------------------------------------------------------------------------

/// Dialog buttons that open nothing here: (id, reason).
const DIALOG_NEEDS: &[(&str, &str)] = &[
    ("td-resize", "needs the cursor in a table"),
    ("phonetic-edit", "needs a cell with text"),
    ("co-chat", "needs a workbook that has been saved (the chat is a file beside it)"),
];

fn run_dialog_sweep_once(cx: &mut gpui::TestAppContext) -> Dialogs {
    let _g = crate::tests::BINDER_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    pyrun::set_work_dir(None);
    let (win, _) = setup(cx);
    let mut dialogs = Dialogs::new();
    let mut plain = 0usize;
    for id in list_openers() {
        let c = fresh(cx);
        let what = format!("ribbon ({id})");
        let act = |this: &mut Calc, window: &mut gpui::Window, cx: &mut gpui::Context<Calc>| {
            seed(this, window, cx);
            this.run_from_ribbon(id, 0.0, cx);
        };
        let opened = with(&win, &c, cx, |this, window, cx| {
            act(this, window, cx);
            opened_something(this)
        });
        if opened {
            dialog_probe(&win, &c, cx, &what, &act, &mut dialogs);
        } else {
            plain += 1;
            with(&win, &c, cx, |this, window, cx| {
                if let Err(e) = close_with_esc(this, window, cx) {
                    panic!("{what}: {e}");
                }
            });
        }
    }
    pyrun::set_work_dir(None);
    eprintln!("calc dialogs from ribbon buttons: {} ({plain} buttons open none)", dialogs.len());
    dialogs
}

fn run_dialog_sweep(cx: &mut gpui::TestAppContext) -> &'static Dialogs {
    static R: std::sync::OnceLock<Dialogs> = std::sync::OnceLock::new();
    R.get_or_init(|| run_dialog_sweep_once(cx))
}

#[gpui::test]
fn every_dialog_opens_closes_and_confirms(cx: &mut gpui::TestAppContext) {
    let dialogs = run_dialog_sweep(cx);
    for id in Calc::DIALOG_IDS {
        let hit = dialogs.keys().any(|k| k.ends_with(&format!("({id})")));
        let needs = DIALOG_NEEDS.iter().any(|(i, _)| i == id);
        assert!(hit || needs, "the dialog button {id} opened nothing and is not in DIALOG_NEEDS");
    }
}

// ---- the File menu ---------------------------------------------------------------------

/// Entries of the File menu that are not pressed: (id, reason).
const FILE_SKIP: &[(&str, &str)] = &[
    ("f-open", "opens a native file dialog"),
    ("f-save", "a new workbook asks for a name in a native file dialog"),
    ("f-saveas", "opens a native file dialog"),
    ("f-folder", "opens a native folder dialog"),
    ("f-quit", "quits the program"),
    ("f-place", "starts the file manager of the machine"),
    ("f-html", "writes a file through a native save dialog"),
    ("f-csv", "writes a file through a native save dialog"),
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

#[derive(Default)]
struct FileSeen {
    items: Vec<String>,
    options: Vec<String>,
    picks: Vec<String>,
}

fn run_file_sweep_once(cx: &mut gpui::TestAppContext) -> FileSeen {
    let _g = crate::tests::BINDER_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    pyrun::set_work_dir(None);
    let (win, c) = setup(cx);
    let mut seen = FileSeen::default();
    let items = with(&win, &c, cx, |this, _, _| this.file_menu());
    for it in items {
        let (id, label) = (it.id, it.label.clone());
        if let Some((_, why)) = FILE_SKIP.iter().find(|(i, _)| *i == id) {
            eprintln!("skip File {id}: {why}");
            continue;
        }
        let what = format!("File menu 「{label}」({id})");
        with(&win, &c, cx, |this, window, cx| {
            seed(this, window, cx);
            this.tab = 0;
            this.file_menu_click(id, cx);
            no_unwired(this, &what);
            if let Err(e) = close_with_esc(this, window, cx) {
                panic!("{what}: {e}");
            }
        });
        seen.items.push(id.to_string());
    }
    let rows = with(&win, &c, cx, |this, _, _| this.option_rows());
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
            with(&win, &c, cx, |this, window, cx| {
                seed(this, window, cx);
                this.tab = 0;
                this.file_view = 2;
                for _ in 0..2 {
                    this.option_click(&id, cx);
                    no_unwired(this, &what);
                }
                if let Err(e) = close_with_esc(this, window, cx) {
                    panic!("{what}: {e}");
                }
            });
            seen.options.push(id);
        }
    }
    // The Print page: the lists of the page, as `print_view` builds their keys
    let mut picks: Vec<String> = Vec::new();
    picks.extend((0..3).map(|i| format!("r:{i}")));
    picks.extend(crate::util::paper_rows().into_iter().map(|(code, _)| format!("s:{code}")));
    picks.extend((0..2).map(|i| format!("o:{i}")));
    picks.extend((0..3).map(|i| format!("m:{i}")));
    picks.push("m:9".into());
    picks.extend((0..4).map(|i| format!("c:{i}")));
    for key in picks {
        let what = format!("Print page pick {key}");
        with(&win, &c, cx, |this, window, cx| {
            seed(this, window, cx);
            this.tab = 0;
            this.file_view = 6;
            this.print_open();
            this.print_pick(&key);
            no_unwired(this, &what);
            if let Err(e) = close_with_esc(this, window, cx) {
                panic!("{what}: {e}");
            }
        });
        seen.picks.push(key);
    }
    pyrun::set_work_dir(None);
    seen
}

#[gpui::test]
fn every_page_of_the_file_menu_opens_and_closes(cx: &mut gpui::TestAppContext) {
    let seen = run_file_sweep_once(cx);
    eprintln!("calc File menu: {} items, {} option cells, {} print picks", seen.items.len(), seen.options.len(), seen.picks.len());
    assert!(seen.items.len() >= 8, "{:?}", seen.items);
    assert!(seen.options.len() >= 5, "{:?}", seen.options);
    assert!(seen.picks.len() >= 10, "{:?}", seen.picks);
}

// ---- coverage --------------------------------------------------------------------------

/// `pick_kind = "x"` lists that no sweep opens, with the reason (they need a pivot table, a
/// slicer, a formula being typed ... that the sweep does not build).
const PICK_KIND_UNREACHED: &[(&str, &str)] = &[
    ("arrows-pick", "needs trace arrows on the sheet"),
    ("changes-pick", "needs tracked changes in the workbook"),
    ("cond-act-pick", "needs a conditional format rule under the cursor"),
    ("dedup-pick", "asked while removing duplicates from a range that has them"),
    ("fn-complete", "opens while a formula is typed in the cell"),
    ("history", "needs a saved workbook that has backup copies"),
    ("name-scope", "asked while defining a name"),
    ("pagebreak", "needs the cursor on a row below the first one"),
    ("shape", "only set while a shape of the gallery is applied (the gallery itself is the kind shape-all)"),
    ("pivot-filter-pick", "needs a pivot table"),
    ("pivot-group-pick", "needs a pivot table"),
    ("pivot-showas-pick", "needs a pivot table"),
    ("pivot-sort-pick", "needs a pivot table"),
    ("pivot-style-pick", "needs a pivot table"),
    ("recover", "needs a backup copy of the workbook"),
    ("scenario-del", "needs a saved scenario"),
    ("slicer-refs", "needs a table or a pivot table with a slicer"),
    ("sort-expand", "asked when sorting a selection with data next to it"),
    ("subtotal-agg-pick", "asked inside the subtotal form"),
    ("unhide", "needs a hidden sheet"),
    ("border-color-pick", "opened from the line colour field of the Cell settings panel"),
    ("f-export", "File > Download as: every entry writes a file through a native save dialog"),
];

/// Buttons of `MENU_IDS` that the ribbon opens under another id (`mk_btn_ex` in view.rs), and
/// those that open nothing without something to act on: (id, the id the sweep presses, or the
/// reason).
const MENU_ALIAS: &[(&str, &str)] = &[
    ("pagemargins", "margins-menu"),
    ("pageorient", "orient-menu"),
    ("pagesize", "size-menu"),
    ("printarea", "area-menu"),
    ("inschart", "chart-menu"),
    ("defname", "names-menu"),
    ("format", "format-menu"),
];
const MENU_NEEDS: &[(&str, &str)] = &[
    ("pagebreak", "needs the cursor below the first row"),
    ("recover", "needs a backup copy of the workbook"),
    ("sheet-view", "needs a hidden sheet"),
    ("pivot-style", "needs the cursor in a pivot table"),
    ("pivot-fields", "needs the cursor in a pivot table"),
    ("co-history", "needs a saved workbook"),
    ("edit-header", "needs a saved workbook"),
    ("paste-name", "needs a defined name"),
    ("remove-arrows", "needs trace arrows on the sheet"),
];

/// The strings `pick_kind` is set to in the sources
fn pick_kind_literals() -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for src in [
        include_str!("cmds.rs"), include_str!("picks.rs"), include_str!("state.rs"), include_str!("chartgal.rs"),
        include_str!("cmd_cells.rs"), include_str!("cmd_data.rs"), include_str!("cmd_page.rs"), include_str!("cmd_pivot.rs"),
        include_str!("cmd_review.rs"), include_str!("picked_data.rs"), include_str!("picked_look.rs"), include_str!("prompt_data.rs"),
        include_str!("prompt_look.rs"), include_str!("view_dialogs.rs"), include_str!("view_grid.rs"), include_str!("view_grid/cell.rs"), include_str!("view_grid/headings.rs"), include_str!("view_lists.rs"),
        include_str!("view_marks.rs"), include_str!("view_ribbon.rs"), include_str!("view_ribbon/button.rs"), include_str!("view_ribbon/groups.rs"), include_str!("view_status.rs"),
        include_str!("rib.rs"), include_str!("input.rs"), include_str!("view.rs"),
        include_str!("panels.rs"), include_str!("panels/cell.rs"), include_str!("panels/folder.rs"), include_str!("panels/table.rs"),
        include_str!("view/around.rs"), include_str!("view/drawings.rs"), include_str!("view/window.rs"),
    ] {
        for line in src.lines() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            if let Some(i) = line.find("pick_kind = \"") {
                let rest = &line[i + 13..];
                if let Some(j) = rest.find('"') {
                    out.insert(rest[..j].to_string());
                }
            }
        }
    }
    out
}

/// Context menu entries that no scene draws: (id, reason).
const CTX_UNREACHED: &[(&str, &str)] = &[];

/// The ids of the entries written in `ctx_menu_entries`
fn ctx_ids_in_source() -> BTreeSet<String> {
    let src = include_str!("view.rs");
    let from = src.find("pub(crate) fn ctx_menu_entries").expect("ctx_menu_entries");
    let body = &src[from..];
    let to = body.find("\n}\n").unwrap_or(body.len());
    let body = &body[..to];
    let mut out = BTreeSet::new();
    let mut rest = body;
    while let Some(i) = rest.find("(\"") {
        rest = &rest[i + 2..];
        if let Some(j) = rest.find('"') {
            let id = &rest[..j];
            let after = rest[j + 1..].trim_start();
            if !id.is_empty() && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') && after.starts_with(',') {
                out.insert(id.to_string());
            }
        }
    }
    out
}

#[gpui::test]
fn nothing_in_the_calc_is_left_out_of_the_sweeps(cx: &mut gpui::TestAppContext) {
    let lists = run_list_sweep(cx);
    let ctx = run_ctx_sweep(cx);
    let dlg = run_dialog_sweep(cx);
    let mut problems: Vec<String> = Vec::new();
    for id in Calc::MENU_IDS {
        let via = MENU_ALIAS.iter().find(|(i, _)| i == id).map(|(_, a)| *a).unwrap_or(id);
        if !lists.opened_by.contains_key(via) && !MENU_NEEDS.iter().any(|(i, _)| i == id) {
            problems.push(format!("MENU_IDS button {id} opened no list in the sweep"));
        }
    }
    for k in pick_kind_literals() {
        if k == "value" {
            continue;
        }
        if !lists.kinds.contains_key(&format!("pick:{k}")) && !PICK_KIND_UNREACHED.iter().any(|(i, _)| *i == k) {
            problems.push(format!("pick kind {k} is set in the sources but no sweep opened it (add it to PICK_KIND_UNREACHED with the reason, or fix the sweep)"));
        }
    }
    for id in ctx_ids_in_source() {
        if !ctx.ids.contains(&id) && !CTX_UNREACHED.iter().any(|(i, _)| *i == id) {
            problems.push(format!("context menu entry {id} is in ctx_menu_entries but no scene draws it (CTX_UNREACHED)"));
        }
    }
    for id in Calc::DIALOG_IDS {
        let hit = dlg.keys().any(|k| k.ends_with(&format!("({id})")));
        if !hit && !DIALOG_NEEDS.iter().any(|(i, _)| i == id) {
            problems.push(format!("dialog button {id} opened nothing"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}


