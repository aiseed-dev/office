//! **The page pictures** (docs/design/display-as-picture.ja.adoc, step 2).
//!
//! A docx is shown as the pages the PDF prints: `paper::page_leaves` makes
//! them from what the last layout kept (`page_src`), `paper::raster` draws each
//! with vello_cpu, and gpui only shows the picture. The editing marks (caret,
//! selection, IME underline, edit marks) are still drawn by the view, over
//! the pictures.

use crate::*;
use std::sync::Arc;

/// A page drawn at `bai` pixels per mm, as gpui keeps pictures (BGRA),
/// with faces made ready once for all the pages
pub(crate) fn picture(
    leaf: &paper::pdfw::Leaf,
    w_mm: f32,
    h_mm: f32,
    bai: f32,
    faces: &paper::raster::Faces,
) -> Option<Arc<gpui::RenderImage>> {
    let e = paper::raster::egaku_faces(leaf, w_mm, h_mm, bai, faces);
    let mut bgra = e.rgba;
    for p in bgra.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
    let buf = image::RgbaImage::from_raw(e.w, e.h, bgra)?;
    Some(Arc::new(gpui::RenderImage::new(vec![image::Frame::new(buf)])))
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
    pub(crate) fn pictures_ready(&mut self) -> bool {
        self.pictures_on() && self.pages_now().is_some()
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

    /// Page `k` drawn at `bai` pixels per mm. A page whose leaf is the one it was drawn from
    /// last time keeps its picture, so typing in a page draws that page again and not the
    /// pages around it
    pub(crate) fn page_picture(&mut self, k: usize, bai: f32) -> Option<(Arc<gpui::RenderImage>, f32, f32)> {
        let have = self.pic_gen == self.layout_gen && self.pic_leaves.is_some() && self.pic_have.as_ref().is_none_or(|h| h.contains(&k));
        let leaves = if have { self.pic_leaves.clone()? } else { self.pages_for(&std::iter::once(k).collect())? };
        let leaf = leaves.get(k)?;
        let src = self.page_src.as_ref()?;
        let whole = paper::Paper::from_page(&src.page);
        let (w, h) = leaf.size_mm.unwrap_or((whole.width_mm, whole.height_mm));
        let key = (k, (bai * 100.0).round() as u32);
        let fp = leaf.fingerprint().map(|f| f ^ self.pic_faces_key.rotate_left(17));
        if let Some(p) = self.pic_cache.get(&key) {
            if fp.is_some() && self.pic_fp.get(&key) == fp.as_ref() {
                return Some((p.clone(), w, h));
            }
        }
        let mut lap = paper::timing::Lap::new("page_picture");
        let pic = picture(leaf, w, h, bai, self.pic_faces.as_ref()?)?;
        lap.mark("raster");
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
        let view_from = self.scroll_mm;
        let view_to = self.scroll_mm + self.view_h_px / pxmm;
        let mut shown = std::collections::HashSet::new();
        // The pages to draw: those in the section shown and within one page of the window
        let mut visible: Vec<usize> = Vec::new();
        for (k, top) in tops.iter().enumerate() {
            if *top < from_mm - 0.01 || *top >= to_mm {
                continue;
            }
            let h = self.page_papers.get(k).map(|q| q.height_mm).unwrap_or(self.pg.h_mm);
            // One page of margin either way, so scrolling finds it ready
            if top + h < view_from - h || *top > view_to + h {
                continue;
            }
            visible.push(k);
        }
        // Their leaves in one go
        self.pages_for(&visible.iter().copied().collect());
        for k in visible {
            let top = &tops[k];
            if let Some((pic, w, h)) = self.page_picture(k, pxmm * scale) {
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
        self.pic_cache.retain(|(k, b), v| {
            let keep = *b == now && shown.contains(k);
            if !keep {
                drop.push(v.clone());
                fps.remove(&(*k, *b));
            }
            keep
        });
        paper
    }
}
