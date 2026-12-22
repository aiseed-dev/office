//! Euro-Office's Series window (Home > Fill > Series, `FillSeriesDialog.js`): the cells of the
//! selection get a linear, growth or date series, or a trend, or are filled as the fill handle
//! does (AutoFill). The numbers are in `book::series`; this file has the window, the values the
//! window starts with (`asc_CSeriesSettings.prepare`) and the writing of the cells, in one step
//! of Undo.

use crate::form::{with_caret, Form, FormData};
use crate::*;
use book::series::{round_result, series_line, trend_line, ymd_of, DateUnit, SeriesKind};
use gpui::{div, prelude::*, px, AnyElement, Context, SharedString};
use ui::theme::Chrome;

const S_STEP: usize = 0;
const S_STOP: usize = 1;

pub(crate) struct SeriesDlg {
    pub(crate) sel: (Pos, Pos),
    /// Series in columns (else in rows)
    pub(crate) by_cols: bool,
    pub(crate) kind: SeriesKind,
    pub(crate) unit: DateUnit,
    pub(crate) trend: bool,
    /// The field whose text is not a number
    pub(crate) bad: Option<usize>,
    pub(crate) menu: u8,
}

impl SeriesDlg {
    /// Step and stop value are dimmed for AutoFill and for a trend
    fn fields_off(&self) -> bool {
        self.trend || self.kind == SeriesKind::AutoFill
    }

    /// The editor that has the keys: a field, or a spare one when the field is dimmed
    pub(crate) fn editor_of(&self, slot: usize) -> usize {
        if slot <= S_STOP && !self.fields_off() { slot } else { 2 }
    }

    pub(crate) fn next_slot(&self, now: usize, back: bool) -> usize {
        let _ = back;
        if now == S_STEP { S_STOP } else { S_STEP }
    }
}

/// A number as the window shows it: no decimals when it is whole
fn show(v: f64) -> String {
    format!("{v}")
}

/// What the window starts with: the direction, the type, the date unit and the step for the
/// selection `a..b`, as `asc_CSeriesSettings.prepare` of sdkjs finds them
fn defaults(sh: &book::Sheet, a: Pos, b: Pos, date1904: bool) -> (bool, SeriesKind, DateUnit, f64) {
    let rows_dir = b.col - a.col >= b.row - a.row;
    let n = if rows_dir { b.col - a.col + 1 } else { b.row - a.row + 1 } as usize;
    let at = |i: usize| if rows_dir { Pos::new(a.row, a.col + i as u32) } else { Pos::new(a.row + i as u32, a.col) };
    // (empty, number, formula) of each cell of the first line
    let cells: Vec<(bool, Option<f64>, bool, bool)> = (0..n)
        .map(|i| match crate::util::shown(sh, at(i)) {
            Some(c) => {
                let empty = c.formula.is_none() && matches!(c.value, Value::Empty);
                let num = match c.value {
                    Value::Number(x) => Some(x),
                    _ => None,
                };
                let date = c.fmt.number_format.as_deref().is_some_and(|f| book::date_time_parts(f).is_some_and(|(d, _)| d));
                (empty, num, c.formula.is_some(), date)
            }
            None => (true, None, false, false),
        })
        .collect();
    let first = cells.iter().position(|c| !c.0);
    let last = cells.iter().rposition(|c| !c.0);
    let mut kind = SeriesKind::Linear;
    let mut unit = DateUnit::Day;
    let (Some(f), Some(l)) = (first, last) else {
        return (!rows_dir, kind, unit, 1.0);
    };
    let (mut step, mut first_value): (Option<f64>, Option<f64>) = (None, None);
    let (mut num, mut den, mut y_sum, mut cnt, mut x_sum) = (0.0, 0.0, 0.0, 0usize, 0.0);
    let ys: Vec<(f64, f64)> = (f..=l).filter_map(|i| cells[i].1.map(|y| ((i - f) as f64, y))).collect();
    for (x, y) in &ys {
        x_sum += x;
        y_sum += y;
        cnt += 1;
    }
    let (x_avg, y_avg) = if cnt > 0 { (x_sum / cnt as f64, y_sum / cnt as f64) } else { (0.0, 0.0) };
    let mut seen_type = false;
    for i in f..=l {
        let (empty, number, is_formula, is_date) = cells[i];
        if !empty {
            if !seen_type {
                seen_type = true;
                if is_date {
                    kind = SeriesKind::Date;
                }
            }
            if is_formula {
                step = Some(1.0);
            } else if let Some(fv) = first_value {
                match number {
                    Some(y) => {
                        let x = (i - f) as f64;
                        num += (x - x_avg) * (y - y_avg);
                        den += (x - x_avg).powi(2);
                        if kind == SeriesKind::Date {
                            let day = |v: f64| ymd_of(v.floor() as i64, date1904);
                            let nxt = cells.get(i + 1).and_then(|c| c.1).unwrap_or(0.0);
                            let (d0, d1, d2) = (day(fv), day(y), day(nxt));
                            let days_equal = d0.2 == d1.2 && d0.2 == d2.2;
                            let months_differ = fv != y && fv != nxt;
                            let month_not_sequence = d0.1 == d1.1;
                            let years_differ = d0.0 != d1.0 && d0.0 != d2.0;
                            if days_equal && months_differ && !month_not_sequence {
                                unit = DateUnit::Month;
                                step = Some(((y - fv) / 30.0).round());
                            } else if days_equal && years_differ {
                                unit = DateUnit::Year;
                                step = Some((d1.0 - d0.0) as f64);
                            } else if i == f + 1 {
                                step = Some(y - fv);
                            }
                        }
                    }
                    None => step = Some(1.0),
                }
            } else if let Some(y) = number {
                let x = (i - f) as f64;
                num += (x - x_avg) * (y - y_avg);
                den += (x - x_avg).powi(2);
                first_value = Some(y);
            } else {
                step = Some(1.0);
            }
        } else if first_value.is_none() {
            step = Some(1.0);
        }
        if step.is_some() {
            break;
        }
    }
    let step = step.unwrap_or_else(|| {
        let filled_len = l - f + 1;
        if filled_len == n || first_value.is_none() || first_value == Some(y_sum) || f != 0 {
            1.0
        } else {
            let slope = round_result(num / den);
            if kind == SeriesKind::Date && slope.fract() != 0.0 { 1.0 } else { slope }
        }
    });
    (!rows_dir, kind, unit, step)
}

/// A step or stop value as Euro-Office's window accepts it: empty, or an integer or a decimal
/// (a single comma stands for the point)
fn parse_entry(t: &str) -> Result<Option<f64>, ()> {
    let t = t.trim();
    if t.is_empty() {
        return Ok(None);
    }
    let t = if t.matches(',').count() == 1 { t.replace(',', ".") } else { t.to_string() };
    let body = t.strip_prefix(['+', '-']).unwrap_or(&t);
    let ok = !body.is_empty()
        && body.chars().all(|c| c.is_ascii_digit() || c == '.')
        && body.matches('.').count() <= 1
        && body != ".";
    if ok { t.parse::<f64>().map(Some).map_err(|_| ()) } else { Err(()) }
}

impl Calc {
    pub(crate) fn open_series(&mut self) {
        self.commit();
        self.close_menus();
        let (a, b) = self.sel_rect();
        let (by_cols, kind, unit, step) = defaults(self.sheet(), a, b, self.book.date1904);
        let d = SeriesDlg { sel: (a, b), by_cols, kind, unit, trend: false, bad: None, menu: 0 };
        self.form = Some(Form {
            eds: vec![Editor::new(&show(step)), Editor::new(""), Editor::new("")],
            focus: S_STEP,
            data: FormData::Series(d),
        });
    }

    pub(crate) fn series_ok(&mut self, mut d: SeriesDlg, eds: Vec<Editor>, cx: &mut Context<Self>) {
        let _ = cx;
        let (step, stop) = if d.fields_off() {
            (Ok(None), Ok(None))
        } else {
            (parse_entry(eds[S_STEP].text()), parse_entry(eds[S_STOP].text()))
        };
        let bad = if step.is_err() { Some(S_STEP) } else if stop.is_err() { Some(S_STOP) } else { None };
        if let Some(slot) = bad {
            d.bad = Some(slot);
            self.form = Some(Form { eds, focus: slot, data: FormData::Series(d) });
            return;
        }
        self.series_apply(&d, step.unwrap().unwrap_or(1.0), stop.unwrap());
    }

    /// Writes the series into the selection of the window
    fn series_apply(&mut self, d: &SeriesDlg, step: f64, stop: Option<f64>) {
        let (a, b) = d.sel;
        let date1904 = self.book.date1904;
        let by_cols = d.by_cols;
        // The cells of line `k` of the selection, from its start
        let n_lines = if by_cols { b.col - a.col + 1 } else { b.row - a.row + 1 } as usize;
        let n = if by_cols { b.row - a.row + 1 } else { b.col - a.col + 1 } as usize;
        let at = |k: usize, i: usize| {
            if by_cols { Pos::new(a.row + i as u32, a.col + k as u32) } else { Pos::new(a.row + k as u32, a.col + i as u32) }
        };
        let limit_at = |k: usize, i: usize| -> usize {
            // How many cells lie from `i` to the end of the sheet
            let p = at(k, i);
            if by_cols { (1_048_575 - p.row) as usize } else { (16_383 - p.col) as usize }
        };
        if d.kind == SeriesKind::AutoFill && !d.trend {
            // As the fill handle: the filled cells of the line repeat to the end of the selection
            let sh = self.sheet();
            let filled = |p: Pos| crate::util::shown(sh, p).is_some_and(|c| c.formula.is_some() || !matches!(c.value, Value::Empty));
            let last = (0..n_lines).flat_map(|k| (0..n).filter(move |_| true).map(move |i| (k, i))).filter(|&(k, i)| filled(at(k, i))).map(|(_, i)| i).max();
            let Some(last) = last.filter(|l| l + 1 < n) else { return };
            let (src_end, to) = if by_cols { (Pos::new(a.row + last as u32, b.col), b) } else { (Pos::new(b.row, a.col + last as u32), b) };
            self.fill_handle_apply(a, src_end, to, false);
            self.anchor = Some(b);
            self.cursor = a;
            return;
        }
        let sh = self.sheet();
        let mut put: Vec<(Pos, Cell)> = Vec::new();
        for k in 0..n_lines {
            let cell_at = |i: usize| crate::util::shown(sh, at(k, i));
            let nonempty = |c: &Cell| c.formula.is_some() || !matches!(c.value, Value::Empty);
            let Some(f) = (0..n).find(|&i| cell_at(i).is_some_and(|c| nonempty(&c))) else { continue };
            let first_cell = cell_at(f).map(|c| c.into_owned()).unwrap();
            let Value::Number(first) = first_cell.value else { continue };
            let numeric = |i: usize| match cell_at(i).map(|c| c.value.clone()) {
                Some(Value::Number(x)) => Some(x),
                _ => None,
            };
            let mut fmt_cell = |p: Pos, v: Value| {
                put.push((p, Cell { formula: None, value: v, fmt: first_cell.fmt.clone() }));
            };
            if d.trend {
                // The line through the numbers from the first to the last filled cell, written
                // over the whole line
                let l = (0..n).rev().find(|&i| cell_at(i).is_some_and(|c| nonempty(&c))).unwrap_or(f);
                if l + 1 >= n {
                    continue;
                }
                let known: Vec<(f64, f64)> = (f..=l).filter_map(|i| numeric(i).map(|y| (i as f64, y))).collect();
                let xs: Vec<f64> = (0..n).map(|i| i as f64).collect();
                let ys = trend_line(&known, &xs, d.kind == SeriesKind::Growth);
                for (i, y) in ys.into_iter().enumerate() {
                    fmt_cell(at(k, i), if y.is_finite() { Value::Number(y) } else { Value::Error("#NUM!".into()) });
                }
                continue;
            }
            let mut count = n - f - 1;
            if stop.is_some() && count == 0 {
                count = 1;
            }
            if count == 0 {
                continue;
            }
            let limit = limit_at(k, f + 1);
            let vals = series_line(first, d.kind, d.unit, step, stop, count, limit, date1904);
            for (j, v) in vals.into_iter().enumerate() {
                if j >= limit {
                    break;
                }
                let p = if by_cols { Pos::new(a.row + (f + 1 + j) as u32, a.col + k as u32) } else { Pos::new(a.row + k as u32, a.col + (f + 1 + j) as u32) };
                fmt_cell(p, if v.is_nan() { Value::Error("#NUM!".into()) } else { Value::Number(v) });
            }
        }
        if put.is_empty() {
            return;
        }
        if !self.is_large() {
            self.checkpoint();
        }
        let ph: Vec<(Pos, Option<Pos>)> = put.iter().map(|(p, _)| (*p, None)).collect();
        if !self.fill_write(put) {
            return;
        }
        self.fill_readings(ph);
        recalc_book(&mut self.book, self.active);
        self.dirty = true;
        self.sync_input();
        self.status = ui::tf!("filled_series", Self::range_label(a, b)).into();
    }

    pub(crate) fn series_view(&self, d: &SeriesDlg, f: &Form, ch: &Chrome, us: f32, cx: &mut Context<Self>) -> AnyElement {
        let ch = *ch;
        let focus = f.focus;
        let off = d.fields_off();
        let is_date = d.kind == SeriesKind::Date;
        let radio = |id: &'static str, text: &'static str, on: bool, enabled: bool, pick: fn(&mut SeriesDlg), cx: &mut Context<Self>| {
            let mut r = div().id(id).flex().flex_row().items_center().gap(px(us * 6.0)).h(px(us * 22.0))
                .text_size(px(us * 11.0)).text_color(ch.text)
                .child(ui::controls::radio(on, enabled, &ch, us))
                .child(text);
            if enabled {
                r = r.cursor_pointer().on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(Form { data: FormData::Series(d), .. }) = this.form.as_mut() {
                        pick(d);
                    }
                    cx.notify();
                }));
            } else {
                r = r.opacity(0.4);
            }
            r
        };
        let col = |w: f32| div().flex().flex_col().w(px(us * w));
        let field = |id: &'static str, slot: usize, cx: &mut Context<Self>| {
            let ed = &f.eds[slot];
            let text = if focus == slot && !off { with_caret(ed, true) } else { ed.text().to_string() };
            let mut w = div().id(id).w(px(us * 85.0))
                .child(ui::controls::field(text, focus == slot && !off, !off, &ch, us));
            if !off {
                w = w.on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(f) = this.form.as_mut() {
                        f.focus = slot;
                    }
                    cx.notify();
                }));
            }
            w
        };
        let head = |t: &'static str| crate::form::header(&ch, us, t);
        let mut body = div().p(px(us * 15.0)).flex().flex_col().gap(px(us * 8.0))
            .child(div().flex().flex_row()
                .child(col(110.0).child(head(ui::t!("series_in")))
                    .child(radio("sr-rows", ui::t!("series_rows"), !d.by_cols, true, |d| d.by_cols = false, cx))
                    .child(radio("sr-cols", ui::t!("series_cols"), d.by_cols, true, |d| d.by_cols = true, cx)))
                .child(col(110.0).child(head(ui::t!("series_type")))
                    .child(radio("sr-linear", ui::t!("series_linear"), d.kind == SeriesKind::Linear, true, |d| d.kind = SeriesKind::Linear, cx))
                    .child(radio("sr-growth", ui::t!("series_growth"), d.kind == SeriesKind::Growth, true, |d| d.kind = SeriesKind::Growth, cx))
                    .child(radio("sr-date", ui::t!("series_date"), is_date, !d.trend, |d| d.kind = SeriesKind::Date, cx))
                    .child(radio("sr-auto", ui::t!("series_auto"), d.kind == SeriesKind::AutoFill, !d.trend, |d| d.kind = SeriesKind::AutoFill, cx)))
                .child(col(110.0).child(head(ui::t!("series_date_unit")))
                    .child(radio("sr-day", ui::t!("series_day"), d.unit == DateUnit::Day, is_date, |d| d.unit = DateUnit::Day, cx))
                    .child(radio("sr-week", ui::t!("series_week"), d.unit == DateUnit::Weekday, is_date, |d| d.unit = DateUnit::Weekday, cx))
                    .child(radio("sr-month", ui::t!("series_month"), d.unit == DateUnit::Month, is_date, |d| d.unit = DateUnit::Month, cx))
                    .child(radio("sr-year", ui::t!("series_year"), d.unit == DateUnit::Year, is_date, |d| d.unit = DateUnit::Year, cx))))
            .child(ui::ribbonw::check_box("sr-trend", ui::t!("series_trend"), d.trend, false, &ch, us, cx, |this, on, _| {
                if let Some(Form { data: FormData::Series(d), .. }) = this.form.as_mut() {
                    d.trend = on;
                    // A trend is linear or growth
                    if on && matches!(d.kind, SeriesKind::Date | SeriesKind::AutoFill) {
                        d.kind = SeriesKind::Linear;
                    }
                }
            }))
            .child(div().flex().flex_row().gap(px(us * 25.0))
                .child(div().flex().flex_col().gap(px(us * 4.0)).child(crate::linkdlg::plain(&ch, us, ui::t!("series_step"))).child(field("sr-step", S_STEP, cx)))
                .child(div().flex().flex_col().gap(px(us * 4.0)).child(crate::linkdlg::plain(&ch, us, ui::t!("series_stop"))).child(field("sr-stop", S_STOP, cx))));
        if d.bad.is_some() {
            body = body.child(div().text_size(px(us * 11.0)).text_color(ch.primary).child(SharedString::from(ui::t!("series_err_number"))));
        }
        crate::form::dialog(&ch, us, 365.0, ui::t!("series_title"), cx, body, None)
    }
}
