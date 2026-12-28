//! What the XML of a worksheet holds beside its cells

use super::*;

/// What is kept as the file wrote it, the view of the sheet and its AutoFilter. `rest` is the
/// sheet without its cells
pub(super) fn kept(s: &str, rest: &str, sh: &mut Sheet, dxfs: &[book::CondLook], rep: &mut Report) {
    // `phoneticPr` is kept as written (it follows `sheetData` in the schema; the one
    // in a `sheetFormatPr`-less sheet is the first in the body)
    if let Some(a) = s.find("<phoneticPr") {
        let z = element_end(s, a, "phoneticPr");
        sh.phonetic_pr = Some(strip_rev_attrs(&s[a..z]));
    }
    // The extensions of the sheet that nothing here reads (sparklines, slicers). The
    // conditional formats and the data validations of the extension are read above
    if s.trim_end().ends_with("</extLst></worksheet>") {
        if let Some(a) = s.rfind("<extLst>") {
            let mut rest = &s[a + "<extLst>".len()..];
            while let Some(i) = rest.find("<ext ") {
                let z = element_end(rest, i, "ext");
                let el = &rest[i..z];
                if !["{78C0D931-6437-407d-A8EE-F0AAD7539E65}", "{CCE6A557-97BC-4b89-ADB6-D9C93CAAB3DF}"]
                    .iter()
                    .any(|u| el.contains(u))
                {
                    sh.ext_raw.push(strip_rev_attrs(el));
                }
                rest = &rest[z..];
            }
        }
    }
    // `sheetPr` (what the model does not hold), the data consolidation and the
    // selection of the sheet view
    if let Some(a) = s.find("<sheetPr") {
        let end = element_end(s, a, "sheetPr");
        let el = &s[a..end];
        sh.sheet_pr = tag_attrs(el.split('>').next().unwrap_or("").trim_end_matches('/'))
            .into_iter().filter(|(k, _)| k != "xmlns").collect();
        for (tag, out) in [("<outlinePr", &mut sh.outline_pr), ("<pageSetUpPr", &mut sh.page_setup_pr)] {
            if let Some(i) = el.find(tag) {
                let t = &el[i..];
                let t = &t[..t.find('>').unwrap_or(t.len())];
                *out = tag_attrs(t.trim_end_matches('/'));
            }
        }
        sh.page_setup_pr.retain(|(k, _)| k != "fitToPage");
    }
    if let Some(a) = rest.find("<dataConsolidate") {
        let z = element_end(rest, a, "dataConsolidate");
        sh.data_consolidate = Some(strip_rev_attrs(&rest[a..z]));
    }
    if let Some(a) = s.find("<sheetView ") {
        let z = element_end(s, a, "sheetView");
        let el = &s[a..z];
        if let Some(gt) = el.find('>') {
            if !el[..gt].ends_with('/') {
                let mut kept: Vec<String> = Vec::new();
                let inner = &el[gt + 1..];
                for tag in ["pane", "selection"] {
                    let open = format!("<{tag}");
                    let mut from = 0;
                    while let Some(i) = inner[from..].find(&open) {
                        let i = from + i;
                        let e = element_end(inner, i, tag);
                        let t = &inner[i..e];
                        // A frozen pane is rebuilt from the model
                        if !(tag == "pane" && (t.contains(r#"state="frozen""#) || t.contains(r#"state="frozenSplit""#))) {
                            kept.push(strip_rev_attrs(t));
                        }
                        from = e;
                    }
                }
                sh.view_children = (sh.freeze, kept);
            }
        }
    }
    // The `ignoredErrors` element is kept as written
    if let Some(a) = rest.find("<ignoredErrors") {
        if let Some(z) = rest[a..].find("</ignoredErrors>") {
            sh.ignored_errors = Some(strip_rev_attrs(&rest[a..a + z + "</ignoredErrors>".len()]));
        }
    }
    // The sheet's AutoFilter: its criteria and the last sort. The rows it hides move from
    // `row_hidden` to `filter_hidden`, which the screen works out again from the criteria
    if rest.contains("<autoFilter") {
        let f = parse_auto_filter(rest, dxfs, &|c| visible_filter_values(sh, c, None), rep);
        if let Some(f) = f {
            take_filter_rows(sh, &f);
            sh.filter = Some(f);
        }
    }
}

/// The data validation rules
pub(super) fn validations(s: &str, sh: &mut Sheet) {
    // Data validation. Every rule is kept whole: type, operator, both
    // formulas and the messages, also for types this does not check.
    // Rules in the x14 extension (extLst) have the same shape, but give
    // their range as an xm:sqref child instead of an attribute; Excel
    // writes them there when a formula points to another sheet, and
    // ONLYOFFICE writes every rule there
    {
        let mut r = Reader::from_str(s);
        let mut buf = Vec::new();
        // The formulas are children, so the rule is gathered until its end
        let mut dv: Option<book::Validation> = None;
        let mut dv_sq = String::new();
        let mut dv_x: Vec<(String, String)> = Vec::new();
        let mut in_f: u8 = 0; // 1 = formula1, 2 = formula2, 3 = sqref
        let read_attrs = |e: &quick_xml::events::BytesStart| -> (book::Validation, String, Vec<(String, String)>) {
            let a = |k: &str| attr(e, k).unwrap_or_default();
            let input = {
                let (t, b) = (a("promptTitle"), a("prompt"));
                (!t.is_empty() || !b.is_empty()).then_some((t, b))
            };
            let error = {
                let (t, b) = (a("errorTitle"), a("error"));
                let style = attr(e, "errorStyle").unwrap_or_else(|| "stop".into());
                (!t.is_empty() || !b.is_empty()).then_some((style, t, b))
            };
            (
                book::Validation {
                    range: (Pos::new(0, 0), Pos::new(0, 0)),
                    formula: String::new(),
                    kind: a("type"),
                    op: a("operator"),
                    formula2: String::new(),
                    input_msg: input,
                    error_msg: error,
                    allow_blank: attr(e, "allowBlank").as_deref() != Some("0"),
                    hide_arrow: attr(e, "showDropDown").as_deref() == Some("1"),
                },
                a("sqref"),
                ["imeMode", "showInputMessage", "showErrorMessage"]
                    .iter()
                    .filter_map(|k| attr(e, k).map(|v| (k.to_string(), v)))
                    .collect(),
            )
        };
        let push = |sh: &mut book::Sheet, v: book::Validation, sq: &str, extra: &[(String, String)]| {
            // sqref can hold several ranges, separated by spaces. The formulas are written
            // for the first cell of them all (LibreOffice: ScRangeList::GetTopLeftCorner)
            let ranges: Vec<(Pos, Pos)> = sq
                .split_whitespace()
                .filter_map(|part| match part.split_once(':') {
                    Some((a, b)) => Pos::parse(a).zip(Pos::parse(b)),
                    None => Pos::parse(part).map(|p| (p, p)),
                })
                .collect();
            let base = ranges.iter().map(|r| r.0).min_by_key(|p| (p.col, p.row)).unwrap_or_default();
            let v = book::Validation { range: (base, base), ..v };
            {
                for range in ranges {
                    let v = v.at(range);
                    if !extra.is_empty() {
                        sh.dv_extra.insert(range, extra.to_vec());
                    }
                    sh.validations.push(v);
                }
            }
        };
        loop {
            match r.read_event_into(&mut buf) {
                Ok(Event::Eof) | Err(_) => break,
                Ok(Event::Start(e)) if local(e.name().as_ref()) == b"dataValidations" => {
                    sh.dv_window = ["xWindow", "yWindow"]
                        .iter()
                        .filter_map(|k| attr(&e, k).map(|v| (k.to_string(), v)))
                        .collect();
                }
                Ok(Event::Start(e)) if local(e.name().as_ref()) == b"dataValidation" => {
                    let (v, sq, x) = read_attrs(&e);
                    dv = Some(v);
                    dv_sq = sq;
                    dv_x = x;
                }
                // An empty element is a rule without formulas (only
                // messages, say); it is kept too
                Ok(Event::Empty(e)) if local(e.name().as_ref()) == b"dataValidation" => {
                    let (v, sq, x) = read_attrs(&e);
                    push(sh, v, &sq, &x);
                }
                Ok(Event::Start(e)) if local(e.name().as_ref()) == b"formula1" => in_f = 1,
                Ok(Event::Start(e)) if local(e.name().as_ref()) == b"formula2" => in_f = 2,
                Ok(Event::Start(e)) if dv.is_some() && local(e.name().as_ref()) == b"sqref" => in_f = 3,
                Ok(Event::Text(t)) if in_f > 0 => {
                    let s = t.unescape().unwrap_or_default();
                    if let Some(v) = &mut dv {
                        match in_f {
                            1 => v.formula.push_str(&s),
                            2 => v.formula2.push_str(&s),
                            _ => dv_sq.push_str(&s),
                        }
                    }
                }
                Ok(Event::End(e)) => match local(e.name().as_ref()) {
                    b"formula1" | b"formula2" | b"sqref" => in_f = 0,
                    b"dataValidation" => {
                        if let Some(mut v) = dv.take() {
                            v.formula = v.formula.trim().to_string();
                            v.formula2 = v.formula2.trim().to_string();
                            push(sh, v, &dv_sq, &dv_x);
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
            buf.clear();
        }
    }
}

/// The scenarios
pub(super) fn scenarios(s: &str, sh: &mut Sheet) {
    // シナリオ(入力セルの組に名前を付けたもの)。名前・覚え書き・
    // 入力セルの位置と値をそのまま持つ
    {
        let mut r = Reader::from_str(s);
        let mut buf = Vec::new();
        let mut cur: Option<book::Scenario> = None;
        loop {
            match r.read_event_into(&mut buf) {
                Ok(Event::Eof) | Err(_) => break,
                Ok(Event::Start(e)) if local(e.name().as_ref()) == b"scenario" => {
                    cur = Some(book::Scenario {
                        name: attr(&e, "name").unwrap_or_default(),
                        cells: Vec::new(),
                        comment: attr(&e, "comment").unwrap_or_default(),
                    });
                }
                Ok(Event::Start(e)) | Ok(Event::Empty(e))
                    if local(e.name().as_ref()) == b"inputCells" =>
                {
                    if let (Some(sc), Some(p)) =
                        (cur.as_mut(), attr(&e, "r").and_then(|v| Pos::parse(&v)))
                    {
                        sc.cells.push((p, attr(&e, "val").unwrap_or_default()));
                    }
                }
                Ok(Event::End(e)) if local(e.name().as_ref()) == b"scenario" => {
                    if let Some(sc) = cur.take() {
                        if !sc.name.is_empty() {
                            sh.scenarios.push(sc);
                        }
                    }
                }
                _ => {}
            }
            buf.clear();
        }
    }
}

/// The hyperlinks
pub(super) fn links(s: &str, rels: &[Rel], sh: &mut Sheet, rep: &mut Report) {
    // ハイパーリンク。r:id の付いた外部URLだけ理解し、文書内の場所は報告
    {
        let mut r = Reader::from_str(s);
        let mut buf = Vec::new();
        loop {
            match r.read_event_into(&mut buf) {
                Ok(Event::Eof) | Err(_) => break,
                Ok(Event::Start(e)) | Ok(Event::Empty(e))
                    if local(e.name().as_ref()) == b"hyperlink" =>
                {
                    // `ref` can be a range; the link is on each cell of it (up to 2000)
                    let cells: Vec<Pos> = match attr(&e, "ref") {
                        Some(v) => match v.split_once(':') {
                            Some((a, b)) => match (Pos::parse(a), Pos::parse(b)) {
                                (Some(a), Some(b)) if (b.row.saturating_sub(a.row) + 1) as u64 * (b.col.saturating_sub(a.col) + 1) as u64 <= 2000 => (a.row..=b.row)
                                    .flat_map(|r| (a.col..=b.col).map(move |c| Pos::new(r, c)))
                                    .collect(),
                                (Some(a), _) => vec![a],
                                _ => Vec::new(),
                            },
                            None => Pos::parse(&v).into_iter().collect(),
                        },
                        None => Vec::new(),
                    };
                    let rid = attr(&e, "id");
                    let disp = attr_un(&e, "display").filter(|t| !t.is_empty());
                    let tip = attr_un(&e, "tooltip").filter(|t| !t.is_empty());
                    for p in &cells {
                        if let Some(t) = &disp {
                            sh.link_display.insert(*p, t.clone());
                        }
                        if let Some(t) = &tip {
                            sh.link_tips.insert(*p, t.clone());
                        }
                    }
                    let target = match (&rid, attr_un(&e, "location")) {
                        (Some(rid), _) => rels
                            .iter()
                            .find(|(id, ty, _, ext)| id == rid && ty.ends_with("/hyperlink") && *ext)
                            .map(|(_, _, t, _)| t.clone()),
                        // id が無く location だけ=帳面の中の場所。# 付きで持つ
                        (None, Some(l)) => Some(format!("#{l}")),
                        _ => None,
                    };
                    match (cells.is_empty(), target) {
                        (false, Some(t)) => {
                            for p in cells {
                                sh.links.insert(p, t.clone());
                            }
                        }
                        _ => rep.note("ハイパーリンク(読めない形)"),
                    }
                }
                _ => {}
            }
            buf.clear();
        }
    }
}
