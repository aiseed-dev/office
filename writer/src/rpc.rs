//! **writer の受け口**(2026-08-19 発注者「calc が rpc に対応しているので
//! あれば、writer でも使えるようにして」)。
//!
//! calc と同じ形です。`$XDG_RUNTIME_DIR/officework/writer.sock` に JSON を
//! 1行送ると、JSON を1行返します。ソケットの世話は [`ops::listen`] に1本
//! あるので、ここは*意味だけ*を持ちます。
//!
//! *表の口とは動詞が違います。* 表はセルを読み書きしますが、文書は本文と
//! 記入欄です。同じ名前の動詞(`ping` `status` `open` `save` `end`)は
//! 同じ意味にしてあります。
//!
//! ....
//! {"cmd":"ping"}            → {"ok":true,"app":"writer","version":"…"}
//! {"cmd":"status"}          → 開いている物と書きかけの有無
//! {"cmd":"text"}            → 本文(平文)
//! {"cmd":"set_text","text":"…"} → 本文を差し替える
//! {"cmd":"fields"}          → 記入欄の名前の一覧
//! {"cmd":"fill_one","name":"氏名","value":"山田"} → 差し込みの穴(`{{氏名}}`)に入れる
//! {"cmd":"fill_field","name":"氏名","value":"山田"} → 名前の付いた記入欄に入れる
//! {"cmd":"open","path":"…"} / {"cmd":"save","path":"…"}
//! {"cmd":"to_pdf","path":"…"}
//! {"cmd":"print","printer":"…","copies":1}
//! {"cmd":"set_style","id":"Text_20_body","space_after":20,"align":"center","size":14,"bold":true,"color":"112233","tab":300,"tab_kind":"right","border":true,"kinsoku":true} → change what a named style of the document states (the keys that are not given stay)
//! {"cmd":"drawings"}       → the pictures, text boxes and shapes that stand on paragraphs (index, kind, place and size in mm, text)
//! {"cmd":"edit_drawing","index":0,"x_mm":50,"y_mm":70,"w_mm":60,"h_mm":15,"text":"…"} → move, resize or change the text of one (the keys that are not given stay)
//! {"cmd":"delete_drawing","index":0} → delete one
//! {"cmd":"drawing_boxes"}  → where each of them is drawn (anchored, in the line, and the shapes of groups): the kind, the page, the place and size in mm on the page, and the middle in px of the edit area (what the mouse takes)
//! {"cmd":"drag","from_x":0,"from_y":0,"to_x":0,"to_y":0} → press, move and let go the mouse in the edit area (px), through the code the mouse calls: a drawing under the first point is picked and carried to the second
//! {"cmd":"delete_picked"}  → the Delete key on the picked drawing
//! {"cmd":"select","from":0,"to":4} → select the body text from one character to another (counted in characters) and show it
//! ....
//!
//! **任意のコードを走らせる動詞は置きません**(calc の口と同じ決め)。

use crate::*;

/// A macro that began a group and never ended it (it died) lets go after this long
pub(crate) const MACRO_BATCH_LIMIT_SECS: u64 = 120;

/// ソケットを開いて要求を主スレッドへ流す。**Windows ではソケットを作らない**
/// (2026-08-20 発注者)ので、ここだけが `#[cfg(unix)]`。捌き手 [`handle`] は
/// OS を問わず組む(エージェントのパネルが直に呼ぶ)
#[cfg(unix)]
pub(crate) fn start(view: gpui::Entity<Writer>, cx: &mut gpui::App) {
    let queue = ops::queue();
    // A failed listen (another app runs) still leaves the macro sockets to answer
    let _ = ops::listen("writer", queue.clone());
    // 30ms ごとに溜まった要求を主スレッドで捌く(calc と同じ刻み)
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(30))
                .await;
            let reqs: Vec<ops::Req> = std::mem::take(&mut *queue.lock().expect("受け口の錠"));
            if reqs.is_empty() {
                continue;
            }
            view.update(cx, |w, cx| {
                for req in reqs {
                    let resp = match req.scope.as_deref() {
                        None => handle(w, &req.line),
                        // A macro socket: only the macro's own document, only the allowed commands
                        Some(sc) => match ops::macro_gate(sc, &req.line) {
                            Err(e) => e,
                            Ok(()) if sc.tab != w.tab_id => {
                                ops::err("the document of this macro is closed")
                            }
                            Ok(()) => handle(w, &req.line),
                        },
                    };
                    // 「押す」(press)はここで実行する(run_cmd は画面の文脈が要る)
                    if let Some(id) = w.press.take() {
                        w.run_pressed(&id, cx);
                    }
                    let _ = req.reply.send(resp);
                }
                cx.notify();
            });
        }
    })
    .detach();
}

impl Writer {
    /// What the API's `press` does with an id: Esc, a part of the macros dialog
    /// (`md:`), or a ribbon button
    pub fn run_pressed(&mut self, id: &str, cx: &mut Context<Self>) {
        if id == "escape" {
            self.cancel_now(cx)
        } else if id == "msg-yes" || id == "msg-no" {
            self.answer_msg(id == "msg-yes");
            cx.notify();
        } else if id == "msg-ok" {
            self.close_msg();
            cx.notify();
        } else if id == "notice-ok" {
            self.file_notice = None;
            cx.notify();
        } else if id == ui::notice::TRUST_ID {
            self.trust_open_folder(cx)
        } else if id == ui::notice::CLOSE_ID {
            self.close_folder_notice();
            cx.notify();
        } else if id.starts_with("md:") {
            self.macro_drive(id, cx)
        } else {
            self.run_cmd(id, cx)
        }
    }
}

fn ok(body: &str) -> String {
    if body.is_empty() {
        "{\"ok\":true}".into()
    } else {
        format!("{{\"ok\":true,{body}}}")
    }
}

/// 字を JSON の文字列にする
fn q(s: &str) -> String {
    format!("\"{}\"", ops::jesc(s))
}

/// `from` と `to`(両端を含む)。`to` を省けば `from` だけの1つ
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

/// 読んだ時の照合の字。`stamps` に "a1b2c3d4,…" と並べる(JSON を浅く保つため)
fn stamps_of(o: &ops::Jobj) -> Option<Vec<String>> {
    o.str("stamps").filter(|s| !s.trim().is_empty()).map(|s| s.split(',').map(|x| x.trim().to_string()).collect())
}

/// 1要求を捌く(主スレッド)。答えは JSON 1行。
pub fn handle(w: &mut Writer, line: &str) -> String {
    // **受け口の要求は、それぞれが1つの操作。** 控え(checkpoint)は「この一手では
    // もう控えた」の印(acted)が立っていると取らない。印はキーやボタンの操作の
    // 始めに戻るが、受け口には戻す所が無く、前の操作の印が残ったままだと
    // 書き替えが Ctrl+Z で戻らなかった(2026-09-05、実機で見つけた)
    // Inside a macro run (`macro_begin` … `macro_end`) the first edit takes the
    // checkpoint and the rest of the run joins it, so the flag stays
    if w.macro_batch.is_some_and(|t| t.elapsed() > std::time::Duration::from_secs(MACRO_BATCH_LIMIT_SECS)) {
        w.macro_batch = None;
    }
    if w.macro_batch.is_none() {
        w.acted = false;
    }
    let Some(o) = ops::Jobj::parse(line) else { return ops::err("JSON が読めません") };
    let Some(cmd) = o.str("cmd") else { return ops::err("cmd がありません") };
    // In the split view the document is the file's text, one paragraph a
    // line: block edits would put a table or a heading into it that saving
    // the text drops. The text is changed with set_text
    if w.code.is_some() && matches!(cmd.as_str(), "replace_blocks" | "insert_blocks" | "delete_blocks") {
        return ops::err("コードの画面では、ブロックは直せません。set_text で字を直してください");
    }
    // A docx shown only is not changed from the socket either
    if w.view_only
        && matches!(
            cmd.as_str(),
            "set_text" | "set_format" | "set_style" | "fill_field" | "fill_one" | "fill_fields" | "replace_blocks" | "insert_blocks" | "format_blocks"
                | "delete_blocks" | "save" | "edit_drawing" | "delete_drawing" | "drag"
                | "delete_picked"
        )
    {
        return ops::err(w.protection_message());
    }
    // The same while a display mode that only shows the document is on
    if w.review_locked()
        && matches!(
            cmd.as_str(),
            "set_text" | "set_format" | "set_style" | "fill_field" | "fill_one" | "fill_fields" | "replace_blocks" | "insert_blocks" | "format_blocks"
                | "delete_blocks" | "edit_drawing" | "delete_drawing" | "drag"
                | "delete_picked"
        )
    {
        return ops::err(w.protection_message());
    }
    match cmd.as_str() {
        // Choose an item of a list the ribbon opened (the way a click on it
        // would), for checking: {"cmd":"choose","list":"review-accept","key":"all"}
        "choose" => {
            let (Some(list), Some(key)) = (o.str("list"), o.str("key")) else {
                return ops::err("list と key がありません");
            };
            w.choose_list_for_check(&list, &key);
            ok("")
        }
        "ping" => ok(&format!("\"app\":\"writer\",\"version\":{}", q(env!("CARGO_PKG_VERSION")))),
        // **リボンのボタンを id で押す**(2026-09-09。calc と同じ)。実行は受け口の
        // 処理の後で、画面の文脈を持つ所が行う
        "press" => match o.str("id") {
            Some(id) => {
                // 文書の画面で押せるボタンだけ(灰色の物は画面と同じく断る)。
                // タイトルバーの4つはリボンの表に無いので、別に見る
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
        },
        // What is open right now (for checking). The status bar text, plus the dialogs
        // and panels that are open
        "ui_state" => {
            // 開いている物の名前(点検の道具が「押して何かが起きた」を見る)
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
        "status" => {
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
        // The number of the block the caret is in (for a caret in a table or outside the body, the
        // last block), so that a program can put a block in at the caret with `insert_blocks`
        "cursor_block" => {
            let range = w.doc.para_range(w.ed.cursor()..w.ed.cursor());
            let block = if w.target == Target::Body && range.start < range.end {
                w.doc.blocks.iter().enumerate().filter(|(_, b)| matches!(b, typeset::Block::Para(_))).nth(range.start).map(|(i, _)| i)
            } else {
                None
            };
            let n = w.doc.blocks.len();
            ok(&format!("\"block\":{},\"blocks\":{n}", block.unwrap_or(n.saturating_sub(1))))
        }
        // **本文を読む。** いま見ている文書の分だけ(何枚目かは status)
        "text" => ok(&format!("\"text\":{}", q(&w.doc.body_text()))),
        // Put the caret and the selection in the body, as a click and a drag
        // would. Counted in characters, as Python counts a str. A check of
        // the screen needs it: the caret, the selection and the IME are
        // drawn over the page pictures (2026-09-27)
        "select" => {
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
        "set_text" => {
            let Some(t) = o.str("text") else { return ops::err("text がありません") };
            one_step(w, |w| {
                w.doc.set_body_text(&t);
                Ok(String::new())
            })
        }
        // 記入欄(様式の穴)の名前
        "fields" => {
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
        // **差し込みの穴(`{{member}}`)の名前**(2026-08-21 の C-2)。
        //
        // `fields` とは別の仕組みです。あちらは文書に埋め込んだ記入欄
        // (Word の入力コントロール)で、こちらは本文に書いた `{{member}}` です。
        // 道具の側で「その名前があるか」を先に見られないと、`fill_one` の
        // 結果から可否が読めません(`unknown` は*渡さなかった残りの穴*で、
        // 渡した名前が入ったかどうかではないため)。
        //
        // **文書は変えません。** 空のデータで通して、埋まらなかった名前を
        // 集めるだけです。埋まらない穴はそのまま残る作りなので、これで
        // 全部の名前が出ます。返ってきた文書は捨てます
        "merge_fields" => {
            let (_, rep) = typeset::fill::fill(&w.doc, &typeset::fill::Data::new());
            let name: Vec<String> = rep.unknown.iter().map(|n| q(n)).collect();
            ok(&format!("\"merge_fields\":[{}]", name.join(",")))
        }
        // **名前の付いた記入欄(w:sdt)に入れる。** `fill_one` は本文の
        // `{{名前}}` の穴で、こちらは Word の入力コントロールです。
        // 返りは書いた欄の数。0 ならその名前の欄が無い
        "fill_field" => {
            let (Some(name), Some(value)) = (o.str("name"), o.str("value")) else {
                return ops::err("name と value が要ります");
            };
            one_step(w, |w| match fill_named(&mut w.doc, &name, &value) {
                0 => Err(format!("記入欄「{name}」が見つかりません")),
                n => Ok(format!("\"filled\":{n}")),
            })
        }
        // **1つの記入欄に入れる。** まとめて入れる形は、値の並びを浅い
        // JSON で運べないので、呼ぶ側が繰り返します(道具の側で回す)
        "fill_one" => {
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
        "open" => {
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
        "save" => {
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
        // Change what a named style states (`StyleInfo::look` and `para`); the paragraphs
        // that stand on it follow, on the screen and in the file saved
        "set_style" => {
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
        "to_pdf" => {
            let Some(p) = o.str("path") else { return ops::err("path がありません") };
            if w.write_pdf(std::path::Path::new(&p)) { ok("") } else { ops::err(&w.status) }
        }
        // Print the document on a printer of the operating system: the PDF of the app, sent
        // with lp. `printer` is left out for the system default; `copies` is 1 or more.
        // A failure carries the spooler's message
        "print" => {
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
        // ── ブロックの語彙(2026-09-04。docs/design/agent.ja.adoc「writer にも同じパネル」)──
        // 本文の丸ごとではなく、ブロックの番号で AsciiDoc の字を読み書きする。
        // エージェント・Python・MCP が同じ名前で呼ぶ。実体は typeset::blocks
        // The whole document as AsciiDoc (what `officework.doc` calls `adoc()`)
        "adoc" => ok(&format!("\"adoc\":{}", q(&typeset::adoc::write(&w.doc)))),
        // **A group of edits is one step of Ctrl+Z.** `macro_begin` opens it (it
        // takes no checkpoint itself: a macro that changes nothing leaves no step),
        // the first edit takes the checkpoint, and `macro_end` closes it
        "macro_begin" => {
            w.macro_batch = Some(std::time::Instant::now());
            w.acted = false;
            ok("")
        }
        "macro_end" => {
            w.macro_batch = None;
            w.acted = false;
            ok("")
        }
        // Write a copy of the document in another format (pdf, docx, odt, md, adoc)
        // through the app's own save paths. The document keeps its place, its
        // name and its unsaved mark
        "export" => {
            let Some(p) = o.str("out") else { return ops::err("out がありません") };
            match w.export_copy(PathBuf::from(&p)) {
                Ok(()) => ok(""),
                Err(e) => ops::err(&e),
            }
        }
        // The format the document uses (the name in its head; null when it names none, and
        // the document uses the `標準` of its folder), and the file it is read from
        "format" => {
            let name = w.format_name_now();
            let file = w.tmpl_path.as_ref().map(|p| p.display().to_string());
            let shown = |v: &Option<String>| v.as_ref().map(|s| q(s)).unwrap_or_else(|| "null".into());
            ok(&format!("\"format\":{},\"file\":{}", shown(&name), shown(&file)))
        }
        // Switches the format (`標準` or an empty name: no name). One step of Ctrl+Z
        "set_format" => {
            let Some(name) = o.str("name") else { return ops::err("name がありません") };
            let name = name.trim().to_string();
            let name = if name.is_empty() { crate::format_ui::STANDARD_NAME.to_string() } else { name };
            if !w.native && !w.fmt_in_text() {
                return ops::err("書式を選べるのは adoc と md の文書だけです");
            }
            w.fmt_choose(&name);
            ok("")
        }
        "outline" => {
            let items: Vec<String> = typeset::blocks::outline(&w.doc)
                .iter()
                .map(|h| format!("{{\"index\":{},\"level\":{},\"text\":{}}}", h.index, h.level, q(&h.text)))
                .collect();
            ok(&format!("\"count\":{},\"outline\":[{}]", w.doc.blocks.len(), items.join(",")))
        }
        "read_blocks" => {
            let (from, to) = match range_of(&o, w.doc.blocks.len()) {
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
        "replace_blocks" => {
            let (from, to) = match range_of(&o, w.doc.blocks.len()) {
                Ok(r) => r,
                Err(e) => return ops::err(&e),
            };
            let Some(src) = o.str("adoc") else { return ops::err("adoc がありません") };
            let stamps = stamps_of(&o);
            one_step(w, |w| {
                typeset::blocks::replace(&mut w.doc, from, to, &src, stamps.as_deref()).map(|n| format!("\"replaced\":{n}"))
            })
        }
        // The look of whole blocks: the names of `typeset::blocks::FORMAT_KEYS`, each as text
        // (an empty text takes the setting away)
        "format_blocks" => {
            let (from, to) = match range_of(&o, w.doc.blocks.len()) {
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
        "insert_blocks" => {
            let Some(at) = o.num("at") else { return ops::err("at がありません") };
            let Some(src) = o.str("adoc") else { return ops::err("adoc がありません") };
            one_step(w, |w| typeset::blocks::insert(&mut w.doc, at as usize, &src).map(|n| format!("\"inserted\":{n}")))
        }
        "delete_blocks" => {
            let (from, to) = match range_of(&o, w.doc.blocks.len()) {
                Ok(r) => r,
                Err(e) => return ops::err(&e),
            };
            let stamps = stamps_of(&o);
            one_step(w, |w| typeset::blocks::delete(&mut w.doc, from, to, stamps.as_deref()).map(|n| format!("\"deleted\":{n}")))
        }
        "drawings" => {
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
        "edit_drawing" => {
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
        "drawing_boxes" => {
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
        "drag" => {
            let (Some(fx), Some(fy), Some(tx), Some(ty)) = (o.num("from_x"), o.num("from_y"), o.num("to_x"), o.num("to_y")) else {
                return ops::err("from_x、from_y、to_x、to_y がありません(px)");
            };
            w.drag_for_check((fx as f32, fy as f32), (tx as f32, ty as f32));
            ok("")
        }
        "delete_picked" => {
            if w.drawing_delete_selected() {
                ok("")
            } else {
                ops::err("選んだ図形がありません")
            }
        }
        "delete_drawing" => {
            let Some(index) = o.num("index") else { return ops::err("index がありません") };
            drawing_step(w, |w| w.doc.delete_drawing(index as usize), index)
        }
        "find" => {
            let Some(text) = o.str("text") else { return ops::err("text がありません") };
            let hits: Vec<String> = typeset::blocks::find(&w.doc, &text)
                .iter()
                .map(|(i, around)| format!("{{\"index\":{i},\"around\":{}}}", q(around)))
                .collect();
            ok(&format!("\"hits\":[{}]", hits.join(",")))
        }
        // 記入欄をまとめて入れる。values は [[名前, 値], …]。無い名前は missing に返す
        "fill_fields" => {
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
        "end" => ok(""),
        other => ops::err(&format!("知らない動詞です: {other}")),
    }
}

/// **書き替えの1手。** 控えを取ってから直し、断ったら控えを捨てる(断った
/// 要求の控えが残ると、次の Ctrl+Z がそれを戻して見た目が変わらない)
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

/// One change of a drawing, as one step that Ctrl+Z takes back
/// `anchor`, `inline`, or `child:N` (the N-th shape of the group the number names)
fn kind_name(k: paper::BoxKind) -> String {
    match k {
        paper::BoxKind::Anchor => "anchor".into(),
        paper::BoxKind::Inline => "inline".into(),
        paper::BoxKind::Child(n) => format!("child:{n}"),
        paper::BoxKind::HeadFoot(footer, _) => (if footer { "footer" } else { "header" }).into(),
    }
}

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

impl Writer {
    /// Writes a copy of the document to `p`; the format is the extension (pdf, docx,
    /// odt, md, adoc). It goes through the same code as Save as, and then puts back
    /// what Save as changes (the place and the name of the document, its unsaved
    /// mark, the lock), so the document goes on being the file it was. A document
    /// that is only shown can be exported, but not onto its own file.
    pub(crate) fn export_copy(&mut self, p: PathBuf) -> Result<(), String> {
        if p.as_os_str().is_empty() {
            return Err("the path is empty".into());
        }
        if self.path.as_ref().is_some_and(|me| me == &p) {
            return Err("the path is the document's own file (use save)".into());
        }
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        if !["pdf", "html", "docx", "odt", "md", "adoc"].contains(&ext.as_str()) {
            return Err(format!("cannot export to .{ext} (pdf, html, docx, odt, md, adoc)"));
        }
        self.flush_target();
        let stamp = |p: &std::path::Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        let before = stamp(&p);
        if ext == "pdf" {
            self.write_pdf(&p);
        } else if ext == "html" {
            // The Web page, with the Web variant of the format when there is one
            self.write_html(&p);
        } else {
            let (path, dirty, odt_source, view_only) =
                (self.path.clone(), self.dirty, self.odt_source, self.view_only);
            let seen = self.seen.clone();
            let native = self.native;
            self.view_only = false;
            self.save_to(p.clone());
            self.view_only = view_only;
            self.path = path.clone();
            self.seen = seen;
            self.dirty = dirty;
            self.odt_source = odt_source;
            self.native = native;
            match &path {
                Some(orig) => self.acquire_lock(orig),
                None => self.release_lock(),
            }
        }
        // A file that is new or has a new time was written; otherwise the status
        // line says why not
        match stamp(&p) {
            Some(t) if Some(t) != before => Ok(()),
            _ => Err(self.status.to_string()),
        }
    }

    /// ブロックの語彙で文書を書き替えた後の整え(画面の字・書きかけの印・組み直し)
    pub(crate) fn after_block_edit(&mut self, held: crate::doc::HeldCaret) {
        self.take_text_again(held);
        self.dirty = true;
        self.lay();
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    #[cfg(unix)]
    #[gpui::test]
    fn the_rpc_reads_and_rewrites_blocks_by_number(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.native = false;
            let d = typeset::adoc::parse("= 報告\n\n== 概況\n\n受注は3件。\n\n== 予定\n\n8月に着手。\n").unwrap();
            this.set_doc(d);
            let r = crate::rpc::handle(this, r#"{"cmd":"outline"}"#);
            assert!(r.contains("\"count\":5") && r.contains("\"text\":\"予定\""), "地図が出ない: {r}");
            let r = crate::rpc::handle(this, r#"{"cmd":"read_blocks","from":2}"#);
            assert!(r.contains("\"adoc\":\"受注は3件。\\n\""), "ブロックが読めない: {r}");
            let r = crate::rpc::handle(this, r#"{"cmd":"replace_blocks","from":2,"to":2,"adoc":"受注は4件。\n\n* 外壁\n"}"#);
            assert!(r.contains("\"replaced\":2"), "書き替えられない: {r}");
            assert!(this.doc.body_text().contains("受注は4件"), "本文に無い: {}", this.doc.body_text());
            assert!(this.ed.text().contains("受注は4件"), "画面の字に無い");
            assert!(this.dirty);
            let r = crate::rpc::handle(this, r#"{"cmd":"find","text":"外壁"}"#);
            assert!(r.contains("\"index\":3"), "探せない: {r}");
            let r = crate::rpc::handle(this, r#"{"cmd":"delete_blocks","from":3,"stamps":"00000000"}"#);
            assert!(r.contains("変わっています"), "古い照合の字を断らない: {r}");
            let r = crate::rpc::handle(this, r#"{"cmd":"insert_blocks","at":99,"adoc":"x\n"}"#);
            assert!(r.contains("範囲の外"), "範囲の外を断らない: {r}");
            // Ctrl+Z 1手で戻る
            this.undo_step();
            assert!(!this.doc.body_text().contains("受注は4件"), "1手で戻らない");
            // 前の操作の印(acted)が残っていても、受け口の要求は自分の一手として控える
            this.acted = true;
            let r = crate::rpc::handle(this, r#"{"cmd":"replace_blocks","from":2,"to":2,"adoc":"受注は9件。\n"}"#);
            assert!(r.contains("\"replaced\":1"), "{r}");
            this.undo_step();
            assert!(!this.doc.body_text().contains("受注は9件"), "印が残っていると1手で戻らない");
        });
    }

    /// `cursor_block` tells the block the caret is in, so that a block can be put in after it
    #[gpui::test]
    fn the_cursor_block_is_the_block_of_the_caret(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            let d = typeset::adoc::parse("= 報告\n\n== 概況\n\n受注は3件。\n\n== 予定\n\n8月に着手。\n").unwrap();
            this.set_doc(d);
            this.ed.move_to(0, false);
            let r = crate::rpc::handle(this, r#"{"cmd":"cursor_block"}"#);
            assert!(r.contains("\"block\":0"), "{r}");
            let len = this.ed.text().len();
            this.ed.move_to(len, false);
            let r = crate::rpc::handle(this, r#"{"cmd":"cursor_block"}"#);
            assert!(r.contains("\"block\":4"), "{r}");
        });
    }

    /// **A group of edits (`macro_begin` … `macro_end`) is one step of Ctrl+Z**, a
    /// refused edit inside it does not take the group's step away, and a group
    /// that changes nothing leaves no step
    #[gpui::test]
    fn a_macro_group_is_one_undo_step(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.native = false;
            let d = typeset::adoc::parse("= 報告\n\n== 概況\n\n受注は3件。\n\n== 予定\n\n8月に着手。\n").unwrap();
            this.set_doc(d);
            let before = this.undo_stack.len();
            let first = this.doc.body_text();
            // A group that only reads
            crate::rpc::handle(this, r#"{"cmd":"macro_begin"}"#);
            crate::rpc::handle(this, r#"{"cmd":"read_blocks","from":2}"#);
            crate::rpc::handle(this, r#"{"cmd":"macro_end"}"#);
            assert_eq!(this.undo_stack.len(), before, "a macro that changes nothing leaves no step");
            // A group of edits, with a refused one in the middle
            crate::rpc::handle(this, r#"{"cmd":"macro_begin"}"#);
            let r = crate::rpc::handle(this, r#"{"cmd":"replace_blocks","from":2,"to":2,"adoc":"受注は4件。\n"}"#);
            assert!(r.contains("\"replaced\":1"), "{r}");
            let r = crate::rpc::handle(this, r#"{"cmd":"insert_blocks","at":99,"adoc":"x\n"}"#);
            assert!(r.contains("範囲の外"), "{r}");
            let r = crate::rpc::handle(this, "{\"cmd\":\"insert_blocks\",\"at\":5,\"adoc\":\"|===\\n|品目|数\\n|外壁|3\\n|===\\n\"}");
            assert!(r.contains("\"inserted\":1"), "{r}");
            let r = crate::rpc::handle(this, r#"{"cmd":"delete_blocks","from":3}"#);
            assert!(r.contains("\"deleted\":1"), "{r}");
            crate::rpc::handle(this, r#"{"cmd":"macro_end"}"#);
            assert_eq!(this.undo_stack.len(), before + 1, "the whole run is one step");
            assert!(this.doc.tables().count() == 1 && this.doc.body_text().contains("受注は4件"));
            this.undo_step();
            assert_eq!(this.doc.body_text(), first, "one Ctrl+Z takes the whole run back");
            assert_eq!(this.doc.tables().count(), 0);
            // Outside a group every request is a step of its own again
            let n = this.undo_stack.len();
            crate::rpc::handle(this, r#"{"cmd":"replace_blocks","from":2,"to":2,"adoc":"a\n"}"#);
            crate::rpc::handle(this, r#"{"cmd":"replace_blocks","from":2,"to":2,"adoc":"b\n"}"#);
            assert_eq!(this.undo_stack.len(), n + 2);
        });
    }

    /// The read verbs work in a document that is only shown; the edit verbs are
    /// refused with the protection message, and `macro_begin` is only a flag
    #[gpui::test]
    fn a_view_only_document_is_read_but_not_edited_by_the_rpc(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.native = false;
            let d = typeset::adoc::parse("= 報告\n\n== 概況\n\n受注は3件。\n").unwrap();
            this.set_doc(d);
            this.view_only = true;
            for cmd in [r#"{"cmd":"outline"}"#, r#"{"cmd":"read_blocks","from":2}"#, r#"{"cmd":"find","text":"受注"}"#, r#"{"cmd":"adoc"}"#, r#"{"cmd":"fields"}"#, r#"{"cmd":"macro_begin"}"#] {
                let r = crate::rpc::handle(this, cmd);
                assert!(r.starts_with("{\"ok\":true"), "{cmd}: {r}");
            }
            let r = crate::rpc::handle(this, r#"{"cmd":"adoc"}"#);
            assert!(r.contains("受注は3件"), "{r}");
            let msg = ops::jesc(&this.protection_message().to_string());
            for cmd in [
                r#"{"cmd":"replace_blocks","from":2,"to":2,"adoc":"x\n"}"#,
                r#"{"cmd":"insert_blocks","at":0,"adoc":"x\n"}"#,
                r#"{"cmd":"delete_blocks","from":2}"#,
                r#"{"cmd":"fill_fields","values":[["a","b"]]}"#,
            ] {
                let r = crate::rpc::handle(this, cmd);
                assert!(r.contains("\"err\"") && r.contains(&msg), "{cmd}: {r}");
            }
            assert!(this.doc.body_text().contains("受注は3件"));
        });
    }

    /// A macro's edits are recorded as tracked changes while Track changes is on,
    /// as a user's typing is, and the paragraphs it did not address are not marked
    #[gpui::test]
    fn a_macro_edit_is_a_tracked_change_when_recording_is_on(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.native = false;
            this.set_doc(typeset::adoc::parse("一行目。\n\n二行目。\n\n三行目。\n").unwrap());
            this.track = true;
            this.track_base = Some(crate::track::TrackBase::of(&this.doc));
            crate::rpc::handle(this, r#"{"cmd":"macro_begin"}"#);
            let r = crate::rpc::handle(this, r#"{"cmd":"replace_blocks","from":1,"to":1,"adoc":"二行目(改)。\n"}"#);
            assert!(r.contains("\"replaced\":1"), "{r}");
            crate::rpc::handle(this, r#"{"cmd":"macro_end"}"#);
            let out = this.doc_for_save(None);
            let xml = ooxml::write_document_xml(&out);
            assert!(xml.contains("<w:ins "), "the edit is not a tracked change: {xml}");
            assert!(this.track && this.track_base.is_some(), "recording stays on");
            // The paragraphs that were not addressed carry no change
            assert_eq!(xml.matches("<w:ins ").count(), 1, "{xml}");
            assert!(!xml.contains("一行目。</w:t></w:r><w:ins") && !xml.contains("三行目。</w:t></w:r><w:ins"), "{xml}");
        });
    }

    /// `fields` lists the values, `export` writes a copy in another format and
    /// leaves the document as it was
    #[gpui::test]
    fn the_rpc_exports_a_copy_and_the_document_stays_itself(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.native = false;
            this.set_doc(typeset::adoc::parse("= 報告\n\n本文です。\n").unwrap());
            let dir = std::env::temp_dir().join(format!("jo-export-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&dir);
            let (path, dirty) = (this.path.clone(), this.dirty);
            for ext in ["docx", "odt", "md", "adoc", "pdf"] {
                let p = dir.join(format!("copy.{ext}"));
                let r = crate::rpc::handle(this, &format!("{{\"cmd\":\"export\",\"out\":{:?}}}", p.to_string_lossy()));
                assert!(r.starts_with("{\"ok\":true"), "{ext}: {r}");
                assert!(std::fs::metadata(&p).map(|m| m.len() > 0).unwrap_or(false), "{ext} was not written");
                assert_eq!(this.path, path, "{ext}: the document kept its place");
                assert_eq!(this.dirty, dirty, "{ext}: the unsaved mark is as it was");
            }
            let r = crate::rpc::handle(this, r#"{"cmd":"export","out":"/tmp/x.exe"}"#);
            assert!(r.contains("\"err\""), "{r}");
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    /// **`select` counts characters, not bytes**, and puts the selection in
    /// the body
    #[gpui::test]
    fn the_rpc_selects_by_characters(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.native = false;
            this.set_doc(typeset::Document::plain("（計画様式１）\n研究"));
            let r = crate::rpc::handle(this, r#"{"cmd":"select","from":1,"to":5}"#);
            assert_eq!(r, "{\"ok\":true}");
            let sel = this.ed.selection();
            assert_eq!(&this.ed.text()[sel], "計画様式");
            crate::rpc::handle(this, r#"{"cmd":"select","from":99}"#);
            assert_eq!(this.ed.cursor(), this.ed.text().len(), "past the end goes to the end");
        });
    }

    /// The caret in a cell of a table: an edit that a program makes leaves the cell what it is, now
    /// and at the next key (the text being edited is the cell's, not the body's)
    #[gpui::test]
    fn an_edit_of_a_program_leaves_the_cell_of_the_caret_alone(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            let src = "前の段落 {{name}}。\n\n|===\n|品目|数\n|外壁|3\n|===\n\n後の段落。\n";
            let mut bad = Vec::new();
            for cmd in [
                r#"{"cmd":"replace_blocks","from":0,"to":0,"adoc":"直した段落。\n"}"#,
                r#"{"cmd":"insert_blocks","at":0,"adoc":"足した段落。\n"}"#,
                r#"{"cmd":"delete_blocks","from":2}"#,
                r#"{"cmd":"format_blocks","from":0,"align":"center"}"#,
                r#"{"cmd":"fill_one","name":"name","value":"山田"}"#,
                r#"{"cmd":"set_text","text":"一行目"}"#,
                r#"{"cmd":"delete_blocks","from":1}"#,
            ] {
                this.set_doc(typeset::adoc::parse(src).unwrap());
                this.switch_target(Target::Cell { table: 0, row: 1, col: 0 });
                let r = crate::rpc::handle(this, cmd);
                assert!(r.starts_with("{\"ok\":true"), "{cmd}: {r}");
                let body = this.doc.body_text();
                this.flush_target();
                let cells: Vec<String> = this.doc.tables().flat_map(|t| t.rows.iter().flatten().map(cell_text)).collect();
                if !(cells.is_empty() || cells == ["品目", "数", "外壁", "3"]) || this.doc.body_text() != body {
                    bad.push(format!("{cmd}: {cells:?} / {:?}", this.doc.body_text()));
                }
            }
            assert!(bad.is_empty(), "{}", bad.join("\n"));
        });
    }

    /// A field that is not there leaves no step of Undo, and `fill_field` fills the fields that
    /// `fields` names, those of an ODF document too
    #[gpui::test]
    fn fill_field_fills_what_fields_names_and_a_refusal_is_no_step(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            this.set_doc(typeset::adoc::parse("本文。\n").unwrap());
            let steps = this.undo_stack.len();
            let r = crate::rpc::handle(this, r#"{"cmd":"fill_field","name":"無い","value":"x"}"#);
            assert!(r.contains("\"err\""), "{r}");
            assert_eq!(this.undo_stack.len(), steps, "a step of Undo for nothing");
            // An input field of an odt
            let mut d = Document::plain("山");
            d.odf_source = true;
            d.paragraphs_mut().next().unwrap().add_field(" FILLIN \"氏名\" ", 0, "山".len());
            this.set_doc(d);
            let r = crate::rpc::handle(this, r#"{"cmd":"fields"}"#);
            assert!(r.contains("氏名"), "{r}");
            let r = crate::rpc::handle(this, r#"{"cmd":"fill_field","name":"氏名","value":"川"}"#);
            assert!(r.contains("\"filled\":1"), "{r}");
            assert_eq!(this.ed.text(), "川");
        });
    }

    /// The caret stays at its characters, in its cell, when a program changes something else; a
    /// table put in before its table moves it along, and a table taken away sends it to the body
    #[gpui::test]
    fn the_caret_stays_where_it_is_when_a_program_edits(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            let src = "一番目。\n\n二番目。\n\n|===\n|品目|\n|外壁|3\n|===\n\n三番目。\n";
            let table = r#"{"cmd":"insert_blocks","at":0,"adoc":"|===\n|甲|\n|乙|丙\n|===\n"}"#;
            let run = |this: &mut Writer, cmd: &str| {
                let r = crate::rpc::handle(this, cmd);
                assert!(r.starts_with("{\"ok\":true"), "{cmd}: {r}");
            };
            // An empty cell: a table before it has an empty cell at the same place
            for (row, col, text) in [(0, 1, ""), (1, 0, "外壁")] {
                this.set_doc(typeset::adoc::parse(src).unwrap());
                this.switch_target(Target::Cell { table: 0, row, col });
                run(this, table);
                assert_eq!(this.target, Target::Cell { table: 1, row, col });
                assert_eq!(this.ed.text(), text);
                run(this, r#"{"cmd":"delete_blocks","from":0}"#);
                assert_eq!(this.target, Target::Cell { table: 0, row, col });
            }
            // The table of the caret is written again: the same cell, with its new text
            run(this, r#"{"cmd":"replace_blocks","from":2,"adoc":"|===\n|品目|\n|内壁|3\n|===\n"}"#);
            assert_eq!((this.target, this.ed.text()), (Target::Cell { table: 0, row: 1, col: 0 }, "内壁"));
            // The table goes: the caret is at the end of the paragraph before it
            run(this, r#"{"cmd":"delete_blocks","from":2}"#);
            assert_eq!(this.target, Target::Body);
            assert_eq!(this.ed.cursor(), "一番目。\n二番目。".len());
            // In the body: a change before the selection carries it along, one after it does not
            let at = this.ed.text().find("二").unwrap();
            this.ed.move_to(at, false);
            this.ed.move_to(at + "二番".len(), true);
            run(this, r#"{"cmd":"replace_blocks","from":0,"adoc":"とても長い一番目。\n"}"#);
            assert_eq!(&this.ed.text()[this.ed.selection()], "二番");
            run(this, r#"{"cmd":"insert_blocks","at":3,"adoc":"末尾。\n"}"#);
            assert_eq!(&this.ed.text()[this.ed.selection()], "二番");
        });
    }
}
