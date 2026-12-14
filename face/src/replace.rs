//! **Replace in every file of a folder** (the File page's folder search).
//!
//! The owner's decisions of 2026-12-14: the replacement is made in every file the search finds,
//! with no choice per file or per hit; a confirmation with the numbers comes first; files that
//! cannot be replaced are listed with the reason and left alone; there is no backup and no undo
//! (the files are in git).
//!
//! This module holds what needs no document format:
//!
//! - the matching ([`find_all`]) and the replacement over text that is cut into pieces
//!   ([`replace_segments`], used for the text nodes of an XML part);
//! - plain text files, which are rewritten as they are (encoding, BOM, line endings);
//! - the walk over the folder ([`plan`]) and the write ([`apply`]).
//!
//! The formats that are zip files of XML (docx, xlsx, odt, ods) are patched by the caller's
//! `patch` function (`ooxml::replace` and `odt::replace`), because face holds neither a zip
//! reader nor an XML reader.
//!
//! Matching is plain text, not a regular expression. It follows the search's case option.

use crate::search::{files_in, matches_glob, plain_ext, Query};
use std::path::{Path, PathBuf};

/// Why a file is listed in the confirmation but not touched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skip {
    /// Protected with a password
    Encrypted,
    /// A format that is only read (.doc, .xls)
    OldFormat,
    /// Damaged, not readable, or not UTF-8 text
    Unreadable,
}

impl Skip {
    /// The label of the reason (through the i18n tables)
    pub fn label(self) -> &'static str {
        match self {
            Skip::Encrypted => lang::i18n::tr("replace_skip_encrypted"),
            Skip::OldFormat => lang::i18n::tr("replace_skip_old_format"),
            Skip::Unreadable => lang::i18n::tr("replace_skip_unreadable"),
        }
    }
}

/// The result of patching one file in memory.
#[derive(Debug, Default)]
pub struct Patched {
    /// The number of places replaced
    pub count: usize,
    /// The new bytes of the file. `None` when nothing changed
    pub bytes: Option<Vec<u8>>,
}

/// Patches the file at `path`: `Some(..)` if the function knows the format, `None` if not.
/// The arguments after the path are the search text, the replacement and the case option.
pub type PatchFn<'a> = &'a dyn Fn(&Path, &str, &str, bool) -> Option<Result<Patched, Skip>>;

/// One file of the plan.
#[derive(Debug, Clone)]
pub struct Item {
    pub path: PathBuf,
    /// The places that will be replaced (0 for a skipped file)
    pub count: usize,
    /// Set when the file cannot be replaced
    pub skip: Option<Skip>,
}

/// What would be replaced. Nothing is written until [`apply`].
#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub term: String,
    pub repl: String,
    pub case: bool,
    pub items: Vec<Item>,
    /// True when the walk stopped at the upper limit of files
    pub cut: bool,
}

impl Plan {
    /// The files that will be written
    pub fn files(&self) -> usize {
        self.items.iter().filter(|i| i.skip.is_none() && i.count > 0).count()
    }
    /// The places that will be replaced
    pub fn places(&self) -> usize {
        self.items.iter().filter(|i| i.skip.is_none()).map(|i| i.count).sum()
    }
    /// The files that cannot be replaced
    pub fn skipped(&self) -> usize {
        self.items.iter().filter(|i| i.skip.is_some()).count()
    }
}

/// The result of [`apply`].
#[derive(Debug, Clone, Default)]
pub struct Applied {
    /// Files written, with the places replaced in each
    pub done: Vec<(PathBuf, usize)>,
    /// Files that could not be written, with the reason
    pub failed: Vec<(PathBuf, String)>,
}

/// All the non-overlapping matches of `term` in `hay`, as byte ranges, from the left.
///
/// Without `case`, letters are compared after lowercasing. A match always starts and ends on
/// a character of `hay` (a character that lowercases to several, like the Turkish İ, is never
/// cut in the middle).
pub fn find_all(hay: &str, term: &str, case: bool) -> Vec<(usize, usize)> {
    if term.is_empty() {
        return Vec::new();
    }
    if case {
        return hay.match_indices(term).map(|(i, m)| (i, i + m.len())).collect();
    }
    // (folded char, start byte, end byte, first folded char of its source char)
    let mut folded: Vec<(char, usize, usize, bool)> = Vec::new();
    for (b, c) in hay.char_indices() {
        let e = b + c.len_utf8();
        for (k, f) in c.to_lowercase().enumerate() {
            folded.push((f, b, e, k == 0));
        }
    }
    let t: Vec<char> = term.chars().flat_map(|c| c.to_lowercase()).collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + t.len() <= folded.len() {
        let hit = folded[i].3
            && t.iter().enumerate().all(|(k, c)| folded[i + k].0 == *c)
            && folded.get(i + t.len()).map_or(true, |n| n.3);
        if hit {
            out.push((folded[i].1, folded[i + t.len() - 1].2));
            i += t.len();
        } else {
            i += 1;
        }
    }
    out
}

/// Replaces in one string. Returns the new text and the number of places.
pub fn replace_text(text: &str, term: &str, repl: &str, case: bool) -> (String, usize) {
    let ms = find_all(text, term, case);
    if ms.is_empty() {
        return (text.to_string(), 0);
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0usize;
    for &(s, e) in &ms {
        out.push_str(&text[at..s]);
        out.push_str(repl);
        at = e;
    }
    out.push_str(&text[at..]);
    (out, ms.len())
}

/// Replaces in text that is cut into pieces, as the text nodes of one paragraph are. The
/// match is looked for in the joined text, so a word split over several pieces is found.
///
/// The replacement goes into the piece where the match starts (it keeps the formatting of the
/// run there, as Word's Replace does); the rest of the matched text is removed from the
/// following pieces. Returns the number of places.
pub fn replace_segments(segs: &mut [String], term: &str, repl: &str, case: bool) -> usize {
    let joined: String = segs.concat();
    let ms = find_all(&joined, term, case);
    if ms.is_empty() {
        return 0;
    }
    // start byte of each piece in the joined text
    let mut starts = Vec::with_capacity(segs.len() + 1);
    let mut at = 0usize;
    for s in segs.iter() {
        starts.push(at);
        at += s.len();
    }
    starts.push(at);
    // From the right, so that the edit of one match does not move the place of the next
    for &(s, e) in ms.iter().rev() {
        let Some(k) = (0..segs.len()).find(|&k| starts[k] <= s && s < starts[k + 1]) else {
            continue;
        };
        let end_k = e.min(starts[k + 1]) - starts[k];
        segs[k].replace_range(s - starts[k]..end_k, repl);
        for m in k + 1..segs.len() {
            if starts[m] >= e {
                break;
            }
            let cut = e.min(starts[m + 1]) - starts[m];
            segs[m].replace_range(..cut, "");
        }
    }
    ms.len()
}

/// A plain text file, patched in memory. The bytes are read as UTF-8 and written back as they
/// were (a byte order mark and the line endings are part of the text and stay). A file that is
/// not UTF-8 is [`Skip::Unreadable`] when its readable part holds the text.
fn patch_plain(path: &Path, term: &str, repl: &str, case: bool) -> Result<Patched, Skip> {
    let bytes = std::fs::read(path).map_err(|_| Skip::Unreadable)?;
    let Ok(text) = String::from_utf8(bytes.clone()) else {
        let lossy = String::from_utf8_lossy(&bytes);
        return if find_all(&lossy, term, case).is_empty() {
            Ok(Patched::default())
        } else {
            Err(Skip::Unreadable)
        };
    };
    let (new, count) = replace_text(&text, term, repl, case);
    if count == 0 {
        return Ok(Patched::default());
    }
    Ok(Patched { count, bytes: Some(new.into_bytes()) })
}

/// Patches one file in memory: the caller's formats first, then plain text.
fn patch_one(
    path: &Path,
    term: &str,
    repl: &str,
    case: bool,
    patch: PatchFn,
    extract: &dyn Fn(&Path) -> Option<String>,
) -> Option<Result<Patched, Skip>> {
    if let Some(r) = patch(path, term, repl, case) {
        return Some(r);
    }
    if plain_ext(path) {
        return Some(patch_plain(path, term, repl, case));
    }
    // A format that is only read: listed when the search finds the text in it
    extract(path)
        .filter(|body| !find_all(body, term, case).is_empty())
        .map(|_| Err(Skip::OldFormat))
}

/// Looks at every file of the folder that the search would look at and says what a replace
/// would do. Nothing is written.
pub fn plan(root: &Path, q: &Query, repl: &str, patch: PatchFn) -> Plan {
    let mut plan = Plan { term: q.term.clone(), repl: repl.to_string(), case: q.case, ..Plan::default() };
    if q.term.is_empty() {
        return plan;
    }
    let (files, _) = files_in(root);
    let mut looked = 0usize;
    for p in files {
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if !matches_glob(&name, &q.glob) {
            continue;
        }
        if looked >= q.max_files {
            plan.cut = true;
            break;
        }
        match patch_one(&p, &q.term, repl, q.case, patch, q.extract) {
            None => continue,
            Some(r) => {
                looked += 1;
                match r {
                    Ok(done) if done.count > 0 => {
                        plan.items.push(Item { path: p, count: done.count, skip: None })
                    }
                    Ok(_) => {}
                    Err(why) => plan.items.push(Item { path: p, count: 0, skip: Some(why) }),
                }
            }
        }
    }
    plan
}

/// Writes the plan. Each file is written to a temporary file next to it and renamed over it,
/// so a failure never leaves a half-written file. The file is patched again from what is on
/// disk now; the number of places in `done` is the number replaced now.
pub fn apply(plan: &Plan, patch: PatchFn) -> Applied {
    let mut out = Applied::default();
    for item in &plan.items {
        if item.skip.is_some() || item.count == 0 {
            continue;
        }
        let r = patch_one(&item.path, &plan.term, &plan.repl, plan.case, patch, &|_| None);
        match r {
            Some(Ok(Patched { count, bytes: Some(bytes) })) => {
                match write_over(&item.path, &bytes) {
                    Ok(()) => out.done.push((item.path.clone(), count)),
                    Err(e) => out.failed.push((item.path.clone(), e)),
                }
            }
            Some(Ok(_)) => {} // changed on disk since the plan: nothing left to replace
            Some(Err(why)) => out.failed.push((item.path.clone(), why.label().to_string())),
            None => out.failed.push((item.path.clone(), Skip::Unreadable.label().to_string())),
        }
    }
    out
}

/// Writes `bytes` over `path` through a temporary file in the same folder, keeping the
/// permissions of the file.
fn write_over(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.replace-{}.tmp", std::process::id()));
    let r = (|| -> std::io::Result<()> {
        std::fs::write(&tmp, bytes)?;
        if let Ok(md) = std::fs::metadata(path) {
            let _ = std::fs::set_permissions(&tmp, md.permissions());
        }
        std::fs::rename(&tmp, path)
    })();
    if let Err(e) = r {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_patch(_: &Path, _: &str, _: &str, _: bool) -> Option<Result<Patched, Skip>> {
        None
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("owreplace-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn finds_without_regard_to_case_and_on_character_boundaries() {
        assert_eq!(find_all("Abc aBC", "abc", false), vec![(0, 3), (4, 7)]);
        assert_eq!(find_all("Abc aBC", "abc", true), vec![]);
        assert_eq!(find_all("あいう", "い", false), vec![(3, 6)]);
        // aaa has one match of aa, not two overlapping ones
        assert_eq!(find_all("aaa", "aa", true), vec![(0, 2)]);
    }

    #[test]
    fn a_word_split_over_pieces_takes_the_format_of_the_first_piece() {
        let mut s = vec!["前 He".to_string(), "ll".to_string(), "o 後".to_string()];
        assert_eq!(replace_segments(&mut s, "hello", "World", false), 1);
        assert_eq!(s, vec!["前 World", "", " 後"]);
    }

    #[test]
    fn two_matches_in_the_same_piece_and_across_pieces() {
        let mut s = vec!["a-a a".to_string(), "-a".to_string()];
        assert_eq!(replace_segments(&mut s, "a-a", "X", true), 2);
        assert_eq!(s, vec!["X X", ""]);
    }

    #[test]
    fn plain_text_keeps_bom_and_crlf_and_reports_not_utf8() {
        let d = dir("plain");
        let bom = [0xEF, 0xBB, 0xBF];
        let mut a = bom.to_vec();
        a.extend_from_slice("見出し foo\r\nfoo 二行目\r\n".as_bytes());
        std::fs::write(d.join("a.txt"), &a).unwrap();
        std::fs::write(d.join("b.csv"), "x,Foo\n").unwrap();
        // Shift_JIS bytes of 「テスト foo」
        std::fs::write(d.join("c.txt"), [0x83, 0x65, 0x83, 0x58, 0x83, 0x67, b' ', b'f', b'o', b'o']).unwrap();
        std::fs::write(d.join("d.txt"), "nothing\n").unwrap();
        let q = Query::plain("foo");
        let p = plan(&d, &q, "bar", &no_patch);
        assert_eq!(p.files(), 2);
        assert_eq!(p.places(), 3);
        assert_eq!(p.skipped(), 1);
        let r = apply(&p, &no_patch);
        assert_eq!(r.done.len(), 2);
        let mut want = bom.to_vec();
        want.extend_from_slice("見出し bar\r\nbar 二行目\r\n".as_bytes());
        assert_eq!(std::fs::read(d.join("a.txt")).unwrap(), want);
        assert_eq!(std::fs::read_to_string(d.join("b.csv")).unwrap(), "x,bar\n");
        assert_eq!(std::fs::read(d.join("c.txt")).unwrap()[..2], [0x83, 0x65]);
        let _ = std::fs::remove_dir_all(&d);
    }
}
