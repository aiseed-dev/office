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

/// The mark of a line break in a paragraph (`w:br`, 17.3.3.1) in the text of a box: a line feed is
/// the end of a paragraph there (`book::LINE_BREAK`)
pub const BOX_BREAK: char = '\u{b}';

/// A stretch of the text of a paragraph and the element that holds it: `w:t`, or one of the
/// elements that stand for a character (`w:tab`, `w:br`, `w:sym`, `w:noBreakHyphen`)
struct Leaf {
    span: Range<usize>,
    text: String,
    words: bool,
}

/// The value of an attribute in a start tag
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let i = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    tag[i..].find('"').map(|e| &tag[i..i + e])
}

/// Where the element that opens at `from` ends (`from` is at its `<`), elements of the same name
/// inside it counted
fn element_end(x: &str, from: usize, name: &str) -> usize {
    let (open, close) = (format!("<{name}"), format!("</{name}>"));
    let mut depth = 0usize;
    let mut at = from;
    while let Some(k) = x[at..].find('<').map(|k| k + at) {
        let gt = x[k..].find('>').map_or(x.len(), |g| g + k + 1);
        if x[k..].starts_with(&close) {
            depth -= 1;
        } else if x[k..].starts_with(&open) && matches!(x.as_bytes().get(k + open.len()), Some(b'>' | b' ' | b'/')) && !x[..gt].ends_with("/>") {
            depth += 1;
        }
        at = gt;
        if depth == 0 {
            return at;
        }
    }
    x.len()
}

/// The text of a paragraph, or of a part of one, as the page shows it: not that of a box inside it,
/// of the copy for older readers, or of the reading over ruby
fn leaves(x: &str) -> Vec<Leaf> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(k) = x[at..].find('<').map(|k| k + at) {
        let gt = x[k..].find('>').map_or(x.len(), |g| g + k + 1);
        let tag = &x[k..gt];
        let name = tag[1..].split(|c: char| c.is_whitespace() || c == '/' || c == '>').next().unwrap_or("");
        let closed = tag.ends_with("/>");
        at = gt;
        let mark = match name {
            "w:pPr" | "w:rPr" | "w:rt" | "mc:Fallback" | "w:txbxContent" if !closed => {
                at = element_end(x, k, name);
                continue;
            }
            "w:t" if !closed && !tag.starts_with("</") => {
                let e = x[gt..].find("</w:t>").map_or(x.len(), |e| e + gt);
                at = (e + 6).min(x.len());
                out.push(Leaf { span: k..at, text: unescape(&x[gt..e]), words: true });
                continue;
            }
            "w:tab" => '\t',
            "w:br" if attr(tag, "w:type").is_none_or(|t| t == "textWrapping") => BOX_BREAK,
            "w:noBreakHyphen" => '\u{2011}',
            "w:sym" if attr(tag, "w:font").is_some_and(|f| !f.is_empty()) => {
                match attr(tag, "w:char").and_then(|h| u32::from_str_radix(h.trim(), 16).ok()).and_then(char::from_u32) {
                    Some(c) => c,
                    None => continue,
                }
            }
            _ => continue,
        };
        if !tag.starts_with("</") {
            at = if closed { gt } else { element_end(x, k, name) };
            out.push(Leaf { span: k..at, text: mark.to_string(), words: false });
        }
    }
    out
}

fn para_line(p: &str) -> String {
    leaves(p).into_iter().map(|l| l.text).collect()
}

fn count(s: &str) -> usize {
    s.chars().count()
}

/// Text as the children of a run
fn text_xml(text: &str) -> String {
    let mut s = String::new();
    for part in text.split_inclusive(['\t', BOX_BREAK]) {
        let words = part.trim_end_matches(['\t', BOX_BREAK]);
        if !words.is_empty() {
            s.push_str(&format!(r#"<w:t xml:space="preserve">{}</w:t>"#, escape(words)));
        }
        match part.chars().last() {
            Some('\t') => s.push_str("<w:tab/>"),
            Some(BOX_BREAK) => s.push_str("<w:br/>"),
            _ => {}
        }
    }
    s
}

/// A paragraph as its start tag, its properties and the rest of its inside
fn para_parts(p: &str) -> (String, &str, &str) {
    let gt = p.find('>').unwrap_or(0);
    if p[..gt + 1].ends_with("/>") {
        return (format!("{}>", p[..gt - 1].trim_end()), "", "");
    }
    let inner = p[gt + 1..].strip_suffix("</w:p>").unwrap_or(&p[gt + 1..]);
    let e = if inner.starts_with("<w:pPr>") {
        element_end(inner, 0, "w:pPr")
    } else if inner.starts_with("<w:pPr/>") {
        8
    } else {
        0
    };
    (p[..gt + 1].to_string(), &inner[..e], &inner[e..])
}

/// The run properties that stand at `at`
fn rpr_at(x: &str, at: usize) -> &str {
    if x[at..].starts_with("<w:rPr>") { &x[at..element_end(x, at, "w:rPr")] } else { "" }
}

/// The look for text typed into a paragraph that has none: that of its first run, else that of the
/// mark of the paragraph
fn look_of_empty(ppr: &str, inner: &str) -> String {
    let run = pieces_of(inner).into_iter().find_map(|p| match p {
        Piece::Run { rpr, .. } => Some(rpr),
        _ => None,
    });
    run.unwrap_or_else(|| ppr.find("<w:rPr>").map(|i| rpr_at(ppr, i).to_string()).unwrap_or_default())
}

/// The paragraph `p` with the letters `from..to` of its text replaced by `ins` (no line feed in it).
/// Only the elements that hold those letters change: what is typed goes into the run of the letter
/// before it
fn put(p: &str, from: usize, to: usize, ins: &str) -> String {
    if from >= to && ins.is_empty() {
        return p.to_string();
    }
    let (open, ppr, inner) = para_parts(p);
    let ls = leaves(inner);
    if ls.is_empty() {
        let run = format!("<w:r>{}{}</w:r>", look_of_empty(ppr, inner), text_xml(ins));
        return format!("{open}{ppr}{inner}{run}</w:p>");
    }
    let mut starts = Vec::new();
    let mut n = 0;
    for l in &ls {
        starts.push(n);
        n += count(&l.text);
    }
    let home = starts.iter().rposition(|s| *s < from).unwrap_or(0);
    let left = n - (to.min(n) - from.min(n)) + count(ins);
    let mut out = inner.to_string();
    for (i, l) in ls.iter().enumerate().rev() {
        let keep = |g: usize| g < from || g >= to;
        let cs: Vec<char> = l.text.chars().collect();
        let at = from.saturating_sub(starts[i]).min(cs.len());
        if cs.iter().enumerate().all(|(k, _)| keep(starts[i] + k)) && (i != home || ins.is_empty()) {
            continue;
        }
        let part = |r: Range<usize>| r.filter(|k| keep(starts[i] + k)).map(|k| cs[k]).collect::<String>();
        let ins = if i == home { ins } else { "" };
        let new = if l.words {
            text_xml(&format!("{}{ins}{}", part(0..at), part(at..cs.len())))
        } else {
            let raw = if part(0..cs.len()).is_empty() { "" } else { &inner[l.span.clone()] };
            if at == 0 { format!("{}{raw}", text_xml(ins)) } else { format!("{raw}{}", text_xml(ins)) }
        };
        let mut span = l.span.clone();
        // A run that holds nothing more goes, but for the one that keeps the look of an empty
        // paragraph
        if new.is_empty() && out[span.end..].starts_with("</w:r>") && (left > 0 || i != home) {
            let run = out[..span.start].rfind("<w:r>").max(out[..span.start].rfind("<w:r "));
            if let Some(s) = run {
                let gt = out[s..].find('>').map_or(s, |g| g + s + 1);
                if gt + rpr_at(&out, gt).len() == span.start {
                    span = s..span.end + 6;
                }
            }
        }
        out.replace_range(span, &new);
    }
    format!("{open}{ppr}{out}</w:p>")
}

/// `x` (the inside of a paragraph) cut after the letter `at` of its text (`at` > 0)
fn cut(x: &str, at: usize) -> (String, String) {
    let mut n = 0;
    for l in leaves(x) {
        let k = count(&l.text);
        if at <= n + k {
            if at == n + k || !l.words {
                return (x[..l.span.end].to_string(), x[l.span.end..].to_string());
            }
            let b = l.text.char_indices().nth(at - n).map_or(l.text.len(), |(i, _)| i);
            return (format!("{}{}", &x[..l.span.start], text_xml(&l.text[..b])), format!("{}{}", text_xml(&l.text[b..]), &x[l.span.end..]));
        }
        n += k;
    }
    (x.to_string(), String::new())
}

/// The elements that are open at the end of `x`: the name and the place of each
fn open_at_end(x: &str) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    let mut at = 0;
    while let Some(k) = x[at..].find('<').map(|k| k + at) {
        let gt = x[k..].find('>').map_or(x.len(), |g| g + k + 1);
        let tag = &x[k..gt];
        at = gt;
        if tag.starts_with("</") {
            out.pop();
        } else if !tag.ends_with("/>") {
            out.push((tag[1..].split(|c: char| c.is_whitespace() || c == '>').next().unwrap_or("").to_string(), k));
        }
    }
    out
}

/// The paragraph `p` cut in two after the letter `at` of its text: both halves have its properties,
/// and the runs keep their look and what stands in them. `None` when the place lies in an element
/// that cannot be in two paragraphs (a content control)
fn split(p: &str, at: usize) -> Option<(String, String)> {
    let (open, ppr, inner) = para_parts(p);
    if at == 0 {
        let look = look_of_empty(ppr, inner);
        let run = if look.is_empty() { String::new() } else { format!("<w:r>{look}</w:r>") };
        return Some((format!("{open}{ppr}{run}</w:p>"), format!("<w:p>{ppr}{inner}</w:p>")));
    }
    let (mut a, b) = cut(inner, at);
    let mut again = String::new();
    let stack = open_at_end(&a);
    for (name, i) in &stack {
        if !matches!(name.as_str(), "w:r" | "w:hyperlink" | "w:smartTag" | "w:ins" | "w:bdo" | "w:dir") {
            return None;
        }
        let gt = a[*i..].find('>')? + i + 1;
        again.push_str(&a[*i..gt]);
        if name == "w:r" {
            again.push_str(rpr_at(&a, gt));
        }
    }
    for (name, _) in stack.iter().rev() {
        a.push_str(&format!("</{name}>"));
    }
    // (a run with nothing left in it stays only as the look of an empty paragraph)
    let rest = match b.strip_prefix("</w:r>") {
        Some(rest) if stack.len() == 1 && !para_line(rest).is_empty() => rest.to_string(),
        _ => format!("{again}{b}"),
    };
    Some((format!("{open}{ppr}{a}</w:p>"), format!("<w:p>{ppr}{rest}</w:p>")))
}

/// A paragraph with the properties of `like`, the look of its last letter and the text `text`
fn new_para(like: &str, text: &str) -> String {
    let (_, ppr, inner) = para_parts(like);
    let look = pieces_of(inner).into_iter().rev().find_map(|p| match p {
        Piece::Run { rpr, text, .. } if !text.is_empty() => Some(rpr),
        _ => None,
    });
    let look = look.unwrap_or_else(|| look_of_empty(ppr, inner));
    format!("<w:p>{ppr}<w:r>{look}{}</w:r></w:p>", text_xml(text))
}

/// What changed between two texts, in letters: the range of the old one and what stands there now.
/// `at` is where the change begins, when it is known (the same letters can stand beside it)
fn change(old: &str, new: &str, at: Option<usize>) -> (usize, usize, String) {
    let (o, n): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
    let pre = o.iter().zip(&n).take_while(|(a, b)| a == b).count().min(at.unwrap_or(usize::MAX));
    let suf = o[pre..].iter().rev().zip(n[pre..].iter().rev()).take_while(|(a, b)| a == b).count();
    (pre, o.len() - suf, n[pre..n.len() - suf].iter().collect())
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

/// The content of a text box with the letters `from..to` of its text replaced by `ins`. The
/// paragraphs on both sides are joined, and cut at each line feed of `ins`, with what stands in
/// them; paragraphs of two cells are not joined, each keeps what is left of its text
fn edited_content(c: &str, from: usize, to: usize, ins: &str) -> String {
    let spans = paragraph_spans(c);
    if spans.is_empty() {
        return format!("{c}{}", ins.split('\n').map(|l| new_para("<w:p></w:p>", l)).collect::<String>());
    }
    let mut starts = Vec::new();
    let mut n = 0;
    for s in &spans {
        starts.push(n);
        n += count(&para_line(&c[s.clone()])) + 1;
    }
    let of = |at: usize| starts.iter().rposition(|s| *s <= at).unwrap_or(0);
    let (a, b) = (of(from), of(to));
    let end = |k: usize| starts.get(k + 1).map_or(n, |s| *s) - 1 - starts[k];
    let para = |k: usize| &c[spans[k].clone()];
    let (i, k) = (from - starts[a], to - starts[b]);
    let lines: Vec<&str> = ins.split('\n').collect();
    let mut out = c.to_string();
    let joins = (a..b).all(|k| c[spans[k].end..spans[k + 1].start].trim().is_empty());
    if joins {
        let whole = if a == b {
            if lines.len() == 1 {
                put(para(a), i, k, ins)
            } else {
                put(para(a), i, k, "")
            }
        } else {
            let (first, last) = (put(para(a), i, end(a), ""), put(para(b), 0, k, ""));
            let (open, ppr, x) = para_parts(&first);
            let one = format!("{open}{ppr}{x}{}</w:p>", para_parts(&last).2);
            if lines.len() == 1 { put(&one, i, i, ins) } else { one }
        };
        let new = if lines.len() == 1 {
            whole
        } else {
            let (x, y) = split(&whole, i).unwrap_or_else(|| {
                let t = para_line(&whole);
                let b = t.char_indices().nth(i).map_or(t.len(), |(b, _)| b);
                (put(&whole, i, count(&t), ""), new_para(&whole, &t[b..]))
            });
            let mid: String = lines[1..lines.len() - 1].iter().map(|l| new_para(&whole, l)).collect();
            format!("{}{mid}{}", put(&x, i, i, lines[0]), put(&y, 0, 0, lines[lines.len() - 1]))
        };
        out.replace_range(spans[a].start..spans[b].end, &new);
        return out;
    }
    // From the last to the first: the head of the last one goes, those between go or are emptied (a
    // cell keeps one paragraph, `CT_Tc`), and what is typed stands in the first
    out.replace_range(spans[b].clone(), &put(para(b), 0, k, ""));
    for m in (a + 1..b).rev() {
        let s = spans[m].clone();
        let before = out[..s.start].trim_end();
        let sole = (before.ends_with("<w:tc>") || before.ends_with("</w:tcPr>") || before.ends_with("</w:tbl>") || before.ends_with("<w:sdtContent>"))
            && !out[s.end..].starts_with("<w:p");
        let new = if sole { put(para(m), 0, end(m), "") } else { String::new() };
        out.replace_range(s, &new);
    }
    let first = put(para(a), i, end(a), lines[0]);
    let more: String = lines[1..].iter().map(|l| new_para(&first, l)).collect();
    out.replace_range(spans[a].clone(), &format!("{first}{more}"));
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
        let text = if now != line {
            let (from, to, ins) = change(&line, &now, None);
            put(&copy[sc[j].clone()], from, to, &ins)
        } else {
            new[b.clone()].to_string()
        };
        edits.push((sc[j].clone(), text));
    }
    edits.sort_by_key(|x| std::cmp::Reverse(x.0.start));
    let mut out = copy.to_string();
    for (r, t) in edits {
        out.replace_range(r, &t);
    }
    Some(out)
}

/// The text of a content, one line for each paragraph
fn flat(c: &str) -> String {
    paragraph_spans(c).into_iter().map(|s| para_line(&c[s])).collect::<Vec<_>>().join("\n")
}

/// The anchor with the text of its text box made `text` (one line for each paragraph), in the
/// drawing and in the copy for older readers. `at` is the letter where the change begins, when it
/// is known. `None` when the anchor has no text box
pub fn edited_text_box(a: &str, text: &str, at: Option<usize>) -> Option<String> {
    let r = content_range(a, 0)?;
    let was = flat(&a[r.clone()]);
    let (from, to, ins) = change(&was, text, at);
    if from == to && ins.is_empty() {
        return Some(a.to_string());
    }
    let new = edited_content(&a[r.clone()], from, to, &ins);
    let mut out = a.to_string();
    // the copy first (it stands behind), so the first range stays where it is
    if let Some(f) = out[r.end..].find("<mc:Fallback").map(|k| k + r.end) {
        if let Some(fr) = content_range(&out, f) {
            let copy = if flat(&out[fr.clone()]) == was {
                edited_content(&out[fr.clone()], from, to, &ins)
            } else {
                edited_copy(&a[r.clone()], &new, &out[fr.clone()]).unwrap_or_else(|| new.clone())
            };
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
    Run { open: String, rpr: String, rest: String, text: String },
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
        out.push(Piece::Run { open, rpr, rest: after.to_string(), text: para_line(after) });
        at = end;
        raw_from = end;
    }
    if raw_from < inner.len() {
        out.push(Piece::Raw(inner[raw_from..].to_string()));
    }
    out
}

/// `inner` with the run that holds the letters on both sides of `at` cut in two there
fn run_cut(inner: &str, at: usize) -> String {
    if at == 0 || at >= count(&para_line(inner)) {
        return inner.to_string();
    }
    let (a, b) = cut(inner, at);
    match open_at_end(&a).last() {
        Some((name, i)) if name == "w:r" && !b.starts_with("</w:r>") => {
            let gt = a[*i..].find('>').map_or(*i, |g| g + i + 1);
            format!("{a}</w:r>{}{}{b}", &a[*i..gt], rpr_at(&a, gt))
        }
        _ => inner.to_string(),
    }
}

/// The paragraph `p` with the letters `from..to` of its text (characters) changed, and its
/// alignment and list when they are given
fn format_para(p: &str, from: usize, to: usize, changes: &[RunChange], align: Option<&str>, list: Option<BoxList>) -> String {
    let (open, ppr, inner) = para_parts(p);
    let mut ppr = ppr.to_string();
    if let Some(a) = align {
        ppr = paragraph_properties_aligned(&ppr, a);
    }
    if let Some(l) = list {
        ppr = paragraph_properties_listed(&ppr, l);
    }
    if from >= to || changes.is_empty() {
        return format!("{open}{ppr}{inner}</w:p>");
    }
    let mut out = String::new();
    let mut at = 0usize;
    for piece in pieces_of(&run_cut(&run_cut(inner, to), from)) {
        match piece {
            Piece::Raw(s) => out.push_str(&s),
            Piece::Run { open, rpr, rest, text } => {
                let n = count(&text);
                let inside = n > 0 && at >= from && at + n <= to;
                at += n;
                let rpr = if inside { changes.iter().fold(rpr, |x, c| run_properties_changed(&x, c)) } else { rpr };
                out.push_str(&format!("{open}{rpr}{rest}</w:r>"));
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
    if let Some(fb) = out[r.end..].find("<mc:Fallback").map(|k| k + r.end) {
        if let Some(fr) = content_range(&out, fb) {
            let copy = if flat(&out[fr.clone()]) == flat(&a[r.clone()]) {
                formatted_content(&out[fr.clone()], f)
            } else {
                edited_copy(&a[r.clone()], &new, &out[fr.clone()]).unwrap_or_else(|| new.clone())
            };
            out.replace_range(fr, &copy);
        }
    }
    out.replace_range(r, &new);
    Some(out)
}
