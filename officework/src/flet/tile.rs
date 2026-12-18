//! **VerticalDivider and ListTile** (docs/design/flet-client.ja.adoc, "段 5 の状態
//! (その 2)"; step 5 of the Flet client).
//!
//! VerticalDivider: Flutter's `VerticalDivider` (M3: 16 wide, a 1px line in
//! outline-variant, centred). ListTile: Flutter's Material 3 `ListTile` at the
//! desktop's compact density. The layout follows `_RenderListTile` in
//! `list_tile.dart`: the tile is 48, 64 or 80 high (one, two or three lines;
//! 40, 56 and 68 when dense), the title and the subtitle sit at the places the
//! baselines give, `leading` has at least 24 and the gap to the title is 12,
//! and `trailing` has at least 32 with the same gap.

use super::boxes::{num, text};
use super::*;
use fletview::Prop;

/// The distance from the top of a line box of `line` high to the alphabetic
/// baseline of text of `size` (Flutter centres the font's ascent and descent in
/// the line: (H + A - D) / 2)
fn baseline(size: f32, line: f32) -> f32 {
    #[cfg(target_os = "linux")]
    let (asc, desc) = line_fonts().chain.first().map_or((0.928, 0.236), |(_, m)| (m.ascent_em, m.descent_em));
    #[cfg(not(target_os = "linux"))]
    let (asc, desc) = (0.928, 0.236);
    (line + size * (asc - desc)) / 2.0
}

/// The parts of a line `thickness` wide that starts at `at`, as (offset, size,
/// coverage): Flutter draws the line at the exact offset with anti-aliasing, so
/// a 1px line at 7.5 covers two pixels at half strength; gpui puts a rectangle
/// on whole pixels, so the partly covered pixels are separate parts that carry
/// their coverage
fn line_parts(at: f32, thickness: f32) -> Vec<(f32, f32, f32)> {
    let (first, last) = (at.floor(), (at + thickness).ceil());
    if (at - first).abs() < 1e-3 && (last - at - thickness).abs() < 1e-3 {
        return vec![(at, thickness, 1.0)];
    }
    if last - first <= 1.0 {
        return vec![(first, 1.0, thickness)];
    }
    let mut parts = vec![(first, 1.0, (first + 1.0 - at).min(1.0))];
    if last - first > 2.0 {
        parts.push((first + 1.0, last - first - 2.0, 1.0));
    }
    parts.push((last - 1.0, 1.0, (at + thickness - (last - 1.0)).min(1.0)));
    parts
}

/// How many lines `text` takes in `width` at `size` (the lines a Flutter Text
/// would wrap to; gpui's wrapping is close to it)
fn wrapped_lines(cx: &App, text: &str, size: f32, width: f32) -> usize {
    let font = page_font_cached().unwrap_or_else(|| gpui::font(".SystemUIFont"));
    let mut wrapper = cx.text_system().line_wrapper(font, px(size));
    text.split('\n').map(|line| wrapper.wrap_line(&[gpui::LineFragment::text(line)], px(width.max(1.0))).count() + 1).sum()
}

impl FletView {
    /// The text of a ListTile `title` or `subtitle`: a string, or the `value` of
    /// a Text control, with its `size` and `max_lines`
    fn tile_text(&self, c: &Control, prop: &str) -> Option<(String, Option<f32>, Option<usize>)> {
        match c.get(prop)? {
            Prop::Value(v) => v.as_str().map(|t| (t.to_string(), None, None)),
            Prop::Control(cid) => {
                let t = self.tree.get(*cid).filter(|t| t.ctype == "Text")?;
                Some((t.get_str("value")?.to_string(), t.get_f64("size").map(|v| v as f32), t.get_f64("max_lines").map(|v| v as usize)))
            }
            _ => None,
        }
    }

    /// Whether the Row a control is in has a height of its own (a `height`, or
    /// `expand`), so that its children have a bounded height; a VerticalDivider
    /// in a Row without one has no height and shows nothing
    pub(super) fn row_height_bounded(&self, c: &Control) -> bool {
        match c.parent.and_then(|p| self.tree.get(p)) {
            Some(p) if p.ctype == "Row" => p.get_f64("height").is_some() || expand_of(p).is_some(),
            _ => true,
        }
    }

    /// VerticalDivider (`VerticalDivider`): `width` (16) is the room it takes,
    /// `thickness` (1) the line in the middle of it, in `color`
    /// (outline-variant); `leading_indent` is empty space above the line and
    /// `trailing_indent` below it. It takes the height its parent bounds (a Row
    /// with a `height`); in a Row of no height it has none and shows nothing.
    pub(super) fn vertical_divider(&self, c: &Control) -> AnyElement {
        let k = self.scheme();
        let width = c.get_f64("width").unwrap_or(16.0) as f32;
        let thickness = c.get_f64("thickness").unwrap_or(1.0) as f32;
        let top = c.get_f64("leading_indent").unwrap_or(0.0) as f32;
        let bottom = c.get_f64("trailing_indent").unwrap_or(0.0) as f32;
        let ink = c.get_str("color").and_then(|s| color(s, k)).unwrap_or(gpui::rgb(k.outline_variant));
        let mut line = div().relative().h_full().w(px(width)).flex_shrink_0();
        if thickness > 0.0 {
            // A width of 0 puts the line across the edge, as Flutter's Center does
            for (at, size, cover) in line_parts((width - thickness) / 2.0, thickness) {
                let mut part = div().absolute().top_0().bottom_0().left(px(at)).w(px(size)).bg(alpha(ink, ink.a * cover));
                if let (Some(r), true) = (c.get("radius"), cover == 1.0) {
                    part = part.rounded(px(boxes::radius_value(r)));
                }
                line = line.child(part);
            }
        }
        div().flex().flex_col().h_full().flex_shrink_0().pt(px(top)).pb(px(bottom)).child(line).into_any_element()
    }

    /// A string or a control of a ListTile property
    fn tile_part(&self, c: &Control, prop: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        match c.get(prop)? {
            Prop::Control(cid) => Some(self.element(*cid, Parent::Bounded, cx)),
            Prop::Value(v) => v.as_str().map(|t| div().child(SharedString::from(t.to_string())).into_any_element()),
            _ => None,
        }
    }

    /// The colour a ListTile gives its text (`text_color`) or its icons
    /// (`icon_color`): the explicit colour, the selected colour when selected,
    /// the theme's disabled colour when disabled, else `None` (the role's own)
    fn tile_ink(&self, c: &Control, explicit: &str, selected: bool, disabled: bool) -> Option<gpui::Rgba> {
        let k = self.scheme();
        let own = c.get_str(explicit).and_then(|s| color(s, k));
        let sel = c.get_str("selected_color").and_then(|s| color(s, k));
        if selected {
            if let Some(s) = sel {
                return Some(s);
            }
        } else if own.is_some() {
            return own;
        }
        if disabled {
            Some(if k.surface == DARK.surface { gpui::rgba(0xFFFFFF62) } else { gpui::rgba(0x00000061) })
        } else if selected {
            Some(gpui::rgb(k.primary))
        } else {
            own
        }
    }

    /// ListTile (`list_tile.dart`, `_LisTileDefaultsM3`). One line is 48 high,
    /// two lines 64, three lines 80 (dense: 40, 56, 68); `min_height` replaces
    /// that. `content_padding` (16 before, 24 after, nothing above and below) is
    /// space around the tile's content and adds to the height. The title is
    /// bodyLarge (16, on-surface), the subtitle bodyMedium (14,
    /// on-surface-variant), `leading` and `trailing` labelSmall (11,
    /// on-surface-variant) and icons on-surface-variant; dense makes the title
    /// 13 and the subtitle 12. Selected: text and icons in primary. Disabled:
    /// the theme's disabled colour. With `on_click` the tile lays black (white when
    /// dark) at 4% when hovered (12% with the keyboard) and sends `click`; it takes the
    /// keyboard as Tab moves, and Space and Enter click it. `leading_and_trailing_text_style`,
    /// `title_text_style` and `subtitle_text_style` are read for `size`,
    /// `weight` and `color`; `splash_color`, `shape`, `visual_density`,
    /// `toggle_inputs`, `url` and `on_long_press` are not.
    pub(super) fn list_tile(&self, c: &Control, cx: &mut Context<Self>) -> AnyElement {
        let k = self.scheme();
        let id = c.id;
        let disabled = self.is_disabled(c);
        let selected = c.get_bool("selected") == Some(true) && !disabled;
        let clickable = !disabled && c.has_event("click");
        let focused = self.focused == Some(id) && clickable;
        let dense = c.get_bool("dense") == Some(true);
        let three = c.get_bool("is_three_line") == Some(true);
        let has_title = c.get("title").is_some();
        let has_sub = c.get("subtitle").is_some_and(|p| matches!(p, Prop::Control(_)) || p.as_value().is_some_and(|v| !v.is_nil()));
        let min_vp = c.get_f64("min_vertical_padding").unwrap_or(8.0) as f32;
        let min_lead = c.get_f64("min_leading_width").unwrap_or(24.0) as f32;
        // Compact density (the desktop): the gap is 12 and the heights 8 less
        let gap = c.get_f64("horizontal_spacing").unwrap_or(16.0) as f32 - 4.0;
        let target = c.get_f64("min_height").map(|h| h as f32).unwrap_or(match (three, has_sub) {
            (true, _) => (if dense { 76.0 } else { 88.0 }) - 8.0,
            (false, true) => (if dense { 64.0 } else { 72.0 }) - 8.0,
            (false, false) => (if dense { 48.0 } else { 56.0 }) - 8.0,
        });
        let pad = c.get("content_padding").map(edge_insets).unwrap_or([0.0, 24.0, 0.0, 16.0]);

        let text_ink = self.tile_ink(c, "text_color", selected, disabled);
        let icon_ink = self.tile_ink(c, "icon_color", selected, disabled).unwrap_or(gpui::rgb(k.on_surface_variant));
        let style_of = |prop: &str| -> (Option<f32>, Option<FontWeight>, Option<gpui::Rgba>) {
            let s = c.get(prop);
            (s.and_then(|s| num(s, "size")).map(|v| v as f32), s.and_then(|s| text(s, "weight")).map(weight), s.and_then(|s| text(s, "color")).and_then(|s| color(s, k)))
        };
        let (t_size, t_weight, t_color) = style_of("title_text_style");
        let (s_size, s_weight, s_color) = style_of("subtitle_text_style");
        let (l_size, l_weight, l_color) = style_of("leading_and_trailing_text_style");
        let title_size = t_size.unwrap_or(if dense { 13.0 } else { 16.0 });
        let sub_size = s_size.unwrap_or(if dense { 12.0 } else { 14.0 });
        let title_lh = title_size * 1.5;
        let sub_lh = sub_size * 20.0 / 14.0;
        // The width the text has: the tile's, less the padding, the leading
        // (24 or more and the gap) and the trailing (32 or more). Without a `width`
        // the window's, less the page's padding.
        let tile_w = c.get_f64("width").map(|w| w as f32).or(self.reported.map(|r| r.0 - 20.0)).unwrap_or(400.0);
        let lead_w = if c.get("leading").is_some() { min_lead.max(24.0) + gap } else { 0.0 };
        let trail_w = if c.get("trailing").is_some() { (24.0 + gap).max(32.0) } else { 0.0 };
        let text_w = tile_w - pad[1] - pad[3] - lead_w - trail_w;
        let lines_of = |prop: &str, size: f32| -> f32 {
            match self.tile_text(c, prop) {
                Some((t, own, max)) => {
                    let n = wrapped_lines(cx, &t, own.unwrap_or(size), text_w);
                    max.map_or(n, |m| n.min(m.max(1))) as f32
                }
                None => 1.0,
            }
        };
        let (title_h, sub_h) = (title_lh * lines_of("title", title_size), sub_lh * lines_of("subtitle", sub_size));

        // Where the title and the subtitle go (`_computeSizes`)
        let (tb, sb) = (baseline(title_size, title_lh), baseline(sub_size, sub_lh));
        let target_title = (if three { if dense { 22.0 } else { 28.0 } } else if dense { 28.0 } else { 32.0 }) - tb;
        let target_sub = (if three { if dense { 42.0 } else { 48.0 } } else if dense { 48.0 } else { 52.0 }) - 4.0 - sb;
        let half = (target_title + title_h - target_sub).max(0.0) / 2.0;
        let (ideal_title, ideal_sub) = (target_title - half, target_sub + half);
        let compact = ideal_title < min_vp || ideal_sub + sub_h + min_vp > target;

        let colored = |d: gpui::Div, size: f32, lh: f32, ink: gpui::Rgba, w: Option<FontWeight>| {
            let d = d.text_size(px(size)).line_height(px(lh)).text_color(ink);
            match w {
                Some(w) => weighted(d, w),
                None => d,
            }
        };
        let outer_theme = self.icon_theme.replace(Some((24.0, icon_ink)));
        let leading = self.tile_part_or_icon(c, "leading", cx);
        let trailing = self.tile_part_or_icon(c, "trailing", cx);
        let title = self.tile_part(c, "title", cx);
        let sub = self.tile_part(c, "subtitle", cx);
        self.icon_theme.set(outer_theme);

        let title_ink = t_color.or(text_ink).unwrap_or(gpui::rgb(k.on_surface));
        let sub_ink = s_color.or(text_ink).unwrap_or(gpui::rgb(k.on_surface_variant));
        let side_ink = l_color.or(text_ink).unwrap_or(gpui::rgb(k.on_surface_variant));

        let mut body = div().flex().flex_col().flex_grow(1.0).flex_basis(px(0.0)).min_w_0();
        if has_title || has_sub {
            if let Some(sub) = sub {
                body = body.pt(px(if compact { min_vp } else { ideal_title })).pb(px(min_vp));
                body = body.child(colored(div(), title_size, title_lh, title_ink, t_weight).children(title));
                let between = if compact { 0.0 } else { ideal_sub - ideal_title - title_h };
                body = body.child(colored(div().mt(px(between)), sub_size, sub_lh, sub_ink, s_weight).child(sub));
            } else {
                body = body.justify_center().py(px(min_vp));
                body = body.child(colored(div(), title_size, title_lh, title_ink, t_weight).children(title));
            }
        }
        // A compact tile is as high as its content (Flutter does not apply the
        // target height then)
        let mut row = div().flex().flex_row().items_stretch();
        row = row.min_h(px(if compact && has_sub { (2.0 * min_vp + title_h + sub_h).round() } else { target }));
        let side = |d: gpui::Div| if three { d.self_start().mt(px(min_vp)) } else { d.self_center() };
        if let Some(l) = leading {
            let l = colored(div().flex().flex_shrink_0().min_w(px(min_lead)).max_h(px(48.0)).mr(px(gap)), l_size.unwrap_or(11.0), l_size.unwrap_or(11.0) * 16.0 / 11.0, side_ink, l_weight).child(l);
            row = row.child(side(l));
        }
        row = row.child(body);
        if let Some(t) = trailing {
            // At least 32 wide with the gap before it, the content at the right edge
            let t = colored(div().flex().flex_row().justify_end().flex_shrink_0().min_w(px(32.0)).max_h(px(48.0)).pl(px(gap)), l_size.unwrap_or(11.0), l_size.unwrap_or(11.0) * 16.0 / 11.0, side_ink, l_weight).child(t);
            row = row.child(side(t));
        }

        let own_bg = c.get_str("bgcolor").and_then(|s| color(s, k));
        let sel_bg = c.get_str("selected_tile_color").and_then(|s| color(s, k));
        let bg = if selected { sel_bg } else { own_bg };
        let mut d = div()
            .id(name("tile", id))
            .group(name("tileg", id))
            .relative()
            .flex()
            .flex_col()
            .w_full()
            .pt(px(pad[0]))
            .pr(px(pad[1]))
            .pb(px(pad[2]))
            .pl(px(pad[3]));
        if let Some(bg) = bg {
            d = d.bg(bg);
        }
        if clickable {
            if let Some(h) = self.toggles.get(&id) {
                d = d.track_focus(h);
            }
            // The theme's hoverColor and focusColor: black (white when dark) at 4% and 12%
            let base = if k.surface == DARK.surface { gpui::rgb(0xFFFFFF) } else { gpui::rgb(0x000000) };
            let hover = c.get_str("hover_color").and_then(|s| color(s, k)).unwrap_or(alpha(base, 0.04));
            let layer = div().absolute().top_0().left_0().size_full().group_hover(name("tileg", id), move |s| s.bg(hover));
            d = d.cursor_pointer();
            if focused {
                d = d.child(div().absolute().top_0().left_0().size_full().bg(alpha(base, 0.12)));
            }
            d = d.child(layer).on_click(cx.listener(move |this, _ev, _window, cx| {
                cx.stop_propagation();
                this.activate(id, cx);
            }));
        }
        d.child(row).into_any_element()
    }

    /// `leading` or `trailing` of a ListTile: an icon, or a control, or a
    /// string (drawn as text)
    fn tile_part_or_icon(&self, c: &Control, prop: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        match c.get(prop)? {
            Prop::Value(v) if v.as_str().is_some() => self.tile_part(c, prop, cx),
            _ => self.icon_of(c, prop, cx),
        }
    }
}
