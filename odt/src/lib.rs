//! Text documents of ODF (odt) read into typeset's document model.
//!
//! The model is the docx reader's: paragraphs with their own indents and
//! spacing, runs with their own face, size and look, tables, one page setup,
//! a header and a footer. An odt keeps most of that in styles, so the styles
//! are worked out here (ODF 1.3, 16.2) and what a paragraph or a run ends up
//! with is written on it. The named styles are carried as well, as the file
//! defines them (`Document::styles`, `StyleInfo::odf`), and paragraphs and
//! runs name theirs, so that the writer can put the definitions back and
//! write only what a paragraph says over its style.
//!
//! What cannot be read yet is reported in [`Report`], not dropped without a
//! word (as for the docx reader).
//!
//! The reading follows LibreOffice's import: `xmloff` for the properties and
//! `sw/source/filter/xml` for the text, tables and page styles.

mod anchor;
mod changes;
mod cond;
mod datefmt;
pub mod foldertext;
mod layers;
mod pool;
pub mod replace;
mod styles;
mod tblcalc;
mod write;

pub use write::{write, write_bytes, write_bytes_with, write_with, Options as WriteOptions, WriteReport};

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Read, Seek};
use std::sync::Arc;

use sheet::odf::{dash, ends, geometry, xml};
use typeset::{
    Align, Block, CharFormat, Cellbox, Document, Footnote, FootnoteRef, HeadFoot, InlineImage, ListKind, ListNumFmt, OutlineLevel, PageSetup, Paragraph,
    ParaStyle, Run, TabKind, TabStop, Table, VMerge, PAGES_MARK, PAGE_MARK,
};
use styles::{in_characters, len_mm, len_pt, len_twips, twips_pt, ListLevel, Props, Styles, CHAR_INDENTS};
use xml::{Kid, Node};

#[derive(Debug, Default)]
pub struct Report {
    pub notes: Vec<String>,
    /// The file says that recording of changes is on (`text:tracked-changes`
    /// with `text:track-changes` not false). The app turns Track changes on
    pub record_changes: bool,
}

impl Report {
    fn note(&mut self, what: &str) {
        if !self.notes.iter().any(|n| n == what) {
            self.notes.push(what.to_string());
        }
    }
}

/// Read an odt
pub fn read<R: Read + Seek>(mut src: R) -> Result<(Document, Report), String> {
    let mut bytes = Vec::new();
    src.read_to_end(&mut bytes).map_err(|e| format!("zip を開けません: {e}"))?;
    let bytes = Arc::new(bytes);
    let (mut doc, rep, _) = read_package(&bytes, false)?;
    doc.odf_pkg = Some(typeset::verbatim::OdfPackage(bytes));
    Ok((doc, rep))
}

/// What the reader can say about where the blocks of the body came from
#[derive(Default)]
pub(crate) struct Trace {
    /// The element being read: its index among the element children at each depth below
    /// `office:text`
    path: Vec<usize>,
    /// The blocks `start..end` that each element of the body gave. Sections and indexes have
    /// entries for their children too
    pub spans: HashMap<Vec<usize>, (usize, usize)>,
    /// The blocks that start a master page: the block, the master page, the page number
    pub marks: Vec<(usize, String, Option<i32>)>,
}

impl Trace {
    /// A block that the file does not have was put in at `at`. It goes with the element before it
    fn inserted(&mut self, at: usize) {
        for (a, b) in self.spans.values_mut() {
            if at < *a || (at == *a && *a < *b) {
                *a += 1;
                *b += 1;
            } else if at <= *b && *a < *b {
                *b += 1;
            }
        }
        for m in &mut self.marks {
            if at <= m.0 {
                m.0 += 1;
            }
        }
    }
}

pub(crate) fn read_package(bytes: &[u8], trace: bool) -> Result<(Document, Report, Trace), String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| format!("zip を開けません: {e}"))?;
    // A file that expands past the limit is refused before any part is read
    sheet::zip_guard(&mut zip)?;
    let mut part = |name: &str| -> String {
        let mut s = String::new();
        if let Ok(mut f) = zip.by_name(name) {
            let _ = f.read_to_string(&mut s);
        }
        s
    };
    let content = part("content.xml");
    if content.is_empty() {
        return Err("content.xml がありません(odt ではない可能性)".into());
    }
    let (styles, meta, settings) = (part("styles.xml"), part("meta.xml"), part("settings.xml"));
    // Elements nested deeper than the limit: the file is refused (the tree
    // builder would cut it, and the document would open with parts missing)
    for p in [&content, &styles, &meta, &settings] {
        xml::check_depth(p)?;
    }
    let manifest = part("META-INF/manifest.xml");
    // The pictures: `Pictures/…` and the replacement images of objects
    let mut media: BTreeMap<String, Arc<Vec<u8>>> = BTreeMap::new();
    let names: Vec<String> = zip.file_names().map(str::to_string).collect();
    for n in names {
        let lower = n.to_ascii_lowercase();
        if n.ends_with('/') || !(n.starts_with("Pictures/") || n.starts_with("ObjectReplacements/") || lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".jpeg")) {
            continue;
        }
        if let Ok(mut f) = zip.by_name(&n) {
            let mut b = Vec::new();
            if f.read_to_end(&mut b).is_ok() {
                media.insert(n, Arc::new(b));
            }
        }
    }
    objects_take_their_pictures(&mut media, &zip.file_names().map(str::to_string).collect::<Vec<_>>());
    // Basic and Python macros and the listeners that call them are never run, and a save
    // does not write them: the open says so
    let macro_parts = {
        let names: Vec<String> = zip.file_names().map(str::to_string).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        book::macros::odf(&names, &[&manifest, &content, &styles])
    };
    let (mut doc, mut rep, trace) = parse_traced(&content, &styles, &meta, &settings, media, trace);
    if !macro_parts.is_empty() {
        rep.note(&format!("マクロ({}。実行しない。保存でも書かない)", book::macros::describe(&macro_parts)));
        doc.macro_parts = macro_parts;
    }
    Ok((doc, rep, trace))
}

/// Read the parts of an odt (`content.xml`, `styles.xml`, `meta.xml`)
pub fn parse(content: &str, styles: &str, meta: &str) -> (Document, Report) {
    parse_with(content, styles, meta, "", BTreeMap::new())
}

/// Read the parts of an odt with its `settings.xml`, which can hold the
/// document's own lists of characters that may not begin or end a line
pub fn parse_with_settings(content: &str, styles: &str, meta: &str, settings: &str) -> (Document, Report) {
    parse_with(content, styles, meta, settings, BTreeMap::new())
}

/// **The document's own forbidden characters** (`ForbiddenCharacters` in
/// `settings.xml`, which LibreOffice writes under
/// `ooo:configuration-settings`). One entry per language, with `Language`,
/// `Country`, `Variant`, `BeginLine` and `EndLine`. An entry for ja-JP
/// replaces both of LibreOffice's Japanese lists, also when it is empty;
/// an entry with no country is not used (checked against LibreOffice's PDFs on
/// 2026-11-03). Other languages are not looked at: the engine uses the
/// Japanese lists for all text
fn forbidden_chars(settings: &Node) -> Option<(String, String)> {
    fn find<'a>(n: &'a Node, out: &mut Vec<&'a Node>) {
        for c in n.nodes() {
            if c.name == "config:config-item-map-indexed" && c.attr("config:name") == Some("ForbiddenCharacters") {
                out.extend(c.nodes().filter(|e| e.name == "config:config-item-map-entry"));
            } else {
                find(c, out);
            }
        }
    }
    let mut entries = Vec::new();
    find(settings, &mut entries);
    entries.into_iter().find_map(|e| {
        let item = |name: &str| -> String {
            e.nodes()
                .find(|i| i.name == "config:config-item" && i.attr("config:name") == Some(name))
                .map(|i| i.kids.iter().filter_map(|k| if let Kid::Text(t) = k { Some(t.as_str()) } else { None }).collect())
                .unwrap_or_default()
        };
        (item("Language") == "ja" && item("Country") == "JP").then(|| (item("BeginLine"), item("EndLine")))
    })
}

/// **The layout settings of the document** (the items of the set `ooo:configuration-settings`
/// of `settings.xml`), as name, type and value, in the file's order; `None` when the file has no
/// such set. The settings of the printer, of the view and of saving are left out: they do not
/// change the lines or the pages (`PrinterIndependentLayout` does, and stays). `TabsRelativeToIndent` is left out too: the model counts a
/// tab stop from the margin and the writer says so itself
fn layout_settings(settings: &Node) -> Option<Vec<(String, String, String)>> {
    fn find(n: &Node) -> Option<&Node> {
        for c in n.nodes() {
            if c.name == "config:config-item-set" && c.attr("config:name") == Some("ooo:configuration-settings") {
                return Some(c);
            }
            if let Some(f) = find(c) {
                return Some(f);
            }
        }
        None
    }
    let set = find(settings)?;
    let skip = |n: &str| {
        n == "TabsRelativeToIndent"
            || (n.starts_with("Print") && n != "PrinterIndependentLayout")
            || ["Embed", "Current", "Rsid", "Redline", "Save", "Load", "Link", "View"].iter().any(|p| n.starts_with(p))
            || matches!(
                n,
                "PrinterName" | "PrinterSetup" | "PrinterPaperFromSetup" | "ChartAutoUpdate" | "IsLabelDocument" | "InBrowseMode" | "AllowPrintJobCancel" | "ImagePreferredDPI" | "ShowRedlineChanges"
            )
    };
    Some(
        set.nodes()
            .filter(|i| i.name == "config:config-item")
            .filter_map(|i| {
                let name = i.attr("config:name")?;
                let ty = i.attr("config:type")?;
                let v: String = i.kids.iter().filter_map(|k| if let Kid::Text(t) = k { Some(t.as_str()) } else { None }).collect();
                (!skip(name) && matches!(ty, "boolean" | "short" | "int" | "long" | "string")).then(|| (name.to_string(), ty.to_string(), v.trim().to_string()))
            })
            .collect(),
    )
}

/// **`LoadReadonly`** of `settings.xml` (`ooo:configuration-settings`): LibreOffice opens the
/// file read-only (File > Properties > Security), and the user can ask to edit it
fn load_read_only(settings: &Node) -> bool {
    fn find(n: &Node) -> Option<bool> {
        for c in n.nodes() {
            if c.name == "config:config-item" && c.attr("config:name") == Some("LoadReadonly") {
                let v: String = c.kids.iter().filter_map(|k| if let Kid::Text(t) = k { Some(t.as_str()) } else { None }).collect();
                return Some(v.trim() == "true");
            }
            if let Some(v) = find(c) {
                return Some(v);
            }
        }
        None
    }
    find(settings).unwrap_or(false)
}

/// **`TabsRelativeToIndent`** of `settings.xml` (`ooo:configuration-settings`): whether the
/// position of a tab stop counts from the left indent of the paragraph. LibreOffice does that
/// for an odt unless the setting is false (a file that came from a docx says false); checked
/// with a paragraph indented 2cm and a tab stop at 5cm, whose text began at 7cm from the margin
fn tabs_relative_to_indent(settings: &Node) -> bool {
    bool_setting(settings, "TabsRelativeToIndent").unwrap_or(true)
}

/// A boolean config item of `settings.xml` by name, or None when the file does not hold it
fn bool_setting(settings: &Node, name: &str) -> Option<bool> {
    fn find(n: &Node, name: &str) -> Option<bool> {
        for c in n.nodes() {
            if c.name == "config:config-item" && c.attr("config:name") == Some(name) {
                let v: String = c.kids.iter().filter_map(|k| if let Kid::Text(t) = k { Some(t.as_str()) } else { None }).collect();
                return Some(v.trim() != "false");
            }
            if let Some(v) = find(c, name) {
                return Some(v);
            }
        }
        None
    }
    find(settings, name)
}

/// The gradients, opacities, dashes and fill pictures of `styles.xml`, which a graphic style names
fn draw_resources(styles: &Node) -> BTreeMap<(String, String), Node> {
    let mut out = BTreeMap::new();
    if let Some(office_styles) = styles.child("office:document-styles").unwrap_or(styles).child("office:styles") {
        for n in office_styles.nodes().filter(|n| matches!(n.name.as_str(), "draw:gradient" | "draw:opacity" | "draw:stroke-dash" | "draw:fill-image" | "draw:marker")) {
            if let Some(name) = n.attr("draw:name") {
                out.insert((n.name.clone(), name.to_string()), n.clone());
            }
        }
    }
    out
}

/// The drawing resources of `styles.xml` (`office:styles`): gradients, hatches, fill images, line
/// ends and dashes, which the graphic styles of shapes name, and the default styles
fn draw_defs(styles: &Node, c: &Conv) -> Vec<typeset::OdfDrawDef> {
    let Some(office_styles) = styles.child("office:document-styles").unwrap_or(styles).child("office:styles") else {
        return Vec::new();
    };
    office_styles
        .nodes()
        .filter(|n| {
            matches!(n.name.as_str(), "draw:gradient" | "draw:hatch" | "draw:fill-image" | "draw:marker" | "draw:stroke-dash" | "draw:opacity")
                // (the default styles, which the others stand on: the writer puts what the model
                // says into those of paragraphs)
                || n.name == "style:default-style"
        })
        .map(|n| {
            let mut n = n.clone();
            let mut picture = None;
            if n.name == "draw:fill-image" {
                if let Some(a) = n.attrs.iter_mut().find(|(k, _)| k == "xlink:href") {
                    picture = c.media.get(a.1.trim_start_matches("./")).cloned();
                    if picture.is_some() {
                        a.1 = "{PIC}".into();
                    }
                }
            }
            // (The faces of a default style stand as families, as in the other styles)
            let xml = if n.name == "style:default-style" { c.portable_xml(&n, "", "") } else { n.to_xml() };
            typeset::OdfDrawDef { xml, picture }
        })
        .collect()
}

fn parse_with(content: &str, styles: &str, meta: &str, settings: &str, media: BTreeMap<String, Arc<Vec<u8>>>) -> (Document, Report) {
    let (doc, rep, _) = parse_traced(content, styles, meta, settings, media, false);
    (doc, rep)
}

fn parse_traced(content: &str, styles: &str, meta: &str, settings: &str, media: BTreeMap<String, Arc<Vec<u8>>>, trace: bool) -> (Document, Report, Trace) {
    let (content_src, styles_src) = (content, styles);
    let (content, styles, meta) = (xml::parse(content), xml::parse(styles), xml::parse(meta));
    let mut st = Styles::default();
    // LibreOffice's built-in paragraph styles stand behind the file's own
    st.add_builtin(&xml::parse(&pool::styles_xml()));
    st.add(&styles);
    st.add(&content);
    let mut c = Conv::new(st);
    c.trace = trace.then(Trace::default);
    c.doc.odf_source = true;
    c.doc.outline_num = outline_levels(&c.st);
    for xml in [styles_src, content_src] {
        c.data_codes.extend(sheet::ods::parse_data_styles(xml));
    }
    c.doc.kinsoku_rules = typeset::KinsokuRules::odf();
    c.media = media;
    c.draw_res = draw_resources(&styles);
    let settings = xml::parse(settings);
    if let Some((begin, end)) = forbidden_chars(&settings) {
        c.doc.kinsoku_rules.no_start = Some(begin);
        c.doc.kinsoku_rules.no_end = Some(end);
    }
    // The distance of the default tab stops is one of the default paragraph style
    c.doc.kinsoku_rules.tab_twips = c.st.default_props("paragraph", "para").get("style:tab-stop-distance").and_then(|v| styles::len_twips(v));
    c.tabs_relative = tabs_relative_to_indent(&settings);
    c.doc.odf_compat = layout_settings(&settings);
    c.doc.kinsoku_rules.spread_at_break = !c.doc.odf_compat.as_ref()
        .is_some_and(|s| s.iter().any(|(n, _, v)| n == "DoNotJustifyLinesWithManualBreak" && v == "true"));
    // LibreOffice adds the space after a paragraph to the space before the next one unless
    // `AddParaTableSpacing` is false (a file that came from a docx says false): the larger of the
    // two then wins. Measured with LibreOffice 25.2.3.2: 2.86pt after and 2.86pt before leave
    // 5.7pt with the setting true or missing, 2.9pt with it false
    c.doc.no_html_auto_space = bool_setting(&settings, "AddParaTableSpacing").unwrap_or(true);
    // "Open file read-only" of the document properties is the nearest thing ODF has to the
    // read-only protection of a docx
    if load_read_only(&settings) {
        c.doc.protection = Some("readOnly".into());
    }
    c.run(&content, &meta);
    c.doc.styles = c.carried_styles();
    c.doc.odf_draw_defs = draw_defs(&styles, &c);
    c.doc.odf_fonts = c
        .fonts
        .take()
        .into_iter()
        .map(|((family, asian), (generic, pitch))| typeset::FontDecl { family, asian, generic, pitch })
        .collect();
    c.doc.box_reader = ooxml::text_box_reader(box_pictures(&c.doc), &c.doc.box_lists);
    c.doc.sync_text_boxes();
    (c.doc, c.rep, c.trace.unwrap_or_default())
}

/// The pictures in the text of the boxes of the document, by their relationship ([`BOX_PICTURE`])
fn box_pictures(d: &Document) -> BTreeMap<String, std::sync::Arc<Vec<u8>>> {
    let mut out = BTreeMap::new();
    let mut take = |p: &Paragraph| {
        for im in &p.images {
            if let Some(rid) = im.shape.as_deref().and_then(|s| s.strip_prefix(BOX_PICTURE)).and_then(|s| s.strip_suffix("-->")) {
                out.insert(rid.to_string(), im.bytes.clone());
            }
        }
    };
    let mut blocks = |bs: &[Block]| {
        for b in bs {
            match b {
                Block::Para(p) => take(p),
                Block::Table(t) => t.all_paragraphs().into_iter().for_each(&mut take),
            }
        }
    };
    blocks(&d.blocks);
    let mut part = |h: &HeadFoot| {
        blocks(&h.blocks);
        blocks(&h.paragraphs.iter().cloned().map(Block::Para).collect::<Vec<_>>());
    };
    [&d.header, &d.footer].into_iter().for_each(&mut part);
    [&d.first_header, &d.first_footer, &d.even_header, &d.even_footer].into_iter().flatten().for_each(&mut part);
    for h in d.sect_hf.values() {
        [&h.header, &h.footer].into_iter().for_each(&mut part);
        [&h.first_header, &h.first_footer, &h.even_header, &h.even_footer].into_iter().flatten().for_each(&mut part);
    }
    out
}

/// What one master page gives to the pages that use it
#[derive(Default)]
struct Seg {
    page: PageSetup,
    header: HeadFoot,
    footer: HeadFoot,
    first_header: Option<HeadFoot>,
    first_footer: Option<HeadFoot>,
    title_pg: bool,
    even_odd: bool,
    even_header: Option<HeadFoot>,
    even_footer: Option<HeadFoot>,
    color: Option<String>,
}

struct Conv {
    st: Styles,
    /// The format codes of the number styles of the file, by name
    data_codes: std::collections::HashMap<String, String>,
    rep: Report,
    list_seq: u32,
    /// The last id handed out to a list, and the id of the latest list of each style: a list
    /// with `text:continue-numbering` carries on the numbers of the one before it
    list_next: u32,
    list_by_style: BTreeMap<String, u32>,
    /// The list each `xml:id` of a list names, for `text:continue-list`
    list_by_xml_id: BTreeMap<String, u32>,
    /// The `draw:gradient` and `draw:opacity` of `styles.xml`, by element name and `draw:name`
    draw_res: BTreeMap<(String, String), Node>,
    /// The anchor type and the graphic properties of the group whose shapes are being read
    group: Option<(String, Props)>,
    /// How far the group is moved to its alignment (see [`Conv::group_shift`])
    group_shift: Option<(f32, f32)>,
    /// The master page of the page that is being read (the first one when none is named)
    cur_master: Option<String>,
    /// What the outermost group being read says about itself (see [`anchor::note_node`]), and a
    /// number that the shapes of one group share
    group_note: Vec<(u32, Node)>,
    doc: Document,
    /// A break after a paragraph or table: the next paragraph starts a page
    pending_break: bool,
    media: BTreeMap<String, Arc<Vec<u8>>>,
    next_id: u32,
    /// Blocks that frames and shapes of a paragraph hold; they follow it
    extra: Vec<Block>,
    /// The tracked changes (see [`changes`])
    ch: changes::Changes,
    /// A tab stop is measured from the left indent of its paragraph (the setting
    /// `TabsRelativeToIndent`, true unless the file says otherwise), not from the margin
    tabs_relative: bool,
    /// Where a paragraph or a table of the body starts a page with a master page of
    /// its own: the index of its block, the master page, the number it gives the page
    seg_marks: Vec<(usize, String, Option<i32>)>,
    /// The values of the variables the document declares, for the conditions of sections
    vars: BTreeMap<String, (String, String)>,
    /// The family type and pitch of the faces the text uses, by family and slot
    /// (East Asian or not), as the file declares them
    fonts: std::cell::RefCell<BTreeMap<(String, bool), (String, String)>>,
    /// The variables of the document as they are first set (a header and a footer show these:
    /// they stand outside the text, and LibreOffice works them out for the page), and as they
    /// stand at the place being read
    var_first: BTreeMap<String, Var>,
    var_now: BTreeMap<String, Var>,
    /// The table just read starts a page (`fo:break-before="page"` of its style)
    table_breaks: bool,
    /// The number a formula cell of a table gives, by the address of its node (see
    /// [`Conv::table_formulas`])
    formula_vals: HashMap<usize, tblcalc::Out>,
    /// The built-in paragraph styles of LibreOffice's (`pool.rs`) that paragraphs stand on
    pool_used: std::cell::RefCell<std::collections::BTreeSet<String>>,
    /// The paragraphs being read go into WordprocessingML (the text of a box or a shape), which
    /// has none of the odt's styles: they hold everything
    frozen: bool,
    /// Where the blocks of the body came from, when a save asks
    trace: Option<Trace>,
}

/// A variable (`text:variable-set`) or a user field (`text:user-field-decl`) with the value it
/// has: the type (`office:value-type`) and the value as the file writes it
#[derive(Clone, Default, Debug)]
struct Var {
    kind: String,
    value: String,
}

/// Where a paragraph stands in lists: the list style and the level of each
/// open `text:list`
#[derive(Clone, Default)]
struct Ctx {
    lists: Vec<(Option<String>, u32)>,
    /// The blocks go to the body of the document (a cell, a note or a header is not)
    top: bool,
    /// The width a table here may take (mm): the text width of the page, or
    /// the width of the cell it stands in
    avail_mm: f32,
    /// The text properties of the style of the cell the blocks are in. A paragraph of the cell
    /// that names no style takes them over the default style's (checked with LibreOffice 25.2: a
    /// paragraph that names a style, even Standard, does not)
    cell_text: Option<Props>,
}

impl Conv {
    fn new(st: Styles) -> Conv {
        Conv {
            st,
            data_codes: Default::default(),
            rep: Report::default(),
            list_seq: 0,
            list_next: 0,
            list_by_style: BTreeMap::new(),
            list_by_xml_id: BTreeMap::new(),
            draw_res: BTreeMap::new(),
            group: None,
            group_shift: None,
            cur_master: None,
            group_note: Vec::new(),
            doc: Document::default(),
            pending_break: false,
            media: BTreeMap::new(),
            next_id: 0,
            extra: Vec::new(),
            ch: Default::default(),
            tabs_relative: true,
            seg_marks: Vec::new(),
            vars: BTreeMap::new(),
            fonts: Default::default(),
            var_first: BTreeMap::new(),
            var_now: BTreeMap::new(),
            table_breaks: false,
            formula_vals: HashMap::new(),
            pool_used: Default::default(),
            frozen: false,
            trace: None,
        }
    }

    fn run(&mut self, content: &Node, meta: &Node) {
        let Some(root) = content.nodes().next() else { return };
        // Defaults of the document: the default paragraph style's face and size
        let text = self.st.default_props("paragraph", "text");
        self.doc.size_pt = text.get("fo:font-size").and_then(|v| len_pt(v));
        self.doc.lang_asian = text.get("style:language-asian").filter(|l| !l.is_empty() && l.as_str() != "zxx").map(|l| {
            match text.get("style:country-asian").filter(|c| !c.is_empty() && c.as_str() != "none") {
                Some(c) => format!("{}-{}", l.to_ascii_lowercase(), c.to_ascii_uppercase()),
                None => l.to_ascii_lowercase(),
            }
        });
        // Kerning of the default style (`style:letter-kerning`): on at every size, or off
        self.doc.kern = (text.get("style:letter-kerning").map(String::as_str) == Some("true")).then_some(0.0);
        // A document with no East Asian default face takes the other face for both: a
        // document with no default face at all set a picture on its line a page too low
        self.doc.odf_default = self.default_looks();
        self.doc.font_latin = self.face(&text, false);
        self.doc.font = self.face(&text, true).or_else(|| self.doc.font_latin.clone());
        // The variables of the document: the conditions of sections look at them
        if let Some(t) = root.child("office:body").and_then(|b| b.child("office:text")) {
            for d in t.nodes().filter(|n| n.name == "text:user-field-decls" || n.name == "text:variable-decls").flat_map(|n| n.nodes()) {
                let Some(name) = d.attr("text:name") else { continue };
                let v = d.attr("office:string-value").or_else(|| d.attr("office:value")).or_else(|| d.attr("office:boolean-value")).unwrap_or_default();
                let kind = d.attr("office:value-type").unwrap_or("string");
                self.vars.insert(name.to_string(), (kind.to_string(), v.to_string()));
            }
            // What the body sets them to (the last value; where the setting stands is not looked at)
            fn sets(n: &Node, vars: &mut BTreeMap<String, (String, String)>) {
                for k in n.nodes() {
                    if k.name == "text:variable-set" {
                        if let Some(name) = k.attr("text:name") {
                            let kind = k.attr("office:value-type").unwrap_or("string");
                            let v = k.attr("office:string-value").or_else(|| k.attr("office:value")).or_else(|| k.attr("office:boolean-value")).map(str::to_string).unwrap_or_else(|| plain_text(k));
                            vars.insert(name.to_string(), (kind.to_string(), v));
                        }
                    }
                    sets(k, vars);
                }
            }
            sets(t, &mut self.vars);
            // The values a variable-get shows: a user field has its value in the declaration; a
            // variable has the value of its first setting
            for d in t.nodes().filter(|n| n.name == "text:user-field-decls" || n.name == "text:variable-decls").flat_map(|n| n.nodes()) {
                let Some(name) = d.attr("text:name") else { continue };
                let kind = d.attr("office:value-type").unwrap_or("string").to_string();
                let value = value_of(d);
                if d.name == "text:user-field-decl" || value.is_some() {
                    self.var_first.insert(name.to_string(), Var { kind, value: value.unwrap_or_default() });
                }
            }
            self.var_now = self.var_first.clone();
            fn first_sets(n: &Node, vars: &mut BTreeMap<String, Var>, seen: &mut std::collections::BTreeSet<String>) {
                for k in n.nodes() {
                    if k.name == "text:variable-set" {
                        if let Some(name) = k.attr("text:name") {
                            if seen.insert(name.to_string()) {
                                let kind = k.attr("office:value-type").unwrap_or("string").to_string();
                                let value = value_of(k).unwrap_or_else(|| plain_text(k));
                                vars.insert(name.to_string(), Var { kind, value });
                            }
                        }
                    }
                    first_sets(k, vars, seen);
                }
            }
            let mut seen = std::collections::BTreeSet::new();
            first_sets(t, &mut self.var_first, &mut seen);
        }
        // Body
        let mut blocks = Vec::new();
        let mut master = None;
        if let Some(office_text) = root.child("office:body").and_then(|b| b.child("office:text")) {
            if let Some(list) = office_text.child("text:tracked-changes") {
                self.rep.record_changes = self.ch.read(list);
            }
            master = self.first_master(office_text);
            self.cur_master = master.clone();
            self.blocks(office_text, &Ctx { avail_mm: self.text_width(master.as_deref()), top: true, ..Default::default() }, &mut blocks);
        }
        self.doc.blocks = blocks;
        self.doc.tracked_changes = self.ch.used;
        changes::renumber(&mut self.doc);
        if self.ch.format_change {
            self.rep.note("a format change of an odt has no old formatting: it can be accepted, not rejected");
        }
        self.page_setup(master);
        if let Some(m) = meta.nodes().next().and_then(|m| m.child("office:meta")) {
            let text = |name: &str| m.child(name).map(plain_text).unwrap_or_default();
            self.doc.props.title = text("dc:title");
            self.doc.props.subject = text("dc:subject");
            self.doc.props.description = text("dc:description");
            let author = text("meta:initial-creator");
            self.doc.props.creator = if author.is_empty() { text("dc:creator") } else { author };
            self.doc.props.keywords = m.nodes().filter(|k| k.name == "meta:keyword").map(plain_text).collect::<Vec<_>>().join(", ");
        }
    }

    // ---- the body -------------------------------------------------------

    fn blocks(&mut self, n: &Node, ctx: &Ctx, out: &mut Vec<Block>) {
        self.blocks_in(n, ctx, out);
    }

    fn blocks_in(&mut self, n: &Node, ctx: &Ctx, out: &mut Vec<Block>) {
        for (i, c) in n.nodes().enumerate() {
            let start = out.len();
            if let Some(t) = self.trace.as_mut().filter(|_| ctx.top) {
                t.path.push(i);
            }
            self.block_in(c, ctx, out);
            if let Some(t) = self.trace.as_mut().filter(|_| ctx.top) {
                t.spans.insert(t.path.clone(), (start, out.len()));
                t.path.pop();
            }
        }
    }

    /// One element of a flow of blocks
    fn block_in(&mut self, c: &Node, ctx: &Ctx, out: &mut Vec<Block>) {
        match c.name.as_str() {
            "text:p" | "text:h" => {
                if ctx.top {
                    let st = self.style_name(c);
                    self.mark_master("paragraph", &st, out);
                }
                out.extend(self.para(c, ctx, None))
            }
            "text:list" => self.list(c, ctx, out),
            "table:table" => {
                if ctx.top {
                    if let Some(st) = c.attr("table:style-name") {
                        self.mark_master("table", st, out);
                    }
                }
                if let Some(t) = self.table(c, ctx) {
                    if std::mem::take(&mut self.table_breaks) && !out.is_empty() {
                        out.push(Block::Para(break_stub()));
                    }
                    out.push(Block::Table(t));
                }
            }
            // A section, an index or a change-tracked region holds blocks
            "text:section" => {
                // A section with `text:display` "none" is hidden; one with "condition" is
                // hidden when its condition is true (LibreOffice hides it too when it cannot
                // work the condition out). A hidden section is not shown; it is kept to be
                // written back
                let display = c.attr("text:display").unwrap_or("true");
                let condition = c.attr("text:condition").unwrap_or_default();
                let hidden = match display {
                    "none" => true,
                    "condition" => cond::eval(condition, &self.vars.iter().map(|(k, v)| (k.clone(), v.1.clone())).collect()).unwrap_or(true),
                    _ => false,
                };
                if hidden {
                    if ctx.top {
                        let mut inner = Vec::new();
                        self.blocks(c, &Ctx { top: false, ..ctx.clone() }, &mut inner);
                        self.doc.hidden_sections.push(typeset::HiddenSection {
                            at: out.len(),
                            name: c.attr("text:name").unwrap_or_default().to_string(),
                            display: display.to_string(),
                            condition: condition.to_string(),
                            vars: self.vars.iter().map(|(k, v)| (k.clone(), v.0.clone(), v.1.clone())).collect(),
                            blocks: inner,
                        });
                    } else {
                        self.rep.note("a hidden section in a table or a frame is not shown, and is lost on saving");
                    }
                    return;
                }
                if c.attr("text:style-name").is_some_and(|s| self.st.props("section", s, "section").get("officework:columns").and_then(|n| n.parse::<u32>().ok()).unwrap_or(1) > 1) {
                    self.rep.note("a section in columns is shown in one column");
                }
                self.blocks_in(c, ctx, out)
            }
            "text:table-of-content" | "text:alphabetical-index" | "text:illustration-index" | "text:table-index"
            | "text:object-index" | "text:user-index" | "text:bibliography" => {
                self.rep.note("目次・索引(今の字だけが残る。保存で失われる)");
                self.blocks_in(c, ctx, out)
            }
            "text:index-body" | "loext:content-control" => self.blocks_in(c, ctx, out),
            "text:index-title" => self.blocks_in(c, ctx, out),
            "text:change-start" | "text:change-end" | "text:change" => self.block_marker(c),
            "text:forms" | "office:forms" => {
                if c.child("form:form").is_some() {
                    self.rep.note("フォームの部品(読み込めない。保存で失われる)");
                }
            }
            "text:soft-page-break" | "text:sequence-decls" | "text:variable-decls" | "text:user-field-decls"
            | "text:tracked-changes" | "text:dde-connection-decls"
            | "text:alphabetical-index-auto-mark-file" | "text:table-of-content-source"
            | "text:index-source-styles" | "table:content-validations" => {}
            other if other.starts_with("draw:") => {
                let mut col = Collector::default();
                self.draw(c, &mut col);
                let mut p = Paragraph::default();
                p.images = col.images.into_iter().map(|(_, i)| i).collect();
                p.anchors = col.anchors;
                if !p.images.is_empty() || !p.anchors.is_empty() {
                    out.push(Block::Para(p));
                }
                out.append(&mut self.extra);
            }
            "table:calculation-settings" | "table:table-source" | "text:section-source" | "text:bibliography-source" => {}
            other => self.rep.note(&format!("{other} is not read")),
        }
    }

    fn list(&mut self, n: &Node, ctx: &Ctx, out: &mut Vec<Block>) {
        let style = n.attr("text:style-name").map(str::to_string).or_else(|| ctx.lists.last().and_then(|l| l.0.clone()));
        let mut inner = ctx.clone();
        let level = inner.lists.last().map_or(0, |l| l.1) + 1;
        if inner.lists.is_empty() {
            let key = n.attr("text:style-name").unwrap_or_default().to_string();
            // `text:continue-list` names the list this one goes on from (ODF 1.3 19.874.1);
            // `text:continue-numbering` goes on from the last list of the same style
            let from = n.attr("text:continue-list").and_then(|x| self.list_by_xml_id.get(x).copied());
            let carry = n.attr("text:continue-numbering") == Some("true");
            let id = from.or_else(|| carry.then(|| self.list_by_style.get(&key).copied()).flatten()).unwrap_or_else(|| {
                self.list_next += 1;
                self.list_next
            });
            self.list_by_style.insert(key, id);
            if let Some(x) = n.attr("xml:id") {
                self.list_by_xml_id.insert(x.to_string(), id);
            }
            self.list_seq = id;
        }
        inner.lists.push((style, level));
        for item in n.nodes() {
            match item.name.as_str() {
                "text:list-item" | "text:list-header" => {
                    let numbered = item.name == "text:list-item";
                    let mut first = true;
                    for c in item.nodes() {
                        match c.name.as_str() {
                            "text:p" | "text:h" => {
                                let mark = first && numbered;
                                if ctx.top {
                                    let st = self.style_name(c);
                                    self.mark_master("paragraph", &st, out);
                                }
                                out.extend(self.para(c, &inner, Some(mark)));
                                first = false;
                            }
                            "text:list" => self.list(c, &inner, out),
                            "table:table" => {
                                if let Some(t) = self.table(c, &inner) {
                                    out.push(Block::Table(t));
                                }
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// A paragraph or a table whose style names a master page starts a page of that
    /// master page (ODF 1.3, 20.309 `style:master-page-name`)
    fn mark_master(&mut self, family: &str, style: &str, out: &[Block]) {
        let Some(m) = self.st.find(family, style, |st| st.master_page.clone()) else { return };
        // Drawings that stand alone before the paragraph (anchored to a page) are on its page
        let drawings_only = |b: &Block| matches!(b, Block::Para(p) if p.runs.iter().all(|r| r.text.is_empty()) && (!p.images.is_empty() || !p.anchors.is_empty()));
        let at = if out.iter().all(drawings_only) { 0 } else { out.len() };
        let number = self.st.props(family, style, "para").get("style:page-number").and_then(|v| v.trim().parse::<i32>().ok());
        self.cur_master = Some(m.clone());
        self.seg_marks.push((at, m, number));
    }

    // ---- paragraphs -----------------------------------------------------

    /// One paragraph (a heading too). `list` is `Some(has_mark)` inside a
    /// list item
    fn para(&mut self, n: &Node, ctx: &Ctx, list: Option<bool>) -> Vec<Block> {
        let sname = self.style_name(n);
        let pp = self.para_pp(&sname);
        // The named style the paragraph stands on, when the file defines it: the paragraph then
        // keeps only what it says over that style (`layers.rs`)
        let layer_named = self.layer_style(&sname);
        let layer_tp = layer_named.as_ref().map(|nm| self.st.props("paragraph", nm, "text"));
        let (mut p, mut tp) = self.shell(n);
        if n.name == "text:p" && n.attr("text:style-name").is_none_or(str::is_empty) {
            if let Some(cell) = &ctx.cell_text {
                tp.extend(cell.iter().map(|(k, v)| (k.clone(), v.clone())));
            }
        }
        if self.pending_break {
            p.page_break_before = true;
            self.pending_break = false;
        }
        if pp.get("fo:break-after").map(String::as_str) == Some("page") {
            self.pending_break = true;
        }
        // Lists: the level gives the indents and the mark
        if let Some(has_mark) = list {
            self.list_props(&mut p, ctx, &sname, &pp, has_mark);
        }
        // A heading outside a list is numbered by the outline numbering, unless its style says
        // that it has no list style (`style:list-style-name=""`)
        if list.is_none() && n.name == "text:h" && !self.st.outline.is_empty() {
            let named = self.st.find("paragraph", &sname, |s| s.list_style.clone());
            if named.as_deref().is_none_or(|l| l == self.st.outline_name) {
                self.outline_props(&mut p, n, &sname, &pp);
            }
        }
        // Content
        let mut col = Collector::default();
        self.inline(n, &tp, &mut col, &mut Vec::new());
        p.images = col.images.iter().map(|(_, i)| i.clone()).collect();
        p.anchors = col.anchors.clone();
        p.anchor_offs = col.anchor_offs.clone();
        let events = col.events.clone();
        p.bookmarks = col.marks.iter().map(|(_, m)| m.clone()).collect();
        p.fields = std::mem::take(&mut col.fields);
        p.comments = std::mem::take(&mut col.comments);
        let on_top_mm = col.frame_on_top_mm;
        let empty_span = col.empty_span.take();
        p.runs = col.finish(self, layer_tp.as_ref());
        // (A space at the end of the paragraph is dropped: a mark after it stands at the end)
        let end: usize = p.runs.iter().map(|r| r.text.len()).sum();
        for m in &mut p.bookmarks {
            m.off = m.off.min(end);
        }
        // The shapes of the line make a line at least as high as they are (LibreOffice sets the
        // line by the tallest thing in it; the shapes themselves are anchors the layout places)
        let only_frame = p.runs.iter().all(|r| r.text.trim().is_empty());
        let mut line_fixed = false;
        if on_top_mm > 0.0 && only_frame && p.line_pt.is_none() {
            p.line_pt = Some((on_top_mm * 72.0 / 25.4, true));
            p.line_drawn_pt = p.line_pt.map(|l| l.0);
            line_fixed = true;
        }
        // `style:contextual-spacing`: no space between paragraphs of one style. The model keeps
        // the property and the named style it is compared by (LibreOffice compares the named
        // paragraph styles); the layout cuts the space (`theme::compose`), so an edit between
        // two such paragraphs changes the spacing with it
        // LibreOffice's own files of before ODF 1.3 write it as `loext:contextual-spacing`, and it
        // reads both (checked on 2026-11-11 with tdf75221: no space between the paragraphs of
        // the style Text body, whose margins are 0.25cm)
        let flagged = ["style:contextual-spacing", "loext:contextual-spacing"]
            .iter()
            .any(|k| pp.get(*k).map(String::as_str) == Some("true"));
        if flagged {
            p.contextual_spacing = Some(true);
        }
        // The paragraph keeps the name of its named style, over which its own properties stand.
        // A heading of Heading N (N its level) stays without one: its role is its style, and the
        // writer and the layout name it by the level
        p.style_id = self.named_style(n, &sname, &p);
        // A heading or paragraph with no run keeps its line. The paragraph mark
        // (`loext:marker-style-name`, on top of the paragraph style) gives the height of
        // that line, as the properties of the mark do in a docx. In a file with the
        // compatibility option of Word (the mark of a paragraph gives the height of its last
        // line), LibreOffice measures the line in the East Asian font when the text properties
        // name a CJK language for East Asian text. Checked with an empty heading whose East
        // Asian size was changed: the line followed it, the Western size did not. A file of
        // LibreOffice's own measures it in the Western font
        let word_mark = self.doc.odf_compat.as_ref().is_some_and(|c| {
            c.iter().any(|(n, _, v)| n == "ApplyParagraphMarkFormatToEmptyLineAtEndOfParagraph" && v == "true")
        });
        let marker = n.attr("loext:marker-style-name");
        let level_formats = p.list_size_pt.is_some();
        let look = match marker {
            Some(m) => self.look(&tp, &[self.st.props("text", m, "text")]),
            None => tp.clone(),
        };
        let asian = word_mark
            && look
                .get("style:language-asian")
                .is_some_and(|l| matches!(l.as_str(), "ja" | "zh" | "ko"));
        let mut mark_fmt = self.char_fmt(&look, asian);
        mark_fmt.explicit.whole = true;
        // A mark that LibreOffice measures in the East Asian face says the East Asian language
        // that makes it so, also when it is the default's (the writer puts it on the marker style)
        if asian {
            mark_fmt.lang = look.get("style:language-asian").map(|l| match look.get("style:country-asian").filter(|c| !c.is_empty() && c.as_str() != "none") {
                Some(c) => format!("{}-{}", l.to_ascii_lowercase(), c.to_ascii_uppercase()),
                None => l.to_ascii_lowercase(),
            });
        }
        let mut mark = Run { text: String::new(), size_pt: self.size_of(&look, asian), font: self.face(&look, asian), fmt: mark_fmt };
        // A mark that says nothing over the paragraph's named style is left to the style (and the
        // writer writes no marker for it): the file had none, and LibreOffice measures the line by
        // the style alone then
        let mut mark_says = true;
        // (A marker the file gives stays whatever it says: LibreOffice formats the label of a list
        // item by it)
        if let Some(named) = layer_tp.as_ref().filter(|_| marker.is_none()) {
            let same = self.char_fmt(&look, asian) == self.char_fmt(named, asian)
                && self.size_of(&look, asian) == self.size_of(named, asian)
                && self.face_raw(&look, asian) == self.face_raw(named, asian)
                && layers::lang_tag(&look, asian) == layers::lang_tag(named, asian);
            if same {
                mark_says = false;
                mark = self.run_from(String::new(), &look, asian, Some(named));
                mark.fmt.explicit.asian = asian;
            }
        }
        if p.runs.is_empty() {
            p.odf_empty_face = if asian { self.face(&look, false) } else { None };
            p.odf_empty_span = empty_span.and_then(|s| Some((self.face(&s, false), self.size_of(&s, false)?)));
            p.runs.push(mark);
        } else if mark_says && word_mark && !(list.is_some() && marker.is_none() && level_formats) {
            // The mark of a paragraph with text gives the height of its last line. A list item
            // that has no mark of its own in the file, and whose list level formats its label
            // (the size, the weight, the face or the colour), is left without one: the writer
            // writes a mark as the paragraph's `loext:marker-style-name`, and LibreOffice then
            // formats the label by it over the character style of the level, where the file's
            // paragraph had its paragraph style under the level (the label of the first heading
            // of 2f890747 went up by 2pt and no longer stood in the line of the text)
            p.mark = Some(Box::new(mark));
        }
        // A tab stop counts from the left indent, which a list may have given (the model counts
        // from the margin, as a docx does)
        if self.tabs_relative {
            for t in &mut p.tab_stops {
                t.twips += p.left_twips;
            }
        }
        if self.frozen {
            // (Held whole: the styles are not put under it again)
            p.align_explicit = true;
            p.before_explicit = true;
            p.after_explicit = true;
            p.line_explicit = true;
            p.indent_explicit = true;
            p.tabs_explicit = true;
            p.border_explicit = true;
        }
        if let Some(nm) = &layer_named {
            // (The number of an outline level gives the indents as a list level does)
            let in_list = list.is_some() || p.outline_num;
            self.unlayer_para(&mut p, &sname, nm, in_list, line_fixed);
        }
        let mut out: Vec<Block> = self.track(p, events).into_iter().map(Block::Para).collect();
        out.append(&mut self.extra);
        out
    }

    /// The named style a paragraph keeps (`Paragraph::style_id`), or none when its heading level
    /// says it
    fn named_style(&self, n: &Node, sname: &str, p: &Paragraph) -> Option<String> {
        let named = self.st.named("paragraph", sname);
        // (A name that nothing defines stays: LibreOffice then uses its own definition of that
        // name if it has one, and the default style if not)
        let named = if named.is_empty() || self.st.style("paragraph", &named).is_some_and(|s| s.auto) { "Standard".to_string() } else { named };
        if n.name == "text:h" {
            if let ParaStyle::Heading(lv) = p.style {
                if named == format!("Heading_20_{lv}") {
                    return None;
                }
            }
        }
        Some(typeset::canonical_style_name(&named).to_string())
    }

    /// The named character style a `text:style-name` stands on, if the file (or LibreOffice) has it
    fn named_char_style(&self, s: &str) -> Option<String> {
        let named = self.st.named("text", s);
        self.st.style("text", &named).filter(|x| !x.auto).map(|_| named)
    }

    /// The text properties of the style of a span or a link, with the name of its named character
    /// style among them
    fn span_props(&self, s: &str) -> Props {
        let mut p = self.st.props("text", s, "text");
        if let Some(n) = self.named_char_style(s) {
            p.insert(CHAR_STYLE_KEY.into(), n);
        }
        p
    }

    /// The paragraph style of a `text:p` or `text:h`. A heading that names no
    /// style takes "Heading N" of its outline level, as LibreOffice's import does
    fn style_name(&self, n: &Node) -> String {
        let named = n.attr("text:style-name").unwrap_or_default();
        if named.is_empty() && n.name == "text:h" {
            let lv = n.attr("text:outline-level").and_then(|v| v.parse::<u8>().ok()).unwrap_or(1).clamp(1, 10);
            let heading = format!("Heading_20_{lv}");
            if self.st.style("paragraph", &heading).is_some() {
                return heading;
            }
        }
        named.to_string()
    }

    /// A paragraph with its properties and no content, and the text properties
    /// of its style
    fn shell(&mut self, n: &Node) -> (Paragraph, Props) {
        let sname = self.style_name(n);
        let pp = self.para_pp(&sname);
        let tp = self.st.props("paragraph", &sname, "text");
        let mut p = Paragraph::default();
        // Heading
        if n.name == "text:h" {
            let lv = n
                .attr("text:outline-level")
                .and_then(|v| v.parse::<u8>().ok())
                .or_else(|| self.st.find("paragraph", &sname, |s| s.outline))
                .unwrap_or(1);
            p.style = ParaStyle::Heading(lv.clamp(1, 9));
        }
        self.para_props(&mut p, &pp, &sname);
        (p, tp)
    }

    fn para_props(&mut self, p: &mut Paragraph, pp: &Props, style: &str) {
        p.align = match pp.get("fo:text-align").map(String::as_str) {
            Some("center") => Align::Center,
            Some("end") | Some("right") => Align::Right,
            Some("justify") => justified(pp),
            _ => Align::Left,
        };
        p.align_explicit = pp.contains_key("fo:text-align");
        if let Some(v) = pp.get("fo:margin-left").and_then(|v| len_twips(v)) {
            p.left_twips = v;
        }
        if let Some(v) = pp.get("fo:margin-right").and_then(|v| len_twips(v)) {
            p.right_twips = v;
        }
        if let Some(v) = pp.get("fo:text-indent").and_then(|v| len_twips(v)) {
            p.first_line_twips = v;
        }
        p.indent_explicit = pp.contains_key("fo:margin-left") || pp.contains_key("fo:text-indent");
        // The indents in characters, for a save (100 = one character)
        let chars = |k: &str| pp.get(k).and_then(|v| in_characters(v)).filter(|c| c.1).map(|c| (c.0 * 100.0).round() as i32);
        let (left, right, first) = (chars("loext:margin-left"), chars("loext:margin-right"), chars("loext:text-indent"));
        if left.or(right).or(first).is_some() {
            p.ind_chars = Some(Box::new(typeset::IndChars {
                left,
                right,
                first_line: first.filter(|v| *v >= 0),
                hanging: first.filter(|v| *v < 0).map(|v| -v),
                at: [p.left_twips, p.right_twips, p.first_line_twips],
                ..Default::default()
            }));
        }
        if let Some(v) = pp.get("fo:margin-top").and_then(|v| twips_pt(v)) {
            p.space_before_pt = v;
            p.before_explicit = true;
        }
        if let Some(v) = pp.get("fo:margin-bottom").and_then(|v| twips_pt(v)) {
            p.space_after_pt = v;
            p.after_explicit = true;
        }
        if let Some(v) = pp.get("fo:line-height") {
            if let Some(pc) = v.strip_suffix('%') {
                p.line_spacing = pc.trim().parse::<f32>().map_or(0.0, |x| x / 100.0);
                // 100% is single spacing, which is what none says
                if (p.line_spacing - 1.0).abs() < 0.001 {
                    p.line_spacing = 0.0;
                }
            } else if let Some(pt) = twips_pt(v) {
                if pt > 0.0 {
                    p.line_pt = Some((pt, true));
                }
            }
        } else if let Some(pt) = pp.get("style:line-height-at-least").and_then(|v| twips_pt(v)) {
            p.line_pt = Some((pt, false));
        }
        // `style:line-break` (LibreOffice's "forbidden
        // rules"): "strict" applies the lists of characters that may not
        // begin or end a line, "normal" does not. `style:punctuation-wrap`:
        // "hanging" lets 、。 stand past the end of a line, "simple" does not.
        // Left out, LibreOffice takes "strict" and "hanging" (it writes both
        // into its default paragraph style)
        match pp.get("style:line-break").map(String::as_str) {
            Some("strict") => p.flags.kinsoku = Some(true),
            Some("normal") => p.flags.kinsoku = Some(false),
            _ => {}
        }
        match pp.get("style:punctuation-wrap").map(String::as_str) {
            Some("hanging") => p.flags.overflow_punct = Some(true),
            Some("simple") => p.flags.overflow_punct = Some(false),
            _ => {}
        }
        // Whether the lines stand on the page's line grid (yes when left out)
        p.no_grid = pp.get("style:snap-to-layout-grid").map(|v| v == "false");
        // `style:text-autospace`: "none" turns off the space between East Asian
        // text and Western letters and digits. "ideograph-alpha", which LibreOffice
        // writes into its default style, is what the layout does anyway
        if pp.get("style:text-autospace").map(String::as_str) == Some("none") {
            p.auto_space_de = Some(false);
            p.auto_space_dn = Some(false);
        }
        // The direction of the lines (ODF 1.3, 20.395): right to left, or the lines run down
        // the page. The layout does not set a paragraph from right to left or downwards by
        // itself; the model holds it so that saving writes it back
        match pp.get("style:writing-mode").map(String::as_str) {
            Some("rl-tb") | Some("rl") => p.flags.bidi = Some(true),
            Some("tb-rl") | Some("tb") => p.flags.text_dir = Some(typeset::TextDir::TbRl),
            Some("tb-lr") => p.flags.text_dir = Some(typeset::TextDir::TbLrV),
            _ => {}
        }
        if pp.get("fo:break-before").map(String::as_str) == Some("page") {
            p.page_break_before = true;
        }
        if pp.get("fo:keep-with-next").map(String::as_str) == Some("always") {
            p.keep_next = Some(true);
        }
        // Widows and orphans (ODF 1.3, 20.206 and 20.212): without a count of 2 or more LibreOffice
        // sets no control (26.8.3.1, 2026-12-11: a paragraph's first line stays at the foot of a
        // page and its last line alone starts the next, in a file that states neither)
        let count = |k: &str| pp.get(k).and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(0);
        p.widow_control = Some(count("fo:widows") >= 2 || count("fo:orphans") >= 2);
        if let Some(c) = pp.get("fo:background-color").and_then(|v| color_of(v)) {
            p.shade = Some(c);
        }
        if let Some(bd) = border_of_props(pp).filter(|b| b.present()) {
            p.border = bd;
            p.boxed = bd.top && bd.bottom && bd.left && bd.right;
        }
        if let Some(t) = self.st.tabs("paragraph", style) {
            p.tab_stops = tab_stops_of(t);
        }
        // `style:drop-cap` (ODF 1.3, 17.6.1): the capital covers `style:lines` lines (a style of
        // one line has none), takes `style:length` letters (`word`: the first word, which is
        // taken here as one letter) and stands `style:distance` from the text
        let lines = pp.get("style:drop-cap-lines").and_then(|v| v.trim().parse::<u8>().ok()).unwrap_or(0);
        if lines >= 2 {
            let length = pp.get("style:drop-cap-length").and_then(|v| v.trim().parse::<u8>().ok()).unwrap_or(1).max(1);
            let distance_mm = pp.get("style:drop-cap-distance").and_then(|v| len_mm(v)).unwrap_or(0.0);
            // The character style of the capital: its format and face apply to the capital only
            let style = pp.get("style:drop-cap-style-name").map(|name| {
                let tp = self.span_props(name);
                typeset::DropCapStyle { name: name.clone(), fmt: self.char_fmt(&tp, false), font: self.face(&tp, false) }
            });
            p.dropcap = true;
            p.dropcap_odf = Some(typeset::DropCapOdf { lines: lines.min(9), length, distance_mm, style });
        }
    }

    /// The number of a heading comes from the level of the outline numbering (the layout counts
    /// it); the level gives the indents and the look of the number as a list level does
    fn outline_props(&mut self, p: &mut Paragraph, n: &Node, style: &str, pp: &Props) {
        let level = n.attr("text:outline-level").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).clamp(1, 10);
        let Some(lv) = self.st.outline.iter().find(|l| l.level == level).cloned() else { return };
        p.outline_num = true;
        self.level_props(p, &lv, style, pp);
        // The number is followed by a tab unless the level says a space or nothing
        // (`text:label-followed-by`): the text then comes right behind it
        p.list_no_tab = matches!(lv.props.get("text:label-followed-by").map(String::as_str), Some("space" | "nothing"));
    }

    fn list_props(&mut self, p: &mut Paragraph, ctx: &Ctx, style: &str, pp: &Props, has_mark: bool) {
        let Some((lname, level)) = ctx.lists.last().cloned() else { return };
        // A paragraph style may name its own list style
        let lname = lname.or_else(|| self.st.find("paragraph", style, |s| s.list_style.clone()));
        p.indent = (level.saturating_sub(1)).min(8) as u8;
        let lv = lname
            .as_ref()
            .and_then(|n| self.st.lists.get(n))
            .and_then(|ls| ls.iter().find(|l| l.level as u32 == level).or_else(|| ls.last()))
            .cloned();
        p.list_id = Some(self.list_seq.max(1));
        let Some(lv) = lv else {
            p.list = ListKind::Bullet;
            return;
        };
        if has_mark {
            match lv.kind.as_str() {
                "number" => {
                    p.list = ListKind::Number;
                    p.list_fmt = Some(num_fmt(lv.attrs.get("style:num-format").map(String::as_str).unwrap_or("1")));
                    let pre = lv.attrs.get("style:num-prefix").cloned().unwrap_or_default();
                    let suf = lv.attrs.get("style:num-suffix").cloned().unwrap_or_default();
                    p.list_text = Some(format!("{pre}%{level}{suf}"));
                }
                "bullet" => {
                    p.list = ListKind::Bullet;
                    p.list_text = Some(lv.attrs.get("text:bullet-char").cloned().unwrap_or_else(|| "•".into()));
                }
                _ => p.list = ListKind::Bullet,
            }
        } else {
            // A paragraph of the item with no mark of its own lines up with the text
            p.list = ListKind::None;
        }
        self.level_props(p, &lv, style, pp);
    }

    /// The indents of a list level (or of a level of the outline numbering) for a paragraph that
    /// stands at it, and the look of its mark
    fn level_props(&mut self, p: &mut Paragraph, lv: &ListLevel, style: &str, pp: &Props) {
        // The indents of the level, unless the paragraph says its own
        let (left, first) = (
            lv.props.get("fo:margin-left").and_then(|v| len_twips(v)),
            lv.props.get("fo:text-indent").and_then(|v| len_twips(v)),
        );
        let (sb, mw) = (
            lv.props.get("text:space-before").and_then(|v| len_twips(v)),
            lv.props.get("text:min-label-width").and_then(|v| len_twips(v)),
        );
        let (l, f) = match (left, first, sb, mw) {
            (Some(l), f, _, _) => (l, f.unwrap_or(0)),
            (None, _, sb, mw) => (sb.unwrap_or(0) + mw.unwrap_or(0), -mw.unwrap_or(0)),
        };
        // A list level in the old mode (`text:space-before`, `text:min-label-width`, no label
        // alignment) sets the indents of its paragraphs whatever their own say: LibreOffice's
        // paragraphs of such a list carry `fo:margin-left="0cm"`, and stand at the list's place
        let old_mode = left.is_none() && (sb.is_some() || mw.is_some());
        // The least space between the mark and the text (the old mode only)
        if old_mode {
            p.list_gap_pt = lv.props.get("text:min-label-distance").and_then(|v| len_pt(v)).unwrap_or(0.0);
        }
        // (An indent that the paragraph has only from a style further up, such as the Standard
        // style the list paragraph style stands on, does not count: checked on 972db91c, where
        // LibreOffice puts the label at the level's indent and not at the 1.27cm of Standard)
        let own = |key: &str| pp.contains_key(key) && self.st.says("paragraph", style, "para", key);
        if old_mode || !own("fo:margin-left") {
            p.left_twips = l;
        }
        if old_mode || !own("fo:text-indent") {
            p.first_line_twips = f;
        }
        p.indent_explicit = true;
        // The mark: the text style the level names, and the level's own text properties on top
        let mut lt = lv.attrs.get("text:style-name").map(|n| self.st.props("text", n, "text")).unwrap_or_default();
        let own: Props = lv.text.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        for (k, v) in &lv.text {
            lt.insert(k.clone(), v.clone());
        }
        if let Some(c) = lt.get("fo:color").and_then(|v| color_of(v)) {
            p.list_color = Some(c);
        }
        // The face the level itself names is the face of the mark's character (a bullet of the
        // Symbol face); the character style's own face is the one of the label's text
        p.list_font = self.face(&own, false).or_else(|| self.face(&lt, false));
        // (In the old mode the mark is aligned inside `text:min-label-width`: not read)
        p.list_jc = match lv.props.get("fo:text-align").map(String::as_str) {
            Some("end" | "right") if !old_mode => 1.0,
            Some("center") if !old_mode => 0.5,
            _ => 0.0,
        };
        p.list_bold = lt.get("fo:font-weight").is_some_and(|w| w == "bold" || w.parse::<u32>().is_ok_and(|n| n >= 600));
        if let Some(sz) = lt.get("fo:font-size").filter(|v| v.ends_with("pt")).and_then(|v| len_pt(v)) {
            p.list_size_pt = Some(sz);
        }
    }

    // ---- inline content -------------------------------------------------

    /// Walk the content of a paragraph. `stack` holds the text styles of
    /// the open spans; `base` is the paragraph style's text properties
    fn inline(&mut self, n: &Node, base: &Props, col: &mut Collector, stack: &mut Vec<Props>) {
        for k in &n.kids {
            match k {
                Kid::Text(t) => col.text(t, &self.look(base, stack)),
                Kid::Node(c) => match c.name.as_str() {
                    "text:span" => {
                        let p = c.attr("text:style-name").map(|s| self.span_props(s)).unwrap_or_default();
                        let says = !p.is_empty();
                        stack.push(p);
                        let had = col.parts.len();
                        self.inline(c, base, col, stack);
                        // (Of nested spans the inner one alone counts)
                        let inner = c.kids.iter().any(|k| matches!(k, Kid::Node(n) if n.name == "text:span"));
                        if says && !inner && col.parts.len() == had {
                            col.empty_span = stack.last().map(|own| self.look(base, std::slice::from_ref(own)));
                        }
                        stack.pop();
                    }
                    "text:a" => {
                        let href = c.attr("xlink:href").map(str::to_string);
                        let p = c.attr("text:style-name").map(|s| self.span_props(s)).unwrap_or_default();
                        stack.push(p);
                        let was = std::mem::replace(&mut col.link, href);
                        self.inline(c, base, col, stack);
                        col.link = was;
                        stack.pop();
                    }
                    "text:s" => {
                        let n = c.attr("text:c").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1);
                        col.exact(&" ".repeat(n), &self.look(base, stack));
                    }
                    "text:tab" => col.exact("\t", &self.look(base, stack)),
                    "text:line-break" => col.exact("\n", &self.look(base, stack)),
                    "text:page-number" => col.exact(&PAGE_MARK.to_string(), &self.look(base, stack)),
                    "text:page-count" => col.exact(&PAGES_MARK.to_string(), &self.look(base, stack)),
                    "text:date" | "text:time" | "text:text-input" => self.field(c, base, col, stack),
                    "text:variable-set" | "text:variable-get" | "text:user-field-get" => self.variable(c, base, col, stack),
                    // Fields and marks whose shown text is in them
                    "text:title" | "text:subject" | "text:author-name"
                    | "text:file-name" | "text:sheet-name" | "text:initial-creator" | "text:creator"
                    | "text:description" | "text:keywords"
                    | "text:user-defined" | "text:expression" | "text:sequence"
                    | "text:chapter" | "text:bookmark-ref" | "text:reference-ref" | "text:sequence-ref"
                    | "text:word-count" | "text:character-count" | "text:paragraph-count"
                    | "text:modification-date" | "text:creation-date" | "text:print-date"
                    | "text:conditional-text" | "text:hidden-text"
                    | "text:database-display" | "text:meta-field" | "text:ruby-base" => {
                        if c.name != "text:ruby-base" {
                            self.rep.note("フィールド(日付・変数・参照など。今の字だけが残る。保存で失われる)");
                        }
                        self.inline(c, base, col, stack)
                    }
                    "loext:content-control" => {
                        let from = col.len();
                        self.inline(c, base, col, stack);
                        let to = col.len();
                        if to > from {
                            col.controls.push((from, to));
                        }
                    }
                    "text:meta" | "text:variable-input" | "text:bibliography-mark"
                    | "text:toc-mark" | "text:toc-mark-start" | "text:alphabetical-index-mark" => self.inline(c, base, col, stack),
                    "draw:a" => self.inline(c, base, col, stack),
                    "text:placeholder" => {}
                    "text:note" => {
                        let endnote = c.attr("text:note-class") == Some("endnote");
                        self.next_id += 1;
                        let id = format!("{}{}", if endnote { "e" } else { "f" }, self.next_id);
                        let mut body = Vec::new();
                        if let Some(b) = c.child("text:note-body") {
                            let saved = std::mem::take(&mut self.extra);
                            self.blocks(b, &Ctx { avail_mm: 150.0, ..Default::default() }, &mut body);
                            self.extra = saved;
                        }
                        let paragraphs: Vec<Paragraph> = body.into_iter().filter_map(|b| if let Block::Para(p) = b { Some(p) } else { None }).collect();
                        self.doc.footnotes.push(Footnote { id: id.clone(), endnote, paragraphs, added: false, edited: false });
                        col.note(&self.look(base, stack), FootnoteRef { id, endnote });
                    }
                    "text:annotation" | "text:annotation-end" => {}
                    "text:bookmark" | "text:bookmark-start" | "text:bookmark-end" => {
                        if let Some(name) = c.attr("text:name") {
                            col.bookmark(c.name.as_str(), name);
                        }
                    }
                    // A ruby: the text over the base is on the runs of the base
                    "text:ruby" => {
                        let over = c.child("text:ruby-text").map(plain_text).unwrap_or_default();
                        let mut p = Props::new();
                        if !over.is_empty() {
                            p.insert(RUBY_KEY.into(), over);
                        }
                        stack.push(p);
                        for b in c.nodes().filter(|b| b.name == "text:ruby-base") {
                            self.inline(b, base, col, stack);
                        }
                        stack.pop();
                    }
                    // A comment: its author and its text, for the paragraph it stands in
                    "office:annotation" => {
                        let author = c.child("dc:creator").map(plain_text).unwrap_or_default();
                        let text = c.nodes().filter(|n| matches!(n.name.as_str(), "text:p" | "text:h")).map(plain_text).collect::<Vec<_>>().join("\n");
                        let date = c.child("dc:date").map(plain_text).map(|d| d.trim().to_string()).filter(|d| !d.is_empty());
                        let initials = ["meta:creator-initials", "meta:sender-initials"]
                            .iter()
                            .find_map(|n| c.child(n).map(plain_text))
                            .map(|d| d.trim().to_string())
                            .filter(|d| !d.is_empty());
                        col.comments.push(typeset::Comment { author, text, date, initials, ..Default::default() });
                    }
                    "text:soft-page-break" | "text:ruby-text" | "office:annotation-end" => {}
                    "text:reference-mark" | "text:reference-mark-start" | "text:reference-mark-end" => {
                        self.rep.note("reference marks are not read (a bookmark is)");
                    }
                    "text:change-start" | "text:change-end" | "text:change" => {
                        if let Some(id) = c.attr("text:change-id") {
                            let id = id.to_string();
                            let ev = match c.name.as_str() {
                                "text:change-start" => changes::Ev::Start(id),
                                "text:change-end" => changes::Ev::End(id),
                                _ => changes::Ev::Point(id),
                            };
                            col.events.push((col.len(), ev));
                        }
                    }
                    other if other.starts_with("draw:") => self.draw(c, col),
                    "text:p" | "text:h" => {}
                    other => {
                        self.rep.note(&format!("{other} in a paragraph is not read"));
                        self.inline(c, base, col, stack)
                    }
                },
            }
        }
    }

    /// A date, a time or an input field. The shown text stays on the runs; the
    /// marks of a field (as a docx field holds them) say what it is: `DATE` and
    /// `TIME` with the picture of the format (`text:fixed` gives the mark `locked`:
    /// the text is the date it was made on), `FILLIN` with the prompt. A date or
    /// a time that is not fixed shows now, as LibreOffice shows it when it opens
    /// the file. A format that has no picture is read as shown text only
    fn field(&mut self, c: &Node, base: &Props, col: &mut Collector, stack: &mut [Props]) {
        let mut shown = plain_text(c);
        let fixed = c.attr("text:fixed") == Some("true");
        let instr = match c.name.as_str() {
            "text:text-input" => {
                let prompt = c.attr("text:description").unwrap_or_default().replace('\\', "\\\\").replace('"', "\\\"");
                Some(format!(" FILLIN \"{prompt}\" "))
            }
            name => {
                let picture = c
                    .attr("style:data-style-name")
                    .and_then(|n| self.st.data.get(n))
                    .and_then(datefmt::picture_of);
                match picture {
                    Some(pic) => {
                        if !fixed {
                            shown = typeset::date_picture(&pic, &typeset::FieldTime::now());
                        }
                        Some(format!(" {} \\@ \"{}\" ", if name == "text:time" { "TIME" } else { "DATE" }, pic.replace('"', "")))
                    }
                    None => {
                        self.rep.note("a date or a time in a format that has no picture is read as its shown text");
                        None
                    }
                }
            }
        };
        let look = self.look(base, stack);
        let from = col.len();
        col.text(&shown, &look);
        let to = col.len();
        if let Some(instr) = instr {
            self.next_id += 1;
            let id = format!("odt{}", self.next_id);
            let mut marks = typeset::FieldMark::field(&id, &instr, from, to - from);
            marks[0].locked = fixed;
            marks[0].simple = false;
            col.fields.extend(marks);
        }
    }

    /// A variable that is set (`text:variable-set`), a variable shown (`text:variable-get`) or a
    /// user field shown (`text:user-field-get`). LibreOffice works the shown value out from the
    /// variable, not from the text in the element (a header of a document the program wrote has
    /// none), so the value is worked out here: a setting changes the variable from there on, a
    /// header and a footer see the first setting. The shown text stays on the runs; the marks of
    /// a field hold what the writer needs to write the element again (`SET`, `DOCVARIABLE` and
    /// `DOCPROPERTY` of a docx hold the same things). A setting that shows nothing has marks with
    /// no result between them
    fn variable(&mut self, c: &Node, base: &Props, col: &mut Collector, stack: &mut Vec<Props>) {
        let Some(name) = c.attr("text:name").map(str::to_string) else {
            self.inline(c, base, col, stack);
            return;
        };
        let cache = plain_text(c);
        let pic = c.attr("style:data-style-name").and_then(|n| self.st.data.get(n)).and_then(datefmt::picture_of);
        let q = |t: &str| format!("\"{}\"", t.replace('\\', "\\\\").replace('"', "\\\""));
        let pic_switch = pic.as_ref().map(|p| format!(" \\@ {}", q(p))).unwrap_or_default();
        let (instr, shown) = match c.name.as_str() {
            "text:variable-set" => {
                let kind = c.attr("office:value-type").unwrap_or("string").to_string();
                let value = value_of(c).unwrap_or_else(|| cache.clone());
                let display = c.attr("text:display").unwrap_or("value").to_string();
                let formula = c.attr("text:formula").map(|f| format!(" \\f {}", q(f))).unwrap_or_default();
                let shown = match display.as_str() {
                    "none" => String::new(),
                    "formula" => c.attr("text:formula").unwrap_or_default().trim_start_matches("ooow:").to_string(),
                    _ => show_value(&kind, &value, pic.as_deref(), &cache),
                };
                self.var_now.insert(name.clone(), Var { kind: kind.clone(), value: value.clone() });
                (format!(" SET {} {} \\t {kind} \\d {display}{formula}{pic_switch} ", q(&name), q(&value)), shown)
            }
            other => {
                let known = self.var_now.get(&name).cloned();
                let kind = c.attr("office:value-type").map(str::to_string).or_else(|| known.as_ref().map(|v| v.kind.clone())).unwrap_or_else(|| "string".into());
                let shown = match &known {
                    Some(v) => show_value(&kind, &v.value, pic.as_deref(), &cache),
                    None => cache.clone(),
                };
                if other == "text:user-field-get" {
                    let value = known.map(|v| v.value).unwrap_or_default();
                    (format!(" DOCPROPERTY {} \\t {kind} \\v {}{pic_switch} ", q(&name), q(&value)), shown)
                } else {
                    (format!(" DOCVARIABLE {} \\t {kind}{pic_switch} ", q(&name)), shown)
                }
            }
        };
        let look = self.look(base, stack);
        let from = col.len();
        col.text(&shown, &look);
        let to = col.len();
        self.next_id += 1;
        let id = format!("odt{}", self.next_id);
        let mut marks = typeset::FieldMark::field(&id, &instr, from, to - from).to_vec();
        if to == from {
            marks.remove(1);
        }
        col.fields.extend(marks);
    }

    /// A frame, a picture or a shape in a paragraph. One that stands in the
    /// line (`as-char`) is part of the paragraph; any other is a drawing the
    /// page layout places: it is written as a DrawingML anchor on the
    /// paragraph (see [`anchor`])
    fn draw(&mut self, n: &Node, col: &mut Collector) {
        // A shape or a group that stands in the line is one drawing of the line
        let shape = matches!(n.name.as_str(), "draw:g" | "draw:custom-shape" | "draw:rect" | "draw:ellipse" | "draw:circle" | "draw:line" | "draw:caption");
        if shape && n.attr("text:anchor-type") == Some("as-char") && self.group.is_none() {
            let mut inner = Collector::default();
            self.draw_object(n, &mut inner);
            self.next_id += 1;
            let children: Vec<(String, anchor::Place)> = inner.anchors.iter().cloned().zip(inner.places).collect();
            let Some((xml, [x0, y0, w, h])) = anchor::inline(&children, self.next_id) else { return };
            // The pictures of the group with their boxes in it. The markers name their bytes for
            // the writers, which look for them on the paragraph
            let mut parts = Vec::new();
            for (_, im) in inner.images {
                let Some((a, p)) = children.iter().find(|(a, _)| im.shape.as_deref() == Some(a.as_str())) else {
                    col.images.push((usize::MAX, im));
                    continue;
                };
                if w > 0.0 && h > 0.0 {
                    parts.push((im.bytes.clone(), [(p.x_mm - x0) / w, (p.y_mm - y0) / h, p.w_mm / w, p.h_mm / h]));
                }
                if let Some(rid) = anchor::picture_rid(a) {
                    col.images.push((usize::MAX, InlineImage { shape: Some(format!("{BOX_PICTURE}{rid}-->")), w_mm: 0.0, h_mm: 0.0, ..im }));
                }
            }
            let g = n.attr("draw:style-name").map(|s| self.st.props("graphic", s, "graphic")).unwrap_or_default();
            let off = col.len();
            if off > 0 {
                col.anchor_offs.insert(xml.clone(), off);
            }
            col.anchors.push(xml.clone());
            col.images.push((off, InlineImage {
                bytes: Default::default(), shape: Some(xml), w_mm: w, h_mm: h, tex: None, src: None, off, fill: None, parts,
                valign: anchor::Place::of(n, &g).char_valign(),
            }));
            return;
        }
        self.draw_object(n, col)
    }

    fn draw_object(&mut self, n: &Node, col: &mut Collector) {
        let gstyle = |c: &Conv, n: &Node| -> Props {
            n.attr("draw:style-name").map(|s| c.st.props("graphic", s, "graphic")).unwrap_or_default()
        };
        match n.name.as_str() {
            "draw:frame" => {
                let mut g = gstyle(self, n);
                let own_style = n.attr("draw:style-name").map(|s| self.st.props_without_default("graphic", s, "graphic")).unwrap_or_default();
                let place = self.place_in_group(n, &mut g);
                // A picture of a group stands in the group, not in the line
                let in_line = place.anchor_type == "as-char" && self.group_note.is_empty();
                // The images of a frame are one picture in several forms (LibreOffice writes an
                // SVG with a PNG after it): the first form the engine can draw is the picture,
                // and the others are not shown
                let forms: Vec<&Node> = n
                    .nodes()
                    .filter(|c| c.name == "draw:image" && self.media.contains_key(c.attr("xlink:href").unwrap_or_default().trim_start_matches("./")))
                    .collect();
                let is_svg = |c: &Node| {
                    c.attr("draw:mime-type") == Some("image/svg+xml") || c.attr("xlink:href").is_some_and(|h| h.to_ascii_lowercase().ends_with(".svg"))
                };
                let chosen = forms.iter().find(|c| !is_svg(c)).or(forms.first()).copied();
                for c in n.nodes() {
                    match c.name.as_str() {
                        "draw:image" if chosen.is_some_and(|k| !std::ptr::eq(k, c)) && forms.iter().any(|f| std::ptr::eq(*f, c)) => {}
                        "draw:image" => {
                            let href = c.attr("xlink:href").unwrap_or_default();
                            if let Some(bytes) = self.media.get(href.trim_start_matches("./")).cloned() {
                                if in_line {
                                    // (A chart or another object of the document: its frame has a
                                    // replacement picture, and LibreOffice puts the object itself
                                    // at the top of the line; a picture does not behave so, checked
                                    // on a521c539)
                                    let is_object = n.nodes().any(|k| k.name == "draw:object");
                                    if is_object && !matches!(g.get("style:vertical-rel").map(String::as_str), None | Some("baseline" | "char" | "line" | "text")) {
                                        col.frame_on_top_mm = col.frame_on_top_mm.max(place.h_mm);
                                    }
                                    let off = col.len();
                                    col.images.push((off, InlineImage {
                                        fill: anchor::Shown::of(&g, &bytes).fill(),
                                        bytes, shape: None, w_mm: place.w_mm, h_mm: place.h_mm, tex: None, src: None, off,
                                        parts: Vec::new(),
                                        valign: place.char_valign(),
                                    }));
                                } else {
                                    self.next_id += 1;
                                    let rid = format!("rIdodt{}", self.next_id);
                                    let mut xml = anchor::anchor(&place, &anchor::picture(&place, &rid, anchor::Shown::of(&g, &bytes)), "picture", self.next_id);
                                    if !self.group_note.is_empty() {
                                        xml = anchor::attach_shape(&xml, self.shape_note(n, &own_style), place.shift);
                                    }
                                    col.place(xml.clone(), &place);
                                    col.images.push((usize::MAX, InlineImage {
                                        bytes, shape: Some(xml), w_mm: place.w_mm, h_mm: place.h_mm, tex: None, src: None,
                                        off: usize::MAX, fill: None, parts: Vec::new(), valign: Default::default(),
                                    }));
                                }
                            } else if let Some(t) = c.child("draw:text-box") {
                                self.text_box(t, &place, &g, in_line, col);
                            } else {
                                self.rep.note("a picture with no data is not read");
                            }
                        }
                        "draw:text-box" => self.text_box(c, &place, &g, in_line, col),
                        "draw:object" | "draw:object-ole" | "draw:plugin" | "draw:applet" | "draw:floating-frame" => {
                            self.rep.note("embedded objects are not read yet")
                        }
                        _ => {}
                    }
                }
            }
            "draw:g" | "draw:a" => {
                // The shapes in a group have no anchor or position style of their own: the
                // group says where they stand (its anchor type, what the offsets count from, how
                // the text goes round, in front or behind)
                let saved = self.group.take();
                let saved_note = self.group_note.clone();
                let saved_shift = self.group_shift;
                if n.name == "draw:g" {
                    let own = n.attr("draw:style-name").map(|s| self.st.props("graphic", s, "graphic")).unwrap_or_default();
                    {
                        let own = n.attr("draw:style-name").map(|s| self.st.props_without_default("graphic", s, "graphic")).unwrap_or_default();
                        // The shapes of a group keep what the group says, and each group it is
                        // in (the outer one first), so that a save writes the groups again
                        self.next_id += 1;
                        self.group_note.push((self.next_id, anchor::note_node("grp", n, &own, self.graphic_parent(n))));
                    }
                    let inherited = saved.as_ref();
                    let mut props = inherited.map(|g| g.1.clone()).unwrap_or_default();
                    props.extend(own);
                    if saved.is_none() {
                        self.group_shift = self.group_shift(n, &mut props);
                    }
                    let anchor = n.attr("text:anchor-type").map(str::to_string).or_else(|| inherited.map(|g| g.0.clone()));
                    self.group = Some((anchor.unwrap_or_else(|| "paragraph".into()), props));
                } else {
                    self.group = saved.clone();
                }
                for c in n.nodes() {
                    self.draw(c, col);
                }
                self.group = saved;
                self.group_note = saved_note;
                self.group_shift = saved_shift;
            }
            "draw:custom-shape" | "draw:rect" | "draw:ellipse" | "draw:circle" | "draw:line" | "draw:caption" => {
                let mut g = gstyle(self, n);
                let own_style = n.attr("draw:style-name").map(|s| self.st.props_without_default("graphic", s, "graphic")).unwrap_or_default();
                let mut place = self.place_in_group(n, &mut g);
                let mut look = anchor::Look::default();
                look.prst = match n.name.as_str() {
                    "draw:ellipse" | "draw:circle" => "ellipse".into(),
                    "draw:line" => "line".into(),
                    "draw:rect" => if n.attr("svg:rx").or_else(|| n.attr("draw:corner-radius")).is_some() { "roundRect".into() } else { "rect".into() },
                    _ => n
                        .child("draw:enhanced-geometry")
                        .and_then(|e| e.attr("draw:type"))
                        .and_then(shape_prst)
                        .unwrap_or("")
                        .into(),
                };
                let geometry = n.child("draw:enhanced-geometry");
                // Text art (Fontwork) is shown as plain text, not warped
                let fontwork = geometry.and_then(|e| e.attr("draw:text-path")) == Some("true");
                // The other forms: a preset by its name, or the path of the file worked out
                let form = if look.prst.is_empty() && !fontwork { geometry.and_then(|e| geometry::form(e, place.w_mm, place.h_mm)) } else { None };
                // (A form that cannot be worked out is not drawn: a rectangle in its place filled a
                // whole page black. Its text is shown)
                let drawn = !look.prst.is_empty() || form.is_some();
                if !drawn {
                    look.prst = "rect".into();
                    if !fontwork {
                        self.rep.note("a shape of a free geometry is not drawn yet");
                    }
                }
                let mut turned_round = false;
                if n.name == "draw:line" {
                    let v = |k: &str| n.attr(k).and_then(len_mm).unwrap_or(0.0);
                    let (x1, y1, x2, y2) = (v("svg:x1"), v("svg:y1"), v("svg:x2"), v("svg:y2"));
                    place.x_mm = x1.min(x2) + place.shift.0;
                    place.y_mm = y1.min(y2) + place.shift.1;
                    place.w_mm = (x2 - x1).abs();
                    place.h_mm = (y2 - y1).abs();
                    look.flip_v = (x2 - x1) * (y2 - y1) < 0.0;
                    // (drawn from its left end, or its upper one)
                    turned_round = x2 < x1 || (x2 == x1 && y2 < y1);
                }
                if drawn || !fontwork {
                    self.look_of(&g, &mut look, false);
                }
                if turned_round {
                    look.ends.reverse();
                }
                if !drawn {
                    (look.fill, look.grad, look.line) = (None, None, None);
                }
                let mut filled = None;
                if let Some((bytes, at)) = self.fill_picture(&g, place.w_mm, place.h_mm).filter(|_| drawn) {
                    (filled, look.picture_at) = (Some(bytes), at);
                }
                // (the points of a free form are mirrored already)
                if let Some(e) = geometry.filter(|_| drawn && form.as_ref().is_none_or(|f| !f.prst.is_empty())) {
                    look.flip_h ^= e.attr("draw:mirror-horizontal") == Some("true");
                    look.flip_v ^= e.attr("draw:mirror-vertical") == Some("true");
                }
                if let Some(f) = form {
                    if f.no_fill {
                        (look.fill, look.grad) = (None, None);
                        filled = None;
                    }
                    if f.no_line {
                        look.line = None;
                    }
                    look.prst = f.prst;
                    look.form = Some(f.xml);
                }
                let mut text = Vec::new();
                self.blocks_in_shape(n, &mut text);
                // The text as the file has it, for the save (see `shown` below)
                let mut fw_base = None;
                if fontwork {
                    fw_base = Some(self.body_xml(text.clone(), col));
                    self.fontwork_look(n, &g, &place, &mut look, &mut text);
                }
                if !text.is_empty() {
                    look.text = Some(self.body_xml(text, col));
                }
                if filled.is_some() {
                    self.next_id += 1;
                    look.picture = Some(format!("rIdodt{}", self.next_id));
                }
                self.next_id += 1;
                let xml = anchor::anchor(&place, &anchor::shape(&place, &look), "shape", self.next_id);
                // The shape as the file has it (its geometry, its style and its group), which the
                // DrawingML form cannot say; a save writes the shape from it
                let mut note = self.shape_note(n, &own_style);
                // Fontwork: the text shown has a size and a colour that the file did not give
                // the text. A save writes the text as the file had it while the shown text is
                // unchanged (`shown` is the text shown, `base` the text as read)
                if let (Some(base), Some(shown)) = (fw_base, &look.text) {
                    note.kids.push(Kid::Node(Node { name: "shown".into(), attrs: vec![("xml".into(), shown.clone()), ("base".into(), base)], kids: Vec::new() }));
                }
                let xml = anchor::attach_shape(&xml, note, place.shift);
                // A shape anchored to a character stands at the line that holds the character
                if place.anchor_type == "char" && col.len() > 0 {
                    col.anchor_offs.insert(xml.clone(), col.len());
                }
                // (the bytes stand with the drawing, as those of a floating picture)
                if let Some(bytes) = filled {
                    col.images.push((usize::MAX, InlineImage {
                        bytes, shape: Some(xml.clone()), w_mm: place.w_mm, h_mm: place.h_mm, tex: None, src: None,
                        off: usize::MAX, fill: None, parts: Vec::new(), valign: Default::default(),
                    }));
                }
                col.place(xml, &place);
            }
            "draw:text-box" => {
                let place = anchor::Place::of(n, &Props::new());
                self.text_box(n, &place, &Props::new(), true, col)
            }
            other => self.rep.note(&format!("{other} は読み込めない。保存で失われる")),
        }
    }

    /// The parent style of the graphic style of an element
    fn graphic_parent(&self, n: &Node) -> Option<String> {
        n.attr("draw:style-name").and_then(|s| self.st.style("graphic", s)).and_then(|s| s.parent.clone())
    }

    /// The note of a shape (see [`anchor::note_node`]), with its group when it has one
    fn shape_note(&self, n: &Node, own_style: &Props) -> Node {
        let mut note = anchor::note_node("shape", n, own_style, self.graphic_parent(n));
        for (id, grp) in &self.group_note {
            note.kids.push(Kid::Node(Node { name: "group".into(), attrs: vec![("id".into(), id.to_string())], kids: vec![Kid::Node(grp.clone())] }));
        }
        note
    }

    /// A group that is aligned (`right` of the page, say) is aligned as a whole. The objects in it
    /// are drawings of their own here, so each gets its place in the group and the group's move:
    /// `props` then says `from-left` and `from-top`. `None` when the group states a place
    fn group_shift(&self, group: &Node, props: &mut Props) -> Option<(f32, f32)> {
        let is = |k: &str, set: [&str; 3]| props.get(k).filter(|v| set.contains(&v.as_str())).cloned();
        let (h, v) = (is("style:horizontal-pos", ["left", "center", "right"]), is("style:vertical-pos", ["top", "middle", "bottom"]));
        if h.is_none() && v.is_none() || group.attr("text:anchor-type") == Some("as-char") {
            return None;
        }
        let b = anchor::group_box(group)?;
        let m = self.cur_master.as_deref().and_then(|n| self.st.masters.iter().find(|m| m.name == n)).or_else(|| self.st.masters.first());
        let l = m.and_then(|m| self.st.layouts.get(&m.layout));
        let mm = |k: &str, d: f32| l.and_then(|l| l.props.get(k)).and_then(|v| len_mm(v)).unwrap_or(d);
        let rel = |k: &str| props.get(k).map(String::as_str).unwrap_or_default();
        let (page_w, page_h) = (mm("fo:page-width", 210.0), mm("fo:page-height", 297.0));
        // The room it is aligned in, which starts where the offsets count from
        let wide = if rel("style:horizontal-rel") == "page" { page_w } else { page_w - mm("fo:margin-left", 20.0) - mm("fo:margin-right", 20.0) };
        let high = match rel("style:vertical-rel") {
            "page" => Some(page_h),
            "page-content" => Some(page_h - mm("fo:margin-top", 20.0) - mm("fo:margin-bottom", 20.0)),
            // (a paragraph or a line: only its top is known here)
            _ => None,
        };
        let at = |pos: &str, room: f32, size: f32| match pos {
            "left" | "top" => 0.0,
            "center" | "middle" => (room - size) / 2.0,
            _ => room - size,
        };
        let dx = h.map(|h| at(&h, wide, b[2] - b[0]) - b[0]);
        let dy = v.and_then(|v| Some(at(&v, high.or((v == "top").then_some(0.0))?, b[3] - b[1]) - b[1]));
        if dx.is_some() {
            props.insert("style:horizontal-pos".into(), "from-left".into());
        }
        if dy.is_some() {
            props.insert("style:vertical-pos".into(), "from-top".into());
        }
        Some((dx.unwrap_or(0.0), dy.unwrap_or(0.0)))
    }

    /// Where a frame or a shape stands. One in a group has no anchor and no position style of its
    /// own: the group is the object that is anchored, so what the group says (its anchor type, what
    /// the offsets count from, how the text goes round, in front or behind) wins over the defaults
    /// the object's style gets from its parent style
    fn place_in_group(&self, n: &Node, g: &mut Props) -> anchor::Place {
        if let Some((_, gp)) = &self.group {
            for k in ["style:horizontal-pos", "style:horizontal-rel", "style:vertical-pos", "style:vertical-rel", "style:wrap", "style:run-through"] {
                if let Some(v) = gp.get(k) {
                    g.insert(k.to_string(), v.clone());
                }
            }
        }
        let mut place = anchor::Place::of(n, g);
        if let (Some((at, _)), None) = (&self.group, n.attr("text:anchor-type")) {
            place.anchor_type = at.clone();
        }
        if let Some((dx, dy)) = self.group_shift.filter(|_| self.group.is_some()) {
            place.shift = (dx, dy);
            place.x_mm += dx;
            place.y_mm += dy;
        }
        place
    }

    /// A Fontwork shape is shown as plain text, centred in its box: the letters take the
    /// shape's fill colour, and the box has no fill and no line. The text is fitted to the
    /// box on one line, as LibreOffice does, and the size of its text style is ignored
    /// (`book::fontwork_size_pt`). Bold, italic and the font come from the paragraph style
    /// of the text, else from the shape's text style. The note of the shape keeps the
    /// original node, so a save is not changed by this
    fn fontwork_look(&self, n: &Node, g: &Props, place: &anchor::Place, look: &mut anchor::Look, text: &mut [Block]) {
        let fill = (g.get("draw:fill").map(String::as_str) == Some("solid")).then(|| g.get("draw:fill-color").and_then(|v| color_of(v))).flatten();
        // The letters take the colour of a visible stroke, else the fill
        let stroke = (g.get("draw:stroke").map(String::as_str) != Some("none")).then(|| g.get("svg:stroke-color").and_then(|v| color_of(v))).flatten();
        let fill = stroke.or(fill);
        look.fill = None;
        look.grad = None;
        look.line = None;
        look.anchor = "ctr";
        // The text style of the shape, then the paragraph's own style on top of it
        let props_of = |name: Option<&str>| name.map(|nm| self.st.props_without_default("paragraph", nm, "text")).unwrap_or_default();
        let mut tp = props_of(n.attr("draw:text-style-name"));
        tp.extend(props_of(n.nodes().find(|c| c.name == "text:p").and_then(|p| p.attr("text:style-name"))));
        let cf = self.char_fmt(&tp, true);
        let face = self.face_name(&tp, true).or_else(|| self.face_name(&tp, false));
        let lines: Vec<String> = text
            .iter()
            .filter_map(|b| if let Block::Para(p) = b { Some(p.runs.iter().map(|r| r.text.as_str()).collect::<String>()) } else { None })
            .collect();
        let size = book::fontwork_size_pt(&lines.join("\n"), place.w_mm, place.h_mm, cf.bold);
        for b in text.iter_mut() {
            if let Block::Para(p) = b {
                p.align = Align::Center;
                for r in &mut p.runs {
                    r.size_pt = Some(size);
                    r.fmt.bold = cf.bold;
                    r.fmt.italic = cf.italic;
                    if face.is_some() {
                        r.font = face.clone();
                    }
                    if fill.is_some() {
                        r.fmt.color = fill.clone();
                    }
                }
            }
        }
    }

    /// The picture that fills a shape (`draw:fill="bitmap"`) of this size when it is stretched to
    /// the shape's box, or is so large that one copy covers it (then with the offsets of its edges
    /// from the box, in shares of it). One that is repeated inside the box is not shown
    fn fill_picture(&self, g: &Props, w_mm: f32, h_mm: f32) -> Option<(Arc<Vec<u8>>, Option<[f32; 4]>)> {
        if g.get("draw:fill").map(String::as_str) != Some("bitmap") {
            return None;
        }
        let at = match g.get("style:repeat").map(String::as_str) {
            Some("stretch") => None,
            None | Some("repeat") => {
                let point = g.get("draw:fill-image-ref-point").map_or("top-left", String::as_str);
                // The place of the copy that begins at or before the box: (offset from the start,
                // offset from the end), in shares of the box
                let axis = |size: &str, off: &str, from: (&str, &str), all: f32| -> Option<(f32, f32)> {
                    let size = len_mm(g.get(size)?)? / all;
                    let share = g.get(off).and_then(|v| v.trim().strip_suffix('%')?.parse::<f32>().ok()).unwrap_or(0.0) / 100.0;
                    let base = if point.contains(from.0) { 0.0 } else if point.contains(from.1) { 1.0 - size } else { (1.0 - size) / 2.0 };
                    let mut x = base + share * size;
                    if x > 0.0001 {
                        x -= size;
                    }
                    (size > 0.0 && x + size >= 0.999).then_some((x, 1.0 - x - size))
                };
                let (l, r) = axis("draw:fill-image-width", "draw:fill-image-ref-point-x", ("left", "right"), w_mm)?;
                let (t, b) = axis("draw:fill-image-height", "draw:fill-image-ref-point-y", ("top", "bottom"), h_mm)?;
                Some([l, t, r, b])
            }
            _ => return None,
        };
        let d = self.draw_res.get(&("draw:fill-image".to_string(), g.get("draw:fill-image-name")?.clone()))?;
        Some((self.media.get(d.attr("xlink:href")?.trim_start_matches("./")).cloned()?, at))
    }

    /// The fill, line and insets of a graphic style
    fn look_of(&self, g: &Props, look: &mut anchor::Look, frame: bool) {
        let colour = |k: &str| g.get(k).and_then(|v| color_of(v));
        look.fill = match g.get("draw:fill").map(String::as_str) {
            Some("solid") => colour("draw:fill-color"),
            Some("none") => None,
            _ => colour("fo:background-color"),
        };
        // A text frame draws its border with `fo:border`; `draw:stroke` is the line of a shape. The
        // default graphic style gives every style a blue solid stroke, which a frame does not draw
        look.fill_alpha = g.get("draw:opacity").and_then(|v| anchor::opacity_of(v));
        // A gradient fill, or a solid one whose transparency is a gradient of its own
        let named = |tag: &str, key: &str| g.get(key).and_then(|n| self.draw_res.get(&(tag.to_string(), n.clone())));
        let opacity = named("draw:opacity", "draw:opacity-name");
        look.grad = match g.get("draw:fill").map(String::as_str) {
            Some("gradient") => anchor::gradient_fill(named("draw:gradient", "draw:fill-gradient-name"), opacity, None, look.fill_alpha.unwrap_or(1.0)),
            Some("solid") if opacity.is_some() => {
                let c = g.get("draw:fill-color").map(|v| v.trim_start_matches('#').to_string());
                anchor::gradient_fill(None, opacity, c.as_deref().and_then(anchor::rgb_hex), look.fill_alpha.unwrap_or(1.0))
            }
            _ => None,
        };
        look.line_alpha = g.get("svg:stroke-opacity").and_then(|v| anchor::opacity_of(v));
        if !frame && g.get("draw:stroke").map(String::as_str) != Some("none") {
            if let Some(c) = colour("svg:stroke-color") {
                let w = g.get("svg:stroke-width").and_then(|v| len_pt(v)).unwrap_or(0.75).max(0.25);
                look.line = Some((c, w));
                if g.get("draw:stroke").map(String::as_str) == Some("dash") {
                    look.dash = Some(named("draw:stroke-dash", "draw:stroke-dash").map_or("dash", |d| dash::preset_of(d, w)));
                }
                look.ends = ["start", "end"].map(|side| {
                    let key = format!("draw:marker-{side}");
                    let marker = named("draw:marker", &key)?;
                    let line = w * 25.4 / 72.0;
                    let wide = g.get(&format!("{key}-width")).and_then(|v| len_mm(v)).unwrap_or(3.0 * line);
                    let centred = g.get(&format!("{key}-center")).is_some_and(|v| v == "true");
                    Some(ends::end_of(marker, wide, centred, line))
                });
            }
        }
        // (A shape has no border: the one its style gets from the style "Frame" above it is not drawn)
        if frame && look.line.is_none() {
            if let Some(v) = g.get("fo:border") {
                let (on, w, rgb) = border_of(v);
                if on {
                    let c = rgb.map(|[r, g, b]| format!("{r:02X}{g:02X}{b:02X}")).unwrap_or_else(|| "000000".into());
                    look.line = Some((c, w));
                }
            }
        }
        let pad = |k: &str| g.get(&format!("fo:padding-{k}")).or_else(|| g.get("fo:padding")).and_then(|v| len_mm(v)).unwrap_or(0.0);
        look.inset = [pad("left"), pad("top"), pad("right"), pad("bottom")];
        look.anchor = match g.get("draw:textarea-vertical-align").map(String::as_str) {
            Some("middle") => "ctr",
            Some("bottom") => "b",
            _ => "t",
        };
    }

    /// A text box. In the line it is the paragraph's own text that follows;
    /// anywhere else it is a box the page layout places
    fn text_box(&mut self, t: &Node, place: &anchor::Place, g: &Props, in_line: bool, col: &mut Collector) {
        let saved = std::mem::take(&mut self.extra);
        let mut b = Vec::new();
        // The room inside the frame: its width less the padding and the border on both sides
        // (a frame that states none has none; LibreOffice's own default style gives 0.25cm)
        let side = |k: &str| {
            let one = |name: &str| g.get(name).and_then(|v| len_mm(v));
            let pad = one(&format!("fo:padding-{k}")).or_else(|| one("fo:padding")).unwrap_or(0.0);
            let border = g.get(&format!("fo:border-{k}")).or_else(|| g.get("fo:border")).map_or(0.0, |v| {
                let (on, pt, _) = border_of(v);
                if on { pt * 25.4 / 72.0 } else { 0.0 }
            });
            pad + border
        };
        let inner = place.w_mm - side("left") - side("right");
        let was_frozen = std::mem::replace(&mut self.frozen, true);
        self.st.shape_text.set(true);
        self.blocks(t, &Ctx { avail_mm: inner.max(10.0), ..Default::default() }, &mut b);
        self.frozen = was_frozen;
        self.st.shape_text.set(was_frozen);
        self.extra = saved;
        if in_line {
            self.extra.append(&mut b);
            return;
        }
        let mut look = anchor::Look::default();
        self.look_of(g, &mut look, true);
        let mut place = place.clone();
        // A box that grows with its text says the least height, or no height
        look.grows = place.h_mm <= 0.0 || t.attr("fo:min-height").is_some();
        if place.h_mm <= 0.0 {
            place.h_mm = t.attr("fo:min-height").and_then(len_mm).unwrap_or(10.0);
        }
        if let Some(w) = t.attr("fo:min-width").and_then(len_mm).filter(|_| place.w_mm <= 0.0) {
            look.widens = true;
            place.w_mm = w;
        }
        look.text = Some(self.body_xml(b, col));
        self.next_id += 1;
        col.place(anchor::anchor(&place, &anchor::shape(&place, &look), "text box", self.next_id), &place);
    }

    /// The paragraphs of a box as WordprocessingML, by the docx writer. The pictures in the
    /// text (a picture in a cell of a table the box holds) are not in the text: each is kept on
    /// the paragraph that holds the box (`col`) as a marker image, and the text names it by
    /// `rIdodt<n>`, so that the odt writer finds it again ([`BOX_PICTURE`])
    fn body_xml(&mut self, blocks: Vec<Block>, col: &mut Collector) -> String {
        let d = Document { blocks, ..Default::default() };
        const FIRST_LIST: u32 = 10_000;
        let from = self.doc.box_lists.last().map_or(FIRST_LIST, |l| l.0 + 1);
        let (mut x, media, lists) = ooxml::write_box_parts(&d, from);
        self.doc.box_lists.extend(lists);
        // The markers of boxes inside this one (their pictures are named in their own text)
        for p in d.paragraphs().chain(d.tables().flat_map(|t| t.all_paragraphs())) {
            for im in &p.images {
                if im.off == usize::MAX && im.shape.as_deref().is_some_and(|s| s.starts_with(BOX_PICTURE)) {
                    col.images.push((usize::MAX, im.clone()));
                }
            }
        }
        for (i, bytes) in media.iter().enumerate() {
            self.next_id += 1;
            let rid = format!("rIdodt{}", self.next_id);
            x = x.replace(&format!(r#"r:embed="rIdJO{}""#, i + 1), &format!(r#"r:embed="{rid}""#));
            col.images.push((usize::MAX, InlineImage {
                bytes: bytes.clone(), shape: Some(format!("{BOX_PICTURE}{rid}-->")), w_mm: 0.0, h_mm: 0.0, tex: None, src: None,
                off: usize::MAX, fill: None, parts: Vec::new(), valign: Default::default(),
            }));
        }
        let a = x.find("<w:body>").map_or(0, |i| i + "<w:body>".len());
        let b = x.find("<w:sectPr").unwrap_or(x.len());
        x[a..b.max(a)].to_string()
    }

    fn blocks_in_shape(&mut self, n: &Node, out: &mut Vec<Block>) {
        let saved = std::mem::take(&mut self.extra);
        let ctx = Ctx { avail_mm: (n.attr("svg:width").and_then(len_mm).unwrap_or(60.0) - 4.0).max(10.0), ..Default::default() };
        let was_frozen = std::mem::replace(&mut self.frozen, true);
        self.st.shape_text.set(true);
        for c in n.nodes() {
            match c.name.as_str() {
                "text:p" | "text:h" | "text:list" => {
                    let one = Node { name: n.name.clone(), attrs: Vec::new(), kids: vec![Kid::Node(c.clone())] };
                    self.blocks(&one, &ctx, out);
                }
                "draw:text-box" => self.blocks(c, &ctx, out),
                // A table in a shape: the elements have LibreOffice's own prefix there
                "loext:table" => {
                    fn as_table(n: &mut Node) {
                        if let Some(own) = n.name.strip_prefix("loext:").filter(|o| o.starts_with("table") || *o == "covered-table-cell") {
                            n.name = format!("table:{own}");
                        }
                        n.kids.iter_mut().for_each(|k| if let Kid::Node(c) = k { as_table(c) });
                    }
                    let mut t = c.clone();
                    as_table(&mut t);
                    self.blocks(&Node { name: n.name.clone(), attrs: Vec::new(), kids: vec![Kid::Node(t)] }, &ctx, out);
                }
                _ => {}
            }
        }
        self.frozen = was_frozen;
        self.st.shape_text.set(was_frozen);
        self.extra = saved;
    }

    /// The text properties in force: the paragraph style's, then each open span
    fn look(&self, base: &Props, stack: &[Props]) -> Props {
        let mut p = base.clone();
        for s in stack {
            // The automatic colour and a stated colour replace each other (see `Styles::props_of`)
            if s.get("style:use-window-font-color").is_some_and(|v| v == "true") {
                p.remove("fo:color");
            } else if s.contains_key("fo:color") {
                p.remove("style:use-window-font-color");
            }
            for (k, v) in s {
                if k == "fo:color" && s.get("style:use-window-font-color").is_some_and(|v| v == "true") {
                    continue;
                }
                let v = if matches!(k.as_str(), "fo:font-size" | "style:font-size-asian" | "style:font-size-complex") {
                    percent_of(v, p.get(k))
                } else {
                    v.clone()
                };
                p.insert(k.clone(), v);
            }
        }
        p
    }

    fn face(&self, tp: &Props, asian: bool) -> Option<String> {
        let name = if asian { "style:font-name-asian" } else { "style:font-name" };
        // The declaration of the face the slot names is kept (the first one of each slot), also
        // when it states no family type: LibreOffice then stands a sans-serif face in for it
        if let Some(n) = tp.get(name) {
            if let (Some((generic, pitch)), family) = (self.st.face_kinds.get(n.as_str()), self.st.font_family(n)) {
                if !family.is_empty() {
                    self.fonts.borrow_mut().entry((family.clone(), asian)).or_insert_with(|| (generic.clone(), pitch.clone()));
                }
            }
        }
        self.face_name(tp, asian)
    }

    /// The family a set of text properties names for Western or East Asian text
    fn face_name(&self, tp: &Props, asian: bool) -> Option<String> {
        self.face_raw(tp, asian).filter(|f| !f.is_empty())
    }

    /// The same, with the family of a face that has none (a declaration that names no family)
    /// kept as the empty name: the property is stated, and it stops the ones further up
    pub(crate) fn face_raw(&self, tp: &Props, asian: bool) -> Option<String> {
        let (name, fam) = if asian {
            ("style:font-name-asian", "style:font-family-asian")
        } else {
            ("style:font-name", "fo:font-family")
        };
        tp.get(name)
            .map(|n| self.st.font_family(n))
            .or_else(|| tp.get(fam).map(|f| f.trim().trim_matches('\'').trim_matches('"').to_string()))
    }

    fn size_of(&self, tp: &Props, asian: bool) -> Option<f32> {
        let k = if asian { "style:font-size-asian" } else { "fo:font-size" };
        tp.get(k).or_else(|| tp.get("fo:font-size")).and_then(|v| len_pt(v))
    }

    /// The run format of a set of text properties, for Latin or East Asian text
    fn char_fmt(&self, tp: &Props, asian: bool) -> CharFormat {
        let (w, s) = if asian { ("style:font-weight-asian", "style:font-style-asian") } else { ("fo:font-weight", "fo:font-style") };
        let weight = tp.get(w).or_else(|| tp.get("fo:font-weight")).map(String::as_str);
        let style = tp.get(s).or_else(|| tp.get("fo:font-style")).map(String::as_str);
        let on = |k: &str| tp.get(k).is_some_and(|v| v != "none");
        let mut f = CharFormat {
            bold: matches!(weight, Some("bold")) || weight.and_then(|v| v.parse::<u32>().ok()).is_some_and(|v| v >= 600),
            italic: matches!(style, Some("italic") | Some("oblique")),
            underline: on("style:text-underline-style"),
            strike: on("style:text-line-through-style"),
            caps: tp.get("fo:text-transform").map(String::as_str) == Some("uppercase"),
            color: tp.get("fo:color").and_then(|v| color_of(v)),
            hint_ea: tp.get("style:script-type").is_some_and(|v| v == "asian"),
            ..Default::default()
        };
        if let Some(v) = tp.get("style:text-position") {
            let first = v.split_whitespace().next().unwrap_or("");
            match first {
                "super" => f.superscript = true,
                "sub" => f.subscript = true,
                x => {
                    if let Some(pc) = x.strip_suffix('%').and_then(|n| n.parse::<f32>().ok()) {
                        f.superscript = pc > 0.0;
                        f.subscript = pc < 0.0;
                    }
                }
            }
        }
        if let Some(v) = tp.get("fo:letter-spacing").and_then(|v| len_pt(v)) {
            f.spacing_pt = v;
        }
        let get = |k: &str| tp.get(k).map(String::as_str);
        if f.underline {
            // Any but a plain one is kept as `w:u` has it ([`typeset::deco`])
            use typeset::deco::UlStyle as S;
            let style = match get("style:text-underline-style") {
                Some("dotted") => S::Dotted,
                Some("dash") => S::Dash,
                Some("long-dash") => S::LongDash,
                Some("dot-dash") => S::DotDash,
                Some("dot-dot-dash") => S::DotDotDash,
                Some("wave") => S::Wave,
                _ => S::Solid,
            };
            let heavy = matches!(get("style:text-underline-width"), Some("bold" | "thick"));
            let words = get("style:text-underline-mode") == Some("skip-white-space");
            let mut kind = typeset::deco::underline_name(style, heavy, get("style:text-underline-type") == Some("double"));
            if words && kind == "single" {
                kind = "words";
            }
            let colour = tp.get("style:text-underline-color").and_then(|v| color_of(v));
            if kind != "single" || colour.is_some() {
                let mut attrs = vec![("w:val".to_string(), kind.to_string())];
                attrs.extend(colour.map(|c| ("w:color".to_string(), c)));
                f.u_kept = Some(Box::new(typeset::KeptAttrs { attrs, at: None }));
            }
        }
        // A border round the text, kept as `w:bdr` has it
        if let Some(b) = get("loext:border").or_else(|| get("fo:border")).filter(|b| !b.starts_with("none")) {
            let mut parts = b.split_whitespace();
            let w = parts.next().and_then(len_pt).unwrap_or(0.5);
            let colour = b.split_whitespace().find(|p| p.starts_with('#')).and_then(color_of).unwrap_or_else(|| "000000".into());
            let pad = get("loext:padding").or_else(|| get("fo:padding")).and_then(len_pt).unwrap_or(0.0);
            let x = format!(r#"<w:bdr w:val="single" w:sz="{}" w:space="{}" w:color="{colour}"/>"#, (w * 8.0).round().max(2.0), pad.round());
            f.rpr_raw = Some(std::sync::Arc::new(vec![("w:bdr".into(), x)]));
        }
        // The width of the letters in percent; 100% is the same as nothing
        if let Some(v) = tp.get("style:text-scale").and_then(|v| v.trim().strip_suffix('%')?.trim().parse::<f32>().ok()) {
            if v > 0.0 && (v - 100.0).abs() > 0.05 {
                f.w_pct = v;
            }
        }
        f.ruby = tp.get(RUBY_KEY).cloned();
        f.style_id = tp.get(CHAR_STYLE_KEY).cloned();
        // The language of the text in the slot the run uses: the Western language (the writer's
        // default is American English), or the East Asian one when it is not the default style's
        if !asian {
            let lang = tp.get("fo:language").map(|l| l.to_ascii_lowercase()).filter(|l| !l.is_empty() && l != "zxx");
            let country = tp.get("fo:country").map(|c| c.to_ascii_uppercase()).filter(|c| !c.is_empty() && c != "NONE");
            f.lang = match (lang.as_deref(), country.as_deref()) {
                (None, _) | (Some("en"), None) | (Some("en"), Some("US")) => None,
                (Some(l), Some(c)) => Some(format!("{l}-{c}")),
                (Some(l), None) => Some(l.to_string()),
            };
        } else {
            let lang = tp.get("style:language-asian").map(|l| l.to_ascii_lowercase()).filter(|l| !l.is_empty() && l != "zxx");
            let country = tp.get("style:country-asian").map(|c| c.to_ascii_uppercase()).filter(|c| !c.is_empty() && c != "NONE");
            let given = match (lang, country) {
                (Some(l), Some(c)) => Some(format!("{l}-{c}")),
                (Some(l), None) => Some(l),
                _ => None,
            };
            f.lang = given.filter(|g| self.doc.lang_asian.as_deref() != Some(g.as_str()));
        }
        f
    }

    // ---- tables ---------------------------------------------------------

    fn table(&mut self, n: &Node, ctx: &Ctx) -> Option<Table> {
        let sname = n.attr("table:style-name").unwrap_or_default();
        let tprops = self.st.props("table", sname, "table");
        let mut t = Table { borders: typeset::TableBorders::none_of(), ..Default::default() };
        // The width: stated, or a share of the room, or all of it
        // (a table of the body stands on the page the last master page made)
        let avail = match ctx.avail_mm {
            _ if ctx.top => self.text_width(self.cur_master.as_deref()),
            w if w > 0.0 => w,
            _ => 170.0,
        };
        let table_w = match (tprops.get("style:width").and_then(|v| len_mm(v)), tprops.get("style:rel-width")) {
            (Some(w), _) => w,
            (None, Some(r)) => r.trim_end_matches('%').trim().parse::<f32>().map_or(avail, |p| avail * p / 100.0),
            _ => avail,
        };
        if tprops.contains_key("style:width") || tprops.contains_key("style:rel-width") {
            t.width_mm = Some(table_w);
        }
        // The text for assistive software (`table:title` and `table:desc`, ODF 1.3 9.1.2)
        let text_of = |name: &str| {
            n.nodes().find(|c| c.name == name).map(|c| c.kids.iter().filter_map(|k| if let Kid::Text(t) = k { Some(t.as_str()) } else { None }).collect::<String>()).filter(|v| !v.is_empty())
        };
        t.alt_title = text_of("table:title");
        t.alt_descr = text_of("table:desc");
        t.rel_width_pct = tprops.get("style:rel-width").and_then(|r| r.trim_end_matches('%').trim().parse::<f32>().ok());
        if let Some(m) = tprops.get("fo:margin-left").and_then(|v| len_mm(v)) {
            t.indent_mm = m;
        }
        // A table narrower than the text stands at the right or in the middle
        t.align = match tprops.get("table:align").map(String::as_str) {
            Some("right") => Some(Align::Right),
            Some("center") => Some(Align::Center),
            _ => None,
        };
        // Columns
        let mut heads = 0usize;
        let mut rows_src: Vec<(&Node, bool)> = Vec::new();
        fn walk<'a>(n: &'a Node, header: bool, cols: &mut Vec<&'a Node>, rows: &mut Vec<(&'a Node, bool)>) {
            for c in n.nodes() {
                match c.name.as_str() {
                    "table:table-column" => cols.push(c),
                    "table:table-columns" | "table:table-header-columns" => walk(c, header, cols, rows),
                    "table:table-row" => rows.push((c, header)),
                    "table:table-header-rows" => walk(c, true, cols, rows),
                    "table:table-row-group" | "table:table-rows" => walk(c, header, cols, rows),
                    _ => {}
                }
            }
        }
        let mut cols: Vec<&Node> = Vec::new();
        walk(n, false, &mut cols, &mut rows_src);
        for c in cols {
            let rep = c.attr("table:number-columns-repeated").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).min(256);
            let cp = c.attr("table:style-name").map(|s| self.st.props("table-column", s, "col")).unwrap_or_default();
            // A share is `24077*` of the shares of all columns
            let share = cp.get("style:rel-column-width").and_then(|v| v.trim_end_matches('*').trim().parse::<f32>().ok());
            let w = cp.get("style:column-width").and_then(|v| len_mm(v));
            for _ in 0..rep {
                t.col_mm.push(w.unwrap_or(-share.unwrap_or(1.0)));
            }
        }
        // Columns given as shares take what the stated ones leave
        let fixed: f32 = t.col_mm.iter().filter(|w| **w > 0.0).sum();
        let shares: f32 = t.col_mm.iter().filter(|w| **w <= 0.0).map(|w| -w).sum();
        for w in t.col_mm.iter_mut().filter(|w| **w <= 0.0) {
            *w = ((table_w - fixed).max(10.0) * (-*w) / shares).max(1.0);
        }
        self.table_formulas(&rows_src);
        // Rows. A cell that a row span covers is a continuing cell
        let ncols = t.col_mm.len();
        let mut open: Vec<usize> = vec![0; ncols.max(1)];
        // At the first column of a cell that spans rows: its column span and its borders, which
        // its continuing cells have too (LibreOffice draws them round the whole cell)
        let mut above: Vec<Option<(u8, typeset::CellBorders)>> = vec![None; ncols.max(1)];
        for (r, header) in rows_src {
            if header {
                heads += 1;
            }
            let rp = r.attr("table:style-name").map(|s| self.st.props("table-row", s, "row")).unwrap_or_default();
            let h = rp.get("style:row-height").or_else(|| rp.get("style:min-row-height")).and_then(|v| len_mm(v));
            let exact = rp.contains_key("style:row-height") && rp.get("style:use-optimal-row-height").map(String::as_str) != Some("true");
            let reprow = r.attr("table:number-rows-repeated").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).min(128);
            let mut cells: Vec<Cellbox> = Vec::new();
            let mut col = 0usize;
            // The covered cells that complete a cell spanning columns (they have
            // taken their columns with the cell, so they do not move on)
            let mut covered_by_span = 0usize;
            for c in r.nodes() {
                match c.name.as_str() {
                    "table:table-cell" => {
                        let span = c.attr("table:number-columns-spanned").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).max(1);
                        let rs = c.attr("table:number-rows-spanned").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).max(1);
                        let rep = c.attr("table:number-columns-repeated").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).min(64);
                        for _ in 0..rep {
                            // A cell past the last declared column is not part of the table (a
                            // docx that LibreOffice made has such cells; LibreOffice shows none)
                            if ncols > 0 && col >= ncols {
                                break;
                            }
                            let room = (col..(col + span).min(t.col_mm.len())).map(|k| t.col_mm[k]).sum::<f32>() - 4.0;
                            let mut cb = self.cell(c, &Ctx { avail_mm: room.max(10.0), top: false, ..ctx.clone() });
                            cb.col_span = span.min(255) as u8;
                            if rs > 1 {
                                cb.v_merge = VMerge::Start;
                                for k in col..(col + span).min(open.len()) {
                                    above[k] = (k == col).then_some((cb.col_span, cb.borders));
                                    open[k] = rs - 1;
                                }
                            }
                            cells.push(cb);
                            col += span;
                            covered_by_span = span - 1;
                        }
                    }
                    "table:covered-table-cell" => {
                        let rep = c.attr("table:number-columns-repeated").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).min(64);
                        for _ in 0..rep {
                            if covered_by_span > 0 {
                                covered_by_span -= 1;
                                continue;
                            }
                            // Covered by a row span from above: a continuing cell
                            // (the first column of a span only; the rest is its span)
                            if col < open.len() && open[col] > 0 {
                                open[col] -= 1;
                                if let Some((col_span, borders)) = above[col] {
                                    cells.push(Cellbox {
                                        paragraphs: vec![Paragraph::default()],
                                        v_merge: VMerge::Continue,
                                        covered_rules_pt: self.covered_rules(c),
                                        col_span,
                                        borders: continued_borders(&borders, open[col] == 0),
                                        ..Default::default()
                                    });
                                }
                            }
                            col += 1;
                        }
                    }
                    _ => {}
                }
            }
            for _ in 0..reprow {
                t.rows.push(cells.clone());
                t.row_mm.push(h.unwrap_or(0.0));
                t.row_exact.push(exact && h.is_some());
                // `fo:keep-together` "always" on a row: it does not break across pages
                t.row_keep.push(rp.get("fo:keep-together").map(String::as_str) == Some("always"));
            }
        }
        t.header_row = heads > 0;
        if t.rows.is_empty() {
            return None;
        }
        // The page break of a table
        self.table_breaks = tprops.get("fo:break-before").map(String::as_str) == Some("page");
        Some(t)
    }

    /// Works out the formulas of the cells of a table (`table:formula`, see [`tblcalc`]) and keeps
    /// the numbers by the address of the cell's node, for [`Conv::cell`] to show. LibreOffice
    /// works them out again when it lays the document out, so the value the file stored does not
    /// show
    fn table_formulas(&mut self, rows_src: &[(&Node, bool)]) {
        fn cells_of(r: &Node) -> impl Iterator<Item = &Node> {
            r.nodes().filter(|c| c.name == "table:table-cell" || c.name == "table:covered-table-cell")
        }
        if !rows_src.iter().any(|(r, _)| cells_of(r).any(|c| c.attr("table:formula").is_some())) {
            return;
        }
        let mut grid: Vec<Vec<tblcalc::TBox>> = Vec::new();
        let mut owners: HashMap<(usize, usize), usize> = HashMap::new();
        // The columns that a row span from above still covers, and the covered cells of a
        // column span (they have no name)
        let mut open: Vec<usize> = Vec::new();
        // Whether the span begins at the column
        let mut head: Vec<bool> = Vec::new();
        for (r, _) in rows_src {
            let reprow = r.attr("table:number-rows-repeated").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).clamp(1, 128);
            let mut row: Vec<tblcalc::TBox> = Vec::new();
            let mut col = 0usize;
            let mut covered_by_span = 0usize;
            for c in cells_of(r) {
                let rep = c.attr("table:number-columns-repeated").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).clamp(1, 64);
                for _ in 0..rep {
                    if open.len() <= col {
                        open.resize(col + 1, 0);
                        head.resize(col + 1, false);
                    }
                    if c.name == "table:covered-table-cell" {
                        if covered_by_span > 0 {
                            covered_by_span -= 1;
                            col += 1;
                            continue;
                        }
                        if open[col] > 0 {
                            open[col] -= 1;
                            if head[col] {
                                row.push(tblcalc::TBox { covered: true, ..Default::default() });
                            }
                        }
                        col += 1;
                        continue;
                    }
                    let span = c.attr("table:number-columns-spanned").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).max(1);
                    let rs = c.attr("table:number-rows-spanned").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).max(1);
                    if rs > 1 {
                        if open.len() < col + span {
                            open.resize(col + span, 0);
                            head.resize(col + span, false);
                        }
                        for k in col..col + span {
                            head[k] = k == col;
                            open[k] = rs - 1;
                        }
                    }
                    let kind = c.attr("office:value-type").unwrap_or_default();
                    let value = if matches!(kind, "float" | "percentage" | "currency") {
                        c.attr("office:value").and_then(|v| v.parse::<f64>().ok())
                    } else {
                        tblcalc::parse_number(&plain_text(c))
                    };
                    let formula = c.attr("table:formula").map(str::to_string);
                    if formula.is_some() {
                        owners.insert((grid.len(), row.len()), c as *const Node as usize);
                    }
                    row.push(tblcalc::TBox { value, formula, covered: false });
                    col += span;
                    covered_by_span = span - 1;
                }
            }
            for _ in 0..reprow {
                grid.push(row.clone());
            }
        }
        for (at, v) in tblcalc::solve(&grid) {
            if let Some(&node) = owners.get(&at) {
                self.formula_vals.insert(node, v);
            }
        }
    }

    /// The text a cell with a value shows: the value in the format of the number style of the
    /// cell. `None` when the cell holds no value, or the format is not one that can be worked out
    /// (the paragraphs then stand)
    fn value_shown(&self, n: &Node) -> Option<String> {
        let kind = n.attr("office:value-type")?;
        let style = n.attr("table:style-name").and_then(|s| self.st.find("table-cell", s, |st| st.data_style.clone()));
        let data = style.as_deref();
        match kind {
            "string" => n.attr("office:string-value").map(str::to_string),
            "boolean" => n.attr("office:boolean-value").map(|v| if v == "true" { "TRUE" } else { "FALSE" }.to_string()),
            "date" | "time" => {
                let v = n.attr("office:date-value").or_else(|| n.attr("office:time-value"))?;
                let node = data.and_then(|d| self.st.data.get(d))?;
                // A style that takes its format from the language and its order from it too
                // (`number:format-source="language"` with `number:automatic-order="true"`) is the
                // short date of its locale, whatever items it lists (checked against LibreOffice
                // 25.2 for 20 locales)
                let loc = style_locale(node);
                let pic = match loc {
                    Some(l) if node.attr("number:format-source") == Some("language") && node.attr("number:automatic-order") == Some("true") => l.short_date.to_string(),
                    _ => datefmt::picture_of(node)?,
                };
                let t = datefmt::time_of_iso(v)?;
                Some(typeset::date_picture(&pic, &t))
            }
            "float" | "percentage" | "currency" => {
                let v: f64 = n.attr("office:value")?.parse().ok()?;
                Some(self.number_shown(n, v))
            }
            _ => None,
        }
    }

    /// The number `v` as the cell `n` shows it: in the format of the number style of the cell
    fn number_shown(&self, n: &Node, v: f64) -> String {
        let style = n.attr("table:style-name").and_then(|s| self.st.find("table-cell", s, |st| st.data_style.clone()));
        let data = style.as_deref();
        let code = data.and_then(|d| self.data_codes.get(d)).map(String::as_str);
        let text = book::format_value_plain(&book::Value::Number(v), code, false);
        // The separators of the locale the style names (`number:language`, `number:country`),
        // else those of the system
        match data.and_then(|d| self.st.data.get(d)).and_then(style_locale).or_else(book::locale_fmt::system_locale) {
            Some(l) => book::locale_fmt::localize_number(&text, &l),
            None => text,
        }
    }

    /// The widths of the lines that a covered cell states above and below itself
    fn covered_rules(&self, n: &Node) -> Option<[f32; 2]> {
        let cp = self.st.props("table-cell", n.attr("table:style-name")?, "cell");
        let side = |k: &str| {
            let v = cp.get(&format!("fo:border-{k}")).or_else(|| cp.get("fo:border"));
            let w = cp.get(&format!("style:border-line-width-{k}")).or_else(|| cp.get("style:border-line-width"));
            v.map(|v| border_edge(v, w.map(String::as_str))).filter(|e| e.on).map_or(0.0, |e| e.pt)
        };
        Some([side("top"), side("bottom")]).filter(|r| *r != [0.0, 0.0])
    }

    fn cell(&mut self, n: &Node, ctx: &Ctx) -> Cellbox {
        let cp = n.attr("table:style-name").map(|s| self.st.props("table-cell", s, "cell")).unwrap_or_default();
        let mut cb = Cellbox::default();
        let mut inner: Vec<Block> = Vec::new();
        let cell_text = n.attr("table:style-name").map(|s| self.st.props("table-cell", s, "text")).filter(|t| !t.is_empty());
        self.blocks(n, &Ctx { cell_text, ..ctx.clone() }, &mut inner);
        for b in inner {
            match b {
                Block::Para(p) => cb.paragraphs.push(p),
                Block::Table(t) => cb.paragraphs.push(Paragraph { nested: Some(Box::new(t)), ..Default::default() }),
            }
        }
        if cb.paragraphs.is_empty() {
            cb.paragraphs.push(Paragraph::default());
        }
        // (LibreOffice holds a section and an index between two nodes of their own)
        let after = n.nodes().map(|c| c.name.as_str()).filter(|c| *c != "text:soft-page-break").collect::<Vec<_>>();
        if let [.., "text:section" | "text:table-of-content" | "text:alphabetical-index" | "text:illustration-index" | "text:table-index"
            | "text:object-index" | "text:user-index" | "text:bibliography", "text:p"] = after[..]
        {
            if let Some(p) = cb.paragraphs.last_mut() {
                p.odf_after_section = true;
            }
        }
        // A cell that holds a value shows the value in the format of its style (LibreOffice does
        // not show the text of such a cell when the paragraph and the value differ)
        // (A number, a date or a time is worked out here without the locale its style names, so
        // the paragraph of the file, which is what the program that wrote it showed, stands when
        // it says something; a string value is shown as it is)
        let kind = n.attr("office:value-type").unwrap_or_default();
        // A formula cell shows what its formula gives now, not the value the file stored
        // (LibreOffice works the formulas of a table out again when it lays it out). A cell
        // with no number format shows at most two decimals
        let worked = self.formula_vals.get(&(n as *const Node as usize)).map(|&o| match o {
            tblcalc::Out::Faulty => "** Expression is faulty **".to_string(),
            tblcalc::Out::Number(v) if n.attr("table:style-name").and_then(|s| self.st.find("table-cell", s, |st| st.data_style.clone())).is_some() => self.number_shown(n, v),
            tblcalc::Out::Number(v) => self.number_shown(n, (v * 100.0).round() / 100.0),
        });
        if worked.is_some() || matches!(kind, "string" | "float" | "percentage" | "currency" | "date" | "time") || typeset::paras_text(&cb.paragraphs).trim().is_empty() {
            if let Some(shown) = worked.or_else(|| self.value_shown(n)) {
                typeset::set_paras_text(&mut cb.paragraphs, &shown);
                // The text of a value takes the character properties of the cell style where the
                // run states none (the size and the weight of a table that came from a spreadsheet)
                {
                    if let Some(tp) = n.attr("table:style-name").map(|s| self.st.props("table-cell", s, "text")).filter(|t| !t.is_empty()) {
                        for r in cb.paragraphs.iter_mut().flat_map(|p| p.runs.iter_mut()).filter(|r| !r.text.is_empty()) {
                            if r.size_pt.is_none() {
                                r.size_pt = self.size_of(&tp, false);
                            }
                            if r.font.is_none() {
                                r.font = self.face(&tp, false);
                            }
                            if r.fmt == CharFormat::default() {
                                r.fmt = self.char_fmt(&tp, false);
                            }
                        }
                    }
                }
            }
        }
        // The alignment of the paragraph properties of the cell style (`ce6` of a table that
        // came from a spreadsheet: the dates in the middle, the numbers at the end) is the
        // alignment of the paragraphs of the cell that state none (checked against LibreOffice 25.2)
        if let Some(align) = n.attr("table:style-name").and_then(|s| self.st.props("table-cell", s, "para").get("fo:text-align").cloned()) {
            let align = match align.as_str() {
                "center" => Align::Center,
                "end" | "right" => Align::Right,
                "justify" => Align::Justify,
                _ => Align::Left,
            };
            for p in cb.paragraphs.iter_mut().filter(|p| !p.align_explicit && p.nested.is_none()) {
                p.align = align;
                p.align_explicit = true;
            }
        }
        if let Some(c) = cp.get("fo:background-color").and_then(|v| color_of(v)) {
            cb.shade = Some(c);
            cb.shade_explicit = true;
        }
        cb.valign = match cp.get("style:vertical-align").map(String::as_str) {
            Some("middle") => book::VAlign::Middle,
            Some("bottom") => book::VAlign::Bottom,
            _ => book::VAlign::Top,
        };
        cb.valign_explicit = cp.contains_key("style:vertical-align");
        cb.odf_formula = n.attr("table:formula").map(str::to_string);
        cb.odf_valued = matches!(kind, "float" | "percentage" | "currency" | "date" | "time" | "boolean");
        // Borders: the width of a side with all its lines, the number of lines, the colour
        let side = |k: &str| -> Option<Edge> {
            let v = cp.get(&format!("fo:border-{k}")).or_else(|| cp.get("fo:border"))?;
            let w = cp.get(&format!("style:border-line-width-{k}")).or_else(|| cp.get("style:border-line-width"));
            Some(border_edge(v, w.map(String::as_str)))
        };
        let mut b = typeset::CellBorders::default();
        if let Some(e) = side("top") {
            (b.top, b.top_pt, b.top_lines, b.top_rgb) = (Some(e.on), e.pt, e.lines, e.rgb);
        }
        if let Some(e) = side("bottom") {
            (b.bottom, b.bottom_pt, b.bottom_lines, b.bottom_rgb) = (Some(e.on), e.pt, e.lines, e.rgb);
        }
        if let Some(e) = side("left") {
            (b.left, b.left_pt, b.left_lines, b.left_rgb) = (Some(e.on), e.pt, e.lines, e.rgb);
        }
        if let Some(e) = side("right") {
            (b.right, b.right_pt, b.right_lines, b.right_rgb) = (Some(e.on), e.pt, e.lines, e.rgb);
        }
        // A line with gaps is kept as the pen of its side; the layout draws it so
        for (k, at, e) in [("top", 0, side("top")), ("left", 1, side("left")), ("bottom", 2, side("bottom")), ("right", 3, side("right"))] {
            let v = cp.get(&format!("fo:border-{k}")).or_else(|| cp.get("fo:border"));
            if let (Some(e), Some(kind)) = (e.filter(|e| e.on), v.and_then(|v| gaps_of(v))) {
                let mut pen = typeset::BorderPen::plain(e.pt, 0.0, e.rgb);
                pen.style = typeset::BORDER_STYLES.iter().position(|s| *s == kind).unwrap_or(0) as u8;
                b.pens[at] = Some(pen);
            }
        }
        cb.borders = b;
        // Padding
        let pad = |k: &str| cp.get(&format!("fo:padding-{k}")).or_else(|| cp.get("fo:padding")).and_then(|v| len_mm(v));
        let sides = ["top", "right", "bottom", "left"].map(pad);
        if sides.iter().any(|v| v.is_some()) {
            cb.mar_mm = Some(sides.map(|v| v.unwrap_or(0.0)));
        }
        cb
    }

    // ---- page -----------------------------------------------------------

    /// The pages of the document. Each paragraph or table that names a master page
    /// starts a page of that master page, and the master pages are the sections of
    /// the model: the paragraph before it ends a section (`Paragraph::sect`) that
    /// holds the page of the master page before, and the header and footer go to
    /// `Document::sect_hf`. The last master page is the document's own
    fn page_setup(&mut self, first: Option<String>) {
        // A header or a footer shows the variables as they are first set
        self.var_now = self.var_first.clone();
        let marks = std::mem::take(&mut self.seg_marks);
        if let Some(t) = self.trace.as_mut() {
            t.marks = marks.clone();
        }
        let mut starts: Vec<(usize, Option<String>, Option<i32>)> = vec![(0, first, None)];
        for (at, m, n) in marks {
            if at == 0 {
                starts[0] = (0, Some(m), n);
            } else {
                starts.push((at, Some(m), n));
            }
        }
        let mut segs: Vec<(usize, Seg, Option<i32>)> = Vec::new();
        let mut names: Vec<Option<String>> = Vec::new();
        for (at, m, n) in starts {
            names.push(m.clone());
            match self.seg_of(m.as_deref()) {
                Some(seg) => segs.push((at, seg, n)),
                None => return,
            }
        }
        self.doc.page_color = segs[0].1.color.clone();
        let last = segs.len() - 1;
        let mut shift = 0usize;
        for k in 0..last {
            let mut end = segs[k + 1].0 + shift - 1;
            // A section ends with a paragraph: after a table that ends one, an empty one is put
            if !matches!(self.doc.blocks[end], Block::Para(_)) {
                // (Between two tables of one master page there is no place for it, and no
                // other page is needed: the page break before the second table is not kept)
                // (A master page that is not named is the first one of the file)
                let first_name = self.st.masters.first().map(|m| m.name.clone());
                if names[k] == names[k + 1] || (names[k].is_none() && names[k + 1] == first_name) || (names[k + 1].is_none() && names[k] == first_name) {
                    // The same master page starts a page again (LibreOffice breaks the page):
                    // a paragraph takes the break, a table gets the empty paragraph for it
                    match self.doc.blocks.get_mut(end + 1) {
                        Some(Block::Para(p)) => p.page_break_before = true,
                        Some(Block::Table(_)) => {
                            self.doc.blocks.insert(end + 1, Block::Para(break_stub()));
                            shift += 1;
                            if let Some(t) = self.trace.as_mut() {
                                t.inserted(end + 1);
                            }
                        }
                        None => {}
                    }
                    continue;
                }
                // The paragraph is not in the file, so it takes next to no room: 1pt high
                let run = Run { text: String::new(), size_pt: Some(1.0), font: None, fmt: CharFormat::default() };
                self.doc.blocks.insert(end + 1, Block::Para(Paragraph { runs: vec![run], line_pt: Some((1.0, true)), ..Default::default() }));
                shift += 1;
                end += 1;
                if let Some(t) = self.trace.as_mut() {
                    t.inserted(end);
                }
            }
            let seg = &segs[k].1;
            if let Block::Para(p) = &mut self.doc.blocks[end] {
                p.sect = Some(typeset::SectionBreak { raw: String::new(), page: seg.page, continuous: false, hf: typeset::HfKey(Some(end)) });
            }
            self.doc.sect_hf.insert(
                end,
                typeset::SectionHf {
                    header: seg.header.clone(),
                    footer: seg.footer.clone(),
                    first_header: seg.first_header.clone(),
                    first_footer: seg.first_footer.clone(),
                    title_pg: seg.title_pg,
                    even_odd: seg.even_odd,
                    even_header: seg.even_header.clone(),
                    even_footer: seg.even_footer.clone(),
                    page_start: segs[k].2,
                },
            );
        }
        let (_, seg, number) = segs.pop().expect("a master page");
        self.doc.page = Some(seg.page);
        self.doc.header = seg.header;
        self.doc.footer = seg.footer;
        self.doc.first_header = seg.first_header;
        self.doc.first_footer = seg.first_footer;
        self.doc.title_pg = seg.title_pg;
        self.doc.even_odd = seg.even_odd;
        self.doc.even_header = seg.even_header;
        self.doc.even_footer = seg.even_footer;
        self.doc.page_start = number;
    }

    /// The page, header and footer a master page gives (the first master page when
    /// none is named; LibreOffice's "Standard" is the first in the files it writes)
    fn seg_of(&mut self, name: Option<&str>) -> Option<Seg> {
        let master = name
            .and_then(|n| self.st.masters.iter().find(|m| m.name == n))
            .or_else(|| self.st.masters.iter().find(|m| m.name == "Standard"))
            .or_else(|| self.st.masters.first())
            .cloned();
        let m = master?;
        self.cur_master = Some(m.name.clone());
        let l = self.st.layouts.get(&m.layout).cloned()?;
        let mut seg = Seg::default();
        let mut pg = PageSetup::default();
        let mm = |k: &str| l.props.get(k).and_then(|v| len_mm(v));
        if let Some(v) = mm("fo:page-width") {
            pg.w_mm = v;
        }
        if let Some(v) = mm("fo:page-height") {
            pg.h_mm = v;
        }
        // Columns: as many as the layout says when they are all as wide (the model has no
        // columns of different widths, nor a gap of its own: the gap is 7.5mm)
        let cols = l.props.get("officework:columns").and_then(|n| n.parse::<u8>().ok()).unwrap_or(1);
        if cols > 1 {
            if l.props.get("officework:columns-equal").map(String::as_str) == Some("true") {
                pg.columns = cols;
            } else {
                self.rep.note("a page in columns of different widths is shown in one column");
            }
        }
        // The line grid ("Text grid" of the page style): the lines are a multiple of the base
        // height and the ruby height apart. "both" also sets the characters on a grid
        let mode = l.props.get("style:layout-grid-mode").map(String::as_str);
        if matches!(mode, Some("line" | "both")) {
            let high = mm("style:layout-grid-base-height").unwrap_or(0.0) + mm("style:layout-grid-ruby-height").unwrap_or(0.0);
            pg.line_pitch_pt = high * 72.0 / 25.4;
            pg.char_grid = mode == Some("both");
            self.doc.odf_grid_squared = !self.st.grid_standard;
            // A cell is as wide as its base width, in squared mode as it is high, and the
            // characters get what it is over the East Asian size of the style "Standard"
            // (MEASURED on LibreOffice 26.8.3.1, 2026-12-26)
            let wide = if self.doc.odf_grid_squared {
                Some(high)
            } else {
                mm("style:layout-grid-base-width")
            };
            if let Some(w) = wide.filter(|_| pg.char_grid) {
                let size = self.style_run("Standard", None, true).size_pt.unwrap_or(self.doc.base_pt());
                pg.char_space_pt = w * 72.0 / 25.4 - size;
            }
        }
        let (mt, mb, ml, mr) = (mm("fo:margin-top"), mm("fo:margin-bottom"), mm("fo:margin-left"), mm("fo:margin-right"));
        // The format of the page numbers of this page style (`style:num-format`)
        pg.page_fmt = match l.props.get("style:num-format").map(String::as_str) {
            Some("i") => typeset::NoteNumFmt::LowerRoman,
            Some("I") => typeset::NoteNumFmt::UpperRoman,
            Some("a") => typeset::NoteNumFmt::LowerLetter,
            Some("A") => typeset::NoteNumFmt::UpperLetter,
            _ => typeset::NoteNumFmt::Decimal,
        };
        pg.left_mm = ml.unwrap_or(pg.left_mm);
        pg.right_mm = mr.unwrap_or(pg.right_mm);
        let top = mt.unwrap_or(pg.top_mm);
        let bottom = mb.unwrap_or(pg.bottom_mm);
        pg.top_mm = top;
        pg.bottom_mm = bottom;
        pg.header_mm = top;
        pg.footer_mm = bottom;
        // Header and footer: LibreOffice puts them inside the page margin;
        // the body starts under the header and its spacing
        let hf = |p: &Props, key: &str| p.get(key).and_then(|v| len_mm(v)).unwrap_or(0.0);
        // The space below the header (`fo:margin-bottom`) is inside the header's height, not on
        // top of it: LibreOffice starts the body under `fo:min-height` alone (checked with a
        // header 68.4pt high and a space of 0, 14.2pt or 65.5pt: the first line came out at the
        // same place every time). When the header's text is taller than that, the header is as
        // tall as its text plus the space. With `style:dynamic-spacing` the text may take the
        // space too, so there is none
        let gives = |p: &Props| p.get("style:dynamic-spacing").is_some_and(|v| v == "true");
        let (hdr, ftr) = (m.header.clone(), m.footer.clone());
        let (hdr_present, ftr_present) = (hdr.is_some(), ftr.is_some());
        // The first page's own header and footer
        if let Some(h) = m.header_first.clone() {
            let blocks = self.hf_blocks(&h);
            seg.first_header = Some(head_foot(blocks));
            seg.title_pg = true;
        }
        if let Some(f) = m.footer_first.clone() {
            let blocks = self.hf_blocks(&f);
            seg.first_footer = Some(head_foot(blocks));
            seg.title_pg = true;
        }
        // The left (even) pages' own header and footer. A master page that has only one of them
        // shares the other between the left and the right pages (ODF 1.3 16.9 `style:header-left`);
        // a part with `style:display="false"` shows nothing on the left pages
        if m.header_left.is_some() || m.footer_left.is_some() {
            seg.even_odd = true;
            let part = |this: &mut Self, n: &Option<Node>| -> Option<HeadFoot> {
                let n = n.as_ref()?;
                if n.attr("style:display") == Some("false") {
                    return Some(HeadFoot { paragraphs: vec![Paragraph::default()], ..Default::default() });
                }
                let blocks = this.hf_blocks(n);
                Some(head_foot(blocks))
            };
            seg.even_header = part(self, &m.header_left);
            seg.even_footer = part(self, &m.footer_left);
        }
        // The colour of the page
        seg.color = l.props.get("fo:background-color").and_then(|v| color_of(v));
        if let Some(h) = hdr {
            let blocks = self.hf_blocks(&h);
            let height = hf(&l.header, "fo:min-height").max(hf(&l.header, "svg:height"));
            pg.top_mm = top + height;
            pg.header_gap_mm = hf(&l.header, "fo:margin-bottom");
            pg.gap_gives[0] = gives(&l.header);
            pg.header_mm = top;
            seg.header = head_foot(blocks);
        }
        if let Some(f) = ftr {
            let blocks = self.hf_blocks(&f);
            let height = hf(&l.footer, "fo:min-height").max(hf(&l.footer, "svg:height"));
            pg.bottom_mm = bottom + height;
            pg.footer_gap_mm = hf(&l.footer, "fo:margin-top");
            pg.gap_gives[1] = gives(&l.footer);
            pg.footer_mm = bottom;
            seg.footer = head_foot(blocks);
        }
        seg.page = pg;
        if seg.even_odd {
            // The side that has no part of its own for the left pages uses the one of the right
            // pages (a missing one, the master page having no header, stays missing)
            if seg.even_header.is_none() && hdr_present {
                seg.even_header = Some(seg.header.clone());
            }
            if seg.even_footer.is_none() && ftr_present {
                seg.even_footer = Some(seg.footer.clone());
            }
        }
        Some(seg)
    }

    /// The master page of the first paragraph or table that names one
    fn first_master(&self, n: &Node) -> Option<String> {
        for k in n.nodes() {
            match k.name.as_str() {
                "text:p" | "text:h" => {
                    return k.attr("text:style-name").and_then(|s| self.st.find("paragraph", s, |st| st.master_page.clone()));
                }
                "table:table" => {
                    return k.attr("table:style-name").and_then(|s| self.st.find("table", s, |st| st.master_page.clone()));
                }
                "text:section" | "text:list" | "text:list-item" => {
                    if let Some(m) = self.first_master(k) {
                        return Some(m);
                    }
                }
                _ => {}
            }
        }
        None
    }

    fn hf_blocks(&mut self, n: &Node) -> Vec<Block> {
        let mut out = Vec::new();
        let w = self.text_width(None);
        self.blocks(n, &Ctx { avail_mm: w, ..Default::default() }, &mut out);
        out
    }

    /// The text width of the page of a master page (the first one when none is named)
    fn text_width(&self, master: Option<&str>) -> f32 {
        let m = master
            .and_then(|n| self.st.masters.iter().find(|m| m.name == n))
            .or_else(|| self.st.masters.first());
        let l = m.and_then(|m| self.st.layouts.get(&m.layout));
        let mm = |k: &str| l.and_then(|l| l.props.get(k)).and_then(|v| len_mm(v));
        (mm("fo:page-width").unwrap_or(210.0) - mm("fo:margin-left").unwrap_or(20.0) - mm("fo:margin-right").unwrap_or(20.0)).max(10.0)
    }
}

/// The borders and the room inside them that a set of paragraph properties states: each side,
/// one width and the room between text and line. `None` when it states none of them (a style
/// that states `fo:border="none"` states a border of no side)
pub(crate) fn border_of_props(pp: &Props) -> Option<typeset::ParaBorder> {
    let stated = pp.keys().any(|k| k == "fo:border" || k == "fo:padding" || k.starts_with("fo:border-") && !k.contains("width") || k.starts_with("fo:padding-"));
    if !stated {
        return None;
    }
    let side = |k: &str| {
        let v = pp.get(&format!("fo:border-{k}")).or_else(|| pp.get("fo:border"))?;
        let w = pp.get(&format!("style:border-line-width-{k}")).or_else(|| pp.get("style:border-line-width"));
        Some((v, border_edge(v, w.map(String::as_str))))
    };
    let space_of = |k: &str| pp.get(&format!("fo:padding-{k}")).or_else(|| pp.get("fo:padding")).and_then(|v| len_pt(v)).unwrap_or(0.0);
    let mut bd = typeset::ParaBorder::default();
    for (k, flag, at) in [("top", 0, 0), ("bottom", 1, 2), ("left", 2, 1), ("right", 3, 3)] {
        if let Some((v, e)) = side(k) {
            // The pen of the side: its kind of line, its width and its colour
            let kind = match (e.on, e.lines) {
                (false, _) => "none",
                (_, 2) => "double",
                _ => gaps_of(v).unwrap_or("single"),
            };
            let mut pen = typeset::BorderPen::plain(0.0, if e.on { space_of(k) } else { 0.0 }, e.rgb);
            pen.style = typeset::BORDER_STYLES.iter().position(|s| *s == kind).unwrap_or(0) as u8;
            // (The width of `double` is that of the two lines and the gap)
            let line = if e.lines == 2 { e.pt / 3.0 } else { e.pt };
            pen.sz = Some(if e.on { (line * 8.0).round().clamp(1.0, 96.0) as u16 } else { 0 });
            bd.pens[at] = Some(pen);
            let (on, w) = (e.on, line);
            if on {
                match flag {
                    0 => bd.top = true,
                    1 => bd.bottom = true,
                    2 => bd.left = true,
                    _ => bd.right = true,
                }
                bd.w_pt = bd.w_pt.max(w);
                bd.space_pt = bd.space_pt.max(space_of(k));
            }
        }
    }
    Some(bd)
}

/// The tab stops of a `style:tab-stops` element, as the file has them
pub(crate) fn tab_stops_of(t: &Node) -> Vec<TabStop> {
    let mut out = Vec::new();
    for s in t.nodes().filter(|n| n.name == "style:tab-stop") {
        let Some(pos) = s.attr("style:position").and_then(len_twips) else { continue };
        let kind = match s.attr("style:type") {
            Some("center") => TabKind::Center,
            Some("right") => TabKind::Right,
            Some("char") => TabKind::Decimal,
            _ => TabKind::Left,
        };
        let leader = s.attr("style:leader-text").and_then(|t| t.chars().next()).filter(|c| *c != ' ');
        out.push(TabStop { twips: pos, kind, leader });
    }
    out
}

/// The key a ruby's text goes by on the properties of its base text
const RUBY_KEY: &str = "officework:ruby";

/// The text properties of a run carry the name of its named character style under this key
const CHAR_STYLE_KEY: &str = "officework:char-style";

impl Conv {
    /// A reader that knows styles and nothing else, for the writer to work out what a named style
    /// says in the terms of the model (`tabs_relative` as the document says it)
    pub(crate) fn for_styles(st: Styles, tabs_relative: bool) -> Conv {
        let mut c = Conv::new(st);
        c.tabs_relative = tabs_relative;
        c
    }

    /// The paragraph a named paragraph style makes: what the style says, in the model's terms
    pub(crate) fn style_para(&mut self, name: &str) -> Paragraph {
        let pp = self.para_pp(name);
        let mut p = Paragraph::default();
        self.para_props(&mut p, &pp, name);
        if pp.get("style:contextual-spacing").map(String::as_str) == Some("true") {
            p.contextual_spacing = Some(true);
        }
        if self.tabs_relative {
            for t in &mut p.tab_stops {
                t.twips += p.left_twips;
            }
        }
        p
    }

    /// The run a paragraph style and a character style make for Western or East Asian text
    pub(crate) fn style_run(&self, para: &str, chars: Option<&str>, asian: bool) -> Run {
        let tp = self.st.props("paragraph", para, "text");
        let look = match chars {
            Some(c) => self.look(&tp, &[self.st.props("text", c, "text")]),
            None => tp,
        };
        Run { text: String::new(), size_pt: self.size_of(&look, asian), font: self.face(&look, asian), fmt: self.char_fmt(&look, asian) }
    }

    /// The named paragraph, character and list styles of the file, as the model carries them
    /// (`StyleInfo::odf`)
    fn carried_styles(&self) -> Vec<typeset::StyleInfo> {
        let mut out = Vec::new();
        for key in &self.st.named_order {
            let (family, name) = key;
            let Some(node) = self.st.nodes.get(key) else { continue };
            let kind = match family.as_str() {
                "paragraph" => "paragraph",
                "text" => "character",
                "list" => "numbering",
                _ => continue,
            };
            let display = node.attr("style:display-name").map(str::to_string).unwrap_or_else(|| decode_name(name));
            let (look, para) = if kind == "numbering" { Default::default() } else { self.style_looks(family, name) };
            out.push(typeset::StyleInfo {
                id: name.clone(),
                name: display,
                kind: kind.into(),
                look: look.clone(),
                para: para.clone(),
                based_on: node.attr("style:parent-style-name").filter(|v| !v.is_empty()).map(str::to_string),
                next: node.attr("style:next-style-name").filter(|v| !v.is_empty()).map(str::to_string),
                outline: node.attr("style:default-outline-level").and_then(|v| v.parse::<u8>().ok()).filter(|v| (1..=9).contains(v)),
                odf: Some(typeset::OdfStyleDef { xml: self.portable_xml(node, family, name), read_look: look, read_para: para }),
                ..Default::default()
            });
        }
        // The built-in styles the paragraphs stand on, where the file does not define them: the
        // model carries them as the writer puts them into the file
        for name in self.st.pool_order(&self.pool_used.borrow()) {
            let key = ("paragraph".to_string(), name.clone());
            if self.st.nodes.contains_key(&key) {
                continue;
            }
            let (Some(node), Some(st)) = (self.st.pool_nodes.get(&key), self.st.style("paragraph", &name)) else { continue };
            let display = node.attr("style:display-name").map(str::to_string).unwrap_or_else(|| decode_name(&name));
            let (look, para) = self.style_looks("paragraph", &name);
            out.push(typeset::StyleInfo {
                id: name.clone(),
                name: display,
                kind: "paragraph".into(),
                look: look.clone(),
                para: para.clone(),
                based_on: st.parent.clone().filter(|v| !v.is_empty()),
                next: st.next.clone().filter(|v| !v.is_empty()),
                outline: st.outline.filter(|v| (1..=9).contains(v)),
                odf: Some(typeset::OdfStyleDef { xml: self.portable_xml(node, "paragraph", &name), read_look: look, read_para: para }),
                ..Default::default()
            });
        }
        out
    }

    /// The element of a named style in a form that any odt can take it in (see
    /// `typeset::OdfStyleDef`)
    fn portable_xml(&self, node: &Node, family: &str, name: &str) -> String {
        // (The writer declares the namespaces it uses; attributes and elements of others, such as
        // LibreOffice's revision marks `officeooo:rsid`, are not carried)
        fn known(name: &str) -> bool {
            name.split_once(':').is_none_or(|(p, _)| matches!(p, "xml" | "xmlns") || write::NS.contains(&format!("xmlns:{p}=")))
        }
        fn walk(n: &mut Node, st: &Styles, left: i32, fonts: &std::cell::RefCell<BTreeMap<(String, bool), (String, String)>>) {
            n.attrs.retain(|(k, _)| known(k));
            n.kids.retain(|k| match k {
                Kid::Node(c) => known(&c.name),
                Kid::Text(_) => true,
            });
            for (k, v) in &mut n.attrs {
                // (The face of the complex slot is declared with the family type of the East Asian
                // one when the file has two declarations of it: LibreOffice picks a stand-in by it,
                // so the declaration is kept)
                if k == "style:font-name-complex" {
                    if let Some((generic, pitch)) = st.face_kinds.get(v.as_str()) {
                        let family = st.font_family(v);
                        if !family.is_empty() && !generic.is_empty() {
                            fonts.borrow_mut().entry((family, true)).or_insert_with(|| (generic.clone(), pitch.clone()));
                        }
                    }
                }
                if matches!(k.as_str(), "style:font-name" | "style:font-name-asian" | "style:font-name-complex") {
                    *v = st.font_family(v);
                }
            }
            if n.name == "style:paragraph-properties" {
                n.attrs.retain(|(k, _)| k != "style:page-number");
            }
            if n.name == "style:tab-stop" && left != 0 {
                if let Some((_, v)) = n.attrs.iter_mut().find(|(k, _)| k == "style:position") {
                    if let Some(t) = len_twips(v) {
                        *v = write::twips(t + left);
                    }
                }
            }
            for k in &mut n.kids {
                if let Kid::Node(c) = k {
                    walk(c, st, left, fonts);
                }
            }
        }
        let mut n = node.clone();
        n.attrs.retain(|(k, _)| k != "style:master-page-name");
        // The model counts a tab stop from the margin, and the writer says so in `settings.xml`
        let left = if family == "paragraph" && self.tabs_relative {
            self.para_pp(name).get("fo:margin-left").and_then(|v| len_twips(v)).unwrap_or(0)
        } else {
            0
        };
        walk(&mut n, &self.st, left, &self.fonts);
        n.to_xml()
    }
}

/// The name of a style as ODF writes it (`Heading_20_1`) in plain text: `_20_` is a space, and
/// the other `_xx_` are the character with that hex code
fn decode_name(name: &str) -> String {
    let mut out = String::new();
    let b: Vec<char> = name.chars().collect();
    let mut i = 0;
    while i < b.len() {
        if b[i] == '_' {
            if let Some(end) = (i + 1..b.len().min(i + 8)).find(|j| b[*j] == '_') {
                let hex: String = b[i + 1..end].iter().collect();
                if !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit()) {
                    if let Some(c) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                        out.push(c);
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// The text of an element, with tabs, spaces and line breaks
/// The text a variable of a type and value shows. A date or a time takes the picture of its
/// number style; for anything else the text the file had in the element is kept when there is
/// some (its number style is not worked out), or else the value
/// The locale a data style names with `number:language` and `number:country`, when there is a
/// table for it
fn style_locale(style: &Node) -> Option<book::locale_fmt::Locale> {
    book::locale_fmt::locale(style.attr("number:language")?, style.attr("number:country").unwrap_or(""))
}

/// The start of the `shape` of an image that stands for a picture inside the text of a box
/// (see `Conv::body_xml`): the rest names the relationship the text uses for it
pub(crate) const BOX_PICTURE: &str = "<!--odt-box-picture ";

fn show_value(kind: &str, value: &str, pic: Option<&str>, cache: &str) -> String {
    match (kind, pic) {
        ("date" | "time", Some(p)) => match datefmt::time_of_iso(value) {
            Some(t) => typeset::date_picture(p, &t),
            None => cache.to_string(),
        },
        ("string", _) => value.to_string(),
        _ if !cache.is_empty() => cache.to_string(),
        ("float", _) => value.parse::<f64>().map(|v| v.to_string()).unwrap_or_else(|_| value.to_string()),
        _ => value.to_string(),
    }
}

/// The paragraph that stands for a page break before a table, which the model has no place
/// for: empty, 1pt high, with the break. The writer does not write it as a paragraph but as the
/// break of the table that follows (`write::block::is_break_stub`)
fn break_stub() -> Paragraph {
    let run = Run { text: String::new(), size_pt: Some(1.0), font: None, fmt: CharFormat::default() };
    Paragraph { runs: vec![run], line_pt: Some((1.0, true)), page_break_before: true, ..Default::default() }
}

/// The value of a variable, user field or setting, as the file writes it for its type
fn value_of(n: &Node) -> Option<String> {
    ["office:value", "office:string-value", "office:date-value", "office:time-value", "office:boolean-value"]
        .iter()
        .find_map(|k| n.attr(k))
        .map(str::to_string)
}

fn plain_text(n: &Node) -> String {
    let mut s = String::new();
    for k in &n.kids {
        match k {
            Kid::Text(t) => s.push_str(t),
            Kid::Node(c) => match c.name.as_str() {
                "text:s" => s.push_str(&" ".repeat(c.attr("text:c").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1))),
                "text:tab" => s.push('\t'),
                "text:line-break" => s.push('\n'),
                _ => s.push_str(&plain_text(c)),
            },
        }
    }
    s.trim().to_string()
}

/// A header or a footer from its blocks. The drawings of its paragraphs are listed with the
/// paragraph that holds each, as the docx reader does: the page draws them from that list
fn head_foot(blocks: Vec<Block>) -> HeadFoot {
    let paragraphs = paras_of(&blocks);
    let (anchors, anchor_para) = paragraphs
        .iter()
        .enumerate()
        .flat_map(|(k, p)| p.anchors.iter().filter(|a| a.contains("<w:drawing")).map(move |a| (a.clone(), k)))
        .unzip();
    HeadFoot { paragraphs, blocks, anchors, anchor_para, ..Default::default() }
}

fn paras_of(blocks: &[Block]) -> Vec<Paragraph> {
    blocks.iter().filter_map(|b| if let Block::Para(p) = b { Some(p.clone()) } else { None }).collect()
}

/// The borders of a cell that continues the one above, whose borders are `b`: its sides, and in
/// the `last` row its bottom
fn continued_borders(b: &typeset::CellBorders, last: bool) -> typeset::CellBorders {
    let mut c = typeset::CellBorders { left: b.left, left_pt: b.left_pt, left_lines: b.left_lines, left_rgb: b.left_rgb, ..Default::default() };
    (c.right, c.right_pt, c.right_lines, c.right_rgb) = (b.right, b.right_pt, b.right_lines, b.right_rgb);
    (c.pens[1], c.pens[3]) = (b.pens[1], b.pens[3]);
    if last {
        (c.bottom, c.bottom_pt, c.bottom_lines, c.bottom_rgb) = (b.bottom, b.bottom_pt, b.bottom_lines, b.bottom_rgb);
        c.pens[2] = b.pens[2];
    }
    c
}

// ---- collecting the text of a paragraph ------------------------------------

/// The text of a paragraph in runs of one look. White space is collapsed
/// as LibreOffice 26.8.3.1 does it (tried on 2026-12-26): a run of white space is one space, over
/// the spans and the marks in the text, and none stands at the start of the paragraph; the one at
/// the end stays, and so does one after a tab, a line break or a `text:s`
#[derive(Default)]
struct Collector {
    parts: Vec<(Props, String, Option<String>, Option<FootnoteRef>)>,
    at_start: bool,
    last_space: bool,
    started: bool,
    link: Option<String>,
    /// Pictures with the byte offset in the text they stand at
    images: Vec<(usize, InlineImage)>,
    /// The places of the `anchors`, where [`Collector::place`] put them
    places: Vec<anchor::Place>,
    /// DrawingML anchors of the boxes and shapes that are placed on a page
    anchors: Vec<String>,
    /// Byte offset in the text of a shape in `anchors` that is anchored to a character (keyed by
    /// its XML); only those after the first character are listed
    anchor_offs: std::collections::HashMap<String, usize>,
    /// The markers of tracked changes with the byte of the text they stand at
    events: Vec<(usize, changes::Ev)>,
    /// The look of the last span with a style and nothing in it
    empty_span: Option<Props>,
    /// The bookmarks with the byte of the text they stand at
    marks: Vec<(usize, typeset::BookmarkMark)>,
    /// The comments (`office:annotation`) of the paragraph
    comments: Vec<typeset::Comment>,
    /// The bytes of the text from which and to which a content control goes
    controls: Vec<(usize, usize)>,
    /// The marks of the fields (a date, a time, an input field)
    fields: Vec<typeset::FieldMark>,
    /// The height (mm) of a frame that stands in the line with its top at the top of the line
    /// (its style is relative to the paragraph, not to the baseline): the line is as high as the
    /// frame and has no room under the baseline for it
    frame_on_top_mm: f32,
}

impl Collector {
    /// A drawing the page layout places, with its place
    fn place(&mut self, xml: String, p: &anchor::Place) {
        self.anchors.push(xml);
        self.places.push(p.clone());
    }

    /// The bytes of text so far
    fn len(&self) -> usize {
        self.parts.iter().map(|(_, t, _, _)| t.len()).sum()
    }

    /// A bookmark: `text:bookmark` is a start and an end in one place
    fn bookmark(&mut self, tag: &str, name: &str) {
        let at = self.len();
        let mark = |start: bool| typeset::BookmarkMark {
            start,
            id: name.to_string(),
            name: if start { name.to_string() } else { String::new() },
            off: at,
            place: typeset::MarkPlace::In,
            col_first: None,
            col_last: None,
            displaced: None,
            kind: typeset::RangeKind::Bookmark,
        };
        if tag != "text:bookmark-end" {
            self.marks.push((at, mark(true)));
        }
        if tag != "text:bookmark-start" {
            self.marks.push((at, mark(false)));
        }
    }

    fn push(&mut self, look: &Props, s: &str) {
        match self.parts.last_mut() {
            Some((p, t, l, None)) if p == look && *l == self.link => t.push_str(s),
            _ => self.parts.push((look.clone(), s.to_string(), self.link.clone(), None)),
        }
    }

    fn text(&mut self, t: &str, look: &Props) {
        if !self.started {
            self.started = true;
            self.at_start = true;
        }
        let mut out = String::new();
        for ch in t.chars() {
            if matches!(ch, ' ' | '\t' | '\n' | '\r') {
                if !self.at_start && !self.last_space {
                    out.push(' ');
                    self.last_space = true;
                }
            } else {
                out.push(ch);
                self.last_space = false;
                self.at_start = false;
            }
        }
        if !out.is_empty() {
            self.push(look, &out);
        }
    }

    /// A mark of a footnote or an endnote
    fn note(&mut self, look: &Props, n: FootnoteRef) {
        self.started = true;
        self.parts.push((look.clone(), String::new(), None, Some(n)));
        self.last_space = false;
        self.at_start = false;
    }

    fn exact(&mut self, t: &str, look: &Props) {
        self.started = true;
        self.push(look, t);
        self.last_space = false;
        // (LibreOffice 26.8.3.1 keeps the one space after a tab, a line break or a `text:s`)
        self.at_start = false;
    }

    /// The runs, with the East Asian and the other text apart
    fn finish(self, c: &Conv, layer: Option<&Props>) -> Vec<Run> {
        let mut runs = Vec::new();
        // (Which characters are East Asian depends on the text around them, over the spans)
        let hint = |look: &Props| look.get("style:script-type").is_some_and(|v| v == "asian");
        let pieces = typeset::font::odf_pieces(&self.parts.iter().map(|(look, t, _, _)| (t.as_str(), hint(look))).collect::<Vec<_>>());
        // The marks of a content control are weak: the first has the look of the text after it and
        // its `style:script-type`, the last only goes with the text before it (MEASURED on
        // LibreOffice 26.8.3.1, 2026-12-26). `now` is the script of the text so far
        let first = |at: usize| self.controls.iter().any(|c| c.0 == at);
        let last = |at: usize| self.controls.iter().any(|c| c.1 == at);
        let (mut at, mut now) = (0, None);
        for ((look, _, link, note), pieces) in self.parts.into_iter().zip(pieces) {
            if let Some(n) = note {
                let mut run = c.run_from(String::new(), &look, false, layer);
                run.fmt.footnote = Some(n);
                runs.push(run);
                continue;
            }
            let mark = || c.size_of(&look, true).map(|pt| (c.face(&look, true), pt));
            // (a control can begin inside a piece that has one look)
            let mut cut = Vec::with_capacity(pieces.len());
            let mut from = at;
            for (piece, asian) in pieces {
                let (mut rest, mut place) = (piece.as_str(), from);
                from += piece.len();
                let mut inside: Vec<usize> = self.controls.iter().map(|c| c.0).filter(|&c| hint(&look) && !asian && c > place && c < from).collect();
                inside.sort_unstable();
                inside.dedup();
                for c in inside {
                    let (a, b) = rest.split_at(c - place);
                    cut.push((a.to_string(), asian));
                    (rest, place) = (b, c);
                }
                cut.push((rest.to_string(), asian));
            }
            for (piece, asian) in cut {
                let begins = first(at) && !asian && (hint(&look) || now == Some(true));
                at += piece.len();
                let blank = piece.chars().all(|c| c == ' ');
                let ends = last(at) && asian && blank;
                now = Some(asian);
                let control = typeset::OdfControl { start: begins.then(mark).flatten(), end: ends.then(mark).flatten() };
                let signs = asian && !typeset::font::east_asian_text(&piece, false);
                let mut run = c.run_from(piece, &look, asian, layer);
                run.fmt.explicit.asian = signs;
                run.fmt.link = link.clone();
                run.fmt.odf_control = (control != typeset::OdfControl::default()).then(|| control.into());
                runs.push(run);
            }
        }
        runs
    }
}

/// The DrawingML preset geometry of an ODF enhanced-geometry type
fn shape_prst(t: &str) -> Option<&'static str> {
    // `ooxml-<preset>` is read by [`geometry::form`] with its adjust values
    if let Some(prst) = t.strip_prefix("ooxml-") {
        return ["rect", "ellipse"].into_iter().find(|k| *k == prst);
    }
    Some(match t {
        "rectangle" => "rect",
        "ellipse" => "ellipse",
        "round-rectangle" => "roundRect",
        "diamond" => "diamond",
        "isosceles-triangle" => "triangle",
        "right-triangle" => "rtTriangle",
        "parallelogram" => "parallelogram",
        "trapezoid" => "trapezoid",
        "hexagon" => "hexagon",
        "octagon" => "octagon",
        "pentagon" | "regular-pentagon" => "pentagon",
        "star4" => "star4",
        "star5" => "star5",
        "heart" => "heart",
        "cloud" => "cloud",
        "can" => "can",
        "cube" => "cube",
        "right-arrow" => "rightArrow",
        "left-arrow" => "leftArrow",
        "up-arrow" => "upArrow",
        "down-arrow" => "downArrow",
        "chevron" => "chevron",
        _ => return None,
    })
}

fn percent_of(v: &str, base: Option<&String>) -> String {
    if let (Some(p), Some(b)) = (v.strip_suffix('%'), base.and_then(|b| len_pt(b))) {
        if let Ok(p) = p.trim().parse::<f32>() {
            return format!("{}pt", b * p / 100.0);
        }
    }
    v.to_string()
}

/// `#rrggbb` as `RRGGBB`; `transparent` and the automatic colour are none
/// The alignment of justified text: with its last line spread too (`fo:text-align-last="justify"`)
/// it is what docx calls `distribute` (`w:jc`, ECMA-376 17.18.44)
pub(crate) fn justified(pp: &Props) -> Align {
    if pp.get("fo:text-align-last").is_some_and(|v| v == "justify") { Align::Distribute } else { Align::Justify }
}

fn color_of(v: &str) -> Option<String> {
    let h = v.strip_prefix('#')?;
    (h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit())).then(|| h.to_ascii_uppercase())
}

/// One side of a border as `fo:border-*` says it
struct Edge {
    on: bool,
    /// The width with all its lines, in pt
    pt: f32,
    /// 2 for `double`, else 1
    lines: u8,
    rgb: Option<[u8; 3]>,
}

/// The ST_Border name (ECMA-376 17.18.2) of a side of a border that has gaps. The names are those
/// of LibreOffice
fn gaps_of(v: &str) -> Option<&'static str> {
    v.split_whitespace().find_map(|w| match w {
        "dotted" => Some("dotted"),
        "dashed" => Some("dashed"),
        "fine-dashed" => Some("dashSmallGap"),
        "dash-dot" => Some("dotDash"),
        "dash-dot-dot" => Some("dotDotDash"),
        _ => None,
    })
}

/// `0.5pt solid #000000` as (drawn, width in pt, colour)
fn border_of(v: &str) -> (bool, f32, Option<[u8; 3]>) {
    let e = border_edge(v, None);
    (e.on, e.pt, e.rgb)
}

/// A side of a border: `fo:border-*` ("0.039cm double #000000") and the
/// `style:border-line-width-*` that goes with it (inner line, gap, outer line;
/// ODF 1.3, 20.186). The width of a double line is the sum of its three
/// parts, which is also the width `fo:border-*` states
fn border_edge(v: &str, line_width: Option<&str>) -> Edge {
    let mut w = 0.0f32;
    let mut on = true;
    let mut lines = 1u8;
    let mut rgb = None;
    for part in v.split_whitespace() {
        if part == "none" || part == "hidden" {
            on = false;
        } else if part == "double" {
            lines = 2;
        } else if let Some(pt) = len_pt(part) {
            w = pt;
        } else if let Some(h) = color_of(part) {
            let n = u32::from_str_radix(&h, 16).unwrap_or(0);
            rgb = Some([(n >> 16) as u8, (n >> 8) as u8, n as u8]);
        }
    }
    if lines == 2 {
        let parts: Vec<f32> = line_width.map(|l| l.split_whitespace().filter_map(len_pt).collect()).unwrap_or_default();
        if parts.len() == 3 {
            w = parts.iter().sum();
        }
    }
    Edge { on: on && w > 0.0, pt: w, lines, rgb }
}

/// The levels of the outline numbering, in order from level 1; a level the file leaves out shows
/// no number
fn outline_levels(st: &Styles) -> Vec<OutlineLevel> {
    let top = st.outline.iter().map(|l| l.level).max().unwrap_or(0).min(10);
    (1..=top)
        .map(|k| {
            let Some(l) = st.outline.iter().find(|l| l.level == k) else { return OutlineLevel::default() };
            let fmt = l.attrs.get("style:num-format").filter(|f| !f.is_empty()).map(|f| num_fmt(f));
            OutlineLevel {
                fmt,
                prefix: l.attrs.get("style:num-prefix").cloned().unwrap_or_default(),
                suffix: l.attrs.get("style:num-suffix").cloned().unwrap_or_default(),
                display_levels: l.attrs.get("text:display-levels").and_then(|v| v.parse().ok()).unwrap_or(1),
                start: l.attrs.get("text:start-value").and_then(|v| v.parse().ok()).unwrap_or(1),
                format: l.attrs.get("loext:num-list-format").cloned(),
                space: l.props.get("text:label-followed-by").is_some_and(|v| v == "space"),
            }
        })
        .collect()
}

/// The formats of numbers and their names in `style:num-format` (ODF 1.3 19.500; the names beyond
/// the five of the standard are those of LibreOffice)
pub(crate) const NUM_FORMATS: [(&str, ListNumFmt); 18] = [
    ("1", ListNumFmt::Decimal),
    ("a", ListNumFmt::LowerLetter),
    ("A", ListNumFmt::UpperLetter),
    ("i", ListNumFmt::LowerRoman),
    ("I", ListNumFmt::UpperRoman),
    ("01, 02, 03, ...", ListNumFmt::DecimalZero),
    ("1, 2, 3, ...", ListNumFmt::DecimalFullWidth),
    ("①, ②, ③, ...", ListNumFmt::DecimalEnclosedCircle),
    ("ア, イ, ウ, ...", ListNumFmt::AiueoFullWidth),
    ("ｱ, ｲ, ｳ, ...", ListNumFmt::Aiueo),
    ("イ, ロ, ハ, ...", ListNumFmt::IrohaFullWidth),
    ("ｲ, ﾛ, ﾊ, ...", ListNumFmt::Iroha),
    ("一, 二, 三, ...", ListNumFmt::JapaneseCounting),
    ("壱, 弐, 参, ...", ListNumFmt::JapaneseLegal),
    ("甲, 乙, 丙, ...", ListNumFmt::IdeographTraditional),
    ("子, 丑, 寅, ...", ListNumFmt::IdeographZodiac),
    ("a, b, .., aa, bb, ...", ListNumFmt::LowerLetter),
    ("A, B, .., AA, BB, ...", ListNumFmt::UpperLetter),
];

fn num_fmt(v: &str) -> ListNumFmt {
    NUM_FORMATS.iter().find(|n| n.0 == v).map_or(ListNumFmt::Decimal, |n| n.1)
}

/// **The replacement picture of each embedded object under the name of the object.** LibreOffice
/// 26.8.3.1 writes the charts of a docx as `Object 2`, `Object 3` … and their pictures as
/// `ObjectReplacements/Object 1`, `Object 2` …: one less each. When all the pictures of a file are
/// so, each goes to its object; one that does not know its object would show another chart's
fn objects_take_their_pictures(media: &mut BTreeMap<String, Arc<Vec<u8>>>, names: &[String]) {
    const PICTURE: &str = "ObjectReplacements/Object ";
    let no = |s: &str, head: &str| s.strip_prefix(head).and_then(|n| n.parse::<usize>().ok());
    let objects: BTreeSet<usize> = names.iter().filter_map(|n| n.strip_suffix("/content.xml")).filter_map(|n| no(n, "Object ")).collect();
    let pictures: BTreeSet<usize> = names.iter().filter_map(|n| no(n, PICTURE)).collect();
    if pictures.is_empty() || pictures.iter().map(|n| n + 1).ne(objects.iter().copied()) {
        return;
    }
    // (the last first, so that none is written over)
    for n in pictures.iter().rev() {
        if let Some(b) = media.remove(&format!("{PICTURE}{n}")) {
            media.insert(format!("{PICTURE}{}", n + 1), b);
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_write;
#[cfg(test)]
mod tests_macros;
#[cfg(test)]
mod tests_fields;
#[cfg(test)]
mod keep_tests;
