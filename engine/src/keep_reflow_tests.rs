//! Tests of the line breaks that a changed paragraph keeps (`keep_reflow.rs`). The texts are
//! made up for the tests.

use crate::doc::{Block, Document};

fn md(text: &str) -> Document {
    crate::md::read(text)
}

fn adoc(text: &str) -> Document {
    let mut d = crate::adoc::parse_many_full(text).unwrap().0.remove(0);
    crate::adoc::keep_source(&mut d, text);
    d
}

/// Appends `add` to the first run that has `at`, after the text `at`
fn type_after(d: &mut Document, at: &str, add: &str) {
    for b in d.blocks.iter_mut() {
        if let Block::Para(p) = b {
            if let Some(r) = p.runs.iter_mut().find(|r| r.text.contains(at)) {
                r.text = r.text.replacen(at, &format!("{at}{add}"), 1);
                return;
            }
        }
    }
    panic!("no run with {at:?}");
}

/// How many lines differ between the two texts, counted on the old text
fn changed_lines(a: &str, b: &str) -> usize {
    let (la, lb): (Vec<_>, Vec<_>) = (a.split('\n').collect(), b.split('\n').collect());
    let head = la.iter().zip(&lb).take_while(|(x, y)| x == y).count();
    let tail = la.iter().rev().zip(lb.iter().rev()).take(la.len().min(lb.len()) - head).take_while(|(x, y)| x == y).count();
    la.len() - head - tail
}

fn check_adoc(src: &str, at: &str, add: &str, want: &str) {
    let mut d = adoc(src);
    assert_eq!(crate::adoc::write(&d), src);
    type_after(&mut d, at, add);
    let out = crate::adoc::write(&d);
    assert_eq!(out, want, "{out}");
}

#[test]
fn a_paragraph_on_one_line_stays_on_one_line() {
    let src = "First paragraph.\n\n今日は晴れです。明日は雨でしょう。明後日は曇りです。\n\nLast one.\n";
    check_adoc(src, "明日は", "ずっと", "First paragraph.\n\n今日は晴れです。明日はずっと雨でしょう。明後日は曇りです。\n\nLast one.\n");
    let src = "Intro.\n\nThis is a one line paragraph. It has two sentences. And a third one.\n\nEnd.\n";
    check_adoc(
        src,
        "two",
        "!",
        "Intro.\n\nThis is a one line paragraph. It has two! sentences. And a third one.\n\nEnd.\n",
    );
}

#[test]
fn a_paragraph_broken_at_commas_changes_the_line_with_the_edit() {
    let src = "Intro.\n\nあさ起きて、顔を洗って、\nごはんを食べて、会社へ行き、\n夜に帰って寝る。\n\nEnd.\n";
    let want = "Intro.\n\nあさ起きて、顔を洗って、\nごはんを食べて、急いで会社へ行き、\n夜に帰って寝る。\n\nEnd.\n";
    check_adoc(src, "ごはんを食べて、", "急いで", want);
    let mut d = adoc(src);
    type_after(&mut d, "ごはんを食べて、", "急いで");
    assert_eq!(changed_lines(src, &crate::adoc::write(&d)), 1);
    // Typing inside the first line changes that line only
    let want = src.replace("顔を洗って", "顔をよく洗って");
    check_adoc(src, "顔を", "よく", &want);
}

#[test]
fn a_sentence_per_line_paragraph_changes_only_its_sentence() {
    let src = "Intro.\n\n今日は晴れです。\n明日は雨でしょう。\n明後日は曇りです。\n\nEnd.\n";
    check_adoc(src, "明日は", "ずっと", "Intro.\n\n今日は晴れです。\n明日はずっと雨でしょう。\n明後日は曇りです。\n\nEnd.\n");
    // A new sentence gets its own line
    let mut d = adoc(src);
    type_after(&mut d, "曇りです。", "でも暑い。");
    let out = crate::adoc::write(&d);
    assert_eq!(out, "Intro.\n\n今日は晴れです。\n明日は雨でしょう。\n明後日は曇りです。\nでも暑い。\n\nEnd.\n");
}

#[test]
fn a_list_item_text_keeps_its_breaks() {
    let src = "* First item, with commas,\n  and a second line.\n* 今日は晴れです。明日は雨です。\n* Third\n";
    let mut d = adoc(src);
    assert_eq!(crate::adoc::write(&d), src);
    type_after(&mut d, "明日は", "きっと");
    assert_eq!(crate::adoc::write(&d), src.replace("明日は", "明日はきっと"));
    let mut d = adoc(src);
    type_after(&mut d, "and a", " good");
    let out = crate::adoc::write(&d);
    assert_eq!(changed_lines(src, &out), 1, "{out}");
    assert!(out.contains("  and a good second line.\n"), "{out}");
}

#[test]
fn a_hard_wrapped_markdown_paragraph_keeps_its_breaks() {
    let src = "Intro.\n\nThe quick brown fox jumps\nover the lazy dog and runs\naway into the forest.\n\nEnd.\n";
    let mut d = md(src);
    assert_eq!(crate::md::write(&d).0, src);
    type_after(&mut d, "lazy", "y");
    assert_eq!(crate::md::write(&d).0, src.replace("lazy", "lazyy"));
    let mut d = md(src);
    type_after(&mut d, "jumps", "!");
    let out = crate::md::write(&d).0;
    assert_eq!(out, src.replace("jumps", "jumps!"), "{out}");
    let src = "日本語の段落は、\n途中で折り返して\n書いてあります。\n";
    let mut d = md(src);
    type_after(&mut d, "途中で", "必ず");
    assert_eq!(crate::md::write(&d).0, src.replace("途中で", "途中で必ず"));
    // A paragraph that is on one line stays on one line
    let src = "One. Two. Three.\n\nNext.\n";
    let mut d = md(src);
    type_after(&mut d, "Two", "2");
    assert_eq!(crate::md::write(&d).0, "One. Two2. Three.\n\nNext.\n");
}

/// Types `add` at the end of the first cell paragraph that has `at` the way the editor does:
/// the text of the cell is set again
fn type_in_cell(d: &mut Document, at: &str, add: &str) {
    for b in d.blocks.iter_mut() {
        if let Block::Table(t) = b {
            for c in t.rows.iter_mut().flatten() {
                let text = crate::paras_text(&c.paragraphs);
                if text.contains(at) {
                    crate::set_paras_text(&mut c.paragraphs, &text.replacen(at, &format!("{at}{add}"), 1));
                    return;
                }
            }
        }
    }
    panic!("no cell with {at:?}");
}

fn cell_runs(d: &Document) -> Vec<(String, bool, bool, bool, bool)> {
    for b in &d.blocks {
        if let Block::Table(t) = b {
            let p = &t.rows[1][1].paragraphs[0];
            return p.runs.iter().map(|r| (r.text.clone(), r.fmt.bold, r.fmt.italic, r.font.is_some(), r.fmt.link.is_some())).collect();
        }
    }
    panic!("no table");
}

#[test]
fn a_cell_with_bold_and_plain_words_keeps_its_runs_after_typing() {
    let src = "|===\n|A |B\n\n|x |*太字* の後ろは普通の文字、_斜体_ と `等幅` と https://example.com[リンク] です\n|===\n";
    let mut d = adoc(src);
    let before = cell_runs(&d);
    assert!(before.iter().any(|r| r.1) && before.iter().any(|r| !r.1), "{before:?}");
    type_in_cell(&mut d, "普通の", "とても");
    let after = cell_runs(&d);
    assert_eq!(after.len(), before.len(), "{after:?}");
    for (b, a) in before.iter().zip(&after) {
        assert_eq!((b.1, b.2, b.3, b.4), (a.1, a.2, a.3, a.4), "{before:?} {after:?}");
    }
    assert!(after.iter().any(|r| r.0.contains("とても") && !r.1), "{after:?}");
    // The text typed inside bold text is bold, and the source written back keeps the rest
    let mut d = adoc(src);
    type_in_cell(&mut d, "太", "々");
    let out = crate::adoc::write(&d);
    assert!(out.contains("*太々字* の後ろは普通の文字"), "{out}");
    let mut d = adoc(src);
    type_in_cell(&mut d, "普通の", "とても");
    let out = crate::adoc::write(&d);
    assert!(out.contains("*太字* の後ろは普通のとても文字"), "{out}");
}

#[test]
fn a_markdown_cell_with_bold_and_plain_words_keeps_its_runs_after_typing() {
    let src = "|A|B|\n|---|---|\n|x|**太字** の後ろは普通、*斜体* と `等幅` と [リンク](https://example.com) です|\n";
    let mut d = md(src);
    let before = cell_runs(&d);
    type_in_cell(&mut d, "普通", "の文字");
    let after = cell_runs(&d);
    for (b, a) in before.iter().zip(&after) {
        assert_eq!((b.1, b.2, b.3, b.4), (a.1, a.2, a.3, a.4), "{before:?} {after:?}");
    }
    assert_eq!(crate::md::write(&d).0, src.replace("普通", "普通の文字"));
}

#[test]
fn a_paragraph_that_is_changed_a_lot_keeps_the_style_of_the_old_one() {
    // The new text has little in common with the old: it stays on one line
    let src = "Intro.\n\n今日は晴れです。明日は雨でしょう。明後日は曇りです。\n\nEnd.\n";
    let mut d = adoc(src);
    for b in d.blocks.iter_mut() {
        if let Block::Para(p) = b {
            if p.runs.iter().any(|r| r.text.contains("今日")) {
                p.runs[0].text = "まったく違う文章です。別の内容を書きました。さらに別の文です。".into();
            }
        }
    }
    let out = crate::adoc::write(&d);
    assert_eq!(out, "Intro.\n\nまったく違う文章です。別の内容を書きました。さらに別の文です。\n\nEnd.\n");
}


#[test]
fn marks_written_by_hand_stay_as_they_were() {
    let src = "Intro.\n\n同日続き: **「濃縮が必要」** だから、`a*b` と __下線__ です。\n\nEnd.\n";
    check_adoc(src, "同日", "Z", &src.replace("同日", "同日Z"));
}

#[test]
fn a_paragraph_that_runs_into_its_list_changes_one_line() {
    let src = "Intro.\n\nThe items follow, as written by hand:\n. First item, with a long text\n+\nA second paragraph of the first item.\n. Second item\n\nEnd.\n";
    let mut d = adoc(src);
    assert_eq!(crate::adoc::write(&d), src);
    type_after(&mut d, "follow", "ing");
    let out = crate::adoc::write(&d);
    assert_eq!(out, src.replace("follow", "following"), "{out}");
    let mut d = adoc(src);
    type_after(&mut d, "A second paragraph", "!");
    let out = crate::adoc::write(&d);
    assert_eq!(out, src.replace("A second paragraph", "A second paragraph!"), "{out}");
}
