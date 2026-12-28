//! Print the size of the rows and columns of an xlsx as officework reads them,
//! as JSON like `tools/winvm_geom.py` gets from Excel (points), to set the two
//! beside each other (`tools/xlsx_geom_compare.py --ours`).
//!
//!     cargo run -q -p sheet --example geometry -- book.xlsx [rows] [cols]
use std::fs::File;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (nr, nc): (u32, u32) = (
        a.get(1).and_then(|v| v.parse().ok()).unwrap_or(60),
        a.get(2).and_then(|v| v.parse().ok()).unwrap_or(20),
    );
    let (book, _) = sheet::xlsx::read(File::open(&a[0]).expect("open")).expect("read");
    let mut sheets = Vec::new();
    for sh in &book.sheets {
        let rows: Vec<String> = (0..nr)
            .map(|r| {
                let pt = sh.row_height.get(&r).copied().or(sh.default_row_height).unwrap_or(book::DEFAULT_ROW_PT);
                format!("{pt}")
            })
            .collect();
        let cols: Vec<String> = (0..nc)
            .map(|c| format!("[{}]", sh.col_width_mm(c, &book.col_basis) * 72.0 / 25.4))
            .collect();
        sheets.push(format!(
            "{{\"name\":{:?},\"row_pt\":[{}],\"col_pt\":[{}]}}",
            sh.name, rows.join(","), cols.join(",")
        ));
    }
    println!("{{\"sheets\":[{}]}}", sheets.join(","));
}
