//! The header and footer parts that a docx written from the model has to make: those of the
//! sections of an odt, the first-page and the even-page parts, and the explicit empty parts
//! that keep a section without a header from inheriting the one before it (ECMA-376 17.10.5).
//!
//! A document that was read from a docx keeps the parts it came from. Only a part the model
//! holds without a part of the package (`HeadFoot::part` is `None`) is made here, and so is
//! the `w:sectPr` of a section that came from an odt (its `SectionBreak::raw` is empty).

use std::collections::HashSet;

use typeset::{Block, Document, HeadFoot, NoteNumFmt, PageSetup, Paragraph, SectionHf};

use crate::read::hf_ref_of;

/// A header or footer part to put in the package
pub(super) struct NewPart {
    pub rid: String,
    /// The name in the package, `word/johdr2.xml`
    pub name: String,
    pub xml: String,
    pub footer: bool,
    /// The pictures and links of the part, for its own relationships
    pub needs: crate::write::PartNeeds,
}

/// Whether the settings need `w:evenAndOddHeaders` (ECMA-376 17.15.1.35): the document or one
/// of its sections shows different headers on the odd and the even pages
pub(super) fn needs_even_odd(doc: &Document) -> bool {
    doc.even_odd || doc.sect_hf.values().any(|s| s.even_odd)
}

/// `<w:evenAndOddHeaders/>` put into the settings where the schema has it (CT_Settings: after
/// `w:defaultTableStyle`, before `w:bookFoldRevPrinting`), when the settings have none yet
pub(super) fn settings_with_even_odd(st: &str) -> String {
    if let Some(i) = st.find("<w:evenAndOddHeaders") {
        // Present: switched on when it says `w:val` off
        let e = st[i..].find('>').map_or(st.len(), |e| i + e);
        let head = &st[i..e];
        if head.contains("w:val=\"0\"") || head.contains("w:val=\"false\"") || head.contains("w:val=\"off\"") {
            let mut s = st.to_string();
            s.replace_range(i..e + 1, "<w:evenAndOddHeaders/>");
            return s;
        }
        return st.to_string();
    }
    let later = ["w:bookFoldRevPrinting", "w:bookFoldPrinting", "w:bookFoldPrintingSheets",
        "w:drawingGridHorizontalSpacing", "w:drawingGridVerticalSpacing", "w:displayHorizontalDrawingGridEvery",
        "w:displayVerticalDrawingGridEvery", "w:doNotUseMarginsForDrawingGridOrigin",
        "w:drawingGridHorizontalOrigin", "w:drawingGridVerticalOrigin", "w:doNotShadeFormData",
        "w:noPunctuationKerning", "w:characterSpacingControl", "w:printTwoOnOne", "w:strictFirstAndLastChars",
        "w:noLineBreaksAfter", "w:noLineBreaksBefore", "w:savePreviewPicture", "w:doNotValidateAgainstSchema",
        "w:saveInvalidXml", "w:ignoreMixedContent", "w:alwaysShowPlaceholderText", "w:doNotDemarcateInvalidXml",
        "w:saveXmlDataOnly", "w:useXSLTWhenSaving", "w:saveThroughXslt", "w:showXMLTags",
        "w:alwaysMergeEmptyNamespace", "w:updateFields", "w:hdrShapeDefaults", "w:footnotePr", "w:endnotePr",
        "w:compat", "w:docVars", "w:rsids", "m:mathPr", "w:attachedSchema", "w:themeFontLang",
        "w:clrSchemeMapping", "w:doNotIncludeSubdocsInStats", "w:doNotAutoCompressPictures", "w:forceUpgrade",
        "w:captions", "w:readModeInkLockDown", "w:smartTagType", "sl:schemaLibrary", "w:shapeDefaults",
        "w:doNotEmbedSmartTags", "w:decimalSymbol", "w:listSeparator"];
    let at = later
        .iter()
        .filter_map(|t| st.find(&format!("<{t}")))
        .min()
        .or_else(|| st.rfind("</w:settings>"));
    let mut s = st.to_string();
    if let Some(at) = at {
        s.insert_str(at, "<w:evenAndOddHeaders/>");
    }
    s
}

/// The `w:sectPr` of a section made from its page: paper, margins, the distances of the header
/// and the footer, columns, the number the section starts at and the format of the numbers
pub(super) fn sect_xml_full(p: &PageSetup, title_pg: bool, page_start: Option<i32>) -> String {
    let tw = |mm: f32| (mm * 1440.0 / 25.4).round() as i64;
    let orient = if p.w_mm > p.h_mm { r#" w:orient="landscape""# } else { "" };
    // The defaults are the 851 and 992 twips that Word writes
    let hdr = if (p.header_mm - typeset::HEADER_MM).abs() < 0.01 { 851 } else { tw(p.header_mm) };
    let ftr = if (p.footer_mm - typeset::FOOTER_MM).abs() < 0.01 { 992 } else { tw(p.footer_mm) };
    // A margin that is fixed (the file gave it negative) is written negative again, which Word
    // reads as the distance from the edge of the paper whatever the header is (ECMA-376 17.6.11)
    let (top, bottom) = (
        if p.top_fixed { -tw(p.top_mm) } else { tw(p.top_mm) },
        if p.bottom_fixed { -tw(p.bottom_mm) } else { tw(p.bottom_mm) },
    );
    let mut s = format!(
        concat!(
            r#"<w:sectPr><w:pgSz{} w:w="{}" w:h="{}"/>"#,
            r#"<w:pgMar w:top="{}" w:right="{}" w:bottom="{}" w:left="{}" w:header="{}" w:footer="{}" w:gutter="0"/>"#
        ),
        orient, tw(p.w_mm), tw(p.h_mm), top, tw(p.right_mm), bottom, tw(p.left_mm), hdr, ftr,
    );
    let fmt = match p.page_fmt {
        NoteNumFmt::LowerRoman => Some("lowerRoman"),
        NoteNumFmt::UpperRoman => Some("upperRoman"),
        NoteNumFmt::LowerLetter => Some("lowerLetter"),
        NoteNumFmt::UpperLetter => Some("upperLetter"),
        _ => None,
    };
    s.push_str(&p.line_num.xml());
    if fmt.is_some() || page_start.is_some() {
        s.push_str("<w:pgNumType");
        if let Some(f) = fmt {
            s.push_str(&format!(r#" w:fmt="{f}""#));
        }
        if let Some(n) = page_start {
            s.push_str(&format!(r#" w:start="{n}""#));
        }
        s.push_str("/>");
    }
    s.push_str(&p.cols_xml());
    if title_pg {
        s.push_str("<w:titlePg/>");
    }
    // The grid of lines and characters (`w:docGrid`, ECMA-376 17.6.5), the last of the
    // properties a section is made of here. `w:charSpace` is in 1/4096 pt
    if p.line_pitch_pt > 0.0 || p.char_grid {
        let ty = if p.char_grid { "linesAndChars" } else { "lines" };
        s.push_str(&format!(r#"<w:docGrid w:type="{ty}" w:linePitch="{}""#, (p.line_pitch_pt * 20.0).round() as i64));
        if p.char_space_pt != 0.0 {
            s.push_str(&format!(r#" w:charSpace="{}""#, (p.char_space_pt * 4096.0).round() as i64));
        }
        s.push_str("/>");
    }
    s.push_str("</w:sectPr>");
    s
}

/// `refs` put right after the opening tag of `sect` (the schema puts the references first)
fn with_refs(sect: &str, refs: &str) -> String {
    if refs.is_empty() {
        return sect.to_string();
    }
    if sect.contains("</w:sectPr>") {
        if let Some(i) = sect.find('>') {
            return format!("{}{}{}", &sect[..i + 1], refs, &sect[i + 1..]);
        }
    }
    format!("<w:sectPr>{refs}</w:sectPr>")
}

/// The section properties without `w:titlePg`
fn without_title_pg(sect: &str) -> String {
    let Some(i) = sect.find("<w:titlePg") else { return sect.to_string() };
    let mut end = sect[i..].find('>').map_or(sect.len(), |e| i + e + 1);
    if !sect[i..end].ends_with("/>") {
        end = sect[end..].find("</w:titlePg>").map_or(end, |e| end + e + "</w:titlePg>".len());
    }
    format!("{}{}", &sect[..i], &sect[end..])
}

/// `<w:titlePg/>` put in a `w:sectPr` that lacks it, before the elements that follow it in
/// CT_SectPr (`w:textDirection`, `w:bidi`, `w:rtlGutter`, `w:docGrid`, `w:printerSettings`)
fn with_title_pg(sect: &str) -> String {
    if sect.contains("<w:titlePg") || !sect.contains("</w:sectPr>") {
        return sect.to_string();
    }
    let after = ["<w:textDirection", "<w:bidi", "<w:rtlGutter", "<w:docGrid", "<w:printerSettings",
        "<w:sectPrChange", "</w:sectPr>"];
    let at = after.iter().filter_map(|t| sect.find(t)).min().unwrap_or(sect.len());
    format!("{}<w:titlePg/>{}", &sect[..at], &sect[at..])
}

/// Whether a part has something to write: paragraphs, or the blocks (a table) of a part that
/// the model holds without a part of the package
pub(super) fn has_content(h: &HeadFoot) -> bool {
    !h.paragraphs.is_empty() || crate::write::hf_from_blocks(h)
}

/// Make the parts and the section properties. `None` when there is nothing to make: the
/// document then goes out as it is. Otherwise a copy of the document whose section properties
/// carry the references, and the parts to put in the package. `used_names` and `used_ids` are the
/// part names and relationship ids the package already has
pub(super) fn plan(
    doc: &Document,
    used_names: &HashSet<String>,
    used_ids: &HashSet<String>,
) -> Option<(Document, Vec<NewPart>)> {
    // The section breaks, in order, and the last section (the document's own)
    let breaks: Vec<usize> = doc
        .blocks
        .iter()
        .enumerate()
        .filter_map(|(j, b)| matches!(b, Block::Para(p) if p.sect.is_some()).then_some(j))
        .collect();
    let any_gen = breaks.iter().any(|&j| matches!(&doc.blocks[j], Block::Para(p) if p.sect.as_ref().is_some_and(|s| s.raw.is_empty())));
    let last_gen = doc.sect_raw.is_none() && doc.page.is_some();
    let any_new = |s: &SectionHf, last: bool| {
        let own = [
            (!last).then_some(&s.header), (!last).then_some(&s.footer),
            s.first_header.as_ref(), s.first_footer.as_ref(), s.even_header.as_ref(), s.even_footer.as_ref(),
        ];
        own.into_iter().flatten().any(|h| has_content(h) && h.part.is_none())
    };
    let last_view = SectionHf {
        header: doc.header.clone(),
        footer: doc.footer.clone(),
        first_header: doc.first_header.clone(),
        first_footer: doc.first_footer.clone(),
        title_pg: doc.title_pg,
        even_odd: doc.even_odd,
        even_header: doc.even_header.clone(),
        even_footer: doc.even_footer.clone(),
        page_start: doc.page_start,
    };
    // The switch of the first page differs from what the kept properties say
    let turned = |raw: &str, on: bool| !raw.is_empty() && raw.contains("<w:titlePg") != on;
    let any_turned = turned(doc.sect_raw.as_deref().unwrap_or(""), doc.title_pg)
        || breaks.iter().any(|&j| match (&doc.blocks[j], doc.sect_hf_of(j)) {
            (Block::Para(p), Some(s)) => p.sect.as_ref().is_some_and(|b| turned(&b.raw, s.title_pg)),
            _ => false,
        });
    // A break put into the last section shows the header and footer of the document
    let shared = any_new(&last_view, false) && breaks.iter().any(|&j| doc.sect_key(j).is_none());
    if !(any_turned || any_gen || last_gen || shared || doc.sect_hf.values().any(|s| any_new(s, false)) || any_new(&last_view, true)) {
        return None;
    }
    let global_eo = needs_even_odd(doc);
    let mut out = doc.clone();
    let mut parts: Vec<NewPart> = Vec::new();
    let mut next = 2usize;
    // What each of the six slots shows after the sections so far: the header, the first-page
    // header and the even-page header, then the same of the footer
    let mut prev = [false; 6];
    let base = doc.base_pt();
    let mut make = |parts: &mut Vec<NewPart>, h: &HeadFoot, footer: bool| -> String {
        let (stem, idp) = if footer { ("joftr", "rIdJOf") } else { ("johdr", "rIdJOh") };
        let (name, rid) = loop {
            let name = format!("word/{stem}{next}.xml");
            let rid = format!("{idp}{next}");
            next += 1;
            if !used_names.contains(&name) && !used_ids.contains(&rid) {
                break (name, rid);
            }
        };
        let (xml, needs) = crate::write::hf_xml_media(h, footer, base, "");
        parts.push(NewPart { rid: rid.clone(), name, xml, footer, needs });
        rid
    };
    let blank = HeadFoot { paragraphs: vec![Paragraph::default()], ..Default::default() };

    // One section: the references to add, and whether its first-page part is new
    let mut section = |parts: &mut Vec<NewPart>, s: &SectionHf, raw: &str, gen: bool, last: bool| -> (String, bool) {
        let mut refs = String::new();
        let mut first_new = false;
        for footer in [false, true] {
            let (d, fi, ev) = if footer {
                (&s.footer, s.first_footer.as_ref(), s.even_footer.as_ref())
            } else {
                (&s.header, s.first_header.as_ref(), s.even_header.as_ref())
            };
            let tag = if footer { "footerReference" } else { "headerReference" };
            // An odd/even section of a document that does not differ the pages shows its
            // default part on the even pages too
            let even = if s.even_odd { ev } else { Some(d) };
            for (ty, hf, k, applies) in [
                ("default", Some(d), 0usize, true),
                ("first", fi, 1, s.title_pg),
                ("even", even, 2, global_eo),
            ] {
                if !applies {
                    continue;
                }
                let idx = k + if footer { 3 } else { 0 };
                let has_ref = hf_ref_of(raw, tag, ty).is_some();
                match hf {
                    Some(h) if has_content(h) => {
                        prev[idx] = true;
                        // A part of the package keeps its reference; the last section's
                        // default part has its own way of being referenced
                        if h.part.is_some() || has_ref || (last && ty == "default") {
                            continue;
                        }
                        let rid = make(parts, h, footer);
                        refs.push_str(&format!(r#"<w:{tag} w:type="{ty}" r:id="{rid}"/>"#));
                        first_new |= ty == "first";
                    }
                    _ => {
                        if gen && prev[idx] && !has_ref {
                            let rid = make(parts, &blank, footer);
                            refs.push_str(&format!(r#"<w:{tag} w:type="{ty}" r:id="{rid}"/>"#));
                            first_new |= ty == "first";
                        }
                        if gen {
                            prev[idx] = false;
                        }
                    }
                }
            }
        }
        (refs, first_new)
    };

    for &j in &breaks {
        let Block::Para(p) = &doc.blocks[j] else { continue };
        let Some(sb) = &p.sect else { continue };
        let gen = sb.raw.is_empty();
        let s = doc.sect_hf_of(j);
        let (refs, first_new) = section(&mut parts, s.unwrap_or(&last_view), &sb.raw, gen && s.is_some(), false);
        let off = s.is_some_and(|s| turned(&sb.raw, s.title_pg));
        if !gen && refs.is_empty() && !off {
            continue;
        }
        let base_raw = if gen {
            sect_xml_full(&sb.page, s.is_some_and(|s| s.title_pg), s.and_then(|s| s.page_start))
        } else {
            sb.raw.clone()
        };
        let mut raw = with_refs(&base_raw, &refs);
        if first_new || (off && s.is_some_and(|s| s.title_pg)) {
            raw = with_title_pg(&raw);
        } else if off {
            raw = without_title_pg(&raw);
        }
        if let Block::Para(q) = &mut out.blocks[j] {
            if let Some(b) = q.sect.as_mut() {
                b.raw = raw;
            }
        }
    }
    let cur = doc.sect_raw.clone().unwrap_or_default();
    let (refs, first_new) = section(&mut parts, &last_view, &cur, last_gen, true);
    let off = turned(&cur, doc.title_pg);
    if last_gen || off || !refs.is_empty() {
        let base_raw = if last_gen {
            sect_xml_full(&doc.page.unwrap_or_default(), doc.title_pg, doc.page_start)
        } else {
            cur
        };
        let mut raw = with_refs(&base_raw, &refs);
        if first_new || (off && doc.title_pg) {
            raw = with_title_pg(&raw);
        } else if off {
            raw = without_title_pg(&raw);
        }
        out.sect_raw = Some(raw);
    }
    Some((out, parts))
}
