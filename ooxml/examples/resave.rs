//! Reads docx files and saves each one over itself into a folder, for `tools/docx_loss_check.py`:
//! `s<name>` as it was read, `e<name>` with every paragraph and table written from the model, as
//! an edit in each of them would do. A file whose AsciiDoc is not the same after the save is
//! named, with the number of lines that differ.
//!
//! ```text
//! cargo run -q --profile typing -p ooxml --example resave -- <folder> <files.docx>...
//! ```

use std::io::Cursor;

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().expect("resave <folder> <files.docx>...");
    for f in args {
        let Ok(bytes) = std::fs::read(&f) else { continue };
        let Ok((mut doc, _)) = ooxml::read(Cursor::new(&bytes)) else {
            println!("not read\t{f}");
            continue;
        };
        let name = f.rsplit(['/', '\\']).next().unwrap();
        for kind in ["s", "e"] {
            if kind == "e" {
                typeset::each_paragraph_mut(&mut doc.blocks, &mut |p| p.src = None);
                for b in &mut doc.blocks {
                    if let typeset::Block::Table(t) = b {
                        t.src = None;
                    }
                }
            }
            let mut saved = Cursor::new(Vec::new());
            match ooxml::write_with(&doc, Some(Cursor::new(&bytes)), &mut saved) {
                Ok(_) => {
                    let saved = saved.into_inner();
                    // What a person reads as AsciiDoc is the same after a save
                    let again = ooxml::read(Cursor::new(&saved)).map(|(d, _)| typeset::adoc::write(&d)).unwrap_or_default();
                    let lines = differing(&typeset::adoc::write(&doc), &again);
                    if lines > 0 {
                        println!("adoc\t{kind}{name}\t{lines}");
                    }
                    std::fs::write(format!("{out}/{kind}{name}"), saved).expect("not written")
                }
                Err(e) => println!("not saved\t{f}\t{e}"),
            }
        }
    }
}

/// The lines of two texts that are not the same
fn differing(a: &str, b: &str) -> usize {
    a.lines().zip(b.lines()).filter(|(x, y)| x != y).count() + a.lines().count().abs_diff(b.lines().count())
}
