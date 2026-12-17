//! **ファイルのページの右側**(統合の段8 の本体。2026-08-20)。
//!
//! 文章の画面の `writer/src/filepage.rs` と対になります。左の列は
//! `ui::filemenu::sidebar` が両方に描き、右側 — いま見ているブックの
//! 詳細と操作 — だけがここです。編集の中身なので**画面に残します**。

use crate::Calc;
use gpui::{div, prelude::*, px, rgb, Context, SharedString};
use crate::io::lock_identity;
use kumihan::Editor;

impl Calc {
    /// ファイルのページの右側を組む。
    ///
    /// 単体で動くときは `render` が左の列と並べます。aiseed-office に
    /// 埋め込まれているときは aiseed-office が呼びます。
    /// **返す型は [`gpui::AnyElement`] です**(2026-09-04。統合の段8)。
    /// 文章の画面と同じ形で aiseed-office に置けるようにするためです
    /// The right side of the File page. Embedded in aiseed-office, the editor's own render is not
    /// drawn on this page, so the page gets the keyboard focus, the key handlers and the input
    /// sink here; otherwise no key would reach a text field of the page.
    pub fn file_pane(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let inner = self.file_pane_inner(cx);
        if !self.embedded {
            return inner;
        }
        let root = Calc::key_handlers(
            div().flex_1().relative().overflow_hidden().key_context("jo_sheet").track_focus(&self.focus),
            cx,
        );
        root.child(div().absolute().inset_0().flex().flex_row().child(inner))
            .child(crate::view::InputSink { view: cx.entity() })
            .into_any_element()
    }

    fn file_pane_inner(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let us = self.ui_scale;
        // The Print page has its own layout: settings and preview, no padding, no scrolling
        if self.file_view == 6 {
            return self.print_view(cx).into_any_element();
        }
        // The page follows the theme as Euro-Office's file page does (dark grey in the dark theme)
        let ch = ui::theme::chrome(self.dark, ui::theme::App::Sheet);
        let (page_bg, edge, soft) = if self.dark {
            (ch.toolbar, ch.control_border, ch.hover)
        } else {
            (rgb(0xFFFFFF), rgb(0xC6CDD3), rgb(0xEFF3F6))
        };
        let item_bg = if self.dark { ch.hover } else { rgb(0xE2E6EA) };
        let gray = if self.dark { ch.text3 } else { rgb(0xB6BDC4) };
        let fg = if self.dark { ch.text } else { rgb(0x444B52) };
        let dim = if self.dark { ch.text2 } else { rgb(0x66707A) };
        let mut pane = div().id("file-pane").flex_1().overflow_y_scroll()
            .bg(page_bg).p_8()
            .flex().flex_col().gap_3().text_size(px(us * 12.5)).text_color(fg);
        if self.file_view == 2 {
            // **詳細設定は行の表で持ちます**(統合の段8。2026-09-04)。
            // 描くのは [`ui::filemenu::options`] の1本で、文章の画面と共通です。
            //
            // 器は `~/.config/aiseed-office/settings.toml`
            // (SEKKEI「設定 — 器と言語」。環境変数が一時上書きで優先)
            let rows = self.option_rows();
            pane = pane.child(ui::filemenu::options(
                &ui::filemenu::OptLook { dim, chip: item_bg, scale: us },
                ui::t!("advanced_settings"),
                &ui::tf!("location", ui::settings::path().display()),
                &rows,
                Some(self.btn_box.clone()),
                cx,
                |this: &mut Calc, id: String, cx| this.option_click(&id, cx),
            ));
        } else if self.file_view == 3 {
            // **フォルダから探す**(2026-08-17 発注者。SFIND の写真)。
            // writer と同じ形 — 上に欄、真ん中に当たり、下に窓と「読み込み」
            let field = |this: &Calc, i: usize, ed: &Editor, w: f32, ph: &'static str| {
                let mut s = ed.text().to_string();
                if this.fd_field == i {
                    let c = ed.cursor().min(s.len());
                    s.insert(c, '|');
                }
                div().id(SharedString::from(format!("fd-{i}")))
                    .w(px(us * w)).px_2().py_1().rounded_sm().cursor_pointer()
                    .border_1()
                    .border_color(if this.fd_field == i { rgb(0x1B6E3C) } else { edge })
                    .bg(page_bg)
                    .text_size(px(us * 12.5)).whitespace_nowrap().overflow_hidden()
                    .child(SharedString::from(if s.is_empty() { ph.to_string() } else { s }))
                    .on_click(cx.listener(move |t: &mut Calc, _, _, cx| {
                        t.fd_field = i;
                        cx.notify()
                    }))
            };
            let push_btn = |id: &'static str, label_text: SharedString| {
                div().id(id).px_3().py_1().rounded_sm().cursor_pointer()
                    .border_1().border_color(rgb(0x1B6E3C)).text_color(rgb(0x1B6E3C))
                    .text_size(px(us * 12.0))
                    .hover(|s| s.bg(rgb(0xEAF5EE)))
                    .child(label_text)
            };
            pane = pane
                .child(div().text_size(px(us * 16.0)).font_weight(gpui::FontWeight::BOLD)
                    .child(ui::t!("search_folder")))
                .child(div().flex().flex_row().items_center().gap_2()
                    .child(field(self, 0, &self.fd_term, 280.0, "探す字"))
                    .child(field(self, 1, &self.fd_glob, 120.0, "*.xlsx"))
                    .child(push_btn("fd-dir", ui::t!("choose_folder").into()).on_click(
                        cx.listener(|t: &mut Calc, _, _, cx| { t.find_dir_dialog(cx); cx.notify() })))
                    .child(push_btn("fd-go", ui::t!("search_enter").into()).on_click(
                        cx.listener(|t: &mut Calc, _, _, cx| { t.find_in_folder(); cx.notify() }))))
                .child(div().flex().flex_row().items_center().gap_2()
                    .child(field(self, 2, &self.fd_repl, 280.0, ui::t!("replace_with_ph")))
                    .child(push_btn("fd-repl", ui::t!("replace_all_files").into()).on_click(
                        cx.listener(|t: &mut Calc, _, _, cx| { t.replace_plan(); cx.notify() }))))
                .child(div().text_size(px(us * 11.5)).text_color(dim)
                    .child(SharedString::from(match self.find_dir() {
                        Some(d) => ui::tf!("folder_2", d.display()).to_string(),
                        None => ui::t!("no_folder_chosen_yet").to_string(),
                    })));
            if let Some(plan) = self.fd_plan.clone() {
                // Replace all: the confirmation comes first, and nothing is written before it
                pane = pane.child(ui::filemenu::replace_confirm(
                    &ui::filemenu::ConfirmLook {
                        fg, dim, accent: rgb(0x1B6E3C), hover: rgb(0xEAF5EE),
                        edge, bg: page_bg, scale: us,
                    },
                    &plan,
                    cx,
                    |t: &mut Calc, _cx| t.replace_apply(),
                    |t: &mut Calc, _cx| t.fd_plan = None,
                ));
            } else {
            let mut list = div().id("fd-list")
                .flex_none().h(px(us * 300.0)).overflow_y_scroll()
                .p_2().rounded_sm().bg(page_bg)
                .border_1().border_color(edge)
                .flex().flex_col().gap_0p5().text_size(px(us * 12.0));
            if self.fd_hits.is_empty() {
                list = list.child(div().text_color(dim).child(ui::t!("nothing_searched_yet")));
            }
            for (fi, f) in self.fd_hits.iter().enumerate() {
                list = list.child(div().mt_1().text_color(rgb(0x1B6E3C))
                    .child(SharedString::from(format!(
                        "{}   {}   {}",
                        f.path.file_name().unwrap_or_default().to_string_lossy(),
                        ui::search::human_size(f.size),
                        f.path.parent().map(|d| d.display().to_string()).unwrap_or_default()
                    ))));
                for (hi, h) in f.hits.iter().enumerate() {
                    let on = self.fd_at == Some((fi, hi));
                    let line: String = h.text.chars().take(120).collect();
                    list = list.child(div()
                        .id(SharedString::from(format!("fd-h-{fi}-{hi}")))
                        .px_1().rounded_sm().cursor_pointer()
                        .bg(if on { rgb(0xEAF5EE) } else { gpui::transparent_black().into() })
                        .hover(|s| s.bg(rgb(0xEAF5EE)))
                        .whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(format!("{:05} {line}", h.line)))
                        .on_click(cx.listener(move |t: &mut Calc, _, _, cx| {
                            t.find_peek(fi, hi);
                            cx.notify()
                        })));
                }
            }
            pane = pane.child(list);
            pane = pane.child(div().flex().flex_row().items_center().gap_2()
                .child(push_btn("fd-load", ui::t!("load").into()).on_click(
                    cx.listener(|t: &mut Calc, _, _, cx| { t.find_load(cx); cx.notify() })))
                .child(div().text_size(px(us * 11.5)).text_color(dim)
                    .child(ui::t!("opens_document_chosen_hit"))));
            pane = pane.child(div().id("fd-peek")
                .flex_1().min_h(px(us * 100.0)).overflow_y_scroll()
                .p_2().rounded_sm().bg(page_bg)
                .border_1().border_color(edge)
                .text_size(px(us * 12.0))
                .child(SharedString::from(if self.fd_peek.is_empty() {
                    ui::t!("pick_hit_surroundings_appear").to_string()
                } else {
                    self.fd_peek.clone()
                })));
            }
        } else if self.file_view == 8 {
            // File > New from template: the templates of the folder being worked in and of the
            // user's templates folder. A choice opens a new untitled workbook from it
            let look = ui::filemenu::PaneLook {
                fg, dim, hover: item_bg, scale: us,
            };
            pane = pane.child(ui::filemenu::pane_title(&look, ui::t!("new_template")));
            let list = self.template_list();
            if list.is_empty() {
                pane = pane.child(ui::filemenu::empty_note(&look, ui::t!("no_templates")));
            }
            for (i, q) in list.into_iter().enumerate() {
                pane = pane.child(ui::filemenu::recent_row(&look, i, &q)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.new_from_template(q.clone());
                        cx.notify()
                    })));
            }
        } else if self.file_view == 1 {
            // **最近開いたの面は ui::filemenu の1本**(段8 の3)。
            // 押したときの行き先だけがアプリの物
            let look = ui::filemenu::PaneLook {
                fg, dim, hover: item_bg, scale: us,
            };
            pane = pane.child(ui::filemenu::pane_title(&look, ui::t!("recent")));
            let list = Self::recent_list();
            if list.is_empty() {
                pane = pane.child(ui::filemenu::recent_empty(&look));
            }
            for (i, q) in list.into_iter().enumerate() {
                pane = pane.child(ui::filemenu::recent_row(&look, i, &q)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tab = this.prev_tab;
                        this.open(q.clone());
                        cx.notify()
                    })));
            }
        } else if self.file_view != 5 {
            // 統計(生きた値)とブックの情報(docProps/core.xml から)
            let sheets_n = self.book.sheets.len();
            let mut cells_n = 0usize;
            let mut formulas_n = 0usize;
            for sh in &self.book.sheets {
                cells_n += sh.cells.len();
                // A large table keeps its cells in columns: the header and the rows
                if let Some(d) = &sh.data {
                    cells_n += d.cols() * (d.rows() + 1);
                }
                formulas_n +=
                    sh.cells.values().filter(|c| c.formula.is_some()).count();
            }
            let shapes_n: usize = self
                .book
                .sheets
                .iter()
                .map(|s| {
                    s.shapes.len() + s.shapes_new.len() + s.images.len()
                        + s.images_new.len()
                })
                .sum();
            // Euro-Office's sizes (filemenu.less, #panel-info): the header 16 px, a section title
            // 14 px bold, the text 11 px, the label column 164 px, the fields 200 px
            // The labels and the values use the normal text colour at 12 px, a row is 16 px high,
            // a section title 22 px, the property boxes 200 x 24 px with 10 px between them
            // (the same as the document info page of the writer)
            let info_fg = ch.text;
            let title = |t: &'static str| div().h(px(us * 22.0)).line_height(px(us * 22.0)).text_size(px(us * 14.0)).font_weight(gpui::FontWeight::BOLD).text_color(info_fg).child(t);
            pane = pane.text_size(px(us * 12.0)).text_color(info_fg)
                .child(div().text_size(px(us * 16.0)).mb(px(us * 13.0)).child(ui::t!("workbook_info")))
                .child(title(ui::t!("fm_general")));
            let general = |k: &'static str, v: SharedString| {
                div().flex().flex_row().h(px(us * 16.0)).line_height(px(us * 16.0)).child(div().w(px(us * 164.0)).flex_none().child(k)).child(v)
            };
            if let Some(dir) = self.path.as_ref().and_then(|p| p.parent()) {
                pane = pane.child(general(ui::t!("fm_location"), SharedString::from(dir.display().to_string())));
            }
            let meta = self.path.as_ref().and_then(|p| std::fs::metadata(p).ok());
            let stamp = |t: Option<std::time::SystemTime>| -> Option<SharedString> {
                let secs = t?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
                let o = std::process::Command::new("date").arg("-d").arg(format!("@{secs}")).arg("+%Y/%m/%d %H:%M").output().ok()?;
                o.status.success().then(|| SharedString::from(String::from_utf8_lossy(&o.stdout).trim().to_string()))
            };
            if let Some(t) = stamp(meta.as_ref().and_then(|m| m.modified().ok())) {
                pane = pane.child(general(ui::t!("fm_modified"), t));
            }
            if let Some(t) = stamp(meta.as_ref().and_then(|m| m.created().ok())) {
                pane = pane.child(general(ui::t!("fm_created"), t));
            }
            pane = pane.child(title(ui::t!("statistics")).mt(px(us * 9.0)));
            // **印を付ける。** 見出し(「統計」)は t! に包んであるのに
            // 行の名前は裸だったので、ポルトガル語で開くと見出しだけが
            // 訳されて中身が日本語のまま並んでいた(2026-08-11、実機で
            // 見つけた)。文言の門番は**印の付いた文しか見られない**ので、
            // 包み忘れは検査を通り抜ける
            for (k, v) in [
                (ui::t!("sheets"), sheets_n),
                (ui::t!("cells_use"), cells_n),
                (ui::t!("formula_cells"), formulas_n),
                (ui::t!("shapes_images"), shapes_n),
            ] {
                pane = pane.child(div().flex().flex_row().h(px(us * 16.0)).line_height(px(us * 16.0))
                    .child(div().w(px(us * 164.0)).flex_none().child(k))
                    .child(SharedString::from(format!("{v}"))));
            }
            pane = pane.child(title(ui::t!("properties")).mt(px(us * 9.0)));
            let mut props_col = div().flex().flex_col().gap(px(us * 10.0));
            // 著者は**何人でも**(dc:creator は `;` 区切り)。
            // 一人ずつ札にして、× で外し、「＋」で足す
            let mut authors = div().flex().flex_row().flex_wrap().gap_1();
            for (i, who) in self.book.props.creators.iter().enumerate() {
                authors = authors.child(div()
                    .flex().flex_row().items_center().gap_1()
                    .px_2().py_0p5().rounded_sm()
                    .bg(soft).border_1().border_color(edge)
                    .child(SharedString::from(who.clone()))
                    .child(div()
                        .id(SharedString::from(format!("prop-author-x{i}")))
                        .px_1().cursor_pointer().text_color(gray)
                        .hover(move |s| s.text_color(rgb(0xB00020)))
                        .child("×")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if i < this.book.props.creators.len() {
                                let who = this.book.props.creators.remove(i);
                                this.dirty = true;
                                this.status = ui::tf!("removed_author", who).into();
                            }
                            cx.notify()
                        }))));
            }
            authors = authors.child(div()
                .id("prop-author-add")
                .px_2().py_0p5().rounded_sm().cursor_pointer()
                .border_1().border_color(edge).text_color(gray)
                .hover(move |s| s.bg(item_bg))
                .child(ui::t!("add_author_2"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.prompt = Some(("prop-author-add", Editor::new("")));
                    cx.notify()
                })));
            props_col = props_col.child(div().flex().flex_row().items_center().min_h(px(us * 24.0))
                .child(div().w(px(us * 164.0)).flex_none().child(ui::t!("author")))
                .child(authors));
            let pr = &self.book.props;
            for (k, v, kind) in [
                (ui::t!("title"), pr.title.clone(), "prop-title"),
                (ui::t!("tags"), pr.keywords.clone(), "prop-keywords"),
                (ui::t!("subject"), pr.subject.clone(), "prop-subject"),
                (ui::t!("comment"), pr.description.clone(), "prop-desc"),
            ] {
                let empty = v.is_empty();
                let init = v.clone();
                props_col = props_col.child(div().flex().flex_row().items_center().h(px(us * 24.0))
                    .child(div().w(px(us * 164.0)).flex_none().child(k))
                    .child(div()
                        .id(SharedString::from(kind))
                        .w(px(us * 200.0)).h(px(us * 24.0)).flex().items_center().px_1().rounded_sm()
                        .border_1().border_color(if self.dark { edge } else { rgb(0xCFCFCF) })
                        .cursor_pointer()
                        .hover(move |s| s.bg(item_bg))
                        .whitespace_nowrap().overflow_hidden()
                        .text_color(if empty { gray } else { info_fg })
                        .child(SharedString::from(if empty {
                            ui::t!("add_text").to_string()
                        } else {
                            v
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.prompt = Some((kind, Editor::new(&init)));
                            cx.notify()
                        }))));
            }
            // カスタムプロパティ(docProps/custom.xml)。決まった5項目では
            // 足りないものを、名前・型・値で自分で足す
            pane = pane.child(props_col);
            pane = pane.child(title(ui::t!("custom_properties")).mt(px(us * 9.0)));
            for (i, p) in self.book.props.custom.iter().enumerate() {
                use book::CustomVal;
                let (kind, val) = match &p.value {
                    CustomVal::Text(t) => (ui::t!("character").to_string(), t.clone()),
                    CustomVal::Number(n) => (ui::t!("number").to_string(), format!("{n}")),
                    CustomVal::Date(d) => (ui::t!("date").to_string(), d.clone()),
                    CustomVal::Bool(b) => (ui::t!("yes_no").to_string(),
                        if *b { ui::t!("yes") } else { ui::t!("no") }.to_string()),
                    // 型を知らない値。**見せるが打ち直させない**
                    CustomVal::Other(t, v) => (t.clone(), v.clone()),
                };
                let linked = p.link.is_some();
                pane = pane.child(div().flex().flex_row().items_center()
                    .child(div().w(px(us * 164.0)).flex_none().text_color(dim)
                        .whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(if linked {
                            // 内容にリンクしている札。繋ぎ直しはしないが外しもしない
                            format!("🔗 {}", p.name)
                        } else {
                            p.name.clone()
                        })))
                    .child(div().w(px(90.0)).text_color(gray).text_size(px(us * 11.5))
                        .child(SharedString::from(kind)))
                    .child(div().w(px(230.0)).whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(val)))
                    .child(div()
                        .id(SharedString::from(format!("prop-custom-x{i}")))
                        .px_1().cursor_pointer().text_color(gray)
                        .hover(move |s| s.text_color(rgb(0xB00020)))
                        .child("×")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if i < this.book.props.custom.len() {
                                let p = this.book.props.custom.remove(i);
                                this.dirty = true;
                                this.status =
                                    ui::tf!("removed_property", p.name).into();
                            }
                            cx.notify()
                        }))));
            }
            pane = pane.child(div()
                .id("prop-custom-add")
                .w(px(us * 200.0)).px_2().py_1().rounded_sm().cursor_pointer()
                .border_1().border_color(edge).text_color(gray)
                .hover(move |s| s.bg(item_bg))
                .child(ui::t!("add_property"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.prop_add = None;
                    this.prompt = Some(("prop-add-name", Editor::new("")));
                    cx.notify()
                })));
            pane = pane.child(div().text_size(px(us * 11.5)).text_color(dim)
                .child(ui::t!("click_field_type_enter_records")));
        }
        if self.file_view == 5 {
            // **保護の一覧**(2026-08-21 の D群)。前は左の列の「保護する」を
            // 押すとリボンの保護タブへ飛ぶだけで、いま何が掛かっているのかは
            // どこにも出ていませんでした。Excel のファイルタブと同じく、
            // **今の状態を並べて、そこから変えられる**形にします
            // ボタンは**自分の場所を控えます**。控えが無いと、点検の道具は
            // 座標を当てるしかありません(2026-08-21 にソルバーで踏んだ型)
            let boxes = self.btn_box.clone();
            let line = move |label: SharedString, state: SharedString, on: bool,
                      btn: SharedString, id: &'static str, cmd: &'static str,
                      cx: &mut Context<Self>| {
                let rec = boxes.clone();
                let record = gpui::canvas(move |b: gpui::Bounds<gpui::Pixels>, _, _| {
                    rec.borrow_mut().insert(id, (
                        f32::from(b.origin.x), f32::from(b.origin.y),
                        f32::from(b.size.width), f32::from(b.size.height),
                    ));
                }, |_, _: (), _, _| {}).absolute().size_full();
                div().flex().flex_row().items_center().gap_2()
                    .child(div().w(px(us * 190.0)).text_color(dim).child(label))
                    .child(div().w(px(us * 250.0))
                        .text_color(if on { rgb(0x37A16C) } else { gray })
                        .child(state))
                    .child(div().id(id).relative()
                        .px_3().py_1().rounded_sm().cursor_pointer().bg(item_bg)
                        .hover(move |s| s.bg(rgb(0xD3D9DE)))
                        .child(record)
                        .child(btn)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            // ファイルのページからは編集の画面へ戻してから走らせる。
                            // 小窓やパネルはこちらの面には出ません
                            this.tab = this.prev_tab;
                            this.file_view = 0;
                            this.run_cmd(cmd, cx);
                            cx.notify()
                        })))
            };
            let sh = self.sheet().name.clone();
            let protected = self.sheet().protected;
            let crypt = self.encrypt_pw.is_some();
            let suggest = self.book.read_only_rec;
            pane = pane
                .child(div().text_size(px(us * 16.0))
                    .font_weight(gpui::FontWeight::BOLD)
                    .child(ui::t!("protect_workbook")))
                .child(div().text_color(dim)
                    .child(ui::t!("what_force_now_pressing")))
                .child(div().h(px(6.0)))
                .child(line(ui::t!("encrypt_password").into(),
                    if crypt {
                        ui::t!("next_save").into()
                    } else {
                        ui::t!("not_set").into()
                    },
                    crypt,
                    if crypt { ui::t!("change_remove") } else { ui::t!("set_password") }.into(),
                    "f-prot-encrypt", "prot-encrypt", cx))
                .child(line(ui::t!("protect_sheet_2").into(),
                    if protected {
                        ui::tf!("protected", sh).into()
                    } else {
                        ui::tf!("not_protected", sh).into()
                    },
                    protected,
                    if protected { ui::t!("unprotect") } else { ui::t!("protect_sheet_3") }.into(),
                    "f-prot-doc", "prot-doc", cx))
                .child(line(ui::t!("allowed_while_protected").into(),
                    SharedString::from(crate::util::protect_allow_summary(
                        &self.sheet().protect_allow)),
                    false,
                    ui::t!("choose").into(), "f-prot-allow", "prot-allow", cx))
                .child(line(ui::t!("suggest_read_only").into(),
                    if suggest {
                        ui::t!("recommended_not_lock").into()
                    } else {
                        ui::t!("not_recommended").into()
                    },
                    suggest,
                    if suggest { ui::t!("cancel") } else { ui::t!("recommend") }.into(),
                    "f-prot-ro", "read-only-rec", cx))
                .child(line(ui::t!("final").into(),
                    if self.final_mark() {
                        ui::t!("marked_final_not_lock").into()
                    } else {
                        ui::t!("not_marked").into()
                    },
                    self.final_mark(),
                    if self.final_mark() { ui::t!("remove_mark") } else { ui::t!("mark_final") }.into(),
                    "f-prot-final", "final-mark", cx))
                .child(line(ui::t!("digital_signature").into(),
                    match self.path.as_deref() {
                        Some(p) if ops::sig_path_for(p).exists() =>
                            ui::t!("there_signature_file_next").into(),
                        Some(_) => ui::t!("not_signed").into(),
                        None => ui::t!("not_file_yet").into(),
                    },
                    self.path.as_deref().is_some_and(|p| ops::sig_path_for(p).exists()),
                    ui::t!("sign_verify").into(), "f-prot-sign", "prot-sign", cx))
                .child(div().h(px(6.0)))
                .child(div().text_size(px(us * 11.5)).text_color(dim)
                    .child(ui::t!("sheet_protection_read_only")));
        }
        pane.into_any_element()
    }
}

impl Calc {
    /// **詳細設定に並べる行**(統合の段8。2026-09-04)。
    ///
    /// 文章の画面の同じ関数と**並びを揃えます**。違うのは、表だけが持つ
    /// 「参照形式」(A1 / R1C1)の行です
    pub(crate) fn option_rows(&self) -> Vec<ui::filemenu::OptRow> {
        use ui::filemenu::{OptCell, OptRow};
        let lang = ui::settings::get("language").unwrap_or_else(|| "ja".into());
        // The sections of Euro-Office's advanced settings; what only this program has (the
        // Python and the AI destination) is under a heading of its own at the end
        let mut rows = vec![
            OptRow::head(ui::t!("fm_sec_edit")),
            // **反復計算はブックが持ちます**(xlsx の `calcPr`)。文章の画面は
            // 置き場が無いのでアプリの設定です — そこだけ違います
            OptRow::one(ui::t!("iterative_calculation_circular_references"), "set-iter",
                        match self.book.calc_iter {
                            Some((n, d)) => ui::tf!("max_passes_change", n, d),
                            None => ui::t!("off_switch").to_string(),
                        }),
            OptRow::check(ui::t!("math_autocorrect"), "set-autocorrect", self.autocorrect),
            OptRow::head(ui::t!("fm_sec_collab")),
            OptRow::one(ui::t!("comment_signature"), "set-username",
                        ui::settings::get("user_name")
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| ui::t!("anonymous").into())),
            OptRow::head(ui::t!("fm_sec_appearance")),
            OptRow::one(ui::t!("interface_theme_light_dark"), "set-theme",
                        if self.dark { ui::t!("dark") } else { ui::t!("light") }),
            OptRow {
                label: ui::t!("ui_text_size").to_string(),
                cells: vec![
                    OptCell::Button { id: "set-ui-minus".into(), text: "−".into() },
                    OptCell::Text(format!("{}%", (self.ui_scale * 100.0).round() as i32)),
                    OptCell::Button { id: "set-ui-plus".into(), text: "+".into() },
                ],
                gap: false,
            },
            OptRow::head(ui::t!("fm_sec_workspace")),
            OptRow::one(ui::t!("language_ribbon_messages"), "set-lang",
                        ui::language_label(&lang).to_string()),
            // **参照形式は表だけ**(A1 / R1C1)
            OptRow::check(ui::t!("fm_r1c1"), "set-refstyle", self.book.r1c1),
            // How xlsx files are read (decided 2026-09-23/24): the Excel that
            // made them (column widths), the date system, and the time zone.
            // They take effect from the next xlsx that is opened
            OptRow::one(ui::t!("xlsx_open_made_by"), "set-xlsx-platform",
                        match crate::io::xlsx_read_options().platform {
                            book::Platform::Mac => "Mac",
                            book::Platform::Windows => "Windows",
                        }),
            OptRow::one(ui::t!("xlsx_open_dates"), "set-xlsx-dates",
                        match crate::io::xlsx_read_options().date1904 {
                            None => ui::t!("as_in_file").to_string(),
                            Some(false) => "1900".to_string(),
                            Some(true) => "1904".to_string(),
                        }),
            OptRow::one(ui::t!("time_zone_when_opening"), "set-time-zone",
                        crate::io::xlsx_read_options().time_zone
                            .unwrap_or_else(|| ui::tf!("this_computer_zone", book::tz::machine_zone()).to_string())),
            OptRow::head(ui::t!("fm_sec_other")),
            // **使う Python は人が選べます**(2026-09-04 発注者「自由に環境が
            // 選択できるのがいい」)。同梱はやめたので、機械にある物か、
            // 開いているフォルダの `.venv` を使います。
            //
            // 押すと**この機械で見つかった物が並びます**。既定は開いている
            // フォルダの `.venv` です(いちばん上)
            OptRow::one(ui::t!("python_location"), "set-python",
                        pyrun::find_python().display().to_string()),
            // **宛先の一覧は設定のファイルが正本**(2026-09-04 発注者
            // 「AI model を自由に設定」)。ここに出るのは `[[ai]]` に**書いた
            // 行だけ**です — 鍵の環境変数から見つけた提供元と、動いている
            // 手元のモデルは自動で並ぶので、消す物がありません
            OptRow::one(ui::t!("ai_destination"), "set-ai", self.agent_dest_label()),
        ];
        rows.extend(ui::env_rows(&lock_identity()).into_iter().map(|(k, v)| OptRow::view(k, v)));
        // **書いた宛先を並べます**(押している間だけ)。消すのはここから、
        // 足す・直すは設定のファイルを開いて書きます — 名前・URL・モデル名・
        // 鍵の環境変数の4つを1つの窓で打たせるより、**書いてある物を
        // そのまま見せる**方が分かります(アプリ自身が文書エディタです)
        if self.ai_editing {
            let mine = face::settings::parse_ai_list(
                &std::fs::read_to_string(ui::settings::path()).unwrap_or_default(),
            );
            let at = rows.iter().position(|r| {
                matches!(r.cells.first(),
                         Some(ui::filemenu::OptCell::Button { id, .. }) if id == "set-ai")
            });
            if let Some(at) = at {
                let mut k = 1;
                if mine.is_empty() {
                    rows.insert(at + k, OptRow::view("", ui::t!("ai_list_empty_write_settings")));
                    k += 1;
                }
                for (i, d) in mine.iter().enumerate() {
                    rows.insert(
                        at + k + i,
                        OptRow::one(
                            format!("{}  {}", d.name, if d.model.is_empty() { d.url.clone() } else { d.model.clone() }),
                            format!("ai-del:{i}"),
                            ui::t!("delete").to_string(),
                        ),
                    );
                }
                rows.insert(
                    at + k + mine.len(),
                    OptRow::one(
                        ui::t!("settings_file"),
                        "ai-open-settings",
                        ui::t!("open").to_string(),
                    ),
                );
            }
        }
        // **見つかった Python を、その行のすぐ下に並べます**(押している間だけ)。
        //
        // 下にまとめて足すと「AI の宛先」の後に出て、何の一覧か分かりません。
        // いま使っている物には ● を付けます — **道は正して比べます**
        // (`find_python` は綴りからの相対の道を返すことがあります)
        if let Some(cands) = &self.py_picking {
            let now = std::fs::canonicalize(pyrun::find_python()).ok();
            let at = rows.iter().position(|r| {
                matches!(r.cells.first(),
                         Some(ui::filemenu::OptCell::Button { id, .. }) if id == "set-python")
            });
            if let Some(at) = at {
                for (i, c) in cands.iter().enumerate() {
                    let onaji = std::fs::canonicalize(c).ok() == now;
                    rows.insert(
                        at + 1 + i,
                        OptRow::one(
                            format!("{} {}", if onaji { "●" } else { "○" }, c.display()),
                            // 番号は押しの側で拾います(`python:3`)
                            format!("python:{i}"),
                            ui::t!("use_this").to_string(),
                        ),
                    );
                }
            }
        }
        // The folders whose macros are trusted, each with a button that takes the trust away
        rows.extend(ui::filemenu::trust_rows());
        rows
    }

    /// Runs what the API pressed (`press` and `option`): a ribbon button, Esc,
    /// or a row of the advanced settings (`opt:<id>`). The standalone calc
    /// and the combined app both call this
    pub fn run_pressed(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(opt) = id.strip_prefix("opt:") {
            self.press_option(opt, cx);
        } else if id == "escape" {
            self.cancel_now(cx)
        } else if id == "msg-yes" || id == "msg-no" {
            self.answer_msg(id == "msg-yes");
            cx.notify();
        } else if id == ui::notice::TRUST_ID {
            self.trust_open_folder(cx)
        } else if id == ui::notice::CLOSE_ID {
            self.close_folder_notice();
            cx.notify();
        } else if id.starts_with("md:") {
            self.macro_drive(id, cx)
        } else if let Some(entry) = id.strip_prefix("pick:") {
            // A few rows of menus that open a dialog, by their ids, so that the dialogs can be
            // driven from the API
            match entry {
                "cond-new" => {
                    self.commit();
                    self.open_cf_edit(None, None);
                }
                "cond-manage" => self.open_cf_manager(),
                "numfmt-more" => self.open_numfmt(),
                other => self.pick_plain(other, cx),
            }
        } else {
            self.run_cmd(id, cx)
        }
    }

    /// Shows the advanced settings and presses the row `id` there (the API's
    /// `option` command). An empty id only shows the page
    pub(crate) fn press_option(&mut self, id: &str, cx: &mut Context<Self>) {
        self.prev_tab = self.tab.max(1);
        self.tab = 0;
        self.file_view = 2;
        if !id.is_empty() {
            self.option_click(id, cx);
        }
    }

    /// 詳細設定の行が押されたとき。
    pub(crate) fn option_click(&mut self, id: &str, cx: &mut Context<Self>) {
        match id {
            "set-lang" => self.status = ui::cycle_language().into(),
            "set-theme" => self.run_cmd("darkmode", cx),
            "set-ui-minus" => self.run_cmd("ui-smaller", cx),
            "set-ui-plus" => self.run_cmd("ui-bigger", cx),
            id if id.starts_with(ui::filemenu::UNTRUST_PREFIX) => {
                if let Some((dir, r)) = ui::filemenu::untrust_click(id) {
                    self.status = match r {
                        Ok(()) => {
                            // The folder's macros stop at once, as they start at once on trust
                            crate::py::refresh_udfs();
                            self.after_udfs_changed();
                            ui::ribbon::refresh_user_cmds();
                            if let Some(dlg) = self.macro_dlg.as_mut() {
                                dlg.reload_from(crate::py::binder());
                            }
                            ui::tf!("trust_removed", dir.display().to_string()).into()
                        }
                        Err(e) => e.into(),
                    };
                }
            }
            "set-username" => {
                // Back to the sheet first, as for the time zone below: the
                // combined app hides the calc view while it shows the file page
                self.tab = self.prev_tab.max(1);
                let cur = ui::settings::get("user_name").unwrap_or_default();
                self.prompt = Some(("user-name", Editor::new(&cur)));
            }
            "set-iter" => self.run_cmd("calc-iter", cx),
            // Each press moves to the next choice; the value is kept in
            // settings.toml and used from the next xlsx that is opened
            "set-xlsx-platform" => {
                let next = match crate::io::xlsx_read_options().platform {
                    book::Platform::Windows => "mac",
                    book::Platform::Mac => "windows",
                };
                ui::settings::set("xlsx_platform", next);
                self.status = ui::tf!("used_next_xlsx_open",
                                      if next == "mac" { "Mac" } else { "Windows" }).into();
            }
            "set-xlsx-dates" => {
                let (next, shown) = match crate::io::xlsx_read_options().date1904 {
                    None => ("1900", "1900".to_string()),
                    Some(false) => ("1904", "1904".to_string()),
                    Some(true) => ("file", ui::t!("as_in_file").to_string()),
                };
                ui::settings::set("xlsx_dates", next);
                self.status = ui::tf!("used_next_xlsx_open", shown).into();
            }
            "set-time-zone" => {
                // Go back to the sheet first: in the combined app the file page
                // is drawn by aiseed-office and hides the calc view, where the
                // input panel is drawn
                self.tab = self.prev_tab.max(1);
                let cur = ui::settings::get("time_zone").unwrap_or_default();
                self.prompt = Some(("time-zone", Editor::new(&cur)));
            }
            "set-refstyle" => self.run_cmd("ref-style", cx),
            "set-autocorrect" => {
                let (on, msg) = ui::toggle_math_autocorrect(self.autocorrect, !cfg!(test));
                self.autocorrect = on;
                self.status = msg.into();
            }
            // **Python を選び直す**(2026-09-04)。設定に控えて、その場から効かせます。
            // 空にすると「決めていない」に戻り、いつもの探し方(開いている
            // フォルダの `.venv` → python3)になります
            "set-python" => {
                self.py_picking = match self.py_picking {
                    Some(_) => None,
                    // 探すのは**開く時だけ**です(描くたびに走ると遅くなります)
                    None => Some(pyrun::python_candidates()),
                };
            }
            id if id.starts_with("python:") => {
                if let (Ok(i), Some(c)) =
                    (id["python:".len()..].parse::<usize>(), self.py_picking.clone())
                {
                    if let Some(p) = c.get(i) {
                        ui::settings::set("python", &p.display().to_string());
                        pyrun::set_python(Some(p.clone()));
                        self.status = ui::tf!("python_chosen", p.display().to_string()).into();
                    }
                }
                self.py_picking = None;
            }
            // **押すと、書いた宛先が並びます**(消す・設定のファイルを開く)
            "set-ai" if !self.ai_editing => {
                self.ai_editing = true;
            }
            "set-ai" if self.ai_editing => {
                self.ai_editing = false;
            }
            id if id.starts_with("ai-del:") => {
                let mut mine = face::settings::parse_ai_list(
                    &std::fs::read_to_string(ui::settings::path()).unwrap_or_default(),
                );
                if let Ok(i) = id["ai-del:".len()..].parse::<usize>() {
                    if i < mine.len() {
                        let na = mine.remove(i).name;
                        self.status = match face::settings::set_ai_list(&mine) {
                            Ok(()) => ui::tf!("ai_destination_deleted", na).into(),
                            Err(e) => e.into(),
                        };
                    }
                }
            }
            // **足す・直すは設定のファイルを開いて書きます。** 名前・URL・
            // モデル名・鍵の環境変数の4つを窓で打たせるより、書いてある物を
            // そのまま見せる方が分かります(アプリ自身が文書エディタです)
            "ai-open-settings" => {
                let p = ui::settings::path();
                if !p.exists() {
                    if let Some(d) = p.parent() {
                        let _ = std::fs::create_dir_all(d);
                    }
                    let _ = std::fs::write(&p, ui::filemenu::AI_EXAMPLE);
                }
                self.open_request = Some(p);
                self.ai_editing = false;
            }
            _ => {}
        }
    }
}
