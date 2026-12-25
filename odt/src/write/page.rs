//! The page: `style:page-layout` with its header and footer styles, and the
//! master page with the header and footer text (ODF 1.3, 16.5 and 16.9).
//!
//! The reader works the margins out like this: the page margin of the layout
//! is the distance from the paper's edge to the header, and the body starts
//! under the header's height (`fo:min-height`; the space below the header is part of
//! that height, not on top of it). The model holds the second (`top_mm`) and the
//! first (`header_mm`), so the writer writes the difference as the height, and the
//! space under the header text that the model keeps (`header_gap_mm`) as the space.

use std::fmt::Write as _;

use typeset::{HeadFoot, PageSetup};

use super::block::{items_of_blocks, items_of_paras};
use super::{hex, mm, W};

fn is_empty(h: &HeadFoot) -> bool {
    h.paragraphs.is_empty() && h.blocks.is_empty()
}

/// One section: the blocks `start..end`, the page and the header and footer they have
pub(super) struct Sec {
    pub name: String,
    pub start: usize,
    pub end: usize,
    pub page: PageSetup,
    pub header: HeadFoot,
    pub footer: HeadFoot,
    pub first_header: Option<HeadFoot>,
    pub first_footer: Option<HeadFoot>,
    pub title_pg: bool,
    pub even_odd: bool,
    pub even_header: Option<HeadFoot>,
    pub even_footer: Option<HeadFoot>,
    /// The number of the first page of the section
    pub number: Option<i32>,
}

/// Whether block `i` is the empty paragraph that the reader puts after a table to end a section
/// (`odt::page_setup`): the file has no such paragraph, the table is directly followed by the
/// paragraph or table that starts the next master page. It is not written, so that the file keeps
/// the blocks it had
pub(super) fn is_section_stub(doc: &typeset::Document, i: usize) -> bool {
    let Some(typeset::Block::Para(p)) = doc.blocks.get(i) else { return false };
    doc.odf_source
        && i > 0
        && matches!(doc.blocks[i - 1], typeset::Block::Table(_))
        && p.sect.as_ref().is_some_and(|s| s.raw.is_empty())
        && p.line_pt == Some((1.0, true))
        && p.runs.len() == 1
        && p.runs[0].text.is_empty()
        && p.runs[0].size_pt == Some(1.0)
}

/// The sections of the body, in order. A paragraph that ends a section
/// (`Paragraph::sect`) has the page and, in `Document::sect_hf`, the header and
/// footer of the section; the last section is the document's own. A section
/// that has no header and footer of its own takes the document's
pub(super) fn sections(doc: &typeset::Document) -> Vec<Sec> {
    let ends: Vec<usize> = doc
        .blocks
        .iter()
        .enumerate()
        .filter(|(i, b)| matches!(b, typeset::Block::Para(p) if p.sect.is_some()) && i + 1 < doc.blocks.len())
        .map(|(i, _)| i)
        .collect();
    let mut out = Vec::new();
    let mut start = 0usize;
    // A section that the next one goes on from in the same page (`continuous`) has no master
    // page of its own: ODF starts a page with every master page. The first section of such a
    // group gives the page and the header and footer
    let mut group: Option<usize> = None;
    for &e in &ends {
        let Some(typeset::Block::Para(p)) = doc.blocks.get(e) else { continue };
        let sb = p.sect.as_ref().expect("a section break");
        let first = *group.get_or_insert(e);
        if sb.continuous {
            continue;
        }
        group = None;
        let Some(typeset::Block::Para(pf)) = doc.blocks.get(first) else { continue };
        let page = pf.sect.as_ref().map_or(sb.page, |s| s.page);
        let hf = doc.sect_hf_of(first);
        out.push(Sec {
            name: if out.is_empty() { "Standard".into() } else { format!("Converted{}", out.len()) },
            start,
            end: e + 1,
            page,
            header: hf.map_or_else(|| doc.header.clone(), |h| h.header.clone()),
            footer: hf.map_or_else(|| doc.footer.clone(), |h| h.footer.clone()),
            first_header: hf.map_or_else(|| doc.first_header.clone(), |h| h.first_header.clone()),
            first_footer: hf.map_or_else(|| doc.first_footer.clone(), |h| h.first_footer.clone()),
            title_pg: hf.map_or(doc.title_pg, |h| h.title_pg),
            even_odd: hf.map_or(doc.even_odd, |h| h.even_odd),
            even_header: hf.map_or_else(|| doc.even_header.clone(), |h| h.even_header.clone()),
            even_footer: hf.map_or_else(|| doc.even_footer.clone(), |h| h.even_footer.clone()),
            number: hf.and_then(|h| h.page_start),
        });
        start = e + 1;
    }
    // The last section has the page of the document (also when it goes on from sections that
    // are continuous: the page of the document is what the file has always been written with)
    out.push(Sec {
        name: if out.is_empty() { "Standard".into() } else { format!("Converted{}", out.len()) },
        start,
        end: doc.blocks.len(),
        page: doc.page.unwrap_or_default(),
        header: doc.header.clone(),
        footer: doc.footer.clone(),
        first_header: doc.first_header.clone(),
        first_footer: doc.first_footer.clone(),
        title_pg: doc.title_pg,
        even_odd: doc.even_odd,
        even_header: doc.even_header.clone(),
        even_footer: doc.even_footer.clone(),
        number: doc.page_start,
    });
    out
}

impl W<'_> {
    /// The master pages, after writing the page layouts to the automatic styles
    /// of `styles.xml`. The headers and the footers are written here
    pub(super) fn page_styles(&mut self) -> String {
        let doc = self.doc;
        self.in_styles = true;
        let mut all = String::new();
        for sec in sections(doc) {
            let hdr = !is_empty(&sec.header);
            let ftr = !is_empty(&sec.footer);
            let first_h = sec.title_pg.then(|| sec.first_header.clone().unwrap_or_default());
            let first_f = sec.title_pg.then(|| sec.first_footer.clone().unwrap_or_default());
            let even_h = sec.even_odd.then(|| sec.even_header.clone().unwrap_or_default());
            let even_f = sec.even_odd.then(|| sec.even_footer.clone().unwrap_or_default());
            let has_h = hdr || first_h.as_ref().is_some_and(|h| !is_empty(h)) || even_h.as_ref().is_some_and(|h| !is_empty(h));
            let has_f = ftr || first_f.as_ref().is_some_and(|h| !is_empty(h)) || even_f.as_ref().is_some_and(|h| !is_empty(h));

            // The page layout
            let layout = self.page_layout(&sec.page, has_h, has_f);

            let mut m = format!(r#"<style:master-page style:name="{}" style:page-layout-name="{layout}">"#, sec.name);
            if has_h {
                m.push_str(&self.hf("style:header", &sec.header));
                if let Some(h) = &even_h {
                    m.push_str(&self.hf("style:header-left", h));
                }
                if let Some(h) = &first_h {
                    m.push_str(&self.hf("style:header-first", h));
                }
            }
            if has_f {
                m.push_str(&self.hf("style:footer", &sec.footer));
                if let Some(f) = &even_f {
                    m.push_str(&self.hf("style:footer-left", f));
                }
                if let Some(f) = &first_f {
                    m.push_str(&self.hf("style:footer-first", f));
                }
            }
            m.push_str("</style:master-page>");
            all.push_str(&m);
        }
        self.in_styles = false;
        all
    }

    fn hf(&mut self, tag: &str, h: &HeadFoot) -> String {
        let items = if !h.blocks.is_empty() { items_of_blocks(&h.blocks) } else { items_of_paras(&h.paragraphs) };
        let body = self.items(items, "Header");
        // (`anchors` lists the drawings of the paragraphs, which are written with them)
        let mut paras: Vec<&typeset::Paragraph> = h.paragraphs.iter().collect();
        for b in &h.blocks {
            match b {
                typeset::Block::Para(p) => paras.push(p),
                typeset::Block::Table(t) => paras.extend(t.all_paragraphs()),
            }
        }
        if h.anchors.iter().any(|a| !paras.iter().any(|p| p.anchors.contains(a))) {
            self.note("ヘッダー・フッターの図形(odt に書けない。保存で失われる)");
        }
        format!("<{tag}>{body}</{tag}>")
    }

    fn page_layout(&mut self, pg: &PageSetup, has_h: bool, has_f: bool) -> String {
        let doc = self.doc;
        let mut a = String::new();
        let _ = write!(a, r#" fo:page-width="{}" fo:page-height="{}""#, mm(pg.w_mm), mm(pg.h_mm));
        let _ = write!(a, r#" style:num-format="{}""#, super::note_format(pg.page_fmt));
        let _ = write!(a, r#" style:print-orientation="{}""#, if pg.w_mm > pg.h_mm { "landscape" } else { "portrait" });
        // The reader takes the margin of the layout for the position of the header
        let top = if has_h { pg.header_mm } else { pg.top_mm };
        let bottom = if has_f { pg.footer_mm } else { pg.bottom_mm };
        let _ = write!(
            a,
            r#" fo:margin-top="{}" fo:margin-bottom="{}" fo:margin-left="{}" fo:margin-right="{}""#,
            mm(top),
            mm(bottom),
            mm(pg.left_mm),
            mm(pg.right_mm)
        );
        if let Some(c) = &doc.page_color {
            let _ = write!(a, r#" fo:background-color="{}""#, hex(c));
        }
        let _ = write!(a, r#" style:writing-mode="{}""#, if doc.vertical { "tb-rl" } else { "lr-tb" });
        a.push_str(r#" style:footnote-max-height="0mm""#);
        if pg.line_pitch_pt > 0.0 {
            // The East Asian size of the style "Standard", which the space of a character is over
            let size = doc
                .style_chain("Standard")
                .and_then(|(l, _)| l.size_asian_pt.or(l.size_pt))
                .or_else(|| doc.style_pt(None))
                .unwrap_or(doc.base_pt());
            // As LibreOffice writes the grid of a docx: no ruby height, and the characters are
            // widened, not set in the middle of cells (`snap-to` false)
            let _ = write!(
                a,
                r#" style:layout-grid-mode="{}" style:layout-grid-lines="{}" style:layout-grid-base-height="{}" style:layout-grid-ruby-height="0mm" style:layout-grid-base-width="{}" style:layout-grid-snap-to="{}" style:layout-grid-print="false" style:layout-grid-display="false""#,
                if pg.char_grid { "both" } else { "line" },
                (((pg.h_mm - pg.top_mm - pg.bottom_mm) * 72.0 / 25.4 / pg.line_pitch_pt).floor() as i32).max(1),
                super::pt(pg.line_pitch_pt),
                super::pt((size + pg.char_space_pt).max(1.0)),
                !pg.char_grid,
            );
        }
        let mut inner = String::new();
        if pg.cols() > 1 {
            let _ = write!(inner, r#"<style:columns fo:column-count="{}" fo:column-gap="{}"/>"#, pg.cols(), mm(typeset::COLUMN_GAP_MM));
        }
        inner.push_str(concat!(
            r##"<style:footnote-sep style:width="0.018cm" style:distance-before="0.1cm" style:distance-after="0.1cm" "##,
            r##"style:adjustment="left" style:rel-width="25%" style:color="#000000"/>"##
        ));
        let mut x = format!("<style:page-layout-properties{a}>{inner}</style:page-layout-properties>");
        if has_h {
            let total = (pg.top_mm - pg.header_mm).max(0.0);
            let gap = pg.header_gap_mm;
            let _ = write!(
                x,
                r#"<style:header-style><style:header-footer-properties fo:min-height="{}" fo:margin-left="0mm" fo:margin-right="0mm" fo:margin-bottom="{}" style:dynamic-spacing="{}"/></style:header-style>"#,
                mm(total),
                mm(gap),
                pg.gap_gives[0]
            );
        }
        if has_f {
            let total = (pg.bottom_mm - pg.footer_mm).max(0.0);
            let gap = pg.footer_gap_mm;
            let _ = write!(
                x,
                r#"<style:footer-style><style:header-footer-properties fo:min-height="{}" fo:margin-left="0mm" fo:margin-right="0mm" fo:margin-top="{}" style:dynamic-spacing="{}"/></style:footer-style>"#,
                mm(total),
                mm(gap),
                pg.gap_gives[1]
            );
        }
        if pg.line_pitch_pt > 0.0 || pg.char_grid {
            self.note("行グリッド・文字グリッド(odt に書いていない。保存で失われる)");
        }
        if pg.first_top_mm.is_some() || pg.first_bottom_mm.is_some() {
            // The first page's own margins follow from its own header and footer
        }
        self.raw_auto(format!("layout|{x}"), "pm", |name| {
            format!(r#"<style:page-layout style:name="{name}">{x}</style:page-layout>"#)
        })
    }
}
