//! Commands of protection, comments, backups and macros
use crate::*;

impl Calc {
    /// `prot-range`
    pub(crate) fn cmd_prot_range(&mut self, cx: &mut Context<Self>) {
        self.commit();
        if self.password_holds_protection() {
            cx.notify();
            return;
        }
        if self.anchor.is_none() {
            self.status = ui::t!("select_range_first").into();
            return;
        }
        let (a, b) = self.sel_rect();
        let sq = format!("{}:{}", a.a1(), b.a1());
        self.checkpoint();
        let now_at = self.sheet().protect_ranges.iter().position(|(_, r)| *r == sq);
        match now_at {
            Some(i) => {
                let (gone, _) = self.sheet_mut().protect_ranges.remove(i);
                self.sheet_mut().protect_range_keys.remove(&gone);
                self.status = ui::tf!("range_protection_removed", sq).into();
            }
            None => {
                let n = self.sheet().protect_ranges.len() + 1;
                let the_name = ui::tf!("protected_range_name", n).to_string();
                self.sheet_mut().protect_ranges.push((the_name, sq.clone()));
                // **シートの保護が無いと効きません。** 黙って効かない
                // ままにせず、まとめて掛けます
                if !self.sheet().protected {
                    self.sheet_mut().protected = true;
                }
                self.status = ui::tf!("range_protected", sq).into();
            }
        }
        self.dirty = true;
    }

    /// `cell-lock`
    pub(crate) fn cmd_cell_lock(&mut self) {
        // いま選んでいる所が全部ロック済みなら外す、でなければ掛ける
        let (a, b) = self.sel_rect();
        let all_locked = (a.row..=b.row).all(|r| {
            (a.col..=b.col).all(|c| {
                !self.sheet().get(Pos::new(r, c)).map(|x| x.fmt.unlocked).unwrap_or(false)
            })
        });
        self.fmt(|f| f.unlocked = all_locked);
        self.status = if all_locked {
            ui::t!("unlocked_cell_stays_writable").into()
        } else {
            ui::t!("locked_not_writable_while").into()
        };
    }

    /// `cell-hide-formula`
    pub(crate) fn cmd_cell_hide_formula(&mut self) {
        let (a, b) = self.sel_rect();
        let all_shown = (a.row..=b.row).all(|r| {
            (a.col..=b.col).all(|c| {
                !self
                    .sheet()
                    .get(Pos::new(r, c))
                    .map(|x| x.fmt.formula_hidden)
                    .unwrap_or(false)
            })
        });
        self.fmt(|f| f.formula_hidden = all_shown);
        self.status = if all_shown {
            // **保護していないと効かないことを、その場で言う** —
            // 押して何も起きないように見えるのが一番悪い
            if self.sheet().protected {
                ui::t!("formula_hidden_not_show").into()
            } else {
                ui::t!("marked_hide_formula_takes").into()
            }
        } else {
            ui::t!("formula_no_longer_hidden").into()
        };
    }

    /// `prot-allow`
    pub(crate) fn cmd_prot_allow(&mut self, cx: &mut Context<Self>) {
        if self.password_holds_protection() {
            cx.notify();
            return;
        }
        let at = self.pop_anchor();
        let a = self.sheet().protect_allow.clone();
        // ☑/☐ は**見出しだけ**に付ける(鍵は名前そのもの — 入切の照合が走る)。
        // 名前は sheet の表、訳は calc の表 — 引き当ては鍵で
        let items: Vec<(String, String)> = a
            .items()
            .iter()
            .map(|(n, on)| {
                let l = crate::util::protect_allow_label(n);
                (n.to_string(), format!("{} {}", if *on { "☑" } else { "☐" }, l))
            })
            .collect();
        self.pick_kind = "prot-allow";
        self.pick_note = Some(
            ui::t!("allowed_while_protected_click").into(),
        );
        self.pick = Some((items, at));
    }

    /// `prot-encrypt`
    pub(crate) fn cmd_prot_encrypt(&mut self) {
        self.pw_pending = None;
        self.pw_show = false;
        self.prompt = Some(("pw-set", Editor::new("")));
        self.status = if self.encrypt_pw.is_some() {
            ui::t!("encryption_type_new_password").into()
        } else {
            ui::t!("encrypt_type_password_press").into()
        };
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

    /// `co-showcomment`
    pub(crate) fn cmd_co_showcomment(&mut self) {
        let items = vec![
            (
                "list".to_string(),
                if self.comment_list.is_some() {
                    ui::t!("close_comment_list").to_string()
                } else {
                    ui::t!("show_comment_list").to_string()
                },
            ),
            (
                "tips".to_string(),
                // **Keep the label short.** Anything wider than the popup is cut
                // off and cannot be read (seen by actually running the app). That
                // the notes stay attached is said by the status bar after the
                // item is chosen.
                if self.show_comments {
                    ui::t!("hide_notes_cells").to_string()
                } else {
                    ui::t!("show_notes_cells").to_string()
                },
            ),
        ];
        let at = self.pop_anchor();
        self.pick_kind = "comment-show";
        self.pick = Some((items, at));
    }

    /// `co-delcomment`
    pub(crate) fn cmd_co_delcomment(&mut self) {
        let n_all: usize =
            self.book.sheets.iter().map(|s| s.comments.len()).sum();
        let items = vec![
            (
                "here".to_string(),
                ui::tf!("comment_cell", self.cursor.a1()),
            ),
            ("mine".to_string(), ui::t!("my_comments").to_string()),
            (
                "all".to_string(),
                ui::tf!("all_comments_whole_workbook", n_all),
            ),
        ];
        let at = self.pop_anchor();
        self.pick_note =
            Some(ui::t!("pick_how_far_delete").into());
        self.pick_kind = "comment-del";
        self.pick = Some((items, at));
    }

    /// `co-history`
    pub(crate) fn cmd_co_history(&mut self) {
        if self.path.is_none() {
            self.status =
                ui::t!("not_file_yet_once").into();
        } else {
            let v = self.versions();
            if v.is_empty() {
                self.status =
                    ui::t!("no_copies_yet_every").into();
            } else {
                let names: Vec<String> = v.iter().map(|(n, _)| n.clone()).collect();
                self.pick_paths = v;
                self.pick_kind = "history";
                let at = self.pop_anchor();
                // 控えの名前はファイル名 — 訳さない
                self.pick = Some((plain(names), at));
                self.status =
                    ui::t!("version_history_pick_one").into();
            }
        }
    }

    /// `macros-record`
    pub(crate) fn cmd_macros_record(&mut self, cx: &mut Context<Self>) {
        if self.rec.is_none() {
            self.rec_start();
            return;
        }
        let Some(script) = self.rec_stop() else { return };
        // The binder is the document's folder; the screen asks to save first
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
        match pyrun::entry::add_entry(
            &b,
            pyrun::entry::PLUGINS,
            &name,
            Some(&script),
        ) {
            Ok(_) => {
                self.open_macros(Some(&name), cx);
                self.status = ui::tf!("wrote_recording_lines", name, script.lines().count()).into();
            }
            Err(e) => self.status = ui::tf!("cannot_write_recording", e).into(),
        }
    }

    /// `macros-pause`
    pub(crate) fn cmd_macros_pause(&mut self) {
        if self.rec.is_some() {
            self.rec_paused = !self.rec_paused;
            self.status = if self.rec_paused {
                ui::t!("macro_view_pause").into()
            } else {
                ui::t!("macro_view_resume").into()
            };
        }
    }

    /// `calc-mode`
    pub(crate) fn cmd_calc_mode(&mut self) {
        self.commit();
        let at = self.pop_anchor();
        self.pick_note = None;
        self.pick_kind = "calc-pick";
        let mark = if self.auto_calc { "✓ " } else { "" };
        self.pick = Some((vec![
            ("book".into(), ui::t!("calc_workbook").to_string()),
            ("sheet".into(), ui::t!("calc_sheet").to_string()),
            ("mode".into(), format!("{mark}{}", ui::t!("calc_auto"))),
        ], at));
    }

    /// `calc-mode-toggle`
    pub(crate) fn cmd_calc_mode_toggle(&mut self) {
        self.auto_calc = !self.auto_calc;
        // ファイルにも残す(calcPr)。開き直して勝手に自動へ戻さない
        self.book.calc_manual = !self.auto_calc;
        self.dirty = true;
        self.status = if self.auto_calc {
            ui::t!("calculation_automatic_always_immediate").into()
        } else {
            ui::t!("calculation_manual_f9_recalculates").into()
        };
    }

    /// `watch`
    pub(crate) fn cmd_watch(&mut self) {
        let (a, b) = self.sel_rect();
        let mut n = 0usize;
        for r in a.row..=b.row {
            for c in a.col..=b.col {
                let p = Pos::new(r, c);
                if (self.sheet().get(p).and_then(|x| x.formula.as_ref()).is_some()
                    || self.anchor.is_none())
                    && !self.watch.contains(&(self.active, p)) {
                        self.watch.push((self.active, p));
                        n += 1;
                    }
            }
        }
        if n == 0 && !self.watch.is_empty() {
            self.watch.clear();
            self.status = ui::t!("watch_list_cleared").into();
        } else {
            self.status = ui::tf!(
                "watching_cells_values_show",
                n
            )
            .into();
        }
    }

    /// `pen` / `highlighter` / `eraser`
    pub(crate) fn cmd_pen(&mut self, id: &str) {
        let t = match id {
            "pen" => 0u8,
            "highlighter" => 1,
            _ => 2,
        };
        self.tool = if self.tool == Some(t) { None } else { Some(t) };
        self.ink_cur = None;
        self.status = match self.tool {
            Some(0) => ui::t!("pen_drag_over_grid").into(),
            Some(1) => ui::t!("highlighter_drag_mark_light_band").into(),
            Some(2) => ui::t!("eraser_trace_line_remove").into(),
            _ => ui::t!("back_cell_operations").into(),
        };
    }

    /// `co-addcomment` / `addcomment`
    pub(crate) fn cmd_co_addcomment(&mut self) {
        self.commit();
        let cur = self
            .sheet()
            .comments
            .get(&self.cursor)
            .map(|t| t.text().to_string())
            .unwrap_or_default();
        self.prompt = Some(("comment", Editor::new(&cur)));
    }

    /// `read-only-rec`
    pub(crate) fn cmd_read_only_rec(&mut self) {
        self.commit();
        // The flag belongs to the book, so the step holds it as well as the sheet
        let before = self.book.sheets[self.active].clone();
        self.push_undo_sheet(self.active, before);
        let flag = crate::UndoStep::ReadOnlyRec(self.active, self.book.read_only_rec);
        if let Some(step) = self.undo_stack.last_mut() {
            step.push(flag);
        }
        self.book.read_only_rec = !self.book.read_only_rec;
        self.dirty = true;
        self.status = if self.book.read_only_rec {
            ui::t!("suggests_view_only_whoever").into()
        } else {
            ui::t!("no_longer_suggesting_read").into()
        };
    }

    /// `recover`
    pub(crate) fn cmd_recover(&mut self) {
        let at = self.pop_anchor();
        let list = Self::stale_recovers();
        if list.is_empty() {
            self.status = ui::tf!(
                "no_backup_recover_keeping",
                self.recover_secs
            )
            .into();
        } else {
            self.pick_paths = list.clone();
            self.pick_kind = "recover";
            self.pick_note = Some(
                ui::t!("backups_books_ended_without").into(),
            );
            // 控えのファイル名 — 訳さない
            self.pick = Some((plain(list.into_iter().map(|(n, _)| n)), at));
        }
    }

    /// `recover-every`
    pub(crate) fn cmd_recover_every(&mut self) {
        let at = self.pop_anchor();
        self.pick_kind = "recover-every";
        self.pick_note =
            Some(ui::t!("how_often_keep_auto").into());
        self.pick = Some((
            menu(&[
                ui::item!("off"),
                ui::item!("every_minute"),
                ui::item!("every_5_minutes"),
                ui::item!("every_10_minutes"),
            ]),
            at,
        ));
    }
}
