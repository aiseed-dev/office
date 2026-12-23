//! The text of a text box that another program wrote (`wps:txbx` holding `w:txbxContent`,
//! ECMA-376 17.3.1 block-level content; Part 3 10.1 `mc:AlternateContent` with a copy for older
//! readers in `mc:Fallback`). The text is edited as lines, one for each paragraph (the
//! paragraphs of table cells included, in the order of the file). A save keeps what the edit did
//! not touch: paragraph properties, run properties, tables, and the rest of the anchor.

use std::ops::Range;

const OPEN: &str = "<w:txbxContent>";
const CLOSE: &str = "</w:txbxContent>";

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The inside of the first `w:txbxContent` at or after `from`, nested ones counted
fn content_range(a: &str, from: usize) -> Option<Range<usize>> {
    let i = a[from..].find(OPEN)? + from + OPEN.len();
    let mut depth = 1usize;
    let mut at = i;
    loop {
        let o = a[at..].find(OPEN).map(|k| k + at);
        let c = a[at..].find(CLOSE).map(|k| k + at)?;
        match o {
            Some(o) if o < c => {
                depth += 1;
                at = o + OPEN.len();
            }
            _ => {
                depth -= 1;
                if depth == 0 {
                    return Some(i..c);
                }
                at = c + CLOSE.len();
            }
        }
    }
}

/// The spans of the paragraphs of a content, outermost only (a text box inside a run is not
/// looked into)
fn paragraph_spans(c: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(k) = c[at..].find("<w:p") {
        let s = at + k;
        let after = c.as_bytes().get(s + 4).copied();
        if !matches!(after, Some(b'>') | Some(b' ') | Some(b'/')) {
            at = s + 4;
            continue;
        }
        let Some(gt) = c[s..].find('>').map(|g| g + s) else { break };
        if c.as_bytes()[gt - 1] == b'/' {
            out.push(s..gt + 1);
            at = gt + 1;
            continue;
        }
        // the matching end: paragraphs of a text box nested in a run are counted
        let mut depth = 1usize;
        let mut p = gt + 1;
        let mut end = None;
        while depth > 0 {
            let o = find_open_p(c, p);
            let e = c[p..].find("</w:p>").map(|k| k + p);
            match (o, e) {
                (Some(o), Some(e)) if o < e => {
                    depth += 1;
                    p = o + 4;
                }
                (_, Some(e)) => {
                    depth -= 1;
                    p = e + 6;
                    if depth == 0 {
                        end = Some(p);
                    }
                }
                _ => break,
            }
        }
        let Some(end) = end else { break };
        out.push(s..end);
        at = end;
    }
    out
}

/// The next `<w:p>` or `<w:p …>` (not `<w:pPr>`) that does not close itself
fn find_open_p(c: &str, from: usize) -> Option<usize> {
    let mut at = from;
    while let Some(k) = c[at..].find("<w:p") {
        let s = at + k;
        if matches!(c.as_bytes().get(s + 4), Some(b'>') | Some(b' ')) {
            let gt = c[s..].find('>')? + s;
            if c.as_bytes()[gt - 1] != b'/' {
                return Some(s);
            }
        }
        at = s + 4;
    }
    None
}

/// A run that holds only its properties and text, and its parts
struct Run {
    /// `<w:r>` or `<w:r …>`
    open: String,
    rpr: String,
    text: String,
}

/// A paragraph taken apart, or `None` in `runs` when it holds more than plain runs
struct Para {
    open: String,
    ppr: String,
    runs: Option<Vec<Run>>,
}

fn text_of_pieces(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(k) = rest.find("<w:t") {
        let after = &rest[k + 4..];
        if let Some(tail) = after.strip_prefix("ab") {
            out.push('\t');
            rest = tail;
            continue;
        }
        if !(after.starts_with('>') || after.starts_with(' ')) {
            rest = after;
            continue;
        }
        let Some(gt) = after.find('>') else { break };
        if gt > 0 && after.as_bytes()[gt - 1] == b'/' {
            rest = &after[gt..];
            continue;
        }
        let Some(lt) = after[gt..].find("</w:t>") else { break };
        out.push_str(&unescape(&after[gt + 1..gt + lt]));
        rest = &after[gt + lt..];
    }
    out
}

fn parse_para(p: &str) -> Para {
    let gt = p.find('>').unwrap_or(0);
    if p.as_bytes().get(gt.wrapping_sub(1)) == Some(&b'/') {
        return Para { open: p[..p.len() - 2].to_string() + ">", ppr: String::new(), runs: Some(Vec::new()) };
    }
    let open = p[..gt + 1].to_string();
    let mut inner = &p[gt + 1..p.len() - "</w:p>".len()];
    let mut ppr = String::new();
    if inner.starts_with("<w:pPr>") {
        if let Some(e) = inner.find("</w:pPr>") {
            ppr = inner[..e + 8].to_string();
            inner = &inner[e + 8..];
        }
    } else if inner.starts_with("<w:pPr/>") {
        ppr = "<w:pPr/>".to_string();
        inner = &inner[8..];
    }
    let mut runs = Vec::new();
    let mut rest = inner;
    let mut plain = true;
    while !rest.is_empty() {
        let is_run = rest.starts_with("<w:r>") || rest.starts_with("<w:r ");
        if !is_run {
            plain = false;
            break;
        }
        let Some(e) = rest.find("</w:r>") else {
            plain = false;
            break;
        };
        let whole = &rest[..e + 6];
        let gt = whole.find('>').unwrap_or(0);
        let open = whole[..gt + 1].to_string();
        let mut body = &whole[gt + 1..whole.len() - 6];
        let mut rpr = String::new();
        if body.starts_with("<w:rPr>") {
            if let Some(k) = body.find("</w:rPr>") {
                rpr = body[..k + 8].to_string();
                body = &body[k + 8..];
            }
        }
        // only text and tabs are understood; anything else (a break, a field, a picture) makes
        // the paragraph one that is rewritten as a whole when its text changes
        let mut text = String::new();
        let mut b = body;
        while !b.is_empty() {
            if b.starts_with("<w:t>") || b.starts_with("<w:t ") {
                let Some(g) = b.find('>') else { plain = false; break };
                let Some(l) = b.find("</w:t>") else { plain = false; break };
                text.push_str(&unescape(&b[g + 1..l]));
                b = &b[l + 6..];
            } else if b.starts_with("<w:tab/>") {
                text.push('\t');
                b = &b[8..];
            } else {
                plain = false;
                break;
            }
        }
        if !plain {
            break;
        }
        runs.push(Run { open, rpr, text });
        rest = &rest[e + 6..];
    }
    Para { open, ppr, runs: plain.then_some(runs) }
}

fn para_line(p: &str) -> String {
    match parse_para(p) {
        Para { runs: Some(r), .. } => r.iter().map(|r| r.text.as_str()).collect(),
        _ => text_of_pieces(p),
    }
}

fn run_xml(r: &Run) -> String {
    let mut s = format!("{}{}", r.open, r.rpr);
    let mut first = true;
    for part in r.text.split('\t') {
        if !first {
            s.push_str("<w:tab/>");
        }
        first = false;
        if !part.is_empty() {
            s.push_str(&format!(r#"<w:t xml:space="preserve">{}</w:t>"#, escape(part)));
        }
    }
    s.push_str("</w:r>");
    s
}

/// `p` with its text replaced by `new`: the text outside the part that changed keeps its runs
fn rewrite_para(p: &str, new: &str) -> String {
    let para = parse_para(p);
    let tail = "</w:p>";
    let Some(mut runs) = para.runs else {
        // not plain runs: one run with the look of the first run found
        let rpr = p.find("<w:rPr>").and_then(|i| p[i..].find("</w:rPr>").map(|e| p[i..i + e + 8].to_string())).unwrap_or_default();
        let r = Run { open: "<w:r>".into(), rpr, text: new.to_string() };
        return format!("{}{}{}{tail}", para.open, para.ppr, run_xml(&r));
    };
    let old: String = runs.iter().map(|r| r.text.as_str()).collect();
    let (oc, nc): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
    let pre = oc.iter().zip(&nc).take_while(|(a, b)| a == b).count();
    let suf = oc[pre..].iter().rev().zip(nc[pre..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (del_to, ins): (usize, String) = (oc.len() - suf, nc[pre..nc.len() - suf].iter().collect());
    if runs.is_empty() {
        // the look of the paragraph mark
        let rpr = para.ppr.find("<w:rPr>").and_then(|i| para.ppr[i..].find("</w:rPr>").map(|e| para.ppr[i..i + e + 8].to_string())).unwrap_or_default();
        runs.push(Run { open: "<w:r>".into(), rpr, text: String::new() });
    }
    // the run that takes the typed text: the one that holds the character before it, else the first
    let mut at = 0usize;
    let mut home = 0usize;
    for (i, r) in runs.iter().enumerate() {
        let n = r.text.chars().count();
        if pre > at || (pre == at && i == 0) {
            home = i;
        }
        at += n;
    }
    let mut at = 0usize;
    for (i, r) in runs.iter_mut().enumerate() {
        let cs: Vec<char> = r.text.chars().collect();
        let (s, e) = (at, at + cs.len());
        at = e;
        let mut t: String = cs.iter().enumerate().filter(|(k, _)| {
            let g = s + k;
            g < pre || g >= del_to
        }).map(|(_, c)| *c).collect();
        if i == home {
            let k = pre.saturating_sub(s).min(cs.len());
            // chars of this run that stay before the insertion point
            let keep_before = cs[..k].len();
            let mut chars: Vec<char> = t.chars().collect();
            let k2 = keep_before.min(chars.len());
            chars.splice(k2..k2, ins.chars());
            t = chars.into_iter().collect();
        }
        r.text = t;
    }
    let only = runs.len() == 1;
    let body: String = runs.iter().filter(|r| only || !r.text.is_empty()).map(run_xml).collect();
    format!("{}{}{body}{tail}", para.open, para.ppr)
}

/// A paragraph with the properties of `like` and the text `text`
fn new_para(like: &str, text: &str) -> String {
    let para = parse_para(like);
    let rpr = match &para.runs {
        Some(r) => r.last().map(|r| r.rpr.clone()).unwrap_or_default(),
        None => String::new(),
    };
    let rpr = if rpr.is_empty() {
        para.ppr.find("<w:rPr>").and_then(|i| para.ppr[i..].find("</w:rPr>").map(|e| para.ppr[i..i + e + 8].to_string())).unwrap_or_default()
    } else {
        rpr
    };
    let ppr = para.ppr.replace('\u{0}', "");
    let run = Run { open: "<w:r>".into(), rpr, text: text.to_string() };
    format!("<w:p>{ppr}{}</w:p>", run_xml(&run))
}

/// The inside of the first `w:txbxContent` of an anchor (nested ones counted), as the file
/// wrote it
pub fn text_box_content(a: &str) -> Option<&str> {
    content_range(a, 0).map(|r| &a[r])
}

/// The insides of all the `w:txbxContent` of `a`, outermost only: a drawing and the copy for
/// older readers in `mc:Fallback` each give one
pub fn text_box_contents(a: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(r) = content_range(a, at) {
        at = r.end + CLOSE.len();
        out.push(&a[r]);
    }
    out
}

/// The lines of the first text box of an anchor, or `None` when it has none
pub fn text_box_lines(a: &str) -> Option<Vec<String>> {
    let r = content_range(a, 0)?;
    let c = &a[r];
    Some(paragraph_spans(c).into_iter().map(|s| para_line(&c[s])).collect())
}

/// The content of the text box with its lines made `lines`
fn edited_content(c: &str, lines: &[String]) -> String {
    let spans = paragraph_spans(c);
    let old: Vec<String> = spans.iter().map(|s| para_line(&c[s.clone()])).collect();
    let (n, m) = (old.len(), lines.len());
    let pre = old.iter().zip(lines).take_while(|(a, b)| a == b).count();
    let suf = old[pre..].iter().rev().zip(lines[pre..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (k, j) = (n - pre - suf, m - pre - suf);
    let t = k.min(j);
    // (span, replacement), from the last to the first
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for i in 0..t {
        let s = spans[pre + i].clone();
        edits.push((s.clone(), rewrite_para(&c[s], &lines[pre + i])));
    }
    if j > t {
        let extra: Vec<&String> = lines[pre + t..pre + j].iter().collect();
        // after the last paragraph that was rewritten, else before the first one that follows,
        // else after the last paragraph
        let (at, like) = if t > 0 {
            let s = &spans[pre + t - 1];
            (s.end, &c[s.clone()])
        } else if pre < n {
            let s = &spans[pre];
            (s.start, &c[s.clone()])
        } else if let Some(s) = spans.last() {
            (s.end, &c[s.clone()])
        } else {
            (c.len(), "<w:p></w:p>")
        };
        let like = like.to_string();
        let add: String = extra.iter().map(|l| new_para(&like, l)).collect();
        edits.push((at..at, add));
    }
    for i in t..k {
        let s = spans[pre + i].clone();
        let before = c[..s.start].trim_end();
        let after = &c[s.end..];
        let sole = (before.ends_with("<w:tc>") || before.ends_with("</w:tcPr>")) && after.starts_with("</w:tc>");
        // a cell keeps one paragraph; a text box keeps one at least
        let last_of_box = n - k + i == 0 && m == 0;
        if sole || last_of_box {
            edits.push((s.clone(), rewrite_para(&c[s], "")));
        } else {
            edits.push((s, String::new()));
        }
    }
    edits.sort_by(|a, b| b.0.start.cmp(&a.0.start).then(b.0.end.cmp(&a.0.end)));
    let mut out = c.to_string();
    for (r, s) in edits {
        out.replace_range(r, &s);
    }
    out
}

/// The content of the copy for older readers (`mc:Fallback`) after an edit of the drawing's
/// content: only the paragraphs whose text matches a paragraph that the edit changed are
/// replaced by the changed paragraph; every other paragraph of the copy stays as the file had it
/// (the copy often holds less than the drawing: no table, no formatting). `None` when the
/// edit added or took away paragraphs, or a changed paragraph has no match in the copy; the
/// caller then gives the copy the new content of the drawing
fn edited_copy(old: &str, new: &str, copy: &str) -> Option<String> {
    let (so, sn, sc) = (paragraph_spans(old), paragraph_spans(new), paragraph_spans(copy));
    if so.len() != sn.len() {
        return None;
    }
    let mut taken = vec![false; sc.len()];
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for (a, b) in so.iter().zip(&sn) {
        if old[a.clone()] == new[b.clone()] {
            continue;
        }
        let line = para_line(&old[a.clone()]);
        let j = (0..sc.len()).find(|j| !taken[*j] && para_line(&copy[sc[*j].clone()]) == line)?;
        taken[j] = true;
        // a change of the text keeps the markup of the copy's paragraph; a change of the look gives
        // the copy the paragraph of the drawing
        let now = para_line(&new[b.clone()]);
        let put = if now != line { rewrite_para(&copy[sc[j].clone()], &now) } else { new[b.clone()].to_string() };
        edits.push((sc[j].clone(), put));
    }
    edits.sort_by_key(|x| std::cmp::Reverse(x.0.start));
    let mut out = copy.to_string();
    for (r, t) in edits {
        out.replace_range(r, &t);
    }
    Some(out)
}

/// The anchor with the lines of its text box made `lines`, in the drawing and in the copy for
/// older readers. `None` when the anchor has no text box
pub fn edited_text_box(a: &str, lines: &[String]) -> Option<String> {
    let r = content_range(a, 0)?;
    let new = edited_content(&a[r.clone()], lines);
    let mut out = a.to_string();
    // the copy first (it stands behind), so the first range stays where it is
    if let Some(f) = out[r.end..].find("<mc:Fallback>").map(|k| k + r.end) {
        if let Some(fr) = content_range(&out, f) {
            let copy = edited_copy(&a[r.clone()], &new, &out[fr.clone()]).unwrap_or_else(|| new.clone());
            out.replace_range(fr, &copy);
        }
    }
    out.replace_range(r, &new);
    Some(out)
}

// ---------------------------------------------------------------------------------------------
// Formatting the text of a box in the raw XML
// ---------------------------------------------------------------------------------------------

/// A change of the look of letters of a text box: what a character button does
/// (ECMA-376 17.3.2: `w:b`, `w:i`, `w:u`, `w:strike`, `w:sz`, `w:rFonts`, `w:color`)
#[derive(Debug, Clone, PartialEq)]
pub enum RunChange {
    Bold(bool),
    Italic(bool),
    Underline(bool),
    Strike(bool),
    /// The size in points (`w:sz` counts half points, 17.3.2.38)
    Size(f32),
    Font(String),
    /// `RRGGBB`, or `None` for automatic
    Color(Option<String>),
    /// `w:vertAlign` (17.3.2.42): `superscript`, `subscript` or `baseline`
    VertAlign(&'static str),
}

/// What a button does to the text of a box: the letters `from..to` (characters of the lines
/// joined with a line feed, as [`text_box_lines`] gives them) take the changes, and the paragraphs
/// they touch take `align` (`left`, `center`, `right` or `both`, 17.18.44)
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BoxFormat {
    pub from: usize,
    pub to: usize,
    pub runs: Vec<RunChange>,
    pub align: Option<&'static str>,
    /// The paragraphs they touch become list items, or leave their list (`w:numPr`, 17.9.17)
    pub list: Option<BoxList>,
}

/// The list a paragraph of a text box stands in: `w:numId` and `w:ilvl` of its `w:numPr` (17.9.18,
/// 17.9.3), or none
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BoxList {
    Off,
    On { num_id: u32, level: u8 },
}

/// The order Word writes run properties in (17.3.2.28); `EG_RPrBase` is a choice, so the order is
/// Word's habit and not a rule
const RPR_ORDER: &[&str] = &[
    "rStyle", "rFonts", "b", "bCs", "i", "iCs", "caps", "smallCaps", "strike", "dstrike", "outline", "shadow",
    "emboss", "imprint", "noProof", "snapToGrid", "vanish", "webHidden", "color", "spacing", "w", "kern",
    "position", "sz", "szCs", "highlight", "u", "effect", "bdr", "shd", "fitText", "vertAlign", "rtl", "cs",
    "em", "lang", "eastAsianLayout", "specVanish", "oMath",
];

/// The order of the children of `w:pPr` (17.3.1.26: `CT_PPrBase`, then `rPr`, `sectPr`,
/// `pPrChange`); it is a sequence, so a new child goes where the schema puts it
const PPR_ORDER: &[&str] = &[
    "pStyle", "keepNext", "keepLines", "pageBreakBefore", "framePr", "widowControl", "numPr",
    "suppressLineNumbers", "pBdr", "shd", "tabs", "suppressAutoHyphens", "kinsoku", "wordWrap",
    "overflowPunct", "topLinePunct", "autoSpaceDE", "autoSpaceDN", "bidi", "adjustRightInd", "snapToGrid",
    "spacing", "ind", "contextualSpacing", "mirrorIndents", "suppressOverlap", "jc", "textDirection",
    "textAlignment", "textboxTightWrap", "outlineLvl", "divId", "cnfStyle", "rPr", "sectPr", "pPrChange",
];

/// The children of a property element (`<w:rPr>…</w:rPr>`) as (local name, raw text); `None` when
/// it cannot be taken apart
fn property_children(props: &str, tag: &str) -> Option<Vec<(String, String)>> {
    let open = format!("<w:{tag}>");
    if props.is_empty() || props == format!("<w:{tag}/>") {
        return Some(Vec::new());
    }
    let inner = props.strip_prefix(&open)?.strip_suffix(&format!("</w:{tag}>"))?;
    let mut out = Vec::new();
    let mut at = 0;
    while at < inner.len() {
        let rest = &inner[at..];
        if !rest.starts_with('<') {
            return None;
        }
        let gt = rest.find('>')?;
        let head = &rest[1..gt];
        let name = head.split(|c: char| c.is_whitespace() || c == '/').next()?.to_string();
        let end = if head.ends_with('/') {
            gt + 1
        } else {
            let close = format!("</{name}>");
            rest.find(&close)? + close.len()
        };
        out.push((name.strip_prefix("w:").unwrap_or(&name).to_string(), rest[..end].to_string()));
        at += end;
    }
    Some(out)
}

/// `children` made into `<w:{tag}>…</w:{tag}>`
fn property_xml(tag: &str, children: &[(String, String)]) -> String {
    if children.is_empty() {
        return String::new();
    }
    format!("<w:{tag}>{}</w:{tag}>", children.iter().map(|c| c.1.as_str()).collect::<String>())
}

/// `children` with the elements named in `names` taken out and `new` (name, text) put where the
/// `order` puts it
fn put_property(children: &mut Vec<(String, String)>, names: &[&str], new: Vec<(String, String)>, order: &[&str]) {
    children.retain(|c| !names.contains(&c.0.as_str()));
    for n in new {
        let rank = |s: &str| order.iter().position(|o| *o == s).unwrap_or(usize::MAX);
        let r = rank(&n.0);
        let at = children.iter().position(|c| rank(&c.0) != usize::MAX && rank(&c.0) > r).unwrap_or(children.len());
        children.insert(at, n);
    }
}

fn run_properties_changed(rpr: &str, ch: &RunChange) -> String {
    let Some(mut kids) = property_children(rpr, "rPr") else { return rpr.to_string() };
    let el = |n: &str, x: String| (n.to_string(), x);
    let onoff = |n: &str, on: bool| el(n, if on { format!("<w:{n}/>") } else { format!(r#"<w:{n} w:val="0"/>"#) });
    match ch {
        RunChange::Bold(on) => put_property(&mut kids, &["b", "bCs"], vec![onoff("b", *on), onoff("bCs", *on)], RPR_ORDER),
        RunChange::Italic(on) => put_property(&mut kids, &["i", "iCs"], vec![onoff("i", *on), onoff("iCs", *on)], RPR_ORDER),
        RunChange::Strike(on) => put_property(&mut kids, &["strike"], vec![onoff("strike", *on)], RPR_ORDER),
        RunChange::Underline(on) => put_property(
            &mut kids,
            &["u"],
            vec![el("u", format!(r#"<w:u w:val="{}"/>"#, if *on { "single" } else { "none" }))],
            RPR_ORDER,
        ),
        RunChange::Size(pt) => {
            let half = (pt * 2.0).round() as i32;
            put_property(
                &mut kids,
                &["sz", "szCs"],
                vec![el("sz", format!(r#"<w:sz w:val="{half}"/>"#)), el("szCs", format!(r#"<w:szCs w:val="{half}"/>"#))],
                RPR_ORDER,
            );
        }
        RunChange::Font(f) => {
            let f = escape(f).replace('"', "&quot;");
            put_property(
                &mut kids,
                &["rFonts"],
                vec![el("rFonts", format!(r#"<w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:eastAsia="{f}" w:cs="{f}"/>"#))],
                RPR_ORDER,
            );
        }
        RunChange::Color(c) => put_property(
            &mut kids,
            &["color"],
            vec![el("color", format!(r#"<w:color w:val="{}"/>"#, c.as_deref().unwrap_or("auto")))],
            RPR_ORDER,
        ),
        // `baseline` is the default: the element goes away
        RunChange::VertAlign(v) => put_property(
            &mut kids,
            &["vertAlign"],
            if *v == "baseline" { Vec::new() } else { vec![el("vertAlign", format!(r#"<w:vertAlign w:val="{v}"/>"#))] },
            RPR_ORDER,
        ),
    }
    property_xml("rPr", &kids)
}

/// `ppr` (`<w:pPr>…</w:pPr>` or empty) with `w:jc` set to `align`
fn paragraph_properties_aligned(ppr: &str, align: &str) -> String {
    let Some(mut kids) = property_children(ppr, "pPr") else { return ppr.to_string() };
    put_property(&mut kids, &["jc"], vec![("jc".into(), format!(r#"<w:jc w:val="{align}"/>"#))], PPR_ORDER);
    property_xml("pPr", &kids)
}

/// `ppr` with its `w:numPr` set to `list`
fn paragraph_properties_listed(ppr: &str, list: BoxList) -> String {
    let Some(mut kids) = property_children(ppr, "pPr") else { return ppr.to_string() };
    let new = match list {
        BoxList::Off => Vec::new(),
        BoxList::On { num_id, level } => vec![(
            "numPr".to_string(),
            format!(r#"<w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{num_id}"/></w:numPr>"#),
        )],
    };
    put_property(&mut kids, &["numPr"], new, PPR_ORDER);
    property_xml("pPr", &kids)
}

/// A paragraph's pieces: text between runs is kept as it is
enum Piece {
    Raw(String),
    Run { open: String, rpr: String, rest: String, text: String, plain: bool },
}

/// The paragraph `p` (without its pPr) cut into runs and what lies between them
fn pieces_of(inner: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut at = 0;
    let mut raw_from = 0;
    while at < inner.len() {
        let rest = &inner[at..];
        let is_run = rest.starts_with("<w:r>") || rest.starts_with("<w:r ");
        if !is_run {
            at += rest.chars().next().map_or(1, char::len_utf8);
            continue;
        }
        // the end of the run: runs of a text box nested in it are counted
        let mut depth = 0usize;
        let mut p = at;
        let mut end = None;
        while p < inner.len() {
            let r = &inner[p..];
            let o = r.find("<w:r").and_then(|k| matches!(r.as_bytes().get(k + 4), Some(b'>') | Some(b' ')).then_some(k));
            let c = r.find("</w:r>");
            match (o, c) {
                (Some(o), Some(c)) if o < c => {
                    depth += 1;
                    p += o + 4;
                }
                (_, Some(c)) => {
                    depth -= 1;
                    p += c + 6;
                    if depth == 0 {
                        end = Some(p);
                        break;
                    }
                }
                (Some(o), None) => {
                    depth += 1;
                    p += o + 4;
                }
                _ => break,
            }
        }
        let Some(end) = end else { break };
        if raw_from < at {
            out.push(Piece::Raw(inner[raw_from..at].to_string()));
        }
        let whole = &inner[at..end];
        let gt = whole.find('>').unwrap_or(0);
        let open = whole[..gt + 1].to_string();
        let body = &whole[gt + 1..whole.len() - 6];
        let (rpr, after) = if body.starts_with("<w:rPr>") {
            match body.find("</w:rPr>") {
                Some(k) => (body[..k + 8].to_string(), &body[k + 8..]),
                None => (String::new(), body),
            }
        } else if let Some(tail) = body.strip_prefix("<w:rPr/>") {
            (String::new(), tail)
        } else {
            (String::new(), body)
        };
        let mut plain = true;
        let mut b = after;
        while !b.is_empty() {
            if b.starts_with("<w:t>") || b.starts_with("<w:t ") {
                match b.find("</w:t>") {
                    Some(l) => b = &b[l + 6..],
                    None => {
                        plain = false;
                        break;
                    }
                }
            } else if b.starts_with("<w:tab/>") {
                b = &b[8..];
            } else {
                plain = false;
                break;
            }
        }
        out.push(Piece::Run { open, rpr, rest: after.to_string(), text: text_of_pieces(after), plain });
        at = end;
        raw_from = end;
    }
    if raw_from < inner.len() {
        out.push(Piece::Raw(inner[raw_from..].to_string()));
    }
    out
}

/// The paragraph `p` with the letters `from..to` of its text (characters) changed, and its
/// alignment when `align` is given and the paragraph is touched
fn format_para(p: &str, from: usize, to: usize, changes: &[RunChange], align: Option<&str>, list: Option<BoxList>, touched: bool) -> String {
    let gt = p.find('>').unwrap_or(0);
    if p.as_bytes().get(gt.wrapping_sub(1)) == Some(&b'/') {
        return p.to_string();
    }
    let open = &p[..gt + 1];
    let mut inner = &p[gt + 1..p.len() - "</w:p>".len()];
    let mut ppr = String::new();
    if inner.starts_with("<w:pPr>") {
        if let Some(e) = inner.find("</w:pPr>") {
            ppr = inner[..e + 8].to_string();
            inner = &inner[e + 8..];
        }
    } else if inner.starts_with("<w:pPr/>") {
        inner = &inner[8..];
    }
    if let (Some(a), true) = (align, touched) {
        ppr = paragraph_properties_aligned(&ppr, a);
    }
    if let (Some(l), true) = (list, touched) {
        ppr = paragraph_properties_listed(&ppr, l);
    }
    let mut out = String::new();
    let mut at = 0usize;
    for piece in pieces_of(inner) {
        match piece {
            Piece::Raw(s) => out.push_str(&s),
            Piece::Run { open, rpr, rest, text, plain } => {
                let n = text.chars().count();
                let (a, b) = (at, at + n);
                at = b;
                let (s, e) = (from.max(a), to.min(b));
                let apply = |rpr: &str| changes.iter().fold(rpr.to_string(), |x, c| run_properties_changed(&x, c));
                let whole = |rpr: &str, rest: &str| format!("{open}{rpr}{rest}</w:r>");
                if s >= e || changes.is_empty() {
                    out.push_str(&whole(&rpr, &rest));
                } else if s == a && e == b {
                    out.push_str(&whole(&apply(&rpr), &rest));
                } else if !plain {
                    out.push_str(&whole(&rpr, &rest));
                } else {
                    let cs: Vec<char> = text.chars().collect();
                    let piece = |t: &[char], rpr: &str| {
                        if t.is_empty() {
                            String::new()
                        } else {
                            run_xml(&Run { open: open.clone(), rpr: rpr.to_string(), text: t.iter().collect() })
                        }
                    };
                    out.push_str(&piece(&cs[..s - a], &rpr));
                    out.push_str(&piece(&cs[s - a..e - a], &apply(&rpr)));
                    out.push_str(&piece(&cs[e - a..], &rpr));
                }
            }
        }
    }
    format!("{open}{ppr}{out}</w:p>")
}

/// The content of a box with `f` done to the letters it names
fn formatted_content(c: &str, f: &BoxFormat) -> String {
    let spans = paragraph_spans(c);
    let mut start = 0usize;
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for s in spans {
        let text = para_line(&c[s.clone()]);
        let n = text.chars().count();
        let (a, b) = (start, start + n);
        start = b + 1;
        // a paragraph is touched when the range reaches into it (a caret in it, or its end)
        let touched = f.from <= b && f.to >= a;
        if !touched {
            continue;
        }
        let new = format_para(
            &c[s.clone()],
            f.from.saturating_sub(a),
            f.to.saturating_sub(a).min(n),
            &f.runs,
            f.align,
            f.list,
            true,
        );
        if new != c[s.clone()] {
            edits.push((s, new));
        }
    }
    let mut out = c.to_string();
    for (r, s) in edits.into_iter().rev() {
        out.replace_range(r, &s);
    }
    out
}

/// The anchor with `f` done to its text box, in the drawing and in the copy for older readers.
/// `None` when the anchor has no text box
pub fn formatted_text_box(a: &str, f: &BoxFormat) -> Option<String> {
    let r = content_range(a, 0)?;
    let new = formatted_content(&a[r.clone()], f);
    let mut out = a.to_string();
    if let Some(fb) = out[r.end..].find("<mc:Fallback>").map(|k| k + r.end) {
        if let Some(fr) = content_range(&out, fb) {
            let copy = edited_copy(&a[r.clone()], &new, &out[fr.clone()]).unwrap_or_else(|| new.clone());
            out.replace_range(fr, &copy);
        }
    }
    out.replace_range(r, &new);
    Some(out)
}
