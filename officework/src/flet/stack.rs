//! **Stack, GestureDetector and KeyboardListener** (`stack.dart`,
//! `gesture_detector.dart` and `keyboard_listener.dart` in the Dart client).
//!
//! Stack: the children lie over one another, the last on top. A child with
//! `left`, `top`, `right` or `bottom` is placed by them (Flutter's Positioned);
//! the others sit at the top left and give the Stack its size when it has no
//! `width` and `height` of its own. The children of one Stack share the cell of
//! a one-cell grid, which sizes it by the largest of them. `clip_behavior` other
//! than `none` clips the children to the Stack. `alignment` and `fit` are not
//! used.
//!
//! GestureDetector sends `tap_down`, `tap_up`, `tap` and `double_tap` for the
//! left button and `secondary_tap_down` for the right one, with the position of
//! the pointer in the control (`l`) and in the window (`g`).
//!
//! KeyboardListener sends `key_down` and `key_up` with the name of the key
//! (Flutter's `keyLabel`) for the keys pressed while the keyboard is inside its
//! content. Shift is sent as its own key, as Flutter does (the key event has no
//! modifiers). Tab and Escape are taken by the listener, so the window does not
//! move the keyboard on Tab.

use std::cell::Cell;
use std::rc::Rc;

use super::*;
use gpui::{Pixels, Point};

/// The name Flutter's `keyLabel` gives a key, from gpui's name for it
fn key_label(key: &str) -> String {
    match key {
        "escape" => "Escape",
        "tab" => "Tab",
        "enter" => "Enter",
        "backspace" => "Backspace",
        "delete" => "Delete",
        "space" => " ",
        "up" => "Arrow Up",
        "down" => "Arrow Down",
        "left" => "Arrow Left",
        "right" => "Arrow Right",
        "home" => "Home",
        "end" => "End",
        "pageup" => "Page Up",
        "pagedown" => "Page Down",
        k if k.chars().count() == 1 => return k.to_uppercase(),
        k => return k.to_string(),
    }
    .to_string()
}

fn xy(p: Point<Pixels>) -> Value {
    Value::map(vec![("x", Value::F64(f64::from(p.x))), ("y", Value::F64(f64::from(p.y)))])
}

impl FletView {
    /// A Stack: see the module comment
    pub(super) fn stack(&self, c: &Control, cx: &mut Context<Self>) -> AnyElement {
        let mut d = div().id(name("stack", c.id)).relative().grid().grid_cols(1).grid_rows(1).size_full();
        if c.get_str("clip_behavior") != Some("none") {
            d = d.overflow_hidden();
        }
        for id in self.tree.children(c.id, "controls") {
            let Some(child) = self.tree.get(id) else { continue };
            let side = |key: &str| child.get_f64(key).map(|v| v as f32);
            let (left, top, right, bottom) = (side("left"), side("top"), side("right"), side("bottom"));
            if left.is_none() && top.is_none() && right.is_none() && bottom.is_none() {
                // At the top left, in the cell all such children share
                let el = self.element(id, Parent::Box(true, true), cx);
                d = d.child(div().flex().flex_col().items_start().col_start(1).row_start(1).child(el));
                continue;
            }
            // A positioned child is bounded on an axis where both its sides are set
            let bounded_w = (left.is_some() && right.is_some()) || child.get_f64("width").is_some();
            let bounded_h = (top.is_some() && bottom.is_some()) || child.get_f64("height").is_some();
            let el = self.element(id, Parent::Box(bounded_w, bounded_h), cx);
            let mut slot = div().absolute().flex().flex_col();
            if let Some(v) = left {
                slot = slot.left(px(v));
            }
            if let Some(v) = top {
                slot = slot.top(px(v));
            }
            if let Some(v) = right {
                slot = slot.right(px(v));
            }
            if let Some(v) = bottom {
                slot = slot.bottom(px(v));
            }
            d = d.child(slot.child(el));
        }
        d.into_any_element()
    }

    /// Where the control `id` was last drawn in the window: a mouse position
    /// minus it is the position in the control
    fn origin_of(&self, id: ControlId) -> Rc<Cell<Point<Pixels>>> {
        self.origins.borrow_mut().entry(id).or_default().clone()
    }

    /// GestureDetector: the content, with the pointer events Python asked for
    pub(super) fn gesture(&self, c: &Control, parent: Parent, cx: &mut Context<Self>) -> AnyElement {
        let id = c.id;
        let origin = self.origin_of(id);
        let record = origin.clone();
        let mut d = div().id(name("gesture", id)).relative().flex().flex_col();
        // An element that notes where the control is, for the local position
        d = d.child(gpui::canvas(|_, _, _| (), move |b, _, _, _| record.set(b.origin)).absolute().size_full());
        let data = move |at: Point<Pixels>, origin: &Cell<Point<Pixels>>, kind: &str| {
            Value::map(vec![("k", Value::str(kind)), ("l", xy(at - origin.get())), ("g", xy(at))])
        };
        if c.has_event("tap_down") || c.has_event("tap") || c.has_event("double_tap") {
            let o = origin.clone();
            d = d.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _w, _cx| {
                    this.event(id, "tap_down", data(ev.position, &o, "mouse"));
                    if ev.click_count == 2 {
                        this.event(id, "double_tap", Value::Nil);
                    }
                }),
            );
        }
        if c.has_event("tap_up") || c.has_event("tap") {
            let o = origin.clone();
            d = d.on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(move |this, ev: &gpui::MouseUpEvent, _w, _cx| {
                    this.event(id, "tap_up", data(ev.position, &o, "mouse"));
                    this.event(id, "tap", Value::Nil);
                }),
            );
        }
        if c.has_event("secondary_tap_down") || c.has_event("secondary_tap") {
            let o = origin.clone();
            d = d.on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _w, _cx| {
                    this.event(id, "secondary_tap_down", data(ev.position, &o, "mouse"));
                    this.event(id, "secondary_tap", Value::Nil);
                }),
            );
        }
        if let Some(content) = self.tree.child(id, "content") {
            d = d.child(self.element(content, parent, cx));
        }
        d.into_any_element()
    }

    /// KeyboardListener: the content, with the keys typed inside it sent to Python
    pub(super) fn key_listener(&self, c: &Control, parent: Parent, cx: &mut Context<Self>) -> AnyElement {
        let id = c.id;
        let mut d = div().id(name("keys", id)).flex().flex_col();
        d = d
            .on_modifiers_changed(cx.listener(move |this, ev: &gpui::ModifiersChangedEvent, _w, _cx| this.shift_changed(id, ev.modifiers.shift)))
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, _w, cx| {
                this.shift_changed(id, ev.keystroke.modifiers.shift);
                this.event(id, "key_down", Value::map(vec![("key", Value::str(&key_label(&ev.keystroke.key)))]));
                // The window would move the keyboard on Tab
                if matches!(ev.keystroke.key.as_str(), "tab" | "escape") {
                    cx.stop_propagation();
                }
            }))
            .on_key_up(cx.listener(move |this, ev: &gpui::KeyUpEvent, _w, _cx| {
                this.event(id, "key_up", Value::map(vec![("key", Value::str(&key_label(&ev.keystroke.key)))]));
            }));
        if let Some(content) = self.tree.child(id, "content") {
            d = d.child(self.element(content, parent, cx));
        }
        d.into_any_element()
    }

    /// Sends Shift as a key of its own when it goes down or up
    fn shift_changed(&self, id: ControlId, down: bool) {
        if self.shift_sent.replace(down) != down {
            let ev = if down { "key_down" } else { "key_up" };
            self.event(id, ev, Value::map(vec![("key", Value::str("Shift Left"))]));
        }
    }
}

impl FletView {
    /// `FilePicker.pick_files` (a service of the page): the system's file dialog,
    /// run on a thread of its own so that the window keeps drawing; the answer
    /// goes to Python when the dialog closes. The dialog's `file_type`,
    /// `allowed_extensions`, `initial_directory`, `dialog_title` and
    /// `allow_multiple` are used; file contents (`with_data`) are not sent.
    pub(super) fn invoke_picker(&mut self, req: &fletview::message::InvokeRequest) -> bool {
        if self.tree.get(req.control_id).is_none_or(|c| c.ctype != "FilePicker") {
            return false;
        }
        let Some(sender) = self.sender.clone() else { return true };
        if req.name != "pick_files" {
            let _ = sender.invoke_result(req, Value::Nil, Some(format!("Exception: Unknown FilePicker method: {}", req.name)));
            return true;
        }
        let arg = |key: &str| -> Option<Value> {
            match &req.args {
                Value::Map(m) => m.iter().find(|(k, _)| k.as_str() == Some(key)).map(|(_, v)| v.clone()),
                _ => None,
            }
        };
        let title = arg("dialog_title").and_then(|v| v.as_str().map(str::to_string));
        let folder = arg("initial_directory").and_then(|v| v.as_str().map(str::to_string));
        let multiple = arg("allow_multiple").and_then(|v| v.as_bool()) == Some(true);
        let kind = arg("file_type").and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
        let extensions: Vec<String> = match arg("allowed_extensions") {
            Some(Value::Array(a)) => a.iter().filter_map(|v| v.as_str().map(|s| s.trim_start_matches('.').to_string())).collect(),
            _ => Vec::new(),
        };
        let req = req.clone();
        std::thread::spawn(move || {
            let mut d = rfd::FileDialog::new();
            if let Some(t) = &title {
                d = d.set_title(t);
            }
            if let Some(f) = &folder {
                d = d.set_directory(f);
            }
            let wanted: Vec<&str> = match kind.as_str() {
                "custom" if !extensions.is_empty() => extensions.iter().map(String::as_str).collect(),
                "image" | "media" => vec!["png", "jpg", "jpeg", "gif", "bmp", "webp"],
                "audio" => vec!["mp3", "wav", "ogg", "flac", "m4a"],
                "video" => vec!["mp4", "mov", "avi", "mkv", "webm"],
                _ => Vec::new(),
            };
            if !wanted.is_empty() {
                d = d.add_filter("files", &wanted);
            }
            let picked: Vec<std::path::PathBuf> = if multiple { d.pick_files().unwrap_or_default() } else { d.pick_file().into_iter().collect() };
            let files = picked
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    Value::map(vec![
                        ("id", Value::Int(i as i64 + 1)),
                        ("name", Value::str(&p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())),
                        ("size", Value::Int(std::fs::metadata(p).map(|m| m.len() as i64).unwrap_or(0))),
                        ("path", Value::str(&p.to_string_lossy())),
                    ])
                })
                .collect();
            let _ = sender.invoke_result(&req, Value::Array(files), None);
        });
        true
    }
}
