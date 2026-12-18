//! **Reading and writing tracked changes** (ECMA-376 17.13.5, "Revisions").
//!
//! The model is in `typeset::revision`. This is the part that knows the
//! file: how a `w:ins`, a `w:del`, a `w:pPrChange` and the others are read
//! into [`typeset::Revision`]s and written back. Every revision element has
//! the attributes `w:id`, `w:author` and `w:date` (`CT_TrackChange`,
//! 17.13.5); `w:id` is written again from a counter so that the numbers in a
//! saved file are always unique, and everything else is written as it was
//! read.

use std::cell::RefCell;

use typeset::{CharFormat, RevKind, Revision, Run};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

use super::read::{esc, local, unesc};

thread_local! {
    /// The authors in the order they first appear in the file being read: the
    /// palette colour of an author is its place here
    static AUTHORS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

thread_local! {
    /// The `w:id` of the last revision element written. Every package starts
    /// at 0 ([`reset_ids`]) and every element takes the next number, so the
    /// numbers are unique in the whole package
    static NEXT_ID: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Start numbering the revision elements of a package to be written
pub(super) fn reset_ids() {
    NEXT_ID.with(|c| c.set(0));
}

/// The next `w:id` for a revision element
pub(super) fn next_id() -> usize {
    NEXT_ID.with(|c| {
        c.set(c.get() + 1);
        c.get()
    })
}

/// Forget the authors: a new file is read
pub(super) fn reset_authors() {
    AUTHORS.with(|a| a.borrow_mut().clear());
}

/// The place of `author` among the authors seen so far (added when new)
pub(super) fn author_no(author: &str) -> usize {
    AUTHORS.with(|a| {
        let mut a = a.borrow_mut();
        match a.iter().position(|x| x == author) {
            Some(i) => i,
            None => {
                a.push(author.to_string());
                a.len() - 1
            }
        }
    })
}

/// A revision from the attributes of its element (`w:id`, `w:author`,
/// `w:date` and whatever else the element states). `inner` is the XML of the
/// children and `xmlns` the namespace declarations they need
pub(super) fn revision_of(e: &BytesStart, kind: RevKind, inner: String, xmlns: String) -> Revision {
    let (mut id, mut author, mut date) = (String::new(), String::new(), None);
    let mut attrs = Vec::new();
    for a in e.attributes().flatten() {
        let key = String::from_utf8_lossy(a.key.as_ref()).to_string();
        let val = String::from_utf8_lossy(&a.value).to_string();
        // Namespace declarations are not attributes of the change
        if key == "xmlns" || key.starts_with("xmlns:") {
            continue;
        }
        match std::str::from_utf8(local(a.key.as_ref())).unwrap_or("") {
            "id" => id = val,
            "author" => author = unesc(&val),
            "date" => date = Some(unesc(&val)),
            // The other attributes of these elements are all in the
            // WordprocessingML namespace (`w:vMerge`, `w:original`); a file that
            // names the namespace with another prefix gets `w:` as the document
            // we write declares it
            other => {
                let key = if key.starts_with("xml:") { key } else { format!("w:{other}") };
                attrs.push((key, val))
            }
        }
    }
    Revision {
        kind,
        id,
        author_no: author_no(&author),
        author,
        date,
        attrs,
        inner,
        xmlns,
    }
}

/// The text between the opening tag and the closing tag of one element
pub(super) fn inner_of(raw: &str) -> String {
    match (raw.find('>'), raw.rfind("</")) {
        (Some(i), Some(j)) if i < j && !raw[..i].ends_with('/') => raw[i + 1..j].to_string(),
        _ => String::new(),
    }
}

// ---------------------------------------------------------------- reading deleted content

/// **The runs of deleted content**, for the layout to draw. `raw` is a
/// `w:del` or `w:moveFrom` element. Text (`w:delText`, `w:t`), tabs and line
/// breaks are read, with the run properties that show (bold, italic,
/// underline, size, colour, face); a picture, a note mark or a field in the
/// deleted content stays in the raw XML only.
pub(super) fn deleted_runs(raw: &str) -> Vec<Run> {
    let mut r = Reader::from_str(raw);
    r.config_mut().trim_text(false);
    let mut out: Vec<Run> = Vec::new();
    let mut in_rpr = false;
    let mut in_text = false;
    let mut fmt = CharFormat::default();
    let mut size: Option<f32> = None;
    let (mut ea, mut latin): (Option<String>, Option<String>) = (None, None);
    let mut text = String::new();
    let mut buf = Vec::new();
    let flush = |out: &mut Vec<Run>, text: &mut String, fmt: &CharFormat, size: Option<f32>,
                 ea: &Option<String>, latin: &Option<String>| {
        if text.is_empty() {
            return;
        }
        let t = std::mem::take(text);
        let font = if typeset::font::east_asian_text(&t, false) {
            ea.clone().or_else(|| latin.clone())
        } else {
            latin.clone().or_else(|| ea.clone())
        };
        out.push(Run { text: t, size_pt: size, font, fmt: fmt.clone() });
    };
    loop {
        let ev = r.read_event_into(&mut buf).map(|e| e.into_owned());
        let is_start = matches!(ev, Ok(Event::Start(_)));
        match ev {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                let n = local(e.name().as_ref()).to_vec();
                let on = |e: &BytesStart| {
                    !matches!(super::read::attr(e, "val").as_deref(), Some("0" | "false" | "off"))
                };
                match n.as_slice() {
                    b"r" => {
                        flush(&mut out, &mut text, &fmt, size, &ea, &latin);
                        fmt = CharFormat::default();
                        size = None;
                        ea = None;
                        latin = None;
                    }
                    b"rPr" => in_rpr = is_start,
                    b"b" if in_rpr => fmt.bold = on(&e),
                    b"i" if in_rpr => fmt.italic = on(&e),
                    b"u" if in_rpr => fmt.underline = super::read::attr(&e, "val").as_deref() != Some("none"),
                    b"strike" if in_rpr => fmt.strike = on(&e),
                    b"color" if in_rpr => {
                        fmt.color = super::read::attr(&e, "val").filter(|v| !v.is_empty() && v != "auto")
                    }
                    b"sz" if in_rpr => {
                        size = super::read::attr(&e, "val").and_then(|v| v.parse::<f32>().ok()).map(|h| h / 2.0)
                    }
                    b"rFonts" if in_rpr => {
                        ea = super::read::attr(&e, "eastAsia").filter(|s| !s.is_empty());
                        latin = super::read::attr(&e, "ascii")
                            .or_else(|| super::read::attr(&e, "hAnsi"))
                            .filter(|s| !s.is_empty());
                    }
                    b"delText" | b"t" if is_start => in_text = true,
                    b"tab" if !in_rpr => text.push('\t'),
                    b"br" | b"cr" if !in_rpr => {
                        if super::read::attr(&e, "type").as_deref().unwrap_or("textWrapping") == "textWrapping" {
                            text.push('\n');
                        }
                    }
                    b"noBreakHyphen" if !in_rpr => text.push('\u{2011}'),
                    _ => {}
                }
            }
            Ok(Event::Text(t)) if in_text => {
                if let Ok(s) = t.unescape() {
                    text.push_str(&s);
                }
            }
            Ok(Event::End(e)) => match local(e.name().as_ref()) {
                b"delText" | b"t" => in_text = false,
                b"rPr" => in_rpr = false,
                b"r" => flush(&mut out, &mut text, &fmt, size, &ea, &latin),
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    flush(&mut out, &mut text, &fmt, size, &ea, &latin);
    out
}

// ---------------------------------------------------------------- writing

/// ` w:id="…" w:author="…" w:date="…"` and the other attributes
pub(super) fn attrs_xml(rev: &Revision, id: usize) -> String {
    let mut s = format!(r#" w:id="{id}""#);
    if !rev.author.is_empty() {
        s.push_str(&format!(r#" w:author="{}""#, esc(&rev.author)));
    }
    if let Some(d) = &rev.date {
        s.push_str(&format!(r#" w:date="{}""#, esc(d)));
    }
    for (k, v) in &rev.attrs {
        s.push_str(&format!(r#" {k}="{v}""#));
    }
    s
}

/// The opening tag of a revision element that holds runs (`w:ins`, `w:moveTo`)
pub(super) fn open_tag(rev: &Revision, id: usize) -> String {
    format!("<w:{}{}{}>", rev.kind.tag(), attrs_xml(rev, id), rev.xmlns)
}

pub(super) fn close_tag(rev: &Revision) -> String {
    format!("</w:{}>", rev.kind.tag())
}

/// A whole revision element: the old properties of a change of properties, or
/// an empty one (`w:cellIns`, the mark of a paragraph)
pub(super) fn element_xml(rev: &Revision, id: usize) -> String {
    if rev.inner.is_empty() {
        format!("<w:{}{}{}/>", rev.kind.tag(), attrs_xml(rev, id), rev.xmlns)
    } else {
        format!("{}{}{}", open_tag(rev, id), rev.inner, close_tag(rev))
    }
}

/// The raw XML of a deleted span with its `w:id` replaced (the id of the
/// element's own opening tag only)
pub(super) fn renumber_raw(raw: &str, id: usize) -> String {
    let head_end = raw.find('>').unwrap_or(raw.len());
    let head = &raw[..head_end];
    // `:id="…"` with the prefix of the file
    let Some(at) = head.find(":id=\"") else { return raw.to_string() };
    let vstart = at + ":id=\"".len();
    let Some(len) = head[vstart..].find('"') else { return raw.to_string() };
    format!("{}{}{}", &raw[..vstart], id, &raw[vstart + len..])
}

// ---------------------------------------------------------------- old properties

/// **The old properties of a change of properties, read from the XML the file
/// had** (`typeset::OldProps`). The properties are read by the reader of the
/// document: a one-paragraph document is made around them and read, so that
/// they mean what they mean in a file
#[derive(Debug, Clone, Copy, Default)]
pub struct DocxProps;

const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

fn one_paragraph(body: &str, xmlns: &str) -> Option<typeset::Paragraph> {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="{W_NS}"{xmlns}><w:body>{body}</w:body></w:document>"#
    );
    let (doc, _) = super::read::parse_document_xml(&xml);
    let p = doc.paragraphs().next().cloned();
    p
}

impl typeset::OldProps for DocxProps {
    fn run(&self, rpr: &str, xmlns: &str) -> Option<(Option<f32>, Option<String>, CharFormat)> {
        let p = one_paragraph(&format!("<w:p><w:r>{rpr}<w:t>x</w:t></w:r></w:p>"), xmlns)?;
        let r = p.runs.into_iter().find(|r| r.text == "x")?;
        Some((r.size_pt, r.font, r.fmt))
    }

    fn para(&self, ppr: &str, xmlns: &str) -> Option<typeset::Paragraph> {
        let mut p = one_paragraph(&format!("<w:p>{ppr}<w:r><w:t>x</w:t></w:r></w:p>"), xmlns)?;
        p.runs.clear();
        Some(p)
    }
}
