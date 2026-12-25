//! Typing tests on Markdown files written by people: keys are pressed at places drawn by chance,
//! and the file that is saved must hold what the page shows, with no other line changed. Undo must
//! give the file back byte for byte.
//!
//! The files are the `.md` files of `OFFICEWORK_TYPING_DOCS`, else three of this repository. The
//! other variables are those of `input_real_tests.rs`, and `tools/typing_test.sh long … markdown`
//! runs it.

use crate::input_real_tests::{doc, put_caret, seed, text, Dice, Faults};
use crate::input_tests::{open, press};
use crate::*;
use typeset::{Block, ListKind, Paragraph, VMerge};

/// What a Markdown file can say of a paragraph
fn view(p: &Paragraph) -> String {
    let mut s = String::new();
    let mut look = String::new();
    for r in p.runs.iter().filter(|r| !r.text.is_empty()) {
        let f = &r.fmt;
        let code = f.style_id.as_deref() == Some(typeset::adoc::MONO);
        let now = format!(
            "[{}{}{}{}{}{}]",
            if f.bold { "b" } else { "" },
            if f.italic { "i" } else { "" },
            if f.strike { "s" } else { "" },
            if code { "c" } else { "" },
            if f.footnote.is_some() { "n" } else { "" },
            // (An address in the text is a link of itself when the file is read)
            f.link.as_deref().filter(|u| !r.text.contains("://") || !u.contains(r.text.trim_end_matches(['.', ',', '!', ')', ':', '"']))).unwrap_or("")
        );
        for c in r.text.chars() {
            if now != look && !c.is_whitespace() {
                s.push_str(&now);
                look.clone_from(&now);
            }
            s.push(c);
        }
    }
    let s = s.split('\n').map(str::trim).collect::<Vec<_>>().join("\n");
    let kind = if p.list == ListKind::None { format!("{:?}", p.style) } else { format!("{:?}{}", p.list, p.indent) };
    format!("{kind}/{} {}", p.style_id.as_deref().unwrap_or(""), s.trim())
}

fn views(d: &typeset::Document) -> Vec<String> {
    let mut out = vec![];
    // Markdown has no item two levels under the one before it (the first item of a list was
    // joined with the paragraph above): such an item goes up
    let mut most = 0;
    for b in &d.blocks {
        match b {
            Block::Para(p) if text(p).trim().is_empty() && p.images.is_empty() && p.images_new.is_empty() => {}
            Block::Para(p) if p.list != ListKind::None => {
                let mut p = p.clone();
                p.indent = p.indent.min(most);
                most = p.indent + 1;
                out.push(view(&p));
            }
            Block::Para(p) => {
                most = if p.indent == 0 { 0 } else { most };
                out.push(view(p))
            }
            Block::Table(t) => {
                for (r, row) in t.rows.iter().enumerate() {
                    for (c, cell) in row.iter().enumerate().filter(|(_, c)| c.v_merge != VMerge::Continue) {
                        out.push(format!("({r},{c}) {}", cell.paragraphs.iter().map(view).collect::<Vec<_>>().join("¶")));
                    }
                }
            }
        }
    }
    out
}

fn md_docs() -> Vec<(String, String)> {
    let read = |p: &std::path::Path| Some((p.file_name()?.to_string_lossy().into_owned(), std::fs::read_to_string(p).ok()?));
    if let Ok(dir) = std::env::var("OFFICEWORK_TYPING_DOCS") {
        let (part, of) = std::env::var("OFFICEWORK_TYPING_PART")
            .ok()
            .and_then(|s| s.split_once('/').map(|(a, b)| (a.parse().unwrap(), b.parse().unwrap())))
            .unwrap_or((0usize, 1usize));
        let mut all: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "md")).collect();
        all.sort();
        let mut dice = Dice(seed());
        for i in (1..all.len()).rev() {
            all.swap(i, dice.below(i + 1));
        }
        return all.iter().enumerate().filter(|(i, _)| i % of == part).filter_map(|(_, p)| read(p)).collect();
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    ["flet-office/CHANGELOG.md", "officepress/CHANGELOG.ja.md", "flet-office/README.md"].iter().filter_map(|f| read(&root.join(f))).collect()
}

const OPS: [&str; 14] =
    ["type", "odd", "enter", "end line", "back", "delete", "bold", "italic", "cut", "replace", "join", "cell", "break", "ime"];

fn md_edit(w: &gpui::Entity<Writer>, cx: &mut gpui::VisualTestContext, src: &str, dice: &mut Dice, out: &mut Faults, name: &str, op: &'static str) {
    let before = doc(w, cx);
    // The places that are edited by typing: (cell, the paragraphs of its text, the paragraph)
    let plain = |p: &Paragraph| p.raw_adoc.is_none() && p.images.is_empty() && p.images_new.is_empty() && p.nested.is_none()
        && !p.style_id.as_deref().is_some_and(typeset::adoc::is_mono_block)
        && p.runs.iter().all(|r| r.fmt.footnote.is_none() && r.fmt.field.is_none())
        && !text(p).trim().is_empty();
    let body: Vec<Paragraph> = before.paragraphs().cloned().collect();
    let (t, paras) = if op == "cell" {
        let cells: Vec<_> = before.tables().enumerate().flat_map(|(ti, t)| {
            t.rows.iter().enumerate().flat_map(move |(r, row)| (0..row.len()).map(move |c| (ti, r, c)))
        }).collect();
        if cells.is_empty() {
            return;
        }
        let (table, row, col) = cells[dice.below(cells.len())];
        let ps = before.tables().nth(table).unwrap().rows[row][col].paragraphs.clone();
        (Target::Cell { table, row, col }, ps)
    } else {
        (Target::Body, body)
    };
    let good: Vec<usize> = (0..paras.len()).filter(|&k| plain(&paras[k])).collect();
    if good.is_empty() {
        return;
    }
    let k = good[dice.below(good.len())];
    if op == "join" {
        // (Before a table, Delete goes on in its first cell)
        let at = before.blocks.iter().enumerate().filter(|b| matches!(b.1, Block::Para(_))).nth(k).map_or(0, |b| b.0);
        if !paras.get(k + 1).is_some_and(plain) || !matches!(before.blocks.get(at + 1), Some(Block::Para(_))) {
            return;
        }
    }
    let s = text(&paras[k]);
    let base: usize = paras[..k].iter().map(|p| text(p).len() + 1).sum();
    let chars: Vec<usize> = s.char_indices().map(|x| x.0).chain([s.len()]).collect();
    let mut a = chars[dice.below(chars.len())];
    let mut b = a;
    if matches!(op, "bold" | "italic" | "cut" | "replace") {
        if s.contains("image:") {
            return;
        }
        b = chars[dice.below(chars.len())];
        (a, b) = (a.min(b), a.max(b));
        if a == b {
            return;
        }
    }
    // A picture in a line is shown as `image:path[text]`: it is not typed into
    let inside = |at: usize| s[..at].rfind("image:").is_some_and(|i| s[i..].find(']').is_some_and(|e| at > i && at <= i + e));
    if inside(a) {
        return;
    }
    let odd = ["*", "_a_", "|", "# ", "- ", "1. ", "`", "~", "[x]", "<b>", "&amp;", "\\", "](", "!", "> ", "---", "**", "$", ":", "+ ", "===", "<"];
    let keys = match op {
        "odd" => {
            if dice.below(3) == 0 {
                (a, b) = (0, 0);
            }
            format!("'{}'", odd[dice.below(odd.len())])
        }
        "enter" => "enter 'ok'".into(),
        "end line" => { (a, b) = (s.len(), s.len()); "enter 'new line'".into() }
        "break" => "shift-enter 'ok'".into(),
        "back" => "backspace".into(),
        "delete" => "delete".into(),
        "bold" => "ctrl-b".into(),
        "italic" => "ctrl-i".into(),
        "cut" => "backspace".into(),
        "ime" => "«庭の花»".into(),
        "join" => { (a, b) = (s.len(), s.len()); "delete".into() }
        _ => "'ok'".to_string(),
    };
    // (At the end of the paragraph before a table, Delete goes on in its first cell)
    let next = before.blocks.iter().enumerate().filter(|b| matches!(b.1, Block::Para(_))).nth(k).and_then(|b| before.blocks.get(b.0 + 1));
    if op == "delete" && a == s.len() && t == Target::Body && matches!(next, Some(Block::Table(_))) {
        return;
    }
    put_caret(w, cx, t, base + a, base + b);
    press(w, cx, &keys);
    out.edits += 1;
    let after = doc(w, cx);
    let kind = if op == "cell" { "cell".to_string() } else if paras[k].list != ListKind::None { "list".into() } else { format!("{:?}", paras[k].style) };
    let id = format!("{name} para {k} char {a}..{b} {keys} {:?}", s.chars().take(50).collect::<String>());
    let mut fault = |what: &str, at: String| out.add(format!("md\t{op} in {kind}\t{what}"), format!("{id}: {at}"));
    let made = typeset::md::write(&after).0;
    let again = typeset::md::read(&made);
    let (want, got) = (views(&after), views(&again));
    if want != got {
        let i = want.iter().zip(&got).position(|(a, b)| a != b).unwrap_or(want.len().min(got.len()));
        let part = |v: &Vec<String>| v.get(i).map_or(String::new(), |s| s.chars().take(200).collect());
        fault("read back another", format!("WANT {:?} GOT {:?}", part(&want), part(&got)));
    }
    // The lines of the file that changed belong to the place that was edited
    let (old, new): (Vec<&str>, Vec<&str>) = (src.lines().collect(), made.lines().collect());
    let pre = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let suf = old[pre..].iter().rev().zip(new[pre..].iter().rev()).take_while(|(a, b)| a == b).count();
    let near: String = if op == "cell" {
        let Target::Cell { table, row, .. } = t else { return };
        before.tables().nth(table).unwrap().rows[row].iter().flat_map(|c| &c.paragraphs).map(text).collect()
    } else {
        paras[k.saturating_sub(1)..(k + 2).min(paras.len())].iter().map(text).collect()
    };
    let pure = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let near = pure(&near);
    let far = old[pre..old.len() - suf].iter().find(|l| {
        // (without the addresses of its links)
        let mut l = l.to_string();
        while let Some((a, e)) = l.find("](").and_then(|a| l[a..].find(')').map(|e| (a, a + e))) {
            l.replace_range(a..=e, "");
        }
        while let Some((a, e)) = l.find("][").and_then(|a| l[a + 1..].find(']').map(|e| (a, a + 1 + e))) {
            l.replace_range(a..=e, "");
        }
        let word: Vec<&str> = l.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() > 3).collect();
        word.len() > 1 && word.iter().filter(|w| near.contains(**w)).count() * 3 < word.len()
    });
    if let Some(l) = far {
        fault("another line of the file changes", format!("line {} {:?}", pre + 1, l.chars().take(100).collect::<String>()));
    }
    // Undo gives the file back
    for _ in 0..8 {
        if doc(w, cx).blocks == before.blocks {
            break;
        }
        cx.simulate_keystrokes("ctrl-z");
    }
    let back = doc(w, cx);
    if back.blocks != before.blocks {
        fault("Undo does not give the document back", String::new());
        w.update(cx, |this, _| this.set_doc(before.clone()));
    } else if typeset::md::write(&back).0 != src {
        fault("Undo does not give the file back", String::new());
        w.update(cx, |this, _| this.set_doc(before.clone()));
    }
}

#[gpui::test]
fn markdown_in_long_documents(cx: &mut gpui::TestAppContext) {
    let places: usize = std::env::var("OFFICEWORK_TYPING_PLACES").ok().and_then(|s| s.parse().ok()).unwrap_or(28);
    let only = std::env::var("OFFICEWORK_TYPING_ONLY").ok();
    let ops: Vec<_> = OPS.into_iter().filter(|o| only.as_ref().is_none_or(|l| l.split(',').any(|x| x == *o))).collect();
    let (w, vcx) = open(cx);
    let mut out = Faults::default();
    for (i, (name, src)) in md_docs().into_iter().enumerate() {
        let start = std::time::Instant::now();
        let mut dice = Dice(seed() ^ ((i as u64 + 1) << 20));
        let mut d = typeset::md::read(&src);
        typeset::md::seal(&mut d);
        let same = typeset::md::write(&d).0;
        if same != src {
            let n = src.lines().zip(same.lines()).take_while(|(a, b)| a == b).count();
            out.add("md\topen\tsaving without a change changes the file".into(), format!("{name} line {}", n + 1));
            continue;
        }
        w.update(vcx, |this, cx| {
            this.native = true;
            this.view_only = false;
            this.set_doc(d);
            cx.notify();
        });
        vcx.run_until_parked();
        let first = dice.below(1000);
        for n in first..first + places {
            for _ in 0..8 {
                let count = out.edits;
                md_edit(&w, vcx, &src, &mut dice, &mut out, &name, ops[n % ops.len()]);
                if out.edits > count {
                    break;
                }
            }
        }
        eprintln!("{name}: {:.1}s", start.elapsed().as_secs_f32());
        if let Ok(f) = std::env::var("OFFICEWORK_TYPING_OUT") {
            std::fs::write(f, format!("{}\tedits\n{}", out.edits, out.report())).unwrap();
        }
    }
    let report = out.report();
    assert!(report.is_empty(), "{} edits\n{report}", out.edits);
}
