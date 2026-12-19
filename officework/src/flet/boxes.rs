//! **Divider, Container and Card** (docs/design/flet-client.ja.adoc, "Divider・
//! Container・Card"; step 5 of the Flet client).
//!
//! Divider: Flutter's `Divider` (M3: 16 high, a 1px line in outline-variant,
//! centred; `height`, `thickness`, `color`, `leading_indent`, `trailing_indent`).
//! Container: Flutter's `Container` (`container.dart` in the Dart client): a
//! box with `padding`, `bgcolor`, `border`, `border_radius`, `alignment`, a
//! shadow, and `click` for `on_click`. Card: Flutter's Material 3 `Card`
//! (elevated, filled or outlined).
//!
//! Sizing follows Flutter's rules, which the layout code in `flet.rs`
//! applies through `box_wants_full`: a Container without a child, or with an
//! `alignment`, takes all the room its parent bounds; otherwise it is as big
//! as its child (plus padding and border). `margin` and an explicit `width` or
//! `height` are applied by `layout` for every control.

use super::*;
use fletview::Prop;


/// The shadow of Material at an elevation `z`. Flutter's PhysicalShape draws
/// it with Skia's `drawShadow` and a directional light: a spot shadow of the
/// shape moved down by `z`, blurred with a Gaussian of sigma z / 2, at 20%,
/// and an ambient shadow, with a sigma of about 0.22 z, at 9%. This is not
/// `kElevationToShadow` (CSS-like layers), which is much wider. The numbers
/// were fitted to the shadows the real client draws for elevations 1 to 24
/// (cards of 100 x 60 on white, 2026-10-21).
pub(super) fn elevation_shadows(z: f32, color: gpui::Rgba) -> Vec<gpui::BoxShadow> {
    if z <= 0.0 {
        return Vec::new();
    }
    // gpui's `blur_radius` is the sigma of the Gaussian (CSS's blur is twice it)
    let layer = |y: f32, sigma: f32, a: f32| gpui::BoxShadow {
        color: gpui::Rgba { a: a * color.a, ..color }.into(),
        offset: gpui::point(px(0.0), px(y)),
        blur_radius: px(sigma),
        spread_radius: px(0.0),
        inset: false,
    };
    let ambient = 0.095 * ((z - 0.8) / 2.2).clamp(0.0, 1.0);
    vec![layer(z, 0.5 * z, 0.196), layer(0.0, 0.22 * z + 0.2, ambient)]
}

/// A number property
pub(super) fn num(p: &Prop, key: &str) -> Option<f64> {
    p.get(key).and_then(Prop::as_value).and_then(Value::as_f64)
}

/// A text property
pub(super) fn text<'a>(p: &'a Prop, key: &str) -> Option<&'a str> {
    p.get(key).and_then(Prop::as_value).and_then(Value::as_str)
}

/// A corner radius value: a number, or `{x, y}` (the elliptical radius is
/// drawn round with `x`)
pub(super) fn radius_value(p: &Prop) -> f32 {
    p.as_value().and_then(Value::as_f64).or_else(|| num(p, "x")).unwrap_or(0.0) as f32
}

/// `border_radius`: one number, or `{top_left, top_right, bottom_left,
/// bottom_right}` → top-left, top-right, bottom-right, bottom-left
pub(super) fn corner_radii(p: &Prop) -> [f32; 4] {
    if p.as_value().is_some() {
        return [radius_value(p); 4];
    }
    let g = |k: &str| p.get(k).map(radius_value).unwrap_or(0.0);
    [g("top_left"), g("top_right"), g("bottom_right"), g("bottom_left")]
}

/// A `BorderSide` map: its width and colour (black when it has none)
fn side_of(c: &Control, side: &str, k: &Scheme) -> Option<(f32, gpui::Rgba)> {
    let b = c.get("border")?.get(side)?;
    let w = num(b, "width").unwrap_or(1.0) as f32;
    if w <= 0.0 {
        return None;
    }
    let col = text(b, "color").and_then(|s| color(s, k)).unwrap_or(gpui::rgb(0x000000));
    Some((w, col))
}

/// The `alignment` of a Container as (x, y) in -1..1
fn alignment_of(c: &Control) -> Option<(f32, f32)> {
    let p = c.get("alignment")?;
    Some((num(p, "x").unwrap_or(0.0) as f32, num(p, "y").unwrap_or(0.0) as f32))
}

/// The shadows of `shadow` (one BoxShadow or a list), as Flutter's
/// `BoxShadow`: colour (black by default), offset, blur and spread (Flutter's
/// blur radius is twice the sigma that gpui takes)
fn box_shadows(c: &Control, k: &Scheme) -> Vec<gpui::BoxShadow> {
    let one = |p: &Prop| -> Option<gpui::BoxShadow> {
        let g = |n: &str| num(p, n).unwrap_or(0.0) as f32;
        let col = text(p, "color").and_then(|s| color(s, k)).unwrap_or(gpui::rgb(0x000000));
        let (x, y) = p.get("offset").map_or((0.0, 0.0), |o| (num(o, "x").unwrap_or(0.0) as f32, num(o, "y").unwrap_or(0.0) as f32));
        Some(gpui::BoxShadow { color: col.into(), offset: gpui::point(px(x), px(y)), blur_radius: px(g("blur_radius") / 2.0), spread_radius: px(g("spread_radius")), inset: false })
    };
    match c.get("shadow") {
        Some(Prop::List(l)) => l.iter().filter_map(one).collect(),
        Some(p @ Prop::Map(_)) => one(p).into_iter().collect(),
        _ => Vec::new(),
    }
}

impl FletView {
    /// Whether a Container or a Card takes all the room its parent bounds on
    /// an axis. An explicit size says no. A Container with no child, or with
    /// an `alignment`, says yes (`Container.build`: `ConstrainedBox(expand)`
    /// and `Align`), and so does a box around a child that does.
    pub(super) fn box_wants_full(&self, c: &Control, width: bool) -> bool {
        if c.get_f64(if width { "width" } else { "height" }).is_some() {
            return false;
        }
        if c.ctype == "Container" && (alignment_of(c).is_some() || self.tree.child(c.id, "content").is_none()) {
            return true;
        }
        self.tree.child(c.id, "content").and_then(|k| self.tree.get(k)).is_some_and(|k| if width { self.wants_full_width(k) } else { self.wants_full_height(k) })
    }

    /// What a box passes to its child: the child sees the room the box's own
    /// parent bounds, unless the box has a size of its own on that axis. A box
    /// that expands along its parent's main axis has a size of its own there
    /// (a tight constraint), so its child sees a bounded length on that axis.
    fn inner_parent(&self, c: &Control, parent: Parent) -> Parent {
        let expands = expand_of(c).is_some();
        let along = parent.expand_axis();
        Parent::Box(
            parent.bounds_width() || c.get_f64("width").is_some() || (expands && along == Some(Parent::Row)),
            parent.bounds_height() || c.get_f64("height").is_some() || (expands && along == Some(Parent::Column)),
        )
    }

    /// Divider (`Divider`): `height` (16) is the room it takes, `thickness`
    /// (1) the line in the middle of it, in `color` (outline-variant), with
    /// `leading_indent` and `trailing_indent` of empty space. In a Row, where
    /// the width is not bounded, it has no width. Flutter draws the line at
    /// the exact offset, (height - thickness) / 2, with anti-aliasing, so a 1px
    /// line in 16 straddles two rows at half strength; gpui puts a rectangle on
    /// whole pixels, so the partly covered rows are drawn here as rows of their
    /// own with the colour's alpha scaled by the coverage. Where the height is 0
    /// the line is drawn just above the Divider's place (what Flutter does).
    pub(super) fn divider(&self, c: &Control) -> AnyElement {
        let k = self.scheme();
        let height = c.get_f64("height").unwrap_or(16.0) as f32;
        let thickness = c.get_f64("thickness").unwrap_or(1.0) as f32;
        let lead = c.get_f64("leading_indent").unwrap_or(0.0) as f32;
        let trail = c.get_f64("trailing_indent").unwrap_or(0.0) as f32;
        let ink = c.get_str("color").and_then(|s| color(s, k)).unwrap_or(gpui::rgb(k.outline_variant));
        let top = if height == 0.0 { -thickness } else { (height - thickness) / 2.0 };
        let mut line = div().relative().flex_grow(1.0).h_full();
        let row = |at: f32, h: f32, cover: f32| div().absolute().left_0().right_0().top(px(at)).h(px(h)).bg(alpha(ink, ink.a * cover));
        if thickness > 0.0 {
            let (first, last) = (top.floor(), (top + thickness).ceil());
            if (top - first).abs() < 1e-3 && (last - top - thickness).abs() < 1e-3 {
                // On whole pixels
                let mut solid = row(top, thickness, 1.0);
                if let Some(r) = c.get("radius") {
                    solid = solid.rounded(px(radius_value(r)));
                }
                line = line.child(solid);
            } else {
                let head = first + 1.0 - top;
                // A line inside one row covers a part of it
                if last - first <= 1.0 {
                    line = line.child(row(first, 1.0, thickness));
                } else {
                    line = line.child(row(first, 1.0, head.min(1.0)));
                    let tail = top + thickness - (last - 1.0);
                    if last - first > 2.0 {
                        line = line.child(row(first + 1.0, last - first - 2.0, 1.0));
                    }
                    line = line.child(row(last - 1.0, 1.0, tail.min(1.0)));
                }
            }
        }
        div().flex().flex_row().w_full().h(px(height)).flex_shrink_0().pl(px(lead)).pr(px(trail)).child(line).into_any_element()
    }

    /// Container (`container.dart`): the decoration (`bgcolor`, `border`,
    /// `border_radius`, shadow, linear gradient) around the content, which sits
    /// inside the border and the `padding`; the `alignment` places the content
    /// in the room. `on_click` sends `click`, `on_hover` sends `hover` (true
    /// when the pointer enters). The ink ripple (`ink`) is not drawn.
    pub(super) fn container(&self, c: &Control, parent: Parent, cx: &mut Context<Self>) -> AnyElement {
        let k = self.scheme();
        let id = c.id;
        let mut d = div().id(name("box", id)).flex().flex_col().size_full();
        if let Some(p) = c.get("padding") {
            let p = edge_insets(p);
            d = d.pt(px(p[0])).pr(px(p[1])).pb(px(p[2])).pl(px(p[3]));
        }
        if let Some(bg) = c.get_str("bgcolor").and_then(|s| color(s, k)) {
            d = d.bg(bg);
        }
        if let Some(g) = gradient_of(c, k) {
            d = d.bg(g);
        }
        // The border: one colour for all sides here; where the sides differ
        // the first side that has a width gives it
        let sides = [side_of(c, "top", k), side_of(c, "right", k), side_of(c, "bottom", k), side_of(c, "left", k)];
        if let Some((_, col)) = sides.iter().flatten().next() {
            d = d.border_color(*col);
        }
        let w = |s: Option<(f32, gpui::Rgba)>| px(s.map_or(0.0, |s| s.0));
        d = d.border_t(w(sides[0])).border_r(w(sides[1])).border_b(w(sides[2])).border_l(w(sides[3]));
        if c.get_str("shape") == Some("circle") {
            d = d.rounded_full();
        } else if let Some(r) = c.get("border_radius") {
            let r = corner_radii(r);
            d = d.rounded_tl(px(r[0])).rounded_tr(px(r[1])).rounded_br(px(r[2])).rounded_bl(px(r[3]));
        }
        let shadow = box_shadows(c, k);
        if !shadow.is_empty() {
            d = d.shadow(shadow);
        }
        if c.has_event("click") {
            // The press belongs to this box, not to a control under it (a GestureDetector
            // over the page, when the box is a row of a list that opens over the page)
            d = d.cursor_pointer().on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation()).on_click(cx.listener(move |this, _ev, _window, cx| {
                cx.stop_propagation();
                this.event(id, "click", Value::Nil);
            }));
        }
        if c.has_event("hover") {
            d = d.on_hover(cx.listener(move |this, inside: &bool, _window, _cx| {
                this.event(id, "hover", Value::Bool(*inside));
            }));
        }
        if let Some(content) = self.tree.child(id, "content") {
            let child = self.element(content, self.inner_parent(c, parent), cx);
            d = match alignment_of(c) {
                Some((x, y)) => d.child(aligned(child, x, y)),
                None => d.child(child),
            };
        }
        d.into_any_element()
    }

    /// Card (`card.dart`, Material 3): `elevated` (the default; elevation 1,
    /// surface-container-low), `filled` (elevation 0, surface-container-highest)
    /// or `outlined` (elevation 0, surface, a 1px outline-variant border). The
    /// corners are 12 and the `margin` 4 unless `shape` or `margin` say
    /// otherwise; `elevation`, `bgcolor` and `shadow_color` are read.
    pub(super) fn card(&self, c: &Control, parent: Parent, cx: &mut Context<Self>) -> AnyElement {
        let k = self.scheme();
        let variant = c.get_str("variant").unwrap_or("elevated");
        let (default_bg, default_elevation) = match variant {
            "filled" => (k.surface_container_highest, 0.0),
            "outlined" => (k.surface, 0.0),
            _ => (k.surface_container_low, 1.0),
        };
        let bg = c.get_str("bgcolor").and_then(|s| color(s, k)).unwrap_or(gpui::rgb(default_bg));
        let elevation = c.get_f64("elevation").map_or(default_elevation, |e| e as f32);
        let shadow_color = c.get_str("shadow_color").and_then(|s| color(s, k)).unwrap_or(gpui::rgb(0x000000));
        let mut d = div().id(name("card", c.id)).flex().flex_col().size_full().bg(bg).shadow(elevation_shadows(elevation, shadow_color));
        // The shape: `{"_type": "roundedRectangle", "radius": …, "side": …}`
        let shape = c.get("shape");
        let kind = shape.and_then(|s| text(s, "_type"));
        let radius = shape.and_then(|s| s.get("radius")).map_or([12.0; 4], corner_radii);
        d = match kind {
            Some("stadium") => d.rounded_full(),
            Some("circle") => d.rounded_full(),
            Some("beveled") | Some("continuousRectangle") | Some("roundedRectangle") | None => {
                d.rounded_tl(px(radius[0])).rounded_tr(px(radius[1])).rounded_br(px(radius[2])).rounded_bl(px(radius[3]))
            }
            _ => d,
        };
        // The outlined variant's border, or the `side` of the shape
        let side = shape.and_then(|s| s.get("side"));
        let (bw, bc) = match side {
            Some(s) => (
                num(s, "width").unwrap_or(1.0) as f32,
                text(s, "color").and_then(|s| color(s, k)).unwrap_or(gpui::rgb(k.outline)),
            ),
            None if variant == "outlined" => (1.0, gpui::rgb(k.outline_variant)),
            None => (0.0, gpui::rgb(0)),
        };
        if bw > 0.0 {
            d = d.border(px(bw)).border_color(bc);
        }
        if let Some(content) = self.tree.child(c.id, "content") {
            d = d.child(self.element(content, self.inner_parent(c, parent), cx));
        }
        d.into_any_element()
    }
}

/// `child` placed at an `alignment` of (x, y) in -1..1 within the room of
/// its box: the free room is shared before and after it in the proportion
/// (1 + a) : (1 - a), on each axis
fn aligned(child: AnyElement, x: f32, y: f32) -> AnyElement {
    let spacer = |share: f32| div().flex_basis(px(0.0)).flex_grow(share).min_w_0().min_h_0();
    let mut row = div().flex().flex_row().flex_shrink_0();
    if x > -1.0 {
        row = row.child(spacer((1.0 + x) / 2.0));
    }
    row = row.child(child);
    if x < 1.0 {
        row = row.child(spacer((1.0 - x) / 2.0));
    }
    let mut col = div().flex().flex_col().size_full();
    if y > -1.0 {
        col = col.child(spacer((1.0 + y) / 2.0));
    }
    col = col.child(row);
    if y < 1.0 {
        col = col.child(spacer((1.0 - y) / 2.0));
    }
    col.into_any_element()
}

/// A linear gradient of the Container. gpui draws two stops: the first and
/// the last colour, along the line from `begin` to `end` (alignments, -1..1)
fn gradient_of(c: &Control, k: &Scheme) -> Option<gpui::Background> {
    let g = c.get("gradient")?;
    if text(g, "_type") != Some("linear") {
        return None;
    }
    let colors: Vec<gpui::Rgba> = match g.get("colors") {
        Some(Prop::List(l)) => l.iter().filter_map(|p| p.as_value().and_then(Value::as_str).and_then(|s| color(s, k))).collect(),
        _ => return None,
    };
    let (first, last) = (*colors.first()?, *colors.last()?);
    let pt = |n: &str, dx: f32| -> (f32, f32) {
        match g.get(n) {
            Some(p) => (num(p, "x").unwrap_or(0.0) as f32, num(p, "y").unwrap_or(0.0) as f32),
            None => (dx, 0.0),
        }
    };
    let (b, e) = (pt("begin", -1.0), pt("end", 1.0));
    // CSS angles: 0deg points up, 90deg to the right
    let angle = (e.0 - b.0).atan2(-(e.1 - b.1)).to_degrees();
    Some(gpui::linear_gradient(angle, gpui::linear_color_stop(first, 0.0), gpui::linear_color_stop(last, 1.0)).color_space(gpui::ColorSpace::Oklab))
}
