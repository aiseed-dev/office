//! **Markdown as a document**: [`read`] turns a `.md` file into the document model, and
//! [`write`] turns a document back into Markdown (docs/design/markdown.ja.adoc).
//!
//! The reader gives each Markdown element the shape that the AsciiDoc reader (`adoc.rs`) gives the
//! same meaning: a heading is a `Heading(n)` paragraph, a bullet is a paragraph with
//! `ListKind::Bullet` and `indent` for the depth, a code block is the run of `コードブロック`
//! paragraphs between two `ブロックの区切り` lines, a rule is a `横の区切り線` line, a task item is a
//! `チェック` line, and so on. Both readers share the constructors where there is one (the
//! code block and the rule are made by the AsciiDoc reader itself).
//!
//! [`blocks_for_paste`] gives the blocks of a Markdown text that is pasted into a document.

use crate::doc::{
    Align as DAlign, Block as DBlock, Cellbox, CharFormat, Document, Footnote, FootnoteRef, InlineImage, ListKind,
    ParaStyle, Paragraph, Run, Table,
};
use crate::md::{Align, Block, Ext, Inline, Item};

/// The style name of an inline code run (the same as the AsciiDoc reader's)
pub(crate) const MONO: &str = crate::adoc::MONO;
/// The paragraph style name of a task item
const TASK: &str = "チェック";
/// The deepest heading the model has (Markdown has six levels)
const MAX_HEADING: u8 = 6;

// ---------------------------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------------------------

/// A Markdown file as a document. GitHub's dialect is the default: tables, task items,
/// strike-through, fenced code, and footnotes.
pub fn read(src: &str) -> Document {
    let whole = src;
    let (front, src) = split_front_matter(src);
    let parsed = crate::md::parse_doc(src, Ext::document());
    let mut r = Reader { doc: Document { kinsoku_rules: crate::doc::KinsokuRules::high(), ..Default::default() }, notes: parsed.notes, fresh: 0, lists: 0, office: None, labels: Vec::new() };
    if let Some(entries) = front {
        r.doc.attrs.push((FRONT.to_string(), String::new()));
        for e in entries {
            match e {
                FrontEntry::Simple(k, v) => {
                    if k == "title" {
                        r.doc.props.title = unquote(&v);
                    }
                    // The name of the format, as `:書式:` is in AsciiDoc (the old keys too)
                    if crate::adoc::is_format_key(&k) && !unquote(&v).is_empty() {
                        r.doc.template = Some(unquote(&v));
                    }
                    r.doc.attrs.push((k, v));
                }
                FrontEntry::Opaque(raw) => r.doc.attrs.push((OPAQUE.to_string(), raw)),
            }
        }
    }
    let mut out = Vec::new();
    // How many model blocks each top-level Markdown block made (for the kept source)
    let mut counts = Vec::new();
    for b in &parsed.blocks {
        let before = out.len();
        r.block(b, 0, &mut out);
        counts.push(out.len() - before);
    }
    r.doc.blocks = out;
    let labels = r.labels;
    let mut doc = r.doc;
    if parsed.starts.is_empty() {
        return doc;
    }
    // The source text of each top-level block: from its first line to the next block's
    let ls = crate::keep::line_starts(src);
    let at = |line: usize| ls.get(line).copied().unwrap_or(src.len());
    let mut spans = Vec::new();
    for (k, n) in counts.iter().enumerate() {
        let from_line = if k == 0 { 0 } else { parsed.starts[k] };
        let to_line = parsed.starts.get(k + 1).copied();
        let (a, b) = (at(from_line), to_line.map_or(src.len(), at));
        let end_line = to_line.unwrap_or(usize::MAX);
        let defs: String = parsed
            .removed
            .iter()
            .filter(|l| **l >= from_line && **l < end_line)
            .map(|l| &src[at(*l)..at(*l + 1)])
            .collect();
        // Definitions after the last line of the block stay where they are when the block is changed
        let text_at = |l: usize| src[at(l)..at(l + 1)].trim();
        let last = (from_line..end_line.min(ls.len())).rev().find(|l| !text_at(*l).is_empty() && !parsed.removed.contains(l));
        let first_def = parsed.removed.iter().copied().find(|l| *l >= from_line && *l < end_line);
        match (first_def, last) {
            (Some(d), Some(l)) if d > l => {
                spans.push((*n, src[a..at(d)].to_string(), String::new()));
                spans.push((0, src[at(d)..b].to_string(), defs));
            }
            _ => spans.push((*n, src[a..b].to_string(), defs)),
        }
    }
    let head = whole[..whole.len() - src.len()].to_string();
    let hh = head_hash(&doc);
    let crlf = whole.contains("\r\n");
    let mut keep = crate::keep::SourceKeep::new(head, hh, 0, &doc, spans, crlf, crate::keep_fine::Dialect::Md);
    keep.notes = labels
        .into_iter()
        .filter_map(|(id, label)| {
            let k = r.notes.iter().position(|n| n.0 == label)?;
            let (a, b) = parsed.note_lines[k];
            let hash = note_hash(doc.footnotes.iter().find(|f| f.id == id)?);
            Some(crate::keep::NoteKeep { id, label, hash, text: src[at(a)..at(b)].to_string() })
        })
        .collect();
    doc.keep = Some(std::sync::Arc::new(keep));
    build_fine(&mut doc);
    doc
}

fn note_hash(f: &Footnote) -> u64 {
    crate::keep::hash_text(&[&format!("{:?}", f.paragraphs)])
}

/// The labels the footnotes had in the file (the id, the label)
fn labels_of(k: &crate::keep::SourceKeep) -> Vec<(String, String)> {
    k.notes.iter().map(|n| (n.id.clone(), n.label.clone())).collect()
}

/// The hashes of blocks for comparing what two texts say. The ids of the footnotes are given
/// anew each time a text is read, so they do not count
fn said(mut blocks: Vec<DBlock>) -> Vec<u64> {
    crate::anchor_edit::each_paragraph_mut(&mut blocks, &mut |p| {
        for r in &mut p.runs {
            if let Some(n) = &mut r.fmt.footnote {
                n.id.clear();
            }
        }
    });
    crate::keep_fine::content_hashes(&blocks)
}

/// Cuts the tables and lists of the kept source into units ([`crate::keep_fine`])
fn build_fine(doc: &mut Document) {
    let Some(mut keep) = doc.keep.take() else { return };
    {
        let d: &Document = doc;
        let mut w = Writer { doc: d, lost: Vec::new(), notes: Vec::new(), out: String::new(), in_list: false, end: d.blocks.len(), labels: labels_of(&keep) };
        let shift = w.has_title() as u8;
        std::sync::Arc::make_mut(&mut keep).build_fine(&d.blocks, crate::keep_fine::Dialect::Md, |from, to| {
            w.out.clear();
            w.in_list = false;
            w.range(from, to, shift);
            std::mem::take(&mut w.out)
        });
    }
    doc.keep = Some(keep);
}

/// A hash of what the front matter is written from
fn head_hash(doc: &Document) -> u64 {
    crate::keep::hash_text(&[&format!("{:?}", doc.attrs), &doc.props.title])
}

/// Takes the hashes of the blocks again, after the document was changed on opening (pictures
/// were filled in from their files): the blocks as they are now count as unchanged.
pub fn seal(doc: &mut Document) {
    let blocks = std::mem::take(&mut doc.blocks);
    if let Some(k) = doc.keep.as_mut() {
        std::sync::Arc::make_mut(k).reseal(&blocks);
    }
    doc.blocks = blocks;
    build_fine(doc);
}

/// **Sets or clears the name of the format** in the front matter (`書式: 通知文`).
///
/// - `Some(name)`: the line `書式: name` replaces the line that names the format (any of the
///   keys `書式`, `template`, `テンプレート`) or is added at the end of the front matter; a
///   document without front matter gets one.
/// - `None`: the line is removed, and the whole front matter when nothing else is left in it.
///   Front matter is never added for no name (a file without a name uses the standard format of
///   its folder).
///
/// The other entries stay as they are.
pub fn set_format(doc: &mut Document, name: Option<&str>) {
    let is_name = |k: &str| crate::adoc::is_format_key(k);
    match name {
        Some(n) => {
            let value = quote_value(n);
            if !doc.attrs.iter().any(|(k, _)| k == FRONT) {
                doc.attrs.insert(0, (FRONT.to_string(), String::new()));
            }
            let mut placed = false;
            let mut kept: Vec<(String, String)> = Vec::new();
            for (k, v) in std::mem::take(&mut doc.attrs) {
                if is_name(&k) {
                    if !placed {
                        placed = true;
                        kept.push(("書式".to_string(), value.clone()));
                    }
                } else {
                    kept.push((k, v));
                }
            }
            if !placed {
                kept.push(("書式".to_string(), value));
            }
            doc.attrs = kept;
            doc.template = Some(n.to_string());
        }
        None => {
            doc.attrs.retain(|(k, _)| !is_name(k));
            doc.template = None;
            // Nothing left but the marker (and blank lines of the block): no front matter
            let empty = doc
                .attrs
                .iter()
                .all(|(k, v)| k == FRONT || (k == OPAQUE && v.trim().is_empty()));
            if empty && doc.props.title.is_empty() {
                doc.attrs.clear();
            }
        }
    }
}

/// The key of the attribute that marks a document read from a file with front matter
pub(crate) const FRONT: &str = "md:front";
/// The key of an attribute that holds a part of the front matter the reader does not take apart
/// (a list, a nested map, a comment, a block of text), written back as it was
pub(crate) const OPAQUE: &str = "md:yaml";

/// One entry of the front matter
enum FrontEntry {
    /// `key: value` on one line (the value as written)
    Simple(String, String),
    /// Anything else, lines kept as they were
    Opaque(String),
}

/// The `key` of a `key: value` line that starts in the first column
fn front_key(l: &str) -> Option<(&str, &str)> {
    let first = l.chars().next()?;
    if first.is_whitespace() || matches!(first, '-' | '#' | '"' | '\'' | '[' | '{' | '>' | '|' | '&' | '*' | '!' | '%' | '@' | '`') {
        return None;
    }
    let at = l.find(':')?;
    let (k, rest) = (&l[..at], &l[at + 1..]);
    if k.trim_end() != k || !(rest.is_empty() || rest.starts_with(' ')) {
        return None;
    }
    Some((k, rest.trim()))
}

/// The leading block between two `---` lines, when it looks like YAML (every line is a `key:`
/// line, a comment, a list item, or indented), and the text after it. Anything else is Markdown
fn split_front_matter(src: &str) -> (Option<Vec<FrontEntry>>, &str) {
    let text = src.strip_prefix('\u{feff}').unwrap_or(src);
    let mut lines = text.split_inclusive('\n');
    if lines.next().map(|l| l.trim_end_matches(['\r', '\n', ' '])) != Some("---") {
        return (None, src);
    }
    let mut body: Vec<&str> = Vec::new();
    let mut consumed = text.find('\n').map_or(text.len(), |n| n + 1);
    let mut closed = false;
    for l in lines {
        consumed += l.len();
        let t = l.trim_end_matches(['\r', '\n', ' ']);
        if t == "---" || t == "..." {
            closed = true;
            break;
        }
        body.push(t_line(l));
    }
    if !closed {
        return (None, src);
    }
    let plausible = body.iter().all(|l| {
        l.trim().is_empty() || l.starts_with(char::is_whitespace) || l.starts_with('#') || l.starts_with("- ") || *l == "-" || front_key(l).is_some()
    });
    if !plausible || !body.iter().any(|l| front_key(l).is_some()) {
        return (None, src);
    }
    // Group the lines: a key line takes the indented lines and list items after it
    let mut entries: Vec<FrontEntry> = Vec::new();
    let mut i = 0;
    while i < body.len() {
        let l = body[i];
        let mut j = i + 1;
        if front_key(l).is_some() {
            while j < body.len() && (body[j].starts_with(char::is_whitespace) && !body[j].trim().is_empty() || body[j].starts_with("- ") || body[j] == "-") {
                j += 1;
            }
            // A blank line inside a block belongs to it only when more of the block follows
            let (k, v) = front_key(l).unwrap();
            if j == i + 1 && !v.is_empty() && !v.starts_with(['|', '>']) {
                entries.push(FrontEntry::Simple(k.to_string(), v.to_string()));
            } else {
                entries.push(FrontEntry::Opaque(body[i..j].join("\n")));
            }
        } else {
            // A comment, a blank line, or something that follows no key
            entries.push(FrontEntry::Opaque(l.to_string()));
        }
        i = j;
    }
    // Take the rest of the source after the closing line (the offset of the marks is in `text`)
    let rest = text.get(consumed.min(text.len())..).unwrap_or("");
    (Some(entries), rest.trim_start_matches('\n'))
}

fn t_line(l: &str) -> &str {
    l.trim_end_matches(['\r', '\n'])
}

/// A YAML scalar without its quotes
fn unquote(v: &str) -> String {
    let v = v.trim();
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        let mut out = String::new();
        let mut it = v[1..v.len() - 1].chars();
        while let Some(c) = it.next() {
            if c == '\\' {
                match it.next() {
                    Some('n') => out.push('\n'),
                    Some(c2) => out.push(c2),
                    None => {}
                }
            } else {
                out.push(c);
            }
        }
        out
    } else if v.len() >= 2 && v.starts_with('\'') && v.ends_with('\'') {
        v[1..v.len() - 1].replace("''", "'")
    } else {
        v.to_string()
    }
}

/// A value as it is written after `key: ` (quoted when plain writing would read as something else)
fn quote_value(v: &str) -> String {
    let plain_ok = !v.is_empty()
        && v.trim() == v
        && !v.contains(": ")
        && !v.contains(" #")
        && !v.ends_with(':')
        && !v.contains('\n')
        && !v.starts_with(['-', '?', ':', ',', '[', ']', '{', '}', '#', '&', '*', '!', '|', '>', '\'', '"', '%', '@', '`']);
    if plain_ok {
        v.to_string()
    } else {
        format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"))
    }
}

struct Reader {
    doc: Document,
    /// The footnote definitions of the file
    notes: Vec<(String, Vec<Block>)>,
    /// The label of each footnote made (the id, the label)
    labels: Vec<(String, String)>,
    /// The number of footnotes made so far (their ids are `adoc1`, `adoc2`, ...)
    fresh: usize,
    /// The number of lists read so far
    lists: u32,
    /// Set when the blocks go into a document that has no Markdown or AsciiDoc source
    office: Option<Office>,
}

/// The state of a reader that makes blocks for a docx or an odt ([`blocks_for_paste`])
#[derive(Default)]
struct Office {
    /// The `list_id` of the numbered list around the one being read: its levels count together
    around: Option<u32>,
    /// The last numbered list that stood in no other list, and the number of its last item. A list
    /// that starts with the next number goes on with it (the text between them ended the first)
    last: Option<(u32, u32)>,
}

/// The multilevel numbers (`1.`, `1.1.`) of the gallery, for the numbered lists of a docx
pub(crate) const OFFICE_NUMBERS: u8 = crate::list_preset::PASTED_NUMBERS;

/// The blocks of a pasted Markdown text ([`crate::md_paste`]). The lists get ids after `first`.
/// With `office` set, what the readers keep as marked source lines (the fences of a code block, a
/// task item, a rule) becomes ordinary paragraphs, which any program shows as they look here
pub(crate) fn blocks_for_paste(blocks: &[Block], office: bool, first: u32) -> Vec<DBlock> {
    let mut r = Reader { doc: Document::default(), notes: Vec::new(), fresh: 0, lists: first, office: office.then(Office::default), labels: Vec::new() };
    let mut out = Vec::new();
    r.blocks(blocks, 0, &mut out);
    if office {
        for b in &mut out {
            match b {
                DBlock::Para(p) => plain_code_runs(p),
                DBlock::Table(t) => {
                    t.rows.iter_mut().flatten().flat_map(|c| &mut c.paragraphs).for_each(plain_code_runs);
                    // The standard format makes the header bold; a docx says it in the cells
                    let head = t.rows.first_mut().into_iter().flatten().flat_map(|c| &mut c.paragraphs);
                    head.flat_map(|p| &mut p.runs).for_each(|r| r.fmt.bold = true);
                }
            }
        }
    }
    out
}

/// Inline code as characters in a fixed-width face (a docx has no style named `等幅`)
fn plain_code_runs(p: &mut Paragraph) {
    for r in &mut p.runs {
        if r.fmt.style_id.as_deref() == Some(MONO) {
            r.fmt.style_id = None;
            r.font = Some(OFFICE_MONO.to_string());
            r.fmt.no_proof = true;
        }
    }
}

/// The fixed-width face of code in a docx: every Windows and Word for Mac has it
pub(crate) const OFFICE_MONO: &str = "ＭＳ ゴシック";
/// The colour behind a code block, the one of the standard format
const OFFICE_CODE_SHADE: &str = "F4F6F8";

/// The lines of a code block as shaded paragraphs in a fixed-width face
pub(crate) fn office_code(text: &str) -> Vec<DBlock> {
    let last = text.split('\n').count() - 1;
    text.split('\n')
        .enumerate()
        .map(|(i, l)| {
            let mut r = run(l, CharFormat { no_proof: true, ..Default::default() });
            r.font = Some(OFFICE_MONO.to_string());
            // No space between the lines, also where the style of the text has one after a paragraph
            DBlock::Para(Paragraph { runs: vec![r], shade: Some(OFFICE_CODE_SHADE.to_string()), before_explicit: i > 0, after_explicit: i < last, ..Default::default() })
        })
        .collect()
}

/// A rule as an empty paragraph with a line under it
pub(crate) fn office_rule() -> DBlock {
    let border = crate::doc::ParaBorder { bottom: true, space_pt: 1.0, w_pt: 0.5, ..Default::default() };
    DBlock::Para(Paragraph { runs: vec![run("", CharFormat::default())], border, ..Default::default() })
}

/// The state of the inline run being flattened
#[derive(Clone, Default)]
struct Fmt {
    bold: bool,
    italic: bool,
    strike: bool,
    mono: bool,
    link: Option<String>,
}

impl Reader {
    fn blocks(&mut self, blocks: &[Block], depth: u8, out: &mut Vec<DBlock>) {
        for b in blocks {
            self.block(b, depth, out);
        }
    }

    fn block(&mut self, b: &Block, depth: u8, out: &mut Vec<DBlock>) {
        match b {
            Block::Heading(n, inl) => {
                let mut p = Paragraph { style: ParaStyle::Heading((*n).min(MAX_HEADING)), ..Default::default() };
                p.runs = self.runs(inl);
                out.push(DBlock::Para(p));
            }
            Block::Para(inl) => self.para(inl, out),
            Block::Quote(inner) => {
                let mut tmp = Vec::new();
                self.blocks(inner, 0, &mut tmp);
                for b in tmp {
                    if let DBlock::Para(mut p) = b {
                        // A quote holds text; a code block or a rule inside it keeps its own shape
                        if p.style == ParaStyle::Body && p.style_id.is_none() {
                            p.style = ParaStyle::Quote;
                        }
                        out.push(DBlock::Para(p));
                    } else {
                        out.push(b);
                    }
                }
            }
            Block::Code { text, .. } if self.office.is_some() => out.extend(office_code(text)),
            Block::Code { lang, text } => out.extend(code_block(lang, text)),
            Block::Rule if self.office.is_some() => out.push(office_rule()),
            Block::Rule => out.extend(adoc_fragment("'''")),
            Block::Html(text) => out.extend(html_block(text)),
            Block::List { ordered, start, items } => {
                if self.office.is_some() {
                    self.office_list(*ordered, *start, items, depth, out);
                    return;
                }
                // Each list has its own id: the numbers go on across a paragraph that continues an item
                self.lists += 1;
                let id = self.lists;
                for (k, item) in items.iter().enumerate() {
                    self.item(*ordered, *start, *start + k as u32, id, item, depth, out);
                }
            }
            Block::Table { aligns, head, rows } => out.push(DBlock::Table(self.table(aligns, head, rows))),
        }
    }

    /// A paragraph. One that holds only pictures becomes a picture paragraph for each of them
    fn para(&mut self, inl: &[Inline], out: &mut Vec<DBlock>) {
        let only_images = self.office.is_none() && !inl.is_empty() && inl.iter().all(|i| matches!(i, Inline::Image { .. } | Inline::Soft | Inline::Break));
        if only_images && inl.iter().any(|i| matches!(i, Inline::Image { .. })) {
            for i in inl {
                if let Inline::Image { alt, url } = i {
                    out.push(DBlock::Para(image_para(url, alt)));
                }
            }
            return;
        }
        out.push(DBlock::Para(Paragraph { runs: self.runs(inl), ..Default::default() }));
    }

    fn item(&mut self, ordered: bool, start: u32, number: u32, list_id: u32, item: &Item, depth: u8, out: &mut Vec<DBlock>) {
        let mut rest = item.blocks.as_slice();
        let mut head = Paragraph::default();
        let mut head_runs = Vec::new();
        if let Some(Block::Para(inl)) = rest.first() {
            head_runs = self.runs(inl);
            rest = &rest[1..];
        }
        match item.task {
            Some(checked) if self.office.is_some() => {
                head.indent = depth;
                head.runs = vec![run(if checked { "☑ " } else { "☐ " }, CharFormat::default())];
                head.runs.extend(head_runs);
            }
            Some(checked) => {
                // The AsciiDoc reader keeps a task item as its source line and names the paragraph
                // (the text keeps its marks, `*bold*`, the way the AsciiDoc reader keeps the line)
                let text = crate::adoc::runs_text(&head_runs, &self.doc).replace('\n', " ");
                let line = format!("{} [{}] {}", "*".repeat(depth as usize + 1), if checked { "x" } else { " " }, text);
                head.style_id = Some(TASK.to_string());
                head.raw_adoc = Some(format!("{line}\n"));
                head.runs = vec![run(&line, CharFormat::default())];
            }
            None => {
                head.list = if ordered { ListKind::Number } else { ListKind::Bullet };
                head.indent = depth;
                // Every list has its id, also a bullet list: a list inside an item must not make the
                // layout forget the numbers of the list around it
                head.list_id = Some(list_id);
                if ordered && start != 1 {
                    // A list that does not start at 1 numbers each item, the way the AsciiDoc reader keeps `7.`
                    head.list_text = Some(format!("{number}."));
                }
                head.runs = head_runs;
            }
        }
        out.push(DBlock::Para(head));
        // Lists inside the item go one level deeper; any other block follows the item
        // After a code block or a table the writer has no item to continue
        let mut in_item = true;
        for b in rest {
            match b {
                Block::List { .. } => self.block(b, depth + 1, out),
                // A paragraph of the item after its first: it has the indent of the item's text
                // and no mark, so the numbers of the list go on after it
                Block::Para(_) => {
                    let mut tmp = Vec::new();
                    self.block(b, 0, &mut tmp);
                    for t in tmp {
                        match t {
                            DBlock::Para(mut p) if in_item && p.list == ListKind::None && p.style == ParaStyle::Body && p.style_id.is_none() => {
                                p.indent = depth + 1;
                                out.push(DBlock::Para(p));
                            }
                            other => out.push(other),
                        }
                    }
                }
                // A code block, a quote and an HTML block of the item: their lines have the indent of
                // the item's text, so the writer puts them back under it and the numbers go on
                Block::Code { .. } | Block::Quote(_) | Block::Html(_) if in_item && self.office.is_none() => {
                    let at = out.len();
                    self.block(b, 0, out);
                    let plain = out[at..].iter().all(|b| matches!(b, DBlock::Para(p) if p.list == ListKind::None && p.indent == 0));
                    in_item = plain;
                    for b in out[at..].iter_mut().filter(|_| plain) {
                        if let DBlock::Para(p) = b {
                            p.indent = depth + 1;
                        }
                    }
                }
                other => {
                    in_item = false;
                    self.block(other, 0, out)
                }
            }
        }
    }

    /// A list for a docx or an odt. Bullets take the first bullet of the gallery; numbers take the
    /// list of [`crate::PresetKind::Pasted`], one instance for each list with the numbered lists inside it, so that every
    /// list of the text starts at its own number in the saved file too
    fn office_list(&mut self, ordered: bool, start: u32, items: &[Item], depth: u8, out: &mut Vec<DBlock>) {
        let office = self.office.get_or_insert_default();
        let around = office.around;
        let (mut id, mut fixed) = (None, false);
        if ordered {
            id = match (around, office.last) {
                (Some(a), _) => Some(a),
                (None, Some((l, n))) if depth == 0 && start == n + 1 => Some(l),
                _ => None,
            };
            // A list that starts elsewhere keeps its numbers as characters of the mark
            fixed = id.is_none() && start != 1;
            if id.is_none() && !fixed {
                self.lists += 1;
                id = Some(crate::preset_list_id(OFFICE_NUMBERS, self.lists));
            }
        }
        for (k, item) in items.iter().enumerate() {
            let number = start + k as u32;
            let at = out.len();
            if let Some(o) = self.office.as_mut() {
                o.around = if ordered { id } else { around };
            }
            self.item(ordered, 1, number, 0, item, depth, out);
            let Some(DBlock::Para(p)) = out.get_mut(at) else { continue };
            if p.list == ListKind::None {
                continue;
            }
            p.list_id = id;
            if !ordered {
                if let Some(b) = crate::presets_of(crate::PresetKind::Bullet).next() {
                    p.list_text = Some(b.level(0).text.to_string());
                    p.list_font = b.level(0).screen_font().map(str::to_string);
                }
            } else if fixed {
                p.list_text = Some(format!("{number}."));
            }
        }
        if let Some(o) = self.office.as_mut() {
            o.around = around;
            if let (true, 0, Some(id)) = (ordered, depth, id) {
                o.last = Some((id, start + items.len() as u32 - 1));
            }
        }
    }

    fn table(&mut self, aligns: &[Align], head: &[Vec<Inline>], rows: &[Vec<Vec<Inline>>]) -> Table {
        let mut t = Table { header_row: true, ..Default::default() };
        let mut push_row = |r: &mut Reader, cells: Vec<&Vec<Inline>>| {
            let mut row = Vec::new();
            for (c, inl) in cells.into_iter().enumerate() {
                let align = match aligns.get(c) {
                    Some(Align::Center) => DAlign::Center,
                    Some(Align::Right) => DAlign::Right,
                    _ => DAlign::Left,
                };
                let p = Paragraph { runs: r.runs(inl), line_spacing: 1.0, align, ..Default::default() };
                row.push(Cellbox { paragraphs: vec![p], ..Default::default() });
            }
            t.rows.push(row);
        };
        push_row(self, head.iter().collect());
        for r in rows {
            push_row(self, r.iter().collect());
        }
        t
    }

    // ---- inline ----

    fn runs(&mut self, inl: &[Inline]) -> Vec<Run> {
        let mut out = Vec::new();
        self.flatten(inl, &Fmt::default(), &mut out);
        // A soft line break is a space, unless a wide character is next to it (the rule of the
        // AsciiDoc reader, which joins the lines of a Japanese paragraph with no space)
        join_soft(&mut out);
        out.retain(|r| !(r.text.is_empty() && r.fmt.footnote.is_none()));
        // Blanks at the ends of an emphasised run are not emphasised. Markdown cannot say it
        // (`** a **` is not emphasis), so the writer puts them outside the marks, and reading
        // the same text must give the same runs.
        let mut spread: Vec<Run> = Vec::new();
        for r in out {
            let emph = r.fmt.bold || r.fmt.italic || r.fmt.strike;
            let core = r.text.trim_matches([' ', '\t']);
            if !emph || r.fmt.style_id.is_some() || core.is_empty() || core.len() == r.text.len() {
                spread.push(r);
                continue;
            }
            let lead = &r.text[..r.text.len() - r.text.trim_start_matches([' ', '\t']).len()];
            let trail = &r.text[r.text.trim_end_matches([' ', '\t']).len()..];
            let plain = CharFormat { link: r.fmt.link.clone(), ..Default::default() };
            if !lead.is_empty() {
                spread.push(run(lead, plain.clone()));
            }
            spread.push(Run { text: core.to_string(), ..r.clone() });
            if !trail.is_empty() {
                spread.push(run(trail, plain));
            }
        }
        // Neighbours with the same look are one run (a soft line break leaves two)
        let mut merged: Vec<Run> = Vec::new();
        for r in spread {
            match merged.last_mut() {
                Some(m) if m.fmt.footnote.is_none() && r.fmt.footnote.is_none() && same_look(m, &r) => m.text.push_str(&r.text),
                _ => merged.push(r),
            }
        }
        merged
    }

    fn flatten(&mut self, inl: &[Inline], f: &Fmt, out: &mut Vec<Run>) {
        for i in inl {
            match i {
                Inline::Text(t) => out.push(run(t, fmt_of(f))),
                Inline::Code(t) => out.push(run(t, fmt_of(&Fmt { mono: true, ..f.clone() }))),
                Inline::Emph(c) => self.flatten(c, &Fmt { italic: true, ..f.clone() }, out),
                Inline::Strong(c) => self.flatten(c, &Fmt { bold: true, ..f.clone() }, out),
                Inline::Strike(c) => self.flatten(c, &Fmt { strike: true, ..f.clone() }, out),
                Inline::Link { text, url } => self.flatten(text, &Fmt { link: Some(url.clone()), ..f.clone() }, out),
                // A docx cannot show a picture that is only an address: its description as a link
                Inline::Image { alt, url } if self.office.is_some() => {
                    out.push(run(if alt.is_empty() { url } else { alt }, fmt_of(&Fmt { link: Some(url.clone()), ..f.clone() })))
                }
                // The model has no inline picture with a description: the AsciiDoc reader keeps
                // `image:path[alt]` as text, and so does this one
                Inline::Image { alt, url } => out.push(run(&format!("image:{url}[{alt}]"), fmt_of(f))),
                Inline::Break => out.push(run("\n", fmt_of(f))),
                // (`<br>` at the end of a line: the line end after it is no space)
                Inline::Soft if out.last().is_some_and(|r| r.text.ends_with('\n')) => {}
                Inline::Soft => out.push(run(SOFT, fmt_of(f))),
                Inline::FootnoteRef(label) => self.note(label, out),
            }
        }
    }

    /// A footnote mark: the note's text goes to the document's list, as the AsciiDoc reader does
    fn note(&mut self, label: &str, out: &mut Vec<Run>) {
        let Some(body) = self.notes.iter().find(|(l, _)| l == label).map(|(_, b)| b.clone()) else {
            out.push(run(&format!("[^{label}]"), CharFormat::default()));
            return;
        };
        self.fresh += 1;
        let id = format!("adoc{}", self.fresh);
        self.labels.push((id.clone(), label.to_string()));
        let mut tmp = Vec::new();
        // A note inside a note has no meaning: the labels of the inner ones stay as text
        let saved = std::mem::take(&mut self.notes);
        self.blocks(&body, 0, &mut tmp);
        self.notes = saved;
        let mut paragraphs: Vec<Paragraph> = tmp
            .into_iter()
            .filter_map(|b| match b {
                DBlock::Para(mut p) => {
                    p.list = ListKind::None;
                    p.indent = 0;
                    Some(p)
                }
                DBlock::Table(_) => None,
            })
            .collect();
        if paragraphs.is_empty() {
            paragraphs.push(Paragraph::default());
        }
        self.doc.footnotes.push(Footnote { id: id.clone(), endnote: false, paragraphs, added: true, edited: false });
        out.push(run("", CharFormat { footnote: Some(FootnoteRef { id, endnote: false }), ..Default::default() }));
    }
}

/// The text of a soft line break while a paragraph is being read
const SOFT: &str = "\u{0}soft";

fn join_soft(runs: &mut [Run]) {
    for k in 0..runs.len() {
        if runs[k].text != SOFT {
            continue;
        }
        let before = runs[..k].iter().rev().find_map(|r| r.text.chars().next_back().filter(|_| r.text != SOFT));
        let after = runs[k + 1..].iter().find_map(|r| r.text.chars().next().filter(|_| r.text != SOFT));
        let wide = |c: Option<char>| {
            c.is_some_and(|c| matches!(c as u32, 0x3000..=0x303F | 0x3040..=0x30FF | 0x4E00..=0x9FFF | 0xFF00..=0xFFEF))
        };
        runs[k].text = if wide(before) || wide(after) { String::new() } else { " ".to_string() };
    }
}

fn same_look(a: &Run, b: &Run) -> bool {
    let (x, y) = (&a.fmt, &b.fmt);
    x.bold == y.bold && x.italic == y.italic && x.strike == y.strike && x.link == y.link && x.style_id == y.style_id
}

fn run(text: &str, fmt: CharFormat) -> Run {
    Run { text: text.to_string(), size_pt: None, font: None, fmt }
}

fn fmt_of(f: &Fmt) -> CharFormat {
    CharFormat {
        bold: f.bold,
        italic: f.italic,
        strike: f.strike,
        link: f.link.clone(),
        style_id: f.mono.then(|| MONO.to_string()),
        ..Default::default()
    }
}

/// The blocks that the AsciiDoc reader makes from `src` (one block of AsciiDoc, followed by a
/// blank line the way the blocks of a file are)
fn adoc_fragment(src: &str) -> Vec<DBlock> {
    let text = format!("Before.\n\n{src}\n\nAfter.\n");
    let mut blocks = crate::adoc::parse(&text).map(|d| d.blocks).unwrap_or_default();
    if blocks.len() < 2 {
        return Vec::new();
    }
    blocks.pop();
    blocks.remove(0);
    blocks
}

/// A horizontal rule as a paragraph, the way the readers make it (the editor's Markdown panel
/// inserts it; it is written as `---`)
pub fn rule_paragraph() -> Paragraph {
    match adoc_fragment("'''").into_iter().next() {
        Some(DBlock::Para(p)) => p,
        _ => Paragraph::default(),
    }
}

/// Makes `p` a task item (`on`, unchecked) or a plain paragraph again. A task item keeps its
/// source line (`* [ ] text`) the way the readers make it, so the writer and the layout read it
/// as they read a task item of a file
pub fn set_task(doc: &Document, p: &mut Paragraph, on: bool) {
    let is_task = p.style_id.as_deref() == Some(TASK);
    if on && !is_task {
        let text = crate::adoc::runs_text(&p.runs, doc).replace('\n', " ");
        let line = format!("* [ ] {text}");
        p.style_id = Some(TASK.to_string());
        p.raw_adoc = Some(format!("{line}\n"));
        p.runs = vec![run(&line, CharFormat::default())];
    } else if !on && is_task {
        let (_, _, text) = task_parts(p);
        let mut scratch = Document::default();
        let mut fresh = 0usize;
        let runs = crate::inline::parse(&text, &mut scratch, &mut fresh).unwrap_or_else(|_| vec![run(&text, CharFormat::default())]);
        p.runs = runs.into_iter().filter(|r| r.fmt.footnote.is_none()).collect();
        p.style_id = None;
        p.raw_adoc = None;
    }
}

/// A code block, made by the AsciiDoc reader from the `----` block with `[source,lang]` above it
pub(crate) fn code_block(lang: &str, text: &str) -> Vec<DBlock> {
    // The fence is longer than any run of dashes inside the code
    let longest = text.lines().map(|l| if !l.is_empty() && l.chars().all(|c| c == '-') { l.chars().count() } else { 0 }).max().unwrap_or(0);
    let fence = "-".repeat(longest.max(3) + 1);
    let spec = if lang.is_empty() { String::new() } else { format!("[source,{lang}]\n") };
    let body = if text.is_empty() { String::new() } else { format!("{text}\n") };
    adoc_fragment(&format!("{spec}{fence}\n{body}{fence}"))
}

/// **An HTML block of Markdown** (`<div class="gallery">`, `<iframe ...>`, a comment) is the
/// pass-through block of AsciiDoc: the `++++` mark, one paragraph per line, the `++++` mark. That
/// is the shape the AsciiDoc reader already gives `++++ ... ++++`, so
///
/// - the HTML writer (`html_write`) puts the lines out raw, with no escaping, as it does for AsciiDoc;
/// - the AsciiDoc writer writes the block as `++++`, which is what AsciiDoc has for raw HTML;
/// - the Markdown writer ([`Writer::code`]) writes the lines back as they are, with no fence;
/// - the editor shows the lines as text, and the docx and pdf writers treat them as the text
///   lines of a block (the markup is visible there and nothing is run).
///
/// The source of an unchanged block is kept by the kept source of the file ([`crate::keep`]), so
/// opening and saving does not change a byte of it.
fn html_block(text: &str) -> Vec<DBlock> {
    // A line of exactly `++++` inside an HTML block is not expected; the AsciiDoc reader would end the block there
    adoc_fragment(&format!("++++\n{text}\n++++"))
}

/// A paragraph that holds one picture, as the AsciiDoc reader makes it from `image::path[alt]`
pub(crate) fn image_para(url: &str, alt: &str) -> Paragraph {
    let mut p = Paragraph::default();
    p.images_new.push(InlineImage {
        shape: None,
        bytes: std::sync::Arc::new(Vec::new()),
        w_mm: 0.0,
        h_mm: 0.0,
        tex: None,
        src: Some(url.to_string()),
        off: 0,
        fill: None,
        parts: Vec::new(),
        valign: Default::default(),
    });
    // The description is kept in the source line (the model has no field for it)
    if !alt.is_empty() && !url.contains(char::is_whitespace) && !alt.contains(']') {
        p.raw_adoc = Some(format!("image::{url}[{alt}]\n"));
    }
    p
}

// ---------------------------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------------------------

/// A document as Markdown. The second value lists what Markdown cannot hold and was left out
/// (never silent: the caller shows it, as for docx and odt).
///
/// The text is GitHub's dialect: ATX headings only, `---` rules with blank lines around, `-`
/// bullets, `1.` numbers, nested lists indented by the width of the marker, pipe tables, fenced
/// code, `[^1]` footnotes, and a backslash before every character that would otherwise mean markup.
pub fn write(doc: &Document) -> (String, Vec<String>) {
    // The picture lines of the shapes stand in hidden sections: they go back among the blocks
    if doc.hidden_sections.iter().any(|h| h.is_md_shape()) {
        return write(&crate::md_shape::merged(doc));
    }
    let marked = doc.without_empty_marks();
    let doc = marked.as_ref().unwrap_or(doc);
    let mut w = Writer { doc, lost: Vec::new(), notes: Vec::new(), out: String::new(), in_list: false, end: doc.blocks.len(), labels: Vec::new() };
    if let Some(k) = doc.keep.clone().filter(|k| k.from == Some(crate::keep_fine::Dialect::Md)) {
        w.labels = labels_of(&k);
        // Blocks that did not change since the file was read are written as they were
        w.notices();
        let shift = w.has_title() as u8;
        let head = if head_hash(doc) == k.head_hash {
            k.head.clone()
        } else {
            w.front_matter(shift == 1);
            std::mem::take(&mut w.out)
        };
        let parts = k.plan(&doc.blocks);
        // (The text of a part is read with the reference definitions of the whole file)
        let defs = k.definitions();
        let read_part = |t: &str| said(if defs.is_empty() { read(t) } else { read(&format!("{t}\n\n{defs}")) }.blocks);
        let mut verify = |mixed: &str, generated: &str, new: &[DBlock]| {
            let m = read_part(mixed);
            m == said(new.to_vec()) || m == read_part(generated)
        };
        let text = k.compose(&head, &parts, &doc.blocks, &mut verify, |from, to| {
            w.out.clear();
            w.in_list = false;
            w.range(from, to, shift);
            std::mem::take(&mut w.out)
        });
        let mut text = w.notes_as_read(&k, text);
        if !w.notes.is_empty() {
            // The notes that are new
            if !text.ends_with('\n') {
                text.push('\n');
            }
            let mut new = String::new();
            w.new_notes(&mut new);
            text.push('\n');
            text.push_str(&new);
            if k.crlf {
                text = text.replace("\r\n", "\n").replace('\n', "\r\n");
            }
        }
        return (text, w.lost);
    }
    w.document();
    let mut text = std::mem::take(&mut w.out);
    if !w.notes.is_empty() {
        text.push('\n');
    }
    w.new_notes(&mut text);
    while text.ends_with("\n\n") {
        text.pop();
    }
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    (text, w.lost)
}

struct Writer<'a> {
    doc: &'a Document,
    lost: Vec<String>,
    /// The footnotes referred to, in the order of the marks: (id, endnote)
    notes: Vec<(String, bool)>,
    out: String,
    /// The labels that the footnotes of the file have in it (the id, the label)
    labels: Vec<(String, String)>,
    /// The last thing written is a list item (the next item follows it without a blank line)
    in_list: bool,
    /// The blocks from here on are not written now (the end of the run being written)
    end: usize,
}

/// What a run looks like, as far as Markdown can say it
#[derive(Clone, PartialEq, Default)]
struct Look {
    bold: bool,
    italic: bool,
    strike: bool,
    mono: bool,
    link: Option<String>,
}

fn look_of(r: &Run) -> Look {
    Look {
        bold: r.fmt.bold,
        italic: r.fmt.italic,
        strike: r.fmt.strike,
        mono: r.fmt.style_id.as_deref() == Some(MONO),
        link: r.fmt.link.clone(),
    }
}

impl<'a> Writer<'a> {
    fn lose(&mut self, what: &str) {
        if !self.lost.iter().any(|l| l == what) {
            self.lost.push(what.to_string());
        }
    }

    fn push_block(&mut self, text: &str) {
        self.in_list = false;
        if !self.out.is_empty() && !self.out.ends_with("\n\n") {
            if !self.out.ends_with('\n') {
                self.out.push('\n');
            }
            self.out.push('\n');
        }
        self.out.push_str(text);
        if !text.ends_with('\n') {
            self.out.push('\n');
        }
    }

    /// The front matter: the entries a Markdown file had, in their order, and the document title
    /// (taken from `props.title` so that a change to it is written)
    fn front_matter(&mut self, has_title: bool) {
        let doc = self.doc;
        let from_file = doc.attrs.iter().any(|(k, _)| k == FRONT);
        let mut lines: Vec<String> = Vec::new();
        let mut title_done = false;
        if from_file {
            for (k, v) in &doc.attrs {
                if k == FRONT {
                    continue;
                }
                if k == OPAQUE {
                    lines.push(v.clone());
                } else if k == "title" {
                    title_done = true;
                    // The text as it was written, while the title is the one it was read as
                    if has_title || doc.props.title.is_empty() {
                        continue;
                    }
                    if unquote(v) == doc.props.title {
                        lines.push(format!("title: {v}"));
                    } else {
                        lines.push(format!("title: {}", quote_value(&doc.props.title)));
                    }
                } else {
                    lines.push(if v.is_empty() { format!("{k}:") } else { format!("{k}: {v}") });
                }
            }
        }
        if !title_done && !has_title && !doc.props.title.is_empty() {
            lines.insert(0, format!("title: {}", quote_value(&doc.props.title)));
        }
        if !lines.is_empty() {
            self.out.push_str("---\n");
            for l in lines {
                self.out.push_str(&l);
                self.out.push('\n');
            }
            self.out.push_str("---\n\n");
        }
    }

    fn document(&mut self) {
        self.notices();
        let shift = self.has_title() as u8;
        self.front_matter(shift == 1);
        self.range(0, self.doc.blocks.len(), shift);
    }

    fn has_title(&self) -> bool {
        self.doc.blocks.iter().any(|b| matches!(b, DBlock::Para(p) if p.style == ParaStyle::Title))
    }

    /// What Markdown cannot hold, for the list of what was left out
    fn notices(&mut self) {
        let doc = self.doc;
        if !doc.header.paragraphs.is_empty() {
            self.lose("ヘッダー");
        }
        if !doc.footer.paragraphs.is_empty() {
            self.lose("フッター");
        }
        if doc.watermark.is_some() {
            self.lose("透かし");
        }
        if doc.page_color.is_some() {
            self.lose("ページの色");
        }
        if doc.vertical {
            self.lose("縦書き");
        }
        if !doc.shapes.is_empty() {
            self.lose("図形");
        }
        if !doc.ink.is_empty() {
            self.lose("手描きの線");
        }
        if doc.page.is_some_and(|p| p.columns > 1) {
            self.lose("段組み");
        }
    }

    /// The blocks `from..to`, written by the generator
    fn range(&mut self, from: usize, to: usize, shift: u8) {
        // The list state: the content width and the running number of each depth
        let mut list = ListState::default();
        let doc = self.doc;
        self.end = to;
        let blocks = &doc.blocks;
        let mut i = from;
        while i < to {
            match &blocks[i] {
                DBlock::Table(t) => {
                    list.reset();
                    let text = self.table(t);
                    if !text.is_empty() {
                        self.push_block(&text);
                    }
                    i += 1;
                }
                DBlock::Para(p) => {
                    i = self.para(i, p, shift, &mut list);
                }
            }
        }
    }

    /// One paragraph, or a group of them (a code block, a quote). Returns the index of the next one
    fn para(&mut self, i: usize, p: &Paragraph, shift: u8, list: &mut ListState) -> usize {
        let blocks = &self.doc.blocks[..self.end];
        let sid = p.style_id.as_deref().unwrap_or("");
        self.paragraph_looks(p);
        // ---- lines AsciiDoc keeps as source: code blocks, rules, task items
        if sid == "指定の行" || sid == "ブロックの区切り" || (crate::adoc::is_block_inner(sid) && crate::adoc::is_mono_block(sid)) {
            let cont = p.indent.checked_sub(1).and_then(|d| list.continuation(d));
            if cont.is_none() {
                list.reset();
            }
            return self.code(i, cont.as_deref().unwrap_or(""));
        }
        if sid == "横の区切り線" {
            list.reset();
            self.push_block("---");
            return i + 1;
        }
        if sid == TASK {
            let (depth, checked, text) = task_parts(p);
            // The line is AsciiDoc: its marks are read by the AsciiDoc inline reader
            let mut scratch = Document::default();
            let mut fresh = 0usize;
            let runs = crate::inline::parse(&text, &mut scratch, &mut fresh).unwrap_or_else(|_| vec![run(&text, CharFormat::default())]);
            let runs: Vec<Run> = runs.into_iter().filter(|r| r.fmt.footnote.is_none()).collect();
            let body = one_line(&self.inline_in(&runs, false));
            let line = format!("- [{}] {}", if checked { "x" } else { " " }, escape_line_start(body.trim_start()));
            let new = list.starts_new(depth, ListKind::Bullet, None);
            let pad = list.pad(depth, 2);
            list.item(depth, 2);
            self.list_line(&format!("{pad}{line}"), new);
            return i + 1;
        }
        // ---- pictures
        if let Some(im) = p.images_new.first().or_else(|| p.images.first()) {
            if p.runs.iter().all(|r| r.text.is_empty()) || sid == crate::adoc::IMAGE_MISSING {
                list.reset();
                let alt = p.raw_adoc.as_deref().and_then(image_alt).unwrap_or_default();
                if let Some(tex) = &im.tex {
                    self.lose("数式");
                    let _ = tex;
                } else if let Some(src) = &im.src {
                    let url = url_text(src);
                    self.push_block(&format!("![{}]({})", escape_alt(&alt), url));
                } else {
                    self.lose("ファイル名の無い画像");
                }
                return i + 1;
            }
        }
        match p.style {
            ParaStyle::Toc(_) | ParaStyle::Tof => {
                self.lose("目次");
                return i + 1;
            }
            ParaStyle::Heading(n) => {
                list.reset();
                let level = (n + shift).clamp(1, 6);
                let mut text = one_line(&self.inline_in(&p.runs, false));
                if text.trim().is_empty() {
                    return i + 1;
                }
                if text.ends_with('#') && !text.ends_with("\\#") {
                    text.pop();
                    text.push_str("\\#");
                }
                self.push_block(&format!("{} {}", "#".repeat(level as usize), text.trim()));
                return i + 1;
            }
            ParaStyle::Title => {
                list.reset();
                let text = one_line(&self.inline_in(&p.runs, false));
                if !text.trim().is_empty() {
                    self.push_block(&format!("# {}", text.trim()));
                }
                return i + 1;
            }
            ParaStyle::Quote => {
                let cont = p.indent.checked_sub(1).and_then(|d| list.continuation(d));
                if cont.is_none() {
                    list.reset();
                }
                // The quote runs on while the paragraphs are quotes
                let mut parts = Vec::new();
                let mut j = i;
                while let Some(DBlock::Para(q)) = blocks.get(j) {
                    if q.style != ParaStyle::Quote || q.indent != p.indent {
                        break;
                    }
                    self.paragraph_looks(q);
                    let text = self.paragraph_text(q, true);
                    if !text.trim().is_empty() {
                        parts.push(text);
                    }
                    j += 1;
                }
                let body = parts.join("\n\n");
                let quoted: Vec<String> = body.split('\n').map(|l| if l.is_empty() { ">".to_string() } else { format!("> {l}") }).collect();
                if !quoted.is_empty() {
                    self.push_block(&under(cont.as_deref().unwrap_or(""), &quoted.join("\n")));
                }
                return j;
            }
            _ => {}
        }
        // ---- lists
        if p.list != ListKind::None {
            let depth = p.indent;
            let line_text = self.paragraph_text(p, false);
            if line_text.trim().is_empty() {
                return i + 1;
            }
            let (marker, width) = match p.list {
                ListKind::Number => {
                    let n = list.number(depth, p);
                    (format!("{n}."), n.to_string().len() + 2)
                }
                _ => ("-".to_string(), 2),
            };
            let new = list.starts_new(depth, p.list, if p.list == ListKind::Number { p.list_id } else { None });
            let pad = list.pad(depth, 0);
            list.item(depth, width);
            let cont = " ".repeat(pad.len() + width);
            let mut lines = line_text.split('\n');
            let mut text = format!("{pad}{marker} {}", lines.next().unwrap_or(""));
            for l in lines {
                text.push('\n');
                if !l.is_empty() {
                    text.push_str(&cont);
                    text.push_str(l);
                }
            }
            self.list_line(&text, new);
            return i + 1;
        }
        // ---- a paragraph that continues the item above it: indented under its text
        if p.indent > 0 && p.style == ParaStyle::Body && p.style_id.is_none() && p.images_new.is_empty() && p.images.is_empty() {
            if let Some(cont) = list.continuation(p.indent - 1) {
                let text = self.paragraph_text(p, false);
                if !text.trim().is_empty() {
                    let lines: Vec<String> = text.split('\n').map(|l| if l.is_empty() { String::new() } else { format!("{cont}{l}") }).collect();
                    self.push_block(&lines.join("\n"));
                }
                return i + 1;
            }
        }
        // ---- a plain paragraph
        list.reset();
        let text = self.paragraph_text(p, false);
        if !text.trim().is_empty() {
            self.push_block(&text);
        }
        i + 1
    }

    /// A line of a list: it follows the one before it without a blank line
    fn list_line(&mut self, text: &str, starts_new: bool) {
        let continues = self.out.ends_with('\n') && !self.out.ends_with("\n\n") && self.in_list && !starts_new;
        if continues {
            self.out.push_str(text);
            self.out.push('\n');
        } else {
            self.push_block(text);
        }
        self.in_list = true;
    }
}

/// The numbers and widths of the list items being written
#[derive(Default)]
struct ListState {
    /// The width of the marker (with its space) of the last item at each depth
    widths: Vec<usize>,
    /// The number of the last numbered item at each depth, and the list it was in
    numbers: Vec<Option<(u32, Option<u32>)>>,
    /// The kind and list of the last item at depth 0 (another kind or list starts a new list)
    top: Option<(ListKind, Option<u32>)>,
}

impl ListState {
    fn reset(&mut self) {
        self.widths.clear();
        self.numbers.clear();
        self.top = None;
    }

    /// An item at depth 0 of this kind and list: does it start a new list?
    fn starts_new(&mut self, depth: u8, kind: ListKind, id: Option<u32>) -> bool {
        if depth != 0 {
            return false;
        }
        let new = self.top.is_some_and(|t| t != (kind, id));
        self.top = Some((kind, id));
        new
    }

    /// The spaces in front of the text of the last item at `depth`, when there is one
    fn continuation(&self, depth: u8) -> Option<String> {
        let d = depth as usize;
        let w = *self.widths.get(d)?;
        let n: usize = self.widths[..d].iter().sum();
        Some(" ".repeat(n + w))
    }

    /// The spaces in front of an item of `depth`: the widths of the items it is inside
    fn pad(&self, depth: u8, _unused: usize) -> String {
        let n: usize = (0..depth as usize).map(|d| self.widths.get(d).copied().unwrap_or(2)).sum();
        " ".repeat(n)
    }

    /// An item of `depth` is written: the deeper levels are over
    fn item(&mut self, depth: u8, width: usize) {
        let d = depth as usize;
        self.widths.truncate(d);
        while self.widths.len() < d {
            self.widths.push(2);
        }
        self.widths.push(width);
        self.numbers.truncate(d + 1);
    }

    /// The number of a numbered item: the one after the last at its depth, or where the list says it starts
    fn number(&mut self, depth: u8, p: &Paragraph) -> u32 {
        let d = depth as usize;
        self.numbers.truncate(d + 1);
        while self.numbers.len() <= d {
            self.numbers.push(None);
        }
        let list_id = p.list_id;
        let n = match self.numbers[d] {
            Some((n, id)) if id == list_id => n + 1,
            _ => p
                .list_text
                .as_deref()
                .and_then(|t| t.strip_suffix('.'))
                .and_then(|t| t.parse::<u32>().ok())
                .unwrap_or(1),
        };
        self.numbers[d] = Some((n, list_id));
        n
    }
}

/// The depth, the state and the text of a task line (`* [x] text`)
fn task_parts(p: &Paragraph) -> (u8, bool, String) {
    let line: String = p.runs.iter().map(|r| r.text.as_str()).collect();
    let stars = line.chars().take_while(|c| *c == '*').count();
    let rest = line[stars..].trim_start();
    let (checked, text) = match rest.get(..3) {
        Some("[x]") | Some("[X]") => (true, &rest[3..]),
        Some("[ ]") => (false, &rest[3..]),
        _ => (false, rest),
    };
    (stars.saturating_sub(1) as u8, checked, text.trim_start().to_string())
}

/// The lines of a block with the indent of the list item it stands in
fn under(cont: &str, text: &str) -> String {
    if cont.is_empty() {
        return text.to_string();
    }
    text.split('\n').map(|l| if l.is_empty() { String::new() } else { format!("{cont}{l}") }).collect::<Vec<_>>().join("\n")
}

/// The text of a line that cannot be divided (a heading): its line breaks are `<br>`
fn one_line(text: &str) -> String {
    text.replace("\\\n", "<br>").replace('\n', " ")
}

/// The description of a picture line kept in the source (`image::path[alt]`)
fn image_alt(raw: &str) -> Option<String> {
    let rest = raw.trim().strip_prefix("image::")?;
    let open = rest.find('[')?;
    Some(rest[open + 1..].strip_suffix(']')?.to_string())
}

fn escape_alt(alt: &str) -> String {
    alt.replace('\\', "\\\\").replace('[', "\\[").replace(']', "\\]")
}

/// An address as it goes after `](`
fn url_text(url: &str) -> String {
    if url.is_empty() || url.contains(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '<' | '>')) {
        format!("<{}>", url.replace('>', "%3E"))
    } else {
        url.to_string()
    }
}

impl<'a> Writer<'a> {
    /// Notes on what a paragraph has that Markdown cannot hold
    fn paragraph_looks(&mut self, p: &Paragraph) {
        if !p.comments.is_empty() {
            self.lose("コメント");
        }
        if p.page_break_before {
            self.lose("改ページ");
        }
        if p.sect.is_some() {
            self.lose("節の区切り");
        }
        if p.line_spacing > 0.0 && p.line_spacing != 1.0 {
            self.lose("行間");
        }
        if p.space_before_pt != 0.0 || p.space_after_pt != 0.0 {
            self.lose("段落の前後の空き");
        }
        if p.shade.is_some() {
            self.lose("段落の背景色");
        }
        if p.boxed {
            self.lose("段落の囲み");
        }
        if p.dropcap {
            self.lose("ドロップキャップ");
        }
        if !p.anchors.is_empty() {
            self.lose("図形");
        }
        if !p.rev.deleted.is_empty() || !p.rev.mark.is_empty() || p.rev.ppr_change.is_some() {
            self.lose("変更履歴");
        }
        if p.align != DAlign::Left && p.style != ParaStyle::Quote {
            self.lose("段落の揃え");
        }
        for r in &p.runs {
            let f = &r.fmt;
            if f.underline {
                self.lose("下線");
            }
            if f.color.is_some() || r.fmt.highlight.is_some() {
                self.lose(if f.color.is_some() { "文字の色" } else { "蛍光ペン" });
            }
            if f.superscript || f.subscript {
                self.lose("上付き・下付き");
            }
            if r.size_pt.is_some() {
                self.lose("字の大きさ");
            }
            if r.font.is_some() {
                self.lose("フォント");
            }
            if f.ruby.is_some() {
                self.lose("ルビ");
            }
            if f.sdt.is_some() {
                self.lose("記入欄");
            }
            if f.field.is_some() || f.merge.is_some() {
                self.lose("フィールド");
            }
            if f.rev.is_some() || f.rpr_change.is_some() {
                self.lose("変更履歴");
            }
            if f.link.is_none() && f.link_attrs.as_deref().is_some_and(|a| a.anchor.as_deref().is_some_and(|x| !x.is_empty())) {
                self.lose("文書内のリンク");
            }
        }
        if !p.bookmarks.is_empty() {
            self.lose("しおり");
        }
    }

    /// The text of a paragraph with its lines split by `\n` (a hard line break)
    fn paragraph_text(&mut self, p: &Paragraph, in_quote: bool) -> String {
        let _ = in_quote;
        // A paragraph kept as a line of AsciiDoc source (a description list, a note) is its text
        let text = self.inline(&p.runs);
        let lines: Vec<String> = text.split('\n').map(|l| l.trim_start().to_string()).collect();
        // Every line is a line of Markdown: a character at its start may mean a block
        let mut text = lines.iter().map(|l| escape_line_start(l)).collect::<Vec<_>>().join("\n");
        // `\` before a line end is no break at the end of a paragraph
        let mut last = String::new();
        while text.ends_with("\\\n") {
            text.truncate(text.len() - 2);
            last.push_str("<br>");
        }
        text + &last
    }

    /// The runs as Markdown inline text. A hard line break is `\` and a newline
    fn inline(&mut self, runs: &[Run]) -> String {
        self.inline_in(runs, true)
    }

    /// `soft_ok`: a line end may be put into the text (not in a heading or a table cell)
    fn inline_in(&mut self, runs: &[Run], soft_ok: bool) -> String {
        // The runs with the same look make one piece
        struct Seg {
            look: Look,
            text: String,
            note: Option<(String, bool)>,
            /// Already Markdown: not escaped, not merged
            raw: bool,
        }
        let mut segs: Vec<Seg> = Vec::new();
        for r in runs {
            if let Some(fr) = &r.fmt.footnote {
                segs.push(Seg { look: Look::default(), text: String::new(), note: Some((fr.id.clone(), fr.endnote)), raw: false });
                continue;
            }
            let look = look_of(r);
            // A picture the AsciiDoc reader kept as text may sit inside a longer run
            for (is_image, piece) in split_images(&r.text) {
                if let (true, Some((alt, url))) = (is_image, inline_image(&piece)) {
                    let text = format!("![{}]({})", escape_alt(&alt), url_text(&url));
                    // (a badge: the picture keeps the link it stands in)
                    segs.push(Seg { look: Look { link: look.link.clone(), ..Look::default() }, text, note: None, raw: true });
                    continue;
                }
                if piece.is_empty() {
                    continue;
                }
                match segs.last_mut() {
                    Some(s) if s.note.is_none() && !s.raw && s.look == look => s.text.push_str(&piece),
                    _ => segs.push(Seg { look: look.clone(), text: piece, note: None, raw: false }),
                }
            }
        }
        // Where a line end cannot be put into the text (a heading, a table cell), emphasis that
        // does not close or open next to punctuation (`**「重要」**です`) is written with the
        // punctuation at its edges outside the marks: `「**重要**」です`.
        if !soft_ok {
            let plain = |s: &Seg| s.note.is_none() && !s.raw && !s.look.mono && (s.look.bold || s.look.italic || s.look.strike);
            let mut fixed: Vec<Seg> = Vec::with_capacity(segs.len());
            for k in 0..segs.len() {
                let s = &segs[k];
                if !plain(s) {
                    fixed.push(Seg { look: s.look.clone(), text: s.text.clone(), note: s.note.clone(), raw: s.raw });
                    continue;
                }
                let mut text = s.text.as_str();
                let mut head = "";
                let mut tail = "";
                let prev = k.checked_sub(1).and_then(|i| (segs[i].note.is_none() && !segs[i].raw).then(|| segs[i].text.chars().next_back()).flatten());
                let next = segs.get(k + 1).and_then(|n| (n.note.is_none() && !n.raw).then(|| n.text.chars().next()).flatten());
                let bad = |punct_side: char, other: Option<char>| other.is_some_and(|o| !is_punct(o) && !o.is_whitespace()) && (is_wide(punct_side) || other.is_some_and(is_wide));
                // Leading punctuation after a character that is not punctuation
                let lead_len: usize = text.chars().take_while(|c| is_punct(*c)).map(char::len_utf8).sum();
                if lead_len > 0 && bad(text.chars().next().unwrap_or(' '), prev) {
                    head = &text[..lead_len];
                    text = &text[lead_len..];
                }
                let trail_len: usize = text.chars().rev().take_while(|c| is_punct(*c)).map(char::len_utf8).sum();
                if trail_len > 0 && bad(text.chars().next_back().unwrap_or(' '), next) {
                    tail = &text[text.len() - trail_len..];
                    text = &text[..text.len() - trail_len];
                }
                let off = Look { bold: false, italic: false, strike: false, ..s.look.clone() };
                if !head.is_empty() {
                    fixed.push(Seg { look: off.clone(), text: head.to_string(), note: None, raw: false });
                }
                if !text.is_empty() {
                    fixed.push(Seg { look: s.look.clone(), text: text.to_string(), note: None, raw: false });
                }
                if !tail.is_empty() {
                    fixed.push(Seg { look: off, text: tail.to_string(), note: None, raw: false });
                }
            }
            // Pieces of the same look next to each other are one piece again
            segs = Vec::new();
            for s in fixed {
                match segs.last_mut() {
                    Some(l) if l.note.is_none() && s.note.is_none() && !l.raw && !s.raw && l.look == s.look => l.text.push_str(&s.text),
                    _ => segs.push(s),
                }
            }
        }
        // The marks each piece is inside. A piece of blanks stays inside the marks both of its
        // neighbours are inside, so a span goes on through it.
        let own: Vec<Vec<Mark>> = segs
            .iter()
            .map(|s| if s.note.is_some() { Vec::new() } else { marks_of(&s.look, &s.text) })
            .collect();
        let wanted: Vec<Vec<Mark>> = (0..segs.len())
            .map(|k| {
                let blank = segs[k].note.is_none() && !segs[k].raw && !segs[k].look.mono && segs[k].text.trim_matches([' ', '\t']).is_empty();
                if !blank {
                    return own[k].clone();
                }
                match (k.checked_sub(1).map(|i| &own[i]), own.get(k + 1)) {
                    (Some(a), Some(b)) => a.iter().filter(|m| b.contains(m)).cloned().collect(),
                    _ => Vec::new(),
                }
            })
            .collect();
        let mut out = String::new();
        let mut stack: Vec<Mark> = Vec::new();
        // Where the emphasis marks stand in `out`, in their order: (place, length, it opens)
        let mut placed: Vec<(usize, usize, bool)> = Vec::new();
        for (k, s) in segs.iter().enumerate() {
            // What this piece writes, and the character it starts with after the marks
            let (lead, body): (String, String) = if let Some((id, endnote)) = &s.note {
                if *endnote {
                    self.lose("文末脚注(脚注にしました)");
                }
                let label = match self.labels.iter().find(|l| l.0 == *id) {
                    Some(l) => l.1.clone(),
                    None => {
                        let i = self.notes.iter().position(|x| x == &(id.clone(), *endnote)).unwrap_or_else(|| {
                            self.notes.push((id.clone(), *endnote));
                            self.notes.len() - 1
                        });
                        self.new_label(i)
                    }
                };
                (String::new(), format!("[^{label}]"))
            } else if s.raw {
                (String::new(), s.text.clone())
            } else if s.look.mono {
                // A code span holds no line break: it goes on in another one after the break
                (String::new(), s.text.split('\n').map(|t| if t.is_empty() { String::new() } else { code_span(t) }).collect::<Vec<_>>().join("\\\n"))
            } else if wanted[k].is_empty() && own[k].is_empty() || s.text.trim_matches([' ', '\t']).is_empty() {
                // No marks, or blanks: the blanks are written as they are
                (String::new(), escape_text(&s.text))
            } else {
                let rest = s.text.trim_start_matches([' ', '\t']);
                (s.text[..s.text.len() - rest.len()].to_string(), escape_text(rest))
            };
            // `<url>` for a link whose text is its address
            let auto = !s.raw && s.note.is_none() && !s.look.mono && own[k].len() == 1 && matches!(&own[k][0], Mark::Link(u) if u == s.text.trim() && autolinkable(u));
            let want: Vec<Mark> = if auto { Vec::new() } else { wanted[k].clone() };
            let body = if auto { format!("<{}>", s.text.trim()) } else { body };
            // Close the marks that are not wanted, and the ones above them (they are opened again)
            let keep = stack.iter().zip(&want).take_while(|(a, b)| a == b).count();
            let mut closes = String::new();
            let mut close_at: Vec<(usize, usize, bool)> = Vec::new();
            let mut closed_emph = false;
            while stack.len() > keep {
                let m = stack.pop().unwrap_or(Mark::Bold);
                if !matches!(m, Mark::Link(_)) {
                    closed_emph = true;
                    close_at.push((closes.len(), m.close().len(), false));
                }
                closes.push_str(&m.close());
            }
            if !closes.is_empty() {
                // Blanks before a closing mark go after it
                let kept = out.trim_end_matches([' ', '\t']).len();
                let blanks = out.split_off(kept);
                let first = if auto { Some('<') } else { lead.chars().next().or_else(|| body.chars().next()) };
                let before = out.chars().next_back();
                placed.extend(close_at.iter().map(|(p, n, o)| (out.len() + p, *n, *o)));
                out.push_str(&closes);
                if soft_ok && closed_emph && blanks.is_empty() && lead.is_empty() && before.is_some_and(is_punct) && first.is_some_and(|c| !is_punct(c) && !c.is_whitespace()) && (before.is_some_and(is_wide) || first.is_some_and(is_wide)) {
                    // `**…。**こちら` does not close; a line end between them reads back as the same text
                    out.push('\n');
                }
                out.push_str(&blanks);
            }
            // Open the marks that are wanted and not yet open
            let mut opens = String::new();
            let mut open_at: Vec<(usize, usize, bool)> = Vec::new();
            let mut opened_emph = false;
            for m in want.iter() {
                if !stack.contains(m) {
                    if !matches!(m, Mark::Link(_)) {
                        opened_emph = true;
                        open_at.push((opens.len(), m.open().len(), true));
                    }
                    opens.push_str(&m.open());
                    stack.push(m.clone());
                }
            }
            out.push_str(&lead);
            if !opens.is_empty() {
                let before = out.chars().next_back();
                let first = body.chars().next();
                let first = if first == Some('\\') { body.chars().nth(1) } else { first };
                if soft_ok && opened_emph && lead.is_empty() && first.is_some_and(is_punct) && before.is_some_and(|c| !is_punct(c) && !c.is_whitespace()) && (before.is_some_and(is_wide) || first.is_some_and(is_wide)) {
                    out.push('\n');
                }
                placed.extend(open_at.iter().map(|(p, n, o)| (out.len() + p, *n, *o)));
                out.push_str(&opens);
            }
            out.push_str(&body);
        }
        // The marks still open close at the end, after any blanks
        if !stack.is_empty() {
            let kept = out.trim_end_matches([' ', '\t']).len();
            let blanks = out.split_off(kept);
            while let Some(m) = stack.pop() {
                if !matches!(m, Mark::Link(_)) {
                    placed.push((out.len(), m.close().len(), false));
                }
                out.push_str(&m.close());
            }
            out.push_str(&blanks);
        }
        if placed.is_empty() {
            return out;
        }
        // Marks next to punctuation inside a word do not open or close (`**a-**b`): such a pair is
        // written as tags, and all of them when the text still reads as another
        let some = with_tags(&out, &placed, false);
        let want: String = segs.iter().map(|s| s.text.as_str()).filter(|t| !t.contains("](")).collect();
        let stars = |t: &str| t.matches(['*', '~']).count();
        let read: String = crate::md::plain(&crate::md::inlines(&some, crate::md::Ext::document()));
        if stars(&read) > stars(&want) {
            return with_tags(&out, &placed, true);
        }
        some
    }

    /// The label of the new note `i`: the numbers the file does not use yet, in order
    fn new_label(&self, i: usize) -> String {
        (1u32..).map(|n| n.to_string()).filter(|n| self.labels.iter().all(|l| l.1 != *n)).nth(i).unwrap_or_default()
    }

    /// Writes the definitions of `notes`
    fn new_notes(&mut self, text: &mut String) {
        // A note can hold marks of its own: the list grows while it is written
        let mut k = 0;
        while k < self.notes.len() {
            let (id, endnote) = self.notes[k].clone();
            text.push_str(&self.note_definition(&self.new_label(k), &id, endnote));
            k += 1;
        }
    }

    fn note_definition(&mut self, label: &str, id: &str, endnote: bool) -> String {
        let body = self.note_text(id, endnote);
        let mut lines = body.split('\n');
        let mut text = format!("[^{label}]: {}\n", lines.next().unwrap_or(""));
        for l in lines {
            if !l.is_empty() {
                text.push_str("    ");
                text.push_str(l);
            }
            text.push('\n');
        }
        text
    }

    /// The definitions of the notes that were changed are written anew in their places, and those
    /// of the notes that were taken out are left out
    fn notes_as_read(&mut self, k: &crate::keep::SourceKeep, mut text: String) -> String {
        let doc = self.doc;
        let mut marks = std::collections::HashSet::new();
        crate::each_paragraph(&doc.blocks, &mut |p| marks.extend(p.runs.iter().filter_map(|r| r.fmt.footnote.as_ref().map(|n| n.id.clone()))));
        let mut done: Vec<&str> = Vec::new();
        for n in &k.notes {
            if done.contains(&n.label.as_str()) {
                continue;
            }
            // (marks with the same label are notes of their own in the document)
            let same: Vec<_> = k.notes.iter().filter(|m| m.label == n.label && marks.contains(&m.id)).collect();
            done.push(&n.label);
            let changed = same.iter().find(|m| doc.footnotes.iter().find(|f| f.id == m.id).is_some_and(|f| note_hash(f) != m.hash));
            let new = match (same.is_empty(), changed) {
                (true, _) => String::new(),
                (_, Some(m)) => self.note_definition(&n.label, &m.id, false),
                _ => continue,
            };
            let new = if k.crlf { new.replace('\n', "\r\n") } else { new };
            let mut from = 0;
            while let Some(i) = text[from..].find(&n.text).map(|i| i + from) {
                if i == 0 || text[..i].ends_with(['\n', '\r']) {
                    text.replace_range(i..i + n.text.len(), &new);
                    break;
                }
                from = i + 1;
            }
        }
        text
    }

    /// The text of a footnote
    fn note_text(&mut self, id: &str, endnote: bool) -> String {
        let doc = self.doc;
        let Some(f) = doc.footnotes.iter().find(|f| f.id == id && f.endnote == endnote) else {
            self.lose("本文のない脚注");
            return String::new();
        };
        let mut parts = Vec::new();
        for p in &f.paragraphs {
            self.paragraph_looks(p);
            let t = self.paragraph_text(p, false);
            if !t.trim().is_empty() {
                parts.push(t);
            }
        }
        parts.join("\n\n")
    }

    /// A code block: the lines the AsciiDoc reader keeps for one, from the paragraph at `i`.
    /// `cont` is the indent of the list item it stands in. Returns the index after it.
    fn code(&mut self, i: usize, cont: &str) -> usize {
        let blocks = &self.doc.blocks[..self.end];
        let mut lang = String::new();
        let mut j = i;
        let sid_of = |b: &DBlock| match b {
            DBlock::Para(p) => p.style_id.clone().unwrap_or_default(),
            _ => String::new(),
        };
        // `[source,lang]` above the block
        if let DBlock::Para(p) = &blocks[j] {
            if p.style_id.as_deref() == Some("指定の行") {
                let spec: String = p.runs.iter().map(|r| r.text.as_str()).collect();
                let spec = spec.trim().trim_start_matches('[').trim_end_matches(']');
                let mut it = spec.split(',');
                if matches!(it.next(), Some("source") | Some("listing")) {
                    lang = it.next().unwrap_or("").trim().to_string();
                }
                j += 1;
            }
        }
        let mut lines: Vec<String> = Vec::new();
        let opened = blocks.get(j).is_some_and(|b| sid_of(b) == "ブロックの区切り");
        // The `++++` block is raw HTML: written as it is, with no fence
        let raw_html = match blocks.get(j) {
            Some(DBlock::Para(p)) if opened => p.runs.iter().map(|r| r.text.as_str()).collect::<String>().trim() == "++++",
            _ => false,
        };
        if opened {
            j += 1;
            while let Some(b) = blocks.get(j) {
                let sid = sid_of(b);
                if sid == "ブロックの区切り" {
                    j += 1;
                    break;
                }
                if let DBlock::Para(p) = b {
                    if crate::adoc::is_block_inner(&sid) {
                        lines.push(p.runs.iter().map(|r| r.text.as_str()).collect());
                        j += 1;
                        continue;
                    }
                }
                break;
            }
        } else if j == i {
            // Indented lines on their own (`字下げ`): the lines that follow are one block
            while let Some(b) = blocks.get(j) {
                if let DBlock::Para(p) = b {
                    if crate::adoc::is_mono_block(&sid_of(b)) {
                        lines.push(p.runs.iter().map(|r| r.text.as_str()).collect());
                        j += 1;
                        continue;
                    }
                }
                break;
            }
        } else {
            // A `[...]` line that is not followed by a code block: AsciiDoc's own mark. The column
            // widths of a table (`[cols=...]`) are a look, which the table is written without.
            if !matches!(blocks.get(j), Some(DBlock::Table(_))) {
                self.lose("AsciiDoc の指定の行");
            }
            return j;
        }
        if lines.is_empty() && !opened {
            return j.max(i + 1);
        }
        if raw_html {
            self.push_block(&under(cont, &lines.join("\n")));
            return j.max(i + 1);
        }
        let longest = lines
            .iter()
            .map(|l| l.chars().take_while(|c| *c == '`').count().max(l.trim_start().chars().take_while(|c| *c == '`').count()))
            .max()
            .unwrap_or(0);
        let fence = "`".repeat(longest.max(2) + 1);
        let mut text = format!("{fence}{lang}\n");
        for l in &lines {
            text.push_str(l);
            text.push('\n');
        }
        text.push_str(&fence);
        self.push_block(&under(cont, &text));
        j.max(i + 1)
    }

    /// A pipe table. A table Markdown cannot describe is written as well as it can be and noted
    fn table(&mut self, t: &Table) -> String {
        if t.rows.is_empty() {
            return String::new();
        }
        if t.title.is_some() {
            self.lose("表の題");
        }
        if !t.header_row {
            self.lose("見出しの行が無い表");
        }
        let ncols = t.rows.iter().map(|r| r.iter().map(|c| (c.col_span.max(1)) as usize).sum::<usize>()).max().unwrap_or(0);
        if ncols == 0 {
            return String::new();
        }
        let mut grid: Vec<Vec<String>> = Vec::new();
        // The alignment of each column, from the paragraphs of its cells
        let mut aligns: Vec<Option<DAlign>> = vec![None; ncols];
        let mut mixed = vec![false; ncols];
        for (ri, row) in t.rows.iter().enumerate() {
            let mut cells: Vec<String> = Vec::new();
            for c in row {
                let col = cells.len();
                if c.col_span > 1 || c.v_merge != crate::doc::VMerge::None {
                    self.lose("セルの結合");
                }
                if c.paragraphs.iter().filter(|p| !p.runs.is_empty()).count() > 1 {
                    self.lose("セルの中の複数の段落(1つにつなぎました)");
                }
                let mut parts = Vec::new();
                // A Markdown table has no table in a cell: its rows are text there
                let flat: Vec<Paragraph> = if c.paragraphs.iter().any(|p| p.nested.is_some()) {
                    self.lose("セルの中の表(文字にしました)");
                    c.paragraphs
                        .iter()
                        .flat_map(|p| p.nested.as_deref().map(crate::adoc::rows_as_paragraphs).unwrap_or_else(|| vec![p.clone()]))
                        .collect()
                } else {
                    Vec::new()
                };
                for p in if flat.is_empty() { &c.paragraphs } else { &flat } {
                    self.paragraph_looks_in_cell(p);
                    let text = self.inline_in(&p.runs, false);
                    // A line break in a cell is `<br>` (a table row is one line)
                    let text = text.replace("\\\n", "<br>").replace('\n', "<br>");
                    if !text.trim().is_empty() {
                        parts.push(text.trim().to_string());
                    }
                }
                if let (Some(p), true) = (c.paragraphs.first(), col < ncols) {
                    if ri > 0 || t.rows.len() == 1 {
                        let a = p.align;
                        match aligns[col] {
                            None => aligns[col] = Some(a),
                            Some(prev) if prev != a => mixed[col] = true,
                            _ => {}
                        }
                    }
                }
                cells.push(parts.join(" ").replace('|', "\\|"));
                for _ in 1..c.col_span.max(1) {
                    cells.push(String::new());
                }
            }
            cells.resize(ncols, String::new());
            grid.push(cells);
        }
        if mixed.iter().any(|m| *m) {
            self.lose("段落の揃え");
        }
        let mut s = String::new();
        let line = |cells: &[String]| format!("| {} |", cells.join(" | "));
        s.push_str(&line(&grid[0]));
        s.push('\n');
        let delim: Vec<String> = aligns
            .iter()
            .map(|a| match a {
                Some(DAlign::Center) => ":---:".to_string(),
                Some(DAlign::Right) => "---:".to_string(),
                _ => "---".to_string(),
            })
            .collect();
        s.push_str(&line(&delim));
        for row in &grid[1..] {
            s.push('\n');
            s.push_str(&line(row));
        }
        s
    }

    /// A paragraph in a cell: its alignment is the column's, so it is not noted on its own
    fn paragraph_looks_in_cell(&mut self, p: &Paragraph) {
        let mut q = p.clone();
        q.align = DAlign::Left;
        self.paragraph_looks(&q);
    }
}

/// Cuts a text into the parts that are `image:path[alt]` (true) and the rest (false)
fn split_images(t: &str) -> Vec<(bool, String)> {
    let mut out = Vec::new();
    let mut rest = t;
    let mut plain = String::new();
    while let Some(at) = rest.find("image:") {
        let tail = &rest[at..];
        let ok_start = at == 0 || !rest[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric());
        let end = tail.find('[').and_then(|o| tail[o..].find(']').map(|c| o + c + 1));
        match end.filter(|_| ok_start) {
            Some(e) if inline_image(&tail[..e]).is_some() => {
                plain.push_str(&rest[..at]);
                if !plain.is_empty() {
                    out.push((false, std::mem::take(&mut plain)));
                }
                out.push((true, tail[..e].to_string()));
                rest = &tail[e..];
            }
            _ => {
                plain.push_str(&rest[..at + 6]);
                rest = &rest[at + 6..];
            }
        }
    }
    plain.push_str(rest);
    if !plain.is_empty() {
        out.push((false, plain));
    }
    if out.is_empty() {
        out.push((false, String::new()));
    }
    out
}

/// `image:path[alt]` (a whole run): the description and the path
fn inline_image(t: &str) -> Option<(String, String)> {
    let rest = t.strip_prefix("image:")?;
    if rest.starts_with(':') {
        return None;
    }
    let open = rest.find('[')?;
    let url = &rest[..open];
    if url.is_empty() || url.contains(char::is_whitespace) {
        return None;
    }
    Some((rest[open + 1..].strip_suffix(']')?.to_string(), url.to_string()))
}

/// A mark that wraps text: the outermost first in the order of [`marks_of`]
#[derive(Clone, PartialEq)]
enum Mark {
    Link(String),
    Strike,
    Bold,
    Italic,
}

impl Mark {
    fn open(&self) -> String {
        match self {
            Mark::Link(_) => "[".into(),
            Mark::Strike => "~~".into(),
            Mark::Bold => "**".into(),
            Mark::Italic => "*".into(),
        }
    }

    fn close(&self) -> String {
        match self {
            Mark::Link(u) => format!("]({})", url_text(u)),
            Mark::Strike => "~~".into(),
            Mark::Bold => "**".into(),
            Mark::Italic => "*".into(),
        }
    }
}

/// Writes the emphasis marks of `text` that stand at `placed` as HTML tags: all of them, or the
/// pairs of which one mark cannot open or close where it stands (the flanking rules of CommonMark)
fn with_tags(text: &str, placed: &[(usize, usize, bool)], all: bool) -> String {
    let star = |i: usize| text[i..].chars().next();
    let good = |&(at, _, opens): &(usize, usize, bool)| {
        let c = star(at);
        // The whole run of this character, without one that a backslash makes text
        let mut a = at;
        while a > 0 && text[..a].ends_with(|x| Some(x) == c) && placed.iter().any(|p| p.0 < a && p.0 + p.1 >= a) {
            a -= 1;
        }
        let b = at + text[at..].chars().take_while(|x| Some(*x) == c).count();
        let (before, after) = (text[..a].chars().next_back(), text[b..].chars().next());
        let ws = |x: Option<char>| x.is_none_or(char::is_whitespace);
        let pu = |x: Option<char>| x.is_some_and(is_punct);
        if opens {
            !ws(after) && (!pu(after) || ws(before) || pu(before))
        } else {
            !ws(before) && (!pu(before) || ws(after) || pu(after))
        }
    };
    // The marks in pairs
    let mut open: Vec<usize> = Vec::new();
    let mut tag = vec![false; placed.len()];
    for (k, p) in placed.iter().enumerate() {
        if p.2 {
            open.push(k);
        } else if let Some(o) = open.pop() {
            let t = all || !good(&placed[o]) || !good(p);
            (tag[o], tag[k]) = (t, t);
        }
    }
    let mut out = String::new();
    let mut from = 0;
    for (k, &(at, n, opens)) in placed.iter().enumerate() {
        out.push_str(&text[from..at]);
        let mark = &text[at..at + n];
        from = at + n;
        if tag[k] {
            let name = match mark {
                "**" => "strong",
                "~~" => "del",
                _ => "em",
            };
            out.push_str(&if opens { format!("<{name}>") } else { format!("</{name}>") });
        } else {
            out.push_str(mark);
        }
    }
    out.push_str(&text[from..]);
    out
}

/// The marks a piece of text with this look is inside, outermost first
fn marks_of(look: &Look, text: &str) -> Vec<Mark> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut v = Vec::new();
    if let Some(u) = &look.link {
        v.push(Mark::Link(u.clone()));
    }
    if look.strike {
        v.push(Mark::Strike);
    }
    if look.bold {
        v.push(Mark::Bold);
    }
    if look.italic {
        v.push(Mark::Italic);
    }
    v
}

/// A web address that `<...>` makes a link of
fn autolinkable(u: &str) -> bool {
    !u.contains(char::is_whitespace) && (u.starts_with("http://") || u.starts_with("https://") || u.starts_with("mailto:"))
}

fn is_punct(c: char) -> bool {
    c.is_ascii_punctuation() || (!c.is_alphanumeric() && !c.is_whitespace() && !c.is_ascii())
}

pub(crate) fn is_wide(c: char) -> bool {
    matches!(c as u32, 0x3000..=0x303F | 0x3040..=0x30FF | 0x4E00..=0x9FFF | 0xFF00..=0xFFEF)
}

/// A code span: the backticks around it are one more than the longest run inside
fn code_span(t: &str) -> String {
    let t = t.replace('\n', " ");
    let mut longest = 0;
    let mut run = 0;
    for c in t.chars() {
        if c == '`' {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    let ticks = "`".repeat(longest + 1);
    let pad = t.starts_with('`') || t.ends_with('`') || (t.starts_with(' ') && t.ends_with(' ') && !t.trim().is_empty());
    if pad {
        format!("{ticks} {t} {ticks}")
    } else {
        format!("{ticks}{t}{ticks}")
    }
}

/// A backslash before every character that would mean markup in the middle of a line.
/// `\n` is a hard line break: it becomes a backslash and a newline.
fn escape_text(t: &str) -> String {
    let ch: Vec<char> = t.chars().collect();
    let mut out = String::new();
    for (i, &c) in ch.iter().enumerate() {
        let prev = if i > 0 { Some(ch[i - 1]) } else { None };
        let next = ch.get(i + 1).copied();
        match c {
            '\n' => out.push_str("\\\n"),
            '*' | '`' | '[' | ']' => {
                out.push('\\');
                out.push(c);
            }
            '_' => {
                // An underscore between two letters or digits is not emphasis
                if prev.is_some_and(|p| p.is_alphanumeric()) && next.is_some_and(|n| n.is_alphanumeric()) {
                    out.push('_');
                } else {
                    out.push_str("\\_");
                }
            }
            '~' => {
                if prev == Some('~') || next == Some('~') {
                    out.push_str("\\~");
                } else {
                    out.push('~');
                }
            }
            '\\' => {
                if next.is_none_or(|n| n.is_ascii_punctuation() || n == '\n') {
                    out.push_str("\\\\");
                } else {
                    out.push('\\');
                }
            }
            '<' => {
                if next.is_some_and(|n| n.is_ascii_alphabetic() || matches!(n, '/' | '!' | '?')) {
                    out.push_str("\\<");
                } else {
                    out.push('<');
                }
            }
            '&' => {
                // `&amp;` and `&#38;` would be read as the character they name
                let rest: String = ch[i + 1..].iter().take(10).collect();
                if rest.find(';').is_some_and(|p| p > 0 && rest[..p].chars().all(|x| x.is_ascii_alphanumeric() || x == '#')) {
                    out.push_str("\\&");
                } else {
                    out.push('&');
                }
            }
            _ => out.push(c),
        }
    }
    out
}

/// A character at the start of a line that would start a block is escaped
fn escape_line_start(l: &str) -> String {
    let t = l;
    if t.is_empty() {
        return String::new();
    }
    let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
    let first = t.chars().next().unwrap_or(' ');
    let after = |n: usize| t[n..].chars().next();
    let blank_or_end = |n: usize| after(n).is_none_or(|c| c == ' ');
    if first == '#' {
        let n = t.chars().take_while(|c| *c == '#').count();
        if n <= 6 && blank_or_end(n) {
            return format!("\\{t}");
        }
    }
    if first == '>' {
        return format!("\\{t}");
    }
    if matches!(first, '-' | '+') && blank_or_end(1) {
        return format!("\\{t}");
    }
    // `---`, `===`, and `***` lines (a rule or the underline of a heading)
    if t.len() >= 3 && t.chars().all(|c| c == '-' || c == '=') && !t.contains(' ') {
        return format!("\\{t}");
    }
    if digits > 0 && digits <= 9 && matches!(after(digits), Some('.') | Some(')')) && blank_or_end(digits + 1) {
        return format!("{}\\{}", &t[..digits], &t[digits..]);
    }
    // Fences and tables
    if t.starts_with("~~~") {
        return format!("\\{t}");
    }
    if t.starts_with('|') {
        return format!("\\{t}");
    }
    t.to_string()
}
