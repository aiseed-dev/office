//! Whether the XML parts of a docx or xlsx package are well formed.
//!
//! The readers of `ooxml` and `sheet` walk the parts with their own loops, and a loop that
//! meets a fault stops there or takes the part as empty. So the parts are checked here, in one
//! place, when the package is read ([`read_checked`]). A faulty part is then mended — kept up
//! to the fault and closed — so that the readers can take what can be read, and the caller
//! learns the names of the faulty parts. Without that, saving what was read over the original
//! loses the rest of it.

use std::io::{BufRead, BufReader, Cursor, Read, Write};

use quick_xml::events::Event;

use crate::zipguard::{Guard, EXPANDED_LIMIT};

/// What [`inspect`] found
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// Parts that are not well-formed XML, or cannot be unpacked
    pub broken: Vec<String>,
    /// Parts in UTF-16. They are valid (ECMA-376 Part 2 allows UTF-8 and UTF-16); the readers
    /// take UTF-8, so these are converted before they are read
    pub utf16: Vec<String>,
}

/// The outcome of [`read_checked`]
pub struct Checked<T> {
    /// What the reader made of the package (of the mended one, when parts were faulty)
    pub result: Result<T, String>,
    /// The names of the faulty parts; empty for a sound file
    pub broken: Vec<String>,
    /// The package that was read instead of the bytes given, when parts had to be mended or
    /// converted. A save that carries parts over from the original takes them from here
    pub repaired: Option<Vec<u8>>,
}

/// The message of a file with faulty parts
pub fn message(parts: &[String]) -> String {
    format!("ファイルの部品が壊れています(XML として読めません): {}", parts.join(", "))
}

/// The parts the readers take as XML: those of the document and the workbook, the
/// relationships, the content types and the properties. `.vml` parts are left out, because
/// Excel itself writes them with HTML tags that are not closed
fn is_read_part(name: &str) -> bool {
    let n = name.trim_start_matches('/').to_ascii_lowercase();
    if !(n.ends_with(".xml") || n.ends_with(".rels")) {
        return false;
    }
    n.starts_with("word/")
        || n.starts_with("xl/")
        || n.starts_with("_rels/")
        || n == "[content_types].xml"
        || n == "docprops/core.xml"
        || n == "docprops/custom.xml"
}

/// Whether the text is well-formed XML: UTF-8, every tag complete, every element closed by its
/// own end tag, and a root element
fn well_formed(r: impl BufRead) -> bool {
    let mut reader = quick_xml::Reader::from_reader(r);
    let mut buf = Vec::new();
    let (mut depth, mut root) = (0usize, false);
    loop {
        buf.clear();
        let ev = match reader.read_event_into(&mut buf) {
            Ok(ev) => ev,
            Err(_) => return false,
        };
        let text: &[u8] = match &ev {
            Event::Start(e) => {
                depth += 1;
                root = true;
                e
            }
            Event::Empty(e) => {
                root = true;
                e
            }
            Event::End(e) => {
                let Some(d) = depth.checked_sub(1) else { return false };
                depth = d;
                e
            }
            Event::Text(e) => e,
            Event::CData(e) => e,
            Event::Comment(e) => e,
            Event::PI(e) => e,
            Event::Decl(e) => e,
            Event::DocType(e) => e,
            Event::Eof => return depth == 0 && root,
        };
        if std::str::from_utf8(text).is_err() {
            return false;
        }
    }
}

fn is_utf16(head: &[u8]) -> bool {
    head.starts_with(&[0xFF, 0xFE]) || head.starts_with(&[0xFE, 0xFF])
}

/// UTF-16 with a byte order mark as UTF-8, with the XML declaration saying so
fn utf16_to_utf8(bytes: &[u8]) -> Vec<u8> {
    let little = bytes.starts_with(&[0xFF, 0xFE]);
    let units = bytes[2..].as_chunks::<2>().0.iter().map(|c| {
        if little {
            u16::from_le_bytes([c[0], c[1]])
        } else {
            u16::from_be_bytes([c[0], c[1]])
        }
    });
    let mut s: String = char::decode_utf16(units).map(|c| c.unwrap_or('\u{FFFD}')).collect();
    let decl = s.find("?>").filter(|_| s.starts_with("<?xml")).unwrap_or(0);
    let head = &s[..decl];
    if let Some(at) = head.to_ascii_lowercase().find("utf-16") {
        s.replace_range(at..at + "utf-16".len(), "UTF-8");
    }
    s.into_bytes()
}

/// Checks every XML part of the package. A file that is not a zip has nothing to report: the
/// reader says why it cannot read it
pub fn inspect(bytes: &[u8]) -> Found {
    let mut found = Found::default();
    let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(bytes)) else { return found };
    // What the parts expand to, all together. Past the limit the reader refuses the file
    let mut guard = Guard::new();
    for i in 0..zip.len() {
        let Some(name) = zip.name_for_index(i).map(str::to_string) else { continue };
        if !is_read_part(&name) {
            continue;
        }
        let Ok(part) = zip.by_index(i) else {
            found.broken.push(name);
            continue;
        };
        let mut part = BufReader::with_capacity(64 * 1024, Counted { r: part, count: 0 });
        let utf16 = part.fill_buf().is_ok_and(is_utf16);
        let sound = if utf16 {
            let mut all = Vec::new();
            let read = (&mut part).take(EXPANDED_LIMIT).read_to_end(&mut all).is_ok();
            found.utf16.push(name.clone());
            read && well_formed(&utf16_to_utf8(&all)[..])
        } else {
            well_formed(&mut part)
        };
        let count = part.get_ref().count;
        if guard.count(&mut std::io::repeat(0).take(count)).is_err() {
            break;
        }
        if !sound {
            found.broken.push(name);
        }
    }
    found
}

/// Counts the bytes read through it
struct Counted<R> {
    r: R,
    count: u64,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.r.read(buf)?;
        self.count += n as u64;
        Ok(n)
    }
}

/// A faulty part as well-formed XML that holds as much of it as can be read. A wrong end tag
/// closes the element that is open. Where the part is cut off, everything before the cut is
/// kept and the open elements are closed. With `drop_cut_text` the text at the cut is left
/// out: half a number of a cell would be a wrong value
pub fn mend(part: &str, drop_cut_text: bool) -> String {
    let mut reader = quick_xml::Reader::from_str(part);
    reader.config_mut().check_end_names = false;
    let mut out = String::with_capacity(part.len());
    let mut open: Vec<String> = Vec::new();
    // Text waits until a tag follows it: the text at a cut has none
    let mut text = 0..0;
    let mut at = 0usize;
    let close = |out: &mut String, name: &str| {
        out.push_str("</");
        out.push_str(name);
        out.push('>');
    };
    while let Ok(ev) = reader.read_event() {
        let from = at;
        at = (reader.buffer_position() as usize).min(part.len());
        let Some(raw) = part.get(from..at) else { break };
        match ev {
            Event::Eof => break,
            Event::Text(_) => {
                text = from..at;
                continue;
            }
            _ => {}
        }
        out.push_str(&part[std::mem::take(&mut text)]);
        match ev {
            Event::Start(e) => {
                open.push(String::from_utf8_lossy(e.name().as_ref()).into_owned());
                out.push_str(raw);
            }
            Event::End(e) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                match open.iter().rposition(|n| *n == name) {
                    Some(i) => {
                        while open.len() > i + 1 {
                            close(&mut out, &open.pop().unwrap_or_default());
                        }
                        open.pop();
                        out.push_str(raw);
                    }
                    None => {
                        if let Some(n) = open.pop() {
                            close(&mut out, &n);
                        }
                    }
                }
            }
            _ => out.push_str(raw),
        }
    }
    if !drop_cut_text && !open.is_empty() {
        out.push_str(part[text].trim_end_matches('\u{FFFD}'));
    }
    while let Some(n) = open.pop() {
        close(&mut out, &n);
    }
    out
}

/// The package with the parts of `found` mended or converted, and the other entries as they are
fn repaired(bytes: &[u8], found: &Found) -> Option<Vec<u8>> {
    let mut zip_in = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    let mut zout = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let mut left = EXPANDED_LIMIT;
    for i in 0..zip_in.len() {
        let name = zip_in.name_for_index(i)?.to_string();
        let broken = found.broken.contains(&name);
        if !broken && !found.utf16.contains(&name) {
            zout.raw_copy_file(zip_in.by_index_raw(i).ok()?).ok()?;
            continue;
        }
        let mut all = Vec::new();
        if let Ok(part) = zip_in.by_index(i) {
            // A part that stops short gives what could be unpacked
            let _ = part.take(left).read_to_end(&mut all);
        }
        left = left.saturating_sub(all.len() as u64);
        if is_utf16(&all) {
            all = utf16_to_utf8(&all);
        }
        if broken {
            let text = String::from_utf8_lossy(&all);
            all = mend(&text, name.starts_with("xl/")).into_bytes();
        }
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zout.start_file(name, opts).ok()?;
        zout.write_all(&all).ok()?;
    }
    Some(zout.finish().ok()?.into_inner())
}

/// Reads a package with `read` and checks its parts at the same time, on a second thread, so
/// that a sound file takes no longer to open. A file with faulty (or UTF-16) parts is read
/// once more, from the mended package
pub fn read_checked<T>(bytes: &[u8], read: impl Fn(&[u8]) -> Result<T, String>) -> Checked<T> {
    let (found, first) = std::thread::scope(|s| {
        let check = s.spawn(|| inspect(bytes));
        let first = read(bytes);
        (check.join().unwrap_or_default(), first)
    });
    if found == Found::default() {
        return Checked { result: first, broken: Vec::new(), repaired: None };
    }
    match repaired(bytes, &found) {
        Some(fixed) => Checked { result: read(&fixed), broken: found.broken, repaired: Some(fixed) },
        None => Checked { result: first, broken: found.broken, repaired: None },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound(s: &str) -> bool {
        well_formed(s.as_bytes())
    }

    #[test]
    fn faults_are_noticed() {
        assert!(sound("<?xml version=\"1.0\"?>\n<a x=\">\"><b/><c>1 &amp; 2</c></a>\n"));
        assert!(sound("\u{FEFF}<?xml version=\"1.0\"?><p:a xmlns:q=\"u\"><!-- c --></p:a>"));
        for bad in ["", "<?xml version=\"1.0\"?>", "<a><b></a>", "<a></b>", "<a><b/>", "<a></a></a>", "<a x=\"1", "<a>x</a", "<a><b>x</b"] {
            assert!(!sound(bad), "{bad:?}");
        }
        assert!(!well_formed(&b"<a>\xff\xfe</a>"[..]));
    }

    #[test]
    fn a_faulty_part_is_mended_to_what_can_be_read() {
        assert_eq!(mend("<a><b>1</b><b>2</x><b>3</b></a>", false), "<a><b>1</b><b>2</b><b>3</b></a>");
        assert_eq!(mend("<a><b><c>1</c></a>", false), "<a><b><c>1</c></b></a>");
        assert_eq!(mend("<a><b>one</b><b>tw", false), "<a><b>one</b><b>tw</b></a>");
        assert_eq!(mend("<a><v>12", true), "<a><v></v></a>");
        assert_eq!(mend("<a><c r=\"A1\"/><c r=\"A", true), "<a><c r=\"A1\"/></a>");
        for cut in 0..40 {
            let m = mend(&"<a><b x=\"1\">text</b><c><d/></c></a>   "[..cut.min(36)], false);
            assert!(m.is_empty() || sound(&m), "{cut}: {m}");
        }
    }

    #[test]
    fn a_utf16_part_is_converted() {
        let mut b = vec![0xFF, 0xFE];
        for u in "<?xml version=\"1.0\" encoding=\"UTF-16\"?><a>日本</a>".encode_utf16() {
            b.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(String::from_utf8(utf16_to_utf8(&b)).unwrap(), "<?xml version=\"1.0\" encoding=\"UTF-8\"?><a>日本</a>");
    }
}
