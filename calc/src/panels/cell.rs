//! The settings of the selected cells: Euro-Office's CellSettings, that is Fill, Borders style,
//! Indent, Text orientation, Text control and Conditional formatting.

use super::*;

impl Calc {
    pub(super) fn cell_card(&self, d: Card, p: Paint, cx: &mut Context<Self>) -> Card {
        let f = self.shown_cell(self.cursor).map(|c| c.fmt.clone()).unwrap_or_default();
        let d = self.cell_fill(d, p, &f, cx);
        let d = self.cell_border_pen(d, p, cx);
        let d = self.cell_border_places(d, p, cx);
        let d = self.cell_turn(d, p, &f, cx);
        let d = self.cell_text_control(d, p, &f, cx);
        self.cell_conditional(d, p, cx)
    }

    /// Fill. The field names the kind of fill; it opens the list of colours
    fn cell_fill(&self, mut d: Card, p: Paint, f: &book::CellFormat, cx: &mut Context<Self>) -> Card {
        let Paint { us, ch } = p;
        let filled = f.fill.is_some() || f.fill_pattern.is_some() || f.fill_grad.is_some();
        d = d.child(p.hd(ui::t!("cs_fill")).mb(px(us * 4.0)));
        d = d.child(p.field("cs-fill")
            .child(if filled { ui::t!("cs_color_fill") } else { ui::t!("cs_no_fill") })
            .child(p.arrow())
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
                    .child(p.arrow())
                    .on_click(cx.listener(|this, e: &gpui::ClickEvent, _, cx| {
                        this.panel_anchor(e);
                        this.run_cmd("fillparag", cx);
                        this.pop_at = None;
                        cx.notify()
                    }))));
        }
        d = d.child(p.sep());
        d
    }

    /// Borders style: the line style and its colour, then the places
    fn cell_border_pen(&self, mut d: Card, p: Paint, cx: &mut Context<Self>) -> Card {
        let Paint { us, ch } = p;
        let pen = self.pen_style;
        let (lw, dashed) = match pen {
            book::BStyle::Medium => (2.0, false),
            book::BStyle::Thick => (3.0, false),
            book::BStyle::Dashed => (1.0, true),
            book::BStyle::Double => (3.0, false),
            _ => (1.0, false),
        };
        let pen_rgb = self.pen_color.unwrap_or(0x000000);
        d = d.child(p.hd(ui::t!("cs_borders")).mb(px(us * 8.0)));
        d = d.child(div().flex().flex_row().items_center().justify_between().gap(px(us * 6.0))
            .child(p.field("cs-pen-style").flex_1()
                .child(div().w(px(us * 60.0)).h(px(lw * us)).bg(ch.text)
                    .when(dashed, |l| l.opacity(0.5)))
                .child(p.arrow())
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
                .child(p.arrow())
                .on_click(cx.listener(|this, e: &gpui::ClickEvent, _, cx| {
                    this.panel_anchor(e);
                    this.open_border_color_pick();
                    this.pop_at = None;
                    cx.notify()
                }))));
        d = d.child(div().mt(px(us * 1.0)).text_size(px(us * 12.0)).text_color(ch.text2)
            .child(ui::t!("cs_select_borders")));
        d
    }

    /// The twelve buttons of the places, in Euro-Office's order
    fn cell_border_places(&self, mut d: Card, p: Paint, cx: &mut Context<Self>) -> Card {
        let Paint { us, ch } = p;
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
             ("diag_u", "diag_up", ui::t!("cs_tip_diag_u"), true),
             ("diag_d", "diag_down", ui::t!("cs_tip_diag_d"), true)],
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
        d = d.child(p.sep());
        d
    }

    /// Indent, and the angle of the text
    fn cell_turn(&self, mut d: Card, p: Paint, f: &book::CellFormat, cx: &mut Context<Self>) -> Card {
        let Paint { us, ch } = p;
        // Indent
        d = d.child(p.hd(ui::t!("cs_indent")).mb(px(0.0)));
        d = d.child(p.spin("cs-indent", f.indent.to_string())
            .child(div().flex().flex_col()
                .child(p.spin_btn("ind-inc", true).on_click(cx.listener(|this, _, _, cx| {
                    this.bump_indent(1);
                    cx.notify()
                })))
                .child(p.spin_btn("ind-dec", false).on_click(cx.listener(|this, _, _, cx| {
                    this.bump_indent(-1);
                    cx.notify()
                })))));
        // Text orientation: the angle, upwards positive as Euro-Office counts it.
        // The model counts as xlsx does (0 to 90 up, 91 to 180 down, 255 stacked).
        let cur_angle = f.rotation.unwrap_or(0);
        let shown = if cur_angle <= 90 { cur_angle } else if cur_angle <= 180 { 90 - cur_angle } else { 0 };
        d = d.child(p.hd(ui::t!("cs_orientation")).mt(px(us * 16.0)));
        d = d.child(div().flex().flex_row().items_center().gap(px(us * 8.0))
            .child(div().text_size(px(us * 12.0)).text_color(ch.text2).child(ui::t!("cs_angle")))
            .child(p.spin("cs-angle", format!("{shown} °"))
                .child(div().flex().flex_col()
                    .child(p.spin_btn("ang-up", true).on_click(cx.listener(move |this, _, _, cx| {
                        let a = (shown + 15).min(90);
                        this.set_rotation(if a >= 0 { a } else { 90 - a }, &format!("{a} °"));
                        cx.notify()
                    })))
                    .child(p.spin_btn("ang-down", false).on_click(cx.listener(move |this, _, _, cx| {
                        let a = (shown - 15).max(-90);
                        this.set_rotation(if a >= 0 { a } else { 90 - a }, &format!("{a} °"));
                        cx.notify()
                    }))))));
        d
    }

    /// Wrap text and Shrink to fit
    fn cell_text_control(&self, mut d: Card, p: Paint, f: &book::CellFormat, cx: &mut Context<Self>) -> Card {
        let us = p.us;
        d = d.child(p.hd(ui::t!("cs_control")).mt(px(us * 16.0)));
        d = d.child(div().flex().flex_col().gap(px(us * 7.0))
            .child(p.check("cs-wrap", f.wrap, ui::t!("cs_wrap"))
                .on_click(cx.listener(|this, _, _, cx| { this.run_cmd("wrap", cx); cx.notify() })))
            .child(p.check("cs-shrink", f.shrink, ui::t!("cs_shrink"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.fmt(|f| f.shrink = !f.shrink);
                    cx.notify()
                }))));
        d = d.child(p.sep());
        d
    }

    /// Conditional formatting: opens the list of rules
    fn cell_conditional(&self, mut d: Card, p: Paint, cx: &mut Context<Self>) -> Card {
        let Paint { us, ch } = p;
        d = d.child(div().id("cs-cond").flex().flex_row().items_center().gap(px(us * 6.0))
            .h(px(us * 24.0)).px(px(us * 4.0)).rounded(px(2.0)).cursor_pointer()
            .hover(move |s| s.bg(ch.hover))
            .child(gpui::svg().path("icons/condformat.svg").size(px(us * 18.0)).text_color(ch.icon))
            .child(div().text_size(px(us * 12.0)).text_color(ch.text)
                .child(ui::t!("conditional_formatting")))
            .child(p.arrow())
            .on_click(cx.listener(|this, e: &gpui::ClickEvent, _, cx| {
                this.panel_anchor(e);
                this.run_cmd("condformat", cx);
                this.pop_at = None;
                cx.notify()
            })));
        d
    }
}
