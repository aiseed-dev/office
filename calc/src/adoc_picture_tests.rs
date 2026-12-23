//! Pictures of a `.sheet.adoc` in the app: read on opening, kept under their names on saving.

use super::*;
use gpui::AppContext as _;

/// The first bytes of a JPEG: what tells the format
const JPG: &[u8] = b"\xff\xd8\xff\xe0\x00\x10JFIF\x00\x01\x01\x00\x00\x01\x00\x01\x00\x00\xff\xd9";

fn adoc(cell: &str) -> String {
    format!(
        ".表\n|===\n|名前\n\n|{cell}\n|===\n\n[.images]\n.表\n|===\n|file |at |dx |dy |width |height\n\n\
         |images/photo.jpg |B2 |0 |0 |20 |10\n|images/none.png |B5 |0 |0 |20 |10\n|===\n"
    )
}

#[gpui::test]
fn pictures_are_read_saved_under_their_names_and_put_beside_a_copy(cx: &mut gpui::TestAppContext) {
    let dir = std::env::temp_dir().join(format!("calc-adoc-pictures-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("images")).unwrap();
    std::fs::create_dir_all(dir.join("copy")).unwrap();
    std::fs::write(dir.join("images/photo.jpg"), JPG).unwrap();
    let p = dir.join("b.sheet.adoc");
    std::fs::write(&p, adoc("りんご")).unwrap();
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _| {
        this.open(p.clone());
        assert_eq!(this.book.sheets[0].images[0].data, JPG);
        assert!(this.notes.iter().any(|n| n.contains("images/none.png")), "{:?}", this.notes);
        this.sheet_mut().set(book::Pos::new(1, 0), book::Cell::input("みかん"));
        this.save_to(p.clone());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), adoc("みかん"), "{}", this.status);
        this.save_to(dir.join("copy/c.sheet.adoc"));
    });
    assert_eq!(std::fs::read(dir.join("copy/images/photo.jpg")).unwrap(), JPG);
    assert_eq!(std::fs::read_to_string(dir.join("copy/c.sheet.adoc")).unwrap(), adoc("みかん"));
    assert_eq!(std::fs::read_dir(dir.join("images")).unwrap().count(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}
