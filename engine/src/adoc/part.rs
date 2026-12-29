//! Reads the text of one document, or a part of it, line by line.
//!
//! [`Reader`] first takes the head (the title and the attributes), then each line of the body. A
//! line either belongs to a block of its own (a table, a picture, a block between two marks), or
//! it is text, and goes on with the paragraph before it until an empty line.
use super::*;

/// Each kind of markup we do not read, and the file's lines it is on
/// (from 1)
pub(super) type Ledger = std::collections::BTreeMap<&'static str, Vec<usize>>;

/// The names of the ledger that are taken back when the line turns out to belong to a table
const BLOCK_SPEC: &str = "ブロックの指定([…])";
const BLOCK_TITLE: &str = "ブロックの題(.題)";

/// `notes` is how many footnotes stand before this text: their ids go on from there
pub(super) fn parse_part(src: &str, notes: usize) -> Result<(Document, Ledger), String> {
    // Two-line (setext) headings become the `=` form first (the older
    // AsciiDoc markup). That joins two lines into one, so `file_lines` maps
    // each line of the joined text back to the file's line (from 1), and
    // the lines named in errors and the ledger are the file's (2026-09-30)
    let (src, file_lines) = setext_to_atx(src);
    let mut r = Reader {
        doc: Document { kinsoku_rules: crate::doc::KinsokuRules::high(), ..Default::default() },
        ledger: Ledger::new(),
        lines: src.lines().enumerate().peekable(),
        file_lines,
        notes,
        bookmarks: Vec::new(),
        text: None,
        page_break: false,
        break_at: 0,
        style: None,
        style_blank: 0,
        in_quote: false,
        prev_is_body: false,
        prev_is_desc_list: false,
        prev_is_list_item: false,
        in_literal: false,
        blank_run: 0,
        page: None,
        new_section: None,
    };
    r.head();
    while let Some((n, line)) = r.lines.next() {
        r.line(n, line)?;
    }
    r.finish()
}

struct Reader<'s> {
    doc: Document,
    ledger: Ledger,
    lines: std::iter::Peekable<std::iter::Enumerate<std::str::Lines<'s>>>,
    /// The file's line (from 1) of each line of `lines`
    file_lines: Vec<usize>,
    /// How many footnotes there are so far
    notes: usize,
    /// The anchors `[[name]]` for the next paragraph
    bookmarks: Vec<String>,
    /// The paragraph that goes on: its block and its source so far. It is read as a whole at its end
    text: Option<(usize, String)>,
    /// `<<<` was read, and its block has not come yet
    page_break: bool,
    /// How many blocks there were at the `<<<`
    break_at: usize,
    /// The name of a `[.name]` line, for the next block
    style: Option<String>,
    /// How many empty lines stood before that line (to write it back as it was)
    style_blank: usize,
    /// Between two `____`
    in_quote: bool,
    /// The line before is text that the next line can go on with (not after an empty line or a
    /// line of a block)
    prev_is_body: bool,
    /// The line before belongs to a labelled list. The second list after an empty line gets a
    /// mark: without it, the empty line would be lost on writing and the two lists would be one
    prev_is_desc_list: bool,
    /// The paragraph before is an item of a list (`.title`, `:name:` and `== heading` right after
    /// an item are its text)
    prev_is_list_item: bool,
    /// In an indented (literal) paragraph
    in_literal: bool,
    /// How many empty lines stand before the next line
    blank_run: usize,
    /// The paper from the last `[page-…]` line on. That line ends a section
    page: Option<crate::PageSetup>,
    /// The block that got the end of a section from the line before (`<<<` in the next line makes
    /// it a section with a page break)
    new_section: Option<usize>,
}

/// Text in one run without a format
fn plain_run(text: String) -> Run {
    Run { text, size_pt: None, font: None, fmt: CharFormat::default() }
}

/// A paragraph of the kind `style` that is written back as `raw`
fn raw_para(style: &str, raw: String, text: &str) -> Paragraph {
    Paragraph {
        line_spacing: 1.0,
        style_id: Some(style.to_string()),
        raw_adoc: Some(raw),
        runs: vec![plain_run(text.to_string())],
        ..Default::default()
    }
}

/// A paragraph that holds one picture or formula alone
fn picture(tex: Option<&str>, src: Option<&str>) -> InlineImage {
    InlineImage {
        shape: None,
        bytes: std::sync::Arc::new(Vec::new()),
        w_mm: 0.0,
        h_mm: 0.0,
        tex: tex.map(str::to_string),
        src: src.map(str::to_string),
        off: 0,
        fill: None,
        parts: Vec::new(),
        valign: Default::default(),
    }
}

/// The lines between two `|===`
#[derive(Default)]
struct TableSource<'s> {
    /// The lines, with [`TABLE_BLANK_ROW`] for an empty one that may part two paragraphs of a cell
    rows: Vec<&'s str>,
    /// The lines as they are written
    body: String,
    /// An empty line after the first row makes it the heading (AsciiDoc)
    heading_line: bool,
    /// An empty line right after `|===`: there is no heading row
    no_header: bool,
}

impl<'s> Reader<'s> {
    fn file_line(&self, n: usize) -> usize {
        self.file_lines.get(n).copied().unwrap_or(n + 1)
    }

    fn push(&mut self, p: Paragraph) {
        self.doc.blocks.push(Block::Para(p));
    }

    fn last_para(&self) -> Option<&Paragraph> {
        match self.doc.blocks.last() {
            Some(Block::Para(p)) => Some(p),
            _ => None,
        }
    }

    /// Is the next line empty? A line that is kept as it is written takes one empty line with it:
    /// inside a block the lines stay together, outside they stay apart
    fn next_is_blank(&mut self) -> bool {
        self.lines.peek().is_some_and(|(_, l)| l.trim().is_empty())
    }

    /// `l` as the source of its paragraph, with the empty line after it
    fn with_blank(&mut self, l: &str) -> String {
        if self.next_is_blank() { format!("{l}\n") } else { l.to_string() }
    }

    /// The last block has taken an empty line with it
    fn last_took_blank(&self) -> bool {
        self.last_para().is_some_and(|q| q.raw_adoc.as_deref().is_some_and(|r| r.ends_with('\n')))
    }

    /// The anchors as the lines they were
    fn anchor_lines(&mut self) -> String {
        self.bookmarks.drain(..).map(|b| format!("[[{b}]]\n")).collect()
    }

    /// The line was read after all: the ledger does not name it
    fn not_skipped(&mut self, what: &'static str) {
        if let Some(n) = self.ledger.get_mut(what) {
            n.pop();
            if n.is_empty() {
                self.ledger.remove(what);
            }
        }
    }

    /// Takes away the last paragraph, a `[cols=…]` line or a title that belongs to the table being
    /// read. A page break that went to it goes to the table
    fn pop_lead(&mut self) {
        if let Some(Block::Para(p)) = self.doc.blocks.pop() {
            if p.page_break_before {
                self.page_break = true;
                self.break_at = self.doc.blocks.len();
            }
        }
    }

    /// `<<<` before a table or a block that is kept as it is written: the page break goes to that
    /// block. A table has no break of its own, so an empty paragraph before it takes it
    fn place_break(&mut self) {
        let at = self.break_at;
        if !self.page_break || self.doc.blocks.len() <= at {
            return;
        }
        self.page_break = false;
        match &mut self.doc.blocks[at] {
            Block::Para(p) => p.page_break_before = true,
            Block::Table(_) => {
                self.doc.blocks.insert(at, Block::Para(Paragraph { line_spacing: 1.0, page_break_before: true, ..Default::default() }))
            }
        }
    }

    // ---- The head ----------------------------------------------------------

    /// The head of the document: `= title` and `:name: value`, up to the first empty line (as in
    /// Asciidoctor)
    fn head(&mut self) {
        // A document whose first line is neither of the two has no head
        let mut in_head = false;
        while let Some((_, line)) = self.lines.peek().copied() {
            // (a full-width space is a letter)
            let l = line.trim_end_matches([' ', '\t', '\r']);
            if l.starts_with("//") && (in_head || self.head_follows()) {
                // A comment before the head or in it (`// tag::title[]`) is kept as a line of the
                // head. An entry without a name is a line that is written back as it is
                self.doc.attrs.push((String::new(), l.to_string()));
            } else if l.starts_with("= ") && !matches!(self.doc.blocks.first(), Some(Block::Para(p)) if p.style == ParaStyle::Title) {
                self.title(l[2..].trim());
                in_head = true;
            } else if self.attribute(l) {
                in_head = true;
            } else if l.is_empty() {
                self.lines.next();
                break;
            } else if in_head {
                // A line that is no `:name: value` (the authors, for one) does not end the head
                self.doc.attrs.push((String::new(), l.to_string()));
            } else {
                break;
            }
            self.lines.next();
        }
    }

    /// The first line after the comments that begin here is a line of the head
    fn head_follows(&self) -> bool {
        self.lines
            .clone()
            .map(|(_, l)| l.trim_end())
            .skip(1)
            .find(|l| !l.starts_with("//"))
            .is_some_and(|l| l.starts_with("= ") || is_attr_entry(l))
    }

    /// The title is a paragraph of the text, so it stands on the page. The properties of the
    /// document get the same letters, which go to a docx and come back
    fn title(&mut self, title: &str) {
        self.doc.props.title = title.to_string();
        // The marks of the title are marks, as in Asciidoctor (`= The *new* book`)
        let runs = match parse_inline(title, &mut self.doc, &mut self.notes) {
            Ok(runs) if !runs.is_empty() => runs,
            _ => vec![plain_run(title.to_string())],
        };
        self.doc.props.title = runs.iter().map(|r| r.text.as_str()).collect();
        self.push(Paragraph { style: ParaStyle::Title, line_spacing: 1.0, runs, ..Default::default() });
    }

    /// `:name: value` in the head. An unknown name is kept: a document written elsewhere has many
    /// (`:author:`, `:revdate:`), and they may not be lost on saving
    fn attribute(&mut self, l: &str) -> bool {
        let Some((k, v)) =
            l.strip_prefix(':').and_then(|rest| rest.split_once(':')).filter(|(_, v)| v.is_empty() || v.starts_with([' ', '\t']))
        else {
            return false;
        };
        let (k, v) = (k.trim().to_string(), v.trim().to_string());
        if is_format_key(&k) {
            self.doc.template = Some(v.clone());
        }
        if k == "title" && self.doc.props.title.is_empty() {
            self.doc.props.title = v.clone();
        }
        self.doc.attrs.push((k, v));
        true
    }

    // ---- The body ----------------------------------------------------------

    /// One line of the body. `n` is its place in the text
    fn line(&mut self, n: usize, line: &'s str) -> Result<(), String> {
        self.place_break();
        // Only half-width spaces are dropped at the end (a full-width space and U+2028 are
        // letters; Asciidoctor ends a line at `\n` only)
        let l = line.trim_end_matches([' ', '\t', '\r']);
        if l.is_empty() {
            self.prev_is_body = false;
            self.prev_is_desc_list = false;
            self.prev_is_list_item = false;
            self.blank_run += 1;
            return Ok(());
        }
        // How many empty lines stood before this line (a line that is kept as it is written keeps
        // them too)
        let blanks = std::mem::take(&mut self.blank_run);
        if self.is_literal(line, l) {
            self.literal(n, l);
            return Ok(());
        }
        self.in_literal = false;
        if self.folds_into_item(l) {
            if let Some((_, src)) = self.text.as_mut() {
                src.push_str(seam_src(src, l));
                src.push_str(l);
            }
            return Ok(());
        }
        if let Some(attrs) = page_attrs(l) {
            return self.section(n, &attrs);
        }
        if let Some((what, role)) = vendor_only_syntax(l) {
            // **A block whose kind is known is not in the ledger.** Code, literal text, examples,
            // sidebars, comments and pass-through blocks have the name of their kind on their
            // lines, and look like it on the screen, on paper and on the Web. An open block
            // (`--`, `~~~~`) and the other forms of a table are not read inside, so they are
            let known = role == "ブロックの区切り" && !what.starts_with("オープンブロック") && !what.starts_with("表(");
            if !known {
                let at = self.file_line(n);
                self.ledger.entry(what).or_default().push(at);
            }
            // (Without a role, for a reference to an attribute, the line itself is ours to read)
            if !role.is_empty() {
                self.raw_line(l, role, blanks);
                return Ok(());
            }
        }
        if self.mark_line(l, blanks)? {
            return Ok(());
        }
        if is_table_delim(l) {
            return self.table(n);
        }
        if let Some(rest) = l.strip_prefix("table::") {
            return self.outer_table(n, rest);
        }
        if let Some(rest) = l.strip_prefix("image::") {
            return self.image(n, l, rest);
        }
        if let Some(rest) = l.strip_prefix("stem:[") {
            let tex = rest.strip_suffix(']').ok_or_else(|| format!("{} 行目: stem:[ が閉じていません", self.file_line(n)))?;
            let mut p = self.new_para();
            p.images_new.push(picture(Some(tex), None));
            self.push(p);
            return Ok(());
        }
        self.text_line(l)
    }

    /// An indented (literal) paragraph: its first line begins with a space. It is set as it is
    /// written, and its lines are not joined (as in Asciidoctor). The marks of a list may be
    /// indented too, so they are looked at first
    fn is_literal(&self, line: &str, l: &str) -> bool {
        let t = l.trim_start();
        let list = || {
            is_bullet(t, '*').is_some()
                || is_dash_bullet(t).is_some()
                || is_bullet(t, '.').is_some()
                || is_numbered_marker(t).is_some()
                || is_labelled(t)
                || vendor_only_syntax(t).is_some_and(|(_, r)| r == "コールアウト")
        };
        line.starts_with([' ', '\t']) && (!self.prev_is_body || self.in_literal) && !list()
    }

    fn literal(&mut self, n: usize, l: &str) {
        let at = self.file_line(n);
        self.ledger.entry("字下げの段落(literal)").or_default().push(at);
        // The `[.role]` and the anchors before it go back in front of this paragraph
        self.push_style_line();
        let raw = format!("{}{}", self.anchor_lines(), self.with_blank(l));
        self.push(raw_para("字下げ", raw, l));
        self.prev_is_body = false;
        self.prev_is_desc_list = false;
        self.in_literal = true;
    }

    /// `.title`, `:name: value` or `== heading` right after an item of a list, without an empty
    /// line, is the text of that item (as in Asciidoctor)
    fn folds_into_item(&self, l: &str) -> bool {
        self.prev_is_body
            && self.prev_is_list_item
            && (l.starts_with('.') && !l.starts_with(". ") && is_bullet(l, '.').is_none() || is_attr_entry(l) || heading_of(l).is_some())
    }

    /// `[page-…]` (as in asciidoctor-pdf): the text up to here is a section, and the new paper
    /// begins. `<<<` in the next line makes it a page break; the section goes on on the same page
    /// otherwise
    fn section(&mut self, n: usize, attrs: &[(String, String)]) -> Result<(), String> {
        let base = match self.page.or(self.doc.page) {
            Some(pg) => pg,
            None => self.page_of_head()?.unwrap_or_default(),
        };
        let brk = crate::SectionBreak { raw: String::new(), page: base, continuous: true, hf: Default::default() };
        match self.doc.blocks.last_mut() {
            Some(Block::Para(p)) if p.sect.is_none() => p.sect = Some(brk),
            _ => self.push(Paragraph { line_spacing: 1.0, sect: Some(brk), ..Default::default() }),
        }
        self.new_section = Some(self.doc.blocks.len() - 1);
        self.page = Some(apply_page_attrs(base, attrs).map_err(|e| format!("{} 行目: {e}", self.file_line(n)))?);
        self.prev_is_body = false;
        self.prev_is_desc_list = false;
        Ok(())
    }

    fn page_of_head(&self) -> Result<Option<crate::PageSetup>, String> {
        page_from_attrs(&self.doc.attrs).map_err(|e| format!("頭の属性: {e}"))
    }

    /// The name of a `[.name]` line that has no block to go to is a line written back as it was
    fn push_style_line(&mut self) {
        if let Some(name) = self.style.take() {
            let blanks = std::mem::take(&mut self.style_blank);
            let line = format!("[.{name}]");
            self.push(raw_para("指定の行", format!("{}{line}", "\n".repeat(blanks)), &line));
        }
    }

    /// **A line of markup that is not read is kept as it is written**, under the name of its
    /// `role`: the letters are not damaged, and a template can give it a look
    fn raw_line(&mut self, l: &str, role: &'static str, blanks: usize) {
        // The title of a block and the `[cols=…]` of a table leave the `[.name]` and the anchors
        // before them to the table or the block below (`[.tables]`, `.Sales`, `|===`). Before any
        // other line they go back as lines
        let for_block_below = role == "ブロックの題" || role == "指定の行" && TableLine::read(l).is_some();
        if !for_block_below {
            self.push_style_line();
        }
        // In a list the number of empty lines has a meaning (which item the line belongs to,
        // whether the list ends), so it is kept
        let mut raw = String::new();
        if matches!(role, "覚え書き" | "コールアウト" | "指定の行" | "条件" | "取り込み" | "引用の作者") {
            raw = "\n".repeat(blanks.saturating_sub(self.last_took_blank() as usize));
        }
        if !for_block_below {
            raw.push_str(&self.anchor_lines());
        }
        raw.push_str(&self.with_blank(l));
        // The title of a block is shown without its `.`
        let shown = if role == "ブロックの題" { l.trim_start().trim_start_matches('.') } else { l };
        let mut p = raw_para(role, raw, shown);
        if role == "横の区切り線" {
            // A rule is drawn as a line under an empty paragraph (screen and paper
            // alike); the source line stays in `raw_adoc`, which is what is written back
            // The colour is the one the template's `横の区切り線` style has (8A8A8A)
            let pen = crate::doc::BorderPen::parse("single", Some("6"), Some("1"), Some("8A8A8A"));
            p.border = crate::doc::ParaBorder { bottom: true, space_pt: 1.0, w_pt: 0.75, pens: [None, None, pen, None, None], ..Default::default() };
            p.runs.clear();
        }
        self.push(p);
        self.prev_is_body = false;
        self.prev_is_desc_list = false;
        if role == "ブロックの区切り" {
            self.block(l.trim_end());
        }
    }

    /// The lines of a block (`----` and the like) up to the mark that closes it.
    ///
    /// They are paragraphs, so they can be edited on the screen. Their letters are taken as they
    /// are: `*` in a block is no mark of bold text. An empty line is a paragraph too
    fn block(&mut self, mark: &str) {
        // The style of the lines comes from the `[source,python]` line right before the mark
        let spec: Option<String> = match self.doc.blocks.len().checked_sub(2).map(|i| &self.doc.blocks[i]) {
            Some(Block::Para(q)) if q.style_id.as_deref() == Some("指定の行") => Some(q.runs.iter().map(|r| r.text.as_str()).collect()),
            _ => None,
        };
        let style = block_inner_style(mark, spec.as_deref());
        let close = close_mark(mark);
        while let Some((_, l)) = self.lines.next() {
            let l = l.trim_end();
            if l == close {
                let raw = self.with_blank(l);
                self.push(raw_para("ブロックの区切り", raw, l));
                break;
            }
            self.push(Paragraph { raw_adoc: None, ..raw_para(style, String::new(), l) });
        }
    }

    /// The lines that stand alone and say something about the text around them. False when `l` is
    /// none of them
    fn mark_line(&mut self, l: &str, blanks: usize) -> Result<bool, String> {
        if l == "____" {
            self.in_quote = !self.in_quote;
        } else if l.starts_with("-- ") && self.text.as_ref().is_some_and(|(_, src)| src.starts_with('"')) {
            // The author of a quotation (`-- name, source` right after a paragraph that begins
            // with `"`)
            self.end_text()?;
            let raw = self.with_blank(l);
            self.push(raw_para("引用の作者", raw, l));
            self.prev_is_body = false;
        } else if l == "+" {
            // The next paragraph belongs to the item above. The number of empty lines before it
            // tells which level it belongs to
            self.end_text()?;
            let raw = format!("{}+", "\n".repeat(blanks.saturating_sub(self.last_took_blank() as usize)));
            self.push(raw_para("一覧の続き", raw, "+"));
            self.prev_is_body = false;
        } else if l == "<<<" {
            // Right after `[page-…]` it tells how that section begins
            if self.new_section.is_some() && self.new_section == self.doc.blocks.len().checked_sub(1) {
                if let Some(Block::Para(Paragraph { sect: Some(sect), .. })) = self.doc.blocks.last_mut() {
                    sect.continuous = false;
                }
                self.new_section = None;
            } else {
                self.page_break = true;
                self.break_at = self.doc.blocks.len();
            }
        } else if let Some(name) = l.strip_prefix("[[").and_then(|s| s.strip_suffix("]]")) {
            self.bookmarks.push(name.to_string());
        } else if let Some(name) = l
            .strip_prefix("[.")
            .and_then(|s| s.strip_suffix(']'))
            // (with other settings beside it, `[.output,subs=…]`, it is a line kept as written)
            .filter(|name| !name.is_empty() && !name.contains(['[', ']', '#', ' ', ',', '=']))
        {
            self.style = Some(name.to_string());
            self.style_blank = blanks;
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    // ---- Tables and pictures -----------------------------------------------

    /// The title line before a table is the name of the table
    fn take_title(&mut self) -> Option<String> {
        let prev = self.last_para().filter(|p| p.style_id.as_deref() == Some("ブロックの題"))?;
        let title: String = prev.runs.iter().map(|r| r.text.as_str()).collect();
        let title = Some(title.trim().to_string()).filter(|t| !t.is_empty())?;
        self.pop_lead();
        self.not_skipped(BLOCK_TITLE);
        Some(title)
    }

    /// The attribute line before a table (`[%header,cols="1,3"]`)
    fn line_before(&self) -> Option<TableLine> {
        let prev = self.last_para().filter(|p| p.style_id.as_deref() == Some("指定の行"))?;
        TableLine::read(prev.raw_adoc.as_deref().unwrap_or(""))
    }

    fn table(&mut self, n: usize) -> Result<(), String> {
        let src = self.table_source(n)?;
        // The number of columns comes from `[cols=…]` first: the text of an `a|` cell goes on in
        // the next lines, so the cells of the first line do not tell it
        let line = self.line_before();
        let mut t = parse_table_lines(&src.rows, &mut self.doc, &mut self.notes, line.as_ref())?;
        t.header_row |= src.heading_line && !src.no_header;
        // The line went into the table. Left where it is, it would be written twice
        if let Some(line) = line {
            self.pop_lead();
            if line.whole {
                self.not_skipped(BLOCK_SPEC);
            }
            line.give_to(&mut t);
        }
        keep_table_raw(&mut t, &src.body);
        if let Some(title) = self.take_title() {
            t.title = Some(title);
        }
        if let Some(role) = self.style.take() {
            t.role = Some(role);
        }
        self.doc.blocks.push(Block::Table(t));
        Ok(())
    }

    /// The lines up to the `|===` that closes the table of line `n`
    fn table_source(&mut self, n: usize) -> Result<TableSource<'s>, String> {
        let mut t = TableSource::default();
        // How many lines there were that are not empty
        let mut filled = 0usize;
        // In an `a|` cell (it goes on over the next lines)
        let mut in_block_cell = false;
        for (_, l) in self.lines.by_ref() {
            // (a full-width space is a letter: Japanese forms indent with it)
            let l = l.trim_end_matches([' ', '\t', '\r']);
            if is_table_delim(l) {
                return Ok(t);
            }
            t.body.push_str(l);
            t.body.push('\n');
            if !l.is_empty() {
                filled += 1;
                // A line with the head of a cell tells its kind again
                if let Some(a) = cell_kind(l) {
                    in_block_cell = a;
                }
                t.rows.push(l);
            } else if filled == 0 {
                t.no_header = true;
            } else if filled == 1 && !in_block_cell && !t.no_header {
                // (in an `a|` cell an empty line parts two paragraphs)
                t.heading_line = true;
            } else {
                t.rows.push(TABLE_BLANK_ROW);
            }
        }
        Err(format!("{} 行目: |=== が閉じていません", self.file_line(n)))
    }

    /// `table::file[…]`: a table kept in another file (a large table of a workbook). The
    /// title line and the `[.role]` before it belong to the table, as
    /// they do for a `|===` table
    fn outer_table(&mut self, n: usize, rest: &str) -> Result<(), String> {
        let (target, attrs) = split_macro_target(rest).ok_or_else(|| format!("{} 行目: table:: の形が読めません", self.file_line(n)))?;
        let external = ExternalTable { target: target.to_string(), attrs: attrs.to_string(), ..Default::default() };
        let t = Table { external: Some(external), title: self.take_title(), role: self.style.take(), ..Default::default() };
        self.doc.blocks.push(Block::Table(t));
        Ok(())
    }

    /// `image::file[…]`. The line is kept as it is written, because a document has no place for
    /// all that stands in `[…]`. A paragraph with an anchor, a style or a page break cannot be
    /// written back that way, so it is written like any other
    fn image(&mut self, n: usize, l: &str, rest: &str) -> Result<(), String> {
        let (path, attrs) = split_macro_target(rest).ok_or_else(|| format!("{} 行目: image:: の形が読めません", self.file_line(n)))?;
        let mut p = self.new_para();
        p.images_new.push(picture(None, Some(path)));
        if !attrs.trim().is_empty() && p.bookmarks.is_empty() && !p.page_break_before && p.style_id.is_none() {
            p.raw_adoc = Some(self.with_blank(l));
        }
        self.push(p);
        Ok(())
    }

    // ---- Text --------------------------------------------------------------

    /// A paragraph with what the lines before it said about it
    fn new_para(&mut self) -> Paragraph {
        // A bookmark made by an anchor `[[name]]` covers the paragraph after it:
        // the end is at `usize::MAX`, which means the end of the text (it is
        // fitted to the text at the first edit, and saving clamps it)
        let mut marks = Vec::new();
        for name in std::mem::take(&mut self.bookmarks) {
            let [s, e] = crate::BookmarkMark::pair(&name, usize::MAX);
            marks.insert(marks.iter().filter(|m: &&crate::BookmarkMark| m.start).count(), s);
            marks.push(e);
        }
        Paragraph {
            bookmarks: marks,
            page_break_before: std::mem::take(&mut self.page_break),
            style_id: self.style.take(),
            ..Default::default()
        }
    }

    /// Gives `p` the kind that the marks at the beginning of `l` say. The rest is its text
    fn kind_of<'l>(&self, l: &'l str, p: &mut Paragraph) -> &'l str {
        let t = l.trim_start();
        if let Some((level, text)) = heading_of(l) {
            p.style = ParaStyle::Heading(level);
            text
        } else if let Some((name, text)) = is_admon(l) {
            // `NOTE: text`. The style says which one it is, and the mark is not in the text
            p.style_id = Some(name.to_string());
            text
        } else if is_labelled(l) {
            // `item:: text`. The `::` stays in the text, so both sides can be edited on the
            // screen. A second list after an empty line gets the mark of a beginning
            let goes_on = self.prev_is_desc_list || !self.last_para().is_some_and(|q| q.style_id.as_deref().is_some_and(is_desc_list));
            p.style_id = Some(if goes_on { "説明のリスト" } else { DESC_LIST_START }.to_string());
            l
        } else if let Some((level, rest)) = is_bullet(t, '*') {
            // The number of marks is the level (`**`, `***`)
            p.list = ListKind::Bullet;
            p.indent = level;
            rest
        } else if let Some(rest) = is_dash_bullet(t) {
            // AsciiDoc takes `-` as well as `*`, on the first level only. The mark is remembered
            // and written back: Asciidoctor reads a mix of both as one list inside the other
            p.list = ListKind::Bullet;
            p.indent = 0;
            p.list_text = Some("-".to_string());
            rest
        } else if let Some((level, rest)) = is_bullet(t, '.') {
            p.list = ListKind::Number;
            p.indent = level;
            rest
        } else if let Some((mark, rest)) = is_numbered_marker(t) {
            // A list that states its numbers (`7.`, `a.`, `i)`, `IV)`): the mark is written back
            p.list = ListKind::Number;
            p.indent = 0;
            p.list_text = Some(mark.to_string());
            rest
        } else {
            l
        }
    }

    /// A heading, an item of a list, or text.
    ///
    /// **A line goes on with the paragraph before it** (AsciiDoc): an empty line ends a paragraph,
    /// the end of a line does not. No space is put between the lines of Japanese text. The items
    /// of lists, the notes (`NOTE: text`) and the paragraphs with a `[.name]` go on in the same
    /// way; a heading is one line
    fn text_line(&mut self, l: &str) -> Result<(), String> {
        let mut p = self.new_para();
        let body = self.kind_of(l, &mut p);
        if self.in_quote {
            p.style = ParaStyle::Quote;
        }
        let goes_on = self.prev_is_body
            && matches!(p.style, ParaStyle::Body | ParaStyle::Quote)
            && self.text.as_ref().is_none_or(|(i, _)| matches!(self.doc.blocks.get(*i), Some(Block::Para(q)) if q.style == p.style))
            && p.list == ListKind::None
            && p.bookmarks.is_empty()
            && p.style_id.is_none()
            && !p.page_break_before;
        self.prev_is_body = !matches!(p.style, ParaStyle::Heading(_) | ParaStyle::Title);
        self.prev_is_desc_list = p.style_id.as_deref().is_some_and(is_desc_list);
        self.prev_is_list_item = p.list != ListKind::None || self.prev_is_desc_list;
        if !goes_on {
            self.end_text()?;
        } else if let Some((_, src)) = self.text.as_mut() {
            // The spaces at its beginning say that it goes on; they are no text
            // (a full-width space is a letter)
            let body = body.trim_start_matches([' ', '\t']);
            // ` +` at the end of a line is a line break in the paragraph
            if let Some(head) = src.strip_suffix(" +") {
                src.truncate(head.len());
                src.push('\n');
            } else {
                src.push_str(seam_src(src, body));
            }
            src.push_str(body);
            return Ok(());
        }
        let body = if goes_on { body.trim_start_matches([' ', '\t']) } else { body };
        self.push(p);
        self.text = Some((self.doc.blocks.len() - 1, body.to_string()));
        Ok(())
    }

    /// Reads the text of the paragraph that ends here.
    ///
    /// **The whole paragraph is read at once, not line by line**: Asciidoctor looks for the marks
    /// in the paragraph as one text, so what stands before and after a mark counts across the
    /// lines (2026-09-02)
    fn end_text(&mut self) -> Result<(), String> {
        if let Some((at, src)) = self.text.take() {
            let runs = parse_inline(&src, &mut self.doc, &mut self.notes)?;
            if let Some(Block::Para(p)) = self.doc.blocks.get_mut(at) {
                p.runs = runs;
            }
        }
        Ok(())
    }

    fn finish(mut self) -> Result<(Document, Ledger), String> {
        self.end_text()?;
        self.place_break();
        // The paper of the last section, or the `:page-…:` of the head. Without either the
        // template decides
        if self.page.is_some() {
            self.doc.page = self.page;
        } else if self.doc.page.is_none() {
            self.doc.page = self.page_of_head()?;
        }
        Ok((self.doc, self.ledger))
    }
}
