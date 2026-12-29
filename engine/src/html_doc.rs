//! **HTML as a document that is edited and saved as HTML** (DESIGN.adoc, "HTML も Markdown と同じに
//! 編集して、HTML のまま保存する").
//!
//! [`read`] cuts the text of a page into units and gives each unit the model blocks the editor
//! shows. [`write`] puts the page together again: a unit whose blocks did not change is written
//! as the file had it, byte for byte, and only a changed or new unit is written by the generator.
//!
//! What a unit is:
//!
//! * a **leaf**: a top-level `p`, `h1` to `h6`, `ul`, `ol`, `table`, `blockquote`, `pre`, `hr`
//!   (and the like), or a run of loose text and inline marks between blocks. It is read into
//!   paragraphs and tables, and written again with the tags of the meaning: headings, paragraphs,
//!   lists, tables, images, links, bold, italic, underline, strike-through, code and quotes.
//! * an **opaque** element (`iframe`, `form`, `svg`, `video`, `dl`, ...): one placeholder
//!   paragraph that shows what it is. The element is always written as the file had it, and the
//!   editor never loads what it points to.
//! * **glue**: everything else between the units (the `head` and the tags around the body, the
//!   opening and closing tags of `div`, `section` and the like, `script`, `style`, comments and
//!   the white space). It is never changed, so the layout tags of a page stay where they are.
//!
//! A leaf that was changed keeps the attributes of its opening tag (`class`, `id`, `style`) when it
//! is still the same kind of element.

use crate::doc::{Block, Cellbox, CharFormat, Document, ListKind, ParaStyle, Paragraph, Run, Table};
use crate::keep::{Part, Seg, SourceKeep};
use std::sync::Arc;

/// The style name of the placeholder paragraph of an element that is kept as it is
pub const OPAQUE: &str = "HTMLのまま";
const CODE: &str = "コードブロック";
const MONO: &str = crate::adoc::MONO;
const RULE: &str = "横の区切り線";
/// The deepest list the model has
const MAX_DEPTH: u8 = 8;

/// What a page read from a file keeps: the text around the units, the units and what is between
/// them. See the module text.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HtmlKeep {
    /// The text up to the start of the body (the `head` and the `<body>` tag)
    pub head: String,
    /// The text from the end of the body (`</body></html>`)
    pub tail: String,
    /// The units that have blocks (the hashes of the blocks as read, and their source)
    pub sk: SourceKeep,
    /// The text before each unit; the last one is the text after the last unit
    pub glue: Vec<String>,
    /// For each unit, the name and the opening tag of its element when it is one element
    pub opens: Vec<Option<(String, String)>>,
}

// ---------------------------------------------------------------------------------------------
// Tags
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Open,
    Close,
    SelfClose,
    Comment,
    Decl,
}

#[derive(Clone, Debug)]
struct Tag {
    start: usize,
    end: usize,
    name: String,
    kind: Kind,
}

const VOID: &[&str] = &["br", "hr", "img", "input", "meta", "link", "area", "base", "col", "embed", "source", "track", "wbr", "param"];
/// Elements whose content is text, not markup
const RAW: &[&str] = &["script", "style", "textarea", "title", "xmp"];
/// Elements that are one unit and are read into paragraphs and tables
const LEAF: &[&str] = &[
    "p", "h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "table", "blockquote", "pre", "hr", "figcaption", "summary", "address",
];
/// Elements that are one unit and are kept as they are (a placeholder shows them)
const OPAQUE_EL: &[&str] = &["dl", "form", "iframe", "svg", "video", "audio", "object", "canvas", "fieldset", "math", "map", "embed", "picture"];
/// Elements that only wrap blocks: their tags are glue and what they hold is read as blocks
const CONTAINER: &[&str] = &["div", "section", "article", "aside", "nav", "header", "footer", "main", "hgroup", "figure", "details", "center", "body", "html", "head"];
/// Elements that are not shown and not read
const SKIPPED: &[&str] = &["script", "style", "noscript", "template"];
/// Parts of lists and tables, seen outside their parent
const STRAY: &[&str] = &["li", "dd", "dt", "tr", "td", "th", "thead", "tbody", "tfoot", "caption", "colgroup", "col", "option", "optgroup", "legend"];

pub(crate) fn is_block(name: &str) -> bool {
    LEAF.contains(&name) || OPAQUE_EL.contains(&name) || CONTAINER.contains(&name) || SKIPPED.contains(&name) || STRAY.contains(&name)
}

fn tag_at(s: &str, i: usize) -> Option<Tag> {
    let b = s.as_bytes();
    if b.get(i) != Some(&b'<') {
        return None;
    }
    let rest = &s[i..];
    if let Some(after) = rest.strip_prefix("<!--") {
        let end = after.find("-->").map_or(s.len(), |j| i + 4 + j + 3);
        return Some(Tag { start: i, end, name: String::new(), kind: Kind::Comment });
    }
    if rest.starts_with("<!") || rest.starts_with("<?") {
        let end = rest.find('>').map_or(s.len(), |j| i + j + 1);
        return Some(Tag { start: i, end, name: String::new(), kind: Kind::Decl });
    }
    let closing = rest.starts_with("</");
    let from = i + 1 + closing as usize;
    let name: String = s[from..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == ':').collect();
    if !name.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    // The end of the tag; a `>` inside a quoted value does not end it
    let mut j = from + name.len();
    let mut quote: Option<u8> = None;
    let mut found = false;
    while j < b.len() {
        match (quote, b[j]) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, b'"') | (None, b'\'') => quote = Some(b[j]),
            (None, b'>') => {
                found = true;
                break;
            }
            _ => {}
        }
        j += 1;
    }
    if !found {
        // A quote that never closes: the first `>` ends the tag
        j = s[from..].find('>').map_or(s.len().saturating_sub(1), |k| from + k);
    }
    let end = (j + 1).min(s.len());
    let kind = if closing {
        Kind::Close
    } else if s[..end].ends_with("/>") {
        Kind::SelfClose
    } else {
        Kind::Open
    };
    Some(Tag { start: i, end, name: name.to_ascii_lowercase(), kind })
}

/// The next tag (or comment) at or after `from`
fn find_tag(s: &str, from: usize) -> Option<Tag> {
    let mut i = from;
    while i < s.len() {
        let j = i + s[i..].find('<')?;
        if let Some(t) = tag_at(s, j) {
            return Some(t);
        }
        i = j + 1;
    }
    None
}

/// The end of an element whose content is text: after its closing tag
fn raw_end(s: &str, open: &Tag) -> usize {
    let low = s[open.end..].to_ascii_lowercase();
    match low.find(&format!("</{}", open.name)) {
        Some(j) => {
            let at = open.end + j;
            s[at..].find('>').map_or(s.len(), |k| at + k + 1)
        }
        None => s.len(),
    }
}

/// The end of the element that `open` starts: after its closing tag. A `p` without a closing tag
/// ends where the next block starts, an element that is never closed ends at the end of the text.
fn element_end(s: &str, open: &Tag) -> usize {
    let name = open.name.as_str();
    if open.kind == Kind::SelfClose || VOID.contains(&name) {
        return open.end;
    }
    if RAW.contains(&name) {
        return raw_end(s, open);
    }
    let mut depth = 1usize;
    let mut i = open.end;
    while let Some(t) = find_tag(s, i) {
        match t.kind {
            Kind::Comment | Kind::Decl => i = t.end,
            Kind::Open | Kind::SelfClose => {
                if t.kind == Kind::Open && RAW.contains(&t.name.as_str()) {
                    i = raw_end(s, &t);
                    continue;
                }
                if name == "p" && t.kind == Kind::Open && is_block(&t.name) {
                    return t.start;
                }
                if t.name == name && t.kind == Kind::Open {
                    depth += 1;
                }
                i = t.end;
            }
            Kind::Close => {
                if t.name == name {
                    depth -= 1;
                    if depth == 0 {
                        return t.end;
                    }
                } else if name == "p" && is_block(&t.name) {
                    return t.start;
                }
                i = t.end;
            }
        }
    }
    s.len()
}

// ---------------------------------------------------------------------------------------------
// Cutting a page into units
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
enum UKind {
    Leaf,
    Loose,
    Opaque,
    /// A `div` that holds columns or a gallery: the table of the model
    Columns,
}

struct RawUnit {
    kind: UKind,
    name: String,
    a: usize,
    b: usize,
}

/// The units of the body text, in order. What lies between them is glue.
fn scan(s: &str) -> Vec<RawUnit> {
    let mut out: Vec<RawUnit> = Vec::new();
    let mut i = 0usize;
    // The run of loose text and inline marks: (start, end of the last thing in it)
    let mut run: Option<(usize, usize)> = None;
    let flush = |out: &mut Vec<RawUnit>, run: &mut Option<(usize, usize)>| {
        if let Some((a, b)) = run.take() {
            out.push(RawUnit { kind: UKind::Loose, name: String::new(), a, b });
        }
    };
    while i < s.len() {
        let t = find_tag(s, i);
        let text_end = t.as_ref().map_or(s.len(), |t| t.start);
        if text_end > i {
            let seg = &s[i..text_end];
            if let Some(off) = seg.find(|c: char| !c.is_whitespace()) {
                run = Some((run.map_or(i + off, |r| r.0), i + seg.trim_end().len()));
            }
        }
        let Some(t) = t else { break };
        i = t.end;
        if matches!(t.kind, Kind::Comment | Kind::Decl) {
            continue;
        }
        let name = t.name.as_str();
        if !is_block(name) {
            // An inline tag goes on with the loose run (a raw text element such as `title` is skipped)
            if t.kind == Kind::Open && RAW.contains(&name) {
                i = raw_end(s, &t);
                continue;
            }
            run = Some((run.map_or(t.start, |r| r.0), t.end));
            continue;
        }
        flush(&mut out, &mut run);
        if t.kind == Kind::Close {
            continue;
        }
        if LEAF.contains(&name) {
            let e = element_end(s, &t);
            out.push(RawUnit { kind: UKind::Leaf, name: t.name.clone(), a: t.start, b: e });
            i = e;
        } else if t.kind == Kind::Open && matches!(name, "div" | "section") && is_columns_tag(&s[t.start..t.end]) {
            let e = element_end(s, &t);
            out.push(RawUnit { kind: UKind::Columns, name: t.name.clone(), a: t.start, b: e });
            i = e;
        } else if OPAQUE_EL.contains(&name) {
            let e = element_end(s, &t);
            out.push(RawUnit { kind: UKind::Opaque, name: t.name.clone(), a: t.start, b: e });
            i = e;
        } else if SKIPPED.contains(&name) {
            i = element_end(s, &t);
        }
        // A container or a stray part: the tag is glue
    }
    flush(&mut out, &mut run);
    out
}

/// Whether the opening tag has a class that marks columns or a gallery (`columns`, `columns-3`,
/// `cols`, `gallery`)
fn is_columns_tag(open: &str) -> bool {
    let Some(class) = crate::html::attr_of(open, "class") else { return false };
    class.split_whitespace().any(|c| matches!(c, "columns" | "cols" | "gallery") || c.starts_with("columns-"))
}

// ---------------------------------------------------------------------------------------------
// A small tree for one unit
// ---------------------------------------------------------------------------------------------

pub(crate) enum Node {
    Text(String),
    El(El),
}

pub(crate) struct El {
    pub name: String,
    pub open: String,
    pub kids: Vec<Node>,
}

/// Elements inside each other beyond this are not opened: what they hold goes into the deepest one.
/// The tree is read and dropped by functions that call themselves, and the stack of the main
/// thread is 1 MB on Windows
const MAX_OPEN: usize = 200;

pub(crate) fn parse_nodes(s: &str) -> Vec<Node> {
    // Opened beyond `MAX_OPEN` and not closed yet
    let mut over = 0usize;
    let mut stack: Vec<El> = vec![El { name: String::new(), open: String::new(), kids: Vec::new() }];
    fn pop(stack: &mut Vec<El>) {
        if stack.len() > 1 {
            let e = stack.pop().unwrap();
            stack.last_mut().unwrap().kids.push(Node::El(e));
        }
    }
    /// Pops through the nearest open element called `name` that lies above every one of `stop`
    fn pop_to(stack: &mut Vec<El>, name: &str, stop: &[&str]) {
        for k in (1..stack.len()).rev() {
            let n = stack[k].name.as_str();
            if n == name {
                while stack.len() > k {
                    pop(stack);
                }
                return;
            }
            if stop.contains(&n) {
                return;
            }
        }
    }
    let mut i = 0usize;
    while i < s.len() {
        let t = find_tag(s, i);
        let end = t.as_ref().map_or(s.len(), |t| t.start);
        if end > i {
            stack.last_mut().unwrap().kids.push(Node::Text(s[i..end].to_string()));
        }
        let Some(t) = t else { break };
        i = t.end;
        let name = t.name.as_str();
        match t.kind {
            Kind::Comment | Kind::Decl => {}
            Kind::Open | Kind::SelfClose => {
                if RAW.contains(&name) {
                    if t.kind == Kind::Open {
                        i = raw_end(s, &t);
                    }
                    continue;
                }
                if SKIPPED.contains(&name) {
                    i = element_end(s, &t);
                    continue;
                }
                // The end tags that HTML lets a page leave out
                let bounds = ["li", "td", "th", "blockquote", "div", "table", "ul", "ol"];
                // Pictures, formulas and films stand in a sentence
                let inline = matches!(name, "math" | "svg" | "picture" | "iframe" | "video" | "audio" | "object" | "canvas" | "embed" | "map");
                if is_block(name) && !inline {
                    pop_to(&mut stack, "p", &bounds);
                }
                match name {
                    "li" => pop_to(&mut stack, "li", &["ul", "ol", "table"]),
                    "td" | "th" => {
                        pop_to(&mut stack, "td", &["tr", "table"]);
                        pop_to(&mut stack, "th", &["tr", "table"]);
                    }
                    "tr" => {
                        pop_to(&mut stack, "td", &["tr", "table"]);
                        pop_to(&mut stack, "th", &["tr", "table"]);
                        pop_to(&mut stack, "tr", &["table"]);
                    }
                    _ => {}
                }
                let el = El { name: t.name.clone(), open: s[t.start..t.end].to_string(), kids: Vec::new() };
                if t.kind == Kind::SelfClose || VOID.contains(&name) {
                    stack.last_mut().unwrap().kids.push(Node::El(el));
                } else if stack.len() > MAX_OPEN {
                    over += 1;
                } else {
                    stack.push(el);
                }
            }
            Kind::Close if over > 0 => over -= 1,
            Kind::Close => {
                if let Some(k) = (1..stack.len()).rev().find(|&k| stack[k].name == name) {
                    while stack.len() > k {
                        pop(&mut stack);
                    }
                }
            }
        }
    }
    while stack.len() > 1 {
        pop(&mut stack);
    }
    stack.pop().map(|r| r.kids).unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------
// Entities and text
// ---------------------------------------------------------------------------------------------

const NAMED: &[(&str, &str)] = &[
    ("amp", "&"),
    ("lt", "<"),
    ("gt", ">"),
    ("quot", "\""),
    ("apos", "'"),
    ("nbsp", "\u{a0}"),
    ("copy", "©"),
    ("reg", "®"),
    ("hellip", "…"),
    ("mdash", "—"),
    ("ndash", "–"),
    ("laquo", "«"),
    ("raquo", "»"),
    ("yen", "¥"),
    ("times", "×"),
    ("middot", "·"),
    ("bull", "•"),
    ("lsquo", "‘"),
    ("rsquo", "’"),
    ("ldquo", "“"),
    ("rdquo", "”"),
    ("deg", "°"),
    ("plusmn", "±"),
    ("divide", "÷"),
    ("euro", "€"),
    ("pound", "£"),
    ("cent", "¢"),
    ("sect", "§"),
    ("para", "¶"),
    ("larr", "←"),
    ("rarr", "→"),
    ("uarr", "↑"),
    ("darr", "↓"),
    ("trade", "™"),
];

pub(crate) fn decode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let semi = rest.find(';').filter(|j| *j <= 32);
        let rep = semi.and_then(|j| {
            let ent = &rest[1..j];
            let named = NAMED.iter().find(|(n, _)| *n == ent).map(|(_, v)| v.to_string());
            named.or_else(|| {
                ent.strip_prefix("#x")
                    .or_else(|| ent.strip_prefix("#X"))
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse().ok()))
                    .and_then(char::from_u32)
                    .map(|c| c.to_string())
            })
        });
        match (rep, semi) {
            (Some(r), Some(j)) => {
                out.push_str(&r);
                rest = &rest[j + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Whether `s` starts with an entity that [`decode`] does not know (it is kept as written)
fn unknown_entity_at(s: &str) -> bool {
    let Some(rest) = s.strip_prefix('&') else { return false };
    let Some(j) = rest.find(';') else { return false };
    let name = &rest[..j];
    (2..=31).contains(&j) && name.chars().all(|c| c.is_ascii_alphanumeric()) && name.starts_with(|c: char| c.is_ascii_alphabetic()) && !NAMED.iter().any(|(n, _)| *n == name)
}

fn escape_text(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    for (i, c) in t.char_indices() {
        match c {
            '&' if unknown_entity_at(&t[i..]) => out.push('&'),
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            c => out.push(c),
        }
    }
    out
}

fn escape_attr(t: &str) -> String {
    t.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;")
}

pub(crate) fn attr(el: &El, key: &str) -> Option<String> {
    crate::html::attr_of(&el.open, key).map(|v| decode(&v))
}

// ---------------------------------------------------------------------------------------------
// Reading a unit into blocks
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Default, PartialEq)]
struct Fmt {
    bold: bool,
    italic: bool,
    under: bool,
    strike: bool,
    mono: bool,
    sup: bool,
    sub: bool,
    link: Option<String>,
}

fn char_format(f: &Fmt) -> CharFormat {
    CharFormat {
        bold: f.bold,
        italic: f.italic,
        underline: f.under,
        strike: f.strike,
        superscript: f.sup,
        subscript: f.sub,
        link: f.link.clone(),
        style_id: f.mono.then(|| MONO.to_string()),
        ..Default::default()
    }
}

struct Conv {
    blocks: Vec<Block>,
    runs: Vec<Run>,
    style: ParaStyle,
    list: ListKind,
    depth: u8,
}

impl Conv {
    fn new() -> Conv {
        Conv { blocks: Vec::new(), runs: Vec::new(), style: ParaStyle::Body, list: ListKind::None, depth: 0 }
    }

    fn push_run(&mut self, text: &str, f: &Fmt) {
        if text.is_empty() {
            return;
        }
        let fmt = char_format(f);
        if let Some(l) = self.runs.last_mut() {
            if l.fmt == fmt && l.size_pt.is_none() {
                l.text.push_str(text);
                return;
            }
        }
        self.runs.push(Run { text: text.to_string(), size_pt: None, font: None, fmt });
    }

    /// Text of the page: the entities are read, and the white space is one space
    fn text(&mut self, raw: &str, f: &Fmt) {
        let decoded = decode(raw);
        let mut out = String::with_capacity(decoded.len());
        let before = self.runs.last().and_then(|r| r.text.chars().next_back());
        let mut space = before.is_none_or(|c| c == ' ' || c == '\n');
        for c in decoded.chars() {
            if matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}') {
                if !space {
                    out.push(' ');
                    space = true;
                }
            } else {
                out.push(c);
                space = false;
            }
        }
        self.push_run(&out, f);
    }

    fn flush(&mut self) {
        let mut runs = std::mem::take(&mut self.runs);
        if let Some(f) = runs.first_mut() {
            f.text = f.text.trim_start_matches([' ', '\n']).to_string();
        }
        if let Some(l) = runs.last_mut() {
            l.text = l.text.trim_end_matches([' ', '\n']).to_string();
        }
        runs.retain(|r| !r.text.is_empty());
        if runs.is_empty() {
            return;
        }
        self.blocks.push(Block::Para(Paragraph {
            style: self.style,
            list: self.list,
            indent: self.depth.saturating_sub(1),
            line_spacing: 1.0,
            runs,
            ..Default::default()
        }));
    }

    fn flow(&mut self, nodes: &[Node], f: &Fmt) {
        for n in nodes {
            match n {
                Node::Text(t) => self.text(t, f),
                Node::El(e) => self.element(e, f),
            }
        }
    }

    fn element(&mut self, e: &El, f: &Fmt) {
        let name = e.name.as_str();
        let with = |g: &dyn Fn(&mut Fmt)| {
            let mut x = f.clone();
            g(&mut x);
            x
        };
        match name {
            "br" => self.push_run("\n", f),
            "img" => {
                self.flush();
                let src = attr(e, "src").unwrap_or_default();
                if !src.is_empty() {
                    self.blocks.push(Block::Para(crate::md_doc::image_para(&src, &attr(e, "alt").unwrap_or_default())));
                }
            }
            "hr" => {
                self.flush();
                self.blocks.push(Block::Para(crate::md_doc::rule_paragraph()));
            }
            "b" | "strong" => self.flow(&e.kids, &with(&|x| x.bold = true)),
            "i" | "em" | "cite" | "dfn" | "var" => self.flow(&e.kids, &with(&|x| x.italic = true)),
            "u" | "ins" => self.flow(&e.kids, &with(&|x| x.under = true)),
            "s" | "strike" | "del" => self.flow(&e.kids, &with(&|x| x.strike = true)),
            "code" | "kbd" | "samp" | "tt" => self.flow(&e.kids, &with(&|x| x.mono = true)),
            "sup" => self.flow(&e.kids, &with(&|x| x.sup = true)),
            "sub" => self.flow(&e.kids, &with(&|x| x.sub = true)),
            "a" => {
                let href = attr(e, "href").filter(|h| !h.is_empty());
                self.flow(&e.kids, &with(&|x| x.link = href.clone().or(x.link.clone())));
            }
            "ruby" => {
                let mut base = String::new();
                let mut reading = String::new();
                for k in &e.kids {
                    match k {
                        Node::Text(t) => base.push_str(&decode(t)),
                        Node::El(c) if c.name == "rt" => reading.push_str(&decode(&plain_text(&c.kids))),
                        Node::El(c) if c.name == "rp" => {}
                        Node::El(c) => base.push_str(&decode(&plain_text(&c.kids))),
                    }
                }
                let base = base.split_whitespace().collect::<Vec<_>>().join(" ");
                if !base.is_empty() {
                    let mut fmt = char_format(f);
                    fmt.ruby = (!reading.trim().is_empty()).then(|| reading.trim().to_string());
                    self.runs.push(Run { text: base, size_pt: None, font: None, fmt });
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush();
                let old = self.style;
                self.style = ParaStyle::Heading(name[1..].parse().unwrap_or(1));
                self.flow(&e.kids, f);
                self.flush();
                self.style = old;
            }
            "blockquote" => {
                self.flush();
                let old = self.style;
                self.style = ParaStyle::Quote;
                self.flow(&e.kids, f);
                self.flush();
                self.style = old;
            }
            "pre" => {
                self.flush();
                self.pre(e);
            }
            "ul" | "ol" => {
                self.flush();
                let old = (self.list, self.depth);
                self.depth = (self.depth + 1).min(MAX_DEPTH);
                self.list = if name == "ol" { ListKind::Number } else { ListKind::Bullet };
                self.flow(&e.kids, f);
                self.flush();
                (self.list, self.depth) = old;
            }
            "table" => {
                self.flush();
                if let Some(t) = table(e) {
                    self.blocks.push(Block::Table(t));
                }
            }
            n if is_block(n) => {
                self.flush();
                self.flow(&e.kids, f);
                self.flush();
            }
            // An inline element that the editor does not model (`span`, `font`, ...): its text stays
            _ => self.flow(&e.kids, f),
        }
    }

    fn pre(&mut self, e: &El) {
        let mut text = decode(&plain_text(&e.kids));
        if text.starts_with('\n') {
            text.remove(0);
        } else if text.starts_with("\r\n") {
            text.drain(..2);
        }
        if text.ends_with('\n') {
            text.pop();
        }
        for line in text.split('\n') {
            let line = line.trim_end_matches('\r');
            let runs = if line.is_empty() { Vec::new() } else { vec![Run { text: line.to_string(), size_pt: None, font: None, fmt: CharFormat::default() }] };
            self.blocks.push(Block::Para(Paragraph { style_id: Some(CODE.to_string()), line_spacing: 1.0, runs, ..Default::default() }));
        }
    }
}

/// The text under some nodes as it is written (entities not read), with `br` as a line end
pub(crate) fn plain_text(nodes: &[Node]) -> String {
    let mut out = String::new();
    for n in nodes {
        match n {
            Node::Text(t) => out.push_str(t),
            Node::El(e) if e.name == "br" => out.push('\n'),
            Node::El(e) => out.push_str(&plain_text(&e.kids)),
        }
    }
    out
}

fn table(t: &El) -> Option<Table> {
    fn rows<'a>(kids: &'a [Node], out: &mut Vec<&'a El>) {
        for k in kids {
            if let Node::El(e) = k {
                match e.name.as_str() {
                    "tr" => out.push(e),
                    "thead" | "tbody" | "tfoot" => rows(&e.kids, out),
                    _ => {}
                }
            }
        }
    }
    let mut trs = Vec::new();
    rows(&t.kids, &mut trs);
    let mut out = Table::default();
    let mut header = false;
    for (ri, tr) in trs.iter().enumerate() {
        let mut row = Vec::new();
        let mut all_th = true;
        for k in &tr.kids {
            let Node::El(c) = k else { continue };
            if c.name != "td" && c.name != "th" {
                continue;
            }
            all_th &= c.name == "th";
            let mut conv = Conv::new();
            conv.flow(&c.kids, &Fmt::default());
            conv.flush();
            let mut paragraphs: Vec<Paragraph> = conv.blocks.into_iter().filter_map(|b| if let Block::Para(p) = b { Some(p) } else { None }).collect();
            if paragraphs.is_empty() {
                paragraphs.push(Paragraph { line_spacing: 1.0, ..Default::default() });
            }
            let span = attr(c, "colspan").and_then(|v| v.trim().parse::<u8>().ok()).unwrap_or(1).max(1);
            row.push(Cellbox { paragraphs, col_span: span, ..Default::default() });
        }
        if row.is_empty() {
            continue;
        }
        if ri == 0 {
            header = all_th;
        }
        out.rows.push(row);
    }
    if out.rows.is_empty() {
        return None;
    }
    out.header_row = header;
    Some(out)
}

/// The placeholder paragraph of an element that is kept as it is
fn placeholder(src: &str, name: &str, kids: &[Node], open: &El) -> Paragraph {
    let label = match name {
        "iframe" => {
            let url = attr(open, "src").unwrap_or_default();
            format!("[iframe] {} {}", service_of(&url), url).trim_end().to_string()
        }
        _ => {
            let t = decode(&plain_text(kids)).split_whitespace().collect::<Vec<_>>().join(" ");
            let t: String = t.chars().take(60).collect();
            format!("[{name}] {t}").trim_end().to_string()
        }
    };
    Paragraph {
        style_id: Some(OPAQUE.to_string()),
        raw_adoc: Some(src.to_string()),
        line_spacing: 1.0,
        runs: vec![Run { text: label, size_pt: None, font: None, fmt: CharFormat::default() }],
        ..Default::default()
    }
}

/// The name of the service an embedded address belongs to
pub fn service_of(url: &str) -> String {
    let host = url.split("://").nth(1).unwrap_or(url).split(['/', '?', '#']).next().unwrap_or("").to_ascii_lowercase();
    let host = host.trim_start_matches("www.");
    let name = match host {
        h if h.ends_with("youtube.com") || h.ends_with("youtube-nocookie.com") || h == "youtu.be" => "YouTube",
        h if h.ends_with("vimeo.com") => "Vimeo",
        h if h.ends_with("google.com") && url.contains("/maps") => "Google Maps",
        h if h.ends_with("openstreetmap.org") => "OpenStreetMap",
        "" => "",
        h => h,
    };
    name.to_string()
}

fn unit_blocks(kind: UKind, src: &str) -> Vec<Block> {
    let nodes = parse_nodes(src);
    if kind == UKind::Opaque {
        if let Some(Node::El(e)) = nodes.iter().find(|n| matches!(n, Node::El(_))) {
            return vec![Block::Para(placeholder(src, &e.name, &e.kids, e))];
        }
        return Vec::new();
    }
    if kind == UKind::Columns {
        return nodes.iter().find_map(|n| if let Node::El(e) = n { columns_table(e) } else { None }).map(|t| vec![Block::Table(t)]).unwrap_or_default();
    }
    let mut c = Conv::new();
    c.flow(&nodes, &Fmt::default());
    c.flush();
    c.blocks
}

/// The table that stands for a `div` of columns: one row, one cell for each element inside
fn columns_table(root: &El) -> Option<Table> {
    let mut opens = vec![root.open.clone()];
    let mut row = Vec::new();
    for k in &root.kids {
        let Node::El(c) = k else { continue };
        let mut conv = Conv::new();
        conv.element(c, &Fmt::default());
        conv.flush();
        let mut paragraphs: Vec<Paragraph> = conv.blocks.into_iter().filter_map(|b| if let Block::Para(p) = b { Some(p) } else { None }).collect();
        if paragraphs.is_empty() {
            paragraphs.push(Paragraph { line_spacing: 1.0, ..Default::default() });
        }
        // A picture or a text mark stands in a `div` of its own when it is written again
        opens.push(if VOID.contains(&c.name.as_str()) || !is_block(&c.name) { "<div>".to_string() } else { c.open.clone() });
        row.push(Cellbox { paragraphs, ..Default::default() });
    }
    if row.is_empty() {
        return None;
    }
    Some(Table { rows: vec![row], html_div: Some(opens), ..Default::default() })
}

/// A table of columns or of a gallery that the editor makes: `kind` is the class (`columns-2`,
/// `columns-3` or `gallery`)
pub fn columns_block(cells: usize, class: &str) -> Block {
    let mut opens = vec![format!("<div class=\"{class}\">")];
    let mut row = Vec::new();
    for _ in 0..cells {
        opens.push("<div>".to_string());
        row.push(Cellbox { paragraphs: vec![Paragraph { line_spacing: 1.0, ..Default::default() }], ..Default::default() });
    }
    Block::Table(Table { rows: vec![row], html_div: Some(opens), ..Default::default() })
}

/// The address an embedded video or map is written with: a YouTube page address is the address
/// of its player. None when the text is not an `http` or `https` address.
pub fn embed_address(text: &str) -> Option<String> {
    let t = text.trim();
    if !(t.starts_with("https://") || t.starts_with("http://")) || t.contains(char::is_whitespace) {
        return None;
    }
    let rest = t.split("://").nth(1).unwrap_or("");
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.trim_start_matches("www.");
    let id = |s: &str| s.split(['&', '?', '#', '/']).next().unwrap_or("").to_string();
    if host == "youtu.be" && !path.is_empty() {
        return Some(format!("https://www.youtube.com/embed/{}", id(path)));
    }
    if host.ends_with("youtube.com") && path.starts_with("watch") {
        let v = path.split(['?', '&']).find_map(|kv| kv.strip_prefix("v="))?;
        return Some(format!("https://www.youtube.com/embed/{}", id(v)));
    }
    Some(t.to_string())
}

/// The paragraph that stands for an embedded element (`iframe`) with this address
pub fn embed_paragraph(url: &str) -> Paragraph {
    let src = format!("<iframe src=\"{}\" width=\"560\" height=\"315\" allowfullscreen></iframe>", escape_attr(url));
    let nodes = parse_nodes(&src);
    match nodes.first() {
        Some(Node::El(e)) => placeholder(&src, &e.name, &e.kids, e),
        _ => Paragraph::default(),
    }
}

// ---------------------------------------------------------------------------------------------
// Reading a page
// ---------------------------------------------------------------------------------------------

/// Where the body text starts and ends: (end of the head, start of the tail)
fn body_span(src: &str) -> (usize, usize) {
    let mut i = 0usize;
    let mut start = None;
    while let Some(t) = find_tag(src, i) {
        i = t.end;
        if t.kind == Kind::Open && t.name == "body" {
            start = Some(t.end);
            break;
        }
        if t.kind == Kind::Open && RAW.contains(&t.name.as_str()) {
            i = raw_end(src, &t);
        }
        if t.kind == Kind::Close && t.name == "head" {
            start = Some(t.end);
            break;
        }
    }
    let a = start.unwrap_or(0);
    let low = src[a..].to_ascii_lowercase();
    let b = low.rfind("</body").map_or(src.len(), |j| a + j);
    (a, b)
}

/// The title of the page (the text of `title`)
fn page_title(head: &str) -> String {
    let low = head.to_ascii_lowercase();
    let Some(a) = low.find("<title") else { return String::new() };
    let Some(open_end) = head[a..].find('>').map(|j| a + j + 1) else { return String::new() };
    let Some(b) = low[open_end..].find("</title").map(|j| open_end + j) else { return String::new() };
    decode(head[open_end..b].trim()).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A page as a document. The text of the file is kept (see the module text), so the page is
/// written back as it was where nothing was changed.
pub fn read(src: &str) -> Document {
    let (a, b) = body_span(src);
    let head = &src[..a];
    let body = &src[a..b];
    let tail = &src[b..];
    let mut doc = Document::default();
    doc.props.title = page_title(head);
    let units = scan(body);
    let mut blocks: Vec<Block> = Vec::new();
    let mut segs: Vec<Seg> = Vec::new();
    let mut glue: Vec<String> = Vec::new();
    let mut opens: Vec<Option<(String, String)>> = Vec::new();
    let mut at = 0usize;
    let mut pending = String::new();
    for u in &units {
        let text = &body[u.a..u.b];
        let made = unit_blocks(u.kind, text);
        if made.is_empty() {
            // It shows nothing: it stays where it is, as glue
            continue;
        }
        pending.push_str(&body[at..u.a]);
        at = u.b;
        glue.push(std::mem::take(&mut pending));
        segs.push(Seg { first: blocks.len(), count: made.len(), text: text.to_string(), defs: String::new(), fine: None, after: String::new(), after_defs: String::new() });
        let open = matches!(u.kind, UKind::Leaf | UKind::Columns).then(|| {
            let t = tag_at(text, 0).map(|t| text[..t.end].to_string()).unwrap_or_default();
            (u.name.clone(), t)
        });
        opens.push(open);
        blocks.extend(made);
    }
    glue.push(format!("{pending}{}", &body[at..]));
    let hashes = crate::keep::hashes(&blocks);
    let crlf = src.contains("\r\n");
    let sk = SourceKeep { head: String::new(), head_hash: 0, lead: 0, segs, hashes, crlf, from: None, before: None, notes: Vec::new(), dialect: None };
    // The editor needs a paragraph to stand in
    if blocks.is_empty() {
        blocks.push(Block::Para(Paragraph { line_spacing: 1.0, ..Default::default() }));
    }
    doc.blocks = blocks;
    doc.html_keep = Some(Arc::new(HtmlKeep { head: head.to_string(), tail: tail.to_string(), sk, glue, opens }));
    doc
}

/// Takes the hashes of the blocks again, after the document was changed on opening (pictures were
/// filled in from their files): the blocks as they are now count as unchanged.
pub fn seal(doc: &mut Document) {
    let blocks = std::mem::take(&mut doc.blocks);
    if let Some(k) = doc.html_keep.as_mut() {
        Arc::make_mut(k).sk.reseal(&blocks);
    }
    doc.blocks = blocks;
}

// ---------------------------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------------------------

#[derive(Clone, PartialEq)]
enum Mark {
    Link(String),
    Bold,
    Italic,
    Under,
    Strike,
    Code,
    Sup,
    Sub,
}

fn marks_of(r: &Run) -> Vec<Mark> {
    let mut m = Vec::new();
    if let Some(l) = &r.fmt.link {
        m.push(Mark::Link(l.clone()));
    }
    if r.fmt.bold {
        m.push(Mark::Bold);
    }
    if r.fmt.italic {
        m.push(Mark::Italic);
    }
    if r.fmt.underline {
        m.push(Mark::Under);
    }
    if r.fmt.strike {
        m.push(Mark::Strike);
    }
    if r.fmt.style_id.as_deref() == Some(MONO) {
        m.push(Mark::Code);
    }
    if r.fmt.superscript {
        m.push(Mark::Sup);
    }
    if r.fmt.subscript {
        m.push(Mark::Sub);
    }
    m
}

fn open_tag(m: &Mark) -> String {
    match m {
        Mark::Link(h) => format!("<a href=\"{}\">", escape_attr(h)),
        Mark::Bold => "<strong>".into(),
        Mark::Italic => "<em>".into(),
        Mark::Under => "<u>".into(),
        Mark::Strike => "<s>".into(),
        Mark::Code => "<code>".into(),
        Mark::Sup => "<sup>".into(),
        Mark::Sub => "<sub>".into(),
    }
}

fn close_tag(m: &Mark) -> &'static str {
    match m {
        Mark::Link(_) => "</a>",
        Mark::Bold => "</strong>",
        Mark::Italic => "</em>",
        Mark::Under => "</u>",
        Mark::Strike => "</s>",
        Mark::Code => "</code>",
        Mark::Sup => "</sup>",
        Mark::Sub => "</sub>",
    }
}

/// The text of some runs with the tags of their marks. A mark that neighbours share is opened once.
fn inline(runs: &[Run]) -> String {
    let mut out = String::new();
    let mut open: Vec<Mark> = Vec::new();
    for r in runs {
        if r.text.is_empty() {
            continue;
        }
        let want = marks_of(r);
        let keep = open.iter().zip(&want).take_while(|(a, b)| a == b).count();
        while open.len() > keep {
            out.push_str(close_tag(&open.pop().unwrap()));
        }
        for m in &want[keep..] {
            out.push_str(&open_tag(m));
            open.push(m.clone());
        }
        let body = escape_text(&r.text).replace('\n', "<br>");
        match &r.fmt.ruby {
            Some(rt) => out.push_str(&format!("<ruby>{body}<rt>{}</rt></ruby>", escape_text(rt))),
            None => out.push_str(&body),
        }
    }
    while let Some(m) = open.pop() {
        out.push_str(close_tag(&m));
    }
    out
}

fn has_text(p: &Paragraph) -> bool {
    p.runs.iter().any(|r| !r.text.is_empty())
}

fn image_alt(raw: &str) -> String {
    let Some(rest) = raw.trim().strip_prefix("image::") else { return String::new() };
    let Some(open) = rest.find('[') else { return String::new() };
    rest[open + 1..].strip_suffix(']').unwrap_or("").to_string()
}

fn image_tags(p: &Paragraph) -> String {
    let alt = p.raw_adoc.as_deref().map(image_alt).unwrap_or_default();
    p.images_new
        .iter()
        .chain(p.images.iter())
        .filter_map(|im| im.src.as_ref())
        .map(|src| format!("<img src=\"{}\" alt=\"{}\">", escape_attr(src), escape_attr(&alt)))
        .collect()
}

struct Gen<'a> {
    lost: &'a mut Vec<String>,
}

/// One written element: its tag name and its text
type Piece = (String, String);

impl Gen<'_> {
    fn lose(&mut self, what: &str) {
        if !self.lost.iter().any(|l| l == what) {
            self.lost.push(what.to_string());
        }
    }

    fn blocks(&mut self, blocks: &[Block]) -> Vec<Piece> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < blocks.len() {
            match &blocks[i] {
                Block::Table(t) => {
                    if let Some(s) = self.table(t) {
                        out.push(("table".to_string(), s));
                    }
                    i += 1;
                }
                Block::Para(p) => i = self.para(blocks, i, p, &mut out),
            }
        }
        out
    }

    /// The `div` of columns or of a gallery: a `div` for each cell
    fn columns(&mut self, t: &Table, opens: &[String]) -> String {
        let outer = opens.first().cloned().unwrap_or_else(|| "<div class=\"columns\">".to_string());
        let mut s = outer;
        for (c, cell) in t.rows.iter().flatten().enumerate() {
            let open = opens.get(c + 1).cloned().unwrap_or_else(|| "<div>".to_string());
            let name: String = open.trim_start_matches('<').chars().take_while(|ch| ch.is_ascii_alphanumeric()).collect();
            let blocks: Vec<Block> = cell.paragraphs.iter().cloned().map(Block::Para).collect();
            let inner: Vec<String> = self.blocks(&blocks).into_iter().map(|(_, h)| h).collect();
            s.push_str(&format!("\n{open}{}</{name}>", if inner.is_empty() { String::new() } else { format!("\n{}\n", inner.join("\n")) }));
        }
        s.push_str("\n</div>");
        s
    }

    fn para(&mut self, blocks: &[Block], i: usize, p: &Paragraph, out: &mut Vec<Piece>) -> usize {
        let sid = p.style_id.as_deref().unwrap_or("");
        if sid == OPAQUE {
            if let Some(raw) = &p.raw_adoc {
                out.push(("#opaque".to_string(), raw.clone()));
            }
            return i + 1;
        }
        if sid == RULE {
            out.push(("hr".to_string(), "<hr>".to_string()));
            return i + 1;
        }
        if sid == "ブロックの区切り" || crate::adoc::is_mono_block(sid) {
            // The lines of a code block
            let mut lines = Vec::new();
            let mut j = i;
            while let Some(Block::Para(q)) = blocks.get(j) {
                let s = q.style_id.as_deref().unwrap_or("");
                if !(s == "ブロックの区切り" || crate::adoc::is_mono_block(s)) {
                    break;
                }
                if s != "ブロックの区切り" {
                    lines.push(q.runs.iter().map(|r| escape_text(&r.text)).collect::<String>());
                }
                j += 1;
            }
            out.push(("pre".to_string(), format!("<pre><code>{}</code></pre>", lines.join("\n"))));
            return j;
        }
        if p.style == ParaStyle::Quote {
            let mut parts = Vec::new();
            let mut j = i;
            while let Some(Block::Para(q)) = blocks.get(j) {
                if q.style != ParaStyle::Quote {
                    break;
                }
                if has_text(q) {
                    parts.push(format!("<p>{}</p>", inline(&q.runs)));
                }
                j += 1;
            }
            if !parts.is_empty() {
                // One paragraph stands in the quote on one line, as it is usually written
                let html = if parts.len() == 1 { format!("<blockquote>{}</blockquote>", parts[0]) } else { format!("<blockquote>\n{}\n</blockquote>", parts.join("\n")) };
                out.push(("blockquote".to_string(), html));
            }
            return j;
        }
        if p.list != ListKind::None {
            let mut items: Vec<(usize, ListKind, String)> = Vec::new();
            let mut j = i;
            while let Some(Block::Para(q)) = blocks.get(j) {
                if q.list == ListKind::None || q.style_id.as_deref().is_some_and(|s| s == OPAQUE || s == RULE) {
                    break;
                }
                items.push((q.indent as usize + 1, q.list, inline(&q.runs)));
                j += 1;
            }
            let name = if p.list == ListKind::Number { "ol" } else { "ul" };
            out.push((name.to_string(), list_html(&items)));
            return j;
        }
        let text = inline(&p.runs);
        let images = image_tags(p);
        match p.style {
            ParaStyle::Heading(n) => {
                if !text.is_empty() {
                    let n = n.clamp(1, 6);
                    out.push((format!("h{n}"), format!("<h{n}>{text}</h{n}>")));
                }
            }
            ParaStyle::Title => {
                if !text.is_empty() {
                    out.push(("h1".to_string(), format!("<h1>{text}</h1>")));
                }
            }
            ParaStyle::Toc(_) | ParaStyle::Tof => self.lose("目次"),
            _ => {
                if !text.is_empty() || !images.is_empty() {
                    out.push(("p".to_string(), format!("<p>{text}{images}</p>")));
                }
            }
        }
        i + 1
    }

    fn table(&mut self, t: &Table) -> Option<String> {
        if t.rows.is_empty() {
            return None;
        }
        if let Some(opens) = &t.html_div {
            return Some(self.columns(t, opens));
        }
        let mut s = String::from("<table>");
        let cell = |c: &Cellbox, tag: &str| {
            let paras: Vec<String> = c.paragraphs.iter().filter(|p| has_text(p) || !p.images_new.is_empty()).map(|p| format!("{}{}", inline(&p.runs), image_tags(p))).collect();
            let body = if paras.len() > 1 { paras.iter().map(|p| format!("<p>{p}</p>")).collect::<String>() } else { paras.concat() };
            let span = if c.col_span > 1 { format!(" colspan=\"{}\"", c.col_span) } else { String::new() };
            format!("<{tag}{span}>{body}</{tag}>")
        };
        for (ri, row) in t.rows.iter().enumerate() {
            let head = ri == 0 && t.header_row;
            if head {
                s.push_str("\n<thead>");
            } else if ri == usize::from(t.header_row) && t.header_row {
                s.push_str("\n<tbody>");
            }
            let cells: String = row.iter().map(|c| cell(c, if head { "th" } else { "td" })).collect();
            s.push_str(&format!("\n<tr>{cells}</tr>"));
            if head {
                s.push_str("\n</thead>");
            }
        }
        if t.header_row && t.rows.len() > 1 {
            s.push_str("\n</tbody>");
        }
        s.push_str("\n</table>");
        Some(s)
    }
}

fn list_html(items: &[(usize, ListKind, String)]) -> String {
    let tag = |k: ListKind| if k == ListKind::Number { "ol" } else { "ul" };
    let mut out = String::new();
    // The open lists: (kind, whether an item of it is open)
    let mut lis: Vec<(ListKind, bool)> = Vec::new();
    for (depth, kind, text) in items {
        let d = (*depth).min(lis.len() + 1).max(1);
        while lis.len() > d {
            let (k, li) = lis.pop().unwrap();
            if li {
                out.push_str("</li>");
            }
            out.push_str(&format!("\n</{}>", tag(k)));
        }
        if lis.len() == d {
            let (k, li) = *lis.last().unwrap();
            if li {
                out.push_str("</li>");
            }
            if k != *kind {
                out.push_str(&format!("\n</{}>\n<{}>", tag(k), tag(*kind)));
                *lis.last_mut().unwrap() = (*kind, false);
            } else {
                lis.last_mut().unwrap().1 = false;
            }
        } else {
            out.push_str(&format!("<{}>", tag(*kind)));
            lis.push((*kind, false));
        }
        out.push_str(&format!("\n<li>{text}"));
        lis.last_mut().unwrap().1 = true;
    }
    while let Some((k, li)) = lis.pop() {
        if li {
            out.push_str("</li>");
        }
        out.push_str(&format!("\n</{}>", tag(k)));
    }
    out
}

/// The same element as `piece`, with the opening tag the file had (its attributes) when the
/// element is still the same kind
fn with_old_open(piece: Piece, old: &(String, String)) -> Piece {
    let (name, html) = piece;
    let same = name == old.0 || (matches!(old.0.as_str(), "figcaption" | "address" | "summary") && name == "p");
    if !same || old.1.is_empty() || old.1.ends_with("/>") {
        return (name, html);
    }
    let own = format!("<{name}>");
    match html.strip_prefix(&own) {
        Some(rest) => {
            let rest = if old.0 != name { rest.strip_suffix("</p>").map_or(rest.to_string(), |r| format!("{r}</{}>", old.0)) } else { rest.to_string() };
            (old.0.clone(), format!("{}{rest}", old.1))
        }
        None => (name, html),
    }
}

fn notices(doc: &Document, lost: &mut Vec<String>) {
    let mut add = |what: &str| {
        if !lost.iter().any(|l| l == what) {
            lost.push(what.to_string());
        }
    };
    if !doc.header.paragraphs.is_empty() {
        add("ヘッダー");
    }
    if !doc.footer.paragraphs.is_empty() {
        add("フッター");
    }
    if doc.watermark.is_some() {
        add("透かし");
    }
    if doc.vertical {
        add("縦書き");
    }
    if !doc.shapes.is_empty() {
        add("図形");
    }
    if !doc.ink.is_empty() {
        add("手描きの線");
    }
    if doc.page.is_some_and(|p| p.columns > 1) {
        add("段組み");
    }
}

fn eol_of(crlf: bool) -> &'static str {
    if crlf {
        "\r\n"
    } else {
        "\n"
    }
}

/// The white space after the last line end of `s`, when it is only a blank
fn indent_of(s: &str) -> Option<&str> {
    let at = s.rfind('\n')?;
    let tail = &s[at + 1..];
    tail.chars().all(|c| c == ' ' || c == '\t').then_some(tail)
}

/// A document as the text of an HTML page. The second value lists what HTML cannot hold and was
/// left out. A document that was read from a page is written as the page was, where it did not
/// change.
pub fn write(doc: &Document) -> (String, Vec<String>) {
    let mut lost = Vec::new();
    notices(doc, &mut lost);
    let Some(k) = doc.html_keep.clone() else {
        // A document that did not come from a page: a new page
        let pieces = Gen { lost: &mut lost }.blocks(&doc.blocks);
        let body: Vec<String> = pieces.into_iter().map(|(_, h)| h).collect();
        let title = escape_text(&doc.props.title);
        let text = format!(
            "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<title>{title}</title>\n</head>\n<body>\n{}\n</body>\n</html>\n",
            body.join("\n")
        );
        return (text, lost);
    };
    let eol = eol_of(k.sk.crlf);
    let norm = |s: String| if k.sk.crlf { s.replace("\r\n", "\n").replace('\n', "\r\n") } else { s };
    let parts = k.sk.plan(&doc.blocks);
    let nseg = k.sk.segs.len();
    let mut out = k.head.clone();
    let mut next_old = 0usize;
    let mut indent = String::new();
    let seg_of = |p: &Part| match p {
        Part::Kept(s) | Part::Fine(s, _, _) | Part::Reflow(s, _) | Part::Lines(s, _, _) => Some(*s),
        Part::Gen(_, _) => None,
    };
    // Emits the text before the units `from..upto`, which are gone or replaced: a blank is dropped
    // (the unit that stands there has its own), except the first one when `keep_first`
    let emit_glue = |out: &mut String, indent: &mut String, from: usize, upto: usize, keep_first: bool| {
        for i in from..upto.min(k.glue.len()) {
            let g = &k.glue[i];
            if (i == from && keep_first) || g.chars().any(|c| !c.is_whitespace()) {
                out.push_str(g);
                if let Some(t) = indent_of(g) {
                    *indent = t.to_string();
                }
            }
        }
    };
    for (pi, part) in parts.iter().enumerate() {
        match part {
            Part::Kept(s) | Part::Fine(s, _, _) | Part::Lines(s, _, _) | Part::Reflow(s, _) => {
                emit_glue(&mut out, &mut indent, next_old, *s, false);
                emit_glue(&mut out, &mut indent, *s, *s + 1, true);
                next_old = *s + 1;
                let range = match part {
                    Part::Fine(_, f, t) | Part::Lines(_, f, t) => Some((*f, *t)),
                    Part::Reflow(_, j) => Some((*j, *j + 1)),
                    _ => None,
                };
                match range {
                    None => {
                        out.push_str(&k.sk.segs[*s].text);
                        out.push_str(&k.sk.segs[*s].after);
                    }
                    Some((f, t)) => {
                        let pieces = Gen { lost: &mut lost }.blocks(&doc.blocks[f..t]);
                        push_pieces(&mut out, pieces, k.opens.get(*s).and_then(|o| o.as_ref()), &indent, eol, &norm);
                    }
                }
            }
            Part::Gen(f, t) => {
                let x = parts[pi + 1..].iter().find_map(seg_of).unwrap_or(nseg);
                let replaced = x > next_old;
                if replaced {
                    emit_glue(&mut out, &mut indent, next_old, x, true);
                    next_old = x;
                }
                let pieces = Gen { lost: &mut lost }.blocks(&doc.blocks[*f..*t]);
                let at = if x < nseg { indent_of(&k.glue[x]).map(str::to_string).unwrap_or_else(|| indent.clone()) } else { indent.clone() };
                if !pieces.is_empty() {
                    if !replaced {
                        out.push_str(eol);
                        out.push_str(&at);
                    }
                    push_pieces(&mut out, pieces, None, &at, eol, &norm);
                }
            }
        }
    }
    emit_glue(&mut out, &mut indent, next_old, nseg, false);
    out.push_str(&k.glue[nseg]);
    out.push_str(&k.tail);
    (out, lost)
}

/// Writes the elements that replace a unit, one to a line: the first one keeps the opening tag of
/// the file's element
fn push_pieces(out: &mut String, pieces: Vec<Piece>, old: Option<&(String, String)>, indent: &str, eol: &str, norm: &dyn Fn(String) -> String) {
    let mut first = true;
    for piece in pieces {
        let piece = match (first, old) {
            (true, Some(o)) => with_old_open(piece, o),
            _ => piece,
        };
        if !first {
            out.push_str(eol);
            out.push_str(indent);
        }
        out.push_str(&norm(piece.1));
        first = false;
    }
}
