//! What is said of a file that was read although parts of it are faulty (Writer and
//! Spreadsheet use the same sentences).

/// What a part of a docx or xlsx holds, in words, with its name in the file
pub fn part_line(part: &str) -> String {
    let p = part.to_ascii_lowercase();
    let in_folder = |f: &str| p.starts_with(f) && !p.ends_with(".rels");
    let what = if p == "word/document.xml" {
        crate::t!("damaged_part_body")
    } else if p.ends_with("styles.xml") || p.ends_with("styleswitheffects.xml") {
        crate::t!("damaged_part_styles")
    } else if p == "word/numbering.xml" {
        crate::t!("damaged_part_numbering")
    } else if in_folder("word/header") {
        crate::t!("header")
    } else if in_folder("word/footer") {
        crate::t!("footer")
    } else if p == "word/footnotes.xml" {
        crate::t!("damaged_part_footnotes")
    } else if p == "word/endnotes.xml" {
        crate::t!("damaged_part_endnotes")
    } else if p.starts_with("word/comments") || in_folder("xl/comments") {
        crate::t!("lp_comments")
    } else if p == "xl/workbook.xml" {
        crate::t!("damaged_part_workbook")
    } else if in_folder("xl/worksheets/") {
        crate::t!("damaged_part_sheet")
    } else if p == "xl/sharedstrings.xml" {
        crate::t!("damaged_part_cell_text")
    } else if in_folder("xl/tables/") {
        crate::t!("table_word")
    } else if p.contains("/charts/") {
        crate::t!("cap_inschart")
    } else if p.contains("/drawings/") {
        crate::t!("damaged_part_drawings")
    } else if p.starts_with("xl/pivot") {
        crate::t!("cap_pivot_insert")
    } else {
        crate::t!("damaged_part_other")
    };
    format!("{what} ({part})")
}

/// One line for each faulty part
pub fn part_lines(parts: &[String]) -> Vec<String> {
    parts.iter().map(|p| part_line(p)).collect()
}

/// The text of the window that opens with a damaged file
pub fn open_message(parts: &[String]) -> String {
    let mut lines = part_lines(parts);
    // A file with very many faulty parts keeps the window on the screen
    if lines.len() > 6 {
        lines.truncate(6);
        lines.push("…".into());
    }
    crate::tf!("damaged_open", lines.join("\n")).to_string()
}

/// The name proposed for saving what was read: the file's own name with "(recovered)"
pub fn recovered_name(source: &std::path::Path, ext: &str) -> String {
    let stem = source.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    format!("{}.{ext}", crate::tf!("damaged_recovered_name", stem))
}
