//! Word 97-2003 binary documents (`.doc`), read only.
//!
//! The file is turned into the same OOXML parts a `.docx` holds, in memory, and those are read
//! by [`crate::read::read`]. Everything after reading (display, print, Python) then treats a
//! `.doc` like a `.docx`, and a later Save As writes docx or odt from the same `Document`.
//!
//! Structures follow [MS-DOC] (and [MS-CFB], [MS-OSHARED]); each part cites its section.
//! Left out and reported in the `Report`: drawings and text boxes, OLE objects, macros,
//! metafile pictures, revision marks other than the text itself.

mod bin;
mod build;
mod lists;
mod pic;
mod props;
mod stsh;

use std::io::{Cursor, Read, Seek, Write};

use bin::*;
use kumihan::Document;

use crate::Report;

/// Read a Word 97-2003 `.doc` file.
pub fn read<R: Read + Seek>(src: R) -> Result<(Document, Report), String> {
    let (bytes, notes) = to_docx(src)?;
    let (doc, mut rep) = crate::read::read(Cursor::new(bytes))?;
    for (n, k) in notes {
        for _ in 0..k {
            note(&mut rep, &n);
        }
    }
    Ok((doc, rep))
}

fn note(rep: &mut Report, name: &str) {
    if let Some(e) = rep.unsupported.iter_mut().find(|(n, _)| n == name) {
        e.1 += 1;
    } else {
        rep.unsupported.push((name.to_string(), 1));
    }
}

/// True when `head` (the first bytes of a file) is a compound file, the container of `.doc`.
pub fn is_cfb(head: &[u8]) -> bool {
    head.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1])
}

/// The OOXML package (a docx as bytes) the `.doc` is read through, and what was left out.
pub fn to_docx<R: Read + Seek>(src: R) -> Result<(Vec<u8>, Vec<(String, usize)>), String> {
    let mut cf = cfb::CompoundFile::open(src).map_err(|e| format!("not a compound file: {e}"))?;
    let mut get = |name: &str| -> Option<Vec<u8>> {
        let mut s = cf.open_stream(name).ok()?;
        let mut v = Vec::new();
        s.read_to_end(&mut v).ok()?;
        Some(v)
    };
    let wd = get("/WordDocument").ok_or("this compound file has no WordDocument stream (not a Word document)")?;
    // FibBase ([MS-DOC] 2.5.2)
    if u16_at(&wd, 0) != 0xA5EC {
        return Err("the WordDocument stream has no Word signature".into());
    }
    let nfib = u16_at(&wd, 2);
    let flags = u16_at(&wd, 10);
    if flags & 0x0100 != 0 {
        return Err("this Word document is encrypted (password); open it in Word and save it without a password".into());
    }
    if nfib < 0x00C1 {
        return Err(format!("this is a Word 6/95 document (nFib {nfib:#x}); only Word 97 and later are supported"));
    }
    let tname = if flags & 0x0200 != 0 { "/1Table" } else { "/0Table" };
    let tbl = get(tname).ok_or_else(|| format!("the table stream {tname} is missing"))?;
    let data = get("/Data").unwrap_or_default();
    let mut st = build::Builder::new(&wd, &tbl, &data)?;
    let (parts, notes) = st.build()?;
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, bytes) in parts {
        zip.start_file(name, opt).map_err(|e| e.to_string())?;
        zip.write_all(&bytes).map_err(|e| e.to_string())?;
    }
    let out = zip.finish().map_err(|e| e.to_string())?.into_inner();
    Ok((out, notes))
}
