//! A docx read with faulty parts (`book::package`): the window that says so, the title, and
//! the guard of its file. The list is `ops::Damaged`, shared with the spreadsheet.

use super::*;

impl Writer {
    /// What was said on reading of the file on screen, when parts of it are faulty
    pub(crate) fn damaged_now(&self) -> Option<&ops::Damaged> {
        let source = self.path.as_deref().or(self.shown_src.as_deref());
        ops::damaged_at(&self.damaged, source).filter(|d| !d.parts.is_empty())
    }

    /// The parts of the document on screen that could not be read in full
    pub(crate) fn damaged_parts(&self) -> Vec<String> {
        self.damaged_now().map(|d| d.parts.clone()).unwrap_or_default()
    }

    /// Records how the file just read came in, and tells in a window when parts of it are
    /// faulty
    pub(crate) fn note_damaged(&mut self, p: &std::path::Path, parts: Vec<String>, repaired: Option<Vec<u8>>) {
        ops::note_read(&mut self.damaged, p, parts.clone(), repaired);
        if parts.is_empty() {
            return;
        }
        self.say_damaged(&parts);
        let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
        self.status = ui::tf!("damaged_status", name).into();
    }

    pub(crate) fn say_damaged(&mut self, parts: &[String]) {
        self.msg_box = Some(ui::damaged::open_message(parts));
        self.msg_yes = None;
    }

    /// Refuses to write the file a damaged document was read from: what could not be read
    /// would be lost. Returns true when `p` is such a file, after saying so
    pub(crate) fn refuses_overwrite(&mut self, p: &std::path::Path) -> bool {
        if !ops::guards(&self.damaged, p) {
            return false;
        }
        self.status = ui::t!("damaged_no_overwrite").into();
        self.msg_box = Some(ui::t!("damaged_no_overwrite").to_string());
        self.msg_yes = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Read, Write};

    fn cut_docx() -> Vec<u8> {
        let doc = typeset::adoc::parse("**太字**の一段落目。\n\n二段落目。\n\n三段落目。\n").unwrap();
        let mut buf = Cursor::new(Vec::new());
        ooxml::write_with_report(&doc, None::<Cursor<Vec<u8>>>, None, &mut buf).unwrap();
        let mut zip_in = zip::ZipArchive::new(Cursor::new(buf.into_inner())).unwrap();
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let names: Vec<String> = zip_in.file_names().map(str::to_string).collect();
        for name in names {
            let mut data = Vec::new();
            zip_in.by_name(&name).unwrap().read_to_end(&mut data).unwrap();
            if name == "word/document.xml" {
                let x = String::from_utf8(data).unwrap();
                data = x[..x.find("三段落目").unwrap()].as_bytes().to_vec();
            }
            out.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            out.write_all(&data).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    #[gpui::test]
    fn a_damaged_docx_opens_and_is_not_written_over(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("jo-damaged-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cut.docx");
        let broken = cut_docx();
        std::fs::write(&path, &broken).unwrap();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |w, _| {
            w.open(path.clone());
            assert!(w.doc.body_text().contains("二段落目"), "{}", w.status);
            assert!(w.doc.paragraphs().any(|p| p.runs.iter().any(|r| r.fmt.bold)), "the formatting is kept");
            assert_eq!(w.damaged_parts(), ["word/document.xml"]);
            assert!(w.msg_box.as_deref().is_some_and(|t| t.contains("word/document.xml")), "{:?}", w.msg_box);
            assert_eq!(w.save_proposal().map(|(_, n)| n), Some(ui::damaged::recovered_name(&path, "docx")));
            w.dirty = true;
            // The direct write and the socket (`save` itself opens Save As, which a test
            // cannot answer)
            w.save_to(path.clone());
            #[cfg(unix)]
            {
                let a = crate::rpc::handle(w, r#"{"cmd":"save"}"#);
                assert!(a.contains("\"err\""), "{a}");
            }
            assert!(w.export_copy(dir.join(".").join("cut.docx")).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), broken, "the damaged file was written over");
            // Under another name it is saved, whole, and is then an ordinary document
            let other = dir.join("saved.docx");
            w.save_to(other.clone());
            assert!(!w.dirty, "{}", w.status);
            assert!(w.damaged_parts().is_empty());
            let (d, _) = ooxml::read(Cursor::new(std::fs::read(&other).unwrap())).unwrap();
            assert!(d.body_text().contains("二段落目"));
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}
