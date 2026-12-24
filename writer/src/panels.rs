//! writer の画面のパネル(検索・しおり・履歴・ルビ・校正…)。
//! view.rs の render からの**純移動**(2026-08-12 部屋割りの5歩目 —
//! calc の picks.rs に当たる部屋)。挙動と文言は一切変えない。
//! render が使う色(テーマ)だけを引数で受け取り、評価の順も元のまま。

use crate::*;

/// 外側の柱の幅(px)。アイコン1つぶん(calc の RAIL と揃える)
const RAIL: f32 = 34.0;
/// The width of the right panel when it is open (px)
pub(crate) const RP_PANEL_W: f32 = 208.0 + RAIL;
/// The width of the right panel when only its strip of icons shows (px)
pub(crate) const RP_FOLDED_W: f32 = RAIL + 4.0;

/// render に返すパネルの束。欄の名前は view.rs にあった let の名前そのもの
pub(crate) struct Panels {
    pub find_panel: Option<gpui::Div>,
    pub cmt_panel: Option<gpui::Div>,
    pub wm_panel: Option<gpui::Div>,
    pub bm_panel: Option<gpui::Div>,
    /// スタイルの新設(ネイティブ文書だけ)
    pub style_new_panel: Option<gpui::Div>,
    pub hist_panel: Option<gpui::Div>,
    pub chat_panel: Option<gpui::Div>,
    pub pw_panel: Option<gpui::Div>,
    pub url_panel: Option<gpui::Div>,
    pub fm_panel: Option<gpui::Div>,
    pub nav_panel: Option<gpui::Div>,
    /// 右パネル(柱つき。中身の側が巻ける)
    pub rp_panel: Option<gpui::Div>,
    pub lk_panel: Option<gpui::Div>,
    pub sd_panel: Option<gpui::Div>,
    pub rb_panel: Option<gpui::Div>,
    pub eq_panel: Option<gpui::Div>,
    pub xr_panel: Option<gpui::Div>,
    /// 一覧は4つとも `ui::picklist` が描きます(窓の根へ置きます。
    /// 記号はマス目の並び)
    pub font_panel: Option<gpui::Stateful<gpui::Div>>,
    pub size_panel: Option<gpui::Stateful<gpui::Div>>,
    pub style_panel: Option<gpui::Stateful<gpui::Div>>,
    pub symbol_panel: Option<gpui::Div>,
    /// The Symbol window (floating, not modal)
    pub sym_win: Option<gpui::Div>,
    /// 表の大きさを打つ欄(2026-08-25)
    pub tbl_panel: Option<gpui::Div>,
    /// 一覧の仕事の欄(2026-08-26)
    pub fl_panel: Option<gpui::Div>,
    /// この機械の標準の書体を選ぶ一覧(2026-08-26)
    pub user_font_panel: Option<gpui::Stateful<gpui::Div>>,
    /// 日付の形の一覧(2026-08-25)
    pub date_panel: Option<gpui::Stateful<gpui::Div>>,
    /// 書き出す形の一覧(2026-08-25)
    pub export_panel: Option<gpui::Stateful<gpui::Div>>,
    pub proof_panel: Option<gpui::Div>,
}

impl Writer {
    /// Whether the font name or size list has a row for the value the ribbon box shows.
    /// Euro-Office highlights no row when the current font is not installed.
    pub(crate) fn current_row_exists(&self, kind: &str) -> bool {
        let items = self.list_items(kind);
        if kind == "fontname" {
            let shown = self.font_now();
            items.iter().any(|(k, _)| *k == shown)
        } else {
            let now = self.size_now();
            items.iter().any(|(k, _)| k.parse::<f32>().is_ok_and(|v| (v - now).abs() < 0.01))
        }
    }

    /// パネルに焦点があり、木への打鍵を受けるか。編集の欄が開いている
    /// 間は受けない(矢印はそちらの物)
    pub(crate) fn fl_takes_keys(&self) -> bool {
        self.fl_focus
            && self.rp_open
            && self.rp_tab == 3
            && !self.chat_open
            && self.fl_job.is_none()
    }

    /// 木で選ばれている物を開く(Enter)。フォルダなら開閉
    pub(crate) fn fl_open_selected(&mut self) {
        let Some(p) = self.fl_tree.selected.clone() else { return };
        if p.is_dir() {
            self.fl_tree.toggle(&p);
            return;
        }
        let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
        let kind = ui::folder::kind_of(&name);
        self.remember_folder();
        if !kind.can_open() {
            self.status = ui::open_listed_file(&p).into();
            return;
        }
        if self.embedded || kind.is_sheet() {
            self.open_request = Some(p);
        } else {
            self.open_in_tab(p);
        }
    }

    /// パネルを全部組む(順番は view.rs にあった時のまま)。
    /// 色は render のテーマの束 — パネルが使う6つだけを受け取る
    #[allow(clippy::too_many_arguments)] // 色は6つとも別物。束ねると呼ぶ側から見えない
    pub(crate) fn panels(
        &mut self,
        dk: bool,
        th_btn: gpui::Rgba,
        th_btn_hover: gpui::Rgba,
        th_cmd_border: gpui::Rgba,
        th_status: gpui::Rgba,
        th_top_fg: gpui::Rgba,
        cx: &mut Context<Self>,
    ) -> Panels {
        let us = self.ui_scale;
        // 置換のパネル
        let find_panel = if !self.find_open || (self.nav_open && self.nav_tab == 2) {
            None
        } else {
            let field = |label: &str, ed: &Editor, active: bool| {
                // caret は | で見せる(専用の入力部品を作らない割り切り)
                let mut s = ed.text().to_string();
                let cur = ed.cursor().min(s.len());
                if active {
                    s.insert(cur, '|');
                }
                div().flex().flex_row().items_center().gap_2()
                    .child(div().w(px(us * 64.0)).text_size(px(us * 11.5))
                        .text_color(crate::dk::lc(0x66707A)).child(SharedString::from(label.to_string())))
                    .child(div().flex_1().px_2().py_1().rounded_sm()
                        .border_1()
                        .border_color(if active { crate::dk::lc(0x1B6E3C) } else { crate::dk::lc(0xC6CDD3) })
                        .bg(crate::dk::lc(0xFFFFFF))
                        .text_size(px(us * 12.5))
                        .whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(s)))
            };
            let btn = |id: &str, label: &str| {
                div().id(SharedString::from(id.to_string()))
                    .px_2p5().py_1().rounded_sm()
                    .border_1().border_color(crate::dk::lc(0x1B6E3C)).text_color(crate::dk::lc(0x1B6E3C))
                    .text_size(px(us * 11.5)).cursor_pointer()
                    .hover(|s| s.bg(crate::dk::lc(0xEAF5EE)))
                    .child(SharedString::from(label.to_string()))
            };
            // 範囲の選び。**選んでいる物は塗る**(押せる物と見分けが付くように)
            let range_button = |id: &'static str, label: &str, on: bool| {
                div().id(id)
                    .px_2p5().py_0p5().rounded_sm()
                    .border_1()
                    .border_color(if on { crate::dk::lc(0x1B6E3C) } else { crate::dk::lc(0xC6CDD3) })
                    .bg(if on { crate::dk::lc(0xCFE6D8) } else { crate::dk::lc(0xFFFFFF) })
                    .text_color(if on { crate::dk::lc(0x1B6E3C) } else { crate::dk::lc(0x66707A) })
                    .text_size(px(us * 11.0)).cursor_pointer()
                    .hover(|s| s.bg(crate::dk::lc(0xEAF5EE)))
                    .child(SharedString::from(label.to_string()))
            };
            Some(div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 430.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(field(ui::t!("find"), &self.find_ed, self.find_field == 0)
                    .id("find-f").cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| { this.find_field = 0; cx.notify() })))
                .child(field(ui::t!("replace_2"), &self.repl_ed, self.find_field == 1)
                    .id("find-r").cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| { this.find_field = 1; cx.notify() })))
                // **探す範囲**(2026-08-20 発注者「検索には3種類必要です」)。
                // この文書 / このファイル / フォルダ。**「シート」とは呼ばない** —
                // 文章の画面の言葉は「文書」です
                .child(div().flex().flex_row().items_center().gap_2()
                    .child(div().text_size(px(us * 11.0)).text_color(crate::dk::lc(0x66707A))
                        .child(ui::t!("search")))
                    .child(range_button("sc-doc", ui::t!("document_5"), !self.find_file)
                        .on_click(cx.listener(|t, _, _, cx| { t.find_file = false; cx.notify() })))
                    .child(range_button("sc-file", ui::t!("file_2"), self.find_file)
                        .on_click(cx.listener(|t, _, _, cx| { t.find_file = true; cx.notify() })))
                    .child(range_button("sc-dir", ui::t!("folder_3"), false)
                        .on_click(cx.listener(|t, _, _, cx| {
                            // フォルダ全体はファイルのページの「フォルダから探す」
                            t.tab = 0;
                            t.file_view = 2;
                            cx.notify()
                        }))))
                .child(div().flex().flex_row().gap_2()
                    .child(btn("f-next", ui::t!("next_enter"))
                        .on_click(cx.listener(|this, _, _, cx| { this.find_next(); cx.notify() })))
                    .child(btn("f-one", ui::t!("replace"))
                        .on_click(cx.listener(|this, _, _, cx| { this.replace_current(); cx.notify() })))
                    .child(btn("f-all", ui::t!("replace_all"))
                        .on_click(cx.listener(|this, _, _, cx| { this.replace_all(); cx.notify() })))
                    .child(div().flex_1())
                    .child(btn("f-close", ui::t!("close"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.find_open = false; cx.notify()
                        })))))
        };

        // コメントのパネルと、カーソルの段落のコメントの一覧
        let cmt_panel = if !self.cmt_edit {
            // The comments of the paragraph the caret is in; a press on one edits it
            let cur = self.ed.cursor();
            let mut at = 0usize;
            let mut found: Option<(usize, Vec<(String, String, String)>)> = None;
            if self.show_comments {
                for (pi, p) in self.note_paragraphs(self.target).enumerate() {
                    let len = p.text_len();
                    if at <= cur && cur <= at + len && !p.comments.is_empty() {
                        found = Some((pi, p.comments.iter()
                            .map(|c| (c.author.clone(), c.text.clone(), ui::comment_date(c.date.as_deref().unwrap_or(""))))
                            .collect()));
                        break;
                    }
                    at += len + 1;
                }
            }
            // The colours of the chrome, so that the card is dark in the dark theme
            let c = self.rp_look(dk).c;
            found.map(|(pi, cs)| {
                let mut d = div().absolute().occlude().left(px(us * 16.0)).bottom(px(us * 16.0)).w(px(us * 300.0))
                    .p_3().rounded_md().bg(c.pane)
                    .border_1().border_color(c.border).shadow_md()
                    .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                        .text_color(c.text)
                        .child(ui::t!("comments_paragraph_edit_via")));
                for (k, (author, text, date)) in cs.into_iter().enumerate() {
                    // The name and the date, or only the date when there is no name
                    let who = match (author.is_empty(), date.is_empty()) {
                        (false, false) => format!("{author} \u{b7} {date}: "),
                        (false, true) => format!("{author}: "),
                        (true, false) => format!("{date}: "),
                        (true, true) => String::new(),
                    };
                    d = d.child(div().id(("cmt-item", k)).mt_1p5().px_1().rounded_sm().text_size(px(us * 11.5)).text_color(c.text2)
                        .cursor_pointer().hover(move |s| s.bg(c.hover))
                        .child(SharedString::from(format!("{who}{text}")))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.view_only {
                                this.cmt_open(pi, Some(k));
                            }
                            cx.notify()
                        })));
                }
                d
            })
        } else {
            // The comment card: the colours of the chrome (light and dark), the author with the
            // round initial as in Euro-Office's card, the box with the hint while it is empty
            let c = self.rp_look(dk).c;
            let empty = self.cmt_ed.text().is_empty();
            let mut t = self.cmt_ed.text().to_string();
            let cur = self.cmt_ed.cursor().min(t.len());
            t.insert(cur, '|');
            let mut field = div().flex_1().px_2().py_1().rounded_sm()
                .border_1().border_color(c.primary).bg(c.toolbar)
                .text_size(px(us * 12.0)).text_color(c.text).flex().flex_col().min_h(px(us * 48.0));
            if empty {
                // The hint stands on the line of the caret, as in Euro-Office's box
                field = field.child(div().relative().child("|")
                    .child(div().absolute().left(px(us * 3.0)).top(px(0.0)).text_color(c.text3).child(ui::t!("cmt_enter_hint"))));
            } else {
                for ln in t.split('\n') {
                    field = field.child(div().whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(ln.to_string())));
                }
            }
            // The head row has the initial, the name and, under the name, the date and time
            // (Euro-Office's card). A new comment shows the time the card was opened. An unset
            // name is shown as "Anonymous", as the File page shows it; the comment is stored
            // with no author then
            let date = self.cmt_orig.get(self.cmt_at)
                .and_then(|c| c.date.clone())
                .unwrap_or_else(|| self.cmt_opened.clone());
            let date = ui::comment_date(&date);
            let author = ui::comment_author();
            let initial: String = author.chars().next().map(|ch| ch.to_uppercase().collect()).unwrap_or_else(|| "?".into());
            let shown = if author.is_empty() { ui::t!("anonymous").to_string() } else { author };
            // The card stands beside the text as in Euro-Office's popup: at the right of the page, a
            // little above the line of the caret, and inside the document area
            let card_w = us * 264.0;
            let card_h = us * 150.0;
            let pb = self.page_box();
            let (_, cy, _) = self.caret_xy();
            let (_, _, area_w, area_h) = self.pane_box.get();
            let mut left = pb.left + self.paper_w_mm() * pb.pxmm + us * 8.0;
            let mut top = pb.px_y(cy) - us * 36.0;
            if area_w > 0.0 {
                left = left.min(area_w - card_w - us * 8.0).max(us * 8.0);
                top = top.min(area_h - card_h - us * 8.0).max(us * 8.0);
            } else {
                left = us * 16.0;
                top = us * 16.0;
            }
            let add_on = !empty;
            let mut btns = div().flex().flex_row().gap(px(us * 8.0))
                .child({
                    let b = div().id("cmt-close").h(px(us * 22.0)).w(px(us * 80.0)).flex().items_center().justify_center().rounded(px(2.0))
                        .bg(c.primary).text_color(gpui::white()).text_size(px(us * 11.0))
                        .child(ui::t!("add"));
                    // Add is dimmed while the box is empty, as Euro-Office's
                    if add_on {
                        b.cursor_pointer().hover(move |s| s.bg(c.primary_hover)).on_click(cx.listener(|this, _, _, cx| {
                            this.cmt_add();
                            this.status = "".into();
                            cx.notify()
                        }))
                    } else {
                        b.opacity(c.disabled_opacity)
                    }
                });
            btns = btns.child(div().id("cmt-cancel").h(px(us * 22.0)).w(px(us * 80.0)).flex().items_center().justify_center().rounded(px(2.0))
                .border_1().border_color(c.control_border).text_color(c.text).text_size(px(us * 11.0)).cursor_pointer()
                .hover(move |s| s.bg(c.hover))
                .child(ui::t!("cancel"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.cmt_cancel();
                    cx.notify()
                })));
            let mut card = div().absolute().occlude().left(px(left)).top(px(top)).w(px(card_w))
                .p(px(us * 12.0)).rounded_md().bg(c.pane)
                .border_1().border_color(c.border).shadow_md()
                .flex().flex_col().gap_2();
            card = card.child(div().flex().flex_row().items_center().gap(px(us * 8.0))
                .child(div().w(px(us * 24.0)).h(px(us * 24.0)).rounded_full().bg(c.primary)
                    .flex().items_center().justify_center().text_size(px(us * 11.0)).text_color(gpui::white())
                    .child(SharedString::from(initial)))
                .child(div().flex().flex_col()
                    .child(div().text_size(px(us * 12.0)).font_weight(gpui::FontWeight::BOLD).text_color(c.text)
                        .child(SharedString::from(shown)))
                    .children((!date.is_empty()).then(|| div().text_size(px(us * 10.0)).text_color(c.text3)
                        .child(SharedString::from(date))))));
            Some(card.child(field).child(btns))
        };

        // 透かしのパネル
        let wm_panel = if !self.wm_edit {
            None
        } else {
            let mut t = self.wm_ed.text().to_string();
            let cur = self.wm_ed.cursor().min(t.len());
            t.insert(cur, '|');
            Some(div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 360.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(ui::t!("watermark_close_empty_remove")))
                .child(div().px_2().py_1().rounded_sm()
                    .border_1().border_color(crate::dk::lc(0x165E83)).bg(crate::dk::lc(0xFFFFFF))
                    .text_size(px(us * 12.5)).whitespace_nowrap().overflow_hidden()
                    .child(SharedString::from(t)))
                .child(div().flex().flex_row()
                    .child(div().flex_1())
                    .child(div().id("wm-close").px_2p5().py_1().rounded_sm()
                        .border_1().border_color(crate::dk::lc(0x165E83)).text_color(crate::dk::lc(0x165E83))
                        .text_size(px(us * 11.5)).cursor_pointer()
                        .hover(|s| s.bg(crate::dk::lc(0xEAF2F7)))
                        .child(ui::t!("close_esc"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.wm_edit = false;
                            this.status = "".into();
                            cx.notify()
                        })))))
        };

        // しおりのパネル(名前の入力欄+一覧)
        // **スタイルの新設**(2026-08-16)。ネイティブ文書で見た目を直に
        // 変えようとしたときに出る。名前を付けるとテンプレートに入り、
        // 同じスタイルの所が一度に変わる — 直接書式より楽な道にする
        let style_new_panel = self.style_new.as_ref().map(|d| {
            let mut t = self.style_ed.text().to_string();
            let cur = self.style_ed.cursor().min(t.len());
            t.insert(cur, '|');
            let renaming = !d.name.is_empty();
            // 何を掛けるのかを人の言葉で1行に
            let mut what: Vec<String> = Vec::new();
            if let Some(s) = d.size_pt {
                what.push(ui::tf!("size_pt_2", s.to_string()).to_string());
            }
            if let Some(f) = &d.font {
                what.push(ui::tf!("typeface", f.clone()).to_string());
            }
            if d.bold {
                what.push(ui::t!("bold").to_string());
            }
            if d.italic {
                what.push(ui::t!("italic").to_string());
            }
            if d.underline {
                what.push(ui::t!("underline").to_string());
            }
            if let Some(c) = &d.color {
                what.push(ui::tf!("colour", c.clone()).to_string());
            }
            if let Some(c) = &d.shade {
                what.push(ui::tf!("shading_2", c.clone()).to_string());
            }
            div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 400.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    // 名前があれば「名前を変える」の途中。無ければ新設
                    .child(SharedString::from(if renaming {
                        ui::tf!("rename_style_give_new_name", d.name.clone()).to_string()
                    } else {
                        ui::t!("new_style_give_look").to_string()
                    })))
                .child(div().text_size(px(us * 11.0)).text_color(crate::dk::lc(0x66707A))
                    .child(SharedString::from(if renaming {
                        String::new()
                    } else {
                        ui::tf!("what_applies", what.join("・")).to_string()
                    })))
                .child(div().flex().flex_row().gap_2().items_center()
                    .child(div().flex_1().px_2().py_1().rounded_sm()
                        .border_1().border_color(crate::dk::lc(0x1B6E3C)).bg(crate::dk::lc(0xFFFFFF))
                        .text_size(px(us * 12.5)).whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(t)))
                    .child(div().id("style-ok").px_2p5().py_1().rounded_sm()
                        .border_1().border_color(crate::dk::lc(0x1B6E3C)).text_color(crate::dk::lc(0x1B6E3C))
                        .text_size(px(us * 11.5)).cursor_pointer()
                        .hover(|s| s.bg(crate::dk::lc(0xEAF5EE)))
                        .child(ui::t!("confirm_enter"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.style_commit();
                            cx.notify()
                        }))))
                .child(div().text_size(px(us * 11.0)).text_color(crate::dk::lc(0x66707A))
                    .child(if renaming { "" } else { ui::t!("existing_name_replaced_goes") }))
        });

        let bm_panel = if !self.bm_open {
            None
        } else {
            let mut t = self.bm_ed.text().to_string();
            let cur = self.bm_ed.cursor().min(t.len());
            t.insert(cur, '|');
            // The list: the name and the byte where the bookmark starts
            let mut items: Vec<(String, usize)> = Vec::new();
            let mut at = 0usize;
            for p in self.doc.paragraphs() {
                let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
                for m in p.bookmarks.iter().filter(|m| m.start && m.is_bookmark()) {
                    let pos = if m.place == typeset::MarkPlace::After { at + len + 1 } else { at + m.off.min(len) };
                    items.push((m.name.clone(), pos));
                }
                at += len + 1;
            }
            let mut d = div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 340.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(ui::t!("bookmarks_type_name_add_click")))
                .child(div().flex().flex_row().gap_2().items_center()
                    .child(div().flex_1().px_2().py_1().rounded_sm()
                        .border_1().border_color(crate::dk::lc(0x1B6E3C)).bg(crate::dk::lc(0xFFFFFF))
                        .text_size(px(us * 12.5)).whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(t)))
                    .child(div().id("bm-add").px_2p5().py_1().rounded_sm()
                        .border_1().border_color(crate::dk::lc(0x1B6E3C)).text_color(crate::dk::lc(0x1B6E3C))
                        .text_size(px(us * 11.5)).cursor_pointer()
                        .hover(|s| s.bg(crate::dk::lc(0xEAF5EE)))
                        .child(ui::t!("add_enter"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.bm_add();
                            cx.notify()
                        }))));
            if items.is_empty() {
                d = d.child(div().text_size(px(us * 11.5)).text_color(crate::dk::lc(0x66707A))
                    .child(ui::t!("no_bookmarks_yet")));
            }
            for (i, (name, b0)) in items.into_iter().enumerate() {
                let name2 = name.clone();
                d = d.child(div().flex().flex_row().items_center().gap_2()
                    .child(div()
                        .id(SharedString::from(format!("bm-{i}")))
                        .flex_1().px_2().py_0p5().rounded_sm()
                        .text_size(px(us * 12.5)).cursor_pointer()
                        .hover(|s| s.bg(crate::dk::lc(0xEAF2F7)))
                        .child(SharedString::from(name.clone()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.switch_target(Target::Body);
                            this.ed.move_to(b0, false);
                            this.follow_caret();
                            this.status = ui::tf!("jumped_bookmark", name).into();
                            cx.notify()
                        })))
                    .child(div()
                        .id(SharedString::from(format!("bmx-{i}")))
                        .px_1p5().py_0p5().rounded_sm()
                        .text_size(px(us * 11.5)).text_color(crate::dk::lc(0x9AA5AE)).cursor_pointer()
                        .hover(|s| s.bg(crate::dk::lc(0xF6E5E2)).text_color(crate::dk::lc(0xC0392B)))
                        .child("✕")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.doc.remove_bookmark(&name2);
                            this.dirty = true;
                            this.status = ui::t!("bookmark_removed").into();
                            cx.notify()
                        }))));
            }
            Some(d)
        };

        // バージョン履歴のパネル(控えの一覧。押すと名無しの複製で開く)
        let hist_panel = if !self.hist_open {
            None
        } else {
            let items = self.versions();
            let mut d = div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 360.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(ui::t!("version_history_copy_per")));
            if items.is_empty() {
                d = d.child(div().text_size(px(us * 11.5)).text_color(crate::dk::lc(0x66707A))
                    .child(ui::t!("no_copies_yet_overwrite")));
            }
            for (i, (disp, q)) in items.into_iter().enumerate() {
                d = d.child(div()
                    .id(SharedString::from(format!("hist-{i}")))
                    .px_2().py_0p5().rounded_sm()
                    .text_size(px(us * 12.5)).cursor_pointer()
                    .hover(|s| s.bg(crate::dk::lc(0xEAF2F7)))
                    .child(SharedString::from(disp))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_version(&q);
                        cx.notify()
                    })));
            }
            Some(d)
        };

        // チャットのパネル(申し送り帳の最近の行+入力欄)
        let chat_panel = if !self.chat_open {
            None
        } else {
            let mut t = self.chat_ed.text().to_string();
            let cur = self.chat_ed.cursor().min(t.len());
            t.insert(cur, '|');
            let lines = self.chat_lines();
            let mut d = div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 420.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(ui::t!("chat_message_file_next")));
            if lines.is_empty() {
                d = d.child(div().text_size(px(us * 11.5)).text_color(crate::dk::lc(0x66707A))
                    .child(ui::t!("no_messages_yet")));
            }
            for l in lines {
                d = d.child(div().text_size(px(us * 12.0))
                    .whitespace_nowrap().overflow_hidden()
                    .child(SharedString::from(l)));
            }
            d = d.child(div().flex().flex_row().gap_2().items_center()
                .child(div().flex_1().px_2().py_1().rounded_sm()
                    .border_1().border_color(crate::dk::lc(0x1B6E3C)).bg(crate::dk::lc(0xFFFFFF))
                    .text_size(px(us * 12.5)).whitespace_nowrap().overflow_hidden()
                    .child(SharedString::from(t)))
                .child(div().id("chat-send").px_2p5().py_1().rounded_sm()
                    .border_1().border_color(crate::dk::lc(0x1B6E3C)).text_color(crate::dk::lc(0x1B6E3C))
                    .text_size(px(us * 11.5)).cursor_pointer()
                    .hover(|s| s.bg(crate::dk::lc(0xEAF5EE)))
                    .child(ui::t!("send_enter"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.chat_send();
                        cx.notify()
                    }))));
            Some(d)
        };

        // パスワードのパネル(伏せ字)。**開くときだけ出ます** —
        // 暗号化を掛けるボタンは 2026-08-18 に外しました
        let pw_panel = if !self.pw_open {
            None
        } else {
            let text = self.pw_ed.text();
            let before = text[..self.pw_ed.cursor().min(text.len())].chars().count();
            let total = text.chars().count();
            let masked = format!(
                "{}|{}",
                "●".repeat(before),
                "●".repeat(total - before)
            );
            let title = if self.pw_unprotect { ui::t!("unprotect_document") } else { ui::t!("password_document_encrypted") };
            Some(div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 380.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(SharedString::from(title.to_string())))
                .child(div().px_2().py_1().rounded_sm()
                    .border_1().border_color(crate::dk::lc(0x1B6E3C)).bg(crate::dk::lc(0xFFFFFF))
                    .text_size(px(us * 12.5)).whitespace_nowrap().overflow_hidden()
                    .child(SharedString::from(masked)))
                .child(div().text_size(px(us * 10.5)).text_color(crate::dk::lc(0x66707A))
                    .child(if self.pw_unprotect { self.status.clone() } else { SharedString::from(ui::t!("scheme_ecma_376_agile").to_string()) })))
        };

        // URL のパネル(JS なしの閲覧の入口)
        let url_panel = if !self.url_open {
            None
        } else {
            let mut t = self.url_ed.text().to_string();
            let cur = self.url_ed.cursor().min(t.len());
            t.insert(cur, '|');
            Some(div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 460.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(ui::t!("open_url_enter_fetches")))
                .child(div().px_2().py_1().rounded_sm()
                    .border_1().border_color(crate::dk::lc(0x1B6E3C)).bg(crate::dk::lc(0xFFFFFF))
                    .text_size(px(us * 12.5)).whitespace_nowrap().overflow_hidden()
                    .child(SharedString::from(t))))
        };

        // 記入のパネル(HTML の form。欄を押して打ち、送信で送る)
        let fm_panel = if !self.fm_open || self.html_forms.is_empty() {
            None
        } else {
            let fm = self.html_forms[0].clone();
            let mut d = div().absolute().occlude().right(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 340.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(ui::t!("fill_click_field_type")));
            for (i, f) in fm.fields.iter().enumerate() {
                if f.hidden {
                    continue;
                }
                let editing = self.fm_field == Some(i);
                let shown = if editing {
                    let mut t = self.fm_ed.text().to_string();
                    let cur = self.fm_ed.cursor().min(t.len());
                    t.insert(cur, '|');
                    t
                } else {
                    f.value.clone()
                };
                let hint = if f.options.is_empty() {
                    String::new()
                } else {
                    format!("({})", f.options.join(" / "))
                };
                let val = f.value.clone();
                d = d.child(div().flex().flex_row().items_center().gap_2()
                    .child(div().w(px(us * 90.0)).text_size(px(us * 11.5))
                        .text_color(crate::dk::lc(0x66707A))
                        .whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(format!("{}{hint}", f.name))))
                    .child(div()
                        .id(SharedString::from(format!("fm-{i}")))
                        .flex_1().px_2().py_0p5().rounded_sm()
                        .border_1()
                        .border_color(if editing { crate::dk::lc(0x1B6E3C) } else { crate::dk::lc(0xC6CDD3) })
                        .bg(crate::dk::lc(0xFFFFFF))
                        .text_size(px(us * 12.5)).cursor_pointer()
                        .whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(shown))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.fm_ed = Editor::new(&val);
                            this.fm_field = Some(i);
                            cx.notify()
                        }))));
            }
            d = d.child(div().flex().flex_row().gap_2()
                .child(div().id("fm-send").px_3().py_1().rounded_sm()
                    .border_1().border_color(crate::dk::lc(0x1B6E3C)).text_color(crate::dk::lc(0x1B6E3C))
                    .text_size(px(us * 12.0)).cursor_pointer()
                    .hover(|st| st.bg(crate::dk::lc(0xEAF5EE)))
                    .child(ui::tf!("submit", fm.method.to_uppercase(), fm.action))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.fm_submit(cx);
                        cx.notify()
                    }))));
            Some(d)
        };

        // 左パネル(本家のナビゲーション)。見出し / コメント / 検索
        let nav_panel = if !self.nav_open {
            Some(self.lp_frame(cx, &self.rp_look(dk), None))
        } else {
            let look_lp = self.rp_look(dk);
            let mut d = div()
                .flex_1().min_w(px(us * 0.0)).overflow_hidden()
                .flex().flex_col().gap_1();
            // **面の切り替えは外側の柱へ移した**(発注者 2026-08-15
            // 「左右のパネルの外側にアイコンをおいて操作を変更できるように」)。
            // 前は上に文字のタブが4つ並んでいて、その分だけ中身が狭かった。
            // The left panel is picked by `nav_tab`: headings, comments, find.
            match self.nav_tab {
                // Headings: Beginning of document, then the headings (src/leftpanel.rs)
                0 => {
                    d = d.child(self.lp_nav_body(cx, &look_lp));
                }
                // コメント(押すとその段落へ飛ぶ)
                1 => {
                    let mut items: Vec<(usize, String, String, usize, String, String)> = Vec::new();
                    let mut at = 0usize;
                    for (pi, p) in self.doc.paragraphs().enumerate() {
                        let len: usize = p.runs.iter().map(|r| r.text.len()).sum();
                        // The commented text, as Euro-Office quotes it: here the start of the paragraph
                        let quote: String = p.runs.iter().flat_map(|r| r.text.chars()).take(24).collect();
                        for c in &p.comments {
                            items.push((pi, c.author.clone(), c.text.clone(), at, quote.clone(),
                                ui::comment_date(c.date.as_deref().unwrap_or(""))));
                        }
                        at += len + 1;
                    }
                    let c = look_lp.c;
                    // Euro-Office's "Add comment to document" button heads the list
                    d = d.child(div().id("lp-add-comment").h(px(us * 22.0)).px(px(us * 10.0)).flex().items_center().justify_center()
                        .border_1().border_color(c.control_border).rounded(px(2.0)).text_size(px(us * 11.0)).text_color(c.text)
                        .cursor_pointer().hover(move |s| s.bg(c.hover)).child(ui::t!("lp_add_comment_doc"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.run_cmd("comment", cx);
                            cx.notify()
                        })));
                    if items.is_empty() {
                        d = d.child(div().mt(px(us * 6.0)).text_size(px(us * 11.0)).text_color(c.text2)
                            .child(ui::t!("lp_no_comments")));
                    }
                    for (i, (_, who, text, byte, quote, date)) in items.into_iter().take(30).enumerate() {
                        let b = byte;
                        // A comment is a card as Euro-Office draws it: the round initial and the
                        // author, the quoted text with a bar, then the comment
                        let initial: String = who.chars().next().map(|ch| ch.to_uppercase().collect()).unwrap_or_default();
                        let mut head = div().flex().flex_row().items_center().gap(px(us * 8.0));
                        if !who.is_empty() {
                            head = head
                                .child(div().w(px(us * 28.0)).h(px(us * 28.0)).flex_none().rounded_full().bg(rgb(0xA07FE3))
                                    .flex().items_center().justify_center().text_size(px(us * 13.0)).font_weight(gpui::FontWeight::BOLD)
                                    .text_color(gpui::white()).child(SharedString::from(initial)))
                                .child(div().flex().flex_col()
                                    .child(div().text_size(px(us * 12.0)).font_weight(gpui::FontWeight::BOLD).text_color(c.text)
                                        .child(SharedString::from(who)))
                                    .children((!date.is_empty()).then(|| div().text_size(px(us * 10.0)).text_color(c.text3)
                                        .child(SharedString::from(date.clone())))));
                        } else if !date.is_empty() {
                            head = head.child(div().text_size(px(us * 10.0)).text_color(c.text3)
                                .child(SharedString::from(date)));
                        }
                        d = d.child(div()
                            .id(SharedString::from(format!("navc-{i}")))
                            .mt(px(us * 6.0)).px(px(us * 8.0)).py(px(us * 8.0)).rounded(px(us * 4.0)).cursor_pointer()
                            .hover(move |st| st.bg(c.hover))
                            .flex().flex_col().gap(px(us * 6.0))
                            .child(head)
                            .child(div().pl(px(us * 6.0)).border_l_1().border_color(c.control_border).text_size(px(us * 12.0))
                                .italic().text_color(c.text2).child(SharedString::from(quote)))
                            .child(div().text_size(px(us * 12.0)).text_color(c.text)
                                .child(SharedString::from(text)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.switch_target(Target::Body);
                                this.ed.move_to(b.min(this.ed.text().len()), false);
                                this.follow_caret();
                                cx.notify()
                            })));
                    }
                }
                // Find and replace, as Euro-Office's search panel (src/leftpanel.rs)
                _ => {
                    d = d.child(self.lp_find_body(cx, &look_lp));
                }
            }
            let title = match self.nav_tab {
                0 => ui::t!("lp_headings"),
                1 => ui::t!("lp_comments"),
                _ => ui::t!("lp_find_replace"),
            };
            Some(self.lp_frame(cx, &look_lp, Some((title, d.into_any_element()))))
        };

        // 右パネル(本家の設定パネル)。**いる場所の設定を、その場で直す**
        let rp_panel = if !self.rp_open {
            None
        } else {
            let (pi, _) = self.cursor_para();
            let para = self.doc.paragraphs().nth(pi).cloned();
            let head = |t: &'static str| {
                div().text_size(px(us * 11.0)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83)).mt_1().child(t)
            };
            // 小さなボタン(押すと run_cmd。入っていれば色が付く)
            // 見出しは**訳したもの**を受ける。訳をこの中でやらないのは、鍵の走査が
            // ソースを字句で読むから — `ui::t!(…)` は呼ぶ側に残す(calc と同じ作法)。
            // 註の書き方にも同じ罠がある: 括弧の中を**引用符つきで**書くと走査は
            // ここも鍵と数える(それで「…」が対訳表に紛れ込んだ 2026-08-10)
            let btn = |this: &Writer, id: &'static str, label: SharedString| {
                let on = this.toggled(id);
                div().id(SharedString::from(format!("rp-{id}")))
                    .px_2().py_0p5().rounded_sm().cursor_pointer()
                    .border_1()
                    .border_color(if on { th_btn } else { th_cmd_border })
                    .bg(if on { th_btn_hover } else { gpui::transparent_black().into() })
                    .text_size(px(us * 11.5))
                    .text_color(if on { th_btn } else { th_top_fg })
                    .hover(move |st| st.bg(th_btn_hover))
                    .child(label)
            };
            let row = || div().flex().flex_row().flex_wrap().gap_1();
            // 左と同じく**場所を取る**(重ねない)。巻けるようにもする —
            // 表の面が足された分、230px の幅では下が切れる
            let face = self.rp_tab;
            // **どの枝が組んだか**を控える(値を読んだだけでは分からない)
            self.rp_drawn.set(9);
            let return_rp;
            let mut d = div().id("rp-panel")
                .flex_1().min_w(px(us * 0.0)).h_full().overflow_y_scroll()
                .p_2()
                .flex().flex_col().gap_1()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(match face {
                        2 => ui::t!("styles_edit_template"),
                        3 => ui::t!("files_what_folder"),
                        _ => ui::t!("settings_adjust_where_cursor"),
                    }));
            if face == 2 {
                self.rp_drawn.set(2);
            // **スタイルの面**(2026-08-16。ネイティブ文書だけ)。
            // いまの段落が着ているスタイルと、テンプレートの一覧を出す。
            // 押すと着替え、直すとテンプレートが変わって**同じスタイルの所が
            // 一度に変わる** — ライブ合成の効き目がここに出る
                // **The format in use** is the first row: it is the one place that says
                // which format the look of this document comes from, and it changes it
                let look_fmt = self.rp_look(dk);
                d = d.child(self.fmt_row(cx, &look_fmt, true));
                let wearing = para
                    .as_ref()
                    .and_then(|p| {
                        p.style_id.clone().or_else(|| {
                            typeset::theme::Theme::role_name(p.style).map(|s| s.to_string())
                        })
                    })
                    .unwrap_or_else(|| ui::t!("body").to_string());
                d = d.child(div().text_size(px(us * 11.0)).text_color(th_status).child(
                    SharedString::from(ui::tf!("paragraph", wearing.clone())),
                ));
                // 役割のスタイル(段落そのものの意味)は先に、名前つきは後に
                let mut names: Vec<String> =
                    // **テンプレートのスタイル名。** 文書の形式の値なので日本語のまま
                    // です(engine の role_name() と揃えます)
                    ["本文", "表題", "見出し1", "見出し2", "見出し3", "見出し4", "見出し5", "引用"]
                    .iter()
                    .map(|s| s.to_string())
                    .collect();
                for s in &self.tmpl.styles {
                    if !names.contains(&s.name) {
                        names.push(s.name.clone());
                    }
                }
                let mut r = row();
                // **外す道**(2026-08-17)。見た目のボタンは一覧へ案内するので、
                // ここに「なし」が無いと外せません
                r = r.child(
                    div()
                        .id("rp-st-none")
                        .px_2().py_0p5().rounded_sm().cursor_pointer()
                        .border_1().border_color(th_cmd_border)
                        .text_size(px(us * 11.5)).text_color(th_status)
                        .hover(move |st| st.bg(th_btn_hover))
                        .child(SharedString::from(ui::t!("none").to_string()))
                        .on_click(cx.listener(|t, _, _, cx| {
                            t.strip_style();
                            cx.notify()
                        })),
                );
                for name in names {
                    let on = name == wearing;
                    let n2 = name.clone();
                    r = r.child(
                        div()
                            .id(SharedString::from(format!("rp-st-{name}")))
                            .px_2().py_0p5().rounded_sm().cursor_pointer()
                            .border_1()
                            .border_color(if on { th_btn } else { th_cmd_border })
                            .bg(if on { th_btn_hover } else { gpui::transparent_black().into() })
                            .text_size(px(us * 11.5))
                            .text_color(if on { th_btn } else { th_top_fg })
                            .hover(move |st| st.bg(th_btn_hover))
                            .child(SharedString::from(name.clone()))
                            .on_click(cx.listener(move |t, _, _, cx| {
                                t.wear_style(&n2);
                                cx.notify()
                            })),
                    );
                }
                d = d.child(r);
                // 字を選んでいれば、その字が着ている文字スタイルも出す
                if let Some(cs) = self.selected_char_style() {
                    d = d.child(div().text_size(px(us * 11.0)).text_color(th_status).child(
                        SharedString::from(ui::tf!("selected_text_style", cs)),
                    ));
                }
                // **新しく作る・名前を変える**(2026-09-02)。作った物は
                // テンプレートに入り、名前を変えると本文の名指しも変わる
                d = d.child(row()
                    .child(btn(self, "st-new", ui::t!("new_style").into()).on_click(
                        cx.listener(|t, _, _, cx| { t.style_new_start(); cx.notify() })))
                    .child(btn(self, "st-rename", ui::t!("rename").into()).on_click(
                        cx.listener(|t, _, _, cx| { t.style_rename_start(); cx.notify() }))));
                // いま着ているスタイルの中身(テンプレートが持っている値)。
                // **直すとテンプレートに書かれる**(2026-09-02 発注者「書く処理を
                // 実装する」)。定義がまだ無いスタイルも、直せば節ができる
                let def = self.tmpl.style(&wearing).cloned().unwrap_or_default();
                let mut w: Vec<String> = Vec::new();
                if let Some(s) = def.size_pt {
                    w.push(ui::tf!("size_pt_2", s.to_string()).to_string());
                }
                if let Some(f) = &def.font {
                    w.push(ui::tf!("typeface", f.clone()).to_string());
                }
                if def.bold {
                    w.push(ui::t!("bold").to_string());
                }
                if def.italic {
                    w.push(ui::t!("italic").to_string());
                }
                if def.underline {
                    w.push(ui::t!("underline").to_string());
                }
                if let Some(c) = &def.color {
                    w.push(ui::tf!("colour", c.clone()).to_string());
                }
                if let Some(a) = def.align {
                    w.push(match a {
                        typeset::Align::Left => ui::t!("left"),
                        typeset::Align::Center => ui::t!("centered"),
                        typeset::Align::Right => ui::t!("right"),
                        _ => ui::t!("justify"),
                    }.to_string());
                }
                if let Some(l) = def.line_spacing {
                    w.push(format!("{} {l}", ui::t!("line_spacing")));
                }
                if def.space_after_pt != 0.0 {
                    w.push(format!("{} {}pt", ui::t!("space_after"), def.space_after_pt));
                }
                d = d.child(head(ui::t!("what_style_holds")));
                d = d.child(div().text_size(px(us * 11.0)).text_color(th_status).child(
                    SharedString::from(if w.is_empty() {
                        ui::t!("document_default").to_string()
                    } else {
                        w.join("・")
                    }),
                ));
                d = d.child(row()
                    .child(btn(self, "st-bigger", ui::t!("larger_text").into()).on_click(
                        cx.listener(|t, _, _, cx| { t.tweak_style(1); cx.notify() })))
                    .child(btn(self, "st-smaller", ui::t!("smaller_text").into()).on_click(
                        cx.listener(|t, _, _, cx| { t.tweak_style(-1); cx.notify() }))));
                let flag = |id: &'static str, label: SharedString, on: bool| {
                    div().id(SharedString::from(format!("rp-{id}")))
                        .px_2().py_0p5().rounded_sm().cursor_pointer()
                        .border_1()
                        .border_color(if on { th_btn } else { th_cmd_border })
                        .bg(if on { th_btn_hover } else { gpui::transparent_black().into() })
                        .text_size(px(us * 11.5))
                        .text_color(if on { th_btn } else { th_top_fg })
                        .hover(move |st| st.bg(th_btn_hover))
                        .child(label)
                };
                d = d.child(row()
                    .child(flag("st-bold", ui::t!("bold").into(), def.bold).on_click(
                        cx.listener(|t, _, _, cx| { t.toggle_style_flag("bold"); cx.notify() })))
                    .child(flag("st-italic", ui::t!("italic").into(), def.italic).on_click(
                        cx.listener(|t, _, _, cx| { t.toggle_style_flag("italic"); cx.notify() })))
                    .child(flag("st-underline", ui::t!("underline").into(), def.underline).on_click(
                        cx.listener(|t, _, _, cx| { t.toggle_style_flag("underline"); cx.notify() }))));
                d = d.child(head(ui::t!("alignment")));
                d = d.child(row()
                    .child(flag("st-left", ui::t!("left").into(), def.align == Some(typeset::Align::Left)).on_click(
                        cx.listener(|t, _, _, cx| { t.set_style_align(typeset::Align::Left); cx.notify() })))
                    .child(flag("st-center", ui::t!("centered").into(), def.align == Some(typeset::Align::Center)).on_click(
                        cx.listener(|t, _, _, cx| { t.set_style_align(typeset::Align::Center); cx.notify() })))
                    .child(flag("st-right", ui::t!("right").into(), def.align == Some(typeset::Align::Right)).on_click(
                        cx.listener(|t, _, _, cx| { t.set_style_align(typeset::Align::Right); cx.notify() })))
                    .child(flag("st-justify", ui::t!("justify").into(), def.align == Some(typeset::Align::Justify)).on_click(
                        cx.listener(|t, _, _, cx| { t.set_style_align(typeset::Align::Justify); cx.notify() }))));
                d = d.child(row()
                    .child(btn(self, "st-ls-wider", ui::t!("line_spacing_wider").into()).on_click(
                        cx.listener(|t, _, _, cx| { t.tweak_style_line_spacing(1); cx.notify() })))
                    .child(btn(self, "st-ls-narrower", ui::t!("line_spacing_narrower").into()).on_click(
                        cx.listener(|t, _, _, cx| { t.tweak_style_line_spacing(-1); cx.notify() })))
                    .child(btn(self, "st-sa-more", ui::t!("space_after_more").into()).on_click(
                        cx.listener(|t, _, _, cx| { t.tweak_style_space_after(1); cx.notify() })))
                    .child(btn(self, "st-sa-less", ui::t!("space_after_less").into()).on_click(
                        cx.listener(|t, _, _, cx| { t.tweak_style_space_after(-1); cx.notify() }))));
                d = d.child(div().text_size(px(us * 11.0)).text_color(th_status)
                    .child(ui::t!("editing_changes_template_every")));
                let look_rp = self.rp_look(dk);
                let rail_div = self.rp_rail(cx, &look_rp, None);
                return_rp = Some(self.rp_frame(&look_rp, d.into_any_element(), rail_div, false));
            } else if face == 3 {
                // **フォルダの中身**(2026-08-19 発注者)。選ぶと開きます。
                // 種類はファイルの名前で決まります(二重の拡張子)
                self.rp_drawn.set(3);
                // **一覧は ui::filelist の1本**(統合の段7)。表の画面と同じ姿。
                // 押したときの行き先だけがアプリの物
                let look = ui::filelist::Look {
                    fg: th_top_fg, dim: th_status, hover: th_btn_hover, scale: us,
                };
                let dir = self.folder();
                d = d.child(ui::filelist::header(&look, dir.as_deref()));
                if let Some(dir) = dir.as_deref() {
                    // **上のフォルダへ戻れます**(2026-08-26)。
                    // 中へ入れても戻れないと、一方通行です
                    if let Some(top) = ui::filelist::up_row(&look, dir) {
                        let parent = dir.parent().map(|p| p.to_path_buf());
                        d = d.child(top.on_click(cx.listener(move |t, _, _, cx| {
                            if let Some(parent) = parent.clone() {
                                t.show_folder(parent);
                            }
                            cx.notify()
                        })));
                    }
                    // **作る道**(2026-08-26 発注者「ファイルマネージャと
                    // 同じ機能をもっていないといけない」)
                    d = d.child(
                        div().flex().flex_row().gap_1().pb_1()
                            .child(ui::filelist::make_button(&look, "folder",
                                ui::t!("folder").into())
                                .on_click(cx.listener(|t, _, _, cx| {
                                    t.fl_start(crate::FlJob::NewFolder);
                                    cx.notify()
                                })))
                            .child(ui::filelist::make_button(&look, "doc",
                                ui::t!("document").into())
                                .on_click(cx.listener(|t, _, _, cx| {
                                    t.fl_start(crate::FlJob::NewDoc);
                                    cx.notify()
                                })))
                            .children(self.embedded.then(|| {
                                let to = dir.to_path_buf();
                                ui::filelist::server_button(&look).on_click(cx.listener(move |t, _, _, cx| {
                                    t.server_ask = Some(ui::serverdlg::Ask::Get(to.clone()));
                                    cx.notify()
                                }))
                            })),
                    );
                    // **木の根を、いま見ているフォルダに同期**(2026-08-31
                    // 発注者「IDE にあるものと同じでいい」)。フォルダを
                    // 替えたら展開は根ごと捨てる
                    if self.fl_tree.root() != dir {
                        self.fl_tree.set_root(dir);
                    }
                    let (rows, rest) =
                        self.fl_tree.rows_capped(ui::filelist::LIST_CAP);
                    if rows.is_empty() {
                        d = d.child(ui::filelist::empty(&look));
                    }
                    for (i, r) in rows.into_iter().enumerate() {
                        let e = r.entry.clone();
                        let can_open = e.kind.can_open();
                        let is_a_table = e.kind.is_sheet();
                        let path = e.path.clone();
                        // **フォルダはその場で開閉**(IDE の木)。中へ入る
                        // のではなく、字下げして下に出す。改名と削除の絵は
                        // ファイルと同じに付ける
                        if e.kind == ui::folder::Kind::Folder {
                            let on = self.fl_tree.selected.as_deref() == Some(e.path.as_path());
                            let line = ui::filelist::tree_row(&look, i, &r, on)
                                .on_click(cx.listener(move |t, _, _, cx| {
                                    t.fl_focus = true; // 行を押したら焦点はパネル
                                    t.fl_tree.toggle(&path);
                                    t.fl_tree.selected = Some(path.clone());
                                    cx.notify()
                                }));
                            let path2 = e.path.clone();
                            let path3 = e.path.clone();
                            let line = if self.embedded {
                                ui::filelist::on_right(line, e.path.clone(), cx, |t: &mut Writer, a| t.server_ask = Some(a))
                            } else {
                                line
                            };
                            d = d.child(
                                div().flex().flex_row().items_center().gap_1()
                                    .child(div().flex_1().min_w(px(0.0)).child(line))
                                    .child(ui::filelist::row_button(&look, i, "ren",
                                        ui::t!("rename").into())
                                        .on_click(cx.listener(move |t, _, _, cx| {
                                            t.fl_start(crate::FlJob::Rename(path2.clone()));
                                            cx.notify()
                                        })))
                                    .child(ui::filelist::row_button(&look, i, "del",
                                        ui::t!("erase").into())
                                        .on_click(cx.listener(move |t, _, _, cx| {
                                            t.fl_start(crate::FlJob::Delete(path3.clone()));
                                            cx.notify()
                                        }))),
                            );
                            continue;
                        }
                        let current = self.path.as_deref() == Some(e.path.as_path())
                            || self.fl_tree.selected.as_deref() == Some(e.path.as_path());
                        let mut line = ui::filelist::tree_row(&look, i, &r, current);
                        line = line.on_click(cx.listener(move |t, _, _, cx| {
                            t.fl_focus = true; // 行を押したら焦点はパネル
                            t.fl_tree.selected = Some(path.clone());
                            t.remember_folder();
                            if !can_open {
                                // A kind this app cannot open: only known harmless kinds (see
                                // ui::outside_kind_allowed) go to the OS association; anything
                                // else opens the folder that holds the file. Not `open_for_edit`,
                                // which falls through to the writer next to the app.
                                t.status = ui::open_listed_file(&path).into();
                                cx.notify();
                                return;
                            }
                            // **埋め込みなら種類を問わず aiseed-office に頼む**(段1)
                            if t.embedded || is_a_table {
                                t.open_request = Some(path.clone());
                            } else {
                                t.open_in_tab(path.clone());
                            }
                            cx.notify()
                        }));
                        let path2 = e.path.clone();
                        let path3 = e.path.clone();
                        let line = if self.embedded {
                            ui::filelist::on_right(line, e.path.clone(), cx, |t: &mut Writer, a| t.server_ask = Some(a))
                        } else {
                            line
                        };
                        d = d.child(
                            div().flex().flex_row().items_center().gap_1()
                                .child(div().flex_1().min_w(px(0.0)).child(line))
                                .child(ui::filelist::row_button(&look, i, "ren",
                                    // **名前を変える釦**。リボンの「名前」
                                    // (defname)とは別の意味です
                                    ui::t!("rename").into())
                                    .on_click(cx.listener(move |t, _, _, cx| {
                                        t.fl_start(crate::FlJob::Rename(path2.clone()));
                                        cx.notify()
                                    })))
                                .child(ui::filelist::row_button(&look, i, "del",
                                    ui::t!("erase").into())
                                    .on_click(cx.listener(move |t, _, _, cx| {
                                        t.fl_start(crate::FlJob::Delete(path3.clone()));
                                        cx.notify()
                                    }))),
                        );
                    }
                    // **切った分は言います**(2026-08-26)。黙って落とすと、
                    // あるはずのファイルが無いように見えます
                    if let Some(note_div) = ui::filelist::rest_note(&look, rest) {
                        d = d.child(note_div);
                    }
                }
                let look_rp = self.rp_look(dk);
                let rail_div = self.rp_rail(cx, &look_rp, None);
                return_rp = Some(self.rp_frame(&look_rp, d.into_any_element(), rail_div, self.fl_focus));
            } else {
                return_rp = Some(self.rp_selection_panel(dk, cx));
            }
            return_rp
        };

        // リンクのパネル(押すと辿る。公開 Web も見える — JS は実行しない)
        let lk_panel = if !self.lk_open || self.html_links.is_empty() {
            None
        } else {
            let mut d = div().absolute().occlude().right(px(us * 16.0)).bottom(px(us * 8.0)).w(px(us * 340.0))
                .max_h(px(us * 300.0)).overflow_hidden()
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_1()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(SharedString::from(ui::tf!("links_click_follow_esc", self.html_links.len()))));
            for (i, (href, text)) in self.html_links.iter().take(16).enumerate() {
                let href2 = href.clone();
                d = d.child(div()
                    .id(SharedString::from(format!("lk-{i}")))
                    .px_2().py_0p5().rounded_sm().cursor_pointer()
                    .text_size(px(us * 12.0)).text_color(crate::dk::lc(0x165E83))
                    .whitespace_nowrap().overflow_hidden()
                    .hover(|st| st.bg(crate::dk::lc(0xEAF2F7)))
                    .child(SharedString::from(text.clone()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.follow_link(href2.clone(), cx);
                        cx.notify()
                    })));
            }
            if self.html_links.len() > 16 {
                d = d.child(div().text_size(px(us * 10.5)).text_color(crate::dk::lc(0x66707A))
                    .child(SharedString::from(ui::tf!("more_not_shown", self.html_links.len() - 16))));
            }
            Some(d)
        };

        // 記入欄の選択肢を聞くパネル
        let sd_panel = if !self.sd_open {
            None
        } else {
            let mut t = self.sd_ed.text().to_string();
            let cur = self.sd_ed.cursor().min(t.len());
            t.insert(cur, '|');
            Some(div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 400.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(SharedString::from(if self.sd_naming {
                        ui::t!("field_name_type_press").to_string()
                    } else {
                        ui::tf!("choices_comma_separated_enter", self.sd_kind.label())
                    })))
                .child(div().px_2().py_1().rounded_sm()
                    .border_1().border_color(crate::dk::lc(0x1B6E3C)).bg(crate::dk::lc(0xFFFFFF))
                    .text_size(px(us * 12.5)).whitespace_nowrap().overflow_hidden()
                    .child(SharedString::from(t))))
        };

        // ルビのパネル(読みの入力)
        let rb_panel = if !self.rb_open {
            None
        } else {
            let mut t = self.rb_ed.text().to_string();
            let cur = self.rb_ed.cursor().min(t.len());
            t.insert(cur, '|');
            Some(div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 360.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(ui::t!("ruby_type_reading_press_enter")))
                .child(div().px_2().py_1().rounded_sm()
                    .border_1().border_color(crate::dk::lc(0x1B6E3C)).bg(crate::dk::lc(0xFFFFFF))
                    .text_size(px(us * 12.5)).whitespace_nowrap().overflow_hidden()
                    .child(SharedString::from(t))))
        };

        // 数式のパネル(LaTeX を打つ)。**組むのはエンジン(typst + mitex)**。
        // 打った原文は絵と一緒に残る
        let eq_panel = if !self.eq_open {
            None
        } else {
            let mut t = self.eq_ed.text().to_string();
            let cur = self.eq_ed.cursor().min(t.len());
            t.insert(cur, '|');
            Some(div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 460.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(ui::t!("equation_type_latex_press")))
                .child(div().px_2().py_1().rounded_sm()
                    .border_1().border_color(crate::dk::lc(0x1B6E3C)).bg(crate::dk::lc(0xFFFFFF))
                    .text_size(px(us * 12.5)).whitespace_nowrap().overflow_hidden()
                    .child(SharedString::from(t)))
                .child(div().text_size(px(us * 10.5)).text_color(crate::dk::lc(0x60707C))
                    .child(ui::t!("e_g_frac_sqrt"))))
        };

        // 相互参照のパネル(しおり一覧 → 文字/ページを挿す。更新もここ)
        let xr_panel = if !self.xr_open {
            None
        } else {
            let names: Vec<String> = self.doc.bookmark_names();
            let mut d = div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 360.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().flex().flex_row().items_center()
                    .child(div().flex_1().text_size(px(us * 11.5))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(crate::dk::lc(0x165E83))
                        .child(ui::t!("cross_reference_insert_bookmarks")))
                    .child(div().id("xr-refresh").px_2().py_0p5().rounded_sm()
                        .border_1().border_color(crate::dk::lc(0x1B6E3C)).text_color(crate::dk::lc(0x1B6E3C))
                        .text_size(px(us * 11.0)).cursor_pointer()
                        .hover(|s| s.bg(crate::dk::lc(0xEAF5EE)))
                        .child(ui::t!("update_references"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.refresh_refs();
                            cx.notify()
                        }))));
            if names.is_empty() {
                d = d.child(div().text_size(px(us * 11.5)).text_color(crate::dk::lc(0x66707A))
                    .child(ui::t!("no_bookmarks_add_them")));
            }
            for (i, name) in names.into_iter().enumerate() {
                let n1 = name.clone();
                let n2 = name.clone();
                d = d.child(div().flex().flex_row().items_center().gap_2()
                    .child(div().flex_1().text_size(px(us * 12.5))
                        .whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(name)))
                    .child(div().id(SharedString::from(format!("xrt-{i}")))
                        .px_2().py_0p5().rounded_sm()
                        .border_1().border_color(crate::dk::lc(0x165E83)).text_color(crate::dk::lc(0x165E83))
                        .text_size(px(us * 11.0)).cursor_pointer()
                        .hover(|s| s.bg(crate::dk::lc(0xEAF2F7)))
                        .child(ui::t!("character"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.insert_ref(&n1, false);
                            cx.notify()
                        })))
                    .child(div().id(SharedString::from(format!("xrp-{i}")))
                        .px_2().py_0p5().rounded_sm()
                        .border_1().border_color(crate::dk::lc(0x165E83)).text_color(crate::dk::lc(0x165E83))
                        .text_size(px(us * 11.0)).cursor_pointer()
                        .hover(|s| s.bg(crate::dk::lc(0xEAF2F7)))
                        .child(ui::t!("page_2"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.insert_ref(&n2, true);
                            cx.notify()
                        }))));
            }
            Some(d)
        };

        // フォントの一覧。この機械にある日本語の書体だけ
        // **一覧は3つとも ui::picklist が描きます**(2026-08-20。DESIGN
        // 「リボンのドロップダウンを1つの仕組みにする」の手順2)。
        //
        // 前は3つそれぞれが自前で描いていて、出る場所も左上の決め打ち
        // (left 16 / top 8)でした。押したボタンの真下に出す決め
        // (2026-08-15 発注者)が表の画面にしか効いていませんでした。
        //
        // *置き場も変えます。* この層は編集の面の中にいたので、リボンの
        // 高さぶん下から始まっていました。窓の根へ移して、ボタンの箱
        // (`btn_box`。窓の座標)をそのまま使えるようにします
        // **開いているのは多くて1つ。**鍵をそのまま渡します(2026-08-22)
        // No list open: the next one starts at its top
        if self.open_list.is_none() {
            self.list_scroll.reset();
        }
        let font_panel = (self.open_list == Some("fontname"))
            .then(|| self.draw_list("fontname", cx));
        let size_panel = (self.open_list == Some("fontsize"))
            .then(|| self.draw_list("fontsize", cx));
        let style_panel = (self.open_list == Some("parastyle"))
            .then(|| self.draw_list("parastyle", cx));

        // 記号の一覧。**3つの一覧と同じ仕組み**(ui::picklist)で、マス目の並びで
        // 出します(2026-08-21。前は右上に固定の自前の格子でした)
        let (sym_win, symbol_panel) = self.symbol_panels(dk, cx);
        // **足したら、ここにも足す。** 開くだけ足して描く側を忘れると、
        // 一覧は開いているのに画面に何も出ません(2026-08-25 に実機で
        // 見つけました — 押してもマス目が出ませんでした)
        // 一覧の仕事(作る・名前を変える・消す)の欄(2026-08-26)
        let fl_panel = match &self.fl_job {
            None => None,
            Some(job) => {
                use crate::FlJob as J;
                let erase_at = matches!(job, J::Delete(_));
                let heading = match job {
                    J::NewFolder => ui::t!("name_new_folder_type").to_string(),
                    J::NewDoc => ui::t!("name_new_document_type").to_string(),
                    J::Rename(_) => ui::t!("new_name_type_press").to_string(),
                    J::Delete(p) => ui::tf!("delete_enter_delete_esc_cancel",
                        p.file_name().unwrap_or_default().to_string_lossy().to_string()).to_string(),
                    J::Footnote(_) => ui::t!("footnote_type_note_press_enter").to_string(),
                };
                let mut d = div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 400.0))
                    .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                    .border_1().border_color(crate::dk::lc(0xC6CDD3))
                    .flex().flex_col().gap_2()
                    .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                        .text_color(crate::dk::lc(0x165E83))
                        .child(SharedString::from(heading)));
                if !erase_at {
                    let mut t = self.fl_ed.text().to_string();
                    let cur = self.fl_ed.cursor().min(t.len());
                    t.insert(cur, '|');
                    d = d.child(div().px_2().py_1().rounded_sm()
                        .border_1().border_color(crate::dk::lc(0x1B6E3C)).bg(crate::dk::lc(0xFFFFFF))
                        .text_size(px(us * 12.5)).whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(t)));
                } else {
                    // **ごみ箱には入りません。** そう書いておきます
                    d = d.child(div().text_size(px(us * 10.5)).text_color(crate::dk::lc(0xB00020))
                        .child(ui::t!("not_go_trash_cannot")));
                }
                Some(d)
            }
        };

        // 表の大きさ。**選ぶのではなく打ちます**(2026-08-25 発注者)
        let tbl_panel = if self.open_list == Some("instable") {
            Some(self.table_picker(cx))
        } else if !self.tbl_open {
            None
        } else {
            let mut t = self.tbl_ed.text().to_string();
            let cur = self.tbl_ed.cursor().min(t.len());
            t.insert(cur, '|');
            Some(div().absolute().occlude().left(px(us * 16.0)).top(px(us * 8.0)).w(px(us * 360.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xF7F9FA))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .flex().flex_col().gap_2()
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(crate::dk::lc(0x165E83))
                    .child(ui::t!("table_size_type_rows_columns")))
                .child(div().px_2().py_1().rounded_sm()
                    .border_1().border_color(crate::dk::lc(0x1B6E3C)).bg(crate::dk::lc(0xFFFFFF))
                    .text_size(px(us * 12.5)).whitespace_nowrap().overflow_hidden()
                    .child(SharedString::from(t)))
                .child(div().text_size(px(us * 10.5)).text_color(crate::dk::lc(0x5A6672))
                    .child(ui::t!("table_spans_text_width"))))
        };
        let date_panel = (self.open_list == Some("datetime"))
            .then(|| self.draw_list("datetime", cx));
        let export_panel = (self.open_list == Some("f-export"))
            .then(|| self.draw_list("f-export", cx));
        // 揃え方と保護の種類の一覧も、この置き場で描く(中身は keys.rs)
        let user_font_panel = self
            .open_list
            .filter(|k| {
                k.starts_with("sp-") || matches!(
                    *k,
                    "user-font" | "img-align" | "img-wrapping" | "prot-doc" | "pagebreak" | "casemenu" | "hf-menu" | "pagemargins" | "pageorient" | "insimage" | "pagenum" | "add-text"
                        | "pagesize" | "columns" | "hyphenation" | "line-numbers" | "insshape" | "insshape-2" | "toc"
                        | "review-accept" | "review-reject"
                        | "review-view"
                )
            })
            .map(|k| self.draw_list(k, cx));

        // 校正の指摘
        let proof_panel = if self.proof.is_empty() && self.proof_msg.is_empty() {
            None
        } else {
            // The panel stands in a column that spans the pane, so that it shrinks with a
            // narrow pane (the text beside the pages of an .adoc) and scrolls when its
            // list is taller than the pane, instead of being cut off at the edges
            let mut d = div().id("proof-panel").flex_shrink(1.0).min_w(px(0.0)).max_h_full().overflow_y_scroll()
                .w(px(us * 300.0))
                .p_3().rounded_md().bg(crate::dk::lc(0xFFFFFF))
                .border_1().border_color(crate::dk::lc(0xC6CDD3))
                .child(div().text_size(px(us * 11.5)).font_weight(gpui::FontWeight::BOLD)
                       .text_color(crate::dk::lc(0x165E83))
                       .child(SharedString::from(ui::tf!("proofread", self.proof_msg))))
                .child(div().id("proof-close").absolute().top(px(us * 8.0)).right(px(us * 8.0)).w(px(us * 20.0)).h(px(us * 20.0))
                    .flex().items_center().justify_center().rounded_sm().text_size(px(us * 12.0)).cursor_pointer()
                    .text_color(crate::dk::lc(0x66707A)).hover(|s| s.bg(crate::dk::lc(0xEAF2F7))).child("✕")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.proof_close();
                        cx.notify()
                    })));
            for n in &self.proof {
                let tool = match n.source {
                    ui::check::Source::Dictionary => ui::t!("dictionary"),
                };
                let cand = if n.candidates.is_empty() {
                    ui::t!("no_suggestions").to_string()
                } else {
                    n.candidates.join(" / ")
                };
                d = d.child(div().mt_1p5().text_size(px(us * 11.5))
                    .child(SharedString::from(
                        ui::tf!("from_to_pair", n.found, cand, n.kind.label(), tool))));
            }
            Some(div().absolute().occlude().left(px(us * 16.0)).right(px(us * 16.0)).top(px(us * 16.0)).bottom(px(us * 16.0))
                .flex().flex_row().justify_end().items_end().child(d))
        };

        Panels {
            find_panel, cmt_panel, wm_panel, bm_panel, style_new_panel, hist_panel,
            chat_panel, pw_panel, url_panel, fm_panel, nav_panel, rp_panel,
            lk_panel, sd_panel, rb_panel, eq_panel, xr_panel,
            font_panel, size_panel, style_panel, symbol_panel, sym_win, proof_panel,
            tbl_panel, date_panel, export_panel, fl_panel, user_font_panel,
        }
    }

    /// **一覧の中身**(鍵, 見出し)。鍵で引き当て、見出しを画面に出します。
    pub(crate) fn list_items(&self, kind: &str) -> Vec<(String, String)> {
        match kind {
            // The quick symbols of the Insert symbol menu: the key is the number of the cell,
            // and "more" opens the Symbol window
            "inssymbol" => self
                .sym_quick
                .iter()
                .enumerate()
                .map(|(i, r)| (i.to_string(), char::from_u32(r.code).map(String::from).unwrap_or_default()))
                .chain(std::iter::once(("more".to_string(), ui::t!("more_symbols").to_string())))
                .collect(),
            // **書き出す形。** 文章の節から出せるのは5つです
            // (手引き `docs/ja/commands/ファイル/名前を付けてダウンロード.adoc` の表)。
            // `.adoc` はここに出しません — *保存の側*だからです
            "f-export" => vec![
                ("docx".into(), ui::t!("word_document_docx").to_string()),
                ("dotx".into(), "DOTX".to_string()),
                ("ott".into(), "OTT".to_string()),
                ("html".into(), ui::t!("web_page_html").to_string()),
                ("pdf".into(), ui::t!("pdf_pdf").to_string()),
                // Euro-Office's "Download as" has MD before RTF and TXT
                ("md".into(), ui::t!("markdown_md").to_string()),
                ("text".into(), ui::t!("plain_text_txt").to_string()),
            ],
            // 日付の形。**西暦と和暦**(鍵=出す字そのもの — 訳しません)
            "datetime" => crate::cmds::date_shape(),
            k if k.starts_with("sp-") => self.extra_list_items(k),
            "img-align" | "img-wrapping" | "prot-doc" | "pagebreak" | "hf-menu" | "insimage" | "pagenum" | "add-text" | "pagemargins" | "pageorient" | "pagesize" | "columns"
            | "hyphenation" | "line-numbers" | "insshape" | "insshape-2" | "toc"
            | "review-accept" | "review-reject" | "review-view" | "casemenu" => self.extra_list_items(kind),
            // **この機械の標準の書体**(2026-08-26)。中身は書体の一覧と同じ
            "user-font" => self.list_items("fontname"),
            "fontname" => {
                // **数で切りません**(2026-08-20)。前は先頭 24 件で切っていて、
                // 25 件目からは選べませんでした。代わりに絞り込みを付けます
                let q = self.font_filter.as_ref().map(|e| e.text().to_string()).unwrap_or_default();
                // **画面の言語の字が組める書体だけ**(2026-08-26)。前は
                // 日本語で決め打っていたので、韓国語の画面ではハングルの
                // 出ない書体ばかりが並んでいました
                let script = typeset::font::script_of(ui::language());
                typeset::font::list()
                    .iter()
                    // The list of the screen language's script is shortened to it, but a name that
                    // is typed searches every installed font ("carlito" has no kana)
                    .filter(|f| (q.is_empty() && f.covers(script) || !q.is_empty()) && f.regular)
                    .map(|f| f.name.clone())
                    .filter(|n| q.is_empty() || n.to_lowercase().contains(&q.to_lowercase()))
                    .map(|n| (n.clone(), n))
                    .collect()
            }
            "fontsize" => {
                // 並びは共通の表+この文書の標準(テンプレートの大きさ。既定 10.5)。
                // 前は writer 独自の12個で、+/−(共通の表を辿る)と食い違って
                // いました — 一覧で 10.5 を選べるのに + を押すと 11 に飛びました
                let std = self.doc.size_pt.unwrap_or(typeset::DEFAULT_PT);
                ui::combo::sizes_with(Some(std))
                    .into_iter()
                    .map(|pt| (pt.to_string(), ui::combo::size_label(pt)))
                    .collect()
            }
            // 照合は番号(`set_para_style`)。見出しは訳してよい字です
            _ => (0u8..=5)
                .map(|n| {
                    let label = match n {
                        0 => ui::t!("normal"),
                        1 => ui::t!("heading_1"),
                        2 => ui::t!("heading_2"),
                        3 => ui::t!("heading_3"),
                        4 => ui::t!("heading_4"),
                        _ => ui::t!("heading_5"),
                    };
                    (n.to_string(), label.to_string())
                })
                .collect(),
        }
    }

    /// Euro-Office's table menu: a grid of 10 columns and 8 rows (the cell under the pointer and
    /// the cells above and left of it are lit, the caption says rows x columns), and the entry
    /// for the size dialog
    fn table_picker(&self, cx: &mut gpui::Context<Self>) -> gpui::Div {
        let us = self.ui_scale;
        let c = ui::theme::chrome(ui::theme::is_dark(), ui::theme::App::Doc);
        let (bx, by, _bw, bh) = self.btn_box.borrow().get("instable").copied().unwrap_or((16.0, 8.0, 0.0, 0.0));
        let (hr, hc) = self.tbl_hover;
        let cell = us * 18.0;
        let mut grid = div().flex().flex_col().gap(px(us * 2.0));
        for r in 0..8usize {
            let mut row = div().flex().flex_row().gap(px(us * 2.0));
            for k in 0..10usize {
                let lit = r < hr && k < hc;
                // Euro-Office's DimensionPicker draws on a canvas: --canvas-high-contrast
                // outlines (black, drawn half-covering a pixel so about #7f7f7f on screen),
                // --background-normal fill; lit cells use --background-accent-button with
                // --border-preview-hover.
                let dark = ui::theme::is_dark();
                let rgb = |v: u32| gpui::rgb(v);
                let (edge, edge_lit, fill, fill_lit) = if dark {
                    (rgb(0x999999), rgb(0x757575), rgb(0x333333), rgb(0x486f9e))
                } else {
                    (rgb(0x7f7f7f), rgb(0xcfcfcf), rgb(0xffffff), rgb(0x446995))
                };
                row = row.child(
                    div().id(SharedString::from(format!("tblcell-{r}-{k}")))
                        .w(px(cell)).h(px(cell)).flex_none()
                        .border_1().border_color(if lit { edge_lit } else { edge })
                        .bg(if lit { fill_lit } else { fill })
                        .on_mouse_move(cx.listener(move |t, _, _, cx| {
                            if t.tbl_hover != (r + 1, k + 1) {
                                t.tbl_hover = (r + 1, k + 1);
                                cx.notify();
                            }
                        }))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |t, _, _, cx| {
                            cx.stop_propagation();
                            t.open_list = None;
                            t.table_size = (r + 1, k + 1);
                            t.tbl_hover = (0, 0);
                            t.run_cmd("instable-go", cx);
                            cx.notify();
                        })),
                );
            }
            grid = grid.child(row);
        }
        let caption = if hr > 0 { format!("{} x {}", hc, hr) } else { "0 x 0".to_string() };
        div().absolute().left(px(us * bx)).top(px(us * (by + bh + 2.0)))
            .p(px(us * 8.0)).flex().flex_col().gap(px(us * 6.0))
            .rounded(px(us * 8.0)).bg(c.toolbar).border_1().border_color(c.border).shadow_md()
            .text_size(px(us * 12.0)).text_color(c.text)
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().flex().justify_center().child(caption))
            .child(grid)
            .child(div().id("tbl-custom").h(px(us * 26.0)).flex().items_center().px(px(us * 4.0)).cursor_pointer()
                .hover(move |s| s.bg(c.hover))
                .child(SharedString::from(ui::t!("tb_tbl_custom").to_string()))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|t, _, _, cx| {
                    cx.stop_propagation();
                    t.open_list = None;
                    t.tbl_hover = (0, 0);
                    t.run_cmd("instable", cx);
                    cx.notify();
                })))
    }

    /// **一覧を描く**(手順2)。位置は押したボタンの真下です。
    fn draw_list(
        &self,
        kind: &'static str,
        cx: &mut gpui::Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        if kind == "pagebreak" {
            return self.pagebreak_menu(cx);
        }
        if matches!(kind, "insshape" | "insshape-2") {
            return self.shape_gallery_panel(cx);
        }
        if matches!(kind, "sp-markers" | "sp-numbering" | "sp-multilevels") {
            return self.list_gallery_panel(kind, cx);
        }
        if kind == "toc" {
            return self.toc_gallery_panel(cx);
        }
        if kind == "sp-highlight" {
            return self.highlight_palette(cx);
        }
        if matches!(kind, "sp-fontcolor" | "sp-paracolor" | "sp-pagecolor" | "sp-bdcolour") {
            return self.colour_palette(kind, cx);
        }
        let us = self.ui_scale;
        let mut items = self.list_items(kind);
        // Euro-Office's size and margins lists: two- and three-line rows, a check mark on the
        // current value and a separator above the "custom" entry
        let (checked, separators) = self.layout_list_marks(kind, &mut items);
        // ボタンの箱は窓の座標で控えてあります(`btn_box`)。まだ描いて
        // いなければ左上へ逃がします — 黙って消えるよりは出すほうがよい
        // 2段目の一覧(`-2`)は、1段目と同じボタンの下に重ねます
        let btn = if kind == "casemenu" { "changecase" } else { kind.trim_end_matches("-2") };
        let btn = btn.strip_prefix("sp-").unwrap_or(btn);
        // The lists under the Borders list stand under the same button
        let btn = if matches!(btn, "bdwidth" | "bdcolour") { "borders" } else { btn };
        let (bx, by, bw, bh) = self.btn_box.borrow().get(btn).copied().unwrap_or((16.0, 8.0, 0.0, 0.0));
        let want_h = items.iter().map(|(_, l)| if kind == "fontname" { 28.0 } else { 26.0 } + 14.0 * l.matches('\n').count() as f32).sum::<f32>()
            + if kind == "fontname" { 40.0 } else { 0.0 } + 12.0;
        let (up, at, max_h) = ui::combo::pop_place(by, by + bh, want_h, self.room().1);
        let x = ui::combo::pop_x(bx, self.room().0);
        let widths = match kind {
            "fontname" => ui::picklist::Width::Range(200.0, ui::combo::POP_W),
            "fontsize" => ui::picklist::Width::Range(bw.max(48.0), 96.0),
            "pagemargins" => ui::picklist::Width::Range(bw.max(160.0), 400.0),
            _ => ui::picklist::Width::Range(bw.max(160.0), 240.0),
        };
        // The font name list has no filter box: what is typed shows in the ribbon box
        let filter: Option<(String, bool)> = None;
        let draw_with_font = kind == "fontname";
        let (checked, separators): (Vec<&str>, Vec<&str>) = (checked.iter().map(|k| k.as_str()).collect(), separators.iter().map(|k| k.as_str()).collect());
        // Euro-Office's border list: "Border Style" and "Border Color" open a sub menu (an arrow at
        // the right), and "Inside" and "Inside Vertical" are greyed outside a table
        // (Toolbar.js: brdInner and brdInnerVert are disabled when the caret is not in a table)
        let borders = kind == "sp-borders";
        let arrows: Vec<&str> = if borders { vec!["style", "color"] } else { Vec::new() };
        let disabled: Vec<&str> = if borders && self.cursor_table().is_none() { vec!["inner", "innerv"] } else { Vec::new() };
        ui::picklist::panel_marks_scroll(
            &ui::picklist::Look {
                bg: crate::dk::lc(0xFFFFFF),
                border: crate::dk::lc(0xC6CDD3),
                fg: crate::dk::lc(0x1B1B1B),
                dim: crate::dk::lc(0x66707A),
                ghost: crate::dk::lc(0x9AA3AB),
                hover: crate::dk::lc(0xEAF2F7),
                accent: crate::dk::lc(0x165E83),
                // **文章の画面は倍率を掛けません**(2026-08-20 発注者。
                // 画面の文字の大きさは基本的に変えない決め)
                scale: us,
            },
            Some(&ui::picklist::Place {
                x,
                at,
                up,
                max_h,
                width: widths,
                grid: None,
            }),
            // **何に掛かるかを頭に出します。** 前の版が出していた案内で、
            // 「選んだ所だけ」なのか「段落ぜんぶ」なのかは、押す前に
            // 分かっていないと困ります
            match kind {
                "parastyle" => Some(ui::t!("paragraph_style_applies_selected").into()),
                // 分類の一覧には題を、形の一覧には選んだ分類の名前を出します
                "insshape" => Some(ui::t!("shape_category").into()),
                "insshape-2" => Some(crate::keys::shape_cat_label(self.list_cat).into()),
                _ => None,
            },
            filter,
            &items,
            // A list opened with the mouse highlights no row until the pointer or the arrow
            // keys choose one (Euro-Office); the font lists open on the current row
            if self.pick_kbd || (matches!(kind, "fontname" | "fontsize") && self.current_row_exists(kind)) { self.pick_sel } else { usize::MAX },
            move |key: &str| ui::picklist::Deco {
                swatch: if kind == "sp-fontcolor" || kind == "sp-highlight" || kind == "sp-paracolor" {
                    Some(u32::from_str_radix(key, 16).ok().map(|_| key.to_string()))
                } else {
                    None
                },
                // A name the font could not draw (a symbol font) stays in the UI font, as Euro-Office
                // draws the names it cannot render in its default face
                font: draw_with_font.then(|| if font_draws_its_name(key) { key.to_string() } else { String::new() }),
            },
            &arrows,
            move |key: &str| {
                // Euro-Office's small picture of each way the text goes round a drawing
                if kind == "img-wrapping" {
                    return Some(match key {
                        "inline" => "wrap-inline",
                        "square" => "wrap-square",
                        "tight" => "wrap-tight",
                        "through" => "wrap-through",
                        "topbottom" => "wrap-topbottom",
                        "infront" => "wrap-infront",
                        "behind" => "wrap-behind",
                        _ => return None,
                    });
                }
                if kind != "sp-borders" {
                    return None;
                }
                // (the list has no icon at "Border Style" and "Border Color")
                // Euro-Office's icon of each side or set of sides
                Some(match key {
                    "bottom" => "border-bottom",
                    "top" => "border-top",
                    "left" => "border-left",
                    "right" => "border-right",
                    "none" => "border-no",
                    "all" => "border-all",
                    "outer" => "border-out",
                    "inner" => "border-inside",
                    "innerv" => "border-insidevert",
                    "between" => "border-insidehor",
                    _ => return None,
                })
            },
            &checked,
            &separators,
            &disabled,
            &self.list_scroll,
            cx,
            move |this: &mut Writer, key, cx| this.choose_list(kind, key, cx),
        )
    }

    /// 一覧の項を選んだ。**閉じるのもここ**です。
    /// An event of the user: one step of undo of its own (the flag that says "this step took its
    /// checkpoint" is down before and after it, as `run_cmd` does)
    pub(crate) fn choose_list(&mut self, kind: &str, key: &str, cx: &mut gpui::Context<Self>) {
        // The greyed rows of the border list do nothing (also with the keyboard)
        if kind == "sp-borders" && matches!(key, "inner" | "innerv") && self.cursor_table().is_none() {
            return;
        }
        self.acted = false;
        self.choose_list_inner(kind, key, cx);
        self.acted = false;
    }

    fn choose_list_inner(&mut self, kind: &str, key: &str, cx: &mut gpui::Context<Self>) {
        self.open_list = None;
        self.font_filter = None;
        self.pick_sel = 0;
        match kind {
            "inssymbol" => {
                if key == "more" {
                    self.open_symbol_window();
                } else if let Some(r) = key.parse::<usize>().ok().and_then(|i| self.sym_quick.get(i)).cloned() {
                    self.symbol_insert(r.code, &r.font, true);
                }
            }
            "f-export" => match key {
                "docx" => self.export_as(cx, "docx"),
                "dotx" => self.export_as(cx, "dotx"),
                "ott" => self.export_as(cx, "ott"),
                "html" => self.save_html(cx),
                "pdf" => self.save_pdf(cx),
                "md" => self.export_as(cx, "md"),
                _ => self.export_as(cx, "txt"),
            },
            // **この機械の標準の書体を決める**(2026-08-26 発注者
            // 「ユーザーとしての標準設定は、HOME/~.config/ ディレクトリにおく」)
            "user-font" => self.set_user_font(key),
            k if k.starts_with("sp-") => self.choose_split_list(k, key),
            "toc" => self.choose_toc(key),
            "img-align" | "img-wrapping" | "prot-doc" | "pagebreak" | "casemenu" | "hf-menu" | "insimage" | "pagenum" | "add-text" | "pagemargins" | "pageorient" | "pagesize" | "columns"
            | "hyphenation" | "line-numbers" | "review-accept" | "review-reject" | "review-view" => self.choose_extra_list(kind, key, cx),
            "insshape" | "insshape-2" => {
                self.choose_shape_list(kind, key, cx)
            }
            "datetime" => {
                self.checkpoint(false); // 日付
                if self.hf_edit.is_some() {
                    self.hf_ed.insert(key);
                } else {
                    self.ed.insert(key);
                }
                self.on_edited();
                self.status =
                    ui::tf!("date_inserted_fixed_text", key).into();
            }
            "fontname" => {
                self.acted = false;
                let name = key.to_string();
                self.fmt_apply(&|r: &mut typeset::Run| r.font = Some(name.clone()));
                self.status = ui::tf!("font", key).into();
            }
            "fontsize" => {
                let Ok(pt) = key.parse::<f32>() else { return };
                self.acted = false;
                self.fmt_apply(&|r: &mut typeset::Run| r.size_pt = Some(pt.clamp(4.0, 400.0)));
                self.status = ui::tf!("size_pt", pt).into();
            }
            _ => {
                if let Ok(n) = key.parse::<u8>() {
                    self.set_para_style(n);
                }
            }
        }
        cx.notify();
    }

    /// 一覧の件数(↑↓ の端を決めるのに使います)。
    pub(crate) fn n_items(&self, kind: &str) -> usize {
        self.list_items(kind).len()
    }

    /// **Enter で今選んでいる項に決める**(手順2)。決めたら真。
    pub(crate) fn decide_list(&mut self, cx: &mut gpui::Context<Self>) -> bool {
        // **記号は Enter で決めません**(続けて何個も入れる形なので)
        let kind = match self.open_list {
            Some(k) if k != "inssymbol" => k,
            _ => return false,
        };
        // The size box: Enter applies what was typed (Euro-Office: 1 to 300, in steps of 0.5)
        if kind == "fontsize" {
            let typed = self.font_filter.as_ref().map(|e| e.text().trim().to_string()).unwrap_or_default();
            if !typed.is_empty() {
                match parse_font_size(&typed) {
                    Some(pt) => self.choose_list("fontsize", &pt.to_string(), cx),
                    None => {
                        // The box goes back to the size of the selection and stays open
                        self.font_filter = Some(Editor::new(""));
                        self.status = ui::tf!("not_number", typed).into();
                    }
                }
                return true;
            }
        }
        // A font name that was typed: Enter takes the name that is typed, or else the first of the
        // names that contain it (no arrow key is needed)
        if kind == "fontname" && !self.pick_kbd {
            let typed = self.font_filter.as_ref().map(|e| e.text().trim().to_lowercase()).unwrap_or_default();
            if !typed.is_empty() {
                let items = self.list_items(kind);
                let at = items.iter().position(|(k, _)| k.to_lowercase() == typed).or(if items.is_empty() { None } else { Some(0) });
                match at {
                    Some(i) => {
                        let key = items[i].0.clone();
                        self.choose_list(kind, &key, cx);
                    }
                    None => self.status = ui::t!("there_no_font_name").into(),
                }
                return true;
            }
        }
        if !self.pick_kbd && !(matches!(kind, "fontname" | "fontsize") && self.current_row_exists(kind)) {
            // No row is highlighted, so Enter has nothing to choose; Euro-Office closes the list
            self.open_list = None;
            self.font_filter = None;
            self.pick_sel = 0;
            return true;
        }
        let items = self.list_items(kind);
        match items.get(self.pick_sel) {
            Some((key, _)) => {
                let key = key.clone();
                self.choose_list(kind, &key, cx);
            }
            // 絞り込んで1つも残らなかったとき。**黙って閉じません** —
            // 打った字が悪いのか、そういう書体が無いのかが分かるように
            None => {
                self.status = ui::t!("there_no_font_name").into();
            }
        }
        true
    }
}

/// Whether the font with this family name can draw its own name: a name with Latin letters needs
/// Latin letters in the font (a symbol font would show boxes)
fn font_draws_its_name(name: &str) -> bool {
    if !name.chars().any(|c| c.is_ascii_alphabetic()) {
        return true;
    }
    typeset::font::list().iter().find(|f| f.name == name).is_none_or(|f| f.latin)
}

/// The value of the font size box as Euro-Office reads it: digits with one optional point or
/// comma and an optional plus sign; below 1 gives 1, above 300 gives 300, and the value goes to
/// the nearest half point (`Math.floor((v + 0.4) * 2) / 2`). `None` for anything else
pub(crate) fn parse_font_size(text: &str) -> Option<f32> {
    let t = text.trim();
    let t = t.strip_prefix('+').unwrap_or(t);
    let mut seps = 0;
    let mut digits = 0;
    for c in t.chars() {
        match c {
            '0'..='9' => digits += 1,
            '.' | ',' => seps += 1,
            _ => return None,
        }
    }
    if digits == 0 || seps > 1 {
        return None;
    }
    let v: f32 = t.replace(',', ".").parse().ok()?;
    let v = v.clamp(1.0, 300.0);
    Some(((v + 0.4) * 2.0).floor() / 2.0)
}
