//! Commands of tracked changes, comments, protection and macros
use crate::*;

impl Writer {
    /// `show-notes`
    pub(crate) fn cmd_show_notes(&mut self) {
        // **下の帯に並べます。** 浮く小窓は出しません
        self.status = if self.notes.is_empty() {
            ui::t!("nothing_skipped").into()
        } else {
            let inner = self
                .notes
                .iter()
                .map(|x| x.to_string())
                .collect::<Vec<_>>()
                .join(" / ");
            ui::tf!("skipped", inner).into()
        };
    }

    /// `track-changes`
    pub(crate) fn cmd_track_changes(&mut self) {
        // 変更履歴つきの編集だけ、の保護では止められない
        if self.track && self.prot_mode() == Some("trackedChanges") {
            self.status = ui::t!("tracked_cannot_stop_protected").into();
            return;
        }
        self.flush_target();
        if self.track {
            // What was recorded stays in the document as changes when recording stops
            self.materialize_recorded();
        }
        self.track = !self.track;
        if self.track {
            self.track_base = Some(crate::track::TrackBase::of(&self.doc));
            self.status =
                ui::t!("recording_changes_become_word").into();
        } else {
            self.track_base = None;
            self.status =
                ui::t!("stopped_recording_changes_recorded").into();
        }
    }

    /// `co-delcomment`
    pub(crate) fn cmd_co_delcomment(&mut self) {
        self.checkpoint(false); // コメントを消す(Ctrl+Z で戻る)
        self.switch_target(Target::Body);
        let (pi, b0) = self.cursor_para();
        let at = self.ed.cursor().saturating_sub(b0);
        let mut removed = 0usize;
        let mut i = 0usize;
        for b in &mut self.doc.blocks {
            if let typeset::Block::Para(p) = b {
                if i == pi {
                    // The comment at the caret: of those whose range holds the caret
                    // (no range: the whole paragraph) the one on the least text
                    let len = p.text_len();
                    let size = |c: &typeset::Comment| c.range.map_or(len + 1, |(s, e)| e - s);
                    let pick = p.comments.iter().enumerate()
                        .filter(|(_, c)| c.range.is_none_or(|(s, e)| s <= at && at <= e))
                        .min_by_key(|(_, c)| size(c))
                        .map(|(k, _)| k);
                    if let Some(k) = pick {
                        p.comments.remove(k);
                        removed = 1;
                    }
                    break;
                }
                i += 1;
            }
        }
        if removed > 0 {
            self.dirty = true;
            self.status =
                ui::tf!("comments_removed_paragraph", removed).into();
        } else {
            self.status = ui::t!("paragraph_no_comments").into();
        }
    }

    /// `co-addcomment` / `comment`
    pub(crate) fn cmd_co_addcomment(&mut self) {
        if self.cmt_edit {
            self.cmt_edit = false;
            return;
        }
        self.flush_target();
        // A comment asked for with a selection inside the paragraph is on that text. It is
        // always a new comment (Euro-Office); one that is there is edited from its card
        let sel = self.ed.selection();
        let (mut pi, mut b0, mut plen, mut at) = (0, 0, 0, 0);
        for (i, p) in self.note_paragraphs(self.target).enumerate() {
            if at > sel.start {
                break;
            }
            (pi, b0, plen) = (i, at, p.text_len());
            at += plen + 1;
        }
        self.cmt_range = (sel.start < sel.end && sel.start >= b0 && sel.end <= b0 + plen && !(sel.start == b0 && sel.end == b0 + plen))
            .then(|| (sel.start - b0, sel.end - b0));
        self.cmt_open(pi, None);
    }

    /// `prot-doc`
    pub(crate) fn cmd_prot_doc(&mut self) {
        let opens = self.open_list != Some("prot-doc");
        self.open_list = opens.then_some("prot-doc");
        // 開いたときは今の種類の位置に居る
        self.pick_sel = if opens {
            let now = self.prot_mode().unwrap_or("off").to_string();
            self.extra_list_items("prot-doc")
                .iter()
                .position(|(k, _)| *k == now)
                .unwrap_or(0)
        } else {
            0
        };
    }

    /// `co-history`
    pub(crate) fn cmd_co_history(&mut self) {
        self.hist_open = !self.hist_open;
        if self.hist_open {
            self.chat_open = false;
            self.bm_open = false;
            self.xr_open = false;
            self.status = if self.path.is_none() {
                ui::t!("not_file_yet_once").into()
            } else {
                ui::t!("version_history_click_open").into()
            };
        }
    }

    /// `co-chat`
    pub(crate) fn cmd_co_chat(&mut self) {
        self.chat_open = !self.chat_open;
        if self.chat_open {
            self.hist_open = false;
            self.bm_open = false;
            self.xr_open = false;
            self.find_open = false;
            self.chat_ed = Editor::new("");
            self.status =
                ui::t!("chat_type_press_enter").into();
        }
    }

    /// `macros-record`
    pub(crate) fn cmd_macros_record(&mut self) {
        if self.rec.is_none() {
            self.rec_start();
            return;
        }
        let Some(script) = self.rec_stop() else { return };
        self.ensure_binder();
        // A clean folder is trusted here, because the user starts his own
        // macro in it; a folder with code that is not trusted stays stopped
        let b = match pyrun::folder_for_new_macro() {
            Ok(b) => b,
            Err(pyrun::NewMacroErr::NoFolder) => {
                self.status = ui::t!("macros_save_document_first").into();
                return;
            }
            Err(pyrun::NewMacroErr::Stopped(_)) => {
                self.status = ui::t!("macros_folder_stopped").into();
                return;
            }
        };
        let found = pyrun::entry::discover_here();
        let names: Vec<String> = found.group(pyrun::entry::PLUGINS).map(|e| e.name.clone()).collect();
        let name = ui::macrodlg::next_name(&names, &["Macro", ui::t!("macro_macro")], " ");
        match pyrun::entry::add_entry(&b, pyrun::entry::PLUGINS, &name, Some(&script)) {
            Ok(_) => {
                self.open_macros(Some(&name));
                self.status = ui::tf!("wrote_recording_lines", name, script.lines().count()).into();
            }
            Err(e) => self.status = ui::tf!("cannot_write_recording", e).into(),
        }
    }

    /// `prot-sign`
    pub(crate) fn cmd_prot_sign(&mut self) {
        // The work is in `ops` once (2026-08-21); only the texts stay here
        let Some(p) = self.path.clone() else {
            self.status =
                ui::t!("not_file_yet_save_first").into();
            return;
        };
        if self.dirty {
            self.status =
                ui::t!("there_unsaved_changes_save_before").into();
            return;
        }
        match ops::check_signature(&p) {
            Ok(ops::SigState::Missing) => self.sign_file(&p),
            Ok(ops::SigState::Mine) => {
                self.status = ui::t!("signature_mine_valid").into();
            }
            Ok(ops::SigState::Other { name, key }) => {
                self.status = ui::t!("signature_other_status").into();
                self.ask(ui::tf!("signature_other_key", name, key), MsgYes::SignOver(p));
            }
            Ok(ops::SigState::Mismatch) => {
                self.status = ui::t!("signature_mismatch_status").into();
                self.ask(ui::t!("signature_mismatch").to_string(), MsgYes::SignOver(p));
            }
            Err(ops::SignErr::Read(e)) => self.status = ui::tf!("cant_read", e).into(),
            Err(ops::SignErr::Write(e)) => {
                self.status = ui::tf!("cant_write_signature", e).into()
            }
            Err(ops::SignErr::Key(e)) => {
                self.status = ui::tf!("cant_sign", key_err_msg(e)).into()
            }
        }
    }
}
