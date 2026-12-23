//! Open each xlsx and save it again the way the app does (`write_with` with the
//! original), for `tools/xlsx_roundtrip_check.py --bin`.
//!
//!     cargo run -q -p sheet --example xlsx_round -- SRC DST [SRC DST ...]
use std::io::Cursor;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    for p in a.chunks(2) {
        let bytes = std::fs::read(&p[0]).expect("read");
        let t0 = std::time::Instant::now();
        match sheet::xlsx::read(Cursor::new(bytes.clone())) {
            Ok((mut book, _)) => {
                let t1 = std::time::Instant::now();
                if std::env::var_os("XLSX_ROUND_RECALC").is_some() {
                    book::calc::recalc_opened(&mut book);
                    eprintln!("{}: recalc {:?}", p[0], t1.elapsed());
                }
                let mut out = Vec::new();
                let r = sheet::xlsx::write_with(&book, Some(Cursor::new(bytes)), Cursor::new(&mut out));
                if std::env::var_os("XLSX_ROUND_TIME").is_some() {
                    eprintln!("{}: read {:?}, write {:?}", p[0], t1 - t0, t1.elapsed());
                }
                match r {
                    Ok(()) => std::fs::write(&p[1], out).expect("write"),
                    Err(e) => println!("FAIL {}: {e}", p[0]),
                }
            }
            Err(e) => println!("FAIL {}: {e}", p[0]),
        }
    }
}
