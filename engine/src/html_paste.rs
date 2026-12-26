//! **HTML on the clipboard**: what a browser, Word, LibreOffice or a chat page puts beside the plain
//! text. [`read`] gives it as blocks for a document: headings, paragraphs, lists, tables with merged
//! cells, quotes, code, links, and bold, italic, underline, strikethrough, superscript and
//! subscript. The faces, the sizes and the colours of a page belong to the page, so they are left
//! out: the text takes the look of the document it is pasted in.
//!
//! Nothing is loaded from the network: a picture becomes a link to its address, with its
//! alternative text.

use crate::doc::{Align, Block, Cellbox, CharFormat, Document, ListKind, ParaStyle, Paragraph, Run, Table, VMerge};
use crate::html_doc::{attr, decode, is_block, parse_nodes, plain_text, El, Node};

/// A larger page is pasted as characters
const MAX_LEN: usize = 8_000_000;
/// Deeper elements give their text only. Each level takes about 17 KB of the stack in a debug build
const MAX_DEPTH: usize = 60;

/// The HTML as blocks for `doc`, or `None` when it says no more than the plain text beside it
/// (`text`), or when the plain text is the better source. `office` is a document whose file has no
/// Markdown or AsciiDoc source (docx, odt)
pub fn read(html: &str, text: &str, doc: &Document, office: bool) -> Option<Vec<Block>> {
    if html.len() > MAX_LEN || (has_marks(text) && crate::md_paste::read(text).is_some()) {
        return None;
    }
    let nodes = parse_nodes(fragment(html));
    if only_source(&nodes) {
        return None;
    }
    let ids = doc.paragraphs().filter_map(|p| p.list_id);
    let last = if office {
        ids.filter_map(crate::preset_of_list_id).map(|(_, i)| i).max().unwrap_or(0)
    } else {
        ids.filter(|n| crate::preset_of_list_id(*n).is_none()).max().unwrap_or(0)
    };
    let mut r = Reader { office, last, ..Default::default() };
    r.flow(&nodes, &Fmt::default(), 0);
    r.flush();
    let blocks = r.out;
    blocks.iter().any(says_more).then_some(blocks)
}

/// Marks that a Markdown text has and a text made from a page does not have: the text is the source
/// that the program meant to give (the Copy button of a chat page)
fn has_marks(text: &str) -> bool {
    ["**", "```", "](", "|--", "| --", "|:-", "| :-"].iter().any(|m| text.contains(m)) || text.lines().any(|l| l.starts_with("## ") || l.starts_with("### "))
}

/// The part that was copied (Word and the browsers of Windows give the whole page with marks around it)
fn fragment(html: &str) -> &str {
    let from = html.find("<!--StartFragment-->").map(|i| i + "<!--StartFragment-->".len());
    let to = html.rfind("<!--EndFragment-->");
    match (from, to) {
        (Some(a), Some(b)) if a <= b => &html[a..b],
        _ => html,
    }
}

/// Text copied in a program that shows source code: every letter stands in a box that keeps spaces
fn only_source(nodes: &[Node]) -> bool {
    let mut some = false;
    for n in nodes {
        match n {
            Node::Text(t) if t.trim().is_empty() => {}
            Node::Text(_) => return false,
            Node::El(e) if matches!(e.name.as_str(), "meta" | "br" | "link" | "title") => {}
            Node::El(e) if matches!(e.name.as_str(), "html" | "body" | "head") => {
                if e.kids.iter().any(|k| matches!(k, Node::El(_))) {
                    if e.name != "head" && !only_source(&e.kids) {
                        return false;
                    }
                    some |= e.name != "head";
                }
            }
            Node::El(e) => {
                if !matches!(e.name.as_str(), "div" | "span") || !css(e, "white-space").is_some_and(|v| v.starts_with("pre")) || !css(e, "font-family").is_some_and(|f| f.to_ascii_lowercase().contains("mono")) {
                    return false;
                }
                some = true;
            }
        }
    }
    some
}

/// Whether a block says more than its characters
fn says_more(b: &Block) -> bool {
    match b {
        Block::Table(_) => true,
        Block::Para(p) => {
            p.style != ParaStyle::Body
                || p.list != ListKind::None
                || p.style_id.is_some()
                || p.raw_adoc.is_some()
                || p.shade.is_some()
                || p.border.bottom
                || !matches!(p.align, Align::Left | Align::Justify)
                || p.runs.iter().any(|r| r.fmt != CharFormat::default())
        }
    }
}

/// A value of the `style` attribute
fn css(e: &El, key: &str) -> Option<String> {
    let style = attr(e, "style")?;
    style.split(';').rev().find_map(|d| {
        let (k, v) = d.split_once(':')?;
        k.trim().eq_ignore_ascii_case(key).then(|| v.trim().trim_end_matches("!important").trim().to_ascii_lowercase())
    })
}

#[derive(Clone, Default)]
struct Fmt {
    look: CharFormat,
    mono: bool,
    /// In a heading, which is bold by itself
    heading: bool,
    pre: bool,
}

#[derive(Clone, Copy)]
struct List {
    kind: ListKind,
    id: Option<u32>,
    /// The list starts elsewhere than at 1: its items keep their numbers as characters
    fixed: bool,
    next: u32,
}

#[derive(Default)]
struct Reader {
    office: bool,
    last: u32,
    out: Vec<Block>,
    runs: Vec<Run>,
    style: ParaStyle,
    align: Align,
    lists: Vec<List>,
    /// The mark of the item whose first paragraph is not out yet
    mark: Option<Paragraph>,
    /// The lists of Word, whose items are paragraphs: the name of the list and its number here
    word_lists: Vec<(String, u32)>,
}

impl Reader {
    fn push(&mut self, text: &str, f: &Fmt) {
        if text.is_empty() {
            return;
        }
        let mut fmt = f.look.clone();
        let mut font = None;
        if f.mono {
            if self.office {
                font = Some(crate::md_doc::OFFICE_MONO.to_string());
                fmt.no_proof = true;
            } else {
                fmt.style_id = Some(crate::md_doc::MONO.to_string());
            }
        }
        match self.runs.last_mut() {
            Some(l) if l.fmt == fmt && l.font == font => l.text.push_str(text),
            _ => self.runs.push(Run { text: text.to_string(), size_pt: None, font, fmt }),
        }
    }

    /// Text of the page. White space is one space; a line end between two characters of a script
    /// without spaces is nothing (Word breaks the lines of its HTML in the middle of a sentence)
    fn text(&mut self, raw: &str, f: &Fmt) {
        let decoded = decode(raw);
        if f.pre {
            self.push(&decoded.replace("\r\n", "\n"), f);
            return;
        }
        let mut out = String::with_capacity(decoded.len());
        let mut before = self.runs.last().and_then(|r| r.text.chars().next_back());
        let mut chars = decoded.chars().peekable();
        while let Some(c) = chars.next() {
            if !matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}') {
                // A no-break space of HTML is only a space that does not go away
                let c = if c == '\u{a0}' { ' ' } else { c };
                out.push(c);
                before = Some(c);
                continue;
            }
            let mut line_end = c == '\n';
            while let Some(n) = chars.next_if(|n| matches!(n, ' ' | '\t' | '\n' | '\r' | '\u{c}')) {
                line_end |= n == '\n';
            }
            let wide = |c: Option<char>| c.is_some_and(crate::md_doc::is_wide);
            let join = line_end && wide(before) && chars.peek().is_none_or(|n| wide(Some(*n)));
            if before.is_some_and(|b| !matches!(b, ' ' | '\n')) && !join {
                out.push(' ');
                before = Some(' ');
            }
        }
        self.push(&out, f);
    }

    /// Ends the paragraph that is being read
    fn flush(&mut self) {
        self.end_para(false);
    }

    fn end_para(&mut self, keep_empty: bool) {
        let mut runs = std::mem::take(&mut self.runs);
        if let Some(r) = runs.first_mut() {
            r.text = r.text.trim_start_matches([' ', '\n']).to_string();
        }
        while let Some(r) = runs.last_mut() {
            r.text = r.text.trim_end_matches([' ', '\n']).to_string();
            if !r.text.is_empty() {
                break;
            }
            runs.pop();
        }
        runs.retain(|r| !r.text.is_empty());
        if runs.is_empty() && !keep_empty {
            return;
        }
        let mut p = match self.mark.take() {
            Some(m) => m,
            // A second paragraph of an item: it stands under the text of the item
            None => Paragraph { indent: self.lists.len() as u8, ..Default::default() },
        };
        (p.style, p.align, p.runs) = (self.style, self.align, runs);
        if p.list != ListKind::None && matches!(p.style, ParaStyle::Heading(_)) {
            p.style = ParaStyle::Body;
        }
        self.out.push(Block::Para(p));
    }

    fn flow(&mut self, nodes: &[Node], f: &Fmt, deep: usize) {
        for n in nodes {
            match n {
                Node::Text(t) => self.text(t, f),
                Node::El(e) if deep < MAX_DEPTH => self.element(e, f, deep + 1),
                Node::El(e) => self.text(&plain_text(&e.kids), f),
            }
        }
    }

    /// The look of an element: that of its tag, then what its `style` says
    fn look(e: &El, f: &Fmt) -> Fmt {
        let mut x = f.clone();
        match e.name.as_str() {
            "b" | "strong" => x.look.bold = !f.heading,
            "i" | "em" | "cite" | "dfn" | "var" => x.look.italic = true,
            "u" | "ins" => x.look.underline = true,
            "s" | "strike" | "del" => x.look.strike = true,
            "code" | "kbd" | "samp" | "tt" => x.mono = true,
            "sup" => x.look.superscript = true,
            "sub" => x.look.subscript = true,
            _ => {}
        }
        if let Some(w) = css(e, "font-weight").filter(|_| !f.heading) {
            match (w.as_str(), w.parse::<u32>()) {
                (_, Ok(n)) => x.look.bold = n >= 600,
                ("bold" | "bolder", _) => x.look.bold = true,
                ("normal", _) => x.look.bold = false,
                _ => {}
            }
        }
        match css(e, "font-style").as_deref() {
            Some("italic" | "oblique") => x.look.italic = true,
            Some("normal") => x.look.italic = false,
            _ => {}
        }
        // The line under a link is the look of a link
        if let Some(d) = css(e, "text-decoration").or_else(|| css(e, "text-decoration-line")).filter(|_| e.name != "a" && x.look.link.is_none()) {
            x.look.underline |= d.contains("underline");
            x.look.strike |= d.contains("line-through");
        }
        match css(e, "vertical-align").as_deref().filter(|_| !is_block(&e.name)) {
            Some("super") => x.look.superscript = true,
            Some("sub") => x.look.subscript = true,
            _ => {}
        }
        if let Some(w) = css(e, "white-space") {
            x.pre = w.starts_with("pre") && w != "pre-line" && css(e, "font-family").is_some_and(|f| f.contains("mono"));
        }
        x
    }

    fn align_of(e: &El) -> Option<Align> {
        match css(e, "text-align").or_else(|| attr(e, "align").map(|a| a.to_ascii_lowercase()))?.as_str() {
            "center" | "-webkit-center" => Some(Align::Center),
            "right" | "end" => Some(Align::Right),
            "justify" => Some(Align::Justify),
            "left" | "start" => Some(Align::Left),
            _ => None,
        }
    }

    fn element(&mut self, e: &El, f: &Fmt, deep: usize) {
        let hidden = css(e, "display").as_deref() == Some("none") || css(e, "mso-hide").as_deref() == Some("all") || css(e, "visibility").as_deref() == Some("hidden");
        if hidden || matches!(e.name.as_str(), "head" | "button" | "select" | "svg" | "iframe" | "video" | "audio" | "canvas" | "object") {
            return;
        }
        let x = Self::look(e, f);
        match e.name.as_str() {
            "br" => {
                // The mark that a browser puts after the last block that was copied
                if attr(e, "class").as_deref() != Some("Apple-interchange-newline") {
                    self.push("\n", f);
                }
            }
            "img" => {
                let (src, alt) = (attr(e, "src").unwrap_or_default(), attr(e, "alt").unwrap_or_default());
                if web(&src) && !alt.trim().is_empty() {
                    let mut l = x;
                    l.look.link.get_or_insert(src);
                    self.push(alt.trim(), &l);
                }
            }
            "input" => {
                if attr(e, "type").as_deref() == Some("checkbox") {
                    let on = e.open.to_ascii_lowercase().contains("checked");
                    self.push(if on { "☑ " } else { "☐ " }, f);
                }
            }
            "hr" => {
                self.flush();
                self.out.push(if self.office { crate::md_doc::office_rule() } else { Block::Para(crate::md_doc::rule_paragraph()) });
            }
            "a" => {
                let mut l = x;
                if let Some(h) = attr(e, "href").filter(|h| web(h) || h.starts_with("mailto:")) {
                    l.look.link = Some(h);
                }
                self.flow(&e.kids, &l, deep);
            }
            "ruby" => {
                let (mut base, mut reading) = (String::new(), String::new());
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
                    let mut fmt = x.look.clone();
                    fmt.ruby = Some(reading.trim().to_string()).filter(|r| !r.is_empty());
                    self.runs.push(Run { text: base, size_pt: None, font: None, fmt });
                }
            }
            // A formula: its LaTeX source is in the page beside what is drawn
            "math" => {
                if let Some(t) = latex(&e.kids) {
                    self.push(&format!("${t}$"), f);
                }
            }
            "span" if attr(e, "class").is_some_and(|c| c.split_whitespace().any(|c| c == "katex")) => {
                if let Some(t) = latex(&e.kids) {
                    self.push(&format!("${t}$"), f);
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let n = e.name.as_bytes()[1] - b'0';
                self.block(e, ParaStyle::Heading(n.min(if self.office { 6 } else { 5 })), &Fmt { heading: true, look: CharFormat { bold: false, ..x.look }, ..x }, deep);
            }
            "blockquote" => self.block(e, ParaStyle::Quote, &x, deep),
            "pre" => {
                self.flush();
                let text = decode(&plain_text(&e.kids)).replace("\r\n", "\n");
                let text = text.strip_prefix('\n').unwrap_or(&text);
                let text = text.strip_suffix('\n').unwrap_or(text);
                self.out.extend(if self.office { crate::md_doc::office_code(text) } else { crate::md_doc::code_block("", text) });
            }
            "ul" | "ol" => self.list(e, &x, deep),
            "li" => {
                self.flush();
                self.mark = self.item_mark();
                self.flow(&e.kids, &x, deep);
                self.end_para(self.mark.is_some());
            }
            "table" => {
                self.flush();
                self.table(e, &x, deep);
            }
            "p" => {
                self.flush();
                if let Some(level) = css(e, "mso-list").and_then(|m| Some((m.split_whitespace().next()?.to_string(), m.split_whitespace().find_map(|w| w.strip_prefix("level")?.parse::<u8>().ok())?))) {
                    self.word_item(e, level, &x, deep);
                    return;
                }
                let style = match attr(e, "class").as_deref() {
                    Some("MsoTitle") => ParaStyle::Title,
                    Some("MsoQuote" | "MsoIntenseQuote") => ParaStyle::Quote,
                    _ => self.style,
                };
                let old = (self.style, self.align);
                (self.style, self.align) = (style, Self::align_of(e).unwrap_or(self.align));
                self.flow(&e.kids, &x, deep);
                // An empty paragraph that the writer of the page put there is written `&nbsp;`
                let blank = !self.runs.is_empty();
                self.end_para(blank);
                (self.style, self.align) = old;
            }
            n if is_block(n) => self.block(e, self.style, &x, deep),
            _ => self.flow(&e.kids, &x, deep),
        }
    }

    fn block(&mut self, e: &El, style: ParaStyle, f: &Fmt, deep: usize) {
        self.flush();
        let old = (self.style, self.align);
        (self.style, self.align) = (style, Self::align_of(e).unwrap_or(self.align));
        self.flow(&e.kids, f, deep);
        self.flush();
        (self.style, self.align) = old;
    }

    fn list(&mut self, e: &El, f: &Fmt, deep: usize) {
        self.flush();
        let mark = self.mark.take();
        // An item that holds only a list still has its own mark
        if let Some(m) = mark {
            self.out.push(Block::Para(m));
        }
        let kind = if e.name == "ol" { ListKind::Number } else { ListKind::Bullet };
        let start = attr(e, "start").and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(1);
        let around = self.lists.iter().rev().find(|l| l.kind == ListKind::Number && !l.fixed).and_then(|l| l.id);
        let fixed = kind == ListKind::Number && start != 1;
        let id = match (kind, self.office) {
            (ListKind::Number, true) if fixed => None,
            (ListKind::Number, true) if around.is_some() => around,
            (ListKind::Number, _) => Some(self.new_list()),
            (_, true) => None,
            _ => Some(self.new_list()),
        };
        self.lists.push(List { kind, id, fixed, next: start });
        self.flow(&e.kids, f, deep);
        self.flush();
        self.lists.pop();
    }

    fn new_list(&mut self) -> u32 {
        self.last += 1;
        if self.office { crate::preset_list_id(crate::md_doc::OFFICE_NUMBERS, self.last) } else { self.last }
    }

    fn item_mark(&mut self) -> Option<Paragraph> {
        let depth = self.lists.len();
        let l = self.lists.last_mut()?;
        let n = l.next;
        l.next += 1;
        Some(Self::mark_of(*l, (depth - 1).min(8) as u8, n, self.office))
    }

    fn mark_of(l: List, indent: u8, number: u32, office: bool) -> Paragraph {
        let mut p = Paragraph { list: l.kind, list_id: l.id, indent, ..Default::default() };
        if l.kind == ListKind::Bullet && office {
            if let Some(b) = crate::presets_of(crate::PresetKind::Bullet).next() {
                p.list_text = Some(b.level(0).text.to_string());
                p.list_font = b.level(0).screen_font().map(str::to_string);
            }
        } else if l.fixed {
            p.list_text = Some(format!("{number}."));
        }
        p
    }

    /// A list item of Word: a paragraph that names its list and its level and holds its mark
    fn word_item(&mut self, e: &El, (name, level): (String, u8), f: &Fmt, deep: usize) {
        fn take_mark(nodes: &[Node], mark: &mut String) -> Vec<Node> {
            nodes
                .iter()
                .filter_map(|n| match n {
                    Node::El(e) if css(e, "mso-list").as_deref() == Some("ignore") => {
                        mark.push_str(&decode(&plain_text(&e.kids)));
                        None
                    }
                    Node::El(e) => Some(Node::El(El { name: e.name.clone(), open: e.open.clone(), kids: take_mark(&e.kids, mark) })),
                    Node::Text(t) => Some(Node::Text(t.clone())),
                })
                .collect()
        }
        let mut mark = String::new();
        let kids = take_mark(&e.kids, &mut mark);
        let mark = mark.split_whitespace().collect::<String>();
        let numbered = mark.chars().any(|c| c.is_ascii_digit()) || (mark.chars().count() > 1 && mark.ends_with(['.', ')']) && mark.chars().any(char::is_alphanumeric));
        let kind = if numbered { ListKind::Number } else { ListKind::Bullet };
        let id = if numbered || !self.office {
            Some(match self.word_lists.iter().find(|(n, _)| *n == name) {
                Some((_, id)) => *id,
                None => {
                    let id = self.new_list();
                    self.word_lists.push((name, id));
                    id
                }
            })
        } else {
            None
        };
        self.mark = Some(Self::mark_of(List { kind, id, fixed: false, next: 1 }, level.saturating_sub(1).min(8), 1, self.office));
        self.flow(&kids, f, deep);
        self.end_para(true);
    }

    fn table(&mut self, e: &El, f: &Fmt, deep: usize) {
        fn rows<'a>(kids: &'a [Node], head: bool, out: &mut Vec<(&'a El, bool)>) {
            for k in kids {
                if let Node::El(e) = k {
                    match e.name.as_str() {
                        "tr" => out.push((e, head)),
                        "thead" => rows(&e.kids, true, out),
                        "tbody" | "tfoot" => rows(&e.kids, false, out),
                        _ => {}
                    }
                }
            }
        }
        let mut trs = Vec::new();
        rows(&e.kids, false, &mut trs);
        let cells = |tr: &'_ El| tr.kids.iter().filter(|k| matches!(k, Node::El(c) if c.name == "td" || c.name == "th")).count();
        // A table that only places what is in it
        if attr(e, "role").as_deref() == Some("presentation") || trs.iter().all(|(tr, _)| cells(tr) < 2) && trs.len() < 2 {
            for (tr, _) in trs {
                for k in &tr.kids {
                    if let Node::El(c) = k {
                        self.block(c, self.style, f, deep);
                    }
                }
            }
            return;
        }
        for k in &e.kids {
            if let Node::El(c) = k {
                if c.name == "caption" {
                    self.block(c, self.style, f, deep);
                }
            }
        }
        // (first column, columns, rows still to cover) of the cells that go on downwards
        let mut down: Vec<(usize, u8, u32)> = Vec::new();
        let mut t = Table::default();
        for (k, (tr, head)) in trs.iter().enumerate() {
            let mut row = Vec::new();
            let mut at = 0usize;
            let mut next: Vec<(usize, u8, u32)> = Vec::new();
            let mut all_th = true;
            let covered = |at: &mut usize, row: &mut Vec<Cellbox>, next: &mut Vec<(usize, u8, u32)>| {
                while let Some((c, w, left)) = down.iter().find(|d| d.0 == *at).copied() {
                    row.push(Cellbox { paragraphs: vec![Paragraph::default()], col_span: w, v_merge: VMerge::Continue, ..Default::default() });
                    *at += w as usize;
                    if left > 1 {
                        next.push((c, w, left - 1));
                    }
                }
            };
            for n in &tr.kids {
                let Node::El(c) = n else { continue };
                if c.name != "td" && c.name != "th" {
                    continue;
                }
                covered(&mut at, &mut row, &mut next);
                all_th &= c.name == "th";
                let number = |key: &str| attr(c, key).and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(1).max(1);
                // A cell cannot be wider than the place up to the next cell that comes from above
                let room = down.iter().map(|d| d.0).filter(|d| *d > at).min().map_or(63, |d| d - at);
                let w = number("colspan").min(room.min(63) as u32) as u8;
                let h = number("rowspan").min((trs.len() - k) as u32);
                let mut inner = Reader { office: self.office, last: self.last, align: Self::align_of(c).or(Self::align_of(tr)).unwrap_or(Align::Left), ..Default::default() };
                let mut look = Self::look(c, &Fmt::default());
                look.look.bold |= c.name == "th" && self.office;
                inner.flow(&c.kids, &look, deep);
                inner.flush();
                self.last = inner.last;
                let mut paragraphs = Vec::new();
                for b in inner.out {
                    match b {
                        Block::Para(p) => paragraphs.push(p),
                        // A table in a cell: its text
                        Block::Table(t) => paragraphs.extend(t.rows.into_iter().flatten().filter(|c| c.v_merge != VMerge::Continue).flat_map(|c| c.paragraphs)),
                    }
                }
                if paragraphs.is_empty() {
                    paragraphs.push(Paragraph::default());
                }
                row.push(Cellbox { paragraphs, col_span: w, v_merge: if h > 1 { VMerge::Start } else { VMerge::None }, ..Default::default() });
                if h > 1 {
                    next.push((at, w, h - 1));
                }
                at += w as usize;
            }
            covered(&mut at, &mut row, &mut next);
            if row.is_empty() {
                continue;
            }
            down = next;
            if t.rows.is_empty() {
                t.header_row = *head || all_th;
            }
            t.rows.push(row);
        }
        let width = |r: &Vec<Cellbox>| r.iter().map(|c| c.col_span.max(1) as usize).sum::<usize>();
        let n = t.rows.iter().map(width).max().unwrap_or(0);
        for r in &mut t.rows {
            for _ in width(r)..n {
                r.push(Cellbox { paragraphs: vec![Paragraph::default()], ..Default::default() });
            }
        }
        if n > 0 {
            self.out.push(Block::Table(t));
        }
    }
}

fn web(url: &str) -> bool {
    let u = url.trim_start().to_ascii_lowercase();
    u.starts_with("https://") || u.starts_with("http://")
}

/// The LaTeX source of a drawn formula (`annotation encoding="application/x-tex"`)
fn latex(nodes: &[Node]) -> Option<String> {
    nodes.iter().find_map(|n| match n {
        Node::El(e) if e.name == "annotation" && attr(e, "encoding").as_deref() == Some("application/x-tex") => Some(decode(&plain_text(&e.kids)).trim().to_string()),
        Node::El(e) => latex(&e.kids),
        Node::Text(_) => None,
    })
}

#[cfg(test)]
#[path = "html_paste_tests.rs"]
mod tests;
