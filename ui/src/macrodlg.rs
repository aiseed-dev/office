//! The macros dialog, **shared by calc and writer** (stage 2 of
//! docs/design/python-macro.ja.adoc).
//!
//! The look is Euro-Office's `Common.Views.MacrosDialog`
//! (vendor/web-apps/apps/common/main/lib/view/MacrosDialog.js and
//! resources/less/macros-dialog.less): a 810 x 512 window that can be
//! resized (minimum 750 x 350); on the left a list of macros and, in calc
//! only, a list of custom functions, each with a header and add buttons; on
//! the right a row of buttons (undo, redo, run, debug, copy, rename, delete)
//! over the code; Save and Cancel at the bottom.
//!
//! What differs from Euro-Office is stated here once:
//!
//! * no "autostart" check box (DESIGN: opening never runs a macro)
//! * the output pane under the code (Debug and a failed Run fill it)
//! * the macros are files of the document's folder, so Save writes them
//!
//! This file keeps the model and draws it. What needs the application (run a
//! macro, close) comes back as an [`Eff`] and the application
//! does it. Add, rename, copy and delete only change the model; **Save**
//! writes `.py` files and `pyproject.toml` (through `pyrun::entry`), and
//! **Cancel** throws the changes away.

use crate::pyedit::{colorize, tok_color, PyEdit};
use gpui::{div, prelude::*, px, rgb, AnyElement, Context, Rgba, SharedString};
use typeset::Editor;
use pyrun::entry::{self, Entry};
use std::path::PathBuf;

/// The two lists of the dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Macro,
    Func,
}

/// Where the keys go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Code,
    /// The name box of the rename window
    Rename,
}

/// One macro or custom function of the dialog.
pub struct Item {
    pub kind: Kind,
    pub group: &'static str,
    pub name: String,
    /// The entry on disk; `None` for one made in this dialog and not saved yet
    pub orig: Option<Entry>,
    pub edit: PyEdit,
    /// True for an entry of an installed package (it is not in the binder)
    pub readonly: bool,
}

impl Item {
    pub fn dirty(&self) -> bool {
        self.orig.is_none() || self.edit.dirty() || self.orig.as_ref().is_some_and(|o| o.name != self.name)
    }
}

/// What a run left behind (the pane under the code).
#[derive(Clone, Debug, Default)]
pub struct Output {
    pub text: String,
    /// Line (0-based) of the macro's own file where the error is
    pub err_line: Option<usize>,
    pub failed: bool,
}

/// What a press or a key asks of the dialog.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Select(usize),
    Add(Kind),
    Undo,
    Redo,
    Run,
    Debug,
    Copy,
    Rename,
    RenameOk,
    RenameCancel,
    Delete,
    Save,
    Cancel,
    /// A press on the grip at the bottom right corner
    Resize(f32, f32),
    /// A press on an edge or a corner of the window: which one (`EDGE_*`
    /// bits) and where the pointer is
    Edge(u8, f32, f32),
    /// A press on the title bar
    MoveWin(f32, f32),
    /// The mouse moved while a grab is held
    Drag(f32, f32),
    DragEnd,
    /// A press in the code: byte offset in the text, shift held, click count
    Place { off: usize, extend: bool, clicks: usize },
    /// The mouse moved over the code with the button down (offset)
    PlaceTo(usize),
    /// The wheel over the code: lines down, unscaled px to the right
    Wheel(f32, f32),
    /// The scroll bars (`ui::scrollbar`): the new first line, and the new sideways offset in
    /// unscaled px
    VBarTo(f32),
    HBarTo(f32),
    Noop,
}

/// What the mouse holds while the button is down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grab {
    /// The title bar: pointer and window position at the press
    Move { mx: f32, my: f32, x: f32, y: f32 },
    /// An edge or a corner: pointer, position and size at the press
    Size { edge: u8, mx: f32, my: f32, x: f32, y: f32, w: f32, h: f32 },
    /// A drag selection in the code
    Select,
}

pub const EDGE_L: u8 = 1;
pub const EDGE_T: u8 = 2;
pub const EDGE_R: u8 = 4;
pub const EDGE_B: u8 = 8;

/// What the application has to do after [`MacroDialog::act`].
#[derive(Clone, Debug, PartialEq)]
pub enum Eff {
    /// Close the dialog
    Close,
    /// Run this entry (already saved). `debug` fills the output pane
    Run { entry: Box<EntryRef>, debug: bool },
    /// A message for the status bar
    Status(String),
    /// The files were written; the lists of the application are to be read again
    Saved,
}

/// `Entry` without the derive noise (it is `Debug + PartialEq` already).
pub type EntryRef = Entry;

pub struct MacroDialog {
    /// calc: custom functions are shown, and a macro is `def main()`
    pub calc: bool,
    pub binder: Option<PathBuf>,
    pub items: Vec<Item>,
    pub sel: Option<usize>,
    removed: Vec<Entry>,
    /// A broken `pyproject.toml`: shown instead of the lists, editing is off
    pub error: Option<String>,
    pub focus: Focus,
    pub rename: Option<Editor>,
    pub out: Option<Output>,
    pub msg: Option<String>,
    /// Size in logical px before the UI scale (810 x 512 at first)
    pub w: f32,
    pub h: f32,
    /// What the mouse holds (a move, a resize, a selection, a scroll bar)
    pub grab: Option<Grab>,
    /// Where the window is, in px of the application window, once it was
    /// moved or resized; `None` keeps it in the middle
    pub pos: Option<(f32, f32)>,
    pub running: bool,
    /// Where the window was drawn the last time (set by the drawing)
    pub top_left: std::cell::Cell<(f32, f32)>,
    /// UI scale and window size of the last drawing (the drag needs them)
    pub last: std::cell::Cell<(f32, f32, f32)>,
}

pub const W0: f32 = 810.0;
pub const H0: f32 = 512.0;
pub const MIN_W: f32 = 750.0;
pub const MIN_H: f32 = 350.0;
/// The height of the output pane under the code
const PANE_H: f32 = 124.0;

/// `Macro 3` after `Macro 1` and `Macro 2`: the biggest number in use plus
/// one, counting the English and the translated word (Euro-Office does the
/// same in `onCreateMacros`).
pub fn next_name(existing: &[String], words: &[&str], sep: &str) -> String {
    let mut max = 0u32;
    for n in existing {
        for w in words {
            if let Some(rest) = n.strip_prefix(w) {
                if let Ok(i) = rest.trim_start_matches(|c| c == ' ' || c == '_').parse::<u32>() {
                    max = max.max(i);
                }
            }
        }
    }
    format!("{}{}{}", words[words.len() - 1], sep, max + 1)
}

fn template_for(calc: bool, kind: Kind, name: &str) -> String {
    if kind == Kind::Func {
        return entry::template(entry::FUNCS, name);
    }
    if calc {
        return entry::template(entry::PLUGINS, name);
    }
    // A document macro attaches to the open document and edits it by block
    format!(
        "# {name}: a macro of this folder. main() runs when the macro is run.\n\
         from officework.app import doc\n\
         \n\
         \n\
         def main():\n\
         \x20   d = doc.Doc.attach()  # the document that is open now\n\
         \x20   print(\"{name}\", d.block_count, \"blocks\")\n"
    )
}

impl MacroDialog {
    /// Reads the lists again from `binder` after the folder became trusted while
    /// the dialog was open. Nothing editable is lost: an untrusted folder shows
    /// only the installed (read-only) entries, and a dialog that already has a
    /// folder (`binder` unchanged) is left as it is.
    pub fn reload_from(&mut self, binder: Option<PathBuf>) {
        if self.binder == binder {
            return;
        }
        let fresh = Self::open(self.calc, binder);
        self.binder = fresh.binder;
        self.error = fresh.error;
        self.items = fresh.items;
        self.sel = fresh.sel;
        self.out = None;
    }

    /// Reads the lists from the binder (and the installed packages).
    pub fn open(calc: bool, binder: Option<PathBuf>) -> Self {
        let found = entry::discover_here_in(binder.as_deref());
        let mut d = MacroDialog {
            calc,
            binder,
            items: Vec::new(),
            sel: None,
            removed: Vec::new(),
            error: found.errors.first().cloned(),
            focus: Focus::Code,
            rename: None,
            out: None,
            msg: None,
            w: W0,
            h: H0,
            grab: None,
            pos: None,
            running: false,
            top_left: std::cell::Cell::new((0.0, 0.0)),
            last: std::cell::Cell::new((1.0, 1600.0, 1000.0)),
        };
        if d.error.is_some() {
            return d;
        }
        let groups: &[(Kind, &[&'static str])] = if calc {
            &[(Kind::Macro, &[entry::PLUGINS, entry::RIBBON]), (Kind::Func, &[entry::FUNCS])]
        } else {
            &[(Kind::Macro, &[entry::PLUGINS, entry::RIBBON])]
        };
        for (kind, gs) in groups {
            for g in gs.iter() {
                for e in found.group(g) {
                    let (dir, stem, text) = match &e.file {
                        Some(f) => (
                            f.parent().map(PathBuf::from).unwrap_or_default(),
                            f.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
                            std::fs::read_to_string(f).unwrap_or_default(),
                        ),
                        None => (PathBuf::new(), e.name.clone(), String::new()),
                    };
                    d.items.push(Item {
                        kind: *kind,
                        group: g,
                        name: e.name.clone(),
                        orig: Some(e.clone()),
                        edit: PyEdit::new(dir, stem, &text),
                        readonly: !e.binder || e.file.is_none(),
                    });
                }
            }
        }
        // Macros before functions, as the two lists are drawn
        d.items.sort_by_key(|i| i.kind == Kind::Func);
        d.sel = d.items.iter().position(|i| i.kind == Kind::Macro).or(if d.items.is_empty() { None } else { Some(0) });
        d
    }

    pub fn list(&self, kind: Kind) -> Vec<usize> {
        (0..self.items.len()).filter(|&i| self.items[i].kind == kind).collect()
    }

    pub fn selected(&self) -> Option<&Item> {
        self.sel.and_then(|i| self.items.get(i))
    }

    /// The code editor of the selected item while the keys go to the code.
    pub fn code_mut(&mut self) -> Option<&mut PyEdit> {
        if self.focus != Focus::Code || self.error.is_some() {
            return None;
        }
        let i = self.sel?;
        let lines = self.view_lines();
        let it = self.items.get_mut(i)?;
        if it.readonly {
            return None;
        }
        it.edit.view = it.edit.fit(lines);
        Some(&mut it.edit)
    }

    /// The code of the selected item, for the mouse (reading and selecting is
    /// allowed on an installed macro too).
    fn code_any(&mut self) -> Option<&mut PyEdit> {
        if self.error.is_some() {
            return None;
        }
        let i = self.sel?;
        let lines = self.view_lines();
        let it = self.items.get_mut(i)?;
        it.edit.view = it.edit.fit(lines);
        Some(&mut it.edit)
    }

    /// Called before each drawing: the code follows a caret that moved.
    pub fn settle(&mut self) {
        if let Some(p) = self.code_any() {
            p.settle();
        }
    }

    /// The editor that takes the typing now (never absent: an empty one stands in).
    pub fn editor_mut(&mut self) -> &mut Editor {
        match self.focus {
            Focus::Rename if self.rename.is_some() => self.rename.as_mut().unwrap(),
            _ => {
                let i = self.sel.filter(|i| *i < self.items.len());
                match i {
                    Some(i) => &mut self.items[i].edit.ed,
                    None => {
                        // No item: typing has nowhere to go; a dummy keeps the type simple
                        self.rename.get_or_insert_with(|| Editor::new(""))
                    }
                }
            }
        }
    }

    pub fn editor_ref(&self) -> &Editor {
        static EMPTY: std::sync::OnceLock<Editor> = std::sync::OnceLock::new();
        match self.focus {
            Focus::Rename if self.rename.is_some() => self.rename.as_ref().unwrap(),
            _ => match self.sel.and_then(|i| self.items.get(i)) {
                Some(it) => &it.edit.ed,
                None => EMPTY.get_or_init(|| Editor::new("")),
            },
        }
    }

    /// True when a text window is open over the dialog (the code does not take keys).
    pub fn modal(&self) -> bool {
        self.rename.is_some()
    }

    fn names(&self, kind: Kind) -> Vec<String> {
        self.items.iter().filter(|i| i.kind == kind).map(|i| i.name.clone()).collect()
    }

    /// Makes sure there is a folder for a new macro. The dialog was opened with
    /// the trusted folder only; when it has none, the open folder is trusted here
    /// if it is clean (the user starts his own macros in it). A folder with code
    /// that the user did not trust stays stopped. Opening the dialog trusts
    /// nothing.
    fn need_binder(&mut self) -> Result<(), Eff> {
        if self.binder.is_none() {
            match pyrun::folder_for_new_macro() {
                Ok(f) => self.binder = Some(f),
                Err(e) => return Err(Eff::Status(no_folder_message(&e))),
            }
        }
        Ok(())
    }

    /// A new item with its template, selected.
    pub fn add(&mut self, kind: Kind) -> Result<(), Eff> {
        self.need_binder()?;
        let name = match kind {
            Kind::Macro => next_name(&self.names(kind), &["Macro", crate::t!("macro_macro")], " "),
            // A function name is an identifier: no space
            Kind::Func => next_name(
                &self.names(kind),
                &["Custom_function", &crate::t!("macro_custom_function").replace(' ', "_")],
                "_",
            ),
        };
        let text = template_for(self.calc, kind, &name);
        self.push_new(kind, entry::PLUGINS, name, &text);
        Ok(())
    }

    fn push_new(&mut self, kind: Kind, group: &'static str, name: String, text: &str) {
        let group = if kind == Kind::Func { entry::FUNCS } else { group };
        let dir = self.binder.clone().unwrap_or_default().join(entry::PACKAGE);
        let stem: String = name.chars().map(|c| if c.is_whitespace() { '_' } else { c }).collect();
        let mut edit = PyEdit::new(dir, stem, text);
        edit.saved = String::new();
        self.items.push(Item { kind, group, name, orig: None, edit, readonly: false });
        // Keep the macros before the functions
        let new = self.items.len() - 1;
        let at = if kind == Kind::Macro {
            self.items.iter().position(|i| i.kind == Kind::Func).unwrap_or(new)
        } else {
            new
        };
        let it = self.items.remove(new);
        self.items.insert(at, it);
        self.sel = Some(at);
        self.out = None;
        self.focus = Focus::Code;
    }

    /// Copy: the same code under `<name>_copy` (Euro-Office does the same).
    pub fn copy(&mut self) -> Result<(), Eff> {
        self.need_binder()?;
        let Some(it) = self.selected() else { return Ok(()) };
        let (kind, group, from) = (it.kind, it.group, it.name.clone());
        let mut to = format!("{from}_copy");
        let names = self.names(kind);
        let mut n = 2;
        while names.contains(&to) {
            to = format!("{from}_copy{n}");
            n += 1;
        }
        let mut text = it.edit.ed.text().to_string();
        if kind == Kind::Func {
            text = text.replace(&format!("def {from}("), &format!("def {to}("));
        }
        self.push_new(kind, group, to, &text);
        Ok(())
    }

    pub fn begin_rename(&mut self) {
        if let Some(it) = self.selected() {
            if it.readonly {
                self.msg = Some(crate::t!("macro_dlg_installed").to_string());
                return;
            }
            let mut ed = Editor::new(&it.name);
            ed.select_all();
            self.rename = Some(ed);
            self.focus = Focus::Rename;
        }
    }

    /// Takes the new name. An empty name is refused (Euro-Office: `allowBlank: false`).
    pub fn finish_rename(&mut self) {
        let Some(ed) = self.rename.take() else { return };
        self.focus = Focus::Code;
        let new = ed.text().trim().to_string();
        let Some(i) = self.sel else { return };
        if new.is_empty() || new == self.items[i].name {
            return;
        }
        let kind = self.items[i].kind;
        if self.items.iter().enumerate().any(|(j, o)| j != i && o.kind == kind && o.name == new) {
            self.msg = Some(crate::tf!("cannot_create", format!("\"{new}\" already exists")).to_string());
            return;
        }
        if kind == Kind::Func {
            let old = self.items[i].name.clone();
            let t = self.items[i].edit.ed.text().replace(&format!("def {old}("), &format!("def {new}("));
            if t != self.items[i].edit.ed.text() {
                self.items[i].edit.ed = Editor::new(&t);
                self.items[i].edit.ed.move_to(0, false);
            }
        }
        self.items[i].name = new;
    }

    /// Delete. Euro-Office asks nothing; the file goes only when Save is pressed.
    pub fn delete(&mut self) {
        let Some(i) = self.sel else { return };
        if self.items[i].readonly {
            self.msg = Some(crate::t!("macro_dlg_installed").to_string());
            return;
        }
        let it = self.items.remove(i);
        if let Some(o) = it.orig {
            self.removed.push(o);
        }
        let kind = it.kind;
        // The next one of the same list, else the one before, else nothing
        let same = self.list(kind);
        self.sel = same.iter().copied().find(|&j| j >= i).or(same.last().copied()).or_else(|| {
            if self.items.is_empty() { None } else { Some(0) }
        });
        self.out = None;
    }

    /// Writes one item (its file, and its line of `pyproject.toml`). Returns
    /// the entry that runs it.
    pub fn save_item(&mut self, i: usize) -> Result<Entry, String> {
        let calc = self.calc;
        let Some(b) = self.binder.clone() else {
            return Err(crate::t!("macros_save_document_first").to_string());
        };
        let it = &mut self.items[i];
        if it.readonly {
            return it.orig.clone().ok_or_else(|| "no entry".to_string());
        }
        let text = it.edit.ed.text().to_string();
        let e = match &it.orig {
            None => {
                if !calc && it.kind == Kind::Macro {
                    entry::add_script_entry(&b, it.group, &it.name, &text)?
                } else {
                    entry::add_entry(&b, it.group, &it.name, Some(&text))?
                }
            }
            Some(o) => {
                let mut e = o.clone();
                if o.name != it.name {
                    e = entry::rename_entry(&b, it.group, &o.name, &it.name)?;
                }
                if let Some(f) = &e.file {
                    if !it.edit.dirty() && o.name == it.name {
                        // nothing to write
                    } else {
                        std::fs::write(f, &text).map_err(|er| format!("{}: {er}", f.display()))?;
                    }
                }
                e
            }
        };
        if let Some(f) = &e.file {
            it.edit.dir = f.parent().map(PathBuf::from).unwrap_or_default();
            it.edit.name = f.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        }
        it.edit.saved = text;
        it.orig = Some(e.clone());
        Ok(e)
    }

    /// Save: deletions first, then every changed item. Returns how many were written.
    pub fn save_all(&mut self) -> Result<usize, String> {
        let Some(b) = self.binder.clone() else {
            return Ok(0);
        };
        let mut n = 0;
        for o in std::mem::take(&mut self.removed) {
            entry::delete_entry(&b, &o.group, &o.name)?;
            n += 1;
        }
        for i in 0..self.items.len() {
            if self.items[i].readonly || !self.items[i].dirty() {
                continue;
            }
            self.save_item(i)?;
            n += 1;
        }
        Ok(n)
    }

    /// The error line of a traceback, for the file of the selected item.
    pub fn error_line_of(&self, stderr: &str) -> Option<usize> {
        let it = self.selected()?;
        let stem = format!("{}.py", it.edit.name);
        let mut line = None;
        for l in stderr.lines() {
            // `  File "…/macros/x.py", line 7, in main`
            if let Some(p) = l.trim_start().strip_prefix("File \"") {
                if let Some((path, rest)) = p.split_once("\", line ") {
                    if path.ends_with(&stem) {
                        let n: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                        if let Ok(n) = n.parse::<usize>() {
                            line = Some(n.saturating_sub(1));
                        }
                    }
                }
            }
        }
        line
    }

    /// Fills the pane after a run. `stdout`/`stderr` are what the process wrote.
    pub fn set_result(&mut self, ok: bool, stdout: &str, stderr: &str, show: bool) {
        self.set_result_at(ok, stdout, stderr, show, None);
    }

    /// Like [`Self::set_result`], with the error line (0-based, in the macro's file)
    /// when the caller knows it better than the traceback does (a macro that runs
    /// inside a generated script leaves no frame of its own file).
    pub fn set_result_at(&mut self, ok: bool, stdout: &str, stderr: &str, show: bool, line: Option<usize>) {
        self.running = false;
        if ok && !show {
            self.out = None;
            return;
        }
        let mut text = stdout.trim_end().to_string();
        if !stderr.trim().is_empty() {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(stderr.trim_end());
        }
        let err_line = if ok { None } else { line.or_else(|| self.error_line_of(stderr)) };
        self.out = Some(Output { text, err_line, failed: !ok });
    }

    /// One press or key. Returns what the application has to do.
    pub fn act(&mut self, a: Act) -> Vec<Eff> {
        self.msg = None;
        let mut fx = Vec::new();
        // A text window over the dialog takes only its own acts
        if self.modal()
            && !matches!(a, Act::RenameOk | Act::RenameCancel | Act::Noop | Act::Drag(..) | Act::DragEnd)
        {
            return fx;
        }
        match a {
            Act::Noop => {}
            Act::Select(i) => {
                if i < self.items.len() {
                    self.sel = Some(i);
                    self.out = None;
                    self.focus = Focus::Code;
                }
            }
            Act::Add(k) => {
                if self.error.is_none() {
                    if let Err(e) = self.add(k) {
                        fx.push(e);
                    }
                }
            }
            Act::Undo => {
                if let Some(p) = self.code_mut() {
                    p.ed.undo();
                    p.follow();
                }
            }
            Act::Redo => {
                if let Some(p) = self.code_mut() {
                    p.ed.redo();
                    p.follow();
                }
            }
            Act::Run | Act::Debug => {
                if self.running || self.error.is_some() {
                    return fx;
                }
                let Some(i) = self.sel else { return fx };
                if self.items[i].kind == Kind::Func {
                    return fx; // `lock-for-function`: a function is not run from here
                }
                match self.save_item(i) {
                    Ok(e) => {
                        self.running = true;
                        self.out = None;
                        fx.push(Eff::Run { entry: Box::new(e), debug: a == Act::Debug });
                    }
                    Err(e) => fx.push(Eff::Status(e)),
                }
            }
            Act::Copy => {
                if let Err(e) = self.copy() {
                    fx.push(e);
                }
            }
            Act::Rename => self.begin_rename(),
            Act::RenameOk => self.finish_rename(),
            Act::RenameCancel => {
                self.rename = None;
                self.focus = Focus::Code;
            }
            Act::Delete => self.delete(),
            Act::Save => match self.save_all() {
                Ok(_) => {
                    fx.push(Eff::Saved);
                    fx.push(Eff::Status(crate::t!("macro_dlg_saved").to_string()));
                    fx.push(Eff::Close);
                }
                Err(e) => {
                    self.msg = Some(e.clone());
                    fx.push(Eff::Status(e));
                }
            },
            Act::Cancel => fx.push(Eff::Close),
            Act::Resize(x, y) => return self.act(Act::Edge(EDGE_R | EDGE_B, x, y)),
            Act::Edge(edge, x, y) => {
                let (x0, y0) = self.top_left.get();
                self.pos = Some((x0, y0));
                self.grab = Some(Grab::Size { edge, mx: x, my: y, x: x0, y: y0, w: self.w, h: self.h });
            }
            Act::MoveWin(x, y) => {
                let (x0, y0) = self.top_left.get();
                self.pos = Some((x0, y0));
                self.grab = Some(Grab::Move { mx: x, my: y, x: x0, y: y0 });
            }
            Act::Drag(x, y) => {
                let (us, vw, vh) = self.last.get();
                self.drag_to(x, y, us, (vw - 8.0) / us, (vh - 8.0) / us);
            }
            Act::DragEnd => self.grab = None,
            Act::Place { off, extend, clicks } => {
                self.focus = Focus::Code;
                if let Some(p) = self.code_any() {
                    match clicks {
                        0 | 1 => p.place(off, extend),
                        2 => p.select_word(off),
                        _ => p.select_line(off),
                    }
                    self.grab = Some(Grab::Select);
                }
            }
            Act::PlaceTo(off) => {
                if let Some(p) = self.code_any() {
                    p.place(off, true);
                }
            }
            Act::Wheel(lines, dx) => {
                if let Some(p) = self.code_any() {
                    if lines != 0.0 {
                        p.scroll_lines(lines);
                    }
                    if dx != 0.0 {
                        p.scroll_x_by(dx);
                    }
                }
            }
            Act::VBarTo(top) => {
                if let Some(p) = self.code_any() {
                    p.scroll_to(top);
                }
            }
            Act::HBarTo(x) => {
                if let Some(p) = self.code_any() {
                    p.scroll_x_to(x);
                }
            }
        }
        fx
    }

    /// The Enter key: where it goes depends on the focus.
    pub fn enter(&mut self) -> Vec<Eff> {
        match self.focus {
            Focus::Rename => self.act(Act::RenameOk),
            Focus::Code => {
                if let Some(p) = self.code_mut() {
                    p.newline();
                }
                Vec::new()
            }
        }
    }

    /// The Escape key: the window on top first, then the dialog.
    pub fn escape(&mut self) -> Vec<Eff> {
        match self.focus {
            Focus::Rename => self.act(Act::RenameCancel),
            Focus::Code => self.act(Act::Cancel),
        }
    }

    /// Mouse move while a move or a resize is held.
    pub fn drag_to(&mut self, x: f32, y: f32, us: f32, max_w: f32, max_h: f32) {
        match self.grab {
            Some(Grab::Move { mx, my, x: x0, y: y0 }) => {
                let (vw, vh, w, h) = {
                    let (_, vw, vh) = self.last.get();
                    (vw, vh, self.w * us, self.h * us)
                };
                self.pos = Some((
                    (x0 + x - mx).clamp(0.0, (vw - w).max(0.0)),
                    (y0 + y - my).clamp(0.0, (vh - h).max(0.0)),
                ));
            }
            Some(Grab::Size { edge, mx, my, x: x0, y: y0, w: w0, h: h0 }) => {
                let (dx, dy) = ((x - mx) / us, (y - my) / us);
                // A window cannot go out through the left or the top of the application
                let (mut w, mut h) = (w0, h0);
                if edge & EDGE_R != 0 {
                    w = w0 + dx;
                }
                if edge & EDGE_L != 0 {
                    w = w0 - dx;
                }
                if edge & EDGE_B != 0 {
                    h = h0 + dy;
                }
                if edge & EDGE_T != 0 {
                    h = h0 - dy;
                }
                let room_w = if edge & EDGE_L != 0 { w0 + x0 / us } else { max_w.min((self.last.get().1 - x0) / us) };
                let room_h = if edge & EDGE_T != 0 { h0 + y0 / us } else { max_h.min((self.last.get().2 - y0) / us) };
                w = w.clamp(MIN_W, room_w.max(MIN_W));
                h = h.clamp(MIN_H, room_h.max(MIN_H));
                let nx = if edge & EDGE_L != 0 { x0 + (w0 - w) * us } else { x0 };
                let ny = if edge & EDGE_T != 0 { y0 + (h0 - h) * us } else { y0 };
                self.w = w;
                self.h = h;
                self.pos = Some((nx, ny));
            }
            _ => {}
        }
    }

    /// Lines of code that fit now (the output pane takes some).
    pub fn view_lines(&self) -> usize {
        let pane = if self.out.is_some() { PANE_H + 10.0 } else { 0.0 };
        (((self.h - 34.0 - 37.0 - 44.0 - pane) / 18.0).floor() as usize).max(3)
    }
}

/// The text for a folder that cannot take a new macro: none is open, or its
/// macros are stopped because the user did not trust it.
fn no_folder_message(e: &pyrun::NewMacroErr) -> String {
    match e {
        pyrun::NewMacroErr::NoFolder => crate::t!("macros_save_document_first").to_string(),
        pyrun::NewMacroErr::Stopped(_) => crate::t!("macros_folder_stopped").to_string(),
    }
}

// ---------- driving from outside (the API's `press` with an `md:` id) ----------

/// Presses a part of the dialog by name, for the checks that cannot click:
/// `md:add`, `md:addfn`, `md:select:N`, `md:type:TEXT` (into whatever takes the
/// keys), `md:enter`, `md:escape`, and the names of the buttons (`undo`, `redo`,
/// `run`, `debug`, `copy`, `rename`, `delete`, `save`, `cancel`,
/// `renameok`, `renamecancel`).
pub fn drive(d: &mut MacroDialog, cmd: &str) -> Result<Vec<Eff>, String> {
    let cmd = cmd.strip_prefix("md:").unwrap_or(cmd);
    if let Some(n) = cmd.strip_prefix("select:") {
        let i: usize = n.parse().map_err(|_| format!("not a number: {n}"))?;
        return Ok(d.act(Act::Select(i)));
    }
    if let Some(t) = cmd.strip_prefix("type:") {
        d.editor_mut().insert(t);
        return Ok(Vec::new());
    }
    let a = match cmd {
        "add" => Act::Add(Kind::Macro),
        "addfn" => Act::Add(Kind::Func),
        "undo" => Act::Undo,
        "redo" => Act::Redo,
        "run" => Act::Run,
        "debug" => Act::Debug,
        "copy" => Act::Copy,
        "rename" => Act::Rename,
        "renameok" => Act::RenameOk,
        "renamecancel" => Act::RenameCancel,
        "delete" => Act::Delete,
        "save" => Act::Save,
        "cancel" => Act::Cancel,
        "enter" => return Ok(d.enter()),
        "escape" => return Ok(d.escape()),
        other => return Err(format!("no such part of the macros dialog: {other}")),
    };
    Ok(d.act(a))
}

impl MacroDialog {
    /// What a check reads: the lists, the selected one with its code, the pane.
    pub fn state_json(&self) -> String {
        let q = |s: &str| format!("{:?}", s);
        let items: Vec<String> = self
            .items
            .iter()
            .map(|i| {
                format!(
                    "{{\"name\":{},\"kind\":{},\"dirty\":{},\"saved\":{}}}",
                    q(&i.name),
                    q(if i.kind == Kind::Func { "func" } else { "macro" }),
                    i.dirty(),
                    i.orig.is_some()
                )
            })
            .collect();
        let sel = self.selected().map(|i| q(i.edit.ed.text())).unwrap_or_else(|| "null".into());
        let out = match &self.out {
            Some(o) => format!(
                "{{\"text\":{},\"failed\":{},\"err_line\":{}}}",
                q(&o.text),
                o.failed,
                o.err_line.map(|n| n.to_string()).unwrap_or_else(|| "null".into())
            ),
            None => "null".into(),
        };
        format!(
            "{{\"items\":[{}],\"sel\":{},\"code\":{},\"out\":{},\"error\":{},\"running\":{},\"modal\":{},\"w\":{},\"h\":{},\"x\":{},\"y\":{},\"top\":{},\"cursor\":{},\"selection\":{}}}",
            items.join(","),
            self.sel.map(|n| n.to_string()).unwrap_or_else(|| "null".into()),
            sel,
            out,
            self.error.as_deref().map(q).unwrap_or_else(|| "null".into()),
            self.running,
            self.modal(),
            self.w,
            self.h,
            self.top_left.get().0,
            self.top_left.get().1,
            self.selected().map(|i| i.edit.top).unwrap_or(0),
            self.selected().map(|i| i.edit.ed.cursor()).unwrap_or(0),
            q(self.selected().map(|i| &i.edit.ed.text()[i.edit.ed.selection()]).unwrap_or(""))
        )
    }
}

// ---------- drawing ----------

/// Colours of the dialog, taken from the theme of the application.
pub struct Look {
    pub bg: Rgba,
    pub head: Rgba,
    pub border: Rgba,
    pub fg: Rgba,
    pub dim: Rgba,
    pub hover: Rgba,
    pub sel: Rgba,
    pub accent: Rgba,
    pub danger: Rgba,
    pub dark: bool,
}

impl Look {
    /// The look of Euro-Office's window: the toolbar colour for the body and the caption,
    /// a divider line, the theme's text colours.
    pub fn from_chrome(c: &crate::theme::Chrome) -> Look {
        Look {
            bg: c.toolbar,
            head: c.toolbar,
            border: c.divider,
            fg: c.text,
            dim: c.text2,
            hover: c.hover,
            sel: c.pressed,
            accent: c.accent,
            danger: gpui::rgb(0xC62828),
            dark: c.dark,
        }
    }
}

/// The width of a caption at 11px (an estimate: the header collapses its captions by it)
fn caption_w(s: &str) -> f32 {
    s.chars().map(|c| if c.is_ascii() { 5.8 } else { 11.0 }).sum::<f32>()
}

fn icon_button<V: gpui::Render>(
    look: &Look,
    us: f32,
    id: &str,
    icon: &'static str,
    caption: Option<&str>,
    tip: &str,
    on: bool,
    cx: &mut Context<V>,
    act: Act,
    send: impl Fn(&mut V, Act, &mut Context<V>) + Clone + 'static,
) -> AnyElement {
    let hover = look.hover;
    let fg = if on { look.fg } else { look.dim };
    let mut b = div()
        .id(SharedString::from(id.to_string()))
        .flex_none()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .h(px(us * 28.0))
        .px(px(us * 4.0))
        .rounded_sm()
        .text_size(px(us * 11.0))
        .text_color(fg)
        .when(on, |d| d.cursor_pointer().hover(move |s| s.bg(hover)))
        .child(gpui::svg().path(SharedString::from(format!("icons/{icon}.svg"))).size(px(us * 20.0)).flex_none().text_color(fg));
    if let Some(c) = caption {
        b = b.child(SharedString::from(c.to_string()));
    }
    let _ = tip;
    if on {
        b = b.on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(move |v, _, _, cx| {
                cx.stop_propagation();
                send(v, act.clone(), cx);
                cx.notify();
            }),
        );
    }
    b.into_any_element()
}

fn separator_h(look: &Look) -> gpui::Div {
    div().w_full().h(px(1.0)).flex_none().bg(look.border)
}

/// Where the pointer is in the text: window px to a byte offset.
type Locate = std::rc::Rc<dyn Fn(&mut gpui::Window, f32, f32) -> usize>;

fn code_font(family: &SharedString) -> gpui::Font {
    gpui::Font {
        family: family.clone(),
        features: Default::default(),
        fallbacks: None,
        weight: gpui::FontWeight::NORMAL,
        style: gpui::FontStyle::Normal,
    }
}

/// The runs of a line: one per colour. They always add up to the line.
fn code_runs(line: &str, font: &gpui::Font, dark: bool, fg: Rgba) -> Vec<gpui::TextRun> {
    let mut v: Vec<gpui::TextRun> = Vec::new();
    let mut total = 0;
    for (frag, tok) in colorize(line) {
        let c = if dark && tok == crate::pyedit::Tok::Plain { fg } else { tok_color(tok) };
        total += frag.len();
        v.push(gpui::TextRun { len: frag.len(), font: font.clone(), color: c.into(), background_color: None, underline: None, strikethrough: None });
    }
    if total != line.len() {
        v = vec![gpui::TextRun { len: line.len(), font: font.clone(), color: fg.into(), background_color: None, underline: None, strikethrough: None }];
    }
    v
}

/// The code area: line numbers, the text with its colours, the selection, the
/// caret and the two scroll bars. The text is drawn by hand (a canvas) so that
/// the caret, the selection and the mouse use the widths the font really has.
/// Returns the element and the function that turns a pointer position into an
/// offset in the text.
fn code_view<V: gpui::Render>(
    look: &Look,
    p: &PyEdit,
    us: f32,
    font: SharedString,
    err: Option<usize>,
    readonly: bool,
    cx: &mut Context<V>,
    send: impl Fn(&mut V, Act, &mut Context<V>) + Clone + 'static,
) -> (AnyElement, Locate) {
    use crate::pyedit::{GUTTER, LINE_H};
    let sc = p.sc.clone();
    let text: std::rc::Rc<str> = std::rc::Rc::from(p.ed.text());
    let (top, view_rows) = (p.top, p.view.max(1));
    let (crow, ccol) = p.caret();
    let sel = p.ed.selection();
    let fnt = code_font(&font);
    let size = us * 12.5;
    let (fg, dim, accent, danger, hover, bg, dark) = (look.fg, look.dim, look.accent, look.danger, look.hover, look.bg, look.dark);

    // ---- the pointer to an offset ----
    let locate: Locate = {
        let (sc, text, fnt) = (sc.clone(), text.clone(), fnt.clone());
        std::rc::Rc::new(move |window: &mut gpui::Window, x: f32, y: f32| -> usize {
            let [bx, by, _, _] = sc.bounds.get();
            let rows = text.split('\n').count();
            let r = top as isize + ((y - by) / (us * LINE_H)).floor() as isize;
            let row = r.clamp(0, rows as isize - 1) as usize;
            let mut st = 0;
            for l in text.split('\n').take(row) {
                st += l.len() + 1;
            }
            let line = text[st..].split('\n').next().unwrap_or("");
            // A pointer above or below the lines still lands on the line it is nearest to
            let dx = x - bx - us * GUTTER + sc.hx.get() * us;
            if line.is_empty() || dx <= 0.0 {
                return st;
            }
            let run = gpui::TextRun { len: line.len(), font: fnt.clone(), color: gpui::black(), background_color: None, underline: None, strikethrough: None };
            let shaped = window.text_system().shape_line(SharedString::from(line.to_string()), gpui::px(size), &[run], None);
            st + shaped.closest_index_for_x(gpui::px(dx)).min(line.len())
        })
    };

    // ---- the drawing ----
    let canvas = {
        let (sc, text, fnt) = (sc.clone(), text.clone(), fnt.clone());
        gpui::canvas(
            {
                let sc = sc.clone();
                move |b: gpui::Bounds<gpui::Pixels>, _, _| {
                    sc.bounds.set([f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height)]);
                    sc.rows.set((f32::from(b.size.height) / (us * LINE_H)).floor() as usize);
                }
            },
            move |b: gpui::Bounds<gpui::Pixels>, _, window, cx| {
                let lh = gpui::px(us * LINE_H);
                let fsz = gpui::px(size);
                let lines: Vec<&str> = text.split('\n').collect();
                let mut starts = Vec::with_capacity(lines.len());
                let mut at = 0;
                for l in &lines {
                    starts.push(at);
                    at += l.len() + 1;
                }
                let shape = |window: &mut gpui::Window, line: &str, runs: &[gpui::TextRun]| {
                    window.text_system().shape_line(SharedString::from(line.to_string()), fsz, runs, None)
                };
                let (bw, bh) = (f32::from(b.size.width), f32::from(b.size.height));
                let room = ((bw - us * GUTTER) / us - crate::scrollbar::THICKNESS).max(10.0);
                sc.view_w.set(room);
                // How wide the text is: all of it when it is short, else what shows
                let (from, to) = if lines.len() <= 2000 { (0, lines.len()) } else { (top, (top + view_rows + 2).min(lines.len())) };
                let mut widest = 0.0f32;
                for l in &lines[from..to] {
                    if !l.is_empty() {
                        let r = [gpui::TextRun { len: l.len(), font: fnt.clone(), color: gpui::black(), background_color: None, underline: None, strikethrough: None }];
                        widest = widest.max(f32::from(shape(window, l, &r).width) / us);
                    }
                }
                sc.content_w.set(widest + 12.0);
                // The caret into view sideways
                if sc.reveal.replace(false) && crow >= top && crow < lines.len() {
                    let l = lines[crow];
                    let cx_ = if l.is_empty() {
                        0.0
                    } else {
                        let r = [gpui::TextRun { len: l.len(), font: fnt.clone(), color: gpui::black(), background_color: None, underline: None, strikethrough: None }];
                        f32::from(shape(window, l, &r).x_for_index(ccol.min(l.len()))) / us
                    };
                    let hx = sc.hx.get();
                    if cx_ < hx {
                        sc.hx.set((cx_ - 20.0).max(0.0));
                    } else if cx_ > hx + room - 8.0 {
                        sc.hx.set(cx_ - room + 24.0);
                    }
                }
                let max_hx = (sc.content_w.get() - room).max(0.0);
                if sc.hx.get() > max_hx {
                    sc.hx.set(max_hx);
                }
                let hx = sc.hx.get() * us;
                let ox = f32::from(b.origin.x);
                let oy = f32::from(b.origin.y);
                let rows_on = ((bh / (us * LINE_H)).ceil() as usize + 1).min(lines.len().saturating_sub(top));
                let sel_color = gpui::Hsla::from(Rgba { a: 0.30, ..accent });
                let text_x = ox + us * GUTTER - hx;
                for i in 0..rows_on {
                    let row = top + i;
                    let line = lines[row];
                    let y = oy + i as f32 * us * LINE_H;
                    let origin = gpui::point(gpui::px(text_x), gpui::px(y));
                    // Backgrounds: the error line, the caret's line
                    if err == Some(row) {
                        window.paint_quad(gpui::fill(gpui::Bounds { origin: gpui::point(b.origin.x, gpui::px(y)), size: gpui::size(b.size.width, lh) }, rgb(0xFBE3E1)));
                    } else if row == crow && !readonly && sel.is_empty() {
                        window.paint_quad(gpui::fill(gpui::Bounds { origin: gpui::point(b.origin.x, gpui::px(y)), size: gpui::size(b.size.width, lh) }, hover));
                    }
                    let runs = code_runs(line, &fnt, dark, fg);
                    let shaped = if line.is_empty() { None } else { Some(shape(window, line, &runs)) };
                    let xf = |i: usize| -> f32 { shaped.as_ref().map(|s| f32::from(s.x_for_index(i.min(line.len())))).unwrap_or(0.0) };
                    // The selection (a line break inside it shows as a little more)
                    let (ls, le) = (starts[row], starts[row] + line.len());
                    if sel.start < le + 1 && sel.end > ls && sel.start != sel.end {
                        let a = sel.start.max(ls) - ls;
                        let e = sel.end.min(le) - ls;
                        let x1 = xf(a);
                        let mut x2 = xf(e);
                        if sel.end > le {
                            x2 += us * 5.0;
                        }
                        if x2 > x1 {
                            window.paint_quad(gpui::fill(
                                gpui::Bounds { origin: gpui::point(gpui::px(text_x + x1), gpui::px(y)), size: gpui::size(gpui::px(x2 - x1), lh) },
                                sel_color,
                            ));
                        }
                    }
                    if let Some(s) = &shaped {
                        let _ = s.paint(origin, lh, gpui::TextAlign::Left, None, window, cx);
                    }
                    if row == crow && !readonly {
                        let x = text_x + xf(ccol);
                        window.paint_quad(gpui::fill(
                            gpui::Bounds { origin: gpui::point(gpui::px(x), gpui::px(y + 1.0)), size: gpui::size(gpui::px((us * 1.5).max(1.0)), gpui::px(us * LINE_H - 2.0)) },
                            fg,
                        ));
                    }
                }
                // The numbers cover whatever the sideways scroll pushed under them
                window.paint_quad(gpui::fill(gpui::Bounds { origin: b.origin, size: gpui::size(gpui::px(us * GUTTER), b.size.height) }, bg));
                for i in 0..rows_on {
                    let row = top + i;
                    let y = oy + i as f32 * us * LINE_H;
                    let n = format!("{}", row + 1);
                    let c = if err == Some(row) { danger } else if row == crow { accent } else { dim };
                    let run = [gpui::TextRun { len: n.len(), font: fnt.clone(), color: c.into(), background_color: None, underline: None, strikethrough: None }];
                    let s = shape(window, &n, &run);
                    let x = ox + us * (GUTTER - 8.0) - f32::from(s.width);
                    let _ = s.paint(gpui::point(gpui::px(x), gpui::px(y)), lh, gpui::TextAlign::Left, None, window, cx);
                }
            },
        )
        .absolute()
        .size_full()
    };

    // ---- the scroll bars ----
    let n_lines = text.split('\n').count();
    let mut area = div()
        .id("md-code")
        .relative()
        .flex_1()
        .min_h(px(0.0))
        .overflow_hidden()
        .bg(look.bg)
        .child(canvas);
    {
        let (locate2, s1, s2) = (locate.clone(), send.clone(), send.clone());
        area = area
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |v, e: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let off = locate2(window, f32::from(e.position.x), f32::from(e.position.y));
                    s1(v, Act::Place { off, extend: e.modifiers.shift, clicks: e.click_count }, cx);
                    cx.notify();
                }),
            )
            .on_scroll_wheel(cx.listener(move |v, e: &gpui::ScrollWheelEvent, _, cx| {
                // The platforms already turn a notch into the user's number of lines
                // (3 usually) and a shift + wheel into a sideways move; a touch pad
                // sends pixels
                let (dy, dx) = match e.delta {
                    gpui::ScrollDelta::Lines(l) => (-l.y, -l.x * 20.0),
                    gpui::ScrollDelta::Pixels(p) => (-f32::from(p.y) / (us * LINE_H), -f32::from(p.x) / us),
                };
                // A platform that did not turn shift + wheel into a sideways move
                let (dy, dx) = if e.modifiers.shift && dx == 0.0 { (0.0, dy * 13.0) } else { (dy, dx) };
                s2(v, Act::Wheel(dy, dx), cx);
                cx.notify();
            }));
    }
    // The bars are Euro-Office's (ui::scrollbar): the vertical one at the right edge, the
    // horizontal one along the bottom beside the line numbers
    let chrome = crate::theme::chrome(look.dark, crate::theme::App::Doc);
    let bar_w = us * crate::scrollbar::THICKNESS;
    let vm = crate::scrollbar::Metrics { content: n_lines as f32, view: view_rows as f32, offset: top as f32, step: 1.0 };
    let (cw, vw) = (sc.content_w.get(), sc.view_w.get());
    let hm = crate::scrollbar::Metrics { content: cw, view: vw, offset: sc.hx.get(), step: 20.0 };
    if vm.scrolls() {
        let s = send.clone();
        area = area.child(
            div().absolute().top(px(0.0)).bottom(px(0.0)).right(px(0.0)).child(crate::scrollbar::vbar(
                "md-vbar",
                &sc.vbar,
                vm,
                &chrome,
                us,
                cx,
                move |v, off, cx| s(v, Act::VBarTo(off), cx),
            )),
        );
    }
    if hm.scrolls() {
        let s = send.clone();
        area = area.child(
            div().absolute().left(px(us * GUTTER)).right(px(bar_w)).bottom(px(0.0)).child(crate::scrollbar::hbar(
                "md-hbar",
                &sc.hbar,
                hm,
                &chrome,
                us,
                cx,
                move |v, off, cx| s(v, Act::HBarTo(off), cx),
            )),
        );
    }
    (area.into_any_element(), locate)
}

fn text_box(look: &Look, us: f32, ed: &Editor, multi: bool, h: f32, placeholder: &str) -> AnyElement {
    let t = ed.text().to_string();
    let at = ed.cursor().min(t.len());
    let mut shown = t.clone();
    shown.insert(at, '|');
    let mut b = div()
        .w_full()
        .h(px(us * h))
        .px_2()
        .py_1()
        .border_1()
        .border_color(look.accent)
        .rounded_sm()
        .bg(look.bg)
        .text_size(px(us * 12.0))
        .text_color(look.fg)
        .overflow_hidden();
    if multi {
        b = b.flex().flex_col();
        if t.is_empty() {
            // The caret and the hint share the first line
            b = b.child(
                div()
                    .flex()
                    .flex_row()
                    .child("|")
                    .child(div().text_color(look.dim).child(SharedString::from(placeholder.to_string()))),
            );
        } else {
            for l in shown.split('\n') {
                b = b.child(div().child(SharedString::from(l.to_string())));
            }
        }
    } else {
        b = b.whitespace_nowrap().child(SharedString::from(shown));
    }
    b.into_any_element()
}

fn dlg_button<V: gpui::Render>(
    look: &Look,
    us: f32,
    id: &str,
    label: &str,
    primary: bool,
    cx: &mut Context<V>,
    act: Act,
    send: impl Fn(&mut V, Act, &mut Context<V>) + Clone + 'static,
) -> AnyElement {
    // Euro-Office's primary dialog button is blue whatever the editor (the accent colour is
    // for the editor's own marks); the other buttons use the toolbar colours
    let c = crate::theme::chrome(crate::theme::is_dark(), crate::theme::App::Doc);
    let (bg, fg, hover) = if primary {
        (c.primary, rgb(0xFFFFFF), c.primary_hover)
    } else {
        (look.bg, look.fg, look.hover)
    };
    div()
        .id(SharedString::from(id.to_string()))
        .flex_none()
        .w(px(us * 86.0))
        .h(px(us * 22.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded_sm()
        .border_1()
        .border_color(if primary { c.primary } else { look.border })
        .bg(bg)
        .text_color(fg)
        .text_size(px(us * 11.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover).opacity(0.9))
        .child(SharedString::from(label.to_string()))
        .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(move |v, _, _, cx| {
                cx.stop_propagation();
                send(v, act.clone(), cx);
                cx.notify();
            }),
        )
        .into_any_element()
}

/// The monospace face of the machine; one where a Japanese letter is twice as wide as a half-width one comes first
pub(crate) fn mono_family() -> &'static str {
    if cfg!(target_os = "macos") {
        "Menlo"
    } else if cfg!(windows) {
        "Consolas"
    } else {
        "Noto Sans Mono CJK JP"
    }
}

/// The window over the application. `view` is the size of the application
/// window in px. `send` is called for every press.
pub fn view<V: gpui::Render>(
    d: &MacroDialog,
    look: &Look,
    us: f32,
    _font: SharedString,
    view: (f32, f32),
    cx: &mut Context<V>,
    send: impl Fn(&mut V, Act, &mut Context<V>) + Clone + 'static,
) -> AnyElement {
    // Code is drawn in a monospace face whatever the document's font is
    let font: SharedString = mono_family().into();
    let w = (d.w * us).min(view.0 - 8.0).max(200.0);
    let h = (d.h * us).min(view.1 - 8.0).max(200.0);
    // In the middle until it is moved or resized
    let (x0, y0) = match d.pos {
        Some((px_, py_)) => (px_.clamp(0.0, (view.0 - w).max(0.0)), py_.clamp(0.0, (view.1 - h).max(0.0))),
        None => ((view.0 - w) / 2.0, ((view.1 - h) / 2.0).max(0.0)),
    };
    d.top_left.set((x0, y0));
    d.last.set((us, view.0, view.1));
    let left_w = (w * 0.30).max(us * 230.0);
    let right_w = w - left_w - 1.0;
    let s = send.clone();

    // ---- the lists ----
    let list_of = |kind: Kind, cx: &mut Context<V>| -> AnyElement {
        let mut col = div().flex().flex_col().flex_1().min_h(px(0.0)).overflow_hidden().px(px(us * 4.0)).pt(px(us * 2.0));
        for i in d.list(kind) {
            let it = &d.items[i];
            let on = d.sel == Some(i);
            let hover = look.hover;
            let send = send.clone();
            col = col.child(
                div()
                    .id(SharedString::from(format!("md-item-{i}")))
                    .flex_none()
                    .mt(px(us * 2.0))
                    .px(px(us * 8.0))
                    .py(px(us * 6.0))
                    .rounded_sm()
                    .text_size(px(us * 12.0))
                    .text_color(look.fg)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .cursor_pointer()
                    .bg(if on { look.sel } else { look.bg })
                    .when(!on, |s| s.hover(move |st| st.bg(hover)))
                    .child(SharedString::from(it.name.clone()))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |v, _, _, cx| {
                            cx.stop_propagation();
                            send(v, Act::Select(i), cx);
                            cx.notify();
                        }),
                    ),
            );
        }
        col.into_any_element()
    };
    let head = |label: String, buttons: Vec<AnyElement>| -> AnyElement {
        div()
            .flex()
            .flex_row()
            .items_center()
            .flex_none()
            .justify_between()
            .px(px(us * 12.0))
            .py(px(us * 7.0))
            .child(div().text_size(px(us * 12.0)).font_weight(gpui::FontWeight::BOLD).text_color(look.fg).child(SharedString::from(label)))
            .child(div().flex().flex_row().items_center().gap(px(us * 6.0)).children(buttons))
            .into_any_element()
    };
    let fmt_tip = |k: &str| k.to_string();
    let _ = fmt_tip;
    let usable = d.error.is_none();
    let mut macro_btns = Vec::new();
    macro_btns.push(icon_button(look, us, "md-add", "macro-add", None, crate::t!("macro_tip_add"), usable, cx, Act::Add(Kind::Macro), send.clone()));
    let macros_menu = div()
        .flex()
        .flex_col()
        .h(px(if d.calc { (h - us * 34.0 - us * 37.0) / 2.0 } else { h - us * 34.0 - us * 37.0 }))
        .overflow_hidden()
        .child(head(crate::t!("macro_macros").to_string(), macro_btns))
        .child(separator_h(look))
        .child(list_of(Kind::Macro, cx));
    let mut left = div().flex().flex_col().flex_none().w(px(left_w)).h_full().overflow_hidden().child(macros_menu);
    if d.calc {
        let narrow = caption_w(crate::t!("macro_custom_functions")) * us + us * 60.0 > left_w;
        let label = if narrow { crate::t!("macro_functions") } else { crate::t!("macro_custom_functions") };
        let fbtn = icon_button(look, us, "md-fadd", "macro-add", None, crate::t!("macro_tip_fn_add"), usable, cx, Act::Add(Kind::Func), send.clone());
        left = left.child(separator_h(look)).child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .overflow_hidden()
                .child(head(label.to_string(), vec![fbtn]))
                .child(separator_h(look))
                .child(list_of(Kind::Func, cx)),
        );
    }

    // ---- the right side ----
    let sel_kind = d.selected().map(|i| i.kind);
    let has = d.selected().is_some() && usable;
    let editable = d.selected().is_some_and(|i| !i.readonly) && usable;
    let is_macro = sel_kind == Some(Kind::Macro);
    let is_fn = sel_kind == Some(Kind::Func);
    let words = [
        (crate::t!("macro_run"), "macro-run", Act::Run, "md-run", crate::t!("macro_tip_run"), has && is_macro),
        (crate::t!("macro_debug"), "macro-debug", Act::Debug, "md-debug", crate::t!("macro_tip_debug"), has && is_macro),
        (crate::t!("macro_copy"), "copy", Act::Copy, "md-copy", if is_fn { crate::t!("macro_tip_fn_copy") } else { crate::t!("macro_tip_copy") }, has),
        (crate::t!("macro_rename"), "macro-rename", Act::Rename, "md-rename", if is_fn { crate::t!("macro_tip_fn_rename") } else { crate::t!("macro_tip_rename") }, has),
        (crate::t!("macro_delete"), "macro-delete", Act::Delete, "md-delete", if is_fn { crate::t!("macro_tip_fn_delete") } else { crate::t!("macro_tip_delete") }, has),
    ];
    // Captions go away from the first button to the last as the window narrows
    // (Euro-Office: `calcHeaderBreakpoints` / `collapseHeaderItems`)
    // undo and redo, the paddings of the row, then icon + gap + caption for the other five
    let fixed = 28.0 * 2.0 + 24.0 + 8.0 * 6.0;
    let full: f32 = words.iter().map(|w| 20.0 + 8.0 + 4.0 + caption_w(w.0)).sum::<f32>() + fixed;
    let room = right_w / us;
    let mut collapsed = 0;
    while room < full - (0..collapsed).map(|k| caption_w(words[k].0) + 4.0).sum::<f32>() && collapsed < words.len() {
        collapsed += 1;
    }
    let mut bar = div().flex().flex_row().items_center().flex_none().px(px(us * 12.0)).py(px(us * 7.0)).gap(px(us * 8.0));
    bar = bar.child(icon_button(look, us, "md-undo", "undo", None, crate::t!("macro_tip_undo"), editable, cx, Act::Undo, send.clone()));
    bar = bar.child(icon_button(look, us, "md-redo", "redo", None, crate::t!("macro_tip_redo"), editable, cx, Act::Redo, send.clone()));
    for (k, (cap, icon, act, id, tip, on)) in words.into_iter().enumerate() {
        let c = if k < collapsed { None } else { Some(cap) };
        // A button that does not apply to the selected item is not drawn
        // (Euro-Office hides run and debug for a custom function)
        if is_fn && (act == Act::Run || act == Act::Debug) {
            continue;
        }
        bar = bar.child(icon_button(look, us, id, icon, c, tip, on, cx, act, send.clone()));
    }

    let mut locate: Option<Locate> = None;
    let mut right = div().flex().flex_col().flex_1().min_w(px(0.0)).h_full().overflow_hidden().child(bar).child(separator_h(look));
    if let Some(err) = &d.error {
        right = right.child(
            div()
                .p(px(us * 12.0))
                .text_size(px(us * 12.0))
                .text_color(look.danger)
                .child(SharedString::from(crate::tf!("macro_dlg_cant_read", err.clone()).to_string())),
        );
    } else if let Some(it) = d.selected() {
        let err_line = d.out.as_ref().and_then(|o| o.err_line);
        let (area, loc) = code_view(look, &it.edit, us, font.clone(), err_line, it.readonly, cx, send.clone());
        locate = Some(loc);
        let code = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .pl(px(us * 6.0))
            .py(px(us * 4.0))
            .bg(look.bg)
            .child(area);
        right = right.child(code);
        if it.readonly {
            right = right.child(div().px(px(us * 12.0)).py(px(us * 2.0)).text_size(px(us * 11.0)).text_color(look.dim).child(SharedString::from(crate::t!("macro_dlg_installed").to_string())));
        }
        if let Some(o) = &d.out {
            right = right.child(separator_h(look)).child(
                div()
                    .flex_none()
                    .h(px(us * PANE_H))
                    .px(px(us * 12.0))
                    .py(px(us * 4.0))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(div().text_size(px(us * 11.0)).font_weight(gpui::FontWeight::BOLD).text_color(look.dim).child(SharedString::from(crate::t!("macro_dlg_output").to_string())))
                    .child(
                        div()
                            .flex_1()
                            .min_h(px(0.0))
                            .overflow_hidden()
                            .font_family(font.clone())
                            .text_size(px(us * 11.5))
                            .text_color(if o.failed { look.danger } else { look.fg })
                            .children(tail_lines(&o.text, 5).into_iter().map(|l| div().child(SharedString::from(l)))),
                    ),
            );
        }
    }

    // ---- the whole window ----
    let title = div()
        .flex_none()
        .h(px(us * 34.0))
        .flex()
        .items_center()
        .justify_center()
        .bg(look.head)
        .border_b_1()
        .border_color(look.border)
        .text_size(px(us * 12.0))
        .font_weight(gpui::FontWeight::BOLD)
        .text_color(look.fg)
        .relative()
        .id("md-title")
        .child(SharedString::from(crate::t!("macro_title").to_string()))
        .on_mouse_down(gpui::MouseButton::Left, {
            let s = s.clone();
            cx.listener(move |v, e: &gpui::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                s(v, Act::MoveWin(f32::from(e.position.x), f32::from(e.position.y)), cx);
                cx.notify();
            })
        })
        .child(
            div()
                .id("md-close")
                .absolute()
                .right(px(us * 8.0))
                .top(px(us * 7.0))
                .w(px(us * 20.0))
                .h(px(us * 20.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .cursor_pointer()
                .text_size(px(us * 15.0))
                .text_color(look.dim)
                .hover({
                    let hv = look.hover;
                    move |s| s.bg(hv)
                })
                .child("×")
                .on_mouse_down(gpui::MouseButton::Left, {
                    let s = s.clone();
                    cx.listener(move |v, _, _, cx| {
                        cx.stop_propagation();
                        s(v, Act::Cancel, cx);
                        cx.notify();
                    })
                }),
        );
    let footer = div()
        .flex_none()
        .h(px(us * 37.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(us * 8.0))
        .child(dlg_button(look, us, "md-save", crate::t!("macro_save"), true, cx, Act::Save, send.clone()))
        .child(dlg_button(look, us, "md-cancel", crate::t!("macro_dlg_cancel"), false, cx, Act::Cancel, send.clone()));
    // Every edge and every corner takes the pointer to resize (Euro-Office's
    // window is resizable on all sides)
    let edge = |id: &'static str, mask: u8, cursor: gpui::CursorStyle, cx: &mut Context<V>| -> gpui::Stateful<gpui::Div> {
        let s = s.clone();
        div().id(id).absolute().cursor(cursor).on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(move |v, e: &gpui::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                s(v, Act::Edge(mask, f32::from(e.position.x), f32::from(e.position.y)), cx);
                cx.notify();
            }),
        )
    };
    let t = us * 5.0;
    let c = us * 10.0;
    let handles = vec![
        edge("md-e-l", EDGE_L, gpui::CursorStyle::ResizeLeftRight, cx).left(px(0.0)).top(px(c)).bottom(px(c)).w(px(t)),
        edge("md-e-r", EDGE_R, gpui::CursorStyle::ResizeLeftRight, cx).right(px(0.0)).top(px(c)).bottom(px(c)).w(px(t)),
        edge("md-e-t", EDGE_T, gpui::CursorStyle::ResizeUpDown, cx).top(px(0.0)).left(px(c)).right(px(c)).h(px(t)),
        edge("md-e-b", EDGE_B, gpui::CursorStyle::ResizeUpDown, cx).bottom(px(0.0)).left(px(c)).right(px(c)).h(px(t)),
        edge("md-c-tl", EDGE_T | EDGE_L, gpui::CursorStyle::ResizeUpLeftDownRight, cx).top(px(0.0)).left(px(0.0)).w(px(c)).h(px(c)),
        edge("md-c-br", EDGE_B | EDGE_R, gpui::CursorStyle::ResizeUpLeftDownRight, cx).bottom(px(0.0)).right(px(0.0)).w(px(c)).h(px(c)),
        edge("md-c-tr", EDGE_T | EDGE_R, gpui::CursorStyle::ResizeUpRightDownLeft, cx).top(px(0.0)).right(px(0.0)).w(px(c)).h(px(c)),
        edge("md-c-bl", EDGE_B | EDGE_L, gpui::CursorStyle::ResizeUpRightDownLeft, cx).bottom(px(0.0)).left(px(0.0)).w(px(c)).h(px(c)),
    ];

    let win = div()
        .absolute()
        .left(px(x0))
        .top(px(y0))
        .w(px(w))
        .h(px(h))
        .flex()
        .flex_col()
        .bg(look.bg)
        .border_1()
        .border_color(look.border)
        .rounded(px(8.0))
        .shadow_lg()
        .overflow_hidden()
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(title)
        .child(
            div()
                .flex()
                .flex_row()
                .flex_1()
                .min_h(px(0.0))
                .child(left)
                .child(div().w(px(1.0)).h_full().flex_none().bg(look.border))
                .child(right),
        )
        .child(separator_h(look))
        .child(footer)
        .children(handles);

    // The two small windows over the dialog
    let small = |title: &str, body: AnyElement, ok: &str, ok_act: Act, cancel_act: Act, ww: f32, hh: f32, cx: &mut Context<V>| -> AnyElement {
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::rgba(0x00000033))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .w(px(us * ww))
                    .h(px(us * hh))
                    .flex()
                    .flex_col()
                    .bg(look.bg)
                    .border_1()
                    .border_color(look.border)
                    .rounded(px(8.0))
                    .shadow_lg()
                    .child(
                        div()
                            .flex_none()
                            .h(px(us * 34.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(look.head)
                            .border_b_1()
                            .border_color(look.border)
                            .text_size(px(us * 12.0))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(look.fg)
                            .child(SharedString::from(title.to_string())),
                    )
                    .child(div().flex_1().min_h(px(0.0)).p(px(us * 15.0)).child(body))
                    .child(
                        div()
                            .flex_none()
                            .h(px(us * 40.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .gap(px(us * 8.0))
                            .child(dlg_button(look, us, "md-small-ok", ok, true, cx, ok_act, send.clone()))
                            .child(dlg_button(look, us, "md-small-cancel", crate::t!("macro_dlg_cancel"), false, cx, cancel_act, send.clone())),
                    ),
            )
            .into_any_element()
    };
    let mut root = div()
        .absolute()
        .inset_0()
        .bg(gpui::rgba(0x00000033))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        // The sheet or the page behind does not scroll
        .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
        .when(d.grab.is_some(), |r| {
            let (s1, s2) = (s.clone(), s.clone());
            let grab = d.grab;
            let loc = locate.clone();
            let sc = d.selected().map(|i| i.edit.sc.clone());
            r.on_mouse_move(cx.listener(move |v, e: &gpui::MouseMoveEvent, window, cx| {
                let (x, y) = (f32::from(e.position.x), f32::from(e.position.y));
                // The button was let go where this window could not see it
                if e.pressed_button != Some(gpui::MouseButton::Left) {
                    s1(v, Act::DragEnd, cx);
                    cx.notify();
                    return;
                }
                let act = match (grab, &loc, &sc) {
                    (Some(Grab::Select), Some(l), _) => Act::PlaceTo(l(window, x, y)),
                    _ => Act::Drag(x, y),
                };
                s1(v, act, cx);
                cx.notify();
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(move |v, _: &gpui::MouseUpEvent, _, cx| {
                    s2(v, Act::DragEnd, cx);
                    cx.notify();
                }),
            )
        })
        .child(win);
    if let Some(ed) = &d.rename {
        root = root.child(small(
            crate::t!("macro_rename"),
            text_box(look, us, ed, false, 24.0, ""),
            crate::t!("macro_dlg_ok"),
            Act::RenameOk,
            Act::RenameCancel,
            300.0,
            120.0,
            cx,
        ));
    }
    if let Some(m) = &d.msg {
        root = root.child(
            div()
                .absolute()
                .left(px(x0))
                .bottom(px((view.1 - y0 - h).max(0.0) + us * 4.0))
                .w(px(w))
                .px(px(us * 12.0))
                .text_size(px(us * 11.0))
                .text_color(look.danger)
                .child(SharedString::from(m.clone())),
        );
    }
    root.into_any_element()
}

/// The last `n` lines of a text (the pane shows the end of a long output).
fn tail_lines(t: &str, n: usize) -> Vec<String> {
    let v: Vec<&str> = t.lines().collect();
    v[v.len().saturating_sub(n)..].iter().map(|s| s.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first macro and function names of a new dialog, in the language of the run
    fn m1() -> String {
        format!("{} 1", crate::t!("macro_macro"))
    }
    fn stem(n: &str) -> String {
        n.replace(' ', "_")
    }
    fn f1() -> String {
        format!("{}_1", crate::t!("macro_custom_function").replace(' ', "_"))
    }

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("macrodlg-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn names_count_on_from_the_biggest_number() {
        let have = vec!["Macro 1".to_string(), "Macro 4".to_string(), "other".to_string()];
        assert_eq!(next_name(&have, &["Macro", "Macro"], " "), "Macro 5");
        assert_eq!(next_name(&[], &["Macro", "マクロ"], " "), "マクロ 1");
        let have = vec!["Custom_function_2".to_string()];
        assert_eq!(next_name(&have, &["Custom_function", "Custom_function"], "_"), "Custom_function_3");
    }

    /// The tests that set the open folder or trust one take this lock (shared with the
    /// tests of the trusted-folder list in filemenu).
    use crate::TRUST_TEST_LOCK as WORK_DIR_LOCK;

    #[test]
    fn a_stopped_folder_gives_no_new_macro_and_is_not_trusted() {
        let _g = WORK_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let b = tmp("stopped");
        std::fs::write(b.join("pyproject.toml"), "[project]\nname = \"x\"\n").unwrap();
        pyrun::set_work_dir(Some(b.clone()));
        // The dialog is opened with the trusted folder only: none here
        let mut d = MacroDialog::open(true, pyrun::trusted_work_dir());
        assert!(d.items.is_empty());
        match d.add(Kind::Macro) {
            Err(Eff::Status(s)) => assert_eq!(s, crate::t!("macros_folder_stopped")),
            other => panic!("expected the stopped message, got {other:?}"),
        }
        assert!(d.items.is_empty());
        assert!(matches!(pyrun::folder_for_new_macro(), Err(pyrun::NewMacroErr::Stopped(_))));
        assert!(!pyrun::trust::is_trusted(&b), "adding to a stopped folder trusted it");
        assert!(!pyrun::trust::is_trusted(&b));
        pyrun::set_work_dir(None);
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn a_clean_folder_is_trusted_by_the_first_new_macro() {
        // `trust` writes the list; a test binary has a HOME of its own
        // (book::lang::home), so the real list is not touched.
        let _g = WORK_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let b = tmp("clean");
        std::fs::write(b.join("data.csv"), "a,b\n").unwrap();
        pyrun::set_work_dir(Some(b.clone()));
        let mut d = MacroDialog::open(true, pyrun::trusted_work_dir());
        assert!(!pyrun::trust::is_trusted(&b), "opening the dialog trusted the folder");
        d.add(Kind::Macro).unwrap();
        assert_eq!(d.items.len(), 1);
        assert!(pyrun::trust::is_trusted(&b), "the folder is not trusted after the first macro");
        assert_eq!(d.save_all().unwrap(), 1);
        assert!(b.join("pyproject.toml").exists());
        pyrun::set_work_dir(None);
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn add_save_rename_copy_delete_write_the_binder() {
        let b = tmp("flow");
        let mut d = MacroDialog::open(true, Some(b.clone()));
        assert!(d.items.is_empty());
        d.add(Kind::Macro).unwrap();
        d.add(Kind::Func).unwrap();
        assert_eq!(d.items.len(), 2);
        // Nothing is written before Save
        assert!(!b.join("pyproject.toml").exists());
        d.items[0].edit.ed.insert("# edited\n");
        assert_eq!(d.save_all().unwrap(), 2);
        let toml = std::fs::read_to_string(b.join("pyproject.toml")).unwrap();
        assert!(toml.contains("officework.plugins") && toml.contains("officework.funcs"), "{toml}");
        let text = std::fs::read_to_string(b.join(format!("macros/{}.py", stem(&m1())))).unwrap();
        assert!(text.starts_with("# edited"), "{text}");

        // Open again: rename and copy and delete, then Save
        let mut d = MacroDialog::open(true, Some(b.clone()));
        assert_eq!(d.items.len(), 2);
        d.sel = Some(0);
        d.begin_rename();
        d.rename.as_mut().unwrap().insert("Report");
        d.finish_rename();
        assert_eq!(d.items[0].name, "Report");
        d.copy().unwrap();
        assert_eq!(d.items[d.sel.unwrap()].name, "Report_copy");
        d.sel = d.items.iter().position(|i| i.kind == Kind::Func);
        d.delete();
        d.save_all().unwrap();
        let found = entry::discover(Some(&b), &[]);
        let mut names: Vec<String> = found.entries.iter().map(|e| e.name.clone()).collect();
        names.sort();
        assert_eq!(names, vec!["Report".to_string(), "Report_copy".to_string()]);
        assert!(!b.join(format!("macros/{}.py", f1())).exists(), "the file of a deleted function stays");
        assert!(b.join("macros/Report.py").exists());
    }

    #[test]
    fn cancel_leaves_the_binder_alone() {
        let b = tmp("cancel");
        let mut d = MacroDialog::open(false, Some(b.clone()));
        d.add(Kind::Macro).unwrap();
        let fx = d.act(Act::Cancel);
        assert_eq!(fx, vec![Eff::Close]);
        assert!(!b.join("pyproject.toml").exists());
    }

    #[test]
    fn without_a_binder_the_add_button_asks_to_save_the_document() {
        // No folder is open (the open folder is process-wide, so take the lock)
        let _g = WORK_DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        pyrun::set_work_dir(None);
        let mut d = MacroDialog::open(true, None);
        let fx = d.act(Act::Add(Kind::Macro));
        assert!(matches!(&fx[0], Eff::Status(s) if s == crate::t!("macros_save_document_first")), "{fx:?}");
        assert!(d.items.is_empty());
    }

    #[test]
    fn a_broken_pyproject_shows_its_error_and_turns_editing_off() {
        let b = tmp("broken");
        std::fs::write(b.join("pyproject.toml"), "[project\nname = ").unwrap();
        let mut d = MacroDialog::open(true, Some(b));
        assert!(d.error.as_deref().is_some_and(|e| e.contains("not valid TOML")));
        assert!(d.code_mut().is_none(), "the code must not be editable");
        assert!(d.act(Act::Add(Kind::Macro)).is_empty());
        assert!(d.items.is_empty());
    }

    #[test]
    fn run_saves_the_selected_macro_first_and_hands_back_its_entry() {
        let b = tmp("run");
        let mut d = MacroDialog::open(true, Some(b.clone()));
        d.add(Kind::Macro).unwrap();
        d.items[0].edit.ed.insert("# x\n");
        let fx = d.act(Act::Run);
        match &fx[0] {
            Eff::Run { entry, debug } => {
                assert!(!debug);
                assert_eq!(entry.module, format!("macros.{}", stem(&m1())));
                assert_eq!(entry.attr, "main");
            }
            e => panic!("{e:?}"),
        }
        let text = std::fs::read_to_string(b.join(format!("macros/{}.py", stem(&m1())))).unwrap();
        assert!(text.starts_with("# x"), "the file was not saved before the run: {text}");
        // A second press while it runs does nothing
        assert!(d.act(Act::Run).is_empty());
        d.set_result(true, "hi", "", false);
        assert!(d.out.is_none(), "a good Run shows no pane");
        d.running = true;
        d.set_result(true, "hi", "", true);
        assert_eq!(d.out.as_ref().unwrap().text, "hi");
    }

    #[test]
    fn the_error_line_comes_from_the_traceback_of_the_selected_file() {
        let b = tmp("errline");
        let mut d = MacroDialog::open(true, Some(b));
        d.add(Kind::Macro).unwrap();
        d.save_all().unwrap();
        let tb = format!("Traceback (most recent call last):\n  File \"/x/plugin.py\", line 5, in <module>\n  File \"/b/macros/{}.py\", line 7, in main\nZeroDivisionError: x\n", stem(&m1()));
        d.set_result(false, "", &tb, false);
        let o = d.out.as_ref().unwrap();
        assert!(o.failed);
        assert_eq!(o.err_line, Some(6));
    }

    #[test]
    fn the_functions_list_belongs_to_calc() {
        let b = tmp("funcs");
        entry::add_entry(&b, entry::FUNCS, "dbl", None).unwrap();
        entry::add_entry(&b, entry::PLUGINS, "m", None).unwrap();
        let c = MacroDialog::open(true, Some(b.clone()));
        assert_eq!(c.items.len(), 2);
        let w = MacroDialog::open(false, Some(b));
        assert_eq!(w.items.len(), 1, "writer has no functions list");
    }

    /// A dialog the way the drawing leaves it: 1600 x 1000 window, the dialog in the middle.
    fn on_screen() -> MacroDialog {
        let d = MacroDialog::open(true, None);
        d.last.set((1.0, 1600.0, 1000.0));
        d.top_left.set((395.0, 244.0));
        d
    }

    #[test]
    fn the_title_bar_moves_the_window_and_it_stays_inside() {
        let mut d = on_screen();
        d.act(Act::MoveWin(500.0, 250.0));
        d.act(Act::Drag(600.0, 300.0));
        assert_eq!(d.pos, Some((495.0, 294.0)));
        assert_eq!((d.w, d.h), (W0, H0), "a move does not change the size");
        d.act(Act::Drag(-5000.0, -5000.0));
        assert_eq!(d.pos, Some((0.0, 0.0)), "it cannot leave through the left or the top");
        d.act(Act::Drag(9000.0, 9000.0));
        assert_eq!(d.pos, Some((1600.0 - W0, 1000.0 - H0)), "nor through the right or the bottom");
        d.act(Act::DragEnd);
        assert_eq!(d.grab, None);
    }

    #[test]
    fn every_edge_and_corner_resizes_from_its_own_side() {
        // The right and bottom edges keep the top left corner
        let mut d = on_screen();
        d.act(Act::Edge(EDGE_R, 1205.0, 400.0));
        d.act(Act::Drag(1255.0, 999.0));
        assert_eq!((d.w, d.h, d.pos), (W0 + 50.0, H0, Some((395.0, 244.0))), "only the width changes");
        // The left edge keeps the right edge where it is
        let mut d = on_screen();
        d.act(Act::Edge(EDGE_L, 395.0, 400.0));
        d.act(Act::Drag(345.0, 400.0));
        assert_eq!((d.w, d.pos), (W0 + 50.0, Some((345.0, 244.0))));
        // ... down to the least width, and the window stops there
        d.act(Act::Drag(2000.0, 400.0));
        assert_eq!(d.w, MIN_W);
        assert_eq!(d.pos.unwrap().0, 395.0 + (W0 - MIN_W));
        // The top edge keeps the bottom edge
        let mut d = on_screen();
        d.act(Act::Edge(EDGE_T, 800.0, 244.0));
        d.act(Act::Drag(800.0, 200.0));
        assert_eq!((d.h, d.pos), (H0 + 44.0, Some((395.0, 200.0))));
        // A corner moves two sides; the old grip is the bottom right one
        let mut d = on_screen();
        d.act(Act::Edge(EDGE_T | EDGE_L, 395.0, 244.0));
        d.act(Act::Drag(375.0, 214.0));
        assert_eq!((d.w, d.h, d.pos), (W0 + 20.0, H0 + 30.0, Some((375.0, 214.0))));
        let mut d = on_screen();
        d.act(Act::Resize(1205.0, 756.0));
        d.act(Act::Drag(1225.0, 776.0));
        assert_eq!((d.w, d.h, d.pos), (W0 + 20.0, H0 + 20.0, Some((395.0, 244.0))));
    }

    #[test]
    fn a_resize_cannot_push_the_window_out_of_the_application() {
        let mut d = on_screen();
        d.act(Act::Edge(EDGE_L, 395.0, 400.0));
        d.act(Act::Drag(-3000.0, 400.0));
        let (x, _) = d.pos.unwrap();
        assert!(x >= 0.0, "left edge stays on screen: {x}");
        assert!(x + d.w <= 1600.0);
        let mut d = on_screen();
        d.act(Act::Edge(EDGE_R | EDGE_B, 1205.0, 756.0));
        d.act(Act::Drag(9000.0, 9000.0));
        assert!(395.0 + d.w <= 1600.0 && 244.0 + d.h <= 1000.0, "{} {}", d.w, d.h);
    }

    #[test]
    fn the_mouse_acts_reach_the_code_and_a_text_window_takes_them_away() {
        let dir = tmp("mouse");
        std::fs::write(dir.join("pyproject.toml"), "[project]\nname = \"t\"\nversion = \"0.1.0\"\n").unwrap();
        let mut d = MacroDialog::open(false, Some(dir));
        d.act(Act::Add(Kind::Macro));
        d.editor_mut().insert("alpha beta\nsecond");
        d.act(Act::Place { off: 7, extend: false, clicks: 2 });
        assert_eq!(&d.editor_ref().text()[d.editor_ref().selection()], "beta");
        assert_eq!(d.grab, Some(Grab::Select));
        d.act(Act::PlaceTo(14));
        assert_eq!(&d.editor_ref().text()[d.editor_ref().selection()], "beta\nsec");
        d.act(Act::DragEnd);
        // While the rename window is open the code does not take the mouse
        d.act(Act::Rename);
        d.act(Act::Place { off: 0, extend: false, clicks: 1 });
        assert_eq!(d.grab, None);
    }
}
