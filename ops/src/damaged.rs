//! Files that were read although parts of them are faulty (`book::package`). What is on the
//! screen is then shorter than the file, so the file is not written over: Save asks for a name
//! (Writer and Spreadsheet use the same list).

use std::path::{Path, PathBuf};

/// One file that was read with faulty parts, or whose parts were converted on reading
#[derive(Debug, Clone, Default)]
pub struct Damaged {
    /// The file on the disk
    pub source: PathBuf,
    /// The parts that could not be read in full. Empty for a sound file whose parts were only
    /// converted (UTF-16): such a file may be written over
    pub parts: Vec<String>,
    /// The package that was read in place of the file. A save that carries parts over from
    /// the original takes them from here
    pub original: Option<Vec<u8>>,
}

pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    let full = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    a == b || full(a) == full(b)
}

/// The entry of `path` in the list
pub fn damaged_at<'a>(list: &'a [Damaged], path: Option<&Path>) -> Option<&'a Damaged> {
    let p = path?;
    list.iter().find(|d| same_file(&d.source, p))
}

/// Records how `path` was read, in place of what was said of it before. A sound file leaves
/// the list
pub fn note_read(list: &mut Vec<Damaged>, path: &Path, parts: Vec<String>, original: Option<Vec<u8>>) {
    list.retain(|d| !same_file(&d.source, path));
    if !parts.is_empty() || original.is_some() {
        list.push(Damaged { source: path.to_path_buf(), parts, original });
    }
}

/// Whether writing `path` would lose what could not be read of it
pub fn guards(list: &[Damaged], path: &Path) -> bool {
    damaged_at(list, Some(path)).is_some_and(|d| !d.parts.is_empty())
}

/// Beside a recovery copy: the copy was made from a damaged file
pub fn note_recover_damaged(copy: &Path, d: Option<&Damaged>) {
    let side = copy.with_extension("damaged");
    match d.filter(|d| !d.parts.is_empty()) {
        Some(d) => {
            let text = format!("{}\n{}", d.source.display(), d.parts.join("\n"));
            let _ = crate::write_private(&side, text.as_bytes());
        }
        None => {
            let _ = std::fs::remove_file(side);
        }
    }
}

/// What [`note_recover_damaged`] wrote beside the copy
pub fn recover_damaged(copy: &Path) -> Option<Damaged> {
    let text = std::fs::read_to_string(copy.with_extension("damaged")).ok()?;
    let mut lines = text.lines().map(str::to_string);
    let source = PathBuf::from(lines.next()?);
    let parts: Vec<String> = lines.collect();
    (!parts.is_empty()).then_some(Damaged { source, parts, original: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_with_faulty_parts_is_guarded_until_it_reads_whole() {
        let mut list = Vec::new();
        let p = Path::new("/nowhere/a.docx");
        note_read(&mut list, p, vec!["word/document.xml".into()], Some(vec![1]));
        assert!(guards(&list, p));
        assert!(!guards(&list, Path::new("/nowhere/b.docx")));
        note_read(&mut list, p, Vec::new(), Some(vec![2]));
        assert!(!guards(&list, p) && damaged_at(&list, Some(p)).is_some());
        note_read(&mut list, p, Vec::new(), None);
        assert!(damaged_at(&list, Some(p)).is_none());
    }
}
