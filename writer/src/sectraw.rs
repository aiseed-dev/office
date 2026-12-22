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
/// The element `open`..`close` (or the self-closing one) at its first place in `s`
fn tag_block(s: &str, open: &str, close: &str) -> Option<(usize, usize)> {
    let (a, b) = tag(s, open)?;
    if s[a..b].ends_with("/>") {
        return Some((a, b));
    }
    let e = s[b..].find(close)? + b + close.len();
    Some((a, e))
}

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
    set_line_num(&mut s, &pg.line_num);
    // cols: the number, the space, the line and the widths are ours. An element that says
    // what `pg` says stays as the file wrote it
    let want = pg.cols_xml();
    match tag_block(&s, "<w:cols", "</w:cols>") {
        Some((a, b)) => {
            let (n, spec) = typeset::PageSetup::columns_of(&s[a..b]);
            let now = typeset::PageSetup { columns: n, col_spec: spec, ..*pg };
            // One column keeps the space the element had (a file made by Word has one)
            let want = if pg.cols() <= 1 {
                let one = typeset::ColumnSpec { gap_mm: spec.gap_mm, sep: pg.col_spec.sep, ..typeset::ColumnSpec::NONE };
                typeset::PageSetup { columns: 1, col_spec: one, ..*pg }.cols_xml()
            } else {
                want
            };
            if now.cols_xml() != want {
                s.replace_range(a..b, &want);
            }
        }
        None if !want.is_empty() => {
            let at = cols_place(&s);
            s.insert_str(at, &want);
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

/// The section text with the element `w:lnNumType` (ECMA-376 17.6.8) as `want` says (empty:
/// none). The element goes where the schema of `w:sectPr` has it: after `w:pgBorders` and
/// before `w:pgNumType`. An element that says what `want` says stays as it is
fn set_line_num(s: &mut String, want: &typeset::LineNum) {
    match tag(s, "<w:lnNumType") {
        Some((a, b)) => {
            if typeset::LineNum::of(&s[a..b]) != *want {
                s.replace_range(a..b, &want.xml());
            }
        }
        None if want.count_by > 0 => {
            let after = ["<w:pgNumType", "<w:cols", "<w:formProt", "<w:vAlign", "<w:noEndnote", "<w:titlePg",
                "<w:textDirection", "<w:bidi", "<w:rtlGutter", "<w:docGrid", "<w:printerSettings",
                "<w:sectPrChange", "</w:sectPr>"];
            let at = after.iter().filter_map(|t| s.find(t)).min().unwrap_or(s.len());
            s.insert_str(at, &want.xml());
        }
        None => {}
    }
}

#[cfg(test)]
mod line_number_tests {
    use super::*;

    #[test]
    fn line_numbers_go_in_and_out_at_their_place() {
        let raw = r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1" w:right="1" w:bottom="1" w:left="1" w:header="1" w:footer="1" w:gutter="0"/><w:cols w:space="425"/></w:sectPr>"#;
        let ln = typeset::LineNum { count_by: 5, start: 2, distance_mm: 0.0, restart: 1 };
        let pg = typeset::PageSetup { w_mm: 210.0, h_mm: 297.0, line_num: ln, ..Default::default() };
        let on = with_page(Some(raw), &pg);
        assert!(on.contains(r#"<w:lnNumType w:countBy="5" w:start="2" w:restart="newSection"/>"#), "{on}");
        assert!(on.find("<w:pgMar").unwrap() < on.find("<w:lnNumType").unwrap());
        assert!(on.find("<w:lnNumType").unwrap() < on.find("<w:cols").unwrap());
        // An element that says the same stays byte for byte; one more press is one element
        assert_eq!(with_page(Some(&on), &pg), on);
        // Off takes it out again
        let off = with_page(Some(&on), &typeset::PageSetup { line_num: typeset::LineNum::NONE, ..pg });
        assert!(!off.contains("lnNumType"), "{off}");
        // The attributes of the file that the setup does not change stay as they are
        let file = r#"<w:sectPr><w:lnNumType w:countBy="1" w:distance="360"/><w:pgSz w:w="11906" w:h="16838"/></w:sectPr>"#;
        let same = typeset::PageSetup { w_mm: 210.0, h_mm: 297.0, line_num: typeset::LineNum::of(file), ..Default::default() };
        assert!(with_page(Some(file), &same).contains(r#"<w:lnNumType w:countBy="1" w:distance="360"/>"#));
    }
}
