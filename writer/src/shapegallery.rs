//! The Shape button's gallery as Euro-Office draws it (`DataViewShape`): one panel with the
//! recently used shapes on top and then the shapes by category, each as a 20 px icon from
//! Euro-Office's shape sprite. A press inserts the shape as a shape of the document (`shape_image`).

use crate::*;

/// How many icons stand in a row, and the space one takes (px at 100%)
const COLS: usize = 12;
const CELL_W: f32 = 28.0;
const CELL_H: f32 = 24.0;
const MAX_RECENT: usize = 10;

impl Writer {
    /// The keys of the recently used shapes, newest first (kept in the settings file)
    pub(crate) fn recent_shape_keys(&self) -> Vec<String> {
        ui::settings::get("recent_shapes")
            .unwrap_or_default()
            .split(',')
            .filter(|k| !k.is_empty() && crate::keys::SHAPE_CATS.iter().any(|c| crate::keys::shape_gallery(c).iter().any(|(g, _)| g == k)))
            .map(str::to_string)
            .take(MAX_RECENT)
            .collect()
    }

    fn remember_shape(&mut self, key: &str) {
        let mut v = self.recent_shape_keys();
        v.retain(|k| k != key);
        v.insert(0, key.to_string());
        v.truncate(MAX_RECENT);
        ui::settings::set("recent_shapes", &v.join(","));
    }

    /// The gallery panel under the Shape button
    pub(crate) fn shape_gallery_panel(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let us = self.ui_scale;
        let c = ui::theme::chrome(self.dark, ui::theme::App::Doc);
        let (bx, by, _bw, bh) = self.btn_box.borrow().get("insshape").copied().unwrap_or((16.0, 8.0, 0.0, 0.0));
        let mut groups: Vec<(String, Vec<&'static str>)> = Vec::new();
        let recent: Vec<&'static str> = self
            .recent_shape_keys()
            .iter()
            .filter_map(|k| crate::keys::SHAPE_CATS.iter().flat_map(|c| crate::keys::shape_gallery(c)).find(|(g, _)| g == k).map(|(g, _)| g))
            .collect();
        if !recent.is_empty() {
            groups.push((ui::t!("shape_recent").to_string(), recent));
        }
        for cat in crate::keys::SHAPE_CATS {
            groups.push((crate::keys::shape_cat_label(cat).to_string(), crate::keys::shape_gallery(cat).into_iter().map(|(k, _)| k).collect()));
        }
        let width = us * (CELL_W * COLS as f32 + 26.0);
        let rows: usize = groups.iter().map(|(_, g)| g.len().div_ceil(COLS)).sum();
        let want_h = rows as f32 * CELL_H + groups.len() as f32 * 26.0 + 20.0;
        let (up, at, max_h) = ui::combo::pop_place(by, by + bh, want_h, self.room().1);
        let x = ui::combo::pop_x_w(bx, self.room().0, width / us);
        let mut p = div().id("shape-gallery").absolute().left(px(x)).w(px(width)).max_h(px(max_h)).overflow_y_scroll().occlude()
            .p(px(us * 10.0)).flex().flex_col().gap(px(us * 4.0))
            .rounded(px(us * 8.0)).bg(c.toolbar).border_1().border_color(c.border).shadow_md()
            .text_size(px(us * 11.0)).text_color(c.text)
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
        for (gi, (name, keys)) in groups.into_iter().enumerate() {
            p = p.child(div().px(px(us * 4.0)).py(px(us * 3.0)).child(SharedString::from(name)));
            let mut grid = div().flex().flex_row().flex_wrap();
            for (i, key) in keys.into_iter().enumerate() {
                let (prst, label) = crate::keys::shape_kind(key);
                let hover = c.hover;
                grid = grid.child(
                    div().id(SharedString::from(format!("shg-{gi}-{i}"))).w(px(us * CELL_W)).h(px(us * CELL_H)).flex().items_center().justify_center()
                        .rounded(px(us * 3.0)).cursor_pointer().hover(move |s| s.bg(hover))
                        .tooltip(move |_, cx| cx.new(|_| crate::view::Tip(label.into(), us)).into())
                        .child(ui::icon(&format!("shape-{}", if prst == "path" { "polyline1" } else { prst }), us * 20.0, &c))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |t, _, _, cx| {
                            cx.stop_propagation();
                            t.open_list = None;
                            t.remember_shape(key);
                            t.shape_draw_start(prst, label);
                            cx.notify();
                        })),
                );
            }
            p = p.child(grid);
        }
        if up { p.bottom(px(at)) } else { p.top(px(at)) }
    }
}
