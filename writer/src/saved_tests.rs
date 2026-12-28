//! What is on the screen is what is saved: every command is done on a document read from a
//! docx (`testdata/rich.docx`, made by `testdata/mk_rich.py`: a heading, formatted runs, a
//! bookmark, a link, a footnote, a comment, tracked changes, a content control, fields, a
//! contents field, an inline and a floating picture, a text box, a table with a merged cell,
//! two sections with a header and a footer). The model after the command is compared with the
//! model read back from the saved file, and the lines that differ are listed. A document that
//! is saved without a command shows the noise of the reader and the writer; only what a command
//! adds to it is a difference. The same is done after a second save and after one Undo.

use crate::*;
use std::collections::BTreeSet;

const RICH: &[u8] = include_bytes!("../testdata/rich.docx");

struct Blank;
impl gpui::Render for Blank {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        gpui::div()
    }
}

fn model_lines(d: &Document) -> Vec<String> {
    format!("{d:#?}").lines().map(|l| l.trim().to_string()).collect()
}

/// What differs between two models: the lines only in `a` (`-`) and only in `b` (`+`), as a
/// multiset difference
pub(crate) fn diff(a: &Document, b: &Document) -> Vec<String> {
    let mut count = std::collections::BTreeMap::<String, i32>::new();
    for l in model_lines(a) {
        *count.entry(l).or_default() += 1;
    }
    for l in model_lines(b) {
        *count.entry(l).or_default() -= 1;
    }
    count
        .into_iter()
        .filter(|(_, n)| *n != 0)
        .map(|(l, n)| if n > 0 { format!("- {l} (x{n})") } else { format!("+ {l} (x{})", -n) })
        .collect()
}

/// What differs between the XML that two models are written as (`<` starts a token). A model
/// that the reader makes from a file has flags the model before the save does not (which
/// property was stated); the written XML has none of that, so only a real change shows
pub(crate) fn xdiff(a: &Document, b: &Document) -> Vec<String> {
    let toks = |d: &Document| -> Vec<String> {
        ooxml::write_document_xml(d).split('<').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect()
    };
    let mut count = std::collections::BTreeMap::<String, i32>::new();
    for l in toks(a) {
        *count.entry(l).or_default() += 1;
    }
    for l in toks(b) {
        *count.entry(l).or_default() -= 1;
    }
    count
        .into_iter()
        .filter(|(_, n)| *n != 0)
        .map(|(l, n)| if n > 0 { format!("- <{l} (x{n})") } else { format!("+ <{l} (x{})", -n) })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Where {
    /// the caret inside the word "bold"
    Caret,
    /// everything
    All,
    /// from "marked" to "commented": a bookmark, a link, a footnote mark and a comment
    Across,
    /// everything in the first cell of the table
    Cell,
    /// the inline picture
    Picture,
}

pub(crate) const WHERES: &[Where] = &[Where::Caret, Where::All, Where::Across, Where::Cell, Where::Picture];

pub(crate) fn place(this: &mut Writer, at: Where) {
    let text = this.doc.body_text();
    let find = |s: &str| text.find(s).unwrap_or_else(|| panic!("{s:?} is not in {text:?}"));
    match at {
        Where::Caret => this.ed.move_to(find("bold") + 2, false),
        Where::All => this.ed.select_all(),
        Where::Across => {
            this.ed.move_to(find("marked"), false);
            this.ed.move_to(find("commented") + "commented".len(), true);
        }
        Where::Cell => {
            this.switch_target(Target::Cell { table: 0, row: 0, col: 0 });
            this.ed.select_all();
        }
        Where::Picture => this.draw_sel = Some((paper::BoxKind::Inline, 0)),
    }
}

pub(crate) struct Case {
    pub(crate) dir: std::path::PathBuf,
    pub(crate) path: std::path::PathBuf,
}

/// A writer on a fresh copy of the rich document
pub(crate) fn open_rich(cx: &mut gpui::TestAppContext, tag: &str) -> (Case, gpui::Entity<Writer>) {
    cx.update(|app| open_rich_in(app, tag))
}

fn open_rich_in(cx: &mut gpui::App, tag: &str) -> (Case, gpui::Entity<Writer>) {
    let dir = std::env::temp_dir().join(format!("ow-saved-{}-{}", std::process::id(), tag));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("rich.docx");
    std::fs::write(&path, RICH).unwrap();
    let w = cx.new(|cx| Writer::new(Some(path.clone()), cx));
    (Case { dir, path }, w)
}

fn model(this: &mut Writer) -> Document {
    this.flush_target();
    this.real_doc().clone()
}

/// Saves as the program does and reads the file back with our reader
fn saved_back(this: &mut Writer, c: &Case) -> Result<Document, String> {
    this.save_to_now(c.path.clone());
    let bytes = std::fs::read(&c.path).map_err(|e| e.to_string())?;
    ooxml::read(std::io::Cursor::new(bytes)).map(|(d, _)| d).map_err(|e| e.to_string())
}

/// Lines of `d` that are not noise
fn minus(d: Vec<String>, noise: &BTreeSet<String>) -> Vec<String> {
    d.into_iter().filter(|l| !noise.contains(l)).collect()
}

fn leak(s: &str) -> &'static str {
    Box::leak(s.to_string().into_boxed_str())
}

const EXTERNAL: &[&str] = &[
    "open", "save", "pdf", "plug-macros", "insimage", "text-from-file", "inschart", "macros-record",
];

/// Every ribbon id that acts, and every entry of the list it opens
fn commands() -> Vec<(String, Option<(&'static str, String)>)> {
    let mut v = Vec::new();
    for tab in ui::ribbon::WRITER {
        for cmd in tab.cmds {
            if cmd.ready && !EXTERNAL.contains(&cmd.id) {
                v.push((cmd.id.to_string(), None));
            }
        }
    }
    v
}

fn skip_list_item(kind: &str, key: &str) -> bool {
    matches!(kind, "insimage" | "f-export" | "user-font") || key == "file"
}

/// Does the command (or the list entry) on a fresh rich document. Returns what the screen has
/// after it, the file read back, the model after one Undo, and the file after Undo and a save
struct Outcome {
    before: Document,
    after: Document,
    back: Result<Document, String>,
    back2: Result<Document, String>,
    undone: Document,
    back_undone: Result<Document, String>,
    steps: usize,
    undo_steps: usize,
}

fn run_case(
    cx: &mut gpui::TestAppContext,
    win: &gpui::WindowHandle<Blank>,
    tag: &str,
    at: Where,
    id: &str,
    pick: Option<(&'static str, String)>,
) -> Option<Outcome> {
    let (c, w) = open_rich(cx, tag);
    let out = win
        .update(cx, |_, window, app| {
            w.update(app, |this, cx| {
                this.native = false;
                this.relayout();
                place(this, at);
                let before = model(this);
                let steps0 = this.undo_stack.len();
                this.new_action();
                if !id.is_empty() {
                    this.run_from_ribbon(leak(id), cx);
                }
                if let Some((k, key)) = &pick {
                    if this.open_list != Some(*k) {
                        return None;
                    }
                    this.choose_list(k, key, cx);
                }
                let after = model(this);
                let steps = this.undo_stack.len() - steps0;
                let back = saved_back(this, &c);
                let back2 = saved_back(this, &c);
                this.new_action();
                while this.in_panel() || this.dialog_open() {
                    this.cancel_now(cx);
                    if this.undo_stack.len() > 1000 { break; }
                }
                let depth = this.undo_stack.len();
                this.undo(&ui::Undo, window, cx);
                let undo_steps = depth - this.undo_stack.len();
                let undone = model(this);
                let back_undone = saved_back(this, &c);
                Some(Outcome { before, after, back, back2, undone, back_undone, steps, undo_steps })
            })
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&c.dir);
    out
}

#[gpui::test]
fn what_is_on_the_screen_is_what_is_saved(cx: &mut gpui::TestAppContext) {
    let win = cx.add_window(|_, _| Blank);
    // The noise: what the reader and the writer change with nothing done to the document
    let noise: BTreeSet<String> = {
        let o = run_case(cx, &win, "noise", Where::Caret, "", None).expect("baseline");
        let mut n = BTreeSet::new();
        if let (Ok(b1), Ok(b2), Ok(b3)) = (&o.back, &o.back2, &o.back_undone) {
            n.extend(xdiff(&o.after, b1));
            n.extend(xdiff(b1, b2));
            n.extend(xdiff(&o.undone, b3));
        }
        n
    };
    eprintln!("NOISE {} lines", noise.len());
    for l in noise.iter().take(40) {
        eprintln!("NOISE {l}");
    }
    let mut report: Vec<String> = Vec::new();
    let mut n = 0;
    for (id, _) in commands() {
        for &at in WHERES {
            n += 1;
            let tag = format!("c{n}");
            let Some(o) = run_case(cx, &win, &tag, at, &id, None) else { continue };
            report_case(&mut report, &format!("{id} @{at:?}"), &o, &noise);
            // The entries of the list the button opens
            if at == Where::Caret {
                let items = win
                    .update(cx, |_, _, app| {
                        let (c, w) = open_rich_in(app, "list");
                        let r = w.update(app, |this, cx| {
                            this.native = false;
                            this.relayout();
                            place(this, at);
                            this.run_from_ribbon(leak(&id), cx);
                            this.open_list.map(|k| (k, this.list_items(k)))
                        });
                        let _ = std::fs::remove_dir_all(&c.dir);
                        r
                    })
                    .unwrap();
                if let Some((kind, items)) = items {
                    for (key, label) in items {
                        if skip_list_item(kind, &key) {
                            continue;
                        }
                        n += 1;
                        let tag = format!("c{n}");
                        let Some(o) = run_case(cx, &win, &tag, at, &id, Some((kind, key.clone()))) else { continue };
                        report_case(&mut report, &format!("{id}/{kind}/{key} 「{label}」 @{at:?}"), &o, &noise);
                    }
                }
            }
        }
    }
    let path = std::env::var("SAVED_OUT").unwrap_or_default();
    let text = report.join("\n");
    if path.is_empty() {
        eprintln!("{text}");
    } else {
        std::fs::write(path, &text).unwrap();
    }
    eprintln!("CASES {n}, PROBLEMS {}", report.len());
    let loss: Vec<&String> = report.iter().filter(|l| l.starts_with("## LOSS")).collect();
    assert!(loss.is_empty(), "content is lost by a save:\n{}", loss.iter().take(30).map(|s| s.as_str()).collect::<Vec<_>>().join("\n"));
}

/// The kinds of content that the saved file has fewer of than the screen
fn lost(a: &Document, b: &Document) -> Vec<String> {
    let (ia, ib) = (inventory_of(a), inventory_of(b));
    ia.iter().filter(|(k, v)| ib[*k] < **v).map(|(k, v)| format!("{k} {v} -> {}", ib[k])).collect()
}

fn report_case(report: &mut Vec<String>, name: &str, o: &Outcome, noise: &BTreeSet<String>) {
    for (what, a, b) in [("saved", &o.after, &o.back), ("saved after Undo", &o.undone, &o.back_undone)] {
        if let Ok(b) = b {
            let l = lost(a, b);
            if !l.is_empty() {
                report.push(format!("## LOSS {name}: the {what} file has less than the screen: {}", l.join(", ")));
            }
        } else if let Err(e) = b {
            report.push(format!("## LOSS {name}: the {what} file cannot be read back: {e}"));
        }
    }
    let mut say = |what: &str, d: Vec<String>| {
        if !d.is_empty() {
            report.push(format!("## {name}: {what}"));
            for l in d.iter().take(12) {
                report.push(format!("   {l}"));
            }
        }
    };
    match &o.back {
        Ok(b) => say("saved differs from screen", minus(xdiff(&o.after, b), noise)),
        Err(e) => say("save failed", vec![e.clone()]),
    }
    if let (Ok(b1), Ok(b2)) = (&o.back, &o.back2) {
        say("second save differs from first", minus(xdiff(b1, b2), noise));
    }
    // One Undo takes back exactly the command
    if o.steps > 0 || o.before != o.after {
        say("one Undo does not restore the model", minus(diff(&o.before, &o.undone), noise));
    }
    if o.undo_steps > 1 {
        say("one Undo took back more than one step", vec![format!("{} steps", o.undo_steps)]);
    }
    match &o.back_undone {
        Ok(b) => say("after Undo, saved differs from screen", minus(xdiff(&o.undone, b), noise)),
        Err(e) => say("after Undo, save failed", vec![e.clone()]),
    }
    let _ = o.steps;
}

// ---- keys on selections --------------------------------------------------------------------

/// What the document holds, counted in the XML that a save writes
fn inventory(this: &Writer) -> std::collections::BTreeMap<&'static str, usize> {
    inventory_of(&this.doc_for_save(None))
}

fn inventory_of(d: &Document) -> std::collections::BTreeMap<&'static str, usize> {
    let x = ooxml::write_document_xml(d);
    let mut m = std::collections::BTreeMap::new();
    for (name, pat) in [
        ("footnote", "<w:footnoteReference"),
        ("comment", "<w:commentRangeStart"),
        ("bookmark", "<w:bookmarkStart"),
        ("link", "<w:hyperlink"),
        ("picture", "<pic:pic"),
        ("textbox", "<w:txbxContent"),
        ("table", "<w:tbl>"),
        ("row", "<w:tr>"),
        ("control", "<w:sdt>"),
        ("field", "w:fldCharType=\"begin\""),
        ("section", "<w:sectPr"),
        ("insert", "<w:ins "),
        ("delete", "<w:del "),
        ("paragraph", "<w:p>"),
    ] {
        m.insert(name, x.matches(pat).count() + if name == "paragraph" { x.matches("<w:p ").count() } else { 0 });
    }
    m
}

#[derive(Clone, Copy, Debug)]
enum Key {
    Backspace,
    Delete,
    Cut,
    Type,
    Enter,
}

const KEYS: &[Key] = &[Key::Backspace, Key::Delete, Key::Cut, Key::Type, Key::Enter];

/// Selections: a name and the two ends. An end is `T:needle` (the start of the needle in the
/// body), `E:needle` (its end), `C:row,col,byte` (a place in a cell of the table), or
/// `W:` / `A:` (the whole document by Select All, or the caret in a word)
const SELECTIONS: &[(&str, &str, &str)] = &[
    ("within a word", "T:bold", "E:bold"),
    ("across two paragraphs", "T:tail text", "E:Bookmark"),
    ("over a bookmark, link, note mark and comment", "T:marked", "E:commented"),
    ("over a tracked change", "T:Tracked", "E:after."),
    ("over a content control", "T:Control:", "E:after control"),
    ("over fields", "T:Page ", "E:marked words"),
    ("over the contents field", "T:Contents", "E:Title heading\t1"),
    ("over the inline picture", "T:Inline picture", "E:text after picture"),
    ("over the floating picture and the box", "T:Floating", "E:running on"),
    ("from text into the table", "T:running on", "C:1,1,4"),
    ("from the table out to text", "C:2,2,0", "E:After table"),
    ("over the whole table", "C:0,0,0", "C:2,2,2"),
    ("over a row of the table", "C:1,0,0", "C:1,1,9"),
    ("over a column of the table", "C:0,1,0", "C:2,1,2"),
    ("a whole cell", "C:1,1,0", "C:1,1,9"),
    ("over a section break", "T:Last of section", "E:Section two first"),
    ("the whole document", "W:", "W:"),
];

fn ten(this: &Writer, spec: &str) -> TextPoint {
    let text = this.doc.body_text();
    let (k, v) = spec.split_once(':').unwrap();
    match k {
        "T" => TextPoint { cell: None, byte: text.find(v).unwrap_or_else(|| panic!("{v:?} in {text:?}")) },
        "E" => TextPoint { cell: None, byte: text.find(v).unwrap_or_else(|| panic!("{v:?} in {text:?}")) + v.len() },
        "C" => {
            let n: Vec<usize> = v.split(',').map(|x| x.parse().unwrap()).collect();
            TextPoint { cell: Some((0, n[0], n[1])), byte: n[2] }
        }
        _ => panic!("{spec}"),
    }
}

/// Selects as the mouse does: inside one text by the editor, across texts as a `extent`
fn select(this: &mut Writer, from: &str, to: &str) {
    if from == "W:" {
        this.ed.select_all();
        return;
    }
    let (a, b) = (ten(this, from), ten(this, to));
    if a.cell.is_none() && b.cell.is_none() {
        this.ed.move_to(a.byte, false);
        this.ed.move_to(b.byte, true);
    } else if a.cell == b.cell {
        this.switch_target(Target::Cell { table: 0, row: a.cell.unwrap().1, col: a.cell.unwrap().2 });
        this.ed.move_to(a.byte, false);
        this.ed.move_to(b.byte, true);
    } else {
        this.extent = Some((a, b));
    }
}

#[gpui::test]
fn keys_on_selections_lose_only_what_is_selected(cx: &mut gpui::TestAppContext) {
    let win = cx.add_window(|_, _| Blank);
    let mut report = Vec::new();
    let mut n = 0;
    for (name, from, to) in SELECTIONS {
        for key in KEYS {
            n += 1;
            let (c, w) = open_rich(cx, &format!("k{n}"));
            let line = win
                .update(cx, |_, window, app| {
                    w.update(app, |this, cx| {
                        this.native = false;
                        this.relayout();
                        select(this, from, to);
                        let sel_len = if this.extent.is_some() { 999 } else { this.ed.selection().len() };
                        let before_model = model(this);
                        let before = inventory(this);
                        this.new_action();
                        match key {
                            Key::Backspace => this.backspace(&ui::Backspace, window, cx),
                            Key::Delete => this.delete(&ui::Delete, window, cx),
                            Key::Cut => this.cut(&ui::Cut, window, cx),
                            Key::Type => {
                                this.key_checkpoint(true);
                                this.ed.insert("Z");
                                this.on_edited();
                            }
                            Key::Enter => this.enter(&ui::Enter, window, cx),
                        }
                        let after = inventory(this);
                        let gone: Vec<String> = before
                            .iter()
                            .filter(|(k, v)| after[*k] < **v)
                            .map(|(k, v)| format!("{k} {v}->{}", after[k]))
                            .collect();
                        let more: Vec<String> = before
                            .iter()
                            .filter(|(k, v)| after[*k] > **v)
                            .map(|(k, v)| format!("{k} {v}->{}", after[k]))
                            .collect();
                        let depth = this.undo_stack.len();
                        this.new_action();
                        this.undo(&ui::Undo, window, cx);
                        let undone = model(this);
                        let exact = diff(&before_model, &undone);
                        format!(
                            "| {name} (sel {sel_len}) | {key:?} | gone: {} | added: {} | undo steps {} | undo exact: {} |",
                            gone.join(", "),
                            more.join(", "),
                            depth - this.undo_stack.len(),
                            if exact.is_empty() { "yes".to_string() } else { format!("NO ({} lines: {})", exact.len(), exact.iter().take(3).cloned().collect::<Vec<_>>().join(" / ")) }
                        )
                    })
                })
                .unwrap();
            report.push(line);
            let _ = std::fs::remove_dir_all(&c.dir);
        }
    }
    let text = report.join("\n");
    match std::env::var("KEYS_OUT") {
        Ok(p) if !p.is_empty() => std::fs::write(p, &text).unwrap(),
        _ => eprintln!("{text}"),
    }
}

/// A content control around a selection that holds a link: the `w:hyperlink` closes before the
/// control does (it was misnested, the file was not well-formed XML and nothing after the link
/// could be read back; ECMA-376 17.5.2.31 `w:sdt`, 17.16.22 `w:hyperlink`)
#[gpui::test]
fn a_control_over_a_link_is_saved_well_formed(cx: &mut gpui::TestAppContext) {
    let win = cx.add_window(|_, _| Blank);
    let (c, w) = open_rich(cx, "link-control");
    win.update(cx, |_, _, app| {
        w.update(app, |this, cx| {
            this.native = false;
            this.relayout();
            place(this, Where::Across);
            this.run_cmd("form-text", cx);
            let before = ooxml::write_document_xml(&this.doc_for_save(None));
            let back = saved_back(this, &c).unwrap();
            let after = ooxml::write_document_xml(&back);
            for (what, pat) in [("pictures", "<pic:pic"), ("drawings", "<w:drawing"), ("text boxes", "txbxContent"), ("links", "<w:hyperlink")] {
                assert_eq!(before.matches(pat).count(), after.matches(pat).count(), "{what} differ after the save");
            }
            assert!(back.body_text().contains("Section two second"), "the end of the document was lost");
        })
    })
    .unwrap();
    let _ = std::fs::remove_dir_all(&c.dir);
}

#[gpui::test]
fn dbg_offsets(cx: &mut gpui::TestAppContext) {
    let win = cx.add_window(|_, _| Blank);
    let (c, w) = open_rich(cx, "dbgoff");
    win.update(cx, |_, window, app| {
        w.update(app, |this, cx| {
            this.native = false;
            this.relayout();
            let show = |this: &Writer, tag: &str| {
                for p in this.doc.paragraphs() {
                    let t: String = p.runs.iter().map(|r| r.text.as_str()).collect();
                    if t.starts_with("ZZ") || t.starts_with("Inline") || t.starts_with("Floating") || t.contains("Inline picture") {
                        eprintln!("DBG {tag}: {:?} images {:?} new {:?} anchors {} offs {:?} comments {}", t, p.images.iter().map(|i| i.off).collect::<Vec<_>>(), p.images_new.len(), p.anchors.len(), p.anchor_offs.values().collect::<Vec<_>>(), p.comments.len());
                    }
                }
            };
            show(this, "start");
            let t = this.doc.body_text();
            let a = t.find("Inline picture").unwrap();
            this.ed.move_to(a, false);
            this.key_checkpoint(true);
            this.ed.insert("ZZ");
            this.on_edited();
            show(this, "typed");
            let _ = (window, cx);
        })
    }).unwrap();
    let _ = std::fs::remove_dir_all(&c.dir);
}

// ---- typing into panels ---------------------------------------------------------------------

/// With a selection of every kind and a panel or a window open, letters, Tab, Shift+Tab and Esc
/// reach neither the document nor the selection of the page (Enter commits what a window asks
/// for and is checked by the dialog sweep of `sweep_tests`)
#[gpui::test]
fn typing_into_a_panel_leaves_the_document_and_its_selection(cx: &mut gpui::TestAppContext) {
    use crate::sweep_tests::{close_with_esc, opened_something};
    let win = cx.add_window(|_, _| Blank);
    let mut bad: Vec<String> = Vec::new();
    let mut n = 0;
    let ids: Vec<&str> = ui::ribbon::WRITER
        .iter()
        .flat_map(|t| t.cmds.iter())
        .filter(|c| c.ready && !EXTERNAL.contains(&c.id))
        .map(|c| c.id)
        .collect();
    for id in ids {
        for &at in WHERES {
            n += 1;
            let (c, w) = open_rich(cx, &format!("p{n}"));
            let r: Option<String> = win
                .update(cx, |_, window, app| {
                    w.update(app, |this, cx| {
                        this.native = false;
                        this.relayout();
                        place(this, at);
                        this.new_action();
                        this.run_from_ribbon(leak(id), cx);
                        if !opened_something(this) || this.macro_dlg.is_some() {
                            return None;
                        }
                        // Modes whose typing goes to the text on purpose
                        if this.hf_edit.is_some() || this.wm_edit || this.cmt_edit || this.tool.is_some()
                            || this.painter.is_some() || this.shape_draw.is_some() || this.pen.is_some()
                        {
                            return None;
                        }
                        this.flush_target();
                        let before = (this.doc.clone(), this.ed.text().to_string(), this.ed.selection(), this.target, this.draw_sel, this.undo_stack.len());
                        for key in ["letters", "tab", "shift-tab", "esc"] {
                            if !opened_something(this) {
                                break;
                            }
                            match key {
                                "letters" => this.replace_text_in_range(None, "xq", window, cx),
                                "tab" => this.a_tab(&ui::Tab, window, cx),
                                "shift-tab" => this.a_shift_tab(&ui::ShiftTab, window, cx),
                                _ => {
                                    let _ = close_with_esc(this, cx);
                                }
                            }
                            this.flush_target();
                            let editing_elsewhere = this.in_panel() || this.macro_dlg.is_some();
                            let now = (this.doc.clone(), this.ed.text().to_string(), this.ed.selection(), this.target, this.draw_sel, this.undo_stack.len());
                            if now.0 != before.0 || (!editing_elsewhere && now.1 != before.1) {
                                return Some(format!("{id} @{at:?}: {key} changed the document"));
                            }
                            if !editing_elsewhere && key != "tab" && key != "shift-tab" && (now.2 != before.2 || now.3 != before.3 || now.4 != before.4) {
                                return Some(format!("{id} @{at:?}: {key} moved the selection {:?}/{:?} -> {:?}/{:?}", before.2, before.4, now.2, now.4));
                            }
                            if now.5 != before.5 {
                                return Some(format!("{id} @{at:?}: {key} made a step of Undo"));
                            }
                        }
                        None
                    })
                })
                .unwrap();
            if let Some(r) = r {
                bad.push(r);
            }
            let _ = std::fs::remove_dir_all(&c.dir);
        }
    }
    eprintln!("PANELS {n} cases, {} problems", bad.len());
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Replace All with the caret in a table cell used to write the text of the cell over the whole
/// body (493 bytes became 9) and took no step of Undo. It now searches the body and every cell,
/// counts all of them, keeps the look of the replaced text, and is one step of Undo
#[gpui::test]
fn replace_all_searches_the_body_and_the_cells_and_is_one_undo(cx: &mut gpui::TestAppContext) {
    let win = cx.add_window(|_, _| Blank);
    for in_cell in [false, true] {
        let (c, w) = open_rich(cx, &format!("rep{in_cell}"));
        win.update(cx, |_, window, app| {
            w.update(app, |this, cx| {
                this.native = false;
                this.relayout();
                if in_cell {
                    this.switch_target(Target::Cell { table: 0, row: 1, col: 1 });
                }
                let body0 = this.doc.body_text();
                let before = model(this);
                // "b" is in the body ("bold", "Bookmark"...) and in the cells ("b1", "b2", "b3")
                this.find_ed = Editor::new("b");
                this.repl_ed = Editor::new("QQ");
                this.find_case = true;
                let expect_body = body0.matches('b').count();
                // and in the headers and footers, which are searched too
                let elsewhere = this.find_hits().iter().filter(|h| !matches!(h.place, crate::findall::Place::Body | crate::findall::Place::Cell(..))).count();
                let steps = this.undo_stack.len();
                this.new_action();
                this.replace_all();
                assert_eq!(this.undo_stack.len() - steps, 1, "one step of Undo");
                this.flush_target();
                let body = this.doc.body_text();
                assert!(!body.contains('b') && body.matches("QQ").count() >= expect_body, "in_cell {in_cell}: {body:?}");
                assert!(body.len() > body0.len() / 2, "in_cell {in_cell}: the body was cut to {} bytes", body.len());
                let cells: Vec<String> = this.doc.tables().flat_map(|t| t.rows.iter().flatten().map(cell_text)).collect();
                assert!(cells.iter().any(|t| t == "QQ1") && cells.iter().any(|t| t == "QQ3"), "in_cell {in_cell}: {cells:?}");
                // The look of the replaced text stays: "bold" was bold
                let x = ooxml::write_document_xml(&this.doc_for_save(None));
                assert!(x.contains("<w:b/>"), "the bold run is gone");
                assert_eq!(this.status.to_string().contains(&(expect_body + 3 + elsewhere).to_string()), true, "the count: {}", this.status);
                this.new_action();
                this.undo(&ui::Undo, window, cx);
                let undone = model(this);
                assert!(diff(&before, &undone).is_empty(), "in_cell {in_cell}: one Undo does not bring back the document: {:?}", diff(&before, &undone).iter().take(5).collect::<Vec<_>>());
            })
        })
        .unwrap();
        let _ = std::fs::remove_dir_all(&c.dir);
    }
}

/// Delete on a selection that holds the whole text of a paragraph takes the floating drawings
/// anchored to it, as Euro-Office does; one Undo brings them back
#[gpui::test]
fn deleting_a_whole_paragraph_takes_its_floating_drawings(cx: &mut gpui::TestAppContext) {
    let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/rich.docx")).unwrap();
    let doc = ooxml::read(std::io::Cursor::new(bytes)).unwrap().0;
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _cx| {
        this.set_doc(doc);
        this.native = false;
        let floating = |this: &Writer| this.doc.paragraphs().find(|p| p.runs.iter().any(|r| r.text.starts_with("Floating"))).map(|p| p.anchors.len());
        assert_eq!(floating(this), Some(2));
        let start = this.doc.body_text().find("Floating").unwrap();
        let end = start + this.doc.body_text()[start..].find('\n').unwrap();
        this.ed.move_to(start, false);
        this.ed.move_to(end, true);
        this.acted = false;
        assert!(this.drop_drawings_of_selection());
        this.checkpoint(true);
        this.editor().delete();
        this.on_edited();
        assert!(this.doc.paragraphs().all(|p| p.anchors.len() <= p.images.len()), "a drawing was left");
        assert!(!this.doc.body_text().contains("Floating"));
        this.undo_step();
        assert_eq!(floating(this), Some(2), "one Undo brings the drawings back");
    });
}

/// The superscript of a footnote mark stated on its run stays after its paragraph is edited
#[test]
fn the_raise_of_a_footnote_mark_is_saved() {
    let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/rich.docx")).unwrap();
    let mut doc = ooxml::read(std::io::Cursor::new(bytes)).unwrap().0;
    let end = doc.body_text().find(" end.").unwrap() + " end.".len();
    let mut text = doc.body_text();
    text.insert(end, 'Q');
    doc.set_body_text(&text);
    let mut out = std::io::Cursor::new(Vec::new());
    ooxml::write(&doc, &mut out).unwrap();
    out.set_position(0);
    let back = ooxml::read(out).unwrap().0;
    let mark = back.paragraphs().flat_map(|p| p.runs.iter()).find(|r| r.fmt.footnote.is_some()).unwrap();
    assert!(mark.fmt.superscript);
}
