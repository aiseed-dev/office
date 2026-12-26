//! Commands that insert pictures, notes, numbers, captions and text
use crate::*;

impl Writer {
    /// `ruby`
    pub(crate) fn cmd_ruby(&mut self) {
        self.switch_target(Target::Body);
        let sel = self.ed.selection();
        if sel.is_empty() {
            self.status = ui::t!("select_text_set_ruby").into();
            return;
        }
        self.rb_range = sel.clone();
        let mut cur = self.doc.char_format_at(sel.clone()).ruby.unwrap_or_default();
        // No reading yet: the Mozc dictionary gives the first guess (hiragana). A document
        // does not keep the kana typed through the IME, as Word does not, so there is
        // no typed reading to offer here. A guess with a kanji it cannot read is not made
        if cur.is_empty() {
            if let (Some(y), Some(t)) = (lang::ja::yomi::global(), self.ed.text().get(sel.clone())) {
                let parts = y.parts(t);
                if !parts.is_empty() && parts.iter().all(|p| p.known) {
                    let r: String = parts.iter().map(|p| p.reading.as_str()).collect();
                    if r != t {
                        cur = r;
                    }
                }
            }
        }
        self.rb_ed = Editor::new(&cur);
        self.find_open = false;
        self.hf_edit = None;
        self.cmt_edit = false;
        self.rb_open = true;
        self.status =
            ui::t!("ruby_type_reading_press").into();
    }

    /// `footnote`
    pub(crate) fn cmd_footnote(&mut self) {
        self.switch_target(Target::Body);
        let sel = self.ed.selection();
        if sel.is_empty() {
            self.footnote_at_cursor();
            return;
        }
        let at = sel.start;
        self.checkpoint(false);
        match self.doc.make_footnote(sel, false) {
            Some(_) => {
                // 字が注へ移ったので、編集中の平文を取り直す
                self.ed = Editor::new(&self.doc.body_text());
                let len = self.ed.text().len();
                self.ed.move_to(at.min(len), false);
                self.relayout();
                self.dirty = true;
                self.status = ui::t!("moved_selected_text_into").into();
            }
            None => {
                self.status =
                    ui::t!("cannot_make_footnote_selection").into();
            }
        }
    }

    /// `img-movefrwd` / `img-movebkwd`
    pub(crate) fn cmd_img_movefrwd(&mut self, id: &str) {
        let Some(i) = self.shape_sel else {
            self.status = ui::tf!("select_more_shapes_first", 1).into();
            return;
        };
        let n = self.doc.shapes.len();
        if n <= i {
            return;
        }
        let j = if id == "img-movefrwd" {
            (i + 1).min(n - 1)
        } else {
            i.saturating_sub(1)
        };
        if j != i {
            self.checkpoint_always();
            self.doc.shapes.swap(i, j);
            self.shape_swapped(i, j);
            self.shape_sel = Some(j);
            self.dirty = true;
        }
        self.status = if id == "img-movefrwd" {
            ui::t!("moved_forward").into()
        } else {
            ui::t!("moved_backward").into()
        };
    }

    /// `insequation`
    pub(crate) fn cmd_insequation(&mut self) {
        self.switch_target(Target::Body);
        self.eq_ed = Editor::new("");
        self.find_open = false;
        self.hf_edit = None;
        self.cmt_edit = false;
        self.rb_open = false;
        self.eq_open = true;
        self.status =
            ui::t!("equation_type_latex_press_enter").into();
    }

    /// `insimage` / `inschart`
    pub(crate) fn cmd_insimage(&mut self, id: &str, cx: &mut Context<Self>) {
        if id != "insimage" {
            self.status =
                ui::t!("draw_figures_python_matplotlib").into();
        }
        let ask = cx.background_executor().spawn(async {
            rfd::FileDialog::new()
                .add_filter(ui::t!("images"), &["png", "jpg", "jpeg", "svg"])
                .pick_file()
        });
        cx.spawn(async move |this, cx| {
            let r = ask.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(p) = r {
                    // At the caret, as Euro-Office puts a picture in
                    this.insert_image_sized(&p, None, None, true);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `instext`
    pub(crate) fn cmd_instext(&mut self) {
        self.checkpoint(false); // text box
        let empty = typeset::Cellbox {
            paragraphs: vec![typeset::Paragraph {
                runs: vec![typeset::Run { text: String::new(), size_pt: None, font: None, fmt: Default::default() }],
                ..Default::default()
            }],
            ..Default::default()
        };
        self.flush_target();
        let t = typeset::Table { col_mm: vec![80.0], rows: vec![vec![empty]], ..Default::default() };
        if let Some(ti) = self.insert_block_at_caret(typeset::Block::Table(t)) {
            self.retarget_fresh(Target::Cell { table: ti, row: 0, col: 0 });
        }
        self.relayout_keep();
        self.status = ui::t!("1_1_frame_added").into();
    }

    /// `text-from-file`
    pub(crate) fn cmd_text_from_file(&mut self, cx: &mut Context<Self>) {
        let ask = cx.background_executor().spawn(async {
            rfd::FileDialog::new()
                .add_filter(ui::t!("text_word_document"), &["txt", "md", "docx"])
                .pick_file()
        });
        cx.spawn(async move |this, cx| {
            let r = ask.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(p) = r {
                    this.insert_text_from(&p);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `add-text`
    pub(crate) fn cmd_add_text(&mut self) {
        self.checkpoint(false); // 目次に入れる見出し
        let sel = self.ed.selection();
        let now = match self.target {
            Target::Body => self.doc.para_at(sel).map(|p| p.style).unwrap_or_default(),
            Target::Cell { .. } => Default::default(),
        };
        let next = match now {
            typeset::ParaStyle::Heading(n) if n < 3 => n + 1,
            typeset::ParaStyle::Heading(_) => 0,
            _ => 1,
        };
        self.set_para_style(next);
    }

    /// `pagenum` / `numpages`
    pub(crate) fn cmd_pagenum(&mut self, id: &str) {
        if self.hf_edit.is_none() && self.adoc_cannot_hold() {
            // (nothing is put in)
        } else if self.hf_edit.is_none() {
            // Euro-Office: the field goes in at the caret (the page is numbered
            // there, by the page that holds the line)
            let (mark, what) = if id == "pagenum" {
                (typeset::PAGE_MARK, ui::t!("page_number"))
            } else {
                (typeset::PAGES_MARK, ui::t!("page_count"))
            };
            self.checkpoint(false);
            self.ed.insert(&mark.to_string());
            self.on_edited();
            self.status = ui::tf!("inserted_becomes_field_docx", what).into();
        } else {
            let (mark, what) = if id == "pagenum" {
                (typeset::PAGE_MARK, ui::t!("page_number"))
            } else {
                (typeset::PAGES_MARK, ui::t!("page_count"))
            };
            self.checkpoint(false);
            self.hf_ed.insert(&mark.to_string());
            self.on_edited();
            self.status =
                ui::tf!("inserted_becomes_field_docx", what).into();
        }
    }

    /// `caption`
    pub(crate) fn cmd_caption(&mut self) {
        self.checkpoint(false); // 図表番号
        // 表の中にいるときは、その表の下に「表 n」を入れる
        if self.cursor_table().is_some() {
            self.table_caption();
            return;
        }
        self.switch_target(Target::Body);
        self.flush_target();
        let label = ui::tf!("figure", 1);
        let (pi, b0) = self.cursor_para();
        let plen: usize = self
            .doc
            .paragraphs()
            .nth(pi)
            .map(|p| p.runs.iter().map(|r| r.text.len()).sum())
            .unwrap_or(0);
        // 編集(undo の1手)と blocks を同じ形で揃える(目次と同じ作法)
        let end = b0 + plen;
        self.ed.move_to(end, false);
        self.ed.move_to(end, true);
        self.ed.insert(&format!("\n{label}"));
        let para_block_idx: Vec<usize> = self
            .doc
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| matches!(b, typeset::Block::Para(_)))
            .map(|(i, _)| i)
            .collect();
        let cap = Self::caption_paragraph(ui::t!("figure"));
        self.doc.insert_block(para_block_idx[pi] + 1, typeset::Block::Para(cap));
        let label = self.finish_caption(pi + 1);
        self.status = ui::tf!("inserted_centred_paragraph", label).into();
    }

    /// `bookmarks`
    pub(crate) fn cmd_bookmarks(&mut self) {
        self.bm_open = !self.bm_open;
        if self.bm_open {
            self.find_open = false;
            self.hf_edit = None;
            self.cmt_edit = false;
            self.wm_edit = false;
            self.bm_ed = Editor::new("");
            self.status =
                ui::t!("bookmarks_type_name_add").into();
        }
    }
}
