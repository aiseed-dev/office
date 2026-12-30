//! What each command of the socket does (`rpc::handle` reads the request and finds the command).
//! A function has the name of its command.

use crate::*;

pub(super) fn ok(body: &str) -> String {
    if body.is_empty() {
        "{\"ok\":true}".into()
    } else {
        format!("{{\"ok\":true,{body}}}")
    }
}

/// A text as a JSON string
pub(super) fn q(s: &str) -> String {
    format!("\"{}\"", ops::jesc(s))
}

/// `from` and `to` (both included). Without `to`, only the block `from`
fn range_of(o: &ops::Jobj, n: usize) -> Result<(usize, usize), String> {
    let Some(from) = o.num("from") else { return Err("from がありません".into()) };
    if from < 0.0 {
        return Err("from は 0 以上です".into());
    }
    let from = from as usize;
    let to = o.num("to").map(|t| t as usize).unwrap_or(from);
    if n == 0 {
        return Err("文書にブロックがありません".into());
    }
    Ok((from, to))
}

/// The stamps the blocks had when they were read: `stamps` is "a1b2c3d4,…" (the JSON stays flat)
fn stamps_of(o: &ops::Jobj) -> Option<Vec<String>> {
    o.str("stamps").filter(|s| !s.trim().is_empty()).map(|s| s.split(',').map(|x| x.trim().to_string()).collect())
}

/// One edit as one step: the checkpoint is taken first, and thrown away when the edit is refused
/// (left there, the next Ctrl+Z would take it back and nothing would change on the screen)
fn one_step(w: &mut Writer, f: impl FnOnce(&mut Writer) -> Result<String, String>) -> String {
    let (depth, was) = (w.undo_stack.len(), w.acted);
    w.checkpoint(false);
    let held = w.hold_caret();
    match f(w) {
        Ok(body) => {
            w.after_block_edit(held);
            ok(&body)
        }
        Err(e) => {
            drop_checkpoint(w, depth, was);
            ops::err(&e)
        }
    }
}

/// Fills the fields named `name`: the content controls of a docx, else the fill-in fields of an
/// ODF document. The number filled
fn fill_named(doc: &mut Document, name: &str, value: &str) -> usize {
    match doc.set_sdt_text(name, value) {
        0 => doc.odf_fill(name, value),
        n => n,
    }
}

/// Takes back the checkpoint a refused edit took (only that one: inside a macro's
/// group the checkpoint of the earlier edits stays)
fn drop_checkpoint(w: &mut Writer, depth: usize, was_acted: bool) {
    if w.undo_stack.len() > depth {
        w.undo_stack.pop();
    }
    w.acted = was_acted;
}

/// `anchor`, `inline`, or `child:N` (the N-th shape of the group the number names)
fn kind_name(k: paper::BoxKind) -> String {
    match k {
        paper::BoxKind::Anchor => "anchor".into(),
        paper::BoxKind::Inline => "inline".into(),
        paper::BoxKind::Child(n) => format!("child:{n}"),
        paper::BoxKind::HeadFoot(footer, _) => (if footer { "footer" } else { "header" }).into(),
    }
}

/// One change of a drawing, as one step that Ctrl+Z takes back
fn drawing_step(w: &mut Writer, f: impl FnOnce(&mut Writer) -> bool, index: f64) -> String {
    let (depth, was) = (w.undo_stack.len(), w.acted);
    w.checkpoint(false);
    if f(w) {
        w.dirty = true;
        w.lay();
        ok("")
    } else {
        drop_checkpoint(w, depth, was);
        ops::err(&format!("{index} 番の図形がありません"))
    }
}

/// Chooses an item of a list the ribbon opened, the way a click on it would, for checking:
/// {"cmd":"choose","list":"review-accept","key":"all"}
pub(super) fn choose(w: &mut Writer, o: &ops::Jobj) -> String {
    let (Some(list), Some(key)) = (o.str("list"), o.str("key")) else {
        return ops::err("list と key がありません");
    };
    w.choose_list_for_check(&list, &key);
    ok("")
}

/// Presses a button of the ribbon by its id. It runs after the answer, where the context of the
/// screen is at hand ([`Writer::run_pressed`])
pub(super) fn press(w: &mut Writer, o: &ops::Jobj) -> String {
    match o.str("id") {
        Some(id) => {
            // Only the buttons that can be pressed on the document screen (a gray one is
            // refused, as on the screen). The four of the title bar are not in the ribbon
            // F9 and the context menu have no ribbon button: "update-field"
            // is pressed here the way the key would
            let present = face::tabs::TITLEBAR.contains(&id.as_str())
                || id == "update-field"
                || id == ui::notice::TRUST_ID
                || id == "notice-ok"
                || id == ui::notice::CLOSE_ID
                || id.starts_with("md:")
                // A button of the Markdown panel
                || id.starts_with("mdp-")
                // A button of the table panel, while the caret is in a table
                || (Writer::TABLE_BUTTONS.contains(&id.as_str()) && matches!(w.target, Target::Cell { .. }))
                // A macro button of the Plugins tab
                || id.starts_with(face::ribbon::USER_PREFIX)
                // Every button, also the ones the ribbon settings file
                // hides: hiding takes a button off the ribbon, not away
                || face::ribbon::base().iter()
                    .flat_map(|t| t.cmds.iter())
                    .any(|c| c.id == id && c.ready && c.apps.doc);
            // The answers of the warning window, only while it asks a question
            // (a macro socket has no `press`: it is not in `ops::MACRO_VERBS`)
            if (id == "msg-yes" || id == "msg-no") && w.msg_yes.is_none() {
                return ops::err("no question is open");
            }
            if id == "msg-ok" && w.msg_box.is_none() {
                return ops::err("no window is open");
            }
            if !present && id != "escape" && id != "msg-yes" && id != "msg-no" && id != "msg-ok" {
                return ops::err(&format!("no such ready button on the document: {id}"));
            }
            w.press = Some(id);
            ok("")
        }
        None => ops::err("id がありません"),
    }
}

/// What is open right now, for checking: the text of the status bar, and the dialogs and panels
/// that are open
pub(super) fn ui_state(w: &mut Writer) -> String {
    // The names of what is open: a check sees by them that a press did something
    let open: Vec<&str> = [
        ("menu", w.menu_at.is_some()),
        ("find", w.find_open),
        ("hf_edit", w.hf_open().is_some()),
        ("note", w.note_here().is_some()),
        ("nav", w.nav_open),
        ("file_field", w.file_field.is_some()),
        ("pw", w.pw_open),
        ("tool", w.tool.is_some()),
        ("shape_sel", w.shape_sel.is_some()),
        ("list", w.open_list.is_some()),
        ("macros", w.macro_dlg.is_some()),
        ("msg_box", w.msg_box.is_some()),
    ]
    .iter()
    .filter(|(_, on)| *on)
    .map(|(k, _)| *k)
    .collect();
    let open: Vec<String> = open.iter().map(|k| q(k)).collect();
    ok(&format!(
        "\"status\":{},\"tab\":{},\"open\":[{}],\"list\":{},\"hf_caret\":{},\"hf_band\":[{:.2},{:.2}],\"macro\":{},\"msg\":{},\"damaged\":[{}]",
        q(w.status.as_ref()),
        w.ribbon_tab(),
        open.join(","),
        w.open_list.map(q).unwrap_or_else(|| "null".into()),
        w.hf_caret().map_or("null".to_string(), |(x, y, pt)| format!("[{x:.2},{y:.2},{pt:.1}]")),
        w.hf_band(w.hf_page.min(w.page_offsets.len().max(1) - 1)).0,
        w.hf_band(w.hf_page.min(w.page_offsets.len().max(1) - 1)).1,
        w.macro_dlg.as_ref().map(|d| d.state_json()).unwrap_or_else(|| "null".into()),
        // The warning window: its text, and whether it asks a question (Yes / No)
        match &w.msg_box {
            Some(t) => format!("{{\"text\":{},\"yes_no\":{}}}", q(t), w.msg_yes.is_some()),
            None => "null".into(),
        },
        w.damaged_parts().iter().map(|x| q(x)).collect::<Vec<_>>().join(",")
    ))
}

/// What is open and whether it has changes that are not saved
pub(super) fn status(w: &mut Writer) -> String {
    let path = w.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
    ok(&format!(
        "\"path\":{},\"dirty\":{},\"docs\":{},\"doc_at\":{},\"status\":{},\"view_only\":{},\"blocks\":{},\"track\":{}",
        q(&path),
        w.dirty,
        w.doc_count(),
        w.doc_at,
        q(&w.status),
        w.protected(),
        w.doc.blocks.len(),
        w.track
    ))
}

/// The number of the block the caret is in (for a caret in a table or outside the body, the
/// last block), so that a program can put a block in at the caret with `insert_blocks`
pub(super) fn cursor_block(w: &mut Writer) -> String {
    let range = w.doc.para_range(w.ed.cursor()..w.ed.cursor());
    let block = if w.target == Target::Body && range.start < range.end {
        w.doc.blocks.iter().enumerate().filter(|(_, b)| matches!(b, typeset::Block::Para(_))).nth(range.start).map(|(i, _)| i)
    } else {
        None
    };
    let n = w.doc.blocks.len();
    ok(&format!("\"block\":{},\"blocks\":{n}", block.unwrap_or(n.saturating_sub(1))))
}

/// Puts the caret and the selection in the body, as a click and a drag would. Counted in
/// characters, as Python counts a str. A check of the screen needs it: the caret, the selection
/// and the IME are drawn over the page pictures (2026-09-27)
pub(super) fn select(w: &mut Writer, o: &ops::Jobj) -> String {
    let Some(from) = o.num("from").filter(|f| *f >= 0.0) else { return ops::err("from がありません") };
    let to = o.num("to").filter(|t| *t >= 0.0).unwrap_or(from);
    if w.target != Target::Body {
        w.switch_target(Target::Body);
    }
    let text = w.ed.text();
    let byte = |n: f64| text.char_indices().nth(n as usize).map(|(b, _)| b).unwrap_or(text.len());
    let (a, b) = (byte(from), byte(to));
    w.ed.move_to(a, false);
    w.ed.move_to(b, true);
    w.follow_caret();
    ok("")
}

/// Puts another text into the body
pub(super) fn set_text(w: &mut Writer, o: &ops::Jobj) -> String {
    let Some(t) = o.str("text") else { return ops::err("text がありません") };
    one_step(w, |w| {
        w.doc.set_body_text(&t);
        Ok(String::new())
    })
}

/// The names of the fields to fill in. `values` is one {name, value} per field of the document,
/// in reading order (the same name twice when there are two fields)
pub(super) fn fields(w: &mut Writer) -> String {
    let mut names = w.sdt_names();
    let odf = w.doc.odf_fields();
    for (n, _) in &odf {
        if !names.contains(n) {
            names.push(n.clone());
        }
    }
    let name: Vec<String> = names.iter().map(|n| q(n)).collect();
    // `values` is one {name, value} per field of the document, in reading
    // order (the same name twice when there are two fields)
    let values: Vec<String> = w
        .doc
        .sdt_values()
        .iter()
        .chain(odf.iter())
        .map(|(n, v)| format!("{{\"name\":{},\"value\":{}}}", q(n), q(v)))
        .collect();
    ok(&format!("\"fields\":[{}],\"values\":[{}]", name.join(","), values.join(",")))
}

/// The names of the merge fields (`{{member}}`) of the text. They are not the content controls
/// of Word that `fields` gives. `unknown` of `fill_one` is what is left to fill, so a program
/// looks here first whether a name is there. The document does not change: it is filled with no
/// data, which leaves every field, and the copy is thrown away
pub(super) fn merge_fields(w: &mut Writer) -> String {
    let (_, rep) = typeset::fill::fill(&w.doc, &typeset::fill::Data::new());
    let name: Vec<String> = rep.unknown.iter().map(|n| q(n)).collect();
    ok(&format!("\"merge_fields\":[{}]", name.join(",")))
}

/// Fills the fields named `name` (`w:sdt`, and the fields of an odt); `fill_one` is for the
/// `{{name}}` of the text. The answer has the number filled; an error when there is no such field
pub(super) fn fill_field(w: &mut Writer, o: &ops::Jobj) -> String {
    let (Some(name), Some(value)) = (o.str("name"), o.str("value")) else {
        return ops::err("name と value が要ります");
    };
    one_step(w, |w| match fill_named(&mut w.doc, &name, &value) {
        0 => Err(format!("記入欄「{name}」が見つかりません")),
        n => Ok(format!("\"filled\":{n}")),
    })
}

/// Fills one merge field of the text. The caller repeats it for several
pub(super) fn fill_one(w: &mut Writer, o: &ops::Jobj) -> String {
    let (Some(name), Some(value)) = (o.str("name"), o.str("value")) else {
        return ops::err("name と value が要ります");
    };
    let mut d = typeset::fill::Data::new();
    d.set(&name, value);
    one_step(w, |w| {
        let (doc, rep) = typeset::fill::fill(&w.doc, &d);
        w.doc = doc;
        Ok(format!("\"unknown\":{},\"summary\":{}", rep.unknown.len(), q(&rep.summary())))
    })
}

/// Opens a file in place of the document. A damaged file opens with what can be read, and the
/// answer tells which parts are damaged
pub(super) fn open(w: &mut Writer, o: &ops::Jobj) -> String {
    let Some(p) = o.str("path") else { return ops::err("path がありません") };
    if w.dirty {
        return ops::err("書きかけがあります(先に保存してください)");
    }
    w.open(PathBuf::from(p));
    // A damaged file opens with what can be read: the caller is told which parts
    match w.damaged_parts() {
        parts if parts.is_empty() => ok(""),
        parts => ok(&format!("\"damaged\":[{}]", parts.iter().map(|x| q(x)).collect::<Vec<_>>().join(","))),
    }
}

/// Saves the document, to `path` when it is given
pub(super) fn save(w: &mut Writer, o: &ops::Jobj) -> String {
    let p = o.str("path").map(PathBuf::from).or_else(|| w.path.clone());
    let Some(p) = p else { return ops::err("保存先がありません") };
    if w.refuses_overwrite(&p) {
        return ops::err(&w.status);
    }
    if o.bool("overwrite").unwrap_or(false) {
        w.allow_overwrite(&p);
    }
    if let Some(why) = w.refuses_changed(&p) {
        return ops::err(&why);
    }
    w.save_to(p);
    if w.dirty {
        ops::err(&w.status)
    } else {
        ok("")
    }
}

/// Changes what a named style states (`StyleInfo::look` and `para`); the paragraphs that stand
/// on it follow, on the screen and in the file saved
pub(super) fn set_style(w: &mut Writer, o: &ops::Jobj) -> String {
    let Some(id) = o.str("id") else { return ops::err("id がありません") };
    let Some(i) = w.doc.styles.iter().position(|s| s.id == id || s.name == id) else {
        return ops::err("その名前のスタイルがありません");
    };
    w.checkpoint(false);
    let mut e = typeset::StyleEdit {
        space_before_pt: o.num("space_before").map(|v| v as f32),
        space_after_pt: o.num("space_after").map(|v| v as f32),
        align: o.str("align").map(|a| match a.as_str() {
            "center" => typeset::Align::Center,
            "right" => typeset::Align::Right,
            "justify" => typeset::Align::Justify,
            _ => typeset::Align::Left,
        }),
        size_pt: o.num("size").map(|v| v as f32),
        bold: o.bool("bold"),
        color: o.str("color").and_then(|c| book::theme::rgb_digits(&c)),
        kinsoku: o.bool("kinsoku"),
        ..Default::default()
    };
    // One tab stop, in pt from the margin: "tab":300 (left), with "tab_kind":"right" and so on
    if let Some(pos) = o.num("tab") {
        let kind = match o.str("tab_kind").as_deref() {
            Some("center") => typeset::TabKind::Center,
            Some("right") => typeset::TabKind::Right,
            Some("decimal") => typeset::TabKind::Decimal,
            _ => typeset::TabKind::Left,
        };
        e.tab_stops = Some(vec![typeset::TabStop { twips: (pos * 20.0).round() as i32, kind, leader: o.str("tab_leader").and_then(|l| l.chars().next()) }]);
    }
    // A box around the paragraphs of the style: "border":true (with "border_width" and
    // "border_space" in pt), or "border":false to take it away
    if let Some(on) = o.bool("border") {
        e.border = Some(on.then(|| typeset::ParaBorder {
            top: true,
            bottom: true,
            left: true,
            right: true,
            w_pt: o.num("border_width").map_or(0.75, |v| v as f32),
            space_pt: o.num("border_space").map_or(2.0, |v| v as f32),
            ..Default::default()
        }));
    }
    w.doc.styles[i].apply_edit(&e);
    w.dirty = true;
    w.lay();
    ok("")
}

/// Prints the document on a printer of the operating system: the PDF of the app, sent with lp.
/// `printer` is left out for the system default; `copies` is 1 or more. A failure carries the
/// message of the spooler
pub(super) fn print(w: &mut Writer, o: &ops::Jobj) -> String {
    let printer = o.str("printer").filter(|s| !s.is_empty());
    let copies = o.num("copies").map(|n| n.max(1.0) as u32).unwrap_or(1);
    let sent = paper::spool::print_with(&pyrun::private_tmp(), |tmp| {
        if w.write_pdf(tmp) { Ok(()) } else { Err(w.status.to_string()) }
    }, printer.as_deref(), copies, None);
    match sent {
        Ok(note) => ok(&format!("\"note\":{}", q(&note))),
        Err(e) => ops::err(&e),
    }
}

/// Writes a copy of the document in another format (pdf, docx, odt, md, adoc) through the app's
/// own save paths. The document keeps its place, its name and its unsaved mark
pub(super) fn export(w: &mut Writer, o: &ops::Jobj) -> String {
    let Some(p) = o.str("out") else { return ops::err("out がありません") };
    match w.export_copy(PathBuf::from(&p)) {
        Ok(()) => ok(""),
        Err(e) => ops::err(&e),
    }
}

/// The format the document uses (the name in its head; null when it names none, and the document
/// uses the `標準` of its folder), and the file it is read from
pub(super) fn format(w: &mut Writer) -> String {
    let name = w.format_name_now();
    let file = w.tmpl_path.as_ref().map(|p| p.display().to_string());
    let shown = |v: &Option<String>| v.as_ref().map(|s| q(s)).unwrap_or_else(|| "null".into());
    ok(&format!("\"format\":{},\"file\":{}", shown(&name), shown(&file)))
}

/// Switches the format (`標準` or an empty name: no name). One step of Ctrl+Z
pub(super) fn set_format(w: &mut Writer, o: &ops::Jobj) -> String {
    let Some(name) = o.str("name") else { return ops::err("name がありません") };
    let name = name.trim().to_string();
    let name = if name.is_empty() { crate::format_ui::STANDARD_NAME.to_string() } else { name };
    if !w.native && !w.fmt_in_text() {
        return ops::err("書式を選べるのは adoc と md の文書だけです");
    }
    w.fmt_choose(&name);
    ok("")
}

/// The headings, with the numbers of their blocks
pub(super) fn outline(w: &mut Writer) -> String {
    let items: Vec<String> = typeset::blocks::outline(&w.doc)
        .iter()
        .map(|h| format!("{{\"index\":{},\"level\":{},\"text\":{}}}", h.index, h.level, q(&h.text)))
        .collect();
    ok(&format!("\"count\":{},\"outline\":[{}]", w.doc.blocks.len(), items.join(",")))
}

/// The blocks from one number to another as AsciiDoc, each with its stamp
pub(super) fn read_blocks(w: &mut Writer, o: &ops::Jobj) -> String {
    let (from, to) = match range_of(o, w.doc.blocks.len()) {
        Ok(r) => r,
        Err(e) => return ops::err(&e),
    };
    match typeset::blocks::read(&w.doc, from, to) {
        Ok(v) => {
            let items: Vec<String> = v
                .iter()
                .map(|b| format!("{{\"index\":{},\"stamp\":{},\"adoc\":{}}}", b.index, q(&b.stamp), q(&b.adoc)))
                .collect();
            ok(&format!("\"blocks\":[{}]", items.join(",")))
        }
        Err(e) => ops::err(&e),
    }
}

/// Puts AsciiDoc in place of blocks. With the stamps of `read_blocks`, blocks that changed since
/// then are not touched
pub(super) fn replace_blocks(w: &mut Writer, o: &ops::Jobj) -> String {
    let (from, to) = match range_of(o, w.doc.blocks.len()) {
        Ok(r) => r,
        Err(e) => return ops::err(&e),
    };
    let Some(src) = o.str("adoc") else { return ops::err("adoc がありません") };
    let stamps = stamps_of(o);
    one_step(w, |w| {
        typeset::blocks::replace(&mut w.doc, from, to, &src, stamps.as_deref()).map(|n| format!("\"replaced\":{n}"))
    })
}

/// The look of whole blocks: the names of `typeset::blocks::FORMAT_KEYS`, each as text (an empty
/// text takes the setting away)
pub(super) fn format_blocks(w: &mut Writer, o: &ops::Jobj) -> String {
    let (from, to) = match range_of(o, w.doc.blocks.len()) {
        Ok(r) => r,
        Err(e) => return ops::err(&e),
    };
    let props: Vec<(String, String)> =
        typeset::blocks::FORMAT_KEYS.iter().filter_map(|k| o.str(k).map(|v| (k.to_string(), v))).collect();
    if props.is_empty() {
        return ops::err(&format!("書式がありません({})", typeset::blocks::FORMAT_KEYS.join(", ")));
    }
    one_step(w, |w| typeset::blocks::format(&mut w.doc, from, to, &props).map(|n| format!("\"formatted\":{n}")))
}

/// Puts AsciiDoc in before the block `at`
pub(super) fn insert_blocks(w: &mut Writer, o: &ops::Jobj) -> String {
    let Some(at) = o.num("at") else { return ops::err("at がありません") };
    let Some(src) = o.str("adoc") else { return ops::err("adoc がありません") };
    one_step(w, |w| typeset::blocks::insert(&mut w.doc, at as usize, &src).map(|n| format!("\"inserted\":{n}")))
}

/// Takes blocks away
pub(super) fn delete_blocks(w: &mut Writer, o: &ops::Jobj) -> String {
    let (from, to) = match range_of(o, w.doc.blocks.len()) {
        Ok(r) => r,
        Err(e) => return ops::err(&e),
    };
    let stamps = stamps_of(o);
    one_step(w, |w| typeset::blocks::delete(&mut w.doc, from, to, stamps.as_deref()).map(|n| format!("\"deleted\":{n}")))
}

/// The pictures, text boxes and shapes that stand on paragraphs
pub(super) fn drawings(w: &mut Writer) -> String {
    let items: Vec<String> = w
        .doc
        .drawings()
        .iter()
        .enumerate()
        .map(|(i, d)| {
            format!(
                "{{\"index\":{i},\"kind\":{},\"x_mm\":{:.3},\"y_mm\":{:.3},\"w_mm\":{:.3},\"h_mm\":{:.3},\"text\":{}}}",
                q(d.kind),
                d.x_mm,
                d.y_mm,
                d.w_mm,
                d.h_mm,
                q(&d.text)
            )
        })
        .collect();
    ok(&format!("\"drawings\":[{}]", items.join(",")))
}

/// Moves, resizes or changes the text of a drawing; the keys that are not given stay
pub(super) fn edit_drawing(w: &mut Writer, o: &ops::Jobj) -> String {
    let Some(index) = o.num("index") else { return ops::err("index がありません") };
    let e = typeset::DrawingEdit {
        x_mm: o.num("x_mm").map(|v| v as f32),
        y_mm: o.num("y_mm").map(|v| v as f32),
        w_mm: o.num("w_mm").map(|v| v as f32),
        h_mm: o.num("h_mm").map(|v| v as f32),
        text: o.str("text"),
        at: None,
        wrap: None,
        format: None,
    };
    drawing_step(w, |w| w.doc.edit_drawing(index as usize, &e), index)
}

/// Where each drawing is on the pages, and in px of the edit area
pub(super) fn drawing_boxes(w: &mut Writer) -> String {
    let items: Vec<String> = w
        .drawing_boxes
        .iter()
        .map(|b| {
            let [x, y, bw, bh] = w.drawing_rect(b);
            format!(
                "{{\"kind\":\"{}\",\"index\":{},\"page\":{},\"x_mm\":{:.3},\"y_mm\":{:.3},\"w_mm\":{:.3},\"h_mm\":{:.3},\"px\":[{:.1},{:.1}],\"behind\":{}}}",
                kind_name(b.kind),
                b.index,
                b.page,
                b.x_mm,
                b.y_mm,
                b.w_mm,
                b.h_mm,
                w.page_box().px_x(x + bw / 2.0),
                w.page_box().px_y(y + bh / 2.0),
                b.behind
            )
        })
        .collect();
    ok(&format!("\"drawing_boxes\":[{}],\"picked\":{},\"picked_group\":{:?}", items.join(","), w.draw_sel.map_or("null".to_string(), |(k, i)| format!("{{\"kind\":\"{}\",\"index\":{i}}}", kind_name(k))), w.draw_grp))
}

/// Presses, moves and lets go the mouse in the edit area, for checking
pub(super) fn drag(w: &mut Writer, o: &ops::Jobj) -> String {
    let (Some(fx), Some(fy), Some(tx), Some(ty)) = (o.num("from_x"), o.num("from_y"), o.num("to_x"), o.num("to_y")) else {
        return ops::err("from_x、from_y、to_x、to_y がありません(px)");
    };
    w.drag_for_check((fx as f32, fy as f32), (tx as f32, ty as f32));
    ok("")
}

/// Deletes a drawing
pub(super) fn delete_drawing(w: &mut Writer, o: &ops::Jobj) -> String {
    let Some(index) = o.num("index") else { return ops::err("index がありません") };
    drawing_step(w, |w| w.doc.delete_drawing(index as usize), index)
}

/// The blocks that hold a text
pub(super) fn find(w: &mut Writer, o: &ops::Jobj) -> String {
    let Some(text) = o.str("text") else { return ops::err("text がありません") };
    let hits: Vec<String> = typeset::blocks::find(&w.doc, &text)
        .iter()
        .map(|(i, around)| format!("{{\"index\":{i},\"around\":{}}}", q(around)))
        .collect();
    ok(&format!("\"hits\":[{}]", hits.join(",")))
}

/// Fills several fields: `values` is [[name, value], …]. The names that are not there come back
/// in `missing`
pub(super) fn fill_fields(w: &mut Writer, o: &ops::Jobj) -> String {
    let Some(rows) = o.grid("values") else { return ops::err("values がありません([[名前, 値], …])") };
    let mut pairs: Vec<(String, String)> = Vec::new();
    for r in &rows {
        match (r.first(), r.get(1)) {
            (Some(ops::J::S(n)), Some(v)) => {
                let v = match v {
                    ops::J::S(s) => s.clone(),
                    other => other.to_json().trim_matches('"').to_string(),
                };
                pairs.push((n.clone(), v));
            }
            _ => return ops::err("values の各行は [名前, 値] です"),
        }
    }
    one_step(w, |w| {
        let mut filled = 0usize;
        let mut missing: Vec<String> = Vec::new();
        for (n, v) in &pairs {
            let k = fill_named(&mut w.doc, n, v);
            if k == 0 {
                missing.push(q(n));
            } else {
                filled += k;
            }
        }
        Ok(format!("\"filled\":{filled},\"missing\":[{}]", missing.join(",")))
    })
}
