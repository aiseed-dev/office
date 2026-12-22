//! **Review: accepting and rejecting tracked changes, the display modes**
//! (the review commands of Euro-Office's Collaboration tab; 2026-11-04).
//!
//! The rules for each kind of change are in `typeset::revision_apply`. This is
//! the part of the app: the commands, the current change, the caret, one undo
//! step per command, and the four display modes.
//!
//! * **Accept / Reject** (Euro-Office `asc_AcceptChangesBySelection` and
//!   `asc_AcceptAllChanges`): "current" works on the change last picked by
//!   Previous / Next while the selection is still where they left it, else on
//!   the changes in the selection, else on the change at the caret (the one
//!   with the greatest weight). Then the caret goes to the next change, as
//!   Euro-Office does. "All" works on every change.
//! * **Previous / Next** (`GetPrevRevisionChange`): they select the change.
//!   At the first or last change they stay (no wrap around).
//! * **Display mode** (`SetDisplayModeInReview`): Markup and Simple Markup
//!   show the document with its changes; Final and Original show it as if
//!   every change were accepted or rejected, and the document is read-only
//!   while they are shown. The file is never changed by the mode: the real
//!   document is kept aside and saved from there. What Euro-Office does in
//!   Simple Markup is to turn the balloons off; this app draws none, so the two
//!   markup modes look the same.
//! * The edits recorded since "Track changes" was turned on are put into the
//!   document as changes of the model (`materialize_recorded`) the first time a
//!   review command needs them, so they can be accepted and rejected like the
//!   changes the file had.

use crate::*;
use typeset::{ChangeInfo, Place, RevAction, RevScope};

/// The four display modes of Euro-Office's review tab
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum ReviewMode {
    /// All the markup (Euro-Office "markup")
    #[default]
    Markup,
    /// Simple markup
    Simple,
    /// As if every change were accepted
    Final,
    /// As if every change were rejected
    Original,
}

impl ReviewMode {
    pub(crate) const ALL: [ReviewMode; 4] =
        [ReviewMode::Markup, ReviewMode::Simple, ReviewMode::Final, ReviewMode::Original];

    /// The key of the list and of the Python API
    pub(crate) fn key(self) -> &'static str {
        match self {
            ReviewMode::Markup => "markup",
            ReviewMode::Simple => "simple",
            ReviewMode::Final => "final",
            ReviewMode::Original => "original",
        }
    }

    pub(crate) fn from_key(k: &str) -> Option<ReviewMode> {
        ReviewMode::ALL.into_iter().find(|m| m.key() == k)
    }

    /// The modes that show the document only
    pub(crate) fn shows_only(self) -> bool {
        matches!(self, ReviewMode::Final | ReviewMode::Original)
    }
}

/// The document as it is, kept aside while Final or Original shows a copy
pub(crate) struct ReviewStash {
    doc: Document,
    cursor: usize,
    target: Target,
}

impl Writer {
    /// A display mode that only shows the document is on: nothing can be
    /// edited, and what is in `self.doc` is a copy made for showing
    pub(crate) fn review_locked(&self) -> bool {
        self.review_stash.is_some()
    }

    /// The document that is saved: the real one, also while a copy is shown
    pub(crate) fn real_doc(&self) -> &Document {
        match &self.review_stash {
            Some(s) => &s.doc,
            None => &self.doc,
        }
    }

    /// Forget the display mode and the copy (another document was put in)
    pub(crate) fn review_reset(&mut self) {
        self.review_stash = None;
        self.review_mode = ReviewMode::Markup;
        self.review_cur = None;
    }

    /// The place of the selection (or the caret) in the text being edited
    fn review_place(&self) -> Place {
        let sel = self.ed.selection();
        let cell = match self.target {
            Target::Body => None,
            Target::Cell { table, row, col } => Some((table, row, col)),
        };
        Place { cell, start: sel.start, end: sel.end }
    }

    /// Put the editor on the text of the target again after the document was
    /// changed under it; the caret stays at `keep` as far as the text goes
    fn review_reload_editor(&mut self, keep: usize) {
        let text = match self.target {
            Target::Body => self.doc.body_text(),
            Target::Cell { table, row, col } => self
                .doc
                .tables()
                .nth(table)
                .and_then(|t| t.rows.get(row))
                .and_then(|r| r.get(col))
                .map(cell_text)
                .unwrap_or_default(),
        };
        self.ed = Editor::new(&text);
        let at = keep.min(self.ed.text().len());
        let at = (0..=at).rev().find(|i| self.ed.text().is_char_boundary(*i)).unwrap_or(0);
        self.ed.move_to(at, false);
    }

    /// **Put the edits recorded by "Track changes" into the document as
    /// tracked changes**, and start recording again from the text as it is
    pub(crate) fn materialize_recorded(&mut self) {
        if !self.track || self.review_locked() {
            return;
        }
        let Some(base) = self.track_base.clone() else { return };
        self.flush_target();
        let keep = self.ed.cursor();
        let changed = crate::track::apply_recorded(&mut self.doc, &base);
        self.track_base = Some(crate::track::TrackBase::of(&self.doc));
        if changed {
            self.dirty = true;
            self.review_reload_editor(keep);
        }
    }

    /// **Show what is being recorded at once.** While recording is on, an edit is put into the
    /// document as the revision it is (an insertion in the author's colour with an underline, a
    /// deletion that stays in the text with a strike), as Euro-Office shows it. The deleted text
    /// has no place in the text being edited, so the caret and the selection are not changed by
    /// it. Called by every layout; it costs the edit and not the length of the document
    pub(crate) fn record_now(&mut self) {
        if !self.track || self.review_locked() {
            return;
        }
        let Some(base) = self.track_base.take() else { return };
        let changed = crate::track::apply_recorded(&mut self.doc, &base);
        if !changed {
            self.track_base = Some(base);
            return;
        }
        self.track_base = Some(crate::track::TrackBase::of(&self.doc));
        self.dirty = true;
        // A paragraph that is gone stands where it was, so the text of the group has a line more
        let here = match self.target {
            Target::Body => Some(self.doc.body_text()),
            Target::Cell { table, row, col } => self.doc.tables().nth(table).and_then(|t| t.rows.get(row)).and_then(|r| r.get(col)).map(cell_text),
        };
        if here.is_some_and(|t| t != self.ed.text()) {
            let keep = self.ed.cursor();
            self.review_reload_editor(keep);
        }
    }

    /// The changes the "current" commands work on
    fn review_scope(&mut self) -> RevScope {
        let here = self.review_place();
        if let Some((i, p)) = &self.review_cur {
            if *p == here {
                return RevScope::Change(*i);
            }
        }
        self.review_cur = None;
        RevScope::Range(here)
    }

    fn review_who(c: &ChangeInfo) -> String {
        match &c.date {
            Some(d) if !d.is_empty() => {
                // 2026-10-30T09:00:00Z -> 2026-10-30 09:00
                let d = d.replace('T', " ").replace('Z', "");
                let d: String = d.chars().take(16).collect();
                format!("{}, {}", c.author, d)
            }
            _ => c.author.clone(),
        }
    }

    /// Select a change: the caret goes there (in the table cell when it is in
    /// one) and the change is the current one
    fn review_select(&mut self, c: &ChangeInfo) {
        match c.place.cell {
            None => self.switch_target(Target::Body),
            Some((table, row, col)) => self.switch_target(Target::Cell { table, row, col }),
        }
        let len = self.ed.text().len();
        let clip = |x: usize| (0..=x.min(len)).rev().find(|i| self.ed.text().is_char_boundary(*i)).unwrap_or(0);
        let (s, e) = (clip(c.place.start), clip(c.place.end));
        self.ed.move_to(s, false);
        self.ed.move_to(e, true);
        self.review_cur = Some((c.index, self.review_place()));
        self.status = ui::tf!("review_change_by", Self::review_who(c)).into();
    }

    /// **Previous / Next** (Euro-Office `GetPrevRevisionChange`,
    /// `GetNextRevisionChange`)
    pub(crate) fn review_goto(&mut self, forward: bool) {
        self.flush_target();
        self.materialize_recorded();
        let list = self.doc.tracked_changes();
        if list.is_empty() {
            self.status = ui::t!("review_none").into();
            return;
        }
        let cur = self.review_cur.as_ref().filter(|(_, p)| *p == self.review_place()).map(|(i, _)| *i);
        let here = self.review_place();
        if let Some(i) = self.doc.neighbour_change(cur, &here, forward) {
            let c = list[i].clone();
            self.review_select(&c);
        }
    }

    /// **Accept / Reject** the current change, or all of them
    pub(crate) fn review_resolve(&mut self, action: RevAction, all: bool) {
        match self.prot_mode() {
            None => {}
            // "Only tracked changes" protection: the changes are for someone else to judge
            Some("trackedChanges") => {
                self.status = ui::t!("review_protected").into();
                return;
            }
            Some(_) => {
                self.status = self.protection_message().into();
                return;
            }
        }
        if self.in_panel() {
            return;
        }
        self.flush_target();
        let before = Snapshot::of(self);
        self.materialize_recorded();
        let scope = if all { RevScope::All } else { self.review_scope() };
        let keep = self.ed.selection().start;
        let res = self.doc.resolve_changes(action, &scope, Some(&ooxml::DocxProps));
        if res.done == 0 {
            self.status = if res.skipped > 0 {
                ui::tf!("review_skipped", res.skipped).into()
            } else if all || !self.doc.has_tracked_changes() {
                ui::t!("review_none").into()
            } else {
                ui::t!("review_nothing_here").into()
            };
            return;
        }
        self.checkpoint_after(before);
        self.review_cur = None;
        self.dirty = true;
        // The text changed: what is recorded from here on is the difference from this text
        if self.track {
            self.track_base = Some(crate::track::TrackBase::of(&self.doc));
        }
        self.review_reload_editor(keep);
        self.lay();
        let mut msg = if action == RevAction::Accept {
            ui::tf!("review_accepted", res.done).to_string()
        } else {
            ui::tf!("review_rejected", res.done).to_string()
        };
        if res.skipped > 0 {
            msg = format!("{msg} / {}", ui::tf!("review_skipped", res.skipped));
        }
        // Euro-Office goes on to the next change after the current one is dealt with
        if !all {
            let here = self.review_place();
            let list = self.doc.tracked_changes();
            if let Some(i) = self.doc.neighbour_change(None, &here, true) {
                // Not the same place again when the last one was just dealt with
                let c = list[i].clone();
                if c.place.start >= here.start || c.place.cell != here.cell {
                    self.review_select(&c);
                    self.status = format!("{msg} / {}", self.status).into();
                    return;
                }
            }
        }
        self.status = msg.into();
    }

    /// The display mode (Euro-Office `SetDisplayModeInReview`)
    pub(crate) fn review_set_mode(&mut self, mode: ReviewMode) {
        if mode == self.review_mode {
            return;
        }
        // Leave a mode that shows a copy first
        self.review_leave_view();
        self.review_mode = mode;
        if mode.shows_only() {
            self.flush_target();
            self.materialize_recorded();
            let view = if mode == ReviewMode::Final {
                self.doc.accepted_view()
            } else {
                self.doc.original_view(Some(&ooxml::DocxProps))
            };
            let real = std::mem::replace(&mut self.doc, view);
            self.review_stash = Some(Box::new(ReviewStash {
                doc: real,
                cursor: self.ed.cursor(),
                target: self.target,
            }));
            self.target = Target::Body;
            self.ed = Editor::new(&self.doc.body_text());
            // Panels that edit the document close; the pen is put down
            self.hf_edit = None;
            self.wm_edit = false;
            self.cmt_edit = false;
            self.tool = None;
            self.review_cur = None;
            self.lay();
        } else {
            self.lay();
        }
        self.status = SharedString::from(self.review_mode_label(mode));
    }

    /// Put the real document back when a copy is shown
    pub(crate) fn review_leave_view(&mut self) {
        let Some(st) = self.review_stash.take() else { return };
        self.doc = st.doc;
        self.target = st.target;
        self.review_reload_editor(st.cursor);
        self.review_cur = None;
        self.lay();
    }

    pub(crate) fn review_mode_label(&self, mode: ReviewMode) -> String {
        match mode {
            ReviewMode::Markup => ui::t!("review_mode_markup"),
            ReviewMode::Simple => ui::t!("review_mode_simple"),
            ReviewMode::Final => ui::t!("review_mode_final"),
            ReviewMode::Original => ui::t!("review_mode_original"),
        }
        .to_string()
    }

    /// The lists of the three review buttons that open one
    pub(crate) fn review_list_items(&self, kind: &str) -> Vec<(String, String)> {
        match kind {
            "review-accept" => vec![
                ("current".into(), ui::t!("review_accept_current").to_string()),
                ("all".into(), ui::t!("review_accept_all").to_string()),
            ],
            "review-reject" => vec![
                ("current".into(), ui::t!("review_reject_current").to_string()),
                ("all".into(), ui::t!("review_reject_all").to_string()),
            ],
            "review-view" => ReviewMode::ALL
                .into_iter()
                .map(|m| (m.key().to_string(), self.review_mode_label(m)))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// An item of one of those lists was chosen
    pub(crate) fn review_choose(&mut self, kind: &str, key: &str) {
        match kind {
            "review-accept" => self.review_resolve(RevAction::Accept, key == "all"),
            "review-reject" => self.review_resolve(RevAction::Reject, key == "all"),
            "review-view" => {
                if let Some(m) = ReviewMode::from_key(key) {
                    self.review_set_mode(m);
                }
            }
            _ => {}
        }
    }

    /// Choose an item of a review list without the mouse (the socket's
    /// `choose`, for checking the app)
    pub(crate) fn choose_list_for_check(&mut self, kind: &str, key: &str) {
        if matches!(kind, "review-accept" | "review-reject" | "review-view") {
            self.open_list = None;
            self.pick_sel = 0;
            self.review_choose(kind, key);
        }
    }

    /// The button was pressed: open its list, with the choice that is in force
    /// selected
    pub(crate) fn review_open_list(&mut self, kind: &'static str) {
        let opens = self.open_list != Some(kind);
        self.open_list = opens.then_some(kind);
        self.pick_sel = if opens && kind == "review-view" {
            ReviewMode::ALL.iter().position(|m| *m == self.review_mode).unwrap_or(0)
        } else {
            0
        };
    }
}
