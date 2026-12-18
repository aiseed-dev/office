//! **Dropdown** (docs/design/flet-client.ja.adoc, "段 5 の状態 (その 2)"; step 5 of
//! the Flet client).
//!
//! Flet 1.0's `Dropdown` is Flutter's Material 3 `DropdownMenu` (`dropdown_menu.dart`
//! in the Dart client), not the old `DropdownButton`: an outlined text field that
//! is not edited, 48 high, with an arrow button at its end, and a menu of the
//! options that opens below it. The menu is drawn above the other controls
//! (`deferred` and `anchored` of gpui) and keeps inside the window.
//!
//! Events: a choice writes `value` (the option's `key`, or its `text` when it has no
//! key) and `text` (the option's label) to Python's control, then sends `select` with
//! the key. Editing (`editable`, `enable_filter`, `on_text_change`) is not drawn: the
//! field is never edited here.

use super::*;
use fletview::Prop;

/// Flet's number for `ft.Icons.ARROW_DROP_DOWN` and `ARROW_DROP_UP`
const ARROW_DOWN: i64 = 65989;
const ARROW_UP: i64 = 65997;

/// The menu that is open: the Dropdown, the option that is highlighted (by the
/// keyboard, or the chosen one when the menu opened), and whether the keyboard
/// moved it (the field then shows that option's label)
#[derive(Clone, Copy)]
pub(super) struct DropOpen {
    pub id: ControlId,
    pub highlight: Option<usize>,
    pub by_key: bool,
}

/// One option of a Dropdown
struct Opt {
    id: ControlId,
    key: String,
    label: String,
}

/// A glyph of the Material Icons font
fn glyph(code: i64, size: f32, ink: gpui::Rgba) -> AnyElement {
    let ch = fletview::icon_char(code).unwrap_or(' ');
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(size))
        .font_family(fletview::MATERIAL_ICONS_FAMILY)
        .text_size(px(size))
        .line_height(px(size))
        .font_weight(FontWeight::NORMAL)
        .text_color(ink)
        .child(SharedString::from(ch.to_string()))
        .into_any_element()
}

/// The width of `s` at `size` in the page's font, with the letter spacing of
/// Material's body text (0.5 at 16, 0.25 at 14)
pub(super) fn text_width(cx: &App, s: &str, size: f32) -> f32 {
    let ts = cx.text_system();
    let font = page_font_cached().unwrap_or_else(|| gpui::font(".SystemUIFont"));
    let id = ts.resolve_font(&font);
    let spacing = if size >= 16.0 { 0.5 } else { 0.25 };
    s.chars().map(|c| f32::from(ts.layout_width(id, px(size), c)) + spacing).sum()
}

impl FletView {
    /// Closes the open menu without a choice; where the keyboard had moved the
    /// highlight, the field keeps showing that option
    pub(super) fn close_dropdown(&mut self) {
        if let Some(o) = self.drop_open.take() {
            self.drop_kept = o.highlight.filter(|_| o.by_key).map(|i| (o.id, i));
        }
    }

    /// The options of a Dropdown that are shown
    fn dropdown_options(&self, c: &Control) -> Vec<Opt> {
        self.tree
            .children(c.id, "options")
            .into_iter()
            .filter_map(|oid| {
                let o = self.tree.get(oid)?;
                let key = o.get_str("key").or_else(|| o.get_str("text"))?.to_string();
                let label = o.get_str("text").or_else(|| o.get_str("key"))?.to_string();
                Some(Opt { id: oid, key, label })
            })
            .collect()
    }

    /// The width a Dropdown without a `width` takes (`_RenderDropdownMenuBody`
    /// adds up the widest option, with the label and the hint of the field). The
    /// numbers were fitted to what the real client draws: at least 112, plus 17,
    /// the widest option and 42, the label and 55, the hint and 63.
    fn dropdown_width(&self, c: &Control, opts: &[Opt], size: f32, cx: &App) -> f32 {
        let w = |s: &str, extra: f32| text_width(cx, s, size) + extra;
        let mut widest = 112.0f32;
        for o in opts {
            widest = widest.max(w(&o.label, 42.0));
        }
        if let Some(Prop::Value(v)) = c.get("label") {
            if let Some(l) = v.as_str().filter(|l| !l.is_empty()) {
                widest = widest.max(w(l, 55.0));
            }
        }
        if let Some(h) = c.get_str("hint_text").filter(|h| !h.is_empty()) {
            widest = widest.max(w(h, 63.0));
        }
        widest + 17.0
    }

    /// The text the field shows: the label of the option the keyboard is on (while
    /// the menu is open), else the chosen option's label, else the `text` Python set
    fn dropdown_text(&self, c: &Control, opts: &[Opt]) -> String {
        if let Some(open) = self.drop_open.filter(|o| o.id == c.id && o.by_key) {
            if let Some(o) = open.highlight.and_then(|i| opts.get(i)) {
                return o.label.clone();
            }
        }
        if let Some(o) = self.drop_kept.filter(|k| k.0 == c.id).and_then(|k| opts.get(k.1)) {
            return o.label.clone();
        }
        match c.get_str("value") {
            Some(v) => opts.iter().find(|o| o.key == v).map(|o| o.label.clone()).unwrap_or_default(),
            None => c.get_str("text").unwrap_or("").to_string(),
        }
    }

    /// Dropdown (`dropdown_menu.dart`): the field is an outlined text field 48 high
    /// with a 1px outline border (on-surface while hovered), 4px corners, 16 either
    /// side, the text in bodyLarge (16, on-surface), and an arrow (24,
    /// on-surface-variant) in a 40 circle 4 from the right edge. The label sits inside while there is no value and moves onto the
    /// top border (12) once there is one; the hint shows only without a label.
    /// Disabled: on-surface at 12% for the border and 38% for the text. Without a
    /// `width` it is as wide as `dropdown_width` says. The menu: see `dropdown_menu`.
    /// `value`, `options` (with `leading_icon` and `trailing_icon`), `label`,
    /// `hint_text`, `text_size`, `color`, `border_color`, `border_width`,
    /// `border_radius`, `filled`, `fill_color`, `bgcolor` (of the menu),
    /// `menu_height`, `menu_width` and the event `select` are read; `editable`,
    /// `enable_filter`, `enable_search`, `error_text`, `helper_text`, `border`,
    /// `leading_icon` and `text_align` are not.
    pub(super) fn dropdown(&self, c: &Control, cx: &mut Context<Self>) -> AnyElement {
        let k = self.scheme();
        let id = c.id;
        let disabled = self.is_disabled(c);
        let opts = self.dropdown_options(c);
        let size = c.get_f64("text_size").map_or(16.0, |s| s as f32);
        let open = self.drop_open.filter(|o| o.id == id);
        let shown = self.dropdown_text(c, &opts);
        let label = match c.get("label") {
            Some(Prop::Value(v)) => v.as_str().unwrap_or("").to_string(),
            _ => String::new(),
        };
        let hint = c.get_str("hint_text").unwrap_or("").to_string();
        let width = c.get_f64("width").map(|w| w as f32).unwrap_or_else(|| self.dropdown_width(c, &opts, size, cx));
        let focused = self.focused == Some(id) && !disabled;
        // The field is as high as its text (1.5 times the size) and 24 more: 48 at 16
        let height = size * 1.5 + 24.0;
        let dim = |a: f32| alpha(gpui::rgb(k.on_surface), a);
        let ink = if disabled { dim(0.38) } else { c.get_str("color").and_then(|s| color(s, k)).unwrap_or(gpui::rgb(k.on_surface)) };
        let soft = if disabled { dim(0.38) } else { gpui::rgb(k.on_surface_variant) };
        let group = name("ddg", id);
        let leading = c.get_value("leading_icon").and_then(Value::as_i64);
        let mut d = div()
            .id(name("dd", id))
            .group(group.clone())
            .relative()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .w(px(width))
            .h(px(height))
            .pl(px(if leading.is_some() { 8.0 } else { 16.0 }))
            .pr(px(48.0))
            .gap(px(12.0))
            .text_size(px(size))
            .text_color(ink);
        if let Some(h) = self.toggles.get(&id) {
            d = d.track_focus(h);
        }
        // The outline is a layer of its own, so that the label can be drawn over it
        let radius = c.get("border_radius").map_or(4.0, boxes::radius_value);
        let border_w = c.get_f64("border_width").map_or(1.0, |w| w as f32);
        let outline = if disabled { dim(0.12) } else { c.get_str("border_color").and_then(|s| color(s, k)).unwrap_or(gpui::rgb(k.outline)) };
        let hover_outline = if disabled || c.get_str("border_color").is_some() { outline } else { gpui::rgb(k.on_surface) };
        let mut frame = div().absolute().top_0().left_0().size_full().rounded(px(radius)).border(px(border_w)).border_color(outline);
        if !disabled {
            frame = frame.group_hover(group.clone(), move |s| s.border_color(hover_outline));
        }
        if c.get_bool("filled") == Some(true) {
            let fill = c.get_str("fill_color").and_then(|s| color(s, k)).unwrap_or(gpui::rgb(k.surface_container_highest));
            frame = frame.bg(fill);
        }
        d = d.child(frame);
        let floating = !shown.is_empty();
        if floating && !label.is_empty() {
            d = d.child(
                div()
                    .absolute()
                    .top(px(border_w / 2.0 - 7.0))
                    .left(px(12.0))
                    .px(px(4.0))
                    .h(px(16.0))
                    .flex()
                    .items_center()
                    .bg(self.page_bg())
                    .text_size(px(12.0))
                    .text_color(soft)
                    .whitespace_nowrap()
                    .child(SharedString::from(label.clone())),
            );
        }
        if let Some(code) = leading {
            d = d.child(glyph(code, 24.0, soft));
        }
        let line = if !shown.is_empty() {
            Some((shown, ink))
        } else if !label.is_empty() {
            Some((label, soft))
        } else if !hint.is_empty() {
            Some((hint, soft))
        } else {
            None
        };
        if let Some((t, col)) = line {
            d = d.child(div().flex().items_center().h(px(size * 1.5)).whitespace_nowrap().overflow_hidden().text_color(col).child(SharedString::from(t)));
        }
        // The arrow button: a 40 circle, a 24 arrow. Hovering it lays on-surface-variant
        // at 8% on it, and so does the keyboard (10%)
        let arrow = if open.is_some() { ARROW_UP } else { ARROW_DOWN };
        let mut button = div()
            .id(name("ddb", id))
            .absolute()
            .top(px((height - 40.0) / 2.0))
            .right(px(4.0))
            .size(px(40.0))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center();
        let tint = gpui::rgb(k.on_surface_variant);
        if focused && self.focus_visible && !self.drop_text_focus && open.is_none() {
            button = button.bg(alpha(tint, 0.10));
        }
        if !disabled {
            button = button.hover(move |s| s.bg(alpha(tint, 0.08)));
        }
        d = d.child(button.child(glyph(arrow, 24.0, soft)));
        if !disabled {
            d = d
                .cursor_pointer()
                // The press must not reach the window's own handler, which would take
                // the keyboard away (and close the menu)
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _ev, window, cx| {
                        cx.stop_propagation();
                        this.focus_visible = false;
                        this.set_focus(Some(id), window, cx);
                    }),
                )
                .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _window, cx| {
                    cx.stop_propagation();
                    // Enter that chose an option is followed by a keyboard click
                    if ev.is_keyboard() && std::mem::take(&mut this.drop_skip_click) {
                        return;
                    }
                    this.dropdown_toggle(id, cx);
                }))
                .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| this.dropdown_key(id, ev, window, cx)));
        }
        if open.is_some() && !disabled {
            // A zero-size anchor at the field's lower left corner, where the menu goes
            let menu = self.dropdown_menu(c, &opts, width, open.and_then(|o| o.highlight), cx);
            d = d.child(div().absolute().top(px(height)).left_0().w_0().h_0().child(gpui::deferred(gpui::anchored().snap_to_window().child(menu))));
        }
        d.into_any_element()
    }

    /// The menu of a Dropdown (`MenuAnchor` with `_MenuDefaultsM3`): surface-container
    /// with 4px corners and the shadow of elevation 3, 8 of padding above and
    /// below, as wide as the field (or `menu_width`), and as high as its items
    /// (48 each) unless `menu_height` or the window says less. It scrolls when the
    /// items do not fit. An item has its label in 14 (medium, on-surface) 16 from the
    /// left; the highlighted one is on-surface at 12%, and the one under the
    /// pointer gets 10% more.
    fn dropdown_menu(&self, c: &Control, opts: &[Opt], field_w: f32, highlight: Option<usize>, cx: &mut Context<Self>) -> AnyElement {
        let k = self.scheme();
        let id = c.id;
        let width = c.get_f64("menu_width").map_or(field_w, |w| w as f32);
        let window_h = self.reported.map_or(600.0, |r| r.1);
        let max_h = c.get_f64("menu_height").map_or(window_h, |h| (h as f32).min(window_h));
        let handle = self.drop_scroll.borrow_mut().entry(id).or_insert_with(gpui::ScrollHandle::new).clone();
        let bg = c.get_str("bgcolor").and_then(|s| color(s, k)).unwrap_or(gpui::rgb(k.surface_container));
        let on = gpui::rgb(k.on_surface);
        let mut m = div()
            .id(name("ddm", id))
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w_full()
            .max_h(px(max_h))
            .py(px(8.0))
            .overflow_y_scroll()
            .track_scroll(&handle)
            .text_size(px(14.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(on);
        for (i, o) in opts.iter().enumerate() {
            let group = name("ddig", o.id);
            let item = self.tree.get(o.id);
            let mut row = div()
                .id(name("ddi", o.id))
                .group(group.clone())
                .relative()
                .flex()
                .flex_row()
                .flex_shrink_0()
                .items_center()
                .h(px(48.0))
                .w_full()
                .pl(px(16.0))
                .pr(px(12.0))
                .gap(px(8.0))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.dropdown_choose(id, i, cx);
                }));
            if highlight == Some(i) {
                row = row.bg(alpha(on, 0.12));
            }
            row = row.child(div().absolute().top_0().left_0().size_full().group_hover(group, move |s| s.bg(alpha(on, 0.10))));
            let icon = |prop: &str| item.and_then(|it| it.get_value(prop)).and_then(Value::as_i64).map(|n| glyph(n, 24.0, gpui::rgb(k.on_surface_variant)));
            if let Some(g) = icon("leading_icon") {
                row = row.child(g);
            }
            match item.and_then(|it| it.get("content")) {
                Some(Prop::Control(cid)) => row = row.child(self.element(*cid, Parent::Bounded, cx)),
                _ => row = row.child(div().whitespace_nowrap().child(SharedString::from(o.label.clone()))),
            }
            if let Some(g) = icon("trailing_icon") {
                row = row.child(g);
            }
            m = m.child(row);
        }
        // The scroll bar's thumb: 8 wide, 2 from the right edge, at least 48 high, in
        // the track between the paddings
        let content = opts.len() as f32 * 48.0 + 16.0;
        let view = content.min(max_h);
        let mut outer = div()
            .id(name("ddo", id))
            .relative()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(px(width))
            .max_h(px(max_h))
            .bg(bg)
            .rounded(px(4.0))
            .shadow(boxes::elevation_shadows(3.0, gpui::rgb(0x000000)))
            .occlude()
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()))
            .child(m);
        if content > view {
            let track = view - 16.0;
            let len = (track * view / content).max(48.0).min(track);
            let scrolled = -f32::from(handle.offset().y);
            let frac = (scrolled / (content - view)).clamp(0.0, 1.0);
            outer = outer.child(div().absolute().right(px(2.0)).top(px(8.0 + frac * (track - len))).w(px(8.0)).h(px(len)).rounded(px(4.0)).bg(alpha(on, 0.10)));
        }
        outer.into_any_element()
    }

    /// Opens the menu of a Dropdown, with the chosen option highlighted and in
    /// view, or closes it
    pub(super) fn dropdown_toggle(&mut self, id: ControlId, cx: &mut Context<Self>) {
        if self.drop_open.is_some_and(|o| o.id == id) {
            self.close_dropdown();
            self.drop_text_focus = true;
        } else {
            let Some(c) = self.tree.get(id) else { return };
            self.drop_kept = None;
            self.drop_text_focus = true;
            let opts = self.dropdown_options(c);
            let at = c.get_str("value").and_then(|v| opts.iter().position(|o| o.key == v));
            self.drop_open = Some(DropOpen { id, highlight: at, by_key: false });
            if let Some(i) = at {
                self.drop_scroll.borrow_mut().entry(id).or_insert_with(gpui::ScrollHandle::new).scroll_to_item(i);
            }
        }
        cx.notify();
    }

    /// A choice from the menu: `value` and `text` go to Python's control, and `select`
    /// gets the key
    pub(super) fn dropdown_choose(&mut self, id: ControlId, i: usize, cx: &mut Context<Self>) {
        self.drop_open = None;
        self.drop_kept = None;
        self.drop_text_focus = true;
        let Some(c) = self.tree.get(id) else { return };
        let opts = self.dropdown_options(c);
        let Some(o) = opts.get(i) else { return };
        let props = Value::map(vec![("value", Value::str(&o.key)), ("text", Value::str(&o.label))]);
        let _ = self.tree.update(id, &props);
        if let Some(s) = &self.sender {
            let _ = s.update_props(id, props);
        }
        self.event(id, "select", Value::str(&o.key));
        cx.notify();
    }

    /// The keys a Dropdown with an open menu answers: Down and Up move the
    /// highlight (the field shows that option), Enter chooses it, Escape closes
    fn dropdown_key(&mut self, id: ControlId, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.drop_open.filter(|o| o.id == id) else {
            // Closed, with the keyboard in the text after an Escape: Enter chooses the
            // option the highlight stopped on
            if ev.keystroke.key == "enter" && self.drop_text_focus {
                if let Some((_, i)) = self.drop_kept.filter(|k| k.0 == id) {
                    self.drop_skip_click = true;
                    self.dropdown_choose(id, i, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                }
            }
            return;
        };
        let Some(c) = self.tree.get(id) else { return };
        let n = self.dropdown_options(c).len();
        match ev.keystroke.key.as_str() {
            "down" | "up" if n > 0 => {
                let next = match (open.highlight, ev.keystroke.key.as_str()) {
                    (None, "down") => 0,
                    (None, _) => n - 1,
                    (Some(i), "down") => (i + 1) % n,
                    (Some(i), _) => (i + n - 1) % n,
                };
                self.drop_open = Some(DropOpen { id, highlight: Some(next), by_key: true });
                self.drop_scroll.borrow_mut().entry(id).or_insert_with(gpui::ScrollHandle::new).scroll_to_item(next);
            }
            "enter" => {
                self.drop_skip_click = true;
                match open.highlight {
                    Some(i) => self.dropdown_choose(id, i, cx),
                    None => self.close_dropdown(),
                }
            }
            "escape" => self.close_dropdown(),
            _ => return,
        }
        // No click for Enter (gpui would send one on the key's release)
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }
}
