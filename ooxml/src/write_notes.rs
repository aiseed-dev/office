//! The parts of footnotes and endnotes (`word/footnotes.xml`, `word/endnotes.xml`; ECMA-376
//! 17.11). A note of the file that was edited is written again in its place: the paragraphs that
//! did not change stay as they were, and so do the number at the head of the note and every
//! other note, the separators included.

use typeset::{Document, Footnote, Paragraph};

/// The range of the element that starts at or after `from` with the local tag `<w:tag`
fn elements(xml: &str) -> Vec<(String, std::ops::Range<usize>)> {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_str(xml);
    let mut out = Vec::new();
    loop {
        let at = r.buffer_position() as usize;
        match r.read_event() {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                if r.read_to_end(e.name()).is_err() {
                    break;
                }
                out.push((name, at..r.buffer_position() as usize));
            }
            Ok(Event::Empty(e)) => out.push((String::from_utf8_lossy(e.local_name().as_ref()).into_owned(), at..r.buffer_position() as usize)),
            Ok(Event::Eof | Event::End(_)) | Err(_) => break,
            _ => {}
        }
    }
    out
}

/// The runs that show the note's own number (`w:footnoteRef`, 17.11.6; `w:endnoteRef`, 17.11.1)
fn number_runs(para: &str) -> String {
    let mut out = String::new();
    for mark in ["<w:footnoteRef", "<w:endnoteRef"] {
        for (i, _) in para.match_indices(mark) {
            if !para[i + mark.len()..].starts_with(['/', ' ', '>']) {
                continue;
            }
            let open = ["<w:r>", "<w:r "].iter().filter_map(|t| para[..i].rfind(t)).max();
            if let (Some(a), Some(b)) = (open, para[i..].find("</w:r>")) {
                out.push_str(&para[a..i + b + "</w:r>".len()]);
            }
        }
    }
    out
}

/// Puts runs at the head of a written paragraph, after its properties
pub(super) fn at_head(para: &str, runs: &str) -> String {
    let Some(open) = para.find('>').map(|i| i + 1) else { return para.to_string() };
    if para[..open].ends_with("/>") {
        return format!("{}>{runs}</w:p>{}", &para[..open - 2], &para[open..]);
    }
    let at = if para[open..].starts_with("<w:pPr>") { para.find("</w:pPr>").map_or(open, |i| i + "</w:pPr>".len()) } else { open };
    format!("{}{runs}{}", &para[..at], &para[at..])
}

/// The text of a note with the paragraphs `now`, from its text in the file and the paragraphs that
/// were read from it. `write` writes one paragraph
fn note_text(inner: &str, was: &[Paragraph], now: &[Paragraph], write: &mut dyn FnMut(&Paragraph) -> String) -> String {
    let kids = elements(inner);
    let paras: Vec<usize> = kids.iter().enumerate().filter(|(_, (n, _))| n == "p").map(|(i, _)| i).collect();
    // (Paragraphs in a content control round blocks are not children of the note)
    if paras.len() != was.len() || was.is_empty() {
        let runs = number_runs(inner);
        return now.iter().enumerate().map(|(i, p)| if i == 0 { at_head(&write(p), &runs) } else { write(p) }).collect();
    }
    let prints = |ps: &[Paragraph]| ps.iter().map(|p| p.fingerprint()).collect::<Vec<_>>();
    let (a, b) = (prints(was), prints(now));
    let least = a.len().min(b.len());
    let head = (0..least).take_while(|&i| a[i] == b[i]).count();
    let tail = (0..least - head).take_while(|&i| a[a.len() - 1 - i] == b[b.len() - 1 - i]).count();
    let gone = &paras[head..paras.len() - tail];
    let mut runs: String = gone.iter().map(|&k| number_runs(&inner[kids[k].1.clone()])).collect();
    let mut new = String::new();
    for p in &now[head..now.len() - tail] {
        let x = write(p);
        new.push_str(&at_head(&x, &std::mem::take(&mut runs)));
    }
    // Where the new paragraphs go: in place of the first one that went, or after those that stayed
    let at = match gone.first() {
        Some(&k) => kids[k].1.start,
        None if head > 0 => kids[paras[head - 1]].1.end,
        None => kids[paras[0]].1.start,
    };
    let mut out = String::from(&inner[..at]);
    out.push_str(&new);
    let mut from = at;
    for (i, &k) in gone.iter().chain(paras[paras.len() - tail..].first()).enumerate() {
        let r = kids[k].1.clone();
        out.push_str(&inner[from..r.start]);
        if i < gone.len() {
            from = r.end;
        } else {
            // The number of a note whose first paragraphs were deleted stands in the next one
            out.push_str(&at_head(&inner[r.clone()], &runs));
            from = r.end;
        }
    }
    out.push_str(&inner[from..]);
    out
}

/// The part with the edited notes of the document written into it
pub(super) fn with_edits(part: &str, doc: &Document, before: &[Footnote], endnote: bool, write: &mut dyn FnMut(&Paragraph) -> String) -> String {
    let edited: Vec<&Footnote> = doc.footnotes.iter().filter(|n| n.edited && !n.added && n.endnote == endnote).collect();
    if edited.is_empty() {
        return part.to_string();
    }
    let tag = if endnote { "<w:endnote " } else { "<w:footnote " };
    let close = if endnote { "</w:endnote>" } else { "</w:footnote>" };
    let mut out = String::with_capacity(part.len());
    let mut rest = part;
    let mut new = String::new();
    while let Some(i) = rest.find(tag) {
        let Some(open) = rest[i..].find('>').map(|o| i + o + 1) else { break };
        out.push_str(&rest[..open]);
        let id = rest[i..open].split("w:id=\"").nth(1).and_then(|s| s.split('"').next()).unwrap_or("");
        let end = rest[open..].find(close).map(|e| open + e);
        rest = &rest[open..];
        let (Some(end), false) = (end, out.ends_with("/>")) else { continue };
        let inner = &rest[..end - open];
        let now = edited.iter().find(|n| n.id == id);
        let was = before.iter().find(|n| n.endnote == endnote && n.id == id);
        if let (Some(now), Some(was)) = (now, was) {
            let text = note_text(inner, &was.paragraphs, &now.paragraphs, write);
            if text != inner {
                new.push_str(&text);
            }
            out.push_str(&text);
        } else {
            out.push_str(inner);
        }
        rest = &rest[inner.len()..];
    }
    out.push_str(rest);
    declare(out, &new)
}

/// The root of a part declares the prefixes that the text written into it uses
pub(super) fn declare(part: String, new: &str) -> String {
    const ALL: [(&str, &str); 6] = [
        ("r", "http://schemas.openxmlformats.org/officeDocument/2006/relationships"),
        ("wp", "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"),
        ("a", "http://schemas.openxmlformats.org/drawingml/2006/main"),
        ("pic", "http://schemas.openxmlformats.org/drawingml/2006/picture"),
        ("mc", "http://schemas.openxmlformats.org/markup-compatibility/2006"),
        ("w14", "http://schemas.microsoft.com/office/word/2010/wordml"),
    ];
    let Some(at) = part.find("<w:footnotes").or_else(|| part.find("<w:endnotes")) else { return part };
    let Some(end) = part[at..].find('>').map(|e| at + e) else { return part };
    let root = &part[at..end];
    let end = if root.ends_with('/') { end - 1 } else { end };
    let add: String = ALL
        .iter()
        .filter(|(p, _)| (new.contains(&format!("<{p}:")) || new.contains(&format!(" {p}:"))) && !root.contains(&format!("xmlns:{p}=")))
        .map(|(p, u)| format!(" xmlns:{p}=\"{u}\""))
        .collect();
    format!("{}{add}{}", &part[..end], &part[end..])
}

/// The highest number `n` of the ids `<stem>n` in the relationships of a part
pub(super) fn highest(rels: &str, stem: &str) -> usize {
    rels.match_indices(&format!("Id=\"{stem}"))
        .filter_map(|(i, m)| rels[i + m.len()..].split('"').next()?.parse().ok())
        .max()
        .unwrap_or(0)
}

/// The relationships of a part with some more; those this program added at an earlier save and
/// the part no longer names are taken out
pub(super) fn merge_rels(orig: Option<&str>, add: &str, part: &str) -> String {
    let mut out = orig.map_or_else(
        || "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"></Relationships>".to_string(),
        str::to_string,
    );
    let mut from = 0;
    while let Some(i) = out[from..].find("<Relationship Id=\"rIdJO").map(|i| from + i) {
        let Some(e) = out[i..].find("/>").map(|e| i + e + 2) else { break };
        let id = out[i + "<Relationship Id=\"".len()..e].split('"').next().unwrap_or("");
        if part.contains(&format!("\"{id}\"")) { from = e } else { out.replace_range(i..e, "") }
    }
    match out.rfind("</Relationships>") {
        Some(p) => out.insert_str(p, add),
        None => if let Some(p) = out.rfind("/>") {
            out.replace_range(p..p + 2, &format!(">{add}</Relationships>"));
        },
    }
    out
}

/// The document with the notes that the original does not hold marked as added, and with ids a
/// docx can have (`w:id` is a whole number, 17.11.2)
pub(super) fn as_added(doc: &Document, before: &[Footnote]) -> Option<Document> {
    let missing = |n: &Footnote| !n.added && !before.iter().any(|b| b.endnote == n.endnote && b.id == n.id);
    if !doc.footnotes.iter().any(missing) {
        return None;
    }
    let number = |id: &str| id.parse::<i64>().ok().filter(|i| *i > 0);
    let mut next = doc.footnotes.iter().map(|n| n.id.as_str()).chain(doc.note_ids_taken.iter().map(|(i, _)| i.as_str())).filter_map(number).max().unwrap_or(0) + 1;
    let mut out = doc.clone();
    let mut ids: std::collections::HashMap<(String, bool), String> = Default::default();
    for n in out.footnotes.iter_mut().filter(|n| missing(n)) {
        n.added = true;
        if number(&n.id).is_none() {
            ids.insert((std::mem::replace(&mut n.id, next.to_string()), n.endnote), next.to_string());
            next += 1;
        }
    }
    let rename = |p: &mut Paragraph| {
        for f in p.runs.iter_mut().filter_map(|r| r.fmt.footnote.as_mut()) {
            if let Some(id) = ids.get(&(f.id.clone(), f.endnote)) {
                f.id = id.clone();
            }
        }
    };
    if !ids.is_empty() {
        for b in &mut out.blocks {
            match b {
                typeset::Block::Para(p) => rename(p),
                typeset::Block::Table(t) => t.for_each_paragraph_mut(&mut |p| rename(p)),
            }
        }
    }
    Some(out)
}
