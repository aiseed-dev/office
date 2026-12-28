//! The workbook as a save can write it: objects that no original file carries become objects of
//! this program.
use super::*;
use book::{ReadChart, SheetImage, SheetShape, DETACHED_Z};

/// The workbook to write in place of `book`, when a save cannot write `book` as it is. One step at
/// a time: [`write_with`] asks again with the result
pub(super) fn writable<R: Read + Seek>(book: &Book, original: Option<&mut R>) -> Option<Book> {
    // A large-table sheet is written as ordinary cells
    if book.has_data() {
        return Some(book.expanded().into_owned());
    }
    // A picture without data (a `.sheet.adoc` named a file that could not be read) is left
    // out: an empty part would be a broken picture. [`write_with_report`] names it
    if book.sheets.iter().any(|s| s.images.iter().chain(&s.images_new).any(|i| i.data.is_empty())) {
        return Some(changed(book, |s| {
            s.images.retain(|i| !i.data.is_empty());
            s.images_new.retain(|i| !i.data.is_empty());
        }));
    }
    let carried = original.is_some();
    let orphans = original.map(|r| sheets_not_in(book, r)).unwrap_or_default();
    if !orphans.is_empty() {
        return Some(with_orphans(book, orphans));
    }
    // A picture or shape whose anchor is no longer in the file (a save took it out and an Undo
    // brought it back) is written like one made in the app
    if book.sheets.iter().any(|s| s.images.iter().any(loose_image) || s.shapes.iter().any(loose_shape)) {
        return Some(changed(book, |s| {
            let gone = s.images.extract_if(.., |i| loose_image(i));
            s.images_new.extend(gone.map(|i| SheetImage { z: 0, ..i }));
            let gone = s.shapes.extract_if(.., |p| loose_shape(p));
            s.shapes_new.extend(gone.map(|p| SheetShape { z: 0, ..p }));
        }));
    }
    // Without the original file nothing carries the shapes that were read
    // (from an adoc book, or an xlsx saved on its own), so they are written
    // like the ones made in the app
    // (The pictures the same: they came with the file read and are not carried either)
    if !carried && book.sheets.iter().any(|s| !s.shapes.is_empty() || !s.images.is_empty()) {
        for (i, sh) in book.sheets.iter().enumerate() {
            forget_anchors(i, sh);
        }
        return Some(changed(book, |s| {
            s.shapes_new.splice(0..0, std::mem::take(&mut s.shapes));
            s.images_new.splice(0..0, std::mem::take(&mut s.images));
        }));
    }
    None
}

fn changed(book: &Book, change: impl FnMut(&mut Sheet)) -> Book {
    let mut own = book.clone();
    own.sheets.iter_mut().for_each(change);
    own
}

fn loose_image(i: &SheetImage) -> bool {
    i.z == DETACHED_Z
}

fn loose_shape(p: &SheetShape) -> bool {
    p.z == DETACHED_Z && p.chart_part == 0 && p.read_chart == 0
}

/// The sheets that the file does not hold any more (deleted, saved, and brought back by Undo):
/// the file has no drawing to carry for them, so their pictures, shapes and charts are written
/// like ones made in the app, and the model hears that their anchors are not the file's
fn with_orphans(book: &Book, orphans: Vec<usize>) -> Book {
    let mut own = book.clone();
    for i in orphans {
        let s = &mut own.sheets[i];
        let top = last_anchor(s).unwrap_or(0);
        ANCHOR_MAP.with(|m| m.borrow_mut().push((i, vec![None; top as usize + 1])));
        s.images_new.splice(0..0, std::mem::take(&mut s.images));
        let (charts, read): (Vec<_>, Vec<_>) = std::mem::take(&mut s.shapes).into_iter().partition(|p| p.read_chart != 0);
        s.shapes = charts;
        s.shapes_new.splice(0..0, read);
        s.read_charts.iter_mut().for_each(|c| c.z = DETACHED_Z);
    }
    own
}

/// The highest number of an anchor that the model keeps for the objects read from the file
fn last_anchor(s: &Sheet) -> Option<u32> {
    let all = s.images.iter().map(|x| x.z).chain(s.shapes.iter().map(|x| x.z)).chain(s.read_charts.iter().map(|x| x.z));
    all.filter(|&z| z < DETACHED_Z).max()
}

/// The file written holds the objects of the sheet as this program's own, so the numbers the model
/// keeps for them go: the next save, which reads this file as the original, writes them
/// again from the model and not from the drawing it takes them out of. Those of the charts stay
fn forget_anchors(i: usize, sh: &Sheet) {
    let Some(top) = last_anchor(sh) else { return };
    let mut map: Vec<Option<u32>> = vec![None; top as usize + 1];
    let charts = sh.read_charts.iter().map(|c| c.z);
    let drawn = sh.shapes.iter().filter(|p| p.chart_part != 0 || p.read_chart != 0).map(|p| p.z);
    for z in charts.chain(drawn) {
        if let Some(m) = map.get_mut(z as usize) {
            *m = Some(z);
        }
    }
    ANCHOR_MAP.with(|m| m.borrow_mut().push((i, map)));
}

/// The sheets of `book` with drawings read from a file that are not in the workbook `src`
fn sheets_not_in<R: Read + Seek>(book: &Book, src: &mut R) -> Vec<usize> {
    let drawn = |s: &Sheet| {
        !s.images.is_empty()
            || s.shapes.iter().any(|p| p.read_chart == 0)
            || s.read_charts.iter().any(|c| !c.deleted && c.z != DETACHED_Z)
    };
    if !book.sheets.iter().any(drawn) {
        return Vec::new();
    }
    let mut wb = String::new();
    if let Ok(mut z) = zip::ZipArchive::new(&mut *src) {
        if let Ok(mut f) = z.by_name("xl/workbook.xml") {
            let _ = f.read_to_string(&mut wb);
        }
    }
    let _ = src.seek(std::io::SeekFrom::Start(0));
    if wb.is_empty() {
        return Vec::new();
    }
    let from = SheetPlan::new(book, &wb, "").from;
    (0..book.sheets.len()).filter(|&i| from[i].is_none() && drawn(&book.sheets[i])).collect()
}

/// Whether a save writes objects of this sheet itself (made in the app, or not in the file any
/// more), besides the drawing it carries
pub(super) fn has_own_objects(sh: &Sheet) -> bool {
    !sh.images_new.is_empty() || !sh.shapes_new.is_empty() || sh.read_charts.iter().any(is_loose_chart)
}

/// A chart read from a file whose anchor is not in the file any more: it is written again from the
/// text of its part
pub(super) fn is_loose_chart(c: &ReadChart) -> bool {
    c.z == DETACHED_Z && !c.deleted && !c.xml.is_empty()
}
