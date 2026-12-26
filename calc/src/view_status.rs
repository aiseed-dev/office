//! The bottom row of the window: the sheet tabs, the message, the figures of the selection and the zoom
use crate::*;

impl Calc {
    /// The sheet tabs and the status bar in one row
    pub(crate) fn view_status_bar(&mut self, chrome: ui::theme::Chrome, us: f32, cx: &mut Context<Self>) -> gpui::Div {
        // Euro-Office's order: the arrows that scroll the sheet tabs, add sheet and the
        // list of sheets, the tabs, then at the right the figures of the selection and
        // the zoom. The text the app says about what it just did stays between the tabs
        // and the figures (Euro-Office shows its saving status there).
        let status_h = us * ui::theme::size::STATUS_H;
        // The buttons of the status bar: 24 px, the icon of Euro-Office's status bar, dimmed
        // when it does nothing
        let sb_btn = |id: &'static str, icon: &'static str, on: bool| {
            div().id(id).w(px(us * 24.0)).h(px(us * 24.0))
                .flex().items_center().justify_center().rounded(px(3.0))
                .when(!on, |d| d.opacity(chrome.disabled_opacity))
                .when(on, |d| d.cursor_pointer().hover(move |s| s.bg(chrome.hover)).active(move |s| s.bg(chrome.pressed)))
                .child(ui::icon(icon, us * 24.0, &chrome))
        };
        let sel_math = self.sel_math();
        // The tab bar's room: the window minus the two button groups at the left and the
        // zoom (and the figures, when they are shown) at the right. Tab widths are
        // estimated from the names; only the arrows' enabled state depends on it.
        let right_w = us * 190.0
            + if sel_math.is_some() { us * 330.0 } else { 0.0 };
        let avail_w = (self.view_w_px - us * 160.0 - right_w).max(us * 120.0);
        let tab_w = |name: &str| {
            us * (name.chars().map(|c| if (c as u32) < 0x2E80 { 7.0 } else { 12.0 }).sum::<f32>()
                + 22.0)
        };
        let tab_first = self.tab_first.min(self.book.sheets.len().saturating_sub(1));
        let rest_w: f32 = self.book.sheets.iter().enumerate()
            .filter(|(i, s)| !s.hidden && *i >= tab_first)
            .map(|(_, s)| tab_w(&s.name))
            .sum();
        let can_back = self.book.sheets.iter().take(tab_first).any(|s| !s.hidden);
        let can_next = rest_w > avail_w;
        let mut sheets_bar = div().flex().flex_row().items_center()
            .h(px(status_h)).bg(chrome.toolbar)
            .border_t_1().border_color(chrome.border)
            .child(div().flex().flex_row().items_center().h_full()
                .pl(px(us * 10.0)).pr(px(us * 12.0))
                .child(sb_btn("tab-back", "sb-prev", can_back)
                    .when(can_back, |d| d.on_click(cx.listener(|this, _, _, cx| {
                        let mut i = this.tab_first;
                        while i > 0 {
                            i -= 1;
                            if !this.book.sheets[i].hidden {
                                break;
                            }
                        }
                        this.tab_first = i;
                        cx.notify()
                    }))))
                .child(sb_btn("tab-next", "sb-next", can_next)
                    .when(can_next, |d| d.on_click(cx.listener(|this, _, _, cx| {
                        let mut i = this.tab_first + 1;
                        while i + 1 < this.book.sheets.len() && this.book.sheets[i].hidden {
                            i += 1;
                        }
                        this.tab_first = i.min(this.book.sheets.len().saturating_sub(1));
                        cx.notify()
                    })))))
            .child(div().flex().flex_row().items_center().h_full().px(px(us * 8.0))
                .border_l_1().border_r_1().border_color(chrome.border)
                .child(sb_btn("addsheet", "sb-add", true)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.add_sheet();
                        cx.notify()
                    })))
                .child(sb_btn("sheet-list", "sb-list", true)
                    .on_click(cx.listener(|this, e: &gpui::ClickEvent, _, cx| {
                        this.open_sheet_list(f32::from(e.position().x));
                        cx.notify()
                    }))));
        let mut tabs = div().flex().flex_row().h_full().overflow_hidden()
            .max_w(px(avail_w));
        for (i, s) in self.book.sheets.iter().enumerate() {
            if s.hidden || i < tab_first {
                continue; // a hidden sheet has no tab (Unhide brings it back); the tabs scrolled past are not drawn
            }
            let on = i == self.active;
            // タブの色(xlsx の tabColor)。選んでいるタブは白のまま、色は縁に出す
            let tabc = s.tab_color.as_deref().and_then(|h| {
                let h6 = h.get(h.len().saturating_sub(6)..)?;
                h6.chars().all(|c| c.is_ascii_hexdigit()).then(|| hex(h6))
            });
            let dark_bg = tabc
                .map(|c| c.r * 0.299 + c.g * 0.587 + c.b * 0.114 < 0.55)
                .unwrap_or(false);
            // Euro-Office renames in the tab itself: a box with the name selected
            if let Some(ed) = self.prompt.as_ref()
                .filter(|(k, _)| *k == "sheet-rename")
                .filter(|_| self.sheet_menu_at == Some(i))
                .map(|(_, ed)| ed)
            {
                let raw = ed.text();
                let sel = ed.selection();
                let (a, b) = (sel.start.min(raw.len()), sel.end.min(raw.len()));
                let cur = ed.cursor().min(raw.len());
                let mut inner = div().flex().flex_row().items_center().h(px(us * 18.0));
                if a < b {
                    inner = inner.child(SharedString::from(raw[..a].to_string()))
                        .child(div().bg(rgb(0x3A82F7)).text_color(rgb(0xFFFFFF)).child(SharedString::from(raw[a..b].to_string())))
                        .child(SharedString::from(raw[b..].to_string()));
                } else {
                    inner = inner.child(SharedString::from(format!("{}|{}", &raw[..cur], &raw[cur..])));
                }
                tabs = tabs.child(div()
                    .id(SharedString::from(format!("sheet{i}-edit")))
                    .px(px(us * 10.0)).h_full().flex().items_center().flex_shrink_0()
                    .bg(chrome.pane)
                    .border_l_1().border_color(chrome.border)
                    .border_t(px(4.0)).border_color(chrome.accent)
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(div().min_w(px(us * 20.0)).bg(chrome.pane)
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_size(px(us * 12.0)).text_color(chrome.text)
                        .child(inner)));
                continue;
            }
            tabs = tabs.child(div()
                .id(SharedString::from(format!("sheet{i}")))
                .px(px(us * 10.0)).h_full().flex().items_center().flex_shrink_0()
                // Euro-Office: the selected sheet tab is the pane colour with a line in the
                // accent colour along its top edge, in bold; the others are in the
                // secondary text colour; every tab has a line at its sides
                .bg(match (on, tabc) {
                    (true, _) => chrome.pane,
                    (false, Some(c)) => c,
                    (false, None) => chrome.toolbar,
                })
                .border_l_1().border_color(chrome.border)
                .when(i + 1 == self.book.sheets.len(), |d| d.border_r_1())
                .border_t(px(if on { 4.0 } else { 0.0 }))
                .border_color(match (on, tabc) {
                    (_, Some(c)) => c,
                    (true, None) => chrome.accent,
                    (false, None) => chrome.border,
                })
                .text_size(px(us * 12.0))
                .when(on, |d| d.font_weight(gpui::FontWeight::BOLD))
                .text_color(if dark_bg && !on {
                    rgb(0xFFFFFF)
                } else if on {
                    chrome.text
                } else {
                    chrome.text2
                })
                .cursor_pointer().hover(move |s| s.bg(chrome.hover))
                .on_drag(crate::movedlg::TabDrag(i), {
                    let label = SharedString::from(s.name.clone());
                    move |_, _, _, cx| cx.new(|_| crate::movedlg::TabGhost(label.clone()))
                })
                .on_drop(cx.listener(move |this, d: &crate::movedlg::TabDrag, _, cx| {
                    this.drag_sheet_tab(d.0, i);
                    cx.notify()
                }))
                .child(SharedString::from(format!(
                    "{}{}",
                    if s.protected { "🔒" } else { "" },
                    s.name
                )))
                // ダブルクリックで名前の変更(本家と同じ)。1度目は普通の切り替え
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(
                    move |this, e: &gpui::MouseDownEvent, _, cx| {
                        if e.click_count >= 2 {
                            cx.stop_propagation();
                            this.begin_sheet_rename(i);
                            cx.notify();
                        }
                    }))
                // 右クリックでタブのメニュー(挿入・削除・名前の変更・…)
                .on_mouse_down(gpui::MouseButton::Right, cx.listener(
                    move |this, e: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.open_sheet_menu(i, f32::from(e.position.x));
                        cx.notify()
                    }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.switch_sheet(i);
                    cx.notify()
                })));
        }
        sheets_bar = sheets_bar.child(tabs);

        // The bottom edge doubles as the status bar (the desktop layout): the status text
        // and the live values for the selection (sum, average, count).
        // **Recording has to be visible while it is on.** The owner decided this on
        // 2026-08-16. The status bar is replaced by the next operation, so the indicator
        // goes somewhere it will not disappear. A red dot and a count — without seeing how
        // many have piled up, you cannot tell whether the operation you pressed was picked up
        if let Some(n) = self.rec.as_ref().map(|v| v.len()) {
            sheets_bar = sheets_bar.child(
                div()
                    .id("rec-badge")
                    .ml_2()
                    .px_2()
                    .rounded_sm()
                    .bg(rgb(0xFDE7E7))
                    .border_1()
                    .border_color(rgb(0xC7433F))
                    .text_size(px(us * 11.0))
                    .text_color(rgb(0xC7433F))
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .child(SharedString::from(ui::tf!("recording_lines_click_stop", n.to_string())))
                    .on_click(cx.listener(|this: &mut Calc, _, _, cx| {
                        this.run_cmd("macros-record", cx);
                        cx.notify()
                    })),
            );
        }
        // The figures of the selection (Euro-Office's average, count, minimum, maximum and
        // sum), each one switched by the status bar menu
        let math_labels: Vec<String> = sel_math.map(|m| {
            // The figures are shown in the number format of the active cell, as Euro-Office does
            let code = self.shown_cell(self.active_cell()).and_then(|c| c.fmt.number_format.clone());
            let num = |v: f64| book::format_value(&Value::Number(v), code.as_deref(), self.book.date1904);
            let mut v = vec![];
            if self.sb_show[1] && m.nums > 0 {
                v.push(format!("{}: {}", ui::t!("sb_average"), num((m.sum / m.nums as f64 * 1e5).round() / 1e5)));
            }
            if self.sb_show[2] {
                v.push(format!("{}: {}", ui::t!("sb_count"), m.count));
            }
            if self.sb_show[3] && m.nums > 0 {
                v.push(format!("{}: {}", ui::t!("sb_min"), num(m.min)));
            }
            if self.sb_show[4] && m.nums > 0 {
                v.push(format!("{}: {}", ui::t!("sb_max"), num(m.max)));
            }
            if self.sb_show[5] && m.nums > 0 {
                v.push(format!("{}: {}", ui::t!("sb_sum"), num(m.sum)));
            }
            v
        }).unwrap_or_default();
        let divider = move || div().w(px(1.0)).h(px(us * 14.0)).bg(chrome.divider);
        // The message of the last command shows for 5 seconds. The message a file leaves
        // while opening is not shown (Euro-Office has no text on its status bar)
        let status_fresh = {
            let now = std::time::Instant::now();
            if self.status_seen.as_ref().is_none_or(|(t, _)| *t != self.status) {
                let first = self.status_seen.is_none();
                self.status_seen = Some((
                    self.status.clone(),
                    if first { now - std::time::Duration::from_secs(3600) } else { now },
                ));
                if !first {
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(std::time::Duration::from_secs(5)).await;
                        let _ = this.update(cx, |_, cx| cx.notify());
                    })
                    .detach();
                }
            }
            self.status_seen.as_ref().is_some_and(|(_, at)| now.duration_since(*at).as_secs_f32() < 5.0)
        };
        sheets_bar = sheets_bar
            .child(div().id("status-text").flex_1().h_full().min_w_0().pl_3().flex().items_center()
                .text_size(px(us * 12.0)).text_color(chrome.text2)
                .whitespace_nowrap().overflow_hidden()
                // Euro-Office: the menu of the status bar opens on a right click here
                .on_mouse_down(gpui::MouseButton::Right, cx.listener(
                    |this, e: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.open_status_menu(f32::from(e.position.x));
                        cx.notify()
                    }))
                .child(SharedString::from(match self.hover_hint {
                    // ボタンに乗っている間はその名前(本家の作法)
                    Some(h) => h.to_string(),
                    None if !self.sb_show[0] || !status_fresh => String::new(),
                    None => format!(
                        "{}{}",
                        if self.dirty { "● " } else { "" },
                        self.status
                    ),
                })))
            // 絞り込み中は残りの行数を常に見せる(本家のステータスバーと同じ)
            .children(self.filter_counts().map(|(total, shown)| {
                div().pr_3().text_size(px(us * 12.0))
                    .text_color(chrome.text2).whitespace_nowrap()
                    .child(SharedString::from(ui::tf!("rows_shown", total, shown).to_string()))
            }))
            .children((!math_labels.is_empty()).then(|| {
                div().flex().flex_row().items_center().gap(px(us * 10.0))
                    .pl(px(us * 12.0)).pr(px(us * 14.0))
                    .text_size(px(us * 12.0)).text_color(chrome.text2).whitespace_nowrap()
                    .child(divider())
                    .children(math_labels.into_iter().map(SharedString::from))
            }))
            // ---- the zoom at the bottom right: the shared control (ui::zoom) ----
            .child(div().flex().flex_row().items_center().gap(px(us * 10.0)).pr(px(us * 12.0))
                .child(divider())
                .child(ui::zoom::control("zoom", (self.zoom * 100.0).round() as u32,
                    self.zoom_open, false, &chrome, us, cx,
                    |this: &mut Calc, a, _cx| {
                        let cur = (this.zoom * 100.0).round() as u32;
                        // The plus and minus buttons step by 10 % from 10 % to 500 %
                        let stepped = match a {
                            ui::zoom::ZoomAction::In => Some(ui::zoom::step_sheet(cur, true)),
                            ui::zoom::ZoomAction::Out => Some(ui::zoom::step_sheet(cur, false)),
                            other => other.apply(cur),
                        };
                        if let Some(p) = stepped {
                            // Euro-Office shows the zoom only in the zoom box, not in the status text
                            this.zoom = p as f32 / 100.0;
                        }
                        this.zoom_open = false;
                    },
                    |this: &mut Calc, open, _cx| this.zoom_open = open)));
        sheets_bar
    }
}
