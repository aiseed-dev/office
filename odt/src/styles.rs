//! The styles of an odt: the named styles of `styles.xml` and the automatic
//! ones of `content.xml`, the default styles, the list styles, the fonts and
//! the page layouts.
//!
//! A style is a set of properties in groups (`style:paragraph-properties`,
//! `style:text-properties`, …) and a parent. The effective properties of a
//! style are the family's default style, then the parents from the root
//! down, then the style itself: the later layer wins (ODF 1.3, 16.2 and the
//! way `SvXMLStylesContext` builds an item set). A percent font size is of
//! the parent's size.

use std::collections::BTreeMap;

use crate::xml::Node;

pub type Props = BTreeMap<String, String>;

/// A property group can hold elements besides its attributes (the theme colours of the graphic
/// properties, `loext:fill-complex-color`). They are held in the map as an entry named
/// `#child:` and the element name, whose value is the element as XML
pub const CHILD_PREFIX: &str = "#child:";

/// The indents of a paragraph as LibreOffice writes them in characters, and in a length
pub const CHAR_INDENTS: [(&str, &str); 3] =
    [("loext:margin-left", "fo:margin-left"), ("loext:margin-right", "fo:margin-right"), ("loext:text-indent", "fo:text-indent")];

/// A length in characters: how many, and whether they are East Asian (`ic`) or Western (`em`)
pub fn in_characters(v: &str) -> Option<(f32, bool)> {
    let v = v.trim();
    let (n, asian) = v.strip_suffix("ic").map(|n| (n, true)).or_else(|| v.strip_suffix("em").map(|n| (n, false)))?;
    n.parse().ok().map(|n| (n, asian))
}

/// The property groups an element name opens
fn group_of(name: &str) -> Option<&'static str> {
    Some(match name {
        "style:paragraph-properties" => "para",
        "style:text-properties" => "text",
        "style:table-properties" => "table",
        "style:table-column-properties" => "col",
        "style:table-row-properties" => "row",
        "style:table-cell-properties" => "cell",
        "style:section-properties" => "section",
        "style:graphic-properties" => "graphic",
        "style:list-level-properties" => "listlevel",
        _ => return None,
    })
}

#[derive(Debug, Clone, Default)]
pub struct Style {
    pub family: String,
    pub name: String,
    pub parent: Option<String>,
    /// `style:next-style-name`
    pub next: Option<String>,
    /// `style:master-page-name`: a paragraph or table of this style starts
    /// a page of that master page
    pub master_page: Option<String>,
    pub list_style: Option<String>,
    /// `style:data-style-name`: the number style of a cell
    pub data_style: Option<String>,
    /// `style:default-outline-level` of a paragraph style
    pub outline: Option<u8>,
    pub groups: BTreeMap<&'static str, Props>,
    /// `style:tab-stops` of the paragraph properties
    pub tabs: Option<Node>,
    /// An automatic style (from `office:automatic-styles`): the named style of a paragraph is
    /// the nearest one up the chain that is not
    pub auto: bool,
    /// LibreOffice's own built-in definition (`pool.rs`), not one the file gives
    pub builtin: bool,
}

/// One level of a list style
#[derive(Debug, Clone, Default)]
pub struct ListLevel {
    pub level: usize,
    /// `bullet`, `number` or `image`
    pub kind: String,
    pub attrs: Props,
    pub props: Props,
    pub text: Props,
}

#[derive(Debug, Clone, Default)]
pub struct PageLayout {
    pub props: Props,
    pub header: Props,
    pub footer: Props,
}

#[derive(Debug, Clone, Default)]
pub struct MasterPage {
    pub name: String,
    pub layout: String,
    pub header: Option<Node>,
    pub footer: Option<Node>,
    /// `style:header-first` and `style:footer-first`: the first page's own
    pub header_first: Option<Node>,
    pub footer_first: Option<Node>,
    /// `style:header-left` and `style:footer-left`: the left (even) pages' own parts.
    /// `style:display="false"` on one means the left pages show nothing there
    pub header_left: Option<Node>,
    pub footer_left: Option<Node>,
}

#[derive(Debug, Default)]
pub struct Styles {
    /// The levels of `text:outline-style` (the numbering of the headings), and its name
    pub outline: Vec<ListLevel>,
    pub outline_name: String,
    styles: BTreeMap<(String, String), Style>,
    defaults: BTreeMap<String, Style>,
    pub lists: BTreeMap<String, Vec<ListLevel>>,
    /// `style:font-name` → the family it stands for
    pub faces: BTreeMap<String, String>,
    /// `style:font-name` → the family type and the pitch the declaration gives
    pub face_kinds: BTreeMap<String, (String, String)>,
    pub layouts: BTreeMap<String, PageLayout>,
    /// `style:layout-grid-standard-mode` of the default page layout: the only place LibreOffice
    /// takes it from
    pub grid_standard: bool,
    pub masters: Vec<MasterPage>,
    /// `number:date-style` and `number:time-style` by name
    pub data: BTreeMap<String, Node>,
    /// The elements of the built-in styles (`pool.rs`), by family and name
    pub pool_nodes: BTreeMap<(String, String), Node>,
    /// The named styles of the file (`office:styles`) in its order: family and name. The
    /// built-in definitions of `pool.rs` are not among them
    pub named_order: Vec<(String, String)>,
    /// The elements of the named styles of the file, by family and name, and the named list
    /// styles (family `list`)
    pub nodes: BTreeMap<(String, String), Node>,
    /// The text being read is that of a shape or a text box of a drawing, whose paragraphs do not
    /// stand on Standard when their style names no parent
    pub shape_text: std::cell::Cell<bool>,
}

impl Styles {
    /// Add the styles found under `root` (a parsed `styles.xml` or
    /// `content.xml`)
    pub fn add(&mut self, root: &Node) {
        self.add_from(root, false);
    }

    /// LibreOffice's built-in styles (`pool.rs`)
    pub fn add_builtin(&mut self, root: &Node) {
        self.add_from(root, true);
    }

    fn add_from(&mut self, root: &Node, builtin: bool) {
        let Some(top) = root.nodes().next() else { return };
        if let Some(d) = top.child("office:font-face-decls") {
            for f in d.nodes().filter(|n| n.name == "style:font-face") {
                if let (Some(n), Some(fam)) = (f.attr("style:name"), f.attr("svg:font-family")) {
                    self.faces.insert(n.to_string(), unquote(fam));
                    self.face_kinds.insert(
                        n.to_string(),
                        (f.attr("style:font-family-generic").unwrap_or_default().to_string(), f.attr("style:font-pitch").unwrap_or_default().to_string()),
                    );
                }
            }
        }
        for part in ["office:styles", "office:automatic-styles"] {
            let Some(sec) = top.child(part) else { continue };
            for n in sec.nodes() {
                match n.name.as_str() {
                    "style:style" => {
                        let mut s = read_style(n);
                        s.auto = part == "office:automatic-styles";
                        s.builtin = builtin;
                        if let Some(t) = s.groups.get_mut("text") {
                            self.name_faces(t);
                        }
                        if !s.auto && !builtin {
                            let key = (s.family.clone(), s.name.clone());
                            if !self.nodes.contains_key(&key) {
                                self.named_order.push(key.clone());
                            }
                            self.nodes.insert(key, n.clone());
                        }
                        if builtin {
                            self.pool_nodes.insert((s.family.clone(), s.name.clone()), n.clone());
                        }
                        self.styles.insert((s.family.clone(), s.name.clone()), s);
                    }
                    "text:outline-style" if part == "office:styles" && !builtin => {
                        self.outline = read_list(n);
                        self.outline_name = n.attr("style:name").unwrap_or("Outline").to_string();
                        if let Some(name) = n.attr("style:name") {
                            let key = ("list".to_string(), name.to_string());
                            if !self.nodes.contains_key(&key) {
                                self.named_order.push(key.clone());
                            }
                            self.nodes.insert(key, n.clone());
                        }
                    }
                    "style:default-style" => {
                        let mut s = read_style(n);
                        if let Some(t) = s.groups.get_mut("text") {
                            self.name_faces(t);
                        }
                        self.defaults.insert(s.family.clone(), s);
                    }
                    "text:list-style" => {
                        if let Some(name) = n.attr("style:name") {
                            self.lists.insert(name.to_string(), read_list(n));
                            if part == "office:styles" && !builtin {
                                let key = ("list".to_string(), name.to_string());
                                if !self.nodes.contains_key(&key) {
                                    self.named_order.push(key.clone());
                                }
                                self.nodes.insert(key, n.clone());
                            }
                        }
                    }
                    "number:date-style" | "number:time-style" | "number:number-style" | "number:percentage-style" | "number:currency-style" => {
                        if let Some(name) = n.attr("style:name") {
                            self.data.insert(name.to_string(), n.clone());
                        }
                    }
                    "style:default-page-layout" => {
                        let props = n.child("style:page-layout-properties");
                        self.grid_standard = props.and_then(|p| p.attr("style:layout-grid-standard-mode")) == Some("true");
                    }
                    "style:page-layout" => {
                        if let Some(name) = n.attr("style:name") {
                            self.layouts.insert(name.to_string(), read_layout(n));
                        }
                    }
                    _ => {}
                }
            }
        }
        if let Some(ms) = top.child("office:master-styles") {
            for m in ms.nodes().filter(|n| n.name == "style:master-page") {
                self.masters.push(MasterPage {
                    name: m.attr("style:name").unwrap_or_default().to_string(),
                    layout: m.attr("style:page-layout-name").unwrap_or_default().to_string(),
                    header: m.child("style:header").cloned(),
                    footer: m.child("style:footer").cloned(),
                    // (LibreOffice before 7.? wrote the first page's own header as `loext:header-first`)
                    header_first: m.child("style:header-first").or_else(|| m.child("loext:header-first")).filter(|h| h.attr("style:display") != Some("false")).cloned(),
                    footer_first: m.child("style:footer-first").or_else(|| m.child("loext:footer-first")).filter(|h| h.attr("style:display") != Some("false")).cloned(),
                    header_left: m.child("style:header-left").cloned(),
                    footer_left: m.child("style:footer-left").cloned(),
                });
            }
        }
    }

    pub fn style(&self, family: &str, name: &str) -> Option<&Style> {
        self.styles.get(&(family.to_string(), name.to_string()))
    }

    /// The chain from the root parent down to the style itself, behind the
    /// family's default style
    fn chain(&self, family: &str, name: &str) -> Vec<&Style> {
        let mut up: Vec<&Style> = Vec::new();
        let mut at = Some(name.to_string());
        while let Some(n) = at {
            let Some(s) = self.style(family, &n) else { break };
            if up.len() > 24 || up.iter().any(|p| p.name == s.name) {
                break;
            }
            at = s.parent.clone();
            up.push(s);
        }
        // A paragraph whose automatic style has no named parent (or names no style) stands on
        // "Standard", as in LibreOffice (checked with LibreOffice 25.2: the margins and the size of
        // Standard reach such a paragraph and one with no style at all)
        if family == "paragraph" && !self.shape_text.get() && up.last().is_none_or(|s| s.auto) {
            if let Some(std) = self.style(family, "Standard").filter(|s| !s.builtin && !s.auto) {
                let mut out = self.chain(family, &std.name);
                out.extend(up.into_iter().rev());
                return out;
            }
        }
        let mut out: Vec<&Style> = self.defaults.get(family).into_iter().collect();
        out.extend(up.into_iter().rev());
        out
    }

    /// The named style behind a style: itself, or the nearest parent that is not an automatic
    /// style (LibreOffice compares paragraphs by this one, not by their own automatic style)
    pub fn named(&self, family: &str, name: &str) -> String {
        let mut at = name.to_string();
        for _ in 0..24 {
            match self.style(family, &at) {
                Some(s) if s.auto => match &s.parent {
                    Some(p) => at = p.clone(),
                    None => break,
                },
                _ => break,
            }
        }
        at
    }

    /// Whether the style itself, or the named style an automatic style stands on, gives `key` in
    /// `group` (the parents further up do not count)
    pub fn says(&self, family: &str, name: &str, group: &str, key: &str) -> bool {
        let has = |s: &Style| s.groups.get(group).is_some_and(|g| g.contains_key(key));
        match self.style(family, name) {
            Some(s) if has(s) => true,
            Some(s) if s.auto => s.parent.as_deref().and_then(|p| self.style(family, p)).is_some_and(has),
            _ => false,
        }
    }

    /// The effective properties of a group of a style
    pub fn props(&self, family: &str, name: &str, group: &str) -> Props {
        self.props_of(self.chain(family, name), group, false)
    }

    /// The same without what the default style of the family gives: what the named styles and
    /// the style itself say (a shape that is written again leaves the default style to the file)
    pub fn props_without_default(&self, family: &str, name: &str, group: &str) -> Props {
        let mut chain = self.chain(family, name);
        if let Some(d) = self.defaults.get(family) {
            if chain.first().is_some_and(|f| std::ptr::eq(*f, d)) {
                chain.remove(0);
            }
        }
        self.props_of(chain, group, true)
    }

    /// `own`: the properties of a shape that is written again. The place of a shape, how the text
    /// goes round it and its spacing are left out when a named style gave them: LibreOffice does
    /// not apply them to a shape that inherits them from a frame style, and does when the shape
    /// states them itself
    fn props_of(&self, chain: Vec<&Style>, group: &str, own: bool) -> Props {
        let mut out = Props::new();
        for s in chain {
            let Some(g) = s.groups.get(group) else { continue };
            // A shorthand (`fo:padding`, `fo:border`) in this style sets all four sides, over the
            // sides a parent style gave one by one (the default graphic style gives a text frame
            // `fo:padding-left` and the like, and the frame style's `fo:padding="0cm"` has to win)
            for short in ["fo:padding", "fo:border"] {
                if g.contains_key(short) {
                    for side in ["top", "bottom", "left", "right"] {
                        let long = format!("{short}-{side}");
                        if !g.contains_key(&long) {
                            out.remove(&long);
                        }
                    }
                }
            }
            // The line height is one item of LibreOffice's (proportional, at least or fixed): the
            // nearer style that states it replaces the farther one's, whichever way it states it
            if group == "para" {
                if g.contains_key("fo:line-height") {
                    out.remove("style:line-height-at-least");
                }
                if g.contains_key("style:line-height-at-least") {
                    out.remove("fo:line-height");
                }
            }
            // The automatic colour (`style:use-window-font-color`) and a stated colour are one
            // item of LibreOffice's: the nearer style that states either replaces the farther
            // one's. In one style the automatic colour wins (LibreOffice 25.2.3.2, a paragraph
            // style over a red parent: automatic gives black, a colour gives that colour, both
            // in one style give black)
            if group == "text" {
                if g.get("style:use-window-font-color").is_some_and(|v| v == "true") {
                    out.remove("fo:color");
                } else if g.contains_key("fo:color") {
                    out.remove("style:use-window-font-color");
                }
            }
            for (k, v) in g {
                if group == "text" && k == "fo:color" && g.get("style:use-window-font-color").is_some_and(|v| v == "true") {
                    continue;
                }
                if own && !s.auto && (k.starts_with("fo:margin") || k.starts_with("style:wrap") || k.starts_with("style:number-wrapped") || k.starts_with("style:horizontal-") || k.starts_with("style:vertical-")) {
                    continue;
                }
                let v = if group == "text" && is_size(k) { relative_size(v, out.get(k)) } else { v.clone() };
                out.insert(k.clone(), v);
            }
        }
        out
    }

    /// The built-in styles of LibreOffice (`pool.rs`) to put into a file that uses the ones in
    /// `used`, parents first: the styles they are built on and the ones that follow them are
    /// with them. A style the file defines itself is not among them
    pub fn pool_order(&self, used: &std::collections::BTreeSet<String>) -> Vec<String> {
        let mut order: Vec<String> = Vec::new();
        let mut todo: Vec<String> = used.iter().cloned().collect();
        let mut seen = std::collections::BTreeSet::new();
        while let Some(name) = todo.pop() {
            if !seen.insert(name.clone()) {
                continue;
            }
            let mut chain: Vec<String> = Vec::new();
            let mut at = Some(name.clone());
            while let Some(n) = at {
                let Some(st) = self.style("paragraph", &n).filter(|st| st.builtin) else { break };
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
                if !order.contains(&n) {
                    order.push(n);
                }
            }
        }
        order
    }

    /// The properties a style states itself (the parents and the default style are not
    /// included), with a percent font size worked out against what its parents give
    pub fn own_props(&self, family: &str, name: &str, group: &str) -> Props {
        let Some(own) = self.style(family, name).and_then(|s| s.groups.get(group)) else { return Props::new() };
        let eff = self.props(family, name, group);
        own.keys().filter_map(|k| eff.get(k).map(|v| (k.clone(), v.clone()))).collect()
    }

    /// The properties of the family's default style (`style:default-style`)
    pub fn default_props(&self, family: &str, group: &str) -> Props {
        let mut out = Props::new();
        if let Some(g) = self.defaults.get(family).and_then(|s| s.groups.get(group)) {
            for (k, v) in g {
                out.insert(k.clone(), v.clone());
            }
        }
        out
    }

    /// The effective tab stops: the nearest style that has any
    pub fn tabs(&self, family: &str, name: &str) -> Option<&Node> {
        self.chain(family, name).into_iter().rev().find_map(|s| s.tabs.as_ref())
    }

    /// The first style up the chain, itself included, for which `f` finds a value
    pub fn find<T>(&self, family: &str, name: &str, f: impl Fn(&Style) -> Option<T>) -> Option<T> {
        self.chain(family, name).into_iter().rev().find_map(f)
    }

    /// A face given by its family (`fo:font-family`) instead of by a declaration (`style:font-name`)
    /// gets the name of a declaration, so that it stands over a face that a farther style names.
    /// LibreOffice writes the family where the text of a paragraph has a face of its own that is
    /// not declared (146 of 255 files measured, 2026-12-26)
    fn name_faces(&mut self, t: &mut Props) {
        for (name, family, generic, pitch) in [
            ("style:font-name", "fo:font-family", "style:font-family-generic", "style:font-pitch"),
            ("style:font-name-asian", "style:font-family-asian", "style:font-family-generic-asian", "style:font-pitch-asian"),
        ] {
            let Some(fam) = t.get(family).map(|f| unquote(f)).filter(|f| !f.is_empty() && !t.contains_key(name)) else { continue };
            // (a declaration of that name may stand for another family)
            let key = if self.faces.get(&fam).is_none_or(|f| *f == fam) { fam.clone() } else { format!("{fam}\u{1}") };
            let of = |k: &str| t.get(k).cloned().unwrap_or_default();
            self.face_kinds.entry(key.clone()).or_insert_with(|| (of(generic), of(pitch)));
            self.faces.entry(key.clone()).or_insert(fam);
            t.insert(name.to_string(), key);
        }
    }

    pub fn font_family(&self, face: &str) -> String {
        self.faces.get(face).cloned().unwrap_or_else(|| face.to_string())
    }
}

fn is_size(k: &str) -> bool {
    matches!(k, "fo:font-size" | "style:font-size-asian" | "style:font-size-complex")
}

/// `150%` of the size above it, or the value itself
fn relative_size(v: &str, base: Option<&String>) -> String {
    if let (Some(p), Some(b)) = (v.strip_suffix('%'), base.and_then(|b| len_pt(b))) {
        if let Ok(p) = p.trim().parse::<f32>() {
            return format!("{}pt", b * p / 100.0);
        }
    }
    v.to_string()
}

fn unquote(s: &str) -> String {
    s.trim().trim_matches('\'').trim_matches('"').to_string()
}

fn read_style(n: &Node) -> Style {
    let mut s = Style {
        family: n.attr("style:family").unwrap_or_default().to_string(),
        name: n.attr("style:name").unwrap_or_default().to_string(),
        parent: n.attr("style:parent-style-name").map(str::to_string),
        master_page: n.attr("style:master-page-name").filter(|m| !m.is_empty()).map(str::to_string),
        list_style: n.attr("style:list-style-name").map(str::to_string),
        data_style: n.attr("style:data-style-name").map(str::to_string),
        outline: n.attr("style:default-outline-level").and_then(|v| v.parse().ok()),
        next: n.attr("style:next-style-name").map(str::to_string),
        ..Default::default()
    };
    for c in n.nodes() {
        if let Some(g) = group_of(&c.name) {
            let e = s.groups.entry(g).or_default();
            for (k, v) in &c.attrs {
                e.insert(k.clone(), v.clone());
                // An indent in characters (`loext:margin-left="4ic"`, LibreOffice 26.2) is the same
                // item as the one in a length: the one that is written last counts (MEASURED on
                // LibreOffice 26.8.3.1, 2026-12-26)
                if let Some((_, fo)) = CHAR_INDENTS.iter().find(|(x, _)| x == k).filter(|_| g == "para" && in_characters(v).is_some()) {
                    e.remove(k);
                    e.insert((*fo).to_string(), v.clone());
                }
            }
            if g == "graphic" {
                for k in c.nodes().filter(|k| k.name.starts_with("loext:") && k.name.ends_with("-complex-color")) {
                    e.insert(format!("{CHILD_PREFIX}{}", k.name), k.to_xml());
                }
            }
            if g == "para" {
                if let Some(t) = c.child("style:tab-stops") {
                    s.tabs = Some(t.clone());
                }
                // The drop cap is an element of its own; its attributes go with the properties
                // so that they reach the paragraph through the styles it stands on
                if let Some(d) = c.child("style:drop-cap") {
                    for k in ["style:lines", "style:length", "style:distance", "style:style-name"] {
                        if let Some(v) = d.attr(k) {
                            e.insert(format!("style:drop-cap-{}", &k[6..]), v.to_string());
                        }
                    }
                }
            }
            // The columns of a section
            if g == "section" {
                for (k, v) in columns_of(c) {
                    e.insert(k, v);
                }
            }
        }
    }
    s
}

fn read_list(n: &Node) -> Vec<ListLevel> {
    let mut out = Vec::new();
    for l in n.nodes() {
        let kind = match l.name.as_str() {
            "text:list-level-style-number" | "text:outline-level-style" => "number",
            "text:list-level-style-bullet" => "bullet",
            "text:list-level-style-image" => "image",
            _ => continue,
        };
        let mut lv = ListLevel {
            level: l.attr("text:level").and_then(|v| v.parse().ok()).unwrap_or(1),
            kind: kind.into(),
            attrs: l.attrs.iter().cloned().collect(),
            ..Default::default()
        };
        if let Some(p) = l.child("style:list-level-properties") {
            lv.props = p.attrs.iter().cloned().collect();
            // The label alignment mode keeps the indents in a child
            if let Some(a) = p.child("style:list-level-label-alignment") {
                for (k, v) in &a.attrs {
                    lv.props.insert(k.clone(), v.clone());
                }
            }
        }
        if let Some(t) = l.child("style:text-properties") {
            lv.text = t.attrs.iter().cloned().collect();
        }
        out.push(lv);
    }
    out
}

fn read_layout(n: &Node) -> PageLayout {
    let mut l = PageLayout::default();
    for c in n.nodes() {
        match c.name.as_str() {
            "style:page-layout-properties" => {
                l.props = c.attrs.iter().cloned().collect();
                l.props.extend(columns_of(c));
            }
            "style:header-style" | "style:footer-style" => {
                if let Some(p) = c.child("style:header-footer-properties") {
                    let m: Props = p.attrs.iter().cloned().collect();
                    if c.name == "style:header-style" {
                        l.header = m;
                    } else {
                        l.footer = m;
                    }
                }
            }
            _ => {}
        }
    }
    l
}

/// A length in points: `12pt`, `0.5cm`, `1in`, `3mm`, `10px`
pub fn len_pt(s: &str) -> Option<f32> {
    len_mm(s).map(|mm| mm * 72.0 / 25.4)
}

/// A length in millimetres
pub fn len_mm(s: &str) -> Option<f32> {
    let s = s.trim();
    let end = s.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+')).unwrap_or(s.len());
    let v: f32 = s[..end].parse().ok()?;
    Some(match s[end..].trim() {
        "mm" => v,
        "cm" => v * 10.0,
        "in" => v * 25.4,
        "pt" => v * 25.4 / 72.0,
        "pc" => v * 25.4 / 6.0,
        "px" => v * 25.4 / 96.0,
        "" => v * 25.4 / 72.0,
        _ => return None,
    })
}

pub fn len_twips(s: &str) -> Option<i32> {
    len_pt(s).map(|pt| (pt * 20.0).round() as i32)
}

/// A length of a paragraph in points, as LibreOffice holds it: a whole number of twentieths
/// (MEASURED on 26.8.3.1, 2026-12-26: lines of 0.422cm, 11.962pt, stand 11.95pt apart)
pub fn twips_pt(s: &str) -> Option<f32> {
    len_twips(s).map(|t| t as f32 / 20.0)
}

/// The columns a properties element has (`style:columns`): their number as
/// `officework:columns`, whether they are all as wide as the first as
/// `officework:columns-equal`, and the gap as `officework:column-gap`
fn columns_of(props: &Node) -> Vec<(String, String)> {
    let Some(cols) = props.child("style:columns") else { return Vec::new() };
    let n = cols.attr("fo:column-count").unwrap_or("1").to_string();
    let widths: Vec<&str> = cols.nodes().filter(|c| c.name == "style:column").filter_map(|c| c.attr("style:rel-width")).collect();
    let equal = widths.windows(2).all(|w| w[0] == w[1]);
    let mut v = vec![("officework:columns".to_string(), n), ("officework:columns-equal".to_string(), equal.to_string())];
    if let Some(g) = cols.attr("fo:column-gap") {
        v.push(("officework:column-gap".to_string(), g.to_string()));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_become_millimetres_points_and_twips() {
        assert_eq!(len_mm("2.5cm"), Some(25.0));
        assert!((len_pt("1in").unwrap() - 72.0).abs() < 0.001);
        assert_eq!(len_twips("12pt"), Some(240));
        assert_eq!(len_twips("-0.5cm"), Some(-283));
        assert_eq!(len_mm("x"), None);
    }

    #[test]
    fn a_style_takes_its_parents_and_the_default_and_a_percent_size_is_of_the_parent() {
        let mut st = Styles::default();
        st.add(&crate::xml::parse(
            r##"<office:document-styles>
<office:styles>
<style:default-style style:family="paragraph"><style:text-properties fo:font-size="10pt" fo:color="#111111"/></style:default-style>
<style:style style:name="A" style:family="paragraph"><style:text-properties fo:font-size="20pt"/></style:style>
<style:style style:name="B" style:family="paragraph" style:parent-style-name="A"><style:text-properties fo:font-size="50%" fo:font-weight="bold"/></style:style>
</office:styles></office:document-styles>"##,
        ));
        let p = st.props("paragraph", "B", "text");
        assert_eq!(p.get("fo:font-size").map(String::as_str), Some("10pt"));
        assert_eq!(p.get("fo:color").map(String::as_str), Some("#111111"));
        assert_eq!(p.get("fo:font-weight").map(String::as_str), Some("bold"));
    }
}
