//! **Scrolling** of ListView, Column, Row and View (`scrollable_control.dart`,
//! `scroll_notification_control.dart`, `list_view.dart`, and Flutter's `Scrollbar`;
//! docs/design/flet-client.ja.adoc, "TextField の残りと ListView").
//!
//! The scrolled box is a gpui element with `overflow` and a `ScrollHandle`. This module
//! adds what Flutter's scrollable has around it:
//!
//! * the wheel moves 53 pixels a notch, as it does on Flutter's Linux desktop, and
//!   the innermost box that can still move in that direction takes it;
//! * the scrollbar: an 8 pixel thumb, 2 from the edge, that shows while the box scrolls
//!   and fades after 600 ms (or stays, with `thumb_visibility`), and can be dragged;
//! * the `scroll` event (`on_scroll`): `user`, `start`, `update` and `end` with the
//!   pixels, the extents and the viewport, thinned by `scroll_interval`;
//! * the `scroll_to` method (by `offset`, `delta` or `scroll_key`; it jumps and does not
//!   animate) and `auto_scroll` (it follows the end unless the user scrolled up).

use super::*;
use fletview::Prop;
use gpui::ScrollHandle;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// What the pointer does to the thumb, shared by the painted overlay and the view
#[derive(Default)]
pub(super) struct Shared {
    /// While the thumb is dragged: the pointer position and the scroll position it started at
    pub drag: Cell<Option<(f32, f32)>>,
    /// The thumb's rectangle as it was last painted (None while it is not shown)
    pub thumb: Cell<Option<Bounds<gpui::Pixels>>>,
    pub hover: Cell<bool>,
}

/// The state of one scrolled control
pub(super) struct Scroller {
    pub handle: ScrollHandle,
    pub shared: Rc<Shared>,
    /// The children the control had when it was last drawn
    pub items: Vec<ControlId>,
    /// `auto_scroll` follows the end while this is true
    pub pinned: bool,
    /// The position and the extent as they were when `on_scroll` last looked
    pub seen: f32,
    pub seen_max: f32,
    /// When the scrollbar last became active (a scroll), for its fade
    pub active: Rc<Cell<Option<Instant>>>,
    /// Who moved it: set by the wheel or the thumb, read when the change is reported
    pub user: Option<&'static str>,
    pub dragging: bool,
    pub last_sent: HashMap<&'static str, Instant>,
    /// A `scroll_to` that came before the box had been laid out
    pub jump: Option<f32>,
}

/// How the scrollbar is set (`Scrollbar` and `ScrollMode`)
#[derive(Clone, Copy)]
struct Bar {
    thumb_always: bool,
    track: bool,
    thickness: f32,
    radius: f32,
    interactive: bool,
}

/// The pixels a wheel notch moves a scrollable on the Linux desktop (measured with the
/// real client)
const NOTCH: f32 = 53.0;
const MARGIN: f32 = 2.0;
const MIN_THUMB: f32 = 48.0;

impl FletView {
    /// The scrollbar of a control from its `scroll` property: a `ScrollMode`, a
    /// `Scrollbar`, or none (Flutter's default scrollbar of the desktop)
    fn scroll_bar(c: &Control) -> Option<Bar> {
        let mut bar = Bar { thumb_always: false, track: false, thickness: 8.0, radius: 8.0, interactive: true };
        // Without `scroll` the control has no scrollbar (`ScrollableControl` adds none)
        let p = Some(c.get("scroll")?).filter(|p| !matches!(p, Prop::Value(Value::Nil)));
        let num = |k: &str| p.and_then(|p| p.get(k)).and_then(Prop::as_value).and_then(Value::as_f64).map(|v| v as f32);
        let flag = |k: &str| p.and_then(|p| p.get(k)).and_then(Prop::as_value).and_then(Value::as_bool);
        let mode = match p {
            Some(Prop::Value(v)) => v.as_str(),
            Some(m) => m.get("mode").and_then(Prop::as_value).and_then(Value::as_str),
            None => None,
        };
        match mode {
            Some("hidden") => bar.thickness = 0.0,
            Some("always") | Some("adaptive") => bar.thumb_always = true,
            _ => {}
        }
        if let Some(t) = num("thickness") {
            bar.thickness = t;
        }
        if let Some(r) = num("radius") {
            bar.radius = r;
        }
        if let Some(f) = flag("thumb_visibility") {
            bar.thumb_always = f;
        }
        if let Some(f) = flag("track_visibility") {
            bar.track = f;
        }
        if let Some(f) = flag("interactive") {
            bar.interactive = f;
        }
        (bar.thickness > 0.0).then_some(bar)
    }

    /// The handle of a scrolled control, made on first use. Also reports a change of the
    /// position (`on_scroll`), keeps `auto_scroll` at the end, and takes a `scroll_to` that
    /// waited for the first layout.
    pub(super) fn scroll_state(&self, c: &Control, horizontal: bool, items: &[ControlId]) -> ScrollHandle {
        let mut map = self.lists.borrow_mut();
        let st = map.entry(c.id).or_insert_with(|| Scroller {
            handle: ScrollHandle::new(),
            shared: Rc::new(Shared::default()),
            items: Vec::new(),
            pinned: true,
            seen: 0.0,
            seen_max: 0.0,
            active: Rc::new(Cell::new(None)),
            user: None,
            dragging: false,
            last_sent: HashMap::new(),
            jump: None,
        });
        let handle = st.handle.clone();
        let (_, max, view) = measure(&handle, horizontal);
        let auto = c.get_bool("auto_scroll") == Some(true);
        if let Some(target) = st.jump.take() {
            if max > 0.0 || target <= 0.0 {
                set_pos(&handle, horizontal, target.clamp(0.0, max));
            } else {
                st.jump = Some(target);
            }
        }
        // `auto_scroll`: unpinned when the position goes back, pinned again near the end;
        // the end is followed when the content grows while pinned (or the children change)
        let mut pos = pos_of(&handle, horizontal);
        if auto {
            if pos < st.seen - 0.5 {
                st.pinned = false;
            } else if pos >= max - 40.0 {
                st.pinned = true;
            }
            let grew = max > st.seen_max + 0.5 || st.items != items;
            if st.pinned && grew && max > 0.0 {
                set_pos(&handle, horizontal, max);
                pos = max;
            }
        }
        st.items = items.to_vec();
        // Report what changed since the last look
        if (pos - st.seen).abs() > 0.001 {
            let delta = pos - st.seen;
            if st.user.is_none() && st.dragging {
                st.user = Some("drag");
            }
            let before = st.seen;
            st.seen = pos;
            st.seen_max = max;
            st.active.set(Some(Instant::now()));
            if c.has_event("scroll") {
                let interval = Duration::from_millis(c.get_f64("scroll_interval").map_or(10, |v| v.max(0.0) as u64));
                let mut sent = |kind: &'static str, at: f32, extra: Vec<(&str, Value)>, st: &mut Scroller| {
                    let now = Instant::now();
                    if st.last_sent.get(kind).is_some_and(|t| now.duration_since(*t) <= interval) {
                        return;
                    }
                    st.last_sent.insert(kind, now);
                    let mut fields = vec![
                        ("event_type", Value::str(kind)),
                        ("pixels", Value::F64(at as f64)),
                        ("min_scroll_extent", Value::F64(0.0)),
                        ("max_scroll_extent", Value::F64(max as f64)),
                        ("viewport_dimension", Value::F64(view as f64)),
                    ];
                    fields.extend(extra);
                    self.event(c.id, "scroll", Value::map(fields));
                };
                // The wheel and the thumb say which way the user is going first
                if let Some(u) = st.user.take() {
                    if u == "wheel" || !st.dragging || st.last_sent.get("user").is_none() {
                        sent("user", before, vec![("direction", Value::str(if delta > 0.0 { "reverse" } else { "forward" }))], st);
                    }
                }
                if !st.dragging || st.last_sent.get("start").is_none_or(|t| Instant::now().duration_since(*t) > Duration::from_millis(500)) {
                    sent("start", pos, vec![], st);
                }
                sent("update", pos, vec![("scroll_delta", Value::F64(delta as f64))], st);
                if !st.dragging {
                    sent("end", pos, vec![], st);
                }
            }
        } else {
            st.seen_max = max;
            st.user = None;
        }
        handle
    }

    /// Looks at a scrolled control now (what `scroll_state` does at each draw)
    fn scroll_check(&self, id: ControlId) {
        let Some(c) = self.tree.get(id) else { return };
        let horizontal = (c.ctype == "ListView" && c.get_bool("horizontal") == Some(true)) || c.ctype == "Row";
        let items = self.tree.children(id, "controls");
        self.scroll_state(c, horizontal, &items);
    }

    /// The scrolled box in a wrapper that holds the scrollbar and takes the wheel
    pub(super) fn scroll_wrap(&self, c: &Control, horizontal: bool, inner: impl IntoElement, cx: &mut Context<Self>) -> AnyElement {
        let id = c.id;
        let (handle, shared, active) = {
            let map = self.lists.borrow();
            let Some(st) = map.get(&id) else { return inner.into_any_element() };
            (st.handle.clone(), st.shared.clone(), st.active.clone())
        };
        let bar = Self::scroll_bar(c);
        let k = self.scheme();
        let dark = std::ptr::eq(k, &DARK);
        let on_surface = gpui::rgb(k.on_surface);
        let view = cx.entity();
        let overlay = gpui::canvas(
            move |bounds, window, _cx| (bounds, window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal)),
            move |bounds, (_, hitbox), window, _cx| {
                // The wheel
                {
                    let (handle, view, hitbox) = (handle.clone(), view.clone(), hitbox.clone());
                    window.on_mouse_event(move |e: &gpui::ScrollWheelEvent, phase, window, cx| {
                        if phase != gpui::DispatchPhase::Bubble || !hitbox.should_handle_scroll(window) {
                            return;
                        }
                        let (dx, dy): (f32, f32) = match e.delta {
                            // gpui reports a notch of the wheel as 3 lines
                            gpui::ScrollDelta::Lines(p) => (p.x * NOTCH / 3.0, p.y * NOTCH / 3.0),
                            gpui::ScrollDelta::Pixels(p) => (f32::from(p.x), f32::from(p.y)),
                        };
                        // Over a horizontal box the vertical wheel does nothing unless Shift is held
                        let d = if horizontal { if e.modifiers.shift { dy } else { dx } } else if e.modifiers.shift { dx } else { dy };
                        if d == 0.0 {
                            return;
                        }
                        let (pos, max, _) = measure(&handle, horizontal);
                        let next = (pos - d).clamp(0.0, max);
                        if next != pos {
                            set_pos(&handle, horizontal, next);
                            cx.stop_propagation();
                            view.update(cx, |this, cx| {
                                if let Some(s) = this.lists.borrow_mut().get_mut(&id) {
                                    s.user = Some("wheel");
                                }
                                // Each notch is reported by itself
                                this.scroll_check(id);
                                cx.notify();
                            });
                        }
                    });
                }
                let Some(bar) = bar else { return };
                let (pos, max, viewport) = measure(&handle, horizontal);
                if max <= 0.0 || viewport <= 0.0 {
                    shared.thumb.set(None);
                    return;
                }
                // The thumb: as long as the viewport is of the content, at least 48
                let track = viewport;
                let len = (track * viewport / (viewport + max)).max(MIN_THUMB.min(track)).min(track);
                let at = pos / max * (track - len);
                let thickness = bar.thickness;
                let rect = if horizontal {
                    Bounds::new(bounds.origin + gpui::point(px(at), bounds.size.height - px(MARGIN + thickness)), gpui::size(px(len), px(thickness)))
                } else {
                    Bounds::new(bounds.origin + gpui::point(bounds.size.width - px(MARGIN + thickness), px(at)), gpui::size(px(thickness), px(len)))
                };
                let pointer = window.mouse_position();
                let over = bar.interactive && rect.contains(&pointer);
                let dragging = shared.drag.get().is_some();
                // Visible while it scrolls and 600 ms after, then it fades out in 300 ms
                let shown = if bar.thumb_always || over || dragging {
                    1.0
                } else {
                    match active.get().map(|t| t.elapsed().as_millis() as f32) {
                        Some(ms) if ms < 600.0 => 1.0,
                        Some(ms) if ms < 900.0 => 1.0 - (ms - 600.0) / 300.0,
                        _ => 0.0,
                    }
                };
                if active.get().is_some_and(|t| t.elapsed().as_millis() < 900) {
                    window.request_animation_frame();
                }
                shared.thumb.set((shown > 0.0).then_some(rect));
                shared.hover.set(over);
                if bar.track && (bar.thumb_always || shown > 0.0) {
                    let t = if horizontal {
                        Bounds::new(bounds.origin + gpui::point(px(0.0), bounds.size.height - px(MARGIN + thickness)), gpui::size(bounds.size.width, px(thickness)))
                    } else {
                        Bounds::new(bounds.origin + gpui::point(bounds.size.width - px(MARGIN + thickness), px(0.0)), gpui::size(px(thickness), bounds.size.height))
                    };
                    window.paint_quad(gpui::fill(t, alpha(on_surface, if dark { 0.05 } else { 0.03 })));
                }
                if shown > 0.0 {
                    let a = if dragging {
                        if dark { 0.75 } else { 0.6 }
                    } else if bar.track {
                        if dark { 0.65 } else { 0.5 }
                    } else if dark {
                        0.3
                    } else {
                        0.1
                    };
                    let r = bar.radius.min(thickness / 2.0);
                    window.paint_quad(gpui::quad(rect, px(r), alpha(on_surface, a * shown), 0.0, gpui::transparent_black(), gpui::BorderStyle::Solid));
                }
                // Dragging the thumb, and a press on the track that moves a page
                if bar.interactive {
                    let (handle, view, shared) = (handle.clone(), view.clone(), shared.clone());
                    let thumb = rect;
                    window.on_mouse_event({
                        let (handle, view, shared) = (handle.clone(), view.clone(), shared.clone());
                        move |e: &gpui::MouseDownEvent, phase, _window, cx| {
                            if phase != gpui::DispatchPhase::Capture || e.button != gpui::MouseButton::Left || shared.thumb.get().is_none() {
                                return;
                            }
                            if thumb.contains(&e.position) {
                                let p = if horizontal { f32::from(e.position.x) } else { f32::from(e.position.y) };
                                shared.drag.set(Some((p, pos_of(&handle, horizontal))));
                                cx.stop_propagation();
                                view.update(cx, |this, cx| {
                                    if let Some(s) = this.lists.borrow_mut().get_mut(&id) {
                                        s.dragging = true;
                                    }
                                    cx.notify();
                                });
                            }
                        }
                    });
                    window.on_mouse_event(move |e: &gpui::MouseMoveEvent, phase, _window, cx| {
                        if phase != gpui::DispatchPhase::Capture {
                            return;
                        }
                        let Some((from, start)) = shared.drag.get() else { return };
                        if e.pressed_button != Some(gpui::MouseButton::Left) {
                            return;
                        }
                        let p = if horizontal { f32::from(e.position.x) } else { f32::from(e.position.y) };
                        let (_, max, viewport) = measure(&handle, horizontal);
                        let len = (viewport * viewport / (viewport + max)).max(MIN_THUMB.min(viewport)).min(viewport);
                        let room = (viewport - len).max(1.0);
                        set_pos(&handle, horizontal, (start + (p - from) / room * max).clamp(0.0, max));
                        view.update(cx, |_this, cx| cx.notify());
                    });
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        // The press that ends a drag
        let release = {
            let shared = self.lists.borrow().get(&id).map(|s| s.shared.clone());
            let view = cx.entity();
            shared.map(|shared| {
                gpui::canvas(
                    |_, _, _| (),
                    move |_, _, window, _| {
                        window.on_mouse_event(move |e: &gpui::MouseUpEvent, phase, _w, cx| {
                            if phase == gpui::DispatchPhase::Capture && e.button == gpui::MouseButton::Left && shared.drag.take().is_some() {
                                view.update(cx, |this, cx| {
                                    if let Some(s) = this.lists.borrow_mut().get_mut(&id) {
                                        s.dragging = false;
                                        s.user = None;
                                    }
                                    // The end of the drag
                                    let st = this.lists.borrow();
                                    if let (Some(s), Some(c)) = (st.get(&id), this.tree.get(id)) {
                                        if c.has_event("scroll") {
                                            let (pos, max, view) = measure(&s.handle, horizontal);
                                            this.event(
                                                id,
                                                "scroll",
                                                Value::map(vec![
                                                    ("event_type", Value::str("end")),
                                                    ("pixels", Value::F64(pos as f64)),
                                                    ("min_scroll_extent", Value::F64(0.0)),
                                                    ("max_scroll_extent", Value::F64(max as f64)),
                                                    ("viewport_dimension", Value::F64(view as f64)),
                                                ]),
                                            );
                                        }
                                    }
                                    cx.notify();
                                });
                            }
                        });
                    },
                )
                .absolute()
                .size_0()
            })
        };
        let mut d = div().relative().size_full().child(inner);
        d = d.child(overlay);
        if let Some(r) = release {
            d = d.child(r);
        }
        d.into_any_element()
    }

    /// `scroll_to` (`ScrollableControl._invokeMethod`): to `offset` (negative counts from the
    /// end, -1 is the end), by `delta`, or to the child whose `key` is `scroll_key`. It
    /// jumps: `duration` and `curve` are not used.
    pub(super) fn invoke_scroll(&mut self, req: &fletview::message::InvokeRequest, cx: &mut Context<Self>) -> bool {
        if req.name != "scroll_to" {
            return false;
        }
        let id = req.control_id;
        let Some(c) = self.tree.get(id) else { return false };
        let horizontal = (c.ctype == "ListView" && c.get_bool("horizontal") == Some(true)) || c.ctype == "Row";
        let arg = |k: &str| req.args.get(k).filter(|v| !v.is_nil());
        let mut map = self.lists.borrow_mut();
        let Some(st) = map.get_mut(&id) else {
            drop(map);
            self.answer(req, Some("Exception: the control is not scrollable".to_string()));
            return true;
        };
        let handle = st.handle.clone();
        let (pos, max, _) = measure(&handle, horizontal);
        let key = arg("scroll_key").and_then(|k| k.as_str().map(str::to_string).or_else(|| k.as_i64().map(|n| n.to_string())));
        let target = if let Some(key) = key {
            // The child with that key: its leading edge goes to the leading edge of the box
            let kids = self.tree.children(id, "controls");
            let has_gaps = c.get_f64("spacing").unwrap_or(0.0) > 0.0 && c.ctype == "ListView";
            kids.iter().position(|k| self.tree.get(*k).is_some_and(|k| prop_key(k) == Some(key.clone()))).and_then(|i| {
                let b = handle.bounds_for_item(if has_gaps { i * 2 } else { i })?;
                let origin = handle.bounds().origin;
                let edge = if horizontal { f32::from(b.origin.x - origin.x) } else { f32::from(b.origin.y - origin.y) };
                Some((pos + edge).clamp(0.0, max))
            })
        } else if let Some(o) = arg("offset").and_then(Value::as_f64) {
            let o = o as f32;
            Some(if o < 0.0 { (max + o + 1.0).max(0.0) } else { o.min(max.max(o)) })
        } else {
            arg("delta").and_then(Value::as_f64).map(|d| pos + d as f32)
        };
        if let Some(t) = target {
            if max <= 0.0 && t > 0.0 {
                // Not laid out yet: done at the first draw
                st.jump = Some(t);
            } else {
                set_pos(&handle, horizontal, t.clamp(0.0, max));
            }
        }
        drop(map);
        self.answer(req, None);
        cx.notify();
        true
    }

    fn answer(&self, req: &fletview::message::InvokeRequest, error: Option<String>) {
        if let Some(s) = &self.sender {
            let _ = s.invoke_result(req, Value::Nil, error);
        }
    }
}

/// The `ScrollKey` a control was given (`ft.Control(key=ft.ScrollKey("a"))`): its value as text.
/// Other keys do not take part in `scroll_to`.
fn prop_key(c: &Control) -> Option<String> {
    let p = c.get("key")?;
    if p.get("_type").and_then(Prop::as_value).and_then(Value::as_str) != Some("scroll") {
        return None;
    }
    let v = p.get("value").and_then(Prop::as_value)?;
    v.as_str().map(str::to_string).or_else(|| v.as_i64().map(|n| n.to_string()))
}

/// The scroll position of a box, how far it can go, and the size of what it shows
fn measure(h: &ScrollHandle, horizontal: bool) -> (f32, f32, f32) {
    let max = h.max_offset();
    let view = h.bounds().size;
    if horizontal {
        (-f32::from(h.offset().x), f32::from(max.x).max(0.0), f32::from(view.width))
    } else {
        (-f32::from(h.offset().y), f32::from(max.y).max(0.0), f32::from(view.height))
    }
}

fn pos_of(h: &ScrollHandle, horizontal: bool) -> f32 {
    measure(h, horizontal).0
}

fn set_pos(h: &ScrollHandle, horizontal: bool, pos: f32) {
    let mut o = h.offset();
    if horizontal {
        o.x = px(-pos);
    } else {
        o.y = px(-pos);
    }
    h.set_offset(o);
}
