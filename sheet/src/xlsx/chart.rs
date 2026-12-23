//! Charts as xlsx parts: `xl/charts/chartN.xml` (ECMA-376 Part 1, 21.2,
//! DrawingML charts) and the `xdr:graphicFrame` that anchors one in a drawing
//! (20.5.2.17). The element order follows dml-chart.xsd (Transitional).

use book::{ChartData, ChartSeries, ChartSpec};

const NS: &str = concat!(
    "xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" ",
    "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" ",
    "xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\""
);

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// `c:tx` of a title: rich text (21.2.2.215)
fn title_xml(text: &str, vertical: bool) -> String {
    let body = if vertical {
        "<a:bodyPr rot=\"-5400000\" vert=\"horz\"/>"
    } else {
        "<a:bodyPr/>"
    };
    format!(
        "<c:title><c:tx><c:rich>{body}<a:lstStyle/><a:p><a:r><a:rPr lang=\"ja-JP\"/><a:t>{}</a:t></a:r></a:p></c:rich></c:tx><c:overlay val=\"0\"/></c:title>",
        esc(text)
    )
}

/// `c:numRef` or `c:strRef` with its cache
fn data_xml(d: &ChartData) -> String {
    let n = d.cache.len();
    let pts: String = d
        .cache
        .iter()
        .enumerate()
        .filter_map(|(i, v)| v.as_ref().map(|v| format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", esc(v))))
        .collect();
    if d.numeric {
        let fmt = d.fmt.as_deref().unwrap_or("General");
        format!(
            "<c:numRef><c:f>{}</c:f><c:numCache><c:formatCode>{}</c:formatCode><c:ptCount val=\"{n}\"/>{pts}</c:numCache></c:numRef>",
            esc(&d.f),
            esc(fmt)
        )
    } else {
        format!(
            "<c:strRef><c:f>{}</c:f><c:strCache><c:ptCount val=\"{n}\"/>{pts}</c:strCache></c:strRef>",
            esc(&d.f)
        )
    }
}

/// `c:ser`. The children that follow `c:tx` differ by chart type (21.2.2.168
/// and the CT_*Ser types): `extra_before` goes between `c:tx` and the data
/// (spPr, marker, invertIfNegative), `extra_after` after it (smooth, bubble3D).
fn ser_xml(i: usize, s: &ChartSeries, kind: &str, extra_before: &str, extra_after: &str) -> String {
    let mut o = format!("<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/>");
    if let Some(t) = &s.title {
        let mut t = t.clone();
        t.numeric = false;
        o.push_str(&format!("<c:tx>{}</c:tx>", data_xml(&t)));
    } else if let Some(t) = &s.title_text {
        o.push_str(&format!("<c:tx><c:v>{}</c:v></c:tx>", esc(t)));
    }
    o.push_str(extra_before);
    let xy = kind == "scatter" || kind == "bubble";
    if xy {
        if let Some(x) = &s.x {
            o.push_str(&format!("<c:xVal>{}</c:xVal>", data_xml(x)));
        }
        if let Some(y) = &s.val {
            o.push_str(&format!("<c:yVal>{}</c:yVal>", data_xml(y)));
        }
        if kind == "bubble" {
            if let Some(z) = &s.size {
                o.push_str(&format!("<c:bubbleSize>{}</c:bubbleSize>", data_xml(z)));
            }
        }
    } else {
        if let Some(c) = &s.cat {
            o.push_str(&format!("<c:cat>{}</c:cat>", data_xml(c)));
        }
        if let Some(v) = &s.val {
            o.push_str(&format!("<c:val>{}</c:val>", data_xml(v)));
        }
    }
    o.push_str(extra_after);
    o.push_str("</c:ser>");
    o
}

fn axes_xml(spec: &ChartSpec) -> String {
    let kind = spec.kind.as_str();
    let x_title = spec.x_title.as_deref().map(|t| title_xml(t, false)).unwrap_or_default();
    let y_title = spec.y_title.as_deref().map(|t| title_xml(t, true)).unwrap_or_default();
    let ticks = "<c:majorTickMark val=\"out\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/>";
    let cat_ax = |pos: &str, title: &str| {
        format!(
            "<c:catAx><c:axId val=\"10\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"{pos}\"/>{title}<c:numFmt formatCode=\"General\" sourceLinked=\"1\"/>{ticks}<c:crossAx val=\"100\"/><c:crosses val=\"autoZero\"/><c:auto val=\"1\"/><c:lblAlgn val=\"ctr\"/><c:lblOffset val=\"100\"/><c:noMultiLvlLbl val=\"0\"/></c:catAx>"
        )
    };
    let val_ax = |id: u32, cross: u32, pos: &str, title: &str, between: &str| {
        format!(
            "<c:valAx><c:axId val=\"{id}\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"{pos}\"/><c:majorGridlines/>{title}<c:numFmt formatCode=\"General\" sourceLinked=\"1\"/>{ticks}<c:crossAx val=\"{cross}\"/><c:crosses val=\"autoZero\"/><c:crossBetween val=\"{between}\"/></c:valAx>"
        )
    };
    match kind {
        "pie" | "doughnut" => String::new(),
        "scatter" | "bubble" => format!(
            "{}{}",
            // The x axis of a scatter chart is a value axis with no gridlines
            val_ax(10, 100, "b", &x_title, "midCat").replace("<c:majorGridlines/>", ""),
            val_ax(100, 10, "l", &y_title, "midCat")
        ),
        "bar" if spec.bar_dir == "bar" => format!(
            "{}{}",
            cat_ax("l", &x_title),
            val_ax(100, 10, "b", &y_title, "between")
        ),
        "surface" => format!(
            "{}{}<c:serAx><c:axId val=\"1000\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"b\"/>{ticks}<c:crossAx val=\"100\"/><c:crosses val=\"autoZero\"/></c:serAx>",
            cat_ax("b", &x_title),
            val_ax(100, 10, "l", &y_title, "midCat")
        ),
        "area" | "radar" => format!(
            "{}{}",
            cat_ax("b", &x_title),
            val_ax(100, 10, "l", &y_title, if kind == "area" { "midCat" } else { "between" })
        ),
        _ => format!("{}{}", cat_ax("b", &x_title), val_ax(100, 10, "l", &y_title, "between")),
    }
}

/// The text of `xl/charts/chartN.xml`
pub(super) fn chart_space_xml(spec: &ChartSpec) -> String {
    let kind = spec.kind.as_str();
    let grouping = if spec.grouping.is_empty() {
        if kind == "bar" { "clustered" } else { "standard" }
    } else {
        spec.grouping.as_str()
    };
    let ser = |extra_before: &str, extra_after: &str, limit: usize| -> String {
        spec.series
            .iter()
            .take(limit)
            .enumerate()
            .map(|(i, s)| ser_xml(i, s, kind, extra_before, extra_after))
            .collect()
    };
    let ax_ids = "<c:axId val=\"10\"/><c:axId val=\"100\"/>";
    let plot = match kind {
        "bar" => {
            let stacked = grouping == "stacked" || grouping == "percentStacked";
            let bar_dir = if spec.bar_dir == "bar" { "bar" } else { "col" };
            format!(
                "<c:barChart><c:barDir val=\"{bar_dir}\"/><c:grouping val=\"{grouping}\"/><c:varyColors val=\"0\"/>{}<c:gapWidth val=\"150\"/>{}{ax_ids}</c:barChart>",
                ser("<c:invertIfNegative val=\"0\"/>", "", usize::MAX),
                if stacked { "<c:overlap val=\"100\"/>" } else { "" }
            )
        }
        "line" => format!(
            "<c:lineChart><c:grouping val=\"{grouping}\"/><c:varyColors val=\"0\"/>{}<c:marker val=\"1\"/>{ax_ids}</c:lineChart>",
            ser("<c:marker><c:symbol val=\"none\"/></c:marker>", "<c:smooth val=\"0\"/>", usize::MAX)
        ),
        "area" => format!(
            "<c:areaChart><c:grouping val=\"{grouping}\"/><c:varyColors val=\"0\"/>{}{ax_ids}</c:areaChart>",
            ser("", "", usize::MAX)
        ),
        "pie" => format!(
            "<c:pieChart><c:varyColors val=\"1\"/>{}<c:firstSliceAng val=\"0\"/></c:pieChart>",
            ser("", "", usize::MAX)
        ),
        "doughnut" => format!(
            "<c:doughnutChart><c:varyColors val=\"1\"/>{}<c:firstSliceAng val=\"0\"/><c:holeSize val=\"{}\"/></c:doughnutChart>",
            ser("", "", usize::MAX),
            if spec.hole_size == 0 { 50 } else { spec.hole_size.clamp(10, 90) }
        ),
        "scatter" => format!(
            "<c:scatterChart><c:scatterStyle val=\"lineMarker\"/><c:varyColors val=\"0\"/>{}{ax_ids}</c:scatterChart>",
            ser("", "<c:smooth val=\"0\"/>", usize::MAX)
        ),
        "bubble" => format!(
            "<c:bubbleChart><c:varyColors val=\"0\"/>{}<c:bubbleScale val=\"100\"/><c:showNegBubbles val=\"0\"/>{ax_ids}</c:bubbleChart>",
            ser("<c:invertIfNegative val=\"0\"/>", "<c:bubble3D val=\"0\"/>", usize::MAX)
        ),
        "radar" => format!(
            "<c:radarChart><c:radarStyle val=\"standard\"/><c:varyColors val=\"0\"/>{}{ax_ids}</c:radarChart>",
            ser("", "", usize::MAX)
        ),
        "stock" => {
            // High-low-close (3 series) or open-high-low-close (4): the series
            // draw no line, the high-low lines (and the up-down bars) show
            let hide = "<c:spPr><a:ln w=\"28575\"><a:noFill/></a:ln></c:spPr><c:marker><c:symbol val=\"none\"/></c:marker>";
            let bars = if spec.series.len() >= 4 {
                "<c:upDownBars><c:gapWidth val=\"150\"/><c:upBars/><c:downBars/></c:upDownBars>"
            } else {
                ""
            };
            format!(
                "<c:stockChart>{}<c:hiLowLines/>{bars}{ax_ids}</c:stockChart>",
                ser(hide, "<c:smooth val=\"0\"/>", 4)
            )
        }
        "surface" => format!(
            "<c:surfaceChart><c:wireframe val=\"0\"/>{}<c:axId val=\"10\"/><c:axId val=\"100\"/><c:axId val=\"1000\"/></c:surfaceChart>",
            ser("", "", usize::MAX)
        ),
        _ => String::new(),
    };
    let view3d = if kind == "surface" {
        "<c:view3D><c:rotX val=\"15\"/><c:rotY val=\"20\"/><c:rAngAx val=\"0\"/><c:perspective val=\"30\"/></c:view3D>"
    } else {
        ""
    };
    let title = match &spec.title {
        Some(t) => format!("{}<c:autoTitleDeleted val=\"0\"/>", title_xml(t, false)),
        None => "<c:autoTitleDeleted val=\"1\"/>".to_string(),
    };
    let legend = match &spec.legend {
        Some(p) => format!("<c:legend><c:legendPos val=\"{}\"/><c:overlay val=\"0\"/></c:legend>", esc(p)),
        None => String::new(),
    };
    let style = match spec.style {
        Some(n) if (1..=48).contains(&n) => format!("<c:style val=\"{n}\"/>"),
        _ => String::new(),
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<c:chartSpace {NS}><c:roundedCorners val=\"0\"/>{style}<c:chart>{title}{view3d}<c:plotArea><c:layout/>{plot}{}</c:plotArea>{legend}<c:plotVisOnly val=\"1\"/><c:dispBlanksAs val=\"gap\"/></c:chart></c:chartSpace>",
        axes_xml(spec)
    )
}

/// The anchor of a chart held by `from` (cell and offset, px) and, when it has one, `to`; else by
/// its size (px)
pub(super) fn frame_anchor_xml(from: (book::Pos, f32, f32), to: Option<(book::Pos, f32, f32)>, size: (f32, f32), rid: &str, id: u32) -> String {
    let sp = book::SheetShape { at: from.0, dx_px: from.1, dy_px: from.2, width_px: size.0, height_px: size.1, ..Default::default() };
    let one = chart_anchor_xml(&sp, rid, id);
    let Some((p, x, y)) = to else { return one };
    let (Some(a), Some(b)) = (one.find("<xdr:ext "), one.find("<xdr:graphicFrame ")) else { return one };
    let corner = format!(
        "<xdr:to><xdr:col>{}</xdr:col><xdr:colOff>{}</xdr:colOff><xdr:row>{}</xdr:row><xdr:rowOff>{}</xdr:rowOff></xdr:to>",
        p.col,
        (x * 9525.0).round() as i64,
        p.row,
        (y * 9525.0).round() as i64
    );
    format!("{}{corner}{}", &one[..a], &one[b..]).replace("xdr:oneCellAnchor>", "xdr:twoCellAnchor>")
}

/// The anchor of a chart in a drawing: a `xdr:oneCellAnchor` with the
/// `xdr:graphicFrame` that names the chart part by `rid` (20.5.2.17, 20.1.2.2.17)
pub(super) fn chart_anchor_xml(sp: &book::SheetShape, rid: &str, id: u32) -> String {
    let (cx, cy) = ((sp.width_px * 9525.0) as i64, (sp.height_px * 9525.0) as i64);
    format!(
        concat!(
            "<xdr:oneCellAnchor>",
            "<xdr:from><xdr:col>{col}</xdr:col><xdr:colOff>{cox}</xdr:colOff>",
            "<xdr:row>{row}</xdr:row><xdr:rowOff>{roy}</xdr:rowOff></xdr:from>",
            "<xdr:ext cx=\"{cx}\" cy=\"{cy}\"/>",
            "<xdr:graphicFrame macro=\"\"><xdr:nvGraphicFramePr><xdr:cNvPr id=\"{id}\" name=\"Chart {id}\"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr>",
            "<xdr:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/></xdr:xfrm>",
            "<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\">",
            "<c:chart xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" r:id=\"{rid}\"/>",
            "</a:graphicData></a:graphic></xdr:graphicFrame>",
            "<xdr:clientData/></xdr:oneCellAnchor>"
        ),
        col = sp.at.col,
        row = sp.at.row,
        cox = (sp.dx_px * 9525.0).round() as i64,
        roy = (sp.dy_px * 9525.0).round() as i64,
        cx = cx,
        cy = cy,
        id = id,
        rid = rid
    )
}
