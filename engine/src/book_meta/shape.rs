//! **図形を表で持つ。**
//!
//! 図形の持ち物は 24 あります(`kind` `points` `text_fmt` `spark_marks` …)。
//! 横に 19 列並べると読めないので、書式と同じ**縦長の (名前, 項目, 値)**
//! にします。設定した項目だけが1行ずつ出ます。
//!
//! # SVG にはしません
//!
//! 絵にしてしまうと、頂点も色も文字も**模型が失われて編集に戻せません**。
//! 図形は構造を持ったデータなので、構造のまま書きます。
//!
//! # 見ていない欄は言う
//!
//! [`FIELDS`] に載っていない欄は往復しません。`every_shape_field_is_carried`
//! が `types.rs` と突き合わせます。

use book::{HAlign, PathPoint, Pos, SheetShape, TextAnchor};

/// **図形の欄と、表に書くときの項目の名前。** 名前は英語の識別子です
/// — 書式の一部であって、画面に出る字ではありません。
pub const FIELDS: &[(&str, &str)] = &[
    ("at", "at"),
    ("kind", "kind"),
    ("width_px", "width"),
    ("height_px", "height"),
    ("dx_px", "dx"),
    ("dy_px", "dy"),
    ("fill", "fill"),
    // A gradient fill, `angle=90 0%=FF0000 100%=4472C4` (`path=circle` for
    // one that follows the shape)
    ("fill_grad", "fill-gradient"),
    ("line", "line"),
    ("dash", "line-dash"),
    // The ends of a line, first and last: `oval,med,med triangle,med,med` or `none`
    ("ends", "line-ends"),
    ("line_w", "line-width"),
    ("alpha", "alpha"),
    // The outline's own opacity, when it differs from the fill's (docx)
    ("line_alpha", "line-alpha"),
    ("shadow", "shadow"),
    // 束(グループ)の番号。0 は束ねていない(2026-08-29)
    ("group", "group"),
    ("rot", "rotation"),
    ("flip_h", "flip-h"),
    ("flip_v", "flip-v"),
    ("base", "base"),
    ("no_print", "no-print"),
    ("text", "text"),
    ("text_fmt", "text-format"),
    // The paragraphs and runs of the text, when some run or paragraph has a look of its own
    ("paras", "paragraphs"),
    ("spark_marks", "spark-marks"),
    ("points", "points"),
    // 右下を留めるセルとずらし(twoCellAnchor)。`D5 3.5,7` の形
    ("to", "to"),
    // prstGeom の調整値。`adj1=0.35 adj2=1` の形
    ("adj", "adjust"),
    // The form field the shape is (a photo box), `写真`
    ("field", "field"),
    // The place in the drawing's stacking order read from an xlsx
    ("z", "stack"),
    // The shape's own name (`xdr:cNvPr name`), which a template names a
    // picture's place by
    ("name", "name"),
    // The number that ties the shapes drawn for one chart together (0: not a chart)
    ("chart_part", "chart-part"),
    // The chart the first of those shapes stands for: `kind=bar dir=col title="Sales"`. Its
    // series follow as `chart-series` rows (they are not a field of their own)
    ("chart", "chart"),
];

/// Fields of `SheetShape` that are deliberately not carried, with the reason.
/// `kept` marks a display copy of an object kept from a received ods
/// (Fontwork); a format that does not write the kept object writes the copy as
/// an ordinary shape, so it reads back as one (kept = false).
pub const NOT_CARRIED: &[(&str, &str)] = &[
    ("text_locked", "set by the xlsx reader for a text with a field or a line break in a paragraph; the adoc table writes the text only"),
    ("kept", "display copy of a kept object"),
    ("photo", "the picture that fills a shape of a docx or an odt, put in when the page is drawn: the file keeps it with the drawing"),
    ("read_chart", "a shape drawn for a chart read from an xlsx: a save writes the chart part of the file (carried, with its values brought up to date), not these shapes; copy and Undo clone it"),
];

/// 1つの図形を (項目, 値) の並びにする。**既定のままの欄は出しません。**
pub fn to_rows(s: &SheetShape) -> Vec<(&'static str, String)> {
    let d = SheetShape::default();
    let mut out: Vec<(&'static str, String)> = Vec::new();
    let mut put = |key: &str, v: String| {
        if let Some((_, label)) = FIELDS.iter().find(|(k, _)| *k == key) {
            out.push((*label, v));
        }
    };
    // 場所と大きさと種類は既定でも必ず書きます — 無いと図形になりません
    put("at", s.at.a1());
    put("kind", s.kind.clone());
    put("width_px", num(s.width_px));
    put("height_px", num(s.height_px));

    for (k, v, dv) in [
        ("dx_px", s.dx_px, d.dx_px),
        ("dy_px", s.dy_px, d.dy_px),
        ("line_w", s.line_w, d.line_w),
        ("alpha", s.alpha, d.alpha),
        ("rot", s.rot, d.rot),
        ("base", s.base, d.base),
    ] {
        if (v - dv).abs() > f32::EPSILON {
            put(k, num(v));
        }
    }
    for (k, v, dv) in [
        ("shadow", s.shadow, d.shadow),
        ("flip_h", s.flip_h, d.flip_h),
        ("flip_v", s.flip_v, d.flip_v),
        ("no_print", s.no_print, d.no_print),
    ] {
        if v != dv {
            put(k, v.to_string());
        }
    }
    for (k, v) in [("fill", &s.fill), ("line", &s.line), ("dash", &s.dash),
                   ("text", &s.text), ("field", &s.field), ("name", &s.name)] {
        if let Some(x) = v {
            put(k, x.clone());
        }
    }
    if s.ends != d.ends {
        put("ends", book::ends::to_text(&s.ends));
    }
    if let Some(a) = s.line_alpha {
        put("line_alpha", num(a));
    }
    if s.z != d.z {
        put("z", s.z.to_string());
    }
    if let Some(g) = &s.fill_grad {
        put("fill_grad", gradient(g));
    }
    if s.group != d.group {
        put("group", s.group.to_string());
    }
    if s.text_fmt != d.text_fmt {
        put("text_fmt", text_fmt(&s.text_fmt));
    }
    if let Some(p) = &s.paras {
        put("paras", book::encode_paras(p));
    }
    if s.spark_marks != d.spark_marks {
        put("spark_marks", spark(&s.spark_marks));
    }
    if !s.points.is_empty() {
        put("points", points(&s.points));
    }
    if let Some((p, dx, dy)) = &s.to {
        put("to", format!("{} {},{}", p.a1(), num(*dx), num(*dy)));
    }
    if !s.adj.is_empty() {
        let v: Vec<String> = s.adj.iter().map(|(n, v)| format!("{n}={}", num(*v))).collect();
        put("adj", v.join(" "));
    }
    if s.chart_part != 0 {
        put("chart_part", s.chart_part.to_string());
    }
    if let Some(c) = &s.chart {
        put("chart", chart_head(c));
        for ser in &c.series {
            out.push(("chart-series", chart_series(ser)));
        }
    }
    out
}

/// Quotes a value that has a space, and writes `%`, `"`, `|`, `;` and a line break in the
/// percent form (`%25`, `%22`, `%7C`, `%3B`, `%0A`), so that a value is one word of `k=v k="v w"`
fn enc(v: &str) -> String {
    quote(&enc_cell(v))
}

fn quote(e: &str) -> String {
    if e.contains(' ') || e.is_empty() { format!("\"{e}\"") } else { e.to_string() }
}

fn dec(v: &str) -> String {
    v.replace("%0A", "\n").replace("%3B", ";").replace("%7C", "|").replace("%22", "\"").replace("%25", "%")
}

/// The chart itself: `kind=bar dir=col grouping=clustered title="Sales" x-title=Month
/// y-title=Yen legend=r style=2 hole=50`. A part that is not set is left out
fn chart_head(c: &book::ChartSpec) -> String {
    let mut w: Vec<String> = vec![format!("kind={}", enc(&c.kind))];
    for (k, v) in [("dir", &c.bar_dir), ("grouping", &c.grouping)] {
        if !v.is_empty() {
            w.push(format!("{k}={}", enc(v)));
        }
    }
    for (k, v) in [("title", &c.title), ("x-title", &c.x_title), ("y-title", &c.y_title), ("legend", &c.legend)] {
        if let Some(v) = v {
            w.push(format!("{k}={}", enc(v)));
        }
    }
    if let Some(v) = c.style {
        w.push(format!("style={v}"));
    }
    if c.hole_size != 0 {
        w.push(format!("hole={}", c.hole_size));
    }
    w.join(" ")
}

fn read_chart_head(v: &str) -> book::ChartSpec {
    let mut c = book::ChartSpec::default();
    for (k, v) in fmt_pairs(v) {
        let v = dec(&v);
        match k.as_str() {
            "kind" => c.kind = v,
            "dir" => c.bar_dir = v,
            "grouping" => c.grouping = v,
            "title" => c.title = Some(v),
            "x-title" => c.x_title = Some(v),
            "y-title" => c.y_title = Some(v),
            "legend" => c.legend = Some(v),
            "style" => c.style = v.parse().ok(),
            "hole" => c.hole_size = v.parse().unwrap_or(0),
            _ => {}
        }
    }
    c
}

/// A series: `title=Sheet1!$B$1 title-text=Sales cat=Sheet1!$A$2:$A$4 val=Sheet1!$B$2:$B$4`,
/// each reference followed by `NAME-cache` (the values it had, joined by `;`, an empty one for a
/// blank cell) and `NAME-fmt`. `n` tells the references of numbers from the ones of text:
/// `val-n=1`
fn chart_series(s: &book::ChartSeries) -> String {
    let mut w: Vec<String> = Vec::new();
    if let Some(t) = &s.title_text {
        w.push(format!("title-text={}", enc(t)));
    }
    for (name, d) in [("title", &s.title), ("cat", &s.cat), ("val", &s.val), ("x", &s.x), ("size", &s.size)] {
        let Some(d) = d else { continue };
        w.push(format!("{name}={}", enc(&d.f)));
        if d.numeric {
            w.push(format!("{name}-n=1"));
        }
        if let Some(f) = &d.fmt {
            w.push(format!("{name}-fmt={}", enc(f)));
        }
        if !d.cache.is_empty() {
            let cells: Vec<String> = d.cache.iter().map(|c| c.as_deref().map(enc_cell).unwrap_or_default()).collect();
            w.push(format!("{name}-cache={}", quote(&cells.join(";"))));
        }
    }
    w.join(" ")
}

/// A cached value: its own `%` forms, as `enc` writes them, without the quotes (a space is
/// kept, the whole list is quoted by the caller)
fn enc_cell(v: &str) -> String {
    v.replace('%', "%25").replace('"', "%22").replace('|', "%7C").replace(';', "%3B").replace('\n', "%0A")
}

fn read_chart_series(v: &str) -> book::ChartSeries {
    let pairs: Vec<(String, String)> = fmt_pairs(v);
    let get = |k: &str| pairs.iter().find(|(a, _)| a == k).map(|(_, b)| b.as_str());
    let data = |name: &str| -> Option<book::ChartData> {
        let f = dec(get(name)?);
        let cache: Vec<Option<String>> = match get(&format!("{name}-cache")) {
            Some(c) => c
                .split(';')
                .map(|x| if x.is_empty() { None } else { Some(dec(x)) })
                .collect(),
            None => Vec::new(),
        };
        Some(book::ChartData {
            f,
            numeric: get(&format!("{name}-n")) == Some("1"),
            cache,
            fmt: get(&format!("{name}-fmt")).map(dec),
        })
    };
    book::ChartSeries {
        title: data("title"),
        title_text: get("title-text").map(dec),
        cat: data("cat"),
        val: data("val"),
        x: data("x"),
        size: data("size"),
    }
}

/// (項目, 値) の並びから図形を組み立てる。**知らない項目は飛ばします。**
pub fn from_rows(rows: &[(String, String)]) -> SheetShape {
    let mut s = SheetShape::default();
    for (label, v) in rows {
        if label == "chart-series" {
            // The series follow the `chart` row; one that comes first still has its chart
            s.chart.get_or_insert_with(Default::default).series.push(read_chart_series(v));
            continue;
        }
        let Some((key, _)) = FIELDS.iter().find(|(_, l)| l == label) else { continue };
        let yes = v.eq_ignore_ascii_case("true");
        match *key {
            "at" => {
                if let Some(p) = Pos::parse(v) {
                    s.at = p;
                }
            }
            "kind" => s.kind = v.clone(),
            "group" => s.group = v.parse().unwrap_or(s.group),
            "z" => s.z = v.parse().unwrap_or(s.z),
            "width_px" => s.width_px = v.parse().unwrap_or(s.width_px),
            "height_px" => s.height_px = v.parse().unwrap_or(s.height_px),
            "dx_px" => s.dx_px = v.parse().unwrap_or(s.dx_px),
            "dy_px" => s.dy_px = v.parse().unwrap_or(s.dy_px),
            "line_w" => s.line_w = v.parse().unwrap_or(s.line_w),
            "alpha" => s.alpha = v.parse().unwrap_or(s.alpha),
            "line_alpha" => s.line_alpha = v.parse().ok(),
            "rot" => s.rot = v.parse().unwrap_or(s.rot),
            "base" => s.base = v.parse().unwrap_or(s.base),
            "shadow" => s.shadow = yes,
            "flip_h" => s.flip_h = yes,
            "no_print" => s.no_print = yes,
            "flip_v" => s.flip_v = yes,
            "fill" => s.fill = Some(v.clone()),
            "line" => s.line = Some(v.clone()),
            "dash" => s.dash = Some(v.clone()),
            "ends" => s.ends = book::ends::from_text(v),
            "text" => s.text = Some(v.clone()),
            "field" => s.field = Some(v.clone()),
            "name" => s.name = Some(v.clone()),
            "chart_part" => s.chart_part = v.parse().unwrap_or(0),
            "chart" => {
                let head = read_chart_head(v);
                let c = s.chart.get_or_insert_with(Default::default);
                // Keep the series that came before the head
                let series = std::mem::take(&mut c.series);
                **c = head;
                c.series = series;
            }
            "fill_grad" => s.fill_grad = read_gradient(v),
            "text_fmt" => s.text_fmt = read_text_fmt(v),
            "paras" => s.paras = book::decode_paras(v),
            "spark_marks" => s.spark_marks = read_spark(v),
            "points" => s.points = read_points(v),
            "to" => {
                if let Some((cell, rest)) = v.split_once(' ') {
                    if let (Some(p), Some(d)) = (Pos::parse(cell), pair(rest.trim())) {
                        s.to = Some((p, d.0, d.1));
                    }
                }
            }
            "adj" => {
                s.adj = v
                    .split_whitespace()
                    .filter_map(|w| {
                        let (n, x) = w.split_once('=')?;
                        Some((n.to_string(), x.parse().ok()?))
                    })
                    .collect();
            }
            _ => {}
        }
    }
    s
}

/// A gradient as `angle=90 0%=FF0000 100%=4472C4`: the angle in degrees,
/// then each stop's place in percent and its colour. `path=circle` stands
/// for the angle in one that follows the shape
fn gradient(g: &book::Gradient) -> String {
    let mut out = vec![match &g.path {
        Some(p) => format!("path={p}"),
        None => format!("angle={}", num(g.degree_c as f32 / 100.0)),
    }];
    out.extend(g.stops.iter().enumerate().map(|(k, (p, c))| {
        // The opacity of a stop in percent, after an `@`, when it is not opaque
        match g.alphas.get(k).filter(|a| **a != 100_000) {
            Some(a) => format!("{}%={c}@{}", num(*p as f32 / 10.0), num(*a as f32 / 1000.0)),
            None => format!("{}%={c}", num(*p as f32 / 10.0)),
        }
    }));
    out.join(" ")
}

fn read_gradient(v: &str) -> Option<book::Gradient> {
    let mut g = book::Gradient::default();
    for w in v.split_whitespace() {
        if let Some(a) = w.strip_prefix("angle=") {
            g.degree_c = (a.parse::<f32>().ok()? * 100.0).round() as i32;
        } else if let Some(p) = w.strip_prefix("path=") {
            g.path = Some(p.to_string());
        } else if let Some((p, c)) = w.split_once("%=") {
            let (c, a) = match c.split_once('@') {
                Some((c, a)) => (c, a.parse::<f32>().ok().map(|a| (a * 1000.0).round() as u32)),
                None => (c, None),
            };
            g.stops.push(((p.parse::<f32>().ok()? * 10.0).round() as u32, c.to_string()));
            g.alphas.push(a.unwrap_or(100_000));
        }
    }
    if g.alphas.iter().all(|a| *a == 100_000) {
        g.alphas.clear();
    }
    (!g.stops.is_empty()).then_some(g)
}

const ANCHORS: &[(TextAnchor, &str)] =
    &[(TextAnchor::Top, "top"), (TextAnchor::Middle, "middle"), (TextAnchor::Bottom, "bottom")];

const ALIGNS: &[(HAlign, &str)] = &[
    (HAlign::General, "general"), (HAlign::Left, "left"), (HAlign::Center, "center"),
    (HAlign::Right, "right"), (HAlign::Justify, "justify"),
    (HAlign::CenterContinuous, "center-across"), (HAlign::Distribute, "distributed"),
];

/// How the text is set, as `align=center anchor=middle size=9 font="MS PMincho"`.
/// A value with spaces is quoted.
fn text_fmt(f: &book::TextFmt) -> String {
    let d = book::TextFmt::default();
    let mut out: Vec<String> = Vec::new();
    if f.align != d.align {
        out.push(format!("align={}", pick(ALIGNS, f.align, "general")));
    }
    if f.anchor != d.anchor {
        out.push(format!("anchor={}", pick(ANCHORS, f.anchor, "top")));
    }
    for (k, v, dv) in [
        ("vertical", f.vertical, d.vertical),
        ("upright", f.upright, d.upright),
        ("strike", f.strike, d.strike),
        ("sup", f.sup, d.sup),
        ("sub", f.sub, d.sub),
    ] {
        if v != dv {
            out.push(format!("{k}={v}"));
        }
    }
    if let Some(b) = f.bullet {
        out.push(format!("bullet={b}"));
    }
    if f.bold != d.bold {
        out.push(format!("bold={}", f.bold));
    }
    if let Some(v) = f.size_pt {
        out.push(format!("size={}", num(v)));
    }
    if let Some(v) = f.line_pt {
        out.push(format!("line={}", num(v)));
    }
    if let Some(v) = &f.font {
        out.push(if v.contains(' ') { format!("font=\"{v}\"") } else { format!("font={v}") });
    }
    if let Some(v) = &f.color {
        out.push(format!("color={v}"));
    }
    if f.ins_mm != d.ins_mm {
        let (l, r, t, b) = f.ins_mm;
        out.push(format!("insets={},{},{},{}", num(l), num(r), num(t), num(b)));
    }
    out.join(" ")
}

/// Splits `k=v k="v w"` into pairs, keeping spaces inside quotes.
fn fmt_pairs(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = s.trim_start();
    while !rest.is_empty() {
        let Some((k, after)) = rest.split_once('=') else { break };
        let (v, next) = match after.strip_prefix('"') {
            Some(q) => match q.split_once('"') {
                Some((v, n)) => (v, n),
                None => (q, ""),
            },
            None => after.split_once(' ').unwrap_or((after, "")),
        };
        out.push((k.trim().to_string(), v.to_string()));
        rest = next.trim_start();
    }
    out
}

fn read_text_fmt(s: &str) -> book::TextFmt {
    let mut f = book::TextFmt::default();
    for (k, v) in fmt_pairs(s) {
        let v = v.as_str();
        let yes = v.eq_ignore_ascii_case("true");
        match k.as_str() {
            "align" => f.align = find(ALIGNS, v, HAlign::General),
            "anchor" => f.anchor = find(ANCHORS, v, TextAnchor::Top),
            "vertical" => f.vertical = yes,
            "upright" => f.upright = yes,
            "strike" => f.strike = yes,
            "sup" => f.sup = yes,
            "sub" => f.sub = yes,
            "bullet" => f.bullet = Some(yes),
            "bold" => f.bold = yes,
            "size" => f.size_pt = v.parse().ok(),
            "line" => f.line_pt = v.parse().ok(),
            "font" => f.font = Some(v.to_string()),
            "color" => f.color = Some(v.to_string()),
            "insets" => {
                let n: Vec<f32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                if let [l, r, t, b] = n[..] {
                    f.ins_mm = (l, r, t, b);
                }
            }
            _ => {}
        }
    }
    f
}

/// スパークラインの点の印。入っている物の名前を並べます
fn spark(m: &book::SparkMarks) -> String {
    [("high", m.high), ("low", m.low), ("first", m.first), ("last", m.last),
     ("negative", m.negative)]
        .iter()
        .filter(|(_, on)| *on)
        .map(|(n, _)| *n)
        .collect::<Vec<_>>()
        .join(" ")
}

fn read_spark(s: &str) -> book::SparkMarks {
    let mut m = book::SparkMarks::default();
    for w in s.split_whitespace() {
        match w {
            "high" => m.high = true,
            "low" => m.low = true,
            "first" => m.first = true,
            "last" => m.last = true,
            "negative" => m.negative = true,
            _ => {}
        }
    }
    m
}

/// 折れ線と曲線の頂点。`M12,34` が始まり、`12,34` が続き、
/// 制御点は `<` が前、`>` が後ろです
fn points(v: &[PathPoint]) -> String {
    v.iter()
        .map(|p| {
            let mut s = String::new();
            if p.start {
                s.push('M');
            }
            s.push_str(&format!("{},{}", num(p.at.0), num(p.at.1)));
            if let Some(c) = p.c_in {
                s.push_str(&format!("<{},{}", num(c.0), num(c.1)));
            }
            if let Some(c) = p.c_out {
                s.push_str(&format!(">{},{}", num(c.0), num(c.1)));
            }
            s
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn read_points(s: &str) -> Vec<PathPoint> {
    s.split_whitespace()
        .filter_map(|w| {
            let (start, rest) = match w.strip_prefix('M') {
                Some(r) => (true, r),
                None => (false, w),
            };
            let (head, c_out) = split_at_mark(rest, '>');
            let (at, c_in) = split_at_mark(head, '<');
            Some(PathPoint {
                at: pair(at)?,
                start,
                c_in: c_in.and_then(pair),
                c_out: c_out.and_then(pair),
            })
        })
        .collect()
}

fn split_at_mark(s: &str, m: char) -> (&str, Option<&str>) {
    match s.split_once(m) {
        Some((a, b)) => (a, Some(b)),
        None => (s, None),
    }
}

fn pair(s: &str) -> Option<(f32, f32)> {
    let (a, b) = s.split_once(',')?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

fn pick<T: PartialEq + Copy>(table: &[(T, &'static str)], v: T, dv: &'static str) -> &'static str {
    table.iter().find(|(k, _)| *k == v).map(|(_, s)| *s).unwrap_or(dv)
}

fn find<T: Copy>(table: &[(T, &'static str)], s: &str, dv: T) -> T {
    table.iter().find(|(_, n)| *n == s).map(|(k, _)| *k).unwrap_or(dv)
}

/// 数を字にする(整数はそのまま、小数は要るぶんだけ)
fn num(v: f32) -> String {
    if (v - v.round()).abs() < 0.0005 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **図形の欄が全部運べるか。** `types.rs` と突き合わせます。
    #[test]
    fn text_format_carries_size_font_and_insets() {
        let f = book::TextFmt {
            size_pt: Some(8.0),
            font: Some("MS PMincho".into()),
            bold: true,
            ins_mm: (1.0, 2.0, 0.5, 0.5),
            ..Default::default()
        };
        let s = text_fmt(&f);
        assert!(s.contains("font=\"MS PMincho\""), "{s}");
        assert_eq!(read_text_fmt(&s), f);
    }

    #[test]
    fn a_gradient_and_a_name_go_and_come_back() {
        let sp = SheetShape {
            kind: "rect".into(),
            fill_grad: Some(book::Gradient { center: None, alphas: Vec::new(),
                degree_c: 9000,
                stops: vec![(0, "FF0000".into()), (455, "00FF00".into()), (1000, "4472C4".into())],
                path: None,
            }),
            name: Some("写真".into()),
            ..Default::default()
        };
        let rows: Vec<(String, String)> =
            to_rows(&sp).into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        assert!(rows.iter().any(|(k, v)| k == "fill-gradient" && v == "angle=90 0%=FF0000 45.5%=00FF00 100%=4472C4"), "{rows:?}");
        assert_eq!(from_rows(&rows), sp);
    }

    #[test]
    fn the_opacity_of_the_stops_goes_and_comes_back() {
        let sp = SheetShape {
            kind: "rect".into(),
            fill_grad: Some(book::Gradient { center: None,
                degree_c: 0,
                stops: vec![(0, "FF0000".into()), (500, "00FF00".into()), (1000, "4472C4".into())],
                path: None,
                alphas: vec![100_000, 40_000, 0],
            }),
            ..Default::default()
        };
        let rows: Vec<(String, String)> =
            to_rows(&sp).into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        assert!(rows.iter().any(|(k, v)| k == "fill-gradient" && v == "angle=0 0%=FF0000 50%=00FF00@40 100%=4472C4@0"), "{rows:?}");
        assert_eq!(from_rows(&rows), sp);
    }

    #[test]
    fn the_paragraphs_of_a_shape_survive_the_round_trip() {
        let mut sp = SheetShape { text: Some("ab\ncd".into()), ..Default::default() };
        sp.set_paras(vec![
            book::ShapePara {
                runs: vec![book::RichRun { text: "ab".into(), bold: Some(true), ..Default::default() }],
                align: Some(HAlign::Right),
                bullet: None,
                fields: vec![book::ParaField { at: 1, len: 1, xml: "<a:fld id=\"{1}\"><a:t>b</a:t></a:fld>".into() }],
            },
            book::ShapePara { runs: vec![book::RichRun { text: "cd".into(), italic: Some(true), ..Default::default() }], ..Default::default() },
        ]);
        let rows: Vec<(String, String)> = to_rows(&sp).into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        assert!(rows.iter().any(|(k, _)| k == "paragraphs"));
        assert_eq!(from_rows(&rows), sp);
    }

    #[test]
    fn every_shape_field_is_carried() {
        let src = include_str!("../../../book/src/types.rs");
        let head = "pub struct SheetShape {";
        let from = src.find(head).expect("SheetShape が無い");
        let body = &src[from + head.len()..];
        let to = body.find("\n}").expect("終わりが無い");
        let fields: Vec<&str> = body[..to]
            .lines()
            .filter_map(|l| l.trim().strip_prefix("pub "))
            .filter_map(|l| l.split(':').next())
            .map(|s| s.trim())
            .collect();
        for f in &fields {
            assert!(
                FIELDS.iter().any(|(k, _)| k == f) || NOT_CARRIED.iter().any(|(k, _)| k == f),
                "SheetShape の欄「{f}」が shape::FIELDS に無い。往復しません"
            );
        }
        for (k, _) in FIELDS {
            assert!(fields.contains(k), "shape::FIELDS の「{k}」が SheetShape に無い");
        }
    }

    #[test]
    fn to_and_adjust_survive_the_round_trip() {
        let s = SheetShape {
            at: Pos::new(2, 3),
            kind: "leftBrace".into(),
            to: Some((Pos::new(6, 4), 3.5, 7.0)),
            adj: vec![("adj1".into(), 0.35), ("adj2".into(), 1.0)],
            ends: book::ends::from_text("none triangle,lg,sm"),
            ..Default::default()
        };
        let rows: Vec<(String, String)> =
            to_rows(&s).into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        let back = from_rows(&rows);
        assert_eq!(back.to, s.to, "右下のアンカーが往復しない");
        assert_eq!(back.adj, s.adj, "調整値が往復しない");
    }

    fn a_chart() -> book::ChartSpec {
        let col = |f: &str, numeric: bool, cache: &[Option<&str>]| book::ChartData {
            f: f.into(),
            numeric,
            cache: cache.iter().map(|c| c.map(|x| x.to_string())).collect(),
            fmt: numeric.then(|| "#,##0".to_string()),
        };
        book::ChartSpec {
            kind: "bar".into(),
            bar_dir: "col".into(),
            grouping: "clustered".into(),
            title: Some("Sales by month".into()),
            x_title: Some("Month".into()),
            y_title: None,
            legend: Some("r".into()),
            style: Some(2),
            hole_size: 0,
            series: vec![
                book::ChartSeries {
                    title: Some(col("'Sales 1'!$B$1", false, &[Some("Tokyo")])),
                    title_text: None,
                    cat: Some(col("'Sales 1'!$A$2:$A$4", false, &[Some("Jan; \"1\""), None, Some("a|b %")])),
                    val: Some(col("'Sales 1'!$B$2:$B$4", true, &[Some("10"), Some("20.5"), None])),
                    x: None,
                    size: None,
                },
                book::ChartSeries { title_text: Some("Osaka west".into()), val: Some(col("S!$C$2:$C$4", true, &[])), ..Default::default() },
            ],
        }
    }

    /// A chart made through Python survives the shape table: the part number, the chart and
    /// its series (references, cached values, formats, titles)
    #[test]
    fn a_chart_and_its_drawn_shapes_go_and_come_back() {
        let frame = SheetShape { kind: "rect".into(), chart_part: 3, chart: Some(Box::new(a_chart())), ..Default::default() };
        let piece = SheetShape { kind: "rect".into(), chart_part: 3, text: Some("piece".into()), ..Default::default() };
        for sp in [frame, piece] {
            let rows: Vec<(String, String)> =
                to_rows(&sp).into_iter().map(|(k, v)| (k.to_string(), v)).collect();
            assert!(rows.iter().any(|(k, v)| k == "chart-part" && v == "3"), "{rows:?}");
            assert_eq!(from_rows(&rows), sp, "{rows:?}");
        }
    }

    #[test]
    fn the_item_names_are_ascii_and_unique() {
        for (i, (_, a)) in FIELDS.iter().enumerate() {
            assert!(a.is_ascii(), "項目「{a}」が英語ではありません");
            for (_, b) in &FIELDS[i + 1..] {
                assert_ne!(a, b, "同じ項目の名前が2つある: 「{a}」");
            }
        }
    }
}
