//! **Replacing text in a docx or an xlsx without writing the file again from the model.**
//!
//! Folder-wide replace changes the text and nothing else. So this does not read the file with
//! the engine and write it back. It finds the text nodes of the XML parts, replaces inside
//! them, and writes the zip again with every other entry copied as it is (same names, same
//! order, the compressed bytes untouched). Inside a changed part, only the bytes of the changed
//! text nodes are different.
//!
//! The scanner here is shared with the OpenDocument patcher (`odt::replace`). A format gives a
//! set of [`Rules`]: which elements are paragraphs, which hold text, which break the flow of
//! text inside a paragraph.
//!
//! # What is replaced
//!
//! docx (ECMA-376 Part 1):
//! - the text of a run, `w:t` in `w:r` in `w:p` (17.3.3.31 for `w:t`, 17.3.1.22 for `w:p`),
//!   in the body, headers, footers, footnotes, endnotes and comments (parts `word/document.xml`,
//!   `header*.xml`, `footer*.xml`, `footnotes.xml`, `endnotes.xml`, `comments.xml`), in table
//!   cells and in text boxes (`w:txbxContent`, which holds paragraphs);
//! - the text a field shows (its result runs are ordinary `w:t`);
//! - NOT the field code `w:instrText` (17.16.13), NOT deleted text `w:delText` (17.13.5.14),
//!   NOT the phonetic text of ruby `w:rt` (17.3.3.25).
//!
//! xlsx (ECMA-376 Part 1):
//! - the strings of the shared string table (`sst/si`, 18.4.8), where a string is `t` (18.4.12)
//!   or runs `r` (18.4.4) with `t`; all the cells that use a shared string change together;
//! - inline strings (`is`, 18.3.1.53, the same content as `si`) in the sheets;
//! - NOT the phonetic runs `rPh` (18.4.6), NOT numbers `v`, NOT formulas `f`.
//!
//! A word that Word split over runs with different formatting is found in the text of the
//! whole paragraph. The replacement goes into the run where the match starts and takes that
//! run's formatting; the rest of the matched text is removed from the following runs
//! ([`face::replace::replace_segments`]).
//!
//! A match never crosses something that is not text in the flow: a tab, a line break, a
//! symbol, a picture, a note reference, a field mark (`w:tab`, `w:br`, `w:cr`, `w:sym`,
//! `w:drawing`, `w:footnoteReference`, `w:fldChar` and the like).
pub use face::replace::{Patched, Skip};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use std::io::{Cursor, Read, Write};

/// What an element means to the replace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Nothing special
    Other,
    /// A paragraph: its text nodes are searched as one text
    Para,
    /// An element that holds the text of one run. `preserve` is true when the start tag already
    /// has `xml:space`
    Text { preserve: bool },
    /// Something that is not text and stops a match from running over it (at its start and
    /// at its end)
    Barrier,
    /// Content that is not part of the paragraph around it (a frame, a note): text directly
    /// inside it belongs to no paragraph, and the paragraphs inside it are separate
    Container,
    /// A subtree whose text is never replaced
    Excluded,
    /// A subtree that repeats content found elsewhere (`mc:Fallback`): replaced, not counted
    Dup,
    /// A table cell (OpenDocument). `ok` is false for a number, a date or a formula
    Cell { ok: bool },
}

/// How one format is read.
pub trait Rules {
    /// The role of an element. `name` is the qualified name as written (`w:p`)
    fn role(&self, name: &[u8], e: &BytesStart) -> Role;
    /// True when the text directly inside a paragraph is the text (OpenDocument). False when
    /// only the text of a [`Role::Text`] element counts (WordprocessingML, SpreadsheetML)
    fn direct_text(&self) -> bool {
        false
    }
    /// The text as it is written into the XML
    fn encode(&self, s: &str) -> String {
        quick_xml::escape::partial_escape(s).into_owned()
    }
    /// A quick look at a part before it is parsed: false when it cannot hold any text to replace
    fn worth(&self, _xml: &[u8]) -> bool {
        true
    }
}

struct Node {
    start: usize,
    end: usize,
    text: String,
    /// Where `xml:space` goes into the start tag of the element: set when the element is
    /// a [`Role::Text`] without it
    space_at: Option<usize>,
}

struct Chunk {
    nodes: Vec<usize>,
    dup: bool,
}

enum Ctx {
    /// A paragraph: the finished chunks of text nodes and the one being filled
    Para { chunks: Vec<Vec<usize>>, dup: bool },
    /// Inside a [`Role::Container`], outside any paragraph
    Blind,
}

#[derive(Default)]
struct Frame {
    ctx: bool,
    excluded: bool,
    dup: bool,
    cell: bool,
    barrier: bool,
}

fn close_chunk(ctxs: &mut [Ctx]) {
    if let Some(Ctx::Para { chunks, .. }) = ctxs.last_mut() {
        if chunks.last().is_some_and(|c| !c.is_empty()) {
            chunks.push(Vec::new());
        }
    }
}

/// Finds the text nodes of one XML part and groups them into the runs of text that a match can
/// span. `None` when the part holds no text to look at or is not well formed.
fn scan(xml: &[u8], rules: &dyn Rules) -> Option<(Vec<Node>, Vec<Chunk>)> {
    if !rules.worth(xml) {
        return None;
    }
    let mut reader = Reader::from_reader(xml);
    let mut nodes: Vec<Node> = Vec::new();
    let mut chunks: Vec<Chunk> = Vec::new();
    let mut ctxs: Vec<Ctx> = Vec::new();
    let mut frames: Vec<Frame> = Vec::new();
    let mut cells: Vec<bool> = Vec::new(); // true = blocked
    let (mut excluded, mut dup) = (0usize, 0usize);
    let mut pending: Option<(Option<usize>, bool)> = None; // (space_at, preserve)
    let mut pos = 0usize;
    loop {
        let ev = match reader.read_event() {
            Ok(ev) => ev,
            Err(_) => return None, // not well formed: leave the part alone
        };
        let (from, to) = (pos, reader.buffer_position() as usize);
        pos = to;
        match ev {
            Event::Eof => break,
            Event::Start(ref e) | Event::Empty(ref e) => {
                let is_start = matches!(ev, Event::Start(_));
                let name = e.name();
                let role = rules.role(name.as_ref(), e);
                let mut f = Frame::default();
                match role {
                    Role::Para => {
                        close_chunk(&mut ctxs);
                        if is_start {
                            ctxs.push(Ctx::Para { chunks: vec![Vec::new()], dup: dup > 0 });
                            f.ctx = true;
                        }
                    }
                    Role::Container => {
                        close_chunk(&mut ctxs);
                        if is_start {
                            ctxs.push(Ctx::Blind);
                            f.ctx = true;
                        }
                    }
                    Role::Barrier => {
                        close_chunk(&mut ctxs);
                        f.barrier = true;
                    }
                    Role::Excluded => {
                        close_chunk(&mut ctxs);
                        if is_start {
                            excluded += 1;
                            f.excluded = true;
                        }
                    }
                    Role::Dup => {
                        if is_start {
                            dup += 1;
                            f.dup = true;
                        }
                    }
                    Role::Cell { ok } => {
                        if is_start {
                            cells.push(!ok);
                            f.cell = true;
                        }
                    }
                    Role::Text { preserve } => {
                        if is_start {
                            let at = from + 1 + name.as_ref().len();
                            pending = Some((if preserve { None } else { Some(at) }, preserve));
                        }
                    }
                    Role::Other => {}
                }
                if is_start {
                    frames.push(f);
                }
            }
            Event::End(ref e) => {
                if let Some(f) = frames.pop() {
                    if f.barrier {
                        close_chunk(&mut ctxs);
                    }
                    if f.excluded {
                        excluded -= 1;
                    }
                    if f.dup {
                        dup -= 1;
                    }
                    if f.cell {
                        cells.pop();
                    }
                    if f.ctx {
                        if let Some(Ctx::Para { chunks: cs, dup }) = ctxs.pop() {
                            for c in cs.into_iter().filter(|c| !c.is_empty()) {
                                chunks.push(Chunk { nodes: c, dup });
                            }
                        }
                        close_chunk(&mut ctxs);
                    }
                }
                let _ = e;
                pending = None;
            }
            Event::CData(_) => close_chunk(&mut ctxs),
            Event::Text(ref t) => {
                let held = pending.take();
                let wanted = held.is_some() || rules.direct_text();
                let in_para = matches!(ctxs.last(), Some(Ctx::Para { .. }));
                let blocked = cells.last().copied().unwrap_or(false);
                if !wanted || !in_para || excluded > 0 || blocked {
                    continue;
                }
                let raw = t.as_ref();
                let ok = std::str::from_utf8(raw)
                    .ok()
                    .and_then(|s| quick_xml::escape::unescape(s).ok().map(|c| c.into_owned()));
                match ok {
                    Some(text) if !text.is_empty() => {
                        let idx = nodes.len();
                        nodes.push(Node {
                            start: from,
                            end: to,
                            text,
                            space_at: held.and_then(|(at, _)| at),
                        });
                        if let Some(Ctx::Para { chunks, .. }) = ctxs.last_mut() {
                            if let Some(c) = chunks.last_mut() {
                                c.push(idx);
                            }
                        }
                    }
                    Some(_) => {}
                    None => close_chunk(&mut ctxs), // an entity we do not know: leave this text
                }
            }
            _ => {}
        }
    }
    Some((nodes, chunks))
}

/// The text of one XML part, a line for each run of text (a paragraph, or part of one between
/// tabs and line breaks). The folder search reads the formats this module replaces in through
/// this, so that what the search finds is what the replace changes.
pub fn text_xml(xml: &[u8], rules: &dyn Rules) -> String {
    let Some((nodes, chunks)) = scan(xml, rules) else { return String::new() };
    let mut out = String::new();
    for c in chunks.iter().filter(|c| !c.dup) {
        for &i in &c.nodes {
            out.push_str(&nodes[i].text);
        }
        out.push('\n');
    }
    out
}

/// Patches one XML part. Returns the number of places replaced (not counting repeated
/// content) and the new bytes, or `None` when the part does not change.
pub fn patch_xml(xml: &[u8], rules: &dyn Rules, term: &str, repl: &str, case: bool) -> (usize, Option<Vec<u8>>) {
    let Some((nodes, chunks)) = scan(xml, rules) else { return (0, None) };
    // Replace, paragraph by paragraph
    let mut total = 0usize;
    let mut splices: Vec<(usize, usize, String)> = Vec::new();
    for c in &chunks {
        let mut segs: Vec<String> = c.nodes.iter().map(|&i| nodes[i].text.clone()).collect();
        let n = face::replace::replace_segments(&mut segs, term, repl, case);
        if n == 0 {
            continue;
        }
        if !c.dup {
            total += n;
        }
        for (k, &i) in c.nodes.iter().enumerate() {
            if segs[k] == nodes[i].text {
                continue;
            }
            let node = &nodes[i];
            // Leading or trailing white space is lost on reading unless the element says
            // that it is kept
            if let Some(at) = node.space_at {
                let s = &segs[k];
                if s.starts_with(char::is_whitespace) || s.ends_with(char::is_whitespace) {
                    splices.push((at, at, " xml:space=\"preserve\"".to_string()));
                }
            }
            splices.push((node.start, node.end, rules.encode(&segs[k])));
        }
    }
    if splices.is_empty() {
        return (0, None);
    }
    splices.sort_by_key(|s| (s.0, s.1));
    let mut out = Vec::with_capacity(xml.len() + 64);
    let mut at = 0usize;
    for (s, e, text) in &splices {
        out.extend_from_slice(&xml[at..*s]);
        out.extend_from_slice(text.as_bytes());
        at = *e;
    }
    out.extend_from_slice(&xml[at..]);
    (total, Some(out))
}

/// The text of the parts of a zip file that `pick` gives rules for, one after another.
pub fn text_zip(bytes: &[u8], pick: &dyn Fn(&str) -> Option<&'static dyn Rules>) -> Option<String> {
    let mut zip_in = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    crate::zipguard::zip_guard(&mut zip_in).ok()?;
    let names: Vec<String> = zip_in.file_names().map(str::to_string).collect();
    let mut out = String::new();
    for name in &names {
        let Some(rules) = pick(name) else { continue };
        let mut xml = Vec::new();
        zip_in.by_name(name).ok()?.read_to_end(&mut xml).ok()?;
        out.push_str(&text_xml(&xml, rules));
    }
    Some(out)
}

/// Patches the parts of a zip file that `pick` gives rules for, and writes the zip again with
/// every other entry copied as it is. `pick` gets the name of the entry.
pub fn patch_zip(
    bytes: &[u8],
    pick: &dyn Fn(&str) -> Option<&'static dyn Rules>,
    term: &str,
    repl: &str,
    case: bool,
) -> Result<Patched, Skip> {
    let mut zip_in = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| Skip::Unreadable)?;
    crate::zipguard::zip_guard(&mut zip_in).map_err(|_| Skip::Unreadable)?;
    let names: Vec<String> = zip_in.file_names().map(str::to_string).collect();
    let mut changed: Vec<(String, Vec<u8>)> = Vec::new();
    let mut count = 0usize;
    for name in &names {
        let Some(rules) = pick(name) else { continue };
        let mut xml = Vec::new();
        zip_in.by_name(name)
            .map_err(|_| Skip::Unreadable)?
            .read_to_end(&mut xml)
            .map_err(|_| Skip::Unreadable)?;
        let (n, out) = patch_xml(&xml, rules, term, repl, case);
        count += n;
        if let Some(out) = out {
            changed.push((name.clone(), out));
        }
    }
    if changed.is_empty() {
        return Ok(Patched::default());
    }
    // A file with a faulty part is not written over (`book::package`)
    if !book::package::inspect(bytes).broken.is_empty() {
        return Err(Skip::Unreadable);
    }
    let mut out = Cursor::new(Vec::new());
    {
        let mut zout = zip::ZipWriter::new(&mut out);
        for i in 0..zip_in.len() {
            let f = zip_in.by_index_raw(i).map_err(|_| Skip::Unreadable)?;
            let name = f.name().to_string();
            match changed.iter().find(|(n, _)| *n == name) {
                Some((_, xml)) => {
                    let mut opts: zip::write::FileOptions<'_, ()> =
                        zip::write::FileOptions::default().compression_method(f.compression());
                    if let Some(t) = f.last_modified() {
                        opts = opts.last_modified_time(t);
                    }
                    if let Some(m) = f.unix_mode() {
                        opts = opts.unix_permissions(m);
                    }
                    drop(f);
                    zout.start_file(name, opts).map_err(|_| Skip::Unreadable)?;
                    zout.write_all(xml).map_err(|_| Skip::Unreadable)?;
                }
                None => zout.raw_copy_file(f).map_err(|_| Skip::Unreadable)?,
            }
        }
        zout.finish().map_err(|_| Skip::Unreadable)?;
    }
    Ok(Patched { count, bytes: Some(out.into_inner()) })
}

fn has_attr(e: &BytesStart, key: &[u8]) -> bool {
    e.attributes().flatten().any(|a| a.key.as_ref() == key)
}

/// The name without its prefix
fn local(name: &[u8]) -> &[u8] {
    name.iter().rposition(|&b| b == b':').map_or(name, |i| &name[i + 1..])
}

struct DocxRules;

impl Rules for DocxRules {
    fn role(&self, name: &[u8], e: &BytesStart) -> Role {
        match name {
            b"w:p" => Role::Para,
            b"w:t" => Role::Text { preserve: has_attr(e, b"xml:space") },
            // 17.3.3: content of a run that is not text
            b"w:tab" | b"w:br" | b"w:cr" | b"w:ptab" | b"w:sym" | b"w:noBreakHyphen"
            | b"w:softHyphen" | b"w:object" | b"w:pict" | b"w:drawing" | b"w:footnoteReference"
            | b"w:endnoteReference" | b"w:commentReference" | b"w:footnoteRef"
            | b"w:endnoteRef" | b"w:annotationRef" | b"w:separator" | b"w:continuationSeparator"
            // 17.16.18 field marks and 17.16.19 simple fields: a match does not run over them
            | b"w:fldChar" | b"w:fldSimple" => Role::Barrier,
            // 17.3.3.25 phonetic guide text
            b"w:rt" => Role::Excluded,
            // Markup Compatibility (ECMA-376 Part 3): the fallback repeats the choice
            b"mc:Fallback" => Role::Dup,
            _ => Role::Other,
        }
    }
}

struct SheetRules;

impl Rules for SheetRules {
    fn role(&self, name: &[u8], e: &BytesStart) -> Role {
        match local(name) {
            b"si" | b"is" => Role::Para,
            b"t" => Role::Text { preserve: has_attr(e, b"xml:space") },
            b"rPh" => Role::Excluded,
            _ => Role::Other,
        }
    }
    fn worth(&self, xml: &[u8]) -> bool {
        // A sheet holds text only as inline strings; a shared string table always does
        xml.windows(3).any(|w| w == b"<si")
            || xml.windows(9).any(|w| w == b"inlineStr")
    }
}

fn docx_pick(name: &str) -> Option<&'static dyn Rules> {
    let rest = name.strip_prefix("word/")?;
    if rest.contains('/') || !rest.ends_with(".xml") {
        return None;
    }
    let stem = &rest[..rest.len() - 4];
    (stem == "document"
        || stem == "footnotes"
        || stem == "endnotes"
        || stem == "comments"
        || crate::patch::is_header_or_footer(stem))
    .then_some(&DocxRules as &dyn Rules)
}

fn xlsx_pick(name: &str) -> Option<&'static dyn Rules> {
    let ok = name == "xl/sharedStrings.xml"
        || (name.starts_with("xl/worksheets/") && name.ends_with(".xml") && !name[14..].contains('/'));
    ok.then_some(&SheetRules as &dyn Rules)
}

fn guard(bytes: &[u8]) -> Result<(), Skip> {
    if crate::crypt::is_encrypted(bytes) {
        return Err(Skip::Encrypted);
    }
    Ok(())
}

/// Replaces in a docx (the bytes of the whole file).
pub fn patch_docx(bytes: &[u8], term: &str, repl: &str, case: bool) -> Result<Patched, Skip> {
    guard(bytes)?;
    patch_zip(bytes, &docx_pick, term, repl, case)
}

/// Replaces in an xlsx (the bytes of the whole file).
pub fn patch_xlsx(bytes: &[u8], term: &str, repl: &str, case: bool) -> Result<Patched, Skip> {
    guard(bytes)?;
    patch_zip(bytes, &xlsx_pick, term, repl, case)
}

enum Kind {
    Word,
    Excel,
}

/// A template and a file with macros hold their text in the same parts as a docx and an xlsx
fn kind(path: &std::path::Path) -> Option<Kind> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "docx" | "docm" | "dotx" | "dotm" => Some(Kind::Word),
        "xlsx" | "xlsm" | "xltx" | "xltm" => Some(Kind::Excel),
        _ => None,
    }
}

/// The text of a docx or an xlsx, as the replace sees it. `None` for other files, for a file
/// with a password and for a file that cannot be read.
pub fn text_of(path: &std::path::Path) -> Option<String> {
    let pick: &dyn Fn(&str) -> Option<&'static dyn Rules> = match kind(path)? {
        Kind::Word => &docx_pick,
        Kind::Excel => &xlsx_pick,
    };
    let bytes = std::fs::read(path).ok()?;
    if crate::crypt::is_encrypted(&bytes) {
        return None;
    }
    text_zip(&bytes, pick)
}

/// Replaces in the file at `path` if it is a docx or an xlsx. `None` for other files.
pub fn patch_file(path: &std::path::Path, term: &str, repl: &str, case: bool) -> Option<Result<Patched, Skip>> {
    let kind = kind(path)?;
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(_) => return Some(Err(Skip::Unreadable)),
    };
    Some(match kind {
        Kind::Word => patch_docx(&bytes, term, repl, case),
        Kind::Excel => patch_xlsx(&bytes, term, repl, case),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A zip of the given entries (names and bytes), written in this order
    pub(crate) fn make_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut out);
            for (n, b) in entries {
                let o: zip::write::FileOptions<'_, ()> = zip::write::FileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated);
                z.start_file(*n, o).unwrap();
                z.write_all(b).unwrap();
            }
            z.finish().unwrap();
        }
        out.into_inner()
    }

    pub(crate) fn entries(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        (0..z.len())
            .map(|i| {
                let mut f = z.by_index(i).unwrap();
                let mut b = Vec::new();
                f.read_to_end(&mut b).unwrap();
                (f.name().to_string(), b)
            })
            .collect()
    }

    fn part(b: &[u8], name: &str) -> String {
        String::from_utf8(entries(b).into_iter().find(|e| e.0 == name).unwrap().1).unwrap()
    }

    const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;

    fn docx() -> Vec<u8> {
        let doc = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document {W}><w:body>
<w:p><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">Dear Hel</w:t></w:r><w:r><w:rPr><w:i/></w:rPr><w:t>lo</w:t></w:r><w:r><w:t xml:space="preserve"> &amp; Wo</w:t></w:r><w:r><w:t>rld</w:t></w:r></w:p>
<w:p><w:r><w:t>He</w:t></w:r><w:r><w:t>l</w:t></w:r><w:r><w:rPr><w:u w:val="single"/></w:rPr><w:t>lo</w:t></w:r><w:r><w:t xml:space="preserve"> end</w:t></w:r></w:p>
<w:p><w:r><w:t>hel</w:t></w:r><w:r><w:tab/></w:r><w:r><w:t>lo across a tab</w:t></w:r></w:p>
<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> HYPERLINK "hello.html" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>hello link</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>
<w:p><w:del w:id="1" w:author="a"><w:r><w:delText>hello deleted</w:delText></w:r></w:del><w:ins w:id="2" w:author="a"><w:r><w:t>hello inserted</w:t></w:r></w:ins></w:p>
<w:tbl><w:tr><w:tc><w:p><w:r><w:t>cell Hello</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
</w:body></w:document>"#
        );
        let header = format!(r#"<w:hdr {W}><w:p><w:r><w:t>Head</w:t></w:r><w:r><w:t>er hello</w:t></w:r></w:p></w:hdr>"#);
        let foot = format!(r#"<w:ftr {W}><w:p><w:r><w:t>hello footer</w:t></w:r></w:p></w:ftr>"#);
        let notes = format!(
            r#"<w:footnotes {W}><w:footnote w:id="1"><w:p><w:r><w:t>note he</w:t></w:r><w:r><w:t>llo</w:t></w:r></w:p></w:footnote></w:footnotes>"#
        );
        let comments = format!(r#"<w:comments {W}><w:comment w:id="0" w:author="a"><w:p><w:r><w:t>HELLO comment</w:t></w:r></w:p></w:comment></w:comments>"#);
        make_zip(&[
            ("[Content_Types].xml", b"<Types/>"),
            ("_rels/.rels", b"<Relationships/>"),
            ("word/document.xml", doc.as_bytes()),
            ("word/header1.xml", header.as_bytes()),
            ("word/footer2.xml", foot.as_bytes()),
            ("word/footnotes.xml", notes.as_bytes()),
            ("word/comments.xml", comments.as_bytes()),
            ("word/media/image1.png", &[0x89, b'P', b'N', b'G', 0, 1, 2, 3, 255]),
            ("customXml/item1.xml", b"<root>hello</root>"),
            ("word/vbaProject.bin", &[0u8, 1, 2, 3, 4, 5]),
        ])
    }

    #[test]
    fn docx_text_is_replaced_in_every_part_and_the_rest_is_kept() {
        let src = docx();
        let r = patch_docx(&src, "hello", "Hi <you> & \"me\"", false).unwrap();
        let out = r.bytes.unwrap();
        // body: 2 split matches + 1 in the field result + 1 inserted + 1 in the table; the tab
        // splits one, the deleted text and the field code are left; header 1, footer 1,
        // footnote 1, comment 1
        assert_eq!(r.count, 5 + 4);
        let doc = part(&out, "word/document.xml");
        // run 1 keeps its format and takes the whole answer; the italic run loses "lo"
        assert!(doc.contains(r#"<w:t xml:space="preserve">Dear Hi &lt;you&gt; &amp; "me"</w:t>"#), "{doc}");
        assert!(doc.contains(r#"<w:rPr><w:i/></w:rPr><w:t></w:t>"#), "{doc}");
        assert!(doc.contains("<w:t>Hi &lt;you&gt; &amp; \"me\"</w:t></w:r><w:r><w:t></w:t></w:r><w:r><w:rPr><w:u"), "{doc}");
        // across a tab: not a match
        assert!(doc.contains("<w:t>hel</w:t>") && doc.contains("<w:t>lo across a tab</w:t>"));
        // field code and deleted text stay
        assert!(doc.contains(r#" HYPERLINK "hello.html" "#));
        assert!(doc.contains("<w:delText>hello deleted</w:delText>"));
        assert!(doc.contains("cell Hi &lt;you&gt;"));
        assert!(part(&out, "word/header1.xml").contains("Head</w:t></w:r><w:r><w:t>er Hi &lt;you&gt;"));
        assert!(part(&out, "word/footer2.xml").contains("Hi &lt;you&gt;"));
        assert!(part(&out, "word/footnotes.xml").contains("note Hi &lt;you&gt;"));
        assert!(part(&out, "word/comments.xml").contains("Hi &lt;you&gt;"));
        // every other entry is the same bytes, in the same order
        let a = entries(&src);
        let b = entries(&out);
        assert_eq!(a.iter().map(|e| &e.0).collect::<Vec<_>>(), b.iter().map(|e| &e.0).collect::<Vec<_>>());
        let changed = ["word/document.xml", "word/header1.xml", "word/footer2.xml", "word/footnotes.xml", "word/comments.xml"];
        for (x, y) in a.iter().zip(&b) {
            if !changed.contains(&x.0.as_str()) {
                assert_eq!(x, y, "{} changed", x.0);
            }
        }
        // The raw compressed bytes of an untouched entry are the same too
        let mut za = zip::ZipArchive::new(Cursor::new(&src)).unwrap();
        let mut zb = zip::ZipArchive::new(Cursor::new(&out)).unwrap();
        assert_eq!(za.by_name("word/media/image1.png").unwrap().crc32(), zb.by_name("word/media/image1.png").unwrap().crc32());
    }

    #[test]
    fn a_case_sensitive_replace_leaves_other_cases() {
        let r = patch_docx(&docx(), "hello", "X", true).unwrap();
        let out = r.bytes.unwrap();
        assert!(part(&out, "word/comments.xml").contains("HELLO comment"));
        assert_eq!(r.count, 5);
    }

    #[test]
    fn nothing_found_writes_nothing() {
        let r = patch_docx(&docx(), "zzz", "X", false).unwrap();
        assert_eq!(r.count, 0);
        assert!(r.bytes.is_none());
    }

    #[test]
    fn spaces_at_the_edge_get_xml_space() {
        let xml = format!(r#"<w:document {W}><w:body><w:p><w:r><w:t>aXb</w:t></w:r></w:p></w:body></w:document>"#);
        let z = make_zip(&[("word/document.xml", xml.as_bytes())]);
        let out = patch_docx(&z, "b", " ", true).unwrap().bytes.unwrap();
        assert!(part(&out, "word/document.xml").contains(r#"<w:t xml:space="preserve">aX </w:t>"#));
        let out = patch_docx(&z, "a", " ", true).unwrap().bytes.unwrap();
        assert!(part(&out, "word/document.xml").contains(r#"<w:t xml:space="preserve"> Xb</w:t>"#));
    }

    #[test]
    fn a_text_box_is_counted_once_but_both_copies_change() {
        let xml = format!(
            r#"<w:document {W} xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><w:body><w:p><w:r><mc:AlternateContent><mc:Choice><w:drawing><w:txbxContent><w:p><w:r><w:t>box hello</w:t></w:r></w:p></w:txbxContent></w:drawing></mc:Choice><mc:Fallback><w:pict><w:txbxContent><w:p><w:r><w:t>box hello</w:t></w:r></w:p></w:txbxContent></w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p></w:body></w:document>"#
        );
        let z = make_zip(&[("word/document.xml", xml.as_bytes())]);
        let r = patch_docx(&z, "hello", "bye", true).unwrap();
        assert_eq!(r.count, 1);
        let doc = part(&r.bytes.unwrap(), "word/document.xml");
        assert_eq!(doc.matches("box bye").count(), 2);
    }

    fn xlsx() -> Vec<u8> {
        let sst = r#"<?xml version="1.0"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="3" uniqueCount="2"><si><t>apple pie</t></si><si><r><rPr><b/></rPr><t>ap</t></r><r><t>ple tart</t></r><rPh sb="0" eb="2"><t>apple</t></rPh></si></sst>"#;
        let sheet = r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>0</v></c><c r="C1" t="s"><v>1</v></c><c r="D1" t="inlineStr"><is><t>an apple</t></is></c><c r="E1"><v>12345</v></c><c r="F1" t="str"><f>"apple"&amp;"x"</f><v>applex</v></c></row></sheetData></worksheet>"#;
        let wb = r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="apple" sheetId="1" r:id="rId1"/></sheets></workbook>"#;
        make_zip(&[
            ("[Content_Types].xml", b"<Types/>"),
            ("xl/workbook.xml", wb.as_bytes()),
            ("xl/sharedStrings.xml", sst.as_bytes()),
            ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
            ("xl/media/x.bin", &[1, 2, 3]),
        ])
    }

    #[test]
    fn xlsx_shared_inline_and_rich_strings_change_and_numbers_and_formulas_stay() {
        let src = xlsx();
        let r = patch_xlsx(&src, "apple", "pear", false).unwrap();
        // shared string 0 once (used by two cells), rich string 1 (split, not the phonetic
        // run), the inline string
        let out = r.bytes.unwrap();
        assert_eq!(r.count, 3);
        let sst = part(&out, "xl/sharedStrings.xml");
        assert!(sst.contains("<t>pear pie</t>"), "{sst}");
        assert!(sst.contains(r#"<t>pear</t></r><r><t xml:space="preserve"> tart</t>"#), "{sst}");
        assert!(sst.contains("<rPh sb=\"0\" eb=\"2\"><t>apple</t></rPh>"));
        let sh = part(&out, "xl/worksheets/sheet1.xml");
        assert!(sh.contains("<t>an pear</t>"));
        assert!(sh.contains("<v>12345</v>"));
        assert!(sh.contains(r#"<f>"apple"&amp;"x"</f><v>applex</v>"#));
        assert!(part(&out, "xl/workbook.xml").contains(r#"name="apple""#));
    }

    #[test]
    fn an_encrypted_or_broken_file_is_not_patched() {
        let enc = crate::crypt::encrypt(&docx(), "pw").unwrap();
        assert_eq!(patch_docx(&enc, "hello", "x", false).unwrap_err(), Skip::Encrypted);
        assert_eq!(patch_docx(b"not a zip", "hello", "x", false).unwrap_err(), Skip::Unreadable);
    }

    #[test]
    fn the_engine_reads_the_patched_files_and_shows_the_new_text() {
        let out = patch_docx(&docx(), "hello", "Bye", false).unwrap().bytes.unwrap();
        let (doc, _) = crate::read(Cursor::new(out)).unwrap();
        let text = doc.body_text();
        assert!(text.contains("Dear Bye & World"), "{text}");
        let out = patch_xlsx(&xlsx(), "apple", "pear", false).unwrap().bytes.unwrap();
        let (book, _) = sheet::xlsx::read(Cursor::new(out)).unwrap();
        let sh = &book.sheets[0];
        let at = |r, c| sh.get(book::Pos::new(r, c)).map(|x| x.value.display()).unwrap_or_default();
        assert_eq!(at(0, 0), "pear pie");
        assert_eq!(at(0, 1), "pear pie");
        assert_eq!(at(0, 2), "pear tart");
        assert_eq!(at(0, 3), "an pear");
        assert_eq!(at(0, 4), "12345");
    }
}
