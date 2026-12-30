//! **文字の編集と紙面。** 選択・段落書式・目次・相互参照・印刷。

use crate::*;

impl Writer {
    /// 文字位置 → 紙の上の座標(キャレットを出すため)
    /// 語の単位でカーソルを動かす(Ctrl+←→)。
    pub(crate) fn word_move(&mut self, forward: bool, extend: bool) {
        let t = self.ed.text().to_string();
        let np = word_boundary(&t, self.ed.cursor(), forward);
        self.ed.move_to(np, extend);
        self.follow_caret();
    }

    /// Selects the word under the cursor (double click).
    pub(crate) fn select_word(&mut self) {
        let ed = if self.hf_edit.is_some() { &mut self.hf_ed } else { &mut self.ed };
        let t = ed.text().to_string();
        if let Some((sb, eb)) = word_span(&t, ed.cursor()) {
            ed.move_to(sb, false);
            ed.move_to(eb, true);
        }
    }

    /// The paragraph under the caret, in the body, a table cell, a shape or a text box (three
    /// clicks; Euro-Office selects the whole paragraph, `Paragraph.js` `Selection_SetStart` for an
    /// odd click count of three or more)
    pub(crate) fn select_paragraph(&mut self) {
        let shape = self.keys_go_to_shape();
        let ed = if shape { &mut self.shape_ed } else { &mut self.ed };
        let t = ed.text().to_string();
        let pos = ed.cursor().min(t.len());
        let s = t[..pos].rfind('\n').map_or(0, |i| i + 1);
        let e = t[pos..].find('\n').map_or(t.len(), |i| pos + i);
        ed.move_to(s, false);
        ed.move_to(e, true);
        self.para_picked = (!shape).then_some((self.target, s..e));
    }

    /// Before Delete, Backspace or Cut: a paragraph picked by three clicks goes with its mark,
    /// so that no empty paragraph is left (Euro-Office). The mark is taken only when another
    /// paragraph follows in the same text; before a table and at the end the paragraph stays
    pub(crate) fn take_para_mark(&mut self) {
        let Some((target, picked)) = self.para_picked.take() else { return };
        if target != self.target || self.extent.is_some() || self.ed.selection() != picked || !self.keys_go_to_body() {
            return;
        }
        let follows = self.ed.text().get(picked.end..).is_some_and(|t| t.starts_with('\n'))
            && (target != Target::Body || {
                let n = self.ed.text()[..picked.start].matches('\n').count();
                let at = self
                    .doc
                    .blocks
                    .iter()
                    .enumerate()
                    .filter(|(_, b)| matches!(b, typeset::Block::Para(_)))
                    .nth(n)
                    .map(|(i, _)| i);
                at.is_some_and(|i| matches!(self.doc.blocks.get(i + 1), Some(typeset::Block::Para(_))))
            });
        if follows {
            self.ed.move_to(picked.start, false);
            self.ed.move_to(picked.end + 1, true);
        }
    }

    /// Deletes a selection that holds paragraph marks from the document itself, at exactly the
    /// selected place. (The text editor alone tells the document only the new text, and where
    /// the same letters stand before and after a mark the place is then taken wrongly: the
    /// paragraph left over got the look of the deleted one.) False when this is not the case
    pub(crate) fn delete_across_marks(&mut self) -> bool {
        let sel = self.ed.selection();
        if self.extent.is_some() || self.shape_text.is_some() || self.hf_edit.is_some() || !self.keys_go_to_body() || self.protected() {
            return false;
        }
        if !self.ed.text().get(sel.clone()).is_some_and(|t| t.contains('\n')) || self.in_external_table() {
            return false;
        }
        if !self.drop_drawings_of_selection() {
            self.key_checkpoint(false);
        }
        self.flush_target();
        match self.target {
            Target::Body => {
                if self.raw_para_at_cursor() {
                    return false;
                }
                self.doc.splice_text(sel.start, sel.end, "");
            }
            Target::Cell { table, row, col } => {
                let tables = self.doc.blocks.iter_mut().filter_map(|b| match b {
                    typeset::Block::Table(t) => Some(t),
                    _ => None,
                });
                let Some(cell) = tables.skip(table).take(1).next().and_then(|t| t.rows.get_mut(row)?.get_mut(col)) else { return false };
                let blocks = std::mem::take(&mut cell.paragraphs).into_iter().map(typeset::Block::Para).collect();
                let mut one = typeset::Document { blocks, ..Default::default() };
                one.splice_text(sel.start, sel.end, "");
                cell.paragraphs = one.blocks.into_iter().filter_map(|b| match b {
                    typeset::Block::Para(p) => Some(p),
                    _ => None,
                }).collect();
            }
        }
        let target = self.target;
        self.retarget_fresh(target);
        self.ed.move_to(sel.start.min(self.ed.text().len()), false);
        self.dirty = true;
        self.record_now();
        self.relayout_keep();
        true
    }

    /// Whether the whole body is selected
    pub(crate) fn all_selected(&self) -> bool {
        let len = self.doc.body_text().len();
        match self.extent {
            Some((a, b)) => {
                let (s, e) = if a.cell.is_none() && a.byte == 0 { (a, b) } else { (b, a) };
                s.cell.is_none() && s.byte == 0 && e.cell.is_none() && e.byte == len
            }
            None => self.target == Target::Body && self.hf_edit.is_none() && self.keys_go_to_body() && self.ed.selection() == (0..len),
        }
    }

    /// After everything was selected and deleted, the one paragraph left is a plain one, as in
    /// Euro-Office
    pub(crate) fn plain_after_all(&mut self, was_all: bool) {
        if !was_all || self.track || self.doc.blocks.len() != 1 {
            return;
        }
        let Some(typeset::Block::Para(p)) = self.doc.blocks.first_mut() else { return };
        if p.text_len() > 0 {
            return;
        }
        let plain = typeset::Paragraph { line_spacing: p.line_spacing.min(1.0), sect: p.sect.take(), ..Default::default() };
        *p = plain;
        self.relayout_keep();
    }

    /// いまの(見た目の)行を選ぶ(三度クリック)。
    pub(crate) fn select_line(&mut self) {
        let pos = self.ed.cursor();
        let want = match self.target {
            Target::Body => None,
            Target::Cell { table, row, col } => Some((table, row, col)),
        };
        let mut hit: Option<(usize, usize)> = None;
        for l in self.page.lines.iter().filter(|l| match want {
            None => l.from_body,
            Some(id) => l.cell == Some(id),
        }) {
            if l.byte0 <= pos {
                hit = Some((l.byte0, l.byte_end()));
            }
        }
        if let Some((s, e)) = hit {
            self.ed.move_to(s, false);
            self.ed.move_to(e, true);
        }
    }

    /// Home / End。見た目の行の頭(`end` なら末尾)へ動かします。
    /// 既に行頭(行末)にいるときは、段落の頭(末尾)へ動かします。
    #[cfg(test)]
    pub(crate) fn line_home_end(&mut self, end: bool) {
        self.line_home_end_select(end, false);
    }

    /// Home / End; `extend` (Shift) keeps the other end of the selection where it was
    pub(crate) fn line_home_end_select(&mut self, end: bool, extend: bool) {
        let text = self.ed.text().to_string();
        let pos = self.ed.cursor().min(text.len());
        let want = match self.target {
            Target::Body => None,
            Target::Cell { table, row, col } => Some((table, row, col)),
        };
        // 段落(改行で区切った範囲)
        let ps = text[..pos].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let pe = text[pos..].find('\n').map(|i| pos + i).unwrap_or(text.len());
        let lines: Vec<&typeset::Line> = self
            .page
            .lines
            .iter()
            .filter(|l| match want {
                None => l.from_body,
                Some(id) => l.cell == Some(id),
            })
            .collect();
        // 折り返しの境目では、Home は後ろの行、End は前の行のものとして見る
        // (境目で End を押したら「その行の末尾にいる」ので、次は段落の末尾へ)
        let (ls, le) = match lines
            .iter()
            .rposition(|l| if end { l.byte0 < pos || l.byte0 == ps } else { l.byte0 <= pos })
        {
            Some(i) => {
                let l = lines[i];
                (l.byte0.clamp(ps, pe), l.byte_end().clamp(l.byte0.min(pe), pe))
            }
            None => (ps, pe),
        };
        let target = if end {
            if pos >= le { pe } else { le }
        } else if pos <= ls {
            ps
        } else {
            ls
        };
        self.ed.move_to(target.min(text.len()), extend);
        self.follow_caret();
    }

    /// 1画面ぶん(PageUp/PageDown)。見た目の行を数えて動く。
    pub(crate) fn page_move(&mut self, down: bool) {
        self.page_move_select(down, false);
    }

    /// PageUp / PageDown; `extend` (Shift) selects what the caret passes over
    pub(crate) fn page_move_select(&mut self, down: bool, extend: bool) {
        self.nav_page(down, extend);
    }

    /// カーソルの紙面上の位置と、そこの文字の大きさ(pt)。
    /// キャレットは**その場の文字の大きさで**描く — 見出しの中で
    /// 小さいままだと、どこに立っているのか分からない。
    pub(crate) fn caret_xy(&self) -> (f32, f32, f32) {
        if let Some(c) = self.shape_caret_xy() {
            return c;
        }
        let cur = self.ed.cursor();
        // 行の頭のバイト位置(byte0)は組版が持っている。
        // 行の文字数で数え直すと、折り返しで落ちた空白や空行でずれる。
        // 折り返し・段落の境目では**後ろの行**に立てる(Enter の直後は次の行)
        let want = match self.target {
            Target::Body => None,
            Target::Cell { table, row, col } => Some((table, row, col)),
        };
        let mut hit: Option<(f32, f32, f32)> = None;
        // The last line that holds the caret is the one it stands on, so the lines are looked
        // at from the end and the first one found is taken (the characters of the lines before
        // it are not touched)
        for (li, line) in self.page.lines.iter().enumerate().rev().filter(|(_, l)| match want {
            None => l.from_body,
            Some(id) => l.cell == Some(id),
        }) {
            if cur < line.byte0 {
                continue;
            }
            if cur > line.byte_end() + 1 {
                continue;
            }
            let within = cur.saturating_sub(line.byte0);
            // 頭の印(・や番号)は飛ばして本文の字に立つ(2026-09-11)
            let at = line.cell_at(within);
            let x = line.x_at(within);
            let pt = at
                .or_else(|| line.cells.last())
                .map(|c| c.size_pt)
                .unwrap_or(SIZE_PT);
            hit = if self.page.vertical {
                // 縦書き: x は列、y は上からの距離(スクロール追従がこれを見る)
                let col = self.page.vert_x.get(li).copied().unwrap_or(0.0);
                Some((col, line.y_mm + x, pt))
            } else {
                // The caret stands on the baseline the letters are drawn on,
                // `y_mm + dip_mm`, the same as the text in `view.rs`. A line
                // taller than its letters (a heading at 1.25 lines) drops its
                // letters by `dip_mm`, and the caret stood that much higher
                // than the word it was in (2.28mm on the e22e6b47 heading,
                // 2026-09-23)
                Some((self.left_at(line.y_mm) + x, line.y_mm + line.dip_mm, pt))
            };
            break;
        }
        hit.unwrap_or((
            self.pg.left_mm,
            self.page.lines.last().map(|l| l.y_mm).unwrap_or(self.pg.top_mm),
            SIZE_PT,
        ))
    }

    /// Review > Proofing. English is checked by the dictionary, Japanese by the
    /// notation, wording and okurigana rules.
    ///
    /// A part that could not be checked is always reported, so that "no findings"
    /// is never said by mistake.
    pub(crate) fn run_proof(&mut self) {
        let r = self.checker.check(self.ed.text());
        self.proof_msg = r.summary().into();
        self.proof = r.findings;
    }

    /// Closes the panel with the findings of the proofreading
    pub(crate) fn proof_close(&mut self) {
        self.proof.clear();
        self.proof_msg = "".into();
    }

    /// Formats the paragraphs the selection touches in the cell that is edited
    pub(crate) fn each_cell_para(&mut self, f: impl Fn(&mut typeset::Paragraph)) {
        if self.refuse_external_table() {
            return;
        }
        self.checkpoint(false); // 表のセルの段落
        let Target::Cell { table, row, col } = self.target else { return };
        let (first, last) = {
            let (text, sel) = (self.ed.text(), self.ed.selection());
            let at = |n: usize| text[..n.min(text.len())].matches('\n').count();
            let last = if sel.end > sel.start && text[..sel.end.min(text.len())].ends_with('\n') { at(sel.end) - 1 } else { at(sel.end) };
            (at(sel.start), last.max(at(sel.start)))
        };
        self.flush_target();
        if let Some(typeset::Block::Table(tb)) = self
            .doc
            .blocks
            .iter_mut()
            .filter(|b| matches!(b, typeset::Block::Table(_)))
            .nth(table)
        {
            if let Some(cell) = tb.rows.get_mut(row).and_then(|r| r.get_mut(col)) {
                // The paragraphs the selection touches, as in the body
                for (i, p) in cell.paragraphs.iter_mut().enumerate() {
                    if (first..=last).contains(&i) {
                        f(p);
                    }
                }
            }
        }
    }

    /// Applies `f` to the paragraphs of a selection across texts (several cells, or the body and
    /// tables): the paragraphs of the body range and every paragraph of the cells it takes.
    /// False when the selection is not one of those.
    pub(crate) fn para_extent(&mut self, f: &dyn Fn(&mut typeset::Paragraph)) -> bool {
        if !self.extent_is_mixed() {
            return false;
        }
        let Some(h) = self.range_of() else { return false };
        self.flush_target();
        if h.body.start < h.body.end {
            self.doc.apply_para(h.body.clone(), |p| f(p));
        }
        let mut cells = Vec::new();
        for (t, tb) in self.doc.tables().enumerate() {
            for (r, row) in tb.rows.iter().enumerate() {
                for c in 0..row.len() {
                    if h.covers(t, r, c) {
                        cells.push((t, r, c));
                    }
                }
            }
        }
        for (t, r, c) in cells {
            let Some(cell) = self.table_mut(t).and_then(|tb| tb.rows.get_mut(r)).and_then(|row| row.get_mut(c)) else { continue };
            for p in &mut cell.paragraphs {
                f(p);
            }
        }
        self.dirty = true;
        self.relayout_keep();
        true
    }

    /// **いまのセルそのもの**(揃え・塗り・結合)を直す。表の外では何もしない。
    /// リボンの的の順で、表の画面のセルの操作が文章の表でも効く形(2026-09-04)
    pub(crate) fn cell(&mut self, f: impl Fn(&mut typeset::Cellbox)) {
        if self.refuse_external_table() {
            return;
        }
        // The selected cells, or the one with the caret
        let Some(block) = self.table_block() else { return };
        self.checkpoint(false);
        self.flush_target();
        if let Some(tb) = self.table_mut(block.table) {
            for (r, c) in block.cells {
                f(&mut tb.rows[r][c]);
            }
        }
        self.dirty = true;
        self.relayout_keep();
    }

    /// Changes the character look of what the character buttons act on (see `fmtscope`).
    pub(crate) fn toggle(&mut self, f: impl Fn(&mut typeset::CharFormat)) {
        self.fmt_apply(&|r: &mut typeset::Run| f(&mut r.fmt));
    }

    /// 選んでいる段落の性質を変える。
    pub(crate) fn para(&mut self, f: impl Fn(&mut typeset::Paragraph)) {
        self.para_ranged(None, f);
    }

    /// [`Self::para`] on the paragraphs of the body that hold the bytes of `over`, instead of the
    /// selection (the whole list the caret is in)
    pub(crate) fn para_ranged(&mut self, over: Option<std::ops::Range<usize>>, f: impl Fn(&mut typeset::Paragraph)) {
        if self.refuse_external_table() {
            return;
        }
        self.checkpoint(false); // 段落の性質(揃え・箇条書き・字下げ・行間)
        if self.protected() {
            self.status =
                ui::t!("protected_read_only_protection").into();
            return;
        }
        if self.hf_edit.is_some() {
            self.hf_para(f);
            return;
        }
        if over.is_none() && self.para_extent(&f) {
            return;
        }
        match self.target {
            Target::Body => {
                let sel = over.unwrap_or_else(|| self.ed.selection());
                self.doc.set_body_text_at(self.ed.text(), self.ed.last_splice());
                self.doc.apply_para(sel, f);
            }
            Target::Cell { .. } => self.each_cell_para(f),
        }
        self.dirty = true;
        self.relayout_keep();
    }

    /// The paragraph the caret (or the start of the selection) is in, in the body or in a cell: its
    /// number in that text, the byte it starts at, and the paragraph
    pub(crate) fn para_at_caret(&self) -> Option<(usize, usize, &typeset::Paragraph)> {
        let at = self.ed.selection().start;
        let mut from = 0usize;
        for (i, p) in self.note_paragraphs(self.target).enumerate() {
            let end = from + p.text_len();
            if at <= end {
                return Some((i, from, p));
            }
            from = end + 1;
        }
        None
    }

    /// Enter on an empty item of a list, as Euro-Office and Word do it: an item below the first
    /// level goes up one level, one of the first level becomes a plain paragraph. No paragraph is
    /// added. True when it was done; otherwise the caller puts the line break in
    pub(crate) fn enter_on_empty_list_item(&mut self) -> bool {
        if !self.keys_go_to_body() || self.hf_edit.is_some() || self.ed.has_selection() || self.extent.is_some() {
            return false;
        }
        self.flush_target();
        let lists = self.style_lists();
        let Some((_, _, p)) = self.para_at_caret() else { return false };
        if p.runs.iter().any(|r| !r.text.trim().is_empty()) || crate::fmtscope::eff_list(p, &lists) == ListKind::None {
            return false;
        }
        let list_par = self.list_paragraph_id();
        self.para(move |p| {
            if p.indent > 0 {
                p.indent -= 1;
                if p.left_twips != 0 {
                    p.left_twips = (p.left_twips - 720).max(0);
                }
                return;
            }
            let from_style = p.style_id.as_ref().is_some_and(|i| lists.contains_key(i));
            Self::take_list_off(p, from_style, list_par.as_deref());
        });
        true
    }

    /// A space typed after `*`, `-`, `>`, `1.` or `1)` at the start of a paragraph makes the
    /// paragraph an item of a list, as in Euro-Office (`private_GetSuitableNumPr`). A number goes
    /// on with the list of the paragraph before when it is one of the next two of it. It is a step of
    /// Undo of its own, so Undo gives the typed letters back
    pub(crate) fn list_as_typed(&mut self) -> bool {
        let Some(s) = self.ed.last_splice() else { return false };
        if self.track || s.start != s.end || s.len != 1 || self.ed.cursor() != s.start + 1 || self.ed.text().as_bytes().get(s.start) != Some(&b' ') {
            return false;
        }
        let Some((i, from, p)) = self.para_at_caret() else { return false };
        let lists = self.style_lists();
        if s.start <= from || s.start > from + 4 || p.style != typeset::ParaStyle::Body || crate::fmtscope::eff_list(p, &lists) != ListKind::None {
            return false;
        }
        let typed = self.ed.text()[from..s.start].to_string();
        let before = i.checked_sub(1).and_then(|k| self.note_paragraphs(self.target).nth(k)).cloned();
        // AsciiDoc and Markdown keep one kind of bullet, and `>` is a quotation there
        let plain = self.native || self.new_md || self.code.is_some();
        let bullet = match typed.as_str() {
            "-" if plain => Some("\u{2022}"),
            ">" if plain => None,
            "*" => Some("\u{2022}"),
            "-" => Some("\u{2013}"),
            ">" => Some("\u{25b6}"),
            _ => None,
        };
        let number = typed.strip_suffix(['.', ')']).and_then(|n| n.parse::<usize>().ok()).filter(|_| typed.as_bytes()[0].is_ascii_digit());
        let shape = if typed.ends_with(')') { "%1)" } else { "%1." };
        let mark = match (bullet, number) {
            (Some(b), _) => typeset::presets_of(typeset::PresetKind::Bullet).find(|q| q.levels[0].text == b),
            (_, Some(_)) => typeset::presets_of(typeset::PresetKind::Number).find(|q| q.levels[0].fmt == typeset::ListNumFmt::Decimal && q.levels[0].text == shape),
            _ => None,
        };
        let Some(mark) = mark else { return false };
        // The item before is of a list with this mark: the paragraph goes on with that list
        let joined = before.filter(|q| match q.list {
            ListKind::Bullet => bullet.is_some() && q.list_text.as_deref() == bullet,
            ListKind::Number => number.is_some() && q.list_text.as_deref().unwrap_or("%1.") == shape && q.list_fmt.is_none_or(|f| f == typeset::ListNumFmt::Decimal),
            ListKind::None => false,
        });
        if let Some(n) = number {
            let last = joined.as_ref().map(|q| {
                let mut k = 0;
                let all: Vec<_> = self.note_paragraphs(self.target).take(i).collect();
                for r in all.iter().rev() {
                    if r.list == ListKind::None || r.indent < q.indent {
                        break;
                    }
                    k += (r.list == ListKind::Number && r.indent == q.indent) as usize;
                }
                k
            });
            let fits = match (last, self.note_paragraphs(self.target).nth(i.wrapping_sub(1)).map(|q| q.list)) {
                (Some(k), _) => n > k && n <= k + 2,
                // Beside a list of another kind Euro-Office leaves the letters
                (None, Some(ListKind::Number | ListKind::Bullet)) => false,
                _ => n == 1,
            };
            if !fits {
                return false;
            }
        }
        let list_par = self.list_paragraph_id();
        self.key_checkpoint(false);
        self.ed.move_to(from, false);
        self.ed.move_to(s.start + 1, true);
        self.ed.insert("");
        self.flush_target();
        self.acted = true; // the step was taken above
        self.para(move |p| {
            if let Some(q) = &joined {
                (p.list, p.indent, p.list_id, p.list_level) = (q.list, q.indent, q.list_id, q.list_level.clone());
                (p.list_text, p.list_fmt, p.list_font) = (q.list_text.clone(), q.list_fmt, q.list_font.clone());
                (p.left_twips, p.first_line_twips, p.indent_explicit) = (q.left_twips, q.first_line_twips, q.indent_explicit);
                p.ind_chars = q.ind_chars.clone();
                p.style_id = q.style_id.clone();
                return;
            }
            crate::listgallery::clear_list_mark(p);
            crate::listgallery::set_preset_mark(p, mark);
            if p.style_id.is_none() {
                p.style_id = list_par.clone();
            }
        });
        self.acted = false;
        true
    }

    /// **項目の頭で Backspace を押したときの Word の動き**(2026-09-11)。
    ///
    /// 1. 印(・や番号)を外します。本文の位置は動きません
    /// 2. もう一度押すと字下げが外れ、本文が左の余白に戻ります
    /// 3. さらに押すと、いつもの Backspace で前の段落とつながります
    ///
    /// 2 は印の無い字下げの段落でも同じです(Word の「Backspace で左インデントを
    /// 設定する」の既定)。処理したら true を返します
    pub(crate) fn backspace_at_para_head(&mut self) -> bool {
        if self.target != Target::Body || !self.keys_go_to_body() || self.ed.has_selection() {
            return false;
        }
        let (pi, b0) = self.cursor_para();
        if self.ed.cursor() != b0 {
            return false;
        }
        let Some(p) = self.doc.paragraphs().nth(pi) else { return false };
        if crate::fmtscope::eff_list(p, &self.style_lists()) != ListKind::None {
            let from_style = p.list == ListKind::None;
            self.para(|p| {
                if from_style {
                    // The list the style brings is taken away with `w:numId` 0
                    crate::listgallery::clear_list_mark(p);
                    p.list_off = true;
                    return;
                }
                let own = p.left_twips != 0 || p.first_line_twips != 0 || p.first_line_chars.is_some();
                if own {
                    // docx の項目: 左のインデントは残し、ぶら下げだけ外す
                    p.first_line_twips = 0;
                    p.first_line_chars = None;
                } else {
                    // このアプリの項目: 本文は 2 字ぶら下がっていたので、その段数を残す
                    p.indent = (p.indent + 1).min(20);
                }
                p.list = ListKind::None;
                p.list_text = None;
                p.list_id = None;
            });
            return true;
        }
        // In a docx or odt the alignment goes first, one step at a time: right to centre, centre
        // to left (Euro-Office, 2026-12-23). What counts is the alignment on the screen, whether
        // the paragraph or its style states it
        if !self.native {
            let shown = typeset::theme::compose(&self.doc, &self.tmpl).paragraphs().nth(pi).map(|p| p.align);
            let next = match shown {
                Some(Align::Right) => Some(Align::Center),
                Some(Align::Center) => Some(Align::Left),
                _ => None,
            };
            if let Some(a) = next {
                self.para(|p| p.align = a);
                return true;
            }
        }
        let Some(p) = self.doc.paragraphs().nth(pi) else { return false };
        let indented = p.indent > 0
            || p.left_twips > 0
            || p.first_line_twips > 0
            || p.first_line_chars.is_some_and(|c| c > 0.0);
        if indented {
            self.para(|p| {
                p.indent = 0;
                p.left_twips = 0;
                p.first_line_twips = 0;
                p.first_line_chars = None;
                p.state_indent(&[0, 2]);
            });
            return true;
        }
        false
    }

    /// Before Delete, Backspace or Cut on a selection: the floating drawings anchored to a
    /// paragraph whose whole text is selected go with it (Euro-Office). Returns whether any did,
    /// and then the step of Undo is taken
    pub(crate) fn drop_drawings_of_selection(&mut self) -> bool {
        let sel = self.ed.selection();
        if self.target != Target::Body || !self.keys_go_to_body() || sel.is_empty() || self.protected() {
            return false;
        }
        let mut at = 0usize;
        let mut hit = Vec::new();
        for (i, p) in self.doc.paragraphs().enumerate() {
            let len = p.text_len();
            if len > 0 && sel.start <= at && sel.end >= at + len && !p.anchors.is_empty() {
                hit.push(i);
            }
            at += len + 1;
        }
        if hit.is_empty() {
            return false;
        }
        self.checkpoint(false);
        let paragraphs = self.doc.blocks.iter_mut().filter_map(|b| match b {
            typeset::Block::Para(p) => Some(p),
            typeset::Block::Table(_) => None,
        });
        for (i, p) in paragraphs.enumerate() {
            if hit.contains(&i) {
                p.drop_floating();
            }
        }
        true
    }

    /// Backspace at the start of the paragraph after a table and Delete at the end of the one
    /// before it: the two paragraphs are never joined over the table. An empty one is removed
    /// (Euro-Office); otherwise the text stays where it is. Returns whether the key was dealt with
    pub(crate) fn join_over_table(&mut self, forward: bool) -> bool {
        if self.target != Target::Body || !self.keys_go_to_body() || self.ed.has_selection() {
            return false;
        }
        let (pi, b0) = self.cursor_para();
        let cur = self.ed.cursor();
        let Some(p) = self.doc.paragraphs().nth(pi) else { return false };
        if (!forward && cur != b0) || (forward && cur != b0 + p.text_len()) {
            return false;
        }
        // An empty paragraph holds no text, picture, drawing or end of a section
        let empty = p.text_len() == 0
            && p.anchors.is_empty()
            && p.images.is_empty()
            && p.images_new.is_empty()
            && p.sect.is_none();
        let mut n = 0;
        let Some(bi) = self.doc.blocks.iter().position(|b| {
            matches!(b, typeset::Block::Para(_)) && {
                n += 1;
                n == pi + 1
            }
        }) else {
            return false;
        };
        let other = if forward { Some(bi + 1) } else { bi.checked_sub(1) };
        if !matches!(other.and_then(|i| self.doc.blocks.get(i)), Some(typeset::Block::Table(_))) {
            return false;
        }
        // Delete at the end of a paragraph with text before a table takes the paragraph into the
        // first cell, joined with what is there (Euro-Office)
        if forward && !empty && p.sect.is_none() && !self.track {
            self.join_into_table(bi);
            return true;
        }
        // The last paragraph of the document stays: a table is followed by a paragraph
        if empty && bi + 1 < self.doc.blocks.len() {
            self.key_checkpoint(false);
            self.flush_target();
            self.doc.remove_block(bi);
            let at = if forward { b0 } else { b0.saturating_sub(1) };
            self.retarget_fresh(Target::Body);
            self.ed.move_to(at.min(self.ed.text().len()), false);
            self.dirty = true;
            self.relayout_keep();
        }
        true
    }

    /// Moves the paragraph at block `bi` into the first cell of the table after it
    fn join_into_table(&mut self, bi: usize) {
        let before = |b: &typeset::Block| matches!(b, typeset::Block::Table(_));
        let table = self.doc.blocks[..bi].iter().filter(|b| before(b)).count();
        if crate::exttable::is_external(&self.doc, table) {
            return;
        }
        let Some(typeset::Block::Para(p)) = self.doc.blocks.get(bi).cloned() else { return };
        let Some(typeset::Block::Table(tb)) = self.doc.blocks.get(bi + 1) else { return };
        let Some(first) = tb.rows.first().and_then(|r| r.first()).and_then(|c| c.paragraphs.first()).cloned() else { return };
        self.key_checkpoint(false);
        self.flush_target();
        // The two are joined as two paragraphs of a body are, so that the comments, bookmarks
        // and pictures of both keep their places
        let at = p.text_len();
        let mut two = typeset::Document { blocks: vec![typeset::Block::Para(p), typeset::Block::Para(first)], ..Default::default() };
        two.splice_text(at, at + 1, "");
        let Some(typeset::Block::Para(joined)) = two.blocks.pop() else { return };
        if let Some(typeset::Block::Table(tb)) = self.doc.blocks.get_mut(bi + 1) {
            tb.rows[0][0].paragraphs[0] = joined;
        }
        self.doc.remove_block(bi);
        self.retarget_fresh(Target::Cell { table, row: 0, col: 0 });
        self.ed.move_to(at.min(self.ed.text().len()), false);
        self.dirty = true;
        self.relayout_keep();
    }

    pub(crate) fn size(&mut self, f: impl Fn(f32) -> f32 + Copy) {
        let base = self.doc.base_pt();
        self.fmt_apply(&|r: &mut typeset::Run| r.size_pt = Some(f(r.pt(base)).clamp(4.0, 400.0)));
    }

    /// Save as PDF. Choosing where to save runs on another thread (rfd is
    /// synchronous). It merges a CSV (forms, 2026-08-17).
    ///
    /// You write `{{member}}` and `{{群.項目}}` in the template, and when you pick a
    /// CSV the detail rows grow to match the number of rows in the CSV.
    pub(crate) fn merge_csv(&mut self, cx: &mut Context<Self>) {
        self.flush_target();
        let gs = typeset::fill::groups(&self.doc);
        if gs.is_empty() {
            self.status = ui::t!(
                "nothing_merge_into_write"
            )
            .into();
            return;
        }
        if gs.len() > 1 {
            // **どれに流すかは人が決めること。** 勝手に選ばない
            self.status = ui::tf!("there_more_than_one", gs.join(" / ")).into();
            return;
        }
        let ask = cx.background_executor().spawn(async {
            rfd::FileDialog::new().add_filter("CSV", &["csv"]).pick_file()
        });
        cx.spawn(async move |this, cx| {
            let r = ask.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(p) = r {
                    this.merge_from(&p);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// CSV を読んで差し込みます。**元に戻せます**(節目を控えてから変えます)。
    pub(crate) fn merge_from(&mut self, path: &std::path::Path) {
        let Some(group) = typeset::fill::groups(&self.doc).into_iter().next() else { return };
        let src = match std::fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) => {
                self.status = ui::tf!("cant_read", e).into();
                return;
            }
        };
        self.checkpoint(false);
        let data = typeset::fill::from_csv(&src, &group);
        let (out, rep) = typeset::fill::fill(&self.doc, &data);
        let held = self.hold_caret();
        self.doc = out;
        self.take_text_again(held);
        self.dirty = true;
        self.relayout();
        self.status = rep.summary().into();
    }

    /// **Web の形で書き出します**(2026-08-17。Web・アプリ・帳票の土台)。
    ///
    /// The text becomes HTML with only the meaning, and the look becomes CSS that comes
    /// from the format. **It does not compose**: a composed result would not change when
    /// the CSS is replaced.
    pub(crate) fn save_html(&mut self, cx: &mut Context<Self>) {
        self.flush_target();
        let (dir, name) = self.export_proposal("html", ui::t!("document_html"));
        let ask = cx.background_executor().spawn(async move {
            let mut d = rfd::FileDialog::new().add_filter("HTML", &["html"]).set_file_name(name);
            if let Some(dir) = dir {
                d = d.set_directory(dir);
            }
            d.save_file()
        });
        cx.spawn(async move |this, cx| {
            let r = ask.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(p) = r {
                    this.write_html(&p);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// HTML を1枚書きます(CSS は中に入れます)。
    pub(crate) fn write_html(&mut self, path: &std::path::Path) {
        // From the text of an .adoc, the HTML of the document the text makes
        if self.code.is_some() {
            let p = path.to_path_buf();
            if let Err(e) = self.as_parsed(|w| w.write_html(&p)) {
                self.status = ui::tf!("cant_export", e).into();
            }
            return;
        }
        // **A web format is used when there is one** (`書式/標準-web.toml`, or the one named
        // for the document, `書式/名前-web.toml`). Without it, the format worn now. A
        // compatible document (docx) has no format, so it gets the default
        let (th, used) = self.template_for("web");
        let page = typeset::html_write::page(&self.doc, &th);
        if let Err(e) = std::fs::write(path, &page.html) {
            self.status = ui::tf!("cant_export", e).into();
            return;
        }
        // The images are written next to the HTML, not embedded in it. They are
        // referenced by a path relative to the HTML, so they have to sit in the same
        // place, laid out the same way
        let dir = path.parent().unwrap_or(std::path::Path::new("."));
        let mut cannot_write = 0usize;
        for (rel, bytes) in &page.assets {
            let Some(to) = typeset::html_write::asset_place(dir, rel) else {
                // Outside the folder of the page: nothing is written there
                cannot_write += usize::from(!dir.join(rel).is_file());
                continue;
            };
            let ok = to
                .parent()
                .map(std::fs::create_dir_all)
                .unwrap_or(Ok(()))
                .and_then(|()| std::fs::write(&to, bytes.as_slice()));
            if ok.is_err() {
                cannot_write += 1;
            }
        }
        self.status = if cannot_write > 0 {
            ui::tf!("exported_image_files_not",
                    path.display(), cannot_write).into()
        } else if let Some(t) = used {
            // Always say which format was used (never silently use another look)
            ui::tf!("exported_using_web_format",
                    path.display(), t).into()
        } else if page.assets.is_empty() {
            ui::tf!("exported", path.display()).into()
        } else {
            ui::tf!("exported_along_image_files",
                    path.display(), page.assets.len()).into()
        };
    }

    pub(crate) fn save_pdf(&mut self, cx: &mut Context<Self>) {
        self.save_pdf_pages(None, cx)
    }

    /// The same with only the pages given (0 based); `None` writes all of them
    pub(crate) fn save_pdf_pages(&mut self, pages: Option<Vec<usize>>, cx: &mut Context<Self>) {
        // 見開きは画面だけの見え方。紙は1ページずつなので組み直してから写す
        if self.multipage {
            let keep = self.multipage;
            self.multipage = false;
            self.relayout_keep();
            self.multipage = keep;
        }
        let (dir, name) = self.export_proposal("pdf", ui::t!("document_pdf"));
        let ask = cx.background_executor().spawn(async move {
            let mut d = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).set_file_name(name);
            if let Some(dir) = dir {
                d = d.set_directory(dir);
            }
            d.save_file()
        });
        cx.spawn(async move |this, cx| {
            let r = ask.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(p) = r {
                    this.pdf_pages = pages;
                    this.write_pdf(&p);
                    this.pdf_pages = None;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// **The PDF is written by the engine from the pages the screen shows**,
    /// so the screen and the paper do not differ. The text of an .adoc and
    /// an .adoc on its pages are laid out as the engine lays them out, with
    /// the print format (`書式/標準-印刷.toml`) when the folder has one; a
    /// docx is written from its screen pages
    /// Whether the file was written; the status says what went wrong
    pub(crate) fn write_pdf(&mut self, p: &std::path::Path) -> bool {
        let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
        let r = if self.code.is_some() {
            self.code_pdf(p)
        } else if self.native {
            self.native_pdf(p)
        } else if let Some(r) = self.write_pdf_pages(p) {
            r.map(|_| None)
        } else {
            self.docx_pdf(p).map(|_| None)
        };
        let written = r.is_ok();
        self.status = match r {
            Ok(Some(t)) => ui::tf!("made_pdf_using_print", name, t).into(),
            Ok(None) => ui::tf!("pdf_written", name).into(),
            Err(e) => ui::tf!("cant_write_pdf", e).into(),
        };
        written
    }

    /// 用紙の設定を変える。**文書に書き戻す**(sect_raw を作り替える)ので
    /// 保存で残る。画面と紙は同じ寸法で追随する。
    /// **カーソルのある節の用紙を変える。** 後ろに節の区切りを持つ段落が
    /// あれば、その節(区切りの段落までの節)の用紙を変えます。無ければ
    /// 文書末の節で、それは文書の用紙(`self.pg` / `doc.page`)です。
    /// 節が1つの文書では、今までどおり文書全体に効きます(2026-09-02)
    /// The columns of `pg` as the text of the section says them (the space the file gave
    /// stays in the setup when a button changes the number of columns)
    pub(crate) fn columns_from_raw(pg: &mut typeset::PageSetup, raw: Option<&str>) {
        if let Some(r) = raw {
            if r.contains("<w:cols") {
                (pg.columns, pg.col_spec) = typeset::PageSetup::columns_of(r);
            }
            pg.line_num = typeset::LineNum::of(r);
        }
    }

    pub(crate) fn set_page(&mut self, f: impl Fn(&mut typeset::PageSetup)) {
        self.checkpoint(false); // 用紙の設定
        let (pi, _) = self.cursor_para();
        if let Some(k) = self.section_end_block(pi) {
            let mut pg = typeset::PageSetup::default();
            if let typeset::Block::Para(p) = &mut self.doc.blocks[k] {
                if let Some(sb) = p.sect.as_mut() {
                    pg = sb.page;
                    Self::columns_from_raw(&mut pg, Some(&sb.raw));
                    f(&mut pg);
                    sb.page = pg;
                    sb.raw = Self::sect_raw_with(Some(&sb.raw), &pg);
                }
            }
            self.dirty = true;
            self.relayout_keep();
            self.status = ui::tf!("paper_mm_margins_mm", pg.w_mm, pg.h_mm, pg.left_mm, if pg.cols() > 1 { format!(" / {}段組み", pg.cols()) } else { String::new() })
            .into();
            return;
        }
        Self::columns_from_raw(&mut self.pg, self.doc.sect_raw.as_deref());
        f(&mut self.pg);
        self.doc.page = Some(self.pg);
        self.doc.sect_raw = Some(Self::sect_raw_with(self.doc.sect_raw.as_deref(), &self.pg));
        self.dirty = true;
        self.relayout_keep();
        self.status = ui::tf!("paper_mm_margins_mm", self.pg.w_mm, self.pg.h_mm, self.pg.left_mm, if self.pg.cols() > 1 { format!(" / {}段組み", self.pg.cols()) } else { String::new() })
        .into();
    }

    /// 段落の通し番号 `pi` が入っている節の、**節末の段落**の blocks の位置。
    /// 後ろに節の区切りが無ければ None(= 文書末の節)
    pub(crate) fn section_end_block(&self, pi: usize) -> Option<usize> {
        let mut seen = 0usize;
        let mut start = None;
        for (i, b) in self.doc.blocks.iter().enumerate() {
            if let typeset::Block::Para(_) = b {
                if seen == pi {
                    start = Some(i);
                    break;
                }
                seen += 1;
            }
        }
        let start = start?;
        self.doc.blocks[start..]
            .iter()
            .position(|b| matches!(b, typeset::Block::Para(p) if p.sect.is_some()))
            .map(|k| start + k)
    }

    /// 段落の通し番号 `pi` が入っている節の用紙
    pub(crate) fn section_page_of(&self, pi: usize) -> typeset::PageSetup {
        match self.section_end_block(pi) {
            Some(k) => match &self.doc.blocks[k] {
                typeset::Block::Para(p) => p.sect.as_ref().map(|s| s.page).unwrap_or(self.pg),
                _ => self.pg,
            },
            None => self.pg,
        }
    }

    /// The text of the section's `w:sectPr` with the page setup written into it: only what
    /// changed is written (see `sectraw.rs`)
    pub(crate) fn sect_raw_with(raw: Option<&str>, pg: &typeset::PageSetup) -> String {
        crate::sectraw::with_page(raw, pg)
    }

    /// **レイアウトの一覧で選んだ値を、カーソルのある節に効かせる。**
    /// 余白は四辺とも同じ値、向きは縦横の入れ替え、用紙は向きを保って大きさだけ、
    /// 段組みは段の数。ハイフネーションは文書の値(節では持たない)
    pub(crate) fn choose_layout(&mut self, kind: &str, key: &str) {
        match kind {
            "pagemargins" => {
                if key == "advanced" {
                    self.dlg_open_margins();
                    return;
                }
                let found = if key == "last" {
                    self.last_margins.map(|m| ("last", "", m))
                } else {
                    crate::printpage::margin_presets().into_iter().find(|(k, _, _)| *k == key)
                };
                let Some((_, _, [top, left, bottom, right])) = found else { return };
                self.set_page(move |pg| {
                    pg.top_mm = top;
                    pg.left_mm = left;
                    pg.bottom_mm = bottom;
                    pg.right_mm = right;
                });
            }
            "pageorient" => {
                let landscape = key == "landscape";
                self.set_page(move |pg| {
                    let (w, h) = (pg.w_mm.min(pg.h_mm), pg.w_mm.max(pg.h_mm));
                    let was_landscape = pg.w_mm > pg.h_mm;
                    (pg.w_mm, pg.h_mm) = if landscape { (h, w) } else { (w, h) };
                    // The margins turn with the page as in Euro-Office (SectPr.SetOrientation):
                    // to landscape left, top, right, bottom become bottom, left, top, right;
                    // back to portrait they become top, right, bottom, left
                    if landscape && !was_landscape {
                        (pg.left_mm, pg.top_mm, pg.right_mm, pg.bottom_mm) = (pg.bottom_mm, pg.left_mm, pg.top_mm, pg.right_mm);
                    } else if !landscape && was_landscape {
                        (pg.left_mm, pg.top_mm, pg.right_mm, pg.bottom_mm) = (pg.top_mm, pg.right_mm, pg.bottom_mm, pg.left_mm);
                    }
                });
            }
            "pagesize" => {
                if key == "advanced" {
                    self.dlg_open_pagesize();
                    return;
                }
                let Some((_, w, h)) = ui::papers::size_of(key) else { return };
                self.set_page(move |pg| {
                    let landscape = pg.w_mm > pg.h_mm;
                    (pg.w_mm, pg.h_mm) = if landscape { (h, w) } else { (w, h) };
                });
            }
            "columns" => {
                self.columns_choose(key);
            }
            "hyphenation" => {
                self.checkpoint(false); // ハイフネーション
                self.doc.hyphenate = key == "auto";
                self.dirty = true;
                self.relayout_keep();
                self.status = if self.doc.hyphenate {
                    ui::t!("hyphenation_english_words_break").into()
                } else {
                    ui::t!("hyphenation_off").into()
                };
            }
            _ => {}
        }
    }

    /// **区切りを入れる。** `page` はこの段落の前の改ページ(押すたびに入切)。
    /// `section` と `section-cont` は、この段落から新しい節を始める —
    /// 節の印(sect)は1つ前の段落に付く(docx の作法。「この段落で節が
    /// 終わる」)。前の段落が無いか表なら、空の段落を1つ前に足して付ける。
    /// 新しい節は同じ用紙で始まり、変えるならその節でレイアウトのボタンを押す
    pub(crate) fn insert_break(&mut self, key: &str) {
        if key == "page" {
            self.checkpoint(false); // page break
            self.page_break_at_caret();
            self.status = ui::t!("new_page_starts_here").into();
            return;
        }
        if key == "column" {
            if self.adoc_cannot_hold() {
                return;
            }
            self.checkpoint(false); // column break
            self.column_break_at_caret();
            self.status = ui::t!("break_column").into();
            return;
        }
        // The kinds of Euro-Office's list: next page, continuous, even page, odd page
        let continuous = key == "section-cont";
        let start = match key {
            "section-cont" => Some("continuous"),
            "section-even" => Some("evenPage"),
            "section-odd" => Some("oddPage"),
            _ => None,
        };
        self.checkpoint(false); // section break
        // The section that is split, before the paragraph is
        let (pi0, _) = self.cursor_para();
        let in_body = self.target == Target::Body;
        let page = if in_body { self.section_page_of(pi0) } else { self.pg };
        let end = if in_body { self.section_end_block(pi0) } else { None };
        let orig_raw = match end {
            Some(k) => match &self.doc.blocks[k] {
                typeset::Block::Para(p) => p.sect.as_ref().map(|s| s.raw.clone()),
                _ => None,
            },
            None => self.doc.sect_raw.clone(),
        };
        // The paragraph that ends the first part carries the section
        // At the start of a paragraph that follows a plain paragraph, that one carries the
        // section: no empty paragraph is put in
        let at_start_after_plain = in_body && {
            let (pi, b0) = self.cursor_para();
            self.ed.selection().start == b0
                && pi > 0
                && self.para_block_index(pi).and_then(|i| i.checked_sub(1)).is_some_and(|i| matches!(&self.doc.blocks[i], typeset::Block::Para(p) if p.sect.is_none()))
        };
        let first_block = match if at_start_after_plain { None } else { self.split_para_at_caret() } {
            None if at_start_after_plain => {
                let (pi, _) = self.cursor_para();
                self.para_block_index(pi).and_then(|i| i.checked_sub(1))
            }
            Some(second) => self.para_block_index(second - 1),
            None => {
                // In a cell: an empty paragraph after the table
                self.flush_target();
                let t = match self.target { Target::Cell { table, .. } => table, _ => 0 };
                let at = self.doc.blocks.iter().enumerate().filter(|(_, b)| matches!(b, typeset::Block::Table(_))).nth(t).map(|(i, _)| i + 1);
                self.insert_block_at_caret(typeset::Block::Para(Default::default()));
                at
            }
        };
        let raw = crate::sectraw::with_page(orig_raw.as_deref(), &page);
        let hf = self.doc.hf_key_for_break(first_block.unwrap_or(0));
        let brk = typeset::SectionBreak { raw, page, continuous, hf };
        if let Some(typeset::Block::Para(p)) = first_block.and_then(|i| self.doc.blocks.get_mut(i)) {
            p.sect = Some(brk);
        }
        // How the part after the break starts is written in the section it ends
        let set_type = |raw: &str| crate::sectraw::with_start_type(raw, start);
        match end {
            Some(k) => {
                // blocks moved by the split: look the section end up again
                let from = first_block.map_or(k, |f| f + 1);
                let k = self.doc.blocks.iter().enumerate().skip(from).find(|(_, b)| matches!(b, typeset::Block::Para(p) if p.sect.as_ref().is_some_and(|s| s.raw == orig_raw.clone().unwrap_or_default()))).map(|(i, _)| i);
                if let Some(typeset::Block::Para(p)) = k.and_then(|i| self.doc.blocks.get_mut(i)) {
                    if let Some(sb) = p.sect.as_mut() {
                        sb.raw = set_type(&sb.raw);
                    }
                }
            }
            None => {
                if let Some(r) = self.doc.sect_raw.as_deref() {
                    self.doc.sect_raw = Some(set_type(r));
                }
            }
        }
        self.dirty = true;
        self.relayout_keep();
        self.status = if continuous {
            ui::t!("section_continues_here").into()
        } else {
            ui::t!("section_starts_here").into()
        };
    }

    pub(crate) fn set_align(&mut self, a: Align) {
        if self.shape_text.is_some() {
            self.shape_set_align(a);
            return;
        }
        if self.hf_edit.is_some() {
            self.para(|p| p.align = a);
            return;
        }
        self.checkpoint(false); // 揃え
        if self.para_extent(&|p| p.align = a) {
            return;
        }
        match self.target {
            Target::Body => {
                let sel = self.ed.selection();
                self.doc.set_body_text_at(self.ed.text(), self.ed.last_splice());
                self.doc.apply_align(sel, a);
            }
            Target::Cell { .. } => self.each_cell_para(|p| p.align = a),
        }
        self.dirty = true;
        self.relayout_keep();
    }

    /// カーソルの段落(通し番号)と、その頭のバイト位置。
    pub(crate) fn cursor_para(&self) -> (usize, usize) {
        let cur = self.ed.cursor();
        let (mut pi, mut b0) = (0usize, 0usize);
        let mut at = 0usize;
        for (i, p) in self.doc.paragraphs().enumerate() {
            let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
            if at <= cur {
                pi = i;
                b0 = at;
            }
            at += len + 1;
        }
        (pi, b0)
    }

    /// The value of a cross reference: for text, the text the bookmark covers; for
    /// a page, the number the paper prints on it, in the format of its section
    /// (`w:pgNumType`, ECMA-376 17.6.12), which restarts where a section says so.
    ///
    /// A bookmark that stands between two paragraphs (the `_Toc` anchor of a
    /// heading is written so) is looked up like any other.
    pub(crate) fn ref_value(&self, name: &str, page: bool) -> Option<String> {
        self.ref_value_with(name, page, &mut None)
    }

    /// [`Self::ref_value`], with the page numbers of the bookmarks laid out once
    /// and kept in `labels` for the calls that follow (laying the document out is
    /// the costly part)
    pub(crate) fn ref_value_with(
        &self,
        name: &str,
        page: bool,
        labels: &mut Option<std::collections::BTreeMap<String, String>>,
    ) -> Option<String> {
        if !page {
            return self.doc.bookmark_text(name).map(|s| s.trim().to_string());
        }
        self.doc.bookmark_range(name)?;
        labels.get_or_insert_with(|| self.print_page_labels()).get(name).cloned()
    }

    /// **The number printed on the page of each bookmark**, laid out as the
    /// paper does: with the sections (a section may restart the numbering or
    /// change its format, `w:pgNumType`, ECMA-376 17.6.12), which the screen
    /// leaves out
    pub(crate) fn print_page_labels(&self) -> std::collections::BTreeMap<String, String> {
        let default_theme;
        let theme: &typeset::theme::Theme = if self.native {
            &self.tmpl
        } else {
            default_theme = typeset::theme::default_theme();
            &default_theme
        };
        paper::page_labels(&self.doc, Some(theme)).unwrap_or_default()
    }

    /// 相互参照を挿す。値を普通の字として打ってから、その範囲を参照にする。
    pub(crate) fn insert_ref(&mut self, name: &str, page: bool) {
        self.checkpoint(false); // 相互参照
        self.switch_target(Target::Body);
        let Some(val) = self.ref_value(name, page) else {
            self.status = ui::tf!("bookmark_not_found", name).into();
            return;
        };
        let start = self.ed.selection().start;
        handler::replace(self, None, &val);
        self.doc.apply_field(
            start..start + val.len(),
            Some(typeset::RefField { name: name.to_string(), page }),
        );
        self.relayout_keep();
        self.status = ui::tf!("reference_inserted_editing_inside", name, if page { ui::t!("page_number") } else { ui::t!("bookmark_text") })
        .into();
    }

    /// **Update the fields** (Euro-Office: F9, and "Update field" in the
    /// context menu). A field keeps the result it has until this is asked for;
    /// opening, saving and printing do not work it out again.
    ///
    /// The fields of the selection are updated, or the field at the caret when
    /// nothing is selected. The lines of a table of contents are one field: the
    /// caret in one of them updates all of them. Undo brings the old results
    /// back.
    pub(crate) fn update_fields_here(&mut self) {
        if self.in_panel() || !matches!(self.target, Target::Body) {
            self.status = ui::t!("no_field_here").into();
            return;
        }
        self.flush_target();
        let range = self.field_range_here();
        if !self.doc.field_in(range.clone()) {
            self.status = ui::t!("no_field_here").into();
            return;
        }
        self.update_fields_in(Some(range));
    }

    /// Whether the caret (or the selection) is in a field: the context menu
    /// shows "Update field" then
    pub(crate) fn updatable_field_here(&self) -> bool {
        if self.in_panel() || !matches!(self.target, Target::Body) {
            return false;
        }
        self.doc.field_in(self.field_range_here())
    }

    /// The bytes of the body that "update field" works on: the selection, made
    /// to take the whole table of contents when it touches a line of one
    fn field_range_here(&self) -> std::ops::Range<usize> {
        let sel = self.ed.selection();
        let (mut a, mut b) = (sel.start, sel.end);
        let mut at = 0usize;
        // (first byte, last byte, is a line of a table of contents)
        let mut spans: Vec<(usize, usize, bool)> = Vec::new();
        for p in self.doc.paragraphs() {
            let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
            spans.push((at, at + len, p.toc || matches!(p.style, typeset::ParaStyle::Toc(_))));
            at += len + 1;
        }
        let touches = |s: &(usize, usize, bool), a: usize, b: usize| !(s.1 < a || b < s.0);
        if let Some(k) = spans.iter().position(|s| s.2 && touches(s, a, b)) {
            let (mut first, mut last) = (k, k);
            while first > 0 && spans[first - 1].2 {
                first -= 1;
            }
            while last + 1 < spans.len() && spans[last + 1].2 {
                last += 1;
            }
            a = a.min(spans[first].0);
            b = b.max(spans[last].1);
        }
        a..b
    }

    /// Update every field of the document (the button of the cross-reference
    /// panel). Undo brings the old results back.
    pub(crate) fn refresh_refs(&mut self) {
        self.acted = false;
        self.switch_target(Target::Body);
        self.flush_target();
        self.update_fields_in(None);
    }

    /// Work the fields out again in `range` (bytes of the body; `None` is the
    /// whole document): the page of a cross reference and the text of a
    /// bookmark (`PAGEREF`, `REF`), and the date, the time, the sequence
    /// numbers and the document properties. A cross reference to a bookmark
    /// that is not there is left as it is.
    fn update_fields_in(&mut self, range: Option<std::ops::Range<usize>>) {
        let before = Snapshot::of(self);
        // The page of a bookmark is worked out by laying the document out, so
        // that is done only when there is a cross reference to work out
        let has_ref = self.doc.paragraphs().flat_map(|p| p.runs.iter()).any(|r| r.fmt.field.is_some());
        let mut labels = None;
        let vals: std::collections::BTreeMap<(String, bool), String> = if has_ref {
            self.doc
                .paragraphs()
                .flat_map(|p| p.runs.iter())
                .filter_map(|r| r.fmt.field.clone())
                .filter_map(|f| {
                    let v = self.ref_value_with(&f.name, f.page, &mut labels)?;
                    Some(((f.name, f.page), v))
                })
                .collect()
        } else {
            Default::default()
        };
        let mut n = self
            .doc
            .refresh_fields_in(range.clone(), |name, page| vals.get(&(name.to_string(), page)).cloned());
        // The paragraphs the byte range touches, for the fields that are worked
        // out from their instruction
        let paras = range.map(|r| {
            let mut at = 0usize;
            let mut first = None;
            let mut last = 0usize;
            for (i, p) in self.doc.paragraphs().enumerate() {
                let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
                if !(at + len < r.start || r.end < at) {
                    first.get_or_insert(i);
                    last = i;
                }
                at += len + 1;
            }
            first.map_or(0..0, |f| f..last + 1)
        });
        n += self.doc.update_fields_in(&typeset::FieldTime::now(), paras);
        if n == 0 {
            self.status = ui::t!("fields_up_to_date").into();
            return;
        }
        self.checkpoint_after(before);
        let cur = self.ed.cursor();
        self.ed = Editor::new(&self.doc.body_text());
        let len = self.ed.text().len();
        self.ed.move_to(cur.min(len), false);
        self.dirty = true;
        self.relayout_keep();
        self.status = ui::tf!("fields_updated", n).into();
    }

    /// Add a bookmark: over the selection, or over the paragraph of the cursor
    /// when nothing is selected.
    pub(crate) fn bm_add(&mut self) {
        let name = self.bm_ed.text().trim().to_string();
        if name.is_empty() {
            self.status = ui::t!("type_bookmark_name_before").into();
            return;
        }
        if self.doc.has_bookmark(&name) {
            self.status = ui::tf!("bookmark_already_exists", name).into();
            return;
        }
        self.checkpoint_always(); // bookmark (its panel is open: `checkpoint` would do nothing)
        self.switch_target(Target::Body);
        // A selection is the bookmark's range; with none, the paragraph of the cursor
        let sel = self.ed.selection();
        if sel.start < sel.end && self.doc.add_bookmark_range(&name, sel.start, sel.end) {
            self.bm_ed = Editor::new("");
            self.dirty = true;
            self.status = ui::tf!("bookmark_added_goes_into", name).into();
            return;
        }
        let (pi, _) = self.cursor_para();
        let mut i = 0usize;
        for b in &mut self.doc.blocks {
            if let typeset::Block::Para(p) = b {
                if i == pi {
                    p.add_bookmark(&name);
                    break;
                }
                i += 1;
            }
        }
        self.bm_ed = Editor::new("");
        self.dirty = true;
        self.status = ui::tf!("bookmark_added_goes_into", name).into();
    }

    /// Paragraph style from the Styles gallery: 0 = Normal, 1 to 5 = Heading.
    ///
    /// **A native document (.adoc, .md)** keeps the role only: the size and weight of a heading
    /// belong to the format, and putting them in the text would make the saved adoc look like
    /// `===== *heading*` (2026-08-18).
    ///
    /// **A docx** gets the style (`w:pStyle`) and nothing else, as in Euro-Office (sdkjs
    /// `Paragraph.Style_Add`): the paragraph's own format is dropped (alignment, indents,
    /// spacing, borders, shading, list), the characters keep theirs, and the page shows the
    /// document's definition of the style. A style the document does not have is added to its
    /// styles. The style the paragraph already has: the characters' own looks are taken off
    /// (`ClearParagraphFormatting`).
    pub(crate) fn set_para_style(&mut self, n: u8) {
        self.checkpoint(false); // 段落の様式
        let role = if n == 0 { typeset::ParaStyle::Body } else { typeset::ParaStyle::Heading(n) };
        self.put_para_role(role);
        self.status = match n {
            0 => ui::t!("set_normal_paragraph").into(),
            n => ui::tf!("set_heading_feeds_references", n).into(),
        };
    }

    /// Whether paragraph styles of this document are written as styles (a docx), not as the role
    /// alone (a native document, an odt)
    pub(crate) fn styles_by_id(&self) -> bool {
        !self.native && !self.doc.odf_source && !self.is_marked_doc()
    }

    /// Gives the paragraphs of the selection the role (Normal, a heading, Title, Quote), see
    /// [`Self::set_para_style`]
    pub(crate) fn put_para_role(&mut self, role: typeset::ParaStyle) {
        if !self.styles_by_id() {
            // (An odt's paragraph names its style, which would stay the old one)
            let (odf, id) = (self.doc.odf_source, self.doc.role_style(role));
            self.para(move |p| {
                p.style = role;
                if odf {
                    p.style_id = id.clone();
                }
            });
            return;
        }
        let id = self.role_style_id(role);
        // The paragraph already has the style: the button clears the characters' own looks
        let same = {
            let ps = self.scope_paras();
            !ps.is_empty() && ps.iter().all(|p| p.style == role && p.style_id == id)
        };
        if same {
            self.fmt_apply_para(&|r: &mut typeset::Run| {
                let highlight = r.fmt.highlight.take();
                let (field, ruby, rpr) = (r.fmt.field.take(), r.fmt.ruby.take(), r.fmt.rpr_change.take());
                let lang = r.fmt.lang.take();
                r.size_pt = None;
                r.font = None;
                r.fmt = Default::default();
                r.fmt.highlight = highlight;
                (r.fmt.field, r.fmt.ruby, r.fmt.rpr_change, r.fmt.lang) = (field, ruby, rpr, lang);
            });
            return;
        }
        self.para(move |p| {
            p.style = role;
            p.style_id = id.clone();
            p.reset_direct_format();
        });
    }

    /// The `w:styleId` a docx paragraph of this role takes: the document's own style for it, or
    /// one added from the template. `None` for Normal (the default style is not written) and for a
    /// document without any style definitions (its styles come from the template when it is saved)
    pub(crate) fn role_style_id(&mut self, role: typeset::ParaStyle) -> Option<String> {
        let (id, name, theme_name) = match role {
            typeset::ParaStyle::Heading(n) => (format!("Heading{n}"), format!("heading {n}"), format!("見出し{n}")),
            typeset::ParaStyle::Title => ("Title".to_string(), "Title".to_string(), "表題".to_string()),
            typeset::ParaStyle::Quote => ("Quote".to_string(), "Quote".to_string(), "引用".to_string()),
            _ => return None,
        };
        if self.doc.styles.is_empty() {
            return None;
        }
        let squash = |s: &str| s.to_lowercase().replace(' ', "");
        let found = self
            .doc
            .styles
            .iter()
            .chain(self.doc.styles_new.iter())
            .find(|s| s.kind == "paragraph" && (s.id == id || squash(&s.name) == squash(&name) || s.name == theme_name));
        if let Some(s) = found {
            return Some(s.id.clone());
        }
        let normal = self.doc.styles.iter().find(|s| s.default && s.kind == "paragraph").map(|s| s.id.clone());
        let base = self.doc.size_pt.or(self.tmpl.size_pt).unwrap_or(typeset::DEFAULT_PT);
        let def = typeset::theme::default_theme().style(&theme_name).cloned();
        let mut look = typeset::StyleLook::default();
        let mut para = typeset::StyleParaLook::default();
        if let Some(d) = &def {
            look.size_pt = d.size_pt;
            look.bold = d.bold.then_some(true);
            look.italic = d.italic.then_some(true);
            look.color = d.color.clone();
            look.font = d.font.clone();
            para.align = d.align;
        }
        if let typeset::ParaStyle::Heading(n) = role {
            // The space around a heading when the template says none, as the styles of a new docx
            para.space_before_pt = Some(base * if n == 1 { 0.9 } else { 0.7 });
            para.space_after_pt = Some(base * 0.25);
        }
        self.doc.styles_new.push(typeset::StyleInfo {
            id: id.clone(),
            name,
            kind: "paragraph".into(),
            look,
            para,
            based_on: normal,
            next: None,
            quick_style: true,
            priority: Some(9),
            outline: if let typeset::ParaStyle::Heading(n) = role { Some(n) } else { None },
            ..Default::default()
        });
        Some(id)
    }

    /// **Byte of the body → sheet number**, counted the way the paper breaks the
    /// pages.
    ///
    /// The screen and the paper are not always the same (a print format makes
    /// them differ). The page numbers of the contents, the table of figures and
    /// cross-references are counted on paper, so that "page 3" is always on the
    /// third sheet (2026-08-18). The number printed on the sheet is
    /// [`Self::page_label_of_byte`].
    #[cfg(test)]
    pub(crate) fn page_of_byte(&self) -> impl Fn(usize) -> usize + use<> {
        let (sheet, pg) = match self.print_layout() {
            Some((s, pg, _)) => (s, pg),
            None => (self.page.clone(), self.pg),
        };
        let (pages, _) = paper::paginate(&sheet, paper::Paper::from_page(&pg));
        move |byte: usize| {
            let mut hit = 1usize;
            for (l, p) in sheet.lines.iter().zip(&pages) {
                if l.from_body && l.byte0 <= byte {
                    hit = *p;
                }
            }
            hit
        }
    }

    /// **The page number printed on the page that holds a byte of the body**:
    /// the number of the page as its section numbers it, in the format of the
    /// section (`w:pgNumType`, ECMA-376 17.6.12). [`Self::page_of_byte`] counts
    /// the sheets of paper
    pub(crate) fn page_label_of_byte(&self) -> impl Fn(usize) -> String + use<> {
        let (sheet, pg) = match self.print_layout() {
            Some((s, pg, _)) => (s, pg),
            None => (self.page.clone(), self.pg),
        };
        let pn = paper::paginate_full(&sheet, paper::Paper::from_page(&pg));
        let nums = paper::page_numbers(&self.doc, &sheet.num_sects, &pn.starts, pn.offsets.len().max(1), pg.page_fmt);
        move |byte: usize| {
            let mut hit = 1usize;
            for (l, p) in sheet.lines.iter().zip(&pn.pages) {
                if l.from_body && l.byte0 <= byte {
                    hit = *p;
                }
            }
            match nums.get(hit.saturating_sub(1)) {
                Some((n, f)) => f.label(*n),
                None => hit.to_string(),
            }
        }
    }

    /// 目次を作る・挿し直す。見出し(ホーム > 段落のスタイル)が材料。
    /// ページ番号は紙(PDF)と同じ折り方(paper::paginate)から出すので、
    /// 印刷した紙とずれない。目次の行は ParaStyle::Toc の印を持ち、
    /// 「目次の更新」はその連続を丸ごと置き換える。
    ///
    /// Euro-Office's two styles: the entries with a dot leader and the page number, and the
    /// entries as links to the headings with no page number. An update keeps the style the
    /// table has.
    pub(crate) fn make_toc(&mut self) {
        // The style the table has: entries with a tab and a page number, or entries as links only
        // (a table made by another program counts too: its lines are the result of the field)
        let links = self
            .doc
            .paragraphs()
            .find(|p| matches!(p.style, typeset::ParaStyle::Toc(_)) || (p.toc && p.style != typeset::ParaStyle::Tof))
            .is_some_and(|p| !p.runs.iter().any(|r| r.text.contains('\t')));
        self.make_toc_style(links);
    }

    /// The paragraphs of a table of contents or of figures as the field `instr` writes them:
    /// the entries `(level, text, byte in the body)` as links to a bookmark of their own, with the
    /// page number after a tab unless `links`, and the marks of the field around them (begin and
    /// separate in the first entry, end in the last)
    fn toc_paragraphs(
        &mut self,
        heads: &[(u8, String, usize)],
        links: bool,
        figures: bool,
        instr: &str,
    ) -> Vec<typeset::Paragraph> {
        let page_of = self.page_label_of_byte();
        // Each entry is the title, a tab and the page number. The indent of the level and a
        // right tab stop with a dot leader at the text width do the layout, as in Word's TOC 1
        // to TOC 9 (ECMA-376 17.3.1.37 `w:tab`, 17.3.1.38 `w:tabs`: the position counts from the
        // text margin, not from the indent), so every number ends at the same x.
        let stop_tw = (self.pg.measure_mm() * 72.0 * 20.0 / 25.4).round() as i32;
        // The entries jump to a bookmark of the heading (`w:hyperlink w:anchor`, 17.16.22): the
        // `_Toc` bookmark it has, else a new one
        let anchors = self.toc_anchors(heads);
        let style = |n: u8| if figures { typeset::ParaStyle::Tof } else { typeset::ParaStyle::Toc(n) };
        let mut paras: Vec<typeset::Paragraph> = heads
            .iter()
            .enumerate()
            .map(|(i, (n, t, b))| {
                let link = Some(Box::new(typeset::LinkAttrs { anchor: anchors.get(i).cloned(), ..Default::default() }));
                let mut p = if links {
                    let fmt = typeset::CharFormat {
                        color: Some("0000FF".into()),
                        underline: true,
                        link_attrs: link,
                        ..Default::default()
                    };
                    typeset::Paragraph {
                        style: style(*n),
                        line_spacing: 1.0,
                        runs: vec![typeset::Run { text: t.clone(), size_pt: None, font: None, fmt }],
                        ..Default::default()
                    }
                } else {
                    let mut p = leader_para(style(*n), format!("{t}\t{}", page_of(*b)), stop_tw);
                    // The title is the link, the tab and the number after it are not
                    let title = typeset::Run {
                        text: t.clone(),
                        size_pt: None,
                        font: None,
                        fmt: typeset::CharFormat { link_attrs: link, ..Default::default() },
                    };
                    let rest = typeset::Run {
                        text: format!("\t{}", page_of(*b)),
                        size_pt: None,
                        font: None,
                        fmt: Default::default(),
                    };
                    p.runs = vec![title, rest];
                    p
                };
                // Word's TOC 2 and below step in by 240 twips a level
                if !figures {
                    p.left_twips = 240 * (*n as i32 - 1);
                    p.state_indent(&[0]);
                }
                p.toc = true;
                p
            })
            .collect();
        if let Some(last) = paras.len().checked_sub(1) {
            let mut begin = typeset::FieldMark::new(typeset::FieldPart::Begin, "toc:1", 0);
            begin.instr = instr.to_string();
            paras[0].fields.push(begin);
            paras[0].fields.push(typeset::FieldMark::new(typeset::FieldPart::Separate, "toc:1", 0));
            let end = paras[last].text_len();
            paras[last].fields.push(typeset::FieldMark::new(typeset::FieldPart::End, "toc:1", end));
        }
        paras
    }

    /// The table of contents of the style `links` (false: with page numbers, true: as links)
    pub(crate) fn make_toc_style(&mut self, links: bool) {
        self.checkpoint(false); // 目次
        self.switch_target(Target::Body);
        self.flush_target();
        let heads = self.toc_heads();
        if heads.is_empty() {
            self.status =
                ui::t!("no_headings_set_one").into();
            return;
        }
        let deepest = heads.iter().map(|h| h.0).max().unwrap_or(3).clamp(1, 9);
        let instr = format!(" TOC \\o \"1-{}\" \\h \\z \\u ", deepest.max(3));
        let is_toc = |p: &typeset::Paragraph| matches!(p.style, typeset::ParaStyle::Toc(_)) || (p.toc && p.style != typeset::ParaStyle::Tof);
        let paras = self.toc_paragraphs(&heads, links, false, &instr);
        let count = paras.len();
        let replaced = self.splice_marked(is_toc, paras);
        // The table itself moves the headings down: the page numbers are worked out again once
        // it stands where it is
        if !links {
            let heads = self.toc_heads();
            let paras = self.toc_paragraphs(&heads, links, false, &instr);
            self.splice_marked(is_toc, paras);
        }
        self.status = if replaced {
            ui::tf!("table_contents_updated_entries", count).into()
        } else {
            ui::tf!("table_contents_inserted_entries", count)
                .into()
        };
    }

    /// The headings of the body as `(level, text, byte in the body)`
    fn toc_heads(&self) -> Vec<(u8, String, usize)> {
        let mut heads: Vec<(u8, String, usize)> = Vec::new();
        let mut at = 0usize;
        for p in self.doc.paragraphs() {
            let text: String = p.runs.iter().map(|r| r.text.as_str()).collect();
            if let typeset::ParaStyle::Heading(n) = p.style {
                heads.push((n, text.clone(), at));
            }
            at += text.len() + 1;
        }
        heads
    }

    /// The names of the bookmarks the headings are reached by, one for each of `heads` (level,
    /// text, byte position in the body): the `_Toc` bookmark a heading has already, else a new
    /// one over its text
    fn toc_anchors(&mut self, heads: &[(u8, String, usize)]) -> Vec<String> {
        let existing: std::collections::HashMap<usize, String> = {
            let mut at = 0usize;
            let mut m = std::collections::HashMap::new();
            for p in self.doc.paragraphs() {
                let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
                if let Some(b) = p.bookmarks.iter().find(|b| b.start && b.is_bookmark() && b.name.starts_with("_Toc")) {
                    m.insert(at, b.name.clone());
                }
                at += len + 1;
            }
            m
        };
        let mut next = 100_000_000u32;
        heads
            .iter()
            .map(|(_, t, at)| {
                if let Some(n) = existing.get(at) {
                    return n.clone();
                }
                let name = loop {
                    next += 1;
                    let n = format!("_Toc{next}");
                    if !self.doc.has_bookmark(&n) {
                        break n;
                    }
                };
                self.doc.add_bookmark_range(&name, *at, *at + t.len());
                name
            })
            .collect()
    }

    /// Take the table of contents out: the paragraphs of its entries, and with them the
    /// field's result. Only those paragraphs go; the rest of the document stays as it is.
    /// Returns how many paragraphs were removed
    pub(crate) fn remove_toc(&mut self) -> usize {
        self.checkpoint(false);
        self.switch_target(Target::Body);
        self.flush_target();
        let is_toc = |p: &typeset::Paragraph| p.toc || matches!(p.style, typeset::ParaStyle::Toc(_));
        let mut metas: Vec<(usize, usize, bool)> = Vec::new();
        let mut at = 0usize;
        for p in self.doc.paragraphs() {
            let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
            metas.push((at, len, is_toc(p)));
            at += len + 1;
        }
        // The table the cursor is in, else the first one
        let cur = self.ed.cursor();
        let in_run = |k: usize| -> (usize, usize) {
            let (mut s, mut e) = (k, k);
            while s > 0 && metas[s - 1].2 {
                s -= 1;
            }
            while e + 1 < metas.len() && metas[e + 1].2 {
                e += 1;
            }
            (s, e)
        };
        let here = metas.iter().position(|(b, l, t)| *t && *b <= cur && cur <= b + l);
        let Some(first) = here.or_else(|| metas.iter().position(|m| m.2)) else {
            return 0;
        };
        let (st, en) = in_run(first);
        let para_block_idx: Vec<usize> = self
            .doc
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| matches!(b, typeset::Block::Para(_)))
            .map(|(i, _)| i)
            .collect();
        let (b0, _, _) = metas[st];
        let (b1, l1, _) = metas[en];
        let n = en - st + 1;
        if n == metas.len() {
            // Nothing but the table: one empty paragraph is left
            self.ed.move_to(b0, false);
            self.ed.move_to(b1 + l1, true);
            self.ed.insert("");
            self.doc.splice_blocks(para_block_idx[st]..para_block_idx[en] + 1, vec![typeset::Block::Para(Default::default())]);
        } else {
            // The line break that follows the entries goes with them (or the one before, when
            // they are the last paragraphs)
            let (from, to) = if en + 1 < metas.len() { (b0, b1 + l1 + 1) } else { (b0 - 1, b1 + l1) };
            self.ed.move_to(from, false);
            self.ed.move_to(to, true);
            self.ed.insert("");
            self.doc.splice_blocks(para_block_idx[st]..para_block_idx[en] + 1, Vec::new());
        }
        self.dirty = true;
        self.relayout();
        self.follow_caret();
        n
    }

    /// 印の付いた段落の連続を、新しい段落の列で置き換える(無ければ
    /// カーソルの段落の前に挿す)。**編集(undo の1手)と blocks を
    /// 同じ形に揃える** — 揃えないと set_body_text の性質の持ち越し
    /// (段落番号ベース)がずれる。返り値: 置き換えたか。
    pub(crate) fn splice_marked(
        &mut self,
        is_mark: impl Fn(&typeset::Paragraph) -> bool,
        paras: Vec<typeset::Paragraph>,
    ) -> bool {
        let text: String = paras
            .iter()
            .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        let blocks: Vec<typeset::Block> =
            paras.into_iter().map(typeset::Block::Para).collect();
        let mut para_meta: Vec<(usize, usize, bool)> = Vec::new();
        let mut at = 0usize;
        for p in self.doc.paragraphs() {
            let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
            para_meta.push((at, len, is_mark(p)));
            at += len + 1;
        }
        let para_block_idx: Vec<usize> = self
            .doc
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| matches!(b, typeset::Block::Para(_)))
            .map(|(i, _)| i)
            .collect();
        let old = para_meta.iter().position(|(_, _, t)| *t).map(|st| {
            let mut e = st;
            while e + 1 < para_meta.len() && para_meta[e + 1].2 {
                e += 1;
            }
            (st, e)
        });
        let replaced = match old {
            Some((st, e)) => {
                let (b0, _, _) = para_meta[st];
                let (b1, l1, _) = para_meta[e];
                self.ed.move_to(b0, false);
                self.ed.move_to(b1 + l1, true);
                self.ed.insert(&text);
                self.doc.splice_blocks(para_block_idx[st]..para_block_idx[e] + 1, blocks);
                true
            }
            None => {
                let cur = self.ed.cursor();
                let pi = para_meta.iter().rposition(|(b0, _, _)| *b0 <= cur).unwrap_or(0);
                let (b0, _, _) = para_meta[pi];
                self.ed.move_to(b0, false);
                self.ed.move_to(b0, true);
                self.ed.insert(&format!("{text}\n"));
                let bi = para_block_idx[pi];
                self.doc.splice_blocks(bi..bi, blocks);
                false
            }
        };
        self.dirty = true;
        self.relayout();
        self.follow_caret();
        replaced
    }

    /// 図表目次。図表番号(「図 n」で始まる段落)を集めて一覧にする。
    /// 行は ParaStyle::Tof の印を持ち、「図表目次の更新」で丸ごと作り直す。
    pub(crate) fn make_tof(&mut self) {
        self.checkpoint(false); // 図表目次
        self.switch_target(Target::Body);
        self.flush_target();
        let mut items: Vec<(u8, String, usize)> = Vec::new();
        let mut at = 0usize;
        // The prefixes we search for come from the same templates we insert (see the notes on
        // caption_head): figures and tables. A paragraph of style Caption counts as well
        let heads = [caption_head(), table_caption_head()];
        for p in self.doc.paragraphs() {
            let t: String = p.runs.iter().map(|r| r.text.as_str()).collect();
            let tt = t.trim();
            if p.style != typeset::ParaStyle::Tof && !p.toc {
                let numbered = heads.iter().any(|head| {
                    tt.strip_prefix(*head)
                        .is_some_and(|rest| rest.split_whitespace().next().is_some_and(|w| w.parse::<usize>().is_ok()))
                });
                if numbered || p.style_id.as_deref() == Some("Caption") {
                    items.push((1, tt.to_string(), at));
                }
            }
            at += t.len() + 1;
        }
        if items.is_empty() {
            self.status =
                ui::t!("no_captions_add_them").into();
            return;
        }
        // Word works the same table out again from the style of the captions
        let instr = " TOC \\h \\z \\t \"Caption,1\" ";
        let is_tof = |p: &typeset::Paragraph| p.style == typeset::ParaStyle::Tof;
        let paras = self.toc_paragraphs(&items, false, true, instr);
        let n = paras.len();
        let replaced = self.splice_marked(is_tof, paras);
        let items2: Vec<(u8, String, usize)> = {
            let mut v = Vec::new();
            let mut at = 0usize;
            for p in self.doc.paragraphs() {
                let t: String = p.runs.iter().map(|r| r.text.as_str()).collect();
                let tt = t.trim();
                if p.style != typeset::ParaStyle::Tof && !p.toc {
                    let numbered = heads.iter().any(|head| {
                        tt.strip_prefix(*head)
                            .is_some_and(|rest| rest.split_whitespace().next().is_some_and(|w| w.parse::<usize>().is_ok()))
                    });
                    if numbered || p.style_id.as_deref() == Some("Caption") {
                        v.push((1, tt.to_string(), at));
                    }
                }
                at += t.len() + 1;
            }
            v
        };
        let paras = self.toc_paragraphs(&items2, false, true, instr);
        self.splice_marked(is_tof, paras);
        self.status = if replaced {
            ui::tf!("table_figures_updated_entries", n).into()
        } else {
            ui::tf!("table_figures_inserted_entries", n).into()
        };
    }

    /// 書式を触ったあとの組み直し。**本文を戻さない**
    /// (戻すと今つけた書式が消える)。中身は [`Writer::lay`] と同じです。
    pub(crate) fn relayout_keep(&mut self) {
        self.lay();
    }

    /// クリックした画素位置(編集領域からの相対)にカーソルを置く。
    /// 文書の下端(紙の座標 mm)。1ページに満たなくても紙1枚ぶんは白い
    /// 紙の見た目の幅(mm。見開きなら2枚ぶん)
    pub(crate) fn paper_w_mm(&self) -> f32 {
        // **横幅可変(原稿の姿)のときは、紙も窓に合わせます。**
        // 紙だけ A4 のままだと、窓のほうが広い機械で本文と表が紙からはみ出ます
        // (2026-08-18 実機で見つけました)
        // The text of an .adoc flows to its column, at the zoom it is shown at
        if self.code.is_some() {
            return (self.code_text_w() / (crate::PX_PER_MM * self.zoom.max(0.1))).max(60.0);
        }
        if self.native && self.tmpl.setting.fluid {
            return (self.view_w_px / crate::PX_PER_MM).max(60.0);
        }
        if self.sheets() {
            // The screen shows one section at a time, so the column is as wide as the widest
            // paper of the section shown: a portrait section is centred in the window even
            // when another section of the document is landscape (Euro-Office centres every
            // page by its own width)
            let groups = self.sections();
            if groups.len() > 1 {
                let (first, last) = groups[self.sect_view.min(groups.len() - 1)];
                let shown = self.page_papers.iter().enumerate().filter(|(k, _)| *k >= first && *k <= last);
                let w = shown.map(|(_, q)| q.width_mm).fold(0.0f32, f32::max);
                if w > 0.0 {
                    return w;
                }
            }
            return self.page_papers.iter().map(|q| q.width_mm)
                .fold(self.pg.w_mm, f32::max);
        }
        if self.multipage && !self.page.vertical {
            self.pg.w_mm * 2.0 + self.fold_gap_mm
        } else {
            self.pg.w_mm
        }
    }

    /// **Whether the sheets are shown stacked one by one.** An ordinary document is. The web
    /// form (`区切り = "なし"` in the format), vertical writing and facing pages are one long sheet.
    pub(crate) fn sheets(&self) -> bool {
        let endless = self.setting().endless();
        // A part shown as one continuous page (the Flet control's `pages=False`)
        let one_page = self.part.as_ref().is_some_and(|p| !p.pages);
        !endless && !one_page && !self.page.vertical && !self.multipage
    }

    pub(crate) fn content_mm(&self) -> f32 {
        if self.sheets() {
            // 最後の紙の下端まで
            let last = self.page_tops.last().copied().unwrap_or(0.0);
            let h = self.page_papers.last().map(|q| q.height_mm).unwrap_or(self.pg.h_mm);
            return last + h;
        }
        if self.multipage && !self.page.vertical {
            // 2枚ずつの段。ページ数の半分(切り上げ)ぶんの高さ
            let pages = self.page_offsets.len().max(1);
            return (pages.div_ceil(2)) as f32 * self.pg.h_mm;
        }
        if self.page.vertical {
            // 縦書きは物理ページに畳んであるので、ページ数で決まる
            let pages = self.page.lines.iter()
                .map(|l| (l.y_mm / self.pg.h_mm) as usize)
                .max()
                .unwrap_or(0);
            return ((pages + 1) as f32) * self.pg.h_mm;
        }
        self.page.lines.last().map(|l| l.y_mm + 30.0).unwrap_or(0.0).max(self.pg.h_mm)
    }

    /// 縦にスクロールする(画素)。いま見せているセクションの外へは行かない。
    pub(crate) fn scroll_px(&mut self, dy_px: f32) {
        let pxmm = PX_PER_MM * self.zoom;
        let view_mm = (self.view_h_px / pxmm).max(20.0);
        let (above, below) = self.sect_span_mm();
        let max = (below + 20.0 - view_mm).max(above);
        self.scroll_mm = (self.scroll_mm + dy_px / pxmm).clamp(above, max);
    }

    /// キャレットが窓から出ていたら、見える所まで紙を送る。
    ///
    /// **キャレットが別のセクションへ移ったら、画面もそちらへ移ります。**
    /// 打った字で行があふれて次のセクションの紙へ渡ったとき、画面だけ前の
    /// セクションに残るとキャレットが消えます
    pub(crate) fn follow_caret(&mut self) {
        let pxmm = PX_PER_MM * self.zoom;
        let (_, cy, _) = self.caret_xy();
        let view_mm = (self.view_h_px / pxmm).max(20.0);
        let (mut above, mut below) = self.sect_span_mm();
        if cy < above - 0.01 || cy > below {
            let (page, _) = self.page_of_roll(cy);
            self.sect_view = self.sect_of_page(page);
            let span = self.sect_span_mm();
            above = span.0;
            below = span.1;
        }
        if cy > self.scroll_mm + view_mm - 15.0 {
            self.scroll_mm = cy - (view_mm - 15.0);
        }
        if cy < self.scroll_mm + 5.0 {
            self.scroll_mm = cy - 5.0;
        }
        self.scroll_mm = self.scroll_mm.clamp(above, (below + 20.0 - view_mm).max(above));
    }
}

/// **的の順**(2026-09-04): 表の中では calc のセルの操作が文章の表にも効く
#[cfg(test)]
mod cell_target_tests {
    use crate::*;

    #[gpui::test]
    fn cell_alignment_and_fill_work_inside_a_table_and_are_gray_outside(cx: &mut gpui::TestAppContext) {
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, cx| {
            this.native = false;
            let d = typeset::adoc::parse("本文。\n\n|===\n|a |b\n|c |d\n|===\n").unwrap();
            this.set_doc(d);
            // 表の外: セルの的が無いので押せない
            let top = ui::ribbon::skeleton().iter().flat_map(|t| t.cmds).find(|c| c.id == "top").copied().unwrap();
            assert!(!this.usable_here(&top), "表の外で上揃えが押せる");
            this.switch_target(Target::Cell { table: 0, row: 1, col: 1 });
            assert!(this.usable_here(&top), "表の中で上揃えが押せない");
            this.run_cmd("middle", cx);
            this.run_cmd("fillparag", cx);
            let t = this.doc.tables().next().unwrap();
            assert_eq!(t.rows[1][1].valign, book::VAlign::Middle, "縦の揃えが入らない");
            assert_eq!(t.rows[1][1].shade.as_deref(), Some("FFF2CC"), "塗りが入らない");
            assert!(this.dirty);
            this.undo_step();
            let t = this.doc.tables().next().unwrap();
            assert_eq!(t.rows[1][1].shade, None, "1手で戻らない");
        });
    }

    /// 押せるボタンの無い段(数式・データ)は隠れ、ホームと参考資料は出る
    #[gpui::test]
    fn tabs_with_nothing_usable_are_hidden(cx: &mut gpui::TestAppContext) {
        // The Plugins tab follows the work folder, which other tests set
        let _g = crate::macro_tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            let at = |name: &str| ui::ribbon::skeleton().iter().position(|t| t.name == name).unwrap();
            assert!(this.tab_hidden_now(at("Formula")), "数式の段が出ている");
            assert!(this.tab_hidden_now(at("Data")), "データの段が出ている");
            assert!(this.tab_hidden_now(at("Pivot Table")));
            assert!(!this.tab_hidden_now(at("Home")));
            assert!(!this.tab_hidden_now(at("References")));
            // The Plugins tab has no buttons of its own: it shows only with a user button
            assert!(this.tab_hidden_now(at("Plugins")));
        });
    }
}

/// The byte range of the word at `pos` in `t`. A paragraph break (`\n`) is never part of the
/// range: a double click right of a line end selects the last word of that paragraph, and an
/// empty paragraph selects nothing. Selecting the break made `Doc::run_from` see a start
/// position one before the next paragraph.
pub(crate) fn word_span(t: &str, pos: usize) -> Option<(usize, usize)> {
    typeset::edit::word_span(t, pos)
}

#[cfg(test)]
mod word_span_tests {
    use super::word_span;

    #[test]
    fn a_click_right_of_a_line_end_selects_the_last_word_not_the_break() {
        let t = "First bullet\nSecond bullet\nThird";
        // The cursor sits on the break after "Second bullet".
        let at = t.find("\nThird").unwrap();
        assert_eq!(word_span(t, at), Some((t.find("bullet\nThird").unwrap(), at)));
        // A paragraph that ends with a tab selects the tab, not the break.
        let t = "a\t\nb";
        assert_eq!(word_span(t, 2), Some((1, 2)));
    }

    #[test]
    fn an_empty_paragraph_selects_nothing() {
        assert_eq!(word_span("a\n\nb", 2), None);
        assert_eq!(word_span("", 0), None);
        assert_eq!(word_span("\nb", 0), None);
    }

    #[test]
    fn the_end_of_the_text_selects_the_last_word() {
        assert_eq!(word_span("one two", 7), Some((4, 7)));
    }
}

/// A table of contents or figures entry: `text` holds the entry, a tab and the page number, and
/// a right tab stop with a dot leader at `stop_tw` twips puts the number at the right margin.
fn leader_para(style: typeset::ParaStyle, text: String, stop_tw: i32) -> typeset::Paragraph {
    typeset::Paragraph {
        style,
        line_spacing: 1.0,
        runs: vec![typeset::Run { text, size_pt: None, font: None, fmt: Default::default() }],
        tab_stops: vec![typeset::TabStop {
            twips: stop_tw,
            kind: typeset::TabKind::Right,
            leader: Some('.'),
        }],
        tabs_explicit: true,
        ..Default::default()
    }
}
