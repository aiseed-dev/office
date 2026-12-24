//! **Markdown on the clipboard** (docs/design/markdown.ja.adoc): the "Copy" button of an AI chat
//! puts the answer on the clipboard as Markdown text. [`read`] says whether a text is clearly
//! Markdown and gives it as blocks for a document; [`grid`] gives the rows and cells of a text
//! that holds a Markdown table, for a sheet.
//!
//! A text that only might be Markdown is left alone: a wrong guess changes what the user pasted.
//! What counts as clear is a mark that ordinary writing does not have (see [`is_clear`]). A
//! numbered list, a quote mark, one hyphen at the start of a line and a `#` alone are also
//! ordinary writing, so none of them is enough by itself.

use crate::doc::{Block as DBlock, Document};
use crate::md::{Block, Ext, Inline, Item};

/// A larger text is pasted as characters: the check reads the whole text
const MAX_LEN: usize = 4_000_000;

/// The dialect of a pasted text: GitHub's, without HTML blocks and footnotes (they stay text)
fn ext() -> Ext {
    Ext::of("gitHubFlavored")
}

/// A pasted Markdown text
pub struct Pasted {
    blocks: Vec<Block>,
}

/// The text as Markdown, or `None` when it is not clearly Markdown
pub fn read(text: &str) -> Option<Pasted> {
    if text.len() > MAX_LEN || !may_be(text) {
        return None;
    }
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = text.split('\n').collect();
    let inside = in_fences(&lines);
    // Cells copied in a spreadsheet are separated by tabs; Markdown has none inside a line
    if lines.iter().zip(&inside).any(|(l, f)| !f && l.trim().contains('\t')) {
        return None;
    }
    let parsed = crate::md::parse_doc(&keep_formulas(&text), ext());
    is_clear(&parsed.blocks, &parsed.starts, &lines, &inside).then_some(Pasted { blocks: parsed.blocks })
}

impl Pasted {
    /// The blocks to put into `doc`. `office` is a document whose file has no Markdown or AsciiDoc
    /// source (docx, odt): a code block, a task item and a rule become ordinary paragraphs there,
    /// with a fixed-width face, a check box character and a line
    pub fn blocks_for(&self, doc: &Document, office: bool) -> Vec<DBlock> {
        let ids = doc.paragraphs().filter_map(|p| p.list_id);
        // The lists of the text must not go on with the numbers of a list of the document
        let first = if office {
            ids.filter_map(crate::preset_of_list_id).map(|(_, i)| i).max().unwrap_or(0)
        } else {
            ids.filter(|n| crate::preset_of_list_id(*n).is_none()).max().unwrap_or(0)
        };
        crate::md_doc::blocks_for_paste(&self.blocks, office, first)
    }
}

/// A quick look, so that ordinary text is not parsed at all
fn may_be(text: &str) -> bool {
    ["**", "~~", "```", "~~~", "](", "|", "## ", "- ", "* ", "+ "].iter().any(|m| text.contains(m))
}

/// For each line, whether it is a line of a fenced code block (the fences included). A fence that
/// is never closed is an ordinary line
fn in_fences(lines: &[&str]) -> Vec<bool> {
    let mut out = vec![false; lines.len()];
    let mut i = 0;
    while i < lines.len() {
        if let Some((c, n)) = fence(lines[i]) {
            let end = (i + 1..lines.len()).find(|k| {
                let t = lines[*k].trim();
                t.chars().count() >= n && t.chars().all(|x| x == c)
            });
            if let Some(e) = end {
                out[i..=e].fill(true);
                i = e + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// The character and the length of a code fence. A fence inside a list item is indented
fn fence(l: &str) -> Option<(char, usize)> {
    let t = l.trim_start();
    let c = t.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let n = t.chars().take_while(|x| *x == c).count();
    (n >= 3 && !(c == '`' && t[n..].contains('`'))).then_some((c, n))
}

/// Whether the text has a mark that ordinary writing does not have:
///
/// - a table, a closed code fence, a task item, `[text](address)`, `**bold**` or `~~struck~~`;
/// - a heading of level 2 or deeper with an empty line (or the end of the text) on both sides, so
///   that the comments of a script do not count;
/// - a bullet list of two items or more.
fn is_clear(blocks: &[Block], starts: &[usize], lines: &[&str], inside: &[bool]) -> bool {
    if inside.contains(&true) {
        return true;
    }
    let blank = |i: Option<usize>| i.and_then(|i| lines.get(i)).is_none_or(|l| l.trim().is_empty());
    let heading = blocks.iter().zip(starts).any(|(b, at)| {
        matches!(b, Block::Heading(n, t) if *n >= 2 && !t.is_empty()) && blank(at.checked_sub(1)) && blank(Some(at + 1))
    });
    let seen = Seen { link: lines.iter().any(|l| l.contains("](")), strong: lines.iter().any(|l| opens_strong(l)) };
    heading || blocks.iter().any(|b| seen.block(b))
}

/// `2**3 + 4**5` is no bold text: the mark that opens one does not follow a letter or a digit of
/// the ASCII set (Japanese has no spaces between words, so any other character may stand there).
/// `__` does not count: it is common in names such as `__init__`
fn opens_strong(l: &str) -> bool {
    l.match_indices("**").any(|(i, _)| {
        !l[..i].chars().next_back().is_some_and(|c| c.is_ascii_alphanumeric())
            && l[i + 2..].chars().next().is_some_and(|c| !c.is_whitespace())
    })
}

struct Seen {
    /// The source has a written link: a bare address is made a link by the reader too
    link: bool,
    strong: bool,
}

impl Seen {
    fn block(&self, b: &Block) -> bool {
        match b {
            Block::Table { .. } => true,
            Block::Heading(_, t) | Block::Para(t) => self.inlines(t),
            Block::Quote(v) => v.iter().any(|b| self.block(b)),
            Block::List { ordered, items, .. } => {
                (!ordered && items.len() >= 2) || items.iter().any(|i: &Item| i.task.is_some() || i.blocks.iter().any(|b| self.block(b)))
            }
            Block::Code { .. } | Block::Rule | Block::Html(_) => false,
        }
    }

    fn inlines(&self, v: &[Inline]) -> bool {
        v.iter().any(|i| match i {
            Inline::Strong(_) => self.strong,
            Inline::Strike(_) => true,
            Inline::Link { .. } | Inline::Image { .. } => self.link,
            Inline::Emph(c) => self.inlines(c),
            _ => false,
        })
    }
}

/// **The text with its formulas written so that they stay as they are.** `$a_1 * b_1$`,
/// `$$ ... $$`, `\( ... \)` and `\[ ... \]` are not Markdown: read as it, a formula would lose its
/// backslashes and get italic letters. Every mark in a formula gets a backslash, which the reader
/// takes off again. A formula over several lines becomes one line, so that a line of it that
/// starts with `-` or `+` makes no list
fn keep_formulas(text: &str) -> String {
    if !text.contains('$') && !text.contains("\\(") && !text.contains("\\[") {
        return text.to_string();
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let inside = in_fences(&lines);
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if inside[i] {
            out.push(lines[i].to_string());
            i += 1;
            continue;
        }
        let t = lines[i].trim_start();
        let close = if t.starts_with("$$") { Some("$$") } else if t.starts_with("\\[") { Some("\\]") } else { None };
        if let Some(close) = close.filter(|c| !t[2..].contains(*c)) {
            // The end of the formula, before an empty line and a code block
            let end = (i + 1..lines.len()).take_while(|k| !inside[*k] && !lines[*k].trim().is_empty()).find(|k| lines[*k].contains(close));
            if let Some(e) = end {
                let lead = &lines[i][..lines[i].len() - t.len()];
                let whole = lines[i..=e].iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");
                out.push(format!("{lead}{}", escape_formulas(&whole)));
                i = e + 1;
                continue;
            }
        }
        out.push(escape_formulas(lines[i]));
        i += 1;
    }
    out.join("\n")
}

/// The formulas of one line with a backslash before every mark; code spans are left alone
fn escape_formulas(l: &str) -> String {
    let mut out = String::with_capacity(l.len());
    let mut at = 0;
    while at < l.len() {
        let rest = &l[at..];
        if rest.starts_with('`') {
            let n = rest.bytes().take_while(|b| *b == b'`').count();
            let ticks = &rest[..n];
            let len = rest[n..].find(ticks).map_or(n, |e| n + e + n);
            out.push_str(&rest[..len]);
            at += len;
            continue;
        }
        if let Some(len) = formula_len(rest) {
            for c in rest[..len].chars() {
                if c.is_ascii_punctuation() {
                    out.push('\\');
                }
                out.push(c);
            }
            at += len;
            continue;
        }
        let mut ch = rest.chars();
        let c = ch.next().unwrap_or(' ');
        out.push(c);
        at += c.len_utf8();
        // An escaped character starts nothing
        if c == '\\' {
            if let Some(n) = ch.next() {
                out.push(n);
                at += n.len_utf8();
            }
        }
    }
    out
}

/// The length of the formula that starts at the head of `s`. A single `$` is a formula only when
/// no blank follows the first and precedes the last, and no digit follows the last ("$5 or $6")
fn formula_len(s: &str) -> Option<usize> {
    for (open, close) in [("$$", "$$"), ("\\[", "\\]"), ("\\(", "\\)")] {
        if let Some(rest) = s.strip_prefix(open) {
            return rest.find(close).filter(|e| *e > 0).map(|e| e + 4);
        }
    }
    let rest = s.strip_prefix('$')?;
    let e = rest.find('$')?;
    let body = &rest[..e];
    let ok = !body.is_empty()
        // A code span that starts in between is no part of a formula
        && !body.contains('`')
        && !body.starts_with(char::is_whitespace)
        && !body.ends_with(char::is_whitespace)
        && !rest[e + 1..].starts_with(|c: char| c.is_ascii_digit());
    ok.then_some(e + 2)
}

/// **The rows and cells of a text that holds a Markdown table**, or `None` when it holds none.
/// A table gives its header and its rows, without the marks (`**`, a link's address, the line under
/// the header); `<br>` in a cell is a line feed. A line outside the tables is a row of its own, as
/// it is when text is pasted; the empty lines at both ends are left out
pub fn grid(text: &str) -> Option<Vec<Vec<String>>> {
    if text.len() > MAX_LEN || !text.contains('|') || !text.contains('-') {
        return None;
    }
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let refs: Vec<&str> = text.split('\n').collect();
    let inside = in_fences(&refs);
    // A cell is on one line, so its formulas are too. The lines outside the tables stay as they are
    let lines: Vec<String> = refs.iter().map(|l| escape_formulas(l)).collect();
    let mut rows = Vec::new();
    let mut found = false;
    let mut i = 0;
    while i < lines.len() {
        let table = (!inside[i]).then(|| crate::md::table(&lines, i, ext())).flatten();
        match table {
            Some((Block::Table { head, rows: body, .. }, next)) => {
                found = true;
                rows.push(head.iter().map(|c| cell_text(c)).collect());
                rows.extend(body.iter().map(|r| r.iter().map(|c| cell_text(c)).collect::<Vec<_>>()));
                i = next;
            }
            _ => {
                rows.push(refs[i].split('\t').map(str::to_string).collect());
                i += 1;
            }
        }
    }
    let empty = |r: &Vec<String>| r.iter().all(|c| c.trim().is_empty());
    let (a, b) = (rows.iter().position(|r| !empty(r))?, rows.iter().rposition(|r| !empty(r))?);
    found.then(|| rows[a..=b].to_vec())
}

/// The characters of a cell, without the marks
fn cell_text(v: &[Inline]) -> String {
    v.iter()
        .map(|i| match i {
            Inline::Break => "\n".to_string(),
            Inline::Emph(c) | Inline::Strong(c) | Inline::Strike(c) => cell_text(c),
            other => crate::md::plain(std::slice::from_ref(other)),
        })
        .collect()
}
