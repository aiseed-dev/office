//! A file that another program changed while it is open: a save asks first (`ops::Seen`).

use super::*;

const TEXT: &str = "売上の報告\n\n本文です。\n";

/// A picture of 2 × 2 points, so that the docx has a part the model carries over
const PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 31, 21, 196, 137, 0, 0, 0,
    13, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 240, 31, 0, 5, 0, 1, 255, 137, 153, 61, 29, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66,
    96, 130,
];

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("writer-changed-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn type_at_start(w: &mut Writer, text: &str) {
    w.ed.move_to(0, false);
    crate::handler::replace(w, None, text);
}

#[gpui::test]
fn a_save_asks_before_it_writes_over_what_another_program_wrote(cx: &mut gpui::TestAppContext) {
    let dir = folder("ask");
    for (name, code) in
        [("a.docx", false), ("a.odt", false), ("a.md", false), ("a.adoc", false), ("b.adoc", true), ("a.txt", false), ("a.html", false)]
    {
        let p = dir.join(name);
        let ext = p.extension().unwrap().to_str().unwrap().to_string();
        let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
        w.update(cx, |this, _| {
            if matches!(ext.as_str(), "docx" | "odt") {
                this.set_doc(Document::plain(TEXT));
                this.save_to(p.clone());
            } else {
                std::fs::write(&p, if ext == "html" { "<html><body><p>売上の報告</p></body></html>\n" } else { TEXT }).unwrap();
            }
            this.code_open = code;
            this.open(p.clone());
            assert_eq!(this.path.as_deref(), Some(p.as_path()), "{name}: {}", this.status);
            let first = std::fs::read(&p).unwrap();

            // Nobody else wrote: two saves in a row do not ask
            type_at_start(this, "甲");
            this.save_to(p.clone());
            type_at_start(this, "乙");
            this.save_to(p.clone());
            assert!(this.msg_box.is_none() && !this.dirty, "{name}: {}", this.status);
            let saved = std::fs::read(&p).unwrap();
            assert_ne!(saved, first, "{name}");

            // Written again with the same content: not a change
            std::fs::write(&p, &saved).unwrap();
            type_at_start(this, "丙");
            this.save_to(p.clone());
            assert!(this.msg_box.is_none() && !this.dirty, "{name}: {}", this.status);

            // Another program changes it: No leaves its content and the edit on the screen
            std::fs::write(&p, &first).unwrap();
            type_at_start(this, "丁");
            this.save_to(p.clone());
            assert!(this.msg_box.as_deref().is_some_and(|m| m.contains(name)), "{name}: {}", this.status);
            assert_eq!(std::fs::read(&p).unwrap(), first, "{name}: written before the answer");
            this.answer_msg(false);
            assert!(this.dirty && this.msg_box.is_none(), "{name}");
            assert_eq!(std::fs::read(&p).unwrap(), first, "{name}: written after No");

            // The socket is told, and gets no window
            let a = crate::rpc::handle(this, r#"{"cmd":"save"}"#);
            assert!(a.contains("err") && a.contains(name) && this.msg_box.is_none(), "{name}: {a}");
            // (A copy as plain text is not made)
            let copy = dir.join(format!("copy-{name}")).with_extension(if ext == "txt" { "md" } else { &ext });
            this.export_copy(copy.clone()).unwrap();
            assert!(copy.exists() && this.dirty && this.changed_outside(&p), "{name}: a copy elsewhere changes nothing here");
            assert_eq!(std::fs::read(&p).unwrap(), first, "{name}: written by the socket");

            // Yes writes, and what was there is in the version history
            this.save_to(p.clone());
            this.answer_msg(true);
            assert!(!this.dirty && this.msg_box.is_none(), "{name}: {}", this.status);
            assert_ne!(std::fs::read(&p).unwrap(), first, "{name}");
            let kept = this.versions().into_iter().find(|(_, q)| std::fs::read(q).unwrap() == first);
            let (_, kept) = kept.unwrap_or_else(|| panic!("{name}: not in the history"));

            // The version opens as an untitled copy, and the file stays as it is
            let now = std::fs::read(&p).unwrap();
            this.open_version(&kept);
            assert!(this.path.is_none() && this.dirty, "{name}: {}", this.status);
            assert!(this.doc.body_text().starts_with("売上の報告"), "{name}: {}", this.doc.body_text());
            assert_eq!(std::fs::read(&p).unwrap(), now, "{name}");
            this.open(p.clone());
            this.msg_box = None;
            type_at_start(this, "戊");
            this.save_to(p.clone());
            assert!(this.msg_box.is_none() && !this.dirty, "{name}: {}", this.status);

            // The socket may write over it when it says so
            std::fs::write(&p, &first).unwrap();
            type_at_start(this, "己");
            let a = crate::rpc::handle(this, r#"{"cmd":"save","overwrite":true}"#);
            assert!(a.contains("\"ok\":true") && !this.dirty, "{name}: {a}");
            assert_ne!(std::fs::read(&p).unwrap(), first, "{name}");

            // A file that is gone is made again without a question
            std::fs::remove_file(&p).unwrap();
            type_at_start(this, "庚");
            this.save_to(p.clone());
            assert!(p.exists() && this.msg_box.is_none(), "{name}: {}", this.status);
            this.open(p.clone());
            assert!(this.doc.body_text().starts_with("庚己戊丁丙乙甲"), "{name}: {}", this.doc.body_text());
        });
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The parts a docx save carries over come from the file that was read
#[gpui::test]
fn the_parts_of_the_docx_that_was_read_are_kept(cx: &mut gpui::TestAppContext) {
    let dir = folder("parts");
    let (adoc, p, other) = (dir.join("a.adoc"), dir.join("a.docx"), dir.join("other.docx"));
    std::fs::write(dir.join("p.png"), PNG).unwrap();
    std::fs::write(&adoc, "本文です。\n\nimage::p.png[]\n").unwrap();
    let media = |p: &std::path::Path| {
        let z = zip::ZipArchive::new(std::fs::File::open(p).unwrap()).unwrap();
        let n = z.file_names().filter(|n| n.starts_with("word/media/")).count();
        n
    };
    let w = cx.update(|cx| cx.new(|cx| Writer::new(None, cx)));
    w.update(cx, |this, _| {
        this.set_doc(Document::plain(TEXT));
        this.save_to(other.clone());
        this.dirty = false;
        this.open(adoc.clone());
        this.save_to(p.clone());
        assert_eq!((media(&p), media(&other)), (1, 0));
        for gone in [false, true] {
            this.open(p.clone());
            if gone {
                std::fs::remove_file(&p).unwrap();
            } else {
                std::fs::copy(&other, &p).unwrap();
            }
            type_at_start(this, "甲");
            this.save_to(p.clone());
            this.answer_msg(true);
            assert!(!this.dirty, "{}", this.status);
            assert_eq!(media(&p), 1, "gone = {gone}");
            this.open(p.clone());
        }
    });
    let _ = std::fs::remove_dir_all(&dir);
}
