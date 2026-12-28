//! The drawings of the sheets: those carried from the original, with what the model changed in
//! them, and the pictures, shapes and charts made in the app

use super::*;

/// The drawing part of sheet `i` of the original
fn drawing_part(sheet_rels: &[Option<String>], i: usize) -> Option<String> {
    parse_rels(sheet_rels.get(i)?.as_ref()?)
        .into_iter()
        .find(|(_, ty, _, _)| ty.ends_with("/drawing"))
        .map(|(_, _, t, _)| resolve_target(&t))
}

/// What becomes of the legacy (VML) drawing of each sheet. The parts that stay go to `carried`
pub(super) fn legacy(
    book: &Book,
    sheet_legacy: &[LegacyCarry],
    orig_sheet_rels: &[Option<String>],
    orig_vml: &std::collections::HashMap<String, Vec<u8>>,
    carried: &mut Vec<(String, Vec<u8>)>,
) -> Vec<LegacyPlan> {
    // The legacy drawing of every sheet: what is carried as it was, and what is merged into the
    // VML of the sheet's comments (both are in one drawing part when a sheet has both)
    let legacy_plan: Vec<LegacyPlan> = (0..book.sheets.len())
        .map(|i| {
            let lc = sheet_legacy.get(i).cloned().unwrap_or_default();
            let rels = orig_sheet_rels.get(i).cloned().flatten().map(|r| parse_rels(&r)).unwrap_or_default();
            let vml_of = |rid: &Option<String>| -> Option<(String, Vec<u8>)> {
                let rid = rid.as_ref()?;
                let (_, ty, target, _) = rels.iter().find(|(id, ..)| id == rid)?;
                if !ty.ends_with("/vmlDrawing") {
                    return None;
                }
                Some((rid.clone(), orig_vml.get(&resolve_target(target))?.clone()))
            };
            let mut legacy = vml_of(&lc.legacy_rid);
            let hf = vml_of(&lc.hf_rid);
            // The boxes of comments are the model's. Without comments, a drawing that held
            // boxes is written again without them, and dropped when nothing else is left
            let mut rest_only = false;
            if let Some((_, b)) = &legacy {
                let text = String::from_utf8_lossy(b);
                if book.sheets[i].comments.is_empty() && text.contains("ObjectType=\"Note\"") {
                    if vml_without_notes(&text).shapes.is_empty() {
                        legacy = None;
                    } else {
                        rest_only = true;
                    }
                }
            }
            LegacyPlan { elements: lc.elements, legacy, hf, rest_only }
        })
        .collect();
    // The relationships file of an original VML part (named after the part), if it has one
    let vml_rels = |rid_bytes: &Option<(String, Vec<u8>)>, i: usize| -> Option<Vec<u8>> {
        let rels = orig_sheet_rels.get(i).cloned().flatten()?;
        let (rid, _) = rid_bytes.as_ref()?;
        let (_, _, target, _) = parse_rels(&rels).into_iter().find(|(id, ..)| id == rid)?;
        let part = resolve_target(&target);
        let (dir, file) = part.rsplit_once('/')?;
        orig_vml.get(&format!("{dir}/_rels/{file}.rels")).cloned()
    };
    for (i, plan) in legacy_plan.iter().enumerate() {
        if let Some(b) = vml_rels(&plan.legacy, i) {
            carried.push((format!("xl/drawings/_rels/vmlDrawing{}.vml.rels", i + 1), b));
        }
        if let Some(b) = vml_rels(&plan.hf, i) {
            carried.push((format!("xl/drawings/_rels/vmlDrawingHF{}.vml.rels", i + 1), b));
        }
        if let Some((_, bytes)) = &plan.legacy {
            // With comments the shapes are merged into the comments' own drawing (below)
            if book.sheets[i].comments.is_empty() && !plan.rest_only {
                carried.push((format!("xl/drawings/vmlDrawing{}.vml", i + 1), bytes.clone()));
            }
        }
        if let Some((_, bytes)) = &plan.hf {
            carried.push((format!("xl/drawings/vmlDrawingHF{}.vml", i + 1), bytes.clone()));
        }
    }
    legacy_plan
}

/// Brings the carried drawings and charts to what the model says
pub(super) fn follow_model(
    book: &Book,
    orig_sheet_rels: &[Option<String>],
    carried: &mut Vec<(String, Vec<u8>)>,
    extra_kept: &[String],
    dropped_parts: &mut std::collections::HashSet<String>,
) {
    // The pictures, shapes and charts read from the file that were moved, resized, deleted or
    // given other text in the app: their anchors in the carried drawing are rewritten in one
    // pass; everything else of the drawing stays as it was
    for (i, sh) in book.sheets.iter().enumerate() {
        let Some(dpath) = drawing_part(orig_sheet_rels, i) else { continue };
        let cells = Cells { sh, basis: &book.col_basis };
        let minor = carried
            .iter()
            .find(|(n, _)| n.starts_with("xl/theme/theme"))
            .and_then(|(_, b)| super::super::read::minor_face(&String::from_utf8_lossy(b)))
            .unwrap_or_else(|| "Calibri".into());
        // Whether the picture an anchor names is in the package
        let rels_name = {
            let (dir, base) = dpath.rsplit_once('/').unwrap_or(("xl/drawings", &dpath));
            format!("{dir}/_rels/{base}.rels")
        };
        let rels: Vec<(String, String, String, bool)> = carried
            .iter()
            .find(|(n, _)| *n == rels_name)
            .map(|(_, b)| parse_rels(&String::from_utf8_lossy(b)))
            .unwrap_or_default();
        let parts: Vec<(String, bool)> = carried.iter().map(|(n, b)| (n.clone(), !b.is_empty())).collect();
        let readable = |id: &str| {
            rels.iter().find(|(i, _, _, _)| i == id).is_some_and(|(_, _, t, _)| {
                let path = resolve_target(t);
                parts.iter().any(|(n, ok)| *n == path && *ok)
            })
        };
        let mut gone_ids: Vec<String> = Vec::new();
        for (name, buf) in carried.iter_mut() {
            if *name == dpath {
                let xml = String::from_utf8_lossy(buf).to_string();
                let (patched, map, ids) = patch_read_drawing(&xml, sh, &cells, &minor, &readable);
                if let Some(x) = patched {
                    *buf = x.into_bytes();
                }
                ANCHOR_MAP.with(|m| m.borrow_mut().push((i, map)));
                gone_ids = ids;
            }
        }
        // The parts only the anchors taken out led to go with them
        release_drawing_rels(carried, &dpath, gone_ids, extra_kept, dropped_parts);
    }
    // The charts of the file keep the values they were saved with in their caches: they are
    // made from the cells again, so a chart that follows a changed value is saved with it
    for (name, buf) in carried.iter_mut() {
        if name.starts_with("xl/charts/chart") && name.ends_with(".xml") {
            // The ranges that moved with the rows, the columns or the names of the sheets
            let held = book
                .sheets
                .iter()
                .flat_map(|s| &s.read_charts)
                .find(|c| c.part == *name && !c.deleted && c.z != book::DETACHED_Z);
            // `chartC`: made by this program; the ones not read from the file are in the model
            if held.is_none() && name.starts_with("xl/charts/chartC") {
                continue;
            }
            if let Some(x) = held.and_then(|c| super::super::chart_cache::patch_refs(&String::from_utf8_lossy(buf), &c.xml)) {
                *buf = x.into_bytes();
            }
            if let Some(x) = super::super::chart_cache::patch_caches(&String::from_utf8_lossy(buf), book) {
                *buf = x.into_bytes();
            }
        }
    }
    // The anchors an earlier save of this program wrote are written again from the model
    // below (`images_new`, `shapes_new`), so they leave the carried drawing here, with the
    // relationships and the pictures only they used. A picture or shape deleted since then is
    // thus gone from the file, and one moved or changed is there once. Anchors of other
    // programs are never touched.
    for (i, _) in book.sheets.iter().enumerate() {
        if let Some(dpath) = drawing_part(orig_sheet_rels, i) {
            strip_own_anchors(carried, &dpath, extra_kept, dropped_parts);
        }
    }
}

/// The parts of the pictures, shapes and charts made in the app. A sheet whose original has a
/// drawing gets their anchors and relationships **in that part** (a sheet has one drawing part);
/// another gets a new `drawingC{N}.xml`
pub(super) struct Added {
    pub media: Vec<(String, Vec<u8>)>,
    pub parts: Vec<(String, String)>,
    media_n: usize,
    chart_n: usize,
}

impl Added {
    pub fn objects(book: &Book, orig_sheet_rels: &[Option<String>], drawing_no: &[usize], carried: &mut [(String, Vec<u8>)]) -> Self {
        // 連番は原本にある imageC の続きから(前の保存で足した分と衝突しない)
        let mut media_n = 0usize;
        for (name, _) in carried.iter() {
            if let Some(rest) = name.strip_prefix("xl/media/imageC") {
                if let Some(num) = rest.split('.').next().and_then(|v| v.parse::<usize>().ok()) {
                    media_n = media_n.max(num);
                }
            }
        }
        // Charts: `xl/charts/chartC{n}.xml`, numbered after the ones an earlier save of this
        // library left in the carried parts
        let mut chart_n = 0usize;
        for (name, _) in carried.iter() {
            if let Some(rest) = name.strip_prefix("xl/charts/chartC") {
                if let Some(num) = rest.split('.').next().and_then(|v| v.parse::<usize>().ok()) {
                    chart_n = chart_n.max(num);
                }
            }
        }
        let mut a = Added { media: Vec::new(), parts: Vec::new(), media_n, chart_n };
        for (i, sh) in book.sheets.iter().enumerate() {
            if !has_own_objects(sh) {
                continue;
            }
            let (mut anchors, mut rels_add) = (String::new(), String::new());
            a.shapes(book, i, sh, &mut anchors, &mut rels_add);
            a.loose_charts(book, i, sh, &mut anchors, &mut rels_add);
            a.pictures(book, i, sh, &mut anchors, &mut rels_add);
            match drawing_part(orig_sheet_rels, i) {
                Some(dpath) => a.join_drawing(carried, &dpath, &anchors, &rels_add),
                None => a.new_drawing(drawing_no[i], &anchors, &rels_add),
            }
        }
        a
    }

    fn shapes(&mut self, book: &Book, i: usize, sh: &Sheet, anchors: &mut String, rels_add: &mut String) {
        let cells = Cells { sh, basis: &book.col_basis };
        let shape_within = |sp: &book::SheetShape| -> book::SheetShape {
            let mut s2 = sp.clone();
            // (the offset of the anchor's box, which `shape_xml` writes as it is)
            let (dx, dy, _, _) = sp.anchor_box();
            (s2.at, s2.dx_px, s2.dy_px) = cells.within(sp.at, dx, dy);
            s2.to = sp.to.filter(|_| !book::SheetShape::lies(sp.rot)).map(|(to, tx, ty)| cells.within(to, tx, ty));
            s2
        };
        // **束ねた図形は1つの `xdr:grpSp` にまとめます**(2026-08-29)。
        // Excel でも束として開け、まとめて動かせます。束ねていない図形は
        // 今までどおり1枚ずつです
        let mut done_ones: Vec<usize> = Vec::new();
        for (k, spn) in sh.shapes_new.iter().enumerate() {
            if done_ones.contains(&k) {
                continue;
            }
            let base = (i as u32) * 100 + k as u32 + 50;
            // A chart made through `Sheet.add_chart`: the shapes drawn for the app and the
            // PDF are not written; the frame is written as one real chart part
            if spn.chart_part != 0 {
                if let Some(spec) = &spn.chart {
                    self.chart_n += 1;
                    let chart_n = self.chart_n;
                    let rid = format!("rIdCH{chart_n}");
                    self.parts.push((
                        format!("xl/charts/chartC{chart_n}.xml"),
                        super::super::chart::chart_space_xml(spec),
                    ));
                    rels_add.push_str(&format!(
                        r#"<Relationship Id="{rid}" Type="{RNS}/chart" Target="../charts/chartC{chart_n}.xml"/>"#
                    ));
                    anchors.push_str(&super::super::chart::chart_anchor_xml(&shape_within(spn), &rid, base));
                }
                continue;
            }
            if spn.group == 0 {
                anchors.push_str(&mark_own(shape_anchor_xml(&shape_within(spn), base)));
                continue;
            }
            let members: Vec<usize> = sh
                .shapes_new
                .iter()
                .enumerate()
                .filter(|(_, s2)| s2.group == spn.group)
                .map(|(n, _)| n)
                .collect();
            done_ones.extend(&members);
            if members.len() < 2 {
                anchors.push_str(&mark_own(shape_anchor_xml(&shape_within(spn), base)));
                continue;
            }
            anchors.push_str(&mark_own(group_anchor_xml(
                &members.iter().map(|&n| &sh.shapes_new[n]).collect::<Vec<_>>(),
                base,
                &cells,
            )));
        }
    }

    /// The charts read from a file that is not the original of this save
    fn loose_charts(&mut self, book: &Book, i: usize, sh: &Sheet, anchors: &mut String, rels_add: &mut String) {
        let cells = Cells { sh, basis: &book.col_basis };
        for (k, c) in sh.read_charts.iter().enumerate().filter(|(_, c)| is_loose_chart(c)) {
            self.chart_n += 1;
            let chart_n = self.chart_n;
            let rid = format!("rIdCH{chart_n}");
            let xml = super::super::chart_cache::standalone(&c.xml);
            let xml = super::super::chart_cache::patch_caches(&xml, book).unwrap_or(xml);
            self.parts.push((format!("xl/charts/chartC{chart_n}.xml"), xml));
            rels_add.push_str(&format!(
                r#"<Relationship Id="{rid}" Type="{RNS}/chart" Target="../charts/chartC{chart_n}.xml"/>"#
            ));
            let (at, ox, oy) = cells.within(c.at, c.off.0, c.off.1);
            let to = c.to.map(|(p, x, y)| cells.within(p, x, y));
            let id = (i as u32) * 100 + k as u32 + 80;
            anchors.push_str(&mark_own(super::super::chart::frame_anchor_xml((at, ox, oy), to, c.size, &rid, id)));
        }
    }

    fn pictures(&mut self, book: &Book, i: usize, sh: &Sheet, anchors: &mut String, rels_add: &mut String) {
        let cells = Cells { sh, basis: &book.col_basis };
        for (k, im) in sh.images_new.iter().enumerate() {
            // The parts of the picture: one, or for an SVG the blank raster and the SVG
            let parts = picture_parts(&im.data);
            let mut rids = Vec::new();
            for (ext, data) in parts {
                self.media_n += 1;
                let media_n = self.media_n;
                let rid = format!("rIdC{media_n}");
                self.media.push((format!("xl/media/imageC{media_n}.{ext}"), data));
                rels_add.push_str(&format!(
                    r#"<Relationship Id="{rid}" Type="{RNS}/image" Target="../media/imageC{media_n}.{ext}"/>"#
                ));
                rids.push(rid);
            }
            let _ = k;
            let rid = rids[0].clone();
            let svg_rid = rids.get(1).cloned();
            let mut im2 = im.clone();
            (im2.at, im2.dx_px, im2.dy_px) = cells.within(im.at, im.dx_px, im.dy_px);
            anchors.push_str(&mark_own(image_anchor_xml(&im2, &rid, svg_rid.as_deref(), (i as u32) * 100 + k as u32 + 2)));
        }
    }

    /// Adds the anchors and their relationships to a drawing of the original
    fn join_drawing(&mut self, carried: &mut [(String, Vec<u8>)], dpath: &str, anchors: &str, rels_add: &str) {
        for (name, buf) in carried.iter_mut() {
            if *name == dpath {
                let mut xml = String::from_utf8_lossy(buf).to_string();
                // The closing tag of the root, with whatever prefix the writer of the
                // file gave it (openpyxl writes `<wsDr>` with the namespace as default)
                let end = xml.rfind("</").filter(|&i| xml[i..].trim_end().ends_with("wsDr>"));
                if let Some(p) = end {
                    // The anchors here are written with the prefixes `xdr`, `a` and
                    // `r`: each declares them itself when the root does not
                    let declared = xml[..p].contains("xmlns:xdr=");
                    let add = if declared { anchors.to_string() } else { declare_drawing_ns(anchors) };
                    xml.insert_str(p, &add);
                    *buf = xml.into_bytes();
                }
            }
        }
        let drels = {
            let (dir, base) = dpath.rsplit_once('/').unwrap_or(("xl/drawings", dpath));
            format!("{dir}/_rels/{base}.rels")
        };
        let mut found = false;
        for (name, buf) in carried.iter_mut() {
            if *name == drels {
                let mut xml = String::from_utf8_lossy(buf).to_string();
                if let Some(p) = xml.rfind("</Relationships>") {
                    xml.insert_str(p, rels_add);
                    *buf = xml.into_bytes();
                }
                found = true;
            }
        }
        if !found {
            self.parts.push((drels, format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rels_add}</Relationships>"
            )));
        }
    }

    fn new_drawing(&mut self, no: usize, anchors: &str, rels_add: &str) {
        self.parts.push((
            format!("xl/drawings/drawingC{}.xml", no),
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<xdr:wsDr xmlns:xdr=\"http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">{anchors}</xdr:wsDr>"
            ),
        ));
        self.parts.push((
            format!("xl/drawings/_rels/drawingC{}.xml.rels", no),
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rels_add}</Relationships>"
            ),
        ));
    }
}
