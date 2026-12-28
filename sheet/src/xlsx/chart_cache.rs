//! The charts read from a file follow the cells they read from.
//!
//! A chart part names the cell ranges of its series (`c:f`, ECMA-376 21.2.2.65) and keeps the
//! values it was saved with in a cache (`c:numCache` 21.2.2.120, `c:strCache` 21.2.2.199).
//! The app draws the chart from the cells ([`refresh_read_charts`]) and a save brings the
//! cache of every carried chart part up to date ([`patch_caches`]), so a change of a value is
//! on the screen at once and in the file that is written.

use book::{Book, Pos, Sheet, Value};

/// `Sheet1!$B$2:$B$6` or `'My sheet'!B2` → the sheet name and the corners
fn parse_range(f: &str) -> Option<(String, Pos, Pos)> {
    let f = f.trim().trim_start_matches('=');
    let bang = f.rfind('!')?;
    let (sheet, cells) = (&f[..bang], &f[bang + 1..]);
    let sheet = match sheet.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        Some(q) => q.replace("''", "'"),
        None => sheet.to_string(),
    };
    // A name with `[` is a range of another workbook
    if sheet.contains('[') || cells.contains(',') || cells.contains(' ') {
        return None;
    }
    let (a, b) = match cells.split_once(':') {
        Some((a, b)) => (Pos::parse(a)?, Pos::parse(b)?),
        None => {
            let p = Pos::parse(cells)?;
            (p, p)
        }
    };
    let (r0, r1) = (a.row.min(b.row), a.row.max(b.row));
    let (c0, c1) = (a.col.min(b.col), a.col.max(b.col));
    Some((sheet, Pos::new(r0, c0), Pos::new(r1, c1)))
}

fn sheet_named<'a>(book: &'a Book, name: &str) -> Option<&'a Sheet> {
    book.sheets.iter().find(|s| s.name.eq_ignore_ascii_case(name))
}

/// The values of the cells of `f`, in the order of the rows then the columns. None for a range
/// of another workbook, a sheet that is not here or an area of several rows and columns (the
/// categories of such a chart stay as the file has them)
pub(super) fn range_values(book: &Book, f: &str) -> Option<Vec<Value>> {
    let (name, a, b) = parse_range(f)?;
    let sh = sheet_named(book, &name)?;
    if a.row != b.row && a.col != b.col {
        return None;
    }
    // A range that runs over the used area is cut there: a whole column is not a million points
    let (r1, c1) = (b.row.min(a.row + 100_000), b.col.min(a.col + 16_383));
    let mut out = Vec::new();
    for r in a.row..=r1 {
        for c in a.col..=c1 {
            out.push(sh.value(Pos::new(r, c)));
        }
    }
    Some(out)
}

/// What a chart is drawn from: the values of its cells and its size
fn hash_values(v: &[(String, Option<Vec<Value>>)], size: (f32, f32)) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    format!("{v:?}{size:?}").hash(&mut h);
    h.finish() | 1
}

/// Draws again every chart read from a file whose cells changed. True when a chart was drawn.
/// Cheap when no chart was read: the sheets are asked once
pub fn refresh_read_charts(book: &mut Book) -> bool {
    if book.sheets.iter().all(|s| s.read_charts.is_empty()) {
        return false;
    }
    let basis = book.col_basis;
    let mut work: Vec<(usize, usize, u64, Vec<book::SheetShape>)> = Vec::new();
    for (si, sh) in book.sheets.iter().enumerate() {
        for (ci, rc) in sh.read_charts.iter().enumerate() {
            if rc.deleted {
                continue;
            }
            let Some(mut parsed) = super::chart_read::read_chart(&rc.xml, &rc.theme) else { continue };
            let vals: Vec<(String, Option<Vec<Value>>)> =
                parsed.formulas().into_iter().map(|f| (f.clone(), range_values(book, &f))).collect();
            let cells = super::write::Cells { sh, basis: &basis };
            let (w, h) = match rc.to {
                Some((to, tx, ty)) => {
                    let (x0, y0) = cells.abs(rc.at, rc.off.0, rc.off.1);
                    let (x1, y1) = cells.abs(to, tx, ty);
                    (x1 - x0, y1 - y0)
                }
                None => rc.size,
            };
            let key = hash_values(&vals, (w, h));
            if key == rc.shown {
                continue;
            }
            parsed.refresh(&|f: &str| vals.iter().find(|(g, _)| g == f).and_then(|(_, v)| v.clone()));
            let mut parts = super::chart_read::draw_parsed(&parsed, w, h);
            for sp in &mut parts {
                sp.at = rc.at;
                sp.dx_px += rc.off.0;
                sp.dy_px += rc.off.1;
                sp.z = rc.z;
                sp.read_chart = ci as u32 + 1;
            }
            work.push((si, ci, key, parts));
        }
    }
    let any = !work.is_empty();
    for (si, ci, key, parts) in work {
        let sh = &mut book.sheets[si];
        sh.shapes.retain(|s| s.read_chart != ci as u32 + 1);
        sh.shapes.extend(parts);
        sh.read_charts[ci].shown = key;
    }
    any
}

/// The XML of one cache for `values`: `numRef` takes the numbers, `strRef` the texts
fn cache_xml(p: &str, num: bool, values: &[Value], fmt: &str) -> String {
    let mut s = String::new();
    if num {
        s.push_str(&format!("<{p}numCache><{p}formatCode>{fmt}</{p}formatCode>"));
    } else {
        s.push_str(&format!("<{p}strCache>"));
    }
    s.push_str(&format!("<{p}ptCount val=\"{}\"/>", values.len()));
    for (i, v) in values.iter().enumerate() {
        let text = match v {
            Value::Empty | Value::Error(_) => continue,
            Value::Number(n) => n.to_string(),
            other if num => {
                let _ = other;
                continue;
            }
            other => other.display(),
        };
        s.push_str(&format!("<{p}pt idx=\"{i}\"><{p}v>{}</{p}v></{p}pt>", super::write::esc(&text)));
    }
    s.push_str(&format!("</{p}{}>", if num { "numCache" } else { "strCache" }));
    s
}

/// The points (index, text) of a cache element, and its point count
fn cache_points(c: &str) -> (usize, Vec<(usize, String)>) {
    let mut count = 0;
    if let Some(i) = c.find("ptCount val=\"") {
        count = c[i + 13..].split('"').next().and_then(|v| v.parse().ok()).unwrap_or(0);
    }
    let mut pts = Vec::new();
    let mut at = 0;
    while let Some(i) = c[at..].find("idx=\"") {
        let a = at + i + 5;
        let Some(q) = c[a..].find('"') else { break };
        let idx: usize = c[a..a + q].parse().unwrap_or(0);
        // The text of the `v` element after the point's start tag
        let Some(v) = c[a + q..].find("v>").map(|k| a + q + k + 2) else { break };
        let end = c[v..].find('<').map(|k| v + k).unwrap_or(c.len());
        pts.push((idx, c[v..end].to_string()));
        at = end;
    }
    (count, pts)
}

fn same_points(a: &(usize, Vec<(usize, String)>), b: &(usize, Vec<(usize, String)>), num: bool) -> bool {
    if a.0 != b.0 || a.1.len() != b.1.len() {
        return false;
    }
    a.1.iter().zip(&b.1).all(|(x, y)| {
        x.0 == y.0
            && if num {
                match (x.1.trim().parse::<f64>(), y.1.trim().parse::<f64>()) {
                    (Ok(p), Ok(q)) => (p - q).abs() <= 1e-9 * p.abs().max(1.0),
                    _ => x.1 == y.1,
                }
            } else {
                x.1 == y.1
            }
    })
}

/// The chart part `xml` with the caches of its ranges made from the cells now. None when no
/// cache changes (the part is then carried as it is, byte for byte). A range that cannot be
/// read (another workbook, a deleted sheet) keeps its cache
pub(super) fn patch_caches(xml: &str, book: &Book) -> Option<String> {
    let mut out = String::with_capacity(xml.len());
    let mut at = 0;
    let mut changed = false;
    let pivot = xml.contains("pivotSource");
    // Every `<f>` (with or without a prefix) inside a numRef or strRef
    while let Some(rel) = find_f(&xml[at..]) {
        let (f_start, prefix) = (at + rel.0, rel.1);
        let open_end = f_start + xml[f_start..].find('>')? + 1;
        let close = format!("</{prefix}f>");
        let Some(close_at) = xml[open_end..].find(&close).map(|k| open_end + k) else { break };
        let f_end = close_at + close.len();
        let formula = unescape(&xml[open_end..close_at]);
        // The reference element that holds this `f`: it is the last `<…numRef>` or `<…strRef>`
        // opened before it
        let head = &xml[at..f_start];
        let is_num = match (head.rfind(&format!("<{prefix}numRef")), head.rfind(&format!("<{prefix}strRef"))) {
            (Some(n), Some(s)) => n > s,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => {
                out.push_str(&xml[at..f_end]);
                at = f_end;
                continue;
            }
        };
        out.push_str(&xml[at..f_end]);
        at = f_end;
        // The cache that follows the formula, if the file has one
        let rest = &xml[at..];
        let tag = if is_num { "numCache" } else { "strCache" };
        let old = rest
            .strip_prefix(&format!("<{prefix}{tag}>"))
            .and_then(|_| rest.find(&format!("</{prefix}{tag}>")))
            .map(|k| k + format!("</{prefix}{tag}>").len());
        let Some(mut values) = range_values(book, &formula) else {
            continue;
        };
        if let Some(n) = old.filter(|_| pivot) {
            let opened = |t: &str| head.rfind(&format!("<{prefix}{t}>"));
            let kept = cache_points(&rest[..n]).0;
            if opened("tx") > ["cat", "val", "xVal", "yVal", "bubbleSize"].iter().filter_map(|t| opened(t)).max() {
                values = vec![Value::Text(super::chart_read::name_of(&values, true))];
            } else {
                super::chart_read::without_total(&mut values, kept);
            }
        }
        let fmt = old
            .and_then(|n| {
                let c = &rest[..n];
                let a = c.find("formatCode>")? + 11;
                Some(c[a..a + c[a..].find('<')?].to_string())
            })
            .unwrap_or_else(|| "General".into());
        let new = cache_xml(prefix, is_num, &values, &fmt);
        let newp = cache_points(&new);
        match old {
            Some(n) => {
                if !same_points(&cache_points(&rest[..n]), &newp, is_num) {
                    out.push_str(&new);
                    at += n;
                    changed = true;
                }
            }
            None => {
                out.push_str(&new);
                changed = true;
            }
        }
    }
    if !changed {
        return None;
    }
    out.push_str(&xml[at..]);
    Some(out)
}

/// The chart part `xml` with the ranges of `held`, the text of the same part that the model keeps
/// and that followed the edits. None when they are the same, or when the two do not name the same
/// number of ranges (another chart took the name)
pub(super) fn patch_refs(xml: &str, held: &str) -> Option<String> {
    let list = |x: &str| {
        let mut v: Vec<String> = Vec::new();
        let _ = book::map_chart_refs(x, &mut |f| {
            v.push(f.to_string());
            None
        });
        v
    };
    let (old, new) = (list(xml), list(held));
    if old == new || old.len() != new.len() {
        return None;
    }
    let mut k = 0;
    book::map_chart_refs(xml, &mut |f| {
        k += 1;
        (new[k - 1] != f).then(|| new[k - 1].clone())
    })
}

/// The chart part `xml` without what names other parts (the embedded workbook 21.2.2.63, the user
/// shapes 21.2.2.222, pictures in a fill 20.1.8.14), for a chart written without its old parts
pub(super) fn standalone(xml: &str) -> String {
    let mut out = xml.to_string();
    for (name, put) in [("externalData", ""), ("userShapes", ""), ("blipFill", "<a:noFill/>")] {
        let mut at = 0;
        while let Some(i) = out[at..].find('<').map(|k| at + k) {
            let Some(end) = out[i..].find('>').map(|k| i + k) else { break };
            let tag = out[i + 1..end].split([' ', '/']).next().unwrap_or("").to_string();
            at = end + 1;
            if tag.rsplit(':').next() != Some(name) || tag.is_empty() {
                continue;
            }
            let stop = if out[..end].ends_with('/') {
                end + 1
            } else {
                let close = format!("</{tag}>");
                match out[end..].find(&close) {
                    Some(k) => end + k + close.len(),
                    None => break,
                }
            };
            out.replace_range(i..stop, put);
            at = i + put.len();
        }
    }
    out
}

/// The start of the next `<f>` or `<x:f>` element, with its prefix (`x:` or empty)
fn find_f(s: &str) -> Option<(usize, &str)> {
    let mut at = 0;
    while let Some(i) = s[at..].find('<') {
        let a = at + i;
        let tag_end = s[a..].find(['>', ' ', '/'])? + a;
        let name = &s[a + 1..tag_end];
        if name == "f" {
            return Some((a, ""));
        }
        if let Some(p) = name.strip_suffix(":f") {
            if !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric()) {
                let len = p.len() + 1;
                return Some((a, &s[a + 1..a + 1 + len]));
            }
        }
        at = a + 1;
    }
    None
}

fn unescape(s: &str) -> String {
    s.replace("&apos;", "'").replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}
