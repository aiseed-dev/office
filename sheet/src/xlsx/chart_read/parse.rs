//! Reads the XML of a chart part into [`Parsed`]: its groups, series, axes, labels and colours.
use super::*;
use super::layout::{Manual, Title};

pub(super) fn parse(xml: &str, theme: &[String]) -> Parsed {
    let mut r = ChartReader { theme, ..ChartReader::default() };
    r.p.accents = if theme.len() >= 10 && theme[4..10].iter().all(|c| c.len() == 6) {
        theme[4..10].to_vec()
    } else {
        PALETTE.iter().map(|s| s.to_string()).collect()
    };
    r.read(xml);
    resolve_axes(&mut r.p);
    r.p
}

/// Where a colour that was just read belongs
#[derive(Clone, Copy)]
enum Target {
    Ser { ln: bool },
    Dpt,
    ErrBar,
    MarkerFill,
    MarkerLine,
    Pattern,
    Frame { ln: bool },
    LabelFill,
    AxisLine,
    Grid,
}

/// A colour whose transforms (`a:lumMod` ...) are still being read
struct Pending {
    base: String,
    mods: Vec<(String, f32)>,
    target: Target,
}

/// The data of a series that an element stands in
#[derive(Clone, Copy)]
enum Data {
    Name,
    Labels,
    Size,
    Cat,
    Val,
    X,
}

#[derive(Default)]
struct ChartReader<'t> {
    theme: &'t [String],
    p: Parsed,
    /// The names of the open elements
    path: Vec<Vec<u8>>,
    /// The series that is open
    cur: Option<Series>,
    /// The data point (`c:dPt`) that is open, and its colour
    dpt: Option<(usize, Option<String>)>,
    pend: Option<Pending>,
    /// The point (`c:pt`) that is open: its index, and its text
    pt: Option<usize>,
    text: String,
    /// The axis that is open: its number in `Parsed::axes`
    ax: Option<usize>,
    /// The text of a title that is written as a cell reference (`c:tx/c:strRef`)
    title: String,
    /// The index of the legend entry that is open
    entry: usize,
}

fn on(e: &BytesStart) -> bool {
    attr(e, "val").map(|v| v != "0" && v != "false").unwrap_or(true)
}

fn num_attr(e: &BytesStart, k: &str) -> Option<f64> {
    attr(e, k).and_then(|v| v.trim_end_matches('%').parse().ok())
}

fn is_clr_mod(n: &[u8]) -> bool {
    matches!(n, b"lumMod" | b"lumOff" | b"shade" | b"tint" | b"satMod" | b"alpha" | b"alphaMod" | b"hueMod")
}

fn val<T: std::str::FromStr>(e: &BytesStart) -> Option<T> {
    attr(e, "val").and_then(|v| v.parse().ok())
}

/// The colour that `srgbClr`, `sysClr` or `schemeClr` names, before its transforms
pub(super) fn resolve_colour(e: &BytesStart, n: &[u8], theme: &[String]) -> Option<String> {
    match n {
        b"srgbClr" => attr(e, "val").map(|v| v.to_uppercase()),
        b"sysClr" => attr(e, "lastClr").map(|v| v.to_uppercase()),
        _ => attr(e, "val").and_then(|v| scheme_index(&v)).and_then(|i| theme.get(i).cloned()),
    }
}

/// The colour half way between two "RRGGBB" colours
fn mix(a: &str, b: &str) -> String {
    let channel = |c: &str, i: usize| c.get(i..i + 2).and_then(|h| u32::from_str_radix(h, 16).ok()).unwrap_or(0);
    [0, 2, 4].iter().map(|&i| format!("{:02X}", (channel(a, i) + channel(b, i)) / 2)).collect()
}

/// The width of a line in points (`w` is in EMU)
fn line_width(e: &BytesStart) -> Option<f32> {
    attr(e, "w").and_then(|v| v.parse::<f32>().ok()).map(|w| w / 12700.0)
}

impl ChartReader<'_> {
    fn read(&mut self, xml: &str) {
        let mut r = Reader::from_str(xml);
        r.config_mut().trim_text(false);
        loop {
            let ev = r.read_event();
            // A colour is whole when its transforms (`a:lumMod` ...) have been read
            let more = match &ev {
                Ok(Event::Start(e) | Event::Empty(e)) => is_clr_mod(local(e.name().as_ref())),
                Ok(Event::End(e)) => is_clr_mod(local(e.name().as_ref())),
                Ok(Event::Text(_)) => true,
                _ => false,
            };
            if !more {
                if let Some(t) = self.pend.take() {
                    self.put_colour(t);
                }
            }
            match ev {
                Ok(Event::Eof) | Err(_) => break,
                Ok(Event::Start(e)) => {
                    let name = local(e.name().as_ref()).to_vec();
                    // A text body is read whole, up to its end
                    if name == b"txPr" || name == b"rich" {
                        let body = text::read_body(&mut r, self.theme, &name);
                        self.put_body(body, &name);
                        continue;
                    }
                    self.start(&e, &name);
                    self.path.push(name);
                }
                // A self-closing element has no end event to pop the path
                Ok(Event::Empty(e)) => self.start(&e, local(e.name().as_ref())),
                Ok(Event::Text(t)) => self.text(t.unescape().map(|c| c.to_string()).unwrap_or_default()),
                Ok(Event::End(e)) => self.end(local(e.name().as_ref())),
                _ => {}
            }
        }
    }

    fn has(&self, k: &[u8]) -> bool {
        self.path.iter().any(|x| x == k)
    }

    /// Where the text body `c:txPr` or `c:rich` belongs
    fn put_body(&mut self, body: text::Body, name: &[u8]) {
        // The text of one data label or of one legend entry is not drawn on its own
        if self.has(b"dLbl") || self.has(b"legendEntry") || self.has(b"trendline") || self.has(b"dispUnits") {
            return;
        }
        if self.has(b"dLbls") {
            if let Some(d) = self.labels() {
                d.look = body.look();
                d.rot = body.rot;
            }
            return;
        }
        let in_title = self.has(b"title");
        let in_legend = self.has(b"legend");
        let in_space = self.path.len() == 1;
        if in_title {
            let Some(t) = self.title_of() else { return };
            if name == b"rich" {
                t.paras = body.paras;
                t.rot = body.rot.or(t.rot);
            } else {
                t.base = body.look();
                t.rot = t.rot.or(body.rot);
            }
        } else if let Some(k) = self.ax {
            self.p.axes[k].look = body.look();
            self.p.axes[k].rot = body.rot;
        } else if in_legend {
            self.p.legend_look = body.look();
        } else if in_space {
            self.p.space = body.look();
        }
    }

    /// The title that is open: of the open axis, else of the chart
    fn title_of(&mut self) -> Option<&mut Title> {
        match self.ax {
            Some(k) => self.p.axes[k].title.as_mut(),
            None => self.p.title.as_mut(),
        }
    }

    /// `c:manualLayout` of the plot area, of a title or of the legend (21.2.2.104)
    fn layout_property(&mut self, e: &BytesStart, n: &[u8]) -> bool {
        let Some(at) = self.path.iter().position(|x| x == b"layout") else { return false };
        if !self.path.iter().any(|x| x == b"manualLayout") || at == 0 {
            return true;
        }
        let owner = self.path[at - 1].clone();
        let slot: &mut Option<Manual> = match owner.as_slice() {
            b"plotArea" => &mut self.p.plot_layout,
            b"legend" => &mut self.p.legend_layout,
            b"title" => match self.title_of() {
                Some(t) => &mut t.layout,
                None => return true,
            },
            // The layouts of data labels and of other labels are not used
            _ => return true,
        };
        let m = slot.get_or_insert_with(Manual::default);
        let word = attr(e, "val").unwrap_or_default();
        let number = word.parse::<f32>().ok().filter(|v| v.is_finite());
        match n {
            b"layoutTarget" => m.inner = word == "inner",
            b"xMode" => m.x_edge = word == "edge",
            b"yMode" => m.y_edge = word == "edge",
            b"wMode" => m.w_edge = word == "edge",
            b"hMode" => m.h_edge = word == "edge",
            b"x" => m.x = number,
            b"y" => m.y = number,
            b"w" => m.w = number,
            b"h" => m.h = number,
            _ => {}
        }
        true
    }

    /// The name of the `up`-th open element from the inside
    fn above(&self, up: usize) -> &[u8] {
        self.path.iter().rev().nth(up).map(|v| v.as_slice()).unwrap_or(b"")
    }

    /// In the labels of a series or a group, but not in those of one point
    fn in_labels(&self) -> bool {
        self.has(b"dLbls") && !self.has(b"dLbl")
    }

    /// In the look of a part of the series, not of the series itself
    fn in_part_of_series(&self) -> bool {
        self.has(b"marker") || self.has(b"dPt") || self.has(b"dLbls") || self.has(b"errBars")
    }

    fn data(&self) -> Option<Data> {
        self.path.iter().rev().find_map(|x| match x.as_slice() {
            b"tx" => Some(Data::Name),
            b"dlblRangeCache" => Some(Data::Labels),
            b"bubbleSize" => Some(Data::Size),
            b"cat" => Some(Data::Cat),
            b"val" | b"yVal" => Some(Data::Val),
            b"xVal" => Some(Data::X),
            _ => None,
        })
    }

    fn labels(&mut self) -> Option<&mut DLbls> {
        match &mut self.cur {
            Some(s) => s.dl.as_mut(),
            None => self.p.groups.last_mut().and_then(|g| g.dl.as_mut()),
        }
    }

    fn start(&mut self, e: &BytesStart, n: &[u8]) {
        if let Some(t) = self.pend.as_mut().filter(|_| is_clr_mod(n)) {
            t.mods.push((String::from_utf8_lossy(n).into_owned(), val::<f32>(e).unwrap_or(0.0) / 100000.0));
        }
        match n {
            b"srgbClr" | b"schemeClr" | b"sysClr" => self.colour(e, n),
            b"noFill" => self.no_fill(),
            b"pt" => {
                self.pt = Some(attr(e, "idx").and_then(|v| v.parse().ok()).unwrap_or(0));
                self.text.clear();
            }
            b"ptCount" => {
                let count = val(e).unwrap_or(0);
                if let Some(d) = self.points() {
                    d.count = count;
                }
            }
            b"dateAx" => self.open_axis(AxKind::Date),
            b"catAx" => self.open_axis(AxKind::Cat),
            b"valAx" => self.open_axis(AxKind::Val),
            _ if self.layout_property(e, n) => {}
            b"legendPos" => self.p.legend = Some(attr(e, "val").unwrap_or_else(|| "r".into())),
            b"idx" if self.above(0) == b"legendEntry" => self.entry = val(e).unwrap_or(0),
            b"delete" if self.above(0) == b"legendEntry" => {
                if on(e) {
                    self.p.legend_deleted.push(self.entry);
                }
            }
            b"outerShdw" if self.cur.is_some() && !self.in_part_of_series() => {
                if let Some(s) = &mut self.cur {
                    s.shadow = true;
                }
            }
            b"marker" if self.above(0) == b"ser" => {
                if let Some(s) = &mut self.cur {
                    s.has_marker = true;
                }
            }
            b"legend" if self.p.legend.is_none() => self.p.legend = Some("r".into()),
            b"title" if self.cur.is_none() => {
                self.title.clear();
                match self.ax {
                    Some(k) => self.p.axes[k].title = Some(Title::default()),
                    None if self.p.title.is_none() => self.p.title = Some(Title::default()),
                    None => {}
                }
            }
            b"dLbls" if !self.has(b"dLbl") => {
                let d = Some(DLbls::default());
                match (&mut self.cur, self.p.groups.last_mut()) {
                    (Some(s), _) => s.dl = d,
                    (None, Some(g)) => g.dl = d,
                    _ => {}
                }
            }
            b"ser" => self.cur = Some(Series { group: self.p.groups.len().saturating_sub(1), ..Default::default() }),
            _ => {
                let _ = self.in_labels() && self.label_property(e, n)
                    || self.axis_property(e, n)
                    || self.series_property(e, n)
                    || self.cur.is_none() && self.group_property(e, n);
            }
        }
    }

    /// The points of the data that is open
    fn points(&mut self) -> Option<&mut Pts> {
        let data = self.data()?;
        let s = self.cur.as_mut()?;
        match data {
            Data::Name => None,
            Data::Labels => Some(&mut s.lbl_range),
            Data::Size => Some(&mut s.size),
            Data::Cat => Some(&mut s.cat),
            Data::Val => Some(&mut s.val),
            Data::X => Some(&mut s.x),
        }
    }

    /// `c:dLbls`
    fn label_property(&mut self, e: &BytesStart, n: &[u8]) -> bool {
        let Some(d) = self.labels() else { return false };
        match n {
            b"delete" => d.delete = on(e),
            b"showVal" => d.val = on(e),
            b"showCatName" => d.cat = on(e),
            b"showSerName" => d.ser = on(e),
            b"showDataLabelsRange" => d.range = on(e),
            b"showBubbleSize" => d.size = on(e),
            b"showPercent" => d.pct = on(e),
            b"dLblPos" => d.pos = attr(e, "val"),
            b"numFmt" => d.fmt = attr_un(e, "formatCode"),
            _ => return false,
        }
        true
    }

    fn open_axis(&mut self, kind: AxKind) {
        self.ax = Some(self.p.axes.len());
        self.p.axes.push(Axis { kind, line: true, ..Default::default() });
    }

    fn axis_property(&mut self, e: &BytesStart, n: &[u8]) -> bool {
        let scaling = self.has(b"scaling");
        let title = self.has(b"title");
        let grid = self.has(b"majorGridlines") && !title;
        let line = self.above(0) == b"spPr" && matches!(self.above(1), b"catAx" | b"valAx" | b"dateAx");
        let Some(a) = self.ax.map(|k| &mut self.p.axes[k]) else { return false };
        match n {
            b"axId" => a.id = val(e),
            b"crossAx" => a.cross_ax = val(e),
            b"crosses" => a.crosses = attr(e, "val"),
            // The value is in the units of the axis that is crossed; only the
            // side of the plot is used, and that comes from `c:axPos`
            b"crossesAt" => a.crosses = Some("at".into()),
            b"delete" => a.deleted = on(e),
            b"axPos" => a.pos = attr(e, "val").unwrap_or_default(),
            b"orientation" if scaling => a.reversed = attr(e, "val").as_deref() == Some("maxMin"),
            b"min" if scaling => a.min = val(e).filter(|v: &f64| v.abs() < 1e15),
            b"max" if scaling => a.max = val(e).filter(|v: &f64| v.abs() < 1e15),
            b"numFmt" => {
                a.fmt = attr_un(e, "formatCode");
                a.linked = attr(e, "sourceLinked").is_some_and(|v| v == "1" || v == "true");
            }
            b"majorGridlines" => a.grid = true,
            b"ln" if grid => a.grid_w = line_width(e),
            b"ln" if line => a.line_w = line_width(e),
            b"alpha" if grid => a.grid_alpha = val::<f32>(e).map(|v| v / 100000.0),
            b"majorTickMark" => a.major_tick = attr(e, "val"),
            b"minorTickMark" => a.minor_tick = attr(e, "val"),
            b"tickLblPos" => a.tick_lbl_pos = attr(e, "val"),
            b"tickLblSkip" => a.tick_lbl_skip = val(e),
            b"majorUnit" => a.major_unit = val(e),
            b"minorUnit" => a.minor_unit = val(e),
            b"majorTimeUnit" => a.major_time = attr(e, "val"),
            b"minorTimeUnit" => a.minor_time = attr(e, "val"),
            b"crossBetween" => a.mid_cat = attr(e, "val").as_deref() == Some("midCat"),
            _ => return false,
        }
        true
    }

    /// The properties of the open series, its markers, points and error bars
    fn series_property(&mut self, e: &BytesStart, n: &[u8]) -> bool {
        let (parent, in_errors) = (self.above(0).to_vec(), self.has(b"errBars"));
        let of_marker = self.has(b"marker") && !self.has(b"dPt");
        let of_part = self.in_part_of_series();
        let Some(s) = &mut self.cur else { return false };
        match n {
            b"dPt" => self.dpt = Some((0, None)),
            b"idx" if parent == b"dPt" => {
                if let Some(d) = &mut self.dpt {
                    d.0 = val(e).unwrap_or(0);
                }
            }
            b"symbol" if of_marker => s.symbol = attr(e, "val"),
            b"size" if parent == b"marker" => s.marker_size = val(e),
            b"smooth" => s.smooth = Some(on(e)),
            b"errBars" => s.err = Some(ErrBars { kind: "both".into(), w_pt: 0.75, ..Default::default() }),
            b"ln" if parent == b"spPr" && in_errors => {
                if let (Some(er), Some(w)) = (&mut s.err, line_width(e)) {
                    er.w_pt = w;
                }
            }
            b"ln" if parent == b"spPr" && !of_part => s.line_w_pt = line_width(e).or(s.line_w_pt),
            _ if parent == b"errBars" => {
                let Some(er) = &mut s.err else { return false };
                match n {
                    b"errBarType" => er.kind = attr(e, "val").unwrap_or_default(),
                    b"errValType" => er.val_type = attr(e, "val").unwrap_or_default(),
                    b"errDir" => er.along_x = attr(e, "val").as_deref() == Some("x"),
                    b"noEndCap" => er.no_cap = on(e),
                    b"val" => er.val = num_attr(e, "val").unwrap_or(0.0),
                    _ => return false,
                }
            }
            _ => return false,
        }
        true
    }

    /// A chart group (`c:barChart` ...), and its properties
    fn group_property(&mut self, e: &BytesStart, n: &[u8]) -> bool {
        let kind = match n {
            b"lineChart" => Kind::Line,
            b"areaChart" => Kind::Area,
            b"barChart" => Kind::Bar,
            b"pieChart" => Kind::Pie,
            b"doughnutChart" => Kind::Doughnut,
            b"scatterChart" => Kind::Scatter,
            b"radarChart" => Kind::Radar,
            b"bubbleChart" => Kind::Bubble,
            b"bar3DChart" | b"pie3DChart" | b"stockChart" | b"surfaceChart" | b"surface3DChart" | b"line3DChart" | b"area3DChart"
            | b"ofPieChart" => {
                self.p.other_type = true;
                return true;
            }
            _ => {
                let Some(g) = self.p.groups.last_mut() else { return false };
                match n {
                    b"grouping" => g.grouping = attr(e, "val").unwrap_or_default(),
                    b"barDir" => g.horiz = attr(e, "val").as_deref() == Some("bar"),
                    b"gapWidth" => g.gap = num_attr(e, "val").map_or(g.gap, |v| v.clamp(0.0, 500.0)),
                    b"overlap" => g.overlap = num_attr(e, "val").map_or(g.overlap, |v| v.clamp(-100.0, 100.0)),
                    // The schema default of the attribute is 10%
                    b"holeSize" => g.hole = num_attr(e, "val").unwrap_or(10.0).clamp(1.0, 90.0),
                    b"firstSliceAng" => g.first_ang = num_attr(e, "val").unwrap_or(0.0).clamp(0.0, 360.0),
                    b"varyColors" => g.vary = Some(on(e)),
                    b"bubbleScale" => g.bubble_scale = num_attr(e, "val").unwrap_or(100.0).clamp(0.0, 300.0),
                    b"sizeRepresents" => g.size_is_width = attr(e, "val").as_deref() == Some("w"),
                    b"showNegBubbles" => g.show_neg = on(e),
                    b"scatterStyle" | b"radarStyle" => g.style = attr(e, "val").unwrap_or_default(),
                    b"smooth" => g.smooth = Some(on(e)),
                    b"axId" => g.ax_ids.extend(val::<u32>(e)),
                    _ => return false,
                }
                return true;
            }
        };
        self.p.groups.push(Group::new(kind));
        true
    }

    /// `a:noFill` of a line or a shape
    fn no_fill(&mut self) {
        let of_line = self.above(0) == b"ln" && self.above(1) == b"spPr";
        let of_shape = self.above(0) == b"spPr";
        if let Some(k) = self.ax {
            if of_line && self.has(b"majorGridlines") && !self.has(b"title") {
                self.p.axes[k].grid = false;
            } else if of_line && matches!(self.above(2), b"catAx" | b"valAx" | b"dateAx") {
                self.p.axes[k].line = false;
            }
        }
        let of_part = self.in_part_of_series();
        if let Some(s) = &mut self.cur {
            s.no_line |= of_line && !of_part;
            s.no_fill |= of_shape && !of_part;
        } else if self.ax.is_none() && self.in_frame() {
            self.p.frame_no_line |= of_line;
            self.p.frame_no_fill |= of_shape;
        }
    }

    /// In the look of the whole chart (`c:chartSpace/c:spPr`)
    fn in_frame(&self) -> bool {
        !self.has(b"chart") && self.path.first().is_some_and(|x| x == b"chartSpace")
    }

    fn colour(&mut self, e: &BytesStart, n: &[u8]) {
        if let (Some(base), Some(target)) = (resolve_colour(e, n, self.theme), self.target()) {
            self.pend = Some(Pending { base, mods: Vec::new(), target });
        }
    }

    /// What a colour that stands here is the colour of
    fn target(&self) -> Option<Target> {
        let has = |k: &[u8]| self.has(k);
        // The two colours of the pattern fill of a series
        if matches!(self.above(0), b"fgClr" | b"bgClr") && self.above(1) == b"pattFill" {
            let series = self.cur.is_some() && has(b"spPr") && !has(b"ln") && !has(b"marker") && !has(b"dPt");
            return series.then_some(Target::Pattern);
        }
        if self.above(0) != b"solidFill" {
            return None;
        }
        let (shape, ln) = (has(b"spPr"), has(b"ln"));
        if shape && !ln && self.in_labels()
            && !has(b"errBars") && !has(b"trendline") && !has(b"marker") && !has(b"txPr") && !has(b"tx")
        {
            return Some(Target::LabelFill);
        }
        if self.cur.is_some() {
            return if shape && ln && has(b"errBars") && !has(b"trendline") {
                Some(Target::ErrBar)
            } else if !shape || has(b"tx") || has(b"dLbls") || has(b"errBars") || has(b"trendline") {
                None
            } else if has(b"dPt") {
                (!ln).then_some(Target::Dpt)
            } else if has(b"marker") {
                Some(if ln { Target::MarkerLine } else { Target::MarkerFill })
            } else {
                Some(Target::Ser { ln })
            };
        }
        if has(b"title") {
            return None;
        }
        if self.ax.is_some() {
            return if has(b"majorGridlines") && ln {
                Some(Target::Grid)
            } else {
                (shape && ln && !has(b"minorGridlines")).then_some(Target::AxisLine)
            };
        }
        (!has(b"legend") && shape && self.in_frame()).then_some(Target::Frame { ln })
    }

    fn put_colour(&mut self, t: Pending) {
        let mut c = t.base;
        if !t.mods.is_empty() {
            let mods: Vec<(&str, f32)> = t.mods.iter().map(|(n, v)| (n.as_str(), *v)).collect();
            c = book::theme::dml_color(&c, &mods);
        }
        let p = &mut self.p;
        let axis = self.ax.map(|k| &mut p.axes[k]);
        match (t.target, &mut self.cur) {
            (Target::Ser { ln }, Some(s)) => {
                let filled = p.groups.get(s.group).is_some_and(|g| {
                    matches!(g.kind, Kind::Area | Kind::Bar | Kind::Pie | Kind::Doughnut | Kind::Bubble)
                        || (g.kind == Kind::Radar && g.style == "filled")
                });
                if ln {
                    s.line_color = Some(c.clone());
                } else if let Some((_, a)) = t.mods.iter().find(|m| m.0 == "alpha") {
                    s.alpha = Some(a.clamp(0.0, 1.0));
                }
                // The area is filled by `a:solidFill`, the line by `a:ln`; the other one
                // is only a fallback
                if filled != ln || s.color.is_none() {
                    s.color = Some(c);
                }
            }
            (Target::Pattern, Some(s)) => {
                // A pattern is drawn as the even mix of its two colours
                s.color = Some(match s.pattern.take() {
                    Some(first) => mix(&first, &c),
                    None => {
                        s.pattern = Some(c.clone());
                        c
                    }
                });
            }
            (Target::Dpt, _) => {
                if let Some(d) = &mut self.dpt {
                    d.1 = Some(c);
                }
            }
            (Target::ErrBar, Some(Series { err: Some(er), .. })) => er.color = Some(c),
            (Target::MarkerFill, Some(s)) => s.marker_fill = Some(c),
            (Target::Frame { ln: true }, _) => p.frame_line = Some(c),
            (Target::Frame { ln: false }, _) => p.frame_fill = Some(c),
            (Target::LabelFill, _) => {
                if let Some(d) = self.labels() {
                    d.fill = Some(c);
                }
            }
            (Target::MarkerLine, Some(s)) => s.marker_line = Some(c),
            (Target::AxisLine, _) => {
                if let Some(a) = axis {
                    a.line_color = Some(c);
                }
            }
            (Target::Grid, _) => {
                if let Some(a) = axis {
                    a.grid_color = Some(c);
                }
            }
            _ => {}
        }
    }

    fn text(&mut self, s: String) {
        if self.pt.is_some() {
            self.text.push_str(&s);
            return;
        }
        match self.above(0) {
            b"v" if self.has(b"title") => self.title.push_str(&s),
            // The cell range of a series' name, categories, values, x values or sizes
            b"f" if !self.has(b"datalabelsRange") => {
                let data = self.data();
                let Some(c) = &mut self.cur else { return };
                let place = match data {
                    Some(Data::Size) => &mut c.refs.size,
                    Some(Data::Cat) => &mut c.refs.cat,
                    Some(Data::Val) => &mut c.refs.val,
                    Some(Data::X) => &mut c.refs.x,
                    Some(Data::Name) => &mut c.refs.name,
                    _ => return,
                };
                *place = Some(s.trim().to_string());
            }
            b"formatCode" => {
                if let Some(d) = self.points() {
                    d.fmt = Some(s);
                }
            }
            b"separator" if self.in_labels() => {
                // A line break of the file (CR LF) is one line break (XML 1.0, 2.11)
                let s = s.replace("\r\n", "\n").replace('\r', "\n");
                if let Some(d) = self.labels() {
                    d.sep = Some(s);
                }
            }
            // A series name written as text (`c:tx` with `c:v`)
            b"v" if self.above(1) == b"tx" => {
                if let Some(c) = &mut self.cur {
                    c.name.push_str(&s);
                }
            }
            _ => {}
        }
    }

    fn end(&mut self, name: &[u8]) {
        self.path.pop();
        match name {
            b"pt" => {
                let Some(at) = self.pt.take() else { return };
                let t = std::mem::take(&mut self.text);
                if self.cur.is_none() && self.has(b"title") {
                    self.title.push_str(&t);
                } else if let (Some(Data::Name), Some(s)) = (self.data(), &mut self.cur) {
                    s.name = t;
                } else if let Some(d) = self.points() {
                    d.pts.push((at, t));
                }
            }
            b"dPt" => {
                if let (Some(s), Some((i, Some(c)))) = (&mut self.cur, self.dpt.take()) {
                    s.dpts.push((i, c));
                }
            }
            b"ser" => self.p.series.extend(self.cur.take()),
            b"dateAx" | b"catAx" | b"valAx" => self.ax = None,
            b"title" if self.cur.is_none() => {
                let text = std::mem::take(&mut self.title);
                let slot = match self.ax {
                    Some(k) => &mut self.p.axes[k].title,
                    None => &mut self.p.title,
                };
                if let Some(t) = slot.as_mut().filter(|t| t.paras.is_empty() && !text.is_empty()) {
                    t.paras = vec![text::Para { runs: vec![(text, Default::default())], ..Default::default() }];
                }
                // A title without text of its own is not drawn
                if slot.as_ref().is_some_and(|t| t.paras.is_empty()) {
                    *slot = None;
                }
            }
            _ => {}
        }
    }
}
