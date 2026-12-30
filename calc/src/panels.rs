//! The panels on the left and right.
//!
//! - **Right = the settings of what is selected** (the settings of the cell now)
//!
//! The right panel stays open, so a setting can be used on one place after another (a border pen,
//! for example). The panels stand beside the grid and take their room; they do not lie on it.
//! `view.rs` puts them in the row that holds the grid.

use gpui::prelude::*;
use gpui::{div, px, rgb, Context, SharedString, Window};

use crate::Calc;
use crate::hex;
use crate::Editor;

/// Width of the cards of Euro-Office's panels (px)
pub(crate) const RIGHT_CARD_W: f32 = 220.0;
pub(crate) const LEFT_CARD_W: f32 = 257.0;

/// The label of a ribbon button by its id (the table panel and the status lines use it)
pub(crate) fn ribbon_label(id: &str) -> String {
    ui::ribbon::calc_tabs()
        .iter()
        .flat_map(|tb| tb.cmds.iter())
        .find(|c| c.id == id)
        .map(|c| c.label.to_string())
        .unwrap_or_else(|| id.to_string())
}

mod cell;
mod folder;
mod table;

/// The body of the right panel: the cards add their settings to it one below the other
type Card = gpui::Stateful<gpui::Div>;

/// What the parts of a card are drawn with: the scale and Euro-Office's colours
#[derive(Clone, Copy)]
struct Paint {
    us: f32,
    ch: ui::theme::Chrome,
}

impl Paint {
    /// The heading of a group of settings
    fn hd(self, t: &str) -> gpui::Div {
        div().text_size(px(self.us * 12.0)).font_weight(gpui::FontWeight::BOLD)
            .text_color(self.ch.text).line_height(px(self.us * 15.0)).mb(px(self.us * 8.0)).child(t.to_string())
    }

    /// Euro-Office's separator: 8 px of room above and below the line
    fn sep(self) -> gpui::Div {
        div().h(px(1.0)).my(px(self.us * 8.0)).bg(self.ch.divider)
    }

    /// A field like Euro-Office's combo box: the text at the left, an arrow at the right
    fn field(self, id: &'static str) -> gpui::Stateful<gpui::Div> {
        let Paint { us, ch } = self;
        div().id(id).w_full().h(px(us * 22.0)).px(px(us * 6.0))
            .flex().flex_row().items_center().justify_between()
            .bg(ch.toolbar).border_1().border_color(ch.control_border).rounded(px(2.0))
            .text_size(px(us * 12.0)).text_color(ch.text)
            .cursor_pointer().hover(move |s| s.border_color(ch.pressed_hover))
    }

    fn arrow(self) -> impl IntoElement {
        ui::glyph::glyph(ui::glyph::Glyph::ChevronDown, self.us * 10.0, self.ch.icon)
    }

    /// The spin box of Indent and Angle: the value, and a small button above and below
    fn spin(self, id: &'static str, text: String) -> gpui::Stateful<gpui::Div> {
        let Paint { us, ch } = self;
        div().id(id).w(px(us * 70.0)).h(px(us * 22.0)).pl(px(us * 6.0))
            .flex().flex_row().items_center().justify_between()
            .bg(ch.toolbar).border_1().border_color(ch.control_border).rounded(px(2.0))
            .text_size(px(us * 12.0)).text_color(ch.text)
            .child(text)
    }

    fn spin_btn(self, id: &'static str, up: bool) -> gpui::Stateful<gpui::Div> {
        let Paint { us, ch } = self;
        let g = if up { ui::glyph::Glyph::ChevronUp } else { ui::glyph::Glyph::ChevronDown };
        div().id(id).w(px(us * 16.0)).h(px(us * 10.0)).flex().items_center().justify_center()
            .cursor_pointer().hover(move |s| s.bg(ch.hover))
            .child(ui::glyph::glyph(g, us * 10.0, ch.icon))
    }

    fn check(self, id: &'static str, on: bool, label: &str) -> gpui::Stateful<gpui::Div> {
        let Paint { us, ch } = self;
        div().id(id).flex().flex_row().items_center().gap(px(us * 8.0)).cursor_pointer()
            .child(ui::controls::check_box(on, true, &ch, us))
            .child(div().text_size(px(us * 12.0)).text_color(ch.text).child(label.to_string()))
    }
}

impl Calc {
    /// The panels at the left and at the right
    pub(crate) fn panels(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Option<gpui::AnyElement>, Option<gpui::AnyElement>) {
        // Euro-Office's colours (ui::theme): the panel is the colour of the toolbar
        let p = Paint { us: self.ui_scale, ch: ui::theme::chrome(self.dark, ui::theme::App::Sheet) };
        let right = if self.right_open { self.right_card(p, cx) } else { None };
        (self.left_card(p, cx), right)
    }

    /// The right card. Euro-Office's panel follows the selection: a shape or a picture shows its
    /// own settings, a table and a cell theirs. Only the folder stays chosen by hand.
    ///
    /// The icons that switch the panel live in the strip at the window edge (ui::sidestrip, drawn
    /// by view.rs); here only the card of Euro-Office's right panel: 220 px wide, white, rounded,
    /// on the pane colour with 4 px at its left and 2 px at its right.
    fn right_card(&mut self, p: Paint, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let Paint { us, ch } = p;
        let face = self.right_face_now();
        let d = div()
            .id("right-panel")
            .flex_1().min_w(px(0.0)).h_full().overflow_y_scroll()
            .p_2()
            .flex().flex_col().gap_0p5();
        let d = match face {
            1 => self.drawing_card(d, p, cx),
            2 => self.folder_card(d, p, cx),
            3 => self.table_card(d, p, cx)?,
            _ => self.cell_card(d, p, cx),
        };
        Some(div()
            .flex_none().w(px((RIGHT_CARD_W + 6.0) * us)).h_full()
            .bg(ch.pane).pl(px(us * 4.0)).pr(px(us * 2.0)).pt(px(us * 4.0)).pb(px(us * 8.0))
            .child(div()
                .w_full().h_full().rounded(px(ui::theme::size::RADIUS_TOOLBAR)).bg(ch.toolbar)
                // The edge turns to the accent colour while the folder list has the keys
                .border_1().border_color(if self.fl_focus && face == 2 { ch.accent } else { ch.toolbar })
                .flex().flex_row()
                .child(d))
            .into_any_element())
    }

    /// Shape and picture settings, as Euro-Office's ShapeSettings / ImageSettings: no title, no
    /// helper line; the settings of what is selected follow at once. The arrange buttons are on
    /// the Layout tab and in the context menu; Delete is the Delete key and the context menu.
    fn drawing_card(&self, mut d: Card, p: Paint, cx: &mut Context<Self>) -> Card {
        let Paint { us, ch } = p;
        if self.shape_sel.is_some() {
            if let Some(body) = self.shape_settings(cx, us, ch) {
                d = d.child(body);
            }
        } else if self.img_sel.is_some() {
            if let Some(body) = self.image_settings(cx, us, ch) {
                d = d.child(body);
            }
        } else {
            // Nothing is selected: say what to do
            d = d.child(div().text_size(px(us * 11.0)).text_color(ch.text2).child(
                ui::t!("no_shape_picture_selected")
                    .to_string()));
        }
        d
    }

    /// The left card: the comments list or the search panel (Find and Replace)
    fn left_card(&mut self, p: Paint, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let Paint { us, ch } = p;
        if !self.left_open {
            return None;
        }
        let body = if self.sp.open { self.sp_body(cx).into_any_element() } else { self.comment_body(cx)?.into_any_element() };
        Some(div()
            .flex_none().w(px((LEFT_CARD_W + 7.0) * us)).h_full()
            .bg(ch.pane).pr(px(us * 7.0)).pt(px(us * 4.0)).pb(px(us * 8.0))
            .child(div().w_full().h_full().rounded(px(ui::theme::size::RADIUS_TOOLBAR)).bg(ch.toolbar)
                .overflow_hidden().child(body))
            .into_any_element())
    }
}

impl Calc {
    /// The settings of the selected shape for the right panel, in Euro-Office's order
    /// (ShapeSettings.template): Fill with a combo box and a colour button, Opacity with a slider
    /// and a spin box, Line with size, colour and type, Rotation with two turn buttons and two
    /// flip buttons, and Shadow; then the marks of a sparkline and the text inside. Every change
    /// goes through `shape_edit`, so each step can be undone. Euro-Office's "Edit shape" and
    /// "Show advanced settings" are left out: there is no point editor menu or shape window to
    /// open (the points are edited from the context menu).
    pub(crate) fn shape_settings(&self, cx: &mut Context<Self>, us: f32, chrome: ui::theme::Chrome) -> Option<gpui::Div> {
        let si = self.shape_sel?;
        {
            let sp = self.sheet().shapes_new.get(si)?;
            let poly = matches!(
                sp.kind.as_str(),
                "spark" | "spark-col" | "spark-wl" | "ink" | "marker"
            );
            let (has_fill, has_line) = (sp.fill.is_some(), sp.line.is_some());
            let (cur_w, cur_a, shadow_on) = (sp.line_w, sp.alpha, sp.shadow);
            let cur_dash = sp.dash.clone();
            let lab = |t: String| {
                div().text_size(px(us * 10.5)).text_color(chrome.text2)
                    .w(px(us * 52.0)).flex_none()
                    .child(SharedString::from(t))
            };
            let chip = |id: String, t: String, on: bool| {
                div().id(SharedString::from(id))
                    .px_1p5().py_0p5().rounded_sm().border_1()
                    .border_color(if on { chrome.accent } else { chrome.control_border })
                    .bg(if on { chrome.hover } else { chrome.toolbar })
                    .text_size(px(us * 11.0)).text_color(chrome.text)
                    .cursor_pointer().hover(|s| s.bg(chrome.hover))
                    .child(SharedString::from(t))
            };
            let hd = |t: String| {
                div().h(px(us * 16.0)).text_size(px(us * 12.0)).font_weight(gpui::FontWeight::BOLD)
                    .text_color(chrome.text).child(SharedString::from(t))
            };
            let small = |t: String| {
                div().h(px(us * 14.0)).text_size(px(us * 12.0)).text_color(chrome.text).child(SharedString::from(t))
            };
            let sep = || div().w_full().h(px(1.0)).bg(chrome.divider);
            let gap = |h: f32| div().h(px(us * h)).flex_none();
            let arrow = move || ui::glyph::glyph(ui::glyph::Glyph::ChevronDown, us * 10.0, chrome.icon);
            // A combo box that opens one of the lists of `open_shape_pick`
            let combo = move |id: &'static str, text: gpui::AnyElement, w: f32, kind: &'static str, cx: &mut Context<Self>| {
                div().id(id).w(px(us * w)).h(px(us * 24.0)).flex_none()
                    .flex().flex_row().items_center().justify_between()
                    .pl(px(us * 3.0)).rounded(px(4.0)).bg(chrome.toolbar)
                    .border_1().border_color(chrome.control_border)
                    .text_size(px(us * 12.0)).text_color(chrome.text)
                    .cursor_pointer()
                    .child(div().flex_1().min_w(px(0.0)).overflow_hidden().whitespace_nowrap().child(text))
                    .child(div().w(px(us * 16.0)).h_full().flex_none().flex().items_center().justify_center().child(arrow()))
                    .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                        this.panel_anchor(e);
                        this.open_shape_pick(kind);
                        this.pop_at = None;
                        cx.notify()
                    }))
            };
            // A colour button: the swatch and an arrow; it opens the colour grid
            let colour_btn = move |id: &'static str, c: Option<gpui::Rgba>, w: f32, kind: &'static str, cx: &mut Context<Self>| {
                div().id(id).w(px(us * w)).h(px(us * 24.0)).flex_none()
                    .flex().flex_row().items_center().justify_between().px(px(us * 4.0))
                    .rounded(px(4.0)).border_1().border_color(chrome.control_border).bg(chrome.toolbar)
                    .cursor_pointer().hover(move |s| s.bg(chrome.hover))
                    .child(match c {
                        Some(v) => div().w(px(us * 30.0)).h(px(us * 20.0)).rounded(px(4.0)).bg(v),
                        None => div().w(px(us * 30.0)).h(px(us * 20.0)).rounded(px(4.0)).border_1().border_color(chrome.control_border),
                    })
                    .child(arrow())
                    .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                        this.panel_anchor(e);
                        this.open_shape_pick(kind);
                        this.pop_at = None;
                        cx.notify()
                    }))
            };
            let icon_btn = move |id: &'static str, icon: &'static str, tip: String| {
                div().id(id).w(px(us * 27.0)).h(px(us * 24.0)).flex_none().flex().items_center().justify_center()
                    .rounded(px(4.0)).cursor_pointer().hover(move |s| s.bg(chrome.hover))
                    .tooltip(move |_, cx| { let t = tip.clone(); cx.new(|_| crate::view::Tip(t.into(), us)).into() })
                    .child(ui::icon(icon, us * 24.0, &chrome))
            };
            // The line sample of the type combo box
            let sample = move |dash: Option<&str>| {
                let units = dash.and_then(book::dash_units);
                let mut r = div().w(px(us * 60.0)).h(px(us * 2.0)).flex().flex_row().overflow_hidden();
                match units {
                    None => r = r.bg(chrome.text),
                    Some(u) => {
                        // The pattern repeats along the whole sample
                        let (mut k, mut total) = (0usize, 0.0f32);
                        while total < 60.0 {
                            let w = 3.0 * u[k % u.len()];
                            r = r.child(div().w(px(us * w)).h_full().flex_none().when(k % 2 == 0, |d| d.bg(chrome.text)));
                            total += w;
                            k += 1;
                        }
                    }
                }
                r
            };
            // The opacity row: 0, the slider, 100 and the spin box
            let alpha_pct = (cur_a * 100.0).round().clamp(0.0, 100.0) as usize;
            let opacity_row = |cx: &mut Context<Self>| {
                div().h(px(us * 24.0)).flex().flex_row().items_center()
                    .child(div().text_size(px(us * 12.0)).text_color(chrome.text).child("0"))
                    .child(div().w(px(us * 6.0)))
                    .child(ui::slider::slider("shp-alpha-sl", alpha_pct, true, &chrome, us, cx,
                        |this: &mut Calc, v, _| {
                            let a = v as f32 / 100.0;
                            this.shape_edit(move |sp| sp.alpha = a);
                        }))
                    .child(div().w(px(us * 6.0)))
                    .child(div().text_size(px(us * 12.0)).text_color(chrome.text).child("100"))
                    .child(div().flex_1())
                    .child(ui::controls::spinner("shp-alpha-sp", format!("{alpha_pct} %"), false, &chrome, us, cx,
                        |this: &mut Calc, up, _| {
                            let a = (this.shape_sel.and_then(|i| this.sheet().shapes_new.get(i)).map(|s| s.alpha).unwrap_or(1.0)
                                + if up { 0.01 } else { -0.01 }).clamp(0.0, 1.0);
                            this.shape_edit(move |sp| sp.alpha = a);
                        })
                        .w(px(us * 60.0)).h(px(us * 24.0)).flex_none().text_size(px(us * 12.0))
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            // A press on the number itself types the value
                            cx.stop_propagation();
                            this.prompt = Some(("shape-alpha", Editor::new(&format!("{alpha_pct}"))));
                            cx.notify();
                        })))
            };
            let mut p = div().flex().flex_col().w(px(us * 196.0))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());
            if !poly {
                // Fill
                p = p.child(hd(ui::t!("rp_shape_fill").to_string())).child(gap(4.0));
                p = p.child(combo("shp-fill-type",
                    div().child(if has_fill { ui::t!("cs_color_fill").to_string() } else { ui::t!("cs_no_fill").to_string() }).into_any_element(),
                    196.0, "shape-fill-type", cx));
                if has_fill {
                    p = p.child(gap(8.0)).child(colour_btn("shp-fill-sw", sp.fill.as_deref().map(hex), 49.0, "shape-fill-color", cx));
                }
                p = p.child(gap(if has_fill { 7.0 } else { 8.0 }));
                // Opacity
                p = p.child(hd(ui::t!("opacity").to_string())).child(gap(3.0)).child(opacity_row(cx));
                p = p.child(gap(6.0)).child(sep()).child(gap(6.0));
            }
            // Line
            p = p.child(hd(ui::t!("rp_shape_line").to_string())).child(gap(2.0));
            p = p.child(div().flex().flex_row().items_start()
                .child(div().flex().flex_col().child(small(ui::t!("rp_size").to_string())).child(gap(6.0))
                    .child(combo("shp-line-size",
                        div().child(if has_line { format!("{} pt", cur_w) } else { ui::t!("rp_no_line").to_string() }).into_any_element(),
                        93.0, "shape-line-size", cx)))
                .child(div().w(px(us * 10.0)))
                .child(div().flex().flex_col().child(small(ui::t!("cs_border_color").to_string())).child(gap(6.0))
                    .child(colour_btn("shp-line-sw", sp.line.as_deref().map(hex), 49.0, "shape-line-color", cx))));
            p = p.child(gap(6.0));
            p = p.child(small(ui::t!("rp_line_type").to_string())).child(gap(6.0));
            p = p.child(combo("shp-line-type", sample(cur_dash.as_deref()).into_any_element(), 93.0, "shape-line-type", cx));
            if poly {
                // Opacity of a line drawing
                p = p.child(gap(8.0)).child(hd(ui::t!("opacity").to_string())).child(gap(3.0)).child(opacity_row(cx));
            }
            if !poly {
                p = p.child(gap(7.0)).child(sep()).child(gap(6.0));
                // Rotation
                p = p.child(hd(ui::t!("rotation_2").to_string())).child(gap(10.0));
                p = p.child(div().flex().flex_row()
                    .child(div().w(px(us * 99.0)).flex().flex_col()
                        .child(small(ui::t!("rp_rotate_90").to_string())).child(gap(6.0))
                        .child(div().flex().flex_row().gap(px(us * 4.0))
                            .child(icon_btn("shp-rl", "btn-rotate-270", ui::t!("ctx_rot_ccw").to_string())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.shape_edit(|sp| sp.rot = (sp.rot - 90.0).rem_euclid(360.0));
                                    this.status = ui::t!("rotated_90").into();
                                    cx.notify()
                                })))
                            .child(icon_btn("shp-rr", "btn-rotate-90", ui::t!("ctx_rot_cw").to_string())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.shape_edit(|sp| sp.rot = (sp.rot + 90.0).rem_euclid(360.0));
                                    this.status = ui::t!("rotated_90").into();
                                    cx.notify()
                                })))))
                    .child(div().flex().flex_col()
                        .child(small(ui::t!("rp_flip").to_string())).child(gap(6.0))
                        .child(div().flex().flex_row().gap(px(us * 4.0))
                            .child(icon_btn("shp-fh", "btn-flip-hor", ui::t!("ctx_flip_h").to_string())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.shape_edit(|sp| sp.flip_h = !sp.flip_h);
                                    this.status = ui::t!("flipped_left_right").into();
                                    cx.notify()
                                })))
                            .child(icon_btn("shp-fv", "btn-flip-vert", ui::t!("ctx_flip_v").to_string())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.shape_edit(|sp| sp.flip_v = !sp.flip_v);
                                    this.status = ui::t!("flipped_top_bottom").into();
                                    cx.notify()
                                }))))));
                p = p.child(gap(8.0)).child(sep()).child(gap(7.0));
                // Shadow: a button with a list, as Euro-Office's
                p = p.child(div().id("shp-shadow").h(px(us * 24.0)).flex().flex_row().items_center().gap(px(us * 4.0))
                    .rounded(px(4.0)).cursor_pointer().hover(move |s| s.bg(chrome.hover))
                    .child(ui::icon("btn-shadow", us * 24.0, &chrome))
                    .child(div().text_size(px(us * 12.0)).text_color(chrome.text).child(ui::t!("shadow").to_string()))
                    .child(arrow())
                    .on_click(cx.listener(|this, e: &gpui::ClickEvent, _, cx| {
                        this.panel_anchor(e);
                        this.open_shape_pick("shape-shadow");
                        this.pop_at = None;
                        cx.notify()
                    })));
                let _ = shadow_on;
            }
            let mut p = div().flex().flex_col().child(p);
            let _ = &chip;
            let _ = &lab;
            // ---- スパークラインの点の印(台帳 第2便の [小]) ----
            // **折れ線のスパークラインのときだけ出す。** ペンや蛍光ペンには
            // 高点も低点も無い
            if sp.kind == "spark" {
                let m = sp.spark_marks;
                p = p.child(div().h(px(2.0)));
                p = p.child(div().text_size(px(us * 10.5)).text_color(chrome.accent)
                    .child(SharedString::from(ui::t!("point_markers").to_string())));
                let mut row = div().flex().flex_row().items_center().gap_1().flex_wrap()
                    .child(lab(ui::t!("markers").to_string()));
                for (id, name, on, which) in [
                    ("spk-hi", ui::t!("high"), m.high, 0u8),
                    ("spk-lo", ui::t!("low"), m.low, 1),
                    ("spk-fi", ui::t!("first"), m.first, 2),
                    ("spk-la", ui::t!("last"), m.last, 3),
                ] {
                    row = row.child(chip(id.into(), name.to_string(), on)
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.shape_edit(move |sp| {
                                let k = &mut sp.spark_marks;
                                match which {
                                    0 => k.high = !k.high,
                                    1 => k.low = !k.low,
                                    2 => k.first = !k.first,
                                    _ => k.last = !k.last,
                                }
                            });
                            this.status = ui::t!("markers_changed").into();
                            cx.notify();
                        })));
                }
                p = p.child(row);
                p = p.child(div().text_size(px(us * 9.5)).text_color(chrome.text2)
                    .child(ui::t!("no_empty_cell_handling")));
            }
            // ---- 中の文字の組み方(テキストボックス。台帳 第2便の [中]) ----
            // **文字が入っているときだけ出す。** 空の図形に段落の設定を
            // 並べても掛ける相手がいない
            if sp.text.is_some() {
                let tf = sp.text_fmt.clone();
                p = p.child(div().h(px(2.0)));
                p = p.child(div().text_size(px(us * 10.5)).text_color(chrome.accent)
                    .child(SharedString::from(ui::t!("text_inside").to_string())));
                // 横の揃え
                let mut row = div().flex().flex_row().items_center().gap_1().flex_wrap()
                    .child(lab(ui::t!("alignment").to_string()));
                for (id, name, a) in [
                    ("shp-al-l", ui::t!("left"), book::HAlign::General),
                    ("shp-al-c", ui::t!("centre"), book::HAlign::Center),
                    ("shp-al-r", ui::t!("right"), book::HAlign::Right),
                ] {
                    let on = tf.align == a;
                    row = row.child(chip(id.into(), name.to_string(), on)
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.shape_edit(move |sp| sp.text_fmt.align = a);
                            this.status = ui::t!("text_alignment_changed").into();
                            cx.notify();
                        })));
                }
                p = p.child(row);
                // 縦の揃え
                let mut row = div().flex().flex_row().items_center().gap_1().flex_wrap()
                    .child(lab(ui::t!("vertical_position").to_string()));
                for (id, name, a) in [
                    ("shp-an-t", ui::t!("top"), book::TextAnchor::Top),
                    ("shp-an-m", ui::t!("centre"), book::TextAnchor::Middle),
                    ("shp-an-b", ui::t!("bottom"), book::TextAnchor::Bottom),
                ] {
                    let on = tf.anchor == a;
                    row = row.child(chip(id.into(), name.to_string(), on)
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.shape_edit(move |sp| sp.text_fmt.anchor = a);
                            this.status = ui::t!("vertical_text_position_changed").into();
                            cx.notify();
                        })));
                }
                p = p.child(row);
                // 箇条書き・縦書き
                let mut row = div().flex().flex_row().items_center().gap_1().flex_wrap()
                    .child(lab(ui::t!("bullets").to_string()));
                for (id, name, b) in [
                    ("shp-bu-n", ui::t!("none"), None),
                    ("shp-bu-c", ui::t!("bullet_dot"), Some(false)),
                    ("shp-bu-1", ui::t!("1"), Some(true)),
                ] {
                    let on = tf.bullet == b;
                    row = row.child(chip(id.into(), name.to_string(), on)
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.shape_edit(move |sp| sp.text_fmt.bullet = b);
                            this.status = ui::t!("list_style_changed").into();
                            cx.notify();
                        })));
                }
                p = p.child(row);
                // 文字の効果と縦書き
                let mut row = div().flex().flex_row().items_center().gap_1().flex_wrap()
                    .child(lab(ui::t!("effects").to_string()));
                row = row.child(chip("shp-tv".into(), ui::t!("vertical_2").to_string(), tf.vertical || tf.upright)
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        // (Japanese vertical text: the letters stay upright)
                        this.shape_edit(|sp| {
                            let on = !(sp.text_fmt.vertical || sp.text_fmt.upright);
                            (sp.text_fmt.vertical, sp.text_fmt.upright) = (false, on);
                        });
                        this.status = ui::t!("vertical_writing_toggled").into();
                        cx.notify();
                    })));
                row = row.child(chip("shp-ts".into(), ui::t!("strikethrough").to_string(), tf.strike)
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.shape_edit(|sp| sp.text_fmt.strike = !sp.text_fmt.strike);
                        this.status = ui::t!("strikethrough_toggled").into();
                        cx.notify();
                    })));
                // 上付きと下付きは**同時に立たない**(xlsx の baseline は1つ)
                row = row.child(chip("shp-tsup".into(), ui::t!("superscript").to_string(), tf.sup)
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.shape_edit(|sp| {
                            sp.text_fmt.sup = !sp.text_fmt.sup;
                            if sp.text_fmt.sup { sp.text_fmt.sub = false; }
                        });
                        this.status = ui::t!("superscript_toggled").into();
                        cx.notify();
                    })));
                row = row.child(chip("shp-tsub".into(), ui::t!("subscript").to_string(), tf.sub)
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.shape_edit(|sp| {
                            sp.text_fmt.sub = !sp.text_fmt.sub;
                            if sp.text_fmt.sub { sp.text_fmt.sup = false; }
                        });
                        this.status = ui::t!("subscript_toggled").into();
                        cx.notify();
                    })));
                p = p.child(row);
            }

            Some(p)
        }

    }

    /// The settings of the selected picture, as Euro-Office's ImageSettings shows what a picture
    /// of ours has: the size (width and height, kept in proportion). Turning, flipping, opacity,
    /// the actual size and replacing the picture are not in the model of a picture.
    pub(crate) fn image_settings(&self, cx: &mut Context<Self>, us: f32, chrome: ui::theme::Chrome) -> Option<gpui::Div> {
        let im = self.img_ref(self.img_sel?)?;
        let cm = |px_: f32| px_ / 96.0 * 2.54;
        let show = |v: f32| {
            let t = format!("{:.2}", v);
            let t = t.trim_end_matches('0').trim_end_matches('.').to_string();
            format!("{t} {}", ui::t!("rp_cm"))
        };
        let label = |t: String| div().h(px(us * 14.0)).text_size(px(us * 12.0)).text_color(chrome.text).child(SharedString::from(t));
        let spin = |id: &'static str, value: String, width: bool, cx: &mut Context<Self>| {
            let typed = value.split(' ').next().unwrap_or("").to_string();
            ui::controls::spinner(id, value, false, &chrome, us, cx, move |this: &mut Calc, up, _| {
                let now = this.img_sel.and_then(|i| this.img_ref(i))
                    .map(|im| if width { im.width_px } else { im.height_px }).unwrap_or(0.0);
                this.image_resize(width, now / 96.0 * 2.54 + if up { 0.1 } else { -0.1 });
            })
            .w(px(us * 78.0)).h(px(us * 24.0)).flex_none()
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.prompt = Some((if width { "img-w" } else { "img-h" }, Editor::new(&typed)));
                cx.notify();
            }))
        };
        let p = div().flex().flex_col().w(px(us * 196.0))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().h(px(us * 16.0)).text_size(px(us * 12.0)).font_weight(gpui::FontWeight::BOLD)
                .text_color(chrome.text).child(ui::t!("rp_size").to_string()))
            .child(div().h(px(us * 3.0)))
            .child(div().flex().flex_row().gap(px(us * 33.0))
                .child(div().flex().flex_col().child(label(ui::t!("rp_image_width").to_string())).child(div().h(px(us * 4.0)))
                    .child(spin("img-w-sp", show(cm(im.width_px)), true, cx)))
                .child(div().flex().flex_col().child(label(ui::t!("rp_image_height").to_string())).child(div().h(px(us * 4.0)))
                    .child(spin("img-h-sp", show(cm(im.height_px)), false, cx))))
            .child(div().h(px(us * 8.0)))
            .child(div().flex().flex_row().child(div().id("img-actual").h(px(us * 24.0)).px(px(us * 14.0)).flex_none().w_auto()
                .flex().flex_row().items_center().justify_center().rounded(px(4.0))
                .border_1().border_color(chrome.control_border).bg(chrome.toolbar)
                .text_size(px(us * 12.0)).text_color(chrome.text)
                .cursor_pointer().hover(move |s| s.bg(chrome.hover))
                .child(ui::t!("ps_normal").to_string())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.image_actual_size();
                    cx.notify()
                }))));
        Some(p)
    }
}
