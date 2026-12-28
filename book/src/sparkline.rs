//! The sparklines of an Excel file (`x14:sparklineGroup`, [MS-XLSX] 2.6.88): small charts in the
//! background of cells. The sheet keeps them as the file wrote them (`Sheet::ext_raw`); here they
//! are read, with the values of their cells, into lines, dots and bars for the screen and the paper.

use super::types::*;
use quick_xml::events::{BytesStart, Event};

/// What the sparklines of one group have in common
#[derive(Debug, Clone, PartialEq)]
struct Group {
    /// "line", "column" or "stacked" (win/loss)
    kind: String,
    /// The width of the line (pt)
    weight: f32,
    /// How an empty cell is shown: "gap", "zero" or "span"
    empty: String,
    axis: bool,
    hidden: bool,
    rtl: bool,
    /// The ends of the vertical axis: "individual", "group" or "custom", and the custom value
    ends: [(String, Option<f64>); 2],
    /// The colour of the series, then what is marked, weakest first: every point, the negative
    /// ones, the first, the last, the lowest and the highest; and the colour of the axis
    series: String,
    marks: [Option<String>; 6],
    axis_colour: String,
}

/// One sparkline: the cell it lies in and the values it shows
#[derive(Debug, Clone, PartialEq)]
pub struct Sparkline {
    pub at: Pos,
    values: Vec<Option<f64>>,
    /// The lowest and the highest value of the vertical axis
    span: (f64, f64),
    group: std::sync::Arc<Group>,
}

/// A piece of a drawn sparkline, in points from the top left corner of the cell
#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    Line { points: Vec<(f32, f32)>, width: f32, colour: String },
    Dot { at: (f32, f32), radius: f32, colour: String },
    Bar { at: (f32, f32), size: (f32, f32), colour: String },
}

impl Book {
    /// The sparklines of sheet `si`, with the values its cells have now
    pub fn sparklines(&self, si: usize) -> Vec<Sparkline> {
        let mut out = Vec::new();
        let Some(s) = self.sheets.get(si) else { return out };
        let raws: Vec<&String> = s.ext_raw.iter().filter(|x| x.contains("sparklineGroup")).collect();
        if raws.is_empty() {
            return out;
        }
        let names = crate::calc::Names::of_book(self);
        for raw in raws {
            for (group, lines) in groups(raw, &self.theme) {
                let group = std::sync::Arc::new(group);
                let from = out.len();
                for (src, place) in lines {
                    let Some(at) = Pos::parse(place.split(':').next().unwrap_or("")) else { continue };
                    let values = self.spark_values(&names, si, &src, at, group.hidden);
                    let span = ends(&values);
                    out.push(Sparkline { at, values, span, group: group.clone() });
                }
                // An end that is the same for the group, or that the file states
                let of = |k: usize, all: &[Sparkline]| match &group.ends[k] {
                    (kind, Some(v)) if kind == "custom" => Some(*v),
                    (kind, _) if kind == "group" => {
                        let own = all.iter().filter(|s| s.values.iter().any(Option::is_some));
                        if k == 0 { own.map(|s| s.span.0).reduce(f64::min) } else { own.map(|s| s.span.1).reduce(f64::max) }
                    }
                    _ => None,
                };
                let (lo, hi) = (of(0, &out[from..]), of(1, &out[from..]));
                for s in &mut out[from..] {
                    s.span = (lo.unwrap_or(s.span.0), hi.unwrap_or(s.span.1));
                }
            }
        }
        out
    }

    fn spark_values(&self, names: &crate::calc::Names, si: usize, src: &str, at: Pos, hidden: bool) -> Vec<Option<f64>> {
        let Some((name, a, b)) = names.reference(src, si, at) else { return Vec::new() };
        let sheet = match &name {
            Some(n) => self.sheets.iter().find(|s| s.name.eq_ignore_ascii_case(n)),
            None => self.sheets.get(si),
        };
        let Some(s) = sheet else { return Vec::new() };
        // A sparkline has a row or a column of cells; more than Excel has columns is a damaged file
        let cells = (a.row..=b.row).flat_map(|r| (a.col..=b.col).map(move |c| Pos::new(r, c))).take(20_000);
        cells
            .filter(|p| hidden || !(s.row_hidden.contains(&p.row) || s.col_hidden.contains(&p.col)))
            .map(|p| match s.get(p).map(|c| &c.value) {
                Some(Value::Number(n)) => Some(*n),
                None | Some(Value::Empty) => None,
                // Text is 0, as in a chart
                Some(Value::Text(_)) => Some(0.0),
                Some(_) => None,
            })
            .collect()
    }
}

fn ends(v: &[Option<f64>]) -> (f64, f64) {
    let all = || v.iter().flatten().copied();
    (all().reduce(f64::min).unwrap_or(0.0), all().reduce(f64::max).unwrap_or(0.0))
}

type Places = Vec<(String, String)>;

fn groups(raw: &str, theme: &[String]) -> Vec<(Group, Places)> {
    let mut rd = quick_xml::Reader::from_str(raw);
    let mut out: Vec<(Group, Places)> = Vec::new();
    let (mut src, mut place, mut text) = (String::new(), String::new(), String::new());
    loop {
        match rd.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                text.clear();
                match e.local_name().as_ref() {
                    b"sparklineGroup" => out.push((group(&e), Vec::new())),
                    b"sparkline" => (src, place) = Default::default(),
                    name => {
                        if let Some((g, _)) = out.last_mut() {
                            recolour(g, name, &e, theme);
                        }
                    }
                }
            }
            Ok(Event::Text(t)) => text.push_str(&t.unescape().unwrap_or_default()),
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                b"f" => src = std::mem::take(&mut text),
                b"sqref" => place = std::mem::take(&mut text),
                b"sparkline" => {
                    if let Some((_, l)) = out.last_mut() {
                        l.push((std::mem::take(&mut src), std::mem::take(&mut place)));
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => return out,
            _ => {}
        }
    }
}

fn attr(e: &BytesStart, name: &str) -> Option<String> {
    let a = e.try_get_attribute(name).ok()??;
    a.unescape_value().ok().map(|v| v.into_owned())
}

/// The attributes of a group with the defaults of the schema
fn group(e: &BytesStart) -> Group {
    let on = |k: &str| matches!(attr(e, k).as_deref(), Some("1" | "true"));
    let or = |k: &str, d: &str| attr(e, k).unwrap_or_else(|| d.into());
    let num = |k: &str| attr(e, k).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite());
    let mark = |k: &str| on(k).then(String::new);
    Group {
        kind: or("type", "line"),
        weight: num("lineWeight").unwrap_or(0.75).clamp(0.0, 1584.0) as f32,
        empty: or("displayEmptyCellsAs", "zero"),
        axis: on("displayXAxis"),
        hidden: on("displayHidden"),
        rtl: on("rightToLeft"),
        ends: [(or("minAxisType", "individual"), num("manualMin")), (or("maxAxisType", "individual"), num("manualMax"))],
        series: "376092".into(),
        marks: ["markers", "negative", "first", "last", "low", "high"].map(mark),
        axis_colour: "000000".into(),
    }
}

/// Takes the colour of one of the elements `colorSeries` ... `colorLow`
fn recolour(g: &mut Group, name: &[u8], e: &BytesStart, theme: &[String]) {
    let slot = match name {
        b"colorSeries" => &mut g.series,
        b"colorAxis" => &mut g.axis_colour,
        _ => {
            let k = [&b"colorMarkers"[..], b"colorNegative", b"colorFirst", b"colorLast", b"colorLow", b"colorHigh"];
            let Some(Some(s)) = k.iter().position(|k| *k == name).map(|i| g.marks[i].as_mut()) else { return };
            s
        }
    };
    let rgb = attr(e, "rgb").filter(|c| c.len() == 8 && c.is_ascii()).map(|c| c[2..].to_string());
    let themed = || {
        let tint = attr(e, "tint").and_then(|t| t.parse().ok()).unwrap_or(0.0);
        Some(crate::theme::resolve(theme, attr(e, "theme")?.parse().ok()?, tint))
    };
    let indexed = || crate::theme::INDEXED.get(attr(e, "indexed")?.parse::<usize>().ok()?).map(|c| c.to_string());
    if let Some(c) = rgb.or_else(themed).or_else(indexed) {
        *slot = c;
    }
}

impl Sparkline {
    /// The drawing for a cell of `w` by `h` points as an SVG of `k` pixels a point
    pub fn svg(&self, w: f32, h: f32, k: f32) -> String {
        let mut o = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w:.2} {h:.2}" width="{:.2}" height="{:.2}">"#, w * k, h * k);
        for p in self.pieces(w, h) {
            o += &match p {
                Piece::Line { points, width, colour } => {
                    let d: Vec<String> = points.iter().map(|(x, y)| format!("{x:.2},{y:.2}")).collect();
                    format!(r##"<polyline points="{}" fill="none" stroke="#{colour}" stroke-width="{width}" stroke-linejoin="round" stroke-linecap="round"/>"##, d.join(" "))
                }
                Piece::Dot { at: (x, y), radius, colour } => format!(r##"<circle cx="{x:.2}" cy="{y:.2}" r="{radius:.2}" fill="#{colour}"/>"##),
                Piece::Bar { at: (x, y), size: (w, h), colour } => {
                    format!(r##"<rect x="{x:.2}" y="{y:.2}" width="{w:.2}" height="{h:.2}" fill="#{colour}"/>"##)
                }
            };
        }
        o + "</svg>"
    }

    /// The sparkline drawn in a cell of `w` by `h` points, what lies on top last
    pub fn pieces(&self, w: f32, h: f32) -> Vec<Piece> {
        let g = &*self.group;
        let mut v = self.values.clone();
        if g.empty == "zero" {
            v.iter_mut().for_each(|x| *x = x.or(Some(0.0)));
        }
        if g.rtl {
            v.reverse();
        }
        // The room at the sides, from pictures of sparklines in the PDFs of Excel 16 (cells of 52,
        // 76 and 217pt; 2026-12-28)
        let (px, py) = ((2.2 + 0.035 * w).min(w / 4.0), 2.7f32.min(h / 4.0));
        if v.iter().all(Option::is_none) || w <= 0.0 || h <= 0.0 {
            return Vec::new();
        }
        let area = (px, py, w - 2.0 * px, h - 2.0 * py);
        if g.kind == "line" { self.line(&v, area) } else { self.bars(&v, area) }
    }

    /// The colour of the point `i` when it is marked
    fn mark(&self, v: &[Option<f64>], i: usize) -> Option<&String> {
        let x = v[i]?;
        let own = ends(v);
        let n = |k: usize| if self.group.rtl { v.len() - 1 - k } else { k };
        let is = [self.group.kind == "line", x < 0.0, n(i) == 0, n(i) + 1 == v.len(), x == own.0, x == own.1];
        self.group.marks.iter().zip(is).rev().find_map(|(c, is)| c.as_ref().filter(|_| is))
    }

    fn line(&self, v: &[Option<f64>], (px, py, w, h): (f32, f32, f32, f32)) -> Vec<Piece> {
        let g = &*self.group;
        let own = if g.empty == "zero" { ends(v) } else { self.span };
        let (lo, hi) = (self.span.0.min(own.0), self.span.1.max(own.1));
        // Values that are all the same lie at the foot
        let y = |x: f64| py + h * (1.0 - if hi > lo { ((x - lo) / (hi - lo)) as f32 } else { 0.0 });
        let step = if v.len() > 1 { w / (v.len() - 1) as f32 } else { 0.0 };
        let left = if v.len() > 1 { px } else { px + w / 2.0 };
        let point = |i: usize, x: f64| (left + step * i as f32, y(x));
        let mut out = Vec::new();
        if g.axis && lo <= 0.0 && hi >= 0.0 {
            out.push(Piece::Line { points: vec![(px, y(0.0)), (px + w, y(0.0))], width: 0.75, colour: g.axis_colour.clone() });
        }
        let mut run: Vec<(f32, f32)> = Vec::new();
        let mut runs = Vec::new();
        for (i, x) in v.iter().enumerate() {
            match x {
                Some(x) => run.push(point(i, *x)),
                None if g.empty == "span" => {}
                None => runs.push(std::mem::take(&mut run)),
            }
        }
        runs.push(run);
        for points in runs.into_iter().filter(|r| r.len() > 1) {
            out.push(Piece::Line { points, width: g.weight, colour: g.series.clone() });
        }
        for (i, x) in v.iter().enumerate() {
            if let (Some(x), Some(c)) = (x, self.mark(v, i)) {
                out.push(Piece::Dot { at: point(i, *x), radius: (0.8 * g.weight).max(1.1), colour: c.clone() });
            }
        }
        out
    }

    fn bars(&self, v: &[Option<f64>], (px, py, w, h): (f32, f32, f32, f32)) -> Vec<Piece> {
        let g = &*self.group;
        let win = g.kind == "stacked";
        // Win/loss has bars of one length; the bars of columns stand on 0, or on the lowest
        // value when all are on one side of it
        let (lo, hi) = if win { (-1.0, 1.0) } else { self.span };
        let foot = 0f64.clamp(lo.min(hi), hi.max(lo));
        let y = |x: f64| py + h * (1.0 - if hi > lo { ((x - lo) / (hi - lo)).clamp(0.0, 1.0) as f32 } else { 1.0 });
        let step = w / v.len() as f32;
        let mut out = Vec::new();
        for (i, x) in v.iter().enumerate() {
            let Some(x) = x.filter(|x| *x != 0.0) else { continue };
            let (a, b) = (y(if win { x.signum() } else { x }), y(foot));
            let b = if hi > lo { b } else { py + h };
            // The lowest of positive values is still seen
            let (top, len) = (a.min(b), (a - b).abs().max(0.75));
            let top = if x > 0.0 { top.min(b - len) } else { top };
            let colour = self.mark(v, i).unwrap_or(&g.series).clone();
            out.push(Piece::Bar { at: (px + step * (i as f32 + 0.1), top), size: (step * 0.8, len), colour });
        }
        if g.axis && lo <= 0.0 && hi >= 0.0 {
            out.push(Piece::Line { points: vec![(px, y(0.0)), (px + w, y(0.0))], width: 0.75, colour: g.axis_colour.clone() });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(attrs: &str, values: &[Option<f64>]) -> Book {
        let mut b = Book::new();
        let s = &mut b.sheets[0];
        for (i, v) in values.iter().enumerate() {
            if let Some(v) = v {
                s.set(Pos::new(0, i as u32), Cell { value: Value::Number(*v), ..Default::default() });
            }
        }
        let last = Pos::new(0, values.len() as u32 - 1).a1();
        s.ext_raw.push(format!(
            r#"<ext uri="{{05C60535-1F16-4fd2-B633-F4F36F0B64E0}}"><x14:sparklineGroups><x14:sparklineGroup {attrs}><x14:colorSeries rgb="FF112233"/><x14:colorNegative rgb="FFFF0000"/><x14:colorHigh theme="1"/><x14:sparklines><x14:sparkline><xm:f>Sheet1!A1:{last}</xm:f><xm:sqref>H1</xm:sqref></x14:sparkline></x14:sparklines></x14:sparklineGroup></x14:sparklineGroups></ext>"#
        ));
        b
    }

    /// A gap parts the line; "span" goes over it and "zero" down to 0. The highest point is marked
    #[test]
    fn a_line_with_an_empty_cell() {
        let v = [Some(1.0), Some(3.0), None, Some(2.0), Some(1.0)];
        let runs = |empty: &str| {
            let b = book(&format!(r#"displayEmptyCellsAs="{empty}" high="1""#), &v);
            let s = b.sparklines(0);
            assert_eq!((s.len(), s[0].at), (1, Pos::new(0, 7)));
            let p = s[0].pieces(70.0, 20.0);
            let dots = p.iter().filter(|p| matches!(p, Piece::Dot { .. })).count();
            let lens: Vec<usize> = p.iter().filter_map(|p| if let Piece::Line { points, .. } = p { Some(points.len()) } else { None }).collect();
            (lens, dots)
        };
        assert_eq!(runs("gap"), (vec![2, 2], 1));
        assert_eq!(runs("span"), (vec![4], 1));
        assert_eq!(runs("zero"), (vec![5], 1));
    }

    /// The columns stand on 0, and a negative one has the colour of the negative points
    #[test]
    fn columns_and_win_loss() {
        let bars = |kind: &str| {
            let b = book(&format!(r#"type="{kind}" negative="1" markers="1" displayEmptyCellsAs="gap""#), &[Some(4.0), Some(-2.0), Some(1.0)]);
            b.sparklines(0)[0].pieces(70.0, 20.0)
                .into_iter()
                .map(|p| if let Piece::Bar { at, size, colour } = p { (at.1, size.1, colour) } else { panic!("{p:?}") })
                .collect::<Vec<_>>()
        };
        let (c, w) = (bars("column"), bars("stacked"));
        assert_eq!(c.iter().map(|b| b.2.as_str()).collect::<Vec<_>>(), ["112233", "FF0000", "112233"]);
        assert!((c[0].0 + c[0].1 - c[1].0).abs() < 0.01 && (c[0].1 - 2.0 * c[1].1).abs() < 0.01, "{c:?}");
        assert!(w.iter().all(|b| (b.1 - w[0].1).abs() < 0.01) && w[1].0 > w[0].0, "{w:?}");
    }

    /// A sparkline and its cells follow an inserted row, and go with a deleted one
    #[test]
    fn a_sparkline_follows_the_rows() {
        let mut b = book("", &[Some(1.0), Some(2.0)]);
        b.insert_row_at(0, 0);
        assert!(b.sheets[0].ext_raw[0].contains("<xm:f>Sheet1!A2:B2</xm:f><xm:sqref>H2</xm:sqref>"), "{:?}", b.sheets[0].ext_raw);
        assert_eq!((b.sparklines(0)[0].at, b.sparklines(0)[0].span), (Pos::new(1, 7), (1.0, 2.0)));
        b.remove_row_at(0, 1);
        assert!(b.sparklines(0).is_empty() && b.sheets[0].ext_raw.is_empty(), "{:?}", b.sheets[0].ext_raw);
    }
}
