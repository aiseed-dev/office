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
        if after.starts_with("ab") {
            out.push('\t');
            rest = &after[2..];
            continue;
        }
        if !(after.starts_with('>') || after.starts_with(' ')) {
            rest = after;
            continue;
        }
        let Some(gt) = after.find('>') else { break };
        if after.as_bytes()[gt - 1] == b'/' {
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
    let ppr = para.ppr.replace(|c| c == '\u{0}', "");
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

/// The anchor with the lines of its text box made `lines`, in the drawing and in the copy for
/// older readers. `None` when the anchor has no text box
pub fn edited_text_box(a: &str, lines: &[String]) -> Option<String> {
    let r = content_range(a, 0)?;
    let new = edited_content(&a[r.clone()], lines);
    let mut out = a.to_string();
    // the copy first (it stands behind), so the first range stays where it is
    if let Some(f) = out[r.end..].find("<mc:Fallback>").map(|k| k + r.end) {
        if let Some(fr) = content_range(&out, f) {
            out.replace_range(fr, &new);
        }
    }
    out.replace_range(r, &new);
    Some(out)
}
