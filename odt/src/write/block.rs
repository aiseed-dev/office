//! The blocks of the body: the order of paragraphs, lists and tables, the list
//! styles, and the tables with their styles (ODF 1.3, 5.3, 9 and 16.30).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;

use typeset::{Align, Block, Cellbox, ListKind, ListNumFmt, Paragraph, Table, VMerge};

use super::text::Skip;
use super::{esc, hex, mm, pt, trim, twips, W};

/// A block of the flow
pub(crate) enum Item<'a> {
    Para(&'a Paragraph),
    Table(&'a Table),
    /// Paragraphs that a deletion over paragraph ends cut apart, put together
    Joined(std::sync::Arc<super::changes::Joined>),
}

pub(crate) fn items_of_blocks(blocks: &[Block]) -> Vec<Item<'_>> {
    blocks
        .iter()
        .map(|b| match b {
            Block::Para(p) => Item::Para(p),
            Block::Table(t) => Item::Table(t),
        })
        .collect()
}

/// The paragraphs of a cell, a note or a header. A paragraph that holds a
/// table (a table in a cell) is that table
pub(crate) fn items_of_paras(paras: &[Paragraph]) -> Vec<Item<'_>> {
    paras
        .iter()
        .map(|p| match &p.nested {
            Some(t) => Item::Table(t),
            None => Item::Para(p),
        })
        .collect()
}

// ---- list styles -----------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum ListKey {
    Id(u32),
    Anon(u32),
}

/// What a level of a list says
#[derive(Clone, Debug)]
struct Level {
    bullet: bool,
    /// The mark of a bullet
    mark: String,
    fmt: ListNumFmt,
    prefix: String,
    suffix: String,
    display_levels: u32,
    left_twips: i32,
    first_twips: i32,
    no_tab: bool,
    color: Option<String>,
    size_pt: Option<f32>,
    /// The least space after the mark (pt): a level that has one is written in the old mode
    gap_pt: f32,
    /// The face of the mark and whether it is bold
    font: Option<String>,
    bold: bool,
    /// [`Paragraph::list_jc`]
    jc: f32,
}

struct ListStyle {
    name: String,
    in_styles: bool,
    key: ListKey,
    levels: BTreeMap<u32, Level>,
    /// The list has been written once
    started: bool,
    /// The `xml:id` of the list written last, which the next one goes on from
    last_id: Option<String>,
    /// The list style is one the file has: it is named and not written again
    external: bool,
}

#[derive(Default)]
pub(crate) struct Lists {
    styles: Vec<ListStyle>,
    anon: u32,
    /// The lists of the file that are written again, by the list id of the model
    pub file: std::collections::HashMap<u32, FileList>,
}

/// A list of the file whose elements are written again
#[derive(Default)]
pub(crate) struct FileList {
    pub style: String,
    /// The `xml:id` of the last element of the list that stays as it is before the new ones
    pub last_id: Option<String>,
    /// The attributes of the elements that are written again, and their `xml:id`
    pub opens: std::collections::VecDeque<(String, Option<String>)>,
}

/// The text of a mark of a numbered level cut into prefix, suffix and the
/// number of levels shown: `(%1)` is `(`, `)` and 1
fn num_text(t: &str) -> (String, String, u32) {
    let b = t.as_bytes();
    let (mut first, mut last_end) = (None, 0usize);
    let mut seen: Vec<u8> = Vec::new();
    let mut i = 0;
    while i + 1 < b.len() {
        if b[i] == b'%' && b[i + 1].is_ascii_digit() {
            first.get_or_insert(i);
            last_end = i + 2;
            if !seen.contains(&b[i + 1]) {
                seen.push(b[i + 1]);
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    match first {
        Some(f) => (t[..f].to_string(), t[last_end..].to_string(), seen.len().max(1) as u32),
        None => (String::new(), t.to_string(), 1),
    }
}

fn level_of(p: &Paragraph) -> Level {
    let bullet = p.list != ListKind::Number;
    let mark = if bullet {
        p.list_text
            .as_deref()
            .and_then(|t| t.chars().next())
            .map(String::from)
            .or_else(|| p.marker(0).map(|m| m.trim().to_string()))
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| "•".into())
    } else {
        String::new()
    };
    let (prefix, suffix, display_levels) = match (&p.list_text, bullet) {
        (Some(t), false) => num_text(t),
        (None, false) => (String::new(), ".".into(), 1),
        _ => (String::new(), String::new(), 1),
    };
    Level {
        bullet,
        mark,
        fmt: p.list_fmt.unwrap_or_default(),
        prefix,
        suffix,
        display_levels,
        left_twips: p.left_twips,
        first_twips: p.first_line_twips,
        no_tab: p.list_no_tab,
        color: p.list_color.clone(),
        size_pt: p.list_size_pt,
        gap_pt: p.list_gap_pt,
        font: p.list_font.clone(),
        bold: p.list_bold,
        jc: p.list_jc,
        // (the level number is the key of the map)
    }
}

/// `style:num-format`. The orders of Japanese are named by their first letters, as LibreOffice
/// writes them (checked with 25.2)
fn num_format(f: ListNumFmt) -> &'static str {
    crate::NUM_FORMATS.iter().find(|n| n.1 == f).map_or("1", |n| n.0)
}

/// Whether a face is a symbol face, whose characters are those of its own code page
fn is_symbol_face(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    n == "symbol" || n.starts_with("wingdings") || n == "webdings" || n == "opensymbol"
}

/// The text properties of the mark of a level (colour, size, face, weight), as the attributes of
/// `style:text-properties`
fn label_props(l: &Level, font: Option<&str>) -> String {
    let mut t = String::new();
    if let Some(c) = &l.color {
        let _ = write!(t, r#" fo:color="{}""#, hex(c));
    }
    if let Some(s) = l.size_pt {
        let _ = write!(t, r#" fo:font-size="{}""#, pt(s));
    }
    if let Some(f) = font {
        let _ = write!(t, r#" style:font-name="{}""#, esc(f));
    }
    if l.bold {
        t.push_str(r#" fo:font-weight="bold""#);
    }
    t
}

/// `style_name`: the named character style of the mark of a level. LibreOffice takes
/// the size, the colour and the weight of a number from the character style a level names
/// (`text:style-name`), not from the properties inside the level: a size of 10pt written there
/// came out at the size of the paragraph (2f890747, a numbered heading)
fn level_xml(n: u32, l: &Level, font: Option<&str>, style_name: Option<&str>) -> String {
    let mut x = String::new();
    if l.bullet {
        let _ = write!(x, r#"<text:list-level-style-bullet text:level="{n}""#);
        if let Some(name) = style_name {
            let _ = write!(x, r#" text:style-name="{}""#, esc(name));
        }
        let _ = write!(x, r#" text:bullet-char="{}">"#, esc(&l.mark));
    } else {
        let _ = write!(x, r#"<text:list-level-style-number text:level="{n}""#);
        if let Some(name) = style_name {
            let _ = write!(x, r#" text:style-name="{}""#, esc(name));
        }
        let _ = write!(x, r#" style:num-format="{}""#, num_format(l.fmt));
        if !l.prefix.is_empty() {
            let _ = write!(x, r#" style:num-prefix="{}""#, esc(&l.prefix));
        }
        if !l.suffix.is_empty() {
            let _ = write!(x, r#" style:num-suffix="{}""#, esc(&l.suffix));
        }
        if l.display_levels > 1 {
            let _ = write!(x, r#" text:display-levels="{}""#, l.display_levels);
        }
        x.push('>');
    }
    if l.gap_pt > 0.0 && l.first_twips < 0 {
        // The old mode, which has the least space between the mark and the text: the mark
        // stands `text:space-before` from the margin, the text `text:min-label-width` after it
        let _ = write!(
            x,
            r#"<style:list-level-properties text:space-before="{}" text:min-label-width="{}" text:min-label-distance="{}"/>"#,
            twips(l.left_twips + l.first_twips),
            twips(-l.first_twips),
            pt(l.gap_pt)
        );
    } else {
        let followed = if l.no_tab { "space" } else { "listtab" };
        let _ = write!(
            x,
            r#"<style:list-level-properties text:list-level-position-and-space-mode="label-alignment"{}><style:list-level-label-alignment text:label-followed-by="{followed}""#,
            if l.jc == 0.0 { "" } else if l.jc < 1.0 { r#" fo:text-align="center""# } else { r#" fo:text-align="end""# }
        );
        if !l.no_tab && l.left_twips > 0 {
            let _ = write!(x, r#" text:list-tab-stop-position="{}""#, twips(l.left_twips));
        }
        let _ = write!(x, r#" fo:text-indent="{}" fo:margin-left="{}"/></style:list-level-properties>"#, twips(l.first_twips), twips(l.left_twips));
    }
    // A level that names a character style has its properties there; a bullet keeps the face of
    // its character as well (LibreOffice writes it so)
    let t = if style_name.is_none() {
        label_props(l, font)
    } else if l.bullet {
        match (&l.font, font) {
            // A bullet in a symbol face is a character of that face's own code page
            // (U+F0B7 of Symbol is a dot): the charset makes LibreOffice draw it with its own
            // symbol face, as it does for the file it wrote itself
            (Some(fam), _) if is_symbol_face(fam) => format!(r#" fo:font-family="{}" style:font-charset="x-symbol""#, esc(fam)),
            (_, Some(f)) => format!(r#" style:font-name="{}""#, esc(f)),
            _ => String::new(),
        }
    } else {
        String::new()
    };
    if !t.is_empty() {
        let _ = write!(x, "<style:text-properties{t}/>");
    }
    x.push_str(if l.bullet { "</text:list-level-style-bullet>" } else { "</text:list-level-style-number>" });
    x
}

impl W<'_> {
    /// Write the list styles into the automatic styles of their parts, once
    /// all the paragraphs are written
    pub(super) fn finish_lists(&mut self) {
        let styles = std::mem::take(&mut self.lists.styles);
        for s in styles.into_iter().filter(|s| !s.external) {
            let mut x = format!(r#"<text:list-style style:name="{}">"#, s.name);
            for (n, l) in &s.levels {
                let font = l.font.clone().map(|f| self.font(&f, false));
                // The mark of a level is set by a character style of its own
                let props = if l.bullet && l.font.as_deref().is_some_and(is_symbol_face) {
                    label_props(l, None)
                } else {
                    label_props(l, font.as_deref())
                };
                let style_name = (!props.is_empty()).then(|| {
                    // A named style of the styles part: LibreOffice looks the style a level names
                    // up among the named styles, and an automatic one is not found
                    self.label_style(&props)
                });
                x.push_str(&level_xml(*n, l, font.as_deref(), style_name.as_deref()));
            }
            x.push_str("</text:list-style>");
            if s.in_styles {
                self.styles_push(x);
            } else {
                self.content_push(x);
            }
        }
    }

    /// The named character style of the mark of a level with these text properties. A file
    /// that was saved before has `OwLabelN` styles of its own: one with the same properties is
    /// used again, and no name gets a second definition
    fn label_style(&mut self, props: &str) -> String {
        let key = format!("label|{props}");
        if let Some((_, x)) = self.gradients.iter().find(|(k, _)| *k == key) {
            return x.split('"').nth(1).unwrap_or_default().to_string();
        }
        let wanted = format!("<style:text-properties{props}/>");
        let attrs = |x: &str| -> Option<BTreeSet<(String, String)>> {
            fn find(n: &crate::xml::Node) -> Option<&crate::xml::Node> {
                n.nodes().find_map(|c| if c.name == "style:text-properties" { Some(c) } else { find(c) })
            }
            let tree = crate::xml::parse(x);
            find(&tree).map(|n| n.attrs.iter().cloned().collect())
        };
        let want = attrs(&wanted);
        let named: Vec<&typeset::StyleInfo> = self.doc.styles.iter().filter(|s| s.kind == "character").collect();
        let same = named.iter().find(|s| s.id.starts_with("OwLabel") && s.odf.as_ref().is_some_and(|d| attrs(&d.xml) == want));
        if let Some(s) = same {
            return s.id.clone();
        }
        let used: HashSet<&str> = named.iter().map(|s| s.id.as_str()).collect();
        let mut k = 0;
        let name = loop {
            k += 1;
            let name = format!("OwLabel{k}");
            if !used.contains(name.as_str()) && !self.taken.contains(&name) && !self.gradients.iter().any(|(_, x)| x.split('"').nth(1) == Some(name.as_str())) {
                break name;
            }
        };
        let xml = format!(r#"<style:style style:name="{name}" style:family="text">{wanted}</style:style>"#);
        self.gradients.push((key, xml));
        name
    }

    /// The list style of a key in this part, made when it is new
    fn list_style(&mut self, key: &ListKey) -> usize {
        let in_styles = self.in_styles;
        if let Some(i) = self.lists.styles.iter().position(|s| s.in_styles == in_styles && &s.key == key) {
            return i;
        }
        let file = match key {
            ListKey::Id(i) if !in_styles => self.lists.file.get(i),
            _ => None,
        };
        let style = match file {
            Some(f) => {
                let (name, last_id) = (f.style.clone(), f.last_id.clone());
                ListStyle { name, in_styles, key: key.clone(), levels: BTreeMap::new(), started: last_id.is_some(), last_id, external: true }
            }
            None => ListStyle { name: self.fresh("L"), in_styles, key: key.clone(), levels: BTreeMap::new(), started: false, last_id: None, external: false },
        };
        self.lists.styles.push(style);
        self.lists.styles.len() - 1
    }
}

/// Where the lists stand while the paragraphs of one flow are written
#[derive(Default)]
struct ListState {
    key: Option<ListKey>,
    style: usize,
    depth: u32,
    /// The kind of the first level of an anonymous list
    first_bullet: bool,
    /// The element of the open item at each depth
    open: Vec<&'static str>,
}

impl ListState {
    fn close_to(&mut self, out: &mut String, depth: u32) {
        while self.depth > depth {
            let tag = self.open.pop().unwrap_or("text:list-item");
            let _ = write!(out, "</{tag}></text:list>");
            self.depth -= 1;
        }
        if depth == 0 {
            self.key = None;
        }
    }
}

impl W<'_> {
    /// The blocks of a flow (the body, a cell, a note, a header)
    pub(crate) fn items(&mut self, items: Vec<Item<'_>>, parent: &str) -> String {
        let mut out = String::new();
        let mut st = ListState::default();
        let items = super::changes::join_deleted(items);
        let n = items.len();
        for (at, it) in items.iter().enumerate() {
            // (The ranges of a change go over a paragraph end only to a paragraph that follows)
            self.tracked.next_is_para = matches!(items.get(at + 1), Some(Item::Para(_) | Item::Joined(_))) && at + 1 < n;
            let (p, joined): (Option<&Paragraph>, Vec<super::changes::Del>) = match it {
                Item::Para(p) => (Some(p), Vec::new()),
                Item::Joined(j) => (Some(&j.p), j.dels.clone()),
                Item::Table(_) => (None, Vec::new()),
            };
            // The empty paragraph that stands for a page break before a table is not written:
            // the table gets the break
            if let Item::Para(p) = it {
                if matches!(items.get(at + 1), Some(Item::Table(_)))
                    && p.page_break_before
                    && p.sect.is_none()
                    && p.line_pt == Some((1.0, true))
                    && p.runs.len() == 1
                    && p.runs[0].text.is_empty()
                    && p.runs[0].size_pt == Some(1.0)
                {
                    self.break_next_table = true;
                    continue;
                }
            }
            match it {
                Item::Table(t) => {
                    st.close_to(&mut out, 0);
                    // The title of the table is a paragraph just before it, as a block title is
                    // (a table that is left out writes nothing)
                    if let Some(title) = t.title.as_deref().filter(|s| !s.trim().is_empty()) {
                        if !(t.external.is_some() && t.rows.is_empty()) {
                            out.push_str(&self.para(&typeset::Paragraph::for_table_title(title), parent, Skip::default(), false));
                        }
                    }
                    out.push_str(&self.table(t));
                }
                Item::Para(_) | Item::Joined(_) => {
                    let p = p.expect("paragraph");
                    self.tracked.joined = joined;
                    let level = list_level(p);
                    let continues = p.list == ListKind::None
                        && p.list_id.is_some()
                        && st.depth > 0
                        && st.key == p.list_id.map(ListKey::Id);
                    // A paragraph of a list that has no mark and follows no item is the
                    // header of the list (`text:list-header`)
                    let header = p.list == ListKind::None && p.list_id.is_some() && !continues;
                    if p.list == ListKind::None && !continues && !header {
                        st.close_to(&mut out, 0);
                        out.push_str(&self.para(p, parent, Skip::default(), false));
                        continue;
                    }
                    // Which list
                    let key = match p.list_id {
                        Some(i) => ListKey::Id(i),
                        None => {
                            let same = matches!(st.key, Some(ListKey::Anon(_)))
                                && st.depth > 0
                                && (level > 1 || st.first_bullet == (p.list != ListKind::Number));
                            if same {
                                st.key.clone().unwrap_or(ListKey::Anon(0))
                            } else {
                                self.lists.anon += 1;
                                ListKey::Anon(self.lists.anon)
                            }
                        }
                    };
                    if st.key.as_ref() != Some(&key) {
                        st.close_to(&mut out, 0);
                        st.key = Some(key.clone());
                        st.first_bullet = p.list != ListKind::Number;
                        st.style = self.list_style(&key);
                    }
                    let si = st.style;
                    let lv = self.lists.styles[si].levels.entry(level).or_insert_with(|| level_of(p)).clone();
                    // The tree of lists: close what is deeper, open what is missing
                    if level < st.depth || (level == st.depth && !continues) {
                        st.close_to(&mut out, level);
                        if level == st.depth && !continues {
                            let tag = st.open.pop().unwrap_or("text:list-item");
                            let new = if header { "text:list-header" } else { "text:list-item" };
                            let _ = write!(out, "</{tag}><{new}>");
                            st.open.push(new);
                        }
                    }
                    if continues && level < st.depth {
                        // (closed above)
                    }
                    while st.depth < level {
                        if st.depth == 0 {
                            // A list that goes on from an earlier one names it
                            // (`text:continue-list`, ODF 1.3 19.874.1), which LibreOffice follows
                            // across tables and other lists; `text:continue-numbering` goes on
                            // from the last list of the style, which LibreOffice does not do
                            // for a list in a table cell (6418b60a printed "1." for every
                            // numbered heading)
                            let written = match &key {
                                ListKey::Id(i) if self.lists.styles[si].external => self.lists.file.get_mut(i).and_then(|f| f.opens.pop_front()),
                                _ => None,
                            };
                            if let Some((attrs, id)) = written {
                                let s = &mut self.lists.styles[si];
                                s.started = true;
                                s.last_id = id.or(s.last_id.take());
                                let _ = write!(out, "<text:list{attrs}>");
                            } else {
                                let id = self.fresh("list");
                                let s = &mut self.lists.styles[si];
                                let cont = match (&s.last_id, s.started) {
                                    (Some(prev), _) => format!(r#" text:continue-list="{prev}" text:continue-numbering="true""#),
                                    (None, true) => r#" text:continue-numbering="true""#.to_string(),
                                    (None, false) => String::new(),
                                };
                                s.started = true;
                                s.last_id = Some(id.clone());
                                let name = if s.name.is_empty() { String::new() } else { format!(r#" text:style-name="{}""#, s.name) };
                            let _ = write!(out, r#"<text:list xml:id="{id}"{name}{cont}>"#);
                            }
                        } else {
                            out.push_str("<text:list>");
                        }
                        let new = if p.list == ListKind::None && st.depth + 1 == level { "text:list-header" } else { "text:list-item" };
                        let _ = write!(out, "<{new}>");
                        st.open.push(new);
                        st.depth += 1;
                    }
                    // (Under a list style of the file the levels are not the ones worked out
                    // here: the paragraph says its own indents)
                    let own = !self.lists.styles[si].external;
                    let skip = Skip { left: own && p.left_twips == lv.left_twips, first: own && p.first_line_twips == lv.first_twips, say: !own };
                    out.push_str(&self.para(p, parent, skip, true));
                }
            }
        }
        st.close_to(&mut out, 0);
        out
    }

    /// A section that is not shown
    fn hidden_section(&mut self, h: &typeset::HiddenSection) -> String {
        let style = self.auto_style("section", "Sect", None, "", r#"<style:section-properties style:editable="false"/>"#);
        let inner = self.items(items_of_blocks(&h.blocks), "Standard");
        let mut x = format!(r#"<text:section text:style-name="{style}" text:name="{}""#, esc(&h.name));
        if !h.condition.is_empty() {
            let _ = write!(x, r#" text:condition="{}""#, esc(&h.condition));
        }
        // `text:is-hidden` is the state the condition had: LibreOffice reads it before it
        // works the condition out
        let _ = write!(x, r#" text:is-hidden="true" text:display="{}">{inner}</text:section>"#, esc(&h.display));
        x
    }

    /// The body of the document
    pub(super) fn body(&mut self) -> String {
        let doc = self.doc;
        let mut s = String::new();
        // The sections are the master pages: a section starts at the block after the
        // paragraph that ends the one before it, and its first paragraph or table names
        // its master page
        let secs = super::page::sections(doc);
        let mut body = String::new();
        for (k, sec) in secs.iter().enumerate() {
            if k > 0 || sec.number.is_some() {
                self.pending_master = Some((sec.name.clone(), sec.number));
            }
            // The hidden sections stand where they were (not before the first block of a
            // section that names a master page: the page starts there)
            let mut at: Vec<(usize, &typeset::HiddenSection)> = doc
                .hidden_sections
                .iter()
                .filter(|h| !h.is_md_shape())
                .filter(|h| (h.at >= sec.start && h.at < sec.end) || (k + 1 == secs.len() && h.at >= sec.end))
                .map(|h| (h.at.max(sec.start + 1).min(sec.end), h))
                .collect();
            at.sort_by_key(|a| a.0);
            let mut cur = sec.start;
            for (pos, h) in at {
                body.push_str(&self.items(items_of_blocks(&doc.blocks[cur..pos]), "Standard"));
                cur = pos;
                body.push_str(&self.hidden_section(h));
            }
            let end = if sec.end > cur && super::page::is_section_stub(doc, sec.end - 1) { sec.end - 1 } else { sec.end };
            body.push_str(&self.items(items_of_blocks(&doc.blocks[cur..end]), "Standard"));
            self.pending_master = None;
        }
        // The tracked changes come first in the text
        s.push_str(&self.tracked_changes_xml());
        // The variables the conditions of the hidden sections look at, and those the fields use
        let mut vars: std::collections::BTreeMap<String, (String, String)> = Default::default();
        for h in doc.hidden_sections.iter().filter(|h| !h.is_md_shape()) {
            vars.extend(h.vars.iter().map(|(k, t, v)| (k.clone(), (t.clone(), v.clone()))));
        }
        let (simple, users) = super::variables_of(doc);
        if !simple.is_empty() {
            s.push_str("<text:variable-decls>");
            for (k, t) in &simple {
                let _ = write!(s, r#"<text:variable-decl office:value-type="{}" text:name="{}"/>"#, esc(t), esc(k));
            }
            s.push_str("</text:variable-decls>");
        }
        for (k, (t, v)) in users {
            vars.entry(k).or_insert((t, v));
        }
        if !vars.is_empty() {
            s.push_str("<text:user-field-decls>");
            for (k, (t, v)) in vars {
                let _ = write!(s, r#"<text:user-field-decl office:value-type="{}" {}="{}" text:name="{}"/>"#, esc(&t), super::value_attr(&t), esc(&v), esc(&k));
            }
            s.push_str("</text:user-field-decls>");
        }
        s.push_str(&body);
        s
    }
}

/// The level of a paragraph of a list, from 1
fn list_level(p: &Paragraph) -> u32 {
    let l = match p.list_level {
        Some(l) if l.indent_at_read == p.indent => l.level,
        _ => p.indent,
    };
    u32::from(l.min(8)) + 1
}

// ---- tables ----------------------------------------------------------------------

/// The grid columns a cell takes
fn span(c: &Cellbox) -> usize {
    usize::from(c.col_span).max(1)
}

impl W<'_> {
    pub(crate) fn table(&mut self, t: &Table) -> String {
        // A table kept in another file has no rows until a caller fills it with the rows that the
        // screen shows (`typeset::fill_external_tables`); those are written as an ordinary table.
        // One that is not filled is left out, since a table without rows is not valid ODF.
        if t.external.is_some() && t.rows.is_empty() {
            return String::new();
        }
        let doc = self.doc;
        let name = self.table_names.pop_front().unwrap_or_else(|| loop {
            self.tables += 1;
            let name = format!("Table{}", self.tables);
            if !self.taken.contains(&name) {
                break name;
            }
        });
        let ncols = t.rows.iter().map(|r| r.iter().map(span).sum::<usize>()).max().unwrap_or(0).max(t.col_mm.len()).max(1);
        let avail = doc.page.as_ref().map_or(170.0, |p| p.measure_mm());
        // Column widths
        let mut cols: Vec<f32> = t.col_mm.clone();
        if cols.is_empty() && !t.col_ratio.is_empty() {
            let sum: f32 = t.col_ratio.iter().sum::<f32>().max(0.001);
            cols = t.col_ratio.iter().map(|r| avail * r / sum).collect();
        }
        if cols.len() < ncols {
            let known: f32 = cols.iter().sum();
            let rest = if known > 0.0 && !cols.is_empty() { known / cols.len() as f32 } else { avail / ncols as f32 };
            cols.resize(ncols, rest);
        }
        // A grid column that states no width (`<w:gridCol/>` of a table that is left to fit its
        // text) has none here either, and a column of no width is squeezed to a letter wide: it
        // takes the share of the width of the text that the stated columns leave
        let stated = cols.iter().filter(|w| **w > 0.01).count();
        if stated < cols.len() {
            let used: f32 = cols.iter().filter(|w| **w > 0.01).sum();
            let each = ((t.width_mm.unwrap_or(avail) - used) / (cols.len() - stated) as f32).max(5.0);
            for w in cols.iter_mut().filter(|w| **w <= 0.01) {
                *w = each;
            }
        }
        let sum: f32 = cols.iter().sum();
        let total = t.width_mm.filter(|w| *w > 0.01).unwrap_or(sum);
        // The table
        let mut ta = format!(r#" style:width="{}""#, mm(total));
        if let Some(p) = t.width_pct.or(t.rel_width_pct) {
            let _ = write!(ta, r#" style:rel-width="{}%""#, trim(p, 2));
        }
        match t.align {
            Some(Align::Center) => ta.push_str(r#" table:align="center""#),
            Some(Align::Right) => ta.push_str(r#" table:align="right""#),
            // (`margins` stretches the table to the width of the text, and LibreOffice scales its
            // columns to it; a table that is a little narrower keeps its own width)
            _ if t.indent_mm.abs() < 0.01 && (total - avail).abs() < if doc.odf_source { 0.02 } else { 0.5 } => ta.push_str(r#" table:align="margins""#),
            _ => {
                let _ = write!(ta, r#" table:align="left" fo:margin-left="{}""#, mm(t.indent_mm));
            }
        }
        if t.bidi_visual {
            ta.push_str(r#" style:writing-mode="rl-tb""#);
        }
        if std::mem::take(&mut self.break_next_table) {
            ta.push_str(r#" fo:break-before="page""#);
        }
        let mut tattrs = String::new();
        if let Some((master, number)) = self.pending_master.take() {
            let _ = write!(tattrs, r#" style:master-page-name="{}""#, esc(&master));
            if let Some(n) = number {
                let _ = write!(ta, r#" style:page-number="{n}""#);
            }
        }
        let tstyle = self.auto_style("table", "Tbl", None, &tattrs, &format!("<style:table-properties{ta}/>"));
        let mut x = format!(r#"<table:table table:name="{}" table:style-name="{tstyle}">"#, esc(&name));
        // The text for assistive software, first in the table (`table:title`, `table:desc`)
        if let Some(v) = t.alt_title.as_deref().filter(|v| !v.is_empty()) {
            let _ = write!(x, "<table:title>{}</table:title>", esc(v));
        }
        if let Some(v) = t.alt_descr.as_deref().filter(|v| !v.is_empty()) {
            let _ = write!(x, "<table:desc>{}</table:desc>", esc(v));
        }
        // The shares of the columns go only where the table is given as a percentage of the text.
        // With them LibreOffice lays the columns out a little differently from the widths (the
        // lines of f71d060c wrapped, and kiteihinagata from a docx got 39 pages instead of 37)
        let shares = ta.contains("style:rel-width");
        for w in &cols {
            let rel = (w / 25.4 * 1440.0).round().max(1.0) as u32;
            let attrs = if shares { format!(r#" style:rel-column-width="{rel}*""#) } else { String::new() };
            let cs = self.auto_style(
                "table-column",
                "Tc",
                None,
                "",
                &format!(r#"<style:table-column-properties style:column-width="{}"{attrs}/>"#, mm(*w)),
            );
            let _ = write!(x, r#"<table:table-column table:style-name="{cs}"/>"#);
        }
        // The grid position of every cell and the rows a merged cell spans
        let grid: Vec<Vec<usize>> = t
            .rows
            .iter()
            .map(|r| {
                let mut at = 0;
                r.iter()
                    .map(|c| {
                        let a = at;
                        at += span(c);
                        a
                    })
                    .collect()
            })
            .collect();
        let covers = |r: usize, col: usize| -> bool {
            t.rows[r].iter().zip(&grid[r]).any(|(c, &g)| c.v_merge == VMerge::Continue && g <= col && col < g + span(c))
        };
        // The formulas of a Writer table are kept only when every cell that held a value shows it
        // as a plain number: the file writes no number format, so a currency or a date written
        // as a value would show differently, and written as text it counts as 0 in a sum (the
        // total of currency cells in `incorrectsum` came out as 0)
        let keep_formulas = t.rows.iter().flatten().all(|c| {
            let text = typeset::paras_text(&c.paragraphs);
            !c.odf_valued || plain_float(text.trim()).is_some() || (c.odf_formula.is_some() && text.starts_with("** "))
        });
        for (ri, row) in t.rows.iter().enumerate() {
            let mut r = String::new();
            for (ci, c) in row.iter().enumerate() {
                let g = grid[ri][ci];
                let rows_spanned = if c.v_merge == VMerge::Start {
                    1 + (ri + 1..t.rows.len()).take_while(|&k| covers(k, g)).count()
                } else {
                    1
                };
                r.push_str(&self.cell(t, c, ri, g, rows_spanned, keep_formulas));
            }
            let used: usize = row.iter().map(span).sum();
            for _ in used..ncols {
                r.push_str(&self.empty_cell());
            }
            // The row
            let h = t.row_mm.get(ri).copied().unwrap_or(0.0);
            let exact = t.row_exact.get(ri).copied().unwrap_or(false);
            let keep = t.row_keep.get(ri).copied().unwrap_or(false);
            let mut ra = String::new();
            if h > 0.0 {
                if exact {
                    let _ = write!(ra, r#" style:row-height="{}" style:use-optimal-row-height="false""#, mm(h));
                } else {
                    let _ = write!(ra, r#" style:min-row-height="{}" style:use-optimal-row-height="false""#, mm(h));
                }
            }
            if keep {
                ra.push_str(r#" fo:keep-together="always""#);
            }
            let row_open = if ra.is_empty() {
                "<table:table-row>".to_string()
            } else {
                let rs = self.auto_style("table-row", "Tr", None, "", &format!("<style:table-row-properties{ra}/>"));
                format!(r#"<table:table-row table:style-name="{rs}">"#)
            };
            let head = t.header_row && ri == 0;
            if head {
                x.push_str("<table:table-header-rows>");
            }
            x.push_str(&row_open);
            x.push_str(&r);
            x.push_str("</table:table-row>");
            if head {
                x.push_str("</table:table-header-rows>");
            }
        }
        x.push_str("</table:table>");
        x
    }

    fn empty_cell(&mut self) -> String {
        r#"<table:table-cell office:value-type="string"><text:p/></table:table-cell>"#.to_string()
    }

    /// One cell and the covered cells that follow it
    fn cell(&mut self, t: &Table, c: &Cellbox, ri: usize, col: usize, rows_spanned: usize, keep_formulas: bool) -> String {
        let cols = span(c);
        if c.v_merge == VMerge::Continue {
            // Its lines are not drawn, but LibreOffice makes room for them between the rows
            let b = &c.borders;
            let stated = |on: Option<bool>, w: f32| if on == Some(true) { if w > 0.0 { w } else { 0.5 } } else { 0.0 };
            let [top, bottom] = c.covered_rules_pt.unwrap_or_else(|| {
                if self.doc.odf_source { [0.0; 2] } else { [stated(b.top, b.top_pt), stated(b.bottom, b.bottom_pt)] }
            });
            if top <= 0.0 && bottom <= 0.0 {
                return "<table:covered-table-cell/>".repeat(cols);
            }
            let line = |w: f32| if w > 0.0 { format!("{}pt solid #000000", trim(w, 2)) } else { "none".to_string() };
            let a = format!(r#" fo:border-top="{}" fo:border-bottom="{}""#, line(top), line(bottom));
            let style = self.auto_style("table-cell", "Tcl", None, "", &format!("<style:table-cell-properties{a}/>"));
            return format!(r#"<table:covered-table-cell table:style-name="{style}"/>{}"#, "<table:covered-table-cell/>".repeat(cols - 1));
        }
        let ncols = t.col_mm.len().max(col + cols);
        let last_row = ri + rows_spanned == t.rows.len();
        // The cell's style
        let mut a = String::new();
        let b = &c.borders;
        let tb = &t.borders;
        // (stated by the cell, else by the table: the outer edges, else the lines between)
        let sides: [(&str, Option<bool>, f32, u8, Option<[u8; 3]>, bool, usize); 4] = [
            ("top", b.top, b.top_pt, b.top_lines, b.top_rgb, if ri == 0 { tb.top } else { tb.inside_h }, if ri == 0 { 0 } else { 4 }),
            ("bottom", b.bottom, b.bottom_pt, b.bottom_lines, b.bottom_rgb, if last_row { tb.bottom } else { tb.inside_h }, if last_row { 2 } else { 4 }),
            ("left", b.left, b.left_pt, b.left_lines, b.left_rgb, if col == 0 { tb.left } else { tb.inside_v }, if col == 0 { 1 } else { 5 }),
            (
                "right",
                b.right,
                b.right_pt,
                b.right_lines,
                b.right_rgb,
                if col + cols >= ncols { tb.right } else { tb.inside_v },
                if col + cols >= ncols { 3 } else { 5 },
            ),
        ];
        for (side, own, w, lines, rgb, table_on, ti) in sides {
            let (on, w, lines, rgb) = match own {
                Some(on) => (on, w, lines, rgb),
                None => (table_on, tb.pt[ti], 1, tb.rgb[ti]),
            };
            // Only a cell that states a side, or a table that draws it, says it
            if own.is_none() && !table_on {
                continue;
            }
            if on {
                let [r, g, bl] = rgb.unwrap_or([0, 0, 0]);
                let w = if w > 0.0 { w } else { 0.5 };
                if lines >= 2 {
                    // A double line: `w` is the width of both lines and the gap, which are
                    // equal here (the model has no separate widths). ODF 1.3, 20.186 gives
                    // inner line, gap and outer line
                    let third = trim(w / 3.0, 3);
                    let _ = write!(a, r##" fo:border-{side}="{}pt double #{r:02x}{g:02x}{bl:02x}" style:border-line-width-{side}="{third}pt {third}pt {third}pt""##, trim(w, 2));
                } else {
                    // The pen the file stated says the gaps of the line, while the side is still
                    // of its width and colour
                    let pen = match own {
                        Some(_) => b.pens[match side { "top" => 0, "left" => 1, "bottom" => 2, _ => 3 }],
                        None => tb.pens[ti],
                    };
                    let kind = pen.filter(|p| (p.line_pt() - w).abs() < 0.2 && p.rgb() == rgb).map_or("solid", super::text::line_kind);
                    let _ = write!(a, r##" fo:border-{side}="{}pt {kind} #{r:02x}{g:02x}{bl:02x}""##, trim(w, 2));
                }
            } else {
                let _ = write!(a, r#" fo:border-{side}="none""#);
            }
        }
        // The diagonal lines (`style:diagonal-tl-br` from the top left to the bottom right,
        // `style:diagonal-bl-tr` from the bottom left to the top right), with the pen of the file
        // when it is still the line of the cell, else 0.5pt black
        for (side, name, on) in [(4usize, "tl-br", b.diag_down), (5, "bl-tr", b.diag_up)] {
            if !on {
                continue;
            }
            let pen = b.pen_to_write(side);
            let w = pen.map(|p| p.line_pt()).filter(|w| *w > 0.0).unwrap_or(0.5);
            let [r, g, bl] = pen.and_then(|p| p.rgb()).unwrap_or([0, 0, 0]);
            let _ = write!(a, r##" style:diagonal-{name}="{}pt solid #{r:02x}{g:02x}{bl:02x}""##, trim(w, 2));
        }
        if let Some(s) = &c.shade {
            let _ = write!(a, r#" fo:background-color="{}""#, hex(s));
        }
        // A cell that does not wrap its text (`w:noWrap`, 17.4.30)
        if c.no_wrap == Some(true) {
            a.push_str(r#" fo:wrap-option="no-wrap""#);
        }
        if c.valign_explicit || c.valign != book::VAlign::Top {
            let v = match c.valign {
                book::VAlign::Middle => "middle",
                book::VAlign::Bottom => "bottom",
                _ => "top",
            };
            let _ = write!(a, r#" style:vertical-align="{v}""#);
        }
        if let Some([top, right, bottom, left]) = c.mar_mm.or(t.cell_mar_mm) {
            let _ = write!(
                a,
                r#" fo:padding-top="{}" fo:padding-right="{}" fo:padding-bottom="{}" fo:padding-left="{}""#,
                mm(top),
                mm(right),
                mm(bottom),
                mm(left)
            );
        }
        let style = self.auto_style("table-cell", "Tcl", None, "", &format!("<style:table-cell-properties{a}/>"));
        let items = items_of_paras(&c.paragraphs);
        let body = self.items(items, "Standard");
        let body = if body.is_empty() { "<text:p/>".to_string() } else { body };
        // A formula cell of a Writer table keeps its formula; the value is the number its text
        // shows (what the formula gave), so a reader that does not work formulas out still sees it
        let formula = c.odf_formula.as_deref().filter(|f| !f.is_empty() && keep_formulas);
        let number = formula.and_then(|_| {
            let text = typeset::paras_text(&c.paragraphs);
            // Only a plain number (`1,278.5`, `-3`); a currency or a locale with other separators
            // is not read, and the cell then holds the text
            let t = text.trim();
            let (int, frac) = t.split_once('.').unwrap_or((t, ""));
            let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
            let int = int.strip_prefix('-').unwrap_or(int);
            let groups_ok = !int.contains(',') || (int.split(',').skip(1).all(|g| g.len() == 3 && digits(g)) && digits(int.split(',').next().unwrap_or("")));
            let int_plain: String = int.chars().filter(|c| *c != ',').collect();
            (groups_ok && digits(&int_plain) && (frac.is_empty() && !t.ends_with('.') || digits(frac)))
                .then(|| t.replace(',', "").parse::<f64>().ok())
                .flatten()
        });
        // In a table whose formulas are kept, a cell that shows a plain number is written as a
        // number, so that the formulas work on it (a string cell counts as 0 in a sum)
        let operand = if keep_formulas && formula.is_none() { plain_float(typeset::paras_text(&c.paragraphs).trim()) } else { None };
        let mut x = match number.or(operand) {
            Some(v) => format!(r#"<table:table-cell table:style-name="{style}" office:value-type="float" office:value="{v}""#),
            None => format!(r#"<table:table-cell table:style-name="{style}" office:value-type="string""#),
        };
        if let Some(f) = formula {
            let _ = write!(x, r#" table:formula="{}""#, esc(f));
        }
        if cols > 1 {
            let _ = write!(x, r#" table:number-columns-spanned="{cols}""#);
        }
        if rows_spanned > 1 {
            let _ = write!(x, r#" table:number-rows-spanned="{rows_spanned}""#);
        }
        let _ = write!(x, ">{body}</table:table-cell>");
        x.push_str(&"<table:covered-table-cell/>".repeat(cols - 1));
        x
    }
}

/// The number a text shows when writing the number gives the same text back (`12`, `-3.5`, not
/// `1,278` or `3.50`)
fn plain_float(t: &str) -> Option<f64> {
    let v: f64 = t.parse().ok()?;
    (v.is_finite() && format!("{v}") == t).then_some(v)
}
