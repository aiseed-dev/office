//! **The page pictures** (docs/design/display-as-picture.ja.adoc, step 2).
//!
//! A docx is shown as the pages the PDF prints: `paper::page_leaves` makes
//! them from what the last layout kept (`page_src`), `paper::raster` draws each
//! with vello_cpu, and gpui only shows the picture. The editing marks (caret,
//! selection, IME underline, edit marks) are still drawn by the view, over
//! the pictures.

use crate::*;
use std::sync::Arc;

/// A page drawn at `w_ratio` pixels per mm, as gpui keeps pictures (BGRA),
/// with faces made ready once for all the pages
pub(crate) fn picture(
    leaf: &paper::pdfw::Leaf,
    w_mm: f32,
    h_mm: f32,
    w_ratio: f32,
    faces: &paper::raster::Faces,
) -> Option<Arc<gpui::RenderImage>> {
    let e = paper::raster::render_faces(leaf, w_mm, h_mm, w_ratio, faces);
    let mut bgra = e.rgba;
    for p in bgra.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
    let buf = image::RgbaImage::from_raw(e.w, e.h, bgra)?;
    Some(Arc::new(gpui::RenderImage::new(vec![image::Frame::new(buf)])))
}

/// [`picture`] for a page that was drawn before: the part of it that did not change is taken from
/// the last picture (`old`, made from the items `was`) and only the part around the edit is drawn
/// again. `None` when the page cannot be done that way
///
/// With `rows` (mm from the top of the page), only the part of it in those rows is drawn; the last
/// answer says whether that was all of it. When it was not, the picture is good for the rows and
/// the items are not its own
pub(crate) fn picture_again(
    leaf: &paper::pdfw::Leaf,
    w_mm: f32,
    h_mm: f32,
    w_ratio: f32,
    faces: &paper::raster::Faces,
    old: &gpui::RenderImage,
    was: &paper::raster::Items,
    rows: Option<(f32, f32)>,
) -> Option<(Arc<gpui::RenderImage>, paper::raster::Items, bool)> {
    let size = old.size(0);
    let prev = old.as_bytes(0)?;
    let (bgra, items, complete) = paper::raster::render_again(was, prev, leaf, w_mm, h_mm, w_ratio, faces, rows)?;
    let buf = image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, bgra)?;
    Some((Arc::new(gpui::RenderImage::new(vec![image::Frame::new(buf)])), items, complete))
}

impl Writer {
    /// Whether the document is shown as page pictures: a docx, or an .adoc
    /// edited on its pages, on stacked pages (not the flowing view, the
    /// two-page spread or vertical text).
    /// `page_pictures = "0"` in settings.toml turns them off
    pub(crate) fn pictures_on(&self) -> bool {
        // Read once: the settings file is on disk, and this is asked at
        // every draw
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        self.sheets()
            && self.page_src.is_some()
            && *ON.get_or_init(|| ui::settings::get("page_pictures").is_none_or(|v| v.trim() != "0"))
    }

    /// Whether the pages are drawn as pictures this time: they are on, and
    /// the pages could be made. When they could not (a header font that
    /// cannot be read, say), the view draws the page itself rather than
    /// showing blank paper
    ///
    /// Only the pages in view (and one either side) are made: the whole document would make a
    /// key in a long document cost as much as the document is long
    pub(crate) fn pictures_ready(&mut self, pxmm: f32, from_mm: f32, to_mm: f32) -> bool {
        if !self.pictures_on() {
            return false;
        }
        let visible = self.visible_pages(pxmm, from_mm, to_mm);
        self.pages_for(&visible).is_some()
    }

    /// The pages to draw: those in the section shown (`from_mm..to_mm`) and within one page of
    /// the window
    pub(crate) fn visible_pages(&self, pxmm: f32, from_mm: f32, to_mm: f32) -> std::collections::BTreeSet<usize> {
        let view_from = self.scroll_mm;
        let view_to = self.scroll_mm + self.view_h_px / pxmm;
        let mut visible = std::collections::BTreeSet::new();
        for (k, top) in self.page_tops.iter().enumerate() {
            if *top < from_mm - 0.01 || *top >= to_mm {
                continue;
            }
            let h = self.page_papers.get(k).map(|q| q.height_mm).unwrap_or(self.pg.h_mm);
            // One page of margin either way, so scrolling finds it ready
            if top + h < view_from - h || *top > view_to + h {
                continue;
            }
            visible.insert(k);
        }
        visible
    }

    /// Give back to the GPU the pictures that are no longer shown
    pub(crate) fn release_pictures(&mut self, window: &mut Window, cx: &mut App) {
        let mut gone = std::mem::take(&mut self.pic_drop);
        if let Some(c) = self.code.as_mut() {
            gone.append(&mut c.drop_later);
        }
        for img in gone {
            cx.drop_image(img, Some(window));
        }
    }

    /// **The PDF of a docx is written from the same pages as the screen**
    /// (step 4): `pdfw` writes the leaves the page pictures are drawn from,
    /// with the handwritten strokes on top, so shapes, text boxes and
    /// cropped pictures come out as they are shown, and only the letters
    /// used are embedded. `None` when this path does not apply (a document
    /// of this app, vertical text, or no layout yet), and the older writer
    /// is used
    pub(crate) fn write_pdf_pages(&self, p: &std::path::Path) -> Option<Result<(), String>> {
        if self.native || self.page.vertical {
            return None;
        }
        let src = self.page_src.as_ref()?;
        let mut leaves = match paper::page_leaves(src) {
            Ok(v) => v,
            Err(e) => return Some(Err(e)),
        };
        let whole = paper::Paper::from_page(&src.page);
        paper::pdfw::put_ink(&mut leaves, &self.doc.ink, whole.height_mm);
        // File > Print writes only the pages chosen; every other export writes all
        if let Some(keep) = &self.pdf_pages {
            let mut at = 0usize;
            leaves.retain(|_| {
                at += 1;
                keep.contains(&(at - 1))
            });
        }
        let fonts = src.font_bytes();
        Some(typeset::atomic::save(p, |f| {
            paper::pdfw::write_pages_fonts(
                &leaves,
                whole.width_mm,
                whole.height_mm,
                &fonts,
                std::io::BufWriter::new(f),
            )
        }))
    }

    /// The pages of the last layout, all of them, made once per layout
    pub(crate) fn pages_now(&mut self) -> Option<Arc<Vec<paper::pdfw::Leaf>>> {
        self.pages_with(None)
    }

    /// The pages of the last layout with the content of the pages in `want` (0 based). The
    /// other pages are empty leaves of their size. The document view asks for the pages it
    /// shows, so that a key in a long document does not make every page
    pub(crate) fn pages_for(&mut self, want: &std::collections::BTreeSet<usize>) -> Option<Arc<Vec<paper::pdfw::Leaf>>> {
        self.pages_with(Some(want))
    }

    fn pages_with(&mut self, want: Option<&std::collections::BTreeSet<usize>>) -> Option<Arc<Vec<paper::pdfw::Leaf>>> {
        let ink = (self.doc.ink.len(), self.doc.ink.iter().map(|s| s.points.len()).sum::<usize>());
        let fresh = self.pic_gen == self.layout_gen && self.pic_leaves.is_some() && self.pic_ink == ink;
        let covered = fresh
            && match (&self.pic_have, want) {
                (None, _) => true,
                (Some(have), Some(w)) => w.is_subset(have),
                (Some(_), None) => false,
            };
        if !covered {
            let mut lap = paper::timing::Lap::new("pages_now");
            // Scrolling to a page not made yet adds it to the ones made for this layout, so
            // that a few pages scrolled over do not make the leaves each time
            let union: Option<std::collections::BTreeSet<usize>> = match (want, &self.pic_have) {
                (Some(w), Some(h)) if fresh && w.len() + h.len() <= 16 => Some(w.union(h).copied().collect()),
                (Some(w), _) => Some(w.clone()),
                (None, _) => None,
            };
            let want = union.as_ref();
            self.pic_gen = self.layout_gen;
            self.pic_ink = ink;
            // The pictures of the layout before stay: a page whose leaf has the same
            // fingerprint keeps its picture (`page_picture`)
            // The strokes are put on the leaves here, so the page pictures (the document view and the
            // print preview) and the PDF all draw them from `put_ink`
            self.pic_leaves = self.page_src.as_ref().and_then(|s| paper::page_leaves_only(s, want).ok()).map(|mut leaves| {
                let height = paper::Paper::from_page(&self.page_src.as_ref().unwrap().page).height_mm;
                paper::pdfw::put_ink(&mut leaves, &self.doc.ink, height);
                Arc::new(leaves)
            });
            self.pic_have = want.cloned();
            lap.mark("page_leaves+ink");
            // The faces once per layout, not once per page picture; the same ones as the
            // layout before when the list of faces is the same
            let key = self.page_src.as_ref().map_or(0, |s| {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                s.font_names().hash(&mut h);
                s.font.len().hash(&mut h);
                s.run_fonts.iter().map(|(_, b)| b.len()).collect::<Vec<_>>().hash(&mut h);
                h.finish()
            });
            if self.pic_faces.is_none() || key != self.pic_faces_key {
                self.pic_faces = self.page_src.as_ref().map(|s| s.faces());
            }
            self.pic_faces_key = key;
            lap.mark("faces");
        }
        self.pic_leaves.clone()
    }

    /// Page `k` drawn at `w_ratio` pixels per mm. A page whose leaf is the one it was drawn from
    /// last time keeps its picture, so typing in a page draws that page again and not the
    /// pages around it
    ///
    /// With `allow_stale`, a page that has a picture of an earlier layout is given that picture
    /// as it is and `pic_stale` is set: the caller draws it again a moment later. A page out of
    /// the window need not be drawn in the frame of a key, which shows the page being typed in
    pub(crate) fn page_picture(&mut self, k: usize, w_ratio: f32, allow_stale: bool) -> Option<(Arc<gpui::RenderImage>, f32, f32)> {
        self.page_picture_rows(k, w_ratio, allow_stale, None)
    }

    /// [`page_picture`](Self::page_picture) with `rows`: the stretch of the page that is in view
    /// (mm from its top). A page that changed in a part larger than the rows is drawn for the
    /// rows only and `pic_stale` is set, so that it is drawn whole a moment later. That is what
    /// a key that moves all the lines of a page costs less
    pub(crate) fn page_picture_rows(
        &mut self,
        k: usize,
        w_ratio: f32,
        allow_stale: bool,
        rows: Option<(f32, f32)>,
    ) -> Option<(Arc<gpui::RenderImage>, f32, f32)> {
        let have = self.pic_gen == self.layout_gen && self.pic_leaves.is_some() && self.pic_have.as_ref().is_none_or(|h| h.contains(&k));
        let leaves = if have { self.pic_leaves.clone()? } else { self.pages_for(&std::iter::once(k).collect())? };
        let leaf = leaves.get(k)?;
        let src = self.page_src.as_ref()?;
        let whole = paper::Paper::from_page(&src.page);
        let (w, h) = leaf.size_mm.unwrap_or((whole.width_mm, whole.height_mm));
        let key = (k, (w_ratio * 100.0).round() as u32);
        let fp = leaf.fingerprint().map(|f| f ^ self.pic_faces_key.rotate_left(17));
        if let Some(p) = self.pic_cache.get(&key) {
            if fp.is_some() && self.pic_fp.get(&key) == fp.as_ref() {
                let p = p.clone();
                // The whole picture is there: the one drawn for the rows is not needed
                if let Some((part, _, _)) = self.pic_part.remove(&key) {
                    self.pic_drop.push(part);
                }
                return Some((p, w, h));
            }
            if allow_stale {
                if paper::timing::on() {
                    eprintln!("[timing] page {k} is out of the window: left as it was for now");
                }
                self.pic_stale = true;
                return Some((p.clone(), w, h));
            }
            // Drawn for the rows in view, and the rows are still in it
            if let (Some((part, pfp, (r0, r1))), Some((q0, q1)), Some(f)) = (self.pic_part.get(&key), rows, fp) {
                if *pfp == f && *r0 <= q0 && q1 <= *r1 {
                    self.pic_stale = true;
                    return Some((part.clone(), w, h));
                }
            }
        }
        let mut lap = paper::timing::Lap::new("page_picture");
        let faces = self.pic_faces.as_ref()?;
        // A page that was drawn before changes in a part of it only (a key typed in a line).
        // Only for the rows in view when the picture is going to be drawn whole a moment later
        let rows = rows.filter(|_| fp.is_some());
        let again = match (self.pic_cache.get(&key), self.pic_items.get(&key)) {
            (Some(old), Some(was)) => picture_again(leaf, w, h, w_ratio, faces, old, was, rows),
            _ => None,
        };
        let pic = match again {
            Some((pic, _, false)) => {
                // Not the whole picture: kept apart, and the page is drawn whole later
                lap.mark("raster (the rows in view)");
                if let (Some(f), Some(r)) = (fp, rows) {
                    if let Some((old, _, _)) = self.pic_part.insert(key, (pic.clone(), f, r)) {
                        self.pic_drop.push(old);
                    }
                }
                self.pic_stale = true;
                return Some((pic, w, h));
            }
            Some((pic, items, true)) => {
                self.pic_items.insert(key, items);
                lap.mark("raster (the part changed)");
                pic
            }
            None => {
                let pic = picture(leaf, w, h, w_ratio, faces)?;
                match paper::raster::items_of(leaf, w, h, w_ratio) {
                    Some(items) => {
                        self.pic_items.insert(key, items);
                    }
                    None => {
                        self.pic_items.remove(&key);
                    }
                }
                lap.mark("raster");
                pic
            }
        };
        if let Some((part, _, _)) = self.pic_part.remove(&key) {
            self.pic_drop.push(part);
        }
        if let Some(old) = self.pic_cache.insert(key, pic.clone()) {
            self.pic_drop.push(old);
        }
        match fp {
            Some(f) => {
                self.pic_fp.insert(key, f);
            }
            None => {
                self.pic_fp.remove(&key);
            }
        }
        Some((pic, w, h))
    }

    /// Put the pictures of the pages that can be seen (and one page either
    /// side) on the paper, each at the top the stacked layout gives it.
    /// `from_mm`..`to_mm` is the section shown
    pub(crate) fn put_page_pictures(
        &mut self,
        mut paper: gpui::Div,
        pxmm: f32,
        scale: f32,
        from_mm: f32,
        to_mm: f32,
    ) -> gpui::Div {
        let tops = self.page_tops.clone();
        let mut shown = std::collections::HashSet::new();
        let visible = self.visible_pages(pxmm, from_mm, to_mm);
        // Their leaves in one go
        self.pages_for(&visible);
        // A key lays the pages out again: the page being typed in is drawn at once, the pages
        // out of the window a moment later (the window shows what a draw of the whole gives)
        let (view_from, view_to) = (self.scroll_mm, self.scroll_mm + self.view_h_px / pxmm);
        let fresh = self.lay_at.elapsed() >= std::time::Duration::from_millis(150);
        for k in visible {
            let top = &tops[k];
            let h = self.page_papers.get(k).map(|q| q.height_mm).unwrap_or(self.pg.h_mm);
            let in_window = top + h >= view_from && *top <= view_to;
            // The rows of this page in view, a little more either side (mm from its top). In the
            // frame of a key a page that moved is drawn for these only
            let rows = (in_window && !fresh).then(|| ((view_from - top - 15.0).max(0.0), (view_to - top + 15.0).min(h)));
            if let Some((pic, w, h)) = self.page_picture_rows(k, pxmm * scale, !in_window && !fresh, rows) {
                shown.insert(k);
                paper = paper.child(
                    gpui::img(pic).absolute().left(px(0.0)).top(px(top * pxmm)).w(px(w * pxmm)).h(px(h * pxmm)),
                );
            }
        }
        // Only the pages shown (and one either side) stay, at this zoom:
        // a long document scrolled through, or zoomed, keeps no more
        let now = ((pxmm * scale) * 100.0).round() as u32;
        let drop = &mut self.pic_drop;
        let fps = &mut self.pic_fp;
        let items = &mut self.pic_items;
        self.pic_cache.retain(|(k, b), v| {
            let keep = *b == now && shown.contains(k);
            if !keep {
                drop.push(v.clone());
                fps.remove(&(*k, *b));
                items.remove(&(*k, *b));
            }
            keep
        });
        self.pic_part.retain(|(k, b), v| {
            let keep = *b == now && shown.contains(k);
            if !keep {
                drop.push(v.0.clone());
            }
            keep
        });
        paper
    }
}
