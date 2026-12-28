//! **A small Markdown parser**, used by Flet's Markdown control (docs/design/
//! flet-client.ja.adoc, "段 5 の状態 その 3") and by the document reader and
//! writer of `.md` files (docs/design/markdown.ja.adoc).
//!
//! The real client uses Dart's `markdown` package with one of its extension
//! sets (`MarkdownExtensionSet`). No Markdown parser crate is in the workspace
//! (Cargo.lock has none and nothing may be downloaded), so this is a parser for
//! the subset the sets give:
//!
//! * always: ATX and Setext headings, paragraphs, block quotes, indented code,
//!   bullet and numbered lists (nested), horizontal rules, emphasis, strong, inline code,
//!   links, images, hard line breaks, backslash escapes, `<url>` links;
//! * `fenced` (every set but `none`): fenced code blocks;
//! * `tables` (`gitHubWeb`, `gitHubFlavored`): pipe tables with alignment;
//! * `tasks` (the same two): `[ ]` and `[x]` at the start of a list item;
//! * `strike` and `autolink` (the same two): `~~text~~` and bare `http://` links.
//!
//! Reference-style links (`[a][b]`, `[b]` and `[b]: URL` lines) are read in every set.
//! Footnotes (`[^1]` and `[^1]: text`) are read when `Ext::footnotes` is on (only
//! [`Ext::document`] turns it on; Flet's real client has no footnotes).
//!
//! HTML blocks (CommonMark 0.31, section 4.6, all seven start conditions) are read when
//! `Ext::html` is on (only [`Ext::document`] turns it on). Flet's real client shows HTML as
//! text, so its sets keep it off and a `<div>` there is the text of a paragraph. Inline raw HTML
//! (a `<span>` inside a paragraph) is not interpreted in any set. HTML blocks are read at the top
//! level of the file only, not inside a quote, a list or a footnote.
//! Emoji codes and LaTeX are not parsed.

/// Which syntaxes of the extension set are on
pub use crate::md_doc::{read, rule_paragraph, seal, set_format, set_task, write};

#[derive(Clone, Copy, Default)]
pub struct Ext {
    pub fenced: bool,
    pub tables: bool,
    pub tasks: bool,
    pub strike: bool,
    pub autolink: bool,
    pub footnotes: bool,
    /// HTML blocks (a line that starts like `<div>`, `<!--` or `<iframe`) are read as blocks
    pub html: bool,
}

impl Ext {
    /// The syntaxes of Flet's `MarkdownExtensionSet` values (what the real client
    /// shows, measured: `commonMark` has fenced code only)
    pub fn of(set: &str) -> Ext {
        match set {
            "commonMark" => Ext { fenced: true, ..Ext::default() },
            "gitHubWeb" | "gitHubFlavored" => Ext { fenced: true, tables: true, tasks: true, strike: true, autolink: true, footnotes: false, html: false },
            _ => Ext::default(),
        }
    }

    /// The dialect of a `.md` file opened as a document: GitHub's, with footnotes and HTML blocks
    pub fn document() -> Ext {
        Ext { footnotes: true, html: true, ..Ext::of("gitHubFlavored") }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Text(String),
    Code(String),
    Emph(Vec<Inline>),
    Strong(Vec<Inline>),
    Strike(Vec<Inline>),
    Link { text: Vec<Inline>, url: String },
    Image { alt: String, url: String },
    /// A footnote mark: `[^label]`
    FootnoteRef(String),
    /// A hard line break
    Break,
    /// A soft line break (a space unless `soft_line_break` is set)
    Soft,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    None,
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// `Some(checked)` for a task item
    pub task: Option<bool>,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading(u8, Vec<Inline>),
    Para(Vec<Inline>),
    Quote(Vec<Block>),
    /// A code block: its language (the first word of the info string; may be empty) and its text
    Code { lang: String, text: String },
    Rule,
    List { ordered: bool, start: u32, items: Vec<Item> },
    Table { aligns: Vec<Align>, head: Vec<Vec<Inline>>, rows: Vec<Vec<Vec<Inline>>> },
    /// An HTML block (`Ext::html`): its lines as written, joined by `\n`, with no final newline
    Html(String),
}

/// A parsed file: the blocks, and the footnotes (label and blocks) in the order they are defined
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parsed {
    pub blocks: Vec<Block>,
    pub notes: Vec<(String, Vec<Block>)>,
    /// The line of the source (counted as the lines are split on `\n` after `\r\n` and `\r` are
    /// made `\n`) where each top-level block starts
    pub starts: Vec<usize>,
    /// The lines of the source taken out as definitions (link references and footnotes)
    pub removed: Vec<usize>,
    /// The lines (first, end) of the definition of each footnote in `notes`
    pub note_lines: Vec<(usize, usize)>,
}

/// A footnote definition: its label, its lines, and where they stand in the file (first, end)
type NoteSource = (String, Vec<String>, (usize, usize));

/// How many levels a Markdown file may nest: block quotes and lists inside one another, links
/// inside links, and emphasis inside emphasis. What lies deeper stays as text of the deepest level.
/// The trees are walked by recursive code (the reader, the writer, `plain`, and the drop), so
/// without a limit a hostile file overflows the stack of the whole app.
pub const MAX_DEPTH: usize = 100;

pub fn parse(src: &str, ext: Ext) -> Vec<Block> {
    parse_doc(src, ext).blocks
}

thread_local! {
    /// The link reference definitions of the file being parsed (lower-cased label to destination)
    static REFS: std::cell::RefCell<std::collections::HashMap<String, String>> = Default::default();
    /// The labels of the footnotes the file defines
    static NOTES: std::cell::RefCell<Vec<String>> = Default::default();
}

pub fn parse_doc(src: &str, ext: Ext) -> Parsed {
    let lines: Vec<String> = src.replace("\r\n", "\n").replace('\r', "\n").split('\n').map(expand_tabs).collect();
    let total = lines.len();
    let (lines, origin, refs, note_src) = take_definitions(lines, ext);
    NOTES.with(|n| *n.borrow_mut() = note_src.iter().map(|(l, ..)| l.clone()).collect());
    REFS.with(|r| *r.borrow_mut() = refs);
    let mut starts = Vec::new();
    let blocks = blocks_at(&lines, ext, 0, Some(&mut starts));
    let note_lines = note_src.iter().map(|n| n.2).collect();
    let notes = note_src.into_iter().map(|(label, body, _)| (label, self::blocks(&body, Ext { html: false, ..ext }, 0))).collect();
    REFS.with(|r| r.borrow_mut().clear());
    NOTES.with(|n| n.borrow_mut().clear());
    let starts = starts.into_iter().map(|k| origin[k]).collect();
    let mut kept = vec![false; total];
    for o in &origin {
        kept[*o] = true;
    }
    let removed = (0..total).filter(|k| !kept[*k]).collect();
    Parsed { blocks, notes, starts, removed, note_lines }
}

/// `[label]: destination "title"` at the start of a line: the lower-cased label and the destination
pub(crate) fn ref_definition(l: &str) -> Option<(String, String)> {
    if indent_of(l) > 3 {
        return None;
    }
    let t = l.trim();
    let rest = t.strip_prefix('[')?;
    let close = rest.find("]:")?;
    let label = &rest[..close];
    if label.is_empty() || label.starts_with('^') || label.contains('[') || label.contains(']') {
        return None;
    }
    let dest = rest[close + 2..].trim();
    let url = if let Some(d) = dest.strip_prefix('<') {
        d[..d.find('>')?].to_string()
    } else {
        let u = dest.split_whitespace().next()?;
        // The rest, if any, is a title in quotes or parentheses
        let tail = dest[u.len()..].trim();
        if !(tail.is_empty() || tail.starts_with('"') || tail.starts_with('\'') || tail.starts_with('(')) {
            return None;
        }
        u.to_string()
    };
    Some((label.to_lowercase(), url))
}

/// `[^label]: text` at the start of a line: the label and the first line of the text
fn note_definition(l: &str) -> Option<(String, String)> {
    if indent_of(l) > 3 {
        return None;
    }
    let rest = l.trim_start().strip_prefix("[^")?;
    let close = rest.find("]:")?;
    let label = &rest[..close];
    if label.is_empty() || label.contains(char::is_whitespace) || label.contains(']') {
        return None;
    }
    Some((label.to_string(), rest[close + 2..].trim_start().to_string()))
}

/// Takes the definition lines out of the file: reference definitions, and (when the set has
/// footnotes) footnote definitions with the lines indented under them. Lines in fenced code stay.
#[allow(clippy::type_complexity)]
fn take_definitions(lines: Vec<String>, ext: Ext) -> (Vec<String>, Vec<usize>, std::collections::HashMap<String, String>, Vec<NoteSource>) {
    let mut out = Vec::new();
    // The index in the file of each line kept
    let mut origin: Vec<usize> = Vec::new();
    let mut refs = std::collections::HashMap::new();
    let mut notes: Vec<NoteSource> = Vec::new();
    let mut fence_mark: Option<(char, usize)> = None;
    let mut i = 0;
    while i < lines.len() {
        let l = &lines[i];
        if let Some((c, n)) = fence_mark {
            let t = l.trim();
            if !t.is_empty() && t.chars().all(|x| x == c) && t.len() >= n && indent_of(l) <= 3 {
                fence_mark = None;
            }
            origin.push(i);
            out.push(l.clone());
            i += 1;
            continue;
        }
        if let Some((c, n, _)) = fence(l) {
            fence_mark = Some((c, n));
            origin.push(i);
            out.push(l.clone());
            i += 1;
            continue;
        }
        // A definition cannot interrupt a paragraph
        let after_text = out.last().is_some_and(|p: &String| !is_blank(p) && indent_of(p) < 4 && !starts_block(p, ext));
        if ext.footnotes && !after_text {
            if let Some((label, first)) = note_definition(l) {
                let mut body = vec![first];
                let from = i;
                i += 1;
                while i < lines.len() {
                    let n = &lines[i];
                    if is_blank(n) {
                        match lines[i + 1..].iter().find(|x| !is_blank(x)) {
                            Some(x) if indent_of(x) >= 4 => {
                                body.push(String::new());
                                i += 1;
                            }
                            _ => break,
                        }
                    } else if indent_of(n) >= 4 {
                        body.push(n[4..].to_string());
                        i += 1;
                    } else {
                        break;
                    }
                }
                notes.push((label, body, (from, i)));
                continue;
            }
        }
        if !after_text {
            if let Some((label, url)) = ref_definition(l) {
                refs.entry(label).or_insert(url);
                i += 1;
                continue;
            }
        }
        origin.push(i);
            out.push(l.clone());
        i += 1;
    }
    (out, origin, refs, notes)
}

/// A tab at the start of a line is four spaces
fn expand_tabs(l: &str) -> String {
    let mut out = String::new();
    let mut lead = true;
    for c in l.chars() {
        if lead && c == '\t' {
            out.push_str("    ");
        } else {
            if c != ' ' {
                lead = false;
            }
            out.push(c);
        }
    }
    out
}

fn indent_of(l: &str) -> usize {
    l.chars().take_while(|c| *c == ' ').count()
}

fn is_blank(l: &str) -> bool {
    l.trim().is_empty()
}

/// An ATX heading: the level and the text
fn atx(l: &str) -> Option<(u8, &str)> {
    if indent_of(l) > 3 {
        return None;
    }
    let t = l.trim_start();
    let n = t.chars().take_while(|c| *c == '#').count();
    if n == 0 || n > 6 {
        return None;
    }
    let rest = &t[n..];
    if !(rest.is_empty() || rest.starts_with(' ')) {
        return None;
    }
    let mut text = rest.trim();
    // A closing run of # is not part of the text
    let trimmed = text.trim_end_matches('#');
    if trimmed.len() != text.len() && (trimmed.is_empty() || trimmed.ends_with(' ')) {
        text = trimmed.trim_end();
    }
    Some((n as u8, text))
}

/// A horizontal rule: three or more of `-`, `*` or `_`, with spaces allowed
fn is_rule(l: &str) -> bool {
    if indent_of(l) > 3 {
        return false;
    }
    let t: String = l.chars().filter(|c| *c != ' ').collect();
    let Some(c) = t.chars().next() else { return false };
    matches!(c, '-' | '*' | '_') && t.len() >= 3 && t.chars().all(|x| x == c)
}

/// An opening code fence: its character, its length, and the info string
fn fence(l: &str) -> Option<(char, usize, String)> {
    if indent_of(l) > 3 {
        return None;
    }
    let t = l.trim_start();
    let c = t.chars().next()?;
    if c != '`' && c != '~' {
        return None;
    }
    let n = t.chars().take_while(|x| *x == c).count();
    if n < 3 {
        return None;
    }
    let info = t[n..].trim().to_string();
    if c == '`' && info.contains('`') {
        return None;
    }
    Some((c, n, info))
}

/// A list marker at the start of a line: (ordered, number, content column, text after the marker)
fn list_marker(l: &str) -> Option<(bool, u32, usize, String)> {
    let ind = indent_of(l);
    if ind > 3 {
        return None;
    }
    let t = &l[ind..];
    let mut chars = t.chars();
    let first = chars.next()?;
    let (ordered, num, mlen) = if matches!(first, '-' | '+' | '*') {
        (false, 0, 1)
    } else if first.is_ascii_digit() {
        let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.len() > 9 {
            return None;
        }
        let after = t.chars().nth(digits.len())?;
        if after != '.' && after != ')' {
            return None;
        }
        (true, digits.parse().ok()?, digits.len() + 1)
    } else {
        return None;
    };
    let rest = &t[mlen..];
    if !(rest.is_empty() || rest.starts_with(' ')) {
        return None;
    }
    let spaces = rest.chars().take_while(|c| *c == ' ').count();
    // A rule is not a list: "- - -" and "***"
    if !ordered && is_rule(l) {
        return None;
    }
    let (pad, text) = if rest.trim().is_empty() {
        (1, String::new())
    } else if spaces > 4 {
        (1, rest[1..].to_string())
    } else {
        (spaces, rest[spaces..].to_string())
    };
    Some((ordered, num, ind + mlen + pad, text))
}

/// The tag names that start an HTML block of kind 6 (CommonMark 0.31)
const HTML_BLOCK_NAMES: &[&str] = &[
    "address", "article", "aside", "base", "basefont", "blockquote", "body", "caption", "center", "col", "colgroup", "dd", "details",
    "dialog", "dir", "div", "dl", "dt", "fieldset", "figcaption", "figure", "footer", "form", "frame", "frameset", "h1", "h2", "h3",
    "h4", "h5", "h6", "head", "header", "hr", "html", "iframe", "legend", "li", "link", "main", "menu", "menuitem", "nav", "noframes",
    "ol", "optgroup", "option", "p", "param", "search", "section", "summary", "table", "tbody", "td", "tfoot", "th", "thead", "title",
    "tr", "track", "ul",
];

/// The kind (1 to 7, CommonMark 0.31 section 4.6) of the HTML block that line `l` starts, if any.
/// Kind 7 cannot interrupt a paragraph, so it is not looked for when `interrupts` is set.
fn html_start(l: &str, interrupts: bool) -> Option<u8> {
    if indent_of(l) > 3 {
        return None;
    }
    let t = l.trim_start();
    if !t.starts_with('<') {
        return None;
    }
    let low = t.to_ascii_lowercase();
    for name in ["script", "pre", "style", "textarea"] {
        if let Some(rest) = low.strip_prefix('<').and_then(|r| r.strip_prefix(name)) {
            if rest.is_empty() || rest.starts_with(|c: char| c.is_ascii_whitespace() || c == '>') {
                return Some(1);
            }
        }
    }
    if t.starts_with("<!--") {
        return Some(2);
    }
    if t.starts_with("<?") {
        return Some(3);
    }
    if t.starts_with("<![CDATA[") {
        return Some(5);
    }
    if t.starts_with("<!") && t[2..].starts_with(|c: char| c.is_ascii_alphabetic()) {
        return Some(4);
    }
    let after = low[1..].strip_prefix('/').unwrap_or(&low[1..]);
    let name: String = after.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
    if HTML_BLOCK_NAMES.contains(&name.as_str()) {
        let rest = &after[name.len()..];
        if rest.is_empty() || rest.starts_with(|c: char| c.is_ascii_whitespace() || c == '>') || rest.starts_with("/>") {
            return Some(6);
        }
    }
    if !interrupts && complete_tag(t).is_some_and(|n| n.trim().is_empty()) {
        return Some(7);
    }
    None
}

/// Whether `l` ends an HTML block of kind 1 to 5 (the line that holds the end condition is part of the block)
fn html_end(kind: u8, l: &str) -> bool {
    match kind {
        1 => {
            let low = l.to_ascii_lowercase();
            ["</script>", "</pre>", "</style>", "</textarea>"].iter().any(|e| low.contains(e))
        }
        2 => l.contains("-->"),
        3 => l.contains("?>"),
        4 => l.contains('>'),
        5 => l.contains("]]>"),
        _ => false,
    }
}

/// A complete open tag (`<a href="x" b>`, `<br/>`) or closing tag (`</a >`) at the start of `t`
/// (CommonMark 0.31 section 6.6, tag names other than `script`, `style`, `pre` and `textarea`):
/// what follows it
fn complete_tag(t: &str) -> Option<&str> {
    let b = t.strip_prefix('<')?;
    let (closing, b) = match b.strip_prefix('/') {
        Some(r) => (true, r),
        None => (false, b),
    };
    if !b.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let n = b.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).unwrap_or(b.len());
    let name = b[..n].to_ascii_lowercase();
    if ["script", "style", "pre", "textarea"].contains(&name.as_str()) {
        return None;
    }
    let mut r = &b[n..];
    if closing {
        r = r.trim_start();
        return r.strip_prefix('>');
    }
    loop {
        let trimmed = r.trim_start();
        let had_space = trimmed.len() != r.len();
        r = trimmed;
        if let Some(rest) = r.strip_prefix("/>") {
            return Some(rest);
        }
        if let Some(rest) = r.strip_prefix('>') {
            return Some(rest);
        }
        if !had_space || !r.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_' || c == ':') {
            return None;
        }
        let n = r.find(|c: char| !(c.is_ascii_alphanumeric() || "_.:-".contains(c))).unwrap_or(r.len());
        r = &r[n..];
        let after = r.trim_start();
        if let Some(v) = after.strip_prefix('=') {
            let v = v.trim_start();
            r = if let Some(q) = v.strip_prefix('"') {
                &q[q.find('"')? + 1..]
            } else if let Some(q) = v.strip_prefix('\'') {
                &q[q.find('\'')? + 1..]
            } else {
                let n = v.find(|c: char| c.is_ascii_whitespace() || "\"'=<>`".contains(c)).unwrap_or(v.len());
                if n == 0 {
                    return None;
                }
                &v[n..]
            };
        }
    }
}

fn starts_block(l: &str, ext: Ext) -> bool {
    atx(l).is_some()
        || is_rule(l)
        || (ext.fenced && fence(l).is_some())
        || (indent_of(l) <= 3 && l.trim_start().starts_with('>'))
        || list_marker(l).is_some_and(|(ordered, n, _, text)| !text.is_empty() && (!ordered || n == 1))
}

/// The blocks of `lines`. `depth` is how many quotes and lists enclose them: at `MAX_DEPTH` a `>`
/// or a list marker is no longer a marker but text of a paragraph.
fn blocks(lines: &[String], ext: Ext, depth: usize) -> Vec<Block> {
    blocks_at(lines, ext, depth, None)
}

/// [`blocks`], and the line each block starts at when `starts` is given
fn blocks_at(lines: &[String], ext: Ext, depth: usize, mut starts: Option<&mut Vec<usize>>) -> Vec<Block> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut last_at = 0;
    while i < lines.len() {
        if let Some(s) = starts.as_deref_mut() {
            while s.len() < out.len() {
                s.push(last_at);
            }
        }
        last_at = i;
        let l = &lines[i];
        if is_blank(l) {
            i += 1;
            continue;
        }
        if ext.fenced {
            if let Some((c, n, info)) = fence(l) {
                let ind = indent_of(l);
                let mut code = Vec::new();
                i += 1;
                while i < lines.len() {
                    let t = lines[i].trim();
                    if !t.is_empty() && t.chars().all(|x| x == c) && t.len() >= n && indent_of(&lines[i]) <= 3 {
                        i += 1;
                        break;
                    }
                    let strip = indent_of(&lines[i]).min(ind);
                    code.push(lines[i][strip..].to_string());
                    i += 1;
                }
                out.push(Block::Code { lang: info.split_whitespace().next().unwrap_or("").to_string(), text: code.join("\n") });
                continue;
            }
        }
        if ext.html && depth == 0 {
            if let Some(kind) = html_start(l, false) {
                let from = i;
                while i < lines.len() {
                    let end = match kind {
                        6 | 7 => i > from && is_blank(&lines[i]),
                        _ => false,
                    };
                    if end {
                        break;
                    }
                    let done = kind <= 5 && html_end(kind, &lines[i]);
                    i += 1;
                    if done {
                        break;
                    }
                }
                out.push(Block::Html(lines[from..i].join("\n")));
                continue;
            }
        }
        if let Some((level, text)) = atx(l) {
            out.push(Block::Heading(level, inlines(text, ext)));
            i += 1;
            continue;
        }
        if is_rule(l) {
            out.push(Block::Rule);
            i += 1;
            continue;
        }
        if indent_of(l) >= 4 {
            // Indented code runs on through blank lines that are followed by more of it
            let mut code = Vec::new();
            while i < lines.len() {
                if indent_of(&lines[i]) >= 4 {
                    code.push(lines[i][4..].to_string());
                    i += 1;
                } else if is_blank(&lines[i]) && lines[i + 1..].iter().find(|x| !is_blank(x)).is_some_and(|x| indent_of(x) >= 4) {
                    code.push(String::new());
                    i += 1;
                } else {
                    break;
                }
            }
            out.push(Block::Code { lang: String::new(), text: code.join("\n") });
            continue;
        }
        if depth < MAX_DEPTH && l.trim_start().starts_with('>') {
            let mut inner = Vec::new();
            while i < lines.len() {
                let t = lines[i].trim_start();
                if indent_of(&lines[i]) <= 3 && t.starts_with('>') {
                    let rest = &t[1..];
                    inner.push(rest.strip_prefix(' ').unwrap_or(rest).to_string());
                    i += 1;
                } else if !is_blank(&lines[i]) && inner.last().is_some_and(|x: &String| !is_blank(x)) && !starts_block(&lines[i], ext) {
                    // A lazy continuation of the paragraph
                    inner.push(lines[i].trim_start().to_string());
                    i += 1;
                } else {
                    break;
                }
            }
            out.push(Block::Quote(blocks(&inner, ext, depth + 1)));
            continue;
        }
        if let Some((ordered, start, _, _)) = list_marker(l).filter(|_| depth < MAX_DEPTH) {
            let (b, next) = list(lines, i, ordered, start, ext, depth);
            out.push(b);
            i = next;
            continue;
        }
        if ext.tables {
            if let Some((b, next)) = table(lines, i, ext) {
                out.push(b);
                i = next;
                continue;
            }
        }
        // A paragraph (or a Setext heading)
        // Only the start of a line is trimmed: two spaces at its end make a hard break
        let mut text: Vec<&str> = vec![l.trim_start()];
        i += 1;
        let mut heading = None;
        while i < lines.len() {
            let n = &lines[i];
            if is_blank(n) {
                break;
            }
            let t = n.trim();
            if indent_of(n) <= 3 && !t.is_empty() && (t.chars().all(|c| c == '=') || t.chars().all(|c| c == '-')) {
                heading = Some(if t.starts_with('=') { 1 } else { 2 });
                i += 1;
                break;
            }
            if starts_block(n, ext) || (ext.html && depth == 0 && html_start(n, true).is_some()) {
                break;
            }
            text.push(n.trim_start());
            i += 1;
        }
        let joined = text.join("\n").trim_end().to_string();
        match heading {
            Some(level) => out.push(Block::Heading(level, inlines(&joined, ext))),
            None => out.push(Block::Para(inlines(&joined, ext))),
        }
    }
    if let Some(s) = starts {
        while s.len() < out.len() {
            s.push(last_at);
        }
    }
    out
}

/// A list starting at line `at`: its items run while the lines are indented as
/// the item's content is, or start another item of the same kind
fn list(lines: &[String], at: usize, ordered: bool, start: u32, ext: Ext, depth: usize) -> (Block, usize) {
    let mut items = Vec::new();
    let mut i = at;
    while i < lines.len() {
        let Some((o, _, col, first)) = list_marker(&lines[i]) else { break };
        if o != ordered {
            break;
        }
        let mut body = vec![first];
        i += 1;
        while i < lines.len() {
            let l = &lines[i];
            if is_blank(l) {
                // The item goes on when the next line that has text is indented enough
                match lines[i + 1..].iter().find(|x| !is_blank(x)) {
                    Some(n) if indent_of(n) >= col => {
                        body.push(String::new());
                        i += 1;
                    }
                    _ => break,
                }
            } else if indent_of(l) >= col {
                body.push(l[col..].to_string());
                i += 1;
            } else if !body.last().is_some_and(|x| is_blank(x)) && !starts_block(l, ext) && list_marker(l).is_none() {
                // A lazy continuation of the item's paragraph
                body.push(l.trim_start().to_string());
                i += 1;
            } else {
                break;
            }
        }
        let mut item_blocks = blocks(&body, ext, depth + 1);
        let mut task = None;
        if ext.tasks {
            if let Some(Block::Para(first)) = item_blocks.first_mut() {
                if let Some(Inline::Text(t)) = first.first_mut() {
                    let (mark, rest) = (t.get(..3), t.get(3..));
                    let checked = match mark {
                        Some("[ ]") => Some(false),
                        Some("[x]") | Some("[X]") => Some(true),
                        _ => None,
                    };
                    if let (Some(c), Some(rest)) = (checked, rest) {
                        if rest.starts_with(' ') || rest.is_empty() {
                            task = Some(c);
                            *t = rest.trim_start().to_string();
                        }
                    }
                }
            }
        }
        items.push(Item { task, blocks: item_blocks });
        // Blank lines between items do not end the list
        let mut j = i;
        while j < lines.len() && is_blank(&lines[j]) {
            j += 1;
        }
        if j > i && j < lines.len() && list_marker(&lines[j]).is_some_and(|m| m.0 == ordered) {
            i = j;
        }
    }
    (Block::List { ordered, start, items }, i)
}

/// The cells of a table row
fn cells(l: &str) -> Vec<String> {
    let t = l.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = t.chars().peekable();
    let mut in_code = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                cur.push('|');
                chars.next();
            }
            '`' => {
                in_code = !in_code;
                cur.push(c);
            }
            '|' if !in_code => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() || out.is_empty() {
        out.push(cur);
    }
    out.into_iter().map(|c| c.trim().to_string()).collect()
}

/// A pipe table: the header line, the delimiter line, and the rows
pub(crate) fn table(lines: &[String], at: usize, ext: Ext) -> Option<(Block, usize)> {
    let head = &lines[at];
    let delim = lines.get(at + 1)?;
    if !head.contains('|') || !delim.contains('-') {
        return None;
    }
    let d = cells(delim);
    let ok = |c: &String| {
        let t = c.trim_matches(':');
        !t.is_empty() && t.chars().all(|x| x == '-')
    };
    if !d.iter().all(ok) {
        return None;
    }
    let heads = cells(head);
    if heads.len() != d.len() {
        return None;
    }
    let aligns: Vec<Align> = d
        .iter()
        .map(|c| match (c.starts_with(':'), c.ends_with(':')) {
            (true, true) => Align::Center,
            (true, false) => Align::Left,
            (false, true) => Align::Right,
            _ => Align::None,
        })
        .collect();
    let n = aligns.len();
    let mut rows = Vec::new();
    let mut i = at + 2;
    while i < lines.len() && !is_blank(&lines[i]) && !starts_block(&lines[i], ext) {
        let mut row: Vec<Vec<Inline>> = cells(&lines[i]).iter().map(|c| inlines(c, ext)).collect();
        row.resize(n, Vec::new());
        rows.push(row);
        i += 1;
    }
    let head = heads.iter().map(|c| inlines(c, ext)).collect();
    Some((Block::Table { aligns, head, rows }, i))
}

// ---- inlines ------------------------------------------------------------

/// A piece of an inline run while emphasis is being worked out
#[derive(Clone, Debug)]
enum Node {
    Done(Inline),
    /// An element made from emphasis marks, with how deep it nests (a `Done` is 1)
    Wrapped(Inline, usize),
    /// A run of `*`, `_` or `~`, with what flanking says it can do
    Delim { ch: char, n: usize, open: bool, close: bool },
}

thread_local! {
    /// How many calls of `inlines` are open on this thread: a link or an image reads its text by a
    /// call inside the call
    static INLINE_DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Counts one open call of `inlines` while it lives
struct InlineLevel;

impl InlineLevel {
    fn enter() -> (InlineLevel, usize) {
        let d = INLINE_DEPTH.with(|d| {
            d.set(d.get() + 1);
            d.get()
        });
        (InlineLevel, d)
    }
}

impl Drop for InlineLevel {
    fn drop(&mut self) {
        INLINE_DEPTH.with(|d| d.set(d.get() - 1));
    }
}

/// How many runs of `*`, `_` and `~` one call of `inlines` pairs up
const MAX_DELIMS: usize = 10_000;

pub fn inlines(src: &str, ext: Ext) -> Vec<Inline> {
    let (_level, level) = InlineLevel::enter();
    let nodes = scan(src, ext, level < MAX_DEPTH);
    // The elements of this level and of the levels around it nest `MAX_DEPTH` deep at most
    emphasis(nodes, ext, MAX_DEPTH + 1 - level)
}

fn is_punct(c: char) -> bool {
    c.is_ascii_punctuation() || (!c.is_alphanumeric() && !c.is_whitespace() && !c.is_ascii())
}

/// The length of a `<br>`, `<br/>` or `<br />` tag at `i`
fn br_len(ch: &[char], i: usize) -> Option<usize> {
    let rest: String = ch[i..].iter().take(6).collect::<String>().to_ascii_lowercase();
    ["<br>", "<br/>", "<br />"].iter().find(|t| rest.starts_with(**t)).map(|t| t.len())
}

/// The HTML tags that say what Markdown's emphasis marks say
#[derive(Clone, Copy, PartialEq)]
enum Tag {
    Strong,
    Em,
    Del,
}

/// `<b>`, `</strong>` and the like at `i`, with no attributes: the name, whether it closes, the length
fn emphasis_tag(ch: &[char], i: usize) -> Option<(&'static str, Tag, bool, usize)> {
    let t: String = ch[i..].iter().take(9).collect::<String>().to_ascii_lowercase();
    let (closes, rest) = match t.strip_prefix("</") {
        Some(r) => (true, r),
        None => (false, t.strip_prefix('<')?),
    };
    [("strong", Tag::Strong), ("b", Tag::Strong), ("em", Tag::Em), ("i", Tag::Em), ("del", Tag::Del), ("s", Tag::Del)]
        .into_iter()
        .find(|(n, _)| rest.strip_prefix(n).is_some_and(|r| r.starts_with('>')))
        .map(|(n, tag)| (n, tag, closes, n.len() + 2 + closes as usize))
}

/// The index of the tag that closes the tag `name` opened before `from`
fn closing_tag(ch: &[char], from: usize, name: &str) -> Option<usize> {
    let mut depth = 0;
    for j in (from..ch.len()).filter(|&j| ch[j] == '<') {
        match emphasis_tag(ch, j) {
            Some((n, _, true, _)) if n == name && depth == 0 => return Some(j),
            Some((n, _, true, _)) if n == name => depth -= 1,
            Some((n, _, false, _)) if n == name => depth += 1,
            _ => {}
        }
    }
    None
}

fn scan(src: &str, ext: Ext, links: bool) -> Vec<Node> {
    let ch: Vec<char> = src.chars().collect();
    let mut out: Vec<Node> = Vec::new();
    let mut text = String::new();
    let flush = |text: &mut String, out: &mut Vec<Node>| {
        if !text.is_empty() {
            out.push(Node::Done(Inline::Text(std::mem::take(text))));
        }
    };
    let mut i = 0;
    let mut delims = 0usize;
    // The tags that nothing closes from here on (each is looked for once)
    let mut open_tags: Vec<&'static str> = Vec::new();
    while i < ch.len() {
        let c = ch[i];
        match c {
            '<' if br_len(&ch, i).is_some() => {
                // `<br>`, a line break that GFM files use inside table cells
                flush(&mut text, &mut out);
                out.push(Node::Done(Inline::Break));
                i += br_len(&ch, i).unwrap_or(1);
            }
            // `<strong>…</strong>` in a document: what the marks cannot say (`<strong>a,</strong>b`)
            '<' if ext.footnotes && links && emphasis_tag(&ch, i).is_some_and(|(n, _, closes, len)| {
                !closes && !open_tags.contains(&n) && {
                    let found = closing_tag(&ch, i + len, n).is_some();
                    if !found {
                        open_tags.push(n);
                    }
                    found
                }
            }) =>
            {
                let Some((name, tag, _, len)) = emphasis_tag(&ch, i) else { unreachable!() };
                let end = closing_tag(&ch, i + len, name).unwrap_or(ch.len());
                flush(&mut text, &mut out);
                let inner = inlines(&ch[i + len..end].iter().collect::<String>(), ext);
                out.push(Node::Done(match tag {
                    Tag::Strong => Inline::Strong(inner),
                    Tag::Em => Inline::Emph(inner),
                    Tag::Del => Inline::Strike(inner),
                }));
                i = (end + len + 1).min(ch.len());
            }
            '\\' if i + 1 < ch.len() && ch[i + 1] == '\n' => {
                flush(&mut text, &mut out);
                out.push(Node::Done(Inline::Break));
                i += 2;
            }
            '\\' if i + 1 < ch.len() && ch[i + 1].is_ascii_punctuation() => {
                text.push(ch[i + 1]);
                i += 2;
            }
            '\n' => {
                // Two spaces before the line end make a hard break
                let hard = text.ends_with("  ");
                let kept = text.trim_end_matches(' ').len();
                text.truncate(kept);
                flush(&mut text, &mut out);
                out.push(Node::Done(if hard { Inline::Break } else { Inline::Soft }));
                i += 1;
                // The next line's leading spaces are not text
                while i < ch.len() && ch[i] == ' ' {
                    i += 1;
                }
            }
            '`' => {
                let n = ch[i..].iter().take_while(|x| **x == '`').count();
                // The closing run is the same length
                let mut j = i + n;
                let mut found = None;
                while j < ch.len() {
                    if ch[j] == '`' {
                        let m = ch[j..].iter().take_while(|x| **x == '`').count();
                        if m == n {
                            found = Some(j);
                            break;
                        }
                        j += m;
                    } else {
                        j += 1;
                    }
                }
                match found {
                    Some(end) => {
                        flush(&mut text, &mut out);
                        let raw: String = ch[i + n..end].iter().map(|c| if *c == '\n' { ' ' } else { *c }).collect();
                        let code = if raw.len() > 2 && raw.starts_with(' ') && raw.ends_with(' ') && !raw.trim().is_empty() { raw[1..raw.len() - 1].to_string() } else { raw };
                        out.push(Node::Done(Inline::Code(code)));
                        i = end + n;
                    }
                    None => {
                        text.extend(std::iter::repeat_n('`', n));
                        i += n;
                    }
                }
            }
            '[' if ext.footnotes && ch.get(i + 1) == Some(&'^') && footnote_mark(&ch, i).is_some() => {
                let (label, end) = footnote_mark(&ch, i).unwrap_or_default();
                flush(&mut text, &mut out);
                out.push(Node::Done(Inline::FootnoteRef(label)));
                i = end;
            }
            '[' | '!' if links && (c == '[' || (i + 1 < ch.len() && ch[i + 1] == '[')) => {
                let image = c == '!';
                let open = if image { i + 1 } else { i };
                match link_at(&ch, open) {
                    Some((inner, url, end)) => {
                        flush(&mut text, &mut out);
                        let inner_text: String = inner.iter().collect();
                        // (An address inside the text of a link is not a link of its own)
                        if image {
                            out.push(Node::Done(Inline::Image { alt: plain(&inlines(&inner_text, ext)), url }));
                        } else {
                            out.push(Node::Done(Inline::Link { text: inlines(&inner_text, Ext { autolink: false, ..ext }), url }));
                        }
                        i = end;
                    }
                    None => {
                        text.push(c);
                        i += 1;
                    }
                }
            }
            '<' => {
                // An autolink: <http://…>
                let close = ch[i..].iter().position(|x| *x == '>');
                let inside: Option<String> = close.map(|p| ch[i + 1..i + p].iter().collect());
                match (close, inside) {
                    (Some(p), Some(u)) if (u.starts_with("http://") || u.starts_with("https://") || u.starts_with("mailto:")) && !u.contains(' ') => {
                        flush(&mut text, &mut out);
                        out.push(Node::Done(Inline::Link { text: vec![Inline::Text(u.clone())], url: u }));
                        i += p + 1;
                    }
                    _ => {
                        text.push('<');
                        i += 1;
                    }
                }
            }
            '&' => {
                let end = ch[i..].iter().take(10).position(|x| *x == ';');
                let ent: Option<String> = end.map(|p| ch[i + 1..i + p].iter().collect());
                let decoded = ent.as_deref().and_then(|e| match e {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some('\u{a0}'),
                    _ => e.strip_prefix('#').and_then(|n| if let Some(h) = n.strip_prefix(['x', 'X']) { u32::from_str_radix(h, 16).ok() } else { n.parse().ok() }).and_then(char::from_u32),
                });
                match (decoded, end) {
                    (Some(d), Some(p)) => {
                        text.push(d);
                        i += p + 1;
                    }
                    _ => {
                        text.push('&');
                        i += 1;
                    }
                }
            }
            '*' | '_' | '~' => {
                let n = ch[i..].iter().take_while(|x| **x == c).count();
                // Pairing the runs costs the square of their number. Runs past the cap stay text.
                if delims >= MAX_DELIMS || (c == '~' && (!ext.strike || n != 2)) {
                    text.extend(std::iter::repeat_n(c, n));
                    i += n;
                    continue;
                }
                let before = if i == 0 { None } else { Some(ch[i - 1]) };
                let after = ch.get(i + n).copied();
                let ws = |x: Option<char>| x.is_none_or(|c| c.is_whitespace());
                let pu = |x: Option<char>| x.is_some_and(is_punct);
                let left = !ws(after) && (!pu(after) || ws(before) || pu(before));
                let right = !ws(before) && (!pu(before) || ws(after) || pu(after));
                let (open, close) = if c == '_' { (left && (!right || pu(before)), right && (!left || pu(after))) } else { (left, right) };
                flush(&mut text, &mut out);
                out.push(Node::Delim { ch: c, n, open, close });
                delims += 1;
                i += n;
            }
            _ => {
                text.push(c);
                i += 1;
            }
        }
    }
    flush(&mut text, &mut out);
    out
}

/// A link or an image at `[` (index `open`): the characters of its text, its
/// destination, and the index after it. Only the inline form `(url "title")`.
fn link_at(ch: &[char], open: usize) -> Option<(Vec<char>, String, usize)> {
    // The matching ]
    let mut depth = 0;
    let mut j = open;
    let mut close = None;
    while j < ch.len() {
        match ch[j] {
            '\\' => j += 1,
            '`' => {
                // A code span hides brackets
                let n = ch[j..].iter().take_while(|x| **x == '`').count();
                let mut k = j + n;
                while k < ch.len() {
                    if ch[k] == '`' && ch[k..].iter().take_while(|x| **x == '`').count() == n {
                        break;
                    }
                    k += 1;
                }
                if k < ch.len() {
                    j = k + n - 1;
                }
            }
            '[' => {
                depth += 1;
                // Brackets nested deeper are text (and the search stops here, which keeps a
                // long run of `[` from being read to its end once for each of them)
                if depth > MAX_DEPTH {
                    return None;
                }
            }
            ']' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(j);
                    break;
                }
            }
            _ => {}
        }
        j += 1;
    }
    let close = close?;
    if ch.get(close + 1) != Some(&'(') {
        return reference_at(ch, open, close);
    }
    // The destination runs to the matching ), with an optional title
    let mut k = close + 2;
    while ch.get(k) == Some(&' ') {
        k += 1;
    }
    let mut url = String::new();
    if ch.get(k) == Some(&'<') {
        k += 1;
        while k < ch.len() && ch[k] != '>' {
            url.push(ch[k]);
            k += 1;
        }
        k += 1;
    } else {
        let mut parens = 0;
        while k < ch.len() {
            match ch[k] {
                '(' => parens += 1,
                ')' if parens == 0 => break,
                ')' => parens -= 1,
                ' ' | '\n' => break,
                '\\' if k + 1 < ch.len() => {
                    k += 1;
                }
                _ => {}
            }
            url.push(ch[k]);
            k += 1;
        }
    }
    while ch.get(k) == Some(&' ') {
        k += 1;
    }
    if matches!(ch.get(k), Some('"') | Some('\'')) {
        let q = ch[k];
        k += 1;
        while k < ch.len() && ch[k] != q {
            k += 1;
        }
        k += 1;
        while ch.get(k) == Some(&' ') {
            k += 1;
        }
    }
    if ch.get(k) != Some(&')') {
        return None;
    }
    Some((ch[open + 1..close].to_vec(), url, k + 1))
}

/// A footnote mark `[^label]` at `open`: the label and the index after it. Only a label the file defines counts.
fn footnote_mark(ch: &[char], open: usize) -> Option<(String, usize)> {
    let close = ch[open..].iter().position(|c| *c == ']')? + open;
    let label: String = ch[open + 2..close].iter().collect();
    if label.is_empty() || label.contains(char::is_whitespace) || !NOTES.with(|n| n.borrow().contains(&label)) {
        return None;
    }
    Some((label, close + 1))
}

/// A reference-style link or image whose text ends at `close`: `[text][label]`, `[text][]` or `[label]`
fn reference_at(ch: &[char], open: usize, close: usize) -> Option<(Vec<char>, String, usize)> {
    let inner = ch[open + 1..close].to_vec();
    let (label, end) = if ch.get(close + 1) == Some(&'[') {
        let e = ch[close + 2..].iter().position(|c| *c == ']')? + close + 2;
        let l: String = ch[close + 2..e].iter().collect();
        (if l.is_empty() { inner.iter().collect() } else { l }, e + 1)
    } else {
        (inner.iter().collect(), close + 1)
    };
    let url = REFS.with(|r| r.borrow().get(&label.to_lowercase()).cloned())?;
    Some((inner, url, end))
}

/// The text of inlines, without formatting
pub fn plain(v: &[Inline]) -> String {
    let mut s = String::new();
    for x in v {
        match x {
            Inline::Text(t) | Inline::Code(t) => s.push_str(t),
            Inline::Emph(c) | Inline::Strong(c) | Inline::Strike(c) => s.push_str(&plain(c)),
            Inline::Link { text, .. } => s.push_str(&plain(text)),
            Inline::Image { alt, .. } => s.push_str(alt),
            Inline::FootnoteRef(_) => {}
            Inline::Break | Inline::Soft => s.push(' '),
        }
    }
    s
}

/// CommonMark's emphasis algorithm over the delimiter runs
/// `budget` is how many elements made from emphasis marks may nest. A pair of marks that would nest
/// deeper stays text.
fn emphasis(mut nodes: Vec<Node>, ext: Ext, budget: usize) -> Vec<Inline> {
    let mut ci = 0;
    while ci < nodes.len() {
        let Node::Delim { ch, close: true, .. } = nodes[ci] else {
            ci += 1;
            continue;
        };
        // The nearest opener before it that can pair with it
        let mut open_i = None;
        let mut k = ci;
        while k > 0 {
            k -= 1;
            if let (Node::Delim { ch: oc, n: on, open: true, close: oclose }, Node::Delim { n: cn, open: copen, .. }) = (&nodes[k], &nodes[ci]) {
                if *oc == ch {
                    // The rule of three
                    let odd = (*oclose || *copen) && (on + cn) % 3 == 0 && !(on % 3 == 0 && cn % 3 == 0);
                    if !odd && (ch != '~' || (*on >= 2 && *cn >= 2)) {
                        open_i = Some(k);
                        break;
                    }
                }
            }
        }
        let Some(open_i) = open_i else {
            // Not matched: it stays text unless it can still open something
            if let Node::Delim { open: false, .. } = nodes[ci] {
                nodes[ci] = to_text(&nodes[ci]);
            }
            ci += 1;
            continue;
        };
        let (on, cn) = match (&nodes[open_i], &nodes[ci]) {
            (Node::Delim { n: a, .. }, Node::Delim { n: b, .. }) => (*a, *b),
            _ => unreachable!(),
        };
        let use_n = if ch == '~' || (on >= 2 && cn >= 2) { 2 } else { 1 };
        // What is between them becomes the content, unless that would nest too deep. The marks stay
        // text then. The opener cannot pair with a later closer either (more would lie between).
        let inner_depth = nodes[open_i + 1..ci].iter().map(node_depth).max().unwrap_or(0);
        if inner_depth + 1 > budget {
            nodes[open_i] = to_text(&nodes[open_i]);
            if let Node::Delim { open: false, .. } = nodes[ci] {
                nodes[ci] = to_text(&nodes[ci]);
            }
            ci += 1;
            continue;
        }
        let inner: Vec<Inline> = nodes[open_i + 1..ci].iter().map(|n| to_inline(n, ext)).collect();
        let wrapped = match (ch, use_n) {
            ('~', _) => Inline::Strike(inner),
            (_, 2) => Inline::Strong(inner),
            _ => Inline::Emph(inner),
        };
        // The two runs and what lies between them become the element (and what is left of each
        // run). Replacing in place keeps a long line from copying all of it for every pair.
        let mut mid: Vec<Node> = Vec::with_capacity(3);
        if let Node::Delim { ch, n, open, close } = nodes[open_i] {
            if n > use_n {
                mid.push(Node::Delim { ch, n: n - use_n, open, close });
            }
        }
        mid.push(Node::Wrapped(wrapped, inner_depth + 1));
        let at = open_i + mid.len();
        if let Node::Delim { ch, n, open, close } = nodes[ci] {
            if n > use_n {
                mid.push(Node::Delim { ch, n: n - use_n, open, close });
            }
        }
        nodes.splice(open_i..=ci, mid);
        ci = at;
    }
    let mut out: Vec<Inline> = Vec::new();
    for n in &nodes {
        push_merged(&mut out, to_inline(n, ext));
    }
    if ext.autolink {
        out = autolinks(out);
    }
    out
}

fn to_text(n: &Node) -> Node {
    match n {
        Node::Delim { ch, n, .. } => Node::Done(Inline::Text(std::iter::repeat_n(*ch, *n).collect())),
        other => other.clone(),
    }
}

/// How many elements made from emphasis marks nest in the node
fn node_depth(n: &Node) -> usize {
    match n {
        Node::Wrapped(_, d) => *d,
        _ => 0,
    }
}

fn to_inline(n: &Node, _ext: Ext) -> Inline {
    match n {
        Node::Done(i) | Node::Wrapped(i, _) => i.clone(),
        Node::Delim { ch, n, .. } => Inline::Text(std::iter::repeat_n(*ch, *n).collect()),
    }
}

fn push_merged(out: &mut Vec<Inline>, i: Inline) {
    if let (Some(Inline::Text(a)), Inline::Text(b)) = (out.last_mut(), &i) {
        a.push_str(b);
        return;
    }
    out.push(i);
}

/// Bare `http://` and `https://` addresses in the text become links (GFM's autolink extension)
fn autolinks(v: Vec<Inline>) -> Vec<Inline> {
    let mut out = Vec::new();
    for x in v {
        match x {
            Inline::Text(t) => {
                let mut rest = t.as_str();
                loop {
                    let pos = ["https://", "http://"].iter().filter_map(|p| rest.find(p)).min();
                    let Some(p) = pos else {
                        if !rest.is_empty() {
                            out.push(Inline::Text(rest.to_string()));
                        }
                        break;
                    };
                    if p > 0 {
                        out.push(Inline::Text(rest[..p].to_string()));
                    }
                    let tail = &rest[p..];
                    let end = tail.find(|c: char| c.is_whitespace() || c == '<').unwrap_or(tail.len());
                    let url = tail[..end].trim_end_matches(['.', ',', ':', ';', '!', '?', '"', '\'', ')']);
                    out.push(Inline::Link { text: vec![Inline::Text(url.to_string())], url: url.to_string() });
                    rest = &tail[url.len()..];
                }
            }
            Inline::Emph(c) => out.push(Inline::Emph(autolinks(c))),
            Inline::Strong(c) => out.push(Inline::Strong(autolinks(c))),
            Inline::Strike(c) => out.push(Inline::Strike(autolinks(c))),
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gfm() -> Ext {
        Ext::of("gitHubFlavored")
    }

    #[test]
    fn headings_and_paragraphs() {
        let b = parse("# One\n\ntext\nmore\n\n## Two ##\n\nSetext\n===", gfm());
        assert_eq!(b.len(), 4);
        assert_eq!(b[0], Block::Heading(1, vec![Inline::Text("One".into())]));
        assert_eq!(b[1], Block::Para(vec![Inline::Text("text".into()), Inline::Soft, Inline::Text("more".into())]));
        assert_eq!(b[2], Block::Heading(2, vec![Inline::Text("Two".into())]));
        assert_eq!(b[3], Block::Heading(1, vec![Inline::Text("Setext".into())]));
    }

    #[test]
    fn inline_styles() {
        let v = inlines("a **b** *c* ~~d~~ `e` [f](http://x \"t\")", gfm());
        assert_eq!(v[1], Inline::Strong(vec![Inline::Text("b".into())]));
        assert_eq!(v[3], Inline::Emph(vec![Inline::Text("c".into())]));
        assert_eq!(v[5], Inline::Strike(vec![Inline::Text("d".into())]));
        assert_eq!(v[7], Inline::Code("e".into()));
        assert_eq!(v[9], Inline::Link { text: vec![Inline::Text("f".into())], url: "http://x".into() });
        // Without the extension, ~~ stays text
        let n = inlines("~~d~~", Ext::of("none"));
        assert_eq!(n, vec![Inline::Text("~~d~~".into())]);
    }

    #[test]
    fn lists_nest_and_tasks() {
        let b = parse("* one\n* two\n  * nested\n* [x] done\n\n1. a\n2. b", gfm());
        let Block::List { ordered: false, items, .. } = &b[0] else { panic!("{b:?}") };
        assert_eq!(items.len(), 3);
        assert!(matches!(items[1].blocks[1], Block::List { .. }));
        assert_eq!(items[2].task, Some(true));
        let Block::List { ordered: true, start: 1, items, .. } = &b[1] else { panic!() };
        assert_eq!(items.len(), 2);
    }

    #[test]
    fn code_quote_rule_table() {
        let b = parse("> q\n\n```py\nx = 1\n```\n\n---\n\n| A | B |\n|:-:|--:|\n| 1 | 2 |", gfm());
        assert!(matches!(b[0], Block::Quote(_)));
        assert_eq!(b[1], Block::Code { lang: "py".into(), text: "x = 1".into() });
        assert_eq!(b[2], Block::Rule);
        let Block::Table { aligns, rows, .. } = &b[3] else { panic!() };
        assert_eq!(aligns, &vec![Align::Center, Align::Right]);
        assert_eq!(rows.len(), 1);
        // The set `none` has no fenced code and no tables
        let n = parse("```\nx\n```", Ext::of("none"));
        assert!(matches!(n[0], Block::Para(_)));
    }

    #[test]
    fn autolink_extension() {
        let v = inlines("see https://example.com/a. ok", gfm());
        assert_eq!(v[1], Inline::Link { text: vec![Inline::Text("https://example.com/a".into())], url: "https://example.com/a".into() });
        assert_eq!(inlines("https://x.y", Ext::of("none")), vec![Inline::Text("https://x.y".into())]);
    }

    #[test]
    fn reference_links_and_images() {
        let src = "See [the docs][d], [Site] and [d][] or ![logo][l].\n\n[d]: http://x.test/docs \"Docs\"\n[SITE]: <http://y.test/a b>\n[l]: pic.png\n";
        let p = parse_doc(src, gfm());
        assert_eq!(p.blocks.len(), 1, "{:?}", p.blocks);
        let Block::Para(v) = &p.blocks[0] else { panic!() };
        let docs = Inline::Link { text: vec![Inline::Text("the docs".into())], url: "http://x.test/docs".into() };
        assert_eq!(v[1], docs);
        assert_eq!(v[3], Inline::Link { text: vec![Inline::Text("Site".into())], url: "http://y.test/a b".into() });
        assert_eq!(v[5], Inline::Link { text: vec![Inline::Text("d".into())], url: "http://x.test/docs".into() });
        assert_eq!(v[7], Inline::Image { alt: "logo".into(), url: "pic.png".into() });
        // A bracket with no definition stays text
        assert_eq!(inlines("[nope] and [a][b]", gfm()), vec![Inline::Text("[nope] and [a][b]".into())]);
        // The definitions of one file do not leak into the next
        assert_eq!(inlines("[d]", gfm()), vec![Inline::Text("[d]".into())]);
    }

    #[test]
    fn footnotes() {
        let src = "Text[^1] and more[^note].\n\n[^1]: First note.\n[^note]: Second\n    line two\n\n    para two\n\nAfter.";
        let p = parse_doc(src, Ext::document());
        assert_eq!(p.blocks.len(), 2, "{:?}", p.blocks);
        let Block::Para(v) = &p.blocks[0] else { panic!() };
        assert_eq!(v[1], Inline::FootnoteRef("1".into()));
        assert_eq!(v[3], Inline::FootnoteRef("note".into()));
        assert_eq!(p.notes.len(), 2);
        assert_eq!(p.notes[0].0, "1");
        assert_eq!(p.notes[0].1, vec![Block::Para(vec![Inline::Text("First note.".into())])]);
        assert_eq!(p.notes[1].1.len(), 2);
        // Without the footnote extension the marks and the definition lines are plain text
        let q = parse_doc(src, gfm());
        assert!(q.notes.is_empty());
        assert!(matches!(&q.blocks[0], Block::Para(v) if v.iter().all(|x| !matches!(x, Inline::FootnoteRef(_)))));
        // A mark with no definition is text
        assert_eq!(inlines("a[^zz]", Ext::document()), vec![Inline::Text("a[^zz]".into())]);
    }

    #[test]
    fn code_keeps_its_language() {
        let b = parse("```rust title\nfn main() {}\n```\n\n~~~\nplain\n~~~", gfm());
        assert_eq!(b[0], Block::Code { lang: "rust".into(), text: "fn main() {}".into() });
        assert_eq!(b[1], Block::Code { lang: String::new(), text: "plain".into() });
        // A definition-like line inside code stays
        let c = parse("```\n[a]: http://x\n```", gfm());
        assert_eq!(c[0], Block::Code { lang: String::new(), text: "[a]: http://x".into() });
    }
}
