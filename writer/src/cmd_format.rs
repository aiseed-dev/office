//! Commands of fonts, paragraphs, lists, page setup and searching
use crate::*;

impl Writer {
    /// `direction`
    pub(crate) fn cmd_direction(&mut self) {
        self.flush_target();
        self.checkpoint(false);
        self.doc.vertical = !self.doc.vertical;
        self.dirty = true;
        self.relayout();
        self.status = if self.doc.vertical {
            let caveat = if self.doc.tables().next().is_some() {
                ui::t!("tables_not_turn_vertical")
            } else {
                ""
            };
            ui::tf!("vertical_writing_columns_run", caveat)
                .into()
        } else {
            ui::t!("back_horizontal_writing").into()
        };
    }

    /// `sp-markers` / `sp-numbering` / `sp-multilevels` / `sp-linespace` and others
    pub(crate) fn cmd_sp_markers(&mut self, id: &str) {
        let k: &'static str = match id {
            "sp-markers" => "sp-markers",
            "sp-numbering" => "sp-numbering",
            "sp-multilevels" => "sp-multilevels",
            "sp-linespace" => "sp-linespace",
            "sp-fontcolor" => "sp-fontcolor",
            "sp-highlight" => "sp-highlight",
            "sp-paracolor" => "sp-paracolor",
            "sp-zoom" => "sp-zoom",
            "sp-hidenchars" => "sp-hidenchars",
            _ => "sp-borders",
        };
        let opens = self.open_list != Some(k);
        self.open_list = opens.then_some(k);
        self.pick_sel = 0;
    }

    /// `replace`
    pub(crate) fn cmd_replace(&mut self) {
        let sel = self.ed.selection();
        let picked = (self.target == Target::Body && !sel.is_empty())
            .then(|| self.ed.text().get(sel.clone()).map(str::to_string))
            .flatten()
            .filter(|t| !t.contains('\n'));
        self.lp_select(2);
        // Euro-Office (LeftMenu.js): the replace box when the selection gives the search
        // term, else the search box
        self.find_field = usize::from(picked.is_some());
        if let Some(t) = picked {
            self.find_ed = Editor::new(&t);
            self.find_replaced = None;
        }
        self.status = ui::t!("type_search_term_enter").into();
    }

    /// `fontname`
    pub(crate) fn cmd_fontname(&mut self) {
        let opens = self.open_list != Some("fontname");
        self.open_list = opens.then_some("fontname");
        // **絞り込みの欄を開く**(手順2)。数で切らない代わりです
        self.font_filter = opens.then(|| Editor::new(""));
        // **開いたときは今の書体の位置に居る**(表の画面と同じ)。
        // 一覧の頭に飛ぶと、今どれなのかが分からなくなります
        self.pick_sel = if opens {
            // The name the box shows; a font that is not installed has no row, as in Euro-Office
            let shown = self.font_now().to_string();
            self.list_items("fontname").iter().position(|(k, _)| *k == shown).unwrap_or(0)
        } else {
            0
        };
    }

    /// `pageorient` / `pagesize` / `pagemargins` / `columns`
    pub(crate) fn cmd_pageorient(&mut self, id: &str) {
        let kind: &'static str = match id {
            "pageorient" => "pageorient",
            "pagesize" => "pagesize",
            "pagemargins" => "pagemargins",
            _ => "columns",
        };
        let opens = self.open_list != Some(kind);
        self.open_list = opens.then_some(kind);
        self.pick_sel = 0;
    }

    /// `fontsize`
    pub(crate) fn cmd_fontsize(&mut self) {
        let opens = self.open_list != Some("fontsize");
        self.open_list = opens.then_some("fontsize");
        // The size box is a text field: what is typed goes into it (not into the document)
        // and Enter applies it to the selection as it was
        self.font_filter = opens.then(|| Editor::new(""));
        // The list opens on the current size: that row is marked and in view
        self.pick_sel = if opens {
            let now = self.size_now();
            self.list_items("fontsize").iter()
                .position(|(k, _)| k.parse::<f32>().is_ok_and(|v| (v - now).abs() < 0.01))
                .unwrap_or(0)
        } else {
            0
        };
    }

    /// `pen` / `highlighter` / `eraser`
    pub(crate) fn cmd_pen(&mut self, id: &str) {
        let t = match id { "pen" => 0u8, "highlighter" => 1, _ => 2 };
        self.tool = if self.tool == Some(t) { None } else { Some(t) };
        self.ink_cur = None;
        self.status = match self.tool {
            Some(0) => ui::t!("pen_drag_page_draw").into(),
            Some(1) => ui::t!("highlighter_drag_mark_light").into(),
            Some(2) => ui::t!("eraser_trace_line_remove").into(),
            _ => ui::t!("back_text_editing").into(),
        };
    }

    /// `crossref`
    pub(crate) fn cmd_crossref(&mut self) {
        self.xr_open = !self.xr_open;
        if self.xr_open {
            self.bm_open = false;
            self.find_open = false;
            self.hf_edit = None;
            self.cmt_edit = false;
            self.wm_edit = false;
            self.status =
                ui::t!("cross_reference_pick_bookmark").into();
        }
    }

    /// `watermark`
    pub(crate) fn cmd_watermark(&mut self) {
        if self.wm_edit {
            self.wm_edit = false;
            return;
        }
        self.find_open = false;
        self.hf_edit = None;
        self.cmt_edit = false;
        self.wm_ed = Editor::new(self.doc.watermark.as_deref().unwrap_or(""));
        self.wm_edit = true;
        self.wm_stepped = false;
        self.status = ui::t!("editing_watermark_close_empty").into();
    }

    /// `copy`
    pub(crate) fn cmd_copy(&mut self, cx: &mut Context<Self>) {
        let e = self.editor_ref();
        let sel = e.selection();
        if sel.is_empty() {
            self.status = ui::t!("nothing_selected").into();
        } else if let Some(t) = e.text().get(sel).map(str::to_string) {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(t));
            self.status = ui::t!("copied_2").into();
        }
    }

    /// `colorschemas`
    pub(crate) fn cmd_colorschemas(&mut self) {
        // (名前, 見出しの色, 紙の色)。照合は添字(self.theme)なので
        // 名前は見せる字だけ — 訳してよい(const を外したのはそのため)
        let themes: [(&'static str, &str, Option<&str>); 6] = [
            (ui::t!("normal"), "1B1B1B", None),
            (ui::t!("indigo"), "165E83", None),
            (ui::t!("green"), "1B6E3C", None),
            (ui::t!("crimson"), "8E3A46", None),
            (ui::t!("indigo_unbleached_paper"), "165E83", Some("FBF7EE")),
            (ui::t!("ink_grey_paper"), "2E3338", Some("F2F2F0")),
        ];
        self.flush_target();
        // An `.adoc` keeps the look in its format: the colours are written there
        if self.native {
            self.theme = (self.theme + 1) % themes.len();
            let (name, head, paper) = themes[self.theme];
            self.status = self.write_colour_scheme(name, head, paper).into();
            return;
        }
        self.checkpoint(false);
        self.theme = (self.theme + 1) % themes.len();
        let (name, head, paper) = themes[self.theme];
        // 見出しの段落の字に色を当てる(段落ごとの範囲で塗る)
        let mut at = 0usize;
        let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
        for p in self.doc.paragraphs() {
            let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
            if matches!(p.style, typeset::ParaStyle::Heading(_)) && len > 0 {
                ranges.push(at..at + len);
            }
            at += len + 1;
        }
        let n = ranges.len();
        for r in ranges {
            let c = head.to_string();
            self.doc.apply_char_format(r, move |f| {
                f.color = (c != "1B1B1B").then(|| c.clone())
            });
        }
        self.doc.page_color = paper.map(str::to_string);
        self.dirty = true;
        self.relayout_keep();
        self.status = ui::tf!("colour_scheme_applied_headings", name, n)
        .into();
    }

    /// `multipage`
    pub(crate) fn cmd_multipage(&mut self) {
        if self.doc.vertical {
            self.status = ui::t!("no_spread_view_vertical").into();
            return;
        }
        self.multipage = !self.multipage;
        self.relayout();
        self.status = if self.multipage {
            ui::t!("spread_view_two_pages").into()
        } else {
            ui::t!("back_single_page_view").into()
        };
    }
}
