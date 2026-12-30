//! The API for driving calc remotely from Python (aiseed-office).
//!
//! It points the xlwings style of working in Jupyter (Book / Range / .value / DataFrame) at a
//! **running calc**. The owner asked for this on 2026-08-08, as a separate piece of work that
//! came out of the Qiita article. JSON goes over the Unix socket
//! `$XDG_RUNTIME_DIR/officework/calc.sock`, one line at a time. **Inside this machine only**
//! (no TCP port is opened; native first).
//!
//! Thread rules: the socket thread never touches the state. It queues the requests, and the
//! GPUI side handles them on the main thread every 30ms and sends the answers back (the same
//! "touch it on the main thread" rule the editor side follows).
//!
//! **The meaning of the commands moved to ops** (DESIGN "one wording for operations", step A,
//! 2026-08-12). What stays here is what only calc has: the socket and its polling (gpui), the
//! Host implementation (undo checkpoints, the status bar, matching row heights), and
//! ribbon / ui_state for inspection.

use crate::*;
use ops::{Host, J, Jobj};

/// 口を開く。聞き取りのスレッドを立て、メインスレッドに 30ms の汲み取りを付ける。
/// ソケットは unix だけ(Windows には無い)。印は関数のすぐ上に置く
#[cfg(unix)]
pub(crate) fn start(view: gpui::Entity<Calc>, cx: &mut gpui::App) {
    // **ソケットの世話は ops に1本**(2026-08-19)。writer も同じ物を使います
    let queue = ops::queue();
    // A failed listen (another app runs) still leaves the macro sockets to answer
    let _ = ops::listen("calc", queue.clone());
    // 30ms ごとに溜まった要求をメインスレッドで捌く
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(30))
                .await;
            let reqs: Vec<ops::Req> = std::mem::take(&mut *queue.lock().expect("受け口の錠"));
            if reqs.is_empty() {
                continue;
            }
            view.update(cx, |calc, cx| {
                for req in reqs {
                    let resp = match req.scope.as_deref() {
                        None => ops::handle(calc, &req.line),
                        // A macro socket: only the macro's own book, only the allowed commands
                        Some(sc) => match ops::macro_gate(sc, &req.line) {
                            Err(e) => e,
                            Ok(()) if sc.tab != calc.tab_id => {
                                ops::err("the document of this macro is closed")
                            }
                            Ok(()) => ops::handle(calc, &req.line),
                        },
                    };
                    // 「押す」(press)は受け口では受けるだけで、ここで実行する
                    // (run_cmd は画面の文脈 cx が要る)
                    if let Some(id) = calc.press.take() {
                        calc.run_pressed(&id, cx);
                    }
                    let _ = req.reply.send(resp);
                }
                cx.notify();
            });

        }
    })
    .detach();
}

/// 1要求を捌く(メインスレッド)。答えは JSON 1行。
/// 意味は ops::handle — この包みは試験の呼び出し(署名に cx)を変えないため
#[cfg(test)]
pub(crate) fn handle(calc: &mut Calc, line: &str, _cx: &mut Context<Calc>) -> String {
    ops::handle(calc, line)
}

/// The implementation of "what the running app needs". The parts that cannot be split out are
/// listed here by name: undo checkpoints, the status bar, matching row heights, and inspecting
/// the screen. Everything else lives in ops.
impl Host for Calc {
    fn app(&self) -> &'static str {
        "calc"
    }
    fn book(&self) -> &book::Book {
        &self.book
    }
    fn book_mut(&mut self) -> &mut book::Book {
        &mut self.book
    }
    fn active(&self) -> usize {
        self.active
    }
    fn path(&self) -> Option<&std::path::Path> {
        self.path.as_deref()
    }

    fn settle(&mut self) {
        self.commit();
    }
    fn dirty(&self) -> bool {
        self.dirty
    }
    fn damaged(&self) -> Vec<String> {
        self.damaged_parts()
    }
    fn mark_dirty(&mut self) {
        self.dirty = true;
    }
    fn mark_once(&mut self) {
        // 手続きの最中は節目を作らない(手続きの頭で1つ置いてある) —
        // 何回書いても Ctrl+Z 一回で手続きの前に戻る
        if !self.rpc_batch {
            self.checkpoint();
        }
    }
    fn after_write(&mut self, si: usize, written: &[Pos]) {
        // 見出しを書いたら行を広げる(手で打ったときと同じ扱い)。
        // いま出ているシートのときだけ — 他のシートの行は触らない
        let _ = (si, written);
    }
    fn wrote(&mut self, n: usize) {
        self.sync_input();
        self.status = ui::tf!("python_wrote_cells", n).into();
    }

    fn version(&self) -> &'static str {
        env!("CARGO_PKG_VERSION")
    }

    fn selection(&self) -> Option<(usize, Pos, Pos)> {
        let (a, b) = self.sel_rect();
        Some((self.active, a, b))
    }

    fn select(&mut self, si: usize, a: Pos, b: Pos) -> Result<(), String> {
        if !self.commit() {
            return Err(
                "打ちかけの入力が入力規則で戻されました(直すか、Esc で取り消してから)".into(),
            );
        }
        ops::Host::activate_sheet(self, si)?;
        self.cursor = a;
        self.anchor = (a != b).then_some(b);
        self.sync_input();
        Ok(())
    }

    fn activate_sheet(&mut self, si: usize) -> Result<(), String> {
        if si >= self.book.sheets.len() {
            return Err("そのシートがありません".into());
        }
        if si != self.active {
            self.switch_sheet(si);
            if self.active != si {
                // For example the half-typed entry was rejected by data validation; the
                // reason is in the status bar
                return Err(format!("{}", self.status));
            }
        }
        Ok(())
    }

    fn set_status(&mut self, text: &str) -> Result<(), String> {
        self.status = text.to_string().into();
        Ok(())
    }

    fn to_pdf(&mut self, si: usize, p: &std::path::Path) -> Result<String, String> {
        if si >= self.book.sheets.len() {
            return Err("そのシートがありません".into());
        }
        // write_pdf は self.active のシートを出す — 一時的に差し替えて戻す
        // (画面の場所は動かさない。結果は status の文言で返す)
        let prev = self.active;
        self.active = si;
        let written = self.write_pdf(p);
        self.active = prev;
        if written {
            Ok(format!("{}", self.status))
        } else {
            Err(format!("{}", self.status))
        }
    }

    fn book_to_pdf(&mut self, p: &std::path::Path) -> Result<String, String> {
        let note = Calc::write_book_pdf(self, p)?;
        self.status = note.clone().into();
        Ok(note)
    }

    fn copy_sheet(&mut self, si: usize, name: Option<&str>) -> Result<String, String> {
        let n = self.copy_sheet_at(si, name)?;
        self.status = ui::tf!("created_2", n).into();
        Ok(n)
    }

    fn delete_sheet(&mut self, si: usize) -> Result<String, String> {
        let n = self.delete_sheet_at(si)?;
        self.status =
            ui::tf!("deleted_sheet", n).into();
        Ok(n)
    }

    fn get_freeze(&mut self, si: usize) -> Result<(u32, u32), String> {
        if si >= self.book.sheets.len() {
            return Err("そのシートがありません".into());
        }
        self.remember_ui(); // sheet_ui をシート数まで育て、いまの画面の固定を写す
        Ok(self
            .sheet_ui
            .get(si)
            .and_then(|u| u.2)
            .map(|p| (p.row, p.col))
            .unwrap_or((0, 0)))
    }

    fn set_freeze(&mut self, si: usize, rows: u32, cols: u32) -> Result<(), String> {
        if si >= self.book.sheets.len() {
            return Err("そのシートがありません".into());
        }
        self.remember_ui();
        let f = (rows > 0 || cols > 0).then_some(Pos::new(rows, cols));
        self.sheet_ui[si].2 = f;
        if si == self.active {
            self.frozen = f;
        }
        self.dirty = true; // 保存の直前に freeze_into_book がモデルへ写す
        Ok(())
    }

    fn set_sheet_hidden(&mut self, si: usize, hidden: bool) -> Result<(), String> {
        Calc::set_sheet_hidden(self, si, hidden)
    }

    fn autofit(&mut self, si: usize, a: Pos, b: Pos, col: bool) -> Result<usize, String> {
        if si >= self.book.sheets.len() {
            return Err("そのシートがありません".into());
        }
        // 測りはいま出ているシートの列幅を見る(折り返しの行高)ので、
        // 別のシートを合わせるときは一時的に差し替えて戻す
        let prev = self.active;
        self.active = si;
        let n = self.autofit_at(a, b, col);
        self.active = prev;
        self.status = if col {
            ui::tf!("fitted_columns_contents_ctrl", n).into()
        } else {
            ui::tf!("fitted_rows_contents_ctrl", n).into()
        };
        Ok(n)
    }

    fn new_book(&mut self) -> Result<(), String> {
        if Calc::new_book(self) {
            Ok(())
        } else {
            Err(format!("{}", self.status))
        }
    }
    fn open(&mut self, p: &std::path::Path) -> Result<(), String> {
        Calc::open(self, p.to_path_buf());
        // CSV は道を持たずに開く(io.rs の open_csv)。開けたかは
        // シート名(=ファイル名)で見る
        let csv_ok = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv"))
            && self.path.is_none()
            && p.file_stem().is_some_and(|s| self.book.sheets[0].name == s.to_string_lossy());
        if self.path.as_deref() != Some(p) && !csv_ok {
            return Err(ui::tf!("cant_open", self.status));
        }
        Ok(())
    }
    fn save(&mut self, p: std::path::PathBuf) -> Result<(), String> {
        // **拾い集めたブックで元のファイルを上書きしない**(2026-08-22)。
        // 画面の「保存」だけを塞いでも、こちらの口が空いていたら同じ事故が
        // 起きます。別の名前でなら書けます
        if ops::guards(&self.damaged, &p) {
            return Err(ui::t!("damaged_no_overwrite").to_string());
        }
        // Nobody may be in front of the window: the caller is told, and no question is left open
        if self.changed_outside(&p) {
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
            return Err(ui::tf!("changed_outside_not_saved", name).to_string());
        }
        if self.save_to(p) { Ok(()) } else { Err(self.status.to_string()) }
    }
    fn allow_overwrite(&mut self, p: &std::path::Path) {
        self.allow_file_now(p);
    }

    fn close_book(&mut self) -> Result<(), String> {
        // アプリは常にブックを1つ持つ造りなので、「閉じる」は**新しい空の
        // ブックに戻る**こと(窓は閉じない — 起動も終了も人の物)
        if Calc::new_book(self) {
            self.status = ui::t!("workbook_closed_now_new").into();
            Ok(())
        } else {
            Err(format!("{}", self.status))
        }
    }

    fn extra(&mut self, cmd: &str, _o: &Jobj) -> Option<String> {
        match cmd {
            // The format the workbook uses (the name in its head; null when it names none and
            // it uses the `標準` of its folder), the file it is read from, and whether this
            // kind of workbook has a format at all (a `.sheet.adoc` only)
            "format" => {
                let shown = |v: &Option<String>| v.as_ref().map(|s| J::S(s.clone()).to_json()).unwrap_or_else(|| "null".into());
                let file = self.fmt_file().map(|p| p.display().to_string());
                Some(format!(
                    "{{\"ok\":true,\"format\":{},\"file\":{},\"supported\":{}}}",
                    shown(&self.book.format),
                    shown(&file),
                    self.fmt_is_text_book()
                ))
            }
            // Switches the format (`標準` or an empty name: no name). One step of Ctrl+Z
            "set_format" => {
                let name = _o.str("name")?;
                if !self.fmt_is_text_book() {
                    return Some(ops::err("書式を選べるのは、.sheet.adoc で保存したブックだけです"));
                }
                let want = typeset::booktmpl::clean_format_name(Some(&name));
                let dir = self.fmt_dir()?;
                if want.is_some() && typeset::booktmpl::find_named(&dir, want.as_deref()).is_none() {
                    return Some(ops::err(&format!("このフォルダーに「{name}」という書式のファイルがありません")));
                }
                self.fmt_choose(&name);
                Some("{\"ok\":true}".into())
            }
            // The formats of the folder of the workbook, `標準` first
            "formats" => {
                let Some(dir) = self.fmt_dir().filter(|_| self.fmt_is_text_book()) else {
                    return Some(ops::err("書式の一覧は、保存した .sheet.adoc のブックだけにあります"));
                };
                let names = J::A(typeset::booktmpl::format_names(&dir).into_iter().map(J::S).collect());
                Some(format!("{{\"ok\":true,\"formats\":{}}}", names.to_json()))
            }
            // Copies the format in use to a new name of the folder (the workbook keeps its own
            // format; set_format switches to the copy), as officework.doc.copy_format does
            "copy_format" => {
                let name = _o.str("name")?;
                let Some(dir) = self.fmt_dir().filter(|_| self.fmt_is_text_book()) else {
                    return Some(ops::err("書式を写せるのは、保存した .sheet.adoc のブックだけです"));
                };
                match typeset::booktmpl::copy_format(&self.book, &dir, name.trim()) {
                    Ok(at) => Some(format!("{{\"ok\":true,\"file\":{}}}", J::S(at.display().to_string()).to_json())),
                    Err(e) => Some(ops::err(&e)),
                }
            }
            // --- 画面の点検用(tools/ribbon_sweep.py・ribbon_press.py が使う)---
            // **リボンのボタンを id で押す**(2026-09-09)。Mac では画面のクリックを
            // 外から送れない(補助アクセスが要る)ので、受け口から押す。実行は
            // 受け口の処理の後(`start` の中)で、画面の文脈を持つ所が行う
            "press" => {
                let id = _o.str("id")?;
                // 表の画面で押せるボタンだけ(灰色の物は画面と同じく断る)。
                // タイトルバーの4つはリボンの表に無いので、別に見る
                let present = face::tabs::TITLEBAR.contains(&id.as_str())
                    // Every button, also the ones the ribbon settings file
                    // hides: hiding takes a button off the ribbon, not away
                    || face::ribbon::base().iter()
                        .flat_map(|t| t.cmds.iter())
                        .any(|c| c.id == id && c.ready && c.apps.sheet);
                // The answers of the warning window, only while it asks a question
                // (a macro socket has no `press`: it is not in `ops::MACRO_VERBS`)
                if (id == "msg-yes" || id == "msg-no") && self.msg_yes.is_none() {
                    return Some(ops::err("no question is open"));
                }
                if !present
                    && id != "escape"
                    && id != "msg-yes"
                    && id != "msg-no"
                    && id != ui::notice::TRUST_ID
                    && id != ui::notice::CLOSE_ID
                    && !id.starts_with("md:")
                    && !id.starts_with("pick:")
                {
                    return Some(ops::err(&format!("no such ready button on the sheet: {id}")));
                }
                self.press = Some(id);
                Some("{\"ok\":true}".into())
            }
            // **Keystrokes as the keyboard sends them** (XTEST keys do not reach the app in a
            // nested display). `keys` takes GPUI keystroke syntax separated by spaces ("a",
            // "enter", "shift-enter", "ctrl-left", "f2"); `type` takes plain text, one
            // keystroke per character. `start_udf_watch` pumps them within 30 ms through the
            // window's key dispatch, so key bindings and the text input handler see what a
            // user would send; `ui_state` says `keys_pending` until they are done
            "keys" => {
                let list = _o.str("keys")?;
                let mut ks = Vec::new();
                for w in list.split_whitespace() {
                    match gpui::Keystroke::parse(w) {
                        Ok(k) => ks.push(k),
                        Err(_) => return Some(ops::err(&format!("bad keystroke: {w}"))),
                    }
                }
                self.keys = Some(ks);
                self.keys_busy = true;
                Some("{\"ok\":true}".into())
            }
            "type" => {
                let text = _o.str("text")?;
                let mut ks = Vec::new();
                for c in text.chars() {
                    let k = match c {
                        '\n' => gpui::Keystroke::parse("enter"),
                        '\t' => gpui::Keystroke::parse("tab"),
                        ' ' => gpui::Keystroke::parse("space"),
                        _ => Ok(gpui::Keystroke {
                            modifiers: gpui::Modifiers::none(),
                            key: c.to_lowercase().to_string(),
                            key_char: Some(c.to_string()),
                        }),
                    };
                    match k {
                        Ok(k) => ks.push(k),
                        Err(_) => return Some(ops::err("bad character")),
                    }
                }
                self.keys = Some(ks);
                self.keys_busy = true;
                Some("{\"ok\":true}".into())
            }
            // **Press a row of the advanced settings by its id** (2026-09-24),
            // for the same reason as `press`: clicks cannot be sent from
            // outside on the Mac. An empty id only shows the page
            "option" => {
                let id = _o.str("id").unwrap_or_default();
                self.press = Some(format!("opt:{id}"));
                Some("{\"ok\":true}".into())
            }
            // Opens the submenu `bp-style` or `bp-color` of the open Borders menu (hovering
            // cannot be sent from outside); anything else closes the submenu
            "border_sub" => {
                let id = _o.str("id").unwrap_or_default();
                self.border_sub = ["bp-style", "bp-color"].into_iter().find(|k| *k == id);
                Some("{\"ok\":true}".into())
            }
            // いまのリボンの段と、押せるボタンの窓の中での場所。
            // **画素を見比べずに位置を検算する**ためにここから読む
            "ribbon" => {
                let boxes: Vec<String> = self
                    .btn_box
                    .borrow()
                    .iter()
                    .map(|(id, (x, y, w, h))| {
                        format!(
                            "{{\"id\":{},\"x\":{x},\"y\":{y},\"w\":{w},\"h\":{h}}}",
                            J::S((*id).to_string()).to_json()
                        )
                    })
                    .collect();
                let (px, py, pw, ph) = self.pane_box.get();
                Some(format!(
                    "{{\"ok\":true,\"tab\":{},\"pane\":[{px},{py},{pw},{ph}],\"boxes\":[{}]}}",
                    self.tab,
                    boxes.join(",")
                ))
            }
            // いま何が開いているか。押した結果を**中身で**確かめる
            "ui_state" => {
                let pick_at = match self.pick.as_ref() {
                    Some((v, (x, y))) => format!("{{\"n\":{},\"x\":{x},\"y\":{y}}}", v.len()),
                    None => "null".into(),
                };
                let open: Vec<&str> = [
                    ("menu", self.menu_at.is_some()),
                    ("fmt_panel", self.fmt_panel.is_some()),
                    ("border_pal", self.border_pal.is_some()),
                    ("prompt", self.prompt.is_some()),
                    ("dv_dlg", self.dv_dlg.is_some()),
                    ("form", self.form.is_some()),
                    ("sort_dlg", self.sort_dlg.is_some()),
                    ("fn_dlg", self.fn_dlg.is_some()),
                    ("filter_panel", self.filter_panel.is_some()),
                    ("slicer", !self.slicers.is_empty()),
                    ("key_hint", self.key_hint.is_some()),
                    ("name_edit", self.name_edit.is_some()),
                    ("quit_ask", self.quit_ask),
                    ("macros", self.macro_dlg.is_some()),
                    ("shape_sel", self.shape_sel.is_some()),
                    ("msg_box", self.msg_box.is_some()),
                ]
                .iter()
                .filter(|(_, on)| *on)
                .map(|(k, _)| *k)
                .collect();
                // 切り替えの類は **open と分ける** — 混ぜると点検の道具が
                // 「開いたから Esc で閉じろ」と誤判定する
                let toggles = format!(
                    "[{},{},{},{},{},{},{},{}]",
                    self.show_formulas,
                    self.show_formula_bar,
                    self.show_zeros,
                    self.gridlines,
                    self.show_headers,
                    self.dark,
                    self.zoom,
                    self.ui_scale
                );
                // What a typing check needs: typed-over (armed) or caret editing, the editor
                // text and caret, and the open pick list
                let edit = format!(
                    "{{\"armed\":{},\"changed\":{},\"text\":{},\"caret\":{},\"pick_kind\":{},\"pick_sel\":{},\"pick_kbd\":{},\"pick_items\":{}}}",
                    self.edit_armed,
                    self.editing(),
                    J::S(self.input.text().to_string()).to_json(),
                    self.input.cursor(),
                    J::S(self.pick_kind.to_string()).to_json(),
                    self.pick_sel,
                    self.pick_kbd,
                    J::A(
                        self.pick
                            .as_ref()
                            .map(|(v, _)| v.iter().map(|(l, _)| J::S(l.clone())).collect())
                            .unwrap_or_default()
                    )
                    .to_json()
                );
                Some(format!(
                    "{{\"ok\":true,\"keys_pending\":{},\"edit\":{edit},\"tab\":{},\"right_open\":{},\"right_face\":{},\"left_open\":{},\"cur\":{},\"pick\":{},\"open\":{},\"toggles\":{toggles},\"status\":{},\"dirty\":{},\"edits\":{},\"macro\":{},\"msg\":{}}}",
                    self.keys_busy,
                    self.tab,
                    // **パネルの姿も出す**(2026-08-19)。無いと、点検の道具は
                    // 右パネルが開いたかどうかを絵から当てるしかなく、
                    // 実際に外して別の物を開いた
                    self.right_open,
                    self.right_face,
                    self.left_open,
                    // いまのセル。**点検の道具が「押した所に当たったか」を
                    // 確かめられるようにする** — 当たっていない打鍵を
                    // 「効かない鍵」と数えた(2026-08-10)
                    J::S(self.cursor.a1()).to_json(),
                    pick_at,
                    J::A(open.iter().map(|s| J::S(s.to_string())).collect()).to_json(),
                    J::S(self.status.to_string()).to_json(),
                    self.dirty,
                    self.edits,
                    self.macro_dlg.as_ref().map(|d| d.state_json()).unwrap_or_else(|| "null".into()),
                    // The warning window: its text, and whether it asks a question (Yes / No)
                    match &self.msg_box {
                        Some(t) => format!(
                            "{{\"text\":{},\"yes_no\":{}}}",
                            J::S(t.clone()).to_json(),
                            self.msg_yes.is_some()
                        ),
                        None => "null".into(),
                    }
                ))
            }
            _ => None,
        }
    }
}
