//! **A save of an odt leaves what was not edited as the file had it.**
//!
//! A document read from an odt keeps the package (`Document::odf_pkg`). A save reads it again
//! and compares the two models:
//!
//! * equal: the package is written as it is;
//! * only the body differs: `content.xml` is the original one, in which the elements of
//!   `office:text` whose blocks did not change stay byte for byte and the others are written by
//!   the writer. New automatic styles, faces, list styles and pictures are added under names the
//!   file does not use. A named style the new text needs and the file lacks is put into
//!   `styles.xml`. Every other part of the package stays;
//! * anything that stands in `styles.xml`, `settings.xml` or `meta.xml` differs: the whole
//!   package is written anew.
//!
//! The patched package is read back and compared with the document. A difference means the
//! patch cannot say what the document holds, and the whole package is written anew.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::io::{Cursor, Read, Write};
use std::ops::Range;
use std::sync::Arc;

use quick_xml::events::Event;
use typeset::{Block, Document, Footnote, HfKey, Paragraph, Run};

use super::block::{items_of_blocks, FileList};
use super::{esc, Options, WriteReport, NS, W};
use crate::xml::{self, Node};
use crate::Trace;

/// The package to write, when the original can be kept. `None`: write the whole package
pub(super) fn save(doc: &Document, opts: &Options) -> Option<(Vec<u8>, WriteReport)> {
    let pkg = doc.odf_pkg.as_ref().filter(|_| doc.odf_source)?.0.clone();
    // (Macros are not carried into a saved file)
    if !doc.macro_parts.is_empty() {
        return None;
    }
    let (old, rep, trace) = crate::read_package(&pkg, true).ok()?;
    let mime = if book::macros::target_extension().is_some_and(|e| e == "ott") {
        "application/vnd.oasis.opendocument.text-template"
    } else {
        "application/vnd.oasis.opendocument.text"
    };
    if !old.macro_parts.is_empty() || rest(doc) != rest(&old) {
        return give_up("styles, page or properties changed");
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(&pkg[..])).ok()?;
    let read = |zip: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str| -> Option<Vec<u8>> {
        let mut v = Vec::new();
        zip.by_name(name).ok()?.read_to_end(&mut v).ok()?;
        Some(v)
    };
    let same_mime = read(&mut zip, "mimetype").is_some_and(|m| m == mime.as_bytes());
    let same_record = opts.record_changes == rep.record_changes;
    if same_mime && same_record && doc.blocks == old.blocks && doc.footnotes == old.footnotes && doc.hidden_sections == old.hidden_sections {
        return Some((pkg.to_vec(), WriteReport { notes: Vec::new(), kept: true }));
    }
    if doc.hidden_sections.len() != old.hidden_sections.len()
        || doc.hidden_sections.iter().zip(&old.hidden_sections).any(|(a, b)| {
            let mut a = a.clone();
            a.at = b.at;
            a != *b
        })
    {
        return give_up("a hidden section changed");
    }
    let content = String::from_utf8(read(&mut zip, "content.xml")?).ok()?;
    let styles = String::from_utf8(read(&mut zip, "styles.xml")?).ok()?;
    let patch = patch(doc, &old, &trace, &content, &styles, &mut zip, opts, rep.record_changes)?;

    // The package: the parts that changed are new, the others are the original bytes
    let manifest = if patch.pictures.is_empty() && same_mime {
        None
    } else {
        let mut m = String::from_utf8(read(&mut zip, "META-INF/manifest.xml")?).ok()?;
        if !same_mime {
            m = m.replace("application/vnd.oasis.opendocument.text-template", "application/vnd.oasis.opendocument.text");
            m = m.replacen(r#""application/vnd.oasis.opendocument.text""#, &format!(r#""{mime}""#), 1);
        }
        let at = m.rfind("</manifest:manifest>")?;
        let mut add = String::new();
        for (path, _, kind) in &patch.pictures {
            let _ = write!(add, r#"<manifest:file-entry manifest:full-path="{path}" manifest:media-type="{kind}"/>"#);
        }
        m.insert_str(at, &add);
        Some(m)
    };
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let packed = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    out.start_file("mimetype", stored).ok()?;
    out.write_all(mime.as_bytes()).ok()?;
    for i in 0..zip.len() {
        let file = zip.by_index_raw(i).ok()?;
        let name = file.name().to_string();
        let new: Option<&str> = match name.as_str() {
            "mimetype" => continue,
            // (A signature of the old content no longer holds)
            "META-INF/documentsignatures.xml" => continue,
            "content.xml" => Some(&patch.content),
            "styles.xml" => patch.styles.as_deref(),
            "META-INF/manifest.xml" => manifest.as_deref(),
            _ => None,
        };
        match new {
            Some(x) => {
                drop(file);
                out.start_file(name, packed).ok()?;
                out.write_all(x.as_bytes()).ok()?;
            }
            None => out.raw_copy_file(file).ok()?,
        }
    }
    for (path, data, _) in &patch.pictures {
        out.start_file(path.as_str(), stored).ok()?;
        out.write_all(data).ok()?;
    }
    let bytes = out.finish().ok()?.into_inner();

    // The check: what is read back is what was to be saved
    let (back, back_rep, _) = crate::read_package(&bytes, false).ok()?;
    if back_rep.record_changes != opts.record_changes {
        return give_up("the record of changes reads differently");
    }
    if let Some(what) = differs(doc, &back) {
        return give_up(&what);
    }
    Some((bytes, WriteReport { notes: patch.notes, kept: true }))
}

/// The patch cannot be made: the whole package is written. `why` says it to the reader of the
/// code and to a debugger
fn give_up<T>(_why: &str) -> Option<T> {
    None
}

/// What of a document does not stand in the body of `content.xml`
fn rest(d: &Document) -> Document {
    let mut r = d.clone();
    r.blocks = Vec::new();
    r.footnotes = Vec::new();
    r.hidden_sections = Vec::new();
    r.odf_pkg = None;
    r.tracked_changes = false;
    // (The app says here that it records changes. The odt has that in `content.xml`)
    r.docx_settings = Default::default();
    // The sections are keyed by the block that ends them, which moves with an edit
    r.sect_hf = std::mem::take(&mut r.sect_hf).into_values().enumerate().collect();
    r
}

// ---- the elements of the body ------------------------------------------------

/// An element with its place in the bytes of `content.xml`
#[derive(Debug, Default)]
struct El {
    name: String,
    start: usize,
    /// The end of the start tag
    open_end: usize,
    /// The start of the end tag
    close_start: usize,
    end: usize,
    /// The element children, of a container only
    kids: Vec<El>,
}

/// Whether the reader reads the children of an element as blocks of the flow around it
fn container(name: &str) -> bool {
    matches!(
        name,
        "office:text"
            | "text:section"
            | "text:table-of-content"
            | "text:alphabetical-index"
            | "text:illustration-index"
            | "text:table-index"
            | "text:object-index"
            | "text:user-index"
            | "text:bibliography"
            | "text:index-body"
            | "text:index-title"
            | "loext:content-control"
    )
}

/// `office:text` of a `content.xml` with the places of its elements
fn scan(content: &str) -> Option<El> {
    let mut r = quick_xml::Reader::from_str(content);
    // The open elements that are kept, and how deep the reader is inside one that is not
    let mut stack: Vec<El> = Vec::new();
    let mut inside = 0usize;
    loop {
        let start = r.buffer_position() as usize;
        match r.read_event().ok()? {
            Event::Start(e) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                let open_end = r.buffer_position() as usize;
                if stack.is_empty() {
                    if name == "office:text" {
                        stack.push(El { name, start, open_end, ..Default::default() });
                    }
                } else if inside > 0 || !stack.last().is_some_and(|p| container(&p.name)) {
                    inside += 1;
                } else {
                    stack.push(El { name, start, open_end, ..Default::default() });
                }
            }
            Event::Empty(e) => {
                let end = r.buffer_position() as usize;
                if inside == 0 {
                    if let Some(p) = stack.last_mut().filter(|p| container(&p.name)) {
                        let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                        p.kids.push(El { name, start, open_end: end, close_start: end, end, kids: Vec::new() });
                    }
                }
            }
            Event::End(_) => {
                if inside > 0 {
                    inside -= 1;
                } else if let Some(mut el) = stack.pop() {
                    el.close_start = start;
                    el.end = r.buffer_position() as usize;
                    match stack.last_mut() {
                        Some(p) => p.kids.push(el),
                        None => return Some(el),
                    }
                }
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

// ---- which elements stay -------------------------------------------------------

/// The notes a block refers to, in order
fn notes_of<'a>(block: &Block, notes: &'a [Footnote]) -> Vec<(bool, Option<&'a Footnote>)> {
    let mut v = Vec::new();
    typeset::each_paragraph(std::slice::from_ref(block), &mut |p| {
        for r in &p.runs {
            if let Some(f) = &r.fmt.footnote {
                v.push((f.endnote, notes.iter().find(|n| n.id == f.id && n.endnote == f.endnote)));
            }
        }
    });
    v
}

/// For each block of the file, the block of the document that is it, unchanged
fn matching(old: &Document, new: &Document) -> Vec<Option<usize>> {
    let same = |i: usize, j: usize| old.blocks[i] == new.blocks[j] && notes_of(&old.blocks[i], &old.footnotes) == notes_of(&new.blocks[j], &new.footnotes);
    let (n, m) = (old.blocks.len(), new.blocks.len());
    let mut map = vec![None; n];
    let mut head = 0;
    while head < n && head < m && same(head, head) {
        map[head] = Some(head);
        head += 1;
    }
    let mut tail = 0;
    while tail < n - head && tail < m - head && same(n - 1 - tail, m - 1 - tail) {
        map[n - 1 - tail] = Some(m - 1 - tail);
        tail += 1;
    }
    let (a, b) = (n - head - tail, m - head - tail);
    if a == 0 || b == 0 {
        return map;
    }
    if a.saturating_mul(b) <= 4_000_000 {
        // The longest common subsequence of the middle
        let eq: Vec<bool> = (0..a).flat_map(|i| (0..b).map(move |j| (i, j))).map(|(i, j)| same(head + i, head + j)).collect();
        let mut len = vec![0u32; (a + 1) * (b + 1)];
        let at = |i: usize, j: usize| i * (b + 1) + j;
        for i in (0..a).rev() {
            for j in (0..b).rev() {
                len[at(i, j)] = if eq[i * b + j] { len[at(i + 1, j + 1)] + 1 } else { len[at(i + 1, j)].max(len[at(i, j + 1)]) };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < a && j < b {
            if eq[i * b + j] && len[at(i, j)] == len[at(i + 1, j + 1)] + 1 {
                map[head + i] = Some(head + j);
                i += 1;
                j += 1;
            } else if len[at(i + 1, j)] >= len[at(i, j + 1)] {
                i += 1;
            } else {
                j += 1;
            }
        }
    } else {
        // (Too long for the table: each block takes the next equal one)
        let mut j = head;
        for i in head..n - tail {
            if let Some(k) = (j..(j + 200).min(m - tail)).find(|&k| same(i, k)) {
                map[i] = Some(k);
                j = k + 1;
            }
        }
    }
    map
}

fn list_of(b: Option<&Block>) -> Option<u32> {
    match b {
        Some(Block::Para(p)) => p.list_id,
        _ => None,
    }
}

/// A step of writing the body
enum Op {
    /// Bytes of the original
    Copy(Range<usize>),
    /// Blocks of the document, written by the writer
    Gen(usize, usize),
}

struct Plan<'a> {
    trace: &'a Trace,
    map: Vec<Option<usize>>,
    /// The paths of the elements that stay
    stay: HashSet<Vec<usize>>,
    ops: Vec<Op>,
    cursor: usize,
    /// The elements that are written again
    gone: Vec<(Vec<usize>, Range<usize>)>,
}

impl Plan<'_> {
    fn span(&self, path: &[usize]) -> (usize, usize) {
        self.trace.spans.get(path).copied().unwrap_or((0, 0))
    }

    /// The first block of the document an element has when all its blocks are there, unchanged and
    /// next to each other
    fn whole(&self, a: usize, b: usize) -> Option<usize> {
        let c = self.map[a]?;
        (a..b).all(|i| self.map[i] == Some(c + i - a)).then_some(c)
    }

    /// Choose the elements that stay: the unchanged ones, less the lists that the text next to
    /// them now belongs to
    fn choose(&mut self, el: &El, new: &Document, starts: &[(usize, usize)]) {
        let mut at: Vec<(Vec<usize>, usize, usize)> = Vec::new();
        self.leaves(el, &mut Vec::new(), &mut at);
        // An element that starts a master page names it: it stays only where it still starts that
        // section, and a block that now starts one is written with the name
        at.retain(|(path, c, n)| {
            let (a, _) = self.span(path);
            starts.iter().all(|&(was, is)| {
                let (old_in, new_in) = ((a..a + n).contains(&was), (*c..c + n).contains(&is));
                old_in == new_in && (!old_in || was - a == is - c)
            })
        });
        loop {
            let mut covered = vec![false; new.blocks.len()];
            for (_, c, n) in &at {
                covered[*c..c + n].iter_mut().for_each(|x| *x = true);
            }
            let joins = |inside: usize, outside: usize| {
                !covered[outside] && list_of(new.blocks.get(inside)).is_some() && list_of(new.blocks.get(inside)) == list_of(new.blocks.get(outside))
            };
            let drop: Vec<usize> = (0..at.len())
                .filter(|&k| {
                    let (_, c, n) = at[k];
                    (c > 0 && joins(c, c - 1)) || (c + n < new.blocks.len() && joins(c + n - 1, c + n))
                })
                .collect();
            if drop.is_empty() {
                break;
            }
            for k in drop.into_iter().rev() {
                at.remove(k);
            }
        }
        self.stay = at.into_iter().map(|(p, _, _)| p).collect();
    }

    fn leaves(&self, el: &El, path: &mut Vec<usize>, out: &mut Vec<(Vec<usize>, usize, usize)>) {
        for (i, kid) in el.kids.iter().enumerate() {
            path.push(i);
            let (a, b) = self.span(path);
            if a < b {
                match self.whole(a, b) {
                    Some(c) if !container(&kid.name) || kid.kids.is_empty() => out.push((path.clone(), c, b - a)),
                    _ => self.leaves(kid, path, out),
                }
            }
            path.pop();
        }
    }

    /// The steps for the children of `el`, which hold the blocks of the document up to `end`
    fn walk(&mut self, el: &El, path: &mut Vec<usize>, end: usize) {
        let mut from = el.open_end;
        for (i, kid) in el.kids.iter().enumerate() {
            path.push(i);
            let (a, b) = self.span(path);
            let bytes = from..kid.end;
            from = kid.end;
            if a == b {
                self.ops.push(Op::Copy(bytes));
            } else if let Some(c) = self.whole(a, b).filter(|c| *c >= self.cursor && c + (b - a) <= end && self.stays(kid, path)) {
                self.gen(c);
                self.ops.push(Op::Copy(bytes));
                self.cursor = c + (b - a);
            } else if container(&kid.name) && !kid.kids.is_empty() && self.map[a..b].iter().any(Option::is_some) {
                let s = self.map[a].unwrap_or_else(|| self.map[..a].iter().rev().find_map(|x| *x).map_or(0, |x| x + 1));
                let e = self.map[b - 1].map(|x| x + 1).unwrap_or_else(|| self.map[b..].iter().find_map(|x| *x).unwrap_or(end));
                let s = s.clamp(self.cursor, end);
                let e = e.clamp(s, end);
                self.gen(s);
                self.ops.push(Op::Copy(bytes.start..kid.open_end));
                self.walk(kid, path, e);
                self.gen(e);
                self.ops.push(Op::Copy(kid.close_start..kid.end));
            } else {
                self.gone.push((path.clone(), kid.start..kid.end));
            }
            path.pop();
        }
        if from < el.close_start {
            self.ops.push(Op::Copy(from..el.close_start));
        }
    }

    /// A leaf that was chosen, or a container whose leaves all were
    fn stays(&self, el: &El, path: &mut Vec<usize>) -> bool {
        if self.stay.contains(path) {
            return true;
        }
        if !container(&el.name) || el.kids.is_empty() {
            return false;
        }
        (0..el.kids.len()).all(|i| {
            path.push(i);
            let (a, b) = self.span(path);
            let ok = a == b || self.stays(&el.kids[i], path);
            path.pop();
            ok
        })
    }

    /// The blocks of the document before `upto` that no element has given
    fn gen(&mut self, upto: usize) {
        if upto > self.cursor {
            self.ops.push(Op::Gen(self.cursor, upto));
            self.cursor = upto;
        }
    }
}

// ---- the patch -------------------------------------------------------------

struct Patch {
    content: String,
    styles: Option<String>,
    pictures: Vec<(String, Arc<Vec<u8>>, &'static str)>,
    notes: Vec<String>,
}

fn walk_nodes<'a>(n: &'a Node, f: &mut dyn FnMut(&'a Node)) {
    for c in n.nodes() {
        f(c);
        walk_nodes(c, f);
    }
}

/// The number at the end of a name
fn trailing_number(s: &str) -> u32 {
    let digits = s.len() - s.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    s[s.len() - digits..].parse().unwrap_or(0)
}

#[allow(clippy::too_many_arguments)]
fn patch(
    doc: &Document,
    old: &Document,
    trace: &Trace,
    content: &str,
    styles: &str,
    zip: &mut zip::ZipArchive<Cursor<&[u8]>>,
    opts: &Options,
    recorded: bool,
) -> Option<Patch> {
    // (The places of the elements are counted in bytes, which a byte order mark would shift)
    if content.starts_with('\u{feff}') {
        return give_up("a byte order mark");
    }
    let body = scan(content)?;
    // (Fields that declare a new variable need a declaration, which the file has not)
    let (vars, users) = super::variables_of(doc);
    let (old_vars, old_users) = super::variables_of(old);
    if vars.keys().any(|k| !old_vars.contains_key(k)) || users.keys().any(|k| !old_users.contains_key(k)) {
        return give_up("a new variable");
    }

    let mut plan = Plan { trace, map: matching(old, doc), stay: HashSet::new(), ops: Vec::new(), cursor: 0, gone: Vec::new() };
    // The master pages of the sections, as the file names them
    let old_sections = super::page::sections(old);
    let sections = super::page::sections(doc);
    let masters: Vec<Option<(String, Option<i32>)>> =
        old_sections.iter().map(|s| trace.marks.iter().find(|m| m.0 == s.start).map(|m| (m.1.clone(), m.2))).collect();
    if sections.len() != masters.len() {
        return give_up("the sections changed");
    }
    let starts: Vec<(usize, usize)> = old_sections.iter().zip(&sections).zip(&masters).filter(|(_, m)| m.is_some()).map(|((a, b), _)| (a.start, b.start)).collect();
    plan.choose(&body, doc, &starts);
    plan.walk(&body, &mut Vec::new(), doc.blocks.len());
    plan.gen(doc.blocks.len());

    let mut w = W::new(doc);
    w.init_styles();
    w.tracked.record = opts.record_changes;

    // The names the file uses
    let (content_tree, styles_tree) = (xml::parse(content), xml::parse(styles));
    let (mut frames, mut comments, mut changes) = (0u32, 0u32, 0u32);
    for t in [&content_tree, &styles_tree] {
        walk_nodes(t, &mut |n| {
            for (k, v) in &n.attrs {
                match k.as_str() {
                    "style:name" | "xml:id" | "text:id" | "table:name" | "draw:name" | "office:name" => {
                        match k.as_str() {
                            "draw:name" => frames = frames.max(trailing_number(v)),
                            "office:name" => comments = comments.max(trailing_number(v)),
                            "text:id" if v.starts_with("ct") => changes = changes.max(trailing_number(v)),
                            _ => {}
                        }
                        w.taken.insert(v.clone());
                    }
                    _ => {}
                }
            }
        });
    }
    w.next_frame = frames;
    w.next_comment = comments;
    w.tracked.next = changes;

    // Pictures the file has are used again
    let mut names: Vec<String> = zip.file_names().filter(|n| n.starts_with("Pictures/")).map(str::to_string).collect();
    names.sort();
    for n in names {
        let mut v = Vec::new();
        zip.by_name(&n).ok()?.read_to_end(&mut v).ok()?;
        w.pictures.push((n, Arc::new(v), ""));
    }
    let pictures_of_file = w.pictures.len();

    // What the elements that are written again had: list styles and ids, table names, note ids
    let mut list_styles: HashMap<u32, String> = HashMap::new();
    // (The lists of the elements that stay: the `xml:id` of the last one before the new ones)
    let mut list_last: BTreeMap<u32, String> = BTreeMap::new();
    let gone: HashSet<&[usize]> = plan.gone.iter().map(|(p, _)| p.as_slice()).collect();
    let mut seen_gone: HashSet<u32> = HashSet::new();
    let mut file_lists: HashMap<u32, FileList> = HashMap::new();
    let mut all: Vec<(Vec<usize>, &El)> = Vec::new();
    fn elements<'a>(el: &'a El, path: &mut Vec<usize>, out: &mut Vec<(Vec<usize>, &'a El)>) {
        for (i, k) in el.kids.iter().enumerate() {
            path.push(i);
            if container(&k.name) && !k.kids.is_empty() {
                elements(k, path, out);
            }
            out.push((path.clone(), k));
            path.pop();
        }
    }
    elements(&body, &mut Vec::new(), &mut all);
    for (path, el) in all {
        let is_gone = (1..=path.len()).any(|k| gone.contains(&path[..k]));
        if container(&el.name) && !el.kids.is_empty() {
            continue;
        }
        let (a, b) = trace.spans.get(&path).copied().unwrap_or((0, 0));
        let is_list = el.name == "text:list";
        if !is_gone && !is_list {
            continue;
        }
        let bytes = &content[el.start..el.end];
        // (A change that starts or ends in an element that goes leaves its record without an end)
        if is_gone && bytes.contains("<text:change") {
            return give_up("tracked changes in the edited part");
        }
        // The lists of the element, with the list ids of its blocks
        let mut ids: Vec<u32> = Vec::new();
        typeset::each_paragraph(&old.blocks[a..b], &mut |p| {
            if let Some(i) = p.list_id {
                if ids.last() != Some(&i) {
                    ids.push(i);
                }
            }
        });
        let tree = xml::parse(bytes);
        let mut lists: Vec<&Node> = Vec::new();
        fn outer_lists<'a>(n: &'a Node, out: &mut Vec<&'a Node>) {
            for c in n.nodes() {
                if c.name == "text:list" {
                    out.push(c);
                } else {
                    outer_lists(c, out);
                }
            }
        }
        outer_lists(&tree, &mut lists);
        for (list, id) in lists.iter().zip(&ids) {
            let style = list_styles.entry(*id).or_insert_with(|| list.attr("text:style-name").unwrap_or_default().to_string()).clone();
            let xml_id = list.attr("xml:id").map(str::to_string);
            let entry = file_lists.entry(*id).or_insert_with(|| FileList { style, ..Default::default() });
            if is_gone {
                seen_gone.insert(*id);
                let mut attrs = String::new();
                for (k, v) in &list.attrs {
                    let _ = write!(attrs, r#" {k}="{}""#, esc(v));
                }
                entry.opens.push_back((attrs, xml_id));
            } else if let Some(x) = xml_id {
                if !seen_gone.contains(id) {
                    list_last.insert(*id, x);
                }
            }
        }
        if is_gone {
            walk_nodes(&tree, &mut |n| match n.name.as_str() {
                "table:table" => w.table_names.extend(n.attr("table:name").map(str::to_string)),
                "text:note" => {
                    let k = usize::from(n.attr("text:note-class") == Some("endnote"));
                    w.note_ids[k].extend(n.attr("text:id").map(str::to_string));
                }
                _ => {}
            });
        }
    }
    for (id, x) in list_last {
        if let Some(f) = file_lists.get_mut(&id) {
            f.last_id = Some(x);
        }
    }
    w.lists.file = file_lists;

    // The blocks that are written again
    let mut new_body = String::new();
    let mut written: Vec<Block> = Vec::new();
    for op in &plan.ops {
        let (from, to) = match op {
            Op::Copy(r) => {
                new_body.push_str(&content[r.clone()]);
                continue;
            }
            Op::Gen(a, b) => (*a, *b),
        };
        written.extend_from_slice(&doc.blocks[from..to]);
        // The notes before these blocks
        let mut count = [0usize; 2];
        typeset::each_paragraph(&doc.blocks[..from], &mut |p| {
            for f in p.runs.iter().filter_map(|r| r.fmt.footnote.as_ref()) {
                count[usize::from(f.endnote)] += 1;
            }
        });
        w.note_count = count;
        for (k, sec) in sections.iter().enumerate() {
            let (a, b) = (sec.start.max(from), sec.end.min(to));
            if a >= b {
                continue;
            }
            if a == sec.start {
                w.pending_master = masters[k].clone();
            }
            let b = if b == sec.end && super::page::is_section_stub(doc, b - 1) { b - 1 } else { b };
            new_body.push_str(&w.items(items_of_blocks(&doc.blocks[a..b]), "Standard"));
            w.pending_master = None;
        }
        if !w.tracked.is_closed() {
            return give_up("a tracked change goes on past the edited part");
        }
    }

    // The list of changes: the records of the file stay, the new ones are added
    let had = body.kids.iter().position(|k| k.name == "text:tracked-changes");
    let record = opts.record_changes;
    w.tracked.record = false;
    let regions = w.tracked_changes_xml();
    let regions = regions.find('>').map_or("", |i| &regions[i + 1..]).trim_end_matches("</text:tracked-changes>").to_string();
    let changes_new = !regions.is_empty() || record != recorded;
    if changes_new {
        let open = format!(r#"<text:tracked-changes text:track-changes="{record}">"#);
        match had {
            Some(i) => {
                // (The element of the file stood among the bytes copied: it is found again)
                let el = &body.kids[i];
                let was = &content[el.start..el.end];
                let inner = if el.open_end < el.end { &content[el.open_end..el.close_start] } else { "" };
                let now = format!("{open}{inner}{regions}</text:tracked-changes>");
                let at = new_body.find(was)?;
                new_body.replace_range(at..at + was.len(), &now);
            }
            None => new_body.insert_str(0, &format!("{open}{regions}</text:tracked-changes>")),
        }
    }
    w.finish_lists();

    // The declarations of the user fields state their values: a filled field changes its own
    for (name, (kind, value)) in users.iter().filter(|(k, v)| old_users.get(*k).is_some_and(|o| o != *v)) {
        if !set_declared(&mut new_body, name, super::value_attr(kind), value) {
            return give_up("a user field without a declaration");
        }
    }

    // ---- content.xml
    let mut new_content = String::with_capacity(content.len() + new_body.len());
    new_content.push_str(&content[..body.open_end]);
    new_content.push_str(&new_body);
    new_content.push_str(&content[body.close_start..]);
    let auto: String = w.content.xml.concat();

    // ---- styles.xml: the definitions the new text names and the file lacks
    let mut candidates = w.style_defs();
    for (_, x) in &w.gradients {
        candidates.push_str(x);
    }
    let key = |n: &Node| -> Option<(String, String)> {
        let name = n.attr("style:name").or_else(|| n.attr("draw:name"))?;
        let family = if n.name == "style:style" { n.attr("style:family").unwrap_or_default() } else { n.name.as_str() };
        Some((family.to_string(), name.to_string()))
    };
    let mut have: HashSet<(String, String)> = HashSet::new();
    for t in [&content_tree, &styles_tree] {
        walk_nodes(t, &mut |n| have.extend(key(n)));
    }
    let tree = xml::parse(&candidates);
    let mut lacking: Vec<(String, String)> = Vec::new();
    for n in tree.nodes() {
        if let Some(k) = key(n).filter(|k| !have.contains(k)) {
            have.insert(k.clone());
            lacking.push((k.1, n.to_xml()));
        }
    }
    let mut add_styles = String::new();
    let mut named = format!("{new_body}{auto}");
    loop {
        let (used, left): (Vec<_>, Vec<_>) = lacking.into_iter().partition(|(name, _)| named.contains(&format!("=\"{}\"", esc(name))));
        lacking = left;
        if used.is_empty() {
            break;
        }
        for (_, x) in used {
            named.push_str(&x);
            add_styles.push_str(&x);
        }
    }

    // ---- faces, automatic styles and namespaces
    let faces = |w: &W, tree: &Node, used: &str| -> String {
        let mut have: HashSet<String> = HashSet::new();
        walk_nodes(tree, &mut |n| {
            if n.name == "style:font-face" {
                have.extend(n.attr("style:name").map(str::to_string));
            }
        });
        let decls = w.font_decls();
        let decls = xml::parse(&decls);
        let mut s = String::new();
        walk_nodes(&decls, &mut |n| {
            if let Some(name) = n.attr("style:name").filter(|_| n.name == "style:font-face") {
                let q = format!("=\"{}\"", esc(name));
                if !have.contains(name) && used.match_indices(&q).any(|(i, _)| used[..i].rsplit(' ').next().is_some_and(|k| k.starts_with("style:font-name"))) {
                    s.push_str(&n.to_xml());
                }
            }
        });
        s
    };
    let new_faces = faces(&w, &content_tree, &format!("{new_body}{auto}"));
    insert_into(&mut new_content, "office:font-face-decls", &new_faces, &["<office:automatic-styles", "<office:body"])?;
    insert_into(&mut new_content, "office:automatic-styles", &auto, &["<office:body"])?;
    namespaces(&mut new_content, "<office:document-content", &format!("{new_faces}{auto}{new_body}"))?;
    let new_styles = if add_styles.is_empty() {
        None
    } else {
        let mut s = styles.to_string();
        let f = faces(&w, &styles_tree, &add_styles);
        insert_into(&mut s, "office:font-face-decls", &f, &["<office:styles"])?;
        insert_into(&mut s, "office:styles", &add_styles, &["<office:automatic-styles", "<office:master-styles"])?;
        namespaces(&mut s, "<office:document-styles", &format!("{f}{add_styles}"))?;
        Some(s)
    };

    // The notes of what could not be written are about the blocks written again
    let mut part = Document { blocks: written, odf_source: true, ..Default::default() };
    part.footnotes = doc.footnotes.clone();
    let mut said = W::new(&part);
    said.unwritten_notes();
    let mut notes = said.notes;
    for n in &w.notes {
        if !notes.contains(n) {
            notes.push(n.clone());
        }
    }
    let pictures = w.pictures.split_off(pictures_of_file);
    Some(Patch { content: new_content, styles: new_styles, pictures, notes })
}

/// Set the value in the `text:user-field-decl` of a user field
fn set_declared(body: &mut String, name: &str, attr: &str, value: &str) -> bool {
    let name = format!("text:name=\"{}\"", esc(name));
    let mut from = 0;
    while let Some(start) = body[from..].find("<text:user-field-decl ").map(|i| i + from) {
        let Some(end) = body[start..].find('>').map(|i| i + start) else { return false };
        if body[start..end].contains(&name) {
            let mark = format!(" {attr}=\"");
            let Some(a) = body[start..end].find(&mark).map(|i| i + start + mark.len()) else { return false };
            let Some(b) = body[a..].find('"').map(|i| i + a) else { return false };
            body.replace_range(a..b, &esc(value));
            return true;
        }
        from = end;
    }
    false
}

/// Put `add` at the end of the element `name` of a part. A part that does not have the element
/// gets it before the first of `before` that it has
fn insert_into(part: &mut String, name: &str, add: &str, before: &[&str]) -> Option<()> {
    if add.is_empty() {
        return Some(());
    }
    if let Some(at) = part.find(&format!("</{name}>")) {
        part.insert_str(at, add);
        return Some(());
    }
    let empty = format!("<{name}/>");
    if let Some(at) = part.find(&empty) {
        part.replace_range(at..at + empty.len(), &format!("<{name}>{add}</{name}>"));
        return Some(());
    }
    let at = before.iter().find_map(|b| part.find(b))?;
    part.insert_str(at, &format!("<{name}>{add}</{name}>"));
    Some(())
}

/// Declare on the root of a part the namespaces that the added XML uses and the part has not
fn namespaces(part: &mut String, root: &str, added: &str) -> Option<()> {
    let at = part.find(root)? + root.len();
    let tag_end = at + part[at..].find('>')?;
    let tag = part[at..tag_end].to_string();
    let mut add = String::new();
    for decl in NS.split(' ').filter(|d| d.starts_with("xmlns:")) {
        let prefix = &decl[6..decl.find('=')?];
        if !tag.contains(&format!("xmlns:{prefix}=")) && (added.contains(&format!("<{prefix}:")) || added.contains(&format!(" {prefix}:"))) {
            add.push(' ');
            add.push_str(decl);
        }
    }
    part.insert_str(at, &add);
    Some(())
}

// ---- the check ---------------------------------------------------------------

/// Remove the numbers the reader counts out as it reads (ids of shapes, fields and bookmarks)
fn unnumbered(s: &str) -> String {
    let mut s = s.to_string();
    for mark in ["id=\\\"", "id=\"", "rIdodt", "\"odt", "__Annotation__"] {
        let mut out = String::with_capacity(s.len());
        let mut rest = s.as_str();
        while let Some(i) = rest.find(mark) {
            let at = i + mark.len();
            out.push_str(&rest[..at]);
            rest = rest[at..].trim_start_matches(|c: char| c.is_ascii_digit());
        }
        out.push_str(rest);
        s = out;
    }
    s
}

/// A picture by what it holds, so that comparing does not print its bytes
fn digest(b: &Arc<Vec<u8>>) -> Arc<Vec<u8>> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b.hash(&mut h);
    Arc::new(h.finish().to_le_bytes().to_vec())
}

/// The text and the formatting of a paragraph, without what only says how the model got there
fn plain(p: &mut Paragraph, lists: &mut Vec<u32>, notes: &[Footnote]) {
    p.src = None;
    if let Some(s) = &mut p.sect {
        s.hf = HfKey(None);
    }
    if let Some(i) = p.list_id {
        let k = lists.iter().position(|x| *x == i).unwrap_or_else(|| {
            lists.push(i);
            lists.len() - 1
        });
        p.list_id = Some(k as u32);
    }
    // (A paragraph made in the app names no style, one that is read names Standard)
    if p.style_id.as_deref() == Some("Standard") {
        p.style_id = None;
    }
    // (Whether a property was said or comes from a style: the value is compared)
    p.align_itta = false;
    p.ind_itta = false;
    p.tabs_itta = false;
    p.border_itta = false;
    p.before_itta = false;
    p.after_itta = false;
    p.line_itta = false;
    p.line_drawn_pt = None;
    p.odf_empty_face = None;
    if p.runs.iter().any(|r| !r.text.is_empty()) {
        p.odf_empty_span = None;
    }
    let mut inside: Vec<Footnote> = Vec::new();
    let mut runs: Vec<Run> = Vec::new();
    for mut r in std::mem::take(&mut p.runs) {
        r.fmt.itta = Default::default();
        r.fmt.odf_control = None;
        for rev in [&mut r.fmt.rev, &mut r.fmt.rpr_change].into_iter().flatten() {
            Arc::make_mut(rev).author_no = 0;
        }
        if let Some(f) = &mut r.fmt.footnote {
            inside.extend(notes.iter().find(|n| n.id == f.id && n.endnote == f.endnote).cloned());
            f.id.clear();
        }
        // The language of a run is that of one script: it says nothing of the letters of the
        // other one. American English is what a run without a language is
        let mut pieces: Vec<(bool, String)> = Vec::new();
        for c in std::mem::take(&mut r.text).chars() {
            let east = typeset::font::odf_script(c) == Some(true);
            match pieces.last_mut() {
                Some((e, t)) if *e == east => t.push(c),
                _ => pieces.push((east, c.to_string())),
            }
        }
        if pieces.is_empty() {
            pieces.push((false, String::new()));
        }
        for (east, text) in pieces {
            let mut r = r.clone();
            r.text = text;
            let cjk = |l: &str| ["ja", "zh", "ko"].contains(&l.split('-').next().unwrap_or(""));
            if r.fmt.lang.as_deref().is_some_and(|l| l == "en-US" || cjk(l) != east) {
                r.fmt.lang = None;
            }
            match runs.last_mut() {
                Some(l) if l.fmt == r.fmt && l.size_pt == r.size_pt && l.font == r.font && r.fmt.field.is_none() && r.fmt.footnote.is_none() => l.text.push_str(&r.text),
                _ => runs.push(r),
            }
        }
    }
    if runs.iter().any(|r| !r.text.is_empty() || r.fmt.footnote.is_some()) {
        runs.retain(|r| !r.text.is_empty() || r.fmt.footnote.is_some());
    }
    p.runs = runs;
    if let Some(m) = &mut p.mark {
        m.fmt.itta = Default::default();
    }
    for d in &mut p.rev.deleted {
        Arc::make_mut(&mut d.rev).author_no = 0;
        if let Some(o) = &mut d.outer {
            Arc::make_mut(o).author_no = 0;
        }
    }
    for m in p.rev.mark.iter_mut() {
        m.author_no = 0;
    }
    let mut pictures = std::mem::take(&mut p.images);
    pictures.append(&mut p.images_new);
    for i in &mut pictures {
        i.bytes = digest(&i.bytes);
        i.src = None;
    }
    p.images = pictures;
    // (The notes and the offsets of the anchors are compared through the text)
    for f in &mut inside {
        for q in &mut f.paragraphs {
            plain(q, lists, &[]);
        }
    }
    let mut offs: Vec<(String, usize)> = std::mem::take(&mut p.anchor_offs).into_iter().map(|(k, v)| (unnumbered(&k), v)).collect();
    offs.sort();
    if !offs.is_empty() || !inside.is_empty() {
        p.raw_adoc = Some(format!("{offs:?}{inside:?}"));
    }
}

/// The text of a block as it is compared
fn form(b: &Block, lists: &mut Vec<u32>, notes: &[Footnote]) -> String {
    let mut b = b.clone();
    match &mut b {
        Block::Para(p) => {
            plain(p, lists, notes);
            if let Some(t) = p.nested.as_deref_mut() {
                t.for_each_paragraph_mut(&mut |q| plain(q, lists, notes));
            }
        }
        Block::Table(t) => {
            // (A table that states no width has the width of its columns, which the writer states)
            if t.width_mm.is_some_and(|w| (w - t.col_mm.iter().sum::<f32>()).abs() < 0.2) {
                t.width_mm = None;
            }
            // (Only says that the file gave the cell a value)
            t.rows.iter_mut().flatten().for_each(|c| c.odf_valued = false);
            t.for_each_paragraph_mut(&mut |q| plain(q, lists, notes))
        }
    }
    unnumbered(&format!("{b:?}"))
}

/// Whether two forms say the same. Numbers outside the strings may differ by what the writer
/// rounds off (it writes lengths with two to four decimals)
fn near(a: &str, b: &str) -> Option<usize> {
    if a == b {
        return None;
    }
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    let (mut quoted, mut escaped) = (false, false);
    let number = |s: &[u8], at: usize| -> (usize, Option<f64>) {
        let mut k = at + usize::from(s[at] == b'-');
        while k < s.len() && (s[k].is_ascii_digit() || (s[k] == b'.' && s.get(k + 1).is_some_and(u8::is_ascii_digit))) {
            k += 1;
        }
        (k, std::str::from_utf8(&s[at..k]).ok().and_then(|v| v.parse().ok()))
    };
    while i < a.len() && j < b.len() {
        let starts = |s: &[u8], k: usize| s[k].is_ascii_digit() || (s[k] == b'-' && s.get(k + 1).is_some_and(u8::is_ascii_digit));
        if !quoted && starts(a, i) && starts(b, j) {
            let ((k, x), (l, y)) = (number(a, i), number(b, j));
            match (x, y) {
                (Some(x), Some(y)) if (x - y).abs() <= 0.011 => {}
                _ => return Some(i),
            }
            (i, j) = (k, l);
            continue;
        }
        if a[i] != b[j] {
            return Some(i);
        }
        match a[i] {
            _ if escaped => escaped = false,
            b'\\' if quoted => escaped = true,
            b'"' => quoted = !quoted,
            _ => {}
        }
        i += 1;
        j += 1;
    }
    (i < a.len() || j < b.len()).then_some(i)
}

/// What the read back differs in, if it does
fn differs(want: &Document, got: &Document) -> Option<String> {
    if want.blocks.len() != got.blocks.len() {
        return Some(format!("{} blocks read back as {}", want.blocks.len(), got.blocks.len()));
    }
    // The formatting is compared as it shows: a run that says bold over a bold style and one
    // that says nothing look the same
    let theme = typeset::theme::default_theme();
    let (shown_want, shown_got) = (typeset::theme::compose(want, &theme), typeset::theme::compose(got, &theme));
    let (mut a, mut b) = (Vec::new(), Vec::new());
    for (i, (x, y)) in shown_want.blocks.iter().zip(&shown_got.blocks).enumerate() {
        let (x, y) = (form(x, &mut a, &want.footnotes), form(y, &mut b, &got.footnotes));
        if let Some(at) = near(&x, &y) {
            let cut = |s: &str| String::from_utf8_lossy(&s.as_bytes()[at.saturating_sub(60)..(at + 60).min(s.len())]).into_owned();
            return Some(format!("block {i}: {} / {}", cut(&x), cut(&y)));
        }
    }
    // The rest: the file may define more (the styles the new text needs)
    let (mut x, mut y) = (rest(want), rest(got));
    let fewer = x.styles.iter().any(|s| !y.styles.contains(s)) || x.odf_draw_defs.iter().any(|d| !y.odf_draw_defs.contains(d));
    for d in [&mut x, &mut y] {
        d.styles = Vec::new();
        d.odf_draw_defs = Vec::new();
        d.odf_fonts = Vec::new();
    }
    (fewer || x != y).then(|| "the document around the body reads differently".to_string())
}
