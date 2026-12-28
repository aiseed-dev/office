//! **当たり判定とキーの動作。** クリック・検索置換・挿入・ショートカット。

use crate::*;

thread_local! {
    /// The last picture copied in this program with its size in mm: the clipboard carries the
    /// bytes only, and a paste of the same bytes takes the size from here
    static COPIED: std::cell::RefCell<Option<(std::sync::Arc<Vec<u8>>, f32, f32)>> = const { std::cell::RefCell::new(None) };
}

/// Keeps the size of a picture put on the clipboard
pub(crate) fn remember_copied(bytes: std::sync::Arc<Vec<u8>>, w: f32, h: f32) {
    COPIED.with(|c| *c.borrow_mut() = Some((bytes, w, h)));
}

/// The size (mm) of the picture last copied in this program, when `bytes` are its bytes
pub(crate) fn copied_size(bytes: &[u8]) -> Option<(f32, f32)> {
    COPIED.with(|c| c.borrow().as_ref().filter(|(b, _, _)| b.as_slice() == bytes).map(|(_, w, h)| (*w, *h)))
}

impl Writer {
    pub(crate) fn click_at(&mut self, rel_x: f32, rel_y: f32, extend: bool) {
        self.click_at_ctrl(rel_x, rel_y, extend, false);
    }

    /// クリックの本体。`ctrl` が真なら Ctrl を押しながらのクリックで、
    /// 図形の上なら選択に足す・外すになります(表の画面と同じ作法)。
    pub(crate) fn click_at_ctrl(&mut self, rel_x: f32, rel_y: f32, extend: bool, ctrl: bool) {
        self.tb_peek = false;
        self.find_note = None;
        // A click leaves the text of a shape, unless it is on that shape
        let typing_in = self.shape_text.take();
        // Clicking the body takes the focus off the panel fields (typing goes back to the body)
        self.fl_focus = false;
        self.rp_commit();
        self.rp_combo = None;
        // 紙は編集領域の (28,14)px に置いてあり、スクロールで上へずれている
        // Each stacked page keeps its own left margin (`left_at`)
        let pb = self.page_box();
        let y_mm = pb.mm_y(rel_y);
        let x_mm = pb.mm_x(rel_x) - self.left_at(y_mm);

        // **図形を先に見ます**(2026-08-30)。図形は本文の上に乗るので、
        // 本文の当たり判定より先に見ないと、図形を押しても本文が動きます。
        // 後に描いた図形が上なので、後ろから探します
        // **While the selection is being extended** (a drag, or a click with
        // Shift), the pointer stays with what is being edited: it neither
        // picks a shape nor moves to another cell. Passing over the arrow
        // column beside the tip text of the business plan e22e6b47 switched
        // the editing to that cell and dropped the selection, and passing
        // over a shape picked the shape up (2026-09-23)
        // While text is typed in a shape or a text box, a press or a drag over it moves the caret
        // there (a Shift press and a drag extend the selection)
        if let Some(i) = typing_in.filter(|_| !ctrl) {
            let abs_x = x_mm + self.left_at(y_mm);
            self.shape_text = Some(i);
            if self.shape_text_point(abs_x, y_mm, extend, !extend) {
                self.draw_drag = None;
                self.shape_drag = None;
                return;
            }
            self.shape_text = None;
        }
        let shape_hit = if extend { None } else { self.doc.shapes.iter().enumerate().rev().find(|(_, sp)| {
            let oy = self.page_top(sp.page);
            let (sx, sy) = (sp.x_mm - self.left_at(y_mm), sp.y_mm + oy);
            x_mm >= sx && x_mm <= sx + sp.w_mm && y_mm >= sy && y_mm <= sy + sp.h_mm
        }) };
        match shape_hit {
            Some((i, sp)) => {
                let oy = self.page_top(sp.page);
                let (sx, sy) = (sp.x_mm, sp.y_mm + oy);
                if typing_in == Some(i) && !ctrl && !self.box_text {
                    self.shape_text = typing_in;
                    let left = self.left_at(y_mm);
                    self.shape_text_point(x_mm + left, y_mm, extend, true);
                    return;
                }
                if ctrl {
                    // Ctrl+クリックは選択に足す・外す。つまんで動かしはしません
                    self.shape_toggle(i);
                    self.shape_drag = None;
                    return;
                }
                // 選んである図形の1つを普通に押したときは、選択を保ったまま
                // つまみます(まとめて動かしはまだしません)
                // A shape that is grouped: the first press picks the whole group, a press on a
                // shape of the group that is picked picks that shape alone (Euro-Office)
                let g = self.doc.shapes.get(i).map_or(0, |s| s.look.group);
                let mates: Vec<usize> = if g != 0 {
                    (0..self.doc.shapes.len()).filter(|&k| self.doc.shapes[k].look.group == g).collect()
                } else {
                    Vec::new()
                };
                if mates.len() >= 2 {
                    let mut now = self.shape_pick.clone();
                    now.sort_unstable();
                    if now == mates {
                        // A press on the picked group drags it; let go without a drag, it picks
                        // the shape alone
                        self.shape_group_click = Some(i);
                    } else {
                        self.shape_pick = mates;
                    }
                } else if !self.shape_pick.contains(&i) {
                    self.shape_pick = vec![i];
                }
                self.shape_sel = Some(i);
                // A page shape and an anchored drawing are never selected together
                self.draw_sel = None;
                self.draw_drag = None;
                // A docx shown only: a shape can be picked, not moved
                if self.view_only {
                    return;
                }
                self.shape_drag = Some((i, (x_mm, y_mm), (sx, sy)));
                self.status = if self.shape_pick.len() >= 2 {
                    ui::tf!("shapes_selected_n", self.shape_pick.len()).into()
                } else {
                    ui::t!("shape_selected_drag_move").into()
                };
                return;
            }
            None if extend => {}
            None => {
                // 図形の外を押したら選びを外します
                self.shape_sel = None;
                self.shape_pick.clear();
                self.shape_drag = None;
                // The drawings that stand on paragraphs (a picture, a text box or a shape of
                // a docx or an odt): a press picks one, or a handle of the selected one
                if !ctrl && self.drawing_press(x_mm, y_mm) {
                    // A press on the text of a text box of the file picks the box and puts the caret
                    // at the letter pressed (Euro-Office); a press on its frame, near the edge, picks
                    // the box to move it
                    if let Some((kind, i)) = self.draw_sel {
                        let on_text = self.draw_drag.as_ref().is_some_and(|d| d.grab == crate::drawing_pick::DrawGrab::Move)
                            && !(typing_in == Some(i) && self.box_text && self.box_kind == kind)
                            && self.box_of((kind, i)).cloned().is_some_and(|b| {
                                let [bx, by, bw, bh] = self.drawing_rect(&b);
                                let left = self.left_at(y_mm);
                                let inset = 1.5f32;
                                x_mm >= bx - left + inset && x_mm <= bx - left + bw - inset && y_mm >= by + inset && y_mm <= by + bh - inset
                            });
                        if on_text && self.box_text_begin(kind, i) {
                            let abs_x = x_mm + self.left_at(y_mm);
                            self.shape_text_point(abs_x, y_mm, false, false);
                            self.draw_drag = None;
                            return;
                        }
                    }
                    // A press inside the text box that is being typed in goes on typing
                    if let (Some(i), true, Some(now)) = (typing_in, self.box_text, self.draw_sel) {
                        if (self.box_kind, i) == now {
                            self.shape_text = typing_in;
                            self.draw_drag = None;
                        }
                    }
                    return;
                }
                self.draw_sel = None;
                self.draw_drag = None;
                self.draw_grp.clear();
            }
        }

        // While a header or a footer is edited on the page, a press in its own band puts the
        // caret there; a press anywhere else in the body ends the editing and goes on as a press
        // in the body (Euro-Office closes the header when the body is pressed)
        // (A press or a drag that extends the selection stays in the text it began in)
        if extend && self.hf_edit.is_some() {
            self.hf_point_to(x_mm, y_mm, true);
            return;
        }
        if !extend && self.hf_open().is_none() && self.note_press(x_mm, y_mm) {
            return;
        }
        if !extend && self.hf_edit.is_some() {
            if self.hf_press(x_mm, y_mm) {
                return;
            }
            self.hf_edit = None;
            self.refresh_hf_boxes();
            self.status = "".into();
        }

        // A press below a table that ends the document: a paragraph to type in after it
        if !extend && self.table_at_end().is_some_and(|t| {
            let foot = self.page.cell_boxes.iter().filter(|b| b.table == t).map(|b| b.top_mm + b.h_mm).fold(0.0, f32::max);
            foot > 0.0 && y_mm > foot
        }) {
            self.para_after_last_table();
            return;
        }
        let Some((id, byte)) = self.text_point(rel_x, rel_y, extend) else {
            if self.page.lines.iter().all(|l| l.cell.is_some()) {
                self.switch_target(Target::Body);
            }
            return;
        };
        // In a cell of a table: that cell is the one that is edited. In the body: back to the body
        self.switch_target(id);
        if id != Target::Body || self.page.vertical {
            self.ed.move_to(byte.min(self.ed.text().len()), extend);
            return;
        }
        let byte = byte.min(self.ed.text().len());
        // Ctrl+click on a link to a bookmark of the document (an entry of a table of contents)
        // jumps there, as in Euro-Office
        if ctrl && !extend && self.follow_anchor_at(byte) {
            return;
        }
        // A click on a check box or a radio button of a form switches it; a click in a field
        // that shows its hint selects the hint (both as in Euro-Office)
        if !extend && !ctrl {
            let text = self.ed.text();
            let end = text[byte..].chars().next().map_or(byte, |c| byte + c.len_utf8());
            let hit = byte..end;
            if hit.start < hit.end && self.click_toggles_check(hit) {
                return;
            }
            if self.select_placeholder_at(byte) {
                return;
            }
        }
        self.ed.move_to(byte, extend);
    }

    /// The table that ends the document (a file can end so; Word always has a paragraph after it)
    pub(crate) fn table_at_end(&self) -> Option<usize> {
        matches!(self.doc.blocks.last(), Some(typeset::Block::Table(_))).then(|| self.doc.tables().count() - 1)
    }

    /// Puts an empty paragraph after the table that ends the document, and the caret in it. The
    /// document does not count as changed: an empty paragraph at the end says nothing
    pub(crate) fn para_after_last_table(&mut self) {
        if self.table_at_end().is_none() || self.view_only || self.prot_mode().is_some() {
            return;
        }
        self.flush_target();
        self.extent = None;
        self.doc.blocks.push(typeset::Block::Para(Default::default()));
        self.retarget_fresh(Target::Body);
        let end = self.ed.text().len();
        self.ed.move_to(end, false);
        self.relayout_keep();
    }

    /// The text under a point of the editing area: the body or a cell, and the byte of the letter
    /// boundary nearest the point. While a selection is `extend`ed the text stays the one that is
    /// edited, wherever the pointer is
    pub(crate) fn text_point(&self, rel_x: f32, rel_y: f32, extend: bool) -> Option<(Target, usize)> {
        self.text_place(rel_x, rel_y, extend, 0.5)
    }

    /// The letter under a point (the text, and the byte the letter starts at)
    pub(crate) fn text_letter(&self, rel_x: f32, rel_y: f32) -> Option<(Target, usize)> {
        self.text_place(rel_x, rel_y, false, 1.0)
    }

    /// `part` is how much of a letter's width belongs to the boundary at its left
    fn text_place(&self, rel_x: f32, rel_y: f32, extend: bool, part: f32) -> Option<(Target, usize)> {
        let pb = self.page_box();
        let y_mm = pb.mm_y(rel_y);
        let x_mm = pb.mm_x(rel_x) - self.left_at(y_mm);
        // The byte of the boundary nearest `x` in a line. Its letters are measured from the text
        // area, in a cell as in the body, and the mark of a list item is not a letter of the text
        let at_x = |line: &typeset::Line, along: f32, from: f32| {
            let mut byte = line.byte0;
            let body = line.body_cells();
            let base = body.iter().map(|c| c.off).min().unwrap_or(0);
            for c in body {
                if along < from + c.x_mm + c.w_mm * part {
                    break;
                }
                byte = line.byte0 + (c.off + c.ch.len_utf8()) - base;
            }
            byte
        };
        let hit_box = if extend {
            match self.target {
                Target::Cell { table, row, col } => {
                    self.page.cell_boxes.iter().find(|b| (b.table, b.row, b.col) == (table, row, col))
                }
                Target::Body => None,
            }
        } else {
            self.page.cell_boxes.iter().find(|b| {
                x_mm >= b.x_mm && x_mm <= b.x_mm + b.w_mm && y_mm >= b.top_mm && y_mm <= b.top_mm + b.h_mm
            })
        };
        // The line whose letters are nearest the click ([`line_middle_mm`])
        let nearest = |of: &dyn Fn(&typeset::Line) -> bool| {
            self.page.lines.iter().filter(|l| of(l))
                .min_by(|p, q| (line_middle_mm(p) - y_mm).abs().total_cmp(&(line_middle_mm(q) - y_mm).abs()))
        };
        if let Some(b) = hit_box {
            let id = Target::Cell { table: b.table, row: b.row, col: b.col };
            let cell = Some((b.table, b.row, b.col));
            return Some((id, nearest(&|l| l.cell == cell).map_or(0, |l| at_x(l, x_mm, 0.0))));
        }
        if self.page.vertical {
            // Vertical writing: the column (x) picks the line and y the letter
            let vx = pb.mm_x(rel_x);
            let far = |i: usize, line: &typeset::Line| {
                let cx = self.page.vert_x.get(i).copied().unwrap_or(0.0) + LINE_MM / 2.0;
                let end = line.y_mm + line.cells.last().map_or(0.0, |c| c.x_mm + c.w_mm);
                (vx - cx).abs() + (line.y_mm - y_mm).max(y_mm - end).max(0.0) * 0.5
            };
            let (_, line) = self.page.lines.iter().enumerate()
                .filter(|(_, l)| l.from_body && !l.cells.is_empty())
                .min_by(|(i, p), (j, q)| far(*i, p).total_cmp(&far(*j, q)))?;
            return Some((Target::Body, at_x(line, y_mm, line.y_mm)));
        }
        nearest(&|l| l.from_body).map(|l| (Target::Body, at_x(l, x_mm, 0.0)))
    }

    /// Whether a point of the editing area lies on what is selected: a press of the right button
    /// there keeps the selection, and anywhere else it moves the caret (Euro-Office)
    pub(crate) fn point_in_selection(&self, rel_x: f32, rel_y: f32) -> bool {
        let Some((at, byte)) = self.text_point(rel_x, rel_y, false) else { return false };
        if self.extent_is_mixed() {
            return self.range_of().is_some_and(|h| match at {
                Target::Body => h.body.start < h.body.end && byte >= h.body.start && byte <= h.body.end,
                Target::Cell { table, row, col } => h.covers(table, row, col),
            });
        }
        let sel = self.ed.selection();
        sel.start < sel.end && at == self.target && byte >= sel.start && byte <= sel.end
    }

    /// A press of the right button, before its menu opens
    pub(crate) fn right_press(&mut self, x: f32, y: f32) {
        let typing = self.hf_edit.is_some() || self.shape_text.is_some();
        if !typing && self.point_in_selection(x, y) {
            return;
        }
        // The text of a header or of a shape: when the caret lands in what was selected there, the
        // selection comes back
        let place = |w: &Self| (w.hf_edit, w.note_slot, w.hf_slot, w.shape_text);
        let here = |w: &Self| if w.shape_text.is_some() { (w.shape_ed.selection(), w.shape_ed.cursor()) } else { (w.hf_ed.selection(), w.hf_ed.cursor()) };
        let was = typing.then(|| (place(self), here(self)));
        self.extent = None;
        self.click_at(x, y, false);
        // The press of the right button does not drag
        self.shape_drag = None;
        self.draw_drag = None;
        if let Some((_, (sel, cursor))) = was.filter(|(p, _)| *p == place(self)) {
            let at = here(self).1;
            if sel.start < sel.end && at >= sel.start && at <= sel.end {
                let ed = if self.shape_text.is_some() { &mut self.shape_ed } else { &mut self.hf_ed };
                ed.move_to(if cursor == sel.end { sel.start } else { sel.end }, false);
                ed.move_to(cursor, true);
            }
        }
    }

    /// Jump to the bookmark that the link at `byte` of the body names (`w:hyperlink w:anchor`,
    /// 17.16.22). Returns whether there was such a link
    pub(crate) fn follow_anchor_at(&mut self, byte: usize) -> bool {
        let Some(name) = self
            .doc
            .run_at_pos(byte)
            .and_then(|r| r.fmt.link_attrs.as_ref())
            .and_then(|a| a.anchor.clone())
        else {
            return false;
        };
        let Some(range) = self.doc.bookmark_range(&name) else {
            self.status = ui::tf!("bookmark_not_found", name).into();
            return true;
        };
        self.ed.move_to(range.start.min(self.ed.text().len()), false);
        self.follow_caret();
        true
    }

    /// Selects the next match of the search, going through every text of the document (see
    /// `findall.rs`) and round to the start.
    ///
    /// With the scope "this file" it goes on to the next document of the file after the last
    /// match of this one (2026-08-20).
    pub(crate) fn find_next(&mut self) {
        let term = self.find_ed.text().to_string();
        if term.is_empty() {
            self.status = ui::t!("search_term_empty").into();
            return;
        }
        let hits = self.find_hits();
        let at = self.find_step(&hits, true, false);
        // The end of this document is passed: with "this file" the next document comes first
        let around = at.is_none_or(|i| self.find_current(&hits).is_some_and(|c| i <= c));
        if around && self.find_file && self.doc_count() > 1 {
            let (case, whole) = (self.find_case, self.find_whole);
            let n_sheets = self.doc_count();
            for k in 1..n_sheets {
                let i = (self.doc_at + k) % n_sheets;
                let content = self.docs[i].body_text();
                if let Some((at, end)) = crate::search::find_from(&content, &term, 0, case, whole) {
                    self.show_doc(i);
                    self.ed.move_to(at, false);
                    self.ed.move_to(end, true);
                    self.status = ui::tf!("document_4", term, (i + 1).to_string()).into();
                    return;
                }
            }
        }
        match at {
            Some(i) => {
                self.status = "".into();
                self.find_show(&hits[i]);
            }
            None if self.find_file => self.status = ui::tf!("not_file", term).into(),
            None => self.status = ui::tf!("not_document_choose_file", term).into(),
        }
    }

    /// While the search term is typed, the first match at or after the start of the selection is
    /// selected and shown, as Euro-Office does (the keyboard stays in the search box)
    pub(crate) fn find_first(&mut self) {
        let hits = self.find_hits();
        if let Some(i) = self.find_step(&hits, true, true) {
            self.status = "".into();
            self.find_show(&hits[i]);
        }
    }

    /// Opens the comment card on paragraph `pi` of the text the caret is in: for a new comment, or
    /// for the comment `at` of the paragraph
    pub(crate) fn cmt_open(&mut self, pi: usize, at: Option<usize>) {
        self.cmt_was = Some(Box::new(Snapshot::of(self)));
        self.cmt_target = self.target;
        self.cmt_para = pi;
        self.cmt_orig = self.cmt_para_ref().map(|p| p.comments.clone()).unwrap_or_default();
        self.cmt_at = at.unwrap_or(self.cmt_orig.len());
        self.cmt_ed = Editor::new(self.cmt_orig.get(self.cmt_at).map_or("", |c| c.text.as_str()));
        let end = self.cmt_ed.text().len();
        self.cmt_ed.move_to(end, false);
        self.cmt_opened = book::tz::local_now().1;
        self.find_open = false;
        self.hf_edit = None;
        self.cmt_edit = true;
        self.status = ui::t!("editing_comment_attaches_paragraph").into();
    }

    /// The paragraph the comment card is on
    pub(crate) fn cmt_para_ref(&self) -> Option<&typeset::Paragraph> {
        self.note_paragraphs(self.cmt_target).nth(self.cmt_para)
    }

    pub(crate) fn cmt_set(&mut self, comments: Vec<typeset::Comment>) {
        let pi = self.cmt_para;
        let p = match self.cmt_target {
            Target::Body => self.doc.paragraphs_mut().nth(pi),
            Target::Cell { table, row, col } => {
                self.table_mut(table).and_then(|t| t.rows.get_mut(row)?.get_mut(col)?.paragraphs.get_mut(pi))
            }
        };
        if let Some(p) = p {
            p.comments = comments;
        }
    }

    /// Closes the comment card keeping the comment (the Add button). A new comment gets the time
    /// of Add as its date; editing a comment keeps its date. It is one step of Undo
    pub(crate) fn cmt_add(&mut self) {
        let mut now = self.cmt_para_ref().map(|p| p.comments.clone()).unwrap_or_default();
        if self.cmt_at >= self.cmt_orig.len() {
            if let Some(c) = now.get_mut(self.cmt_at) {
                c.date = Some(book::tz::local_now().1);
            }
            self.cmt_set(now.clone());
        }
        self.cmt_edit = false;
        let was = self.cmt_was.take();
        if now != std::mem::take(&mut self.cmt_orig) {
            if let Some(was) = was {
                self.acted = false;
                self.checkpoint_after(*was);
                self.acted = false;
            }
        }
        self.status = "".into();
    }

    /// Closes the comment card and discards what was typed: the comments of the paragraph are
    /// put back as they were when the card opened
    pub(crate) fn cmt_cancel(&mut self) {
        let orig = std::mem::take(&mut self.cmt_orig);
        self.cmt_set(orig);
        self.cmt_was = None;
        self.cmt_edit = false;
        self.status = "".into();
    }

    /// The match before the selection (from the end when there is none before it), as the
    /// "previous result" button of Euro-Office's search panel does
    pub(crate) fn find_prev(&mut self) {
        let term = self.find_ed.text().to_string();
        if term.is_empty() {
            self.status = ui::t!("search_term_empty").into();
            return;
        }
        let hits = self.find_hits();
        match self.find_step(&hits, false, false) {
            Some(i) => {
                self.status = "".into();
                self.find_show(&hits[i]);
            }
            None => self.status = ui::tf!("not_document_choose_file", term).into(),
        }
    }

    /// いま選ばれている一致を置き換えて、次へ。
    pub(crate) fn replace_current(&mut self) {
        if self.protected() {
            self.status =
                ui::t!("protected_read_only_protection").into();
            return;
        }
        self.replace_selected();
    }

    /// 全部置き換える。**何件変えたかを言う**(黙って書き換えない)。
    /// Every text the search goes through, in one step of Undo. A table that is read from a
    /// file and a note that the file brought are not edited.
    pub(crate) fn replace_all(&mut self) {
        if self.protected() {
            self.status =
                ui::t!("protected_read_only_protection").into();
            return;
        }
        self.replace_every();
    }

    /// run_cmd が処理できる id。**リボンの ready はこの表の中に限る**
    /// **押せる見た目のボタンが全部ここに載っているか**の契約。
    ///
    /// 読むのは `wiring_tests` と `tools/wiring_check.py` で、製品の道からは
    /// 呼ばれない — だから「使われていない」と言われるが、**消すと
    /// 「押しても何も起きないボタン」を止める仕掛けが消える**
    #[allow(dead_code)]
    pub(crate) const HANDLED: &'static [&'static str] = &[
        // 図形の並べ替え・整列・束ね(2026-08-30。文書にも図形が入るように
        // なったので、リボンから届くようにしました)
        "img-movefrwd", "img-movebkwd", "img-align", "img-group", "img-wrapping", "shapes-merge",
        "open", "save", "undo", "redo", "selectall", "pdf",
        "bold", "italic", "underline", "strikeout", "fontcolor", "copystyle",
        "superscript", "subscript", "highlight", "clearstyle",
        "align-left", "align-center", "align-right", "align-just", "align-dist",
        "ruby", "direction", "footnote",
        "controls", "form-text", "form-combo", "form-dropdown", "form-checkbox",
        "form-radio", "form-image", "form-email", "form-phone", "form-complex",
        "form-signature", "form-name",
        "colorschemas",
        "ai-furigana",
        "nav", "fit-page", "fit-width", "zoom100", "multipage", "printview",
        "show-toolbar", "show-statusbar", "show-left", "show-right", "terminal", "code-view",
        "incfont", "decfont", "markers", "numbering",
        "incoffset", "decoffset", "linespace", "pagebreak", "hf-menu",
        "instable", "inssymbol", "replace", "changecase", "blankpage",
        "paracolor", "borders", "insimage",
        // 表の中のセルの操作(表の画面と同じ id。的の順 2026-09-04)
        "top", "middle", "bottom", "fillparag",
        "spell", "wordcount", "zoom-in", "zoom-out", "hidenchars", "ruler",
        "fontname", "fontsize",
        "pageorient", "pagesize", "pagemargins",
        "edit-header", "edit-footer", "pagenum",
        "parastyle", "toc", "toc-update", "update-field", "numpages", "datetime",
        "multilevels", "darkmode", "ui-bigger", "ui-smaller", "text-from-file", "add-text", "line-numbers",
        "insshape", "inschart",
        "insequation", "instext", "pagecolor", "comment", "watermark", "bookmarks",
        "caption", "tof", "tof-update", "columns",
        "draw-select", "pen", "highlighter", "eraser", "track-changes", "dropcap", "hyphenation",
        "review-view", "review-prev", "review-next", "review-accept", "review-reject",
        "crossref", "co-addcomment", "co-delcomment", "co-showcomment",
        "prot-doc", "coauth-mode", "co-history", "co-chat",
        "prot-sign", "macros", "macros-record", "macros-pause",
        "inshyperlink",
        "copy", "cut", "paste",
    ];

    /// 画像を読んで、カーソルの段落の下に挿す。
    /// SVG(matplotlib の savefig("図.svg") など)は高精細の PNG に直して貼る。
    #[cfg(test)]
    pub(crate) fn insert_image(&mut self, path: &std::path::Path) {
        self.insert_image_with(path, None);
    }

    /// 同上。`want_w_mm` があれば、その幅で置きます(高さは比例)。
    /// Python が細かく描いた絵を、紙の上では小さく置きたいときに使います
    pub(crate) fn insert_image_with(&mut self, path: &std::path::Path, want_w_mm: Option<f32>) {
        self.insert_image_sized(path, want_w_mm, None, false)
    }

    /// The same, with the size (mm) of a picture copied from this program when `exact` is given
    /// and, when `at_caret`, standing in the line at the caret (a picture pasted); otherwise it
    /// follows the paragraph
    pub(crate) fn insert_image_sized(&mut self, path: &std::path::Path, want_w_mm: Option<f32>, exact: Option<(f32, f32)>, at_caret: bool) {
        // A picture dropped on the text of an .adoc would be lost on saving
        if self.code.is_some() {
            self.status = ui::t!("code_view_not_here").into();
            return;
        }
        if self.view_only {
            self.status = self.protection_message().into();
            return;
        }
        // An .adoc saves a picture as a block of its own (`image::images/…[]`): in the body it
        // goes in a paragraph of its own at the caret; in a table cell it cannot be saved
        let adoc = self.block_pictures();
        if adoc && self.target != Target::Body {
            self.status = ui::t!("code_view_not_here").into();
            return;
        }
        match std::fs::read(path) {
            Ok(bytes) => {
                let is_svg = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
                    || bytes.starts_with(b"<svg")
                    || bytes.starts_with(b"<?xml");
                let (bytes, pw, ph) = if is_svg {
                    match ui::svg_to_png(&bytes, 3.0) {
                        Ok((png, w, h)) => (png, w, h),
                        Err(e) => {
                            self.status = e.into();
                            return;
                        }
                    }
                } else {
                    let Some((pw, ph)) = image_px(&bytes) else {
                        self.status = ui::t!("only_png_jpeg_svg").into();
                        return;
                    };
                    (bytes, pw, ph)
                };
                // 96dpi 相当で置き、行長に収まらなければ比例で縮める
                let mut w_mm = pw as f32 * 25.4 / 96.0;
                let mut h_mm = ph as f32 * 25.4 / 96.0;
                if let Some(want) = want_w_mm.filter(|w| *w > 0.0) {
                    let k = want / w_mm;
                    w_mm *= k;
                    h_mm *= k;
                }
                if let Some((w, h)) = exact.filter(|(w, h)| *w > 0.0 && *h > 0.0) {
                    (w_mm, h_mm) = (w, h);
                }
                let measure = self.pg.measure_mm();
                if w_mm > measure {
                    let k = measure / w_mm;
                    w_mm *= k;
                    h_mm *= k;
                }
                let im = typeset::InlineImage { shape: None,
                    bytes: std::sync::Arc::new(bytes),
                    w_mm,
                    h_mm,
                    tex: None, // ファイルから挿した絵。数式ではない
                    src: None,
                    off: 0,
                    fill: None,
                    parts: Vec::new(), valign: Default::default(),
                };
                // Whatever is selected, the picture goes to the paragraph at the caret only
                if adoc {
                    self.make_empty_para_at_caret();
                }
                let cur = self.ed.cursor();
                self.ed.move_to(cur, false);
                // Where in the paragraph's text it stands: at the caret for a pasted picture
                let (_, b0) = self.cursor_para();
                let local = cur.saturating_sub(b0);
                let mut im = im;
                if at_caret && self.target == Target::Body && !adoc {
                    im.off = local;
                }
                self.para(|p| {
                    // Only into images_new: the layout draws both images (from the original
                    // file) and images_new (added by this program), so a picture in both would
                    // be drawn twice on the screen and the paper
                    p.images_new.push(im.clone());
                });
                self.status = if is_svg {
                    ui::t!("svg_inserted_high_resolution").into()
                } else if at_caret {
                    ui::t!("copied_2").into()
                } else {
                    ui::t!("image_inserted_attached_below").into()
                };
            }
            Err(e) => self.status = ui::tf!("cant_read", e).into(),
        }
    }

    /// Puts the text of a file in at the caret, in one step of undo. A docx comes with its
    /// character formats, paragraph formats, lists and tables; what it holds that cannot come
    /// along (pictures, headers, footers, shapes) is said in the notes and the status bar.
    pub(crate) fn insert_text_from(&mut self, path: &std::path::Path) {
        let is_docx = path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("docx"));
        if is_docx {
            let read = std::fs::File::open(path).map_err(|e| e.to_string()).and_then(ooxml::read);
            let (d, rep) = match read {
                Ok(x) => x,
                Err(e) => {
                    self.status = ui::tf!("cant_read", e).into();
                    return;
                }
            };
            if !rep.is_lossless() {
                self.notes = rep
                    .unsupported
                    .iter()
                    .map(|(n, c)| SharedString::from(format!("{n} × {c}")))
                    .collect();
            }
            let blocks: Vec<typeset::Block> = d.blocks.clone();
            let text = d.body_text();
            if blocks.is_empty() || (text.is_empty() && !blocks.iter().any(|b| matches!(b, typeset::Block::Table(_)))) {
                self.status = ui::t!("file_empty").into();
                return;
            }
            self.switch_target(Target::Body);
            self.checkpoint(false); // text from a file
            if self.ed.has_selection() {
                self.ed.insert("");
                self.doc.set_body_text_at(self.ed.text(), self.ed.last_splice());
            }
            if self.paste_blocks(&blocks) {
                let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                let dropped = if rep.is_lossless() { String::new() } else { format!(" ({})", self.notes.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(" / ")) };
                self.status = format!("{}{dropped}", ui::tf!("inserted_characters", name, text.chars().count())).into();
                return;
            }
            // The caret is where blocks cannot be put (a form field): the text alone
            handler::replace(self, None, &text);
            return;
        }
        let text = match std::fs::read(path) {
            Ok(b) => match String::from_utf8(b) {
                Ok(t) => t,
                Err(_) => {
                    // The character code is not guessed (refusing is better than putting in garbled text)
                    self.status = ui::t!("only_utf_8_text").into();
                    return;
                }
            },
            Err(e) => {
                self.status = ui::tf!("cant_read", e).into();
                return;
            }
        };
        if text.is_empty() {
            self.status = ui::t!("file_empty").into();
            return;
        }
        self.switch_target(Target::Body);
        handler::replace(self, None, &text);
        self.status = ui::tf!("inserted_characters", path.file_name().unwrap_or_default().to_string_lossy(), text.chars().count())
        .into();
    }

    /// 開くファイルを選ぶ(**ダイアログは別のスレッド**)。
    pub(crate) fn open_dialog(&mut self, cx: &mut Context<Self>) {
        let ask = cx.background_executor().spawn(async {
            rfd::FileDialog::new()
                // ネイティブ(.adoc)を先頭に — 既定で見えるのがこちら
                .add_filter(ui::t!("officework_document"), &["adoc", "asciidoc"])
                .add_filter(ui::t!("word_documents_html"), &["docx", "doc", "dotx", "html", "htm"])
                .add_filter(ui::t!("odt_document"), &["odt", "ott"])
                .add_filter("Markdown", &["md"])
                // マクロの .py もここから開く(素の文字のまま往復する)
                .add_filter(ui::t!("macros_plain_text"), &["py", "txt", "toml", "json", "csv"])
                .pick_file()
        });
        cx.spawn(async move |this, cx| {
            let r = ask.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(p) = r {
                    this.open(p);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Backspace right after a footnote or endnote mark of a file takes the mark (Euro-Office
    /// deletes it as one character). Such a mark holds no letters, so the text editor does not
    /// see it. With Track Changes on the mark is left as it is
    fn remove_note_mark_before_caret(&mut self) -> bool {
        if self.track || self.protected() || self.hf_edit.is_some() || self.in_panel() || !self.ed.selection().is_empty() {
            return false;
        }
        let at = self.ed.cursor();
        let target = self.target;
        let mut head = 0usize;
        let place = self.note_paragraphs(target).enumerate().find_map(|(pi, p)| {
            let mut off = head;
            head += p.text_len() + 1;
            p.runs.iter().enumerate().find_map(|(ri, r)| {
                let mark = off == at && r.text.is_empty() && r.fmt.footnote.is_some();
                off += r.text.len();
                mark.then_some((pi, ri))
            })
        });
        let Some((pi, ri)) = place else { return false };
        self.flush_target();
        self.checkpoint_always();
        match target {
            Target::Body => {
                if let Some(p) = self.doc.paragraphs_mut().nth(pi) {
                    p.runs.remove(ri);
                }
            }
            Target::Cell { table, row, col } => {
                let tables = self.doc.blocks.iter_mut().filter_map(|b| match b {
                    typeset::Block::Table(t) => Some(t),
                    _ => None,
                });
                if let Some(p) = tables.skip(table).take(1).next().and_then(|t| t.rows.get_mut(row)?.get_mut(col)?.paragraphs.get_mut(pi)) {
                    p.runs.remove(ri);
                }
            }
        }
        self.dirty = true;
        self.relayout_keep();
        true
    }

    /// The paragraphs of the text the caret is in
    pub(crate) fn note_paragraphs(&self, target: Target) -> Box<dyn Iterator<Item = &typeset::Paragraph> + '_> {
        match target {
            Target::Body => Box::new(self.doc.paragraphs()),
            Target::Cell { table, row, col } => Box::new(
                self.doc.tables().nth(table).and_then(|t| t.rows.get(row)?.get(col)).into_iter().flat_map(|c| c.paragraphs.iter()),
            ),
        }
    }

    pub(crate) fn backspace(&mut self, _: &ui::Backspace, _: &mut Window, cx: &mut Context<Self>) {
        if self.sym_typing() {
            self.editor().backspace();
            self.on_edited();
            cx.notify();
            return;
        }
        if self.keys_go_to_box() {
            self.editor().backspace();
            self.on_edited();
            cx.notify();
            return;
        }
        if self.shape_text.is_some() {
            self.checkpoint(true);
            self.editor().backspace();
            self.on_edited();
            cx.notify();
            return;
        }
        if self.shape_delete_picked() {
            cx.notify();
            return;
        }
        if self.drawing_delete_selected() {
            cx.notify();
            return;
        }
        // A selection across the body and a table goes as a whole (Word's way)
        let all = self.all_selected();
        if self.extent.is_some() {
            self.extent_remove();
            self.plain_after_all(all);
            cx.notify();
            return;
        }
        self.take_para_mark();
        // 項目の頭では、まず印、次に字下げを外す(Word と同じ)
        if self.backspace_at_para_head() {
            cx.notify();
            return;
        }
        if self.remove_note_mark_before_caret() {
            cx.notify();
            return;
        }
        if self.join_over_table(false) {
            cx.notify();
            return;
        }
        if !self.delete_across_marks() {
            self.drop_drawings_of_selection();
            self.checkpoint(true);
            self.editor().backspace();
            self.on_edited();
        }
        self.plain_after_all(all);
        cx.notify();
    }
    pub(crate) fn delete(&mut self, _: &ui::Delete, _: &mut Window, cx: &mut Context<Self>) {
        if self.sym_typing() {
            self.editor().delete();
            self.on_edited();
            cx.notify();
            return;
        }
        if self.keys_go_to_box() {
            self.editor().delete();
            self.on_edited();
            cx.notify();
            return;
        }
        if self.shape_text.is_some() {
            self.checkpoint(true);
            self.editor().delete();
            self.on_edited();
            cx.notify();
            return;
        }
        if self.shape_delete_picked() {
            cx.notify();
            return;
        }
        if self.drawing_delete_selected() {
            cx.notify();
            return;
        }
        // A selection across the body and a table goes as a whole (Word's way)
        let all = self.all_selected();
        if self.extent.is_some() {
            self.extent_clear();
            self.plain_after_all(all);
            cx.notify();
            return;
        }
        if self.join_over_table(true) {
            cx.notify();
            return;
        }
        self.take_para_mark();
        if !self.delete_across_marks() {
            self.drop_drawings_of_selection();
            self.checkpoint(true);
            self.editor().delete();
            self.on_edited();
        }
        self.plain_after_all(all);
        cx.notify();
    }
    pub(crate) fn left(&mut self, _: &ui::Left, _: &mut Window, cx: &mut Context<Self>) {
        if self.form_pop_key(crate::formpop::FormKey::Left) {
            cx.notify();
            return;
        }
        if self.symbol_key(face::symbols::Move::Left) {
            cx.notify();
            return;
        }
        if self.fl_takes_keys() {
            self.fl_tree.select_side(false);
            cx.notify();
            return;
        }
        if !self.nav_horizontal(false, false) {
            self.editor().move_char(false, false);
        }
        cx.notify();
    }
    pub(crate) fn right(&mut self, _: &ui::Right, _: &mut Window, cx: &mut Context<Self>) {
        if self.form_pop_key(crate::formpop::FormKey::Right) {
            cx.notify();
            return;
        }
        if self.symbol_key(face::symbols::Move::Right) {
            cx.notify();
            return;
        }
        if self.fl_takes_keys() {
            self.fl_tree.select_side(true);
            cx.notify();
            return;
        }
        // At the end of a field that ends its paragraph the first press steps out of the field
        // (the caret stays, the next typed text is outside it); the next press goes on
        if self.keys_go_to_body() && self.extent.is_none() {
            // Filling in a form: Right at the end of a field stays in it, as in Euro-Office
            // (CInlineLevelSdt.Get_RightPos); Tab goes on to the next field
            if self.field_end_holds_caret() {
                cx.notify();
                return;
            }
            let at = self.ed.cursor();
            let para_end = self.ed.text()[at..].chars().next().map_or(true, |c| c == '\n');
            if para_end && self.sdt_step_out() {
                cx.notify();
                return;
            }
        }
        if !self.nav_horizontal(true, false) {
            self.editor().move_char(true, false);
        }
        cx.notify();
    }
    pub(crate) fn select_left(&mut self, _: &ui::SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        if !self.nav_horizontal(false, true) {
            self.editor().move_char(false, true);
        }
        cx.notify();
    }
    pub(crate) fn select_right(&mut self, _: &ui::SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        if !self.nav_horizontal(true, true) {
            self.editor().move_char(true, true);
        }
        cx.notify();
    }
    pub(crate) fn select_all(&mut self, _: &ui::SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.select_all_here();
        cx.notify();
    }
    /// Ctrl+A: the text of the field that has the keys (the size box, a panel) or the document
    pub(crate) fn select_all_here(&mut self) {
        self.select_all_doc();
    }
    pub(crate) fn word_left(&mut self, _: &ui::WordLeft, _: &mut Window, cx: &mut Context<Self>) {
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.word_move(false, false);
            }
            cx.notify();
            return;
        }
        if !self.nav_horizontal(false, false) {
            self.word_move(false, false);
        }
        cx.notify();
    }
    pub(crate) fn word_right(&mut self, _: &ui::WordRight, _: &mut Window, cx: &mut Context<Self>) {
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.word_move(true, false);
            }
            cx.notify();
            return;
        }
        if !self.nav_horizontal(true, false) {
            self.word_move(true, false);
        }
        cx.notify();
    }
    pub(crate) fn select_word_left(&mut self, _: &ui::SelectWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.word_move(false, true);
            }
            cx.notify();
            return;
        }
        if !self.nav_horizontal(false, true) {
            self.word_move(false, true);
        }
        cx.notify();
    }
    pub(crate) fn select_word_right(&mut self, _: &ui::SelectWordRight, _: &mut Window, cx: &mut Context<Self>) {
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.word_move(true, true);
            }
            cx.notify();
            return;
        }
        if !self.nav_horizontal(true, true) {
            self.word_move(true, true);
        }
        cx.notify();
    }
    pub(crate) fn a_context_menu(&mut self, _: &ui::ContextMenu, _: &mut Window, cx: &mut Context<Self>) {
        // キーボードから: キャレットのそばに出す
        let (x, y, _) = self.caret_xy();
        let pb = self.page_box();
        self.menu_at = Some((pb.px_x(x) + 8.0, pb.px_y(y) + 8.0));
        cx.notify();
    }

    pub(crate) fn a_cancel(&mut self, _: &ui::Cancel, _: &mut Window, cx: &mut Context<Self>) {
        self.cancel_now(cx);
    }

    /// Esc の中身。窓を要らないので、受け口の「押す」(`press` の id `escape`)からも呼べる
    pub fn cancel_now(&mut self, cx: &mut Context<Self>) {
        // The warning window closes with Esc (the answer is No)
        if self.close_msg() {
            cx.notify();
            return;
        }
        // The macros dialog: Esc closes the window on top, then the dialog
        if self.macro_dlg.is_some() {
            self.macro_key_escape(cx);
            cx.notify();
            return;
        }
        // Esc closes the open drop-downs first
        if self.popups_close_all() {
            cx.notify();
            return;
        }
        // The Symbol window: Esc closes its drop-down, then the window (when it has the keys)
        if let Some(w) = self.sym.as_mut().filter(|w| w.typing()) {
            if w.dlg.menu != 0 {
                w.dlg.menu = 0;
            } else {
                self.sym = None;
            }
            cx.notify();
            return;
        }
        if std::mem::take(&mut self.find_scope_menu) {
            cx.notify();
            return;
        }
        // パネルの焦点は Esc で本文へ返す(パネルは開いたまま)
        if self.fl_focus {
            self.fl_focus = false;
            self.status = ui::t!("back_text_editing").into();
            cx.notify();
            return;
        }
        // A ribbon shown for the moment (the toolbar is collapsed): Esc puts it away
        if self.tb_peek {
            self.tb_peek = false;
            cx.notify();
            return;
        }
        // Typing in a shape: Esc leaves its text (the shape stays selected)
        if self.shape_text_end() {
            cx.notify();
            return;
        }
        // The highlight pen is on: Esc puts it away
        if self.pen.take().is_some() {
            self.status = ui::t!("back_text_editing").into();
            cx.notify();
            return;
        }
        // The format painter waits for a selection: Esc drops it
        if self.painter.take().is_some() {
            self.status = ui::t!("back_text_editing").into();
            cx.notify();
            return;
        }
        // A line of a table is dragged: Esc leaves it where it was
        if self.table_drag.take().is_some() {
            cx.notify();
            return;
        }
        // A shape waits to be drawn: Esc drops it
        if self.shape_draw.take().is_some() {
            self.shape_draw_rect = None;
            self.status = ui::t!("back_text_editing").into();
            cx.notify();
            return;
        }
        // 道具 → メニュー → 検索のパネル → ヘッダーのパネル → 一覧のパネル、の順で戻す
        if self.tool.take().is_some() {
            self.ink_cur = None;
            self.status = ui::t!("back_text_editing").into();
            cx.notify();
            return;
        }
        if self.menu_at.take().is_some() {
            cx.notify();
            return;
        }
        if self.pw_open {
            self.pw_open = false;
            self.pw_unprotect = false;
            self.pw_pending = None;
            self.pw_recover = None;
            self.status = "".into();
            cx.notify();
            return;
        }
        if self.tab == 0 {
            // ファイルのページ。欄 → ページの順で閉じる
            if self.file_field.take().is_some() {
                cx.notify();
                return;
            }
            self.tab = self.prev_tab;
            cx.notify();
            return;
        }
        // A dialog closes on the first Esc even when a text field has focus; an open
        // drop-down list inside it closes first.
        if self.dlg.is_some() {
            if self.rp_combo.take().is_none() {
                self.dlg_close();
            }
            cx.notify();
            return;
        }
        if self.rp_field.take().is_some() || self.rp_combo.take().is_some() {
            cx.notify();
            return;
        }
        if self.find_typing() {
            self.find_open = false;
            cx.notify();
            return;
        }
        // A picked drawing of the header is let go before the header (Euro-Office)
        if self.hf_edit.is_some() && self.let_go_of_drawing() {
            cx.notify();
            return;
        }
        if self.hf_edit.take().is_some() {
            self.status = "".into();
            cx.notify();
            return;
        }
        if self.cmt_name_edit {
            self.cmt_name_edit = false;
            self.zone_edit = false;
            self.status = "".into();
            cx.notify();
            return;
        }
        if self.cmt_edit {
            self.cmt_cancel();
            cx.notify();
            return;
        }
        if self.wm_edit {
            self.wm_edit = false;
            self.status = "".into();
            cx.notify();
            return;
        }
        if self.style_new.is_some() {
            self.style_new = None;
            self.status = ui::t!("cancelled_new_style").into();
            cx.notify();
            return;
        }
        if self.bm_open {
            self.bm_open = false;
            self.status = "".into();
            cx.notify();
            return;
        }
        if self.xr_open {
            self.xr_open = false;
            self.status = "".into();
            cx.notify();
            return;
        }
        if self.url_open || self.fm_field.is_some() || self.fm_open || self.lk_open {
            if self.fm_field.take().is_none() {
                self.url_open = false;
                self.fm_open = false;
                self.lk_open = false;
            }
            self.status = "".into();
            cx.notify();
            return;
        }
        if self.quit_ask {
            self.quit_ask = false;
            self.status = ui::t!("quit_cancelled").into();
            cx.notify();
            return;
        }
        if self.fl_job.is_some() || self.tbl_open || self.rb_open || self.eq_open
            || self.sd_open
        {
            self.fl_job = None;
            self.tbl_open = false;
            self.rb_open = false;
            self.eq_open = false;
            self.sd_open = false;
            self.sd_naming = false;
            self.status = "".into();
            cx.notify();
            return;
        }
        if self.hist_open || self.chat_open {
            self.hist_open = false;
            self.chat_open = false;
            self.status = "".into();
            cx.notify();
            return;
        }
        if self.open_list.is_some() {
            self.font_filter = None;
            self.pick_sel = 0;
            self.open_list = None;
            cx.notify();
            return;
        }
        // Nothing else is open: a picked drawing or shape is let go, and the keys are the text's
        if self.let_go_of_drawing() {
            cx.notify();
        }
    }

    /// The picked drawing or shape is not picked any more. Returns whether there was one
    fn let_go_of_drawing(&mut self) -> bool {
        if self.draw_sel.is_none() && self.shape_sel.is_none() {
            return false;
        }
        self.draw_sel = None;
        self.shape_sel = None;
        self.shape_pick.clear();
        self.draw_grp.clear();
        self.draw_drag = None;
        self.shape_drag = None;
        self.status = "".into();
        true
    }

    /// 文字飾りの割り当て(本家 Ctrl+B / I / U / 5)。リボンのボタンと同じ道。
    /// **calc と writer の両方に置く** — 片方だけだと「キーの嘘」になる
    /// Ctrl+P = 印刷(こちらは PDF に出す)。F11 = 全画面。
    /// Ctrl+Shift+S = 名前を付けて保存。**calc と両方に置く**
    pub(crate) fn do_print(&mut self, _: &ui::Print, _: &mut Window, cx: &mut Context<Self>) {
        // A part has no file dialogs and no window of its own to change
        if self.part.is_some() {
            return;
        }
        self.print_page_open(cx);
        cx.notify();
    }

    /// Opens File > Print (settings and preview) over the document, as Euro-Office does for
    /// Ctrl+P and the quick-access Print icon; leaving it returns to the open tab.
    pub(crate) fn print_page_open(&mut self, cx: &mut Context<Self>) {
        if self.tab != 0 {
            self.prev_tab = self.tab.max(1);
            self.tab = 0;
            // A part with a ribbon has no File page
            self.part_leave_file_tab();
        }
        self.file_menu_click("f-print", cx);
    }
    pub(crate) fn do_fullscreen(&mut self, _: &ui::FullScreen, window: &mut Window, cx: &mut Context<Self>) {
        if self.part.is_some() {
            return;
        }
        window.toggle_fullscreen();
        cx.notify();
    }
    pub(crate) fn do_save_as_key(&mut self, _: &ui::SaveAs, _: &mut Window, cx: &mut Context<Self>) {
        if self.part.is_some() {
            return;
        }
        self.save_as(cx);
        cx.notify();
    }

    /// Ctrl+0 = 表示の倍率を等倍に戻す。**calc と両方に置く**
    pub(crate) fn do_zoom_reset(&mut self, _: &ui::ZoomReset, _: &mut Window, cx: &mut Context<Self>) {
        self.zoom = 1.0;
        self.status = ui::t!("zoom_back_100").into();
        cx.notify();
    }
    /// F1 = 手引きの在り処。**窓を開かない** — 別の窓を出すより、
    /// 読む物がどこにあるかを一行で言うほうが早い
    pub(crate) fn do_help(&mut self, _: &ui::Help, _: &mut Window, cx: &mut Context<Self>) {
        self.status = ui::t!(
            "manual_docs_ja_writer"
        )
        .into();
        cx.notify();
    }
    /// Ctrl+; = 今日の日付、Ctrl+: = いまの時刻。**値として入れる** —
    /// 関数だと開き直すたびに変わり、日付印にならない
    pub(crate) fn do_ins_date(&mut self, _: &ui::InsDate, _: &mut Window, cx: &mut Context<Self>) {
        self.insert_stamp(false, cx);
    }
    pub(crate) fn do_ins_time(&mut self, _: &ui::InsTime, _: &mut Window, cx: &mut Context<Self>) {
        self.insert_stamp(true, cx);
    }
    /// F9 = update the fields of the selection, or the field at the caret
    /// (Euro-Office's UpdateFields)
    pub(crate) fn do_update_fields(&mut self, _: &ui::UpdateFields, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("update-field", cx);
        cx.notify();
    }
    pub(crate) fn insert_stamp(&mut self, time: bool, cx: &mut Context<Self>) {
        let stamp = ui::now_stamp();
        let Some((date, clock)) = stamp.split_once(' ') else {
            // 黙って空を入れない
            self.status = ui::t!("couldnt_get_current_time").into();
            cx.notify();
            return;
        };
        let now = if time { clock } else { date };
        // 打鍵とは別の1手にする(Ctrl+Z で日付だけ消える)
        self.key_checkpoint(false);
        self.editor().insert(now);
        self.on_edited();
        self.status = ui::tf!("put_value_wont_change", now).into();
        cx.notify();
    }

    pub(crate) fn do_bold(&mut self, _: &ui::Bold, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("bold", cx);
        cx.notify();
    }
    pub(crate) fn do_italic(&mut self, _: &ui::Italic, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("italic", cx);
        cx.notify();
    }
    pub(crate) fn do_underline(&mut self, _: &ui::Underline, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("underline", cx);
        cx.notify();
    }
    /// Ctrl+K opens the hyperlink dialog, as in Euro-Office
    pub(crate) fn do_ins_link(&mut self, _: &ui::InsLink, _: &mut Window, cx: &mut Context<Self>) {
        self.dlg_open_link();
        cx.notify();
    }
    pub(crate) fn do_strikeout(&mut self, _: &ui::Strikeout, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("strikeout", cx);
        cx.notify();
    }
    /// Ctrl+F: the panel, with the caret in the search box
    pub(crate) fn do_find(&mut self, _: &ui::Find, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("replace", cx);
        self.find_field = 0;
        cx.notify();
    }
    /// Ctrl+H: the same panel; the replace box when text was selected
    pub(crate) fn do_find_replace(&mut self, _: &ui::FindReplace, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("replace", cx);
        cx.notify();
    }
    pub(crate) fn doc_home(&mut self, _: &ui::DocHome, _: &mut Window, cx: &mut Context<Self>) {
        self.doc_edge_key(false, false, cx);
    }
    pub(crate) fn doc_end(&mut self, _: &ui::DocEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.doc_edge_key(true, false, cx);
    }
    /// Ctrl+Shift+Home / Ctrl+Shift+End: select to the start (end) of the document
    pub(crate) fn select_doc_home(&mut self, _: &ui::SelectDocHome, _: &mut Window, cx: &mut Context<Self>) {
        self.doc_edge_key(false, true, cx);
    }
    pub(crate) fn select_doc_end(&mut self, _: &ui::SelectDocEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.doc_edge_key(true, true, cx);
    }
    fn doc_edge_key(&mut self, end: bool, extend: bool, cx: &mut Context<Self>) {
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.doc_edge(end, extend);
            }
        } else {
            self.nav_doc_edge(end, extend);
        }
        cx.notify();
    }
    /// Tab で段落を1段深く、Shift+Tab で1段浅く。
    /// リストではレベル(印も変わる)、普通の段落ではインデントとして効く。
    /// **表の中では隣のセルへ**(Word と同じ)。
    pub(crate) fn a_tab(&mut self, _: &ui::Tab, _: &mut Window, cx: &mut Context<Self>) {
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.indent(false);
            }
            cx.notify();
            return;
        }
        if self.hf_tab(false) {
            cx.notify();
            return;
        }
        if self.tab_for_the_front(true) {
            cx.notify();
            return;
        }
        if self.form_tab(true) {
            cx.notify();
            return;
        }
        if self.cell_step(true) {
            cx.notify();
            return;
        }
        // Euro-Office (Document.js, key Tab): Tab moves the paragraph only at its start when it is
        // in a list, or has text and no tab stops; anywhere else it types a tab character
        if self.tab_types_a_tab() {
            self.checkpoint(true);
            self.editor().insert("\t");
            self.on_edited();
            cx.notify();
            return;
        }
        self.tab_moves(true);
        cx.notify();
    }

    /// Tab and Shift+Tab in a header or footer: the next cell of a table, else as in the body
    fn hf_tab(&mut self, back: bool) -> bool {
        if !self.keys_go_to_hf() || self.menu_at.is_some() || self.open_list.is_some() || self.dialog_open() {
            return false;
        }
        if self.hf_next_cell(back) {
            return true;
        }
        if self.tab_types_a_tab() {
            self.checkpoint(true);
            self.editor().insert("\t");
            self.on_edited();
        } else {
            self.tab_moves(!back);
        }
        true
    }

    /// Whether the paragraph of the caret is a list item, by itself or by its style
    fn tab_in_list(&self) -> bool {
        let hf = self.keys_go_to_hf();
        let pi = if hf { self.hf_ed.text()[..self.hf_ed.cursor()].matches('\n').count() } else { self.cursor_para().0 };
        let p = if hf { self.hf_paras().get(pi) } else { self.doc.paragraphs().nth(pi) };
        p.is_some_and(|p| crate::fmtscope::eff_list(p, &self.style_lists()) != typeset::ListKind::None)
    }

    /// Whether Tab types a tab character at the caret (the body or a header, no table cell): a selection that
    /// reaches into another paragraph moves the paragraphs; so does a caret (or the start of a
    /// selection) at the start of a list item or of a paragraph that has text and no tab stops
    fn tab_types_a_tab(&self) -> bool {
        let hf = self.keys_go_to_hf();
        if !hf && (self.target != Target::Body || !self.keys_go_to_body()) || self.view_only {
            return false;
        }
        let sel = self.scope_ed().selection();
        let (pi, b0) = if hf {
            let before = &self.hf_ed.text()[..self.hf_ed.cursor()];
            (before.matches('\n').count(), before.rfind('\n').map_or(0, |i| i + 1))
        } else {
            self.cursor_para()
        };
        let Some(p) = (if hf { self.hf_paras().get(pi) } else { self.doc.paragraphs().nth(pi) }) else { return false };
        let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
        // The caret stands at either end of the selection, in the last or in the first paragraph
        if sel.end > b0 + len || sel.start < b0 {
            return false;
        }
        let at_start = sel.start == b0;
        let in_list = crate::fmtscope::eff_list(p, &self.style_lists()) != typeset::ListKind::None;
        let moves = at_start && (in_list || (len > 0 && p.tab_stops.is_empty()));
        !moves
    }
    pub(crate) fn a_shift_tab(&mut self, _: &ui::ShiftTab, _: &mut Window, cx: &mut Context<Self>) {
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.indent(true);
            }
            cx.notify();
            return;
        }
        if self.hf_tab(true) {
            cx.notify();
            return;
        }
        if self.tab_for_the_front(false) {
            cx.notify();
            return;
        }
        if self.form_tab(false) {
            cx.notify();
            return;
        }
        if self.cell_step(false) {
            cx.notify();
            return;
        }
        // The same rule as Tab: Euro-Office types a tab character here as well
        if self.tab_types_a_tab() {
            self.checkpoint(true);
            self.editor().insert("\t");
            self.on_edited();
            cx.notify();
            return;
        }
        self.tab_moves(false);
        cx.notify();
    }

    /// Tab where it moves the paragraph. In a list it is the button of the ribbon, as in
    /// Euro-Office (`Paragraph.Add_Tab`), also when the list comes from the style
    fn tab_moves(&mut self, deeper: bool) {
        if self.tab_in_list() {
            self.indent_button(deeper);
        } else {
            self.para(|p| p.indent = if deeper { (p.indent + 1).min(8) } else { p.indent.saturating_sub(1) });
        }
    }

    /// 表の中の Tab(`forward`)と Shift+Tab。隣のセルへ動いたら真。
    ///
    /// 行の右端では次の行の左端へ。**最後のセルで Tab を押すと、Word と
    /// 同じで行を1つ足してそこへ動きます。** 最初のセルで Shift+Tab を
    /// 押しても動きません。動いた先のセルの字は選んだ状態になります
    /// (打つと置き換わります。Word と同じ)。
    pub(crate) fn cell_step(&mut self, forward: bool) -> bool {
        let Some((ti, row, col, ..)) = self.cursor_table() else { return false };
        // The cells in reading order. The rows may differ in the number of their cells, and the
        // lower parts of a merged cell are no cells of their own
        let cells: Vec<(usize, usize)> = self.doc.tables().nth(ti).map_or(vec![], |t| {
            let of_row = |(r, row): (usize, &Vec<typeset::Cellbox>)| {
                let own = |c: &typeset::Cellbox| c.v_merge != typeset::VMerge::Continue && c.row_pad.is_none();
                row.iter().enumerate().filter(|(_, c)| own(c)).map(|(c, _)| (r, c)).collect::<Vec<_>>()
            };
            t.rows.iter().enumerate().flat_map(of_row).collect()
        });
        let next = if forward {
            cells.iter().find(|c| **c > (row, col)).copied()
        } else {
            cells.iter().rev().find(|c| **c < (row, col)).copied()
        };
        let (nr, nc) = match next {
            Some(c) => c,
            None if forward => {
                // 打鍵の道なので、命令の旗を倒してから行を足す(1手で戻せる)
                self.acted = false;
                self.table_add_row(true);
                self.acted = false;
                // The first cell of the new row
                let new = self.cursor_table().map_or(row + 1, |c| c.1);
                let pads = self.doc.tables().nth(ti).and_then(|t| t.rows.get(new)).map_or(0, |r| r.iter().take_while(|c| c.row_pad.is_some()).count());
                (new, pads)
            }
            None => {
                self.status = ui::t!("first_cell_of_table").into();
                return true;
            }
        };
        let len = self.doc.tables().nth(ti).and_then(|t| t.rows.get(nr)).map_or(0, |r| r.len());
        if len == 0 {
            return true;
        }
        let nc = nc.min(len - 1);
        self.switch_target(Target::Cell { table: ti, row: nr, col: nc });
        self.ed.select_all();
        self.follow_caret();
        true
    }

    pub(crate) fn page_up(&mut self, _: &ui::PageUp, _: &mut Window, cx: &mut Context<Self>) {
        if self.sym_typing() {
            return;
        }
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.page(false, false);
            }
            cx.notify();
            return;
        }
        self.page_move(false);
        cx.notify();
    }
    pub(crate) fn page_down(&mut self, _: &ui::PageDown, _: &mut Window, cx: &mut Context<Self>) {
        if self.sym_typing() {
            return;
        }
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.page(true, false);
            }
            cx.notify();
            return;
        }
        self.page_move(true);
        cx.notify();
    }
    /// Shift+PageUp / Shift+PageDown: select by a page
    pub(crate) fn select_page_up(&mut self, _: &ui::SelectPageUp, _: &mut Window, cx: &mut Context<Self>) {
        self.select_page(false);
        cx.notify();
    }
    pub(crate) fn select_page_down(&mut self, _: &ui::SelectPageDown, _: &mut Window, cx: &mut Context<Self>) {
        self.select_page(true);
        cx.notify();
    }
    fn select_page(&mut self, down: bool) {
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.page(down, true);
            }
            return;
        }
        if self.keys_go_to_body() {
            self.page_move_select(down, true);
        } else {
            let n = if down { self.editor_ref().text().len() } else { 0 };
            self.editor().move_to(n, true);
        }
    }
    /// Shift+Home / Shift+End: select to the start (end) of the line
    pub(crate) fn select_home(&mut self, _: &ui::SelectHome, _: &mut Window, cx: &mut Context<Self>) {
        self.select_line_edge(false);
        cx.notify();
    }
    pub(crate) fn select_end(&mut self, _: &ui::SelectEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.select_line_edge(true);
        cx.notify();
    }
    fn select_line_edge(&mut self, end: bool) {
        if self.keys_go_to_shape() {
            self.shape_line_edge(end, true);
            return;
        }
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                if end { p.end(true) } else { p.home(true) }
                return;
            }
        } else if self.keys_go_to_body() || self.keys_go_to_hf() {
            self.nav_line_edge(end, true);
            return;
        }
        let n = if end { self.editor_ref().text().len() } else { 0 };
        self.editor().move_to(n, true);
    }
    pub(crate) fn up(&mut self, _: &ui::Up, _: &mut Window, cx: &mut Context<Self>) {
        if self.form_pop_key(crate::formpop::FormKey::Up) {
            cx.notify();
            return;
        }
        if self.keys_go_to_shape() {
            self.shape_line_move(false, false);
            cx.notify();
            return;
        }
        if self.symbol_key(face::symbols::Move::Up) {
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.move_line(false, false);
            }
            cx.notify();
            return;
        }
        if self.fl_takes_keys() {
            self.fl_tree.select_step(false);
            cx.notify();
            return;
        }
        if self.send_list(false) {
            cx.notify();
            return;
        }
        self.nav_vertical(false, false);
        cx.notify();
    }
    pub(crate) fn down(&mut self, _: &ui::Down, _: &mut Window, cx: &mut Context<Self>) {
        if self.form_pop_key(crate::formpop::FormKey::Down) {
            cx.notify();
            return;
        }
        if self.keys_go_to_shape() {
            self.shape_line_move(true, false);
            cx.notify();
            return;
        }
        if self.symbol_key(face::symbols::Move::Down) {
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.move_line(true, false);
            }
            cx.notify();
            return;
        }
        if self.fl_takes_keys() {
            self.fl_tree.select_step(true);
            cx.notify();
            return;
        }
        if self.send_list(true) {
            cx.notify();
            return;
        }
        self.nav_vertical(true, false);
        cx.notify();
    }

    /// **一覧が開いていれば ↑↓ は選択を送る**(手順2)。送ったら真。
    /// 表の画面と同じ作法で、端では止まります(巡回しません — どちらが
    /// 端かが分からなくなるため)。
    pub(crate) fn send_list(&mut self, downward: bool) -> bool {
        // **記号の一覧は ↑↓ で送りません**(セルの並びなので、行の中を
        // 動くのと段を動くのが別物になります。前からの形を保ちます)
        let kind = match self.open_list {
            Some(k) if k != "inssymbol" => k,
            _ => return false,
        };
        let n = self.n_items(kind);
        if n == 0 {
            return true;
        }
        // The first arrow key only shows the row when none was highlighted
        let first = !self.pick_kbd && !matches!(kind, "fontname" | "fontsize");
        self.pick_kbd = true;
        if first {
            self.pick_sel = 0;
            return true;
        }
        self.pick_sel = if downward {
            (self.pick_sel + 1).min(n - 1)
        } else {
            self.pick_sel.saturating_sub(1)
        };
        true
    }
    pub(crate) fn select_up(&mut self, _: &ui::SelectUp, _: &mut Window, cx: &mut Context<Self>) {
        if self.keys_go_to_shape() {
            self.shape_line_move(false, true);
            cx.notify();
            return;
        }
        if self.sym_typing() {
            return;
        }
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.move_line(false, true);
            }
            cx.notify();
            return;
        }
        self.nav_vertical(false, true);
        cx.notify();
    }
    pub(crate) fn select_down(&mut self, _: &ui::SelectDown, _: &mut Window, cx: &mut Context<Self>) {
        if self.keys_go_to_shape() {
            self.shape_line_move(true, true);
            cx.notify();
            return;
        }
        if self.sym_typing() {
            return;
        }
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.move_line(true, true);
            }
            cx.notify();
            return;
        }
        self.nav_vertical(true, true);
        cx.notify();
    }
    /// Home / End。本文では見た目の行の頭(末尾)へ。もう一度押すと
    /// 段落の頭(末尾)へ。パネルの欄では欄の頭(末尾)へ
    pub(crate) fn home(&mut self, _: &ui::Home, _: &mut Window, cx: &mut Context<Self>) {
        if self.keys_go_to_shape() {
            self.shape_line_edge(false, false);
            cx.notify();
            return;
        }
        if self.symbol_key(face::symbols::Move::Home) {
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.home(false);
            } else {
                self.editor().move_to(0, false);
            }
            cx.notify();
            return;
        }
        if self.keys_go_to_body() || self.keys_go_to_hf() {
            self.nav_line_edge(false, false);
        } else {
            self.editor().move_to(0, false);
        }
        cx.notify();
    }
    pub(crate) fn end(&mut self, _: &ui::End, _: &mut Window, cx: &mut Context<Self>) {
        if self.keys_go_to_shape() {
            self.shape_line_edge(true, false);
            cx.notify();
            return;
        }
        if self.symbol_key(face::symbols::Move::End) {
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            if let Some(p) = self.macro_dlg.as_mut().and_then(|d| d.code_mut()) {
                p.end(false);
            } else {
                let n = self.editor_ref().text().len();
                self.editor().move_to(n, false);
            }
            cx.notify();
            return;
        }
        if self.keys_go_to_body() {
            if self.field_end_holds_caret() {
                cx.notify();
                return;
            }
            self.nav_line_edge(true, false);
            // End at the end of a field: what is typed next stands behind the field
            self.sdt_step_out();
        } else if self.keys_go_to_hf() {
            self.nav_line_edge(true, false);
        } else {
            let n = self.editor_ref().text().len();
            self.editor().move_to(n, false);
        }
        cx.notify();
    }
    /// Whether the keys go to the text typed in a shape
    pub(crate) fn keys_go_to_shape(&self) -> bool {
        self.shape_text.is_some() && std::ptr::eq(self.editor_ref(), &self.shape_ed)
    }
    /// Whether the keys go to a box of a panel or a dialog (the search box, a number of the right
    /// panel). What is selected in the document (a picture, a shape, text) is not theirs then
    pub(crate) fn keys_go_to_box(&self) -> bool {
        !self.keys_go_to_body() && !self.keys_go_to_shape() && !std::ptr::eq(self.editor_ref(), &self.hf_ed)
    }
    /// 打鍵がいま本文(またはセル)に入るか。パネルの欄が開いていれば偽
    pub(crate) fn keys_go_to_body(&self) -> bool {
        std::ptr::eq(self.editor_ref(), &self.ed)
    }
    pub(crate) fn enter(&mut self, _: &ui::Enter, _: &mut Window, cx: &mut Context<Self>) {
        if self.form_pop_key(crate::formpop::FormKey::Enter) {
            cx.notify();
            return;
        }
        // The warning window closes with Enter: the answer is No, the safe one
        if self.close_msg() {
            cx.notify();
            return;
        }
        if self.symbol_enter(cx) {
            cx.notify();
            return;
        }
        if self.macro_dlg.is_some() {
            let fx = self.macro_dlg.as_mut().map(|d| d.enter()).unwrap_or_default();
            self.macro_effects(fx, cx);
            cx.notify();
            return;
        }
        if self.fl_takes_keys() {
            self.fl_open_selected();
            cx.notify();
            return;
        }
        // Typing in a shape: Enter is a new line of its text; Enter on a selected shape starts it
        if self.keys_go_to_shape() {
            self.checkpoint(true);
            self.editor().insert("\n");
            self.on_edited();
            cx.notify();
            return;
        }
        if !self.overlay_open() && self.shape_pick.len() <= 1 {
            if let Some(i) = self.shape_sel {
                if self.shape_text_begin(i) {
                    cx.notify();
                    return;
                }
            } else if let Some((kind, i)) = self.draw_sel {
                if self.box_text_begin(kind, i) {
                    cx.notify();
                    return;
                }
            }
        }
        // **一覧が開いていれば Enter は選択に決める**(手順2)
        if self.decide_list(cx) {
            cx.notify();
            return;
        }
        if self.pw_open {
            if self.pw_unprotect {
                self.unprotect_commit();
            } else {
                self.pw_commit();
            }
            cx.notify();
            return;
        }
        // **名乗りを決める**(詳細設定)。空にすると名乗りません
        if self.cmt_name_edit && self.zone_edit {
            // The time zone an xlsx is read with (the home page's settings)
            let zone = self.cmt_name_ed.text().trim().to_string();
            if zone.is_empty() || book::tz::is_zone(&zone) {
                ui::settings::set("time_zone", &zone);
                self.cmt_name_edit = false;
                self.zone_edit = false;
                self.status = "".into();
            } else {
                self.status = ui::tf!("unknown_time_zone", zone).into();
            }
            cx.notify();
            return;
        }
        if self.cmt_name_edit {
            let name = self.cmt_name_ed.text().trim().to_string();
            ui::settings::set("user_name", &name);
            self.cmt_name_edit = false;
            self.status = if name.is_empty() {
                ui::t!("comments_not_signed").into()
            } else {
                ui::tf!("comments_signed", name).into()
            };
            cx.notify();
            return;
        }
        if self.file_field.is_some() {
            self.commit_prop();
            cx.notify();
            return;
        }
        if self.dlg.is_some() {
            // As in Euro-Office, Enter in a box of a dialog is OK
            self.rp_commit();
            self.dlg_ok();
        } else if self.rp_field.is_some() {
            self.rp_commit();
        } else if self.find_typing() {
            self.find_next();
        } else if self.style_new.is_some() {
            self.style_commit();
        } else if self.bm_open {
            self.bm_add();
        } else if self.quit_ask {
            // Enter = 保存して終了(いちばん安全な既定)
            self.quit_ask = false;
            self.save(true, cx);
        } else if self.chat_open {
            self.chat_send();
        } else if self.url_open {
            self.url_commit(cx);
        } else if self.fm_field.is_some() {
            self.fm_commit();
        } else if self.fl_job.is_some() {
            self.fl_commit(cx);
        } else if self.tbl_open {
            self.tbl_commit(cx);
        } else if self.rb_open {
            self.rb_commit();
        } else if self.eq_open {
            self.eq_commit();
        } else if self.sd_open {
            self.sd_commit();
        } else if self.enter_on_empty_list_item() {
            // 空の項目の Enter は印を外すだけ(段落は増やさない)
        } else {
            self.checkpoint(true);
            self.editor().insert("\n");
            self.on_edited();
        }
        cx.notify();
    }
    /// The bytes, the format and the size (mm) of the picture that is picked. A picture in the
    /// line has its bytes in the document; one anchored on the page has them in the page's
    /// floating pictures, found by its page, its size and its place
    pub(crate) fn picked_picture(&self) -> Option<(std::sync::Arc<Vec<u8>>, gpui::ImageFormat, f32, f32)> {
        let (kind, i) = self.draw_sel?;
        let (bytes, w, h) = match kind {
            paper::BoxKind::Inline => {
                let info = self.doc.inline_drawings().into_iter().nth(i)?;
                if info.kind != "picture" {
                    return None;
                }
                (info.bytes, info.w_mm, info.h_mm)
            }
            paper::BoxKind::Anchor => {
                if !self.drawing_is_picture(kind, i) {
                    return None;
                }
                let b = self.box_of((kind, i))?;
                let oy = self.page_top(b.page);
                let f = self
                    .page
                    .float_images
                    .iter()
                    .filter(|f| f.page.is_none_or(|p| p == b.page))
                    .filter(|f| (f.rect[2] - b.w_mm).abs() < 0.5 && (f.rect[3] - b.h_mm).abs() < 0.5)
                    .min_by(|p, q| (p.rect[1] - (b.y_mm + oy)).abs().total_cmp(&(q.rect[1] - (b.y_mm + oy)).abs()))?;
                (f.bytes.clone(), b.w_mm, b.h_mm)
            }
            _ => return None,
        };
        let format = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
            gpui::ImageFormat::Png
        } else if bytes.starts_with(&[0xFF, 0xD8]) {
            gpui::ImageFormat::Jpeg
        } else if bytes.starts_with(b"GIF8") {
            gpui::ImageFormat::Gif
        } else if bytes.starts_with(b"BM") {
            gpui::ImageFormat::Bmp
        } else {
            return None;
        };
        Some((bytes, format, w, h))
    }

    /// Puts the picked picture on the clipboard. False when none is picked or it cannot be copied
    pub(crate) fn copy_picked_picture(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((bytes, format, w, h)) = self.picked_picture() else { return false };
        let image = gpui::Image::from_bytes(format, bytes.to_vec());
        cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image));
        // The clipboard keeps the bytes only: the size is kept here for the paste
        remember_copied(bytes, w, h);
        self.status = ui::t!("copied_2").into();
        true
    }

    pub(crate) fn copy(&mut self, _: &ui::Copy, _: &mut Window, cx: &mut Context<Self>) {
        self.copy_now(cx);
    }
    /// Ctrl+C and the Copy item (the part that needs no window)
    pub(crate) fn copy_now(&mut self, cx: &mut Context<Self>) {
        let in_box = self.keys_go_to_box();
        if !in_box && self.copy_picked_picture(cx) {
            cx.notify();
            return;
        }
        // A selection across the body and table cells copies its own text
        if !in_box && self.extent.is_some() {
            let s = self.extent_text();
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(s));
            self.remember_copied();
            self.status = ui::t!("copied_2").into();
            cx.notify();
            return;
        }
        // パネル(ヘッダー等)を編集中なら、そのパネルの選択が対象
        let e = self.editor_ref();
        let sel = e.selection();
        if sel.is_empty() {
            self.status = ui::t!("nothing_selected_copy").into();
        } else if let Some(s) = e.text().get(sel).map(str::to_string) {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(s));
            self.remember_copied();
            self.status = ui::t!("copied_2").into();
        }
        cx.notify();
    }
    pub(crate) fn cut(&mut self, _: &ui::Cut, _: &mut Window, cx: &mut Context<Self>) {
        self.cut_now(cx);
    }
    /// Ctrl+X and the Cut item: the selection goes to the clipboard and away, in one step of undo
    pub(crate) fn cut_now(&mut self, cx: &mut Context<Self>) {
        let in_box = self.keys_go_to_box();
        if !in_box && self.copy_picked_picture(cx) {
            self.acted = false;
            self.drawing_delete_selected();
            self.status = ui::t!("cut_selection").into();
            cx.notify();
            return;
        }
        // A selection across texts: its text to the clipboard, then away
        let all = self.all_selected();
        self.take_para_mark();
        if !in_box && self.extent.is_some() {
            let s = self.extent_text();
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(s));
            self.remember_copied();
            self.acted = false;
            self.extent_remove();
            self.plain_after_all(all);
            self.status = ui::t!("cut_selection").into();
            cx.notify();
            return;
        }
        let sel = self.editor_ref().selection();
        if sel.is_empty() {
            self.status = ui::t!("nothing_selected_cut").into();
        } else if let Some(s) = self.editor_ref().text().get(sel).map(str::to_string) {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(s));
            self.remember_copied();
            // One step of undo brings the text back (the document is kept before the cut)
            if !self.delete_across_marks() {
                if !self.drop_drawings_of_selection() {
                    self.key_checkpoint(false);
                }
                self.editor().insert("");
                self.on_edited();
            }
            self.plain_after_all(all);
            self.status = ui::t!("cut_selection").into();
        }
        cx.notify();
    }
    pub(crate) fn paste(&mut self, _: &ui::Paste, _: &mut Window, cx: &mut Context<Self>) {
        self.paste_now(cx);
    }
    /// Ctrl+V and the Paste item (the part that needs no window)
    pub(crate) fn paste_now(&mut self, cx: &mut Context<Self>) {
        self.paste_with(false, cx);
    }
    /// The paste itself. `plain`: only the characters, without the looks they were copied with
    /// and without reading them as Markdown
    pub(crate) fn paste_with(&mut self, plain: bool, cx: &mut Context<Self>) {
        // A picture on the clipboard (and no text) is inserted as a picture
        let item = cx.read_from_clipboard();
        if item.as_ref().and_then(|i| i.text()).is_none_or(|t| t.is_empty()) {
            let image = item.as_ref().and_then(|i| {
                i.entries().iter().find_map(|e| match e {
                    gpui::ClipboardEntry::Image(im) => Some(im.clone()),
                    _ => None,
                })
            });
            if let Some(im) = image {
                let ext = match im.format {
                    gpui::ImageFormat::Jpeg => "jpg",
                    gpui::ImageFormat::Gif => "gif",
                    gpui::ImageFormat::Bmp => "bmp",
                    _ => "png",
                };
                let path = pyrun::private_tmp().join(format!("aiseed-office-paste.{ext}"));
                // A picture copied in this program keeps its own size
                let own = copied_size(&im.bytes);
                match std::fs::write(&path, &im.bytes) {
                    Ok(()) => {
                        self.checkpoint(false);
                        self.insert_image_sized(&path, None, own, true);
                        self.dirty = true;
                        self.relayout_keep();
                        let _ = std::fs::remove_file(&path);
                    }
                    Err(e) => self.status = ui::tf!("cant_write", e).into(),
                }
                cx.notify();
                return;
            }
        }
        match item.and_then(|i| i.text()) {
            Some(text) if !text.is_empty() => {
                // The same way as typing (an unfinished conversion is committed first), but a
                // paste is a step of its own, not part of a run of typing
                self.acted = false;
                self.checkpoint(false);
                // What the paste before this one said is over
                self.status = "".into();
                // Blocks with tables copied in this program come back as blocks
                if let Some(blocks) = (!plain).then(|| self.copied_blocks(&text)).flatten() {
                    if self.paste_copied(&blocks) {
                        self.acted = false;
                        cx.notify();
                        return;
                    }
                }
                let frag = (!plain).then(|| self.copied_fragment(&text)).flatten();
                // The headings, the tables and the looks of a page of the Web or of Word
                if !plain && frag.is_none() && self.takes_blocks() && crate::mdpaste::clip_html(&text).is_some_and(|h| self.paste_html(&h, &text)) {
                    self.acted = false;
                    cx.notify();
                    return;
                }
                // Markdown text of another program becomes headings, lists and tables
                if !plain && frag.is_none() && self.paste_markdown(&text) {
                    self.acted = false;
                    cx.notify();
                    return;
                }
                // Text over a selection across texts replaces it, as typing does
                if self.extent.is_some() && std::ptr::eq::<Editor>(self.editor_ref(), &self.ed) {
                    self.extent_turn();
                }
                let (at, into_empty) = self.paste_spot();
                handler::replace(self, None, &text);
                // Text copied in this program comes back with its looks (only while the text on
                // the clipboard is the text that was copied)
                if let Some(frag) = frag {
                    self.paste_looks(at, &frag, into_empty);
                }
                self.acted = false;
            }
            _ => self.status = ui::t!("nothing_paste").into(),
        }
        cx.notify();
    }
    pub(crate) fn undo(&mut self, _: &ui::Undo, _: &mut Window, cx: &mut Context<Self>) {
        self.undo_step();
        cx.notify();
    }
    pub(crate) fn redo(&mut self, _: &ui::Redo, _: &mut Window, cx: &mut Context<Self>) {
        self.redo_step();
        cx.notify();
    }
    /// 一手戻す(窓に依らない中身。試験からも呼べる)
    pub(crate) fn undo_step(&mut self) {
        self.shape_text = None;
        // 筆の一手も文書の控え(下)で戻します。前は道具を持っている間だけ
        // 別の控えで戻していて、道具を戻した後は筆を戻せませんでした
        // パネル(ヘッダー等)を編集中なら、そのパネルの一手を戻す。
        // **パネルの打鍵は文書を変えない**ので、そこは Editor 自身の取り消し
        // The macros dialog: undo is the one of the code that is being typed (the
        // document's own undo is not touched, and a macro run still takes its checkpoint)
        if self.macro_dlg.is_some() {
            self.editor().undo();
            return;
        }
        if self.in_panel_not_hf() {
            if self.editor().undo() {
                self.on_edited();
            }
            return;
        }
        // 変換の途中なら、まず変換を捨てる(Editor と同じ作法)
        if self.ed.marked_range().is_some() {
            self.ed.clear_marked();
            return;
        }
        match self.undo_stack.pop() {
            Some(prev) => {
                let now = self.restore(prev);
                self.redo_stack.push(now);
            }
            None => self.status = ui::t!("nothing_left_undo").into(),
        }
    }
    /// 一手やり直す
    pub(crate) fn redo_step(&mut self) {
        self.shape_text = None;
        if self.macro_dlg.is_some() {
            self.editor().redo();
            return;
        }
        if self.in_panel_not_hf() {
            if self.editor().redo() {
                self.on_edited();
            }
            return;
        }
        if let Some(next) = self.redo_stack.pop() {
            let now = self.restore(next);
            self.undo_stack.push(now);
        }
    }
    pub(crate) fn do_save(&mut self, _: &ui::Save, _: &mut Window, cx: &mut Context<Self>) {
        if self.macro_dlg.is_some() {
            self.macro_act(ui::macrodlg::Act::Save, cx);
            cx.notify();
            return;
        }
        // The settings of the home page hold no document to save
        if self.app_page.is_some() {
            return;
        }
        // A part saves to the file it was opened from, and only when it may
        // be changed; it has no file dialog (`save` would ask for a name)
        if self.part.is_some() && (self.part_ro() || self.path.is_none()) {
            return;
        }
        self.save(false, cx);
        cx.notify();
    }
    /// 終了の要求。書きかけが無ければ即終了、あれば確認を**別のスレッド**で出す。
    /// 確認のダイアログでメインスレッドを塞がない — 塞ぐと画面ごと固まり、
    /// GNOME に「応答なし」と判定される(calc で踏んで直したのと同じ)。
    pub(crate) fn request_quit(&mut self, cx: &mut Context<Self>) {
        // 確認を出すのは**未保存の変更があるとき**。名前の無い新規でも、
        // 何か書いてあれば出す — 書いた物を黙って捨てない(発注者 2026-08-06。
        // calc と同じ改訂)。本当に空のままなら従来どおり黙って閉じる
        let empty_new = self.path.is_none() && self.ed.text().trim().is_empty();
        if !self.dirty || empty_new {
            self.release_lock();
            cx.quit();
            return;
        }
        // 確認は**窓の中のパネル**で出す。rfd の OS ダイアログは親窓を持てず
        // **スクリーンの中央**に出て、窓から離れすぎる(発注者 2026-08-06)
        self.quit_ask = true;
        cx.notify();
    }

    pub(crate) fn do_quit(&mut self, _: &ui::Quit, _: &mut Window, cx: &mut Context<Self>) {
        // The window belongs to the program that owns the part: pass the action on to it
        if self.part.is_some() {
            cx.propagate();
            return;
        }
        self.request_quit(cx);
    }

    pub(crate) fn do_open(&mut self, _: &ui::Open, _: &mut Window, cx: &mut Context<Self>) {
        // **埋め込みなら aiseed-office に出してもらいます**(統合の段3)
        if self.embedded {
            self.open_dialog_request = true;
        } else {
            self.open_dialog(cx);
        }
        cx.notify();
    }

    // ---- 定番の増強(2026-08-14 発注者「割り当てが足りない」)。
    // Word の手の記憶: Ctrl+E/L/R/J の揃え・Ctrl+Enter の改ページ・
    // Ctrl+]/[ の文字の大小。どれもリボンと同じ道(run_cmd)を通す ----

    pub(crate) fn do_align_left(&mut self, _: &ui::AlignLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("align-left", cx);
        cx.notify();
    }
    pub(crate) fn do_align_center(&mut self, _: &ui::AlignCenter, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("align-center", cx);
        cx.notify();
    }
    pub(crate) fn do_align_right(&mut self, _: &ui::AlignRight, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("align-right", cx);
        cx.notify();
    }
    pub(crate) fn do_align_justify(&mut self, _: &ui::AlignJustify, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("align-just", cx);
        cx.notify();
    }
    pub(crate) fn do_page_break(&mut self, _: &ui::PageBreak, _: &mut Window, cx: &mut Context<Self>) {
        if self.md_refuses("pagebreak") {
            self.status = self.not_here_text().into();
            cx.notify();
            return;
        }
        self.insert_break("page");
        cx.notify();
    }
    pub(crate) fn do_list_bullet(&mut self, _: &ui::ListBullet, _: &mut Window, cx: &mut Context<Self>) {
        self.key_cmd("markers", cx);
    }
    pub(crate) fn do_indent_more(&mut self, _: &ui::IndentMore, _: &mut Window, cx: &mut Context<Self>) {
        self.key_cmd("incoffset", cx);
    }
    pub(crate) fn do_indent_less(&mut self, _: &ui::IndentLess, _: &mut Window, cx: &mut Context<Self>) {
        self.key_cmd("decoffset", cx);
    }
    pub(crate) fn do_superscript(&mut self, _: &ui::Superscript, _: &mut Window, cx: &mut Context<Self>) {
        self.key_cmd("superscript", cx);
    }
    pub(crate) fn do_subscript(&mut self, _: &ui::Subscript, _: &mut Window, cx: &mut Context<Self>) {
        self.key_cmd("subscript", cx);
    }
    pub(crate) fn do_clear_look(&mut self, _: &ui::ClearLook, _: &mut Window, cx: &mut Context<Self>) {
        self.key_cmd("clearstyle", cx);
    }
    pub(crate) fn do_show_marks(&mut self, _: &ui::ShowMarks, _: &mut Window, cx: &mut Context<Self>) {
        self.key_cmd("hidenchars", cx);
    }
    pub(crate) fn do_heading1(&mut self, _: &ui::Heading1, _: &mut Window, cx: &mut Context<Self>) {
        self.key_heading(1, cx);
    }
    pub(crate) fn do_heading2(&mut self, _: &ui::Heading2, _: &mut Window, cx: &mut Context<Self>) {
        self.key_heading(2, cx);
    }
    pub(crate) fn do_heading3(&mut self, _: &ui::Heading3, _: &mut Window, cx: &mut Context<Self>) {
        self.key_heading(3, cx);
    }
    /// A key that does what a button of the ribbon does. In a box of a panel or a dialog it does
    /// nothing
    fn key_cmd(&mut self, id: &'static str, cx: &mut Context<Self>) {
        if !self.overlay_open() && !self.keys_go_to_box() {
            self.run_cmd(id, cx);
        }
        cx.notify();
    }
    fn key_heading(&mut self, n: u8, cx: &mut Context<Self>) {
        if !self.overlay_open() && !self.keys_go_to_box() {
            self.set_para_style(n);
        }
        cx.notify();
    }
    pub(crate) fn delete_word_left(&mut self, _: &ui::DeleteWordLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_word_to_delete(false);
        self.backspace(&ui::Backspace, window, cx);
    }
    pub(crate) fn delete_word_right(&mut self, _: &ui::DeleteWordRight, window: &mut Window, cx: &mut Context<Self>) {
        self.select_word_to_delete(true);
        self.delete(&ui::Delete, window, cx);
    }
    /// The word before or behind the caret, up to the edge of the paragraph (there the key joins
    /// two paragraphs, as without Ctrl)
    fn select_word_to_delete(&mut self, forward: bool) {
        if self.macro_dlg.is_some() || self.editor_ref().has_selection() || self.extent.is_some() {
            return;
        }
        let ed = self.editor();
        let at = ed.cursor();
        let to = crate::util::word_boundary(ed.text(), at, forward);
        let (a, b) = (at.min(to), at.max(to));
        let between = &ed.text()[a..b];
        let to = match (forward, between.find('\n'), between.rfind('\n')) {
            (true, Some(i), _) if i > 0 => a + i,
            (false, _, Some(i)) if a + i + 1 < b => a + i + 1,
            (_, Some(_), _) => return,
            _ => to,
        };
        ed.move_to(to, true);
    }
    /// Shift+Enter: a line break in the paragraph (`w:br`)
    pub(crate) fn line_break(&mut self, _: &ui::LineBreak, window: &mut Window, cx: &mut Context<Self>) {
        let here = !self.overlay_open() && !self.keys_go_to_shape() && self.keys_go_to_body() && self.hf_edit.is_none();
        if !here || self.prot_mode().is_some() || self.view_only || self.in_external_table() || self.track {
            self.enter(&ui::Enter, window, cx);
            return;
        }
        self.key_checkpoint(false);
        if self.ed.has_selection() {
            self.ed.insert("");
        }
        self.flush_target();
        self.ed.insert("\n");
        let last = self.ed.last_splice().unwrap();
        // The document takes the break before the text is given back to it, where a line feed
        // would be the end of a paragraph
        match self.target {
            Target::Body => self.doc.insert_line_break(last.start),
            Target::Cell { table, row, col } => {
                if let Some(c) = self.table_mut(table).and_then(|t| t.rows.get_mut(row)).and_then(|r| r.get_mut(col)) {
                    typeset::insert_line_break(&mut c.paragraphs, last.start);
                }
            }
        }
        self.dirty = true;
        self.relayout();
        self.follow_caret();
        cx.notify();
    }
    pub(crate) fn column_break(&mut self, _: &ui::ColumnBreak, _: &mut Window, cx: &mut Context<Self>) {
        if !self.overlay_open() && !self.keys_go_to_box() {
            self.insert_break("column");
        }
        cx.notify();
    }
    pub(crate) fn do_font_bigger(&mut self, _: &ui::FontBigger, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("incfont", cx);
        cx.notify();
    }
    pub(crate) fn do_font_smaller(&mut self, _: &ui::FontSmaller, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("decfont", cx);
        cx.notify();
    }
    pub(crate) fn do_ins_em_dash(&mut self, _: &ui::InsEmDash, _: &mut Window, cx: &mut Context<Self>) {
        self.symbol_insert(0x2014, "", false);
        cx.notify();
    }
    pub(crate) fn do_ins_en_dash(&mut self, _: &ui::InsEnDash, _: &mut Window, cx: &mut Context<Self>) {
        self.symbol_insert(0x2013, "", false);
        cx.notify();
    }
    pub(crate) fn do_ins_nb_hyphen(&mut self, _: &ui::InsNbHyphen, _: &mut Window, cx: &mut Context<Self>) {
        self.symbol_insert(0x2011, "", false);
        cx.notify();
    }
    pub(crate) fn do_ins_nb_space(&mut self, _: &ui::InsNbSpace, _: &mut Window, cx: &mut Context<Self>) {
        self.symbol_insert(0x00A0, "", false);
        cx.notify();
    }
    pub(crate) fn do_ins_copyright(&mut self, _: &ui::InsCopyright, _: &mut Window, cx: &mut Context<Self>) {
        self.symbol_insert(0x00A9, "", false);
        cx.notify();
    }
    pub(crate) fn do_ins_registered(&mut self, _: &ui::InsRegistered, _: &mut Window, cx: &mut Context<Self>) {
        self.symbol_insert(0x00AE, "", false);
        cx.notify();
    }
    pub(crate) fn do_ins_trademark(&mut self, _: &ui::InsTrademark, _: &mut Window, cx: &mut Context<Self>) {
        self.symbol_insert(0x2122, "", false);
        cx.notify();
    }
    /// Ctrl+Alt+Shift+P: the same switch as the View tab button
    pub(crate) fn do_toggle_code_view(&mut self, _: &ui::ToggleCodeView, _: &mut Window, cx: &mut Context<Self>) {
        self.run_cmd("code-view", cx);
        cx.notify();
    }
    pub(crate) fn do_ins_ellipsis(&mut self, _: &ui::InsEllipsis, _: &mut Window, cx: &mut Context<Self>) {
        self.symbol_insert(0x2026, "", false);
        cx.notify();
    }
}

/// Ctrl+= / Ctrl+-(画面の文字の大きさ)の受け口。calc と同じ `ui-bigger` /
/// `ui-smaller` の命令へ流します。**窓の全体に結びます** — 編集の面の
/// 受け口の並びは view.rs にあり、こちらはアプリの起動時に1度結びます
pub(crate) fn bind_ui_scale_keys(view: &Entity<Writer>, cx: &mut App) {
    let v = view.clone();
    bind_ui_scale_keys_with(cx, move |_| Some(v.clone()));
}

/// 同じ結びを、**相手の編集画面をそのつど選ぶ形**で作ります。
///
/// aiseed-office は文章のタブを何枚も持つので、1つの画面に結んでおけません。
/// 押されたときに「いま見ているタブ」を返す関数を渡してもらいます。
/// 文章のタブでなければ `None` を返してもらい、何もしません。
pub fn bind_ui_scale_keys_with(
    cx: &mut App,
    pick: impl Fn(&mut App) -> Option<Entity<Writer>> + 'static,
) {
    let pick = std::rc::Rc::new(pick);
    let p = pick.clone();
    cx.on_action(move |_: &ui::UiBigger, cx: &mut App| {
        if let Some(v) = p(cx) {
            v.update(cx, |w, cx| {
                w.run_cmd("ui-bigger", cx);
                cx.notify();
            });
        }
    });
    let p = pick.clone();
    cx.on_action(move |_: &ui::UiSmaller, cx: &mut App| {
        if let Some(v) = p(cx) {
            v.update(cx, |w, cx| {
                w.run_cmd("ui-smaller", cx);
                cx.notify();
            });
        }
    });
}

impl Writer {
    /// **つまんでいる図形を動かす。** `x_mm` / `y_mm` は巻物の座標です。
    ///
    /// 2026-08-30。図形はページに貼り付くので、動かした先のページに
    /// 留め直します(紙をまたいで引くと、そのページの中の位置になります)。
    pub(crate) fn shape_move(&mut self, x_mm: f32, y_mm: f32) {
        let Some((i, (gx, gy), (ox, oy))) = self.shape_drag else { return };
        let (nx, ny) = (ox + (x_mm - gx), oy + (y_mm - gy));
        // 巻物の y から、どのページの中の何 mm かに直します
        let page = self.page_of_roll(ny).0;
        let oy2 = self.page_top(page);
        let Some(old_top) = self.doc.shapes.get(i).map(|sp| self.page_top(sp.page)) else { return };
        let Some(sp) = self.doc.shapes.get_mut(i) else { return };
        let before_mm = (sp.page, sp.x_mm, sp.y_mm);
        let old_roll_y = sp.y_mm + old_top;
        sp.page = page;
        sp.x_mm = nx.max(0.0);
        sp.y_mm = (ny - oy2).max(0.0);
        let (dx, dy) = (sp.x_mm - before_mm.1, sp.y_mm + oy2 - old_roll_y);
        if before_mm != (sp.page, sp.x_mm, sp.y_mm) {
            self.dirty = true;
        }
        // The other shapes that are picked (a group, or several) move by the same distance
        if dx != 0.0 || dy != 0.0 {
            self.shape_group_click = None;
            for k in self.shape_pick.clone() {
                if k != i {
                    if let Some(o) = self.doc.shapes.get_mut(k) {
                        o.x_mm = (o.x_mm + dx).max(0.0);
                        o.y_mm = (o.y_mm + dy).max(0.0);
                    }
                }
            }
        }
    }
}

impl Writer {
    /// **図形を選択に足す・外す**(Ctrl+クリック)。
    ///
    /// 外したときは、残りの最後の1つが主になります。
    pub(crate) fn shape_toggle(&mut self, i: usize) {
        if let Some(k) = self.shape_pick.iter().position(|&x| x == i) {
            self.shape_pick.remove(k);
        } else {
            if self.shape_pick.is_empty() {
                if let Some(cur) = self.shape_sel.filter(|&c| c != i) {
                    self.shape_pick.push(cur);
                }
            }
            self.shape_pick.push(i);
        }
        self.shape_sel = self.shape_pick.last().copied();
        self.status = match self.shape_pick.len() {
            0 => "".into(),
            1 => ui::t!("shape_selected_drag_move").into(),
            n => ui::tf!("shapes_selected_n", n).into(),
        };
    }

    /// **操作の相手になる図形の番号。**
    ///
    /// Ctrl+クリックで2つ以上選んでいればその図形です(選んだ順)。
    /// 1つしか選んでいなければ、前からの動きどおり、選んでいる図形と
    /// 同じページの図形を全部返します。何も選んでいなければ空です。
    pub(crate) fn shape_targets(&self) -> Vec<usize> {
        let n = self.doc.shapes.len();
        let picked: Vec<usize> = self.shape_pick.iter().copied().filter(|&k| k < n).collect();
        if picked.len() >= 2 {
            return picked;
        }
        let Some(i) = self.shape_sel.filter(|&i| i < n) else { return Vec::new() };
        let page = self.doc.shapes[i].page;
        self.doc
            .shapes
            .iter()
            .enumerate()
            .filter(|(_, s)| s.page == page)
            .map(|(k, _)| k)
            .collect()
    }

    /// Delete / Backspace on picked page shapes: all the shapes picked go (a picked group goes
    /// whole), as one Undo step. Returns whether there was a shape to delete.
    pub(crate) fn shape_delete_picked(&mut self) -> bool {
        let n = self.doc.shapes.len();
        if self.draw_sel.is_some() || self.shape_text.is_some() {
            return false;
        }
        let Some(cur) = self.shape_sel.filter(|&i| i < n) else { return false };
        if self.view_only {
            self.status = self.protection_message().into();
            return true;
        }
        let mut gone: Vec<usize> = self.shape_pick.iter().copied().filter(|&k| k < n).collect();
        if !gone.contains(&cur) {
            gone.push(cur);
        }
        gone.sort_unstable_by(|a, b| b.cmp(a));
        gone.dedup();
        self.checkpoint_always();
        for k in gone {
            self.doc.shapes.remove(k);
        }
        self.shape_sel = None;
        self.shape_pick.clear();
        self.shape_drag = None;
        self.dirty = true;
        self.relayout_keep();
        true
    }

    /// 図形2つの並びを入れ替えたので、選択の番号も入れ替えます。
    pub(crate) fn shape_swapped(&mut self, a: usize, b: usize) {
        for k in &mut self.shape_pick {
            if *k == a {
                *k = b;
            } else if *k == b {
                *k = a;
            }
        }
    }

    /// **図形を束ねる / 束を解く。**(2026-08-30、複数選択は 2026-09-02)
    ///
    /// Ctrl+クリックで選んだ図形を束ねます。1つしか選んでいなければ、
    /// 選んでいる図形と同じページの図形をまとめて束ねます。
    /// 束ねてある図形を選んでいれば解きます。
    pub(crate) fn shape_group(&mut self) {
        let Some(i) = self.shape_sel else {
            self.status = ui::tf!("select_more_shapes_first", 1).into();
            return;
        };
        let Some(sp) = self.doc.shapes.get(i) else { return };
        let g = sp.look.group;
        let members = self.shape_targets();
        if members.len() < 2 && g == 0 {
            self.status = ui::tf!("select_more_shapes_first", 2).into();
            return;
        }
        self.checkpoint_always();
        let ungroup = g != 0;
        let new_text = if ungroup {
            0
        } else {
            self.doc.shapes.iter().map(|s| s.look.group).max().unwrap_or(0) + 1
        };
        let mut n = 0;
        // 解くときは、同じ束の図形を全部(選んでいなくても)解きます
        let partner: Vec<usize> = if ungroup {
            (0..self.doc.shapes.len()).collect()
        } else {
            members
        };
        for k in partner {
            if ungroup && self.doc.shapes[k].look.group != g {
                continue;
            }
            self.doc.shapes[k].look.group = new_text;
            n += 1;
        }
        self.dirty = true;
        self.relayout_keep();
        self.status = if ungroup {
            ui::tf!("ungrouped_shapes", n).into()
        } else {
            ui::tf!("grouped_shapes", n).into()
        };
    }

    /// **図形をそろえる。** `how` は left / centre / right /
    /// top / middle / bottom(一覧の鍵)。
    ///
    /// 相手は [`Self::shape_targets`] です。Ctrl+クリックで選んだ図形か、
    /// 1つしか選んでいなければ同じページの図形の全部です。
    pub(crate) fn shape_align_doc(&mut self, how: &str) {
        if self.shape_sel.is_none() {
            self.status = ui::tf!("select_more_shapes_first", 1).into();
            return;
        }
        let idx = self.shape_targets();
        if idx.len() < 2 {
            self.status = ui::tf!("select_more_shapes_first", 2).into();
            return;
        }
        self.checkpoint_always();
        let sh = &self.doc.shapes;
        let min_x = idx.iter().map(|&k| sh[k].x_mm).fold(f32::MAX, f32::min);
        let max_x = idx.iter().map(|&k| sh[k].x_mm + sh[k].w_mm).fold(f32::MIN, f32::max);
        let min_y = idx.iter().map(|&k| sh[k].y_mm).fold(f32::MAX, f32::min);
        let max_y = idx.iter().map(|&k| sh[k].y_mm + sh[k].h_mm).fold(f32::MIN, f32::max);
        let n = idx.len();
        for k in idx {
            let s = &mut self.doc.shapes[k];
            match how {
                "left" => s.x_mm = min_x,
                "centre" => s.x_mm = (min_x + max_x) / 2.0 - s.w_mm / 2.0,
                "right" => s.x_mm = max_x - s.w_mm,
                "top" => s.y_mm = min_y,
                "middle" => s.y_mm = (min_y + max_y) / 2.0 - s.h_mm / 2.0,
                "bottom" => s.y_mm = max_y - s.h_mm,
                _ => return,
            }
        }
        self.dirty = true;
        self.relayout_keep();
        self.status = match how {
            "left" => ui::tf!("aligned_left", n),
            "centre" => ui::tf!("centred_horizontally", n),
            "right" => ui::tf!("aligned_right", n),
            "top" => ui::tf!("aligned_top", n),
            "middle" => ui::tf!("centred_vertically", n),
            _ => ui::tf!("aligned_bottom", n),
        }
        .into();
    }

    /// **ボタンから開く一覧の中身**(揃え方・保護の種類)。
    /// 一覧の仕組みは panels.rs の `list_items` で、そこからここへ来ます
    pub(crate) fn extra_list_items(&self, kind: &str) -> Vec<(String, String)> {
        let colours = |light: bool| -> Vec<(String, String)> {
            let d: [(&str, &str, String); 9] = [
                ("FF0000", "F4B6B6", ui::t!("red").to_string()),
                ("FFC000", "FFE4A8", ui::t!("orange").to_string()),
                ("FFFF00", "FFFFA0", ui::t!("yellow").to_string()),
                ("00B050", "B7E4C7", ui::t!("green").to_string()),
                ("0070C0", "B4D4F0", ui::t!("blue").to_string()),
                ("7030A0", "D9C2EC", ui::t!("purple").to_string()),
                ("808080", "D9D9D9", ui::t!("grey").to_string()),
                ("000000", "F2F2F2", ui::t!("black").to_string()),
                ("FFFFFF", "FFFFFF", ui::t!("white").to_string()),
            ];
            d.into_iter().map(|(a, b, n)| ((if light { b } else { a }).to_string(), n)).collect()
        };
        match kind {
            "casemenu" => vec![
                ("sentence".into(), ui::t!("case_sentence").to_string()),
                ("lower".into(), ui::t!("case_lower").to_string()),
                ("upper".into(), ui::t!("case_upper").to_string()),
                ("words".into(), ui::t!("case_words").to_string()),
                ("toggle".into(), ui::t!("case_toggle").to_string()),
            ],
            "sp-zoom" => ui::zoom::STEPS.iter().map(|v| (v.to_string(), format!("{v}%"))).collect(),
            "sp-linespace" => {
                let mut v: Vec<(String, String)> = ["1.0", "1.15", "1.5", "2.0", "2.5", "3.0"].iter().map(|v| (v.to_string(), v.to_string())).collect();
                // Euro-Office: the options dialog, and the two space toggles that name what they will do
                let (before, after) = self.rp_para().map(|p| self.rp_space_eff(&p)).unwrap_or((0.0, 0.0));
                v.push(("opts".into(), ui::t!("tb_line_options").to_string()));
                v.push(("sp-before".into(), if before > 0.001 { ui::t!("tb_rem_before") } else { ui::t!("tb_add_before") }.to_string()));
                v.push(("sp-after".into(), if after > 0.001 { ui::t!("tb_rem_after") } else { ui::t!("tb_add_after") }.to_string()));
                v
            }
            // Euro-Office's list behind the paragraph mark button
            "sp-hidenchars" => vec![
                ("chars".into(), ui::t!("tb_hidden_chars").to_string()),
                ("table".into(), ui::t!("tb_hidden_borders").to_string()),
            ],
            "sp-markers" | "sp-multilevels" | "sp-numbering" => Self::gallery_items(kind),
            // The two styles of Euro-Office's gallery and the entry that takes the table away
            "toc" => vec![
                ("1".into(), String::new()),
                ("2".into(), String::new()),
                ("remove".into(), ui::t!("toc_remove").to_string()),
            ],
            "sp-borders" => self.border_items(),
            "sp-bdwidth" => Self::border_width_items(),
            "sp-fontcolor" => {
                let mut v = vec![("auto".to_string(), ui::t!("automatic").to_string())];
                v.extend(colours(false));
                v
            }
            // Euro-Office's 16 highlight colours, each written as the name of ST_HighlightColor
            "sp-highlight" => {
                let mut v = vec![("none".to_string(), ui::t!("rp_no_fill").to_string())];
                v.extend(typeset::HIGHLIGHT_COLOURS.iter().map(|(_, hex)| (hex.to_string(), hex.to_string())));
                v
            }
            "sp-paracolor" | "sp-pagecolor" => {
                let mut v = vec![("none".to_string(), ui::t!("rp_no_fill").to_string())];
                v.extend(colours(true).into_iter().take(8));
                v
            }
            "img-wrapping" => self.wrap_items(),
            "img-align" => vec![
                ("left".into(), ui::t!("left").to_string()),
                ("centre".into(), ui::t!("centre").to_string()),
                ("right".into(), ui::t!("right").to_string()),
                ("top".into(), ui::t!("top").to_string()),
                ("middle".into(), ui::t!("middle").to_string()),
                ("bottom".into(), ui::t!("bottom").to_string()),
            ],
            // 図形の分類(7つ)と、分類の中の形。表の画面と同じ一覧です
            "insshape" => SHAPE_CATS
                .iter()
                .map(|c| (c.to_string(), shape_cat_label(c).to_string()))
                .collect(),
            "insshape-2" => shape_gallery(self.list_cat)
                .into_iter()
                .map(|(k, l)| (k.to_string(), l.to_string()))
                .collect(),
            // レイアウトの一覧(2026-09-03。本家と同じく一覧から選ぶ)。
            // 鍵は値そのもの、見出しだけ訳す
            // Euro-Office's presets (File > Print uses the same lists)
            "pagemargins" => self
                .last_margins
                .map(|_| ("last".to_string(), ui::t!("pg_margins_last").to_string()))
                .into_iter()
                .chain(crate::printpage::margin_presets().iter().map(|(k, l, _)| (k.to_string(), l.to_string())))
                .chain([("advanced".to_string(), ui::t!("pg_custom_margins").to_string())])
                .collect(),
            "pageorient" => vec![
                ("portrait".into(), ui::t!("ori_portrait").to_string()),
                ("landscape".into(), ui::t!("ori_landscape").to_string()),
            ],
            "pagesize" => ui::papers::labels().into_iter().chain([("advanced".to_string(), ui::t!("pg_custom_size").to_string())]).collect(),
            "columns" => vec![
                ("1".into(), ui::t!("columns_1").to_string()),
                ("2".into(), ui::t!("columns_2").to_string()),
                ("3".into(), ui::t!("columns_3").to_string()),
                ("left".into(), ui::t!("col_left").to_string()),
                ("right".into(), ui::t!("col_right").to_string()),
                ("advanced".into(), ui::t!("col_custom").to_string()),
            ],
            "line-numbers" => vec![
                ("none".into(), ui::t!("ln_none").to_string()),
                ("continuous".into(), ui::t!("ln_continuous").to_string()),
                ("page".into(), ui::t!("ln_restart_page").to_string()),
                ("section".into(), ui::t!("ln_restart_section").to_string()),
                ("suppress".into(), ui::t!("ln_suppress").to_string()),
                ("advanced".into(), ui::t!("ln_options").to_string()),
            ],
            "hyphenation" => vec![
                ("off".into(), ui::t!("hyphenation_none").to_string()),
                ("auto".into(), ui::t!("hyphenation_auto").to_string()),
            ],
            // 区切り。ページ区切りと、節の区切り2種(2026-09-02)
            // Header & Footer: the four entries of Euro-Office's drop-down
            "hf-menu" => vec![
                ("edit-header".into(), ui::t!("rp_edit_header").to_string()),
                ("edit-footer".into(), ui::t!("rp_edit_footer").to_string()),
                ("remove-header".into(), ui::t!("hf_remove_header").to_string()),
                ("remove-footer".into(), ui::t!("hf_remove_footer").to_string()),
            ],
            // Add Text: the heading level of the paragraph, the paragraph is left out of the
            // table of contents with the normal style (this program has levels 1 to 5)
            "add-text" => std::iter::once(("0".to_string(), ui::t!("normal").to_string()))
                .chain((1..=5).map(|n| (n.to_string(), format!("{} {n}", ui::t!("dlg_level")))))
                .collect(),
            "insimage" => vec![("file".into(), ui::t!("tb_img_file").to_string())],
            "pagenum" => vec![
                ("current".into(), ui::t!("tb_pagenum_current").to_string()),
                ("quantity".into(), ui::t!("tb_pagenum_count").to_string()),
            ],
            "pagebreak" => vec![
                ("page".into(), ui::t!("break_page").to_string()),
                ("column".into(), ui::t!("break_column").to_string()),
                ("section".into(), ui::t!("break_section_next_page").to_string()),
                ("section-cont".into(), ui::t!("break_section_continuous").to_string()),
                ("section-even".into(), ui::t!("break_section_even").to_string()),
                ("section-odd".into(), ui::t!("break_section_odd").to_string()),
            ],
            // 文書の保護。docx の w:documentProtection の w:edit の4つと「保護しない」
            "prot-doc" => vec![
                ("off".into(), ui::t!("protection_off").to_string()),
                ("readOnly".into(), ui::t!("prot_read_only").to_string()),
                ("comments".into(), ui::t!("prot_comments").to_string()),
                ("trackedChanges".into(), ui::t!("prot_tracked").to_string()),
                ("forms".into(), ui::t!("prot_forms").to_string()),
            ],
            "review-accept" | "review-reject" | "review-view" => self.review_list_items(kind),
            _ => Vec::new(),
        }
    }

    /// 上の一覧で項を選んだ
    /// An item of the list that a split button's arrow opens.
    pub(crate) fn choose_split_list(&mut self, kind: &str, key: &str) {
        let key = key.to_string();
        match kind {
            "sp-zoom" => {
                if let Ok(v) = key.parse::<u32>() {
                    self.zoom = (v as f32 / 100.0).clamp(0.25, 5.0);
                }
            }
            "sp-hidenchars" => match key.as_str() {
                "chars" => self.show_marks = !self.show_marks,
                _ => self.show_table_lines = !self.show_table_lines,
            },
            "sp-linespace" => match key.as_str() {
                // Euro-Office opens the Paragraph settings of its right panel
                "opts" => {
                    self.rp_commit();
                    self.rp_open = true;
                    self.rp_folded = false;
                    self.rp_tab = 0;
                    self.rp_user_kind = Some(crate::rpanel::RpKind::Paragraph);
                }
                "sp-before" | "sp-after" => {
                    let before = key == "sp-before";
                    let Some(p) = self.rp_para() else { return };
                    let (b, a) = self.rp_space_eff(&p);
                    // As Euro-Office: remove the space when there is some, else add 12 pt
                    let have = if before { b } else { a } > 0.001;
                    let v = if have { 0.0 } else { 12.0 };
                    self.para(move |p| {
                        if before {
                            p.space_before_pt = v;
                            p.before_explicit = true;
                            p.auto_before = Some(false);
                        } else {
                            p.space_after_pt = v;
                            p.after_explicit = true;
                            p.auto_after = Some(false);
                        }
                    });
                }
                _ => {
                    if let Ok(v) = key.parse::<f32>() {
                        self.para(move |p| {
                            // Mark it as the paragraph's own value, else the tick keeps showing the style's
                            p.line_spacing = v;
                            p.line_explicit = true;
                            p.line_pt = None;
                        });
                    }
                }
            },
            "sp-markers" | "sp-multilevels" | "sp-numbering" => self.choose_gallery(kind, &key),
            // The sides and the kinds of the Borders list, and its two sub-lists: the width and
            // the colour of the line the next border is drawn with
            "sp-borders" => match key.as_str() {
                "style" => self.open_list = Some("sp-bdwidth"),
                "color" => self.open_list = Some("sp-bdcolour"),
                _ => self.border_press(&key),
            },
            "sp-bdwidth" => self.border_set_width(&key),
            "sp-bdcolour" => self.border_set_colour(&key),
            "sp-fontcolor" => {
                self.last_colour.insert("sp-fontcolor", key.clone());
                let v = (key != "auto").then_some(key);
                self.toggle(move |f| f.color = v.clone());
            }
            // Choosing a highlight colour puts the pen on, as in Euro-Office: the selection that
            // there is takes the colour now, the selections made later take it too
            "sp-highlight" => {
                self.last_colour.insert("sp-highlight", key.clone());
                self.pen = Some(key.clone());
                if self.has_fmt_selection() {
                    let v = typeset::highlight_name(&key).map(str::to_string);
                    self.toggle(move |f| f.highlight = v.clone());
                }
            }
            "sp-paracolor" => {
                self.last_colour.insert("sp-paracolor", key.clone());
                let v = (key != "none").then_some(key);
                self.para(move |p| p.shade = v.clone());
            }
            // The colour of the pages: in the document, saved (w:background, 17.2.1), and painted
            // on the paper and the PDF
            "sp-pagecolor" => {
                self.checkpoint(false); // page colour
                self.last_colour.insert("sp-pagecolor", key.clone());
                self.doc.page_color = (key != "none").then(|| key.trim_start_matches('#').to_uppercase());
                self.dirty = true;
                self.relayout_keep();
                self.status = match &self.doc.page_color {
                    Some(c) => ui::tf!("page_colour", c).into(),
                    None => ui::t!("page_colour_none").into(),
                };
            }
            _ => {}
        }
    }

    /// Changes the case of the selected text (Euro-Office's Change case list)
    pub(crate) fn change_case(&mut self, how: &str) {
        // Nothing selected: the word at the caret, as Euro-Office takes it (nothing at its ends)
        if self.ed.selection().is_empty() {
            let at = self.ed.selection().start;
            let Some(w) = crate::fmtscope::eo_word(&self.ed.text(), at) else { return };
            self.ed.move_to(w.start, false);
            self.ed.move_to(w.end, true);
        }
        let sel = self.ed.selection();
        let Some(t) = self.ed.text().get(sel.clone()).map(|t| t.to_string()) else { return };
        let new = match how {
            "lower" => t.to_lowercase(),
            "upper" => t.to_uppercase(),
            "toggle" => t.chars().map(|c| if c.is_uppercase() { c.to_lowercase().collect::<String>() } else { c.to_uppercase().collect() }).collect(),
            "words" => {
                let mut out = String::new();
                let mut start = true;
                for c in t.chars() {
                    if start && c.is_alphabetic() {
                        out.extend(c.to_uppercase());
                        start = false;
                    } else {
                        out.extend(c.to_lowercase());
                        start = !c.is_alphanumeric() && c != '\'';
                    }
                }
                out
            }
            _ => {
                // Sentence case: the first letter of each sentence is upper case, the rest lower
                let mut out = String::new();
                let mut start = true;
                for c in t.chars() {
                    if start && c.is_alphabetic() {
                        out.extend(c.to_uppercase());
                        start = false;
                    } else {
                        out.extend(c.to_lowercase());
                        if matches!(c, '.' | '!' | '?' | '\u{3002}' | '\n') {
                            start = true;
                        }
                    }
                }
                out
            }
        };
        let start = sel.start;
        let n = new.len();
        self.checkpoint(false);
        self.ed.insert(&new);
        // Keep the selection so that another choice can follow
        self.ed.move_to(start, false);
        self.ed.move_to(start + n, true);
        self.on_edited();
    }

    pub(crate) fn choose_extra_list(&mut self, kind: &str, key: &str, cx: &mut Context<Self>) {
        match kind {
            "review-accept" | "review-reject" | "review-view" => self.review_choose(kind, key),
            "casemenu" => self.change_case(key),
            "img-align" => self.shape_align_doc(key),
            "img-wrapping" => self.wrap_choose(key),
            "prot-doc" => self.set_protection(key),
            "pagebreak" => self.insert_break(key),
            "add-text" => {
                self.checkpoint(false); // the level of a heading in the table of contents
                if let Ok(n) = key.parse::<u8>() {
                    self.set_para_style(n);
                }
            }
            "insimage" => self.run_cmd("insimage", cx),
            "pagenum" => self.run_cmd(if key == "quantity" { "numpages" } else { "pagenum" }, cx),
            "instable" => self.run_cmd("instable", cx),
            "hf-menu" => match key {
                "edit-header" => self.open_hf(false),
                "edit-footer" => self.open_hf(true),
                _ => self.hf_remove_part(key == "remove-footer"),
            },
            "pagemargins" | "pageorient" | "pagesize" | "columns" | "hyphenation" => self.choose_layout(kind, key),
            "line-numbers" => self.line_numbers_choose(key),
            _ => {}
        }
    }

    /// An entry of the lists of shapes was chosen: a category opens the second list in the
    /// same place, a shape is drawn by dragging on the page. The list is closed already.
    pub(crate) fn choose_shape_list(&mut self, kind: &str, key: &str, cx: &mut Context<Self>) {
        match kind {
            "insshape" => {
                let Some(cat) = SHAPE_CATS.iter().find(|c| **c == key) else { return };
                self.list_cat = cat;
                self.open_list = Some("insshape-2");
                self.pick_sel = 0;
                self.status = shape_cat_label(cat).into();
            }
            "insshape-2" => {
                let (prst, name) = shape_kind(key);
                let _ = cx;
                self.shape_draw_start(prst, name);
            }
            _ => {}
        }
    }

    /// Takes the protection off (the password, if there was one, has been checked)
    pub(crate) fn remove_protection(&mut self) {
        if self.doc.protection.take().is_some() {
            self.doc.docx_settings.protection_pw.clear();
            self.dirty = true;
        }
        self.status = ui::t!("protection_removed_editing_allowed").into();
    }

    /// Enter in the password panel that asks for the password of the protection: the right one
    /// takes the protection off, a wrong one is said and the panel stays for another try
    pub(crate) fn unprotect_commit(&mut self) {
        let pw = self.pw_ed.text().to_string();
        let key = book::protect::ProtectKey {
            xlsx: {
                let get = |n: &str| self.doc.docx_settings.protection_pw.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
                // w:cryptAlgorithmSid (17.15.1.29): 12 SHA-256, 13 SHA-384, 14 SHA-512
                let alg = match get("w:cryptAlgorithmSid").as_deref() {
                    Some("12") => "SHA-256",
                    Some("13") => "SHA-384",
                    Some("14") => "SHA-512",
                    _ => "",
                };
                let mut v = vec![("algorithmName".to_string(), alg.to_string())];
                v.extend(get("w:hash").map(|h| ("hashValue".to_string(), h)));
                v.extend(get("w:salt").map(|h| ("saltValue".to_string(), h)));
                v.extend(get("w:cryptSpinCount").map(|h| ("spinCount".to_string(), h)));
                v
            },
            ods: None,
        };
        match key.check(&pw) {
            Some(true) => {
                self.pw_open = false;
                self.pw_unprotect = false;
                self.checkpoint(false); // document protection
                self.remove_protection();
            }
            Some(false) => {
                self.pw_ed = Editor::new("");
                self.status = ui::t!("password_incorrect").into();
            }
            None => {
                self.pw_open = false;
                self.pw_unprotect = false;
                self.status = ui::t!("password_cannot_check").into();
            }
        }
    }

    /// 文書の保護を掛ける・外す。`key` は一覧の鍵(off / readOnly / comments /
    /// trackedChanges / forms)。docx の documentProtection と往復します。
    /// パスワードは掛けません(**掛けた振りもしません**)
    pub(crate) fn set_protection(&mut self, key: &str) {
        self.acted = false;
        self.checkpoint(false); // 文書の保護
        self.acted = false;
        if key == "off" {
            // A protection with a password is taken off with the password (17.15.1.29)
            if self.doc.protection.is_some() && self.doc.docx_settings.protection_pw.iter().any(|(n, _)| n == "w:hash") {
                self.pw_open = true;
                self.pw_unprotect = true;
                self.pw_pending = None;
                self.pw_ed = Editor::new("");
                self.status = "".into();
                return;
            }
            self.remove_protection();
            return;
        }
        self.flush_target();
        self.doc.protection = Some(key.to_string());
        // 文書を変えるパネルとペンは閉じる
        self.hf_edit = None;
        self.wm_edit = false;
        self.cmt_edit = false;
        self.tool = None;
        // 変更履歴つきの編集だけ、のときは記録を始める(止められない)
        if key == "trackedChanges" && !self.track {
            self.track = true;
            self.track_base = Some(crate::track::TrackBase::of(&self.doc));
        }
        self.dirty = true;
        let label = self
            .extra_list_items("prot-doc")
            .into_iter()
            .find(|(k, _)| k == key)
            .map(|(_, l)| l)
            .unwrap_or_else(|| key.to_string());
        self.status = ui::tf!("protected_as", label).into();
    }
}

impl Writer {
    /// **図形を結合する。**(2026-08-30)
    ///
    /// 芯は `book::combine` で、表の側([`calc`])と同じ物です。文書は
    /// 座標が mm なので、2つ目の輪郭を1つ目の枠の目盛り(0〜1)へ直して
    /// から渡します。
    ///
    /// 相手は Ctrl+クリックで選んだ**先の2つ**です(減算は先に選んだ方から
    /// 後の方を引きます)。1つしか選んでいなければ、同じページにある
    /// その次の図形と組み合わせます。
    pub(crate) fn shapes_boolean(&mut self, op: book::BoolOp) {
        use book::{combine, outline, to_points};
        let n = self.doc.shapes.len();
        let picked: Vec<usize> = self.shape_pick.iter().copied().filter(|&k| k < n).collect();
        let (a, b) = if picked.len() >= 2 {
            (picked[0], picked[1])
        } else {
            let Some(a) = self.shape_sel.filter(|&a| a < n) else {
                self.status = ui::t!("select_two_shapes_ctrl").into();
                return;
            };
            let page = self.doc.shapes[a].page;
            // 同じページの、a の次にある図形
            let Some(b) = self
                .doc
                .shapes
                .iter()
                .enumerate()
                .find(|(k, s)| *k != a && s.page == page)
                .map(|(k, _)| k)
            else {
                self.status = ui::t!("select_two_shapes_ctrl").into();
                return;
            };
            (a, b)
        };
        let sa = self.doc.shapes[a].clone();
        let sb = self.doc.shapes[b].clone();
        // **輪郭を出せない形は断る。** 黙って四角で計算しない
        let (Some(oa), Some(ob)) = (
            outline(&sa.look.kind, &sa.look.points),
            outline(&sb.look.kind, &sb.look.points),
        ) else {
            self.status = ui::t!("shape_cannot_combined_outline").into();
            return;
        };
        let (aw, ah) = (sa.w_mm.max(0.1), sa.h_mm.max(0.1));
        let (bw, bh) = (sb.w_mm.max(0.1), sb.h_mm.max(0.1));
        let ob: Vec<Vec<(f32, f32)>> = ob
            .iter()
            .map(|c| {
                c.iter()
                    .map(|&(x, y)| {
                        // b の 0..1 → 紙の mm → a の 0..1
                        (
                            ((sb.x_mm + x * bw) - sa.x_mm) / aw,
                            ((sb.y_mm + y * bh) - sa.y_mm) / ah,
                        )
                    })
                    .collect()
            })
            .collect();
        let res = combine(&oa, &ob, op);
        if res.is_empty() {
            self.status = ui::t!("nothing_left_not_overlap").into();
            return;
        }
        self.checkpoint_always();
        let pts = to_points(&res);
        {
            let sp = &mut self.doc.shapes[a];
            sp.look.kind = "path".into();
            sp.look.points = pts;
            // 回転と反転は輪郭に焼き込んでいないので落とします(掛けたままだと
            // 二重に掛かる)
            sp.look.rot = 0.0;
            sp.look.flip_h = false;
            sp.look.flip_v = false;
        }
        // 引かれた側は消えます(結合・交差・減算のどれでも1つになる)
        let keep = a - usize::from(b < a);
        self.doc.shapes.remove(b);
        self.shape_pick = vec![keep];
        self.shape_sel = Some(keep);
        self.dirty = true;
        self.relayout_keep();
        let label = match op {
            book::BoolOp::Intersect => ui::t!("intersect"),
            book::BoolOp::Subtract => ui::t!("subtract"),
            _ => ui::t!("union"),
        };
        self.status = ui::tf!("done_turned_into_outline", label).into();
    }
}

/// 図形の分類の鍵(7つ)。**表の画面(calc の `insshape`)と同じ並び**です。
pub(crate) const SHAPE_CATS: &[&str] = &[
    "basic_shapes", "block_arrows", "equation_shapes", "flowchart",
    "stars_ribbons", "callouts", "line_border",
];

/// 分類の鍵 → 画面の見出し(2段目の題にも出します)。
pub(crate) fn shape_cat_label(cat: &str) -> &'static str {
    match cat {
        "block_arrows" => ui::t!("block_arrows"),
        "equation_shapes" => ui::t!("equation_shapes"),
        "flowchart" => ui::t!("flowchart"),
        "stars_ribbons" => ui::t!("stars_ribbons"),
        "callouts" => ui::t!("callouts"),
        "line_border" => ui::t!("line_border"),
        _ => ui::t!("basic_shapes"),
    }
}

/// 分類の中の形の一覧 `(鍵, 見出し)`。
///
/// A copy of `calc::shape_gallery`: repair both together, so that the two screens offer the
/// same shapes in the same order.
pub(crate) fn shape_gallery(cat: &str) -> Vec<(&'static str, &'static str)> {
    match cat {
        "basic_shapes" => vec![
            ui::item!("rectangle"),
            ui::item!("rounded_rectangle"),
            ui::item!("ellipse"),
            ui::item!("triangle"),
            ui::item!("right_triangle"),
            ui::item!("parallelogram"),
            ui::item!("trapezium"),
            ui::item!("diamond"),
            ui::item!("pentagon"),
            ui::item!("hexagon"),
            ui::item!("octagon"),
            ui::item!("cross"),
        ],
        "block_arrows" => vec![
            ui::item!("right_arrow"),
            ui::item!("left_arrow"),
            ui::item!("up_arrow"),
            ui::item!("down_arrow"),
            ui::item!("left_right_arrow"),
            ui::item!("up_down_arrow"),
        ],
        "equation_shapes" => vec![
            ui::item!("plus_sign"),
            ui::item!("minus_sign"),
            ui::item!("multiply_sign"),
            ui::item!("equals_sign"),
            ui::item!("not_equal_sign"),
        ],
        "flowchart" => vec![
            ui::item!("process_step"),
            ui::item!("decision"),
            ui::item!("data"),
            ui::item!("terminator"),
            ui::item!("document_shape"),
            ui::item!("connector"),
        ],
        "stars_ribbons" => vec![
            ui::item!("4_point_star"),
            ui::item!("5_point_star"),
            ui::item!("6_point_star"),
            ui::item!("8_point_star"),
        ],
        "callouts" => vec![
            ui::item!("rectangular_callout"),
            ui::item!("oval_callout"),
        ],
        "line_border" => vec![ui::item!("straight_line"), ui::item!("free_shape_made_points")],
        _ => Vec::new(),
    }
}

/// 図形の鍵 → (prstGeom の名前, 画面の見出し)。表の画面の `shape_kind` と同じ表です。
/// **知らない鍵は四角**(一覧から来る限り起こりませんが、黙って落としません)
pub(crate) fn shape_kind(v: &str) -> (&'static str, &'static str) {
    match v {
        "rounded_rectangle" => ("roundRect", ui::t!("rounded_rectangle")),
        "ellipse" => ("ellipse", ui::t!("ellipse")),
        "triangle" => ("triangle", ui::t!("triangle")),
        "right_triangle" => ("rtTriangle", ui::t!("right_triangle")),
        "parallelogram" => ("parallelogram", ui::t!("parallelogram")),
        "trapezium" => ("trapezoid", ui::t!("trapezium")),
        "diamond" => ("diamond", ui::t!("diamond")),
        "pentagon" => ("pentagon", ui::t!("pentagon")),
        "hexagon" => ("hexagon", ui::t!("hexagon")),
        "octagon" => ("octagon", ui::t!("octagon")),
        "cross" => ("plus", ui::t!("cross")),
        "right_arrow" => ("rightArrow", ui::t!("right_arrow")),
        "left_arrow" => ("leftArrow", ui::t!("left_arrow")),
        "up_arrow" => ("upArrow", ui::t!("up_arrow")),
        "down_arrow" => ("downArrow", ui::t!("down_arrow")),
        "left_right_arrow" => ("leftRightArrow", ui::t!("left_right_arrow")),
        "up_down_arrow" => ("upDownArrow", ui::t!("up_down_arrow")),
        "plus_sign" => ("mathPlus", ui::t!("plus_sign")),
        "minus_sign" => ("mathMinus", ui::t!("minus_sign")),
        "multiply_sign" => ("mathMultiply", ui::t!("multiply_sign")),
        "equals_sign" => ("mathEqual", ui::t!("equals_sign")),
        "not_equal_sign" => ("mathNotEqual", ui::t!("not_equal_sign")),
        "process_step" => ("flowChartProcess", ui::t!("process_step")),
        "decision" => ("flowChartDecision", ui::t!("decision")),
        "data" => ("flowChartInputOutput", ui::t!("data")),
        "terminator" => ("flowChartTerminator", ui::t!("terminator")),
        "document_shape" => ("flowChartDocument", ui::t!("document_shape")),
        "connector" => ("flowChartConnector", ui::t!("connector")),
        "4_point_star" => ("star4", ui::t!("4_point_star")),
        "5_point_star" => ("star5", ui::t!("5_point_star")),
        "6_point_star" => ("star6", ui::t!("6_point_star")),
        "8_point_star" => ("star8", ui::t!("8_point_star")),
        "rectangular_callout" => ("wedgeRectCallout", ui::t!("rectangular_callout")),
        "oval_callout" => ("wedgeEllipseCallout", ui::t!("oval_callout")),
        "straight_line" => ("line", ui::t!("straight_line")),
        "free_shape_made_points" => ("path", ui::t!("free_shape_made_points")),
        _ => ("rect", ui::t!("rectangle")),
    }
}

/// JSON の文字列の中に入れられる形にします(`\` と `"` を逃がします)。
#[cfg(test)]
fn json_str(t: &str) -> String {
    t.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', " ")
}

/// 図形を描く指図(JSON)。`kind` は prstGeom の名前です。
#[cfg(test)]
pub(crate) fn shape_spec(kind: &str, out: &str) -> String {
    format!("{{\"kind\":\"{}\",\"out\":\"{}\"}}", json_str(kind), json_str(out))
}

/// **The height of the middle of a line's letters** (mm, the same scale as
/// `y_mm`), for picking the line under the mouse. The letters are drawn
/// `dip_mm` below the line's `y_mm` (`view.rs`), and their middle stands
/// about a third of their size above that baseline. A click is compared with
/// this, not with a fixed distance from `y_mm`, so a heading drawn low in a
/// tall line and 9pt lines set close together are both hit where they are
/// drawn (2026-09-23)
pub(crate) fn line_middle_mm(line: &typeset::Line) -> f32 {
    let pt = line.cells.iter().map(|c| c.size_pt).fold(0.0f32, f32::max);
    let pt = if pt > 0.0 { pt } else { crate::SIZE_PT };
    line.y_mm + line.dip_mm - pt * 0.35 * 25.4 / 72.0
}

/// How far a line is from a point on the screen (mm), for [`Writer::ten_at`]:
/// the distance from the middle of its letters, plus a quarter of how far the
/// point lies left or right of the letters. Cells side by side in a row stand
/// at the same height, and the second part picks the one under the pointer
fn point_distance(l: &typeset::Line, x_mm: f32, y_mm: f32) -> f32 {
    let body = l.body_cells();
    let (left_cell, right_cell) = match (body.first(), body.last()) {
        (Some(a), Some(b)) => (a.x_mm, b.x_mm + b.w_mm),
        _ => (l.x0_mm, l.x0_mm),
    };
    let dx = if x_mm < left_cell { left_cell - x_mm } else if x_mm > right_cell { x_mm - right_cell } else { 0.0 };
    (line_middle_mm(l) - y_mm).abs() + dx * 0.25
}

/// The byte of a line's text nearest `x_mm` (from the text area's left),
/// counted in the whole text the line belongs to, the way a click counts it
fn byte_in_line(line: &typeset::Line, x_mm: f32) -> usize {
    let body = line.body_cells();
    let base = body.iter().map(|c| c.off).min().unwrap_or(0);
    let mut byte = line.byte0;
    for c in body {
        if x_mm < c.x_mm + c.w_mm / 2.0 {
            break;
        }
        byte = line.byte0 + (c.off + c.ch.len_utf8()) - base;
    }
    byte
}

impl Writer {
    /// **The point under the pointer**, in whichever text is there, without
    /// switching the editing to it (the pointer in px of the editing area).
    /// Inside a cell's box it is that cell; elsewhere the nearest line of the
    /// body or of any cell
    pub(crate) fn ten_at(&self, rel_x: f32, rel_y: f32) -> Option<TextPoint> {
        if self.page.vertical {
            return None;
        }
        let pb = self.page_box();
        let y_mm = pb.mm_y(rel_y);
        let x_mm = pb.mm_x(rel_x) - self.left_at(y_mm);
        let box_h = self
            .page
            .cell_boxes
            .iter()
            .find(|b| x_mm >= b.x_mm && x_mm <= b.x_mm + b.w_mm && y_mm >= b.top_mm && y_mm <= b.top_mm + b.h_mm)
            .map(|b| (b.table, b.row, b.col));
        let line = self
            .page
            .lines
            .iter()
            .filter(|l| (l.from_body || l.cell.is_some()) && !l.body_cells().is_empty())
            .filter(|l| box_h.is_none() || l.cell == box_h)
            .min_by(|p, q| point_distance(p, x_mm, y_mm).total_cmp(&point_distance(q, x_mm, y_mm)))?;
        Some(TextPoint { cell: line.cell, byte: byte_in_line(line, x_mm) })
    }

    /// The point where the editing stands now (the caret of the body or of
    /// the cell being edited)
    pub(crate) fn caret_point(&self) -> TextPoint {
        let cell = match self.target {
            Target::Body => None,
            Target::Cell { table, row, col } => Some((table, row, col)),
        };
        TextPoint { cell, byte: self.ed.cursor() }
    }

    /// The line a point stands in (index into `page.lines`)
    fn line_of_point(&self, t: &TextPoint) -> Option<usize> {
        let lines = &self.page.lines;
        let same = |l: &typeset::Line| match t.cell {
            None => l.from_body,
            Some(id) => l.cell == Some(id),
        };
        let holds = |i: &usize| same(&lines[*i]) && t.byte >= lines[*i].byte0 && t.byte <= lines[*i].byte_end();
        // A line with no letter holds the caret of an empty paragraph or cell
        (0..lines.len())
            .find(|i| holds(i) && !lines[*i].body_cells().is_empty())
            .or_else(|| (0..lines.len()).find(holds))
    }

    /// Where each table sits in the body text: the byte where the paragraph
    /// after it starts (one past the end when nothing follows). The body text
    /// is the paragraphs joined by line breaks, and holds no table
    fn table_positions(&self) -> Vec<usize> {
        let mut at = 0usize;
        let mut out = Vec::new();
        for b in &self.doc.blocks {
            match b {
                typeset::Block::Para(p) => at += p.runs.iter().map(|r| r.text.len()).sum::<usize>() + 1,
                typeset::Block::Table(_) => out.push(at),
            }
        }
        out
    }

    /// **What a selection across texts takes, the way Word takes it.**
    ///
    /// Across the body and a table, the table part is whole rows: the rows
    /// from the one the selection enters to the end of the table, every row
    /// of a table it passes over, and the rows up to the one it stops in.
    /// Word does not let a selection hold part of a table together with text
    /// outside it (decided 2026-09-23). With both ends in one table, it is the
    /// block of cells between them
    pub(crate) fn range_of(&self) -> Option<Span> {
        let (a, b) = self.extent?;
        // Two cells of one table. An end can be the lower part of a merged cell, which has no line
        // on the screen
        if let (Some((t, ra, ca)), Some((tb, rb, cb))) = (a.cell, b.cell) {
            if t == tb {
                let there = |t: &typeset::Table, r: usize, c: usize| t.rows.get(r).is_some_and(|row| c < row.len());
                return self.doc.tables().nth(t).filter(|t| there(t, ra, ca) && there(t, rb, cb)).map(|x| Span::block(t, x, (ra, ca), (rb, cb)));
            }
        }
        let key_of = |t: &TextPoint| -> Option<(f32, f32, usize)> {
            let l = &self.page.lines[self.line_of_point(t)?];
            Some((l.y_mm, l.x0_mm, t.byte))
        };
        let (ka, kb) = (key_of(&a)?, key_of(&b)?);
        let before_mm = ka.0.total_cmp(&kb.0).then(ka.1.total_cmp(&kb.1)).then(ka.2.cmp(&kb.2)).is_le();
        let (s, e) = if before_mm { (a, b) } else { (b, a) };
        let everything = self.doc.body_text().len();
        let positions = self.table_positions();
        let p = |t: usize| positions.get(t).copied().unwrap_or(everything + 1);
        let row_total = |t: usize| self.doc.tables().nth(t).map(|tb| tb.rows.len()).unwrap_or(0);
        // A selection that starts in a table goes on from the paragraph after
        // it; one that stops in a table ends with the paragraph before it
        let bs = match s.cell {
            None => s.byte,
            Some((t, ..)) => p(t).min(everything),
        };
        let be = match e.cell {
            None => e.byte,
            Some((t, ..)) => p(t).saturating_sub(1).min(everything),
        }
        .max(bs);
        // From a table to the start of the paragraph right after it: nothing of the body is
        // selected, and Euro-Office holds the rows as a block of cells (Delete empties them)
        if let (Some((t, r, _)), None) = (s.cell, e.cell) {
            if positions.get(t) == Some(&e.byte) {
                let last = row_total(t).saturating_sub(1);
                return self.doc.tables().nth(t).map(|tb| Span::block(t, tb, (r, 0), (last, usize::MAX)));
            }
        }
        let mut rows = Vec::new();
        if let Some((t, r, _)) = s.cell {
            rows.push((t, r, row_total(t).saturating_sub(1)));
        }
        for (t, &pt) in positions.iter().enumerate() {
            let at_edge = s.cell.map(|c| c.0) == Some(t) || e.cell.map(|c| c.0) == Some(t);
            if !at_edge && bs < pt && pt <= be && row_total(t) > 0 {
                rows.push((t, 0, row_total(t) - 1));
            }
        }
        if let Some((t, r, _)) = e.cell {
            rows.push((t, 0, r));
        }
        rows.sort();
        Some(Span { body: bs..be, rows, cells: None, grid: 0..0, mark: Vec::new() })
    }

    /// Whether [`Self::extent`] takes more than one text: some table rows, or
    /// more than one cell. A drag that stays in one text with nothing between
    /// its ends is the plain selection
    pub(crate) fn extent_is_mixed(&self) -> bool {
        match self.range_of() {
            Some(h) => {
                !h.rows.is_empty()
                    || h.cells.is_some_and(|(t, ..)| match self.doc.tables().nth(t) {
                        // The lower parts of a merged cell are not cells of their own
                        Some(tb) => h.mark.iter().filter(|m| tb.rows[m.0][m.1].v_merge != typeset::VMerge::Continue).count() > 1,
                        None => false,
                    })
            }
            None => false,
        }
    }

    /// The whole text of the body or of one cell, as it stands now
    pub(crate) fn ten_no_text(&self, cell: Option<(usize, usize, usize)>) -> String {
        let now_at = match self.target {
            Target::Body => None,
            Target::Cell { table, row, col } => Some((table, row, col)),
        };
        if cell == now_at {
            return self.ed.text().to_string();
        }
        match cell {
            None => self.doc.body_text(),
            Some((t, r, c)) => self
                .doc
                .tables()
                .nth(t)
                .and_then(|tb| tb.rows.get(r))
                .and_then(|row| row.get(c))
                .map(cell_text)
                .unwrap_or_default(),
        }
    }

    /// **The text of a selection across texts**, for copying: the body text
    /// it covers and the cells of its rows, in the order of the document. A
    /// row is one line with its cells between tabs, the way Word puts a
    /// table on the clipboard as plain text
    pub(crate) fn extent_text(&self) -> String {
        let Some(h) = self.range_of() else { return String::new() };
        let main_text = self.ten_no_text(None);
        let mut out: Vec<String> = Vec::new();
        let mut at = 0usize;
        let mut ti = 0usize;
        for b in &self.doc.blocks {
            match b {
                typeset::Block::Para(p) => {
                    let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
                    let (a, z) = (at.max(h.body.start), (at + len).min(h.body.end));
                    let inner_xml = at >= h.body.start && at + len <= h.body.end && h.body.start < h.body.end;
                    if a < z || inner_xml {
                        let (mut a, mut z) = (a.min(main_text.len()), z.max(a).min(main_text.len()));
                        while a > 0 && !main_text.is_char_boundary(a) {
                            a -= 1;
                        }
                        while z < main_text.len() && !main_text.is_char_boundary(z) {
                            z += 1;
                        }
                        out.push(main_text[a..z].to_string());
                    }
                    at += len + 1;
                }
                typeset::Block::Table(tb) => {
                    for (r, row) in tb.rows.iter().enumerate() {
                        let cells: Vec<String> = row
                            .iter()
                            .enumerate()
                            .filter(|(c, _)| h.covers(ti, r, *c))
                            .map(|(c, _)| self.ten_no_text(Some((ti, r, c))))
                            .collect();
                        if !cells.is_empty() {
                            out.push(cells.join("\t"));
                        }
                    }
                    ti += 1;
                }
            }
        }
        out.join("\n")
    }

    /// **The Delete key on a selection across texts**, as Euro-Office does it:
    /// a block of cells inside one table is emptied, whatever its shape; rows
    /// that the selection reaches from outside the table go (the whole table
    /// when every row goes), and the body text in it is taken out. The
    /// paragraph before a table that goes and the one after it stay two
    /// paragraphs. One step of Undo brings it all back
    pub(crate) fn extent_clear(&mut self) {
        self.extent_delete(false, false);
    }

    /// **BackSpace and Cut on a selection across texts**: as Delete, but a
    /// block of cells is removed from its table: whole rows, whole columns,
    /// the whole table, or single cells with the rest of the row moved left
    /// (Euro-Office, 2026-12-23)
    pub(crate) fn extent_remove(&mut self) {
        self.extent_delete(true, false);
    }

    /// **Typing over a selection across texts**: over a block of cells the
    /// first cell's content is replaced and the other cells stay; elsewhere
    /// the selection is deleted and the text on both sides of a table that
    /// went becomes one paragraph (Euro-Office, 2026-12-23)
    pub(crate) fn extent_turn(&mut self) {
        let Some(h) = self.range_of() else { return };
        match h.cells {
            Some((t, r, _, c, _)) if h.rows.is_empty() && h.body.is_empty() => {
                if crate::exttable::is_external(&self.doc, t) {
                    self.say_table_read_only(t);
                    return;
                }
                self.flush_target();
                self.extent = None;
                self.pressed = None;
                self.retarget_fresh(Target::Cell { table: t, row: r, col: c });
                let end = self.ed.text().len();
                self.ed.move_to(0, false);
                self.ed.move_to(end, true);
                self.relayout_keep();
            }
            _ => self.extent_delete(false, true),
        }
    }

    fn extent_delete(&mut self, remove_cells: bool, join: bool) {
        let Some(h) = self.range_of() else { return };
        // A table that is read from a file is not edited: nothing of the selection goes
        let touched = h.cells.iter().map(|c| c.0).chain(h.rows.iter().map(|r| r.0)).find(|&t| crate::exttable::is_external(&self.doc, t));
        if let Some(t) = touched {
            self.say_table_read_only(t);
            return;
        }
        self.checkpoint(false);
        self.flush_target();
        // Where the tables that may go sit in the body text, before anything goes
        let tables_at: Vec<usize> = {
            let mut at = 0usize;
            let mut out = Vec::new();
            for b in &self.doc.blocks {
                match b {
                    typeset::Block::Para(p) => at += p.text_len() + 1,
                    typeset::Block::Table(_) => out.push(at),
                }
            }
            out
        };
        let mut whole_rows = h.rows.clone();
        let mut gone_tables: Vec<usize> = Vec::new();
        // the cell the caret goes to when the selection was inside one table
        let mut caret_cell = None;
        if let Some((t, r0, r1, c0, c1)) = h.cells {
            caret_cell = Some((t, r0, c0));
            let (full_w, full_h) = match self.doc.tables().nth(t) {
                Some(tb) => (
                    (r0..=r1).all(|r| tb.rows.get(r).is_some_and(|row| (0..row.len()).all(|c| row[c].row_pad.is_some() || h.covers(t, r, c)))),
                    (0..tb.rows.len()).all(|r| h.mark.iter().any(|m| m.0 == r)),
                ),
                None => (false, false),
            };
            let _ = c1;
            if !remove_cells {
                if let Some(tb) = self.table_mut(t) {
                    for &(r, c) in &h.mark {
                        if tb.rows[r][c].v_merge != typeset::VMerge::Continue {
                            set_cell_text(&mut tb.rows[r][c], "", None);
                        }
                    }
                }
            } else if full_w {
                // whole rows (the table when they are all of them)
                whole_rows.push((t, r0, r1));
            } else if let Some(tb) = self.table_mut(t) {
                if full_h {
                    if !tb.delete_cols(h.grid.clone()) {
                        whole_rows.push((t, 0, usize::MAX));
                    }
                } else {
                    remove_block(tb, &h.mark);
                }
            }
        }
        // rows, from the last table back, so the table numbers stay right
        for &(t, r0, r1) in whole_rows.iter().rev() {
            if self.table_mut(t).is_some_and(|tb| !tb.delete_rows(r0, r1)) {
                gone_tables.push(t);
            }
        }
        let gone = gone_tables.clone();
        for t in gone_tables {
            if let Some(bi) = self
                .doc
                .blocks
                .iter()
                .enumerate()
                .filter(|(_, b)| matches!(b, typeset::Block::Table(_)))
                .nth(t)
                .map(|(i, _)| i)
            {
                self.doc.remove_block(bi);
            }
        }
        // the body text; a table left between its ends stays (`splice_text`)
        let (a, mut b) = (h.body.start, h.body.end);
        if a < b {
            // The tables that went from between the two ends of the text
            let between: Vec<usize> = gone.iter().filter_map(|&t| tables_at.get(t).copied()).filter(|&p| a < p && p <= b).collect();
            match (between.iter().min(), between.iter().max()) {
                (Some(&first), Some(&last)) if !join => {
                    let text = self.doc.body_text();
                    // A paragraph selected to its end goes with its mark
                    if b >= last && text[b..].starts_with('\n') {
                        b += 1;
                    }
                    if b > last {
                        self.doc.splice_text(last, b, "");
                    }
                    if last > first {
                        self.doc.splice_text(first, last, "");
                    }
                    let from_start = a == 0 || text[..a].ends_with('\n');
                    let to = if from_start { first } else { first - 1 };
                    if to > a {
                        self.doc.splice_text(a, to, "");
                    }
                }
                _ => self.doc.splice_text(a, b, ""),
            }
        }
        self.extent = None;
        self.pressed = None;
        match caret_cell {
            Some((t, r, c)) if h.rows.is_empty() && h.body.is_empty() && !gone.contains(&t) => {
                let (r, c) = match self.doc.tables().nth(t) {
                    Some(tb) => {
                        let r = r.min(tb.rows.len().saturating_sub(1));
                        let n = tb.rows.get(r).map_or(1, |row| row.iter().filter(|x| x.row_pad.is_none()).count());
                        (r, c.min(n.saturating_sub(1)))
                    }
                    None => (0, 0),
                };
                self.retarget_fresh(Target::Cell { table: t, row: r, col: c });
                self.ed.move_to(0, false);
            }
            _ => {
                self.retarget_fresh(Target::Body);
                // A table that went and held the whole selection: the caret stands where it was
                let at = match caret_cell {
                    Some((t, _, _)) if h.body.is_empty() && h.rows.is_empty() => tables_at.get(t).copied().unwrap_or(0),
                    _ => h.body.start,
                };
                self.ed.move_to(at.min(self.ed.text().len()), false);
            }
        }
        self.dirty = true;
        self.relayout_keep();
    }
}

/// Removes a block of cells and moves the rest of each row left. The grid
/// keeps its columns: the row ends with as many empty grid columns
/// (`w:gridAfter`, ECMA-376 17.4.14), which is what Euro-Office writes
fn remove_block(tb: &mut typeset::Table, cells: &[(usize, usize)]) {
    for r in 0..tb.rows.len() {
        let mut gone = 0usize;
        for &(_, c) in cells.iter().rev().filter(|m| m.0 == r) {
            gone += tb.rows[r].remove(c).span();
            tb.marks_cells_removed(r, c, 1);
        }
        if gone == 0 {
            continue;
        }
        let span = gone.min(u8::MAX as usize) as u8;
        match tb.rows[r].last_mut() {
            Some(last) if last.row_pad.is_some_and(|p| p.after) => last.col_span = (last.span() as u8).saturating_add(span),
            _ => tb.rows[r].push(typeset::Cellbox {
                col_span: span,
                borders: typeset::CellBorders {
                    top: Some(false),
                    left: Some(false),
                    bottom: Some(false),
                    right: Some(false),
                    ..Default::default()
                },
                row_pad: Some(typeset::RowPad { after: true, w: None }),
                ..Default::default()
            }),
        }
    }
    tb.mend_merges();
}

/// What a selection across texts takes ([`Writer::range_of`]): a range of the
/// body text, whole table rows `(table, first row, last row)`, or a block of
/// cells in one table `(table, first row, last row, first column, last
/// column)`
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Span {
    pub body: std::ops::Range<usize>,
    pub rows: Vec<(usize, usize, usize)>,
    pub cells: Option<(usize, usize, usize, usize, usize)>,
    /// The grid columns of the block of cells, and its cells (row, place in the row). A row whose
    /// cells span several columns has fewer cells than the row next to it, so the numbers of the
    /// first and the last cell in `cells` say nothing of the rows between
    pub grid: std::ops::Range<usize>,
    pub mark: Vec<(usize, usize)>,
}

impl Span {
    /// The block of cells between two cells of a table
    fn block(ti: usize, t: &typeset::Table, a: (usize, usize), b: (usize, usize)) -> Span {
        let (ga, gb) = (t.grid_of(a.0, a.1), t.grid_of(b.0, b.1));
        let grid = ga.start.min(gb.start)..ga.end.max(gb.end);
        let (r0, r1) = (a.0.min(b.0), a.0.max(b.0));
        let mark = t.block_cells(r0..r1 + 1, &grid);
        let first = |r: usize| mark.iter().filter(move |m| m.0 == r).map(|m| m.1);
        let (c0, c1) = (first(r0).min().unwrap_or(0), first(r1).max().unwrap_or(0));
        Span { body: 0..0, rows: Vec::new(), cells: Some((ti, r0, r1, c0, c1)), grid, mark }
    }

    /// Whether a cell is in the selection
    pub(crate) fn covers(&self, t: usize, r: usize, c: usize) -> bool {
        self.rows.iter().any(|&(ht, r0, r1)| ht == t && r >= r0 && r <= r1)
            || self.cells.is_some_and(|b| b.0 == t && self.mark.binary_search(&(r, c)).is_ok())
    }
}
