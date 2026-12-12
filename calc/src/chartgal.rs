//! The chart gallery of the Insert tab's Chart button and of the recommended chart list.
//!
//! Euro-Office shows the chart types as a gallery of 40 px icons grouped by kind (column,
//! line, pie, bar, area, XY), 364 px wide, with the type name as a tooltip. This one shows
//! only the types that the chart script (`pyrun::CHART_PY`, matplotlib) draws.
//!
//! Left out of Euro-Office's 36 types: the six 3-D types (column, stacked column, 100%
//! stacked column, perspective column, line, pie and the three 3-D bar types), the stock
//! chart, the two smooth-line scatter types, the three radar types and the four combo types.
//! The script has no 3-D drawing, no open-high-low-close data, no smoothing, no radar axes
//! and no mix of two kinds, so a tile for them would draw something else.

use crate::*;
use gpui::{div, px};

/// One tile: the kind id the script takes (`kind` of its spec) and Euro-Office's icon
/// (the `chart-*` icons of face).
pub(crate) struct Tile {
    pub(crate) kind: &'static str,
    pub(crate) icon: &'static str,
}

const fn t(kind: &'static str, icon: &'static str) -> Tile {
    Tile { kind, icon }
}

/// The groups in Euro-Office's order. The first field names the group (see [`group_title`]).
pub(crate) const GROUPS: &[(&str, &[Tile])] = &[
    (
        "column",
        &[
            t("bar", "chart-column-normal"),
            t("bar-stack", "chart-column-stack"),
            t("bar-pstack", "chart-column-pstack"),
        ],
    ),
    (
        "line",
        &[
            t("line", "chart-line-normal"),
            t("line-stack", "chart-line-stack"),
            t("line-pstack", "chart-line-pstack"),
            t("line-marker", "chart-line-normal-marker"),
            t("line-stack-marker", "chart-line-stack-marker"),
            t("line-pstack-marker", "chart-line-pstack-marker"),
        ],
    ),
    ("pie", &[t("pie", "chart-pie-normal"), t("doughnut", "chart-pie-doughnut")]),
    (
        "bar",
        &[
            t("barh", "chart-bar-normal"),
            t("barh-stack", "chart-bar-stack"),
            t("barh-pstack", "chart-bar-pstack"),
        ],
    ),
    (
        "area",
        &[
            t("area", "chart-area-normal"),
            t("area-stack", "chart-area-stack"),
            t("area-pstack", "chart-area-pstack"),
        ],
    ),
    (
        "scatter",
        &[
            t("scatter", "chart-point-normal"),
            t("scatter-line-marker", "chart-point-line-marker"),
            t("scatter-line", "chart-point-line"),
        ],
    ),
];

/// Every kind id of the gallery, in the order of the tiles.
pub(crate) fn all_kinds() -> Vec<&'static str> {
    GROUPS.iter().flat_map(|(_, tiles)| tiles.iter().map(|x| x.kind)).collect()
}

/// The icon of a kind (Euro-Office's tile for it).
pub(crate) fn kind_icon(kind: &str) -> &'static str {
    GROUPS
        .iter()
        .flat_map(|(_, tiles)| tiles.iter())
        .find(|x| x.kind == kind)
        .map(|x| x.icon)
        .unwrap_or("chart-column-normal")
}

/// The heading of a group (Euro-Office's group names).
pub(crate) fn group_title(group: &str) -> SharedString {
    match group {
        "line" => ui::t!("chart_line").into(),
        "pie" => ui::t!("chart_pie").into(),
        "bar" => ui::t!("chart_bar").into(),
        "area" => ui::t!("chart_area").into(),
        "scatter" => ui::t!("chart_scatter").into(),
        _ => ui::t!("chart_column").into(),
    }
}

/// The tooltip of a tile: Euro-Office's name of the type.
/// (`ui::t!` takes literals only, so the keys are tied here.)
pub(crate) fn kind_tip(kind: &str) -> SharedString {
    match kind {
        "bar-stack" => ui::t!("chart_tip_bar_stack").into(),
        "bar-pstack" => ui::t!("chart_tip_bar_pstack").into(),
        "barh" => ui::t!("chart_tip_barh").into(),
        "barh-stack" => ui::t!("chart_tip_barh_stack").into(),
        "barh-pstack" => ui::t!("chart_tip_barh_pstack").into(),
        "line" => ui::t!("chart_line").into(),
        "line-stack" => ui::t!("chart_tip_line_stack").into(),
        "line-pstack" => ui::t!("chart_tip_line_pstack").into(),
        "line-marker" => ui::t!("chart_tip_line_marker").into(),
        "line-stack-marker" => ui::t!("chart_tip_line_stack_marker").into(),
        "line-pstack-marker" => ui::t!("chart_tip_line_pstack_marker").into(),
        "pie" => ui::t!("chart_pie").into(),
        "doughnut" => ui::t!("chart_tip_doughnut").into(),
        "area" => ui::t!("chart_area").into(),
        "area-stack" => ui::t!("chart_tip_area_stack").into(),
        "area-pstack" => ui::t!("chart_tip_area_pstack").into(),
        "scatter" => ui::t!("chart_tip_scatter").into(),
        "scatter-line-marker" => ui::t!("chart_tip_scatter_line_marker").into(),
        "scatter-line" => ui::t!("chart_tip_scatter_line").into(),
        _ => ui::t!("chart_tip_bar").into(),
    }
}

/// Euro-Office's sizes (px at 100%): tile 42 (a 1 px border around a 40 px icon) with 6 px
/// between tiles, a heading line of 18, 9 between groups, 17 above the first heading and 13
/// below the last row, 14 on the left and 364 wide.
const PANEL_W: f32 = 364.0;
const TILE: f32 = 42.0;
const TILE_GAP: f32 = 6.0;
const HEAD_H: f32 = 18.0;
const GROUP_GAP: f32 = 9.0;
const PAD_TOP: f32 = 17.0;
const PAD_BOTTOM: f32 = 13.0;
const PAD_X: f32 = 14.0;
const PER_ROW: usize = 7;

impl Calc {
    /// Opens the gallery of every type under the Chart button.
    pub(crate) fn chart_menu(&mut self) {
        if self.anchor.is_none() {
            self.status = ui::t!("select_range_chart_first").into();
            return;
        }
        let at = self.pop_anchor();
        let items: Vec<(String, String)> =
            all_kinds().iter().map(|k| (k.to_string(), kind_tip(k).to_string())).collect();
        self.pick_note = None;
        self.pick_kind = "chart-kind-pick";
        self.pick = Some((items, at));
    }

    /// The panel of the gallery. `pick` holds the tiles (key = kind id, label = tooltip) in
    /// the order of the tiles. With a note (the recommended chart list) the tiles of the
    /// list stand in one group titled with the note; without it they are grouped as
    /// Euro-Office's gallery is.
    pub(crate) fn chart_gallery_panel(
        &self,
        vx: f32,
        vy: f32,
        chrome: &ui::theme::Chrome,
        us: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let items = self.pick.as_ref().map(|(i, _)| i.clone()).unwrap_or_default();
        let chrome = *chrome;
        // The groups to draw: (title, indexes into `items`)
        let mut groups: Vec<(SharedString, Vec<usize>)> = Vec::new();
        match &self.pick_note {
            Some(note) => groups.push((note.clone(), (0..items.len()).collect())),
            None => {
                for (g, tiles) in GROUPS {
                    let idx: Vec<usize> = tiles
                        .iter()
                        .filter_map(|x| items.iter().position(|(k, _)| k == x.kind))
                        .collect();
                    if !idx.is_empty() {
                        groups.push((group_title(g), idx));
                    }
                }
            }
        }
        let rows: usize = groups.iter().map(|(_, idx)| idx.len().div_ceil(PER_ROW)).sum();
        let want_h = us
            * (PAD_TOP
                + PAD_BOTTOM
                + groups.len() as f32 * HEAD_H
                + (groups.len().saturating_sub(1)) as f32 * GROUP_GAP
                + rows as f32 * TILE
                + (rows.saturating_sub(groups.len())) as f32 * TILE_GAP);
        let (pane_x, pane_y, _, _) = self.pane_box.get();
        let w = us * PANEL_W;
        let wx = (vx + pane_x).min(self.view_w_px - w - 8.0).max(0.0);
        let (up, at, _) = pop_place(self.pop_top.get() + pane_y, vy + pane_y, want_h, self.view_h_px);
        let on_row = if self.pick_kbd { self.pick_sel } else { usize::MAX };
        let mut body = div()
            .flex()
            .flex_col()
            .pt(px(us * PAD_TOP))
            .pb(px(us * PAD_BOTTOM))
            .px(px(us * PAD_X));
        let n_groups = groups.len();
        for (gi, (title, idx)) in groups.into_iter().enumerate() {
            let mut tiles = div().flex().flex_row().flex_wrap().gap(px(us * TILE_GAP));
            for i in idx {
                let (key, tip) = items[i].clone();
                let (hover, k, tipc) = (chrome.hover, key.clone(), tip.clone());
                tiles = tiles.child(
                    div()
                        .id(SharedString::from(format!("cg{i}")))
                        .w(px(us * TILE))
                        .h(px(us * TILE))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(us * 3.0))
                        .border_1()
                        .border_color(if i == on_row { chrome.accent } else { chrome.border })
                        .cursor_pointer()
                        .hover(move |st| st.bg(hover))
                        .when(i == on_row, |st| st.bg(hover))
                        .child(ui::icon(kind_icon(&key), us * 40.0, &chrome))
                        .tooltip(move |_, cx| {
                            let t = tipc.clone();
                            cx.new(|_| crate::view::Tip(t.into(), us)).into()
                        })
                        .tooltip_show_delay(std::time::Duration::from_millis(150))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(move |this: &mut Calc, _, _, cx| {
                                cx.stop_propagation();
                                this.close_pick();
                                this.apply_pick(&k, cx);
                                cx.notify();
                            }),
                        ),
                );
            }
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .when(gi + 1 < n_groups, |d| d.mb(px(us * GROUP_GAP)))
                    .child(
                        div()
                            .h(px(us * HEAD_H))
                            .pl(px(us * 4.0))
                            .flex()
                            .items_center()
                            .text_size(px(us * 12.0))
                            .text_color(chrome.text)
                            .child(title),
                    )
                    .child(tiles),
            );
        }
        let panel = div()
            .id("pick-list")
            .absolute()
            .left(px(wx))
            .w(px(w))
            .rounded(px(us * ui::menu::size::RADIUS))
            .bg(chrome.toolbar)
            .border_1()
            .border_color(chrome.border)
            .shadow_lg()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .occlude()
            .child(body);
        if up { panel.bottom(px(at)) } else { panel.top(px(at)) }.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tile_has_an_icon_a_tip_and_a_kind_the_script_reads() {
        let kinds = all_kinds();
        assert_eq!(kinds.len(), 20);
        for k in &kinds {
            assert!(face::icons::find(kind_icon(k)).is_some(), "no icon for {k}");
            assert!(!kind_tip(k).is_empty(), "no tip for {k}");
            // The script splits the kind at "-": its base and the suffixes it knows
            let mut parts = k.split('-');
            let base = parts.next().unwrap();
            assert!(
                ["bar", "barh", "line", "area", "pie", "doughnut", "scatter"].contains(&base),
                "{k}: base kind"
            );
            for p in parts {
                assert!(["stack", "pstack", "marker", "line"].contains(&p), "{k}: suffix {p}");
            }
        }
        // Each base kind and suffix is handled by the script text
        for word in ["doughnut", "pstack", "\"stack\"", "\"marker\"", "\"line\"", "barh"] {
            assert!(crate::CHART_PY.contains(word), "CHART_PY lacks {word}");
        }
        let mut sorted = kinds.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), kinds.len(), "a kind is on two tiles");
        let icons: std::collections::HashSet<_> = kinds.iter().map(|k| kind_icon(k)).collect();
        assert_eq!(icons.len(), kinds.len(), "two tiles share an icon");
    }

    #[test]
    fn the_recommended_kinds_are_tiles_of_the_gallery() {
        let all = all_kinds();
        for (points, series) in [(5, 1), (20, 2), (30, 3)] {
            let sh = RangeShape {
                points,
                series,
                first_col_numeric: true,
                first_col_time: true,
                has_negative: false,
            };
            for k in recommended_kinds(sh) {
                assert!(all.contains(&k), "{k} is recommended but has no tile");
            }
        }
    }
}
