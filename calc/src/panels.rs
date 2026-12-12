//! 左右のパネル(2026-08-15 発注者「左右のパネルを整備して、AI も使えるように」)。
//!
//! - **左 = 対話する相手**(いまは AI の会話)
//! - **右 = 選んでいる物の設定**(いまはセルの設定)
//!
//! 決めの出どころは docs/sekkei/ui.ja.md。**右は「いる場所の設定」**なので、
//! 小窓や一覧に散っていた物を寄せる。開きっぱなしなので**連打で効く** —
//! 罫線のように「ペンを選んだまま何箇所にも引く」仕事がここで生きる。
//!
//! **枠だけ作らない**(発注者「枠だけ作っても意味ない」)。この便で
//! 塗り・文字・揃え・表示形式・罫線(場所×ペン)と、会話が動く。
//!
//! パネルは格子に**重ねない — 横に並んで場所を取る**。重ねた最初の版は
//! 実機で行番号と A・B 列を隠し、右のパネルは面の `overflow_hidden` に
//! 切られて出てこなかった(2026-08-15)。置き場は view.rs の
//! 「格子の面」を包む横並びの中。
use gpui::prelude::*;
use gpui::{div, px, rgb, Context, SharedString, Window};

use crate::Calc;
use crate::hex;
use crate::Editor;

/// パネルの幅(px)。writer の 250 と揃える
const W: f32 = 250.0;
/// Width of the cards of Euro-Office's panels (px)
pub(crate) const RIGHT_CARD_W: f32 = 220.0;
pub(crate) const LEFT_CARD_W: f32 = 257.0;

/// The label of a ribbon button by its id (the table panel and the status lines use it)
pub(crate) fn ribbon_label(id: &str) -> String {
    ui::ribbon::calc_tabs()
        .iter()
        .flat_map(|tb| tb.cmds.iter())
        .find(|c| c.id == id)
        .map(|c| c.label.to_string())
        .unwrap_or_else(|| id.to_string())
}

impl Calc {
    /// 左右のパネルを組む。返りは (左, 右)
    pub(crate) fn panels(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Option<gpui::AnyElement>, Option<gpui::AnyElement>) {
        let dk = self.dark;
        let us = self.ui_scale;
        // Euro-Office's colours (ui::theme): the panel is the colour of the toolbar
        let ch = ui::theme::chrome(dk, ui::theme::App::Sheet);
        let bg = ch.toolbar;
        let line = ch.border;
        let fg = ch.text;
        let faint = ch.text2;
        let accent = ch.accent;

        // 小さな見出し
        let heading = move |t: String| {
            div().text_size(px(us * 10.5)).text_color(faint).mt_2().mb_0p5().child(t)
        };
        // 押せる小さなボタン
        let button = move |id: &'static str, t: String, enabled: bool| {
            div()
                .id(SharedString::from(id))
                .px_2().py_0p5().rounded_sm().cursor_pointer()
                .text_size(px(us * 11.5))
                .text_color(if enabled { fg } else { faint })
                .border_1()
                .border_color(if enabled { accent } else { line })
                .hover(move |s| s.bg(if dk { rgb(0x2C333A) } else { rgb(0xEAF5EE) }))
                .child(t)
        };
        let row_box = || div().flex().flex_row().flex_wrap().gap_1();
        // ── 右: セルの設定 ─────────────────────────────────────────
        let right_of = if !self.right_open {
            None
        } else {
            let f = self.sheet().get(self.cursor).map(|c| c.fmt.clone()).unwrap_or_default();
            // **外枠を回す**(発注者 2026-08-15)。内側の1辺だけだと窓の
            // 地とパネルが地続きに見え、どこまでがパネルか分からなかった。
            // 少し内側に置いて四方を囲む — 枠が窓の縁に潰されない
            // Euro-Office's panel follows the selection: a shape or a picture shows its
            // own settings, a cell shows the cell's. Only the folder stays chosen by hand.
            let face = self.right_face_now();
            let mut d = div()
                .id("right-panel")
                .flex_1().min_w(px(0.0)).h_full().overflow_y_scroll()
                .p_2()
                .flex().flex_col().gap_0p5();
            if face == 2 {
                // ── フォルダの中身 ───────────────────────────────
                //
                // **文章の画面と同じ物**(2026-08-19)。表を押せばここで開き、
                // 文書を押せば officework が受け取って文章の画面にします。
                // これで表と文章を行き来できます
                d = d.child(div().text_size(px(us * 12.5)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(fg).child(ui::t!("files_what_folder").to_string()));
                // **一覧は ui::filelist の1本**(統合の段7)。文章の画面と同じ姿。
                // 押したときの行き先だけがアプリの物
                let look = ui::filelist::Look {
                    fg, dim: faint, hover: line, scale: us,
                };
                let dir = self.folder();
                d = d.child(ui::filelist::header(&look, dir.as_deref()));
                if let Some(dir) = dir.as_deref() {
                    // **上のフォルダへ戻れます**(2026-08-26)。
                    // 中へ入れても戻れないと、一方通行です
                    if let Some(top) = ui::filelist::up_row(&look, dir) {
                        let parent = dir.parent().map(|p| p.to_path_buf());
                        d = d.child(top.on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(parent) = parent.clone() {
                                this.show_folder(parent);
                            }
                            cx.notify()
                        })));
                    }
                    // **作る道**(2026-08-26 発注者)
                    d = d.child(
                        div().flex().flex_row().gap_1().pb_1()
                            .child(ui::filelist::make_button(&look, "folder",
                                ui::t!("folder").into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.fl_start(crate::FlJob::NewFolder);
                                    cx.notify()
                                })))
                            .child(ui::filelist::make_button(&look, "sheet",
                                ui::t!("sheet_2").into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.fl_start(crate::FlJob::NewSheet);
                                    cx.notify()
                                }))),
                    );
                    // **木の根を、いま見ているフォルダに同期**(2026-08-31
                    // 発注者「IDE にあるものと同じでいい」)。writer と同じ形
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
                        let is_a_doc = e.kind.is_doc();
                        let path = e.path.clone();
                        // **フォルダはその場で開閉**(IDE の木)。改名と
                        // 削除の絵はファイルと同じに付ける
                        if e.kind == ui::folder::Kind::Folder {
                            let on = self.fl_tree.selected.as_deref() == Some(e.path.as_path());
                            let line = ui::filelist::tree_row(&look, i, &r, on)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.fl_focus = true; // 行を押したら焦点はパネル
                                    this.fl_tree.toggle(&path);
                                    this.fl_tree.selected = Some(path.clone());
                                    cx.notify()
                                }));
                            let path2 = e.path.clone();
                            let path3 = e.path.clone();
                            d = d.child(
                                div().flex().flex_row().items_center().gap_1()
                                    .child(div().flex_1().min_w(px(0.0)).child(line))
                                    .child(ui::filelist::row_button(&look, i, "ren",
                                        ui::t!("name").into())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.fl_start(crate::FlJob::Rename(path2.clone()));
                                            cx.notify()
                                        })))
                                    .child(ui::filelist::row_button(&look, i, "del",
                                        ui::t!("erase").into())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.fl_start(crate::FlJob::Delete(path3.clone()));
                                            cx.notify()
                                        }))),
                            );
                            continue;
                        }
                        let current = self.path.as_deref() == Some(e.path.as_path())
                            || self.fl_tree.selected.as_deref() == Some(e.path.as_path());
                        let mut line = ui::filelist::tree_row(&look, i, &r, current);
                        line = line.on_click(cx.listener(move |this, _, _, cx| {
                            this.fl_focus = true; // 行を押したら焦点はパネル
                            this.fl_tree.selected = Some(path.clone());
                            this.remember_folder();
                            if !can_open {
                                // **こちらで開けない種類は、機械の関連付けに渡します**
                                // (2026-08-24 発注者「何のツールでも使えるようにする」)。
                                // writer の一覧と同じ扱いです
                                // **機械の関連付けに渡します。** `open_for_edit` は
                                // 使いません — あれは「.py を編集する道具」の道で、
                                // 隣の writer に落ちます。実機で押したら .ipynb が
                                // writer で開きました(2026-08-24)。JupyterLab で
                                // 開くべき物なので、機械の決めをそのまま使います
                                this.status = match ui::open_outside(&path.display().to_string()) {
                                    ui::Opened::Yes => ui::tf!("opening_application_system_chose",
                                        path.file_name().unwrap_or_default().to_string_lossy().to_string()).into(),
                                    ui::Opened::JustNow => ui::t!("just_opened").into(),
                                    ui::Opened::Failed => ui::tf!("no_application_associated_file",
                                        path.display().to_string()).into(),
                                };
                                cx.notify();
                                return;
                            }
                            // **埋め込みなら種類を問わず officework に頼む**(段1)
                            if this.embedded || is_a_doc {
                                this.open_request = Some(path.clone());
                            } else {
                                this.open(path.clone());
                            }
                            cx.notify()
                        }));
                        let path2 = e.path.clone();
                        let path3 = e.path.clone();
                        d = d.child(
                            div().flex().flex_row().items_center().gap_1()
                                .child(div().flex_1().min_w(px(0.0)).child(line))
                                .child(ui::filelist::row_button(&look, i, "ren",
                                    ui::t!("name").into())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.fl_start(crate::FlJob::Rename(path2.clone()));
                                        cx.notify()
                                    })))
                                .child(ui::filelist::row_button(&look, i, "del",
                                    ui::t!("erase").into())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.fl_start(crate::FlJob::Delete(path3.clone()));
                                        cx.notify()
                                    }))),
                        );
                    }
                    // **切った分は言います**(2026-08-26)
                    if let Some(note_div) = ui::filelist::rest_note(&look, rest) {
                        d = d.child(note_div);
                    }
                }
            } else if face == 1 {
                // ── Shape and picture settings, as Euro-Office's ShapeSettings / ImageSettings:
                // no title, no helper line; the settings of what is selected follow at once.
                // The arrange buttons are on the Layout tab and in the context menu; Delete is
                // the Delete key and the context menu.
                if self.shape_sel.is_some() {
                    if let Some(body) = self.shape_settings(cx, us, ch) {
                        d = d.child(body);
                    }
                } else if self.img_sel.is_some() {
                    if let Some(body) = self.image_settings(cx, us, ch) {
                        d = d.child(body);
                    }
                } else {
                    // **選んでいないと言う。** 押せない釦を並べて黙るより、
                    // 何をすれば効くかを書く
                    d = d.child(div().text_size(px(us * 11.0)).text_color(faint).child(
                        ui::t!("no_shape_picture_selected")
                            .to_string()));
                }
            } else if face == 3 {
                // ── Euro-Office's table settings (TableSettings.js): the name, the check
                // boxes for the header and total rows, banded rows and columns, first and
                // last column and the filter button, then Convert to range and Resize ──
                let Some(t) = self.sheet().tables.iter().find(|t| t.contains(self.cursor)).cloned() else {
                    return (None, None);
                };
                let lab = |id: &str| -> String {
                    ui::ribbon::calc_tabs()
                        .iter()
                        .flat_map(|tb| tb.cmds.iter())
                        .find(|c| c.id == id)
                        .map(|c| c.label.to_string())
                        .unwrap_or_else(|| id.to_string())
                };
                let hd = |t: String| {
                    div().text_size(px(us * 12.0)).font_weight(gpui::FontWeight::BOLD)
                        .text_color(ch.text).mb(px(us * 4.0)).child(t)
                };
                d = d.child(hd(t.name.clone()));
                d = d.child(div().text_size(px(us * 12.0)).text_color(ch.text2)
                    .child(format!("{}:{}", t.a.a1(), t.b.a1())));
                d = d.child(div().h(px(1.0)).my(px(us * 8.0)).bg(ch.divider));
                let flags: [(&'static str, bool); 6] = [
                    ("td-header", t.header),
                    ("td-total", t.totals),
                    ("td-band-row", t.banded_rows),
                    ("td-first", t.first_col),
                    ("td-last", t.last_col),
                    ("td-band-col", t.banded_cols),
                ];
                let mut col = div().flex().flex_col().gap(px(us * 6.0));
                for (id, on) in flags {
                    col = col.child(
                        div().id(SharedString::from(format!("ts-{id}")))
                            .flex().flex_row().items_center().gap(px(us * 6.0)).cursor_pointer()
                            .child(div().w(px(us * 14.0)).h(px(us * 14.0)).rounded(px(2.0))
                                .border_1().border_color(if on { ch.primary } else { ch.control_border })
                                .bg(if on { ch.primary } else { ch.toolbar })
                                .flex().items_center().justify_center()
                                .text_size(px(us * 10.0)).text_color(gpui::white())
                                .child(if on { "✓" } else { "" }))
                            .child(div().text_size(px(us * 12.0)).text_color(ch.text).child(lab(id)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.run_cmd(id, cx);
                                cx.notify()
                            })),
                    );
                }
                d = d.child(col);
                d = d.child(div().h(px(1.0)).my(px(us * 8.0)).bg(ch.divider));
                for (id, text) in [("td-resize", lab("td-resize")), ("td-torange", lab("td-torange"))] {
                    d = d.child(
                        div().id(SharedString::from(format!("ts-{id}")))
                            .h(px(us * 22.0)).px(px(us * 8.0)).mb(px(us * 6.0))
                            .flex().items_center().justify_center().rounded(px(3.0))
                            .bg(ch.toolbar).border_1().border_color(ch.control_border)
                            .text_size(px(us * 12.0)).text_color(ch.text)
                            .cursor_pointer().hover(move |s| s.bg(ch.hover))
                            .child(text)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.run_cmd(id, cx);
                                cx.notify()
                            })),
                    );
                }
            } else {
            // ── Euro-Office's cell settings: Fill, Borders style, Indent, Text orientation,
            // Text control, Conditional formatting ──
            let hd = move |t: &str| {
                div().text_size(px(us * 12.0)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(ch.text).line_height(px(us * 15.0)).mb(px(us * 8.0)).child(t.to_string())
            };
            // Euro-Office's separator: 8 px of room above and below the line
            let sep = move || div().h(px(1.0)).my(px(us * 8.0)).bg(ch.divider);
            // A field like Euro-Office's combo box: the text at the left, an arrow at the right
            let field = move |id: &'static str| {
                div().id(id).w_full().h(px(us * 22.0)).px(px(us * 6.0))
                    .flex().flex_row().items_center().justify_between()
                    .bg(ch.toolbar).border_1().border_color(ch.control_border).rounded(px(2.0))
                    .text_size(px(us * 12.0)).text_color(ch.text)
                    .cursor_pointer().hover(move |s| s.border_color(ch.pressed_hover))
            };
            let arrow = move || ui::glyph::glyph(ui::glyph::Glyph::ChevronDown, us * 10.0, ch.icon);
            // The spin box of Indent and Angle: the value, and a small button above and below
            let spin = move |id: &'static str, text: String| {
                div().id(id).w(px(us * 70.0)).h(px(us * 22.0)).pl(px(us * 6.0))
                    .flex().flex_row().items_center().justify_between()
                    .bg(ch.toolbar).border_1().border_color(ch.control_border).rounded(px(2.0))
                    .text_size(px(us * 12.0)).text_color(ch.text)
                    .child(text)
            };
            let spin_btn = move |id: &'static str, glyph: &'static str| {
                let g = if glyph == "▲" { ui::glyph::Glyph::ChevronUp } else { ui::glyph::Glyph::ChevronDown };
                div().id(id).w(px(us * 16.0)).h(px(us * 10.0)).flex().items_center().justify_center()
                    .cursor_pointer().hover(move |s| s.bg(ch.hover))
                    .child(ui::glyph::glyph(g, us * 10.0, ch.icon))
            };
            let check = move |id: &'static str, on: bool, label: &str| {
                div().id(id).flex().flex_row().items_center().gap(px(us * 8.0)).cursor_pointer()
                    .child(ui::controls::check_box(on, true, &ch, us))
                    .child(div().text_size(px(us * 12.0)).text_color(ch.text).child(label.to_string()))
            };

            // Fill. The field names the kind of fill; it opens the list of colours
            let filled = f.fill.is_some() || f.fill_pattern.is_some() || f.fill_grad.is_some();
            d = d.child(hd(ui::t!("cs_fill")).mb(px(us * 4.0)));
            d = d.child(field("cs-fill")
                .child(if filled { ui::t!("cs_color_fill") } else { ui::t!("cs_no_fill") })
                .child(arrow())
                .on_click(cx.listener(|this, e: &gpui::ClickEvent, _, cx| {
                    this.panel_anchor(e);
                    this.run_cmd("fillparag", cx);
                    this.pop_at = None;
                    cx.notify()
                })));
            if let Some(hex) = f.fill.as_deref() {
                let c = u32::from_str_radix(hex.get(hex.len().saturating_sub(6)..).unwrap_or("FFFFFF"), 16)
                    .unwrap_or(0xFFFFFF);
                d = d.child(div().mt(px(us * 6.0)).flex().flex_row().items_center().gap(px(us * 6.0))
                    .child(div().id("cs-fill-swatch").w(px(us * 44.0)).h(px(us * 22.0))
                        .flex().flex_row().items_center().justify_between().px(px(us * 4.0))
                        .border_1().border_color(ch.control_border).rounded(px(2.0)).cursor_pointer()
                        .child(div().w(px(us * 24.0)).h(px(us * 14.0)).bg(rgb(c)))
                        .child(arrow())
                        .on_click(cx.listener(|this, e: &gpui::ClickEvent, _, cx| {
                            this.panel_anchor(e);
                            this.run_cmd("fillparag", cx);
                            this.pop_at = None;
                            cx.notify()
                        }))));
            }
            d = d.child(sep());

            // Borders style: the line style and its colour, then the places
            let pen = self.pen_style;
            let (lw, dashed) = match pen {
                book::BStyle::Medium => (2.0, false),
                book::BStyle::Thick => (3.0, false),
                book::BStyle::Dashed => (1.0, true),
                book::BStyle::Double => (3.0, false),
                _ => (1.0, false),
            };
            let pen_rgb = self.pen_color.unwrap_or(0x000000);
            d = d.child(hd(ui::t!("cs_borders")).mb(px(us * 8.0)));
            d = d.child(div().flex().flex_row().items_center().justify_between().gap(px(us * 6.0))
                .child(field("cs-pen-style").flex_1()
                    .child(div().w(px(us * 60.0)).h(px(lw * us)).bg(ch.text)
                        .when(dashed, |l| l.opacity(0.5)))
                    .child(arrow())
                    .on_click(cx.listener(|this, e: &gpui::ClickEvent, _, cx| {
                        this.panel_anchor(e);
                        this.open_border_style_pick();
                        this.pop_at = None;
                        cx.notify()
                    })))
                .child(div().text_size(px(us * 12.0)).text_color(ch.text2)
                    .child(ui::t!("cs_border_color")))
                .child(div().id("cs-pen-color").w(px(us * 44.0)).h(px(us * 22.0))
                    .flex().flex_row().items_center().justify_between().px(px(us * 4.0))
                    .border_1().border_color(ch.control_border).rounded(px(2.0)).cursor_pointer()
                    .child(div().w(px(us * 24.0)).h(px(us * 14.0)).bg(rgb(pen_rgb)))
                    .child(arrow())
                    .on_click(cx.listener(|this, e: &gpui::ClickEvent, _, cx| {
                        this.panel_anchor(e);
                        this.open_border_color_pick();
                        this.pop_at = None;
                        cx.notify()
                    }))));
            d = d.child(div().mt(px(us * 1.0)).text_size(px(us * 12.0)).text_color(ch.text2)
                .child(ui::t!("cs_select_borders")));
            // The twelve buttons, in Euro-Office's order. Diagonal borders are not in our
            // model (a cell has four edges), so those two stay grey.
            let glyph = move |kind: &'static str, ok: bool| {
                let name = match kind {
                    "all" => "border-all", "none" => "border-no", "inner" => "border-inside",
                    "outer" => "border-out", "diag_u" => "border-diagup", "diag_d" => "border-diagdown",
                    "left" => "border-left", "inner_v" => "border-insidevert", "right" => "border-right",
                    "top" => "border-top", "inner_h" => "border-insidehor", _ => "border-bottom",
                };
                div().when(!ok, |d| d.opacity(ch.disabled_opacity)).child(ui::icon(name, us * 24.0, &ch))
            };
            for (n, row) in [
                [("all", "all_borders_grid", ui::t!("cs_tip_all"), true),
                 ("none", "none", ui::t!("cs_tip_none"), true),
                 ("inner", "inside_borders", ui::t!("cs_tip_inner"), true),
                 ("outer", "outline", ui::t!("cs_tip_outer"), true),
                 ("diag_u", "", ui::t!("cs_tip_diag_u"), false),
                 ("diag_d", "", ui::t!("cs_tip_diag_d"), false)],
                [("left", "left_border", ui::t!("cs_tip_left"), true),
                 ("inner_v", "inside_vertical_border", ui::t!("cs_tip_inner_v"), true),
                 ("right", "right_border", ui::t!("cs_tip_right"), true),
                 ("top", "top_border", ui::t!("cs_tip_top"), true),
                 ("inner_h", "inside_horizontal_border", ui::t!("cs_tip_inner_h"), true),
                 ("bottom", "bottom_border", ui::t!("cs_tip_bottom"), true)],
            ].into_iter().enumerate() {
                let mut r = div().mt(px(us * 4.0)).flex().flex_row().gap(px(us * 4.0));
                for (i, (kind, which, tip, ok)) in row.into_iter().enumerate() {
                    r = r.child(div().id(SharedString::from(format!("cs-bd-{n}-{i}")))
                        .w(px(us * 28.0)).h(px(us * 28.0)).flex().items_center().justify_center()
                        .rounded(px(2.0))
                        .when(ok, |d| d.cursor_pointer().hover(move |s| s.bg(ch.hover)))
                        .tooltip(move |_, cx| cx.new(|_| crate::view::Tip(tip.into(), us)).into())
                        .child(glyph(kind, ok))
                        .when(ok, |d| d.on_click(cx.listener(move |this, _, _, cx| {
                            // The panel stays open: draw, then another place, and so on
                            this.apply_borders(which);
                            cx.notify()
                        }))));
                }
                d = d.child(r);
            }
            d = d.child(sep());

            // Indent
            d = d.child(hd(ui::t!("cs_indent")).mb(px(0.0)));
            d = d.child(spin("cs-indent", f.indent.to_string())
                .child(div().flex().flex_col()
                    .child(spin_btn("ind-inc", "▲").on_click(cx.listener(|this, _, _, cx| {
                        this.bump_indent(1);
                        cx.notify()
                    })))
                    .child(spin_btn("ind-dec", "▼").on_click(cx.listener(|this, _, _, cx| {
                        this.bump_indent(-1);
                        cx.notify()
                    })))));

            // Text orientation: the angle, upwards positive as Euro-Office counts it.
            // The model counts as xlsx does (0 to 90 up, 91 to 180 down, 255 stacked).
            let cur_angle = f.rotation.unwrap_or(0);
            let shown = if cur_angle <= 90 { cur_angle } else if cur_angle <= 180 { 90 - cur_angle } else { 0 };
            d = d.child(hd(ui::t!("cs_orientation")).mt(px(us * 16.0)));
            d = d.child(div().flex().flex_row().items_center().gap(px(us * 8.0))
                .child(div().text_size(px(us * 12.0)).text_color(ch.text2).child(ui::t!("cs_angle")))
                .child(spin("cs-angle", format!("{shown} °"))
                    .child(div().flex().flex_col()
                        .child(spin_btn("ang-up", "▲").on_click(cx.listener(move |this, _, _, cx| {
                            let a = (shown + 15).min(90);
                            this.set_rotation(if a >= 0 { a } else { 90 - a }, &format!("{a} °"));
                            cx.notify()
                        })))
                        .child(spin_btn("ang-down", "▼").on_click(cx.listener(move |this, _, _, cx| {
                            let a = (shown - 15).max(-90);
                            this.set_rotation(if a >= 0 { a } else { 90 - a }, &format!("{a} °"));
                            cx.notify()
                        }))))));

            // Text control
            d = d.child(hd(ui::t!("cs_control")).mt(px(us * 16.0)));
            d = d.child(div().flex().flex_col().gap(px(us * 7.0))
                .child(check("cs-wrap", f.wrap, ui::t!("cs_wrap"))
                    .on_click(cx.listener(|this, _, _, cx| { this.run_cmd("wrap", cx); cx.notify() })))
                .child(check("cs-shrink", f.shrink, ui::t!("cs_shrink"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.fmt(|f| f.shrink = !f.shrink);
                        cx.notify()
                    }))));
            d = d.child(sep());

            // Conditional formatting: opens the list of rules
            d = d.child(div().id("cs-cond").flex().flex_row().items_center().gap(px(us * 6.0))
                .h(px(us * 24.0)).px(px(us * 4.0)).rounded(px(2.0)).cursor_pointer()
                .hover(move |s| s.bg(ch.hover))
                .child(gpui::svg().path("icons/condformat.svg").size(px(us * 18.0)).text_color(ch.icon))
                .child(div().text_size(px(us * 12.0)).text_color(ch.text)
                    .child(ui::t!("conditional_formatting")))
                .child(arrow())
                .on_click(cx.listener(|this, e: &gpui::ClickEvent, _, cx| {
                    this.panel_anchor(e);
                    this.run_cmd("condformat", cx);
                    this.pop_at = None;
                    cx.notify()
                })));
            }
            // The icons that switch the panel live in the strip at the window edge
            // (ui::sidestrip, drawn by view.rs); here only the card of Euro-Office's right
            // panel: 220 px wide, white, rounded, on the pane colour with 4 px at its left
            // and 2 px at its right.
            Some(div()
                .flex_none().w(px((RIGHT_CARD_W + 6.0) * us)).h_full()
                .bg(ch.pane).pl(px(us * 4.0)).pr(px(us * 2.0)).pt(px(us * 4.0)).pb(px(us * 8.0))
                .child(div()
                    .w_full().h_full().rounded(px(ui::theme::size::RADIUS_TOOLBAR)).bg(bg)
                    // The edge turns to the accent colour while the folder list has the keys
                    .border_1().border_color(if self.fl_focus && face == 2 { accent } else { bg })
                    .flex().flex_row()
                    .child(d))
                .into_any_element())
        };

        // ── 左: 会話 ──────────────────────────────────────────────
        let left = if !self.left_open {
            None
        } else if let (Some(body), false) = (self.comment_body(cx), self.sp.open) {
            // The comments list, in the same card
            Some(div()
                .flex_none().w(px((LEFT_CARD_W + 7.0) * us)).h_full()
                .bg(ch.pane).pr(px(us * 7.0)).pt(px(us * 4.0)).pb(px(us * 8.0))
                .child(div().w_full().h_full().rounded(px(ui::theme::size::RADIUS_TOOLBAR)).bg(bg)
                    .overflow_hidden().child(body))
                .into_any_element())
        } else if self.sp.open {
            // The search panel (Find and Replace), in the same card as the conversation
            let body = self.sp_body(cx);
            Some(div()
                .flex_none().w(px((LEFT_CARD_W + 7.0) * us)).h_full()
                .bg(ch.pane).pr(px(us * 7.0)).pt(px(us * 4.0)).pb(px(us * 8.0))
                .child(div().w_full().h_full().rounded(px(ui::theme::size::RADIUS_TOOLBAR)).bg(bg)
                    .overflow_hidden().child(body))
                .into_any_element())
        } else {
            let mut d = div()
                .flex_1().min_w(px(0.0)).h_full().overflow_hidden()
                .p_2()
                .flex().flex_col().gap_1();
            {
                let hako = self.dest_rows();
                // **会話の面は [`ui::agentpanel::body`] の1本**(2026-09-04。
                // agent.ja.adoc の段10)。文章の画面にも同じパネルを付けるので、
                // 描きを1つにしました。ここが持つのは**何が並ぶか**だけです
                let view = ui::agentpanel::View {
                    log: &self.chat_log,
                    input: self.chat_in.text(),
                    cursor: self.chat_in.cursor(),
                    focus: self.chat_focus,
                    busy: self.ai_busy,
                    asking_save: self.agent_save.is_some(),
                    state: self.agent_state,
                    dest: self.agent_dest().map(|(n, _)| n),
                    example: ui::t!("e_g_sort_sales").to_string(),
                    note: ui::t!("can_ask_about_selected").to_string(),
                    picking: hako.as_deref(),
                };
                d = d.child(ui::agentpanel::body(
                    &ui::agentpanel::Look {
                        dark: dk, fg, faint, line, accent, scale: us,
                    },
                    &view,
                    cx,
                    |this: &mut Calc, id, cx| this.agent_panel_click(id, cx),
                ));
            }
            // The card of the left panel (the AI conversation); the strip of icons is drawn
            // by view.rs. 257 px wide, white, rounded, as Euro-Office's.
            Some(div()
                .flex_none().w(px((LEFT_CARD_W + 7.0) * us)).h_full()
                .bg(ch.pane).pr(px(us * 7.0)).pt(px(us * 4.0)).pb(px(us * 8.0))
                .child(div().w_full().h_full().rounded(px(ui::theme::size::RADIUS_TOOLBAR)).bg(bg)
                    .flex().flex_row().child(d))
                .into_any_element())
        };
        (left, right_of)
    }
}

impl Calc {
    /// The settings of the selected shape for the right panel, in Euro-Office's order
    /// (ShapeSettings.template): Fill with a combo box and a colour button, Opacity with a slider
    /// and a spin box, Line with size, colour and type, Rotation with two turn buttons and two
    /// flip buttons, and Shadow; then the marks of a sparkline and the text inside. Every change
    /// goes through `shape_edit`, so each step can be undone. Euro-Office's "Edit shape" and
    /// "Show advanced settings" are left out: there is no point editor menu or shape window to
    /// open (the points are edited from the context menu).
    pub(crate) fn shape_settings(&self, cx: &mut Context<Self>, us: f32, chrome: ui::theme::Chrome) -> Option<gpui::Div> {
        let si = self.shape_sel?;
        {
            let sp = self.sheet().shapes_new.get(si)?;
            let poly = matches!(
                sp.kind.as_str(),
                "spark" | "spark-col" | "spark-wl" | "ink" | "marker"
            );
            let (has_fill, has_line) = (sp.fill.is_some(), sp.line.is_some());
            let (cur_w, cur_a, shadow_on) = (sp.line_w, sp.alpha, sp.shadow);
            let cur_dash = sp.dash.clone();
            let lab = |t: String| {
                div().text_size(px(us * 10.5)).text_color(chrome.text2)
                    .w(px(us * 52.0)).flex_none()
                    .child(SharedString::from(t))
            };
            let chip = |id: String, t: String, on: bool| {
                div().id(SharedString::from(id))
                    .px_1p5().py_0p5().rounded_sm().border_1()
                    .border_color(if on { chrome.accent } else { chrome.control_border })
                    .bg(if on { chrome.hover } else { chrome.toolbar })
                    .text_size(px(us * 11.0)).text_color(chrome.text)
                    .cursor_pointer().hover(|s| s.bg(chrome.hover))
                    .child(SharedString::from(t))
            };
            let hd = |t: String| {
                div().h(px(us * 16.0)).text_size(px(us * 12.0)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(chrome.text).child(SharedString::from(t))
            };
            let small = |t: String| {
                div().h(px(us * 14.0)).text_size(px(us * 12.0)).text_color(chrome.text).child(SharedString::from(t))
            };
            let sep = || div().w_full().h(px(1.0)).bg(chrome.divider);
            let gap = |h: f32| div().h(px(us * h)).flex_none();
            let arrow = move || ui::glyph::glyph(ui::glyph::Glyph::ChevronDown, us * 10.0, chrome.icon);
            // A combo box that opens one of the lists of `open_shape_pick`
            let combo = move |id: &'static str, text: gpui::AnyElement, w: f32, kind: &'static str, cx: &mut Context<Self>| {
                div().id(id).w(px(us * w)).h(px(us * 24.0)).flex_none()
                    .flex().flex_row().items_center().justify_between()
                    .pl(px(us * 3.0)).rounded(px(4.0)).bg(chrome.toolbar)
                    .border_1().border_color(chrome.control_border)
                    .text_size(px(us * 12.0)).text_color(chrome.text)
                    .cursor_pointer()
                    .child(div().flex_1().min_w(px(0.0)).overflow_hidden().whitespace_nowrap().child(text))
                    .child(div().w(px(us * 16.0)).h_full().flex_none().flex().items_center().justify_center().child(arrow()))
                    .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                        this.panel_anchor(e);
                        this.open_shape_pick(kind);
                        this.pop_at = None;
                        cx.notify()
                    }))
            };
            // A colour button: the swatch and an arrow; it opens the colour grid
            let colour_btn = move |id: &'static str, c: Option<gpui::Rgba>, w: f32, kind: &'static str, cx: &mut Context<Self>| {
                div().id(id).w(px(us * w)).h(px(us * 24.0)).flex_none()
                    .flex().flex_row().items_center().justify_between().px(px(us * 4.0))
                    .rounded(px(4.0)).border_1().border_color(chrome.control_border).bg(chrome.toolbar)
                    .cursor_pointer().hover(move |s| s.bg(chrome.hover))
                    .child(match c {
                        Some(v) => div().w(px(us * 30.0)).h(px(us * 20.0)).rounded(px(4.0)).bg(v),
                        None => div().w(px(us * 30.0)).h(px(us * 20.0)).rounded(px(4.0)).border_1().border_color(chrome.control_border),
                    })
                    .child(arrow())
                    .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                        this.panel_anchor(e);
                        this.open_shape_pick(kind);
                        this.pop_at = None;
                        cx.notify()
                    }))
            };
            let icon_btn = move |id: &'static str, icon: &'static str, tip: String| {
                div().id(id).w(px(us * 27.0)).h(px(us * 24.0)).flex_none().flex().items_center().justify_center()
                    .rounded(px(4.0)).cursor_pointer().hover(move |s| s.bg(chrome.hover))
                    .tooltip(move |_, cx| { let t = tip.clone(); cx.new(|_| crate::view::Tip(t.into(), us)).into() })
                    .child(ui::icon(icon, us * 24.0, &chrome))
            };
            // The line sample of the type combo box
            let sample = move |dash: Option<&str>| {
                let units = dash.and_then(book::dash_units);
                let mut r = div().w(px(us * 60.0)).h(px(us * 2.0)).flex().flex_row().overflow_hidden();
                match units {
                    None => r = r.bg(chrome.text),
                    Some(u) => {
                        // The pattern repeats along the whole sample
                        let (mut k, mut total) = (0usize, 0.0f32);
                        while total < 60.0 {
                            let w = 3.0 * u[k % u.len()];
                            r = r.child(div().w(px(us * w)).h_full().flex_none().when(k % 2 == 0, |d| d.bg(chrome.text)));
                            total += w;
                            k += 1;
                        }
                    }
                }
                r
            };
            // The opacity row: 0, the slider, 100 and the spin box
            let alpha_pct = (cur_a * 100.0).round().clamp(0.0, 100.0) as usize;
            let opacity_row = |cx: &mut Context<Self>| {
                div().h(px(us * 24.0)).flex().flex_row().items_center()
                    .child(div().text_size(px(us * 12.0)).text_color(chrome.text).child("0"))
                    .child(div().w(px(us * 6.0)))
                    .child(ui::slider::slider("shp-alpha-sl", alpha_pct, true, &chrome, us, cx,
                        |this: &mut Calc, v, _| {
                            let a = v as f32 / 100.0;
                            this.shape_edit(move |sp| sp.alpha = a);
                        }))
                    .child(div().w(px(us * 6.0)))
                    .child(div().text_size(px(us * 12.0)).text_color(chrome.text).child("100"))
                    .child(div().flex_1())
                    .child(ui::controls::spinner("shp-alpha-sp", format!("{alpha_pct} %"), false, &chrome, us, cx,
                        |this: &mut Calc, up, _| {
                            let a = (this.shape_sel.and_then(|i| this.sheet().shapes_new.get(i)).map(|s| s.alpha).unwrap_or(1.0)
                                + if up { 0.01 } else { -0.01 }).clamp(0.0, 1.0);
                            this.shape_edit(move |sp| sp.alpha = a);
                        })
                        .w(px(us * 60.0)).h(px(us * 24.0)).flex_none().text_size(px(us * 12.0))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            // A press on the number itself types the value
                            cx.stop_propagation();
                            this.prompt = Some(("shape-alpha", Editor::new(&format!("{alpha_pct}"))));
                            cx.notify();
                        })))
            };
            let mut p = div().flex().flex_col().w(px(us * 196.0))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
            if !poly {
                // Fill
                p = p.child(hd(ui::t!("rp_shape_fill").to_string())).child(gap(4.0));
                p = p.child(combo("shp-fill-type",
                    div().child(if has_fill { ui::t!("cs_color_fill").to_string() } else { ui::t!("cs_no_fill").to_string() }).into_any_element(),
                    196.0, "shape-fill-type", cx));
                if has_fill {
                    p = p.child(gap(8.0)).child(colour_btn("shp-fill-sw", sp.fill.as_deref().map(hex), 49.0, "shape-fill-color", cx));
                }
                p = p.child(gap(if has_fill { 7.0 } else { 8.0 }));
                // Opacity
                p = p.child(hd(ui::t!("opacity").to_string())).child(gap(3.0)).child(opacity_row(cx));
                p = p.child(gap(6.0)).child(sep()).child(gap(6.0));
            }
            // Line
            p = p.child(hd(ui::t!("rp_shape_line").to_string())).child(gap(2.0));
            p = p.child(div().flex().flex_row().items_start()
                .child(div().flex().flex_col().child(small(ui::t!("rp_size").to_string())).child(gap(6.0))
                    .child(combo("shp-line-size",
                        div().child(if has_line { format!("{} pt", cur_w) } else { ui::t!("rp_no_line").to_string() }).into_any_element(),
                        93.0, "shape-line-size", cx)))
                .child(div().w(px(us * 10.0)))
                .child(div().flex().flex_col().child(small(ui::t!("cs_border_color").to_string())).child(gap(6.0))
                    .child(colour_btn("shp-line-sw", sp.line.as_deref().map(hex), 49.0, "shape-line-color", cx))));
            p = p.child(gap(6.0));
            p = p.child(small(ui::t!("rp_line_type").to_string())).child(gap(6.0));
            p = p.child(combo("shp-line-type", sample(cur_dash.as_deref()).into_any_element(), 93.0, "shape-line-type", cx));
            if poly {
                // Opacity of a line drawing
                p = p.child(gap(8.0)).child(hd(ui::t!("opacity").to_string())).child(gap(3.0)).child(opacity_row(cx));
            }
            if !poly {
                p = p.child(gap(7.0)).child(sep()).child(gap(6.0));
                // Rotation
                p = p.child(hd(ui::t!("rotation_2").to_string())).child(gap(10.0));
                p = p.child(div().flex().flex_row()
                    .child(div().w(px(us * 99.0)).flex().flex_col()
                        .child(small(ui::t!("rp_rotate_90").to_string())).child(gap(6.0))
                        .child(div().flex().flex_row().gap(px(us * 4.0))
                            .child(icon_btn("shp-rl", "btn-rotate-270", ui::t!("ctx_rot_ccw").to_string())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.shape_edit(|sp| sp.rot = (sp.rot - 90.0).rem_euclid(360.0));
                                    this.status = ui::t!("rotated_90").into();
                                    cx.notify()
                                })))
                            .child(icon_btn("shp-rr", "btn-rotate-90", ui::t!("ctx_rot_cw").to_string())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.shape_edit(|sp| sp.rot = (sp.rot + 90.0).rem_euclid(360.0));
                                    this.status = ui::t!("rotated_90").into();
                                    cx.notify()
                                })))))
                    .child(div().flex().flex_col()
                        .child(small(ui::t!("rp_flip").to_string())).child(gap(6.0))
                        .child(div().flex().flex_row().gap(px(us * 4.0))
                            .child(icon_btn("shp-fh", "btn-flip-hor", ui::t!("ctx_flip_h").to_string())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.shape_edit(|sp| sp.flip_h = !sp.flip_h);
                                    this.status = ui::t!("flipped_left_right").into();
                                    cx.notify()
                                })))
                            .child(icon_btn("shp-fv", "btn-flip-vert", ui::t!("ctx_flip_v").to_string())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.shape_edit(|sp| sp.flip_v = !sp.flip_v);
                                    this.status = ui::t!("flipped_top_bottom").into();
                                    cx.notify()
                                }))))));
                p = p.child(gap(8.0)).child(sep()).child(gap(7.0));
                // Shadow: a button with a list, as Euro-Office's
                p = p.child(div().id("shp-shadow").h(px(us * 24.0)).flex().flex_row().items_center().gap(px(us * 4.0))
                    .rounded(px(4.0)).cursor_pointer().hover(move |s| s.bg(chrome.hover))
                    .child(ui::icon("btn-shadow", us * 24.0, &chrome))
                    .child(div().text_size(px(us * 12.0)).text_color(chrome.text).child(ui::t!("shadow").to_string()))
                    .child(arrow())
                    .on_click(cx.listener(|this, e: &gpui::ClickEvent, _, cx| {
                        this.panel_anchor(e);
                        this.open_shape_pick("shape-shadow");
                        this.pop_at = None;
                        cx.notify()
                    })));
                let _ = shadow_on;
            }
            let mut p = div().flex().flex_col().child(p);
            let _ = &chip;
            let _ = &lab;
            // ---- スパークラインの点の印(台帳 第2便の [小]) ----
            // **折れ線のスパークラインのときだけ出す。** ペンや蛍光ペンには
            // 高点も低点も無い
            if sp.kind == "spark" {
                let m = sp.spark_marks;
                p = p.child(div().h(px(2.0)));
                p = p.child(div().text_size(px(us * 10.5)).text_color(chrome.accent)
                    .child(SharedString::from(ui::t!("point_markers").to_string())));
                let mut row = div().flex().flex_row().items_center().gap_1().flex_wrap()
                    .child(lab(ui::t!("markers").to_string()));
                for (id, name, on, which) in [
                    ("spk-hi", ui::t!("high"), m.high, 0u8),
                    ("spk-lo", ui::t!("low"), m.low, 1),
                    ("spk-fi", ui::t!("first"), m.first, 2),
                    ("spk-la", ui::t!("last"), m.last, 3),
                ] {
                    row = row.child(chip(id.into(), name.to_string(), on)
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.shape_edit(move |sp| {
                                let k = &mut sp.spark_marks;
                                match which {
                                    0 => k.high = !k.high,
                                    1 => k.low = !k.low,
                                    2 => k.first = !k.first,
                                    _ => k.last = !k.last,
                                }
                            });
                            this.status = ui::t!("markers_changed").into();
                            cx.notify();
                        })));
                }
                p = p.child(row);
                p = p.child(div().text_size(px(us * 9.5)).text_color(chrome.text2)
                    .child(ui::t!("no_empty_cell_handling")));
            }
            // ---- 中の文字の組み方(テキストボックス。台帳 第2便の [中]) ----
            // **文字が入っているときだけ出す。** 空の図形に段落の設定を
            // 並べても掛ける相手がいない
            if sp.text.is_some() {
                let tf = sp.text_fmt.clone();
                p = p.child(div().h(px(2.0)));
                p = p.child(div().text_size(px(us * 10.5)).text_color(chrome.accent)
                    .child(SharedString::from(ui::t!("text_inside").to_string())));
                // 横の揃え
                let mut row = div().flex().flex_row().items_center().gap_1().flex_wrap()
                    .child(lab(ui::t!("alignment").to_string()));
                for (id, name, a) in [
                    ("shp-al-l", ui::t!("left"), book::HAlign::General),
                    ("shp-al-c", ui::t!("centre"), book::HAlign::Center),
                    ("shp-al-r", ui::t!("right"), book::HAlign::Right),
                ] {
                    let on = tf.align == a;
                    row = row.child(chip(id.into(), name.to_string(), on)
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.shape_edit(move |sp| sp.text_fmt.align = a);
                            this.status = ui::t!("text_alignment_changed").into();
                            cx.notify();
                        })));
                }
                p = p.child(row);
                // 縦の揃え
                let mut row = div().flex().flex_row().items_center().gap_1().flex_wrap()
                    .child(lab(ui::t!("vertical_position").to_string()));
                for (id, name, a) in [
                    ("shp-an-t", ui::t!("top"), book::TextAnchor::Top),
                    ("shp-an-m", ui::t!("centre"), book::TextAnchor::Middle),
                    ("shp-an-b", ui::t!("bottom"), book::TextAnchor::Bottom),
                ] {
                    let on = tf.anchor == a;
                    row = row.child(chip(id.into(), name.to_string(), on)
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.shape_edit(move |sp| sp.text_fmt.anchor = a);
                            this.status = ui::t!("vertical_text_position_changed").into();
                            cx.notify();
                        })));
                }
                p = p.child(row);
                // 箇条書き・縦書き
                let mut row = div().flex().flex_row().items_center().gap_1().flex_wrap()
                    .child(lab(ui::t!("bullets").to_string()));
                for (id, name, b) in [
                    ("shp-bu-n", ui::t!("none"), None),
                    ("shp-bu-c", ui::t!("bullet_dot"), Some(false)),
                    ("shp-bu-1", ui::t!("1"), Some(true)),
                ] {
                    let on = tf.bullet == b;
                    row = row.child(chip(id.into(), name.to_string(), on)
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.shape_edit(move |sp| sp.text_fmt.bullet = b);
                            this.status = ui::t!("list_style_changed").into();
                            cx.notify();
                        })));
                }
                p = p.child(row);
                // 文字の効果と縦書き
                let mut row = div().flex().flex_row().items_center().gap_1().flex_wrap()
                    .child(lab(ui::t!("effects").to_string()));
                row = row.child(chip("shp-tv".into(), ui::t!("vertical_2").to_string(), tf.vertical)
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.shape_edit(|sp| sp.text_fmt.vertical = !sp.text_fmt.vertical);
                        this.status = ui::t!("vertical_writing_toggled").into();
                        cx.notify();
                    })));
                row = row.child(chip("shp-ts".into(), ui::t!("strikethrough").to_string(), tf.strike)
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.shape_edit(|sp| sp.text_fmt.strike = !sp.text_fmt.strike);
                        this.status = ui::t!("strikethrough_toggled").into();
                        cx.notify();
                    })));
                // 上付きと下付きは**同時に立たない**(xlsx の baseline は1つ)
                row = row.child(chip("shp-tsup".into(), ui::t!("superscript").to_string(), tf.sup)
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.shape_edit(|sp| {
                            sp.text_fmt.sup = !sp.text_fmt.sup;
                            if sp.text_fmt.sup { sp.text_fmt.sub = false; }
                        });
                        this.status = ui::t!("superscript_toggled").into();
                        cx.notify();
                    })));
                row = row.child(chip("shp-tsub".into(), ui::t!("subscript").to_string(), tf.sub)
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.shape_edit(|sp| {
                            sp.text_fmt.sub = !sp.text_fmt.sub;
                            if sp.text_fmt.sub { sp.text_fmt.sup = false; }
                        });
                        this.status = ui::t!("subscript_toggled").into();
                        cx.notify();
                    })));
                p = p.child(row);
            }

            Some(p)
        }

    }

    /// The settings of the selected picture, as Euro-Office's ImageSettings shows what a picture
    /// of ours has: the size (width and height, kept in proportion). Turning, flipping, opacity,
    /// the actual size and replacing the picture are not in the model of a picture.
    pub(crate) fn image_settings(&self, cx: &mut Context<Self>, us: f32, chrome: ui::theme::Chrome) -> Option<gpui::Div> {
        let im = self.sheet().images_new.get(self.img_sel?)?;
        let cm = |px_: f32| px_ / 96.0 * 2.54;
        let show = |v: f32| {
            let t = format!("{:.2}", v);
            let t = t.trim_end_matches('0').trim_end_matches('.').to_string();
            format!("{t} {}", ui::t!("rp_cm"))
        };
        let label = |t: String| div().h(px(us * 14.0)).text_size(px(us * 12.0)).text_color(chrome.text).child(SharedString::from(t));
        let spin = |id: &'static str, value: String, width: bool, cx: &mut Context<Self>| {
            let typed = value.split(' ').next().unwrap_or("").to_string();
            ui::controls::spinner(id, value, false, &chrome, us, cx, move |this: &mut Calc, up, _| {
                let now = this.img_sel.and_then(|i| this.sheet().images_new.get(i))
                    .map(|im| if width { im.width_px } else { im.height_px }).unwrap_or(0.0);
                this.image_resize(width, now / 96.0 * 2.54 + if up { 0.1 } else { -0.1 });
            })
            .w(px(us * 78.0)).h(px(us * 24.0)).flex_none()
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.prompt = Some((if width { "img-w" } else { "img-h" }, Editor::new(&typed)));
                cx.notify();
            }))
        };
        let p = div().flex().flex_col().w(px(us * 196.0))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().h(px(us * 16.0)).text_size(px(us * 12.0)).font_weight(gpui::FontWeight::BOLD)
                .text_color(chrome.text).child(ui::t!("rp_size").to_string()))
            .child(div().h(px(us * 3.0)))
            .child(div().flex().flex_row().gap(px(us * 33.0))
                .child(div().flex().flex_col().child(label(ui::t!("rp_image_width").to_string())).child(div().h(px(us * 4.0)))
                    .child(spin("img-w-sp", show(cm(im.width_px)), true, cx)))
                .child(div().flex().flex_col().child(label(ui::t!("rp_image_height").to_string())).child(div().h(px(us * 4.0)))
                    .child(spin("img-h-sp", show(cm(im.height_px)), false, cx))))
            .child(div().h(px(us * 8.0)))
            .child(div().flex().flex_row().child(div().id("img-actual").h(px(us * 24.0)).px(px(us * 14.0)).flex_none().w_auto()
                .flex().flex_row().items_center().justify_center().rounded(px(4.0))
                .border_1().border_color(chrome.control_border).bg(chrome.toolbar)
                .text_size(px(us * 12.0)).text_color(chrome.text)
                .cursor_pointer().hover(move |s| s.bg(chrome.hover))
                .child(ui::t!("ps_normal").to_string())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.image_actual_size();
                    cx.notify()
                }))));
        Some(p)
    }
}
