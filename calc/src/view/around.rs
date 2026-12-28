//! What stands on and around the grid besides the cells: the scroll bars, the lines where the
//! paper ends, the tip of a link, the notices, and the File page that covers all of it.
use crate::*;
use ui::theme::Chrome;

impl Calc {
    /// The wheel moves the grid; with Ctrl it zooms, as in Excel
    pub(super) fn wheel_turned(&mut self, e: &gpui::ScrollWheelEvent, cx: &mut Context<Self>) {
        if e.modifiers.control {
            let up = match e.delta {
                gpui::ScrollDelta::Pixels(p) => f32::from(p.y) > 0.0,
                gpui::ScrollDelta::Lines(l) => l.y > 0.0,
            };
            self.run_cmd(if up { "zoom-in" } else { "zoom-out" }, cx);
            cx.notify();
            return;
        }
        let (dx, dy) = match e.delta {
            // Smooth (touchpad) deltas are pixels: scroll by the size of a row and a column. Wheel
            // deltas are lines: GPUI on Linux and Windows already sends 3 lines per notch, as
            // Euro-Office scrolls 3 rows; macOS sends 1 per notch there
            gpui::ScrollDelta::Pixels(p) => (
                -f32::from(p.x) / (self.col_px(self.view.col)).max(1.0),
                -f32::from(p.y) / self.row_px(self.view.row).max(1.0),
            ),
            gpui::ScrollDelta::Lines(l) => {
                let k = if cfg!(target_os = "macos") { 3.0 } else { 1.0 };
                (-l.x * k, -l.y * k)
            }
        };
        self.wheel.0 += dy;
        self.wheel.1 += dx;
        let dr = self.wheel.0.trunc() as i32;
        let dc = self.wheel.1.trunc() as i32;
        self.wheel.0 -= dr as f32;
        self.wheel.1 -= dc as f32;
        if dr == 0 && dc == 0 {
            return;
        }
        // In a split window the part under the pointer moves, as in Excel
        let (top, left, right_align) = self.split_edge();
        let (bx, by, _, _) = self.pane_box.get();
        let (mx, my) = (f32::from(e.position.x) - bx, f32::from(e.position.y) - by);
        let over_split =
            top.is_some_and(|y| my < y) || left.is_some_and(|x| if right_align { mx > x } else { mx < x });
        let to = if over_split { &mut self.split_view } else { &mut self.view };
        to.row = (to.row as i32 + dr).clamp(0, 9999) as u32;
        to.col = (to.col as i32 + dc).clamp(0, 255) as u32;
        cx.notify();
    }

    /// The scroll bars of the grid (ui::scrollbar), in rows and columns: the vertical one at the
    /// right, the horizontal one along the bottom
    pub(super) fn grid_scroll_bars(&self, chrome: &Chrome, us: f32, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let (ext_r, ext_c) = self.sheet().extent();
        let fit_r = self.rows_snug();
        let fit_c = self.cols_fit().saturating_sub(1).max(1);
        // Euro-Office's thumb is almost the whole track when the data fits the window
        let metrics = |extent: u32, fit: u32, first: u32| ui::scrollbar::Metrics {
            content: (extent.max(first + fit) + 1) as f32,
            view: fit as f32,
            offset: first as f32,
            step: 1.0,
        };
        let down = metrics(ext_r, fit_r, self.view.row);
        let across = metrics(ext_c, fit_c, self.view.col);
        let thick = px(us * ui::scrollbar::THICKNESS);
        let mut out = Vec::new();
        if down.scrolls() {
            let bar = ui::scrollbar::vbar("grid-vbar", &self.vbar, down, chrome, us, cx, |this: &mut Calc, off, cx| {
                this.view.row = off.round().max(0.0) as u32;
                cx.notify();
            });
            out.push(div().absolute().right(px(0.0)).top(px(self.head_h())).bottom(thick).child(bar).into_any_element());
        }
        if across.scrolls() {
            let bar = ui::scrollbar::hbar("grid-hbar", &self.hbar, across, chrome, us, cx, |this: &mut Calc, off, cx| {
                this.view.col = off.round().max(0.0) as u32;
                cx.notify();
            });
            out.push(div().absolute().left(px(self.head_w())).right(thick).bottom(px(0.0)).child(bar).into_any_element());
        }
        // The square where the two bars meet is empty (Euro-Office); without a fill the grid shows
        // through it
        if down.scrolls() && across.scrolls() {
            let square = div().absolute().right(px(0.0)).bottom(px(0.0)).w(thick).h(thick).bg(chrome.pane);
            out.push(square.into_any_element());
        }
        out
    }

    /// Where the paper ends (the dashed lines of the page break preview), counted as printing
    /// does (`paper::grid::page_starts`). A break set by hand is a solid line in the accent
    /// colour, one where the paper is full a dashed grey line
    pub(super) fn page_break_lines(&self, chrome: &Chrome) -> Vec<gpui::AnyElement> {
        if !self.show_breaks {
            return Vec::new();
        }
        let (rows, cols) = self.page_breaks_now();
        let sh = self.sheet();
        let first_col = self.visible_cols().first().copied().unwrap_or(0);
        let first_row = self.visible_rows().first().copied().unwrap_or(0);
        let look = |d: gpui::Div, by_hand: bool| {
            let d = d.absolute().border_color(if by_hand { chrome.accent } else { chrome.control_border });
            if by_hand { d.into_any_element() } else { d.border_dashed().into_any_element() }
        };
        let mut out = Vec::new();
        for r in rows {
            let Some((_, y)) = self.cell_origin_px(Pos::new(r, first_col)) else { continue };
            // The width is stated: with only left and right it would be 0. A dashed line of 1 px
            // looks solid, so it has 2
            let width = (self.view_w_px - self.head_w()).max(0.0);
            let line = div().left(px(self.head_w())).top(px(y)).w(px(width)).h(px(2.0)).border_t_2();
            out.push(look(line, sh.row_breaks.contains(&r)));
        }
        for c in cols {
            let Some((x, _)) = self.cell_origin_px(Pos::new(first_row, c)) else { continue };
            let height = (self.view_h_px - self.head_h()).max(0.0);
            let line = div().top(px(self.head_h())).left(px(x)).h(px(height)).w(px(2.0)).border_l_2();
            out.push(look(line, sh.col_breaks.contains(&c)));
        }
        out
    }

    /// The link of the cell with the cursor, in a card beside the cell
    pub(super) fn link_tip(&self, us: f32) -> Option<gpui::Div> {
        let link = self.sheet().links.get(&self.cursor)?;
        // The ScreenTip written for the link stands in front, as in Excel
        let own = self.sheet().link_tips.get(&self.cursor).filter(|t| !t.is_empty()).cloned();
        let (x, y) = self.cell_origin_px(self.cursor)?;
        let lines = own.into_iter().chain([ui::tf!("link_ctrl_click_opens", link)]);
        let card = div()
            .absolute()
            .left(px(x + self.col_px(self.cursor.col) + 6.0))
            .top(px(y))
            .max_w(px(280.0))
            .p_2()
            .rounded_md()
            .bg(rgb(0xFFF9DB))
            .border_1()
            .border_color(rgb(0xE0C97F))
            .shadow_lg();
        Some(card.children(
            lines.map(|t| div().text_size(px(us * 11.5)).text_color(rgb(0x5C4A00)).child(SharedString::from(t))),
        ))
    }

    /// "The macros of this folder are stopped" with the button that trusts the folder: a card at
    /// the lower right of the grid area (the notice box of Euro-Office), shown while the open
    /// folder is stopped and the user did not close the card for this folder
    pub(super) fn stopped_folder_card(&self, chrome: &Chrome, us: f32, cx: &mut Context<Self>) -> Option<gpui::Div> {
        self.folder_notice()?;
        let card = ui::notice::notice_card(
            us,
            chrome,
            ui::t!("macros_folder_stopped").into(),
            ui::t!("trust_this_folder").into(),
            cx.listener(|this, _, _, cx| this.trust_open_folder(cx)),
            cx.listener(|this, _, _, cx| {
                this.close_folder_notice();
                cx.notify();
            }),
        );
        let at = div().absolute().left(px(us * 24.0)).right(px(us * 24.0)).bottom(px(us * 12.0));
        Some(at.flex().flex_col().child(card))
    }

    /// What was left out when the file was read. A workbook taken out of a damaged file has
    /// another heading and colour, because it lost more
    pub(super) fn read_notes(&self, us: f32) -> Option<gpui::Div> {
        if self.notes.is_empty() {
            return None;
        }
        let (bg, edge, fg, heading) = if self.damaged_now().is_some() {
            (0xFDECEA, 0xE9B0A8, 0x8A2A1B, ui::t!("damaged_heading"))
        } else {
            (0xFFF6E6, 0xE8D5A8, 0x8A4B00, ui::t!("skipped_version"))
        };
        let line = |size: f32| div().text_size(px(us * size)).text_color(rgb(fg));
        let head = line(11.5).font_weight(gpui::FontWeight::BOLD).child(heading);
        let card = div().px_4().py_2().bg(rgb(bg)).border_t_1().border_color(rgb(edge)).child(head);
        Some(card.children(self.notes.iter().map(|x| line(11.0).child(x.clone()))))
    }

    /// The File page over the whole window. In aiseed office the app draws it, for documents and
    /// sheets alike
    pub(super) fn file_page(&mut self, chrome: &Chrome, us: f32, cx: &mut Context<Self>) -> Option<gpui::Div> {
        if self.tab != 0 || self.embedded {
            return None;
        }
        let look = ui::filemenu::SideLook {
            bg: chrome.pane,
            border: chrome.border,
            fg: chrome.text,
            gray: chrome.text3,
            hover: chrome.hover,
            scale: us,
        };
        // The places of the entries are noted, so that the checking tools can press them
        let places = Some(self.btn_box.clone());
        let menu = ui::filemenu::sidebar(&look, &self.file_menu(), places, cx, |this: &mut Calc, id, cx| {
            this.file_menu_click(id, cx)
        });
        let pane = self.file_pane(cx);
        let page = div().absolute().inset_0().bg(gpui::white()).flex().flex_row();
        Some(page.on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(menu).child(pane))
    }
}
