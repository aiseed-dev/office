//! The settings of the table that the cell pointer is in.

use super::*;

impl Calc {
    /// Euro-Office's table settings (TableSettings.js): the name, the check boxes for the header
    /// and total rows, banded rows and columns, first and last column and the filter button, then
    /// Convert to range and Resize. None when the cell pointer is in no table.
    pub(super) fn table_card(&self, mut d: Card, p: Paint, cx: &mut Context<Self>) -> Option<Card> {
        let Paint { us, ch } = p;
        let t = self.sheet().tables.iter().find(|t| t.contains(self.cursor)).cloned()?;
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
                    .child(div().text_size(px(us * 12.0)).text_color(ch.text).child(ribbon_label(id)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.run_cmd(id, cx);
                        cx.notify()
                    })),
            );
        }
        d = d.child(col);
        d = d.child(div().h(px(1.0)).my(px(us * 8.0)).bg(ch.divider));
        for (id, text) in [("td-resize", ribbon_label("td-resize")), ("td-torange", ribbon_label("td-torange"))] {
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
        Some(d)
    }
}
