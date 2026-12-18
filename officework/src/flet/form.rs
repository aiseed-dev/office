//! **Checkbox, Switch, Radio and RadioGroup** (docs/design/flet-client.ja.adoc,
//! "Checkbox・Switch・Radio"; step 5 of the Flet client).
//!
//! Flutter's Material 3 controls at the desktop's sizes (the theme there
//! shrinks the tap target and uses the compact density): a Checkbox is 40 x 40
//! with an 18 x 18 box, a Switch 60 x 40 with a 52 x 32 track, a Radio 32 x 32
//! with a 16 diameter ring. The label follows the control with no gap
//! (before it for `label_position="left"`); a press on the label toggles the
//! control too.
//!
//! A change goes to Python as UPDATE_CONTROL_PROPS (`value`) and as the
//! `change` event: the new value (true, false or null) for a Checkbox and a
//! Switch, the Radio's `value` for the RadioGroup that holds it. A press does
//! not give the keyboard to the control (as in Flutter); Tab does, and Space
//! then toggles it.

use super::*;
use fletview::Prop;


pub(super) fn rgb_a(rgb: u32, a: f32) -> gpui::Rgba {
    alpha(gpui::rgb(rgb), a)
}

/// A colour property that may depend on the control's states: a plain colour,
/// or a map from state name (`selected`, `disabled`, …, `default`) to colour
/// (`ControlStateValue`). The first entry whose state is in `states` wins,
/// then `default`.
pub(super) fn state_color(c: &Control, prop: &str, states: &[&str], k: &Scheme) -> Option<gpui::Rgba> {
    match c.get(prop)? {
        Prop::Value(v) => v.as_str().and_then(|s| color(s, k)),
        Prop::Map(m) => {
            let hit = m.iter().find(|(key, _)| states.contains(&key.as_str())).or_else(|| m.iter().find(|(key, _)| key == "default" || key == "*"));
            hit.and_then(|(_, p)| p.as_value()).and_then(Value::as_str).and_then(|s| color(s, k))
        }
        _ => None,
    }
}

/// A plain colour property
fn plain_color(c: &Control, prop: &str, k: &Scheme) -> Option<gpui::Rgba> {
    c.get_str(prop).and_then(|s| color(s, k))
}

/// The tick of a checked Checkbox, or the dash of an indeterminate one, in an
/// 18 x 18 box (`_CheckboxPainter._drawCheck`, `_drawDash`): a 2px stroke
pub(super) fn mark(dash: bool, ink: gpui::Rgba) -> gpui::Canvas<()> {
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let o = bounds.origin;
            let at = |x: f32, y: f32| gpui::point(o.x + px(x), o.y + px(y));
            let mut p = gpui::PathBuilder::stroke(px(2.0));
            if dash {
                p.move_to(at(18.0 * 0.2, 9.0));
                p.line_to(at(18.0 * 0.8, 9.0));
            } else {
                p.move_to(at(18.0 * 0.15, 18.0 * 0.45));
                p.line_to(at(18.0 * 0.4, 18.0 * 0.7));
                p.line_to(at(18.0 * 0.85, 18.0 * 0.25));
            }
            if let Ok(path) = p.build() {
                window.paint_path(path, ink);
            }
        },
    )
}

impl FletView {
    /// Whether a control is disabled: it or any control above it says so
    pub(super) fn is_disabled(&self, c: &Control) -> bool {
        let mut at = Some(c);
        while let Some(x) = at {
            if x.get_bool("disabled") == Some(true) {
                return true;
            }
            at = x.parent.and_then(|p| self.tree.get(p));
        }
        false
    }

    /// The label of a Checkbox, Switch or Radio: a string drawn as Text is
    /// (14, on-surface unless `style` or `ink` say otherwise), or a control
    fn toggle_label(&self, c: &Control, style: &str, ink: Option<gpui::Rgba>, cx: &mut Context<Self>) -> Option<AnyElement> {
        let k = self.scheme();
        match c.get("label")? {
            Prop::Control(cid) => Some(self.element(*cid, Parent::Bounded, cx)),
            Prop::Value(v) => {
                let text = v.as_str().filter(|t| !t.is_empty())?;
                let g = |n: &str| c.get(style).and_then(|s| s.get(n)).and_then(Prop::as_value);
                let mut d = div().flex().flex_row().items_center().whitespace_nowrap();
                if let Some(s) = g("size").and_then(Value::as_f64) {
                    d = d.text_size(px(s as f32));
                }
                if let Some(w) = g("weight").and_then(Value::as_str) {
                    d = weighted(d, weight(w));
                }
                if g("italic").and_then(Value::as_bool) == Some(true) {
                    d = d.italic();
                }
                if let Some(col) = g("color").and_then(Value::as_str).and_then(|s| color(s, k)).or(ink) {
                    d = d.text_color(col);
                }
                Some(d.child(SharedString::from(text.to_string())).into_any_element())
            }
            _ => None,
        }
    }

    /// The control laid out as `[box] label` or `label [box]`
    fn toggle_row(&self, c: &Control, id: ControlId, control: AnyElement, label: Option<AnyElement>, enabled: bool, cx: &mut Context<Self>) -> AnyElement {
        let focus = self.toggles.get(&id).cloned();
        // The control and its label are as wide as they are; the layout wrapper
        // may be wider (a labelled Checkbox or Radio takes the whole width)
        let mut d = div().id(name("toggle", id)).flex().flex_row().flex_shrink_0().items_center().self_start();
        if let Some(f) = &focus {
            d = d.track_focus(f);
        }
        if enabled {
            d = d
                .cursor_pointer()
                // A press on the label also toggles, and the Dart client lets it
                // reach a Container around the control (a press on the control
                // itself does not: it stops it, see the `on_click` of the control). gpui also sends
                // a click for Space and Enter on the element that has the keyboard.
                .on_click(cx.listener(move |this, _ev, _window, cx| this.activate(id, cx)));
        }
        if enabled && c.ctype == "Radio" {
            d = d.on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                let delta = match ev.keystroke.key.as_str() {
                    "left" | "up" => -1,
                    "right" | "down" => 1,
                    _ => return,
                };
                cx.stop_propagation();
                this.radio_step(id, delta, window, cx);
            }));
        }
        let left = c.get_str("label_position") == Some("left");
        match (label, left) {
            (Some(l), true) => d.child(l).child(control),
            (Some(l), false) => d.child(control).child(l),
            (None, _) => d.child(control),
        }
        .into_any_element()
    }

    /// Checkbox (`checkbox.dart`, `_CheckboxDefaultsM3`): an 18 x 18 box with
    /// 2px corners in a 40 x 40 area. Unchecked: a 2px on-surface-variant
    /// border. Checked: filled with primary and an on-primary tick. With
    /// `tristate` and no value: filled, with a dash. Disabled: on-surface at 38%.
    /// Hovering lays on-surface (primary when checked) at 8% in a circle of
    /// the 40 x 40 area; the focused control has it at 10%. `fill_color`,
    /// `active_color`, `check_color`, `hover_color`, `focus_color` and `error`
    /// are read; `border_side`, `overlay_color` and `shape` are not.
    pub(super) fn checkbox(&self, c: &Control, cx: &mut Context<Self>) -> AnyElement {
        let k = self.scheme();
        let id = c.id;
        let disabled = self.is_disabled(c);
        let value = self.checkbox_value(c);
        let selected = value != Some(false);
        let error = c.get_bool("error") == Some(true);
        let focused = self.focused == Some(id) && !disabled;
        let mut states: Vec<&str> = Vec::new();
        if selected {
            states.push("selected");
        }
        if disabled {
            states.push("disabled");
        }
        if error {
            states.push("error");
        }
        if focused {
            states.push("focused");
        }
        let fill_at = |states: &[&str]| -> gpui::Rgba {
            state_color(c, "fill_color", states, k)
                .or_else(|| plain_color(c, "active_color", k).filter(|_| selected && !disabled))
                .unwrap_or_else(|| match (selected, disabled, error) {
                    (true, true, _) => rgb_a(k.on_surface, 0.38),
                    (true, false, true) => gpui::rgb(k.error),
                    (true, false, false) => gpui::rgb(k.primary),
                    _ => gpui::rgba(0x00000000),
                })
        };
        let fill = fill_at(&states);
        let mut hovered_states = states.clone();
        hovered_states.push("hovered");
        let fill_hover = fill_at(&hovered_states);
        let check = plain_color(c, "check_color", k).unwrap_or_else(|| match (disabled, error) {
            (true, _) => gpui::rgb(k.surface),
            (false, true) => gpui::rgb(k.on_error),
            (false, false) => gpui::rgb(k.on_primary),
        });
        // The border: none when checked (width 0); otherwise 2px
        let border = |hover: bool| -> Option<gpui::Rgba> {
            match (selected, disabled) {
                // The border is 0 wide when checked and transparent when
                // checked and disabled: the fill shows either way
                (true, _) => None,
                (false, true) => Some(rgb_a(k.on_surface, 0.38)),
                (false, false) if error => Some(gpui::rgb(k.error)),
                (false, false) if hover => Some(gpui::rgb(k.on_surface)),
                (false, false) => Some(gpui::rgb(k.on_surface_variant)),
            }
        };
        let tint = if error {
            k.error
        } else if selected {
            k.primary
        } else {
            k.on_surface
        };
        let hover_overlay = plain_color(c, "hover_color", k).unwrap_or(rgb_a(tint, 0.08));
        let focus_overlay = plain_color(c, "focus_color", k).unwrap_or(rgb_a(if selected && !error { k.primary } else { tint }, 0.10));
        // Pressing lays primary (on-surface when checked, error for an error) at 10%
        let press_overlay = rgb_a(if error { k.error } else if selected { k.on_surface } else { k.primary }, 0.10);
        let group = name("cbg", id);
        let mut bx = div().relative().size(px(18.0)).flex_shrink_0().rounded(px(2.0)).bg(fill);
        if let Some(b) = border(focused) {
            bx = bx.border(px(2.0)).border_color(b);
        }
        if !disabled {
            let (fh, bh) = (fill_hover, border(true));
            bx = bx.group_hover(group.clone(), move |s| {
                let s = s.bg(fh);
                match bh {
                    Some(b) => s.border_color(b),
                    None => s,
                }
            });
        }
        if selected {
            bx = bx.child(mark(value.is_none(), check).absolute().top_0().left_0().size(px(18.0)));
        }
        let mut area = div().id(name("cba", id)).group(group).relative().flex().items_center().justify_center().flex_shrink_0().size(px(40.0)).rounded_full();
        if focused {
            area = area.bg(focus_overlay);
        }
        if !disabled {
            area = area.hover(move |s| s.bg(hover_overlay)).active(move |s| s.bg(press_overlay)).on_click(cx.listener(move |this, _ev, _window, cx| {
                cx.stop_propagation();
                this.activate(id, cx);
            }));
        }
        let label = self.toggle_label(c, "label_style", None, cx);
        self.toggle_row(c, id, area.child(bx).into_any_element(), label, !disabled, cx)
    }

    /// A Checkbox's value: with `tristate` the value as sent (a missing or null
    /// value is the dash); without, null is false
    fn checkbox_value(&self, c: &Control) -> Option<bool> {
        if c.get_bool("tristate") == Some(true) {
            c.get_bool("value")
        } else {
            Some(c.get_bool("value").unwrap_or(false))
        }
    }

    /// Switch (`switch.dart`, `_SwitchDefaultsM3`, `_SwitchConfigM3`): a 52 x 32
    /// track with 4 empty on either side (60 x 40). Off: a thumb of 16 in
    /// outline on a surface-container-highest track with a 2px outline border.
    /// On: a thumb of 24 in on-primary on a primary track. Hovering changes the
    /// thumb (on-surface-variant off, primary-container on) and lays a circle of
    /// 40 at 8% over the thumb; pressing makes the thumb 28. The thumb moves at
    /// once (Flutter's 300 ms slide is not drawn). `active_color` (the thumb when
    /// on), `active_track_color`, `inactive_thumb_color`, `inactive_track_color`,
    /// `thumb_color`, `track_color`, `track_outline_color`, `track_outline_width`,
    /// `hover_color` and `focus_color` are read; `thumb_icon` and `overlay_color`
    /// are not.
    pub(super) fn switch(&self, c: &Control, cx: &mut Context<Self>) -> AnyElement {
        let k = self.scheme();
        let id = c.id;
        let disabled = self.is_disabled(c);
        let on = c.get_bool("value") == Some(true);
        let focused = self.focused == Some(id) && !disabled;
        let mut states: Vec<&str> = Vec::new();
        if on {
            states.push("selected");
        }
        if disabled {
            states.push("disabled");
        }
        if focused {
            states.push("focused");
        }
        let thumb_at = |hovered: bool| -> gpui::Rgba {
            let mut st = states.clone();
            if hovered {
                st.push("hovered");
            }
            state_color(c, "thumb_color", &st, k)
                .or_else(|| plain_color(c, if on { "active_color" } else { "inactive_thumb_color" }, k).filter(|_| !disabled))
                .unwrap_or_else(|| match (on, disabled, hovered) {
                    (true, true, _) => gpui::rgb(k.surface),
                    (false, true, _) => rgb_a(k.on_surface, 0.38),
                    (true, false, true) => gpui::rgb(k.primary_container),
                    (true, false, false) => gpui::rgb(k.on_primary),
                    (false, false, true) => gpui::rgb(k.on_surface_variant),
                    (false, false, false) => gpui::rgb(k.outline),
                })
        };
        let track = state_color(c, "track_color", &states, k)
            .or_else(|| plain_color(c, if on { "active_track_color" } else { "inactive_track_color" }, k).filter(|_| !disabled))
            .unwrap_or_else(|| match (on, disabled) {
                (true, true) => rgb_a(k.on_surface, 0.12),
                (false, true) => rgb_a(k.surface_container_highest, 0.12),
                (true, false) => gpui::rgb(k.primary),
                (false, false) => gpui::rgb(k.surface_container_highest),
            });
        let outline = state_color(c, "track_outline_color", &states, k).unwrap_or(match (on, disabled) {
            (true, _) => gpui::rgba(0x00000000),
            (false, true) => rgb_a(k.on_surface, 0.12),
            (false, false) => gpui::rgb(k.outline),
        });
        let outline_width = match c.get("track_outline_width") {
            Some(Prop::Value(v)) => v.as_f64().map(|w| w as f32),
            Some(Prop::Map(m)) => m.iter().find(|(key, _)| states.contains(&key.as_str())).or_else(|| m.iter().find(|(key, _)| key == "default")).and_then(|(_, p)| p.as_value()).and_then(Value::as_f64).map(|w| w as f32),
            _ => None,
        }
        .unwrap_or(2.0);
        // Thumb and its overlay circle, for the thumb diameter and the
        // centre: the thumb is 16 (off) or 24 (on) and 28 while pressed
        let centre_x = if on { 40.0 } else { 20.0 };
        let dia = if on { 24.0 } else { 16.0 };
        let group = name("swg", id);
        let thumb_pos = |d: f32| (centre_x - d / 2.0, 20.0 - d / 2.0);
        let (tx, ty) = thumb_pos(dia);
        let (press_x, press_y) = thumb_pos(28.0);
        let mut thumb = div().id(name("swt", id)).absolute().left(px(tx)).top(px(ty)).size(px(dia)).rounded_full().bg(thumb_at(focused));
        if !disabled {
            let hover = thumb_at(true);
            thumb = thumb.group_hover(group.clone(), move |s| s.bg(hover));
        }
        let mut sw = div().id(name("sws", id)).group(group.clone()).relative().flex_shrink_0().w(px(60.0)).h(px(40.0));
        if !disabled {
            sw = sw.on_click(cx.listener(move |this, _ev, _window, cx| {
                cx.stop_propagation();
                this.activate(id, cx);
            }));
        }
        let mut track_el = div().absolute().left(px(4.0)).top(px(4.0)).w(px(52.0)).h(px(32.0)).rounded_full().bg(track);
        if outline_width > 0.0 {
            track_el = track_el.border(px(outline_width)).border_color(outline);
        }
        sw = sw.child(track_el);
        if !disabled {
            let tint = if on { k.primary } else { k.on_surface };
            let hover_overlay = plain_color(c, "hover_color", k).unwrap_or(rgb_a(tint, 0.08));
            let focus_overlay = plain_color(c, "focus_color", k).unwrap_or(rgb_a(tint, 0.10));
            let press_overlay = rgb_a(tint, 0.10);
            let mut circle = div()
                .id(name("swc", id))
                .absolute()
                .left(px(centre_x - 20.0))
                .top_0()
                .size(px(40.0))
                .rounded_full()
                .group_hover(group.clone(), move |s| s.bg(hover_overlay))
                .group_active(group.clone(), move |s| s.bg(press_overlay));
            if focused {
                circle = circle.bg(focus_overlay);
            }
            sw = sw.child(circle);
            thumb = thumb.group_active(group, move |s| s.left(px(press_x)).top(px(press_y)).size(px(28.0)));
        }
        let label = self.toggle_label(c, "label_text_style", None, cx);
        self.toggle_row(c, id, sw.child(thumb).into_any_element(), label, !disabled, cx)
    }

    /// Whether a Checkbox or a Radio has a label, which makes it as wide as the
    /// room it is given (the Dart client puts them in a Row of maximum width);
    /// without one, and for a Switch, it is as wide as it is
    pub(super) fn toggle_fills_width(&self, c: &Control) -> bool {
        matches!(c.ctype.as_str(), "Checkbox" | "Radio") && match c.get("label") {
            Some(Prop::Control(_)) => true,
            Some(Prop::Value(v)) => v.as_str().is_some_and(|t| !t.is_empty()),
            _ => false,
        }
    }

    /// The RadioGroup above a control, if any
    fn radio_group_of(&self, c: &Control) -> Option<&Control> {
        let mut at = c.parent.and_then(|p| self.tree.get(p));
        while let Some(x) = at {
            if x.ctype == "RadioGroup" {
                return Some(x);
            }
            at = x.parent.and_then(|p| self.tree.get(p));
        }
        None
    }

    /// Radio (`radio.dart`, `_RadioDefaultsM3`) in its RadioGroup: a ring of 16
    /// (2px stroke on its edge, 18 across) in a 32 x 32 area. Not selected:
    /// the ring in on-surface-variant; selected: primary with a dot of radius
    /// 4.5. Disabled: on-surface at 38%, and the label in the theme's disabled
    /// colour. The `value` is compared with the group's `value`. `fill_color`,
    /// `active_color`, `hover_color` and `focus_color` are read; `toggleable`
    /// and the arrow keys are not.
    pub(super) fn radio(&self, c: &Control, cx: &mut Context<Self>) -> AnyElement {
        let k = self.scheme();
        let id = c.id;
        let group = self.radio_group_of(c);
        // Without a group the Dart client draws an error in its place
        if group.is_none() {
            return div()
                .flex()
                .items_center()
                .h(px(27.0))
                .px(px(6.0))
                .rounded(px(4.0))
                .bg(gpui::rgb(0xF44336))
                .text_color(gpui::rgb(0xFFFFFF))
                .text_size(px(12.0))
                .whitespace_nowrap()
                .child("Radio must be enclosed within RadioGroup")
                .into_any_element();
        }
        let disabled = self.is_disabled(c);
        let selected = match (c.get_str("value"), group.and_then(|g| g.get_str("value"))) {
            (Some(v), Some(g)) => v == g,
            _ => false,
        };
        let focused = self.focused == Some(id) && !disabled;
        let mut states: Vec<&str> = Vec::new();
        if selected {
            states.push("selected");
        }
        if disabled {
            states.push("disabled");
        }
        if focused {
            states.push("focused");
        }
        let ink_at = |hovered: bool| -> gpui::Rgba {
            let mut st = states.clone();
            if hovered {
                st.push("hovered");
            }
            state_color(c, "fill_color", &st, k)
                .or_else(|| plain_color(c, "active_color", k).filter(|_| selected && !disabled))
                .unwrap_or_else(|| match (selected, disabled, hovered) {
                    (_, true, _) => rgb_a(k.on_surface, 0.38),
                    (true, false, _) => gpui::rgb(k.primary),
                    (false, false, true) => gpui::rgb(k.on_surface),
                    (false, false, false) => gpui::rgb(k.on_surface_variant),
                })
        };
        let tint = if selected { k.primary } else { k.on_surface };
        let hover_overlay = plain_color(c, "hover_color", k).unwrap_or(rgb_a(tint, 0.08));
        let focus_overlay = plain_color(c, "focus_color", k).unwrap_or(rgb_a(tint, 0.10));
        let press_overlay = rgb_a(if selected { k.on_surface } else { k.primary }, 0.10);
        let g = name("rbg", id);
        let mut ring = div().relative().flex().items_center().justify_center().flex_shrink_0().size(px(18.0)).rounded_full().border(px(2.0)).border_color(ink_at(focused));
        let mut dot = div().size(px(9.0)).rounded_full().bg(ink_at(focused));
        if !disabled {
            let hot = ink_at(true);
            ring = ring.group_hover(g.clone(), move |s| s.border_color(hot));
            dot = dot.group_hover(g.clone(), move |s| s.bg(hot));
        }
        if selected {
            ring = ring.child(dot);
        }
        let mut area = div().id(name("rba", id)).group(g.clone()).relative().flex().items_center().justify_center().flex_shrink_0().size(px(32.0));
        if !disabled {
            area = area.on_click(cx.listener(move |this, _ev, _window, cx| {
                cx.stop_propagation();
                this.activate(id, cx);
            }));
        }
        // The splash is a circle of radius 20, wider than the 32 x 32 area
        let mut splash = div().id(name("rbs", id)).absolute().left(px(-4.0)).top(px(-4.0)).size(px(40.0)).rounded_full();
        if focused {
            splash = splash.bg(focus_overlay);
        }
        if !disabled {
            splash = splash.group_hover(g.clone(), move |s| s.bg(hover_overlay)).group_active(g, move |s| s.bg(press_overlay));
        }
        let area = area.child(splash);
        // The label is dimmed with the theme's disabled colour (black or
        // white at 38%), not with on-surface
        let dim = disabled.then(|| if k.surface == DARK.surface { gpui::rgba(0xFFFFFF62) } else { gpui::rgba(0x00000061) });
        let label = self.toggle_label(c, "label_style", dim, cx);
        self.toggle_row(c, id, area.child(ring).into_any_element(), label, !disabled, cx)
    }

    /// RadioGroup (`radio_group.dart`): no layout of its own; it draws its
    /// `content` as it is, and holds the `value` of the chosen Radio
    pub(super) fn radio_group(&self, c: &Control, parent: Parent, cx: &mut Context<Self>) -> AnyElement {
        match self.tree.child(c.id, "content") {
            Some(content) => self.element(content, parent, cx),
            None => div().into_any_element(),
        }
    }

    /// Gives a focus handle to every Checkbox, Switch and Radio that has none
    pub(super) fn sync_toggles(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<ControlId> = self.tree.controls().filter(|c| matches!(c.ctype.as_str(), "Checkbox" | "Switch" | "Radio" | "ListTile" | "Dropdown")).map(|c| c.id).collect();
        self.toggles.retain(|id, _| ids.contains(id));
        for id in ids {
            self.toggles.entry(id).or_insert_with(|| cx.focus_handle());
        }
    }

    /// Writes a new `value` to a control, here and in Python's control
    fn set_value(&mut self, id: ControlId, value: Value) {
        let props = Value::map(vec![("value", value)]);
        let _ = self.tree.update(id, &props);
        if let Some(s) = &self.sender {
            let _ = s.update_props(id, props);
        }
    }

    /// A press on a Checkbox, Switch or Radio, or Space on one that has the
    /// keyboard (`ToggleableStateMixin._handleTap`): a Checkbox goes unchecked
    /// → checked → (with `tristate`) indeterminate → unchecked, a Switch flips,
    /// a Radio chooses its `value` in its RadioGroup
    pub(super) fn activate(&mut self, id: ControlId, cx: &mut Context<Self>) {
        let Some(c) = self.tree.get(id) else { return };
        if self.is_disabled(c) {
            return;
        }
        match c.ctype.as_str() {
            "Checkbox" => {
                let tristate = c.get_bool("tristate") == Some(true);
                let next = match self.checkbox_value(c) {
                    Some(false) => Some(true),
                    Some(true) if tristate => None,
                    Some(true) => Some(false),
                    None => Some(false),
                };
                let v = next.map_or(Value::Nil, Value::Bool);
                self.set_value(id, v.clone());
                self.event(id, "change", v);
            }
            "Switch" => {
                let v = Value::Bool(c.get_bool("value") != Some(true));
                self.set_value(id, v.clone());
                self.event(id, "change", v);
            }
            "Radio" => {
                let Some(value) = c.get_str("value").map(str::to_string) else { return };
                let Some(group) = self.radio_group_of(c).map(|g| g.id) else { return };
                // Choosing the chosen one again changes nothing
                if self.tree.get(group).and_then(|g| g.get_str("value")) == Some(value.as_str()) {
                    return;
                }
                self.set_value(group, Value::str(&value));
                self.event(group, "change", Value::str(&value));
            }
            "ListTile" => self.event(id, "click", Value::Nil),
            _ => return,
        }
        cx.notify();
    }

    /// The controls Tab visits, in the order they are drawn: TextFields,
    /// Checkboxes, Switches and Radios that are not disabled. The Radios of a
    /// RadioGroup are one stop: the chosen one, or the first if none is chosen.
    fn focus_order(&self) -> Vec<ControlId> {
        fn walk(this: &FletView, id: ControlId, out: &mut Vec<ControlId>) {
            for prop in ["controls", "content"] {
                for child in this.tree.children(id, prop) {
                    let Some(c) = this.tree.get(child) else { continue };
                    let takes = (matches!(c.ctype.as_str(), "TextField" | "Checkbox" | "Switch" | "Radio" | "Dropdown") || (c.ctype == "ListTile" && c.has_event("click"))) && c.get_bool("can_request_focus") != Some(false);
                    if takes && !this.is_disabled(c) {
                        out.push(child);
                    }
                    walk(this, child, out);
                }
            }
        }
        let mut all = Vec::new();
        if let Some(v) = self.tree.root.and_then(|r| self.tree.children(r, "views").into_iter().next()) {
            walk(self, v, &mut all);
        }
        let group_of = |id: ControlId| self.tree.get(id).filter(|c| c.ctype == "Radio").and_then(|c| self.radio_group_of(c)).map(|g| g.id);
        let chosen = |id: ControlId| {
            let c = self.tree.get(id);
            let (v, g) = (c.and_then(|c| c.get_str("value")), group_of(id).and_then(|g| self.tree.get(g)).and_then(|g| g.get_str("value")));
            v.is_some() && v == g
        };
        all.iter()
            .copied()
            .filter(|&id| match group_of(id) {
                None => true,
                Some(g) => {
                    let members: Vec<ControlId> = all.iter().copied().filter(|&m| group_of(m) == Some(g)).collect();
                    let stop = members.iter().copied().find(|&m| chosen(m)).or_else(|| members.first().copied());
                    stop == Some(id)
                }
            })
            .collect()
    }

    /// An arrow key on a Radio chooses the next or the previous Radio of its
    /// group (`delta` 1 or -1) and moves the keyboard to it
    pub(super) fn radio_step(&mut self, id: ControlId, delta: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.tree.get(id).and_then(|c| self.radio_group_of(c)).map(|g| g.id) else { return };
        let mut members = Vec::new();
        fn collect(this: &FletView, at: ControlId, out: &mut Vec<ControlId>) {
            for prop in ["controls", "content"] {
                for child in this.tree.children(at, prop) {
                    if this.tree.get(child).is_some_and(|c| c.ctype == "Radio" && !this.is_disabled(c)) {
                        out.push(child);
                    }
                    collect(this, child, out);
                }
            }
        }
        collect(self, group, &mut members);
        let Some(at) = members.iter().position(|m| *m == id) else { return };
        let to = members[(at as i64 + delta).rem_euclid(members.len() as i64) as usize];
        self.activate(to, cx);
        self.set_focus(Some(to), window, cx);
    }

    /// Tab (`back`: Shift+Tab) moves the keyboard to the next control that takes
    /// it, wrapping round. False when the keyboard is in a Sheet or a Doc,
    /// which use Tab themselves.
    pub(super) fn focus_step(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.focused.is_some_and(|id| self.parts.contains_key(&id)) {
            return false;
        }
        // In a Dropdown's text the first Tab goes to its arrow button
        if self.drop_text_focus && !back && self.focused.is_some_and(|id| self.tree.get(id).is_some_and(|c| c.ctype == "Dropdown")) {
            self.drop_text_focus = false;
            self.focus_visible = true;
            self.drop_open = None;
            cx.notify();
            return true;
        }
        let order = self.focus_order();
        if order.is_empty() {
            return false;
        }
        let at = self.focused.and_then(|f| order.iter().position(|i| *i == f));
        let to = match (at, back) {
            (Some(i), false) => order[(i + 1) % order.len()],
            (Some(i), true) => order[(i + order.len() - 1) % order.len()],
            (None, false) => order[0],
            (None, true) => order[order.len() - 1],
        };
        self.focus_visible = true;
        self.set_focus(Some(to), window, cx);
        // A TextField reached with the keyboard has all its text selected
        if let Some(f) = self.fields.get_mut(&to) {
            f.ed.select_all();
            f.anchor = 0;
            f.visible.set(true);
            self.report_selection(to);
        }
        true
    }
}
