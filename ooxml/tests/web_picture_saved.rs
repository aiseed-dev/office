//! A picture that a text document names by an `https://` address and that was fetched for it
//! (`typeset::adoc::fill_web_images`) is carried in a docx, like a picture read from a file.
//! A picture that was not fetched has no bytes and nothing is written for it.

use std::io::{Cursor, Read};

fn png() -> Vec<u8> {
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
    png.extend_from_slice(&[0, 0, 0, 96, 0, 0, 0, 48]);
    png.extend_from_slice(&[8, 6, 0, 0, 0]);
    png.extend_from_slice(b"web-picture-marker");
    png
}

fn media(docx: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut z = zip::ZipArchive::new(Cursor::new(docx)).unwrap();
    let mut out = Vec::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        if f.name().starts_with("word/media/") {
            let mut b = Vec::new();
            f.read_to_end(&mut b).unwrap();
            out.push((f.name().to_string(), b));
        }
    }
    out
}

fn save(doc: &typeset::Document) -> Vec<u8> {
    let mut buf = Cursor::new(Vec::new());
    ooxml::write(doc, &mut buf).unwrap();
    buf.into_inner()
}

#[test]
fn a_fetched_web_picture_is_written_into_the_docx() {
    let mut doc = typeset::adoc::parse("image::https://example.com/a.png[A]\n\nimage::https://example.com/gone.png[B]\n").unwrap();
    let dir = std::env::temp_dir();
    typeset::adoc::load_images(&mut doc, &dir, 150.0, None, typeset::adoc::ImageFrom::Web);
    assert_eq!(typeset::adoc::pending_web_urls(&doc).len(), 2);

    // Before it is fetched nothing is embedded
    assert!(media(&save(&doc)).is_empty());

    let mut got = std::collections::HashMap::new();
    got.insert("https://example.com/a.png".to_string(), Ok(png()));
    got.insert("https://example.com/gone.png".to_string(), Err("サーバーの答えが 200 ではありません(404)".to_string()));
    let notes = typeset::adoc::fill_web_images(&mut doc, &got, 150.0, None);
    assert_eq!(notes.len(), 1, "{notes:?}");

    let files = media(&save(&doc));
    assert_eq!(files.len(), 1, "{:?}", files.iter().map(|f| &f.0).collect::<Vec<_>>());
    assert_eq!(files[0].1, png());
    assert!(files[0].0.ends_with(".png"), "{}", files[0].0);

    // The text formats keep the address as it was written
    let text = typeset::adoc::write(&doc);
    assert!(text.contains("image::https://example.com/a.png[A]"), "{text}");
}
