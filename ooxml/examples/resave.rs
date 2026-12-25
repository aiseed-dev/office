//! Reads docx files and saves each one over itself into a folder, for `tools/docx_loss_check.py`:
//! `s<name>` as it was read, `e<name>` with every paragraph and table written from the model, as
//! an edit in each of them would do.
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
                Ok(_) => std::fs::write(format!("{out}/{kind}{name}"), saved.into_inner()).expect("not written"),
                Err(e) => println!("not saved\t{f}\t{e}"),
            }
        }
    }
}
