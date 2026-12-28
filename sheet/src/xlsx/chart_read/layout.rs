//! Places of the parts of a chart: the manual layout of the file (`c:manualLayout`, ECMA-376
//! 21.2.2.104), the title and the legend.
//!
//! Where ECMA-376 gives no value, the distances were measured in the PDFs of Excel (Excel 16,
//! 2026-12-28). They are in points of the chart before the page is scaled.
use super::*;

/// The margin between the frame of the chart and what is in it, in pt
pub(super) const MARGIN: f32 = 11.0;

/// Size of text in pt when the file names none
pub(super) const TEXT_PT: f32 = 10.0;

/// Size of a title in pt when the file names none
const TITLE_PT: f32 = 14.0;

/// From the top of a label's box to the baseline of its first line, as a share of the size.
/// This is how the drawing of shapes sets one line.
pub(super) const BASELINE: f32 = 0.9;

/// From the middle of a line of text down to its baseline, as a share of the size
pub(super) const MID_TO_BASE: f32 = 0.36;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rect {
    pub(super) l: f32,
    pub(super) t: f32,
    pub(super) r: f32,
    pub(super) b: f32,
}

impl Rect {
    pub(super) fn w(&self) -> f32 {
        self.r - self.l
    }
    pub(super) fn h(&self) -> f32 {
        self.b - self.t
    }
    pub(super) fn mid_x(&self) -> f32 {
        (self.l + self.r) / 2.0
    }
    pub(super) fn mid_y(&self) -> f32 {
        (self.t + self.b) / 2.0
    }
}

/// `c:manualLayout`. The numbers are shares of the width and the height of the chart
#[derive(Default, Clone, Copy, Debug)]
pub(super) struct Manual {
    /// `c:layoutTarget` is inner: the plot area without the labels of its axes
    pub(super) inner: bool,
    /// `c:xMode` and `c:yMode` are edge (21.2.3.20); else the value is an offset
    pub(super) x_edge: bool,
    pub(super) y_edge: bool,
    /// `c:wMode` and `c:hMode` are edge: the value is the right or the bottom side
    pub(super) w_edge: bool,
    pub(super) h_edge: bool,
    pub(super) x: Option<f32>,
    pub(super) y: Option<f32>,
    pub(super) w: Option<f32>,
    pub(super) h: Option<f32>,
}

impl Manual {
    /// The place of the part, `default` being where it would stand without the layout
    pub(super) fn rect(&self, default: Rect, w: f32, h: f32) -> Rect {
        let side = |v: Option<f32>, edge: bool, def: f32, size: f32| match v {
            Some(v) if edge => v * size,
            Some(v) => def + v * size,
            None => def,
        };
        let far = |v: Option<f32>, edge: bool, start: f32, len: f32, size: f32| match v {
            Some(v) if edge => v * size,
            Some(v) => start + v * size,
            None => start + len,
        };
        let l = side(self.x, self.x_edge, default.l, w);
        let t = side(self.y, self.y_edge, default.t, h);
        Rect { l, t, r: far(self.w, self.w_edge, l, default.w(), w), b: far(self.h, self.h_edge, t, default.h(), h) }
    }
}

/// A title of the chart or of an axis (`c:title`)
#[derive(Default, Clone, Debug)]
pub(super) struct Title {
    /// The lines of `c:rich`
    pub(super) paras: Vec<text::Para>,
    /// `c:title/c:txPr`
    pub(super) base: text::Look,
    pub(super) layout: Option<Manual>,
    /// `a:bodyPr@rot` of the title
    pub(super) rot: Option<f32>,
}

/// The look of a piece of text after all its parents are applied
#[derive(Clone, Debug)]
pub(super) struct Style {
    pub(super) pt: f32,
    pub(super) bold: bool,
    pub(super) color: String,
    pub(super) font: Option<String>,
}

/// `look` with what it does not name taken from the chart (`c:chartSpace/c:txPr`)
pub(super) fn style(p: &Parsed, look: &text::Look, default_pt: f32) -> Style {
    let l = look.over(&p.space);
    Style {
        pt: l.sz.unwrap_or(default_pt),
        bold: l.bold.unwrap_or(false),
        color: l.color.unwrap_or_else(|| "595959".into()),
        font: l.font,
    }
}

impl Style {
    pub(super) fn px(&self) -> f32 {
        self.pt * PX_PER_PT
    }

    /// The width of `t` in px
    pub(super) fn width(&self, t: &str) -> f32 {
        text_w(t, self.pt) * if self.bold { 1.06 } else { 1.0 }
    }

    /// The height of the box of one line
    pub(super) fn line(&self) -> f32 {
        self.px() * 1.4
    }

    /// A box of one line of text whose baseline is at `base`. `x` is the left side, the
    /// middle or the right side of the text after `align`. The box is wider than the text, so
    /// that the text is not wrapped.
    pub(super) fn label(&self, t: &str, x: f32, base: f32, align: book::HAlign) -> SheetShape {
        let w = self.width(t) * 1.15 + self.px();
        let left = match align {
            book::HAlign::Right => x - w,
            book::HAlign::Center => x - w / 2.0,
            _ => x,
        };
        let mut s = label(t, left, base - BASELINE * self.px(), w, self.line(), align, self.pt, &self.color);
        s.text_fmt.bold = self.bold;
        s.text_fmt.font = self.font.clone();
        s
    }

    /// A label whose text runs at `rot` degrees, its box centred on (`cx`, `cy`)
    pub(super) fn turned(&self, t: &str, cx: f32, cy: f32, rot: f32, align: book::HAlign) -> SheetShape {
        let w = self.width(t) * 1.05 + self.px() * 0.4;
        let mut s = self.label(t, 0.0, 0.0, align);
        (s.dx_px, s.dy_px, s.width_px, s.height_px) = (cx - w / 2.0, cy - self.line() / 2.0, w, self.line());
        s.rot = rot.rem_euclid(360.0);
        s
    }
}

/// One line of a title: its runs with their own looks
struct Line {
    runs: Vec<(String, Style)>,
    align: book::HAlign,
    pt: f32,
}

impl Line {
    fn width(&self) -> f32 {
        self.runs.iter().map(|(t, s)| s.width(t)).sum()
    }
}

fn title_lines(p: &Parsed, t: &Title, default_pt: f32) -> Vec<Line> {
    t.paras
        .iter()
        .filter(|a| a.runs.iter().any(|r| !r.0.is_empty()))
        .map(|a| {
            let parent = a.def.over(&t.base);
            let runs: Vec<(String, Style)> =
                a.runs.iter().map(|(text, look)| (text.clone(), style(p, &look.over(&parent), default_pt))).collect();
            let pt = runs.iter().map(|r| r.1.pt).fold(0.0, f32::max);
            Line { runs, align: a.align.unwrap_or(book::HAlign::Center), pt }
        })
        .collect()
}

/// The shape of a line of a title, its box starting at `x`
fn line_shape(line: &Line, x: f32, w: f32, base: f32) -> SheetShape {
    let first = &line.runs[0].1;
    let big = Style { pt: line.pt, ..first.clone() };
    let joined: String = line.runs.iter().map(|r| r.0.as_str()).collect();
    let slack = big.px();
    let (left, align) = match line.align {
        book::HAlign::Left => (x, book::HAlign::Left),
        book::HAlign::Right => (x - slack, book::HAlign::Right),
        _ => (x - slack / 2.0, book::HAlign::Center),
    };
    let mut s = label(&joined, left, base - BASELINE * big.px(), w + slack, big.line(), align, line.pt, &first.color);
    s.text_fmt.bold = first.bold;
    s.text_fmt.font = first.font.clone();
    let same = line.runs.iter().all(|(_, r)| r.pt == first.pt && r.bold == first.bold && r.color == first.color);
    if !same {
        let runs = line
            .runs
            .iter()
            .map(|(t, r)| book::RichRun {
                text: t.clone(),
                size_pt: Some(r.pt),
                bold: Some(r.bold),
                color: Some(r.color.clone()),
                font: r.font.clone(),
                ..Default::default()
            })
            .collect();
        s.paras = Some(vec![book::ShapePara { runs, ..Default::default() }]);
    }
    s
}

/// Draws the title of the chart and gives its bottom (0 without a title).
/// The box starts at the place of the layout. The first baseline is 2.5 pt and 1.2 times the
/// size below its top, and the text is 3 pt inside its left side. The next baselines follow at
/// 1.45 times their size.
pub(super) fn draw_title(p: &Parsed, out: &mut Vec<SheetShape>, w: f32, h: f32) -> f32 {
    let Some(t) = &p.title else { return 0.0 };
    let lines = title_lines(p, t, TITLE_PT);
    let Some(first) = lines.first() else { return 0.0 };
    let wide = lines.iter().map(Line::width).fold(0.0, f32::max);
    let tall = |n: &Line| n.pt * PX_PER_PT;
    // Without a layout the title is centred at the top (the top distance is not measured)
    let default = Rect { l: (w - wide) / 2.0 - 3.0 * PX_PER_PT, t: 4.0 * PX_PER_PT, r: 0.0, b: 0.0 };
    let at = t.layout.map_or(default, |m| m.rect(default, w, h));
    let mut base = at.t + 2.5 * PX_PER_PT + 1.2 * tall(first);
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            base += 1.45 * tall(line);
        }
        out.push(line_shape(line, at.l + 3.0 * PX_PER_PT, wide, base));
    }
    base + 0.6 * lines.last().map_or(0.0, tall)
}

/// The size of the first line of a title of an axis
pub(super) fn title_height(p: &Parsed, t: &Title) -> f32 {
    title_lines(p, t, TEXT_PT).first().map_or(0.0, |l| l.pt * PX_PER_PT * 1.4)
}

/// Draws the title of an axis. `upright` is the title of the vertical axis, whose text runs
/// upwards unless the file turns it otherwise. Without a layout it stands at the side of the
/// chart or at its bottom, level with the middle of `plot`.
pub(super) fn draw_axis_title(p: &Parsed, t: &Title, out: &mut Vec<SheetShape>, plot: Rect, (w, h): (f32, f32), upright: bool, far: bool) {
    let lines = title_lines(p, t, TEXT_PT);
    let Some(line) = lines.first() else { return };
    let st = Style { pt: line.pt, ..line.runs[0].1.clone() };
    let joined: String = lines.iter().flat_map(|l| l.runs.iter().map(|r| r.0.as_str())).collect();
    let margin = MARGIN * PX_PER_PT;
    let rot = t.rot.unwrap_or(if upright { -90.0 } else { 0.0 });
    let wide = st.width(&joined);
    // The box that the turned text takes
    let turned = rot.abs() > 45.0;
    let (bw, bh) = if turned { (st.line() + 6.0, wide + 6.0) } else { (wide + 6.0, st.line() + 6.0) };
    let default = if upright {
        let l = if far { w - margin - bw } else { margin };
        Rect { l, t: plot.mid_y() - bh / 2.0, r: l + bw, b: plot.mid_y() + bh / 2.0 }
    } else {
        let top = h - margin - bh;
        Rect { l: plot.mid_x() - bw / 2.0, t: top, r: plot.mid_x() + bw / 2.0, b: top + bh }
    };
    let at = t.layout.map_or(default, |m| m.rect(default, w, h));
    let mut s = if turned {
        st.turned(&joined, at.l + bw / 2.0, at.t + bh / 2.0, rot, book::HAlign::Center)
    } else {
        st.label(&joined, at.l + bw / 2.0, at.t + 2.5 * PX_PER_PT + 1.2 * st.px(), book::HAlign::Center)
    };
    s.text_fmt.bold = st.bold;
    out.push(s);
}

/// One entry of the legend
pub(super) struct Entry {
    pub(super) name: String,
    /// The colour of the square or of the wide sample
    pub(super) color: String,
    /// A series drawn as a line: the sample is a line of this colour and width (pt)
    pub(super) line: Option<(Option<String>, f32)>,
    /// The marker of the line: symbol, size in pt, fill and outline
    pub(super) marker: Option<Marker>,
    /// No square: the series has no fill
    pub(super) hidden: bool,
}

impl Entry {
    pub(super) fn square(name: String, color: String) -> Entry {
        Entry { name, color, line: None, marker: None, hidden: false }
    }
}

/// The legend with its sizes
pub(super) struct Legend {
    entries: Vec<Entry>,
    st: Style,
    /// Width of the sample in px. All samples are wide when one series is a line
    sample: f32,
    gap: f32,
}

impl Legend {
    /// `entries` in the order of the series (or of the points). The entries that
    /// `c:legendEntry` deletes are left out
    pub(super) fn new(p: &Parsed, entries: Vec<Entry>) -> Legend {
        let entries: Vec<Entry> =
            entries.into_iter().enumerate().filter(|(i, _)| !p.legend_deleted.contains(i)).map(|e| e.1).collect();
        let st = style(p, &p.legend_look, TEXT_PT);
        let lines = entries.iter().any(|e| e.line.is_some() || e.marker.is_some());
        let sample = if lines { 19.2 * PX_PER_PT } else { 0.57 * st.px() };
        let gap = 2.2 * PX_PER_PT;
        Legend { entries, st, sample, gap }
    }

    fn entry_w(&self, e: &Entry) -> f32 {
        self.sample + self.gap + self.st.width(&e.name)
    }

    fn widest(&self) -> f32 {
        self.entries.iter().map(|e| self.entry_w(e)).fold(0.0, f32::max)
    }

    /// The space between two entries of a row
    fn between(&self) -> f32 {
        PX_PER_PT * if self.sample > self.st.px() { 12.0 } else { 8.0 }
    }

    fn pitch(&self) -> f32 {
        1.8 * self.st.px()
    }

    /// How many entries of an automatic legend stand in one row
    fn per_row(&self, w: f32) -> usize {
        let one = self.widest() + self.between();
        (((w - 2.0 * MARGIN * PX_PER_PT + self.between()) / one).floor() as usize).clamp(1, self.entries.len().max(1))
    }

    /// The part of the chart that is left for the plot area when the legend takes its place
    pub(super) fn leave(&self, p: &Parsed, mut room: Rect, w: f32) -> Rect {
        let Some(pos) = p.legend.as_deref() else { return room };
        // A legend with a layout does not move the plot area
        if p.legend_layout.is_some() || self.entries.is_empty() {
            return room;
        }
        let rows = self.entries.len().div_ceil(self.per_row(w)) as f32;
        let band = (rows - 1.0) * self.pitch() + (15.0 + 8.0) * PX_PER_PT;
        match pos {
            "b" => room.b -= band - MARGIN * PX_PER_PT + 4.0,
            // Above the plot area Excel keeps 9 pt more than below it (measured in Excel 16,
            // 2026-12-28)
            "t" => room.t += band - MARGIN * PX_PER_PT + 4.0 + 9.0 * PX_PER_PT,
            "l" => room.l += self.widest() + 8.0 * PX_PER_PT,
            _ => room.r -= self.widest() + 8.0 * PX_PER_PT,
        }
        room
    }

    /// Draws the legend. `top` is the bottom of the title and `plot` the plot area
    pub(super) fn draw(&self, p: &Parsed, out: &mut Vec<SheetShape>, (w, h): (f32, f32), top: f32, plot: Rect) {
        let Some(pos) = p.legend.as_deref() else { return };
        if self.entries.is_empty() {
            return;
        }
        match p.legend_layout {
            Some(m) => self.draw_in(out, m.rect(Rect { l: w - self.widest(), t: plot.t, r: w, b: plot.b }, w, h)),
            None if pos == "t" || pos == "b" => self.draw_rows(out, w, h, if pos == "t" { Some(top) } else { None }),
            None => {
                let x = if pos == "l" { 8.0 * PX_PER_PT } else { w - self.widest() - 8.0 * PX_PER_PT };
                let first = plot.mid_y() - (self.entries.len() as f32 - 1.0) / 2.0 * self.pitch();
                for (i, e) in self.entries.iter().enumerate() {
                    self.entry(out, e, x, first + i as f32 * self.pitch());
                }
            }
        }
    }

    /// Rows above or below the plot area. Every entry is as wide as the widest one, and each
    /// row is centred. The middle of the first or the last row is 15 pt from the edge
    fn draw_rows(&self, out: &mut Vec<SheetShape>, w: f32, h: f32, top: Option<f32>) {
        let per = self.per_row(w);
        let rows = self.entries.len().div_ceil(per);
        let one = self.widest();
        for (r, row) in self.entries.chunks(per).enumerate() {
            let y = match top {
                Some(t) => t + 15.0 * PX_PER_PT + r as f32 * self.pitch(),
                None => h - 15.0 * PX_PER_PT - (rows - 1 - r) as f32 * self.pitch(),
            };
            let total = row.len() as f32 * one + (row.len() - 1) as f32 * self.between();
            let mut x = (w - total) / 2.0;
            for e in row {
                self.entry(out, e, x, y);
                x += one + self.between();
            }
        }
    }

    /// A legend with a manual layout. A row that fits spreads its entries evenly over the
    /// box. Else the entries stand in as many columns as fit, and the rows share the height
    fn draw_in(&self, out: &mut Vec<SheetShape>, at: Rect) {
        let total: f32 = self.entries.iter().map(|e| self.entry_w(e)).sum();
        let n = self.entries.len();
        if total <= at.w() {
            let space = (at.w() - total) / (n + 1) as f32;
            let mut x = at.l + space;
            for e in &self.entries {
                self.entry(out, e, x, at.mid_y());
                x += self.entry_w(e) + space;
            }
            return;
        }
        let cols = ((at.w() / self.widest()).floor() as usize).clamp(1, n);
        let rows = n.div_ceil(cols);
        let (cw, rh) = (at.w() / cols as f32, at.h() / rows as f32);
        for (i, e) in self.entries.iter().enumerate() {
            let x = at.l + (i % cols) as f32 * cw + ((cw - self.widest()) / 2.0).max(0.0);
            self.entry(out, e, x, at.t + ((i / cols) as f32 + 0.5) * rh);
        }
    }

    /// One entry whose sample starts at `x`, its middle at `y`
    fn entry(&self, out: &mut Vec<SheetShape>, e: &Entry, x: f32, y: f32) {
        let side = 0.57 * self.st.px();
        if let Some((color, w)) = &e.line {
            if let Some(c) = color {
                out.push(seg(x, y, x + self.sample, y, c, *w));
            }
        } else if e.marker.is_none() && !e.hidden {
            let mut sw = shape("rect", x, y - side / 2.0, self.sample, side);
            sw.fill = Some(e.color.clone());
            out.push(sw);
        }
        if let Some(m) = &e.marker {
            m.draw(out, x + self.sample / 2.0, y);
        }
        let tx = x + self.sample + self.gap;
        out.push(self.st.label(&e.name, tx, y + MID_TO_BASE * self.st.px(), book::HAlign::Left));
    }
}
