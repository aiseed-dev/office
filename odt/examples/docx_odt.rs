//! Read a docx and write it as an odt, the way the app does for "Save As" with an
//! `.odt` name on a docx: the styles are worked out first, as the layout does.
//!
//! ```text
//! cargo run -q -p odt --example docx_odt -- in.docx out.odt
//! ```

fn main() -> Result<(), String> {
    let mut a = std::env::args().skip(1);
    let (src, dst) = match (a.next(), a.next()) {
        (Some(s), Some(d)) => (s, d),
        _ => return Err("usage: docx_odt <in.docx> <out.odt>".into()),
    };
    let f = std::fs::File::open(&src).map_err(|e| e.to_string())?;
    let (doc, _) = ooxml::read(std::io::BufReader::new(f))?;
    let doc = typeset::theme::compose(&doc, &typeset::theme::default_theme());
    let g = std::fs::File::create(&dst).map_err(|e| e.to_string())?;
    let rep = odt::write(&doc, g)?;
    for n in &rep.notes {
        eprintln!("not written: {n}");
    }
    Ok(())
}
