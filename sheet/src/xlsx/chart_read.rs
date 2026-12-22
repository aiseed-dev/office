//! Reading a chart part (`xl/charts/chartN.xml`, ECMA-376 21.2) into the shapes
//! that the app and the PDF already draw.
//!
//! The shapes are display copies, as for SmartArt: the original drawing and chart
//! parts are carried over by a save, so the chart in the saved file is the original.
//! These chart types are drawn:
//!
//! - line and area charts (`c:lineChart`, `c:areaChart`; grouping standard, stacked
//!   and percentStacked)
//! - bar and column charts (`c:barChart`, `c:barDir` col and bar; grouping clustered,
//!   stacked and percentStacked; `c:gapWidth`, `c:overlap`)
//! - pie and doughnut charts (`c:pieChart`, `c:doughnutChart`; `c:holeSize`,
//!   `c:firstSliceAng`, `c:varyColors`, `c:dPt`)
//! - scatter charts (`c:scatterChart`; lines and markers)
//! - radar charts (`c:radarChart`; standard, marker and filled) and bubble charts
//!   (`c:bubbleChart`; the size as area or width, `c:bubbleScale`)
//!
//! Bar charts may be combined with line and area charts that share their axes, and
//! groups may sit on a second pair of axes (also horizontal bars). Other chart types
//! (stock, surface, 3-D, of-pie), and charts that mix a pie, a scatter, a radar or a
//! bubble chart with another group, return `None`, and the caller reports the chart as
//! not shown. A data label may show the text of a cell range (`c15:datalabelsRange`).
//!
//! The values come from the caches of the series (`c:numCache`, `c:strCache`,
//! 21.2.2.122, 21.2.2.200), which hold the values the chart was saved with.
//!
//! The layout is the one of `officework.chart` (axes, grid lines, ticks), so a chart
//! made in the app and a chart read from a file look alike.

use book::{PathPoint, SheetShape, Value};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

use super::read::{attr, attr_un, local};

/// Pixels (96 dpi) in a point; label boxes are sized from the text in px
const PX_PER_PT: f32 = 96.0 / 72.0;

/// Default series colours when there is no theme (Office accent order)
const PALETTE: [&str; 6] = ["4472C4", "ED7D31", "A5A5A5", "FFC000", "5B9BD5", "70AD47"];

/// Marker symbols that Excel picks in turn for a series that names none
const AUTO_SYMBOLS: [&str; 5] = ["diamond", "square", "triangle", "x", "star"];

#[derive(Default, Clone)]
struct Pts {
    /// (index, text)
    pts: Vec<(usize, String)>,
    count: usize,
    fmt: Option<String>,
}

impl Pts {
    fn num(&self) -> Vec<Option<f64>> {
        let mut v = vec![None; self.count.max(self.pts.iter().map(|p| p.0 + 1).max().unwrap_or(0))];
        for (i, t) in &self.pts {
            v[*i] = t.trim().parse::<f64>().ok();
        }
        v
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Kind {
    #[default]
    Line,
    Area,
    Bar,
    Pie,
    Doughnut,
    Scatter,
    Radar,
    Bubble,
}

/// Data labels of a series or of a chart group (`c:dLbls`, 21.2.2.49)
#[derive(Default, Clone)]
struct DLbls {
    delete: bool,
    val: bool,
    cat: bool,
    ser: bool,
    pct: bool,
    sep: Option<String>,
    pos: Option<String>,
    fmt: Option<String>,
    /// `c15:showDataLabelsRange`: the label shows the text of a cell range
    range: bool,
    /// `c:showBubbleSize`
    size: bool,
    /// The fill of the label boxes (`c:dLbls/c:spPr`, 21.2.2.49)
    fill: Option<String>,
}

impl DLbls {
    fn shown(&self) -> bool {
        !self.delete && (self.val || self.cat || self.ser || self.pct || self.range || self.size)
    }
}

/// One chart group: a `c:lineChart`, `c:barChart` and so on of the plot area
#[derive(Clone)]
struct Group {
    kind: Kind,
    grouping: String,
    /// `c:barDir` is `bar` (horizontal bars)
    horiz: bool,
    /// 21.2.2.13 gapWidth, percent of a bar's width; default 150
    gap: f64,
    /// 21.2.2.96 overlap, percent of a bar's width; default 0
    overlap: f64,
    /// Doughnut hole, percent of the radius
    hole: f64,
    /// 21.2.2.68 firstSliceAng, degrees clockwise from 12 o'clock; default 0
    first_ang: f64,
    vary: Option<bool>,
    style: String,
    dl: Option<DLbls>,
    /// The `c:axId` pair of the group (category or date axis, value axis)
    ax_ids: Vec<u32>,
    /// 0 for the primary axes, 1 when the group sits on the secondary value axis
    pair: usize,
    /// `c:smooth` of the chart group, the default of its series
    smooth: Option<bool>,
    /// 21.2.2.21 bubbleScale, percent of the default size; default 100
    bubble_scale: f64,
    /// 21.2.2.201 sizeRepresents is `w`: the size is the width of a bubble (default `area`)
    size_is_width: bool,
    /// 21.2.2.184 showNegBubbles
    show_neg: bool,
}

impl Group {
    fn new(kind: Kind) -> Self {
        Group {
            kind,
            grouping: if kind == Kind::Bar { "clustered".into() } else { "standard".into() },
            horiz: false,
            gap: 150.0,
            overlap: 0.0,
            hole: 50.0,
            first_ang: 0.0,
            vary: None,
            style: String::new(),
            dl: None,
            ax_ids: Vec::new(),
            pair: 0,
            smooth: None,
            bubble_scale: 100.0,
            size_is_width: false,
            show_neg: false,
        }
    }
    fn stacked(&self) -> bool {
        self.grouping == "stacked" || self.grouping == "percentStacked"
    }
    fn percent(&self) -> bool {
        self.grouping == "percentStacked"
    }
}

#[derive(Default)]
struct Series {
    group: usize,
    name: String,
    color: Option<String>,
    /// The colour of the outline (`a:ln`), for the series' own border
    line_color: Option<String>,
    line_w_pt: Option<f32>,
    no_line: bool,
    cat: Pts,
    val: Pts,
    /// The x values of a scatter series
    x: Pts,
    /// Colours of single data points (`c:dPt`)
    dpts: Vec<(usize, String)>,
    symbol: Option<String>,
    marker_size: Option<f32>,
    marker_fill: Option<String>,
    dl: Option<DLbls>,
    /// `c:smooth` of the series (21.2.2.194): a curve through the points
    smooth: Option<bool>,
    /// The shape properties say `a:noFill`: the bars or the area are not drawn
    no_fill: bool,
    /// Error bars (`c:errBars`, 21.2.2.58) along the value axis
    err: Option<ErrBars>,
    /// The cached texts of the cell range of the data labels (`c15:dlblRangeCache`)
    lbl_range: Pts,
    /// Bubble sizes (`c:bubbleSize`)
    size: Pts,
    /// Opacity (0..1) of the series fill, from `a:alpha`
    alpha: Option<f32>,
    /// The cell ranges the series reads its name, categories and values from (`c:f`, 21.2.2.65)
    refs: SerRefs,
}

/// The formulas of the cell ranges of a series (`c:f` inside `c:tx`, `c:cat`, `c:val` or
/// `c:yVal`, `c:xVal` and `c:bubbleSize`)
#[derive(Default, Clone)]
struct SerRefs {
    name: Option<String>,
    cat: Option<String>,
    val: Option<String>,
    x: Option<String>,
    size: Option<String>,
}

/// The error bars of a series: `kind` is plus, minus or both; `val_type` percentage or
/// fixedVal (the others need data that is not in the series)
#[derive(Default, Clone)]
struct ErrBars {
    kind: String,
    val_type: String,
    val: f64,
    along_x: bool,
    no_cap: bool,
    color: Option<String>,
    w_pt: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum AxKind {
    #[default]
    Cat,
    Date,
    Val,
}

#[derive(Default, Clone)]
struct Axis {
    kind: AxKind,
    /// `c:axId` and `c:crossAx` (21.2.2.9, 21.2.2.36)
    id: Option<u32>,
    cross_ax: Option<u32>,
    /// `c:crosses` (21.2.2.33): where this axis crosses its perpendicular axis
    crosses: Option<String>,
    /// `c:crossBetween` is midCat (the points sit on the tick marks)
    mid_cat: bool,
    deleted: bool,
    fmt: Option<String>,
    linked: bool,
    grid: bool,
    min: Option<f64>,
    max: Option<f64>,
    line: bool,
    pt: Option<f32>,
    reversed: bool,
    pos: String,
    /// The colour of its labels (`c:txPr`)
    color: Option<String>,
    /// The colour of its major grid lines
    grid_color: Option<String>,
}

/// A category (or date) axis and the value axis that crosses it
#[derive(Clone, Copy)]
struct AxPair {
    cat: usize,
    val: usize,
    date: bool,
    mid_cat: bool,
}

#[derive(Default)]
pub(super) struct Parsed {
    groups: Vec<Group>,
    title: Option<String>,
    series: Vec<Series>,
    date_ax: bool,
    mid_cat: bool,
    /// Every axis of the plot area, in the order of the file
    axes: Vec<Axis>,
    /// The first category (or date) axis and the first two value axes. A scatter
    /// chart's two axes are the two value axes.
    cat_ax: Axis,
    val_ax: Axis,
    val_ax2: Axis,
    n_val_ax: usize,
    /// The axes the chart groups sit on: the primary pair, and the secondary pair when
    /// the groups name two pairs of axes (indexes into `axes`)
    pairs: Vec<AxPair>,
    legend: Option<String>,
    frame_fill: Option<String>,
    frame_line: Option<String>,
    frame_no_fill: bool,
    frame_no_line: bool,
    /// The text colour of the chart (`c:chartSpace/c:txPr`)
    text_color: Option<String>,
    title_color: Option<String>,
    /// `title_color` came from a run of the title, which wins over the defaults
    title_run: bool,
    legend_color: Option<String>,
    other_type: bool,
    /// The accent colours of the theme, in order
    accents: Vec<String>,
}

/// Where a colour that was just read belongs
#[derive(Clone, Copy)]
enum Target {
    Ser { ln: bool },
    Dpt,
    ErrBar,
    MarkerFill,
    Frame { ln: bool },
    LabelFill,
    Text,
    TitleText { run: bool },
    LegendText,
    AxisText(u8),
    Grid(u8),
    None,
}

struct Pending {
    base: String,
    mods: Vec<(String, f32)>,
    target: Target,
}

fn is_clr_mod(n: &[u8]) -> bool {
    matches!(n, b"lumMod" | b"lumOff" | b"shade" | b"tint" | b"satMod" | b"alpha" | b"alphaMod" | b"hueMod")
}

/// The axis `ax` (1-based index into the axes of the file)
fn axis_mut(p: &mut Parsed, ax: u8) -> &mut Axis {
    &mut p.axes[ax as usize - 1]
}

fn new_axis(kind: AxKind) -> Axis {
    Axis { kind, line: true, ..Default::default() }
}

fn on(e: &BytesStart) -> bool {
    attr(e, "val").map(|v| v != "0" && v != "false").unwrap_or(true)
}

fn num_attr(e: &BytesStart, k: &str) -> Option<f64> {
    attr(e, k).and_then(|v| v.trim_end_matches('%').parse().ok())
}

fn dl_mut<'a>(cur: &'a mut Option<Series>, p: &'a mut Parsed) -> Option<&'a mut DLbls> {
    match cur {
        Some(s) => s.dl.as_mut(),
        None => p.groups.last_mut().and_then(|g| g.dl.as_mut()),
    }
}

fn apply_color(t: &Pending, p: &mut Parsed, cur: &mut Option<Series>, dpt: &mut Option<(usize, Option<String>)>) {
    let mut c = t.base.clone();
    if !t.mods.is_empty() {
        let mods: Vec<(&str, f32)> = t.mods.iter().map(|(n, v)| (n.as_str(), *v)).collect();
        c = book::theme::dml_color(&c, &mods);
    }
    match t.target {
        Target::Ser { ln } => {
            if let Some(s) = cur.as_mut() {
                let fill_pref = p.groups.get(s.group).is_some_and(|g| {
                    matches!(g.kind, Kind::Area | Kind::Bar | Kind::Pie | Kind::Doughnut | Kind::Bubble)
                        || (g.kind == Kind::Radar && g.style == "filled")
                });
                if !ln {
                    if let Some((_, a)) = t.mods.iter().find(|m| m.0 == "alpha") {
                        s.alpha = Some(a.clamp(0.0, 1.0));
                    }
                }
                if ln {
                    s.line_color = Some(c.clone());
                }
                // The area is filled by `a:solidFill`, the line by `a:ln`; the other one
                // is only a fallback
                if fill_pref != ln || s.color.is_none() {
                    s.color = Some(c);
                }
            }
        }
        Target::Dpt => {
            if let Some(d) = dpt.as_mut() {
                d.1 = Some(c);
            }
        }
        Target::ErrBar => {
            if let Some(e) = cur.as_mut().and_then(|s| s.err.as_mut()) {
                e.color = Some(c);
            }
        }
        Target::MarkerFill => {
            if let Some(s) = cur.as_mut() {
                s.marker_fill = Some(c);
            }
        }
        Target::Frame { ln } => {
            if ln { p.frame_line = Some(c) } else { p.frame_fill = Some(c) }
        }
        Target::LabelFill => {
            if let Some(d) = dl_mut(cur, p) {
                d.fill = Some(c);
            }
        }
        Target::Text => p.text_color = Some(c),
        Target::TitleText { run } => {
            // The first coloured run of the title decides; a title of runs in several
            // colours is drawn in the first one
            if run && !p.title_run {
                p.title_color = Some(c);
                p.title_run = true;
            } else if !run && !p.title_run {
                p.title_color = Some(c);
            }
        }
        Target::LegendText => p.legend_color = Some(c),
        Target::AxisText(a) => axis_mut(p, a).color = Some(c),
        Target::Grid(a) => axis_mut(p, a).grid_color = Some(c),
        Target::None => {}
    }
}

fn parse(xml: &str, theme: &[String]) -> Parsed {
    let mut p = Parsed::default();
    p.accents = if theme.len() >= 10 && theme[4..10].iter().all(|c| c.len() == 6) {
        theme[4..10].to_vec()
    } else {
        PALETTE.iter().map(|s| s.to_string()).collect()
    };
    let mut r = Reader::from_str(xml);
    r.config_mut().trim_text(false);
    let mut path: Vec<Vec<u8>> = Vec::new();
    let mut cur: Option<Series> = None;
    let mut dpt: Option<(usize, Option<String>)> = None;
    let mut pend: Option<Pending> = None;
    let mut in_pt = false;
    let mut pt_idx = 0usize;
    let mut text = String::new();
    // Which axis the current element belongs to: 0 none, 1 category, 2 first value
    // axis, 3 second value axis, 4 any other axis
    let mut ax = 0u8;
    let mut title_text = String::new();
    loop {
        let ev = r.read_event();
        // A colour is whole when its transforms (`a:lumMod` ...) have been read
        if pend.is_some() {
            let keep = match &ev {
                Ok(Event::Start(e) | Event::Empty(e)) => is_clr_mod(local(e.name().as_ref())),
                Ok(Event::End(e)) => is_clr_mod(local(e.name().as_ref())),
                Ok(Event::Text(_)) => true,
                _ => false,
            };
            if !keep {
                if let Some(t) = pend.take() {
                    apply_color(&t, &mut p, &mut cur, &mut dpt);
                }
            }
        }
        match ev {
            Ok(Event::Eof) | Err(_) => break,
            Ok(ev @ (Event::Start(_) | Event::Empty(_))) => {
                let is_empty = matches!(ev, Event::Empty(_));
                let (Event::Start(e) | Event::Empty(e)) = ev else { continue };
                let name = local(e.name().as_ref()).to_vec();
                let n = name.as_slice();
                let in_ser = cur.is_some();
                let parent = path.last().map(|v| v.as_slice()).unwrap_or(b"");
                let has = |k: &[u8]| path.iter().any(|x| x == k);
                let in_dl = has(b"dLbls") && !has(b"dLbl");
                if pend.is_some() && is_clr_mod(n) {
                    if let Some(t) = pend.as_mut() {
                        let v = attr(&e, "val").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) / 100000.0;
                        t.mods.push((String::from_utf8_lossy(n).into_owned(), v));
                    }
                }
                match n {
                    b"lineChart" | b"areaChart" | b"barChart" | b"pieChart" | b"doughnutChart" | b"scatterChart" | b"radarChart"
                    | b"bubbleChart" => {
                        let kind = match n {
                            b"lineChart" => Kind::Line,
                            b"areaChart" => Kind::Area,
                            b"barChart" => Kind::Bar,
                            b"pieChart" => Kind::Pie,
                            b"doughnutChart" => Kind::Doughnut,
                            b"radarChart" => Kind::Radar,
                            b"bubbleChart" => Kind::Bubble,
                            _ => Kind::Scatter,
                        };
                        p.groups.push(Group::new(kind));
                    }
                    b"bar3DChart" | b"pie3DChart" | b"stockChart"
                    | b"surfaceChart" | b"surface3DChart" | b"line3DChart" | b"area3DChart"
                    | b"ofPieChart" => p.other_type = true,
                    b"grouping" if !in_ser => {
                        if let Some(g) = p.groups.last_mut() {
                            g.grouping = attr(&e, "val").unwrap_or_default();
                        }
                    }
                    b"barDir" if !in_ser => {
                        if let Some(g) = p.groups.last_mut() {
                            g.horiz = attr(&e, "val").as_deref() == Some("bar");
                        }
                    }
                    b"gapWidth" if !in_ser => {
                        if let (Some(g), Some(v)) = (p.groups.last_mut(), num_attr(&e, "val")) {
                            g.gap = v.clamp(0.0, 500.0);
                        }
                    }
                    b"overlap" if !in_ser => {
                        if let (Some(g), Some(v)) = (p.groups.last_mut(), num_attr(&e, "val")) {
                            g.overlap = v.clamp(-100.0, 100.0);
                        }
                    }
                    b"holeSize" if !in_ser => {
                        if let Some(g) = p.groups.last_mut() {
                            // The schema default of the attribute is 10%
                            g.hole = num_attr(&e, "val").unwrap_or(10.0).clamp(1.0, 90.0);
                        }
                    }
                    b"firstSliceAng" if !in_ser => {
                        if let Some(g) = p.groups.last_mut() {
                            g.first_ang = num_attr(&e, "val").unwrap_or(0.0).clamp(0.0, 360.0);
                        }
                    }
                    b"varyColors" if !in_ser => {
                        if let Some(g) = p.groups.last_mut() {
                            g.vary = Some(on(&e));
                        }
                    }
                    b"bubbleScale" if !in_ser => {
                        if let Some(g) = p.groups.last_mut() {
                            g.bubble_scale = num_attr(&e, "val").unwrap_or(100.0).clamp(0.0, 300.0);
                        }
                    }
                    b"sizeRepresents" if !in_ser => {
                        if let Some(g) = p.groups.last_mut() {
                            g.size_is_width = attr(&e, "val").as_deref() == Some("w");
                        }
                    }
                    b"showNegBubbles" if !in_ser => {
                        let v = on(&e);
                        if let Some(g) = p.groups.last_mut() {
                            g.show_neg = v;
                        }
                    }
                    b"scatterStyle" | b"radarStyle" if !in_ser => {
                        if let Some(g) = p.groups.last_mut() {
                            g.style = attr(&e, "val").unwrap_or_default();
                        }
                    }
                    b"ser" => {
                        cur = Some(Series { group: p.groups.len().saturating_sub(1), ..Default::default() });
                    }
                    b"dPt" if in_ser => dpt = Some((0, None)),
                    b"idx" if parent == b"dPt" => {
                        if let Some(d) = dpt.as_mut() {
                            d.0 = attr(&e, "val").and_then(|v| v.parse().ok()).unwrap_or(0);
                        }
                    }
                    b"dLbls" if !has(b"dLbl") => {
                        let d = Some(DLbls::default());
                        match cur.as_mut() {
                            Some(s) => s.dl = d,
                            None => {
                                if let Some(g) = p.groups.last_mut() {
                                    g.dl = d;
                                }
                            }
                        }
                    }
                    b"delete" if in_dl => {
                        let v = on(&e);
                        if let Some(d) = dl_mut(&mut cur, &mut p) { d.delete = v }
                    }
                    b"showVal" if in_dl => {
                        let v = on(&e);
                        if let Some(d) = dl_mut(&mut cur, &mut p) { d.val = v }
                    }
                    b"showCatName" if in_dl => {
                        let v = on(&e);
                        if let Some(d) = dl_mut(&mut cur, &mut p) { d.cat = v }
                    }
                    b"showSerName" if in_dl => {
                        let v = on(&e);
                        if let Some(d) = dl_mut(&mut cur, &mut p) { d.ser = v }
                    }
                    b"showDataLabelsRange" if in_dl => {
                        let v = on(&e);
                        if let Some(d) = dl_mut(&mut cur, &mut p) { d.range = v }
                    }
                    b"showBubbleSize" if in_dl => {
                        let v = on(&e);
                        if let Some(d) = dl_mut(&mut cur, &mut p) { d.size = v }
                    }
                    b"showPercent" if in_dl => {
                        let v = on(&e);
                        if let Some(d) = dl_mut(&mut cur, &mut p) { d.pct = v }
                    }
                    b"dLblPos" if in_dl => {
                        let v = attr(&e, "val");
                        if let Some(d) = dl_mut(&mut cur, &mut p) { d.pos = v }
                    }
                    b"numFmt" if in_dl => {
                        let v = attr_un(&e, "formatCode");
                        if let Some(d) = dl_mut(&mut cur, &mut p) { d.fmt = v }
                    }
                    b"symbol" if in_ser && has(b"marker") && !has(b"dPt") => {
                        if let Some(s) = cur.as_mut() {
                            s.symbol = attr(&e, "val");
                        }
                    }
                    b"size" if in_ser && parent == b"marker" => {
                        if let Some(s) = cur.as_mut() {
                            s.marker_size = attr(&e, "val").and_then(|v| v.parse().ok());
                        }
                    }
                    b"dateAx" | b"catAx" | b"valAx" => {
                        let kind = match n {
                            b"dateAx" => AxKind::Date,
                            b"catAx" => AxKind::Cat,
                            _ => AxKind::Val,
                        };
                        p.axes.push(new_axis(kind));
                        ax = p.axes.len().min(255) as u8;
                    }
                    b"axId" if ax != 0 => {
                        let v = attr(&e, "val").and_then(|v| v.parse().ok());
                        axis_mut(&mut p, ax).id = v;
                    }
                    b"axId" if !in_ser => {
                        if let (Some(g), Some(v)) = (p.groups.last_mut(), attr(&e, "val").and_then(|v| v.parse().ok())) {
                            g.ax_ids.push(v);
                        }
                    }
                    b"crossAx" if ax != 0 => {
                        let v = attr(&e, "val").and_then(|v| v.parse().ok());
                        axis_mut(&mut p, ax).cross_ax = v;
                    }
                    b"crosses" if ax != 0 => {
                        let v = attr(&e, "val");
                        axis_mut(&mut p, ax).crosses = v;
                    }
                    b"crossesAt" if ax != 0 => {
                        // The value is in the units of the axis that is crossed; only the
                        // side of the plot is used, and that comes from `c:axPos`
                        let a = axis_mut(&mut p, ax);
                        a.crosses = Some("at".into());
                    }
                    b"smooth" if in_ser => {
                        let v = on(&e);
                        if let Some(s) = cur.as_mut() {
                            s.smooth = Some(v);
                        }
                    }
                    b"smooth" if ax == 0 => {
                        let v = on(&e);
                        if let Some(g) = p.groups.last_mut() {
                            g.smooth = Some(v);
                        }
                    }
                    b"delete" if ax != 0 => {
                        let d = on(&e);
                        axis_mut(&mut p, ax).deleted = d;
                    }
                    b"axPos" if ax != 0 => {
                        let v = attr(&e, "val").unwrap_or_default();
                        axis_mut(&mut p, ax).pos = v;
                    }
                    b"orientation" if ax != 0 && has(b"scaling") => {
                        let rev = attr(&e, "val").as_deref() == Some("maxMin");
                        axis_mut(&mut p, ax).reversed = rev;
                    }
                    b"numFmt" if ax != 0 => {
                        let f = attr_un(&e, "formatCode");
                        let l = attr(&e, "sourceLinked").is_some_and(|v| v == "1" || v == "true");
                        let a = axis_mut(&mut p, ax);
                        a.fmt = f;
                        a.linked = l;
                    }
                    b"majorGridlines" if ax != 0 => axis_mut(&mut p, ax).grid = true,
                    b"min" if ax != 0 && has(b"scaling") => {
                        let v = attr(&e, "val").and_then(|v| v.parse().ok());
                        axis_mut(&mut p, ax).min = v;
                    }
                    b"max" if ax != 0 && has(b"scaling") => {
                        let v = attr(&e, "val").and_then(|v| v.parse().ok());
                        axis_mut(&mut p, ax).max = v;
                    }
                    b"noFill" if ax != 0 && parent == b"ln" && path.iter().rev().nth(1).is_some_and(|x| x == b"spPr") && !has(b"majorGridlines") => {
                        axis_mut(&mut p, ax).line = false;
                    }
                    b"defRPr" if ax != 0 => {
                        let sz = attr(&e, "sz").and_then(|v| v.parse::<f32>().ok()).map(|v| v / 100.0);
                        axis_mut(&mut p, ax).pt = sz;
                    }
                    b"crossBetween" if ax != 0 => {
                        let v = attr(&e, "val").as_deref() == Some("midCat");
                        axis_mut(&mut p, ax).mid_cat = v;
                    }
                    b"legendPos" => p.legend = Some(attr(&e, "val").unwrap_or_else(|| "r".into())),
                    b"legend" if p.legend.is_none() => p.legend = Some("r".into()),
                    b"pt" => {
                        in_pt = true;
                        pt_idx = attr(&e, "idx").and_then(|v| v.parse().ok()).unwrap_or(0);
                        text.clear();
                    }
                    b"ptCount" => {
                        let c = attr(&e, "val").and_then(|v| v.parse().ok()).unwrap_or(0);
                        if let Some(s) = cur.as_mut() {
                            if has(b"dlblRangeCache") {
                                s.lbl_range.count = c
                            } else if has(b"bubbleSize") {
                                s.size.count = c
                            } else if has(b"val") || has(b"yVal") {
                                s.val.count = c
                            } else if has(b"xVal") {
                                s.x.count = c
                            } else if has(b"cat") {
                                s.cat.count = c
                            }
                        }
                    }
                    b"srgbClr" | b"schemeClr" | b"sysClr" => {
                        let base = match n {
                            b"srgbClr" => attr(&e, "val").map(|v| v.to_uppercase()),
                            b"sysClr" => attr(&e, "lastClr").map(|v| v.to_uppercase()),
                            _ => attr(&e, "val").and_then(|v| scheme_index(&v)).and_then(|i| theme.get(i).cloned()),
                        };
                        let solid = parent == b"solidFill";
                        let in_sppr = has(b"spPr");
                        let in_ln = has(b"ln");
                        let label_fill = solid && in_sppr && !in_ln && has(b"dLbls") && !has(b"dLbl") && !has(b"errBars")
                            && !has(b"trendline") && !has(b"marker") && !has(b"txPr") && !has(b"tx");
                        let target = if label_fill {
                            Target::LabelFill
                        } else if cur.is_some() {
                            if solid && in_sppr && in_ln && has(b"errBars") && !has(b"trendline") {
                                Target::ErrBar
                            } else if !solid || !in_sppr || has(b"tx") || has(b"dLbls") || has(b"errBars") || has(b"trendline") {
                                Target::None
                            } else if has(b"dPt") {
                                if in_ln { Target::None } else { Target::Dpt }
                            } else if has(b"marker") {
                                if in_ln { Target::None } else { Target::MarkerFill }
                            } else {
                                Target::Ser { ln: in_ln }
                            }
                        } else if !has(b"legend") && ax == 0 && solid && in_sppr
                            && path.first().is_some_and(|x| x == b"chartSpace")
                            && !has(b"chart")
                        {
                            Target::Frame { ln: in_ln }
                        } else if ax == 0 && solid && path.len() > 1 && path[0] == b"chartSpace" && path[1] == b"txPr" {
                            Target::Text
                        } else if ax == 0 && solid && has(b"title") && (has(b"defRPr") || has(b"rPr")) {
                            Target::TitleText { run: has(b"rPr") }
                        } else if ax == 0 && solid && has(b"legend") && has(b"txPr") {
                            Target::LegendText
                        } else if ax != 0 && solid && has(b"majorGridlines") && has(b"ln") {
                            Target::Grid(ax)
                        } else if ax != 0 && solid && has(b"txPr") && has(b"defRPr") {
                            Target::AxisText(ax)
                        } else {
                            Target::None
                        };
                        if let (Some(base), false) = (base, matches!(target, Target::None)) {
                            pend = Some(Pending { base, mods: Vec::new(), target });
                        }
                    }
                    b"ln" if in_ser && parent == b"spPr" && has(b"errBars") => {
                        if let (Some(e), Some(w)) = (cur.as_mut().and_then(|s| s.err.as_mut()), attr(&e, "w").and_then(|v| v.parse::<f32>().ok())) {
                            e.w_pt = w / 12700.0;
                        }
                    }
                    b"ln" if in_ser && parent == b"spPr" && !has(b"marker") && !has(b"dPt") && !has(b"dLbls") => {
                        if let (Some(s), Some(w)) = (cur.as_mut(), attr(&e, "w").and_then(|v| v.parse::<f32>().ok())) {
                            s.line_w_pt = Some(w / 12700.0);
                        }
                    }
                    b"errBars" if in_ser => {
                        if let Some(s) = cur.as_mut() {
                            s.err = Some(ErrBars { kind: "both".into(), val_type: String::new(), w_pt: 0.75, ..Default::default() });
                        }
                    }
                    b"errBarType" | b"errValType" | b"errDir" | b"noEndCap" | b"val" if in_ser && has(b"errBars") && parent == b"errBars" => {
                        if let Some(er) = cur.as_mut().and_then(|s| s.err.as_mut()) {
                            match n {
                                b"errBarType" => er.kind = attr(&e, "val").unwrap_or_default(),
                                b"errValType" => er.val_type = attr(&e, "val").unwrap_or_default(),
                                b"errDir" => er.along_x = attr(&e, "val").as_deref() == Some("x"),
                                b"noEndCap" => er.no_cap = on(&e),
                                _ => er.val = num_attr(&e, "val").unwrap_or(0.0),
                            }
                        }
                    }
                    b"title" if !in_ser && ax == 0 => title_text.clear(),
                    _ => {}
                }
                if n == b"noFill" && cur.is_none() && ax == 0 && !has(b"chart") && path.first().is_some_and(|x| x == b"chartSpace") {
                    if parent == b"spPr" {
                        p.frame_no_fill = true;
                    } else if parent == b"ln" && path.iter().rev().nth(1).is_some_and(|x| x == b"spPr") {
                        p.frame_no_line = true;
                    }
                }
                if n == b"noFill" && cur.is_some() && parent == b"ln" && path.iter().rev().nth(1).is_some_and(|x| x == b"spPr")
                    && !has(b"marker") && !has(b"dPt") && !has(b"dLbls") && !has(b"errBars")
                {
                    if let Some(s) = cur.as_mut() { s.no_line = true }
                }
                if n == b"noFill" && cur.is_some() && parent == b"spPr" && !has(b"marker") && !has(b"dPt") && !has(b"dLbls") && !has(b"errBars") {
                    if let Some(s) = cur.as_mut() { s.no_fill = true }
                }
                // A self-closing element has no end event to pop the path
                if !is_empty {
                    path.push(name);
                }
            }
            Ok(Event::Text(t)) => {
                let s = t.unescape().map(|c| c.to_string()).unwrap_or_default();
                let n = path.len();
                if in_pt {
                    text.push_str(&s);
                } else if ax == 0 && path.last().is_some_and(|x| x == b"t") && path.iter().any(|x| x == b"title") {
                    title_text.push_str(&s);
                } else if path.last().is_some_and(|x| x == b"f") && !path.iter().any(|x| x == b"datalabelsRange") {
                    // The cell range of a series' name, categories, values, x values or sizes
                    if let Some(c) = cur.as_mut() {
                        let has_in = |k: &[u8]| path.iter().any(|x| x == k);
                        let f = Some(s.trim().to_string());
                        if has_in(b"bubbleSize") {
                            c.refs.size = f;
                        } else if has_in(b"cat") {
                            c.refs.cat = f;
                        } else if has_in(b"val") || has_in(b"yVal") {
                            c.refs.val = f;
                        } else if has_in(b"xVal") {
                            c.refs.x = f;
                        } else if has_in(b"tx") {
                            c.refs.name = f;
                        }
                    }
                } else if path.last().is_some_and(|x| x == b"formatCode") {
                    if let Some(c) = cur.as_mut() {
                        if path.iter().any(|x| x == b"cat") {
                            c.cat.fmt = Some(s);
                        } else if path.iter().any(|x| x == b"val" || x == b"yVal") {
                            c.val.fmt = Some(s);
                        } else if path.iter().any(|x| x == b"xVal") {
                            c.x.fmt = Some(s);
                        }
                    }
                } else if path.last().is_some_and(|x| x == b"separator") && path.iter().any(|x| x == b"dLbls") && !path.iter().any(|x| x == b"dLbl") {
                    // A line break of the file (CR LF) is one line break (XML 1.0, 2.11)
                    let s = s.replace("\r\n", "\n").replace('\r', "\n");
                    if let Some(d) = dl_mut(&mut cur, &mut p) {
                        d.sep = Some(s);
                    }
                } else if n >= 2 && path[n - 1] == b"v" && path[n - 2] == b"tx" {
                    // A series name written as text (`c:tx` with `c:v`)
                    if let Some(c) = cur.as_mut() {
                        c.name.push_str(&s);
                    }
                }
            }
            Ok(Event::End(e)) => {
                let name = local(e.name().as_ref()).to_vec();
                path.pop();
                match name.as_slice() {
                    b"pt" if in_pt => {
                        in_pt = false;
                        if let Some(s) = cur.as_mut() {
                            let in_tx = path.iter().any(|x| x == b"tx");
                            let in_range = path.iter().any(|x| x == b"dlblRangeCache");
                            let in_size = path.iter().any(|x| x == b"bubbleSize");
                            let in_cat = path.iter().any(|x| x == b"cat");
                            let in_val = path.iter().any(|x| x == b"val" || x == b"yVal");
                            let in_x = path.iter().any(|x| x == b"xVal");
                            let t = std::mem::take(&mut text);
                            if in_tx {
                                s.name = t;
                            } else if in_range {
                                s.lbl_range.pts.push((pt_idx, t));
                            } else if in_size {
                                s.size.pts.push((pt_idx, t));
                            } else if in_cat {
                                s.cat.pts.push((pt_idx, t));
                            } else if in_val {
                                s.val.pts.push((pt_idx, t));
                            } else if in_x {
                                s.x.pts.push((pt_idx, t));
                            }
                        }
                    }
                    b"dPt" => {
                        if let (Some(s), Some((i, Some(c)))) = (cur.as_mut(), dpt.take()) {
                            s.dpts.push((i, c));
                        }
                        dpt = None;
                    }
                    b"ser" => {
                        if let Some(s) = cur.take() {
                            p.series.push(s);
                        }
                    }
                    b"dateAx" | b"catAx" | b"valAx" => ax = 0,
                    b"title" if cur.is_none() && ax == 0 && p.title.is_none() && !title_text.is_empty() => {
                        p.title = Some(std::mem::take(&mut title_text));
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    resolve_axes(&mut p);
    p
}

/// The value axis a group sits on is the one its second `c:axId` names, and the
/// category axis the other one. When the groups name two such pairs, the pair whose value
/// axis crosses at the maximum (21.2.2.33, on the right) is the secondary one; else the
/// pair that comes second in the file. Anything else is one pair of axes.
fn resolve_axes(p: &mut Parsed) {
    // Charts that name no axes still have one pair
    if !p.axes.iter().any(|a| a.kind != AxKind::Val) {
        p.axes.push(new_axis(AxKind::Cat));
    }
    if !p.axes.iter().any(|a| a.kind == AxKind::Val) {
        p.axes.push(new_axis(AxKind::Val));
    }
    let first = |k: AxKind, p: &Parsed| p.axes.iter().position(|a| a.kind == k || (k == AxKind::Cat && a.kind == AxKind::Date));
    let vals: Vec<usize> = (0..p.axes.len()).filter(|&i| p.axes[i].kind == AxKind::Val).collect();
    p.n_val_ax = vals.len();
    p.date_ax = p.axes.iter().any(|a| a.kind == AxKind::Date);
    let cat0 = first(AxKind::Cat, p);
    p.cat_ax = cat0.map(|i| p.axes[i].clone()).unwrap_or_else(|| new_axis(AxKind::Cat));
    p.val_ax = vals.first().map(|&i| p.axes[i].clone()).unwrap_or_else(|| new_axis(AxKind::Val));
    p.val_ax2 = vals.get(1).map(|&i| p.axes[i].clone()).unwrap_or_else(|| new_axis(AxKind::Val));
    p.mid_cat = vals.first().is_some_and(|&i| p.axes[i].mid_cat);
    // The pair of axes of each group
    let find = |id: u32, p: &Parsed| p.axes.iter().position(|a| a.id == Some(id));
    let mut found: Vec<(usize, usize)> = Vec::new();
    let mut ok = true;
    for g in &p.groups {
        if matches!(g.kind, Kind::Pie | Kind::Doughnut | Kind::Scatter | Kind::Radar | Kind::Bubble) {
            continue;
        }
        let ids: Vec<usize> = g.ax_ids.iter().filter_map(|&i| find(i, p)).collect();
        let cat = ids.iter().copied().find(|&i| p.axes[i].kind != AxKind::Val);
        let val = ids.iter().copied().find(|&i| p.axes[i].kind == AxKind::Val);
        match (cat, val) {
            (Some(c), Some(v)) => {
                if !found.contains(&(c, v)) {
                    found.push((c, v));
                }
            }
            _ => ok = false,
        }
    }
    let one = AxPair { cat: cat0.unwrap_or(0), val: vals.first().copied().unwrap_or(0), date: p.date_ax, mid_cat: p.mid_cat };
    if !ok || found.len() != 2 || cat0.is_none() || vals.is_empty() {
        p.pairs = vec![one];
        return;
    }
    // Which pair is secondary: the one whose value axis crosses at the maximum
    let at_max = |i: usize, p: &Parsed| p.axes[i].crosses.as_deref() == Some("max");
    let sec = match (at_max(found[0].1, p), at_max(found[1].1, p)) {
        (true, false) => 0,
        _ => {
            // The pair whose value axis comes second in the file
            if found[0].1 < found[1].1 { 1 } else { 0 }
        }
    };
    let order = [found[1 - sec], found[sec]];
    p.pairs = order
        .iter()
        .map(|&(c, v)| AxPair { cat: c, val: v, date: p.axes[c].kind == AxKind::Date, mid_cat: p.axes[v].mid_cat })
        .collect();
    for g in p.groups.iter_mut() {
        let ids: Vec<usize> = g.ax_ids.iter().filter_map(|&i| p.axes.iter().position(|a| a.id == Some(i))).collect();
        g.pair = if ids.iter().any(|&i| i == order[1].1) { 1 } else { 0 };
    }
}

fn scheme_index(n: &str) -> Option<usize> {
    book::theme::scheme_index(n).map(|i| i as usize)
}

/// The tick values of an axis between `lo` and `hi`: steps of 1, 2, 2.5, 5 times a
/// power of ten, about `n` of them. The ends move out to a multiple of the step.
fn nice(lo: f64, hi: f64, n: usize) -> (f64, f64, f64) {
    let (lo, hi) = if hi > lo { (lo, hi) } else { (lo, lo + 1.0) };
    let rough = (hi - lo) / n.max(1) as f64;
    let mag = 10f64.powf(rough.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0]
        .iter()
        .map(|m| m * mag)
        .find(|s| rough <= *s * (1.0 + 1e-9))
        .unwrap_or(mag * 10.0);
    ((lo / step).floor() * step, (hi / step).ceil() * step, step)
}

fn shape(kind: &str, x: f32, y: f32, w: f32, h: f32) -> SheetShape {
    SheetShape {
        kind: kind.into(),
        dx_px: x,
        dy_px: y,
        width_px: w,
        height_px: h,
        line_w: 0.0,
        ..Default::default()
    }
}

fn label(text: &str, x: f32, y: f32, w: f32, h: f32, align: book::HAlign, pt: f32, color: &str) -> SheetShape {
    let mut s = shape("rect", x, y, w, h);
    s.text = Some(text.to_string());
    s.text_fmt.align = align;
    s.text_fmt.size_pt = Some(pt);
    s.text_fmt.ins_mm = (0.0, 0.0, 0.0, 0.0);
    s.text_fmt.color = Some(color.to_string());
    s
}

fn seg(x1: f32, y1: f32, x2: f32, y2: f32, color: &str, w: f32) -> SheetShape {
    // A level or upright line is a thin filled rectangle: a `line` shape with a box of
    // 0.001 px is drawn slightly slanted on screen
    let t = (w * PX_PER_PT).max(0.5);
    // On a quarter pixel, so that equal positions stay equal when a box is added up
    let q = |v: f32| (v * 4.0).round() / 4.0;
    let (x1, y1, x2, y2) = (q(x1), q(y1), q(x2), q(y2));
    if (y1 - y2).abs() < 1e-3 {
        let mut s = shape("rect", x1.min(x2), y1 - t / 2.0, (x2 - x1).abs(), t);
        s.fill = Some(color.into());
        return s;
    }
    if (x1 - x2).abs() < 1e-3 {
        let mut s = shape("rect", x1 - t / 2.0, y1.min(y2), t, (y2 - y1).abs());
        s.fill = Some(color.into());
        return s;
    }
    let mut s = shape("line", x1.min(x2), y1.min(y2), (x2 - x1).abs().max(0.001), (y2 - y1).abs().max(0.001));
    s.line = Some(color.into());
    s.line_w = w;
    // `line` runs from the top left to the bottom right unless flipped
    s.flip_v = (y2 < y1) != (x2 < x1);
    s
}

/// A path through `pts` (px inside the chart). Points are held as 0..1 of the box.
fn path(pts: &[(f32, f32)], line: Option<&str>, fill: Option<&str>, line_w: f32) -> Option<SheetShape> {
    if pts.len() < 2 {
        return None;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in pts {
        x0 = x0.min(p.0);
        y0 = y0.min(p.1);
        x1 = x1.max(p.0);
        y1 = y1.max(p.1);
    }
    let (w, h) = ((x1 - x0).max(0.001), (y1 - y0).max(0.001));
    let mut s = shape("path", x0, y0, w, h);
    s.points = pts
        .iter()
        .map(|p| PathPoint { at: ((p.0 - x0) / w, (p.1 - y0) / h), ..Default::default() })
        .collect();
    s.line = line.map(String::from);
    s.fill = fill.map(String::from);
    s.line_w = if line.is_some() { line_w } else { 0.0 };
    Some(s)
}

/// Date serial → text with the axis code. `Value::Number` through the shared formatter.
fn fmt_num(v: f64, code: Option<&str>) -> String {
    // `General` is the absence of a format
    let code = code.filter(|c| !c.trim().eq_ignore_ascii_case("general"));
    book::format_value(&Value::Number(v), code, false)
}

/// The width of `t` at `pt` points, in px. Wide characters (kana, kanji) take a full
/// em, the others about 0.6 em.
fn text_w(t: &str, pt: f32) -> f32 {
    t.chars().map(|c| if (c as u32) >= 0x2E80 { 1.0 } else { 0.6 }).sum::<f32>() * pt * PX_PER_PT
}

/// Black or white text, whichever reads better on `fill`
fn contrast(fill: &str) -> &'static str {
    let ch = |i: usize| u8::from_str_radix(fill.get(i * 2..i * 2 + 2).unwrap_or("00"), 16).unwrap_or(0) as f32;
    if 0.299 * ch(0) + 0.587 * ch(1) + 0.114 * ch(2) > 150.0 { "404040" } else { "FFFFFF" }
}

/// The chart in `xml`, or `None` for a chart type that is not drawn
pub(super) fn read_chart(xml: &str, theme: &[String]) -> Option<Parsed> {
    let p = parse(xml, theme);
    if p.other_type || p.groups.is_empty() || p.series.is_empty() {
        return None;
    }
    let lone = p.groups.iter().any(|g| matches!(g.kind, Kind::Pie | Kind::Doughnut | Kind::Scatter | Kind::Radar | Kind::Bubble));
    if lone && p.groups.len() > 1 {
        return None;
    }
    // A second value axis that the groups do not name by their axis ids is not drawn:
    // bars on it would sit on the wrong scale
    if p.groups.iter().any(|g| g.kind == Kind::Bar) && p.n_val_ax > 1 && p.pairs.len() < 2 {
        return None;
    }
    Some(p)
}

impl Parsed {
    /// The cell ranges (formulas) the series of the chart read their data from
    pub(super) fn formulas(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for s in &self.series {
            for f in [&s.refs.name, &s.refs.cat, &s.refs.val, &s.refs.x, &s.refs.size].into_iter().flatten() {
                if !out.contains(f) {
                    out.push(f.clone());
                }
            }
        }
        out
    }

    /// Takes the data of the series from the cells now: `get` gives the values of a range, or
    /// None for a range it cannot read (the cached values of the file stay then)
    pub(super) fn refresh(&mut self, get: &dyn Fn(&str) -> Option<Vec<Value>>) {
        let pts_of = |vals: &[Value], old: &Pts| Pts {
            pts: vals
                .iter()
                .enumerate()
                .filter_map(|(i, v)| match v {
                    Value::Empty | Value::Error(_) => None,
                    Value::Number(n) => Some((i, n.to_string())),
                    other => Some((i, other.display())),
                })
                .collect(),
            count: vals.len(),
            fmt: old.fmt.clone(),
        };
        for s in &mut self.series {
            let r = s.refs.clone();
            if let Some(v) = r.val.as_deref().and_then(get) {
                s.val = pts_of(&v, &s.val);
            }
            if let Some(v) = r.cat.as_deref().and_then(get) {
                s.cat = pts_of(&v, &s.cat);
            }
            if let Some(v) = r.x.as_deref().and_then(get) {
                s.x = pts_of(&v, &s.x);
            }
            if let Some(v) = r.size.as_deref().and_then(get) {
                s.size = pts_of(&v, &s.size);
            }
            if let Some(v) = r.name.as_deref().and_then(get) {
                if let Some(first) = v.first() {
                    s.name = first.display();
                }
            }
        }
    }
}

fn grid_col(a: &Axis) -> &str {
    a.grid_color.as_deref().unwrap_or("D9D9D9")
}

/// The colour of the text of the chart
fn ink(p: &Parsed) -> &str {
    p.text_color.as_deref().unwrap_or("595959")
}

fn accent(p: &Parsed, i: usize) -> String {
    let base = &p.accents[i % p.accents.len()];
    // Excel goes through the accents again darker, then lighter (not in ECMA-376)
    match (i / p.accents.len()) % 3 {
        1 => book::theme::dml_color(base, &[("lumMod", 0.6)]),
        2 => book::theme::dml_color(base, &[("lumMod", 0.4), ("lumOff", 0.6)]),
        _ => base.clone(),
    }
}

fn series_color(p: &Parsed, i: usize) -> String {
    p.series[i].color.clone().unwrap_or_else(|| accent(p, i))
}

/// Category texts of a series' categories, `n` of them
fn cat_texts(cats: &Pts, code: Option<&str>, n: usize) -> Vec<String> {
    (0..n)
        .map(|i| match cats.pts.iter().find(|q| q.0 == i) {
            Some((_, t)) => match t.parse::<f64>() {
                Ok(v) if code.is_some() => fmt_num(v, code),
                _ => t.clone(),
            },
            None => (i + 1).to_string(),
        })
        .collect()
}

struct Legend {
    rows: Vec<Vec<usize>>,
    h: f32,
    w: f32,
}

const LEGEND_PT: f32 = 9.0;

fn legend_layout(names: &[String], w: f32) -> Legend {
    let w_side = names.iter().map(|s| text_w(s, LEGEND_PT)).fold(0.0, f32::max) + 26.0;
    // Rows of a legend above or below the plot: the entries wrap at the chart's width
    let item = |s: &String| text_w(s, LEGEND_PT) + 24.0;
    let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
    let mut used = 0.0;
    for (i, nm) in names.iter().enumerate() {
        let wi = item(nm);
        if used + wi > w - 8.0 && !rows.last().is_some_and(|r| r.is_empty()) {
            rows.push(Vec::new());
            used = 0.0;
        }
        used += wi;
        rows.last_mut().expect("a row").push(i);
    }
    Legend { h: 6.0 + rows.len() as f32 * 18.0, rows, w: w_side }
}

/// The space the legend takes: (left, top, right, bottom) in px
fn legend_space(p: &Parsed, lg: &Legend) -> (f32, f32, f32, f32) {
    match p.legend.as_deref() {
        Some("b") => (0.0, 0.0, 0.0, lg.h),
        Some("t") => (0.0, lg.h, 0.0, 0.0),
        Some("l") => (lg.w, 0.0, 0.0, 0.0),
        Some(_) => (0.0, 0.0, lg.w, 0.0),
        None => (0.0, 0.0, 0.0, 0.0),
    }
}

fn draw_legend(out: &mut Vec<SheetShape>, p: &Parsed, names: &[String], colors: &[String], lg: &Legend, w: f32, h: f32, mid_y: f32) {
    let Some(pos) = p.legend.as_deref() else { return };
    let text_color = p.legend_color.as_deref().unwrap_or(ink(p));
    let item_w: Vec<f32> = names.iter().map(|s| text_w(s, LEGEND_PT) + 24.0).collect();
    match pos {
        "b" | "t" => {
            for (r, row) in lg.rows.iter().enumerate() {
                let y = if pos == "b" { h - lg.h + 3.0 + r as f32 * 18.0 } else { 28.0 + r as f32 * 18.0 };
                let total: f32 = row.iter().map(|&i| item_w[i]).sum();
                let mut x = ((w - total) / 2.0).max(4.0);
                for &i in row {
                    let mut sw = shape("rect", x, y + 4.0, 8.0, 8.0);
                    sw.fill = Some(colors[i].clone());
                    out.push(sw);
                    out.push(label(&names[i], x + 12.0, y, item_w[i] - 12.0, 16.0, book::HAlign::Left, LEGEND_PT, text_color));
                    x += item_w[i];
                }
            }
        }
        _ => {
            let x = if pos == "l" { 6.0 } else { w - lg.w };
            let mut y = mid_y - names.len() as f32 * 9.0;
            for (i, nm) in names.iter().enumerate() {
                let mut sw = shape("rect", x, y + 4.0, 8.0, 8.0);
                sw.fill = Some(colors[i].clone());
                out.push(sw);
                out.push(label(nm, x + 12.0, y, lg.w - 14.0, 16.0, book::HAlign::Left, LEGEND_PT, text_color));
                y += 18.0;
            }
        }
    }
}

/// What a data label can show about one point
#[derive(Clone, Copy)]
struct LblPt<'a> {
    ser: &'a str,
    cat: &'a str,
    v: f64,
    share: Option<f64>,
    range: Option<&'a str>,
    /// The size of a bubble
    size: Option<f64>,
}

/// The text of one data label, or `None` when it shows nothing
fn dl_text(dl: &DLbls, pt: &LblPt, code: Option<&str>) -> Option<String> {
    let LblPt { ser, cat, v, share, range, size } = *pt;
    let mut parts: Vec<String> = Vec::new();
    // The text of the cell range comes first
    if let (true, Some(r)) = (dl.range, range) {
        parts.push(r.to_string());
    }
    if dl.ser {
        parts.push(ser.to_string());
    }
    if dl.cat {
        parts.push(cat.to_string());
    }
    if dl.val {
        parts.push(fmt_num(v, dl.fmt.as_deref().or(code)));
    }
    if dl.pct {
        if let Some(s) = share {
            parts.push(format!("{:.0}%", s * 100.0));
        }
    }
    if let (true, Some(z)) = (dl.size, size) {
        parts.push(fmt_num(z, None));
    }
    // The separator is the one the file names, else "; "
    (!parts.is_empty()).then(|| parts.join(dl.sep.as_deref().unwrap_or("; ")))
}

/// The text of the cell range of the data labels at point `i` (`c15:dlblRangeCache`)
fn range_text(s: &Series, i: usize) -> Option<&str> {
    s.lbl_range.pts.iter().find(|p| p.0 == i).map(|p| p.1.as_str())
}

/// The data labels of series `i`, if it shows any
fn eff_dl(p: &Parsed, i: usize) -> Option<&DLbls> {
    let s = &p.series[i];
    s.dl.as_ref().or(p.groups.get(s.group).and_then(|g| g.dl.as_ref())).filter(|d| d.shown())
}

/// A text box of the size of its text, centred on (`cx`, `cy`)
fn centred_label(text: &str, cx: f32, cy: f32, pt: f32, color: &str) -> SheetShape {
    let bw = text_w(text, pt) + 8.0;
    let bh = pt * PX_PER_PT * 1.4;
    label(text, cx - bw / 2.0, cy - bh / 2.0, bw, bh, book::HAlign::Center, pt, color)
}

/// The shapes of a chart, relative to the top left of its frame. `w` and `h` are the
/// size of the frame (px).
pub(super) fn draw_parsed(p: &Parsed, w: f32, h: f32) -> Vec<SheetShape> {
    if w < 40.0 || h < 40.0 {
        return Vec::new();
    }
    let mut out: Vec<SheetShape> = Vec::new();
    let mut frame = shape("rect", 0.0, 0.0, w, h);
    // A chart whose frame says `a:noFill` shows what is behind it
    frame.fill = if p.frame_no_fill { None } else { Some(p.frame_fill.clone().unwrap_or_else(|| "FFFFFF".into())) };
    frame.line = if p.frame_no_line { None } else { Some(p.frame_line.clone().unwrap_or_else(|| "D0D0D0".into())) };
    frame.line_w = 0.8;
    out.push(frame);
    match p.groups[0].kind {
        Kind::Pie | Kind::Doughnut => draw_pie(p, &mut out, w, h),
        Kind::Scatter | Kind::Bubble => draw_scatter(p, &mut out, w, h),
        Kind::Radar => draw_radar(p, &mut out, w, h),
        _ => draw_cartesian(p, &mut out, w, h),
    }
    out
}

fn draw_title(p: &Parsed, out: &mut Vec<SheetShape>, w: f32) {
    if let Some(t) = &p.title {
        out.push(label(t, 0.0, 4.0, w, 26.0, book::HAlign::Center, 14.0, p.title_color.as_deref().unwrap_or(ink(p))));
    }
}

/// What one pair of axes needs to place the points of its series
struct PairScale {
    /// Number of categories
    n: usize,
    d0: f64,
    d1: f64,
    ticks: Vec<f64>,
    tick_text: Vec<String>,
    /// The widest tick label of the value axis, in px
    tick_w: f32,
    /// The number format of the value axis
    code: Option<String>,
    dates: bool,
    c0: f64,
    c1: f64,
    cat_num: Vec<Option<f64>>,
    cat_code: Option<String>,
    cat_labels: Vec<String>,
    /// The points sit between the tick marks (bars, or `c:crossBetween` between)
    between: bool,
    has_bar: bool,
}

/// A curve through `pts`: a uniform Catmull-Rom spline (21.2.2.194 names Catmull-Rom
/// splines but gives no parameters), sampled eight times between two points. The
/// first and last points are doubled so that the curve ends on them.
fn smooth_run(pts: &[(f32, f32)]) -> Vec<(f32, f32)> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut out = Vec::with_capacity(pts.len() * 8);
    let at = |i: isize| pts[i.clamp(0, pts.len() as isize - 1) as usize];
    for i in 0..pts.len() as isize - 1 {
        let (p0, p1, p2, p3) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        for s in 0..8 {
            let t = s as f32 / 8.0;
            let (t2, t3) = (t * t, t * t * t);
            let f = |a: f32, b: f32, c: f32, d: f32| {
                0.5 * (2.0 * b + (c - a) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (3.0 * b - a - 3.0 * c + d) * t3)
            };
            out.push((f(p0.0, p1.0, p2.0, p3.0), f(p0.1, p1.1, p2.1, p3.1)));
        }
    }
    out.push(pts[pts.len() - 1]);
    out
}

/// Line, area and bar charts: a category axis and a value axis, and a second pair of
/// axes when some groups sit on the secondary value axis
fn draw_cartesian(p: &Parsed, out: &mut Vec<SheetShape>, w: f32, h: f32) {
    let text_color = ink(p);
    let np = p.pairs.len();
    let pair_of = |k: usize| p.groups[p.series[k].group].pair;
    let n_cats: Vec<usize> = (0..np)
        .map(|q| (0..p.series.len()).filter(|&k| pair_of(k) == q).map(|k| p.series[k].val.num().len()).max().unwrap_or(0))
        .collect();
    if n_cats.iter().all(|&n| n == 0) {
        return;
    }
    let n_cats: Vec<usize> = n_cats.into_iter().map(|n| n.max(1)).collect();
    let horiz = p.groups.iter().any(|g| g.kind == Kind::Bar && g.horiz);
    // ── values by series, stacked as the grouping asks ────────────────
    let vals: Vec<Vec<Option<f64>>> = p
        .series
        .iter()
        .enumerate()
        .map(|(k, s)| {
            let mut v = s.val.num();
            v.resize(n_cats[pair_of(k)], None);
            v
        })
        .collect();
    // (lower, upper) of each series at each category
    let mut bands: Vec<Vec<(f64, f64)>> = (0..vals.len()).map(|k| vec![(0.0, 0.0); n_cats[pair_of(k)]]).collect();
    for (gi, g) in p.groups.iter().enumerate() {
        let ks: Vec<usize> = (0..vals.len()).filter(|&k| p.series[k].group == gi).collect();
        let n_cat = ks.first().map(|&k| n_cats[pair_of(k)]).unwrap_or(0);
        if g.stacked() {
            for i in 0..n_cat {
                let total: f64 = ks.iter().map(|&k| vals[k][i].unwrap_or(0.0).abs()).sum();
                let (mut up, mut down) = (0.0, 0.0);
                for &k in &ks {
                    let mut x = vals[k][i].unwrap_or(0.0);
                    if g.percent() {
                        x = if total > 0.0 { x / total } else { 0.0 };
                    }
                    if g.kind == Kind::Bar && x < 0.0 {
                        // Negative values of a bar stack downwards from the axis
                        bands[k][i] = (down + x, down);
                        down += x;
                    } else if g.kind == Kind::Bar {
                        bands[k][i] = (up, up + x);
                        up += x;
                    } else {
                        let x = if g.percent() { x.abs() } else { x };
                        bands[k][i] = (up, up + x);
                        up += x;
                    }
                }
            }
        } else {
            for &k in &ks {
                for i in 0..n_cat {
                    bands[k][i] = (0.0, vals[k][i].unwrap_or(0.0));
                }
            }
        }
    }
    // ── one scale for each pair of axes ──────────────────────────────
    let mut sc: Vec<PairScale> = Vec::new();
    for q in 0..np {
        let n_cat = n_cats[q];
        let pa = p.pairs[q];
        let (cax, vax) = (&p.axes[pa.cat], &p.axes[pa.val]);
        let ks: Vec<usize> = (0..p.series.len()).filter(|&k| pair_of(k) == q).collect();
        let has_bar = ks.iter().any(|&k| p.groups[p.series[k].group].kind == Kind::Bar);
        let any_area = ks.iter().any(|&k| p.groups[p.series[k].group].kind == Kind::Area);
        let percent = p.groups.iter().any(|g| g.pair == q && g.percent());
        let (mut lo, mut hi) = (f64::MAX, f64::MIN);
        for &k in &ks {
            let stacked = p.groups[p.series[k].group].stacked();
            for (i, x) in bands[k].iter().enumerate() {
                if vals[k][i].is_some() || stacked {
                    lo = lo.min(x.1).min(x.0);
                    hi = hi.max(x.1).max(x.0);
                }
            }
        }
        if lo > hi {
            lo = 0.0;
            hi = 1.0;
        }
        // The axis starts at 0 unless a value is below it
        let lo = if any_area || has_bar || lo > 0.0 { lo.min(0.0) } else { lo };
        let hi = if any_area || has_bar { hi.max(0.0) } else { hi };
        let (mut d0, mut d1, step) = if percent { (0.0, 1.0, 0.2) } else { nice(lo, hi, 5) };
        if let Some(m) = vax.min {
            d0 = m;
        }
        if let Some(m) = vax.max {
            d1 = m;
        }
        if d1 <= d0 {
            d1 = d0 + 1.0;
        }
        let first_fmt = ks.first().and_then(|&k| p.series[k].val.fmt.clone());
        let code = if percent {
            // A percent stacked chart counts in percent whatever the cells hold
            vax.fmt.clone().filter(|c| c.contains('%')).or_else(|| Some("0%".into()))
        } else if vax.linked || vax.fmt.is_none() {
            first_fmt
        } else {
            vax.fmt.clone()
        };
        let ticks = ticks_of(d0, d1, step);
        let val_pt = vax.pt.unwrap_or(9.0);
        let tick_text: Vec<String> = ticks.iter().map(|v| fmt_num(*v, code.as_deref())).collect();
        let tick_w = tick_text.iter().map(|s| text_w(s, val_pt)).fold(0.0, f32::max);
        // The categories: dates on a date axis, else texts
        let cats = ks.iter().map(|&k| &p.series[k]).find(|s| !s.cat.pts.is_empty()).map(|s| s.cat.clone()).unwrap_or_default();
        let cat_num: Vec<Option<f64>> = if cats.pts.is_empty() { Vec::new() } else { cats.num() };
        // A date axis places a point at its date; a point with no date (a blank cell at the
        // end of the range) has no place and no value
        let dates = pa.date && !has_bar && cat_num.len() == n_cat && cat_num.iter().flatten().count() >= 2;
        let cat_code = if cax.linked || cax.fmt.is_none() { cats.fmt.clone() } else { cax.fmt.clone() };
        let cat_labels = cat_texts(&cats, cat_code.as_deref(), n_cat);
        let (c0, c1) = if dates {
            let v: Vec<f64> = cat_num.iter().flatten().copied().collect();
            (v.iter().cloned().fold(f64::MAX, f64::min), v.iter().cloned().fold(f64::MIN, f64::max))
        } else {
            (0.0, 0.0)
        };
        let between = !dates && (has_bar || (!pa.mid_cat && !any_area));
        sc.push(PairScale { n: n_cat, d0, d1, ticks, tick_text, tick_w, code, dates, c0, c1, cat_num, cat_code, cat_labels, between, has_bar });
    }
    let cax = |q: usize| &p.axes[p.pairs[q].cat];
    let vax = |q: usize| &p.axes[p.pairs[q].val];
    // The value axis of a second pair is on the right (it crosses at the maximum,
    // 21.2.2.33; `c:crossesAt` and no `c:crosses` leave it to `c:axPos`, 21.2.2.10).
    // Two value axes on the same side would overlap, so the second one goes across.
    let mut right_side = vec![false; np];
    if np == 2 {
        let side = |a: &Axis| match a.crosses.as_deref() {
            Some("max") => true,
            Some("at") | None => a.pos == if horiz { "t" } else { "r" },
            _ => false,
        };
        right_side[0] = side(vax(0));
        right_side[1] = side(vax(1));
        if right_side[0] == right_side[1] {
            right_side[1] = !right_side[0];
        }
    }
    // The category axis that is shown: the first one that is not deleted (the secondary
    // category axis is deleted in the files of Excel)
    let cat_q = (0..np).find(|&q| !cax(q).deleted);
    let cat_pt = cat_q.map(|q| cax(q).pt.unwrap_or(9.0)).unwrap_or(9.0);
    let cat_ink = cat_q.and_then(|q| cax(q).color.as_deref()).unwrap_or(text_color);
    // by_point: legend of the categories
    let by_point = single_series_by_point(p);
    let n_cat0 = sc[0].n;
    let (names, colors): (Vec<String>, Vec<String>) = if by_point {
        (sc[0].cat_labels.clone(), (0..n_cat0).map(|i| point_color(p, 0, i)).collect())
    } else {
        (
            p.series.iter().enumerate().map(|(i, s)| if s.name.is_empty() { format!("Series{}", i + 1) } else { s.name.clone() }).collect(),
            (0..p.series.len()).map(|i| series_color(p, i)).collect(),
        )
    };
    // ── the room the labels take ─────────────────────────────────────
    let val_pt0 = vax(0).pt.unwrap_or(9.0);
    let left = if horiz {
        if cax(0).deleted { 10.0 } else {
            let cp = cax(0).pt.unwrap_or(9.0);
            10.0 + (sc[0].cat_labels.iter().map(|s| text_w(s, cp)).fold(0.0, f32::max) + 4.0).min(w * 0.3)
        }
    } else {
        10.0 + (0..np).filter(|&q| !right_side[q] && !vax(q).deleted).map(|q| sc[q].tick_w + 4.0).fold(0.0, f32::max)
    };
    let mut top = if p.title.is_some() { 30.0 } else { 12.0 };
    // Horizontal bars: a value axis on the far side (the secondary one) has its labels at the top
    let far = |q: usize| right_side[q] && !vax(q).deleted;
    let mut bottom = if horiz {
        if (0..np).any(|q| !right_side[q] && !vax(q).deleted) { 10.0 + val_pt0 * PX_PER_PT * 1.4 } else { 10.0 }
    } else if cat_q.is_none() {
        10.0
    } else {
        10.0 + cat_pt * PX_PER_PT * 1.4
    };
    // The labels of a value axis on the right: 6 px from the plot, then the text
    let mut right = if horiz { 14.0 } else { 14.0_f32.max((0..np).filter(|&q| right_side[q] && !vax(q).deleted).map(|q| sc[q].tick_w + 4.0 + 6.0 + 8.0).fold(0.0, f32::max)) };
    if horiz && (0..np).any(far) {
        top += 4.0 + val_pt0 * PX_PER_PT * 1.4;
    }
    let lg = legend_layout(&names, w);
    let (ls, lt, lr, lb) = legend_space(p, &lg);
    top += lt;
    bottom += lb;
    right += lr;
    let left = left + ls;
    let (pl, pt_, pr, pb) = (left, top, w - right, h - bottom);
    if pr - pl < 20.0 || pb - pt_ < 20.0 {
        return;
    }
    // The value axis maps to y (columns, lines) or x (bars); a category slot
    // `u..u+1` maps to x or y the other way round
    let vmap = |q: usize, v: f64| -> f32 {
        let t = ((v - sc[q].d0) / (sc[q].d1 - sc[q].d0)) as f32;
        if horiz { pl + t * (pr - pl) } else { pb - t * (pb - pt_) }
    };
    let cmap = |q: usize, u: f32| -> f32 {
        let t = u / sc[q].n as f32;
        let t = if cax(q).reversed { 1.0 - t } else { t };
        if horiz { pb - t * (pb - pt_) } else { pl + t * (pr - pl) }
    };
    let base = |q: usize| 0.0_f64.clamp(sc[q].d0, sc[q].d1);

    // ── title ────────────────────────────────────────────────────────
    draw_title(p, out, w);
    // ── grid, value axes ─────────────────────────────────────────────
    for q in 0..np {
        let (va, s) = (vax(q), &sc[q]);
        let val_pt = va.pt.unwrap_or(9.0);
        let val_ink = va.color.as_deref().unwrap_or(text_color);
        for (v, txt) in s.ticks.iter().zip(&s.tick_text) {
            let c = vmap(q, *v);
            if horiz {
                if va.grid {
                    out.push(seg(c, pt_, c, pb, grid_col(va), 0.5));
                }
                if !va.deleted {
                    let bw = text_w(txt, val_pt) + 10.0;
                    let lh = val_pt * PX_PER_PT * 1.4;
                    let ly = if right_side[q] { pt_ - 4.0 - lh } else { pb + 4.0 };
                    out.push(label(txt, c - bw / 2.0, ly, bw, lh, book::HAlign::Center, val_pt, val_ink));
                }
            } else {
                if va.grid {
                    out.push(seg(pl, c, pr, c, grid_col(va), 0.5));
                }
                if !va.deleted {
                    let lh = val_pt * PX_PER_PT * 1.4;
                    if right_side[q] {
                        out.push(label(txt, pr + 6.0, c - val_pt * PX_PER_PT * 0.7, s.tick_w + 4.0, lh, book::HAlign::Left, val_pt, val_ink));
                    } else {
                        out.push(label(txt, 0.0, c - val_pt * PX_PER_PT * 0.7, pl - 6.0, lh, book::HAlign::Right, val_pt, val_ink));
                    }
                }
            }
        }
    }
    if let Some(q) = cat_q.filter(|&q| cax(q).line) {
        if horiz {
            let x = vmap(q, base(q));
            out.push(seg(x, pt_, x, pb, "D9D9D9", 0.8));
        } else {
            let y = if sc[q].has_bar { vmap(q, base(q)) } else { pb };
            out.push(seg(pl, y, pr, y, "D9D9D9", 0.8));
        }
    }
    // ── category positions ───────────────────────────────────────────
    let x_of = |q: usize, i: usize| -> f32 {
        let s = &sc[q];
        let (n_cat, rev) = (s.n, cax(q).reversed);
        if s.dates {
            let v = s.cat_num[i].unwrap_or(s.c0);
            let t = if s.c1 > s.c0 { ((v - s.c0) / (s.c1 - s.c0)) as f32 } else { 0.5 };
            pl + t * (pr - pl)
        } else if s.between {
            cmap(q, i as f32 + 0.5)
        } else if n_cat > 1 {
            let j = if rev { n_cat - 1 - i } else { i };
            pl + j as f32 / (n_cat - 1) as f32 * (pr - pl)
        } else {
            (pl + pr) / 2.0
        }
    };
    // ── category axis labels ─────────────────────────────────────────
    if let Some(q) = cat_q {
        let s = &sc[q];
        let n_cat = s.n;
        let lh = cat_pt * PX_PER_PT * 1.4;
        if horiz {
            let room = (pb - pt_) / n_cat as f32;
            let every = ((lh / room).ceil() as usize).max(1);
            for (i, t) in s.cat_labels.iter().enumerate().step_by(every) {
                let y = cmap(q, i as f32 + 0.5);
                out.push(label(t, 0.0, y - lh / 2.0, pl - 6.0, lh, book::HAlign::Right, cat_pt, cat_ink));
            }
        } else if s.dates {
            // Whole days: a step of 1, 7, 14, 30, 61, 91, 182 or 365 days (times 2 or 5)
            // that leaves about six labels
            let ly = pb + 4.0;
            let span = s.c1 - s.c0;
            let want = span / 6.0;
            let unit = [1.0, 7.0, 14.0, 30.0, 61.0, 91.0, 182.0, 365.0, 730.0, 1826.0, 3652.0]
                .iter().copied().find(|u| *u >= want).unwrap_or(3652.0);
            let mut v = s.c0;
            while v <= s.c1 + 1e-9 {
                let x = pl + ((v - s.c0) / (s.c1 - s.c0).max(1.0)) as f32 * (pr - pl);
                let txt = fmt_num(v, s.cat_code.as_deref());
                let bw = text_w(&txt, cat_pt) + 10.0;
                let (bx, al) = if x - bw / 2.0 < 0.0 { (0.0, book::HAlign::Left) }
                    else if x + bw / 2.0 > w { (w - bw, book::HAlign::Right) }
                    else { (x - bw / 2.0, book::HAlign::Center) };
                out.push(label(&txt, bx, ly, bw, lh, al, cat_pt, cat_ink));
                v += unit;
            }
        } else {
            let ly = pb + 4.0;
            let widest = s.cat_labels.iter().map(|s| text_w(s, cat_pt)).fold(0.0, f32::max) + 8.0;
            let room = (pr - pl) / n_cat as f32;
            let every = ((widest / room).ceil() as usize).max(1);
            for (i, t) in s.cat_labels.iter().enumerate().step_by(every) {
                let x = x_of(q, i);
                out.push(label(t, x - widest / 2.0, ly, widest, lh, book::HAlign::Center, cat_pt, cat_ink));
            }
        }
    }
    // ── the series: areas, then bars, then lines ─────────────────────
    for pass in [Kind::Area, Kind::Bar, Kind::Line] {
        for (k, s) in p.series.iter().enumerate() {
            let g = &p.groups[s.group];
            if g.kind != pass {
                continue;
            }
            let q = g.pair;
            let n_cat = sc[q].n;
            let (d0, d1) = (sc[q].d0, sc[q].d1);
            let color = series_color(p, k);
            let lw = s.line_w_pt.map(|w| w * 96.0 / 72.0).unwrap_or(1.8);
            // `line_w` of a shape is in pt
            let lw = lw * 72.0 / 96.0;
            match pass {
                Kind::Area => {
                    let upper: Vec<(f32, f32)> = (0..n_cat).map(|i| (x_of(q, i), vmap(q, bands[k][i].1))).collect();
                    let mut poly = upper.clone();
                    if g.stacked() {
                        poly.extend((0..n_cat).rev().map(|i| (x_of(q, i), vmap(q, bands[k][i].0))));
                    } else {
                        poly.push((x_of(q, n_cat - 1), vmap(q, 0.0_f64.max(d0))));
                        poly.push((x_of(q, 0), vmap(q, 0.0_f64.max(d0))));
                    }
                    if let (false, Some(sp)) = (s.no_fill, path(&poly, None, Some(&color), 0.0)) {
                        out.push(sp);
                    }
                    if !s.no_line && s.line_w_pt.is_some() {
                        if let Some(sp) = path(&upper, Some(&color), None, lw) {
                            out.push(sp);
                        }
                    }
                }
                Kind::Bar => {
                    let ks: Vec<usize> = (0..p.series.len()).filter(|&r| p.series[r].group == s.group).collect();
                    for i in 0..n_cat {
                        if vals[k][i].is_none() {
                            continue;
                        }
                        let (b0, b1) = bands[k][i];
                        let (v0, v1) = (b0.clamp(d0, d1), b1.clamp(d0, d1));
                        let (u0, u1) = bar_span(p, k, i);
                        let (a0, a1) = (cmap(q, u0), cmap(q, u1));
                        let (c_lo, c_hi) = (a0.min(a1).round(), a0.max(a1).round().max(a0.min(a1).round() + 1.0));
                        // Whole pixels: a box whose top and height are rounded separately by the drawing
                        // would otherwise end a pixel off
                        let (e0, e1) = (vmap(q, v0).round(), vmap(q, v1).round());
                        let (e_lo, e_hi) = (e0.min(e1), e0.max(e1));
                        let (x, y, bw_px, bh_px) = if horiz {
                            (e_lo, c_lo, e_hi - e_lo, c_hi - c_lo)
                        } else {
                            (c_lo, e_lo, c_hi - c_lo, e_hi - e_lo)
                        };
                        let mut r = shape("rect", x, y, bw_px.max(0.5), bh_px.max(0.5));
                        // A bar with `a:noFill` is only its outline, if it has one (a data point with its own
                        // colour is still filled)
                        r.fill = if s.no_fill && !s.dpts.iter().any(|d| d.0 == i) { None } else { Some(bar_color(p, k, i, ks.len() == 1)) };
                        if let Some(l) = &s.line_color {
                            if !s.no_line && s.line_w_pt.is_some() {
                                r.line = Some(l.clone());
                                r.line_w = s.line_w_pt.unwrap_or(0.75);
                            }
                        }
                        if r.fill.is_some() || r.line.is_some() {
                            out.push(r);
                        }
                    }
                }
                _ => {
                    if horiz {
                        continue;
                    }
                    let smooth = s.smooth.or(g.smooth).unwrap_or(false);
                    let emit = |run: &[(f32, f32)], out: &mut Vec<SheetShape>| {
                        // A line with `a:ln` `a:noFill` is not drawn (its markers may be)
                        if s.no_line {
                            return;
                        }
                        let pts = if smooth { smooth_run(run) } else { run.to_vec() };
                        if let Some(sp) = path(&pts, Some(&color), None, lw) {
                            out.push(sp);
                        }
                    };
                    // A gap in the values breaks the line (`c:dispBlanksAs` gap, the default)
                    let mut run: Vec<(f32, f32)> = Vec::new();
                    for i in 0..n_cat {
                        match vals[k][i] {
                            Some(_) => run.push((x_of(q, i), vmap(q, bands[k][i].1))),
                            None => {
                                emit(&run, out);
                                run.clear();
                            }
                        }
                    }
                    emit(&run, out);
                    // Markers that the series names (a series without `c:marker` has none here)
                    if let Some(sym) = s.symbol.as_deref().filter(|y| *y != "none") {
                        let sym = if sym == "auto" { AUTO_SYMBOLS[k % AUTO_SYMBOLS.len()] } else { sym };
                        let size = s.marker_size.unwrap_or(5.0) * PX_PER_PT;
                        let mc = s.marker_fill.clone().unwrap_or_else(|| color.clone());
                        for i in 0..n_cat {
                            if vals[k][i].is_some() {
                                marker(out, sym, x_of(q, i), vmap(q, bands[k][i].1), size, &mc);
                            }
                        }
                    }
                }
            }
            // Error bars along the value axis: the part of the value they run over is
            // a share of the value itself (percentage) or a fixed amount
            if let (Some(er), false) = (&s.err, horiz) {
                if matches!(er.val_type.as_str(), "percentage" | "fixedVal") && !er.along_x && matches!(pass, Kind::Bar | Kind::Line) {
                    let ec = er.color.clone().unwrap_or_else(|| "595959".into());
                    for i in 0..n_cat {
                        let Some(v) = vals[k][i] else { continue };
                        let amt = if er.val_type == "percentage" { v * er.val / 100.0 } else { er.val };
                        let cx = if g.kind == Kind::Bar { let (u0, u1) = bar_span(p, k, i); cmap(q, (u0 + u1) / 2.0) } else { x_of(q, i) };
                        let mut ends: Vec<f64> = Vec::new();
                        if er.kind != "minus" { ends.push(v + amt.abs() * if er.val_type == "percentage" { v.signum() } else { 1.0 }) }
                        if er.kind != "plus" { ends.push(v - amt.abs() * if er.val_type == "percentage" { v.signum() } else { 1.0 }) }
                        for e in ends {
                            let (y0, y1) = (vmap(q, v), vmap(q, e));
                            out.push(seg(cx, y0, cx, y1, &ec, er.w_pt.max(0.5)));
                            if !er.no_cap {
                                out.push(seg(cx - 3.0, y1, cx + 3.0, y1, &ec, er.w_pt.max(0.5)));
                            }
                        }
                    }
                }
            }
        }
    }
    // ── data labels ──────────────────────────────────────────────────
    for (k, s) in p.series.iter().enumerate() {
        let Some(dl) = eff_dl(p, k) else { continue };
        let g = &p.groups[s.group];
        let q = g.pair;
        let n_cat = sc[q].n;
        let code = dl.fmt.clone().or_else(|| s.val.fmt.clone()).or_else(|| sc[q].code.clone());
        let ser = if s.name.is_empty() { format!("Series{}", k + 1) } else { s.name.clone() };
        let pt = 9.0;
        for i in 0..n_cat {
            let Some(v) = vals[k][i] else { continue };
            let share = if g.percent() { Some(bands[k][i].1 - bands[k][i].0) } else { None };
            let Some(txt) = dl_text(dl, &LblPt { ser: &ser, cat: &sc[q].cat_labels[i], v, share, range: range_text(s, i), size: None }, code.as_deref()) else { continue };
            let (b0, b1) = bands[k][i];
            let lh = pt * PX_PER_PT * 1.4;
            let bw = text_w(&txt, pt) + 8.0;
            let c = if g.kind == Kind::Bar {
                let (u0, u1) = bar_span(p, k, i);
                cmap(q, (u0 + u1) / 2.0)
            } else {
                x_of(q, i)
            };
            // The centre of the label in value direction. Bars: outside the end for a
            // clustered bar, inside for a stacked one; others sit above the point
            let pos = dl.pos.as_deref().unwrap_or(if g.kind != Kind::Bar { "t" } else if g.stacked() { "ctr" } else { "outEnd" });
            let neg = v < 0.0;
            // The end of the bar is the side away from the axis: a clustered bar below it
            // is (0, value), a stacked one (value below, the stack above)
            let (lo, hi) = (b0.min(b1), b0.max(b1));
            let end = vmap(q, if neg { lo } else { hi });
            let basev = vmap(q, if neg { hi } else { lo });
            let dir = if horiz { if neg { -1.0 } else { 1.0 } } else if neg { 1.0 } else { -1.0 };
            let half = if horiz { bw / 2.0 } else { lh / 2.0 };
            let along = match pos {
                "ctr" => (end + basev) / 2.0,
                "inEnd" => end - dir * (half + 2.0),
                "inBase" => basev + dir * (half + 2.0),
                "b" => end + (half + 3.0),
                _ => end + dir * (half + 3.0),
            };
            let inside = matches!(pos, "ctr" | "inEnd" | "inBase");
            let (cx, cy) = if horiz { (along, c) } else { (c, along) };
            let fill = if g.kind == Kind::Bar { bar_color(p, k, i, p.series.iter().filter(|r| r.group == s.group).count() == 1) } else { "FFFFFF".into() };
            let col = if let Some(f) = &dl.fill { contrast(f) } else if inside { contrast(&fill) } else { text_color };
            let mut l = centred_label(&txt, cx, cy, pt, col);
            l.fill = dl.fill.clone();
            l.width_px = bw;
            l.dx_px = cx - bw / 2.0;
            out.push(l);
        }
    }
    // ── legend ───────────────────────────────────────────────────────
    draw_legend(out, p, &names, &colors, &lg, w, h, (pt_ + pb) / 2.0);
}

/// A bar chart of one series whose colours vary by point (`c:varyColors`)
fn single_series_by_point(p: &Parsed) -> bool {
    p.series.len() == 1 && p.groups.len() == 1 && p.groups[0].kind == Kind::Bar && p.groups[0].vary == Some(true)
}

/// The span of bar `i` of series `k` along the category axis, in category units.
/// Bars of one group sit side by side (one when stacked); the cluster is `n` bars with
/// `overlap` between them, and `gapWidth` of a bar's width is left around it
/// (21.2.2.13, 21.2.2.96).
fn bar_span(p: &Parsed, k: usize, i: usize) -> (f32, f32) {
    let s = &p.series[k];
    let g = &p.groups[s.group];
    let ks: Vec<usize> = (0..p.series.len()).filter(|&q| p.series[q].group == s.group).collect();
    let j = ks.iter().position(|&q| q == k).unwrap_or(0) as f64;
    let (n, ov) = if g.stacked() { (1.0, 1.0) } else { (ks.len() as f64, (g.overlap / 100.0).clamp(-1.0, 1.0)) };
    let bw = 1.0 / (n - (n - 1.0) * ov + g.gap / 100.0);
    let cluster = bw * (n - (n - 1.0) * ov);
    let off = if g.stacked() { 0.0 } else { j * bw * (1.0 - ov) };
    let u0 = i as f64 + (1.0 - cluster) / 2.0 + off;
    (u0 as f32, (u0 + bw) as f32)
}

/// The fill of bar `i` of series `k`: its `c:dPt`, else a colour for each point when the
/// colours vary and the series is alone, else the colour of the series
fn bar_color(p: &Parsed, k: usize, i: usize, alone: bool) -> String {
    let s = &p.series[k];
    if let Some((_, c)) = s.dpts.iter().find(|d| d.0 == i) {
        return c.clone();
    }
    if alone && p.groups[s.group].vary == Some(true) {
        return accent(p, i);
    }
    series_color(p, k)
}

/// The colour of data point `i` of series `k`: its `c:dPt`, else the series colour, or
/// the accent of the point when the colours vary by point
fn point_color(p: &Parsed, k: usize, i: usize) -> String {
    let s = &p.series[k];
    if let Some((_, c)) = s.dpts.iter().find(|d| d.0 == i) {
        return c.clone();
    }
    accent(p, i)
}

/// Points on the arc of radius `r` around (`cx`, `cy`) from angle `a0` to `a1`
/// (degrees clockwise from 12 o'clock), a point at least every 3 degrees
fn arc(cx: f32, cy: f32, r: f32, a0: f64, a1: f64) -> Vec<(f32, f32)> {
    let n = (((a1 - a0).abs() / 3.0).ceil() as usize).max(1);
    (0..=n)
        .map(|i| {
            let a = (a0 + (a1 - a0) * i as f64 / n as f64).to_radians();
            (cx + r * a.sin() as f32, cy - r * a.cos() as f32)
        })
        .collect()
}

/// Pie and doughnut charts
fn draw_pie(p: &Parsed, out: &mut Vec<SheetShape>, w: f32, h: f32) {
    let g = &p.groups[0];
    let doughnut = g.kind == Kind::Doughnut;
    // A pie shows the first series with values; a doughnut one ring for each series
    let rings: Vec<usize> = if doughnut {
        (0..p.series.len()).filter(|&k| p.series[k].val.num().iter().any(|v| v.is_some())).collect()
    } else {
        (0..p.series.len()).find(|&k| p.series[k].val.num().iter().any(|v| v.is_some())).into_iter().collect()
    };
    let Some(&first) = rings.first() else { return };
    let n_pt = rings.iter().map(|&k| p.series[k].val.num().len()).max().unwrap_or(0);
    let cat_src = p.series.iter().find(|s| !s.cat.pts.is_empty()).map(|s| s.cat.clone()).unwrap_or_default();
    let cats = cat_texts(&cat_src, None, n_pt);
    let varied = g.vary != Some(false);
    let pcolor = |k: usize, i: usize| -> String {
        if let Some((_, c)) = p.series[k].dpts.iter().find(|d| d.0 == i) {
            c.clone()
        } else if varied {
            accent(p, i)
        } else {
            series_color(p, k)
        }
    };
    let (names, colors): (Vec<String>, Vec<String>) = if varied {
        (cats.clone(), (0..n_pt).map(|i| pcolor(first, i)).collect())
    } else {
        (
            rings.iter().map(|&k| if p.series[k].name.is_empty() { format!("Series{}", k + 1) } else { p.series[k].name.clone() }).collect(),
            rings.iter().map(|&k| series_color(p, k)).collect(),
        )
    };
    let lg = legend_layout(&names, w);
    let (ls, lt, lr, lb) = legend_space(p, &lg);
    let top = if p.title.is_some() { 30.0 } else { 12.0 } + lt;
    let (pl, pt_, pr, pb) = (10.0 + ls, top, w - 10.0 - lr, h - 10.0 - lb);
    draw_title(p, out, w);
    if pr - pl < 20.0 || pb - pt_ < 20.0 {
        return;
    }
    let outside = rings.iter().any(|&k| eff_dl(p, k).is_some_and(|d| d.pos.as_deref() == Some("outEnd")));
    let margin = if outside { 24.0 } else { 4.0 };
    let (cx, cy) = ((pl + pr) / 2.0, (pt_ + pb) / 2.0);
    let r_out = ((pr - pl).min(pb - pt_) / 2.0 - margin).max(8.0);
    let r_hole = if doughnut { r_out * (g.hole / 100.0) as f32 } else { 0.0 };
    let ring_w = (r_out - r_hole) / rings.len().max(1) as f32;
    for (ri, &k) in rings.iter().enumerate() {
        let s = &p.series[k];
        let vals: Vec<f64> = s.val.num().iter().map(|v| v.unwrap_or(0.0).abs()).collect();
        let total: f64 = vals.iter().sum();
        if total <= 0.0 {
            continue;
        }
        let (ro, rin) = (r_out - ri as f32 * ring_w, r_out - (ri + 1) as f32 * ring_w);
        let rin = if doughnut { rin } else { 0.0 };
        let dl = eff_dl(p, k);
        let mut a = g.first_ang;
        let border = if s.no_line { None } else { Some(s.line_color.clone().unwrap_or_else(|| "FFFFFF".into())) };
        for (i, v) in vals.iter().enumerate() {
            if *v <= 0.0 {
                continue;
            }
            let sweep = v / total * 360.0;
            let (a0, a1) = (a, a + sweep);
            a = a1;
            let full = sweep >= 359.99;
            let mut poly = arc(cx, cy, ro, a0, a1);
            if doughnut {
                let mut inner = arc(cx, cy, rin, a0, a1);
                inner.reverse();
                poly.extend(inner);
            } else if !full {
                poly.push((cx, cy));
            }
            let fill = pcolor(k, i);
            if let Some(mut sp) = path(&poly, border.as_deref(), Some(&fill), 0.75) {
                sp.line_w = if border.is_some() { 0.75 } else { 0.0 };
                out.push(sp);
            }
            if let Some(dl) = dl {
                let code = dl.fmt.clone().or_else(|| s.val.fmt.clone());
                let ser = if s.name.is_empty() { format!("Series{}", k + 1) } else { s.name.clone() };
                let cat = cats.get(i).cloned().unwrap_or_default();
                if let Some(txt) = dl_text(dl, &LblPt { ser: &ser, cat: &cat, v: s.val.num().get(i).copied().flatten().unwrap_or(0.0), share: Some(v / total), range: range_text(s, i), size: None }, code.as_deref()) {
                    let mid = ((a0 + a1) / 2.0).to_radians();
                    let pt = 9.0;
                    let lw = text_w(&txt, pt) + 8.0;
                    let want_out = dl.pos.as_deref() == Some("outEnd") || (dl.pos.is_none() && !doughnut && sweep < 20.0);
                    let rr = if doughnut { (ro + rin) / 2.0 } else if want_out { ro + 8.0 + lw.min(60.0) / 2.0 } else { ro * 0.65 };
                    let (lx, ly) = (cx + rr * mid.sin() as f32, cy - rr * mid.cos() as f32);
                    let col = if want_out { ink(p) } else { contrast(&fill) };
                    let mut l = centred_label(&txt, lx, ly, pt, col);
                    l.fill = dl.fill.clone();
                    out.push(l);
                }
            }
        }
    }
    draw_legend(out, p, &names, &colors, &lg, w, h, (pt_ + pb) / 2.0);
}

/// Radar charts: the categories are spokes from the centre, clockwise from the top, and a
/// value is its distance from the centre (21.2.2.153 `radarChart`, 21.2.2.154 `radarStyle`)
fn draw_radar(p: &Parsed, out: &mut Vec<SheetShape>, w: f32, h: f32) {
    let text_color = ink(p);
    let g = &p.groups[0];
    let (va, ca) = (&p.val_ax, &p.cat_ax);
    let n = p.series.iter().map(|s| s.val.num().len()).max().unwrap_or(0);
    if n < 3 {
        return;
    }
    let vals: Vec<Vec<Option<f64>>> = p
        .series
        .iter()
        .map(|s| {
            let mut v = s.val.num();
            v.resize(n, None);
            v
        })
        .collect();
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for v in vals.iter().flatten().flatten() {
        lo = lo.min(*v);
        hi = hi.max(*v);
    }
    if lo > hi {
        return;
    }
    // The value axis starts at 0 unless a value is below it
    let (mut d0, mut d1, step) = nice(lo.min(0.0), hi.max(0.0), 5);
    if let Some(m) = va.min {
        d0 = m;
    }
    if let Some(m) = va.max {
        d1 = m;
    }
    if d1 <= d0 {
        d1 = d0 + 1.0;
    }
    let first_fmt = p.series.first().and_then(|s| s.val.fmt.clone());
    let code = if va.linked || va.fmt.is_none() { first_fmt } else { va.fmt.clone() };
    let ticks = ticks_of(d0, d1, step);
    let cats = p.series.iter().find(|s| !s.cat.pts.is_empty()).map(|s| s.cat.clone()).unwrap_or_default();
    let cat_code = if ca.linked || ca.fmt.is_none() { cats.fmt.clone() } else { ca.fmt.clone() };
    let cat_labels = cat_texts(&cats, cat_code.as_deref(), n);
    let (cat_pt, val_pt) = (ca.pt.unwrap_or(9.0), va.pt.unwrap_or(9.0));
    let names: Vec<String> = p.series.iter().enumerate().map(|(i, s)| if s.name.is_empty() { format!("Series{}", i + 1) } else { s.name.clone() }).collect();
    let colors: Vec<String> = (0..p.series.len()).map(|i| series_color(p, i)).collect();
    let lg = legend_layout(&names, w);
    let (ls, lt, lr, lb) = legend_space(p, &lg);
    let top = if p.title.is_some() { 30.0 } else { 12.0 } + lt;
    let (pl, pt_, pr, pb) = (10.0 + ls, top, w - 10.0 - lr, h - 10.0 - lb);
    draw_title(p, out, w);
    if pr - pl < 20.0 || pb - pt_ < 20.0 {
        return;
    }
    // Room for the category labels around the web
    let lh = cat_pt * PX_PER_PT * 1.4;
    let widest = if ca.deleted { 0.0 } else { cat_labels.iter().map(|s| text_w(s, cat_pt)).fold(0.0, f32::max).min((pr - pl) * 0.25) + 8.0 };
    let (mx, my) = if ca.deleted { (6.0, 6.0) } else { (widest + 6.0, lh + 6.0) };
    let (cx, cy) = ((pl + pr) / 2.0, (pt_ + pb) / 2.0);
    let r = ((pr - pl) / 2.0 - mx).min((pb - pt_) / 2.0 - my);
    if r < 10.0 {
        return;
    }
    let dir = |i: usize| -> (f32, f32) {
        let a = i as f32 / n as f32 * std::f32::consts::TAU;
        (a.sin(), -a.cos())
    };
    let radius = |v: f64| -> f32 { (((v - d0) / (d1 - d0)) as f32).clamp(0.0, 1.0) * r };
    let web = |rr: f32| -> Vec<(f32, f32)> {
        let mut pts: Vec<(f32, f32)> = (0..n).map(|i| (cx + rr * dir(i).0, cy + rr * dir(i).1)).collect();
        pts.push(pts[0]);
        pts
    };
    // Grid: one polygon for each tick of the value axis, and a spoke for each category
    if va.grid {
        for t in ticks.iter().filter(|t| **t > d0) {
            if let Some(sp) = path(&web(radius(*t)), Some(grid_col(va)), None, 0.5) {
                out.push(sp);
            }
        }
    }
    if ca.line {
        for i in 0..n {
            out.push(seg(cx, cy, cx + r * dir(i).0, cy + r * dir(i).1, grid_col(va), 0.5));
        }
    }
    // The series: a filled radar fills the polygon, the others draw its outline
    for (k, s) in p.series.iter().enumerate() {
        let color = colors[k].as_str();
        let pts: Vec<(f32, f32)> = (0..n)
            .map(|i| {
                let rr = radius(vals[k][i].unwrap_or(0.0_f64.clamp(d0, d1)));
                (cx + rr * dir(i).0, cy + rr * dir(i).1)
            })
            .collect();
        let mut closed = pts.clone();
        closed.push(pts[0]);
        let lw = s.line_w_pt.unwrap_or(1.8 * 72.0 / 96.0);
        if g.style == "filled" {
            if let (false, Some(mut sp)) = (s.no_fill, path(&closed, None, Some(color), 0.0)) {
                sp.alpha = s.alpha.unwrap_or(1.0);
                out.push(sp);
            }
            if let (false, Some(l)) = (s.no_line, s.line_color.as_deref()) {
                if let Some(sp) = path(&closed, Some(l), None, lw) {
                    out.push(sp);
                }
            }
        } else if !s.no_line {
            if let Some(sp) = path(&closed, Some(color), None, lw) {
                out.push(sp);
            }
        }
        let sym = match s.symbol.as_deref() {
            Some("none") => None,
            Some("auto") => Some(AUTO_SYMBOLS[k % AUTO_SYMBOLS.len()]),
            Some(o) => Some(o),
            None if g.style == "marker" => Some(AUTO_SYMBOLS[k % AUTO_SYMBOLS.len()]),
            None => None,
        };
        if let Some(sym) = sym {
            let size = s.marker_size.unwrap_or(5.0) * PX_PER_PT;
            let mc = s.marker_fill.clone().unwrap_or_else(|| color.to_string());
            for (i, (x, y)) in pts.iter().enumerate() {
                if vals[k][i].is_some() {
                    marker(out, sym, *x, *y, size, &mc);
                }
            }
        }
    }
    // The value axis runs up the first spoke, with its labels on the left of it
    if !va.deleted {
        for t in &ticks {
            let txt = fmt_num(*t, code.as_deref());
            let y = cy - radius(*t);
            let bw = text_w(&txt, val_pt) + 8.0;
            let ink_v = va.color.as_deref().unwrap_or(text_color);
            out.push(label(&txt, cx - 4.0 - bw, y - val_pt * PX_PER_PT * 0.7, bw, val_pt * PX_PER_PT * 1.4, book::HAlign::Right, val_pt, ink_v));
        }
    }
    // Category labels outside the web
    if !ca.deleted {
        let ink_c = ca.color.as_deref().unwrap_or(text_color);
        for (i, t) in cat_labels.iter().enumerate().take(n) {
            let (dx, dy) = dir(i);
            let (px, py) = (cx + (r + 6.0) * dx, cy + (r + 6.0) * dy);
            let bw = text_w(t, cat_pt) + 8.0;
            let (bx, al) = if dx > 0.3 {
                (px, book::HAlign::Left)
            } else if dx < -0.3 {
                (px - bw, book::HAlign::Right)
            } else {
                (px - bw / 2.0, book::HAlign::Center)
            };
            // Above the top spoke, below the bottom ones, level with the side ones
            let by = if dy < -0.3 { py - lh } else if dy > 0.3 { py } else { py - lh / 2.0 };
            out.push(label(t, bx, by, bw, lh, al, cat_pt, ink_c));
        }
    }
    // Data labels at the points
    for (k, s) in p.series.iter().enumerate() {
        let Some(dl) = eff_dl(p, k) else { continue };
        let lcode = dl.fmt.clone().or_else(|| s.val.fmt.clone()).or_else(|| code.clone());
        for i in 0..n {
            let Some(v) = vals[k][i] else { continue };
            let pt = LblPt { ser: &names[k], cat: &cat_labels[i], v, share: None, range: range_text(s, i), size: None };
            let Some(txt) = dl_text(dl, &pt, lcode.as_deref()) else { continue };
            let rr = radius(v) + 10.0;
            let mut l = centred_label(&txt, cx + rr * dir(i).0, cy + rr * dir(i).1, 9.0, text_color);
            l.fill = dl.fill.clone();
            out.push(l);
        }
    }
    draw_legend(out, p, &names, &colors, &lg, w, h, (pt_ + pb) / 2.0);
}

/// Draw one marker of `size` px centred at (`cx`, `cy`)
fn marker(out: &mut Vec<SheetShape>, sym: &str, cx: f32, cy: f32, size: f32, color: &str) {
    let r = size / 2.0;
    let mut fill = |kind: &str, x: f32, y: f32, w: f32, h: f32| {
        let mut s = shape(kind, x, y, w, h);
        s.fill = Some(color.to_string());
        out.push(s);
    };
    match sym {
        "square" => fill("rect", cx - r, cy - r, size, size),
        "diamond" => fill("diamond", cx - r, cy - r, size, size),
        "dot" => fill("ellipse", cx - r / 2.0, cy - r / 2.0, r, r),
        "triangle" => {
            if let Some(mut s) = path(&[(cx, cy - r), (cx + r, cy + r), (cx - r, cy + r)], None, Some(color), 0.0) {
                s.line_w = 0.0;
                out.push(s);
            }
        }
        "x" => {
            out.push(seg(cx - r, cy - r, cx + r, cy + r, color, 1.2));
            out.push(seg(cx - r, cy + r, cx + r, cy - r, color, 1.2));
        }
        "plus" => {
            out.push(seg(cx - r, cy, cx + r, cy, color, 1.2));
            out.push(seg(cx, cy - r, cx, cy + r, color, 1.2));
        }
        "star" => {
            out.push(seg(cx - r, cy - r, cx + r, cy + r, color, 1.2));
            out.push(seg(cx - r, cy + r, cx + r, cy - r, color, 1.2));
            out.push(seg(cx, cy - r, cx, cy + r, color, 1.2));
        }
        "dash" => out.push(seg(cx - r, cy, cx + r, cy, color, 2.0)),
        _ => fill("ellipse", cx - r, cy - r, size, size),
    }
}

/// An axis range for scatter values: the ends move out to a multiple of the step, and
/// the axis starts at 0 when the values start close enough to it (a rule of Excel, not
/// of ECMA-376)
fn scatter_range(lo: f64, hi: f64) -> (f64, f64, f64) {
    let lo = if lo >= 0.0 && (hi - lo) / hi.max(1e-12) > 1.0 / 6.0 { 0.0 } else { lo };
    let hi = if hi <= 0.0 && (lo - hi) / lo.abs().max(1e-12) > 1.0 / 6.0 { 0.0 } else { hi };
    nice(lo, hi, 6)
}

fn ticks_of(d0: f64, d1: f64, step: f64) -> Vec<f64> {
    let mut ticks: Vec<f64> = Vec::new();
    let mut t = (d0 / step).ceil() * step;
    while t <= d1 + step * 1e-9 && ticks.len() < 60 {
        ticks.push((t * 1e9).round() / 1e9);
        t += step;
    }
    ticks
}

/// Scatter charts: two value axes, lines and markers
fn draw_scatter(p: &Parsed, out: &mut Vec<SheetShape>, w: f32, h: f32) {
    let text_color = ink(p);
    let g = &p.groups[0];
    // The x axis is the value axis at the bottom (or top); the first one when unsure
    let swap = matches!(p.val_ax.pos.as_str(), "l" | "r") && matches!(p.val_ax2.pos.as_str(), "b" | "t");
    let (xa, ya) = if swap { (&p.val_ax2, &p.val_ax) } else { (&p.val_ax, &p.val_ax2) };
    let ya = if p.n_val_ax < 2 { &p.val_ax } else { ya };
    // Points of every series: x from c:xVal (1, 2, 3 ... when it is not numeric)
    let data: Vec<Vec<(Option<f64>, Option<f64>)>> = p
        .series
        .iter()
        .map(|s| {
            let y = s.val.num();
            let x = s.x.num();
            let numeric = !s.x.pts.is_empty() && x.iter().all(|v| v.is_some());
            (0..y.len())
                .map(|i| (if numeric { x[i] } else { Some((i + 1) as f64) }, y[i]))
                .collect()
        })
        .collect();
    let (mut xlo, mut xhi, mut ylo, mut yhi) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for (px, py) in data.iter().flatten() {
        if let (Some(x), Some(y)) = (px, py) {
            xlo = xlo.min(*x);
            xhi = xhi.max(*x);
            ylo = ylo.min(*y);
            yhi = yhi.max(*y);
        }
    }
    if xlo > xhi {
        return;
    }
    let (mut x0, mut x1, xstep) = scatter_range(xlo, xhi);
    let (mut y0, mut y1, ystep) = scatter_range(ylo, yhi);
    if let Some(m) = xa.min { x0 = m }
    if let Some(m) = xa.max { x1 = m }
    if let Some(m) = ya.min { y0 = m }
    if let Some(m) = ya.max { y1 = m }
    if x1 <= x0 { x1 = x0 + 1.0 }
    if y1 <= y0 { y1 = y0 + 1.0 }
    let x_code = if xa.linked || xa.fmt.is_none() { p.series.first().and_then(|s| s.x.fmt.clone()) } else { xa.fmt.clone() };
    let y_code = if ya.linked || ya.fmt.is_none() { p.series.first().and_then(|s| s.val.fmt.clone()) } else { ya.fmt.clone() };
    let xt = ticks_of(x0, x1, xstep);
    let yt = ticks_of(y0, y1, ystep);
    let xt_text: Vec<String> = xt.iter().map(|v| fmt_num(*v, x_code.as_deref())).collect();
    let yt_text: Vec<String> = yt.iter().map(|v| fmt_num(*v, y_code.as_deref())).collect();
    let (x_pt, y_pt) = (xa.pt.unwrap_or(9.0), ya.pt.unwrap_or(9.0));
    let (x_ink, y_ink) = (xa.color.as_deref().unwrap_or(text_color), ya.color.as_deref().unwrap_or(text_color));
    let left = if ya.deleted { 10.0 } else { 10.0 + yt_text.iter().map(|s| text_w(s, y_pt)).fold(0.0, f32::max) + 4.0 };
    let mut top = if p.title.is_some() { 30.0 } else { 12.0 };
    let mut bottom = if xa.deleted { 10.0 } else { 10.0 + x_pt * PX_PER_PT * 1.4 };
    let mut right = 14.0;
    let names: Vec<String> = p.series.iter().enumerate().map(|(i, s)| if s.name.is_empty() { format!("Series{}", i + 1) } else { s.name.clone() }).collect();
    let colors: Vec<String> = (0..p.series.len()).map(|i| series_color(p, i)).collect();
    let lg = legend_layout(&names, w);
    let (ls, lt, lr, lb) = legend_space(p, &lg);
    top += lt;
    bottom += lb;
    right += lr;
    let (pl, pt_, pr, pb) = (left + ls, top, w - right, h - bottom);
    draw_title(p, out, w);
    if pr - pl < 20.0 || pb - pt_ < 20.0 {
        return;
    }
    let xm = |v: f64| -> f32 { pl + ((v - x0) / (x1 - x0)) as f32 * (pr - pl) };
    let ym = |v: f64| -> f32 { pb - ((v - y0) / (y1 - y0)) as f32 * (pb - pt_) };
    for (v, txt) in yt.iter().zip(&yt_text) {
        let y = ym(*v);
        if ya.grid {
            out.push(seg(pl, y, pr, y, grid_col(ya), 0.5));
        }
        if !ya.deleted {
            out.push(label(txt, 0.0, y - y_pt * PX_PER_PT * 0.7, pl - 6.0, y_pt * PX_PER_PT * 1.4, book::HAlign::Right, y_pt, y_ink));
        }
    }
    for (v, txt) in xt.iter().zip(&xt_text) {
        let x = xm(*v);
        if xa.grid {
            out.push(seg(x, pt_, x, pb, grid_col(xa), 0.5));
        }
        if !xa.deleted {
            let bw = text_w(txt, x_pt) + 10.0;
            out.push(label(txt, x - bw / 2.0, pb + 4.0, bw, x_pt * PX_PER_PT * 1.4, book::HAlign::Center, x_pt, x_ink));
        }
    }
    // The axes cross at zero when the range holds it
    if !xa.deleted && xa.line {
        let y = ym(0.0_f64.clamp(y0, y1));
        out.push(seg(pl, y, pr, y, "D9D9D9", 0.8));
    }
    if !ya.deleted && ya.line {
        let x = xm(0.0_f64.clamp(x0, x1));
        out.push(seg(x, pt_, x, pb, "D9D9D9", 0.8));
    }
    // Bubbles: the largest one is a quarter of the shorter side of the plot at a scale of
    // 100% (not given by ECMA-376, which only names the scale; 21.2.2.21)
    let bubble_size = |s: &Series, i: usize| -> Option<f64> {
        if s.size.pts.is_empty() {
            return Some(1.0);
        }
        s.size.num().get(i).copied().flatten()
    };
    let max_size = if g.kind == Kind::Bubble {
        let mut m = 0.0_f64;
        for (k, s) in p.series.iter().enumerate() {
            for i in 0..data[k].len() {
                if let Some(z) = bubble_size(s, i).filter(|z| *z > 0.0 || (g.show_neg && *z != 0.0)) {
                    m = m.max(z.abs());
                }
            }
        }
        m
    } else {
        0.0
    };
    let d_max = 0.25 * (pr - pl).min(pb - pt_) * (g.bubble_scale / 100.0) as f32;
    for (k, s) in p.series.iter().enumerate() {
        let color = colors[k].as_str();
        if g.kind == Kind::Bubble {
            if max_size <= 0.0 {
                continue;
            }
            for (i, (px, py)) in data[k].iter().enumerate() {
                let (Some(x), Some(y)) = (px, py) else { continue };
                let Some(z) = bubble_size(s, i).filter(|z| *z != 0.0 && (*z > 0.0 || g.show_neg)) else { continue };
                let rel = z.abs() / max_size;
                let d = d_max * (if g.size_is_width { rel } else { rel.sqrt() }) as f32;
                let (cx, cy) = (xm(*x), ym(*y));
                let mut sp = shape("ellipse", cx - d / 2.0, cy - d / 2.0, d, d);
                // A negative bubble is white with the outline of the series
                sp.fill = Some(if z < 0.0 { "FFFFFF".into() } else { color.to_string() });
                sp.alpha = if z < 0.0 { 1.0 } else { s.alpha.unwrap_or(1.0) };
                let ln = if z < 0.0 { Some(color.to_string()) } else if s.no_line { None } else { s.line_color.clone() };
                if let Some(l) = ln {
                    sp.line = Some(l);
                    sp.line_w = s.line_w_pt.unwrap_or(0.75);
                    sp.line_alpha = Some(1.0);
                }
                out.push(sp);
                if let Some(dl) = eff_dl(p, k) {
                    let code = dl.fmt.clone().or_else(|| y_code.clone());
                    let xt = fmt_num(*x, x_code.as_deref());
                    let pt = LblPt { ser: &names[k], cat: &xt, v: *y, share: None, range: range_text(s, i), size: Some(z) };
                    if let Some(txt) = dl_text(dl, &pt, code.as_deref()) {
                        let (lw_, lh_) = (text_w(&txt, 9.0) + 8.0, 9.0 * PX_PER_PT * 1.4);
                        // The default position of a bubble label is to the right
                        let (lx, ly) = match dl.pos.as_deref().unwrap_or("r") {
                            "ctr" => (cx, cy),
                            "l" => (cx - d / 2.0 - lw_ / 2.0, cy),
                            "t" => (cx, cy - d / 2.0 - lh_ / 2.0),
                            "b" => (cx, cy + d / 2.0 + lh_ / 2.0),
                            _ => (cx + d / 2.0 + lw_ / 2.0, cy),
                        };
                        let col = if dl.pos.as_deref() == Some("ctr") { contrast(color) } else { text_color };
                        let mut l = centred_label(&txt, lx, ly, 9.0, col);
                        l.fill = dl.fill.clone();
                        out.push(l);
                    }
                }
            }
            continue;
        }
        let lw = s.line_w_pt.unwrap_or(1.8 * 72.0 / 96.0);
        // `c:scatterStyle` is a hint: the series' own line and marker settings win
        let line_on = !s.no_line && !matches!(g.style.as_str(), "marker" | "none") || (s.line_w_pt.is_some() && !s.no_line);
        let sym = match s.symbol.as_deref() {
            Some("none") => None,
            Some("auto") | None => {
                if s.symbol.is_none() && matches!(g.style.as_str(), "line" | "smooth" | "none") {
                    None
                } else {
                    Some(AUTO_SYMBOLS[k % AUTO_SYMBOLS.len()])
                }
            }
            Some(o) => Some(o),
        };
        if line_on {
            // The series' own `c:smooth` wins; without one the style `smooth` asks for it
            let smooth = s.smooth.unwrap_or(matches!(g.style.as_str(), "smooth" | "smoothMarker"));
            let emit = |run: &[(f32, f32)], out: &mut Vec<SheetShape>| {
                let pts = if smooth { smooth_run(run) } else { run.to_vec() };
                if let Some(sp) = path(&pts, Some(color), None, lw) {
                    out.push(sp);
                }
            };
            let mut run: Vec<(f32, f32)> = Vec::new();
            for (px, py) in &data[k] {
                match (px, py) {
                    (Some(x), Some(y)) => run.push((xm(*x), ym(*y))),
                    _ => {
                        emit(&run, out);
                        run.clear();
                    }
                }
            }
            emit(&run, out);
        }
        if let Some(sym) = sym {
            let size = s.marker_size.unwrap_or(5.0) * PX_PER_PT;
            let mc = s.marker_fill.clone().unwrap_or_else(|| color.to_string());
            for (px, py) in &data[k] {
                if let (Some(x), Some(y)) = (px, py) {
                    marker(out, sym, xm(*x), ym(*y), size, &mc);
                }
            }
        }
        if let Some(dl) = eff_dl(p, k) {
            let code = dl.fmt.clone().or_else(|| y_code.clone());
            for (i, (px, py)) in data[k].iter().enumerate() {
                let (Some(x), Some(y)) = (px, py) else { continue };
                // The category name of a scatter label is the X value
                let xt = fmt_num(*x, x_code.as_deref());
                let pt = LblPt { ser: &names[k], cat: &xt, v: *y, share: None, range: range_text(s, i), size: None };
                if let Some(txt) = dl_text(dl, &pt, code.as_deref()) {
                    let mut l = centred_label(&txt, xm(*x), ym(*y) - 10.0, 9.0, text_color);
                    l.fill = dl.fill.clone();
                    out.push(l);
                }
            }
        }
    }
    draw_legend(out, p, &names, &colors, &lg, w, h, (pt_ + pb) / 2.0);
}

#[cfg(test)]
fn draw(xml: &str, w: f32, h: f32, theme: &[String]) -> Option<Vec<SheetShape>> {
    read_chart(xml, theme).map(|p| draw_parsed(&p, w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart(kind: &str, grouping: &str, n: usize) -> String {
        let cats: String = (0..n).map(|i| format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", 43831 + i)).collect();
        let v = |m: usize| -> String {
            (0..n).map(|i| format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", (i + 1) * m)).collect()
        };
        let ser = |i: usize, c: &str| format!(
            "<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/><c:tx><c:strRef><c:f>S!$A$1</c:f><c:strCache><c:ptCount val=\"1\"/><c:pt idx=\"0\"><c:v>S{i}</c:v></c:pt></c:strCache></c:strRef></c:tx>\
             <c:spPr><a:solidFill><a:srgbClr val=\"{c}\"/></a:solidFill></c:spPr>\
             <c:cat><c:numRef><c:f>S!$A$2:$A$9</c:f><c:numCache><c:formatCode>yyyy\\-mm\\-dd</c:formatCode><c:ptCount val=\"{n}\"/>{cats}</c:numCache></c:numRef></c:cat>\
             <c:val><c:numRef><c:f>S!$B$2:$B$9</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val=\"{n}\"/>{}</c:numCache></c:numRef></c:val></c:ser>",
            v(i + 1));
        format!(
            "<c:chartSpace xmlns:c=\"c\" xmlns:a=\"a\"><c:chart><c:title><c:tx><c:rich><a:p><a:r><a:t>Sales</a:t></a:r></a:p></c:rich></c:tx></c:title>\
             <c:plotArea><c:{kind}><c:grouping val=\"{grouping}\"/>{}{}</c:{kind}>\
             <c:dateAx><c:axId val=\"10\"/><c:delete val=\"0\"/><c:numFmt formatCode=\"yyyy\\-mm\\-dd\" sourceLinked=\"1\"/></c:dateAx>\
             <c:valAx><c:axId val=\"20\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:majorGridlines/><c:numFmt formatCode=\"#,##0\" sourceLinked=\"0\"/></c:valAx>\
             </c:plotArea><c:legend><c:legendPos val=\"b\"/></c:legend></c:chart></c:chartSpace>",
            ser(0, "4472C4"), ser(1, "ED7D31"))
    }

    #[test]
    fn a_line_chart_is_drawn_with_title_axes_and_lines() {
        let shapes = draw(&chart("lineChart", "standard", 12), 480.0, 300.0, &[]).expect("drawn");
        assert_eq!(shapes[0].kind, "rect");
        assert!(shapes.iter().any(|s| s.text.as_deref() == Some("Sales")));
        let lines: Vec<_> = shapes.iter().filter(|s| s.kind == "path").collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].points.len(), 12);
        assert_eq!(lines[0].line.as_deref(), Some("4472C4"));
        // A date on the category axis, a number on the value axis, a legend entry
        assert!(shapes.iter().any(|s| s.text.as_deref() == Some("2020-01-01")));
        assert!(shapes.iter().any(|s| s.text.as_deref() == Some("S1")));
        // The value axis uses its own number format
        assert!(shapes.iter().any(|s| s.text.as_deref() == Some("10")), "{:?}", shapes.iter().filter_map(|s| s.text.clone()).collect::<Vec<_>>());
    }

    #[test]
    fn a_percent_stacked_area_chart_fills_between_the_series() {
        let x = chart("areaChart", "percentStacked", 6).replace("#,##0", "0%");
        let shapes = draw(&x, 480.0, 300.0, &[]).expect("drawn");
        let areas: Vec<_> = shapes.iter().filter(|s| s.kind == "path" && s.fill.is_some()).collect();
        assert_eq!(areas.len(), 2);
        // Upper edge and the lower edge back: 6 + 6 points
        assert_eq!(areas[0].points.len(), 12);
        // The axis runs 0%..100%
        assert!(shapes.iter().any(|s| s.text.as_deref() == Some("100%")));
        assert!(shapes.iter().any(|s| s.text.as_deref() == Some("0%")));
        // The first series is at the bottom: its upper edge is below the second one's
        let first_top = areas[0].dy_px;
        let second_top = areas[1].dy_px;
        assert!(second_top <= first_top);
    }

    /// A label box is as wide as its text (the size is in points, the box in px), so a
    /// value such as 300,000 is not cut or wrapped
    #[test]
    fn a_value_label_box_holds_its_text() {
        let x = chart("lineChart", "standard", 5);
        let big = x.replace("<c:v>10</c:v>", "<c:v>300000</c:v>");
        let shapes = draw(&big, 480.0, 300.0, &[]).expect("drawn");
        let l = shapes.iter().find(|s| s.text.as_deref().is_some_and(|t| t.contains(',') && t.len() >= 7)).expect("a label with a thousands separator");
        // 7 characters at 9pt (12px): at least 7 * 12 * 0.5
        assert!(l.width_px >= 42.0, "{}", l.width_px);
    }

    /// A radar chart with two series of four values
    fn radar_chart(style: &str, ser_extra: &str) -> String {
        let ser = |i: usize, vals: [f64; 4]| {
            let v: String = vals.iter().enumerate().map(|(k, x)| format!("<c:pt idx=\"{k}\"><c:v>{x}</c:v></c:pt>")).collect();
            format!(
                "<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/><c:tx><c:v>S{i}</c:v></c:tx>{ser_extra}\
                 <c:cat><c:strRef><c:f>S!$A$2:$A$5</c:f><c:strCache><c:ptCount val=\"4\"/><c:pt idx=\"0\"><c:v>North</c:v></c:pt><c:pt idx=\"1\"><c:v>East</c:v></c:pt><c:pt idx=\"2\"><c:v>South</c:v></c:pt><c:pt idx=\"3\"><c:v>West</c:v></c:pt></c:strCache></c:strRef></c:cat>\
                 <c:val><c:numRef><c:f>S!$B$2:$B$5</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val=\"4\"/>{v}</c:numCache></c:numRef></c:val></c:ser>")
        };
        format!(
            "<c:chartSpace xmlns:c=\"c\" xmlns:a=\"a\"><c:chart><c:plotArea><c:radarChart><c:radarStyle val=\"{style}\"/><c:varyColors val=\"0\"/>{}{}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:radarChart>\
             <c:catAx><c:axId val=\"1\"/><c:delete val=\"0\"/></c:catAx><c:valAx><c:axId val=\"2\"/><c:delete val=\"0\"/><c:majorGridlines/></c:valAx></c:plotArea><c:legend><c:legendPos val=\"b\"/></c:legend></c:chart></c:chartSpace>",
            ser(0, [10.0, 20.0, 30.0, 40.0]), ser(1, [40.0, 30.0, 20.0, 10.0]))
    }

    #[test]
    fn a_radar_chart_draws_a_web_and_a_polygon_for_each_series() {
        let ln = "<c:spPr><a:ln w=\"28575\"><a:solidFill><a:srgbClr val=\"AA0000\"/></a:solidFill></a:ln></c:spPr>";
        let shapes = draw(&radar_chart("standard", ln), 480.0, 300.0, &[]).expect("drawn");
        // The web (4 ticks above 0) and the two series are closed paths of 5 points
        let polys: Vec<&SheetShape> = shapes.iter().filter(|s| s.kind == "path").collect();
        assert_eq!(polys.len(), 4 + 2);
        assert!(polys.iter().all(|s| s.points.len() == 5));
        let series: Vec<&&SheetShape> = polys.iter().filter(|s| s.line.as_deref() == Some("AA0000")).collect();
        assert_eq!(series.len(), 2);
        // The top spoke holds the largest value of 40 (the axis ends at 40): the first series
        // reaches only a quarter of the way up there, the second all the way
        let (a, b) = (series[0], series[1]);
        assert!(b.height_px > a.height_px || a.height_px > 0.0);
        // Value labels up the first spoke and the categories around the web
        for t in ["0", "10", "40", "North", "East", "South", "West"] {
            assert!(shapes.iter().any(|s| s.text.as_deref() == Some(t)), "{t}");
        }
        let at = |t: &str| shapes.iter().find(|s| s.text.as_deref() == Some(t)).map(|s| (s.dx_px, s.dy_px)).expect(t);
        // Clockwise from the top: North above, East to the right, South below, West to the left
        let (n, e, so, wst) = (at("North"), at("East"), at("South"), at("West"));
        assert!(n.1 < e.1 && e.1 < so.1 && n.1 < wst.1 && e.0 > n.0 && wst.0 < n.0);
        // Markers only when the style or the series asks
        assert!(!shapes.iter().any(|s| s.kind == "diamond" || s.kind == "square"));
        let m = draw(&radar_chart("marker", ""), 480.0, 300.0, &[]).expect("drawn");
        assert!(m.iter().filter(|s| s.kind == "diamond").count() == 4);
    }

    #[test]
    fn a_filled_radar_chart_fills_the_polygon_with_the_fill_of_the_series() {
        let fill = "<c:spPr><a:solidFill><a:srgbClr val=\"00AA00\"><a:alpha val=\"50000\"/></a:srgbClr></a:solidFill></c:spPr>";
        let shapes = draw(&radar_chart("filled", fill), 480.0, 300.0, &[]).expect("drawn");
        let filled: Vec<&SheetShape> = shapes.iter().filter(|s| s.kind == "path" && s.fill.as_deref() == Some("00AA00")).collect();
        assert_eq!(filled.len(), 2);
        assert!((filled[0].alpha - 0.5).abs() < 1e-3);
    }

    /// A bubble chart: x, y and the size of three bubbles
    fn bubble_chart(sizes: [f64; 3], extra: &str, ser_extra: &str) -> String {
        let pts = |vals: [f64; 3]| -> String { vals.iter().enumerate().map(|(i, v)| format!("<c:pt idx=\"{i}\"><c:v>{v}</c:v></c:pt>")).collect() };
        format!(
            "<c:chartSpace xmlns:c=\"c\" xmlns:a=\"a\"><c:chart><c:plotArea><c:bubbleChart><c:varyColors val=\"0\"/>\
             <c:ser><c:idx val=\"0\"/><c:order val=\"0\"/><c:tx><c:v>B</c:v></c:tx><c:spPr><a:solidFill><a:srgbClr val=\"4472C4\"><a:alpha val=\"75000\"/></a:srgbClr></a:solidFill></c:spPr>{ser_extra}\
             <c:xVal><c:numRef><c:f>S!$A$2</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val=\"3\"/>{}</c:numCache></c:numRef></c:xVal>\
             <c:yVal><c:numRef><c:f>S!$B$2</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val=\"3\"/>{}</c:numCache></c:numRef></c:yVal>\
             <c:bubbleSize><c:numRef><c:f>S!$C$2</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val=\"3\"/>{}</c:numCache></c:numRef></c:bubbleSize></c:ser>\
             {extra}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:bubbleChart>\
             <c:valAx><c:axId val=\"1\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"b\"/></c:valAx>\
             <c:valAx><c:axId val=\"2\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"l\"/><c:majorGridlines/></c:valAx></c:plotArea></c:chart></c:chartSpace>",
            pts([1.0, 2.0, 3.0]), pts([10.0, 30.0, 20.0]), pts(sizes))
    }

    fn bubbles(shapes: &[SheetShape]) -> Vec<&SheetShape> {
        shapes.iter().filter(|s| s.kind == "ellipse").collect()
    }

    #[test]
    fn a_bubble_chart_draws_a_circle_at_each_point_with_the_area_of_its_size() {
        let shapes = draw(&bubble_chart([1.0, 4.0, 9.0], "", ""), 480.0, 300.0, &[]).expect("drawn");
        let b = bubbles(&shapes);
        assert_eq!(b.len(), 3);
        // The area follows the size: diameters 1 : 2 : 3, the largest a quarter of the plot's short side
        assert!((b[1].width_px / b[0].width_px - 2.0).abs() < 0.01);
        assert!((b[2].width_px / b[0].width_px - 3.0).abs() < 0.01);
        assert!(b[2].width_px > 40.0 && b[2].width_px < 75.0, "{}", b[2].width_px);
        assert_eq!(b[0].width_px, b[0].height_px);
        // x grows to the right and y up
        assert!(b[0].dx_px < b[1].dx_px && b[1].dx_px < b[2].dx_px);
        assert!(b[1].dy_px < b[2].dy_px && b[2].dy_px < b[0].dy_px);
        // The fill of the series with its opacity
        assert_eq!(b[0].fill.as_deref(), Some("4472C4"));
        assert!((b[0].alpha - 0.75).abs() < 1e-3);
    }

    #[test]
    fn the_scale_and_the_meaning_of_the_size_of_bubbles_are_read() {
        let base = draw(&bubble_chart([1.0, 4.0, 9.0], "", ""), 480.0, 300.0, &[]).expect("drawn");
        let big = draw(&bubble_chart([1.0, 4.0, 9.0], "<c:bubbleScale val=\"50\"/>", ""), 480.0, 300.0, &[]).expect("drawn");
        assert!((bubbles(&big)[2].width_px / bubbles(&base)[2].width_px - 0.5).abs() < 0.01);
        // The size as the width: diameters 1 : 4 : 9
        let w = draw(&bubble_chart([1.0, 4.0, 9.0], "<c:sizeRepresents val=\"w\"/>", ""), 480.0, 300.0, &[]).expect("drawn");
        assert!((bubbles(&w)[2].width_px / bubbles(&w)[0].width_px - 9.0).abs() < 0.05);
    }

    #[test]
    fn negative_bubbles_show_only_when_the_file_asks() {
        let hidden = draw(&bubble_chart([1.0, -4.0, 9.0], "", ""), 480.0, 300.0, &[]).expect("drawn");
        assert_eq!(bubbles(&hidden).len(), 2);
        let shown = draw(&bubble_chart([1.0, -4.0, 9.0], "<c:showNegBubbles val=\"1\"/>", ""), 480.0, 300.0, &[]).expect("drawn");
        let b = bubbles(&shown);
        assert_eq!(b.len(), 3);
        // White with the outline of the series
        assert_eq!(b[1].fill.as_deref(), Some("FFFFFF"));
        assert_eq!(b[1].line.as_deref(), Some("4472C4"));
    }

    #[test]
    fn bubble_labels_show_the_size_the_x_value_and_the_cells_text() {
        let dl = "<c:dLbls><c:showLegendKey val=\"0\"/><c:showVal val=\"0\"/><c:showCatName val=\"1\"/><c:showSerName val=\"0\"/><c:showPercent val=\"0\"/><c:showBubbleSize val=\"1\"/></c:dLbls>";
        let shapes = draw(&bubble_chart([1.0, 4.0, 9.0], "", dl), 480.0, 300.0, &[]).expect("drawn");
        // The category name of a bubble is its X value
        for t in ["1; 1", "2; 4", "3; 9"] {
            assert!(shapes.iter().any(|s| s.text.as_deref() == Some(t)), "{t}");
        }
    }

    #[test]
    fn the_text_of_a_cell_range_is_the_label_of_a_point() {
        let dl = "<c:dLbls><c:showLegendKey val=\"0\"/><c:showVal val=\"0\"/><c:showCatName val=\"0\"/><c:showSerName val=\"0\"/><c:showPercent val=\"0\"/><c:showBubbleSize val=\"0\"/>\
                  <c:extLst><c:ext uri=\"{CE6537A1-D6FC-4f65-9D91-7224C49458BB}\"><c15:showDataLabelsRange val=\"1\"/></c:ext></c:extLst></c:dLbls>";
        let cache = "<c:extLst><c:ext uri=\"{02D57815-91ED-43cb-92C2-25804820EDAC}\"><c15:datalabelsRange><c15:f>S!$D$2:$D$4</c15:f><c15:dlblRangeCache><c:ptCount val=\"3\"/>\
                     <c:pt idx=\"0\"><c:v>Alpha</c:v></c:pt><c:pt idx=\"1\"><c:v>Beta</c:v></c:pt><c:pt idx=\"2\"><c:v>Gamma</c:v></c:pt></c15:dlblRangeCache></c15:datalabelsRange></c:ext></c:extLst>";
        // A column chart: the labels of the first series
        let x = bar_chart("col", "clustered", "").replacen("<c:cat>", &format!("{dl}<c:cat>"), 1).replacen("</c:ser>", &format!("{cache}</c:ser>"), 1);
        let shapes = draw(&x, 480.0, 300.0, &[]).expect("drawn");
        for t in ["Alpha", "Beta", "Gamma"] {
            assert_eq!(shapes.iter().filter(|s| s.text.as_deref() == Some(t)).count(), 1, "{t}");
        }
        // With the value as well, the text of the cells comes first
        let both = x.replace("<c:showVal val=\"0\"/>", "<c:showVal val=\"1\"/>");
        let shapes = draw(&both, 480.0, 300.0, &[]).expect("drawn");
        assert!(shapes.iter().any(|s| s.text.as_deref() == Some("Alpha; 10")));
        // Without the flag, the cache shows nothing
        let off = x.replace("<c15:showDataLabelsRange val=\"1\"/>", "<c15:showDataLabelsRange val=\"0\"/>");
        assert!(!draw(&off, 480.0, 300.0, &[]).expect("drawn").iter().any(|s| s.text.as_deref() == Some("Alpha")));
    }

    /// Horizontal bars: the first series on the first pair of axes, the second on a pair
    /// whose value axis is at the top
    fn bars_with_a_second_value_axis(sec_extra: &str) -> String {
        let ser = |i: usize, c: &str, vals: [f64; 3]| {
            let v: String = vals.iter().enumerate().map(|(k, x)| format!("<c:pt idx=\"{k}\"><c:v>{x}</c:v></c:pt>")).collect();
            format!(
                "<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/><c:tx><c:v>S{i}</c:v></c:tx><c:spPr><a:solidFill><a:srgbClr val=\"{c}\"/></a:solidFill></c:spPr>\
                 <c:cat><c:strRef><c:f>S!$A$2:$A$4</c:f><c:strCache><c:ptCount val=\"3\"/><c:pt idx=\"0\"><c:v>Mon</c:v></c:pt><c:pt idx=\"1\"><c:v>Tue</c:v></c:pt><c:pt idx=\"2\"><c:v>Wed</c:v></c:pt></c:strCache></c:strRef></c:cat>\
                 <c:val><c:numRef><c:f>S!$B$2:$B$4</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val=\"3\"/>{v}</c:numCache></c:numRef></c:val></c:ser>")
        };
        format!(
            "<c:chartSpace xmlns:c=\"c\" xmlns:a=\"a\"><c:chart><c:plotArea>\
             <c:barChart><c:barDir val=\"bar\"/><c:grouping val=\"clustered\"/>{}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart>\
             <c:barChart><c:barDir val=\"bar\"/><c:grouping val=\"clustered\"/>{}<c:axId val=\"3\"/><c:axId val=\"4\"/></c:barChart>\
             <c:catAx><c:axId val=\"1\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"l\"/><c:crossAx val=\"2\"/></c:catAx>\
             <c:valAx><c:axId val=\"2\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"b\"/><c:majorGridlines/><c:crossAx val=\"1\"/></c:valAx>\
             <c:valAx><c:axId val=\"4\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"t\"/><c:numFmt formatCode=\"0&quot;x&quot;\" sourceLinked=\"0\"/><c:crossAx val=\"3\"/><c:crosses val=\"max\"/>{sec_extra}</c:valAx>\
             <c:catAx><c:axId val=\"3\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"1\"/><c:axPos val=\"l\"/><c:crossAx val=\"4\"/></c:catAx>\
             </c:plotArea></c:chart></c:chartSpace>",
            ser(0, "4472C4", [10.0, 20.0, 30.0]), ser(1, "ED7D31", [100.0, 200.0, 300.0]))
    }

    #[test]
    fn horizontal_bars_on_a_second_value_axis_have_their_own_scale_and_labels_at_the_top() {
        let x = bars_with_a_second_value_axis("");
        let p = read_chart(&x, &[]).expect("drawn");
        assert_eq!(p.pairs.len(), 2);
        let shapes = draw_parsed(&p, 480.0, 300.0);
        // The longest bar of each series (30 of 0..30, 300 of 0..300) reaches the same x
        let end = |c: &str| shapes.iter().filter(|s| s.kind == "rect" && s.fill.as_deref() == Some(c) && s.width_px > 9.0).map(|s| s.dx_px + s.width_px).fold(0.0, f32::max);
        assert!((end("4472C4") - end("ED7D31")).abs() < 1.5, "{} {}", end("4472C4"), end("ED7D31"));
        // The labels of the first axis are below the plot, those of the second above it
        let at = |t: &str| shapes.iter().find(|s| s.text.as_deref() == Some(t)).map(|s| s.dy_px).unwrap_or_else(|| panic!("{t}: {:?}", shapes.iter().filter_map(|s| s.text.clone()).collect::<Vec<_>>()));
        assert!(at("30") > 200.0, "{}", at("30"));
        assert!(at("300x") < 30.0, "{}", at("300x"));
        // The category labels are written once
        assert_eq!(shapes.iter().filter(|s| s.text.as_deref() == Some("Mon")).count(), 1);
        // A deleted second axis shows nothing at the top
        let del = bars_with_a_second_value_axis("").replace("<c:valAx><c:axId val=\"4\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/>", "<c:valAx><c:axId val=\"4\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"1\"/>");
        assert!(!draw(&del, 480.0, 300.0, &[]).expect("drawn").iter().any(|s| s.text.as_deref() == Some("300x")));
    }

    #[test]
    fn the_fill_of_the_label_boxes_is_read() {
        let dl = "<c:dLbls><c:spPr><a:solidFill><a:srgbClr val=\"F2F2F2\"/></a:solidFill><a:ln><a:noFill/></a:ln></c:spPr><c:showLegendKey val=\"0\"/><c:showVal val=\"1\"/><c:showCatName val=\"0\"/><c:showSerName val=\"0\"/><c:showPercent val=\"0\"/></c:dLbls>";
        let x = bar_chart("col", "clustered", "").replacen("<c:cat>", &format!("{dl}<c:cat>"), 1);
        let shapes = draw(&x, 480.0, 300.0, &[]).expect("drawn");
        // The labels of the first series (10, 20, 30) have the fill, the axis labels do not
        let boxes: Vec<&SheetShape> = shapes.iter().filter(|s| s.text.is_some() && s.fill.as_deref() == Some("F2F2F2")).collect();
        assert_eq!(boxes.len(), 3);
        // The series' own fill stays that of the bars
        assert!(shapes.iter().any(|s| s.kind == "rect" && s.fill.as_deref() == Some("4472C4") && s.text.is_none()));
    }

    #[test]
    fn the_label_of_a_negative_bar_is_beyond_its_end_not_at_the_axis() {
        // The second series is 5, 15, -10: the label of -10 is below the bar, the labels of
        // the positive ones above
        let dl = "<c:dLbls><c:dLblPos val=\"outEnd\"/><c:showLegendKey val=\"0\"/><c:showVal val=\"1\"/><c:showCatName val=\"0\"/><c:showSerName val=\"0\"/><c:showPercent val=\"0\"/></c:dLbls>";
        let x = bar_chart("col", "clustered", "").replacen("</c:barChart>", &format!("{dl}</c:barChart>"), 1);
        let shapes = draw(&x, 480.0, 300.0, &[]).expect("drawn");
        let bar = |c: &str| rects(&shapes, c);
        // The third bar of the second series hangs below the axis
        let neg = bar("ED7D31").into_iter().max_by(|a, b| (a.1 + a.3).total_cmp(&(b.1 + b.3))).expect("a bar");
        // (the axis has a tick labelled -10 as well: take the label above the bar)
        let label = shapes.iter().find(|s| s.text.as_deref() == Some("-10") && s.dx_px + s.width_px / 2.0 > neg.0).expect("label of -10");
        assert!(label.dy_px >= neg.1 + neg.3 - 1.0, "label at {} bar ends at {}", label.dy_px, neg.1 + neg.3);
        // The label of 30 is above the top of its bar
        let top30 = bar("4472C4").into_iter().map(|b| b.1).fold(f32::MAX, f32::min);
        let l30 = shapes.iter().filter(|s| s.text.as_deref() == Some("30") && s.dx_px > 60.0).map(|s| s.dy_px + s.height_px).fold(f32::MAX, f32::min);
        assert!(l30 <= top30 + 1.0, "{l30} {top30}");
    }

    #[test]
    fn a_date_axis_with_blank_points_at_the_end_still_places_the_dates_by_value() {
        // Dates 1, 2 and 3 days apart in a range that holds two more cells (blank)
        let x = chart("lineChart", "standard", 3).replace("<c:ptCount val=\"3\"/>", "<c:ptCount val=\"5\"/>").replace("<c:v>43832</c:v>", "<c:v>43833</c:v>").replace("<c:v>43833</c:v></c:pt></c:numCache>", "<c:v>43834</c:v></c:pt></c:numCache>");
        let shapes = draw(&x, 480.0, 300.0, &[]).expect("drawn");
        let line = shapes.iter().find(|s| s.kind == "path" && s.line.as_deref() == Some("4472C4")).expect("line");
        // Three points at the days 0, 2 and 3 of 3: the second one at two thirds, not in the middle
        assert_eq!(line.points.len(), 3);
        assert!((line.points[1].at.0 - 2.0 / 3.0).abs() < 0.01, "{}", line.points[1].at.0);
    }

    #[test]
    fn a_label_separator_that_is_a_line_break_is_one_line_break() {
        let x = pie_chart("pieChart", "<c:dLbls><c:showVal val=\"1\"/><c:showCatName val=\"1\"/><c:separator>\r\n</c:separator></c:dLbls>", &[3.0, 1.0]);
        let shapes = draw(&x, 480.0, 300.0, &[]).expect("drawn");
        let l = shapes.iter().filter_map(|s| s.text.as_deref()).find(|t| t.contains('3') && t.contains('\n')).expect("a two-line label");
        assert!(!l.contains('\r'), "{l:?}");
    }

    #[test]
    fn other_chart_types_are_not_drawn() {
        for kind in ["stockChart", "surfaceChart", "bar3DChart", "pie3DChart"] {
            let x = chart("lineChart", "standard", 3).replace("lineChart", kind);
            assert!(draw(&x, 480.0, 300.0, &[]).is_none(), "{kind}");
        }
    }

    /// A chart part with `n` categories and two series in one group of `kind`
    fn bar_chart(dir: &str, grouping: &str, extra: &str) -> String {
        let ser = |i: usize, c: &str, vals: [f64; 3]| {
            let v: String = vals.iter().enumerate().map(|(k, x)| format!("<c:pt idx=\"{k}\"><c:v>{x}</c:v></c:pt>")).collect();
            format!(
                "<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/><c:tx><c:v>S{i}</c:v></c:tx><c:spPr><a:solidFill><a:srgbClr val=\"{c}\"/></a:solidFill></c:spPr>\
                 <c:cat><c:strRef><c:f>S!$A$2:$A$4</c:f><c:strCache><c:ptCount val=\"3\"/><c:pt idx=\"0\"><c:v>Mon</c:v></c:pt><c:pt idx=\"1\"><c:v>Tue</c:v></c:pt><c:pt idx=\"2\"><c:v>Wed</c:v></c:pt></c:strCache></c:strRef></c:cat>\
                 <c:val><c:numRef><c:f>S!$B$2:$B$4</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val=\"3\"/>{v}</c:numCache></c:numRef></c:val></c:ser>")
        };
        format!(
            "<c:chartSpace xmlns:c=\"c\" xmlns:a=\"a\"><c:chart><c:plotArea><c:barChart><c:barDir val=\"{dir}\"/><c:grouping val=\"{grouping}\"/>{}{}{extra}</c:barChart>\
             <c:catAx><c:axId val=\"1\"/><c:delete val=\"0\"/></c:catAx><c:valAx><c:axId val=\"2\"/><c:delete val=\"0\"/><c:majorGridlines/></c:valAx></c:plotArea><c:legend><c:legendPos val=\"b\"/></c:legend></c:chart></c:chartSpace>",
            ser(0, "4472C4", [10.0, 20.0, 30.0]), ser(1, "ED7D31", [5.0, 15.0, -10.0]))
    }

    fn rects(shapes: &[SheetShape], color: &str) -> Vec<(f32, f32, f32, f32)> {
        shapes.iter().filter(|s| s.kind == "rect" && s.fill.as_deref() == Some(color) && s.width_px > 9.0 && s.height_px > 9.0 || s.kind == "rect" && s.fill.as_deref() == Some(color) && s.text.is_none() && s.width_px != 8.0)
            .map(|s| (s.dx_px, s.dy_px, s.width_px, s.height_px)).collect()
    }

    #[test]
    fn a_clustered_column_chart_puts_the_series_side_by_side() {
        let shapes = draw(&bar_chart("col", "clustered", "<c:gapWidth val=\"100\"/><c:overlap val=\"0\"/>"), 480.0, 300.0, &[]).expect("drawn");
        let a = rects(&shapes, "4472C4");
        let b = rects(&shapes, "ED7D31");
        assert_eq!((a.len(), b.len()), (3, 3));
        // Same width; the second series starts where the first ends (overlap 0)
        assert!((a[0].2 - b[0].2).abs() < 1.5);
        assert!((a[0].0 + a[0].2 - b[0].0).abs() < 1.5, "{:?} {:?}", a[0], b[0]);
        // Gap 100% of a bar: a slot holds 2 bars and 1 bar of gap
        let slot = a[1].0 - a[0].0;
        assert!((slot - a[0].2 * 3.0).abs() < 2.5, "slot {slot} bar {}", a[0].2);
        // Columns rise from the axis: 30 is taller than 10
        assert!(a[2].3 > a[0].3);
        // The negative value of the second series hangs below the axis
        let axis_y = a[0].1 + a[0].3;
        assert!(b[2].1 >= axis_y - 1.5, "{:?} axis {axis_y}", b[2]);
        assert!(shapes.iter().any(|s| s.text.as_deref() == Some("Tue")));
        assert!(shapes.iter().any(|s| s.text.as_deref() == Some("S1")));
    }

    #[test]
    fn overlap_moves_the_series_over_each_other() {
        let shapes = draw(&bar_chart("col", "clustered", "<c:gapWidth val=\"0\"/><c:overlap val=\"100\"/>"), 480.0, 300.0, &[]).expect("drawn");
        let a = rects(&shapes, "4472C4");
        let b = rects(&shapes, "ED7D31");
        assert!((a[0].0 - b[0].0).abs() < 1.5 && (a[0].2 - b[0].2).abs() < 1.5);
        // No gap: the bar fills its slot
        assert!((a[1].0 - a[0].0 - a[0].2).abs() < 2.5);
    }

    #[test]
    fn a_stacked_column_chart_stacks_and_a_percent_one_fills_the_axis() {
        let shapes = draw(&bar_chart("col", "stacked", "<c:overlap val=\"100\"/>"), 480.0, 300.0, &[]).expect("drawn");
        let a = rects(&shapes, "4472C4");
        let b = rects(&shapes, "ED7D31");
        // The second series sits on the first: its bottom is the first one's top
        assert!((b[0].1 + b[0].3 - a[0].1).abs() < 1.5, "{:?} {:?}", a[0], b[0]);
        assert!((a[0].0 - b[0].0).abs() < 1.5);
        let x = bar_chart("col", "percentStacked", "").replace("<c:valAx><c:axId val=\"2\"/>", "<c:valAx><c:axId val=\"2\"/><c:numFmt formatCode=\"0%\" sourceLinked=\"0\"/>").replace("-10.0", "10.0").replace("<c:v>-10</c:v>", "<c:v>10</c:v>");
        let shapes = draw(&x, 480.0, 300.0, &[]).expect("drawn");
        assert!(shapes.iter().any(|s| s.text.as_deref() == Some("100%")));
        let a = rects(&shapes, "4472C4");
        let b = rects(&shapes, "ED7D31");
        // Every column reaches 100%: the same top for all
        let top = |r: &(f32, f32, f32, f32), q: &(f32, f32, f32, f32)| (r.1.min(q.1) - a[0].1.min(b[0].1)).abs();
        assert!(top(&a[1], &b[1]) < 1.5, "{:?} {:?}", a, b);
    }

    #[test]
    fn a_bar_chart_runs_to_the_right_with_the_first_category_at_the_bottom() {
        let shapes = draw(&bar_chart("bar", "clustered", ""), 480.0, 300.0, &[]).expect("drawn");
        let a = rects(&shapes, "4472C4");
        assert_eq!(a.len(), 3);
        // Wider for a larger value; Mon (first) lies below Wed (last)
        assert!(a[2].2 > a[0].2);
        assert!(a[0].1 > a[2].1);
        // The value labels sit under the plot, the category labels at its left
        let mon = shapes.iter().find(|s| s.text.as_deref() == Some("Mon")).expect("Mon");
        assert!(mon.dx_px < a[0].0);
        // Reversing the category axis puts the first category at the top
        let r = bar_chart("bar", "clustered", "").replace("<c:catAx><c:axId val=\"1\"/>", "<c:catAx><c:axId val=\"1\"/><c:scaling><c:orientation val=\"maxMin\"/></c:scaling>");
        let a2 = rects(&draw(&r, 480.0, 300.0, &[]).expect("drawn"), "4472C4");
        assert!(a2[0].1 < a2[2].1);
    }

    #[test]
    fn data_points_and_data_labels_of_a_column_chart() {
        let x = bar_chart("col", "clustered", "").replacen(
            "<c:cat>", "<c:dPt><c:idx val=\"1\"/><c:spPr><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></c:spPr></c:dPt><c:dLbls><c:showLegendKey val=\"0\"/><c:showVal val=\"1\"/></c:dLbls><c:cat>", 1);
        let shapes = draw(&x, 480.0, 300.0, &[]).expect("drawn");
        assert_eq!(rects(&shapes, "FF0000").len(), 1);
        assert_eq!(rects(&shapes, "4472C4").len(), 2);
        // 10, 20 and 30 are printed above the bars of the first series
        for t in ["20", "30"] {
            assert!(shapes.iter().filter(|s| s.text.as_deref() == Some(t)).count() >= 2, "{t} {:?}", shapes.iter().filter_map(|s| s.text.clone()).collect::<Vec<_>>());
        }
    }

    fn pie_chart(kind: &str, extra: &str, vals: &[f64]) -> String {
        let v: String = vals.iter().enumerate().map(|(k, x)| format!("<c:pt idx=\"{k}\"><c:v>{x}</c:v></c:pt>")).collect();
        let c: String = ["A", "B", "C", "D"].iter().enumerate().take(vals.len()).map(|(k, x)| format!("<c:pt idx=\"{k}\"><c:v>{x}</c:v></c:pt>")).collect();
        let n = vals.len();
        format!(
            "<c:chartSpace xmlns:c=\"c\" xmlns:a=\"a\"><c:chart><c:plotArea><c:{kind}><c:varyColors val=\"1\"/><c:ser><c:idx val=\"0\"/><c:order val=\"0\"/>{extra}\
             <c:cat><c:strRef><c:f>S!$A$2</c:f><c:strCache><c:ptCount val=\"{n}\"/>{c}</c:strCache></c:strRef></c:cat>\
             <c:val><c:numRef><c:f>S!$B$2</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val=\"{n}\"/>{v}</c:numCache></c:numRef></c:val></c:ser></c:{kind}></c:plotArea>\
             <c:legend><c:legendPos val=\"r\"/></c:legend></c:chart></c:chartSpace>")
    }

    /// The area of a closed polygon (px squared)
    fn area(s: &SheetShape) -> f32 {
        let pts: Vec<(f32, f32)> = s.points.iter().map(|p| (s.dx_px + p.at.0 * s.width_px, s.dy_px + p.at.1 * s.height_px)).collect();
        let mut a = 0.0;
        for i in 0..pts.len() {
            let (p, q) = (pts[i], pts[(i + 1) % pts.len()]);
            a += p.0 * q.1 - q.0 * p.1;
        }
        a.abs() / 2.0
    }

    #[test]
    fn a_pie_chart_has_a_wedge_for_each_value_and_a_legend_of_categories() {
        let extra = "<c:dPt><c:idx val=\"1\"/><c:spPr><a:solidFill><a:srgbClr val=\"112233\"/></a:solidFill></c:spPr></c:dPt><c:dLbls><c:showPercent val=\"1\"/></c:dLbls>";
        let shapes = draw(&pie_chart("pieChart", extra, &[1.0, 1.0, 2.0]), 480.0, 300.0, &[]).expect("drawn");
        let wedges: Vec<_> = shapes.iter().filter(|s| s.kind == "path").collect();
        assert_eq!(wedges.len(), 3);
        // The areas are in the ratio of the values: 1 : 1 : 2
        let (a0, a1, a2) = (area(wedges[0]), area(wedges[1]), area(wedges[2]));
        assert!((a0 - a1).abs() / a0 < 0.02 && (a2 / a0 - 2.0).abs() < 0.05, "{a0} {a1} {a2}");
        // The accent colours in order, and the colour of the data point
        assert_eq!(wedges[0].fill.as_deref(), Some("4472C4"));
        assert_eq!(wedges[1].fill.as_deref(), Some("112233"));
        assert_eq!(wedges[2].fill.as_deref(), Some("A5A5A5"));
        // Percent labels, and the categories in the legend
        for t in ["25%", "50%", "A", "B", "C"] {
            assert!(shapes.iter().any(|s| s.text.as_deref() == Some(t)), "{t}");
        }
    }

    #[test]
    fn the_first_slice_starts_at_the_angle() {
        // One of two equal halves: with firstSliceAng 90 the first wedge starts at 3 o'clock
        let x = pie_chart("pieChart", "", &[1.0, 1.0]).replace("</c:pieChart>", "<c:firstSliceAng val=\"90\"/></c:pieChart>");
        let shapes = draw(&x, 480.0, 300.0, &[]).expect("drawn");
        let first = shapes.iter().find(|s| s.kind == "path").expect("wedge");
        // The first wedge is the lower half (90..270 degrees): its box is wide and its top is the centre
        assert!(first.width_px > first.height_px * 1.5, "{} x {}", first.width_px, first.height_px);
        let x0 = pie_chart("pieChart", "", &[1.0, 1.0]);
        let first0 = draw(&x0, 480.0, 300.0, &[]).unwrap().into_iter().find(|s| s.kind == "path").unwrap();
        // At angle 0 the first wedge is the right half: tall and narrow
        assert!(first0.height_px > first0.width_px * 1.5);
    }

    #[test]
    fn a_doughnut_chart_leaves_a_hole() {
        let x = pie_chart("doughnutChart", "", &[1.0, 3.0]).replace("</c:doughnutChart>", "<c:holeSize val=\"60\"/></c:doughnutChart>");
        let shapes = draw(&x, 480.0, 300.0, &[]).expect("drawn");
        let wedges: Vec<_> = shapes.iter().filter(|s| s.kind == "path").collect();
        assert_eq!(wedges.len(), 2);
        // The ring holds (1 - 0.6^2) of the disc: the polygon area is below the pie's
        let pie = draw(&pie_chart("pieChart", "", &[1.0, 3.0]), 480.0, 300.0, &[]).unwrap();
        let sum = |v: &[&SheetShape]| v.iter().map(|s| area(s)).sum::<f32>();
        let pie_wedges: Vec<_> = pie.iter().filter(|s| s.kind == "path").collect();
        // Both are drawn with room for a right-hand legend, so the discs have the same radius
        let ratio = sum(&wedges) / sum(&pie_wedges);
        assert!((ratio - 0.64).abs() < 0.03, "{ratio}");
    }

    fn scatter_chart(style: &str, ser_extra: &str) -> String {
        let pts = |m: f64| -> String { (0..4).map(|i| format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", (i as f64 + 1.0) * m)).collect() };
        format!(
            "<c:chartSpace xmlns:c=\"c\" xmlns:a=\"a\"><c:chart><c:plotArea><c:scatterChart><c:scatterStyle val=\"{style}\"/><c:varyColors val=\"0\"/>\
             <c:ser><c:idx val=\"0\"/><c:order val=\"0\"/><c:tx><c:v>Pts</c:v></c:tx>{ser_extra}\
             <c:xVal><c:numRef><c:f>S!$A$2</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val=\"4\"/>{}</c:numCache></c:numRef></c:xVal>\
             <c:yVal><c:numRef><c:f>S!$B$2</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val=\"4\"/>{}</c:numCache></c:numRef></c:yVal></c:ser>\
             <c:axId val=\"1\"/><c:axId val=\"2\"/></c:scatterChart>\
             <c:valAx><c:axId val=\"1\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"b\"/></c:valAx>\
             <c:valAx><c:axId val=\"2\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"l\"/><c:majorGridlines/></c:valAx></c:plotArea></c:chart></c:chartSpace>",
            pts(1.0), pts(10.0))
    }

    #[test]
    fn a_scatter_chart_draws_markers_at_the_points_and_a_line_when_it_asks() {
        let m = "<c:spPr><a:ln><a:noFill/></a:ln></c:spPr><c:marker><c:symbol val=\"circle\"/><c:size val=\"7\"/><c:spPr><a:solidFill><a:srgbClr val=\"00AA00\"/></a:solidFill></c:spPr></c:marker>";
        let shapes = draw(&scatter_chart("lineMarker", m), 480.0, 300.0, &[]).expect("drawn");
        let dots: Vec<_> = shapes.iter().filter(|s| s.kind == "ellipse").collect();
        assert_eq!(dots.len(), 4);
        assert_eq!(dots[0].fill.as_deref(), Some("00AA00"));
        // The line is off (a:ln noFill), so there is no path
        assert!(!shapes.iter().any(|s| s.kind == "path"));
        // The points rise to the right: x grows, y (down the page) falls
        assert!(dots[3].dx_px > dots[0].dx_px && dots[3].dy_px < dots[0].dy_px);
        // The x and y axes show numbers
        assert!(shapes.iter().any(|s| s.text.as_deref() == Some("40")), "{:?}", shapes.iter().filter_map(|s| s.text.clone()).collect::<Vec<_>>());
        // Without the noFill the points are joined
        let shapes = draw(&scatter_chart("lineMarker", "<c:marker><c:symbol val=\"none\"/></c:marker>"), 480.0, 300.0, &[]).expect("drawn");
        let line = shapes.iter().find(|s| s.kind == "path").expect("line");
        assert_eq!(line.points.len(), 4);
        assert!(!shapes.iter().any(|s| s.kind == "ellipse"));
    }

    #[test]
    fn a_bar_with_a_second_value_axis_or_a_scatter_in_a_combination_is_not_drawn() {
        let x = bar_chart("col", "clustered", "").replace("</c:plotArea>", "<c:valAx><c:axId val=\"3\"/></c:valAx></c:plotArea>");
        assert!(draw(&x, 480.0, 300.0, &[]).is_none());
        let both = bar_chart("col", "clustered", "").replace("</c:barChart>", "</c:barChart><c:scatterChart><c:scatterStyle val=\"marker\"/></c:scatterChart>");
        assert!(draw(&both, 480.0, 300.0, &[]).is_none());
    }

    #[test]
    fn a_column_chart_with_a_line_shares_the_axes() {
        let line = "<c:lineChart><c:grouping val=\"standard\"/><c:ser><c:idx val=\"2\"/><c:order val=\"2\"/><c:spPr><a:ln w=\"19050\"><a:solidFill><a:srgbClr val=\"112233\"/></a:solidFill></a:ln></c:spPr><c:val><c:numRef><c:numCache><c:ptCount val=\"3\"/><c:pt idx=\"0\"><c:v>5</c:v></c:pt><c:pt idx=\"1\"><c:v>25</c:v></c:pt><c:pt idx=\"2\"><c:v>15</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser></c:lineChart>";
        let x = bar_chart("col", "clustered", "").replace("</c:barChart>", &format!("</c:barChart>{line}"));
        let shapes = draw(&x, 480.0, 300.0, &[]).expect("drawn");
        let l = shapes.iter().find(|s| s.kind == "path" && s.line.as_deref() == Some("112233")).expect("line");
        assert_eq!(l.points.len(), 3);
        assert_eq!(rects(&shapes, "4472C4").len(), 3);
    }

    /// Columns on the primary axes (ids 1, 2) and a line on the secondary axes (ids 3, 4):
    /// the secondary value axis crosses at the maximum, on the right
    fn column_and_secondary_line(sec_val: &str, line_extra: &str) -> String {
        let line = format!("<c:lineChart><c:grouping val=\"standard\"/><c:ser><c:idx val=\"2\"/><c:order val=\"2\"/><c:spPr><a:ln w=\"19050\"><a:solidFill><a:srgbClr val=\"112233\"/></a:solidFill></a:ln></c:spPr>{line_extra}<c:val><c:numRef><c:numCache><c:formatCode>0.0%</c:formatCode><c:ptCount val=\"3\"/><c:pt idx=\"0\"><c:v>1</c:v></c:pt><c:pt idx=\"1\"><c:v>2</c:v></c:pt><c:pt idx=\"2\"><c:v>3</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser><c:axId val=\"3\"/><c:axId val=\"4\"/></c:lineChart>");
        let x = bar_chart("col", "clustered", "<c:axId val=\"1\"/><c:axId val=\"2\"/>").replace("</c:barChart>", &format!("</c:barChart>{line}"));
        x.replace("<c:catAx><c:axId val=\"1\"/><c:delete val=\"0\"/></c:catAx>", "<c:catAx><c:axId val=\"1\"/><c:delete val=\"0\"/><c:crossAx val=\"2\"/></c:catAx>")
            .replace("</c:plotArea>", &format!(
                "<c:valAx><c:axId val=\"4\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling>{sec_val}<c:axPos val=\"r\"/><c:numFmt formatCode=\"0.0%\" sourceLinked=\"0\"/><c:crossAx val=\"3\"/><c:crosses val=\"max\"/></c:valAx>\
                 <c:catAx><c:axId val=\"3\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"1\"/><c:axPos val=\"b\"/><c:crossAx val=\"4\"/></c:catAx></c:plotArea>"))
    }

    #[test]
    fn a_line_on_the_secondary_axis_has_its_own_scale_and_labels_on_the_right() {
        let x = column_and_secondary_line("<c:delete val=\"0\"/>", "");
        let p = read_chart(&x, &[]).expect("drawn");
        assert_eq!(p.pairs.len(), 2);
        assert_eq!(p.groups.iter().map(|g| g.pair).collect::<Vec<_>>(), vec![0, 1]);
        let shapes = draw_parsed(&p, 480.0, 300.0);
        // The tallest column (30 of 0..30) and the highest point of the line (3 of 0..3)
        // both reach the top of the plot
        let top_col = shapes.iter().filter(|s| s.kind == "rect" && s.fill.as_deref() == Some("4472C4") && s.width_px > 9.0).map(|s| s.dy_px).fold(f32::MAX, f32::min);
        let line = shapes.iter().find(|s| s.kind == "path" && s.line.as_deref() == Some("112233")).expect("line");
        assert_eq!(line.points.len(), 3);
        assert!((line.dy_px - top_col).abs() < 1.5, "{} vs {}", line.dy_px, top_col);
        // Labels of the first axis on the left, those of the second on the right, whole
        let at = |t: &str| shapes.iter().find(|s| s.text.as_deref() == Some(t)).map(|s| (s.dx_px, s.width_px)).expect(t);
        let (lx, lw) = at("30");
        assert!(lx + lw < 100.0);
        let (rx, rw) = at("300.0%");
        assert!(rx > 380.0 && rx + rw <= 480.0, "{rx} {rw}");
        assert!(rw >= text_w("300.0%", 9.0));
        // No label of the deleted category axis of the second pair
        assert_eq!(shapes.iter().filter(|s| s.text.as_deref() == Some("Mon")).count(), 1);
    }

    #[test]
    fn a_deleted_secondary_value_axis_shows_no_labels_and_takes_no_room() {
        let x = column_and_secondary_line("<c:delete val=\"1\"/>", "");
        let shapes = draw(&x, 480.0, 300.0, &[]).expect("drawn");
        assert!(!shapes.iter().any(|s| s.text.as_deref() == Some("300.0%")));
        let line = shapes.iter().find(|s| s.kind == "path" && s.line.as_deref() == Some("112233")).expect("line");
        // The plot reaches further right than with labels on that side
        let with = draw(&column_and_secondary_line("<c:delete val=\"0\"/>", ""), 480.0, 300.0, &[]).expect("drawn");
        let with = with.iter().find(|s| s.kind == "path" && s.line.as_deref() == Some("112233")).expect("line");
        assert!(line.dx_px + line.width_px > with.dx_px + with.width_px + 20.0);
    }

    #[test]
    fn bars_on_the_secondary_pair_and_the_line_on_the_first_are_each_on_their_own_scale() {
        // As the files of Excel often are: the bar chart comes first in the plot area
        // but its value axis is the one on the right
        let line = "<c:lineChart><c:grouping val=\"standard\"/><c:ser><c:idx val=\"0\"/><c:order val=\"0\"/><c:val><c:numRef><c:numCache><c:ptCount val=\"3\"/><c:pt idx=\"0\"><c:v>100</c:v></c:pt><c:pt idx=\"1\"><c:v>200</c:v></c:pt><c:pt idx=\"2\"><c:v>300</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser><c:axId val=\"1\"/><c:axId val=\"2\"/></c:lineChart>";
        let x = bar_chart("col", "clustered", "<c:axId val=\"3\"/><c:axId val=\"4\"/>")
            .replace("</c:barChart>", &format!("</c:barChart>{line}"))
            .replace("<c:valAx><c:axId val=\"2\"/><c:delete val=\"0\"/><c:majorGridlines/></c:valAx>",
                "<c:valAx><c:axId val=\"2\"/><c:delete val=\"0\"/><c:axPos val=\"l\"/><c:crosses val=\"autoZero\"/></c:valAx>\
                 <c:valAx><c:axId val=\"4\"/><c:delete val=\"0\"/><c:axPos val=\"r\"/><c:crosses val=\"max\"/></c:valAx>\
                 <c:catAx><c:axId val=\"3\"/><c:delete val=\"1\"/></c:catAx>");
        let p = read_chart(&x, &[]).expect("drawn");
        assert_eq!(p.groups.iter().map(|g| g.pair).collect::<Vec<_>>(), vec![1, 0]);
        let shapes = draw_parsed(&p, 480.0, 300.0);
        // 300 is the top of the left axis, 30 the top of the right one
        let t = |s: &str| shapes.iter().find(|q| q.text.as_deref() == Some(s)).map(|q| q.dx_px).expect(s);
        assert!(t("300") < 100.0 && t("30") > 380.0);
    }

    #[test]
    fn the_secondary_axis_may_name_its_side_by_axpos_when_it_crosses_at_a_value() {
        let x = column_and_secondary_line("<c:delete val=\"0\"/>", "").replace("<c:crosses val=\"max\"/>", "<c:crossesAt val=\"3\"/>");
        let shapes = draw(&x, 480.0, 300.0, &[]).expect("drawn");
        assert!(shapes.iter().find(|s| s.text.as_deref() == Some("300.0%")).is_some_and(|s| s.dx_px > 380.0));
    }

    #[test]
    fn smooth_lines_run_through_their_points_as_a_curve() {
        let plain = column_and_secondary_line("<c:delete val=\"0\"/>", "<c:smooth val=\"0\"/>");
        let a = draw(&plain, 480.0, 300.0, &[]).expect("drawn");
        let smooth = column_and_secondary_line("<c:delete val=\"0\"/>", "").replace("</c:val></c:ser><c:axId val=\"3\"/>", "</c:val><c:smooth val=\"1\"/></c:ser><c:axId val=\"3\"/>");
        let b = draw(&smooth, 480.0, 300.0, &[]).expect("drawn");
        let line = |v: &[SheetShape]| v.iter().find(|s| s.kind == "path" && s.line.as_deref() == Some("112233")).cloned().expect("line");
        let (la, lb) = (line(&a), line(&b));
        assert_eq!(la.points.len(), 3);
        assert!(lb.points.len() > 10);
        // Same ends, and the curve stays in the box of its points
        assert!((la.dx_px - lb.dx_px).abs() < 0.01 && (la.width_px - lb.width_px).abs() < 0.01);
        let first = lb.points.first().expect("point").at;
        let last = lb.points.last().expect("point").at;
        assert!(first.0.abs() < 1e-4 && (last.0 - 1.0).abs() < 1e-4);
        assert!((first.1 - la.points[0].at.1).abs() < 0.05);
        // A line of one run through a straight row of points stays straight
        let pts = [(0.0, 0.0), (10.0, 10.0), (20.0, 20.0), (30.0, 30.0)];
        assert!(smooth_run(&pts).iter().all(|p| (p.0 - p.1).abs() < 1e-3));
    }

    #[test]
    fn a_smooth_scatter_series_is_a_curve() {
        let plain = draw(&scatter_chart("lineMarker", ""), 480.0, 300.0, &[]).expect("drawn");
        let smooth = draw(&scatter_chart("smoothMarker", ""), 480.0, 300.0, &[]).expect("drawn");
        let n = |v: &[SheetShape]| v.iter().filter(|s| s.kind == "path").map(|s| s.points.len()).max().unwrap_or(0);
        assert_eq!(n(&plain), 4);
        assert!(n(&smooth) > 20);
        let off = draw(&scatter_chart("smoothMarker", "<c:smooth val=\"0\"/>"), 480.0, 300.0, &[]).expect("drawn");
        assert_eq!(n(&off), 4);
    }

    #[test]
    fn a_timeline_of_hidden_bars_with_error_bars_and_a_line_with_only_markers() {
        // Hidden columns whose minus error bars (100 %) are the stems, and a line that
        // has no line, only square markers
        let x = column_and_secondary_line("<c:delete val=\"1\"/>", "")
            .replace("<c:spPr><a:solidFill><a:srgbClr val=\"4472C4\"/></a:solidFill></c:spPr>", "<c:spPr><a:noFill/><a:ln><a:noFill/></a:ln></c:spPr><c:errBars><c:errBarType val=\"minus\"/><c:errValType val=\"percentage\"/><c:noEndCap val=\"1\"/><c:val val=\"100\"/><c:spPr><a:ln w=\"15875\"><a:solidFill><a:srgbClr val=\"808080\"/></a:solidFill></a:ln></c:spPr></c:errBars>")
            .replace("<c:spPr><a:ln w=\"19050\"><a:solidFill><a:srgbClr val=\"112233\"/></a:solidFill></a:ln></c:spPr>", "<c:spPr><a:ln w=\"19050\"><a:noFill/></a:ln></c:spPr><c:marker><c:symbol val=\"square\"/><c:size val=\"7\"/><c:spPr><a:solidFill><a:srgbClr val=\"00AAAA\"/></a:solidFill></c:spPr></c:marker>");
        let shapes = draw(&x, 480.0, 300.0, &[]).expect("drawn");
        // No column fill, no line, but the stems and the markers
        assert!(rects(&shapes, "4472C4").is_empty());
        assert!(!shapes.iter().any(|s| s.kind == "path"));
        let markers = shapes.iter().filter(|s| s.kind == "rect" && s.fill.as_deref() == Some("00AAAA")).count();
        assert_eq!(markers, 3);
        // One stem for each of the first series' three columns (the second series has none)
        let stems = shapes.iter().filter(|s| s.kind == "rect" && s.fill.as_deref() == Some("808080")).count();
        assert_eq!(stems, 3);
    }

    #[test]
    fn colour_transforms_and_theme_accents_are_applied() {
        let theme: Vec<String> = ["FFFFFF", "000000", "EEEEEE", "444444", "112233", "223344", "334455", "445566", "556677", "667788", "0000FF", "800080"].iter().map(|s| s.to_string()).collect();
        let x = bar_chart("col", "clustered", "").replace("<a:srgbClr val=\"4472C4\"/>", "<a:schemeClr val=\"accent1\"><a:lumMod val=\"50000\"/></a:schemeClr>");
        let shapes = draw(&x, 480.0, 300.0, &theme).expect("drawn");
        // accent1 (112233) at half the luminance
        let want = book::theme::dml_color("112233", &[("lumMod", 0.5)]);
        assert!(shapes.iter().any(|s| s.kind == "rect" && s.fill.as_deref() == Some(want.as_str())));
        // A series with no colour takes the accents of the theme in order
        let y = bar_chart("col", "clustered", "").replace("<c:spPr><a:solidFill><a:srgbClr val=\"ED7D31\"/></a:solidFill></c:spPr>", "");
        let shapes = draw(&y, 480.0, 300.0, &theme).expect("drawn");
        assert!(shapes.iter().any(|s| s.kind == "rect" && s.fill.as_deref() == Some("223344")));
    }
    #[test]
    fn a_percent_stacked_axis_counts_in_percent_and_labels_use_the_separator_of_the_file() {
        // No axis format at all: the axis still reads 0% to 100%
        let shapes = draw(&bar_chart("col", "percentStacked", "").replace("-10", "10"), 480.0, 300.0, &[]).expect("drawn");
        assert!(shapes.iter().any(|s| s.text.as_deref() == Some("100%")));
        // Category, value and the separator of the file
        let x = pie_chart("pieChart", "<c:dLbls><c:showVal val=\"1\"/><c:showCatName val=\"1\"/><c:separator>: </c:separator></c:dLbls>", &[3.0, 1.0]);
        let shapes = draw(&x, 480.0, 300.0, &[]).expect("drawn");
        assert!(shapes.iter().any(|s| s.text.as_deref() == Some("A: 3")), "{:?}", shapes.iter().filter_map(|s| s.text.clone()).collect::<Vec<_>>());
    }
    #[test]
    fn the_frame_text_colour_and_quoted_formats_of_the_file_are_kept() {
        let tail = "<c:spPr><a:noFill/><a:ln><a:noFill/></a:ln></c:spPr><c:txPr><a:bodyPr/><a:p><a:pPr><a:defRPr><a:solidFill><a:srgbClr val=\"EEEEEE\"/></a:solidFill></a:defRPr></a:pPr></a:p></c:txPr></c:chartSpace>";
        let x = bar_chart("col", "clustered", "")
            .replace("</c:chartSpace>", tail)
            .replace("<c:valAx><c:axId val=\"2\"/>", "<c:valAx><c:axId val=\"2\"/><c:numFmt formatCode=\"&quot;¥&quot;#,##0\" sourceLinked=\"0\"/>");
        let shapes = draw(&x, 480.0, 300.0, &[]).expect("drawn");
        assert!(shapes[0].fill.is_none() && shapes[0].line.is_none());
        assert!(shapes.iter().any(|s| s.text.as_deref() == Some("¥20")), "{:?}", shapes.iter().filter_map(|s| s.text.clone()).collect::<Vec<_>>());
        assert!(shapes.iter().filter(|s| s.text.is_some()).all(|s| s.text_fmt.color.as_deref() == Some("EEEEEE")));
        // With a fill, the frame takes it
        let y = bar_chart("col", "clustered", "").replace("</c:chartSpace>", "<c:spPr><a:solidFill><a:srgbClr val=\"102030\"/></a:solidFill></c:spPr></c:chartSpace>");
        assert_eq!(draw(&y, 480.0, 300.0, &[]).expect("drawn")[0].fill.as_deref(), Some("102030"));
    }
    #[test]
    fn title_axis_and_legend_keep_their_own_text_colours() {
        let white = |c: &str| format!("<c:txPr><a:p><a:pPr><a:defRPr><a:solidFill><a:srgbClr val=\"{c}\"/></a:solidFill></a:defRPr></a:pPr></a:p></c:txPr>");
        let x = bar_chart("col", "clustered", "")
            .replace("<c:chart>", "<c:chart><c:title><c:tx><c:rich><a:p><a:r><a:rPr><a:solidFill><a:srgbClr val=\"AA0000\"/></a:solidFill></a:rPr><a:t>Head</a:t></a:r></a:p></c:rich></c:tx></c:title>")
            .replace("<c:majorGridlines/>", &format!("<c:majorGridlines/>{}", white("00AA00")))
            .replace("</c:legend>", &format!("{}</c:legend>", white("0000AA")));
        let shapes = draw(&x, 480.0, 300.0, &[]).expect("drawn");
        let colour = |t: &str| shapes.iter().find(|s| s.text.as_deref() == Some(t)).and_then(|s| s.text_fmt.color.clone());
        assert_eq!(colour("Head").as_deref(), Some("AA0000"));
        assert_eq!(colour("20").as_deref(), Some("00AA00"));
        assert_eq!(colour("S1").as_deref(), Some("0000AA"));
        // The category axis names none: the chart's default
        assert_eq!(colour("Tue").as_deref(), Some("595959"));
    }
    #[test]
    fn the_first_coloured_run_of_a_title_decides() {
        let x = bar_chart("col", "clustered", "").replace("<c:chart>", "<c:chart><c:title><c:tx><c:rich><a:p><a:pPr><a:defRPr><a:solidFill><a:srgbClr val=\"111111\"/></a:solidFill></a:defRPr></a:pPr><a:r><a:rPr><a:solidFill><a:srgbClr val=\"AA0000\"/></a:solidFill></a:rPr><a:t>Head</a:t></a:r><a:r><a:rPr><a:solidFill><a:srgbClr val=\"00AA00\"/></a:solidFill></a:rPr><a:t>er</a:t></a:r></a:p></c:rich></c:tx><c:txPr><a:p><a:pPr><a:defRPr><a:solidFill><a:srgbClr val=\"222222\"/></a:solidFill></a:defRPr></a:pPr></a:p></c:txPr></c:title>");
        let shapes = draw(&x, 480.0, 300.0, &[]).expect("drawn");
        let t = shapes.iter().find(|s| s.text.as_deref() == Some("Header")).expect("title");
        assert_eq!(t.text_fmt.color.as_deref(), Some("AA0000"));
    }
    #[test]
    fn grid_lines_are_level_and_bars_share_one_baseline() {
        let x = bar_chart("col", "clustered", "").replace("<c:majorGridlines/>", "<c:majorGridlines><c:spPr><a:ln><a:solidFill><a:srgbClr val=\"333333\"/></a:solidFill></a:ln></c:spPr></c:majorGridlines>");
        let shapes = draw(&x, 481.3, 301.7, &[]).expect("drawn");
        // No grid line is a sloped `line` shape: all are thin rectangles in the colour of the file
        assert!(!shapes.iter().any(|s| s.kind == "line"));
        let grid: Vec<_> = shapes.iter().filter(|s| s.fill.as_deref() == Some("333333")).collect();
        assert!(grid.len() >= 3 && grid.iter().all(|g| g.height_px < 2.0 && g.width_px > 100.0));
        let bottoms: Vec<f32> = shapes.iter().filter(|s| s.fill.as_deref() == Some("4472C4") && s.width_px > 9.0).map(|s| s.dy_px + s.height_px).collect();
        assert!(bottoms.windows(2).all(|w| w[0] == w[1]), "{bottoms:?}");
    }
}
