//! **SVG pictures, drawn.** The engine and the PDF writer draw pictures from pixels (png, jpeg,
//! ...), so an SVG picture is turned into a png here, at the size it is shown, in the copy of the
//! document that screen and print draw ([`crate::compose_doc`]). The document itself keeps the
//! SVG, which a save writes back as it was.
//!
//! The drawing is `resvg`, the package typst's renderer already brings.

use resvg::{tiny_skia, usvg};
use std::sync::Arc;

/// Pixels per millimetre of the png: 300 dpi, at most [`MAX_SIDE`] pixels on a side
const PX_PER_MM: f32 = 300.0 / 25.4;
const MAX_SIDE: f32 = 3000.0;

/// The face the text of a picture is drawn with: the default face of the engine (the same one
/// the layout falls back to), with the name it goes by
fn fonts() -> Option<(Arc<usvg::fontdb::Database>, String)> {
    static DB: std::sync::OnceLock<Option<(Arc<usvg::fontdb::Database>, String)>> = std::sync::OnceLock::new();
    DB.get_or_init(|| {
        let fam = typeset::font::default_family("ja")?;
        let bytes = typeset::font::load(fam).ok()?;
        let mut db = usvg::fontdb::Database::new();
        db.load_font_data(bytes);
        let name = db.faces().next()?.families.first()?.0.clone();
        Some((Arc::new(db), name))
    })
    .clone()
}

/// The face of a named font (as the print resolves it, with its bold and italic face) plus the
/// default face for the characters it lacks, with the name the text of a picture goes by.
/// Kept per font, since loading a face takes a while.
fn fonts_of(name: Option<&str>, bold: bool, italic: bool) -> Option<(Arc<usvg::fontdb::Database>, String)> {
    type Cache = std::collections::HashMap<(String, bool, bool), Option<(Arc<usvg::fontdb::Database>, String)>>;
    static DBS: std::sync::Mutex<Option<Cache>> = std::sync::Mutex::new(None);
    let key = (name.unwrap_or_default().to_string(), bold, italic);
    if let Some(hit) = DBS.lock().ok()?.get_or_insert_with(Default::default).get(&key) {
        return hit.clone();
    }
    let built = (|| {
        let (fam, _) = typeset::font::for_document(name).ok()?;
        let fam = typeset::font::face_for_weight(&fam.name, bold, italic).unwrap_or(fam);
        let mut db = usvg::fontdb::Database::new();
        db.load_font_data(typeset::font::load(fam).ok()?);
        let chosen = db.faces().find(|f| f.index == fam.index).or_else(|| db.faces().next())?;
        let family = chosen.families.first()?.0.clone();
        // The default face stands in for what the chosen one has no glyph for
        if let Some(def) = typeset::font::default_family("ja").filter(|d| d.path != fam.path) {
            if let Ok(bytes) = typeset::font::load(def) {
                db.load_font_data(bytes);
            }
        }
        Some((Arc::new(db), family))
    })();
    DBS.lock().ok()?.get_or_insert_with(Default::default).insert(key, built.clone());
    built
}

/// Options for drawing an SVG that came from outside. An SVG may name a file in
/// `<image href="...">`, and usvg's default would read it from disk (any path, even
/// `/dev/zero` or a FIFO), and the picture would then leave the machine when the user saves.
/// So files are never read; an image embedded as a `data:` URL still works.
fn options_without_files() -> usvg::Options<'static> {
    let mut opt = usvg::Options::default();
    opt.image_href_resolver.resolve_string = Box::new(|_, _| None);
    opt
}

/// A png of an SVG document, drawn to fill a box of `w_mm` by `h_mm` (a box with no size is
/// drawn at the size the SVG gives, at 192 dpi). `None` when the SVG cannot be read
pub fn png_of(data: &[u8], w_mm: f32, h_mm: f32) -> Option<Vec<u8>> {
    png_of_font(data, w_mm, h_mm, None)
}

/// A picture as it is cut and turned on a sheet: a png, and its box when the picture shows in a box
/// of `w` by `h` px at (0, 0) (a turned picture reaches out of that). `dots` is the number of dots
/// of the png for a px
pub fn cut_and_turned(data: &[u8], look: &book::PictureLook, (w, h): (f32, f32), dots: f32) -> Option<(Vec<u8>, [f32; 4])> {
    if !(w > 0.0 && h > 0.0) {
        return None;
    }
    let kind = if book::image_format::is_svg(data) { "svg+xml" } else if data.starts_with(&[0xFF, 0xD8]) { "jpeg" } else { "png" };
    let (sin, cos) = look.rot.to_radians().sin_cos();
    let (bw, bh) = ((w * cos).abs() + (h * sin).abs(), (w * sin).abs() + (h * cos).abs());
    let (x, y, pw, ph) = look.whole_box((0.0, 0.0, w, h));
    let flip = |f: bool| if f { -1 } else { 1 };
    let svg = format!(
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{bw}" height="{bh}"><g transform="translate({mx} {my}) rotate({deg}) scale({fh} {fv}) translate({hx} {hy})">"#,
            r#"<svg x="0" y="0" width="{w}" height="{h}"><image x="{x}" y="{y}" width="{pw}" height="{ph}" preserveAspectRatio="none" href="data:image/{kind};base64,{b64}"/></svg></g></svg>"#
        ),
        bw = bw, bh = bh, mx = bw / 2.0, my = bh / 2.0, deg = look.rot, fh = flip(look.flip_h), fv = flip(look.flip_v),
        hx = -w / 2.0, hy = -h / 2.0, w = w, h = h, x = x, y = y, pw = pw, ph = ph, kind = kind, b64 = crate::drawlist::base64(data),
    );
    let png = png_of(svg.as_bytes(), bw * dots / PX_PER_MM, bh * dots / PX_PER_MM)?;
    Some((png, [(w - bw) / 2.0, (h - bh) / 2.0, bw, bh]))
}

/// Like [`png_of`], with the text of the picture in `font` (name, bold, italic) where the SVG
/// names no font of its own
pub fn png_of_font(data: &[u8], w_mm: f32, h_mm: f32, font: Option<(&str, bool, bool)>) -> Option<Vec<u8>> {
    png_of_tree(&tree_of(data, font)?, w_mm, h_mm)
}

/// A png of a StarView metafile ([`crate::svm`]), each text in the font it names
pub fn png_of_svm(data: &[u8], w_mm: f32, h_mm: f32) -> Option<Vec<u8>> {
    let mut opt = options_without_files();
    let mut names = std::collections::HashMap::new();
    let mut db = usvg::fontdb::Database::new();
    for face in crate::svm::faces(data) {
        // The face LibreOffice draws a name this machine lacks in
        let stand_in = typeset::font::odf_stand_in(&face.name, face.generic, face.pitch, Some("ja-JP"));
        let name = stand_in.map_or(face.name.as_str(), |f| f.name.as_str());
        let Some((own, family)) = fonts_of(Some(name).filter(|n| !n.is_empty()), face.bold, face.italic) else { continue };
        for f in own.faces() {
            if !db.faces().any(|g| g.post_script_name == f.post_script_name && g.index == f.index) {
                db.push_face_info(f.clone());
            }
        }
        opt.font_family = family.clone();
        names.insert(face, family);
    }
    opt.fontdb = Arc::new(db);
    let svg = crate::svm::to_svg(data, &mut |f| names.get(f).cloned().unwrap_or_default())?;
    png_of_tree(&usvg::Tree::from_data(svg.as_bytes(), &opt).ok()?, w_mm, h_mm)
}

fn png_of_tree(tree: &usvg::Tree, w_mm: f32, h_mm: f32) -> Option<Vec<u8>> {
    let size = tree.size();
    let (sw, sh) = (size.width(), size.height());
    if !(sw > 0.0 && sh > 0.0) {
        return None;
    }
    let (mut pw, mut ph) = if w_mm > 0.0 && h_mm > 0.0 { (w_mm * PX_PER_MM, h_mm * PX_PER_MM) } else { (sw * 2.0, sh * 2.0) };
    let over = (pw.max(ph) / MAX_SIDE).max(1.0);
    (pw, ph) = ((pw / over).ceil().max(1.0), (ph / over).ceil().max(1.0));
    let img = pixels_of(tree, pw as u32, ph as u32)?;
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).ok()?;
    Some(out)
}

/// The pixels of an SVG document made here, one pixel for each unit of its size. The colours are
/// straight (not multiplied by the alpha), as width, height and four bytes for each pixel.
/// `font` is as in [`png_of_font`]
pub fn rgba_of_font(data: &[u8], font: Option<(&str, bool, bool)>) -> Option<(u32, u32, Vec<u8>)> {
    let tree = tree_of(data, font)?;
    let size = tree.size();
    let (w, h) = (size.width().ceil(), size.height().ceil());
    if !(w >= 1.0 && h >= 1.0 && w <= 16384.0 && h <= 16384.0) {
        return None;
    }
    let img = pixels_of(&tree, w as u32, h as u32)?;
    Some((img.width(), img.height(), img.into_raw()))
}

fn tree_of(data: &[u8], font: Option<(&str, bool, bool)>) -> Option<usvg::Tree> {
    let mut opt = options_without_files();
    // (Fonts are looked for only when the picture has text: loading them takes a while)
    if data.windows(5).any(|w| w == b"<text") {
        let chosen = match font {
            Some((n, b, i)) => fonts_of(Some(n).filter(|n| !n.is_empty()), b, i),
            None => None,
        };
        if let Some((db, name)) = chosen.or_else(fonts) {
            opt.fontdb = db;
            opt.font_family = name;
        }
    }
    usvg::Tree::from_data(data, &opt).ok()
}

fn pixels_of(tree: &usvg::Tree, pw: u32, ph: u32) -> Option<image::RgbaImage> {
    let size = tree.size();
    let mut pixmap = tiny_skia::Pixmap::new(pw, ph)?;
    resvg::render(tree, tiny_skia::Transform::from_scale(pw as f32 / size.width(), ph as f32 / size.height()), &mut pixmap.as_mut());
    // tiny-skia holds premultiplied colours; a png holds straight ones
    let mut rgba = Vec::with_capacity(pixmap.data().len());
    for px in pixmap.pixels() {
        let c = px.demultiply();
        rgba.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    image::RgbaImage::from_raw(pw, ph, rgba)
}

type Done = std::collections::HashMap<(usize, u32, u32), Option<Arc<Vec<u8>>>>;

/// The picture as a png when it is an SVG or a StarView metafile
fn picture(bytes: &mut Arc<Vec<u8>>, w_mm: f32, h_mm: f32, done: &mut Done) {
    let svm = crate::svm::is_svm(bytes);
    if !svm && !book::image_format::is_svg(bytes) {
        return;
    }
    // The same picture at the same size is drawn once
    let key = (Arc::as_ptr(bytes) as usize, w_mm.round() as u32, h_mm.round() as u32);
    let png = done.entry(key).or_insert_with(|| {
        let png = if svm { png_of_svm(bytes, w_mm, h_mm) } else { png_of(bytes, w_mm, h_mm) };
        png.map(Arc::new)
    });
    if let Some(png) = png {
        *bytes = png.clone();
    }
}

fn paragraph(p: &mut typeset::Paragraph, done: &mut Done) {
    for im in p.images.iter_mut().chain(p.images_new.iter_mut()) {
        // (An odt keeps the pictures of its text boxes beside the box, to be written again)
        if im.shape.as_deref().is_some_and(|s| s.starts_with("<!--")) {
            continue;
        }
        let (w, h) = (im.w_mm, im.h_mm);
        picture(&mut im.bytes, w, h, done);
        // The pictures of a group that stands in the line
        for (bytes, at) in &mut im.parts {
            picture(bytes, w * at[2], h * at[3], done);
        }
    }
}

fn blocks(bs: &mut [typeset::Block], done: &mut Done) {
    for b in bs {
        match b {
            typeset::Block::Para(p) => {
                paragraph(p, done);
                if let Some(t) = p.nested.as_deref_mut() {
                    t.for_each_paragraph_mut(&mut |p| paragraph(p, done));
                }
            }
            typeset::Block::Table(t) => t.for_each_paragraph_mut(&mut |p| paragraph(p, done)),
        }
    }
}

/// Turn the SVG pictures of a document (the body, the tables, the headers, the footers and the
/// text boxes) into png pictures. Called on the copy the layout and the print take
pub fn rasterize_document(d: &mut typeset::Document) {
    let mut done = Done::default();
    blocks(&mut d.blocks, &mut done);
    let part = |h: &mut typeset::HeadFoot, done: &mut Done| {
        for p in &mut h.paragraphs {
            paragraph(p, done);
        }
        blocks(&mut h.blocks, done);
    };
    part(&mut d.header, &mut done);
    part(&mut d.footer, &mut done);
    for h in [&mut d.first_header, &mut d.first_footer, &mut d.even_header, &mut d.even_footer].into_iter().flatten() {
        part(h, &mut done);
    }
    for s in d.sect_hf.values_mut() {
        part(&mut s.header, &mut done);
        part(&mut s.footer, &mut done);
        for h in [&mut s.first_header, &mut s.first_footer, &mut s.even_header, &mut s.even_footer].into_iter().flatten() {
            part(h, &mut done);
        }
    }
    let vector = |p: &typeset::Paragraph| p.images.iter().any(|i| crate::svm::is_svm(&i.bytes) || book::image_format::is_svg(&i.bytes) || !i.parts.is_empty());
    for bs in d.text_boxes.values_mut() {
        let any = bs.iter().any(|b| match b {
            typeset::Block::Para(p) => vector(p) || p.nested.is_some(),
            typeset::Block::Table(t) => t.all_paragraphs().into_iter().any(vector),
        });
        // (the text of the others stays shared)
        if any {
            let own: &mut Vec<typeset::Block> = Arc::make_mut(bs);
            blocks(own, &mut done);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20" viewBox="0 0 40 20"><rect width="40" height="20" fill="#ff0000"/></svg>"##;

    /// A picture cut to its right half and turned by a quarter fills the turned box
    #[test]
    fn a_picture_is_cut_and_turned() {
        // Two dots: red and blue
        let img = image::RgbaImage::from_fn(2, 1, |x, _| image::Rgba(if x == 0 { [255, 0, 0, 255] } else { [0, 0, 255, 255] }));
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let look = book::PictureLook { rot: 90.0, crop: [0.5, 0.0, 0.0, 0.0], ..Default::default() };
        let (out, at) = cut_and_turned(&png, &look, (40.0, 20.0), 1.0).unwrap();
        for (a, b) in at.iter().zip([10.0, -10.0, 20.0, 40.0]) {
            assert!((a - b).abs() < 0.01, "{at:?}");
        }
        let img = image::load_from_memory(&out).unwrap().to_rgba8();
        assert!(img.height() > img.width());
        let c = img.get_pixel(img.width() / 2, img.height() / 2).0;
        assert!(c[2] > 200 && c[0] < 60, "{c:?}");
    }

    fn b64(data: &[u8]) -> String {
        const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut s = String::new();
        for c in data.chunks(3) {
            let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
            for i in 0..4 {
                if i <= c.len() { s.push(T[(n >> (18 - 6 * i) & 63) as usize] as char) } else { s.push('=') }
            }
        }
        s
    }

    fn svg_with_image(href: &str) -> String {
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="40" height="20"><image x="0" y="0" width="40" height="20" xlink:href="{href}"/></svg>"#)
    }

    fn pixel_of(svg: &str) -> [u8; 4] {
        let png = png_of(svg.as_bytes(), 0.0, 0.0).expect("drawn");
        image::load_from_memory(&png).unwrap().to_rgba8().get_pixel(10, 10).0
    }

    #[test]
    fn an_svg_does_not_read_a_file_it_names() {
        let dir = std::env::temp_dir().join(format!("svg-nofile-paper-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Both kinds of file: an SVG, and a png (raster images are drawn when embedded)
        let path = dir.join("red.svg");
        std::fs::write(&path, RED).unwrap();
        let png = dir.join("red.png");
        std::fs::write(&png, red_png()).unwrap();
        let px = pixel_of(&svg_with_image(&path.to_string_lossy()));
        let px_png = pixel_of(&svg_with_image(&png.to_string_lossy()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(px[3], 0, "the svg file was read");
        assert_eq!(px_png[3], 0, "the png file was read");
    }

    /// An 8 x 4 red png (the shape of the image box, so it fills the box)
    fn red_png() -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(8, 4, image::Rgba([255, 0, 0, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn an_svg_still_shows_an_image_it_embeds() {
        let href = format!("data:image/svg+xml;base64,{}", b64(RED));
        assert_eq!(pixel_of(&svg_with_image(&href)), [255, 0, 0, 255]);
    }

    #[test]
    fn an_svg_draws_a_png_it_embeds() {
        let href = format!("data:image/png;base64,{}", b64(&red_png()));
        assert_eq!(pixel_of(&svg_with_image(&href)), [255, 0, 0, 255]);
    }

    #[test]
    fn an_svg_is_drawn_to_the_size_of_its_box() {
        let png = png_of(RED, 20.0, 10.0).expect("drawn");
        let img = image::load_from_memory(&png).expect("a png").to_rgba8();
        // 300 dpi
        assert_eq!((img.width(), img.height()), (237, 119));
        assert_eq!(img.get_pixel(10, 10).0, [255, 0, 0, 255]);
    }

    #[test]
    fn the_svg_pictures_of_a_document_become_png_in_its_copy() {
        let mut d = typeset::Document::plain("x");
        let im = |bytes: &[u8]| typeset::InlineImage {
            shape: None, bytes: Arc::new(bytes.to_vec()), w_mm: 20.0, h_mm: 10.0, tex: None, src: None, off: 0,
            fill: None, parts: Vec::new(), valign: Default::default(),
        };
        if let typeset::Block::Para(p) = &mut d.blocks[0] {
            p.images.push(im(RED));
        }
        d.header.paragraphs.push(typeset::Paragraph { images: vec![im(RED)], ..Default::default() });
        let mut copy = d.clone();
        rasterize_document(&mut copy);
        let first = |d: &typeset::Document| match &d.blocks[0] {
            typeset::Block::Para(p) => p.images[0].bytes.clone(),
            _ => unreachable!(),
        };
        assert!(book::image_format(&first(&copy)) == Some(book::image_format::PNG));
        assert!(book::image_format(&copy.header.paragraphs[0].images[0].bytes) == Some(book::image_format::PNG));
        // The document itself keeps the SVG
        assert!(book::image_format::is_svg(&first(&d)));
    }

    /// The pictures in a group in the line and those in the text of a box are drawn too; the ones an
    /// odt keeps beside a box, to be written again, stay as they are
    #[test]
    fn the_pictures_of_groups_and_boxes_become_png_pictures() {
        let red = Arc::new(RED.to_vec());
        let pic = |shape: Option<&str>| typeset::InlineImage {
            shape: shape.map(str::to_string),
            bytes: red.clone(),
            w_mm: 40.0,
            h_mm: 20.0,
            tex: None,
            src: None,
            off: 0,
            fill: None,
            parts: vec![(red.clone(), [0.0, 0.0, 0.5, 0.5])],
            valign: Default::default(),
        };
        let para = typeset::Paragraph { images: vec![pic(None), pic(Some("<!--odt-box-picture r1-->"))], ..Default::default() };
        let mut d = typeset::Document { blocks: vec![typeset::Block::Para(para.clone())], ..Default::default() };
        d.text_boxes.insert("box".into(), Arc::new(vec![typeset::Block::Para(para)]));
        rasterize_document(&mut d);
        let inside = d.text_boxes["box"].clone();
        for b in d.blocks.iter().chain(inside.iter()) {
            let typeset::Block::Para(p) = b else { panic!("no paragraph") };
            assert!(p.images[0].bytes.starts_with(b"\x89PNG") && p.images[0].parts[0].0.starts_with(b"\x89PNG"));
            assert!(p.images[1].bytes.starts_with(b"<svg"));
        }
    }
}
