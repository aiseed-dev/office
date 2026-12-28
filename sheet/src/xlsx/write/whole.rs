//! Writes the whole package of a workbook: the parts carried from the original, changed where the
//! model says so, and the parts made from the model.
use super::prepare::has_own_objects;
use super::*;
use std::collections::HashSet;
use zip::write::FileOptions;

/// A save, once it is known what the original carries and what is written from the model
pub(super) struct Save<'a> {
    book: &'a Book,
    orig: Original,
    pivots: super::super::pivot::Out,
    legacy: Vec<LegacyPlan>,
    /// The drawing part of a sheet that gets its first drawing
    drawing_no: Vec<usize>,
    strings: Strings,
    looks: StylesOut,
    added: Added,
    /// Parts taken out of the carried ones because the objects that named them were deleted
    dropped: HashSet<String>,
    /// Whether a cell holds a dynamic array, which needs the metadata part
    dynamic: bool,
    /// Whether the workbook gets its first `docProps/core.xml`
    core_fresh: bool,
    /// Whether an original carries the workbook part and its relationships
    carry: bool,
}

type Parts = Vec<(String, Vec<u8>)>;

/// Changes the text of the carried part `name`, when there is one
fn patch(carried: &mut Parts, name: &str, change: impl FnOnce(&str) -> String) {
    if let Some((_, buf)) = carried.iter_mut().find(|(n, _)| n == name) {
        *buf = change(&String::from_utf8_lossy(buf)).into_bytes();
    }
}

/// Puts `new` before the last `tag` of `xml`
fn before(xml: &mut String, tag: &str, new: &str) {
    if let (Some(i), false) = (xml.rfind(tag), new.is_empty()) {
        xml.insert_str(i, new);
    }
}

const RELS_END: &str = "</Relationships>";
const SHEET_END: &str = "</worksheet>";

impl<'a> Save<'a> {
    pub fn new(book: &'a Book, mut orig: Original) -> Save<'a> {
        let carried = &mut orig.carried;
        let claimed = &orig.pivot_claimed;
        carried.retain(|(n, _)| !claimed.parts.contains(n));
        let pivot_ids = carried
            .iter()
            .find(|(n, _)| n == "xl/workbook.xml")
            .map(|(_, b)| super::super::pivot::ids_that_stay(&String::from_utf8_lossy(b), &claimed.rids))
            .unwrap_or_default();
        let taken = carried.iter().map(|(n, _)| n.clone()).collect();
        let pivots = super::super::pivot::parts(book, &taken, &pivot_ids);
        let mut dropped = claimed.parts.clone();
        let drawing_no = new_drawings(book, carried);
        let legacy = drawings::legacy(book, &orig.sheet_legacy, &orig.sheet_rels, &orig.vml, carried);
        // What the parts that are generated (the workbook, the sheets) lead to: it stays whatever
        // the drawings no longer name
        let mut extra_kept = vec!["xl/workbook.xml".to_string()];
        for rels in orig.sheet_rels.iter().flatten() {
            extra_kept.extend(parse_rels(rels).into_iter().filter(|r| !r.3).map(|r| resolve_target(&r.2)));
        }
        drawings::follow_model(book, &orig.sheet_rels, carried, &extra_kept, &mut dropped);
        let added = Added::objects(book, &orig.sheet_rels, &drawing_no, carried);
        let dynamic = book.sheets.iter().any(|sh| sh.cells.iter().any(|(p, c)| dynamic_ref(sh, p, c).is_some()));
        let mut s = Save {
            book,
            strings: Strings::collect(book),
            looks: StylesOut::make(book, orig.styles.as_deref()),
            orig,
            pivots,
            legacy,
            drawing_no,
            added,
            dropped,
            dynamic,
            core_fresh: false,
            carry: false,
        };
        s.workbook();
        s.carry = !s.orig.carried.is_empty();
        s.properties();
        s
    }

    /// The workbook part and its relationships, when they are carried
    fn workbook(&mut self) {
        let (carried, pivots, gone) = (&mut self.orig.carried, &self.pivots, &self.orig.pivot_claimed.rids);
        patch(carried, "xl/workbook.xml", |x| super::super::pivot::patch_workbook(x, &pivots.caches, gone));
        // The records of Python, pivots and spills in the workbook are the model's, so the old parts
        // are not carried. The metadata part is written again when a dynamic array needs it
        let own = ["xl/joPython.xml", "xl/joPivot.xml", "xl/joSpill.xml", "xl/joChanges.xml", "xl/metadata.xml"];
        carried.retain(|(name, _)| !own.contains(&name.as_str()));
        let dynamic = self.dynamic;
        patch(carried, "xl/_rels/workbook.xml.rels", |x| {
            let mut r = x.to_string();
            for id in gone {
                if let Some(a) = r.find(&format!("<Relationship Id=\"{id}\"")) {
                    if let Some(len) = r[a..].find("/>") {
                        r.replace_range(a..a + len + 2, "");
                    }
                }
            }
            before(&mut r, RELS_END, &pivots.book_rels);
            r = drop_rel_to(&r, "metadata.xml");
            // A relationship to a VBA project that is not written would point at nothing
            if !book::macros::keep_vba() {
                r = drop_vba_rels(&r);
            }
            before(&mut r, RELS_END, if dynamic { METADATA_REL } else { "" });
            r
        });
    }

    /// The information of the workbook (`docProps`). A part, its content type and its relationship
    /// go together: without one of them Excel repairs the file on opening
    fn properties(&mut self) {
        let (carried, pr) = (&mut self.orig.carried, &self.book.props);
        // What the model holds is written also when the original has no core.xml
        let any = [&pr.title, &pr.subject, &pr.keywords, &pr.description].iter().any(|t| !t.is_empty());
        self.core_fresh = (any || !pr.creators.is_empty()) && !carried.iter().any(|(n, _)| n == "docProps/core.xml");
        if self.core_fresh {
            carried.push(("docProps/core.xml".to_string(), patch_core_props(CORE_XML_EMPTY, pr).into_bytes()));
        }
        // The old custom.xml is not carried: this is the only place that writes it
        let custom = !pr.custom.is_empty();
        if custom {
            carried.push(("docProps/custom.xml".to_string(), custom_props_xml(&pr.custom).into_bytes()));
        }
        let core = self.core_fresh;
        patch(carried, "_rels/.rels", |x| {
            let mut r = x.to_string();
            if core && !r.contains("core-properties") {
                before(&mut r, RELS_END, CORE_REL);
            }
            match (custom, r.contains("docProps/custom.xml")) {
                (true, false) => before(&mut r, RELS_END, CUSTOM_REL),
                (false, true) => r = drop_rel_to(&r, "docProps/custom.xml"),
                _ => {}
            }
            r
        });
    }

    pub fn write<W: Write + Seek>(mut self, dst: W) -> Result<(), String> {
        let mut out = Package { zip: zip::ZipWriter::new(dst), pending: Vec::new(), len: 0 };
        for (name, buf) in self.orig.carried.iter().chain(&self.added.media) {
            out.zip.start_file(name.as_str(), options()).map_err(|e| e.to_string())?;
            out.zip.write_all(buf).map_err(|e| e.to_string())?;
        }
        let inline = std::mem::take(&mut self.orig.inline);
        self.parts(&mut |name, data| out.put(name, data), inline)?;
        add_parts(&mut out.zip, out.pending, options())?;
        out.zip.finish().map_err(|e| e.to_string())?;
        Ok(())
    }

    /// The parts made from the model
    fn parts(&self, put: &mut Put<'_>, inline: std::collections::HashMap<String, String>) -> Result<(), String> {
        let (book, orig) = (self.book, &self.orig);
        put("[Content_Types].xml", &self.content_types())?;
        for (name, bytes) in &self.pivots.parts {
            put(name, std::str::from_utf8(bytes).map_err(|e| format!("{name}: {e}"))?)?;
        }
        for (name, xml) in &self.added.parts {
            put(name, xml)?;
        }
        package::own_parts(put, book)?;
        if !self.carry {
            package::new_workbook(put, book, &orig.plan.ids, &self.pivots, self.core_fresh, self.dynamic)?;
        }
        put("xl/theme/theme1.xml", &package::theme(book, orig.theme.as_deref()))?;
        if self.dynamic {
            put("xl/metadata.xml", DYNAMIC_METADATA)?;
        }
        put("xl/styles.xml", &self.looks.xml)?;
        self.strings.write(put, orig.shared.as_deref(), inline, &self.looks)?;

        let persons = sheet_files::persons(put, book)?;
        for (i, sh) in book.sheets.iter().enumerate().filter(|(i, _)| !orig.chart_kept[*i]) {
            put(&format!("xl/worksheets/sheet{}.xml", i + 1), &self.sheet(i, sh))?;
            let rels = orig.sheet_rels.get(i).and_then(|r| r.as_deref());
            sheet_files::rels(put, book, i, rels, &self.pivots.sheet_rels[i], &self.legacy[i], self.drawing_no[i])?;
            sheet_files::tables(put, book, i, sh, &self.looks)?;
            sheet_files::comments(put, i, sh, &self.legacy[i], &persons)?;
        }
        Ok(())
    }

    fn content_types(&self) -> String {
        let orig = &self.orig;
        let sheets: String = (1..=self.book.sheets.len())
            .filter(|i| !orig.chart_kept[i - 1])
            .map(|i| format!(r#"<Override PartName="/xl/worksheets/sheet{i}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#))
            .collect();
        let types = package::Types {
            book: self.book,
            orig: orig.ct.as_deref(),
            sheets: &sheets,
            media: &self.added.media,
            fresh: &self.added.parts,
            vml: self.legacy.iter().any(|p| p.legacy.is_some() || p.hf.is_some()),
            dynamic: self.dynamic,
            core: self.core_fresh,
            pivots: &self.pivots.content_types,
        };
        let no_chart = !orig.chart_kept.contains(&true) && orig.ct.is_some();
        types.xml(|part| {
            orig.left_over.contains(part) || self.dropped.contains(part) || (no_chart && part.starts_with("xl/chartsheets/"))
        })
    }

    /// The part of a sheet. Its elements stand in the order of the schema (ECMA-376 18.3.1.99)
    fn sheet(&self, i: usize, sh: &Sheet) -> String {
        let (book, looks) = (self.book, &self.looks);
        let mut w = Writer::new(Cursor::new(Vec::new()));
        let mut ws = BytesStart::new("worksheet");
        ws.push_attribute(("xmlns", NS));
        ws.push_attribute(("xmlns:r", RNS));
        w.write_event(Event::Start(ws)).unwrap();
        sheet_xml::head(&mut w, sh);
        sheet_xml::cols(&mut w, book, sh, looks);
        sheet_xml::rows(&mut w, book, sh, looks, &self.strings);
        sheet_xml::after_rows(&mut w, sh, looks);
        w.write_event(Event::End(BytesEnd::new("worksheet"))).unwrap();
        let mut body = String::from_utf8(w.into_inner().into_inner()).unwrap();
        // The `ext` elements of the sheet's `extLst`
        let mut ext = String::new();
        // phoneticPr (18.3.1.64) comes after mergeCells and before the conditional formats
        before(&mut body, SHEET_END, sh.phonetic_pr.as_deref().unwrap_or_default());
        sheet_xml::conditional(&mut body, &mut ext, sh, looks, &self.book.theme);
        sheet_xml::validations(&mut body, sh);
        sheet_xml::links(&mut body, sh);
        // What the original says of printing, with the orientation, paper and margins of the model,
        // and the reference to its drawing
        let print = self.orig.sheet_extras.get(i).map_or("", |s| s.as_str());
        before(&mut body, SHEET_END, &print_extra_xml(print, sh));
        // The first drawing of a sheet. (An original has one part for the drawing of a sheet, and
        // the new objects go into that)
        if has_own_objects(sh) && !body.contains("<drawing ") {
            before(&mut body, SHEET_END, r#"<drawing r:id="rIdDRW"/>"#);
        }
        before(&mut body, SHEET_END, &self.table_parts(i, sh));
        let legacy = legacy_elements(sh, &self.legacy[i]);
        before(&mut body, if sh.tables.is_empty() { SHEET_END } else { "<tableParts" }, &legacy);
        // The extension list is the last element of a worksheet
        ext.extend(sh.ext_raw.iter().map(|e| e.as_str()));
        if !ext.is_empty() {
            before(&mut body, SHEET_END, &format!("<extLst>{ext}</extLst>"));
        }
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n{body}")
    }

    /// The references to the tables of a sheet; the numbers go on through the workbook
    fn table_parts(&self, i: usize, sh: &Sheet) -> String {
        if sh.tables.is_empty() {
            return String::new();
        }
        let base: usize = self.book.sheets[..i].iter().map(|s| s.tables.len()).sum();
        let parts: String = (1..=sh.tables.len()).map(|k| format!(r#"<tablePart r:id="rIdTBL{}"/>"#, base + k)).collect();
        format!(r#"<tableParts count="{}">{parts}</tableParts>"#, sh.tables.len())
    }
}

/// For each sheet, the number of the drawing part it gets when it has none: a name no carried part
/// has (a sheet that was moved keeps the part it had)
fn new_drawings(book: &Book, carried: &Parts) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for i in 0..book.sheets.len() {
        let free = |n: &usize| {
            let name = format!("xl/drawings/drawingC{n}.xml");
            !out.contains(n) && !carried.iter().any(|(c, _)| *c == name)
        };
        let n = (i + 1..).find(free).unwrap_or(i + 1);
        out.push(n);
    }
    out
}

/// The legacy drawing and what sits on it (ECMA-376 18.3.1.99 `worksheet`: after `drawing`,
/// before `tableParts` and `extLst`): the VML of the comments, or the original's; the
/// header and footer pictures; embedded objects; form controls
fn legacy_elements(sh: &Sheet, plan: &LegacyPlan) -> String {
    let mut out = String::new();
    if !sh.comments.is_empty() {
        out.push_str(r#"<legacyDrawing r:id="rIdVML"/>"#);
    }
    for (kind, raw) in &plan.elements {
        let written = match kind.as_str() {
            "legacyDrawing" => sh.comments.is_empty() && plan.legacy.is_some(),
            "legacyDrawingHF" => plan.hf.is_some(),
            _ => true,
        };
        if written {
            out.push_str(raw);
        }
    }
    out
}

fn options<'o>() -> FileOptions<'o, ()> {
    FileOptions::default().compression_method(zip::CompressionMethod::Deflated)
}

/// The file being written. The parts are compressed on several threads: a part waits here until
/// enough text is collected, then all that wait are compressed at once and added in the order they
/// came
struct Package<W: Write + Seek> {
    zip: zip::ZipWriter<W>,
    pending: Vec<(String, String)>,
    len: usize,
}

impl<W: Write + Seek> Package<W> {
    fn put(&mut self, name: &str, data: &str) -> Result<(), String> {
        self.len += data.len();
        self.pending.push((name.to_string(), data.to_string()));
        if self.len > 48 << 20 {
            add_parts(&mut self.zip, std::mem::take(&mut self.pending), options())?;
            self.len = 0;
        }
        Ok(())
    }
}
