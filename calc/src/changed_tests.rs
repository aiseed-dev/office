//! A workbook that another program changed while it is open: a save asks first (`ops::Seen`).

use super::*;
use crate::msgbox::MsgYes;

fn put(c: &mut Calc, text: &str) {
    let a = ops::handle(c, &format!(r#"{{"cmd":"set","a1":"A1","values":[[{text:?}]]}}"#));
    assert!(a.contains("\"ok\":true"), "{a}");
}

#[gpui::test]
fn a_save_asks_before_it_writes_over_what_another_program_wrote(cx: &mut gpui::TestAppContext) {
    let dir = std::env::temp_dir().join(format!("calc-changed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["a.xlsx", "a.ods", "a.sheet.adoc"] {
        let p = dir.join(name);
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, _| {
            put(this, "最初");
            assert!(this.save_to(p.clone()), "{name}: {}", this.status);
            this.open(p.clone());
            let first = std::fs::read(&p).unwrap();
            for t in ["甲", "乙"] {
                put(this, t);
                assert!(this.save_to(p.clone()) && this.msg_box.is_none(), "{name}: {}", this.status);
            }

            // Another program changes it: No leaves its content and the edit on the screen
            std::fs::write(&p, &first).unwrap();
            put(this, "丙");
            assert!(!this.save_to(p.clone()), "{name}");
            assert_eq!(this.msg_yes, Some(MsgYes::SaveOver(p.clone())), "{name}");
            assert!(this.msg_box.as_deref().is_some_and(|m| m.contains(name)), "{name}");
            this.enter_msg();
            assert!(this.dirty && this.msg_box.is_none(), "{name}: Enter answers No");
            assert_eq!(std::fs::read(&p).unwrap(), first, "{name}");

            // The socket is told, and gets no window
            let a = ops::handle(this, r#"{"cmd":"save"}"#);
            assert!(a.contains("err") && a.contains(name) && this.msg_box.is_none(), "{name}: {a}");
            assert_eq!(std::fs::read(&p).unwrap(), first, "{name}");

            // Yes writes, and what was there is in the version history
            this.save_to(p.clone());
            this.answer_msg(true);
            assert!(!this.dirty && this.msg_box.is_none(), "{name}: {}", this.status);
            let kept = this.versions().into_iter().find(|(_, q)| std::fs::read(q).unwrap() == first);
            let (_, kept) = kept.unwrap_or_else(|| panic!("{name}: not in the history"));
            let a1 = |c: &Calc| c.book.sheets[0].value(book::Pos::new(0, 0));

            // The version opens as an untitled copy after a question about the unsaved typing
            put(this, "未保存");
            this.open_version(&kept);
            assert_eq!(a1(this), book::Value::Text("未保存".into()), "{name}: before the answer");
            this.answer_msg(false);
            assert_eq!(a1(this), book::Value::Text("未保存".into()), "{name}: after No");
            this.open_version(&kept);
            this.answer_msg(true);
            assert_eq!(a1(this), book::Value::Text("最初".into()), "{name}: {}", this.status);
            assert!(this.path.is_none() && this.dirty, "{name}");
            this.open(p.clone());
            put(this, "丁");
            assert!(this.save_to(p.clone()), "{name}: {}", this.status);

            std::fs::write(&p, &first).unwrap();
            put(this, "戊");
            let a = ops::handle(this, r#"{"cmd":"save","overwrite":true}"#);
            assert!(a.contains("\"ok\":true") && !this.dirty, "{name}: {a}");

            // A file that is gone is made again without a question
            std::fs::remove_file(&p).unwrap();
            put(this, "己");
            assert!(this.save_to(p.clone()), "{name}: {}", this.status);
            this.open(p.clone());
            assert_eq!(this.book.sheets[0].value(book::Pos::new(0, 0)), book::Value::Text("己".into()), "{name}");
        });
    }
    let _ = std::fs::remove_dir_all(&dir);
}
