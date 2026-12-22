//! The Shape button's gallery as Euro-Office draws it (`DataViewShape`): one panel with the
//! recently used shapes on top and then the shapes by category, each as an icon from
//! Euro-Office's shape sprite. A press chooses the shape; the pointer then draws it on the sheet.
//! The document editor draws the same panel (`writer/src/shapegallery.rs`).

use crate::*;
use gpui::prelude::*;

const COLS: usize = 12;
const CELL_W: f32 = 28.0;
const CELL_H: f32 = 24.0;
const MAX_RECENT: usize = 10;

pub(crate) const CATS: &[&str] =
    &["basic_shapes", "block_arrows", "equation_shapes", "flowchart", "stars_ribbons", "callouts", "line_border"];

/// Every shape of every category, in the order of the panel: `(key, label)`
pub(crate) fn all_shapes() -> Vec<(&'static str, &'static str)> {
    CATS.iter().flat_map(|c| shape_gallery(c)).collect()
}

/// The icon of a shape of the sprite
pub(crate) fn shape_icon(key: &str) -> String {
    let (prst, _) = shape_kind(key);
    format!("shape-{}", if prst == "path" { "polyline1" } else { prst })
}

/// The keys of the recently used shapes, newest first (the settings file holds them; the document
/// editor reads and writes the same entry)
pub(crate) fn recent_shape_keys() -> Vec<String> {
    let all = all_shapes();
    ui::settings::get("recent_shapes")
        .unwrap_or_default()
        .split(',')
        .filter(|k| !k.is_empty() && all.iter().any(|(g, _)| g == k))
        .map(str::to_string)
        .take(MAX_RECENT)
        .collect()
}

pub(crate) fn remember_shape(key: &str) {
    let mut v = recent_shape_keys();
    v.retain(|k| k != key);
    v.insert(0, key.to_string());
    v.truncate(MAX_RECENT);
    ui::settings::set("recent_shapes", &v.join(","));
}

impl Calc {
    /// Opens the gallery under the Shape button
    pub(crate) fn open_shape_gallery(&mut self) {
        let at = self.pop_anchor();
        self.pick_kind = "shape-all";
        self.pick_note = None;
        self.pick = Some((menu(&all_shapes()), at));
    }

    pub(crate) fn shape_gallery_panel(
        &self,
        vx: f32,
        vy: f32,
        chrome: &ui::theme::Chrome,
        us: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let chrome = *chrome;
        let items = self.pick.as_ref().map(|(i, _)| i.clone()).unwrap_or_default();
        // (title, indexes into `items`)
        let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
        let recent: Vec<usize> =
            recent_shape_keys().iter().filter_map(|k| items.iter().position(|(g, _)| g == k)).collect();
        if !recent.is_empty() {
            groups.push((ui::t!("shape_recent").to_string(), recent));
        }
        let mut at_item = 0;
        for cat in CATS {
            let n = shape_gallery(cat).len();
            groups.push((shape_cat_label(cat).to_string(), (at_item..at_item + n).collect()));
            at_item += n;
        }
        let width = us * (CELL_W * COLS as f32 + 26.0);
        let rows: usize = groups.iter().map(|(_, g)| g.len().div_ceil(COLS)).sum();
        let want_h = rows as f32 * CELL_H * us + groups.len() as f32 * 26.0 * us + 20.0 * us;
        let (pane_x, pane_y, room_w, room_h) = self.root_pane();
        let wx = (vx + pane_x).min(room_w - width - 8.0).max(0.0);
        let (up, at, max_h) = pop_place(self.pop_top.get() + pane_y, vy + pane_y, want_h, room_h);
        let on_row = if self.pick_kbd { self.pick_sel } else { usize::MAX };
        let mut p = div()
            .id("pick-list")
            .absolute()
            .left(px(wx))
            .w(px(width))
            .max_h(px(max_h))
            .overflow_y_scroll()
            .occlude()
            .p(px(us * 10.0))
            .flex()
            .flex_col()
            .gap(px(us * 4.0))
            .rounded(px(us * ui::menu::size::RADIUS))
            .bg(chrome.toolbar)
            .border_1()
            .border_color(chrome.border)
            .shadow_lg()
            .text_size(px(us * 11.0))
            .text_color(chrome.text)
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
        for (gi, (name, idx)) in groups.into_iter().enumerate() {
            p = p.child(div().px(px(us * 4.0)).py(px(us * 3.0)).child(SharedString::from(name)));
            let mut grid = div().flex().flex_row().flex_wrap();
            for (k, i) in idx.into_iter().enumerate() {
                let (key, label) = items[i].clone();
                let (hover, tipc, kc) = (chrome.hover, label.clone(), key.clone());
                grid = grid.child(
                    div()
                        .id(SharedString::from(format!("shg-{gi}-{k}")))
                        .w(px(us * CELL_W))
                        .h(px(us * CELL_H))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(us * 3.0))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .when(gi > 0 && i == on_row, |s| s.bg(hover))
                        .tooltip(move |_, cx| {
                            let t = tipc.clone();
                            cx.new(|_| crate::view::Tip(t.into(), us)).into()
                        })
                        .child(ui::icon(&shape_icon(&key), us * 20.0, &chrome))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this: &mut Calc, _, _, cx| {
                                cx.stop_propagation();
                                this.choose_shape(&kc, cx);
                                cx.notify();
                            }),
                        ),
                );
            }
            p = p.child(grid);
        }
        if up { p.bottom(px(at)) } else { p.top(px(at)) }.into_any_element()
    }

    /// A shape chosen in the gallery: the pointer draws it on the sheet
    pub(crate) fn choose_shape(&mut self, key: &str, cx: &mut Context<Self>) {
        remember_shape(key);
        self.close_pick();
        self.pick_kind = "shape";
        self.apply_pick(key, cx);
    }
}
