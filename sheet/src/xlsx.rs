//! xlsx(SpreadsheetML)の読み書き。
//! 読めないものは黙って落とさず `Report` に積む(ooxml と同じ作法)。
//!
//! **1枚が 6,670 行になったので持ち場で割った**(2026-08-10)。中身は
//! 1行も変えていない — 置き場だけ:
//!
//! - [`read`] xlsx を読む。原本の形をそのまま模型へ
//! - [`write`] xlsx を書く。**触っていない部品は原本から持ち越す**
//! - [`styles`] `styles.xml` の出し入れ
//! - [`theme`] `theme1.xml` の出し入れ(色の組そのものは模型の側)
//!
//! 外から見える名前(`read` `write` `write_with` `to_template` `Report`)は
//! ここに集めてある。呼ぶ側は `sheet::xlsx::…` のまま変わらない。

mod read;
mod shaperuns;
/// 壊れた zip から拾う(開いて修復)
mod repair;
/// `styles.xml` — セルの書式を索引で持つ仕組み
pub mod styles;
/// `theme1.xml` の読み書き
pub mod theme;
mod chart;
mod chart_read;
mod chart_cache;
mod pivot;
#[cfg(test)]
mod pivot_tests;
mod write;
/// Filling an Excel template in place, the other parts as they were
pub mod patch;

pub use chart_cache::refresh_read_charts;
pub use read::{ReadOptions, Report};
pub use repair::{salvage, Salvage};
pub use write::{renumber_anchors, renumber_sheet, to_template, write, write_with, write_with_report, WriteReport};

/// Reads an xlsx. The prefixes of newer functions (`_xlfn.XLOOKUP`) are taken off the
/// formulas, so the model holds the names that people see (`book::xlfn`).
pub fn read<R: std::io::Read + std::io::Seek>(src: R) -> Result<(book::Book, Report), String> {
    read_with(src, &ReadOptions::default())
}

/// [`read`] with [`ReadOptions`]
///
/// A file with a part that is not well-formed XML is refused, naming the part: what could be
/// read of it is shorter than the file, and must not be taken for the whole.
/// [`read_damaged_with`] reads such a file.
pub fn read_with<R: std::io::Read + std::io::Seek>(
    src: R,
    opts: &ReadOptions,
) -> Result<(book::Book, Report), String> {
    let (b, rep) = read_damaged_with(src, opts)?;
    if !rep.broken.is_empty() {
        return Err(book::package::message(&rep.broken));
    }
    Ok((b, rep))
}

/// Reads an xlsx, also one with faulty parts: [`Report::broken`] names them. The caller must
/// say so, and must not write what was read over the file.
pub fn read_damaged<R: std::io::Read + std::io::Seek>(src: R) -> Result<(book::Book, Report), String> {
    read_damaged_with(src, &ReadOptions::default())
}

/// [`read_damaged`] with [`ReadOptions`]
pub fn read_damaged_with<R: std::io::Read + std::io::Seek>(
    mut src: R,
    opts: &ReadOptions,
) -> Result<(book::Book, Report), String> {
    let mut bytes = Vec::new();
    src.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    let checked = book::package::read_checked(&bytes, |bytes| {
        let (mut b, rep) = read::read_with(std::io::Cursor::new(bytes), opts)?;
        strip_prefixes(&mut b);
        mark_dynamic_arrays(&mut b, bytes);
        b.sheets.iter_mut().for_each(|s| s.mark_spills());
        Ok((b, rep))
    });
    let (b, mut rep) = match checked.result {
        Ok(r) => r,
        Err(e) if checked.broken.is_empty() => return Err(e),
        Err(_) => return Err(book::package::message(&checked.broken)),
    };
    rep.broken = checked.broken;
    rep.repaired = checked.repaired;
    Ok((b, rep))
}

/// Dynamic arrays of Excel 365: a formula cell `<c cm="1"><f t="array" ref="A1:B2">` whose `cm` points at an
/// XLDAPR record in xl/metadata.xml is a spill (`Sheet::spills`), not a legacy CSE formula (`Sheet::cse`).
fn mark_dynamic_arrays(b: &mut book::Book, bytes: &[u8]) {
    use quick_xml::events::Event;
    use quick_xml::Reader;
    use std::io::Read;
    let Ok(mut zip) = zip::ZipArchive::new(std::io::Cursor::new(bytes)) else { return };
    let text = |zip: &mut zip::ZipArchive<std::io::Cursor<&[u8]>>, name: &str| {
        let mut s = String::new();
        zip.by_name(name).ok().and_then(|mut f| f.read_to_string(&mut s).ok()).map(|_| s)
    };
    let Some(rels) = text(&mut zip, "xl/_rels/workbook.xml.rels") else { return };
    let rels = read::parse_rels(&rels);
    let Some(meta) = rels
        .iter()
        .find(|(_, ty, _, ext)| !ext && ty.ends_with("/sheetMetadata"))
        .map(|(_, _, t, _)| read::resolve_book_target(t))
    else {
        return;
    };
    let Some(meta) = text(&mut zip, &meta) else { return };
    // The cell metadata records (1-based `cm`) that are dynamic arrays
    let mut types: Vec<String> = Vec::new();
    let mut future: Vec<(String, Vec<bool>)> = Vec::new();
    let mut cell_meta: Vec<Option<(usize, usize)>> = Vec::new();
    {
        let mut r = Reader::from_str(&meta);
        let mut buf = Vec::new();
        let (mut in_future, mut in_cell) = (None::<String>, false);
        loop {
            match r.read_event_into(&mut buf) {
                Ok(Event::Eof) | Err(_) => break,
                Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                    let n = e.name();
                    match read::local(n.as_ref()) {
                        b"metadataType" => types.push(read::attr(&e, "name").unwrap_or_default()),
                        b"futureMetadata" => {
                            let nm = read::attr(&e, "name").unwrap_or_default();
                            future.push((nm.clone(), Vec::new()));
                            in_future = Some(nm);
                        }
                        b"bk" if in_future.is_some() => {
                            if let Some(f) = future.last_mut() {
                                f.1.push(true);
                            }
                        }
                        b"dynamicArrayProperties" => {
                            let on = read::attr(&e, "fDynamic").map(|v| v == "1" || v == "true").unwrap_or(false);
                            if let Some(v) = future.last_mut().and_then(|f| f.1.last_mut()) {
                                *v = on;
                            }
                        }
                        b"cellMetadata" => in_cell = true,
                        b"bk" if in_cell => cell_meta.push(None),
                        b"rc" if in_cell => {
                            let t = read::attr(&e, "t").and_then(|v| v.parse().ok()).unwrap_or(0);
                            let v = read::attr(&e, "v").and_then(|v| v.parse().ok()).unwrap_or(0);
                            if let Some(slot) = cell_meta.last_mut().filter(|s| s.is_none()) {
                                *slot = Some((t, v));
                            }
                        }
                        _ => {}
                    }
                }
                Ok(Event::End(e)) => match read::local(e.name().as_ref()) {
                    b"futureMetadata" => in_future = None,
                    b"cellMetadata" => in_cell = false,
                    _ => {}
                },
                _ => {}
            }
            buf.clear();
        }
    }
    let dynamic: Vec<bool> = cell_meta
        .iter()
        .map(|m| {
            let Some((t, v)) = *m else { return false };
            let Some(name) = types.get(t.wrapping_sub(1)).filter(|n| n.as_str() == "XLDAPR") else { return false };
            future.iter().find(|(n, _)| n == name).and_then(|(_, bks)| bks.get(v)).copied().unwrap_or(true)
        })
        .collect();
    if !dynamic.iter().any(|d| *d) {
        return;
    }
    // Sheet name -> part, through workbook.xml and its relationships
    let Some(wb) = text(&mut zip, "xl/workbook.xml") else { return };
    let mut sheets: Vec<(String, String)> = Vec::new();
    {
        let mut r = Reader::from_str(&wb);
        let mut buf = Vec::new();
        loop {
            match r.read_event_into(&mut buf) {
                Ok(Event::Eof) | Err(_) => break,
                Ok(Event::Start(e)) | Ok(Event::Empty(e)) if read::local(e.name().as_ref()) == b"sheet" => {
                    let rid = read::attr(&e, "id").unwrap_or_default();
                    if let Some((_, _, t, _)) = rels.iter().find(|(id, _, _, ext)| *id == rid && !ext) {
                        sheets.push((read::attr_un(&e, "name").unwrap_or_default(), read::resolve_book_target(t)));
                    }
                }
                _ => {}
            }
            buf.clear();
        }
    }
    for (name, part) in sheets {
        let Some(sh) = b.sheets.iter_mut().find(|s| s.name == name) else { continue };
        let Some(xml) = text(&mut zip, &part) else { continue };
        let mut r = Reader::from_str(&xml);
        let mut buf = Vec::new();
        let mut cur: Option<(book::Pos, bool)> = None;
        loop {
            match r.read_event_into(&mut buf) {
                Ok(Event::Eof) | Err(_) => break,
                Ok(Event::Start(e)) | Ok(Event::Empty(e)) => match read::local(e.name().as_ref()) {
                    b"c" => {
                        let at = read::attr(&e, "r").and_then(|v| book::Pos::parse(&v));
                        let cm: usize = read::attr(&e, "cm").and_then(|v| v.parse().ok()).unwrap_or(0);
                        cur = at.map(|p| (p, cm >= 1 && dynamic.get(cm - 1).copied().unwrap_or(false)));
                    }
                    b"f" => {
                        if let (Some((at, true)), Some("array")) = (cur, read::attr(&e, "t").as_deref()) {
                            let Some(rf) = read::attr(&e, "ref") else { continue };
                            let (a, z) = rf.split_once(':').unwrap_or((rf.as_str(), rf.as_str()));
                            if let (Some(a), Some(z)) = (book::Pos::parse(a), book::Pos::parse(z)) {
                                if a == at && z.row >= a.row && z.col >= a.col && sh.cells.get(&at).is_some_and(|c| c.formula.is_some()) {
                                    sh.cse.remove(&at);
                                    sh.spills.insert(at, (z.row - a.row + 1, z.col - a.col + 1));
                                }
                            }
                        }
                    }
                    _ => {}
                },
                Ok(Event::End(e)) if read::local(e.name().as_ref()) == b"c" => cur = None,
                _ => {}
            }
            buf.clear();
        }
    }
}

/// The formulas of the cells, of the conditional formats and of the data validations
fn strip_prefixes(b: &mut book::Book) {
    use book::xlfn::strip;
    for sh in &mut b.sheets {
        for c in sh.cells.values_mut() {
            if let Some(f) = &mut c.formula {
                if f.contains("_xl") {
                    *f = strip(f);
                }
            }
        }
        for r in &mut sh.cond {
            if let book::CondKind::Formula(f) | book::CondKind::Cell(_, f) = &mut r.kind {
                *f = strip(f);
            }
        }
        for v in &mut sh.validations {
            v.formula = strip(&v.formula);
            v.formula2 = strip(&v.formula2);
        }
    }
}

#[cfg(test)]
mod tests;

/// One sample of each picture format (for the tests of the other writers)
#[cfg(test)]
pub(crate) fn tests_picture_samples() -> Vec<(&'static str, &'static str, Vec<u8>)> {
    tests::picture_formats::samples()
}
