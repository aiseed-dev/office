//! Open each xlsx and save it again the way the app does (`write_with` with the
//! original), for `tools/xlsx_roundtrip_check.py --bin`.
//!
//!     cargo run -q -p sheet --example xlsx_round -- SRC DST [SRC DST ...]
use std::io::Cursor;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    for p in a.chunks(2) {
        let bytes = std::fs::read(&p[0]).expect("read");
        match sheet::xlsx::read(Cursor::new(bytes.clone())) {
            Ok((book, _)) => {
                let mut out = Vec::new();
                match sheet::xlsx::write_with(&book, Some(Cursor::new(bytes)), Cursor::new(&mut out)) {
                    Ok(()) => std::fs::write(&p[1], out).expect("write"),
                    Err(e) => println!("FAIL {}: {e}", p[0]),
                }
            }
            Err(e) => println!("FAIL {}: {e}", p[0]),
        }
    }
}
