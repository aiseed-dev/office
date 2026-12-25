//! A text document of the model written as an odt (ODF 1.3).
//!
//! The reader (`crate::read`) works the styles of an odt out and leaves the
//! result on every paragraph and run, and carries the named styles as the file
//! defines them (`Document::styles`, `StyleInfo::odf`). This writer puts the
//! named styles back into `styles.xml` with their properties, and writes what a
//! paragraph or a run says *over* the style it names as an *automatic style*
//! (`office:automatic-styles`), one style for each distinct set of
//! properties; what the style already says is not said again. A document that
//! was not read from an odt has no definitions to put back: its named styles
//! are a small fixed set (Standard, Heading 1 to 9, Title and so on) with no
//! properties of their own, and its paragraphs say everything. The page, its
//! header and footer are written the way LibreOffice
//! writes them (`style:page-layout` and `style:master-page`), and the lists
//! of characters that may not begin or end a line go to `settings.xml`.
//!
//! What the model holds and ODF cannot say is not written; the writer returns
//! it in [`WriteReport`], so that the app can tell the user (the same road as
//! what the reader could not read).
//!
//! The XML follows what LibreOffice's `xmloff` writes (`XMLTextParagraphExport`,
//! `XMLTextStyleContext`, `XMLPageExport`); only the names and the order of
//! attributes are copied, not the code.

mod block;
mod changes;
mod draw;
mod edit;
mod keep;
mod page;
mod styles;
mod text;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fmt::Write as _;
use std::io::{Seek, Write};
use std::rc::Rc;
use std::sync::Arc;

use typeset::{Document, Footnote};

/// What was left out when a document was written
#[derive(Debug, Default, Clone)]
pub struct WriteReport {
    /// One line for each kind of thing that the model holds and the odt does
    /// not get (in the words of the notes the readers give: `…(odt に書けない。保存で失われる)`)
    pub notes: Vec<String>,
    /// What was not edited is as the file had it, with the parts the model does not hold
    pub kept: bool,
}

/// The namespaces of the three XML parts
pub(crate) const NS: &str = concat!(
    r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" "#,
    r#"xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" "#,
    r#"xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" "#,
    r#"xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" "#,
    r#"xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" "#,
    r#"xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" "#,
    r#"xmlns:xlink="http://www.w3.org/1999/xlink" "#,
    r#"xmlns:dc="http://purl.org/dc/elements/1.1/" "#,
    r#"xmlns:meta="urn:oasis:names:tc:opendocument:xmlns:meta:1.0" "#,
    r#"xmlns:number="urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0" "#,
    r#"xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" "#,
    r#"xmlns:chart="urn:oasis:names:tc:opendocument:xmlns:chart:1.0" "#,
    r#"xmlns:dr3d="urn:oasis:names:tc:opendocument:xmlns:dr3d:1.0" "#,
    r#"xmlns:math="http://www.w3.org/1998/Math/MathML" "#,
    r#"xmlns:form="urn:oasis:names:tc:opendocument:xmlns:form:1.0" "#,
    r#"xmlns:script="urn:oasis:names:tc:opendocument:xmlns:script:1.0" "#,
    r#"xmlns:config="urn:oasis:names:tc:opendocument:xmlns:config:1.0" "#,
    r#"xmlns:ooo="http://openoffice.org/2004/office" "#,
    r#"xmlns:ooow="http://openoffice.org/2004/writer" "#,
    r#"xmlns:oooc="http://openoffice.org/2004/calc" "#,
    r#"xmlns:loext="urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0" "#,
    r#"xmlns:xhtml="http://www.w3.org/1999/xhtml" "#,
    r#"xmlns:drawooo="http://openoffice.org/2010/draw" "#,
    r#"office:version="1.3""#
);

/// The automatic styles of one XML part, each once
#[derive(Default)]
pub(crate) struct AutoStyles {
    xml: Vec<String>,
    names: HashMap<String, String>,
}

/// The state while a document is written
pub(crate) struct W<'a> {
    pub doc: &'a Document,
    /// The pictures that the text of a box uses, by the relationship the text names them by
    /// (`crate::BOX_PICTURE`)
    pub(crate) box_media: BTreeMap<String, std::sync::Arc<Vec<u8>>>,
    /// Automatic styles of `content.xml` and of `styles.xml` (a header or a
    /// footer is written in `styles.xml`)
    content: AutoStyles,
    styles: AutoStyles,
    /// Whether the styles go to `styles.xml` now
    pub in_styles: bool,
    /// The faces used, for `office:font-face-decls`
    /// The faces declared: the name of the declaration, the family, the family type and the pitch
    pub fonts: BTreeMap<String, (String, String, String)>,
    /// Counters of the names of automatic styles, by prefix
    counters: HashMap<String, u32>,
    /// The list styles by the key of the list
    pub lists: block::Lists,
    /// The pictures: path in the package, the data, the media type
    pub pictures: Vec<(String, Arc<Vec<u8>>, &'static str)>,
    pub notes: Vec<String>,
    pub tables: u32,
    /// Footnotes and endnotes counted in the order of the text
    pub note_count: [usize; 2],
    pub tracked: changes::Tracked,
    pub next_frame: u32,
    /// Styles that stand among the named ones and that the writer makes: the gradients the shapes
    /// of the model use (`draw:gradient`) and the character styles of the marks of numbered
    /// levels (`label|…`), each with the key it is known by. They stand in `styles.xml` once the
    /// content is written
    pub gradients: Vec<(String, String)>,
    /// The names of the bookmarks by the id of their marks, for those that have both marks
    pub bookmarks: HashMap<String, String>,
    pub next_comment: u32,
    /// The master page (and the page number) that the next paragraph or table starts
    pub pending_master: Option<(String, Option<i32>)>,
    /// The default style as it is written (`default_style`)
    pub default_xml: String,
    /// The styles of the output seen as the reader sees styles, to work out what a named style
    /// says in the terms of the model (a document read from an odt)
    pub conv: Option<crate::Conv>,
    /// What each named paragraph style says, and what the styles say for a run (paragraph
    /// style, character style)
    pub para_bases: HashMap<String, Rc<text::ParaBase>>,
    pub run_bases: HashMap<(String, Option<String>), Rc<text::RunBase>>,
    /// The named paragraph style the paragraph being written stands on, when the output defines it
    pub cur_para: Option<String>,
    /// The built-in styles (`pool.rs`) that paragraphs stand on and the document does not define:
    /// the output defines them, because LibreOffice does not look up a style it is not given
    pub used_pool: BTreeSet<String>,
    /// The paragraph styles the paragraphs stand on whose definitions are the writer's fixed
    /// ones (Header, Contents 1, ...): a document read from an odt gets those it uses only
    pub used_fixed: BTreeSet<String>,
    /// The table to be written next starts a page
    pub break_next_table: bool,
    /// The text being written is the text of a shape of a docx. LibreOffice does not use the named
    /// styles of the document there (26.8.3.1, 2026-12-26: a title of 40pt by its style came
    /// out in 12pt), so each paragraph and run says all it has
    pub in_shape: bool,
    /// The place of the drawings of a docx in the drawing order, by `behindDoc` and
    /// `relativeHeight`: the ones behind the text, the ones in the lines, the ones in front
    /// (`draw:z-index` is one order for all of them)
    pub z_order: BTreeMap<(bool, i32), i32>,
    pub z_line: i32,
    /// The styles and defaults of the document without its text ([`W::box_look`])
    pub box_shell: Option<Box<Document>>,
    // What follows is set when only some blocks of a file are written again (`keep.rs`)
    /// The names and ids the file has. New ones are not among them
    pub taken: HashSet<String>,
    /// The names of the tables that are written again, in order
    pub table_names: VecDeque<String>,
    /// The ids of the footnotes and of the endnotes that are written again, in order
    pub note_ids: [VecDeque<String>; 2],
}

impl<'a> W<'a> {
    fn new(doc: &'a Document) -> W<'a> {
        W {
            doc,
            box_media: BTreeMap::new(),
            content: AutoStyles::default(),
            styles: AutoStyles::default(),
            in_styles: false,
            fonts: BTreeMap::new(),
            counters: HashMap::new(),
            lists: block::Lists::default(),
            pictures: Vec::new(),
            notes: Vec::new(),
            tables: 0,
            note_count: [0, 0],
            tracked: changes::Tracked::default(),
            next_frame: 0,
            gradients: Vec::new(),
            bookmarks: bookmark_names(doc),
            next_comment: 0,
            pending_master: None,
            break_next_table: false,
            in_shape: false,
            z_order: BTreeMap::new(),
            z_line: 0,
            box_shell: None,
            default_xml: String::new(),
            conv: None,
            para_bases: HashMap::new(),
            run_bases: HashMap::new(),
            cur_para: None,
            used_pool: BTreeSet::new(),
            used_fixed: BTreeSet::new(),
            taken: HashSet::new(),
            table_names: VecDeque::new(),
            note_ids: Default::default(),
        }
    }

    /// Write the default style, and make the styles of the output known to the reader's way of
    /// seeing styles (LibreOffice's built-in ones, the default style, and the definitions the
    /// document carries)
    fn init_styles(&mut self) {
        self.default_xml = self.default_style();
        if !self.doc.odf_source {
            return;
        }
        let mut st = crate::styles::Styles::default();
        st.add_builtin(&crate::xml::parse(&crate::pool::styles_xml()));
        let mut x = format!("<office:document-styles>{}<office:styles>{}", self.font_decls(), self.default_xml);
        for s in &self.doc.styles {
            if let Some(d) = &s.odf {
                x.push_str(&d.xml);
            }
        }
        x.push_str("</office:styles></office:document-styles>");
        st.add(&crate::xml::parse(&x));
        // The definitions carry tab stops counted from the margin: the output says so
        let mut conv = crate::Conv::for_styles(st, false);
        conv.doc.lang_asian = Some(self.doc.lang_asian.clone().unwrap_or_else(|| "ja-JP".to_string()));
        self.conv = Some(conv);
    }

    /// Say that something of the model is not written (once)
    pub fn note(&mut self, what: &str) {
        if !self.notes.iter().any(|n| n == what) {
            self.notes.push(what.to_string());
        }
    }

    /// The next name `prefix` + number
    pub fn fresh(&mut self, prefix: &str) -> String {
        let n = self.counters.entry(prefix.to_string()).or_insert(0);
        loop {
            *n += 1;
            let name = format!("{prefix}{n}");
            if !self.taken.contains(&name) {
                return name;
            }
        }
    }

    /// An automatic style, made once for each distinct content. `attrs` are
    /// the attributes after the name and the family; `inner` is what is in it
    pub fn auto_style(&mut self, family: &str, prefix: &str, parent: Option<&str>, attrs: &str, inner: &str) -> String {
        let key = format!("{family}|{}|{attrs}|{inner}", parent.unwrap_or(""));
        let known = if self.in_styles { self.styles.names.get(&key) } else { self.content.names.get(&key) };
        if let Some(n) = known {
            return n.clone();
        }
        let name = self.fresh(prefix);
        let mut x = format!(r#"<style:style style:name="{name}" style:family="{family}""#);
        if let Some(p) = parent {
            let _ = write!(x, r#" style:parent-style-name="{}""#, esc(p));
        }
        x.push_str(attrs);
        if inner.is_empty() {
            x.push_str("/>");
        } else {
            let _ = write!(x, ">{inner}</style:style>");
        }
        let t = if self.in_styles { &mut self.styles } else { &mut self.content };
        t.xml.push(x);
        t.names.insert(key, name.clone());
        name
    }

    /// Put a piece of XML in the automatic styles that is not a `style:style`
    /// (a list style, a page layout)
    pub fn raw_auto(&mut self, key: String, name_prefix: &str, make: impl FnOnce(&str) -> String) -> String {
        let known = if self.in_styles { self.styles.names.get(&key) } else { self.content.names.get(&key) };
        if let Some(n) = known {
            return n.clone();
        }
        let name = self.fresh(name_prefix);
        let x = make(&name);
        let t = if self.in_styles { &mut self.styles } else { &mut self.content };
        t.xml.push(x);
        t.names.insert(key, name.clone());
        name
    }

    pub(crate) fn styles_push(&mut self, x: String) {
        self.styles.xml.push(x);
    }

    pub(crate) fn content_push(&mut self, x: String) {
        self.content.xml.push(x);
    }

    /// Say what the model holds and the odt does not get
    pub(crate) fn unwritten_notes(&mut self) {
        let doc = self.doc;
        if !doc.shapes.is_empty() || !doc.ink.is_empty() {
            self.note("ページに貼り付く図形・手描きの線(odt に書けない。保存で失われる)");
        }
        if !doc.macro_parts.is_empty() {
            self.note(&format!("マクロ({}。実行せず、保存でも書かない。保存で失われる)", book::macros::describe(&doc.macro_parts)));
        }
        if doc.watermark.is_some() {
            self.note("透かし(odt に書いていない。保存で失われる)");
        }
        // Only the read-only protection has an ODF counterpart (the setting `LoadReadonly`); the
        // other kinds of Word's protection (comments only, tracked changes only, forms only)
        // are not written
        if doc.protection.as_deref().is_some_and(|p| p != "readOnly") {
            self.note("文書の保護(読み取り専用の他は odt に書いていない。保存で失われる)");
        }
        let (mut fields, mut east, mut fit, mut rtl, mut pchange, mut tchange, mut float) =
            (false, false, false, false, false, false, false);
        for_each_para(doc, &mut |p| {
            // The instructions of a docx field that ODF has no field for; a date, a time and an
            // input field are written as fields, the page numbers as the marks of the page
            fields |= p.field_spans().iter().any(|f| !matches!(typeset::FieldInstr::parse(&f.instr).name.as_str(), "DATE" | "TIME" | "FILLIN" | "PAGE" | "NUMPAGES"));
            pchange |= p.rev.ppr_change.is_some() || p.rev.mark_rpr_change.is_some() || !p.rev.num.is_empty();
            for r in &p.runs {
                east |= r.fmt.east_asian.is_some();
                fit |= r.fmt.fit_text.is_some();
                rtl |= r.fmt.rtl;
            }
            if let Some(t) = &p.nested {
                tchange |= !t.revs.is_empty();
                float |= t.float_pos.is_some();
            }
        });
        for b in &doc.blocks {
            if let typeset::Block::Table(t) = b {
                tchange |= !t.revs.is_empty();
                float |= t.float_pos.is_some();
            }
        }
        if fields {
            self.note("フィールドの命令(odt に書いていない。今の字だけが残る。保存で失われる)");
        }
        if east {
            self.note("縦中横・組み文字(odt に書いていない。保存で失われる)");
        }
        if fit {
            self.note("文字幅の合わせ込み(odt に書いていない。保存で失われる)");
        }
        if rtl {
            self.note("右から左へ並ぶ字(odt に書いていない。保存で失われる)");
        }
        if pchange || tchange {
            self.note("段落・表の書式の変更の記録(odt に書いていない。保存で失われる)");
        }
        if float {
            self.note("浮かぶ表の位置(odt に書いていない。保存で失われる)");
        }
    }

    /// Declare a face for the Western slot (`style:font-name`) or the East Asian one
    /// (`style:font-name-asian`) and give back the name of the declaration. A file often declares
    /// a face twice, once for each slot, with another family type; the second declaration then
    /// has the name with a 1 after it, as LibreOffice names it
    pub fn font(&mut self, name: &str, asian: bool) -> String {
        // (A declaration that names no family: the face is stated, and it is none)
        if name.is_empty() {
            self.fonts.entry("F".into()).or_insert_with(|| (String::new(), "system".into(), "variable".into()));
            return "F".into();
        }
        let find = |asian: bool| self.doc.odf_fonts.iter().find(|f| f.family == name && f.asian == asian);
        let (mine, other) = (find(asian), find(!asian));
        let kind = |f: Option<&typeset::FontDecl>| f.map(|f| (f.generic.clone(), f.pitch.clone())).unwrap_or_default();
        let decl = match (mine, other) {
            (Some(m), Some(o)) if asian && !m.generic.is_empty() && !o.generic.is_empty() && (m.generic != o.generic || m.pitch != o.pitch) => format!("{name}1"),
            _ => name.to_string(),
        };
        let (generic, pitch) = kind(mine.or(other));
        let e = self.fonts.entry(decl.clone()).or_insert_with(|| (name.to_string(), String::new(), String::new()));
        if e.1.is_empty() && !generic.is_empty() {
            e.1 = generic;
            e.2 = pitch;
        }
        decl
    }

    fn font_decls(&self) -> String {
        let mut s = String::from("<office:font-face-decls>");
        for (decl, (f, generic, pitch)) in &self.fonts {
            let fam = if f.chars().any(|c| !c.is_ascii_alphanumeric() && c != '-') { format!("'{f}'") } else { f.clone() };
            let mut extra = String::new();
            if !generic.is_empty() {
                let _ = write!(extra, r#" style:font-family-generic="{}""#, esc(generic));
            }
            if !pitch.is_empty() {
                let _ = write!(extra, r#" style:font-pitch="{}""#, esc(pitch));
            }
            let _ = write!(s, r#"<style:font-face style:name="{}" svg:font-family="{}"{extra}/>"#, esc(decl), esc(&fam));
        }
        s.push_str("</office:font-face-decls>");
        s
    }

    /// The note with this id, in the order of the document
    pub fn footnote(&self, id: &str, endnote: bool) -> Option<&'a Footnote> {
        self.doc.footnotes.iter().find(|f| f.id == id && f.endnote == endnote)
    }
}

/// What the caller says about how to write
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Recording of changes is on (`text:track-changes` of the list of changes)
    pub record_changes: bool,
}

/// Every paragraph of the document: the body, the cells, the notes, the headers and footers
fn for_each_para(doc: &Document, f: &mut dyn FnMut(&typeset::Paragraph)) {
    fn table(t: &typeset::Table, f: &mut dyn FnMut(&typeset::Paragraph)) {
        for c in t.rows.iter().flatten() {
            for p in &c.paragraphs {
                para(p, f);
            }
        }
    }
    fn para(p: &typeset::Paragraph, f: &mut dyn FnMut(&typeset::Paragraph)) {
        f(p);
        if let Some(t) = &p.nested {
            table(t, f);
        }
    }
    fn blocks(b: &[typeset::Block], f: &mut dyn FnMut(&typeset::Paragraph)) {
        for b in b {
            match b {
                typeset::Block::Para(p) => para(p, f),
                typeset::Block::Table(t) => table(t, f),
            }
        }
    }
    blocks(&doc.blocks, f);
    for h in [Some(&doc.header), Some(&doc.footer), doc.first_header.as_ref(), doc.first_footer.as_ref(), doc.even_header.as_ref(), doc.even_footer.as_ref()].into_iter().flatten() {
        h.paragraphs.iter().for_each(|p| para(p, f));
        blocks(&h.blocks, f);
    }
    for n in &doc.footnotes {
        n.paragraphs.iter().for_each(|p| para(p, f));
    }
}

/// The names of the bookmarks that have a start and an end, by the id of the marks
fn bookmark_names(doc: &Document) -> HashMap<String, String> {
    let mut starts: HashMap<String, String> = HashMap::new();
    let mut ends: BTreeSet<String> = BTreeSet::new();
    fn walk_para(p: &typeset::Paragraph, starts: &mut HashMap<String, String>, ends: &mut BTreeSet<String>) {
        for m in p.bookmarks.iter().filter(|m| m.is_bookmark()) {
            if m.start {
                starts.insert(m.id.clone(), m.name.clone());
            } else {
                ends.insert(m.id.clone());
            }
        }
        if let Some(t) = &p.nested {
            walk_table(t, starts, ends);
        }
    }
    fn walk_table(t: &typeset::Table, starts: &mut HashMap<String, String>, ends: &mut BTreeSet<String>) {
        for c in t.rows.iter().flatten() {
            c.paragraphs.iter().for_each(|p| walk_para(p, starts, ends));
        }
    }
    fn walk_blocks(b: &[typeset::Block], starts: &mut HashMap<String, String>, ends: &mut BTreeSet<String>) {
        for b in b {
            match b {
                typeset::Block::Para(p) => walk_para(p, starts, ends),
                typeset::Block::Table(t) => walk_table(t, starts, ends),
            }
        }
    }
    walk_blocks(&doc.blocks, &mut starts, &mut ends);
    for h in [&doc.header, &doc.footer] {
        h.paragraphs.iter().for_each(|p| walk_para(p, &mut starts, &mut ends));
        walk_blocks(&h.blocks, &mut starts, &mut ends);
    }
    for f in &doc.footnotes {
        f.paragraphs.iter().for_each(|p| walk_para(p, &mut starts, &mut ends));
    }
    starts.retain(|id, name| ends.contains(id) && !name.is_empty());
    starts
}

/// The attribute that holds the value of a variable or a user field of a type
pub(crate) fn value_attr(kind: &str) -> &'static str {
    match kind {
        "float" | "percentage" | "currency" => "office:value",
        "boolean" => "office:boolean-value",
        "date" => "office:date-value",
        "time" => "office:time-value",
        _ => "office:string-value",
    }
}

/// The variables and the user fields the fields of the document use, for their declarations:
/// the variables (name, type), and the user fields (name, type, value)
fn variables_of(doc: &Document) -> (BTreeMap<String, String>, BTreeMap<String, (String, String)>) {
    let mut vars = BTreeMap::new();
    let mut users = BTreeMap::new();
    let mut para = |p: &typeset::Paragraph| {
        for m in p.fields.iter().filter(|m| m.part == typeset::FieldPart::Begin) {
            let f = typeset::FieldInstr::parse(&m.instr);
            let (Some(name), kind) = (f.args.first().cloned(), f.arg_of("t").unwrap_or("string").to_string()) else { continue };
            match f.name.as_str() {
                "SET" | "DOCVARIABLE" => {
                    vars.entry(name).or_insert(kind);
                }
                "DOCPROPERTY" => {
                    users.entry(name).or_insert((kind, f.arg_of("v").unwrap_or_default().to_string()));
                }
                _ => {}
            }
        }
    };
    fn blocks(b: &[typeset::Block], para: &mut dyn FnMut(&typeset::Paragraph)) {
        for b in b {
            match b {
                typeset::Block::Para(p) => {
                    para(p);
                    if let Some(t) = &p.nested {
                        table(t, para);
                    }
                }
                typeset::Block::Table(t) => table(t, para),
            }
        }
    }
    fn table(t: &typeset::Table, para: &mut dyn FnMut(&typeset::Paragraph)) {
        for c in t.rows.iter().flatten() {
            for p in &c.paragraphs {
                para(p);
                if let Some(t) = &p.nested {
                    table(t, para);
                }
            }
        }
    }
    blocks(&doc.blocks, &mut para);
    let mut parts: Vec<&typeset::HeadFoot> = vec![&doc.header, &doc.footer];
    parts.extend(doc.first_header.iter().chain(doc.first_footer.iter()));
    parts.extend(doc.even_header.iter().chain(doc.even_footer.iter()));
    for h in doc.sect_hf.values() {
        parts.extend([&h.header, &h.footer]);
        parts.extend(h.first_header.iter().chain(h.first_footer.iter()));
        parts.extend(h.even_header.iter().chain(h.even_footer.iter()));
    }
    for h in parts {
        h.paragraphs.iter().for_each(&mut para);
        blocks(&h.blocks, &mut para);
    }
    for f in &doc.footnotes {
        f.paragraphs.iter().for_each(&mut para);
    }
    (vars, users)
}

/// Write an odt
pub fn write<D: Write + Seek>(doc: &Document, dst: D) -> Result<WriteReport, String> {
    write_with(doc, dst, &Options::default())
}

/// Write an odt with options
pub fn write_with<D: Write + Seek>(doc: &Document, mut dst: D, opts: &Options) -> Result<WriteReport, String> {
    // A document read from an odt keeps what was not edited as the file had it
    if let Some((bytes, rep)) = keep::save(doc, opts) {
        dst.write_all(&bytes).map_err(|e| e.to_string())?;
        return Ok(rep);
    }
    write_whole(doc, dst, opts)
}

/// Write the whole package anew from the model
fn write_whole<D: Write + Seek>(doc: &Document, dst: D, opts: &Options) -> Result<WriteReport, String> {
    let mut w = W::new(doc);
    w.init_styles();
    w.tracked.record = opts.record_changes;
    w.order_drawings();
    // Order matters for the names only: the body first, then the page (it
    // writes the header and footer, which go to styles.xml)
    let body = w.body();
    let masters = w.page_styles();
    w.finish_lists();
    w.unwritten_notes();
    let content = w.content_xml(&body);
    let styles = w.styles_xml(&masters);
    let meta = meta_xml(doc);
    let settings = settings_xml(doc);

    let mut z = zip::ZipWriter::new(dst);
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let packed = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut put = |name: &str, opts, data: &[u8]| -> Result<(), String> {
        z.start_file(name, opts).map_err(|e| e.to_string())?;
        z.write_all(data).map_err(|e| e.to_string())
    };
    // The mimetype comes first and unpacked (ODF 1.3 part 2, 3.3)
    // A save to `.ott` writes the template type (ODF 1.3 part 3, 3.1)
    let mime = if book::macros::target_extension().is_some_and(|e| e == "ott") {
        "application/vnd.oasis.opendocument.text-template"
    } else {
        "application/vnd.oasis.opendocument.text"
    };
    put("mimetype", stored, mime.as_bytes())?;
    put("content.xml", packed, content.as_bytes())?;
    put("styles.xml", packed, styles.as_bytes())?;
    put("meta.xml", packed, meta.as_bytes())?;
    put("settings.xml", packed, settings.as_bytes())?;
    for (path, data, _) in &w.pictures {
        put(path, stored, data)?;
    }
    let mut m = String::from(concat!(
        r#"<?xml version="1.0" encoding="UTF-8"?>"#,
        r#"<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.3">"#,
    ));
    let _ = write!(m, r#"<manifest:file-entry manifest:full-path="/" manifest:version="1.3" manifest:media-type="{mime}"/>"#);
    m.push_str(concat!(
        r#"<manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/>"#,
        r#"<manifest:file-entry manifest:full-path="styles.xml" manifest:media-type="text/xml"/>"#,
        r#"<manifest:file-entry manifest:full-path="meta.xml" manifest:media-type="text/xml"/>"#,
        r#"<manifest:file-entry manifest:full-path="settings.xml" manifest:media-type="text/xml"/>"#,
    ));
    for (path, _, mime) in &w.pictures {
        let _ = write!(m, r#"<manifest:file-entry manifest:full-path="{path}" manifest:media-type="{mime}"/>"#);
    }
    m.push_str("</manifest:manifest>");
    put("META-INF/manifest.xml", packed, m.as_bytes())?;
    z.finish().map_err(|e| e.to_string())?;
    Ok(WriteReport { notes: w.notes, kept: false })
}

/// Write an odt into memory
pub fn write_bytes(doc: &Document) -> Result<(Vec<u8>, WriteReport), String> {
    write_bytes_with(doc, &Options::default())
}

/// Write an odt into memory with options
pub fn write_bytes_with(doc: &Document, opts: &Options) -> Result<(Vec<u8>, WriteReport), String> {
    let mut buf = std::io::Cursor::new(Vec::new());
    let rep = write_with(doc, &mut buf, opts)?;
    Ok((buf.into_inner(), rep))
}

impl W<'_> {
    fn content_xml(&mut self, body: &str) -> String {
        let mut s = format!(r#"<?xml version="1.0" encoding="UTF-8"?><office:document-content {NS}>"#);
        s.push_str(&self.font_decls());
        s.push_str("<office:automatic-styles>");
        for x in &self.content.xml {
            s.push_str(x);
        }
        s.push_str("</office:automatic-styles><office:body><office:text>");
        s.push_str(body);
        s.push_str("</office:text></office:body></office:document-content>");
        s
    }

    fn styles_xml(&mut self, masters: &str) -> String {
        let doc = self.doc;
        let mut s = format!(r#"<?xml version="1.0" encoding="UTF-8"?><office:document-styles {NS}>"#);
        // (The definitions declare their faces, so they come before the list of faces)
        let default = self.default_xml.clone();
        let defs = self.style_defs();
        // (The default style of shapes)
        let mut drawing = String::new();
        for d in doc.odf_draw_defs.iter().filter(|d| d.xml.starts_with(DEFAULT_STYLE) && !WRITTEN_DEFAULTS.iter().any(|f| is_default(&d.xml, f))) {
            drawing.push_str(&self.with_declared_faces(&d.xml));
        }
        s.push_str(&self.font_decls());
        s.push_str("<office:styles>");
        s.push_str(&default);
        s.push_str(&defs);
        s.push_str(&notes_configuration(doc, (doc.footnotes.iter().any(|f| !f.endnote), doc.footnotes.iter().any(|f| f.endnote)), &self.doc.styles));
        s.push_str(&drawing);
        for d in doc.odf_draw_defs.iter().filter(|d| !d.xml.starts_with(DEFAULT_STYLE)) {
            match &d.picture {
                Some(b) => {
                    let path = self.picture(b);
                    s.push_str(&d.xml.replace("{PIC}", &path));
                }
                None => s.push_str(&d.xml),
            }
        }
        for (_, x) in &self.gradients {
            s.push_str(x);
        }
        // The mode of the line grid (LibreOffice takes a file that says nothing for squared mode)
        if !doc.odf_grid_squared {
            s.push_str(r#"<style:default-page-layout><style:page-layout-properties style:layout-grid-standard-mode="true"/></style:default-page-layout>"#);
        }
        s.push_str("</office:styles><office:automatic-styles>");
        for x in &self.styles.xml {
            s.push_str(x);
        }
        s.push_str("</office:automatic-styles><office:master-styles>");
        s.push_str(masters);
        s.push_str("</office:master-styles></office:document-styles>");
        s
    }

    /// The named styles: the definitions of an odt that was read, as its file has them, and the
    /// fixed set the writer needs besides
    fn style_defs(&mut self) -> String {
        let doc = self.doc;
        let mut s = String::new();
        let mut have: BTreeSet<(&'static str, String)> = BTreeSet::new();
        if doc.odf_source {
            for si in &doc.styles {
                let Some(d) = &si.odf else { continue };
                let family = match si.kind.as_str() {
                    "paragraph" => "paragraph",
                    "character" => "text",
                    _ => "list",
                };
                have.insert((family, si.id.clone()));
                // (What the model changed of the definition after reading goes into it)
                let xml = edit::definition(si, &d.xml, &d.read_look, &d.read_para);
                let x = self.with_declared_faces(&xml);
                s.push_str(&x);
            }
        }
        if !doc.odf_source {
            let x = self.docx_defs(&mut have);
            s.push_str(&x);
        }
        // The built-in styles the paragraphs stand on, the parents first
        if let Some(conv) = self.conv.as_ref() {
            let mut order: Vec<String> = Vec::new();
            // The built-in styles the paragraphs stand on, with the styles they are built on and
            // the ones that follow them (LibreOffice drops a "next" style that is not defined)
            let mut todo: Vec<String> = self.used_pool.iter().cloned().collect();
            let mut seen: BTreeSet<String> = BTreeSet::new();
            while let Some(name) = todo.pop() {
                if !seen.insert(name.clone()) {
                    continue;
                }
                let mut chain: Vec<String> = Vec::new();
                let mut at = Some(name.clone());
                while let Some(n) = at {
                    let Some(st) = conv.st.style("paragraph", &n).filter(|st| st.builtin) else { break };
                    if chain.contains(&n) {
                        break;
                    }
                    at = st.parent.clone();
                    if let Some(x) = st.next.clone() {
                        todo.push(x);
                    }
                    chain.push(n);
                }
                for n in chain.into_iter().rev() {
                    if !order.contains(&n) && !have.contains(&("paragraph", n.clone())) {
                        order.push(n);
                    }
                }
            }
            let nodes: Vec<crate::xml::Node> = order.iter().filter_map(|n| conv.st.pool_nodes.get(&("paragraph".to_string(), n.clone())).cloned()).collect();
            for n in nodes {
                let x = self.with_declared_faces(&n.to_xml());
                s.push_str(&x);
            }
            have.extend(order.into_iter().map(|n| ("paragraph", n)));
        }
        s.push_str(&named_styles(&have, doc.odf_source, &self.used_fixed, (doc.footnotes.iter().any(|f| !f.endnote), doc.footnotes.iter().any(|f| f.endnote))));
        s
    }

    /// The XML of a definition with the faces it names turned into the names of declarations
    fn with_declared_faces(&mut self, xml: &str) -> String {
        fn walk(n: &mut crate::xml::Node, w: &mut W) {
            for (k, v) in &mut n.attrs {
                match k.as_str() {
                    "style:font-name" => *v = w.font(v, false),
                    // (The complex slot has the declaration of the East Asian one, where the file
                    // declares a face for both)
                    "style:font-name-asian" | "style:font-name-complex" => *v = w.font(v, true),
                    _ => {}
                }
            }
            for k in &mut n.kids {
                if let crate::xml::Kid::Node(c) = k {
                    walk(c, w);
                }
            }
        }
        let root = crate::xml::parse(xml);
        let mut out = String::new();
        for mut n in root.kids.into_iter().filter_map(|k| if let crate::xml::Kid::Node(n) = k { Some(n) } else { None }) {
            walk(&mut n, self);
            out.push_str(&n.to_xml());
        }
        out
    }

    /// The default paragraph style: the face, the size and the language of
    /// the document (and what the document says for all its paragraphs)
    fn default_style(&mut self) -> String {
        let doc = self.doc;
        let mut t = String::new();
        if let Some(sz) = doc.size_pt {
            let _ = write!(t, r#" fo:font-size="{}""#, pt(sz));
            let asian_sz = if doc.odf_source { doc.odf_default.0.size_asian_pt.unwrap_or(sz) } else { sz };
            let _ = write!(t, r#" style:font-size-asian="{}""#, pt(asian_sz));
        }
        if let Some(f) = &doc.font_latin {
            let f = self.font(f, false);
            let _ = write!(t, r#" style:font-name="{}""#, esc(&f));
        }
        // (A document with no East Asian face of its own has the Western one
        // in `font`: it is not written as an East Asian face)
        // (An odt that declares the East Asian face on its own does say it: the declaration has
        // another family type than the Western one)
        let own_decl = |f: &String| doc.odf_fonts.iter().any(|d| d.asian && !d.generic.is_empty() && &d.family == f);
        if let Some(f) = doc.font.as_ref().filter(|f| doc.font != doc.font_latin || doc.font_latin.is_none() || own_decl(f) || doc.font_east_stated || doc.odf_default.0.font.as_ref() == Some(*f)).filter(|f| !f.is_empty()) {
            let f = self.font(f, true);
            let _ = write!(t, r#" style:font-name-asian="{}""#, esc(&f));
        }
        if let Some(c) = &doc.color {
            let _ = write!(t, r##" fo:color="#{c}""##);
        }
        // The text is Japanese for the line breaking rules of LibreOffice,
        // which look at the language of the East Asian text (the lists of
        // characters in settings.xml are those of ja-JP)
        let asian = doc.lang_asian.as_deref().or(if doc.odf_source { None } else { doc.lang_default.east_asia.as_deref() }).unwrap_or("ja-JP");
        let (al, ac) = match asian.split_once('-') {
            Some((l, c)) => (l, Some(c)),
            None => (asian, None),
        };
        // (An odt's runs hold a language only where they say it over their styles, so the one of
        // its default style has to be in the file; American English is the writer's own)
        // (A docx states its default language in `w:lang` of its defaults: `lang_default`)
        let west = if doc.odf_source { doc.odf_default.0.lang.clone() } else { doc.lang_default.val.clone() }.unwrap_or_else(|| "en-US".to_string());
        let (wl, wc) = west.split_once('-').map_or((west.as_str(), None), |(l, c)| (l, Some(c)));
        let _ = write!(t, r#" fo:language="{}""#, esc(wl));
        if let Some(c) = wc {
            let _ = write!(t, r#" fo:country="{}""#, esc(c));
        }
        let _ = write!(t, r#" style:language-asian="{}""#, esc(al));
        if let Some(c) = ac {
            let _ = write!(t, r#" style:country-asian="{}""#, esc(c));
        }
        let _ = write!(t, r#" style:letter-kerning="{}""#, doc.kern.is_some());
        // Space between East Asian text and Western letters and digits, which the
        // text here has unless a paragraph turns it off
        let mut p = String::from(r#" style:text-autospace="ideograph-alpha""#);
        // Hyphenation of the whole document (`w:autoHyphenation`): `fo:hyphenate` of the default
        // paragraph style, which the text of the document takes unless a style says otherwise
        if doc.hyphenate {
            p.push_str(r#" fo:hyphenate="true""#);
        }
        // (An odt that states no distance of the default tab stops still states none)
        if doc.kinsoku_rules.tab_twips.is_some() || !doc.odf_source {
            let _ = write!(p, r#" style:tab-stop-distance="{}""#, twips(doc.kinsoku_rules.tab_step()));
        }
        if let Some(a) = doc.align {
            let _ = write!(p, r#" fo:text-align="{}""#, text_align(a));
            if a == typeset::Align::Distribute {
                p.push_str(r#" fo:text-align-last="justify""#);
            }
        }
        if let Some(v) = doc.space_after_pt {
            let _ = write!(p, r#" fo:margin-bottom="{}""#, pt(v));
        }
        if let Some(l) = doc.line_spacing {
            if (l - 1.0).abs() > 0.001 {
                let _ = write!(p, r#" fo:line-height="{}%""#, (l * 100.0).round());
            }
        }
        // What the default style of an odt gave (the paragraphs and runs hold only what they say
        // over their styles, so it has to be in the file)
        if doc.odf_source {
            let (dl, dp) = &doc.odf_default;
            let mut put = |k: &str, v: String| {
                let _ = write!(p, r#" {k}="{}""#, esc(&v));
            };
            if let Some(a) = dp.align {
                put("fo:text-align", text_align(a).to_string());
                if a == typeset::Align::Distribute {
                    put("fo:text-align-last", "justify".into());
                }
            }
            if let Some(v) = dp.space_before_pt {
                put("fo:margin-top", pt(v));
            }
            if let Some(v) = dp.space_after_pt {
                put("fo:margin-bottom", pt(v));
            }
            match (dp.line_pt, dp.line_spacing) {
                (Some((v, true)), _) => put("fo:line-height", pt(v)),
                (Some((v, false)), _) => put("style:line-height-at-least", pt(v)),
                (None, Some(l)) => put("fo:line-height", format!("{}%", (l * 100.0).round())),
                _ => {}
            }
            for (v, k) in [(dp.left_twips, "fo:margin-left"), (dp.right_twips, "fo:margin-right"), (dp.first_line_twips, "fo:text-indent")] {
                if let Some(v) = v {
                    put(k, twips(v));
                }
            }
            let mut put = |k: &str, v: String| {
                let _ = write!(t, r#" {k}="{}""#, esc(&v));
            };
            for (v, k) in [(dl.bold, "fo:font-weight"), (dl.bold_asian, "style:font-weight-asian")] {
                if let Some(b) = v {
                    put(k, if b { "bold" } else { "normal" }.into());
                }
            }
            for (v, k) in [(dl.italic, "fo:font-style"), (dl.italic_asian, "style:font-style-asian")] {
                if let Some(b) = v {
                    put(k, if b { "italic" } else { "normal" }.into());
                }
            }
            if let Some(false) | Some(true) = dl.underline {
                put("style:text-underline-style", if dl.underline == Some(true) { "solid" } else { "none" }.into());
            }
            if let Some(c) = &dl.color {
                put("fo:color", hex(c));
            }
            if let Some(b) = dl.strike {
                put("style:text-line-through-style", if b { "solid" } else { "none" }.into());
            }
        }
        // Tables take the collapsing border model that LibreOffice writes into every
        // document: without it a row beside a bordered row is 2.5pt shorter
        // (borders_ooo33, LibreOffice 25.2)
        let own = [
            format!(r#"<style:default-style style:family="paragraph"><style:paragraph-properties{p}/><style:text-properties{t}/></style:default-style>"#),
            r#"<style:default-style style:family="table"><style:table-properties table:border-model="collapsing"/></style:default-style>"#.to_string(),
            r#"<style:default-style style:family="table-row"><style:table-row-properties fo:keep-together="auto"/></style:default-style>"#.to_string(),
        ];
        let mut out = String::new();
        for (family, own) in WRITTEN_DEFAULTS.iter().zip(own) {
            match doc.odf_draw_defs.iter().find(|d| is_default(&d.xml, family)) {
                Some(d) => out.push_str(&self.over_default(&d.xml, &own)),
                None => out.push_str(&own),
            }
        }
        out
    }

    /// The default style of the file with what the model says (`own`) over it. What the model
    /// does not hold (the rules of hyphenation) stays
    fn over_default(&mut self, file: &str, own: &str) -> String {
        use crate::xml::{Kid, Node};
        let style = |x: &str| crate::xml::parse(x).kids.into_iter().find_map(|k| if let Kid::Node(n) = k { Some(n) } else { None });
        let (Some(mut file), Some(own)) = (style(file), style(own)) else { return own.to_string() };
        for props in own.nodes() {
            let Some(to) = file.kids.iter_mut().find_map(|k| match k {
                Kid::Node(n) if n.name == props.name => Some(n),
                _ => None,
            }) else {
                file.kids.push(Kid::Node(props.clone()));
                continue;
            };
            let set = |to: &mut Node, k: &str, v: &str| match to.attrs.iter_mut().find(|(a, _)| a == k) {
                Some(a) => a.1 = v.to_string(),
                None => to.attrs.push((k.to_string(), v.to_string())),
            };
            for (k, v) in to.attrs.iter_mut() {
                match k.as_str() {
                    "style:font-name" => *v = self.font(v, false),
                    "style:font-name-asian" | "style:font-name-complex" => *v = self.font(v, true),
                    _ => {}
                }
            }
            for (k, v) in &props.attrs {
                // (The writer has a value for these also where the model holds none)
                let fixed = matches!(k.as_str(), "style:text-autospace" | "table:border-model" | "fo:keep-together");
                if fixed && to.attr(k).is_some() {
                    continue;
                }
                // (The same distance in the unit of the file stays as it is written)
                if k == "style:tab-stop-distance" && to.attr(k).and_then(crate::styles::len_twips) == crate::styles::len_twips(v) {
                    continue;
                }
                if k == "fo:color" {
                    to.attrs.retain(|(k, _)| k != "style:use-window-font-color");
                }
                set(to, k, v);
            }
            if props.name == "style:paragraph-properties" && !self.doc.hyphenate {
                to.attrs.retain(|(k, _)| k != "fo:hyphenate");
            }
        }
        file.to_xml()
    }
}

/// The families whose default styles the writer writes itself, over those of the file
const WRITTEN_DEFAULTS: [&str; 3] = ["paragraph", "table", "table-row"];

const DEFAULT_STYLE: &str = "<style:default-style";

fn is_default(xml: &str, family: &str) -> bool {
    xml.starts_with(DEFAULT_STYLE) && xml.contains(&format!(r#"style:family="{family}""#))
}

/// The paragraph styles that `pool.rs` has the definitions of
const POOL_PARAGRAPH: &[&str] = &[
    "Heading", "Heading_20_1", "Heading_20_2", "Heading_20_3", "Heading_20_4", "Heading_20_5", "Heading_20_6", "Heading_20_7", "Heading_20_8",
    "Heading_20_9", "Heading_20_10", "Title", "Subtitle", "Text_20_body", "Quotations", "Footnote", "Caption", "Sender", "Marginalia",
];

/// The named styles the writer needs besides the ones a document carries. They carry a name and
/// a place in the outline only: what a paragraph looks like is on the paragraph. Those the
/// document defines (`have`) are left out. A document read from an odt gets none of the
/// styles of `pool.rs`: the ones its paragraphs stand on are defined from there (`used_pool`)
fn named_styles(have: &BTreeSet<(&'static str, String)>, from_odt: bool, used: &BTreeSet<String>, notes: (bool, bool)) -> String {
    let mut s = String::new();
    let mut put = |family: &'static str, name: &str, xml: String| {
        if have.contains(&(family, name.to_string())) {
            return;
        }
        if from_odt && family == "paragraph" && (POOL_PARAGRAPH.contains(&name) || (name != "Standard" && !used.contains(name))) {
            return;
        }
        if from_odt && family == "text" && !(if name.starts_with("Footnote") { notes.0 } else { notes.1 }) {
            return;
        }
        s.push_str(&xml);
    };
    put("paragraph", "Standard", r#"<style:style style:name="Standard" style:family="paragraph" style:class="text"/>"#.into());
    put("paragraph", "Heading", r#"<style:style style:name="Heading" style:family="paragraph" style:parent-style-name="Standard" style:next-style-name="Standard" style:class="text"/>"#.into());
    for n in 1..=9 {
        put(
            "paragraph",
            &format!("Heading_20_{n}"),
            format!(
                r#"<style:style style:name="Heading_20_{n}" style:display-name="Heading {n}" style:family="paragraph" style:parent-style-name="Heading" style:next-style-name="Standard" style:default-outline-level="{n}" style:list-style-name="" style:class="text"/>"#
            ),
        );
    }
    put("paragraph", "Title", r#"<style:style style:name="Title" style:family="paragraph" style:parent-style-name="Heading" style:next-style-name="Standard" style:class="chapter"/>"#.into());
    put("paragraph", "Quotations", r#"<style:style style:name="Quotations" style:family="paragraph" style:parent-style-name="Standard" style:class="html"/>"#.into());
    for n in 1..=3 {
        put(
            "paragraph",
            &format!("Contents_20_{n}"),
            format!(r#"<style:style style:name="Contents_20_{n}" style:display-name="Contents {n}" style:family="paragraph" style:parent-style-name="Standard" style:class="index"/>"#),
        );
    }
    put("paragraph", "Illustration_20_Index_20_1", r#"<style:style style:name="Illustration_20_Index_20_1" style:display-name="Illustration Index 1" style:family="paragraph" style:parent-style-name="Standard" style:class="index"/>"#.into());
    put("paragraph", "Header", r#"<style:style style:name="Header" style:family="paragraph" style:parent-style-name="Standard" style:class="extra"/>"#.into());
    put("paragraph", "Footer", r#"<style:style style:name="Footer" style:family="paragraph" style:parent-style-name="Standard" style:class="extra"/>"#.into());
    put("paragraph", "Footnote", r#"<style:style style:name="Footnote" style:family="paragraph" style:parent-style-name="Standard" style:class="extra"/>"#.into());
    put("paragraph", "Endnote", r#"<style:style style:name="Endnote" style:family="paragraph" style:parent-style-name="Standard" style:class="extra"/>"#.into());
    put("graphic", "Graphics", r#"<style:style style:name="Graphics" style:family="graphic"><style:graphic-properties text:anchor-type="paragraph" svg:x="0mm" svg:y="0mm" style:wrap="dynamic" style:number-wrap="none" style:vertical-pos="top" style:vertical-rel="paragraph" style:horizontal-pos="center" style:horizontal-rel="paragraph"/></style:style>"#.into());
    put("text", "Footnote_20_Symbol", r#"<style:style style:name="Footnote_20_Symbol" style:display-name="Footnote Symbol" style:family="text"/>"#.into());
    put("text", "Footnote_20_anchor", r#"<style:style style:name="Footnote_20_anchor" style:display-name="Footnote anchor" style:family="text"><style:text-properties style:text-position="super 58%"/></style:style>"#.into());
    put("text", "Endnote_20_Symbol", r#"<style:style style:name="Endnote_20_Symbol" style:display-name="Endnote Symbol" style:family="text"/>"#.into());
    put("text", "Endnote_20_anchor", r#"<style:style style:name="Endnote_20_anchor" style:display-name="Endnote anchor" style:family="text"><style:text-properties style:text-position="super 58%"/></style:style>"#.into());
    s
}

pub(super) fn note_format(f: typeset::NoteNumFmt) -> &'static str {
    match f {
        typeset::NoteNumFmt::Decimal => "1",
        typeset::NoteNumFmt::LowerRoman => "i",
        typeset::NoteNumFmt::UpperRoman => "I",
        typeset::NoteNumFmt::LowerLetter => "a",
        typeset::NoteNumFmt::UpperLetter => "A",
    }
}

fn notes_configuration(doc: &Document, has: (bool, bool), styles: &[typeset::StyleInfo]) -> String {
    // The styles of the marks and of the anchors of the notes: a document read from an odt names
    // those that its file defines or that it needs (LibreOffice makes any other it is told of)
    let named = |class: &str, which: &str, needed: bool| {
        let name = format!("{class}_20_{which}");
        if !doc.odf_source || needed || styles.iter().any(|s| s.id == name) {
            format!(r#" text:citation-{}style-name="{name}""#, if which == "Symbol" { "" } else { "body-" })
        } else {
            String::new()
        }
    };
    format!(
        concat!(
            r#"<text:notes-configuration text:note-class="footnote" style:num-format="{f}" text:start-value="0" "#,
            r#"text:footnotes-position="page" text:start-numbering-at="document"{fs}{fa}/>"#,
            r#"<text:notes-configuration text:note-class="endnote" style:num-format="{e}" text:start-value="0"{es}{ea}/>"#
        ),
        f = note_format(doc.footnote_fmt),
        e = note_format(doc.endnote_fmt),
        fs = named("Footnote", "Symbol", has.0),
        fa = named("Footnote", "anchor", has.0),
        es = named("Endnote", "Symbol", has.1),
        ea = named("Endnote", "anchor", has.1),
    )
}

fn meta_xml(doc: &Document) -> String {
    let p = &doc.props;
    let now = ooxml::iso_now();
    let mut s = format!(r#"<?xml version="1.0" encoding="UTF-8"?><office:document-meta {NS}><office:meta>"#);
    s.push_str("<meta:generator>aiseed office</meta:generator>");
    if !p.title.is_empty() {
        let _ = write!(s, "<dc:title>{}</dc:title>", esc(&p.title));
    }
    if !p.description.is_empty() {
        let _ = write!(s, "<dc:description>{}</dc:description>", esc(&p.description));
    }
    if !p.subject.is_empty() {
        let _ = write!(s, "<dc:subject>{}</dc:subject>", esc(&p.subject));
    }
    for k in p.keywords.split([',', ';']).map(str::trim).filter(|k| !k.is_empty()) {
        let _ = write!(s, "<meta:keyword>{}</meta:keyword>", esc(k));
    }
    if !p.creator.is_empty() {
        let _ = write!(s, "<meta:initial-creator>{c}</meta:initial-creator><dc:creator>{c}</dc:creator>", c = esc(&p.creator));
    }
    let _ = write!(s, "<meta:creation-date>{now}</meta:creation-date><dc:date>{now}</dc:date>");
    s.push_str("</office:meta></office:document-meta>");
    s
}

/// The compatibility settings of LibreOffice's text documents (`ooo:configuration-settings`),
/// with the values LibreOffice 25.2 writes for a new document. When the settings are there
/// at all, LibreOffice takes an item that is missing as the old default, and the text came out
/// 0.35pt a line short for want of `AddExternalLeading` (checked against its PDFs), so
/// all of them are written
const COMPAT: &[(&str, &str)] = &[
    ("MsWordCompGridMetrics", "false"),
    ("PaintHellOverHeaderFooter", "false"),
    ("ApplyParagraphMarkFormatToEmptyLineAtEndOfParagraph", "false"),
    ("NoNumberingShowFollowBy", "false"),
    ("MinRowHeightInclBorder", "false"),
    ("HyphenateURLs", "false"),
    ("FootnoteInColumnToPageEnd", "true"),
    ("GutterAtTop", "false"),
    ("ContinuousEndnotes", "false"),
    ("FrameAutowidthWithMorePara", "false"),
    ("SubtractFlysAnchoredAtFlys", "false"),
    ("SurroundTextWrapSmall", "false"),
    ("TreatSingleColumnBreakAsPageBreak", "false"),
    ("TabOverSpacing", "false"),
    ("AutoFirstLineIndentDisregardLineSpace", "true"),
    ("TabOverMargin", "false"),
    ("ApplyTextAttrToEmptyLineAtEndOfParagraph", "false"),
    ("NoClippingWithWrapPolygon", "false"),
    ("DisableOffPagePositioning", "false"),
    ("BackgroundParaOverDrawings", "false"),
    ("TabOverflow", "true"),
    ("SmallCapsPercentage66", "false"),
    ("AddVerticalFrameOffsets", "false"),
    ("ProtectBookmarks", "false"),
    ("AddFrameOffsets", "false"),
    ("TableRowKeep", "false"),
    ("ApplyParagraphMarkFormatToNumbering", "false"),
    ("JustifyLinesWithShrinking", "false"),
    ("CollapseEmptyCellPara", "true"),
    ("UnbreakableNumberings", "false"),
    ("MsWordCompTrailingBlanks", "false"),
    ("AddParaTableSpacing", "true"),
    ("OutlineLevelYieldsNumbering", "false"),
    ("UseOldNumbering", "false"),
    ("AddParaSpacingToTableCells", "true"),
    ("PropLineSpacingShrinksFirstLine", "true"),
    ("TabAtLeftIndentForParagraphsInList", "false"),
    ("DoNotCaptureDrawObjsOnPage", "false"),
    ("HeaderSpacingBelowLastPara", "false"),
    ("UseFormerLineSpacing", "false"),
    ("AddParaLineSpacingToTableCells", "true"),
    ("IsKernAsianPunctuation", "false"),
    ("DoNotJustifyLinesWithManualBreak", "false"),
    ("UseVariableWidthNBSP", "false"),
    ("AddParaTableSpacingAtStart", "true"),
    ("InvertBorderSpacing", "false"),
    ("AddExternalLeading", "true"),
    ("UseFormerObjectPositioning", "false"),
    ("UnxForceZeroExtLeading", "false"),
    ("UseFormerTextWrapping", "false"),
    ("ConsiderTextWrapOnObjPos", "false"),
    ("StylesNoDefault", "false"),
    ("IgnoreFirstLineIndentInNumbering", "false"),
    ("NoGapAfterNoteNumber", "false"),
    ("DoNotResetParaAttrsForNumFont", "false"),
    ("IgnoreTabsAndBlanksForLineCalculation", "false"),
    ("ClippedPictures", "false"),
    ("MathBaselineAlignment", "true"),
    ("AlignTabStopPosition", "true"),
    ("IgnoreHiddenCharsForLineCalculation", "true"),
    ("ClipAsCharacterAnchoredWriterFlyFrames", "false"),
    ("DropCapPunctuation", "true"),
    ("UseOldPrinterMetrics", "false"),
    ("MsWordCompMinLineHeightByFly", "false"),
    ("EmptyDbFieldHidesPara", "true"),
    ("FieldAutoUpdate", "true"),
    ("ProtectFields", "false"),
    ("ProtectForm", "false"),
    ("UpdateFromTemplate", "true"),
    ("ApplyUserData", "true"),
];

/// The compatibility settings LibreOffice writes when it opens a docx and saves it as an odt (the
/// options of Word: `AddParaTableSpacing` off, `ApplyParagraphMarkFormatToEmptyLineAtEndOfParagraph`
/// on, ...). Made by having LibreOffice 25.2.3.2 (Linux) convert two Word templates
/// (`6418b60a`, `4329e40b`) and taking `ooo:configuration-settings` of the `settings.xml`, less
/// the items of the printer, the view, the embedding and the revision ids, which differ per file
/// (`DoNotJustifyLinesWithManualBreak` follows the docx's own compatibility
/// setting; the value here is that of a docx that does not set it). The lines and pages come out
/// differently with the options of a new document: the empty line after a table, the space
/// above a paragraph at the top of a page, and the height of a line with only a mark
const DOCX_COMPAT: &[(&str, &str, &str)] = &[
    ("MsWordCompGridMetrics", "boolean", "true"),
    ("PaintHellOverHeaderFooter", "boolean", "true"),
    ("ApplyParagraphMarkFormatToEmptyLineAtEndOfParagraph", "boolean", "true"),
    ("NoNumberingShowFollowBy", "boolean", "true"),
    ("MinRowHeightInclBorder", "boolean", "true"),
    ("HyphenateURLs", "boolean", "false"),
    ("FootnoteInColumnToPageEnd", "boolean", "true"),
    ("GutterAtTop", "boolean", "false"),
    ("ContinuousEndnotes", "boolean", "true"),
    ("FrameAutowidthWithMorePara", "boolean", "true"),
    ("SubtractFlysAnchoredAtFlys", "boolean", "false"),
    ("SurroundTextWrapSmall", "boolean", "true"),
    ("TreatSingleColumnBreakAsPageBreak", "boolean", "true"),
    ("TabOverSpacing", "boolean", "true"),
    ("AutoFirstLineIndentDisregardLineSpace", "boolean", "true"),
    ("TabOverMargin", "boolean", "false"),
    ("ApplyTextAttrToEmptyLineAtEndOfParagraph", "boolean", "false"),
    ("NoClippingWithWrapPolygon", "boolean", "true"),
    ("DisableOffPagePositioning", "boolean", "true"),
    ("BackgroundParaOverDrawings", "boolean", "true"),
    ("TabOverflow", "boolean", "true"),
    ("SmallCapsPercentage66", "boolean", "false"),
    ("AddVerticalFrameOffsets", "boolean", "true"),
    ("ProtectBookmarks", "boolean", "false"),
    ("AddFrameOffsets", "boolean", "false"),
    ("TableRowKeep", "boolean", "true"),
    ("ApplyParagraphMarkFormatToNumbering", "boolean", "true"),
    ("PrinterIndependentLayout", "string", "high-resolution"),
    ("JustifyLinesWithShrinking", "boolean", "true"),
    ("CollapseEmptyCellPara", "boolean", "true"),
    ("MsWordCompTrailingBlanks", "boolean", "true"),
    ("AddParaTableSpacing", "boolean", "false"),
    ("OutlineLevelYieldsNumbering", "boolean", "false"),
    ("UseOldNumbering", "boolean", "false"),
    ("AddParaSpacingToTableCells", "boolean", "true"),
    ("FieldAutoUpdate", "boolean", "true"),
    ("PropLineSpacingShrinksFirstLine", "boolean", "true"),
    ("TabAtLeftIndentForParagraphsInList", "boolean", "true"),
    ("DoNotCaptureDrawObjsOnPage", "boolean", "true"),
    ("HeaderSpacingBelowLastPara", "boolean", "true"),
    ("UseFormerLineSpacing", "boolean", "false"),
    ("DoNotMirrorRtlDrawObjs", "boolean", "true"),
    ("AddParaLineSpacingToTableCells", "boolean", "true"),
    ("IsKernAsianPunctuation", "boolean", "false"),
    ("DoNotJustifyLinesWithManualBreak", "boolean", "false"),
    ("CharacterCompressionType", "short", "0"),
    ("UseVariableWidthNBSP", "boolean", "false"),
    ("ApplyUserData", "boolean", "true"),
    ("AddParaTableSpacingAtStart", "boolean", "true"),
    ("InvertBorderSpacing", "boolean", "true"),
    ("ProtectFields", "boolean", "false"),
    ("AddExternalLeading", "boolean", "true"),
    ("UseFormerObjectPositioning", "boolean", "false"),
    ("UnxForceZeroExtLeading", "boolean", "false"),
    ("UseFormerTextWrapping", "boolean", "false"),
    ("ConsiderTextWrapOnObjPos", "boolean", "true"),
    ("StylesNoDefault", "boolean", "false"),
    ("IgnoreFirstLineIndentInNumbering", "boolean", "false"),
    ("NoGapAfterNoteNumber", "boolean", "true"),
    ("EmptyDbFieldHidesPara", "boolean", "false"),
    ("DoNotResetParaAttrsForNumFont", "boolean", "false"),
    ("IgnoreTabsAndBlanksForLineCalculation", "boolean", "true"),
    ("ClippedPictures", "boolean", "true"),
    ("MathBaselineAlignment", "boolean", "true"),
    ("AlignTabStopPosition", "boolean", "true"),
    ("IgnoreHiddenCharsForLineCalculation", "boolean", "true"),
    ("ClipAsCharacterAnchoredWriterFlyFrames", "boolean", "false"),
    ("DropCapPunctuation", "boolean", "true"),
    ("UseOldPrinterMetrics", "boolean", "false"),
    ("UpdateFromTemplate", "boolean", "true"),
    ("ProtectForm", "boolean", "false"),
    ("MsWordCompMinLineHeightByFly", "boolean", "false"),
    (typeset::font::ODF_EVEN_SPACES, "boolean", "false"),
];

/// `settings.xml`: the compatibility settings of LibreOffice, the position of a tab stop (the model
/// counts from the margin, as in a docx, which LibreOffice reads when `TabsRelativeToIndent` is
/// false) and the lists of characters that may not begin or end a line, when they are not
/// the lists of LibreOffice for Japanese
fn settings_xml(doc: &Document) -> String {
    let mut s = format!(r#"<?xml version="1.0" encoding="UTF-8"?><office:document-settings {NS}><office:settings>"#);
    let said = |name: &str, v: &'static str| match name {
        "DoNotJustifyLinesWithManualBreak" if !doc.kinsoku_rules.spread_at_break => "true",
        typeset::font::ODF_EVEN_SPACES if doc.balance_sbcs => "true",
        _ => v,
    };
    s.push_str(r#"<config:config-item-set config:name="ooo:configuration-settings">"#);
    match &doc.odf_compat {
        // The file's own options, no more and no fewer: one that is missing means the old
        // default of that option to LibreOffice, as it did in the file we read
        Some(items) => {
            for (name, ty, v) in items {
                let _ = write!(s, r#"<config:config-item config:name="{}" config:type="{}">{}</config:config-item>"#, esc(name), esc(ty), esc(v));
            }
        }
        // A model that came from a docx gets the options LibreOffice gives a docx it opens
        None if !doc.odf_source && (doc.sect_raw.is_some() || !doc.styles.is_empty()) => {
            for (name, ty, v) in DOCX_COMPAT {
                let v = said(name, v);
                let _ = write!(s, r#"<config:config-item config:name="{name}" config:type="{ty}">{v}</config:config-item>"#);
            }
        }
        None => {
            for (name, v) in COMPAT {
                let v = said(name, v);
                let _ = write!(s, r#"<config:config-item config:name="{name}" config:type="boolean">{v}</config:config-item>"#);
            }
            s.push_str(r#"<config:config-item config:name="PrinterIndependentLayout" config:type="string">high-resolution</config:config-item>"#);
            s.push_str(r#"<config:config-item config:name="CharacterCompressionType" config:type="short">0</config:config-item>"#);
        }
    }
    s.push_str(r#"<config:config-item config:name="TabsRelativeToIndent" config:type="boolean">false</config:config-item>"#);
    // The read-only protection of a docx: LibreOffice opens the file read-only
    if doc.protection.as_deref() == Some("readOnly") {
        s.push_str(r#"<config:config-item config:name="LoadReadonly" config:type="boolean">true</config:config-item>"#);
    }
    let odf = typeset::KinsokuRules::odf();
    let r = &doc.kinsoku_rules;
    if (r.no_start.is_some() || r.no_end.is_some()) && (r.no_start != odf.no_start || r.no_end != odf.no_end) {
        let begin = r.no_start.clone().or(odf.no_start.clone()).unwrap_or_default();
        let end = r.no_end.clone().or(odf.no_end.clone()).unwrap_or_default();
        let item = |name: &str, v: &str| format!(r#"<config:config-item config:name="{name}" config:type="string">{}</config:config-item>"#, esc(v));
        let _ = write!(
            s,
            r#"<config:config-item-map-indexed config:name="ForbiddenCharacters"><config:config-item-map-entry>{}{}{}{}{}</config:config-item-map-entry></config:config-item-map-indexed>"#,
            item("Language", "ja"),
            item("Country", "JP"),
            item("Variant", ""),
            item("BeginLine", &begin),
            item("EndLine", &end),
        );
    }
    s.push_str("</config:config-item-set></office:settings></office:document-settings>");
    s
}

// ---- small helpers shared by the parts -----------------------------------------

/// Escape text and attribute values
pub(crate) fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\t' | '\n' | '\r' => {
                let _ = write!(o, "&#{};", c as u32);
            }
            c if (c as u32) < 0x20 || matches!(c as u32, 0xFFFE | 0xFFFF) => {}
            c => o.push(c),
        }
    }
    o
}

/// `v` with at most `digits` decimals and no trailing zeros
pub(crate) fn trim(v: f32, digits: usize) -> String {
    let s = format!("{v:.digits$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    if s == "-0" { "0".into() } else { s }
}

pub(crate) fn pt(v: f32) -> String {
    format!("{}pt", trim(v, 3))
}

pub(crate) fn mm(v: f32) -> String {
    format!("{}mm", trim(v, 4))
}

pub(crate) fn twips(t: i32) -> String {
    pt(t as f32 / 20.0)
}

/// `RRGGBB` as `#rrggbb`
pub(crate) fn hex(c: &str) -> String {
    format!("#{}", c.trim_start_matches('#').to_ascii_lowercase())
}

pub(crate) fn text_align(a: typeset::Align) -> &'static str {
    match a {
        typeset::Align::Left => "start",
        typeset::Align::Center => "center",
        typeset::Align::Right => "end",
        typeset::Align::Justify | typeset::Align::Distribute => "justify",
    }
}

