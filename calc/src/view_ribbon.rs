//! The tabs and the buttons of the ribbon, as the window of the sheet draws them
use crate::view::*;
use crate::*;

mod button;
mod groups;
mod layout;

pub(crate) use button::opened_id;
use button::Buttons;

impl Calc {
    /// The top of the window: the title row, the tabs and the buttons of the open tab. Also answers
    /// whether a part (a sheet inside another program) shows a ribbon
    pub(crate) fn view_ribbon(&mut self, part: bool, top: gpui::Stateful<gpui::Div>, chrome: ui::theme::Chrome, us: f32, cx: &mut Context<Self>) -> (gpui::Div, bool) {
        // A part with a ribbon has no File tab
        let part_ribbon = part && self.part_ribbon();
        self.part_leave_file_tab();
        // When the context of the open tab is gone, go back to the tab before it (as Euro-Office does)
        if self.tab_is_hidden(self.tab) {
            const HOME: usize = 1;
            self.tab = if self.tab_is_hidden(self.prev_tab) { HOME } else { self.prev_tab };
        }
        // The key hints (Alt) are drawn inside of the tabs and the buttons: the places of the
        // buttons (`btn_box`) are not known yet while the ribbon is drawn
        let mut tab_hints = std::collections::HashMap::<usize, String>::new();
        let mut hints = std::collections::HashMap::<&'static str, String>::new();
        for (h, to) in self.hint_targets() {
            match to {
                HintTo::Tab(i) => tab_hints.insert(i, h),
                HintTo::Cmd(id) => hints.insert(id, h),
            };
        }
        let tabs = self.ribbon_tabs(part_ribbon, &tab_hints, &chrome, us, cx);
        let card = Buttons::new(self, &chrome, us, hints).card(cx);
        let row = div().flex().flex_col().gap_0p5().px_3().py_1().bg(chrome.toolbar).child(card);
        let bar = div().flex().flex_col().children((!part).then_some(top)).child(tabs);
        let bar = if self.tab == 0 || (!self.show_toolbar && !self.tb_peek) {
            // The File page has no ribbon buttons (Euro-Office); a collapsed ribbon shows the tabs only
            bar
        } else if !self.show_toolbar {
            // Collapsed ribbon opened by a tab: drawn over the sheet, as Euro-Office does
            let over = div().absolute().top_0().left_0().w_full().occlude().child(ui::theme::ribbon_card(row, &chrome, us));
            bar.child(div().relative().w_full().h(px(0.0)).child(gpui::deferred(over).with_priority(2)))
        } else {
            bar.child(ui::theme::ribbon_card(row, &chrome, us))
        };
        (bar, part_ribbon)
    }

    /// The tabs of a PivotTable and of a table are context tabs (as `_state.inpivot` and
    /// `intabledesign` in Euro-Office's Toolbar.js): they show only while the cursor is on one.
    /// A tab without a button that can be pressed is hidden too, but a tab that holds only the
    /// user's Python buttons (made by the ribbon settings file) is shown
    fn tab_is_hidden(&self, i: usize) -> bool {
        let tab = &ribbon::calc_tabs()[i];
        let on_pivot = self.pivot_at(self.cursor).is_some();
        let in_table = self.sheet().tables.iter().any(|t| t.contains(self.cursor));
        Calc::ctx_tab_hidden_with(tab, on_pivot, in_table)
            || (!tab.cmds.iter().any(|c| c.ready && Calc::HANDLED.contains(&c.id))
                && ribbon::user_cmds_for(ribbon::App::Calc, i).is_empty())
    }

    fn ribbon_tabs(&self, part_ribbon: bool, hints: &std::collections::HashMap<usize, String>, chrome: &ui::theme::Chrome, us: f32, cx: &mut Context<Self>) -> gpui::Div {
        ui::tabrow::build(
            cx,
            ui::tabrow::Side::Sheet,
            self.tab,
            us,
            // While a dialog is open the whole ribbon is locked, the tabs too. (A list closes with
            // a press outside of it and locks nothing)
            self.dialog_open(),
            ui::tabrow::Look {
                row_bg: chrome.header_bg,
                tab_on_bg: chrome.tab_on,
                grey: chrome.text3,
                on_fg: chrome.text,
                idle_fg: chrome.text,
                hover_fg: chrome.text,
                find_fg: chrome.text2,
                // Euro-Office draws the Table Design label like the other tabs
                ctx_fg: chrome.text,
                ctx_bg: chrome.header_bg,
            },
            self.btn_box.clone(),
            // The File tab is left out of a part's tab row
            |i| self.tab_is_hidden(i) || (part_ribbon && i == 0),
            |i| ribbon::calc_tabs()[i].cmds.iter().any(|c| c.id == "pivot-layout" || c.id == "td-header"),
            |i| hints.get(&i).cloned(),
            |this: &mut Calc, i, cx| {
                this.close_menus();
                if this.tab != 0 {
                    this.prev_tab = this.tab;
                }
                // A collapsed ribbon opens when its tab is pressed
                let reopen = !this.show_toolbar && i != 0 && !(this.tab == i && this.tb_peek);
                this.tab = i;
                this.tb_peek = reopen;
                cx.notify()
            },
            |this: &mut Calc, cx| {
                this.close_menus();
                this.run_cmd("replace", cx);
                cx.notify()
            },
        )
    }
}
