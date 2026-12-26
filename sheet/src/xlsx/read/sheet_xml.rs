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

/// The conditional formats: the comparisons and the other kinds the model holds; the rest is kept
/// as written
pub(super) fn conditional(s: &str, sh: &mut Sheet, dxfs: &[book::CondLook], rep: &mut Report) {
        // cfRule の頭を読む(種類ごと。第1版 2026-08-07 で拡張)。
        // 読めない種類は今までどおり報告して落とす
        fn parse_cf_start(
            e: &quick_xml::events::BytesStart,
            rule: &mut Option<(String, Option<usize>)>,
            formula: &mut String,
            rep: &mut Report,
        ) {
            let ty = attr(e, "type").unwrap_or_default();
            let dxf: Option<usize> = attr(e, "dxfId").and_then(|v| v.parse().ok());
            *rule = match ty.as_str() {
                "cellIs" => Some((attr(e, "operator").unwrap_or_default(), dxf)),
                "containsText" => {
                    Some((format!("text:{}", attr(e, "text").unwrap_or_default()), dxf))
                }
                "duplicateValues" => Some(("dup".into(), dxf)),
                "uniqueValues" => Some(("uniq".into(), dxf)),
                "top10" => {
                    let n = attr(e, "rank")
                        .and_then(|v| v.parse::<u32>().ok())
                        .unwrap_or(10);
                    let bottom = attr(e, "bottom").as_deref() == Some("1");
                    let head = if attr(e, "percent").as_deref() == Some("1") { "toppct" } else { "top" };
                    Some((format!("{head}:{n}:{}", bottom as u8), dxf))
                }
                "aboveAverage" => {
                    let below = attr(e, "aboveAverage").as_deref() == Some("0");
                    let equal = attr(e, "equalAverage").as_deref() == Some("1");
                    let std: u32 = attr(e, "stdDev").and_then(|v| v.parse().ok()).unwrap_or(0);
                    if equal || std > 0 {
                        Some((format!("avgex:{}:{}:{}", below as u8, equal as u8, std.min(3)), dxf))
                    } else {
                        Some((format!("avg:{}", below as u8), dxf))
                    }
                }
                "beginsWith" => Some((format!("more:begins:{}", attr_un(e, "text").unwrap_or_default()), dxf)),
                "endsWith" => Some((format!("more:ends:{}", attr_un(e, "text").unwrap_or_default()), dxf)),
                "notContainsText" => Some((format!("more:notcontains:{}", attr_un(e, "text").unwrap_or_default()), dxf)),
                "containsBlanks" => Some(("more:blanks:1".into(), dxf)),
                "notContainsBlanks" => Some(("more:blanks:0".into(), dxf)),
                "containsErrors" => Some(("more:errors:1".into(), dxf)),
                "notContainsErrors" => Some(("more:errors:0".into(), dxf)),
                "timePeriod" => attr(e, "timePeriod")
                    .and_then(|v| book::CondPeriod::from_xlsx(&v))
                    .map(|p| (format!("more:period:{}", p.as_xlsx()), dxf)),
                "dataBar" => Some(("bar".into(), dxf)),
                "colorScale" => Some(("scale".into(), dxf)),
                "iconSet" => Some(("icons".into(), dxf)),
                // 数式で指定。中身は <formula> の子にある(finish_cf で取る)
                "expression" => Some(("expr".into(), dxf)),
                _ => None,
            };
            let _ = rep;
            formula.clear();
        }

        // The points (`cfvo`) of a bar or a scale, kept when they are not the defaults
        fn graded(k: book::CondKind, cf_vos: &[(String, String, bool)]) -> book::CondKind {
            let vos: Option<Vec<book::CondVo>> = cf_vos
                .iter()
                .map(|(t, v, gte)| {
                    let kind = book::CondVoKind::from_xlsx(t)?;
                    let val = if matches!(kind, book::CondVoKind::Min | book::CondVoKind::Max) { String::new() } else { v.clone() };
                    Some(book::CondVo { kind, val, gte: *gte })
                })
                .collect();
            match vos {
                Some(v) => k.with_vos(v),
                None => k,
            }
        }

        // 1本の cfRule を確定して sh に積む(<cfRule …/> の自己閉じは
        // End が来ない — Empty のその場でもここを通す)
        #[allow(clippy::too_many_arguments)]
        fn finish_cf(
            sh: &mut Sheet,
            sqref: &[(Pos, Pos)],
            taken: Option<(String, Option<usize>)>,
            formula: &str,
            dxfs: &[book::CondLook],
            cf_colors: &[String],
            icon_name: Option<&str>,
            cf_vos: &[(String, String, bool)],
            raw: Option<(&str, &str)>,
        ) {
            // A rule that cannot be held is kept as the file wrote it (`raw`: the `sqref`
            // text and the `cfRule` element), unless it is a rule of the extension
            let keep_raw = |sh: &mut Sheet| {
                if let (Some((sq, rule)), false) = (raw, sqref.is_empty()) {
                    sh.cond_raw.push(strip_rev_attrs(&format!("<conditionalFormatting sqref=\"{sq}\">{rule}</conditionalFormatting>")));
                }
            };
            if taken.is_none() {
                keep_raw(sh);
            }
            if let (false, Some((tag, dxf))) = (sqref.is_empty(), taken) {
                use book::CondKind;
                // formula は 1〜2 本(between は改行区切りで貯まる)
                let nums: Vec<f64> = formula
                    .split('\u{1f}')
                    .filter_map(|t| t.trim().parse::<f64>().ok())
                    .collect();
                let kind: Option<CondKind> = if let Some(t) = tag.strip_prefix("text:") {
                    Some(CondKind::Text(t.to_string()))
                } else if tag == "dup" {
                    Some(CondKind::Dup(false))
                } else if tag == "uniq" {
                    Some(CondKind::Dup(true))
                } else if let Some(rest) = tag.strip_prefix("top:") {
                    let mut it = rest.split(':');
                    let n = it.next().and_then(|v| v.parse().ok()).unwrap_or(10);
                    let bottom = it.next() == Some("1");
                    Some(CondKind::Top(n, bottom))
                } else if let Some(rest) = tag.strip_prefix("toppct:") {
                    let mut it = rest.split(':');
                    let n = it.next().and_then(|v| v.parse().ok()).unwrap_or(10);
                    Some(CondKind::More(book::CondMore::TopPercent(n, it.next() == Some("1"))))
                } else if let Some(rest) = tag.strip_prefix("avgex:") {
                    let w: Vec<&str> = rest.split(':').collect();
                    Some(CondKind::More(book::CondMore::AvgEx {
                        below: w.first() == Some(&"1"),
                        equal: w.get(1) == Some(&"1"),
                        std: w.get(2).and_then(|v| v.parse().ok()).unwrap_or(0),
                    }))
                } else if let Some(rest) = tag.strip_prefix("more:") {
                    use book::CondMore as M;
                    let (k, arg) = rest.split_once(':').unwrap_or((rest, ""));
                    match k {
                        "begins" => Some(CondKind::More(M::Begins(arg.to_string()))),
                        "ends" => Some(CondKind::More(M::Ends(arg.to_string()))),
                        "notcontains" => Some(CondKind::More(M::NotContains(arg.to_string()))),
                        "blanks" => Some(CondKind::More(M::Blanks(arg == "1"))),
                        "errors" => Some(CondKind::More(M::Errors(arg == "1"))),
                        _ => book::CondPeriod::from_xlsx(arg).map(|p| CondKind::More(M::Period(p))),
                    }
                } else if let Some(rest) = tag.strip_prefix("avg:") {
                    Some(CondKind::Avg(rest == "1"))
                } else if tag == "bar" {
                    let k = CondKind::Bar(
                        cf_colors.first().cloned().unwrap_or_else(|| "638EC6".into()),
                    );
                    Some(graded(k, cf_vos))
                } else if tag == "scale" {
                    match cf_colors {
                        [lo, hi] => Some(graded(CondKind::Scale(lo.clone(), None, hi.clone()), cf_vos)),
                        [lo, m, hi] => Some(graded(
                            CondKind::Scale(lo.clone(), Some(m.clone()), hi.clone()),
                            cf_vos,
                        )),
                        _ => None,
                    }
                } else if tag == "icons" {
                    // The points of the file are kept, so that a save does not change them
                    Some(graded(CondKind::Icons(icon_name.unwrap_or("3TrafficLights1").to_string()), cf_vos))
                } else if tag == "expr" {
                    // 数式で指定。<formula> は1本(2本目以降は Excel も見ない)。
                    // 式は範囲の左上を錨にした原文のまま貯める
                    match formula.split('\u{1f}').next().map(str::trim) {
                        Some(f) if !f.is_empty() => Some(CondKind::Formula(f.to_string())),
                        _ => None,
                    }
                } else {
                    match (book::CondOp::from_xlsx(&tag), nums.as_slice()) {
                        (Some(op), [v, ..]) => Some(CondKind::Cmp(op, *v)),
                        (None, [lo, hi]) if tag == "between" => {
                            Some(CondKind::Between(*lo, *hi, false))
                        }
                        (None, [lo, hi]) if tag == "notBetween" => {
                            Some(CondKind::Between(*lo, *hi, true))
                        }
                        // The operand is no plain number: a text or a reference
                        (Some(op), []) => formula
                            .split('\u{1f}')
                            .next()
                            .map(str::trim)
                            .filter(|f| !f.is_empty())
                            .map(|f| CondKind::Cell(op, f.to_string())),
                        _ => None,
                    }
                };
                match kind {
                    Some(kind) => {
                        let mut look = dxf
                            .and_then(|i| dxfs.get(i).cloned())
                            .unwrap_or_default();
                        look.src_dxf = dxf.filter(|&i| i < dxfs.len());
                        // One rule for each range of the `sqref`
                        for &range in sqref {
                            sh.cond.push(book::CondRule { range, kind: kind.clone(), look: look.clone() });
                        }
                    }
                    None => keep_raw(sh),
                }
            }
                        
        }
    // 条件付き書式。cellIs(値との比較)だけ理解し、他は報告
    {
        let mut r = Reader::from_str(s);
        let mut buf = Vec::new();
        let mut sqref: Vec<(Pos, Pos)> = Vec::new();
        // The `sqref` text, the start of the `cfRule` element being read and the
        // `x14:conditionalFormatting` being read (to keep what the model does not hold)
        let mut sq_raw = String::new();
        let mut rule_at: usize = 0;
        let mut x14_cf_at: Option<usize> = None;
        // The rule ids of that element, and whether all its rules went into the model
        let mut x14_cf_ids: Vec<String> = Vec::new();
        let mut x14_cf_used = true;
        let mut rule: Option<(String, Option<usize>)> = None; // (operator, dxfId)
        let mut in_formula = false;
        let mut formula = String::new();
        // バー/スケール/アイコンの中身(cfRule の子から拾う)
        let mut cf_colors: Vec<String> = Vec::new();
        let mut icon_name: Option<String> = None;
        let mut cf_vos: Vec<(String, String, bool)> = Vec::new();
        // The options of a bar or an icon set (showValue, reverse, the lengths of a bar) and
        // the Excel 2010 extension: a rule names its `x14:cfRule` by a GUID, and the extension
        // comes later in the sheet (ECMA-376 18.3.1.28, 18.3.1.49; MS-XLSX x14 data bar)
        let mut cf_opts = book::CondOpts::default();
        let mut cf_x14id = String::new();
        let mut in_x14id = false;
        let mut x14_ids: std::collections::HashMap<String, (usize, usize)> = Default::default();
        // (id, type) of the `x14:cfRule` being read, and what its children say
        let mut x14_rule: Option<(String, String)> = None;
        let mut x14_bar = book::BarExt::default();
        let mut x14_lens: (Option<u32>, Option<u32>) = (None, None);
        let is_x14 = |e: &quick_xml::events::BytesStart| e.name().as_ref().starts_with(b"x14:");
        let flag = |e: &quick_xml::events::BytesStart, k: &str, default: bool| -> bool {
            match attr(e, k).as_deref() {
                Some("1") | Some("true") => true,
                Some("0") | Some("false") => false,
                _ => default,
            }
        };
        let rgb_of = |e: &quick_xml::events::BytesStart| -> Option<String> {
            let v = attr(e, "rgb")?;
            Some(if v.len() == 8 { v[2..].to_string() } else { v })
        };
        loop {
            let at = r.buffer_position() as usize;
            match r.read_event_into(&mut buf) {
                Ok(Event::Eof) | Err(_) => break,
                Ok(Event::Start(e)) | Ok(Event::Empty(e))
                    if e.name().as_ref() == b"x14:conditionalFormatting" =>
                {
                    x14_cf_at = Some(at);
                    x14_cf_ids.clear();
                    x14_cf_used = true;
                    sqref.clear();
                }
                Ok(Event::Start(e)) | Ok(Event::Empty(e))
                    if local(e.name().as_ref()) == b"conditionalFormatting" =>
                {
                    sq_raw = attr(&e, "sqref").unwrap_or_default();
                    // Every range of the `sqref` (ECMA-376 18.3.1.18: a list of ranges)
                    sqref = sq_raw
                        .split_whitespace()
                        .filter_map(|v| match v.split_once(':') {
                            Some((a, b)) => Some((Pos::parse(a)?, Pos::parse(b)?)),
                            None => {
                                let p = Pos::parse(v)?;
                                Some((p, p))
                            }
                        })
                        .collect();
                }
                Ok(Event::Empty(e)) if local(e.name().as_ref()) == b"cfRule" => {
                    parse_cf_start(&e, &mut rule, &mut formula, rep);
                    cf_colors.clear();
                    cf_vos.clear();
                    icon_name = None;
                    cf_opts = book::CondOpts::default();
                    cf_opts.stop = flag(&e, "stopIfTrue", false);
                    cf_x14id.clear();
                    // 自己閉じは End が来ない — その場で確定
                    let before = sh.cond.len();
                    let text = &s[at..r.buffer_position() as usize];
                    finish_cf(sh, &sqref, rule.take(), &formula, dxfs,
                        &cf_colors, icon_name.as_deref(), &cf_vos, Some((&sq_raw, text)));
                    for rl in &mut sh.cond[before..] {
                        rl.look.opts = cf_opts.clone();
                    }
                }
                Ok(Event::Start(e)) if local(e.name().as_ref()) == b"cfRule" => {
                    parse_cf_start(&e, &mut rule, &mut formula, rep);
                    rule_at = at;
                    cf_colors.clear();
                    cf_vos.clear();
                    icon_name = None;
                    cf_opts = book::CondOpts::default();
                    cf_opts.stop = flag(&e, "stopIfTrue", false);
                    cf_x14id.clear();
                    if is_x14(&e) {
                        x14_rule = Some((attr(&e, "id").unwrap_or_default(), attr(&e, "type").unwrap_or_default()));
                        x14_bar = book::BarExt::default();
                        x14_lens = (None, None);
                    }
                }
                // The GUID that links a rule to its extension
                Ok(Event::Start(e)) if rule.is_some() && e.name().as_ref() == b"x14:id" => {
                    in_x14id = true;
                    cf_x14id.clear();
                }
                Ok(Event::Text(t)) if in_x14id => {
                    cf_x14id.push_str(t.unescape().unwrap_or_default().trim());
                }
                // The options of a bar and of an icon set
                Ok(Event::Start(e)) | Ok(Event::Empty(e))
                    if rule.is_some() && !is_x14(&e) && local(e.name().as_ref()) == b"dataBar" =>
                {
                    cf_opts.min_len = attr(&e, "minLength").and_then(|v| v.parse().ok());
                    cf_opts.max_len = attr(&e, "maxLength").and_then(|v| v.parse().ok());
                    cf_opts.hide_value = !flag(&e, "showValue", true);
                }
                Ok(Event::Start(e)) | Ok(Event::Empty(e))
                    if x14_rule.is_some() && e.name().as_ref() == b"x14:dataBar" =>
                {
                    x14_lens = (
                        Some(attr(&e, "minLength").and_then(|v| v.parse().ok()).unwrap_or(0)),
                        Some(attr(&e, "maxLength").and_then(|v| v.parse().ok()).unwrap_or(100)),
                    );
                    x14_bar.solid = !flag(&e, "gradient", true);
                    x14_bar.border = flag(&e, "border", false);
                    x14_bar.neg_same_fill = flag(&e, "negativeBarColorSameAsPositive", false);
                    x14_bar.neg_border_own = !flag(&e, "negativeBarBorderColorSameAsPositive", true);
                    x14_bar.axis = attr(&e, "axisPosition").filter(|v| v == "middle" || v == "none");
                    x14_bar.direction = attr(&e, "direction").filter(|v| v == "leftToRight" || v == "rightToLeft");
                }
                Ok(Event::Start(e)) | Ok(Event::Empty(e)) if x14_rule.is_some() && is_x14(&e) => {
                    match e.name().as_ref() {
                        b"x14:borderColor" => x14_bar.border_color = rgb_of(&e),
                        b"x14:negativeFillColor" => x14_bar.neg_fill = rgb_of(&e),
                        b"x14:negativeBorderColor" => x14_bar.neg_border_color = rgb_of(&e),
                        b"x14:axisColor" => x14_bar.axis_color = rgb_of(&e),
                        // Icons of one's own choice for an icon set: not kept
                        _ => {}
                    }
                }
                Ok(Event::Start(e)) | Ok(Event::Empty(e))
                    if rule.is_some() && local(e.name().as_ref()) == b"cfvo" =>
                {
                    cf_vos.push((attr(&e, "type").unwrap_or_default(), attr(&e, "val").unwrap_or_default(), attr(&e, "gte").as_deref() != Some("0")));
                }
                // cfRule の子: <color rgb>(バー/スケール)と <iconSet iconSet=…>
                Ok(Event::Start(e)) | Ok(Event::Empty(e))
                    if rule.is_some() && local(e.name().as_ref()) == b"color" =>
                {
                    if let Some(rgb) = attr(&e, "rgb") {
                        // 頭の FF(不透明)は1回だけ剥がす — trim_start_matches は
                        // 繰り返し剥がすので FFFFEB84(黄)が EB84 に化ける
                        let c = if rgb.len() == 8 { rgb[2..].to_string() } else { rgb };
                        cf_colors.push(c);
                    } else if let Some(t) = attr(&e, "theme") {
                        // A theme colour is resolved when the theme is known (`resolve_theme_colours`)
                        cf_colors.push(format!("theme:{t}:{}", attr(&e, "tint").unwrap_or_default()));
                    }
                }
                Ok(Event::Start(e)) | Ok(Event::Empty(e))
                    if rule.is_some() && local(e.name().as_ref()) == b"iconSet" =>
                {
                    icon_name = attr(&e, "iconSet").or(Some("3TrafficLights1".into()));
                    if !is_x14(&e) {
                        cf_opts.hide_value = !flag(&e, "showValue", true);
                        cf_opts.reverse = flag(&e, "reverse", false);
                        cf_opts.not_percent = !flag(&e, "percent", true);
                    }
                }
                Ok(Event::Start(e)) if local(e.name().as_ref()) == b"formula" => {
                    in_formula = true;
                }
                Ok(Event::Text(t)) if in_formula => {
                    formula.push_str(&t.unescape().unwrap_or_default());
                }
                Ok(Event::End(e)) => match local(e.name().as_ref()) {
                    b"formula" => {
                        in_formula = false;
                        formula.push('\u{1f}'); // 2本目との区切り(between)
                    }
                    b"id" if in_x14id => in_x14id = false,
                    b"cfRule" => {
                        let before = sh.cond.len();
                        let text = &s[rule_at..r.buffer_position() as usize];
                        let is_ext = x14_rule.is_some();
                        finish_cf(sh, &sqref, rule.take(), &formula, dxfs,
                            &cf_colors, icon_name.as_deref(), &cf_vos,
                            if is_ext { None } else { Some((&sq_raw, text)) });
                        if let Some((id, ty)) = x14_rule.take() {
                            x14_cf_ids.push(id.clone());
                            // The extension of a bar: its fields go to the rules it was named by
                            match x14_ids.get(&id).copied() {
                                Some((a, z)) if ty == "dataBar" => {
                                    for rl in &mut sh.cond[a..z] {
                                        rl.look.opts.min_len = x14_lens.0;
                                        rl.look.opts.max_len = x14_lens.1;
                                        rl.look.opts.bar = Some(Box::new(x14_bar.clone()));
                                    }
                                }
                                // Any other extension (an icon set of one's own icons, a
                                // rule of formulas) is kept as written, named by the rule
                                Some((a, z)) => {
                                    for rl in &mut sh.cond[a..z] {
                                        rl.look.opts.x14_id = Some(id.clone());
                                    }
                                    x14_cf_used = false;
                                }
                                None => x14_cf_used = false,
                            }
                        } else {
                            for rl in &mut sh.cond[before..] {
                                rl.look.opts = cf_opts.clone();
                            }
                            if !cf_x14id.is_empty() && sh.cond.len() > before {
                                x14_ids.insert(cf_x14id.clone(), (before, sh.cond.len()));
                            }
                        }
                    }
                    b"conditionalFormatting" if x14_cf_at.is_some() => {
                        // The end of an `x14:conditionalFormatting` (it has no `sqref`
                        // attribute). What the model holds is written again from the model
                        let from = x14_cf_at.take().unwrap_or(0);
                        if !x14_cf_used {
                            let text = strip_rev_attrs(&s[from..r.buffer_position() as usize]);
                            // Named by a rule of the model, or on its own
                            let link = x14_cf_ids.iter().find(|i| {
                                sh.cond.iter().any(|c| c.look.opts.x14_id.as_deref() == Some(i.as_str()))
                            });
                            sh.cond_x14_raw.push((link.cloned(), text));
                        }
                    }
                    b"conditionalFormatting" => sqref.clear(),
                    _ => {}
                },
                _ => {}
            }
            buf.clear();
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
