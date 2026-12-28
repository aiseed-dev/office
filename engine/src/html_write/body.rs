//! The body of a page: the blocks of a document one after the other, as HTML

use super::*;
use crate::Paragraph;

/// The body and its parts (pictures, notes)
pub(super) fn build(doc: &Document) -> (String, Ctx) {
    let marked = doc.without_empty_marks();
    let doc = marked.as_ref().unwrap_or(doc);
    // What the cross references of the document point at
    let linked: std::collections::HashSet<&str> = doc
        .blocks
        .iter()
        .flat_map(|b| match b {
            Block::Para(p) => vec![p],
            Block::Table(t) => t.all_paragraphs(),
        })
        .flat_map(|p| &p.runs)
        .filter_map(|r| r.fmt.field.as_ref().map(|f| f.name.as_str()))
        .collect();
    let mut body = Body {
        doc,
        linked,
        has_title: !doc.props.title.is_empty(),
        o: String::new(),
        ctx: Ctx::default(),
        list: Vec::new(),
        in_dl: false,
        in_qanda: false,
        in_pre: false,
        in_toc: false,
        block: None,
        next_block_mark: None,
        next_lang: None,
        next_list: None,
        next_is_qanda: false,
    };
    body.title();
    for b in &doc.blocks {
        match b {
            // The look of a table is left to the CSS
            Block::Table(t) => {
                body.close_lists();
                let html = table_html(t, doc, &mut body.ctx);
                body.o.push_str(&html);
            }
            Block::Para(p) => body.para(p),
        }
    }
    body.end();
    (body.o, body.ctx)
}

fn text_of(p: &Paragraph) -> String {
    p.runs.iter().map(|r| r.text.as_str()).collect()
}

/// What has been written, and what is open at this place of it.
///
/// The elements of a list hold all their items, and those of a block all its lines, while the
/// document has one paragraph for each: they stay open from one paragraph to the next.
struct Body<'a> {
    doc: &'a Document,
    /// The names the cross references point at
    linked: std::collections::HashSet<&'a str>,
    has_title: bool,
    o: String,
    ctx: Ctx,
    /// The kinds of the lists that are open, one for each level. A deeper level goes into the
    /// item above it, which is what screen readers and folding look at
    list: Vec<ListKind>,
    /// In a labelled list (`dl`)
    in_dl: bool,
    /// In a list of questions and answers
    in_qanda: bool,
    /// In the element of a block
    in_pre: bool,
    /// In the lines of a table of contents (`nav`)
    in_toc: bool,
    /// The kind of the block that is open: `----` is code, `....` literal text, `====` an
    /// example, `****` a sidebar, `--` a container
    block: Option<&'static str>,
    /// The kind that a line such as `[NOTE]` gives the next block
    next_block_mark: Option<String>,
    /// The language that `[source,python]` gives the next block
    next_lang: Option<String>,
    /// The numbering of the next list (`[loweralpha]`, `[start=5]`)
    next_list: Option<(String, Option<String>)>,
    /// The next labelled list is one of questions and answers (`[qanda]`)
    next_is_qanda: bool,
}

impl Body<'_> {
    /// The title that is only in the properties of the document (one that came from docx); a
    /// title paragraph is written where it stands
    fn title(&mut self) {
        let title_para = self
            .doc
            .blocks
            .iter()
            .any(|b| matches!(b, Block::Para(p) if p.style == ParaStyle::Title));
        if self.has_title && !title_para {
            self.o.push_str(&format!("<h1 class=\"title\">{}</h1>\n", esc(&self.doc.props.title)));
        }
    }

    fn para(&mut self, p: &Paragraph) {
        let inner = format!("{}{}", imgs_html(p, &mut self.ctx), runs_html(&p.runs, self.doc, &mut self.ctx));
        if self.list_item(p, &inner) {
            return;
        }
        // The lines of a table of contents go into a `nav`: they are not body text
        let toc_line = matches!(p.style, ParaStyle::Toc(_) | ParaStyle::Tof);
        if toc_line != self.in_toc {
            self.o.push_str(if toc_line { "<nav class=\"toc\">\n" } else { "</nav>\n" });
            self.in_toc = toc_line;
        }
        let name = p.style_id.as_deref();
        if self.block_line(name, p) || self.own_element(name, p, &inner) {
            return;
        }
        if name == Some("指定の行") {
            self.attribute_line(p);
            return;
        }
        if name == Some("ブロックの区切り") || name == Some("一覧の続き") || self.labelled(name, p) {
            return;
        }
        self.close_labelled();
        self.close_lists();
        self.plain(p, &inner);
    }

    /// An item of a list. False when the paragraph is none
    fn list_item(&mut self, p: &Paragraph, inner: &str) -> bool {
        // An item of a checklist (`* [ ] to do`, `* [x] done`)
        let job = p.style_id.as_deref() == Some("チェック");
        let (kind, n, inner) = if job {
            let (level, item) = checklist_item(p);
            (ListKind::Bullet, level, std::borrow::Cow::Owned(item))
        } else {
            (p.list, p.indent as usize, std::borrow::Cow::Borrowed(inner))
        };
        if kind == ListKind::None {
            return false;
        }
        // Levels deeper than this one, with the item that holds them
        while self.list.len() > n + 1 {
            self.close_level();
        }
        if self.list.len() == n + 1 {
            if self.list[n] == kind {
                self.o.push_str("</li>\n");
            } else {
                self.close_level();
            }
        }
        // `list-style:none` is in the attribute, so that a checklist has no dots without CSS either
        let deco = if job { " style=\"list-style:none;padding-left:0\"" } else { "" };
        while self.list.len() < n + 1 {
            let opening = if kind == ListKind::Bullet {
                format!("<ul{deco}>\n")
            } else {
                // The numbering that was asked for is that of the outermost level. The others,
                // and a list without one, are numbered as office forms are: 1, (1), ア
                let given = if self.list.is_empty() { number_attr(self.next_list.take()) } else { String::new() };
                let attr = if given.is_empty() { form_level(self.list.len()) } else { given };
                format!("<ol{attr}>\n")
            };
            self.o.push_str(&opening);
            self.list.push(kind);
        }
        // The next item, or the end of the level, closes it
        self.o.push_str(&format!("  <li>{inner}"));
        true
    }

    /// A line inside a block (`----`, `====`, ...). Also notes the kind at the mark that opens
    /// one, and closes the block at the first paragraph after it. True when the line is written
    fn block_line(&mut self, name: Option<&str>, p: &Paragraph) -> bool {
        // The lines inside say no kind; it is known only from the mark above them
        if name == Some("ブロックの区切り") && self.block.is_none() {
            self.block = Some(match text_of(p).trim() {
                "...." => "literal",
                "====" => "example",
                "****" => "sidebar",
                "--" | "~~~~" => "open",
                "++++" => "pass",
                _ => "code",
            });
        }
        if !name.is_some_and(crate::adoc::is_block_inner) {
            if self.in_pre {
                self.o.push_str(&block_close(self.block, self.next_block_mark.as_deref()));
                self.in_pre = false;
                self.block = None;
                self.next_block_mark = None;
                self.next_lang = None;
            }
            return false;
        }
        // Comment blocks are not for the page
        if name == Some("覚え書きのブロック") {
            return true;
        }
        self.close_lists();
        self.close_dl();
        let text = text_of(p);
        let prose = inner_is_para(self.block);
        // In a block of prose an empty line divides paragraphs; it is not one itself
        if prose && text.trim().is_empty() {
            return true;
        }
        if self.in_pre {
            self.o.push_str(if prose { "</p>\n<p>" } else { "\n" });
        } else {
            self.o.push_str(&block_open(self.block, self.next_block_mark.as_deref(), self.next_lang.as_deref()));
            self.in_pre = true;
        }
        // A pass-through block holds HTML
        if self.block == Some("pass") {
            self.o.push_str(&text);
        } else {
            self.o.push_str(&esc(&text));
        }
        true
    }

    /// The paragraphs that have an element of their own: the title of a block, literal text, a
    /// rule and an admonition. The classes are those of Asciidoctor
    fn own_element(&mut self, name: Option<&str>, p: &Paragraph, inner: &str) -> bool {
        let html = match name {
            Some("ブロックの題") => format!(
                "<div class=\"title\" style=\"font-weight:bold;margin:1em 0 .3em\">{}</div>\n",
                esc(text_of(p).trim())
            ),
            Some("字下げ") => format!("<pre{CODE_STYLE}>{}</pre>\n", esc(&text_of(p))),
            Some("横の区切り線") => "<hr style=\"border:0;border-top:1px solid #d0d7de;margin:2em 0\">\n".to_string(),
            _ => match name.and_then(admon_kind) {
                Some(kind) => format!(
                    "<aside class=\"admonition {kind}\" role=\"note\"{}>{inner}</aside>\n",
                    admon_deco(kind)
                ),
                None => return false,
            },
        };
        self.close_lists();
        self.close_dl();
        self.o.push_str(&html);
        true
    }

    /// A line such as `[NOTE]`, `[source,python]`, `[loweralpha]` or `[qanda]`: what it says is
    /// for the block or the list that follows
    fn attribute_line(&mut self, p: &Paragraph) {
        let text = text_of(p);
        let inner = text.trim().trim_start_matches('[').trim_end_matches(']');
        if admon_kind(inner).is_some() {
            self.next_block_mark = Some(inner.to_string());
        }
        // `source` alone names no language
        let mut parts = inner.split(',').map(str::trim);
        if parts.next() == Some("source") {
            self.next_lang = parts.next().filter(|l| !l.is_empty()).map(str::to_string);
        }
        // The list before it ends here, else lists that are numbered differently become one
        if let Some(how) = number_style(inner) {
            self.close_lists();
            self.next_list = Some(how);
        }
        if inner.split(',').any(|x| x.trim() == "qanda") {
            self.close_dl();
            self.next_is_qanda = true;
        }
    }

    /// An entry of a labelled list (`label:: value`): `dt` and `dd` in one `dl`, or a question
    /// and its answer. False when the paragraph is none
    fn labelled(&mut self, name: Option<&str>, p: &Paragraph) -> bool {
        let first = name == Some("説明のリストの始め");
        // A list after an empty line is another list
        if first && (self.in_dl || self.in_qanda) {
            self.o.push_str(if self.in_qanda { "</ol>\n" } else { "</dl>\n" });
            self.in_dl = false;
            self.in_qanda = false;
        }
        if !first && name != Some("説明のリスト") {
            return false;
        }
        let text = text_of(p);
        let Some((label, _)) = text.split_once(":: ") else { return false };
        self.close_lists();
        if self.next_is_qanda && !self.in_qanda {
            self.o.push_str("<ol class=\"qanda\">\n");
            self.in_qanda = true;
            self.next_is_qanda = false;
        } else if !self.in_qanda && !self.in_dl {
            self.o.push_str("<dl>\n");
            self.in_dl = true;
        }
        let value = runs_html(&runs_from(&p.runs, label.len() + ":: ".len()), self.doc, &mut self.ctx);
        let label = esc(label.trim());
        // The look is in the elements themselves
        self.o.push_str(&if self.in_qanda {
            format!(
                "  <li><p style=\"font-weight:600;margin:0 0 .3em\">{label}</p>\
                 <p style=\"margin:0 0 .8em\">{value}</p></li>\n"
            )
        } else {
            format!(
                "  <dt style=\"font-weight:600\">{label}</dt>\
                 <dd style=\"margin:0 0 .6em 1.5em\">{value}</dd>\n"
            )
        });
        true
    }

    /// Any other paragraph, and the headings
    fn plain(&mut self, p: &Paragraph, inner: &str) {
        let tag = tag_of(p.style, self.has_title);
        let mut classes: Vec<String> = Vec::new();
        if p.style == ParaStyle::Title {
            classes.push("title".into());
        }
        if let ParaStyle::Toc(n) = p.style {
            classes.push(format!("toc{n}"));
        }
        if let Some(n) = &p.style_id {
            classes.push(class_of(n));
        }
        if p.page_break_before {
            classes.push("pagebreak".into());
        }
        let class = if classes.is_empty() { String::new() } else { format!(" class=\"{}\"", classes.join(" ")) };
        // The bookmark is the id, which the links of cross references point at. With more than
        // one, the others are empty spans, so that no name is lost
        let id = match p.bookmark_names().next() {
            Some(b) => format!(" id=\"{}\"", esc(b)),
            None => heading_target(p, &self.linked).map(|n| format!(" id=\"{}\"", esc(&n))).unwrap_or_default(),
        };
        let others: String = p.bookmark_names().skip(1).map(|b| format!("<span id=\"{}\"></span>", esc(b))).collect();
        self.o.push_str(&format!("<{tag}{id}{class}>{others}{inner}</{tag}>\n"));
    }

    /// Closes the innermost list and the item it is in
    fn close_level(&mut self) {
        if let Some(k) = self.list.pop() {
            self.o.push_str("</li>\n");
            self.o.push_str(if k == ListKind::Bullet { "</ul>\n" } else { "</ol>\n" });
        }
    }

    fn close_lists(&mut self) {
        while !self.list.is_empty() {
            self.close_level();
        }
    }

    fn close_dl(&mut self) {
        if self.in_dl {
            self.o.push_str("</dl>\n");
            self.in_dl = false;
        }
    }

    fn close_labelled(&mut self) {
        self.close_dl();
        if self.in_qanda {
            self.o.push_str("</ol>\n");
            self.in_qanda = false;
        }
    }

    /// Closes what is still open, and writes the notes. A note leads back to its place
    fn end(&mut self) {
        if self.in_pre {
            self.o.push_str(&block_close(self.block, self.next_block_mark.as_deref()));
        }
        self.close_lists();
        self.close_labelled();
        if self.in_toc {
            self.o.push_str("</nav>\n");
        }
        if self.ctx.notes.is_empty() {
            return;
        }
        self.o.push_str("<ol class=\"footnotes\">\n");
        for (i, t) in self.ctx.notes.iter().enumerate() {
            let n = i + 1;
            self.o.push_str(&format!("  <li id=\"fn{n}\">{} <a href=\"#fnref{n}\">↩</a></li>\n", esc(t)));
        }
        self.o.push_str("</ol>\n");
    }
}

/// The level of an item of a checklist, and its HTML with the box
fn checklist_item(p: &Paragraph) -> (usize, String) {
    let text = text_of(p);
    // The mark is `*`, or `-` as Markdown has it
    let mark = text.chars().next().unwrap_or('*');
    let marks = text.chars().take_while(|c| *c == mark).count().max(1);
    let rest = text.trim_start_matches(mark).trim_start();
    let (done, body) = match rest.strip_prefix("[x] ").or_else(|| rest.strip_prefix("[X] ")) {
        Some(r) => (true, r),
        None => (false, rest.trim_start_matches("[ ] ")),
    };
    let check = if done {
        "<input type=\"checkbox\" checked disabled \
         style=\"margin-right:.5em\">"
    } else {
        "<input type=\"checkbox\" disabled style=\"margin-right:.5em\">"
    };
    (marks - 1, format!("{check}{}", esc(body)))
}

/// The runs from the byte `from` of their text on, without the blanks at their start. A run
/// without text at that place (a field to fill in, a note) stays
fn runs_from(runs: &[Run], from: usize) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    let mut at = 0usize;
    for r in runs {
        let end = at + r.text.len();
        if end > from || at >= from {
            let mut r2 = r.clone();
            if at < from {
                r2.text = r.text[from - at..].to_string();
            }
            out.push(r2);
        }
        at = end;
    }
    if let Some(first) = out.first_mut() {
        first.text = first.text.trim_start().to_string();
    }
    out
}
