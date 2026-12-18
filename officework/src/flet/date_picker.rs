//! **DatePicker** (docs/design/flet-client.ja.adoc, "段 5 の状態 その 3"; step 5
//! of the Flet client).
//!
//! Flutter's Material 3 `DatePickerDialog` in calendar mode, drawn in the modal
//! layer of `dialog.rs`: the header with the help text and the selected date,
//! the month grid with the buttons for the previous and next month, the year
//! list, and the Cancel and OK buttons. The sizes and colours are those of
//! `date_picker.dart`, `calendar_date_picker.dart` and `_DatePickerDefaultsM3`
//! (`date_picker_theme.dart`) in Flutter 3.44.
//!
//! The picker opens when Python sets `open` (`page.show_dialog`). OK writes
//! `value` and `open: false` to Python's control and sends `change` with the
//! date as a date-time at local midnight (extension type 1, UTC) and then `dismiss`
//! with `false`; Cancel, the barrier and Escape write `open: false` and send
//! `dismiss` with `true`.
//!
//! Not drawn: the input mode (`entry_mode`: the dialog always shows the
//! calendar, and the pencil button does nothing), other locales than English
//! (the real client shows English too while the page has no
//! `locale_configuration`), `selectable_day_predicate`-like options, and the
//! animations (a month, the year list and the dialog change at once).

use super::dialog::{default_barrier, Layer};
use super::*;
use chrono::{Datelike, TimeZone};

/// A calendar date
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) struct Date {
    y: i32,
    m: u32,
    d: u32,
}

/// Days since 1970-01-01 of a civil date (proleptic Gregorian)
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
    }
}

impl Date {
    fn days(self) -> i64 {
        days_from_civil(self.y as i64, self.m as i64, self.d as i64)
    }

    fn from_days(z: i64) -> Date {
        let (y, m, d) = civil_from_days(z);
        Date { y: y as i32, m: m as u32, d: d as u32 }
    }

    /// 0 is Sunday
    fn weekday(self) -> u32 {
        (self.days() + 4).rem_euclid(7) as u32
    }

    fn plus_days(self, n: i64) -> Date {
        Date::from_days(self.days() + n)
    }

    /// The number of the month (year x 12 + month - 1), which orders months
    fn month_index(self) -> i32 {
        self.y * 12 + self.m as i32 - 1
    }
}

fn month_of_index(i: i32) -> (i32, u32) {
    (i.div_euclid(12), i.rem_euclid(12) as u32 + 1)
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const NARROW: [&str; 7] = ["S", "M", "T", "W", "T", "F", "S"];

/// "Thu, Oct 15" (`MaterialLocalizations.formatMediumDate` in English)
fn medium_date(d: Date) -> String {
    format!("{}, {} {}", WEEKDAYS[d.weekday() as usize], &MONTHS[d.m as usize - 1][..3], d.d)
}

/// The date a date-time of the protocol (extension type 1: ISO text in UTC)
/// falls on in the local time zone
fn date_of(v: &Value) -> Option<Date> {
    let (t, text) = v.ext_text()?;
    if t != fletview::msgpack::EXT_DATETIME {
        return None;
    }
    let at = chrono::DateTime::parse_from_rfc3339(&text).ok()?.with_timezone(&chrono::Local).date_naive();
    Some(Date { y: at.year(), m: at.month(), d: at.day() })
}

/// The date-time at local midnight of a date, as the protocol carries it
fn ext_of(d: Date) -> Value {
    let naive = chrono::NaiveDate::from_ymd_opt(d.y, d.m, d.d).map(|n| n.and_hms_opt(0, 0, 0).unwrap());
    let utc = naive.map(|n| match chrono::Local.from_local_datetime(&n).earliest() {
        Some(local) => local.with_timezone(&chrono::Utc),
        None => chrono::Utc.from_utc_datetime(&n),
    });
    let text = utc.map(|u| u.format("%Y-%m-%dT%H:%M:%S.000Z").to_string()).unwrap_or_default();
    Value::Ext(fletview::msgpack::EXT_DATETIME, text.into_bytes())
}

/// What the keyboard can be on
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Part {
    Toggle,
    Prev,
    Next,
    Grid,
    Entry,
    Cancel,
    Ok,
}

/// The picker that is open
pub(super) struct Dp {
    pub id: ControlId,
    selected: Date,
    /// The month shown: year, month
    shown: (i32, u32),
    years: bool,
    focus: Option<Part>,
    /// The day the keyboard is on while the grid has it
    day: Option<Date>,
    /// How far the year list is scrolled, in pixels, and the furthest it may go (set when it is drawn)
    year_offset: std::cell::Cell<f32>,
    year_max: std::cell::Cell<f32>,
}

/// The range and today, read from the control
struct Range3 {
    first: Date,
    last: Date,
    today: Date,
}

fn range_of(c: &Control) -> Range3 {
    let g = |n: &str, dflt: Date| c.get_value(n).and_then(date_of).unwrap_or(dflt);
    let now = chrono::Local::now().date_naive();
    let today = Date { y: now.year(), m: now.month(), d: now.day() };
    Range3 { first: g("first_date", Date { y: 1900, m: 1, d: 1 }), last: g("last_date", Date { y: 2050, m: 1, d: 1 }), today: g("current_date", today) }
}

impl Dp {
    fn new(c: &Control) -> Dp {
        let r = range_of(c);
        let start = c.get_value("value").and_then(date_of).unwrap_or(r.today);
        let selected = start.max(r.first).min(r.last);
        Dp {
            id: c.id,
            selected,
            shown: (selected.y, selected.m),
            years: c.get_str("date_picker_mode") == Some("year"),
            focus: None,
            day: None,
            year_offset: std::cell::Cell::new(0.0),
            year_max: std::cell::Cell::new(0.0),
        }
    }
}

const TILE_PORTRAIT: (f32, f32) = (360.0, 568.0);
const TILE_LANDSCAPE: (f32, f32) = (496.0, 346.0);
const HEADER_LANDSCAPE_W: f32 = 152.0;
const HEADER_PORTRAIT_H: f32 = 120.0;
const SUB_HEADER: f32 = 52.0;
const NAV_BUTTONS: f32 = 108.0;
const ACTIONS_H: f32 = 52.0;
const YEAR_ROW: f32 = 52.0;
const MIN_YEARS: usize = 18;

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

const CHEVRON_LEFT: i64 = 66893;
const CHEVRON_RIGHT: i64 = 66897;
const ARROW_DROP_DOWN: i64 = 65989;
const ARROW_DROP_UP: i64 = 65997;
const EDIT_OUTLINED: i64 = 67911;

impl FletView {
    /// The date picker that is open, if the control is still open
    pub(super) fn open_date_picker(&self) -> Option<(&Control, &Dp)> {
        let dp = self.date_picker.as_ref()?;
        let c = self.tree.get(dp.id).filter(|c| c.get_bool("open") == Some(true))?;
        Some((c, dp))
    }

    /// Keeps the picker's own state in step with the tree: a picker that Python
    /// opened gets a state, one that was closed (by Python, or by a button) loses it
    pub(super) fn sync_dialogs(&mut self) {
        let open = self.tree.controls().filter(|c| c.ctype == "DatePicker" && c.get_bool("open") == Some(true)).map(|c| c.id).max();
        match (open, self.date_picker.as_ref()) {
            (Some(id), Some(dp)) if dp.id == id => {}
            (Some(id), _) => {
                let dp = self.tree.get(id).map(Dp::new);
                if let Some(dp) = &dp {
                    // Opening takes the keyboard away from the page
                    self.focused = None;
                    self.dialog_focus_pending = true;
                    if dp.years {
                        self.year_to_selected(dp);
                    }
                }
                self.date_picker = dp;
            }
            (None, _) => self.date_picker = None,
        }
    }

    /// The year list opens with the row of the year shown near its top
    /// (`_scrollOffsetForYear`: two rows above, and no scrolling when the years
    /// are fewer than 18)
    fn year_to_selected(&self, dp: &Dp) {
        let Some(c) = self.tree.get(dp.id) else { return };
        let r = range_of(c);
        let count = (r.last.y - r.first.y + 1).max(0) as usize;
        let row = (dp.shown.0 - r.first.y).max(0) as usize / 3;
        let offset = if count < MIN_YEARS { 0.0 } else { (row as f32 - 2.0) * YEAR_ROW };
        dp.year_offset.set(offset.max(0.0));
    }

    /// Writes the result and closes: OK gives the date (`change`, then `dismiss` with
    /// `false`), anything else is a dismissal (`dismiss` with `true`)
    pub(super) fn dialog_close(&mut self, id: ControlId, result: Option<Date>, cx: &mut Context<Self>) {
        let mut props = vec![("open", Value::Bool(false))];
        if let Some(d) = result {
            props.insert(0, ("value", ext_of(d)));
        }
        let props = Value::map(props);
        let _ = self.tree.update(id, &props);
        if let Some(s) = &self.sender {
            let _ = s.update_props(id, props);
        }
        // Python's `show_dialog` removes the dialog when `dismiss` arrives, so OK sends it too,
        // with `false` (`true` means the picker was dismissed without choosing a date)
        match result {
            Some(d) => {
                self.event(id, "change", ext_of(d));
                self.event(id, "dismiss", Value::Bool(false));
            }
            None => self.event(id, "dismiss", Value::Bool(true)),
        }
        self.date_picker = None;
        cx.notify();
    }

    /// The barrier, Cancel and Escape
    pub(super) fn dialog_dismiss(&mut self, id: ControlId, cx: &mut Context<Self>) {
        if self.date_picker.as_ref().is_some_and(|d| d.id == id) {
            self.dialog_close(id, None, cx);
        }
    }

    /// The picker in its layer, when one is open
    pub(super) fn date_picker_layer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (c, dp) = self.open_date_picker()?;
        let k = self.scheme();
        let win = self.reported.unwrap_or((800.0, 600.0));
        let landscape = win.0 > win.1;
        let inset = c.get("inset_padding").map(edge_insets).unwrap_or([24.0, 16.0, 24.0, 16.0]);
        let (bw, bh) = if landscape { TILE_LANDSCAPE } else { TILE_PORTRAIT };
        let (dw, dh) = (bw.min(win.0 - inset[1] - inset[3]), bh.min(win.1 - inset[0] - inset[2]));
        let barrier = c.get_str("barrier_color").and_then(|s| color(s, k)).unwrap_or_else(default_barrier);
        let layer = Layer { barrier, inset, dismissible: c.get_bool("modal") != Some(true), id: c.id };

        let r = range_of(c);
        let id = c.id;
        let on_variant = gpui::rgb(k.on_surface_variant);
        let dark = k.surface == DARK.surface;
        let help = c.get_str("help_text").unwrap_or("Select date").to_string();
        let cancel = c.get_str("cancel_text").unwrap_or("Cancel").to_string();
        let confirm = c.get_str("confirm_text").unwrap_or("OK").to_string();

        // The picker's width and height (the area for the month and the year list)
        let (picker_w, avail_h) = if landscape { (dw - HEADER_LANDSCAPE_W, dh - ACTIONS_H) } else { (dw, dh - HEADER_PORTRAIT_H - ACTIONS_H) };
        let max_h = SUB_HEADER + if landscape { 42.0 * 7.0 } else { 48.0 * 7.0 };
        let picker_h = avail_h.min(max_h);

        // Header
        let title_text = medium_date(dp.selected);
        let help_el = div().h(px(20.0)).line_height(px(20.0)).text_size(px(14.0)).font_weight(FontWeight::MEDIUM).text_color(on_variant).whitespace_nowrap().overflow_hidden().child(SharedString::from(help));
        let title_el = |lines: usize| {
            let t = div().text_size(px(32.0)).line_height(px(40.0)).text_color(on_variant).child(SharedString::from(title_text.clone()));
            t.line_clamp(lines)
        };
        let entry = self.dp_icon_button(id, "dpe", EDIT_OUTLINED, on_variant, dp.focus == Some(Part::Entry), dark, cx, |_this, _cx| {});
        let header = if landscape {
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .w(px(HEADER_LANDSCAPE_W))
                .h_full()
                .pt(px(16.0))
                .child(div().px(px(16.0)).child(help_el))
                .child(div().h(px(16.0)).flex_shrink_0())
                .child(div().flex_1().min_h_0().px(px(16.0)).child(title_el(2)))
                .child(div().pl(px(8.0)).pr(px(4.0)).pb(px(6.0)).child(entry))
        } else {
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .w_full()
                .h(px(HEADER_PORTRAIT_H))
                .pl(px(24.0))
                .pr(px(12.0))
                .pb(px(12.0))
                .child(div().h(px(16.0)).flex_shrink_0())
                .child(help_el)
                .child(div().flex_1().min_h_0().max_h(px(38.0)).flex_shrink(1.0))
                .child(div().flex().flex_row().items_center().child(div().flex_1().min_w_0().child(title_el(1))).child(entry))
        };

        // The picker
        let picker = if dp.years { self.year_picker(c, dp, &r, picker_w, picker_h, dark, cx) } else { self.month_picker(c, dp, &r, picker_w, picker_h, landscape, dark, cx) };

        // Cancel and OK
        let actions = div()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .justify_end()
            .h(px(ACTIONS_H))
            .px(px(8.0))
            .gap(px(8.0))
            .child(self.dp_text_button(id, "dpc", cancel, dp.focus == Some(Part::Cancel), cx, move |this, cx| this.dialog_dismiss(id, cx)))
            .child(self.dp_text_button(id, "dpo", confirm, dp.focus == Some(Part::Ok), cx, move |this, cx| this.dp_ok(id, cx)));

        let line = |vertical: bool| {
            // A 1px line in outline-variant on the first pixel of the part after it
            let ink = gpui::rgb(k.outline_variant);
            if vertical {
                div().absolute().top_0().left_0().w(px(1.0)).h_full().bg(ink)
            } else {
                div().absolute().top(px(HEADER_PORTRAIT_H)).left_0().h(px(1.0)).w_full().bg(ink)
            }
        };
        let body = if landscape {
            div().flex().flex_row().size_full().child(header).child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(line(true))
                    .child(div().h(px(picker_h)).flex_shrink_0().child(picker))
                    .child(div().flex_1())
                    .child(actions),
            )
        } else {
            div()
                .relative()
                .flex()
                .flex_col()
                .size_full()
                .child(header)
                .child(line(false))
                .child(div().h(px(picker_h)).flex_shrink_0().child(picker))
                .child(div().flex_1())
                .child(actions)
        };
        let dialog = div().w(px(dw)).h(px(dh)).rounded(px(28.0)).bg(gpui::rgb(k.surface_container_high)).text_color(gpui::rgb(k.on_surface)).child(body);
        Some(self.dialog_layer(layer, dialog.into_any_element(), cx))
    }

    /// OK: the date chosen is the result
    fn dp_ok(&mut self, id: ControlId, cx: &mut Context<Self>) {
        let Some(sel) = self.date_picker.as_ref().filter(|d| d.id == id).map(|d| d.selected) else { return };
        self.dialog_close(id, Some(sel), cx);
    }

    /// A TextButton (Material 3 at the desktop's density: 32 high, 56 wide at
    /// least, 12 either side, a stadium; the label is 14, medium, in primary;
    /// the pointer lays primary at 8% over it, the keyboard at 10%)
    fn dp_text_button(&self, id: ControlId, tag: &str, label: String, focused: bool, cx: &mut Context<Self>, on: impl Fn(&mut FletView, &mut Context<FletView>) + 'static) -> AnyElement {
        let k = self.scheme();
        let primary = gpui::rgb(k.primary);
        let mut d = div()
            .id(name(tag, id))
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .h(px(32.0))
            .min_w(px(56.0))
            .px(px(12.0))
            .rounded_full()
            .text_size(px(14.0))
            .line_height(px(20.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(primary)
            .whitespace_nowrap()
            .cursor_pointer()
            .hover(move |s| s.bg(alpha(primary, 0.08)))
            .active(move |s| s.bg(alpha(primary, 0.10)))
            .on_click(cx.listener(move |this, _ev, _window, cx| {
                cx.stop_propagation();
                on(this, cx);
            }));
        if focused {
            d = d.bg(alpha(primary, 0.10));
        }
        d.child(SharedString::from(label)).into_any_element()
    }

    /// An IconButton (a 40 circle at the desktop's density, a 24 glyph)
    fn dp_icon_button(
        &self,
        id: ControlId,
        tag: &str,
        code: i64,
        ink: gpui::Rgba,
        focused: bool,
        _dark: bool,
        cx: &mut Context<Self>,
        on: impl Fn(&mut FletView, &mut Context<FletView>) + 'static,
    ) -> AnyElement {
        // The overlay is the button's own colour, opaque, at 8% (10% pressed or with the keyboard)
        let tint = gpui::Rgba { a: 1.0, ..ink };
        let mut d = div()
            .id(name(tag, id))
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .size(px(40.0))
            .rounded_full()
            .cursor_pointer()
            .hover(move |s| s.bg(alpha(tint, 0.08)))
            .active(move |s| s.bg(alpha(tint, 0.10)))
            .on_click(cx.listener(move |this, _ev, _window, cx| {
                cx.stop_propagation();
                on(this, cx);
            }));
        if focused {
            d = d.bg(alpha(tint, 0.10));
        }
        d.child(glyph(code, 24.0, ink)).into_any_element()
    }

    /// The title button (the month and the year, with the arrow) and the two
    /// buttons for the previous and the next month
    fn sub_header(&self, dp: &Dp, r: &Range3, picker_w: f32, dark: bool, cx: &mut Context<Self>) -> AnyElement {
        let k = self.scheme();
        let id = dp.id;
        let soft = alpha(gpui::rgb(k.on_surface), 0.60);
        let title = if dp.years { format!("{}", dp.shown.0) } else { format!("{} {}", MONTHS[dp.shown.1 as usize - 1], dp.shown.0) };
        let _ = title;
        let title = format!("{} {}", MONTHS[dp.shown.1 as usize - 1], dp.shown.0);
        let hover = if dark { gpui::rgb(0xFFFFFF) } else { gpui::rgb(0x000000) };
        let toggle_w = picker_w - 20.0 - if dp.years { 0.0 } else { NAV_BUTTONS };
        let mut toggle = div()
            .id(name("dpt", id))
            .flex()
            .flex_row()
            .items_center()
            .flex_shrink_0()
            .w(px(toggle_w))
            .h(px(SUB_HEADER))
            .px(px(8.0))
            .gap(px(0.0))
            .cursor_pointer()
            .hover(move |s| s.bg(alpha(hover, 0.04)))
            .on_click(cx.listener(move |this, _ev, _window, cx| {
                cx.stop_propagation();
                this.dp_toggle_years(id, cx);
            }));
        if dp.focus == Some(Part::Toggle) {
            toggle = toggle.bg(alpha(hover, 0.12));
        }
        toggle = toggle
            .child(div().text_size(px(14.0)).line_height(px(20.0)).font_weight(FontWeight::MEDIUM).text_color(soft).whitespace_nowrap().overflow_hidden().child(SharedString::from(title)))
            .child(glyph(if dp.years { ARROW_DROP_UP } else { ARROW_DROP_DOWN }, 24.0, soft));
        let mut row = div().flex().flex_row().items_center().flex_shrink_0().h(px(SUB_HEADER)).pl(px(16.0)).pr(px(4.0)).child(toggle);
        if !dp.years {
            let first_month = r.first.month_index();
            let last_month = r.last.month_index();
            let shown = dp.shown.0 * 12 + dp.shown.1 as i32 - 1;
            let nav = |tag: &'static str, code: i64, enabled: bool, focused: bool, delta: i32, cx: &mut Context<Self>| -> AnyElement {
                if enabled {
                    self.dp_icon_button(id, tag, code, soft, focused, dark, cx, move |this, cx| this.dp_move_month(id, delta, cx))
                } else {
                    // Disabled: on-surface at 38%
                    div().flex().flex_shrink_0().items_center().justify_center().size(px(40.0)).child(glyph(code, 24.0, alpha(gpui::rgb(k.on_surface), 0.38))).into_any_element()
                }
            };
            row = row.child(div().flex_1()).child(nav("dpp", CHEVRON_LEFT, shown > first_month, dp.focus == Some(Part::Prev), -1, cx)).child(nav(
                "dpn",
                CHEVRON_RIGHT,
                shown < last_month,
                dp.focus == Some(Part::Next),
                1,
                cx,
            ));
        }
        row.into_any_element()
    }

    /// The month grid: the weekdays, then the days, Sunday first
    #[allow(clippy::too_many_arguments)]
    fn month_picker(&self, c: &Control, dp: &Dp, r: &Range3, picker_w: f32, picker_h: f32, landscape: bool, dark: bool, cx: &mut Context<Self>) -> AnyElement {
        let k = self.scheme();
        let id = c.id;
        let hpad = if landscape { 8.0 } else { 12.0 };
        let grid_h = picker_h - SUB_HEADER;
        let row_h = (if landscape { 42.0f32 } else { 48.0 }).min(grid_h / 7.0);
        let tile_w = (picker_w - 2.0 * hpad) / 7.0;
        // Material 3 pads the day by 4 in portrait only
        let inner = row_h.min(tile_w) - if landscape { 0.0 } else { 8.0 };
        let (year, month) = dp.shown;
        let first = Date { y: year, m: month, d: 1 };
        let offset = first.weekday() as usize;
        let n = days_in_month(year, month) as usize;
        let on_surface = gpui::rgb(k.on_surface);
        let on_variant = gpui::rgb(k.on_surface_variant);
        let text = |d: gpui::Div| d.text_size(px(16.0)).line_height(px(24.0));

        let mut rows: Vec<AnyElement> = Vec::new();
        let head = (0..7).map(|i| div().w(px(tile_w)).h(px(row_h)).flex().items_center().justify_center().child(text(div()).text_color(on_surface).child(NARROW[i])).into_any_element());
        rows.push(div().flex().flex_row().flex_shrink_0().children(head).into_any_element());
        let weeks = (offset + n).div_ceil(7);
        for w in 0..weeks {
            let cells = (0..7).map(|col| {
                let at = w * 7 + col;
                if at < offset || at >= offset + n {
                    return div().w(px(tile_w)).h(px(row_h)).flex_shrink_0().into_any_element();
                }
                let day = Date { y: year, m: month, d: (at - offset + 1) as u32 };
                let disabled = day < r.first || day > r.last;
                let selected = day == dp.selected;
                let today = day == r.today;
                let keyboard = dp.focus == Some(Part::Grid) && dp.day == Some(day);
                let (fg, bg) = if selected {
                    (gpui::rgb(k.on_primary), Some(gpui::rgb(k.primary)))
                } else if disabled {
                    (alpha(on_surface, 0.38), None)
                } else if today {
                    (gpui::rgb(k.primary), None)
                } else {
                    (on_surface, None)
                };
                let tint = if selected { gpui::rgb(k.on_primary) } else { on_variant };
                let fg = if today && disabled && !selected { alpha(gpui::rgb(k.primary), 0.38) } else { fg };
                let mut deco = div().size(px(inner)).rounded_full().flex().items_center().justify_center().text_color(fg);
                if let Some(bg) = bg {
                    deco = deco.bg(bg);
                }
                // Today has a ring, unless it is the chosen day (the ring is not seen then)
                if today && !selected {
                    deco = deco.border_1().border_color(fg);
                }
                let group = name("dpdg", id);
                let mut cell = div()
                    .id(("dpd", (day.d + day.m * 40) as usize))
                    .group(group.clone())
                    .relative()
                    .w(px(tile_w))
                    .h(px(row_h))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center();
                if !disabled {
                    // The overlay is a circle as wide as the tile is high (InkResponse with a circle border)
                    cell = cell
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _ev, _window, cx| {
                            cx.stop_propagation();
                            this.dp_pick_day(id, day, cx);
                        }));
                }
                // The decoration is drawn under the overlay in Flutter; the overlay here is a
                // translucent layer, so it goes after the decoration
                cell.child(deco.child(SharedString::from(day.d.to_string()))).child(if disabled {
                    div().into_any_element()
                } else {
                    let ring = row_h.min(tile_w);
                    let level = if keyboard { 0.10 } else { 0.0 };
                    div()
                        .absolute()
                        .size(px(ring))
                        .rounded_full()
                        .bg(alpha(tint, level))
                        .hover(move |s| s.bg(alpha(tint, 0.08)))
                        .into_any_element()
                }).into_any_element()
            });
            rows.push(div().flex().flex_row().flex_shrink_0().children(cells).into_any_element());
        }
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(self.sub_header(dp, r, picker_w, dark, cx))
            .child(div().flex().flex_col().px(px(hpad)).children(rows))
            .into_any_element()
    }

    /// The year list: three years in a row, 52 high, between two dividers; the
    /// years outside the range are drawn dimmed, and a list of fewer than 18
    /// years is filled up with them
    #[allow(clippy::too_many_arguments)]
    fn year_picker(&self, c: &Control, dp: &Dp, r: &Range3, picker_w: f32, picker_h: f32, dark: bool, cx: &mut Context<Self>) -> AnyElement {
        let k = self.scheme();
        let id = c.id;
        let count = (r.last.y - r.first.y + 1).max(0) as usize;
        let total = count.max(MIN_YEARS);
        let offset = if count < MIN_YEARS { ((MIN_YEARS - count) / 2) as i32 } else { 0 };
        let grid_w = picker_w - 32.0;
        let tile_w = ((grid_w - 16.0) / 3.0).max(0.0);
        let line = || {
            // A Divider: 16 high with a 1px line at 7.5, half on each of two rows
            let ink = alpha(gpui::rgb(k.outline_variant), 0.5);
            div().h(px(16.0)).w_full().flex_shrink_0().flex().flex_col().child(div().h(px(7.0))).child(div().h(px(2.0)).bg(ink))
        };
        let on_variant = gpui::rgb(k.on_surface_variant);
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut i = 0;
        while i < total {
            let tiles = (i..(i + 3).min(total)).map(|idx| {
                let year = r.first.y + idx as i32 - offset;
                let selected = year == dp.shown.0;
                let current = year == r.today.y;
                let disabled = year < r.first.y || year > r.last.y;
                let (fg, bg) = if selected {
                    (gpui::rgb(k.on_primary), Some(gpui::rgb(k.primary)))
                } else if current {
                    (if disabled { alpha(gpui::rgb(k.primary), 0.38) } else { gpui::rgb(k.primary) }, None)
                } else if disabled {
                    (alpha(on_variant, 0.38), None)
                } else {
                    (on_variant, None)
                };
                let tint = if selected { gpui::rgb(k.on_primary) } else { on_variant };
                let mut pill = div().w(px(72.0)).h(px(36.0)).rounded_full().flex().items_center().justify_center().text_size(px(16.0)).line_height(px(24.0)).text_color(fg);
                if let Some(bg) = bg {
                    pill = pill.bg(bg);
                }
                // The year that is today has a ring, unless it is the chosen one (the ring is not seen then)
                if current && !selected {
                    pill = pill.border_1().border_color(fg);
                }
                let mut tile = div().id(("dpy", year as usize)).relative().w(px(tile_w)).h(px(YEAR_ROW)).flex_shrink_0().flex().items_center().justify_center();
                if !disabled {
                    tile = tile.cursor_pointer().on_click(cx.listener(move |this, _ev, _window, cx| {
                        cx.stop_propagation();
                        this.dp_pick_year(id, year, cx);
                    }));
                }
                let overlay = if disabled {
                    div().into_any_element()
                } else {
                    div().absolute().top_0().left_0().size_full().hover(move |s| s.bg(alpha(tint, 0.08))).into_any_element()
                };
                tile.child(pill.child(SharedString::from(year.to_string()))).child(overlay).into_any_element()
            });
            rows.push(div().flex().flex_row().flex_shrink_0().gap(px(8.0)).children(tiles).into_any_element());
            i += 3;
        }
        // The list is scrolled by hand: a turn of the wheel is 53.33 pixels in Flutter on Linux
        let content = (total.div_ceil(3)) as f32 * YEAR_ROW;
        let viewport = (picker_h - SUB_HEADER - 32.0).max(0.0);
        dp.year_max.set((content - viewport).max(0.0));
        let at = dp.year_offset.get().clamp(0.0, dp.year_max.get());
        let list = div()
            .id(name("dpyl", id))
            .flex_1()
            .min_h_0()
            .px(px(16.0))
            .overflow_hidden()
            .on_scroll_wheel(cx.listener(move |this, ev: &gpui::ScrollWheelEvent, _window, cx| {
                cx.stop_propagation();
                // gpui reports one turn of the wheel as 3 lines on Linux; a touchpad gives pixels
                let px_moved = match ev.delta {
                    gpui::ScrollDelta::Lines(p) => p.y * 53.333 / 3.0,
                    gpui::ScrollDelta::Pixels(p) => f32::from(p.y),
                };
                if let Some(dp) = this.date_picker.as_ref().filter(|d| d.id == id) {
                    dp.year_offset.set((dp.year_offset.get() - px_moved).clamp(0.0, dp.year_max.get()));
                }
                cx.notify();
            }))
            .child(div().relative().top(px(-at)).flex().flex_col().children(rows));
        let _ = (picker_h, dark);
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(self.sub_header(dp, r, picker_w, dark, cx))
            .child(div().flex().flex_col().flex_1().min_h_0().child(line()).child(list).child(line()))
            .into_any_element()
    }

    /// The title button: months or years
    fn dp_toggle_years(&mut self, id: ControlId, cx: &mut Context<Self>) {
        let Some(dp) = self.date_picker.as_mut().filter(|d| d.id == id) else { return };
        dp.years = !dp.years;
        dp.focus = None;
        if dp.years {
            if let Some(dp) = self.date_picker.as_ref() {
                self.year_to_selected(dp);
            }
        }
        cx.notify();
    }

    /// The buttons for the previous and the next month (`delta` -1 or 1)
    fn dp_move_month(&mut self, id: ControlId, delta: i32, cx: &mut Context<Self>) {
        let Some(c) = self.tree.get(id) else { return };
        let r = range_of(c);
        let Some(dp) = self.date_picker.as_mut().filter(|d| d.id == id) else { return };
        let now = dp.shown.0 * 12 + dp.shown.1 as i32 - 1;
        let to = (now + delta).clamp(r.first.month_index(), r.last.month_index());
        dp.shown = month_of_index(to);
        dp.focus = None;
        cx.notify();
    }

    /// A day is chosen: it is the selected date (and the month shown)
    fn dp_pick_day(&mut self, id: ControlId, day: Date, cx: &mut Context<Self>) {
        let Some(dp) = self.date_picker.as_mut().filter(|d| d.id == id) else { return };
        dp.selected = day;
        dp.focus = None;
        cx.notify();
    }

    /// A year is chosen (`_handleYearChanged`): the month shown is that year's,
    /// the selected date moves to it with its day of the month kept where it can
    /// be, within the range, and the grid of days comes back
    fn dp_pick_year(&mut self, id: ControlId, year: i32, cx: &mut Context<Self>) {
        let Some(c) = self.tree.get(id) else { return };
        let r = range_of(c);
        let Some(dp) = self.date_picker.as_mut().filter(|d| d.id == id) else { return };
        let mut month = dp.shown.1;
        // The month of the first or the last date when the year is that of one
        if (year, month) < (r.first.y, r.first.m) {
            month = r.first.m;
        } else if (Date { y: year, m: month, d: 1 }) > r.last {
            month = r.last.m;
        }
        let day = dp.selected.d.min(days_in_month(year, month));
        let value = Date { y: year, m: month, d: day }.max(r.first).min(r.last);
        dp.years = false;
        dp.shown = (value.y, value.m);
        dp.selected = value;
        dp.focus = None;
        cx.notify();
    }

    /// The keys of the picker that is open: Escape dismisses, Tab moves between
    /// the buttons and the grid, Enter and Space press the one the keyboard is
    /// on, the arrows move among the days. True when the key was used.
    pub(super) fn dialog_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.date_picker.as_ref().map(|d| d.id) else { return false };
        let k = &ev.keystroke;
        if k.modifiers.control || k.modifiers.alt || k.modifiers.platform {
            return true;
        }
        match k.key.as_str() {
            // A modal picker does not close on Escape either (measured)
            "escape" => {
                if self.tree.get(id).is_some_and(|c| c.get_bool("modal") != Some(true)) {
                    self.dialog_dismiss(id, cx)
                }
            }
            "tab" => self.dp_tab(k.modifiers.shift, cx),
            "enter" | "space" => self.dp_press(cx),
            "left" | "right" | "up" | "down" => self.dp_arrow(k.key.as_str(), cx),
            _ => return true,
        }
        true
    }

    /// The parts the keyboard visits, in the order Flutter's reading-order
    /// traversal gives (measured on the real client): the title button, the
    /// month buttons, the grid, the entry button, Cancel, OK
    fn dp_order(&self) -> Vec<Part> {
        let Some((c, dp)) = self.open_date_picker() else { return Vec::new() };
        let r = range_of(c);
        let shown = dp.shown.0 * 12 + dp.shown.1 as i32 - 1;
        let mut v = vec![Part::Toggle];
        if !dp.years {
            if shown > r.first.month_index() {
                v.push(Part::Prev);
            }
            if shown < r.last.month_index() {
                v.push(Part::Next);
            }
            v.push(Part::Grid);
        }
        v.extend([Part::Entry, Part::Cancel, Part::Ok]);
        v
    }

    fn dp_tab(&mut self, back: bool, cx: &mut Context<Self>) {
        let order = self.dp_order();
        let Some(dp) = self.date_picker.as_mut() else { return };
        let at = dp.focus.and_then(|f| order.iter().position(|p| *p == f));
        let to = match (at, back) {
            (Some(i), false) => order[(i + 1) % order.len()],
            (Some(i), true) => order[(i + order.len() - 1) % order.len()],
            (None, false) => order[0],
            (None, true) => order[order.len() - 1],
        };
        dp.focus = Some(to);
        if to == Part::Grid {
            // The day the grid starts on: the selected one when it is in the month shown
            let sel = dp.selected;
            let first = Date { y: dp.shown.0, m: dp.shown.1, d: 1 };
            dp.day = Some(if (sel.y, sel.m) == dp.shown { sel } else { first });
        }
        cx.notify();
    }

    fn dp_press(&mut self, cx: &mut Context<Self>) {
        let Some((id, focus, day)) = self.date_picker.as_ref().map(|d| (d.id, d.focus, d.day)) else { return };
        match focus {
            Some(Part::Toggle) => self.dp_toggle_years(id, cx),
            Some(Part::Prev) => self.dp_move_month(id, -1, cx),
            Some(Part::Next) => self.dp_move_month(id, 1, cx),
            Some(Part::Grid) => {
                if let (Some(day), Some(c)) = (day, self.tree.get(id)) {
                    let r = range_of(c);
                    if day >= r.first && day <= r.last {
                        self.dp_pick_day(id, day, cx);
                        if let Some(dp) = self.date_picker.as_mut() {
                            dp.focus = Some(Part::Grid);
                        }
                    }
                }
            }
            Some(Part::Cancel) => self.dialog_dismiss(id, cx),
            Some(Part::Ok) => self.dp_ok(id, cx),
            Some(Part::Entry) | None => {}
        }
    }

    /// An arrow key while the grid has the keyboard: a day or a week on, within
    /// the range (the month shown follows)
    fn dp_arrow(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(id) = self.date_picker.as_ref().map(|d| d.id) else { return };
        let Some(c) = self.tree.get(id) else { return };
        let r = range_of(c);
        let Some(dp) = self.date_picker.as_mut() else { return };
        if dp.focus != Some(Part::Grid) {
            return;
        }
        let Some(day) = dp.day else { return };
        let step = match key {
            "left" => -1,
            "right" => 1,
            "up" => -7,
            _ => 7,
        };
        let next = day.plus_days(step);
        if next >= r.first && next <= r.last {
            dp.day = Some(next);
            dp.shown = (next.y, next.m);
        }
        cx.notify();
    }
}
