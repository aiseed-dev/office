//! The headers and the footers of a docx: those of the document, of its sections, of the first page
//! and of the even pages

use super::*;

/// What the parts are read with
pub(super) struct Parts<'a, R> {
    pub pkg: &'a mut Package<R>,
    pub media: &'a Media,
    pub rep: &'a mut Report,
}

impl<R: Read + Seek> Parts<'_, R> {
    /// The header and the footer of the document (`w:type="default"` of its last section)
    pub fn own(&mut self, doc: &mut Document, sect: &str) {
        for (tag, footer) in [("headerReference", false), ("footerReference", true)] {
            let Some(rid) = hf_ref(sect, tag) else { continue };
            let Some(target) = self.pkg.targets.get(&rid) else { continue };
            let part = format!("word/{}", target.trim_start_matches('/').trim_start_matches("word/"));
            let mut hxml = String::new();
            match self.pkg.zip.by_name(&part) {
                Ok(mut f) => { let _ = f.read_to_string(&mut hxml); }
                Err(_) => continue,
            }
            let hmedia = part_media(&mut self.pkg.zip, &part, self.media);
            let (hdoc, hrep) = parse_part(&hxml, &hmedia, &part_targets(&mut self.pkg.zip, &part));
            let which = if footer { "フッター" } else { "ヘッダー" };
            let hf = if footer { &mut doc.footer } else { &mut doc.header };
            hf.part = Some(part);
            // **この部品の図形も運びます**(2026-09-01)。紙の飾り枠は
            // ヘッダーに置かれます。段落の控えから集めます
            (hf.anchors, hf.anchor_para) = hf_anchors_of(&hdoc);
            if hdoc.tables().next().is_some() {
                // It is laid out from its blocks, as the first-page and section parts are
                hf.blocks = hdoc.blocks.clone();
            }
            hf.paragraphs = hdoc.paragraphs().cloned().collect();
            if hf.paragraphs.is_empty() {
                // A part with no paragraph can be edited when it has an empty one
                hf.paragraphs.push(Paragraph::default());
            }
            for (n, k) in hrep.unsupported {
                for _ in 0..k {
                    self.rep.note(&format!("{which}: {n}"));
                }
            }
        }
    }

    /// The part a reference names
    fn head_foot(&mut self, rid: &str) -> Option<typeset::HeadFoot> {
        let target = self.pkg.targets.get(rid)?;
        let part = format!("word/{}", target.trim_start_matches('/').trim_start_matches("word/"));
        let mut hxml = String::new();
        self.pkg.zip.by_name(&part).ok()?.read_to_string(&mut hxml).ok()?;
        let hmedia = part_media(&mut self.pkg.zip, &part, self.media);
        let (hdoc, hrep) = parse_part(&hxml, &hmedia, &part_targets(&mut self.pkg.zip, &part));
        let mut hf = typeset::HeadFoot { part: Some(part), ..Default::default() };
        (hf.anchors, hf.anchor_para) = hf_anchors_of(&hdoc);
        hf.paragraphs = hdoc.paragraphs().cloned().collect();
        if hf.paragraphs.is_empty() {
            hf.paragraphs.push(Paragraph::default());
        }
        // **A header or footer keeps its blocks** so it is laid out the
        // way the body is: the cells of a table land where Word puts
        // them, and every paragraph gets the line height its style
        // asks for (ECMA-376 17.7.2). Until 2026-09-21 only a part
        // holding a table kept them, and the rest were laid out with
        // one fixed line height at the document's size, so the footer
        // of Word's business report 7e53ee0d was 2.6pt short of Word's
        // 19.65pt line (`w:spacing w:line="276"` from `w:docDefaults`)
        hf.blocks = hdoc.blocks.clone();
        if hf.blocks.is_empty() {
            hf.blocks.push(typeset::Block::Para(Paragraph::default()));
        }
        for (n, k) in hrep.unsupported {
            for _ in 0..k {
                self.rep.note(&format!("ヘッダー・フッター: {n}"));
            }
        }
        Some(hf)
    }

    /// **節ごとのヘッダー・フッターと、先頭頁だけ別の物**(2026-09-09)
    pub fn sections(&mut self, doc: &mut Document, sect: &str, sxml: &str) {
        doc.title_pg = sect.contains("<w:titlePg");
        doc.page_start = page_start_of(sect);
        // Different odd and even page headers are a setting of the whole document (17.15.1.35)
        doc.even_odd = even_and_odd_headers(sxml);
        if doc.even_odd {
            doc.even_header = hf_ref_of(sect, "headerReference", "even").and_then(|r| self.head_foot(&r));
            doc.even_footer = hf_ref_of(sect, "footerReference", "even").and_then(|r| self.head_foot(&r));
        }
        if doc.title_pg {
            doc.first_header = hf_ref_of(sect, "headerReference", "first").and_then(|r| self.head_foot(&r));
            doc.first_footer = hf_ref_of(sect, "footerReference", "first").and_then(|r| self.head_foot(&r));
        }
        let end_at: Vec<(usize, String)> = doc
            .blocks
            .iter()
            .enumerate()
            .filter_map(|(j, b)| match b {
                Block::Para(p) => p.sect.as_ref().map(|s| (j, s.raw.clone())),
                _ => None,
            })
            .collect();
        for (j, raw) in end_at {
            let mut hf = typeset::SectionHf {
                title_pg: raw.contains("<w:titlePg"),
                page_start: page_start_of(&raw),
                ..Default::default()
            };
            if let Some(h) = hf_ref(&raw, "headerReference").and_then(|r| self.head_foot(&r)) {
                hf.header = h;
            }
            if let Some(f) = hf_ref(&raw, "footerReference").and_then(|r| self.head_foot(&r)) {
                hf.footer = f;
            }
            if hf.title_pg {
                hf.first_header = hf_ref_of(&raw, "headerReference", "first").and_then(|r| self.head_foot(&r));
                hf.first_footer = hf_ref_of(&raw, "footerReference", "first").and_then(|r| self.head_foot(&r));
            }
            hf.even_odd = doc.even_odd;
            if hf.even_odd {
                hf.even_header = hf_ref_of(&raw, "headerReference", "even").and_then(|r| self.head_foot(&r));
                hf.even_footer = hf_ref_of(&raw, "footerReference", "even").and_then(|r| self.head_foot(&r));
            }
            doc.sect_hf.insert(j, hf);
            if let Block::Para(typeset::Paragraph { sect: Some(s), .. }) = &mut doc.blocks[j] {
                s.hf = typeset::HfKey(Some(j));
            }
        }
    }
}

/// **A section that names no header or footer uses the one before
/// it** (ECMA-376 17.10.5; Word calls it "Link to Previous"). Word's
/// business report 15d030a7 gives its first section a footer and its
/// last section none, and page 2 came out with no footer at all
/// (2026-09-21). The document's own `header`/`footer` belong to the
/// last section, so they come at the end of the chain.
///
/// The first page's own parts follow the same chain. Word's business
/// plan template 8989d4b5 gives its first section a
/// `w:type="first"` header and its next two sections `w:titlePg`
/// with no reference of their own, and pages 2 and 3 came out with
/// no header at all (2026-09-21).
pub(super) fn linked(doc: &mut Document) {
    let mut old_header: Option<typeset::HeadFoot> = None;
    let mut old_footer: Option<typeset::HeadFoot> = None;
    let mut old_first_header: Option<typeset::HeadFoot> = None;
    let mut old_first_footer: Option<typeset::HeadFoot> = None;
    let mut old_even_header: Option<typeset::HeadFoot> = None;
    let mut old_even_footer: Option<typeset::HeadFoot> = None;
    for hf in doc.sect_hf.values_mut() {
        // The even page parts follow the same chain (17.10.5, 17.10.2)
        match (&hf.even_header, old_even_header.clone()) {
            (None, Some(h)) if hf.even_odd => hf.even_header = Some(h),
            (Some(h), _) => old_even_header = Some(h.clone()),
            _ => {}
        }
        match (&hf.even_footer, old_even_footer.clone()) {
            (None, Some(f)) if hf.even_odd => hf.even_footer = Some(f),
            (Some(f), _) => old_even_footer = Some(f.clone()),
            _ => {}
        }
        match (hf.header.part.is_none(), old_header.clone()) {
            (true, Some(h)) => hf.header = h,
            _ => old_header = Some(hf.header.clone()),
        }
        match (hf.footer.part.is_none(), old_footer.clone()) {
            (true, Some(f)) => hf.footer = f,
            _ => old_footer = Some(hf.footer.clone()),
        }
        match (&hf.first_header, old_first_header.clone()) {
            (None, Some(h)) if hf.title_pg => hf.first_header = Some(h),
            (Some(h), _) => old_first_header = Some(h.clone()),
            _ => {}
        }
        match (&hf.first_footer, old_first_footer.clone()) {
            (None, Some(f)) if hf.title_pg => hf.first_footer = Some(f),
            (Some(f), _) => old_first_footer = Some(f.clone()),
            _ => {}
        }
    }
    if doc.header.part.is_none() {
        if let Some(h) = old_header {
            doc.header = h;
        }
    }
    if doc.footer.part.is_none() {
        if let Some(f) = old_footer {
            doc.footer = f;
        }
    }
    if doc.even_odd {
        if doc.even_header.is_none() {
            doc.even_header = old_even_header;
        }
        if doc.even_footer.is_none() {
            doc.even_footer = old_even_footer;
        }
    }
    if doc.title_pg {
        if doc.first_header.is_none() {
            doc.first_header = old_first_header;
        }
        if doc.first_footer.is_none() {
            doc.first_footer = old_first_footer;
        }
    }
}

/// 透かし(ヘッダーの中の VML)。原文控えからモデルへ引き上げる
/// (保存はモデルから作り直すので、控えは外す — 二重になるため)
pub(super) fn watermark(doc: &mut Document) {
    let marks_were = doc.header.paragraphs.iter().map(|p| p.anchors.len()).sum::<usize>();
    for p in &mut doc.header.paragraphs {
        let mut i = 0;
        while i < p.anchors.len() {
            let a = &p.anchors[i];
            if a.contains("v:textpath") {
                if let Some(j) = a.find("string=\"") {
                    let s0 = j + 8;
                    if let Some(e) = a[s0..].find('"') {
                        let raw = &a[s0..s0 + e];
                        doc.watermark = Some(raw
                            .replace("&quot;", "\"")
                            .replace("&lt;", "<")
                            .replace("&gt;", ">")
                            .replace("&amp;", "&"));
                        p.anchors.remove(i);
                        continue;
                    }
                }
            }
            i += 1;
        }
    }
    if doc.header.paragraphs.iter().map(|p| p.anchors.len()).sum::<usize>() != marks_were {
        doc.header.sync_blocks(None);
    }
}
