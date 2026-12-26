//! **The spreadsheet and the document as controls** (`OfficeworkSheet` and
//! `OfficeworkDoc`; docs/design/flet-client.ja.adoc, "表計算と文書の部品",
//! 2026-10-18).
//!
//! A Sheet is the application's own grid (`calc::Calc` set up as a part) and
//! a Doc its own pages (`writer::Writer` set up as a part). They are views
//! of their own, kept here by control id, drawn inside the control's room,
//! and driven by the control's properties. What happens in them reaches the
//! Python program as events (`change`, `select`), and Python reaches them
//! with methods (`get`, `set`, `read_df`, `write_df`, `get_adoc`, …), which
//! arrive as INVOKE_METHOD and are answered here.
//!
//! A DataFrame travels as the bytes of an Arrow IPC stream on the control's
//! data channel (`fletview` wire kind 0x01), not in msgpack: the window picks
//! a channel id when the control appears and tells Python with the event
//! `data_channel_open`; `write_df` brings the bytes before the call, and
//! `read_df` sends them before its answer.

use std::path::Path;

use gpui::Focusable as _;
use ops::{Host as _, J};

use super::*;
use calc::Calc;
use fletview::message::InvokeRequest;
use writer::Writer;

/// The properties of a Sheet as last applied to its view
#[derive(Clone, PartialEq, Debug)]
struct SheetProps {
    src: Option<String>,
    /// Counted up by the program to open the file again
    reloads: i64,
    sheet: Option<String>,
    read_only: bool,
    watch: Option<String>,
    show_headers: bool,
    show_grid: bool,
    zoom: f32,
    history: bool,
    ribbon: bool,
}

impl SheetProps {
    fn of(c: &Control) -> SheetProps {
        SheetProps {
            src: c.get_str("src").filter(|s| !s.is_empty()).map(str::to_string),
            reloads: c.get_i64("reloads").unwrap_or(0),
            sheet: c.get_str("sheet").filter(|s| !s.is_empty()).map(str::to_string),
            read_only: c.get_bool("read_only").unwrap_or(false),
            watch: c.get_str("watch").filter(|s| !s.is_empty()).map(str::to_string),
            show_headers: c.get_bool("show_headers").unwrap_or(true),
            show_grid: c.get_bool("show_grid").unwrap_or(true),
            zoom: c.get_f64("zoom").unwrap_or(1.0) as f32,
            history: c.get_bool("history").unwrap_or(true),
            ribbon: c.get_bool("ribbon").unwrap_or(false),
        }
    }
}

/// The properties of a Doc as last applied to its view
#[derive(Clone, PartialEq, Debug)]
struct DocProps {
    src: Option<String>,
    /// Counted up by the program to open the file again
    reloads: i64,
    read_only: bool,
    pages: bool,
    history: bool,
    ribbon: bool,
}

impl DocProps {
    fn of(c: &Control) -> DocProps {
        DocProps {
            src: c.get_str("src").filter(|s| !s.is_empty()).map(str::to_string),
            reloads: c.get_i64("reloads").unwrap_or(0),
            read_only: c.get_bool("read_only").unwrap_or(false),
            pages: c.get_bool("pages").unwrap_or(true),
            history: c.get_bool("history").unwrap_or(true),
            ribbon: c.get_bool("ribbon").unwrap_or(false),
        }
    }
}

pub(super) struct SheetPart {
    calc: Entity<Calc>,
    props: Option<SheetProps>,
    /// Why the file could not be shown; drawn in place of the grid
    error: Option<String>,
    channel: Option<u32>,
    _watch: gpui::Subscription,
}

pub(super) struct DocPart {
    writer: Entity<Writer>,
    props: Option<DocProps>,
    error: Option<String>,
}

pub(super) enum Part {
    Sheet(SheetPart),
    Doc(DocPart),
}

/// Reads an ops answer: `{"ok":true,…}` or `{"err":"…"}`
fn ops_ok(answer: &str) -> Result<ops::Jobj<'_>, String> {
    let o = ops::Jobj::parse(answer).ok_or_else(|| "答えが読めません".to_string())?;
    if let Some(e) = o.str("err") {
        return Err(e);
    }
    Ok(o)
}

fn j_to_value(j: &J) -> Value {
    match j {
        J::Null => Value::Nil,
        J::B(b) => Value::Bool(*b),
        J::S(s) => Value::Str(s.clone()),
        J::N(n) if n.fract() == 0.0 && n.abs() < 1e15 => Value::Int(*n as i64),
        J::N(n) => Value::F64(*n),
        J::A(v) => Value::Array(v.iter().map(j_to_value).collect()),
    }
}

fn value_to_j(v: &Value) -> Result<J, String> {
    Ok(match v {
        Value::Nil => J::Null,
        Value::Bool(b) => J::B(*b),
        Value::Int(n) => J::N(*n as f64),
        Value::UInt(n) => J::N(*n as f64),
        Value::F64(n) => J::N(*n),
        Value::Str(s) => J::S(s.clone()),
        Value::Array(a) => J::A(a.iter().map(value_to_j).collect::<Result<_, _>>()?),
        other => return Err(format!("セルに置けない値です: {other:?}")),
    })
}

fn arg_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

impl FletView {
    /// Creates the view of every Sheet and Doc that appeared, drops the view
    /// of one that is gone, and applies the properties that changed. Called
    /// after every patch.
    pub(super) fn sync_parts(&mut self, cx: &mut Context<Self>) {
        let wanted: Vec<(ControlId, bool)> = self
            .tree
            .controls()
            .filter(|c| c.ctype == "OfficeworkSheet" || c.ctype == "OfficeworkDoc")
            .map(|c| (c.id, c.ctype == "OfficeworkSheet"))
            .collect();
        let gone: Vec<ControlId> = self.parts.keys().filter(|id| !wanted.iter().any(|(w, _)| w == *id)).copied().collect();
        for id in gone {
            match self.parts.remove(&id) {
                Some(Part::Sheet(p)) => {
                    p.calc.update(cx, |c, _| c.part_close());
                }
                Some(Part::Doc(p)) => {
                    p.writer.update(cx, |w, _| w.part_close());
                }
                None => {}
            }
            if self.focused == Some(id) {
                self.focused = None;
            }
        }
        for (id, is_sheet) in wanted {
            if !self.parts.contains_key(&id) {
                let part = if is_sheet { self.new_sheet(id, cx) } else { self.new_doc(cx) };
                self.parts.insert(id, part);
            }
            if is_sheet {
                self.apply_sheet(id, cx);
            } else {
                self.apply_doc(id, cx);
            }
        }
    }

    fn new_sheet(&mut self, id: ControlId, cx: &mut Context<Self>) -> Part {
        let calc = cx.new(|cx| Calc::new(None, cx));
        calc.update(cx, |c, _| c.enter_part());
        let _watch = cx.observe(&calc, move |this, _e, cx| this.sheet_changed(id, cx));
        Part::Sheet(SheetPart { calc, props: None, error: None, channel: None, _watch })
    }

    fn new_doc(&mut self, cx: &mut Context<Self>) -> Part {
        let writer = cx.new(|cx| Writer::new(None, cx));
        writer.update(cx, |w, _| w.enter_part());
        // The change is reported by the clock, about a second after typing
        // stops (`tick_parts`), not by each use of the view
        Part::Doc(DocPart { writer, props: None, error: None })
    }

    /// The window opens a data channel for a Sheet once it appears and tells
    /// Python (`flet/data_channel.py`: the event `data_channel_open`)
    fn open_channel(&mut self, id: ControlId) -> Option<u32> {
        let wants = self.tree.get(id).is_some_and(|c| c.has_event("data_channel_open"));
        let sender = self.sender.clone()?;
        if !wants {
            return None;
        }
        let ch = self.next_channel;
        self.next_channel += 1;
        let data = Value::map(vec![("channel_name", Value::str("arrow")), ("channel_id", Value::Int(ch as i64))]);
        let _ = sender.send_event(id, "data_channel_open", data);
        Some(ch)
    }

    fn apply_sheet(&mut self, id: ControlId, cx: &mut Context<Self>) {
        let Some(c) = self.tree.get(id) else { return };
        let now = SheetProps::of(c);
        let Some(Part::Sheet(p)) = self.parts.get(&id) else { return };
        let (calc, before, need_channel) = (p.calc.clone(), p.props.clone(), p.channel.is_none());
        if before.as_ref() != Some(&now) {
            let opts = calc::PartOptions {
                read_only: now.read_only,
                show_headers: now.show_headers,
                show_grid: now.show_grid,
                zoom: now.zoom,
                watch: now.watch.clone(),
                history: now.history,
                ribbon: now.ribbon,
            };
            let reopen = before.as_ref().map(|b| (&b.src, &b.sheet, b.reloads)) != Some((&now.src, &now.sheet, now.reloads));
            let sheet_only = reopen && before.as_ref().is_some_and(|b| b.src == now.src && b.reloads == now.reloads);
            let result = calc.update(cx, |c, cx| {
                let r = if sheet_only {
                    c.part_show_sheet(now.sheet.as_deref()).map(|_| c.part_rebase())
                } else if reopen {
                    c.part_open(now.src.as_deref().map(Path::new), now.sheet.as_deref())
                } else {
                    Ok(())
                };
                c.part_options(&opts);
                cx.notify();
                r
            });
            if let Some(Part::Sheet(p)) = self.parts.get_mut(&id) {
                if reopen {
                    p.error = result.err();
                }
                p.props = Some(now);
            }
        }
        if need_channel {
            let ch = self.open_channel(id);
            if let Some(Part::Sheet(p)) = self.parts.get_mut(&id) {
                p.channel = ch;
            }
        }
    }

    fn apply_doc(&mut self, id: ControlId, cx: &mut Context<Self>) {
        let Some(c) = self.tree.get(id) else { return };
        let now = DocProps::of(c);
        let Some(Part::Doc(p)) = self.parts.get(&id) else { return };
        let (writer, before) = (p.writer.clone(), p.props.clone());
        if before.as_ref() == Some(&now) {
            return;
        }
        let opts = writer::PartOptions { read_only: now.read_only, pages: now.pages, history: now.history, ribbon: now.ribbon };
        let reopen = before.as_ref().map(|b| (&b.src, b.reloads)) != Some((&now.src, now.reloads));
        let result = writer.update(cx, |w, cx| {
            let r = if reopen { w.part_open(now.src.as_deref().map(Path::new)) } else { Ok(()) };
            w.part_options(&opts);
            cx.notify();
            r
        });
        if let Some(Part::Doc(p)) = self.parts.get_mut(&id) {
            if reopen {
                p.error = result.err();
            }
            p.props = Some(now);
        }
    }

    /// Tells the program that a save lost things because of its format
    /// (`on_warning`): the list of strings, in the interface language. Nothing
    /// is sent when the list is empty. Nothing is sent on opening: like
    /// Euro-Office, only a save to a format that loses things warns.
    fn warning_event(&mut self, id: ControlId, warnings: Vec<String>) {
        if warnings.is_empty() {
            return;
        }
        self.event(id, "warning", Value::Array(warnings.into_iter().map(Value::Str).collect()));
    }

    /// The Sheet's view was used: tell Python what changed, and what is
    /// selected when it asked for that
    fn sheet_changed(&mut self, id: ControlId, cx: &mut Context<Self>) {
        let want_select = self.tree.get(id).is_some_and(|c| c.has_event("select"));
        let Some(Part::Sheet(p)) = self.parts.get(&id) else { return };
        let calc = p.calc.clone();
        let ev = calc.update(cx, |c, _| c.part_poll(want_select));
        if let Some(range) = ev.changed {
            self.event(id, "change", Value::Str(range));
        }
        if let Some(range) = ev.selected {
            self.event(id, "select", Value::Str(range));
        }
        // A save from the part's own menus (Save As to csv) may warn too
        let lost = calc.update(cx, |c, _| c.part_take_save_warnings());
        self.warning_event(id, lost);
    }

    /// Every tick of the window's timer: a Doc is reported about a second
    /// after typing stops
    pub(super) fn tick_parts(&mut self, cx: &mut Context<Self>) {
        let docs: Vec<(ControlId, Entity<Writer>)> = self
            .parts
            .iter()
            .filter_map(|(id, p)| match p {
                Part::Doc(d) => Some((*id, d.writer.clone())),
                _ => None,
            })
            .collect();
        for (id, w) in docs {
            if w.update(cx, |w, _| w.part_poll()) {
                self.event(id, "change", Value::Nil);
            }
            // Ctrl+S in the part saves too, and may leave something out
            let lost = w.update(cx, |w, _| w.part_take_save_warnings());
            self.warning_event(id, lost);
        }
    }

    /// Releases the files the views hold (the window ends)
    pub(super) fn close_parts(&mut self, cx: &mut Context<Self>) {
        for (_, p) in self.parts.drain() {
            match p {
                Part::Sheet(p) => {
                    p.calc.update(cx, |c, _| c.part_close());
                }
                Part::Doc(p) => {
                    p.writer.update(cx, |w, _| w.part_close());
                }
            }
        }
    }

    /// The handle a click on a Sheet or a Doc gives the keyboard to
    pub(super) fn part_focus(&self, id: ControlId, cx: &App) -> Option<FocusHandle> {
        match self.parts.get(&id)? {
            Part::Sheet(p) => Some(p.calc.read(cx).focus_handle(cx)),
            Part::Doc(p) => Some(p.writer.read(cx).focus_handle(cx)),
        }
    }

    /// Draws a Sheet or a Doc: the view in exactly the room the layout gives
    /// the control (`width`, `height`, `expand`, or what the parent offers),
    /// clipped to it. Only on an axis where nothing gives a size (no `width`
    /// or `height`, no `expand` along it, and a parent that leaves the axis
    /// unbounded) it is at least 320 by 240, so that a control in a Column or
    /// a Row with no size is still something. Or the reason it could not be
    /// shown.
    pub(super) fn part_element(&self, c: &Control, parent: Parent, cx: &mut Context<Self>) -> AnyElement {
        let id = c.id;
        let (view, error): (AnyElement, Option<&String>) = match self.parts.get(&id) {
            Some(Part::Sheet(p)) => (p.calc.clone().into_any_element(), p.error.as_ref()),
            Some(Part::Doc(p)) => (p.writer.clone().into_any_element(), p.error.as_ref()),
            None => return div().into_any_element(),
        };
        if let Some(why) = error {
            return error_box(&c.ctype, why);
        }
        let expands = |axis: Parent| parent.expand_axis() == Some(axis) && super::expand_of(c).is_some();
        let mut d = div().id(name("part", id)).size_full().overflow_hidden();
        if !parent.bounds_width() && c.get_f64("width").is_none() && !expands(Parent::Row) {
            d = d.min_w(px(320.0));
        }
        if !parent.bounds_height() && c.get_f64("height").is_none() && !expands(Parent::Column) {
            d = d.min_h(px(240.0));
        }
        d
            // The press goes to the view first (it takes the keyboard); the
            // window's own handler, which would take the keyboard away, does
            // not see it
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _ev, window, cx| {
                    cx.stop_propagation();
                    this.set_focus(Some(id), window, cx);
                }),
            )
            .child(view)
            .into_any_element()
    }

    /// Answers a method call on a Sheet or a Doc. False: the control is not
    /// one of these (the caller says the method is not supported).
    pub(super) fn invoke_part(&mut self, req: &InvokeRequest, cx: &mut Context<Self>) -> bool {
        let Some(part) = self.parts.get(&req.control_id) else { return false };
        let sender = self.sender.clone();
        let mut save_warnings = Vec::new();
        let result = match part {
            Part::Sheet(p) => {
                let (calc, channel) = (p.calc.clone(), p.channel);
                let r = self.sheet_method(&calc, channel, req, cx);
                // A save to csv of a workbook with more than one sheet tells the
                // program; the save itself is done either way
                if req.name == "save" && r.is_ok() {
                    save_warnings = calc.update(cx, |c, _| c.part_take_save_warnings());
                }
                r
            }
            Part::Doc(p) => {
                let writer = p.writer.clone();
                let r = doc_method(&writer, req, cx);
                // A save that did not keep everything tells the program; the
                // save itself is done either way
                if req.name == "save" && r.is_ok() {
                    save_warnings = writer.update(cx, |w, _| w.part_take_save_warnings());
                }
                r
            }
        };
        if let Some(s) = sender {
            let _ = match result {
                Ok(v) => s.invoke_result(req, v, None),
                Err(e) => s.invoke_result(req, Value::Nil, Some(e)),
            };
        }
        self.warning_event(req.control_id, save_warnings);
        true
    }

    fn sheet_method(&mut self, calc: &Entity<Calc>, channel: Option<u32>, req: &InvokeRequest, cx: &mut Context<Self>) -> Result<Value, String> {
        let args = &req.args;
        match req.name.as_str() {
            "get" => {
                let a1 = arg_str(args, "range").ok_or("range がありません")?.to_string();
                calc.update(cx, |c, _| {
                    let line = format!("{{\"cmd\":\"get\",\"a1\":{}}}", J::S(a1).to_json());
                    let answer = ops::handle(c, &line);
                    let o = ops_ok(&answer)?;
                    let rows = o.grid("values").ok_or("values がありません")?;
                    Ok(Value::Array(rows.iter().map(|r| Value::Array(r.iter().map(j_to_value).collect())).collect()))
                })
            }
            "set" => {
                let a1 = arg_str(args, "range").ok_or("range がありません")?.to_string();
                let values = args.get("values").ok_or("values がありません")?;
                let grid = value_to_j(values)?;
                calc.update(cx, |c, cx| {
                    let line = format!("{{\"cmd\":\"set\",\"a1\":{},\"values\":{}}}", J::S(a1).to_json(), grid.to_json());
                    let answer = ops::handle(c, &line);
                    let r = ops_ok(&answer).map(|o| Value::Int(o.num("cells").unwrap_or(0.0) as i64));
                    // What the program wrote itself is not reported back to it
                    c.part_rebase();
                    cx.notify();
                    r
                })
            }
            "save" => {
                let path = arg_str(args, "path").map(str::to_string);
                calc.update(cx, |c, _| {
                    let line = match &path {
                        Some(p) => format!("{{\"cmd\":\"save\",\"path\":{}}}", J::S(p.clone()).to_json()),
                        None => "{\"cmd\":\"save\"}".to_string(),
                    };
                    let answer = ops::handle(c, &line);
                    ops_ok(&answer)?;
                    // A csv is written without becoming the file being edited:
                    // the path returned is the csv that was written
                    if let Some(p) = path.as_deref().filter(|p| p.to_ascii_lowercase().ends_with(".csv")) {
                        return Ok(Value::Str(p.to_string()));
                    }
                    Ok(c.opened_path().map(|p| Value::Str(p.display().to_string())).unwrap_or(Value::Nil))
                })
            }
            "read_df" => {
                let sender = self.sender.clone().ok_or("つながっていません")?;
                let ch = channel.ok_or("データの通り道が開いていません")?;
                let range = arg_str(args, "range").map(str::to_string);
                let header = args.get("header").and_then(Value::as_bool).unwrap_or(true);
                let bytes = calc.update(cx, |c, _| read_df(c, range.as_deref(), header))?;
                // The bytes first, then the answer: Python takes them in this order
                sender.send_data(ch, &bytes).map_err(|e| e.to_string())?;
                Ok(Value::map(vec![("size", Value::Int(bytes.len() as i64))]))
            }
            "write_df" => {
                let ch = channel.ok_or("データの通り道が開いていません")?;
                let at = arg_str(args, "at").unwrap_or("A1").to_string();
                let header = args.get("header").and_then(Value::as_bool).unwrap_or(true);
                let size = args.get("size").and_then(Value::as_i64).unwrap_or(-1);
                let bytes = self.data_in.remove(&ch).ok_or("表のデータが届いていません")?;
                if size != bytes.len() as i64 {
                    return Err(format!("表のデータの大きさが合いません(来たのは {} バイト、言われたのは {size})", bytes.len()));
                }
                calc.update(cx, |c, cx| {
                    let r = write_df(c, &at, header, &bytes);
                    c.part_rebase();
                    cx.notify();
                    r
                })
                .map(|(rows, cols)| Value::map(vec![("rows", Value::Int(rows as i64)), ("cols", Value::Int(cols as i64))]))
            }
            other => Err(format!("{other} は表計算の部品にありません")),
        }
    }
}

fn doc_method(writer: &Entity<Writer>, req: &InvokeRequest, cx: &mut Context<FletView>) -> Result<Value, String> {
    let args = &req.args;
    match req.name.as_str() {
        "get_adoc" => Ok(Value::Str(writer.update(cx, |w, _| w.part_get_adoc()))),
        "set_adoc" => {
            let text = arg_str(args, "text").ok_or("text がありません")?.to_string();
            writer.update(cx, |w, cx| {
                let r = w.part_set_adoc(&text);
                cx.notify();
                r
            })?;
            Ok(Value::Nil)
        }
        "save" => {
            let path = arg_str(args, "path").map(std::path::PathBuf::from);
            let p = writer.update(cx, |w, cx| {
                let r = w.part_save(path.as_deref());
                cx.notify();
                r
            })?;
            Ok(Value::Str(p.display().to_string()))
        }
        "get_warnings" => Ok(Value::Array(writer.read(cx).part_warnings().into_iter().map(Value::Str).collect())),
        // The block API of officework.app.doc (outline, blocks, find_blocks, replace_blocks,
        // insert_blocks, delete_blocks, format_blocks, fields, fill): the program sends the
        // line the writer's socket takes and gets its answer. Only these commands go through;
        // saving and the rest have methods of their own
        "rpc" => {
            let line = arg_str(args, "line").ok_or("line がありません")?.to_string();
            let cmd = ops::Jobj::parse(&line).and_then(|o| o.str("cmd")).ok_or("cmd がありません")?;
            const ALLOWED: [&str; 13] = [
                "outline", "read_blocks", "find", "replace_blocks", "insert_blocks", "delete_blocks", "format_blocks",
                "fields", "fill_fields", "adoc", "status", "text", "cursor_block",
            ];
            if !ALLOWED.contains(&cmd.as_str()) {
                return Err(format!("{cmd} は文書の部品から呼べません"));
            }
            // What the program wrote itself is not reported back to it
            let answer = writer.update(cx, |w, cx| {
                let a = w.part_rpc(&line);
                cx.notify();
                a
            });
            Ok(Value::Str(answer))
        }
        other => Err(format!("{other} は文書の部品にありません")),
    }
}

/// The cells `range` (the used range when None) as the bytes of an Arrow
/// IPC stream
fn read_df(c: &mut Calc, range: Option<&str>, header: bool) -> Result<Vec<u8>, String> {
    let si = c.active();
    let d1904 = c.book().date1904;
    let sh = &c.book().sheets[si];
    let (a, b) = match range {
        Some(r) => {
            let mut it = r.split(':');
            let a = it.next().and_then(book::Pos::parse).ok_or_else(|| format!("範囲「{r}」が読めません"))?;
            let b = match it.next() {
                Some(t) => book::Pos::parse(t).ok_or_else(|| format!("範囲「{r}」が読めません"))?,
                None => a,
            };
            (book::Pos::new(a.row.min(b.row), a.col.min(b.col)), book::Pos::new(a.row.max(b.row), a.col.max(b.col)))
        }
        None => {
            let (rows, cols) = sh.extent();
            (book::Pos::new(0, 0), book::Pos::new(rows.saturating_sub(1), cols.saturating_sub(1)))
        }
    };
    pivot::arrow::to_ipc(&pivot::arrow::read(sh, a, b, header, d1904))
}

/// Writes the table in the IPC bytes at `at`, as `set` writes: one undo
/// step, formats kept, the sheet recalculated once. Returns (rows, columns).
fn write_df(c: &mut Calc, at: &str, header: bool, bytes: &[u8]) -> Result<(u32, u32), String> {
    let origin = book::Pos::parse(at.split(':').next().unwrap_or(at)).ok_or_else(|| format!("位置「{at}」が読めません"))?;
    let frame = pivot::arrow::from_ipc(bytes)?;
    let si = c.active();
    if c.book().sheets[si].protected {
        return Err("シートが保護されています".into());
    }
    c.settle();
    c.mark_once();
    let d1904 = c.book().date1904;
    let (rows, cols) = pivot::arrow::write(&mut c.book_mut().sheets[si], &frame, origin, header, d1904)?;
    book::calc::recalc_book(c.book_mut(), si);
    c.mark_dirty();
    c.wrote((rows * cols) as usize);
    Ok((rows, cols))
}
