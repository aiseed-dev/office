//! Changes of the page setup in the text of a `w:sectPr`, where only the attribute that is
//! changed is written. `w:header`, `w:footer` and `w:gutter` of `w:pgMar` (required, ECMA-376
//! 17.6.11), `w:space` of `w:cols` and `w:docGrid` stay as the file has them.

/// A length in mm as twips
fn tw(mm: f32) -> i64 {
    (mm * 1440.0 / 25.4).round() as i64
}

/// The tag that starts with `name` (`<w:pgMar`): its start and end in `s` (end is after `>`)
fn tag(s: &str, name: &str) -> Option<(usize, usize)> {
    let mut from = 0;
    while let Some(i) = s[from..].find(name) {
        let i = from + i;
        let next = s[i + name.len()..].chars().next();
        if matches!(next, Some(' ') | Some('/') | Some('>') | Some('\t') | Some('\n') | Some('\r')) {
            let e = s[i..].find('>')? + i + 1;
            return Some((i, e));
        }
        from = i + name.len();
    }
    None
}

/// The value of attribute `attr` (`w:top`) of a tag
fn attr_of(t: &str, attr: &str) -> Option<String> {
    let key = format!("{attr}=\"");
    let mut from = 0;
    while let Some(i) = t[from..].find(&key) {
        let i = from + i;
        if t[..i].ends_with(' ') || t[..i].ends_with('\t') || t[..i].ends_with('\n') {
            let v = &t[i + key.len()..];
            return v.find('"').map(|e| v[..e].to_string());
        }
        from = i + key.len();
    }
    None
}

/// The tag with `attr` set to `value`: replaced where it is, else put before the end of the tag
fn with_attr(t: &str, attr: &str, value: &str) -> String {
    let key = format!("{attr}=\"");
    let mut from = 0;
    while let Some(i) = t[from..].find(&key) {
        let i = from + i;
        if t[..i].ends_with(' ') || t[..i].ends_with('\t') || t[..i].ends_with('\n') {
            let v = i + key.len();
            if let Some(e) = t[v..].find('"') {
                return format!("{}{}{}", &t[..v], value, &t[v + e..]);
            }
        }
        from = i + key.len();
    }
    let end = if t.ends_with("/>") { t.len() - 2 } else { t.len() - 1 };
    let body = t[..end].trim_end();
    let tail = &t[end..];
    format!("{body} {attr}=\"{value}\"{tail}")
}

/// The tag without `attr`
fn without_attr(t: &str, attr: &str) -> String {
    let key = format!(" {attr}=\"");
    match t.find(&key) {
        Some(i) => {
            let v = i + key.len();
            match t[v..].find('"') {
                Some(e) => format!("{}{}", &t[..i], &t[v + e + 1..]),
                None => t.to_string(),
            }
        }
        None => t.to_string(),
    }
}

/// `attr` of the tag becomes `want` twips, unless it is that already (a file may give 1134
/// where the page holds 20 mm = 1134.0 twips rounded: equal values are left alone)
fn set_tw(t: String, attr: &str, want: i64) -> String {
    match attr_of(&t, attr).and_then(|v| v.trim().parse::<i64>().ok()) {
        Some(have) if (have - want).abs() <= 1 => t,
        _ => with_attr(&t, attr, &want.to_string()),
    }
}

/// Where a `w:cols` goes when the section has none: before the first element that follows it
/// in the schema (ECMA-376 17.6.17)
fn cols_place(raw: &str) -> usize {
    ["<w:formProt", "<w:vAlign", "<w:noEndnote", "<w:titlePg", "<w:textDirection", "<w:bidi", "<w:rtlGutter",
     "<w:docGrid", "<w:printerSettings", "<w:sectPrChange", "</w:sectPr>"]
        .iter()
        .filter_map(|t| raw.find(t))
        .min()
        .unwrap_or(raw.len())
}

/// The text of the section's `w:sectPr` with the page setup of `pg` written into it. Margins
/// that keep their value, and the attributes that `pg` has no place for, stay as they were.
/// Without a text, a new one is made: `w:header`, `w:footer` and `w:gutter` are written.
pub(crate) fn with_page(raw: Option<&str>, pg: &typeset::PageSetup) -> String {
    let landscape = pg.w_mm > pg.h_mm;
    let mut s = match raw {
        Some(r) if !r.trim().is_empty() => r.trim().to_string(),
        _ => "<w:sectPr></w:sectPr>".to_string(),
    };
    if let Some(i) = s.rfind("/>").filter(|_| s.starts_with("<w:sectPr") && s.ends_with("/>") && !s.contains("</w:sectPr>")) {
        s = format!("{}></w:sectPr>", s[..i].trim_end());
    }
    // pgSz
    let (w, h) = (tw(pg.w_mm), tw(pg.h_mm));
    match tag(&s, "<w:pgSz") {
        Some((a, b)) => {
            let mut t = set_tw(set_tw(s[a..b].to_string(), "w:w", w), "w:h", h);
            let now = attr_of(&t, "w:orient");
            if landscape && now.as_deref() != Some("landscape") {
                t = with_attr(&t, "w:orient", "landscape");
            } else if !landscape && now.as_deref() == Some("landscape") {
                t = without_attr(&t, "w:orient");
            }
            s.replace_range(a..b, &t);
        }
        None => {
            let o = if landscape { " w:orient=\"landscape\"" } else { "" };
            let at = s.find('>').map_or(0, |i| i + 1);
            s.insert_str(at, &format!("<w:pgSz w:w=\"{w}\" w:h=\"{h}\"{o}/>"));
        }
    }
    // pgMar
    let m = [("w:top", pg.top_mm), ("w:right", pg.right_mm), ("w:bottom", pg.bottom_mm), ("w:left", pg.left_mm)];
    match tag(&s, "<w:pgMar") {
        Some((a, b)) => {
            let mut t = s[a..b].to_string();
            for (k, mm) in m {
                // A negative margin of the file (`w:top="-1134"`) is the same distance
                let want = tw(mm);
                let now = attr_of(&t, k).and_then(|v| v.trim().parse::<i64>().ok());
                if now.is_some_and(|v| (v.abs() - want).abs() <= 1) {
                    continue;
                }
                t = with_attr(&t, k, &want.to_string());
            }
            for (k, v) in [("w:header", tw(pg.header_mm)), ("w:footer", tw(pg.footer_mm)), ("w:gutter", 0)] {
                if attr_of(&t, k).is_none() {
                    t = with_attr(&t, k, &v.to_string());
                }
            }
            s.replace_range(a..b, &t);
        }
        None => {
            let at = tag(&s, "<w:pgSz").map_or(0, |(_, b)| b);
            s.insert_str(
                at,
                &format!(
                    "<w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:header=\"{}\" w:footer=\"{}\" w:gutter=\"0\"/>",
                    tw(pg.top_mm), tw(pg.right_mm), tw(pg.bottom_mm), tw(pg.left_mm), tw(pg.header_mm), tw(pg.footer_mm)
                ),
            );
        }
    }
    // cols: only the number of columns is ours
    let n = pg.cols() as i64;
    match tag(&s, "<w:cols") {
        Some((a, b)) => {
            let now = attr_of(&s[a..b], "w:num").and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(1);
            if now != n {
                let mut t = if n == 1 { without_attr(&s[a..b], "w:num") } else { with_attr(&s[a..b], "w:num", &n.to_string()) };
                // Columns of different widths (`w:equalWidth="0"` with `w:col` children) are
                // not kept when the number changes
                if n > 1 && attr_of(&t, "w:space").is_none() {
                    t = with_attr(&t, "w:space", "709");
                }
                if n > 1 && t.ends_with('>') && !t.ends_with("/>") {
                    // an element with children: the widths no longer fit the number
                    let close = s[b..].find("</w:cols>").map(|e| b + e + "</w:cols>".len()).unwrap_or(b);
                    t = format!("{}/>", t[..t.len() - 1].trim_end());
                    let t = without_attr(&t, "w:equalWidth");
                    s.replace_range(a..close, &t);
                } else {
                    s.replace_range(a..b, &t);
                }
            }
        }
        None if n > 1 => {
            // Euro-Office's space between columns, 709 twips
            let at = cols_place(&s);
            s.insert_str(at, &format!("<w:cols w:num=\"{n}\" w:space=\"709\"/>"));
        }
        None => {}
    }
    s
}

/// The section text with the start of the section (`w:type`, ECMA-376 17.6.22) set: `None` is
/// the next page, which is what no `w:type` means
pub(crate) fn with_start_type(raw: &str, start: Option<&str>) -> String {
    let mut s = raw.to_string();
    if let Some((a, b)) = tag(&s, "<w:type") {
        s.replace_range(a..b, "");
    }
    if let Some(v) = start {
        let at = tag(&s, "<w:pgSz")
            .map(|(a, _)| a)
            .or_else(|| s.rfind("</w:sectPr>"))
            .unwrap_or(s.len());
        s.insert_str(at, &format!("<w:type w:val=\"{v}\"/>"));
    }
    s
}

/// Whether the section turns line numbering on (`w:lnNumType`, ECMA-376 17.6.8)
pub(crate) fn has_line_numbers(raw: Option<&str>) -> bool {
    raw.is_some_and(|s| tag(s, "<w:lnNumType").is_some())
}

/// The section text with line numbering on (every line, continuous) or off. The element goes
/// where the schema of `w:sectPr` has it: after `w:pgBorders` and before `w:pgNumType`
pub(crate) fn with_line_numbers(raw: Option<&str>, on: bool) -> String {
    let mut s = match raw {
        Some(r) if r.contains("</w:sectPr>") => r.to_string(),
        _ => "<w:sectPr></w:sectPr>".to_string(),
    };
    if let Some((a, b)) = tag(&s, "<w:lnNumType") {
        s.replace_range(a..b, "");
        // an element with content (it has none in the schema) is not expected
    }
    if on {
        let after = ["<w:pgNumType", "<w:cols", "<w:formProt", "<w:vAlign", "<w:noEndnote", "<w:titlePg",
            "<w:textDirection", "<w:bidi", "<w:rtlGutter", "<w:docGrid", "<w:printerSettings",
            "<w:sectPrChange", "</w:sectPr>"];
        let at = after.iter().filter_map(|t| s.find(t)).min().unwrap_or(s.len());
        s.insert_str(at, r#"<w:lnNumType w:countBy="1" w:restart="continuous"/>"#);
    }
    s
}

#[cfg(test)]
mod line_number_tests {
    use super::*;

    #[test]
    fn line_numbers_go_in_and_out_at_their_place() {
        let raw = r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1" w:right="1" w:bottom="1" w:left="1" w:header="1" w:footer="1" w:gutter="0"/><w:cols w:space="425"/></w:sectPr>"#;
        let on = with_line_numbers(Some(raw), true);
        assert!(has_line_numbers(Some(&on)));
        assert!(on.find("<w:pgMar").unwrap() < on.find("<w:lnNumType").unwrap());
        assert!(on.find("<w:lnNumType").unwrap() < on.find("<w:cols").unwrap());
        assert_eq!(with_line_numbers(Some(&on), false), raw);
        // on twice is one element
        assert_eq!(with_line_numbers(Some(&on), true).matches("lnNumType").count(), 1);
    }
}
