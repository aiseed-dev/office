//! The dialogs and small windows that the window of the sheet draws
use crate::*;

impl Calc {
    /// Insert Function: the list of functions with a search box and a group
    pub(crate) fn view_fn_panel(&self, us: f32, chrome: ui::theme::Chrome, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        self.fn_dlg.as_ref().map(|d| {
            let list = fn_filtered(d.search.text(), d.group);
            let sel = d.sel.min(list.len().saturating_sub(1));
            let mut search_t = d.search.text().to_string();
            let cur = d.search.cursor().min(search_t.len());
            search_t.insert(cur, '|');
            // 分類は本家と同じ引き出し。開いている間は下の一覧の箱に
            // 分類を出す(重ね描きの順に頼らない)
            let cat_head = ui::controls::combo(
                "fn-cat",
                if d.group == FN_RECENT { ui::t!("fn_cat_last10") } else { fn_group_label(FN_GROUPS[d.group.min(FN_GROUPS.len() - 1)]) },
                d.open, true, &chrome, us, cx,
                |this: &mut Calc, _| {
                    if let Some(d) = &mut this.fn_dlg {
                        d.open = !d.open;
                    }
                },
            ).flex_1();
            // The list scrolls (wheel, thin bar, arrow keys keep the selected row in view)
            if !d.open {
                // Back to the row when the selection, the group or the search text changes
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                (d.group, d.search.text()).hash(&mut h);
                self.thin_fn.keep_in_view(sel, h.finish());
            }
            let mut lst = div().id("fn-list").flex().flex_col().size_full().overflow_y_scroll()
                .track_scroll(&self.thin_fn.handle);
            if d.open {
                // "10 last used" stands first, as in Euro-Office
                for (gi, g) in std::iter::once(&"\u{1}recent").chain(FN_GROUPS.iter()).enumerate() {
                    let gi = if gi == 0 { FN_RECENT } else { gi - 1 };
                    let on = gi == d.group;
                    lst = lst.child(div()
                        .id(SharedString::from(format!("fng{gi}")))
                        .px_2().py_0p5().text_size(px(us * 12.5)).flex_none()
                        .bg(if on { chrome.hover } else { chrome.toolbar })
                        .text_color(chrome.text)
                        .cursor_pointer()
                        .hover(|s| s.bg(chrome.hover))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(
                            move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.thin_fn.reset();
                                if let Some(d) = &mut this.fn_dlg {
                                    d.group = gi;
                                    d.sel = 0;
                                    d.open = false;
                                }
                                cx.notify();
                            }))
                        .child(SharedString::from(if gi == FN_RECENT { ui::t!("fn_cat_last10") } else { fn_group_label(g) })));
                }
            } else if list.is_empty() {
                lst = lst.child(div().px_2().py_1().text_size(px(us * 12.5))
                    .text_color(chrome.text2)
                    .child(ui::t!("no_function_matches")));
            }
            for (i, f) in list.iter().enumerate().filter(|_| !d.open) {
                let on = i == sel;
                lst = lst.child(div()
                    .id(SharedString::from(format!("fnr{i}")))
                    .px(px(us * 6.0)).h(px(us * 23.0)).flex().items_center().flex_none()
                    .border_b_1().border_color(chrome.divider)
                    .text_size(px(us * 11.0))
                    .bg(if on { chrome.pressed } else { chrome.toolbar })
                    .text_color(chrome.text)
                    .cursor_pointer()
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(
                        move |this, e: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            if let Some(d) = &mut this.fn_dlg {
                                d.sel = i;
                            }
                            if e.click_count >= 2 {
                                this.fn_next();
                            }
                            cx.notify();
                        }))
                    .child(SharedString::from(f.name)));
            }
            let lst = div().relative().h(px(us * 168.0))
                .border_1().border_color(chrome.control_border).rounded_sm().bg(chrome.toolbar)
                .child(lst)
                .child(self.thin_fn.element("fn-bar", &chrome, us));
            let (syntax, desc) = list
                .get(sel)
                .map(|f| (format!("{}{}", f.name, f.args()), f.desc().to_string()))
                .unwrap_or_default();
            // Euro-Office's Insert function window: the search field first, the group, the
            // list, then the syntax and the description; OK and Cancel at the foot
            let close_x = div().id("fn-x")
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.fn_dlg = None;
                    cx.notify();
                }));
            let ok_btn = crate::dlg::primary(&chrome, us, "fn-next", ui::t!("ok"))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.fn_next();
                    cx.notify();
                }));
            let cancel_btn = crate::dlg::plain(&chrome, us, "fn-cancel", ui::t!("cancel"))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.fn_dlg = None;
                    cx.notify();
                }));
            let label = move |t: &'static str| {
                div().text_size(px(us * 12.0)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(chrome.text).child(t)
            };
            self.dialog_overlay()
                .child(crate::dlg::frame(&chrome, us, 375.0, ui::t!("ctx_insert_function"), close_x)
                    .child(crate::dlg::body(us)
                        .child(crate::dlg::field(&chrome, us, true)
                            .text_color(if search_t == "|" { chrome.text3 } else { chrome.text })
                            .child(SharedString::from(if search_t == "|" {
                                format!("|{}", ui::t!("fd_search"))
                            } else {
                                search_t
                            })))
                        .child(label(ui::t!("fd_group")))
                        .child(div().flex().flex_row().items_center().child(cat_head))
                        .child(label(ui::t!("fd_list")))
                        .child(lst)
                        .child(div().text_size(px(us * 12.0)).text_color(chrome.text)
                            .child(SharedString::from(syntax)))
                        .child(div().text_size(px(us * 12.0)).text_color(chrome.text)
                            .min_h(px(us * 40.0))
                            .child(SharedString::from(desc))))
                    .child(crate::dlg::footer(us, ok_btn, cancel_btn)))
        })
        .map(|e| e.into_any_element())
    }

    /// The arguments of a function, with the result so far
    pub(crate) fn view_fn_args_panel(&self, us: f32, chrome: ui::theme::Chrome, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        self.fn_args.as_ref().map(|a| {
            // Euro-Office's window: the boxes stand in a bordered area, each with "= value" after it
            let mut rows_el = div().flex().flex_col().gap(px(us * 4.0)).p(px(us * 8.0)).h(px(us * 160.0))
                .border_1().border_color(chrome.control_border).rounded(px(2.0));
            for (i, (name, opt)) in a.names.iter().enumerate() {
                let on = i == a.focus;
                let mut t = a.eds[i].text().to_string();
                if on {
                    let cur = a.eds[i].cursor().min(t.len());
                    t.insert(cur, '|');
                }
                let shown = a.arg_results.get(i).filter(|v| !v.is_empty()).cloned();
                rows_el = rows_el.child(div()
                    .id(SharedString::from(format!("fna{i}")))
                    .flex().flex_row().items_center().gap(px(us * 6.0)).h(px(us * 28.0))
                    .cursor_text()
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(a) = &mut this.fn_args {
                            a.focus = i;
                        }
                        cx.notify();
                    }))
                    .child(div().w(px(us * 70.0)).flex_none().text_size(px(us * 11.0))
                        .when(!*opt, |d| d.font_weight(gpui::FontWeight::BOLD))
                        .text_color(chrome.text)
                        .whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(name.clone())))
                    .child(div().w(px(us * 285.0)).flex_none().h(px(us * 22.0)).flex().items_center().px_2().bg(chrome.toolbar)
                        .border_1()
                        .border_color(if on { chrome.primary } else { chrome.control_border })
                        .rounded(px(2.0)).text_size(px(us * 12.0))
                        .whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(t)))
                    .child(div().flex_1().min_w(px(0.0)).text_size(px(us * 11.0)).text_color(chrome.text2)
                        .whitespace_nowrap().overflow_hidden()
                        .child(SharedString::from(match shown { Some(v) => format!("= {v}"), None => String::new() }))));
            }
            // いまの欄の説明(本家の ad — 引数順。可変長は最後の1つが代表)
            let arg_hint = a
                .names
                .get(a.focus)
                .map(|(n, _)| {
                    let d = a.f.arg_desc().get(a.focus)
                        .or(a.f.arg_desc().last())
                        .copied()
                        .unwrap_or("");
                    format!("{n}: {d}")
                })
                .unwrap_or_default();
            let close_x = div().id("fna-x")
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.fn_args = None;
                    cx.notify();
                }));
            let ok_btn = crate::dlg::primary(&chrome, us, "fna-ok", ui::t!("ok"))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.fn_args_ok();
                    cx.notify();
                }));
            let cancel_btn = crate::dlg::plain(&chrome, us, "fna-cancel", ui::t!("cancel"))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.fn_args = None;
                    cx.notify();
                }));
            // Back to the list of functions is ours (Euro-Office closes the window)
            let back_btn = crate::dlg::plain(&chrome, us, "fna-back", ui::t!("back_2"))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.fn_args = None;
                    this.thin_fn.reset();
                    this.fn_dlg = Some(FnDlg {
                        search: Editor::new(""),
                        group: FN_RECENT,
                        sel: 0,
                        open: false,
                    });
                    cx.notify();
                }));
            self.dialog_overlay()
                .child(crate::dlg::frame(&chrome, us, 592.0, ui::t!("function_arguments"), close_x)
                    .child(crate::dlg::body(us)
                        .child(div().text_size(px(us * 11.0)).text_color(chrome.text)
                            .child(SharedString::from(format!("{}{}", a.f.name, a.f.args()))))
                        .child(div().text_size(px(us * 11.0)).text_color(chrome.text2)
                            .child(SharedString::from(a.f.desc())))
                        .child(rows_el)
                        .child(div().flex().justify_center().text_size(px(us * 11.0)).text_color(chrome.text)
                            .child(SharedString::from(ui::tf!("function_result", a.result))))
                        .child(div().p(px(us * 8.0)).min_h(px(us * 52.0)).rounded(px(2.0)).bg(chrome.hover)
                            .text_size(px(us * 11.0)).text_color(chrome.text2)
                            .child(SharedString::from(arg_hint)))
                        .child(div().text_size(px(us * 11.0)).text_color(chrome.text3)
                            .child(ui::t!("click_cell_insert_reference"))))
                    .child(div().h(px(1.0)).mb(px(us * 12.0)).bg(chrome.divider))
                    .child(crate::dlg::footer(us, ok_btn, cancel_btn)
                        .child(back_btn)))
        })
        .map(|e| e.into_any_element())
    }

    /// The question about unsaved work when the window closes
    pub(crate) fn view_quit_panel(&self, us: f32, chrome: ui::theme::Chrome, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        self.quit_ask.then(|| {
            let btn = |id: &'static str, label: String, primary: bool| {
                div().id(id).px_3().py_1().rounded_sm().text_size(px(us * 12.5))
                    .border_1()
                    .border_color(if primary { chrome.accent } else { chrome.control_border })
                    .bg(if primary { chrome.accent } else { chrome.toolbar })
                    .text_color(if primary { rgb(0xFFFFFF) } else { rgb(0x1B1B1B) })
                    .cursor_pointer()
                    .child(SharedString::from(label))
            };
            self.dialog_overlay()
                .child(div().w(px(us * 420.0)).p_3().rounded_md().bg(chrome.toolbar)
                    .border_1().border_color(chrome.divider).rounded(px(8.0)).shadow_lg()
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .flex().flex_col().gap_2()
                    .child(div().text_size(px(us * 13.0)).font_weight(gpui::FontWeight::BOLD)
                        .text_color(chrome.accent)
                        .child(ui::t!("there_unsaved_changes")))
                    .child(div().text_size(px(us * 12.0))
                        .child(ui::t!("save_quit_enter_save")))
                    .child(div().flex().flex_row().gap_2().justify_center()
                        .child(btn("q-save", ui::t!("save_quit").to_string(), true)
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.quit_ask = false;
                                this.save(true, cx);
                                cx.notify();
                            })))
                        .child(btn("q-drop", ui::t!("quit_without_saving").to_string(), false)
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.release_lock();
                                cx.quit();
                            })))
                        .child(btn("q-cancel", ui::t!("cancel").to_string(), false)
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.quit_ask = false;
                                this.status = ui::t!("quit_cancelled").into();
                                cx.notify();
                            })))))
        })
        .map(|e| e.into_any_element())
    }

    /// The small dialog with one input box
    pub(crate) fn view_prompt_panel(&self, us: f32, chrome: ui::theme::Chrome, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        self.prompt.as_ref().filter(|(k, _)| !matches!(*k, "comment" | "comment-reply" | "sheet-rename" | "shape-text")).map(|(kind, ed)| {
            let (a, b) = self.sel_rect();
            let range = if self.anchor.is_some() {
                format!("{}:{}", a.a1(), b.a1())
            } else {
                a.a1()
            };
            let title = match *kind {
                "name" => ui::tf!("define_name_name", range),
                "comment" => ui::tf!("comment_empty_enter_removes", self.cursor.a1()),
                "link" => ui::tf!("hyperlink_url_sheet_b5", self.cursor.a1()),
                "link-text" => ui::tf!("display_text_what_shows", self.cursor.a1()),
                "cond-gt" => ui::tf!("conditional_formatting_colour_values", range),
                "cond-lt" => ui::tf!("conditional_formatting_colour_values_less", range),
                "cond-between" => ui::tf!("conditional_format_fill_when", range),
                "cond-text" => ui::tf!("conditional_format_text_look", range),
                "cond-top" => ui::tf!("conditional_format_top_how", range),
                "cond-bottom" => ui::tf!("conditional_format_bottom_how", range),
                "split-delim" => ui::tf!("text_columns_split_what", range),
                "shape-text" => ui::t!("shape_text_empty_enter").to_string(),
                "shape-fill-rgb" => ui::t!("shape_fill_six_hex").to_string(),
                "shape-line-rgb" => ui::t!("shape_line_six_hex").to_string(),
                "shape-rot" => ui::t!("shape_rotation_angle_degrees").to_string(),
                "shape-alpha" => ui::t!("shape_alpha_percent").to_string(),
                "img-w" | "img-h" => ui::t!("rp_image_size_cm").to_string(),
                "py" => ui::t!("python_one_line_code").to_string(),
                "dt-col" => ui::t!("data_table_1_2").to_string(),
                "dt-row" => ui::t!("data_table_2_2").to_string(),
                "goal-target" => ui::t!("goal_seek_target_cell").to_string(),
                "goal-var" => ui::tf!("solving_which_cell_may", self.goal.map(|(p, v)| format!("{}={v}", p.a1())).unwrap_or_default()),
                "chat" => ui::t!("chat_leave_message_chat").to_string(),
                "equation" => ui::t!("equation_type_tex_typeset").to_string(),
                "table-resize" => ui::t!("resize_table_new_range").to_string(),
                "prop-author-add" => ui::t!("add_author_one_name").to_string(),
                "prop-add-name" => ui::t!("add_property_1_3").to_string(),
                "prop-add-type" => ui::t!("add_property_2_3").to_string(),
                "prop-add-value" => ui::tf!("add_property_3_3", self.prop_add.as_ref().map(|(n, k)| format!("{n}({})", k.label())).unwrap_or_default()),
                "prop-title" => ui::t!("workbook_info_title").to_string(),
                "prop-keywords" => ui::t!("workbook_info_tags").to_string(),
                "prop-subject" => ui::t!("workbook_info_subject").to_string(),
                "prop-desc" => ui::t!("workbook_info_comments").to_string(),
                "pw-open" => ui::t!("encrypted_workbook_password").to_string(),
                "pw-set" => ui::t!("encryption_1_2_password").to_string(),
                "pw-set2" => ui::t!("encryption_2_2_same").to_string(),
                "sheet-rename" => ui::t!("rename_sheet").to_string(),
                "large-table" => ui::t!("large_table_file_label").to_string(),
                "phonetic-edit" => ui::t!("phonetic_edit_label").to_string(),
                "sort-by" => ui::t!("sort_criteria_strongest_first").to_string(),
                "numfmt-custom" => ui::t!("number_format_code_e").to_string(),
                "border-color-rgb" => ui::t!("line_colour_6_hex").to_string(),
                "font-color-rgb" => ui::t!("font_colour_6_hex").to_string(),
                "fill-color-rgb" => ui::t!("fill_colour_6_hex").to_string(),
                "fill-bg-rgb" => ui::t!("pattern_background_colour_six").to_string(),
                "comment-reply" => ui::t!("add_reply_goes_end").to_string(),
                "user-name" => ui::t!("comment_signature_name_leave").to_string(),
                "time-zone" => ui::t!("time_zone_prompt").to_string(),
                "text-angle" => ui::t!("text_angle_number_90").to_string(),
                "hf-edit" => ui::t!("header_footer_text_section").to_string(),
                "csv-delim" => ui::t!("one_delimiter_character_e").to_string(),
                "csv-dest" => ui::t!("destination_top_left_cell").to_string(),
                "calc-iter" => ui::t!("iterative_calculation_max_passes_max").to_string(),
                "pivot-label" => ui::t!("label_filter_e_g").to_string(),
                "pivot-vfilter" => ui::t!("value_filter_e_g").to_string(),
                "pivot-group-width" => ui::t!("group_numeric_width_enter").to_string(),
                "col-width" => ui::t!("column_width_0_255").to_string(),
                "row-height" => ui::t!("row_height_0_409").to_string(),
                "subtotal-by" => ui::t!("subtotal_1_2_group").to_string(),
                "subtotal-vals" => ui::t!("subtotal_2_2_headings").to_string(),
                _ => String::new(),
            };
            // キャレットは | で見せる(writer の検索欄と同じ割り切り)。
            // パスワードは伏せ字
            // **キャレットは文字の数で置く。** `ed.cursor()` は打った字への
            // **バイト**位置で、伏せ字は `●`(3バイト)なので、そのまま
            // 差し込むと文字の途中を割ることになる — Rust はそこで落ちる。
            // 実際、パスワードを1文字打っただけで calc が落ちていた
            // (2026-08-12。3の倍数のときだけ偶然通っていた)
            let raw = ed.text();
            let before = raw[..ed.cursor().min(raw.len())].chars().count();
            // 伏せる欄かどうか。**伏せたまま打ち間違えると気づけない**ので、
            // 目のボタンで一時的に見せられる(2026-08-13、台帳
            // 「パスワード表示/非表示アイコン」)。小窓を開くたび伏せ字に戻る
            let is_pw = matches!(*kind, "pw-open" | "pw-set" | "pw-set2");
            let mut text = if is_pw && !self.pw_show {
                "●".repeat(raw.chars().count())
            } else {
                raw.to_string()
            };
            let at = text.char_indices().nth(before).map_or(text.len(), |(i, _)| i);
            text.insert(at, '|');
            // パネルは表の中央に出す(発注者 2026-08-06「表示位置を見直す」)。
            // 外側の受け皿は聞き手を持たない = 後ろのセルの操作を遮らない
            // Euro-Office's dialog window (calc/src/dlg.rs). The header is the short name
            // Euro-Office uses where it has one; the sentence that asks stays above the field.
            let head_title: SharedString = match *kind {
                "row-height" => ui::t!("ctx_custom_row").into(),
                "col-width" => ui::t!("ctx_custom_col").into(),
                "sheet-rename" => ui::t!("tabm_rename").into(),
                "large-table" => ui::t!("large_table").into(),
                "phonetic-edit" => ui::t!("phonetic_edit").into(),
                "name" => ui::t!("define_name").into(),
                "link" | "link-text" => ui::t!("hyperlink_menu").into(),
                _ => SharedString::from(title.clone()),
            };
            let show_label = head_title.as_ref() != title.as_str();
            let close_x = div().id("prompt-x")
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.cancel_now(cx);
                    cx.notify();
                }));
            let ok_btn = crate::dlg::primary(&chrome, us, "prompt-ok", ui::t!("ok"))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.finish_prompt(cx);
                    cx.notify();
                }));
            let cancel_btn = crate::dlg::plain(&chrome, us, "prompt-cancel", ui::t!("cancel"))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.cancel_now(cx);
                    cx.notify();
                }));
            self.dialog_overlay()
                .child(crate::dlg::frame(&chrome, us, 380.0, head_title.clone(), close_x)
                .child(crate::dlg::body(us)
                .children(show_label.then(|| div().text_size(px(us * 12.0)).text_color(chrome.text2)
                    .child(SharedString::from(title.clone()))))
                .child(div().flex().flex_row().items_center().gap_1()
                    .child(crate::dlg::field(&chrome, us, true).flex_1()
                        .font_family(self.font_name.clone())
                        .child(SharedString::from(text)))
                    .when(is_pw, |d| {
                        // 伏せ字の入切。**押しても打鍵の行き先は小窓のまま**
                        let on = self.pw_show;
                        d.child(div().id("pw-eye")
                            .w(px(us * 28.0)).h(px(us * 28.0)).flex().items_center().justify_center()
                            .rounded_sm().cursor_pointer()
                            .border_1().border_color(chrome.control_border)
                            .bg(if on { chrome.hover } else { chrome.toolbar })
                            // Euro-Office's eye, crossed out while the password is shown
                            .child(ui::icon(if on { "btn-hide-password" } else { "btn-show-password" }, us * 20.0, &chrome))
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(
                                |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.pw_show = !this.pw_show;
                                    cx.notify()
                                })))
                    }))
                .child(div().mt_1().text_size(px(us * 10.5)).text_color(chrome.text2)
                    .child(match *kind {
                        "name" => "Enter で決定 / Esc で取消。定義した名前は式の中で使えます(=単価*2)",
                        "split-delim" => "選択した列の文字を割って、右の列へ並べます(右は上書き)",
                        "shape-text" => "図形を選んで Enter でいつでも書き直せます",
                        "py" => "b=ブック s=シート / @edit 名前 で .py を編集 / @名前 実行 / @list 一覧 / @計算 手で計算",
                        "dt-col" | "dt-row" => "選んだ四角の左の列と上の行に入力値、上の行に式(2変数は角に式)。その時の値で埋めます",
                        "goal-target" | "goal-var" => "式のセルが目標の値になるよう、変えるセルの数を探します",
                        "chat" => "生放送ではありません — ファイル越しの言伝。最近の言伝は下の状態行に",
                        "equation" => "例: \\frac{a}{b} / \\sqrt{x^2+1} / \\sum_{i=1}^n i^2 / \\int_0^1 x\\,dx(計算はしません — セルの式とは別物)",
                        "pw-open" => "間違えると開けません(パネルは残ります)。Esc で開くのをやめる",
                        "pw-set" => "次の保存から AES-128 で包みます。Excel や LibreOffice でも開けます",
                        "pw-set2" => "打ち間違えたパスワードで包むと、そのファイルは誰にも開けません。だから2回聞きます",
                        "subtotal-by" => "使える見出しは下の状態行に出ています。並べ替えてから使うと区切りがまとまります",
                        "subtotal-vals" => "空のまま Enter = 数の列全部に入れます。畳んでも小計と総計は残ります",
                        "pivot-rows" | "pivot-cols" => "使える見出しは下の状態行に出ています。Enter で次へ / Esc で取消",
                        "pivot-val" => "例: 金額 合計。集計は 合計/平均/個数/最大/最小(省けば合計)",
                        // Euro-Office's dialogs carry no line about the keys
                        _ => "",
                    })))
                .child(crate::dlg::footer(us, ok_btn, cancel_btn)))
        })
        .map(|e| e.into_any_element())
    }

    /// Data validation: the tabs Settings, Input Message and Error Alert
    pub(crate) fn view_dv_panel(&self, us: f32, chrome: ui::theme::Chrome, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        self.dv_dlg.as_ref().map(|d| {
            let (tab, kindi, opi, styl, menu, focus) =
                (d.tab, d.kind, d.op, d.err_style, d.menu, d.focus);
            let (allow_blank, apply_same, hide_arrow) =
                (d.allow_blank, d.apply_same, d.hide_arrow);
            let show = |i: usize| -> String {
                let mut t = d.eds[i].text().to_string();
                if focus == i {
                    let cur = d.eds[i].cursor().min(t.len());
                    t.insert(cur, '|');
                }
                if t.is_empty() { t = " ".into() }
                t
            };
            // 欄(クリックで打鍵の宛先に。キャレットは | で見せる)
            let field = |i: usize, cx: &mut Context<Self>| {
                div().id(SharedString::from(format!("dv-f{i}")))
                    .w_full().px_2().py_1().bg(chrome.toolbar)
                    .border_1().rounded_sm()
                    .border_color(if focus == i { chrome.primary } else { chrome.control_border })
                    .text_size(px(us * 12.5)).font_family(self.font_name.clone())
                    .whitespace_nowrap().overflow_hidden()
                    .child(SharedString::from(show(i)))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(d) = &mut this.dv_dlg {
                            d.focus = i;
                            d.combo_focus = false;
                            d.menu = 0;
                        }
                        cx.notify();
                    }))
            };
            let label = |t: String| {
                div().text_size(px(us * 11.0)).text_color(chrome.text2)
                    .child(SharedString::from(t))
            };
            // ドロップダウンの頭(押すと下に選択肢が伸びる)
            // The Allow box has the focus ring while the window has no field to type in
            let ring = d.combo_focus && tab == 0 && matches!(kindi, 0 | 5);
            let drop = |mid: u8, text: String, cx: &mut Context<Self>| {
                ui::controls::combo(SharedString::from(format!("dv-m{mid}")), SharedString::from(text), menu == mid || (mid == 1 && ring), true, &chrome, us, cx,
                    move |this: &mut Calc, _| {
                        if let Some(d) = &mut this.dv_dlg {
                            d.menu = if d.menu == mid { 0 } else { mid };
                        }
                    })
                    .w_full()
            };
            // 開いた選択肢。mid=1 許可 / 2 データ / 3 スタイル
            //
            // **描くのは ui::picklist**(2026-08-20。DESIGN の手順3)。
            // リボンの一覧と同じ見た目・同じキー操作にします。
            // *流れの中に置きます*(`None`)— 小窓の中で下に伸びる形なので、
            // 浮かせると小窓の縁で切れます
            let options = |mid: u8, items: Vec<String>, cx: &mut Context<Self>| {
                let order: Vec<(String, String)> =
                    items.into_iter().enumerate().map(|(i, n)| (i.to_string(), n)).collect();
                let sel = match mid {
                    1 => kindi,
                    2 => opi,
                    _ => styl,
                };
                ui::picklist::panel(
                    &ui::picklist::Look {
                        bg: chrome.toolbar,
                        border: chrome.border,
                        fg: chrome.text,
                        dim: chrome.text2,
                        ghost: chrome.text3,
                        hover: chrome.hover,
                        accent: chrome.accent,
                        scale: us,
                    },
                    None,
                    None,
                    None,
                    &order,
                    sel,
                    |_| ui::picklist::Deco::default(),
                    cx,
                    move |this: &mut Calc, key, _| {
                        let Ok(i) = key.parse::<usize>() else { return };
                        if let Some(d) = &mut this.dv_dlg {
                            match mid {
                                1 => d.kind = i,
                                2 => d.op = i,
                                _ => d.err_style = i,
                            }
                            d.menu = 0;
                        }
                    },
                )
            };
            // The check boxes: which 1 ignore blank, 2 apply to the other cells, 3 hide the arrow
            let check = |which: u8, on: bool, text: String, cx: &mut Context<Self>| {
                // Euro-Office greys "Ignore blank" and "apply to all" for "Any value"
                let toggle = move |this: &mut Calc, v: bool, _: &mut Context<Self>| {
                    if let Some(d) = &mut this.dv_dlg {
                        match which {
                            1 => d.allow_blank = v,
                            3 => d.hide_arrow = v,
                            _ => d.apply_same = v,
                        }
                    }
                };
                let (id, off) = (SharedString::from(format!("dv-c{which}")), kindi == 0 && which != 3);
                if which == 2 {
                    // Euro-Office wraps the long label of "apply to all" inside its column
                    ui::ribbonw::check_box_wrap(id, &text, on, off, 300.0, &chrome, us, cx, toggle).into_any_element()
                } else {
                    ui::ribbonw::check_box(id, &text, on, off, &chrome, us, cx, toggle).into_any_element()
                }
            };
            // 許可の見出し(読めない種類は「このまま保持」と正直に言う)
            let kind_label: String = if kindi == 8 {
                let k = d.keep.as_ref().map(|v| v.kind.clone()).unwrap_or_default();
                let name = match k.as_str() {
                    "date" => ui::t!("date").to_string(),
                    "time" => ui::t!("time").to_string(),
                    _ => ui::t!("custom").to_string(),
                };
                ui::tf!("kept", name).to_string()
            } else {
                dv_kinds()[kindi].to_string()
            };
            // 中身(右側)。タブごとに組む
            let mut pane = div().flex_1().flex().flex_col().gap_2().p_3()
                .text_color(chrome.text);
            match tab {
                0 => {
                    let mut row = div().flex().flex_row().gap_3()
                        .child(div().flex_1().flex().flex_col().gap_1()
                            .child(label(ui::t!("allow").to_string()))
                            .child(drop(1, kind_label, cx)));
                    // Euro-Office shows the Data box beside Allow at all times; it is off when the kind
                    // has no operator
                    if matches!(kindi, 1 | 2 | 4 | 5 | 6) {
                        row = row.child(div().flex_1().flex().flex_col().gap_1()
                            .child(label(ui::t!("data").to_string()))
                            .child(drop(2, dv_ops()[opi].1.to_string(), cx)));
                    } else {
                        row = row.child(div().flex_1().flex().flex_col().gap_1().opacity(chrome.disabled_opacity)
                            .child(label(ui::t!("data").to_string()))
                            .child(ui::controls::combo("dv-m2-off", SharedString::from(dv_ops()[0].1.to_string()), false, false, &chrome, us, cx, |_, _| {}).w_full()));
                    }
                    pane = pane.child(row);
                    if menu == 1 {
                        pane = pane.child(options(1,
                            dv_kinds().iter().map(|s| s.to_string()).collect(), cx));
                    }
                    if menu == 2 {
                        pane = pane.child(options(2,
                            dv_ops().iter().map(|(_, n)| n.to_string()).collect(), cx));
                    }
                    pane = pane.child(check(1, allow_blank, ui::t!("ignore_blank").to_string(), cx));
                    match kindi {
                        3 => {
                            pane = pane
                                .child(label(ui::t!("source").to_string()))
                                .child(field(0, cx))
                                .child(label(ui::t!("type_options_directly_b").to_string()))
                                .child(check(3, hide_arrow, ui::t!("hide_cell").to_string(), cx));
                        }
                        7 => {
                            pane = pane
                                .child(label(ui::t!("formula_2").to_string()))
                                .child(field(0, cx));
                        }
                        1 | 2 | 4 | 5 | 6 => {
                            // 間・間以外 = 最小と最大。等しい系 = 値。大小 = 片方
                            let (lo, hi) = match opi {
                                0 | 1 => (true, true),
                                2 | 3 => (true, false),
                                4 | 6 => (true, false),
                                _ => (false, true),
                            };
                            if lo {
                                let name = if matches!(opi, 2 | 3) { ui::t!("value") } else { ui::t!("minimum") };
                                pane = pane.child(label(name.to_string())).child(field(0, cx));
                            }
                            if hi {
                                pane = pane.child(label(ui::t!("maximum").to_string())).child(field(1, cx));
                            }
                            pane = pane.child(label(
                                ui::t!("ascii_digits_formula_isnt").to_string()));
                        }
                        _ => {}
                    }
                    pane = pane.child(div().flex_1())
                        .child(check(2, apply_same,
                            ui::t!("apply_changes_all_other").to_string(), cx));
                }
                1 => {
                    pane = pane
                        .child(label(ui::t!("title").to_string()))
                        .child(field(2, cx))
                        .child(label(ui::t!("message").to_string()))
                        .child(field(3, cx))
                        .child(label(ui::t!("shown_status_line_below").to_string()));
                }
                _ => {
                    pane = pane
                        .child(label(ui::t!("style").to_string()))
                        .child(drop(3, dv_styles()[styl].1.to_string(), cx));
                    if menu == 3 {
                        pane = pane.child(options(3,
                            dv_styles().iter().map(|(_, n)| n.to_string()).collect(), cx));
                    }
                    pane = pane
                        .child(label(ui::t!("title").to_string()))
                        .child(field(4, cx))
                        .child(label(ui::t!("error_message").to_string()))
                        .child(field(5, cx))
                        .child(label(ui::t!("stop_blocks_input_warning").to_string()));
                }
            }
            // 左のタブ(設定 / メッセージを入力 / エラー警告)
            // Euro-Office's list items are 36 px high, 3 px apart
            let mut tabs = div().w(px(us * 150.0)).flex().flex_col().p_1().gap(px(us * 3.0));
            for (i, name) in [ui::t!("settings"), ui::t!("input_message"), ui::t!("error_alert")]
                .into_iter().enumerate()
            {
                let on = tab == i as u8;
                tabs = tabs.child(
                    div().id(SharedString::from(format!("dv-t{i}")))
                        .h(px(us * 36.0)).px_2().flex().items_center().rounded_sm().cursor_pointer()
                        .text_size(px(us * 12.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .when(on, |s| s.bg(gpui::rgba(0x3494fb22)))
                        .hover(move |s| s.bg(chrome.hover))
                        .child(SharedString::from(name))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if let Some(d) = &mut this.dv_dlg {
                                d.tab = i as u8;
                                d.menu = 0;
                                d.focus = [0, 2, 4][i]; // タブの最初の欄へ
                                d.combo_focus = false;
                            }
                            cx.notify();
                        })),
                );
            }
            let close_x = div().id("dv-x")
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.dv_dlg = None;
                    this.status = ui::t!("validation_cancelled").into();
                    cx.notify();
                }));
            let ok_btn = crate::dlg::primary(&chrome, us, "dv-ok", ui::t!("ok"))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.dv_ok(cx);
                }));
            let cancel_btn = crate::dlg::plain(&chrome, us, "dv-cancel", ui::t!("cancel"))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.dv_dlg = None;
                    this.status = ui::t!("validation_cancelled").into();
                    cx.notify();
                }));
            self.dialog_overlay()
                .child(crate::dlg::frame(&chrome, us, 508.0, ui::t!("data_validation"), close_x)
                    // The body: the tabs at the left, the settings at the right
                    .child(div().flex().flex_row().items_stretch().p_2().gap_2()
                        .min_h(px(us * 244.0))
                        .child(tabs)
                        .child(div().w(px(1.0)).bg(chrome.divider))
                        .child(pane))
                    // A line above the buttons, as Euro-Office has it
                    .child(div().h(px(1.0)).bg(chrome.divider))
                    .child(div().pt(px(us * 12.0)).child(crate::dlg::footer(us, ok_btn, cancel_btn))))
        })
        .map(|e| e.into_any_element())
    }

    /// The small window that formats the selected cells
    pub(crate) fn view_fmt_panel(&self, us: f32, chrome: ui::theme::Chrome, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        self.fmt_panel.map(|(fx, fy)| {
            let fx = fx.min(560.0);
            let fy = fy.min(320.0);
            let btn = |id: &'static str, label: &'static str| {
                div().id(id).px_2().py_1().rounded_sm()
                    .border_1().border_color(chrome.control_border)
                    .text_size(px(us * 11.5)).text_color(chrome.text)
                    .cursor_pointer().hover(|s| s.bg(chrome.hover))
                    .child(label)
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(
                        move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.fmt_panel_action(id, cx);
                            cx.notify();
                        }))
            };
            let swatch = |id: &'static str, color: Option<&'static str>| {
                let mut s = div().id(id).w(px(20.0)).h(px(20.0)).rounded_sm()
                    .border_1().border_color(chrome.control_border)
                    .cursor_pointer();
                s = match color {
                    Some(c) => s.bg(hex(c)),
                    // 「なし」は斜線の代わりに白+薄字の×
                    None => s.bg(rgb(0xFFFFFF)).flex().items_center().justify_center()
                        .text_size(px(us * 10.0)).text_color(rgb(0x9AA5AE)).child("×"),
                };
                s.on_mouse_down(gpui::MouseButton::Left, cx.listener(
                    move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.fmt_panel_action(id, cx);
                        cx.notify();
                    }))
            };
            let title = |t: &'static str| div().text_size(px(us * 10.5))
                .text_color(chrome.text2).mt_1p5().child(t);
            let row = || div().flex().flex_row().flex_wrap().gap_1().items_center();

            div().absolute().left(px(fx)).top(px(fy)).w(px(300.0))
                .p_3().rounded_md().bg(chrome.toolbar)
                .border_1().border_color(chrome.divider).rounded(px(8.0)).shadow_lg()
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(div().flex().flex_row().items_center().justify_between()
                    .child(div().text_size(px(us * 12.5)).font_weight(gpui::FontWeight::BOLD)
                        .text_color(chrome.accent)
                        .child(ui::t!("cell_formatting_applies_selected")))
                    .child(div().id("fmtclose").px_2().rounded_sm().cursor_pointer()
                        .text_size(px(us * 12.0)).text_color(chrome.text2)
                        .hover(|s| s.bg(chrome.divider))
                        .child("✕")
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(
                            move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.fmt_panel = None;
                                cx.notify();
                            }))))
                .child(title(ui::t!("rp_borders")))
                .child(row()
                    .child(btn("b-all", ui::t!("grid")))
                    .child(btn("b-out", ui::t!("outline")))
                    .child(btn("b-none", ui::t!("none"))))
                .child(title(ui::t!("cs_fill")))
                .child(row()
                    .child(swatch("fill-none", None))
                    .child(swatch("fill-FFF2CC", Some("FFF2CC")))
                    .child(swatch("fill-DEEAF6", Some("DEEAF6")))
                    .child(swatch("fill-E2EFDA", Some("E2EFDA")))
                    .child(swatch("fill-FCE4D6", Some("FCE4D6")))
                    .child(swatch("fill-D9D9D9", Some("D9D9D9"))))
                .child(title(ui::t!("sd_font_color")))
                .child(row()
                    .child(swatch("color-none", None))
                    .child(swatch("color-C00000", Some("C00000")))
                    .child(swatch("color-1F4E79", Some("1F4E79")))
                    .child(swatch("color-1B6E3C", Some("1B6E3C")))
                    .child(swatch("color-7F7F7F", Some("7F7F7F"))))
                .child(title(ui::t!("character")))
                .child(row()
                    .child(btn("bold", ui::t!("bold")))
                    .child(btn("italic", ui::t!("italic")))
                    .child(btn("underline", ui::t!("underline")))
                    .child(btn("strikeout", ui::t!("strikethrough")))
                    .child(btn("incfont", ui::t!("bigger")))
                    .child(btn("decfont", ui::t!("smaller"))))
                .child(title(ui::t!("alignment")))
                .child(row()
                    .child(btn("align-left", ui::t!("left")))
                    .child(btn("align-center", ui::t!("centre")))
                    .child(btn("align-right", ui::t!("right")))
                    .child(btn("top", ui::t!("top")))
                    .child(btn("middle", ui::t!("middle")))
                    .child(btn("bottom", ui::t!("bottom")))
                    .child(btn("wrap", ui::t!("wrap"))))
                .child(title(ui::t!("number_format_menu")))
                .child(row()
                    .child(btn("comma", "1,000"))
                    .child(btn("currency", "¥"))
                    .child(btn("percents", "%"))
                    .child(btn("digit-inc", ".0+"))
                    .child(btn("digit-dec", ".0−"))
                    .child(btn("numfmt-none", ui::t!("none"))))
        })
        .map(|e| e.into_any_element())
    }

    /// The settings of a slicer
    pub(crate) fn view_slicer_cfg_panel(&self, us: f32, chrome: ui::theme::Chrome, slicer_sel: usize, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        if self.slicer_cfg {
            self.slicers.get(slicer_sel).map(|sl| {
                let si = slicer_sel;
                let (w, h, cols, ratio, style) = (sl.w, sl.h, sl.cols, sl.ratio, sl.style);
                let auto = sl.at.is_none();
                let (ox, oy) = self.slicer_origin(si);
                // 札の幅は 64px — 52px だと「一定の比率」「ボタンの列」が
                // 2行に折れる(実機で見た)
                let lab = |t: String| {
                    div().text_size(px(us * 10.5)).text_color(chrome.text2)
                        .w(px(us * 64.0)).flex_none()
                        .child(SharedString::from(t))
                };
                // ± の対。step は1押しぶん
                let bump = |id: String, t: &'static str| {
                    div().id(SharedString::from(id))
                        .px_2().py_0p5().rounded_sm().border_1().border_color(chrome.control_border)
                        .bg(chrome.toolbar).cursor_pointer().text_size(px(us * 12.0))
                        .hover(|s| s.bg(chrome.hover))
                        .child(t)
                };
                let mut p = div().id("slicer-cfg").absolute()
                    .left(px((ox - us * 210.0).max(0.0))).top(px(oy))
                    .w(px(us * 200.0))
                    .p_2().rounded_md().bg(gpui::white())
                    .border_1().border_color(chrome.divider).rounded(px(8.0)).shadow_lg()
                    .flex().flex_col().gap_1()
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(div().flex().flex_row().items_center()
                        .child(div().text_size(px(us * 12.0)).font_weight(gpui::FontWeight::BOLD)
                            .child(ui::t!("slicer_settings")))
                        .child(div().flex_1())
                        .child(div().id("sl-cfg-close").px_1p5().rounded_sm().cursor_pointer()
                            .text_size(px(us * 12.5)).hover(|s| s.bg(chrome.hover))
                            .child("✕")
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.slicer_cfg = false;
                                cx.notify();
                            }))));
                // 幅・高さ。**一定の比率**を入れていれば片方でもう片方も動く
                for (which, cur) in [("width", w), ("height", h)] {
                    let is_w = which == "width";
                    p = p.child(div().flex().flex_row().items_center().gap_1()
                        .child(lab(if is_w { ui::t!("width").to_string() } else { ui::t!("height").to_string() }))
                        .child(bump(format!("sl-{which}-minus"), "−")
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.slicer_resize(si, is_w, -20.0);
                                cx.notify();
                            })))
                        .child(div().w(px(us * 44.0)).text_size(px(us * 12.0))
                            .child(SharedString::from(format!("{cur:.0}px"))))
                        .child(bump(format!("sl-{which}-plus"), "＋")
                            .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.slicer_resize(si, is_w, 20.0);
                                cx.notify();
                            }))));
                }
                p = p.child(div().flex().flex_row().items_center().gap_1()
                    .child(lab(ui::t!("keep_ratio").to_string()))
                    .child(div().id("sl-ratio").px_2().py_0p5().rounded_sm().border_1()
                        .border_color(if ratio { chrome.accent } else { chrome.control_border })
                        .bg(if ratio { chrome.hover } else { chrome.toolbar })
                        .cursor_pointer().text_size(px(us * 11.5))
                        .child(if ratio { ui::t!("switch") } else { ui::t!("off_switch") })
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if let Some(sl) = this.slicers.get_mut(si) {
                                sl.ratio = !sl.ratio;
                            }
                            cx.notify();
                        }))));
                // ボタンの列数(1〜4)
                let mut colrow = div().flex().flex_row().items_center().gap_1()
                    .child(lab(ui::t!("button_columns").to_string()));
                for n in 1..=4u32 {
                    let on = cols == n;
                    colrow = colrow.child(div().id(SharedString::from(format!("sl-cols{n}")))
                        .px_2().py_0p5().rounded_sm().border_1()
                        .border_color(if on { chrome.accent } else { chrome.control_border })
                        .bg(if on { chrome.hover } else { chrome.toolbar })
                        .cursor_pointer().text_size(px(us * 11.5))
                        .child(SharedString::from(n.to_string()))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if let Some(sl) = this.slicers.get_mut(si) {
                                sl.cols = n;
                            }
                            cx.notify();
                        })));
                }
                p = p.child(colrow);
                // スタイル(色の組)
                let mut strow = div().flex().flex_row().flex_wrap().items_center().gap_1()
                    .child(lab(ui::t!("style").to_string()));
                for (i, (_, label, _, sbg, edge)) in slicer_styles().into_iter().enumerate() {
                    let on = style == i;
                    strow = strow.child(div().id(SharedString::from(format!("sl-style{i}")))
                        .px_2().py_0p5().rounded_sm()
                        .border_2().border_color(if on { rgb(edge) } else { chrome.control_border })
                        .bg(rgb(sbg)).cursor_pointer().text_size(px(us * 11.0))
                        .child(SharedString::from(label))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if let Some(sl) = this.slicers.get_mut(si) {
                                sl.style = i;
                            }
                            cx.notify();
                        })));
                }
                p = p.child(strow);
                // 位置。**数を見せる**(引いて動かしたあと、どこに居るか分かる)
                p = p.child(div().flex().flex_row().items_center().gap_1()
                    .child(lab(ui::t!("position").to_string()))
                    .child(div().text_size(px(us * 11.5))
                        .child(SharedString::from(if auto {
                            ui::t!("automatic_right_left").to_string()
                        } else {
                            format!("{ox:.0}, {oy:.0}")
                        }))));
                p = p.child(div().id("sl-pos-auto")
                    .px_2().py_0p5().rounded_sm().border_1().border_color(chrome.control_border)
                    .bg(chrome.toolbar).cursor_pointer().text_size(px(us * 11.5))
                    .hover(|s| s.bg(chrome.hover))
                    .child(ui::t!("back_automatic_position"))
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(sl) = this.slicers.get_mut(si) {
                            sl.at = None;
                        }
                        this.status = ui::t!("position_set_back_automatic").into();
                        cx.notify();
                    })));
                // **日付の単位**(タイムライン。2026-08-22 の D群)。
                // 日付の列を月・四半期・年の束にまとめて並べます
                let grain = self.slicers.get(si).map(|x| x.grain.clone()).unwrap_or_default();
                let grain_label = crate::util::slicer_grain_label(&grain);
                p = p.child(div().flex().flex_row().items_center().gap_1()
                    .child(lab(ui::t!("date_unit").to_string()))
                    .child(div().id("sl-grain")
                        .px_2().py_0p5().rounded_sm().border_1().border_color(chrome.control_border)
                        .bg(chrome.toolbar).cursor_pointer().text_size(px(us * 12.0))
                        .hover(|s| s.bg(chrome.hover))
                        .child(SharedString::from(grain_label))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.slicer_sel = si;
                            this.slicer_cycle_grain(cx);
                            cx.notify();
                        }))));
                // **レポートの接続**(2026-08-21 の D群)。つないだピボットは
                // このスライサーを押すたびに同じ絞りで作り直します
                let n_joins = self.slicers.get(si).map(|x| x.pivots.len()).unwrap_or(0);
                p = p.child(div().flex().flex_col().gap_0p5()
                    .child(div().text_size(px(us * 10.5)).text_color(chrome.text2)
                        .child(ui::t!("report_connections")))
                    .child(div().id("sl-refs")
                        .px_2().py_0p5().rounded_sm().border_1().border_color(chrome.control_border)
                        .bg(chrome.toolbar).cursor_pointer().text_size(px(us * 12.0))
                        .hover(|s| s.bg(chrome.hover))
                        .child(SharedString::from(if n_joins == 0 {
                            ui::t!("not_connected").to_string()
                        } else {
                            ui::tf!("connected", n_joins).to_string()
                        }))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.slicer_sel = si;
                            this.slicer_refs_pick();
                            cx.notify();
                        }))));
                p = p.child(div().text_size(px(us * 10.5)).text_color(chrome.text2)
                    .child(ui::t!("drag_heading_move_size")));
                p
            })
        } else {
            None
        }
        .map(|e| e.into_any_element())
    }
}
