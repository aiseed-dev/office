//! The pictures and shapes that lie on the grid. They take no mouse events: the cells below them
//! stay in reach, and the frames of the selected ones come over them.
use super::{draws_with_vello, shape_png};
use crate::shapetext::ShapeRef;
use crate::*;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// The place in the stack: (made here, z, a picture). The ones read from the file keep the file's
/// order (the first at the bottom, ECMA-376 Part 1 §20.5.2.35, §19.3.1.45); the ones made here
/// come after, shapes then pictures, the order the xlsx writer uses
type Stack = (u8, u32, u8);

/// More entries than this in a cache of pictures and it is emptied: each step of Undo clones the
/// drawings, which makes new keys
const CACHE_LIMIT: usize = 64;

fn hash_of(x: impl Hash) -> usize {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    x.hash(&mut h);
    h.finish() as usize
}

fn format_of(data: &[u8]) -> gpui::ImageFormat {
    if book::image_format::is_svg(data) {
        gpui::ImageFormat::Svg
    } else if data.starts_with(&[0xFF, 0xD8]) {
        gpui::ImageFormat::Jpeg
    } else if data.starts_with(b"GIF8") {
        gpui::ImageFormat::Gif
    } else if data.starts_with(b"BM") {
        gpui::ImageFormat::Bmp
    } else {
        gpui::ImageFormat::Png
    }
}

fn image_at(src: Arc<gpui::Image>, [x, y, w, h]: [f32; 4]) -> gpui::AnyElement {
    gpui::img(src).absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h)).into_any_element()
}

impl Calc {
    /// Every picture and shape whose anchor cell is in view, the lowest first
    pub(super) fn drawings(&self, window: &mut Window) -> Vec<gpui::AnyElement> {
        let sh = self.sheet();
        let mut all: Vec<(Stack, gpui::AnyElement)> = Vec::new();
        for (i, im) in sh.images.iter().chain(&sh.images_new).enumerate() {
            let stack = if i < sh.images.len() { (0, im.z, 1) } else { (1, 0, 1) };
            all.extend(self.picture(im).map(|el| (stack, el)));
        }
        for (i, sp) in sh.shapes.iter().chain(&sh.shapes_new).enumerate() {
            let (stack, target) = match i.checked_sub(sh.shapes.len()) {
                None => ((0, sp.z, 0), ShapeRef::Read(i)),
                Some(new) => ((1, 0, 0), ShapeRef::New(new)),
            };
            all.extend(self.shape(sp, target, window).into_iter().map(|el| (stack, el)));
        }
        if self.img_cache.borrow().len() > CACHE_LIMIT {
            self.img_cache.borrow_mut().clear();
        }
        if self.cut_pictures.borrow().len() > CACHE_LIMIT {
            self.cut_pictures.borrow_mut().clear();
        }
        all.sort_by_key(|(stack, _)| *stack);
        all.into_iter().map(|(_, el)| el).collect()
    }

    /// Pictures scale with the zoom as the cells do
    fn picture(&self, im: &book::SheetImage) -> Option<gpui::AnyElement> {
        let (x, y) = self.cell_origin_px(im.at)?;
        let z = self.zoom;
        let (x, y) = (x + im.dx_px * z, y + im.dy_px * z);
        let size = (im.width_px * z, im.height_px * z);
        let key = im.data.as_ptr() as usize;
        if im.look.is_whole() {
            let mut cache = self.img_cache.borrow_mut();
            let src = cache.entry(key).or_insert_with(|| Arc::new(gpui::Image::from_bytes(format_of(&im.data), im.data.clone())));
            return Some(image_at(src.clone(), [x, y, size.0, size.1]));
        }
        // A picture that is cut or turned is made anew for its size
        let key = hash_of((key, format!("{:?}{size:?}", im.look)));
        let mut cache = self.cut_pictures.borrow_mut();
        let made = cache.entry(key).or_insert_with(|| {
            let (png, at) = paper::svg::cut_and_turned(&im.data, &im.look, size, 2.0)?;
            Some((Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, png)), at))
        });
        let (src, [dx, dy, w, h]) = made.clone()?;
        Some(image_at(src, [x + dx, y + dy, w, h]))
    }

    /// A shape and its text. Shapes scale with the zoom as the cells do: position, size, outline
    /// width and the text inside
    fn shape(&self, sp: &book::SheetShape, target: ShapeRef, window: &mut Window) -> Vec<gpui::AnyElement> {
        let Some((x, y)) = self.cell_origin_px(sp.at) else { return Vec::new() };
        let z = self.zoom;
        let mut sp = sp.clone();
        for v in [&mut sp.dx_px, &mut sp.dy_px, &mut sp.width_px, &mut sp.height_px, &mut sp.line_w] {
            *v *= z;
        }
        let (x, y) = (x + sp.dx_px, y + sp.dy_px);
        let mut out = vec![self.shape_outline(&sp, x, y)];
        // While its text is edited the shape shows the editor's text, selection and caret
        let editing = self.shape_text_active() && self.shape_edit.as_ref().is_some_and(|e| e.target == target);
        // Turned text and text that runs down are a picture made by the paper's own routine (gpui
        // cannot turn letters)
        let down = sp.text_fmt.vertical || sp.text_fmt.upright;
        let turned = down || (sp.rot.rem_euclid(360.0) > 0.01 && !editing);
        if !turned && (sp.text.is_some() || editing) {
            let live = if editing { self.live_shape(target) } else { None };
            let mut shown = live.unwrap_or_else(|| sp.clone());
            (shown.width_px, shown.height_px) = (sp.width_px, sp.height_px);
            let editor = editing.then(|| {
                let ed = &self.prompt.as_ref().unwrap().1;
                (ed.selection(), ed.marked_range(), ed.cursor())
            });
            out.extend(self.shape_text_screen(window, &shown, (x, y, sp.width_px, sp.height_px), editor));
        } else if let Some(shown) = self.live_shape(target).filter(|s| s.text.is_some()) {
            if let Some((img, side)) = self.shape_text_picture(&shown) {
                let at = [x + (sp.width_px - side) / 2.0, y + (sp.height_px - side) / 2.0, side, side];
                out.push(image_at(img, at));
            }
        }
        out
    }

    /// The drawing of a shape without its text. It is made for the size it is shown at, so it
    /// stays sharp when it is enlarged
    fn shape_outline(&self, sp: &book::SheetShape, x: f32, y: f32) -> gpui::AnyElement {
        // The picture is wider on every side, for what a turn or a shadow adds
        let pad = sp.pad();
        let svg = sp.to_svg();
        // gpui draws the SVG; with `OFFICEWORK_ZUKEI=vello` the picture is a PNG made by vello.
        // The key is that of the SVG either way: one run of the program uses only one of the two
        let mut cache = self.img_cache.borrow_mut();
        let src = cache.entry(hash_of(&svg)).or_insert_with(|| {
            let (format, bytes) = match draws_with_vello().then(|| shape_png(sp, pad)).flatten() {
                Some(png) => (gpui::ImageFormat::Png, png),
                None => (gpui::ImageFormat::Svg, svg.into_bytes()),
            };
            Arc::new(gpui::Image::from_bytes(format, bytes))
        });
        let (w, h) = (sp.width_px.max(4.0) + pad * 2.0, sp.height_px.max(4.0) + pad * 2.0);
        image_at(src.clone(), [x - pad, y - pad, w, h])
    }
}
