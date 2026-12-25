//! Prints the first line of every paragraph that begins with a list mark, for
//! `tools/list_marks_check.py`: the mark, a tab, and the text behind it.
//!
//! ```text
//! cargo run -q --profile typing -p paper --example list_marks -- <file.docx>
//! ```

fn main() -> Result<(), String> {
    let f = std::env::args().nth(1).ok_or("list_marks <file.docx>")?;
    let (doc, _) = ooxml::read(std::io::BufReader::new(std::fs::File::open(&f).map_err(|e| e.to_string())?))?;
    let (sheet, _, _) = paper::doc_to_sheet(&doc, None)?;
    for l in &sheet.lines {
        // The cells of a mark stand at the start of the line and are not part of the text
        let body: String = l.body_cells().iter().map(|c| c.ch).collect();
        let all: String = l.cells.iter().map(|c| c.ch).collect();
        let mark = &all[..all.len() - body.len()];
        if !mark.trim().is_empty() {
            println!("{}\t{}", mark.trim(), body.trim());
        }
    }
    Ok(())
}
