//! Typing tests on real, long documents of many kinds.
//!
//! No result is written by hand here. A document is opened, a place in it is chosen, keys are
//! pressed, and the document after is compared with the document before: the words that were typed
//! have the look of the letter before them, every other letter keeps its own, and every other
//! paragraph and table is untouched. Then Undo must give the first document back, whole, and Redo
//! the second one. After a run of edits the document is saved as docx, opened again and compared.
//!
//! The manuals of this repository are always used. `OFFICEWORK_TYPING_DOCS=<folder>` uses the
//! docx files of a folder instead (they are not in the repository: they are other people's), with
//! `OFFICEWORK_TYPING_PART=<n>/<of>` for one part of them, `OFFICEWORK_TYPING_PLACES=<n>` for the
//! number of places in each document, and `OFFICEWORK_TYPING_OUT=<file>` for the list of faults.
//! `OFFICEWORK_TYPING_SEED=<n>` chooses other documents first, other places and other keys: every
//! run by hand takes a new one, since the same run again finds nothing new. A fault that was found
//! becomes a short case of `input_tests.rs`.

use crate::input_tests::{open, press};
use crate::*;
use std::collections::BTreeMap;
use typeset::{Block, Cellbox, ListKind, ParaStyle, Paragraph, Run, Table, VMerge};

type Cx<'a> = &'a mut gpui::VisualTestContext;
type W = gpui::Entity<Writer>;

/// Numbers that are the same at every run
pub(crate) struct Dice(pub(crate) u64);
impl Dice {
    pub(crate) fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub(crate) fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// Faults by kind: how many, and the first few places
#[derive(Default)]
pub(crate) struct Faults {
    seen: BTreeMap<String, (usize, Vec<String>)>,
    pub(crate) edits: usize,
}
impl Faults {
    pub(crate) fn add(&mut self, kind: String, at: String) {
        let e = self.seen.entry(kind).or_default();
        e.0 += 1;
        if e.1.len() < 4 {
            e.1.push(at);
        }
    }
    pub(crate) fn report(&self) -> String {
        let mut rows: Vec<_> = self.seen.iter().collect();
        rows.sort_by_key(|r| std::cmp::Reverse(r.1 .0));
        rows.iter().map(|(k, (n, at))| format!("{n}\t{k}\t{}\n", at.join(" ;; "))).collect()
    }
}

pub(crate) fn text(p: &Paragraph) -> String {
    p.runs.iter().map(|r| r.text.as_str()).collect()
}

/// Every letter with its look
fn letters(p: &Paragraph) -> Vec<(char, Run)> {
    p.runs.iter().flat_map(|r| {
        let look = Run { text: String::new(), ..r.clone() };
        r.text.chars().map(move |c| (c, look.clone()))
    }).collect()
}

/// The part of a look that typed text takes from the letter before it
fn seen_look(r: &Run) -> String {
    let f = &r.fmt;
    format!("{:?} {:?} b{} i{} u{} s{} caps{} sup{} sub{} {:?} {:?} sp{} w{}", r.size_pt, r.font, f.bold, f.italic, f.underline, f.strike,
        f.caps, f.superscript, f.subscript, f.highlight, f.color, f.spacing_pt, f.w_pct)
}

/// A paragraph without its letters and without what stands at a place in them
fn frame(p: &Paragraph) -> Paragraph {
    Paragraph {
        runs: vec![],
        mark: None,
        comments: vec![],
        bookmarks: vec![],
        fields: vec![],
        anchors: vec![],
        anchor_offs: Default::default(),
        images: vec![],
        images_new: vec![],
        sect: None,
        rev: Default::default(),
        src: None,
        sdt_open: vec![],
        sdt_close: 0,
        page_break_before: false,
        column_break_before: false,
        hidden_head: 0,
        ..p.clone()
    }
}

/// The names of the fields that differ, from the debug text (`a: 1, b: 2`)
fn differs(a: &Paragraph, b: &Paragraph) -> String {
    let (a, b) = (format!("{a:#?}"), format!("{b:#?}"));
    let (a, b): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    // The fields of the paragraph with their inner lines
    let fields = |v: &[&str]| -> BTreeMap<String, String> {
        let mut out: BTreeMap<String, String> = BTreeMap::new();
        let mut name = String::new();
        for l in v {
            if l.starts_with("    ") && !l.starts_with("     ") && l.contains(':') {
                name = l.trim().split(':').next().unwrap_or("").to_string();
            }
            let e = out.entry(name.clone()).or_default();
            e.push_str(l.trim());
        }
        out
    };
    let (a, b) = (fields(&a), fields(&b));
    if let Ok(f) = std::env::var("OFFICEWORK_TYPING_DETAIL") {
        // What was and what is, for looking at one fault
        use std::io::Write as _;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(f) {
            let _ = writeln!(f, "=====");
            for (k, v) in a.iter().filter(|(k, v)| b.get(*k) != Some(*v)) {
                let _ = writeln!(f, "{k}\n  WAS {v}\n  NOW {}", b.get(k).map_or("", |x| x));
            }
        }
    }
    a.iter().filter(|(k, v)| b.get(*k) != Some(*v)).map(|(k, _)| k.as_str()).collect::<Vec<_>>().join(",")
}

fn body_paras(d: &typeset::Document) -> Vec<&Paragraph> {
    d.blocks.iter().filter_map(|b| match b { Block::Para(p) => Some(p), _ => None }).collect()
}

/// The paragraphs of the place that is edited: the body, or one cell
fn paras_at(d: &typeset::Document, t: Target) -> Vec<Paragraph> {
    match t {
        Target::Body => body_paras(d).into_iter().cloned().collect(),
        Target::Cell { table, row, col } => d.tables().nth(table).unwrap().rows[row][col].paragraphs.clone(),
    }
}

/// Is all but the place that is edited as it was? The name of what is not
fn rest_changed(a: &typeset::Document, b: &typeset::Document, t: Target) -> Option<&'static str> {
    let (ta, tb): (Vec<&Table>, Vec<&Table>) = (a.tables().collect(), b.tables().collect());
    if ta.len() != tb.len() {
        return Some("the number of tables");
    }
    for (i, (x, y)) in ta.iter().zip(&tb).enumerate() {
        if let Target::Cell { table, row, col } = t {
            if table == i {
                let mut y = (*y).clone();
                y.rows[row][col].paragraphs = x.rows[row][col].paragraphs.clone();
                if **x != y {
                    return Some("other cells of the table");
                }
                continue;
            }
        }
        if x != y {
            return Some("a table");
        }
    }
    if t != Target::Body && body_paras(a) != body_paras(b) {
        return Some("the body");
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Op { LineBreak, WordBack, WordOut, Heading, Bullets, Underline, Type, Ime, Enter, Backspace, Delete, Bold, Centre, Replace, CutPaste, CopyPaste, Move, Join }
const OPS: [Op; 18] = [Op::LineBreak, Op::WordBack, Op::WordOut, Op::Heading, Op::Bullets, Op::Underline, Op::Type, Op::Ime, Op::Enter, Op::Backspace, Op::Delete, Op::Bold, Op::Centre, Op::Replace, Op::CutPaste, Op::CopyPaste, Op::Move, Op::Join];

/// What kind of place it is, for the list of faults
fn kind_of(paras: &[Paragraph], k: usize, off: usize, t: Target) -> String {
    let p = &paras[k];
    let len = text(p).len();
    let what = match (p.style, p.list) {
        _ if t != Target::Body => "cell",
        (ParaStyle::Heading(_), _) => "heading",
        (_, l) if l != ListKind::None => "list",
        (ParaStyle::Body, _) => "text",
        _ => "other style",
    };
    let at = match off {
        _ if len == 0 => "empty",
        0 => "start",
        o if o == len => "end",
        _ => "middle",
    };
    format!("{what}/{at}")
}

pub(crate) fn doc(w: &W, cx: Cx) -> typeset::Document {
    w.update(cx, |this, _| {
        this.flush_target();
        this.doc.clone()
    })
}

pub(crate) fn put_caret(w: &W, cx: Cx, t: Target, anchor: usize, caret: usize) {
    w.update(cx, |this, cx| {
        this.extent = None;
        this.switch_target(t);
        this.ed.move_to(anchor, false);
        this.ed.move_to(caret, true);
        this.typing_at = None;
        cx.notify();
    });
}

fn char_at(s: &str, n: usize) -> usize {
    s.char_indices().nth(n).map_or(s.len(), |x| x.0)
}

/// One edit at one place; the faults are added to `out`
fn one_edit(w: &W, cx: Cx, dice: &mut Dice, out: &mut Faults, name: &str, op: Op, t: Target) {
    let before = doc(w, cx);
    let paras = paras_at(&before, t);
    if paras.is_empty() {
        return;
    }
    let k = dice.below(paras.len());
    let p = &paras[k];
    // Not edited by typing, on purpose
    if p.raw_adoc.is_some() || p.toc || p.runs.iter().any(|r| r.fmt.sdt.is_some() || r.fmt.field.is_some() || r.fmt.rev.is_some() || r.fmt.footnote.is_some() || r.fmt.ruby.is_some()) {
        return;
    }
    let s = text(p);
    let n = s.chars().count();
    // The edges of a paragraph and the joints between two looks are chosen more often
    let mut joints = vec![];
    let mut at = 0;
    for r in &p.runs {
        at += r.text.chars().count();
        joints.push(at);
    }
    let c = match dice.below(6) {
        0 => 0,
        1 | 2 => n,
        3 => joints.get(dice.below(joints.len())).copied().unwrap_or(0),
        _ => dice.below(n + 1),
    };
    let base: usize = paras[..k].iter().map(|p| text(p).len() + 1).sum();
    let off = char_at(&s, c);
    let ls = letters(p);
    let (mut a, mut b) = (c, c);
    if matches!(op, Op::Bold | Op::Underline | Op::Replace | Op::CutPaste | Op::CopyPaste) {
        let m = dice.below(n + 1);
        (a, b) = (c.min(m), c.max(m));
        if a == b {
            return;
        }
    }
    // Delete before a table is a matter of its own: the paragraph goes into the first cell
    if matches!(op, Op::Delete | Op::WordOut) && t == Target::Body && c == n {
        let at = before.blocks.iter().enumerate().filter(|x| matches!(x.1, Block::Para(_))).nth(k).map_or(0, |x| x.0);
        if matches!(before.blocks.get(at + 1), Some(Block::Table(_))) {
            let all = |d: &typeset::Document| {
                let mut v: Vec<char> = d.tables().flat_map(|t| &t.rows).flatten().flat_map(|c| &c.paragraphs).chain(d.paragraphs()).flat_map(|p| text(p).chars().collect::<Vec<_>>()).collect();
                v.sort_unstable();
                v
            };
            out.edits += 1;
            put_caret(w, cx, t, base + s.len(), base + s.len());
            press(w, cx, "delete");
            let after = doc(w, cx);
            let place = kind_of(&paras, k, off, t);
            let id = format!("{name} {t:?} para {k} before a table");
            if all(&after) != all(&before) {
                out.add(format!("Delete\t{place}\tletters were lost before a table"), id.clone());
            }
            let mut fault = |what: String| out.add(format!("Delete\t{place}\tbefore a table: {what}"), id.clone());
            undo_redo(w, cx, &before, &after, "ctrl-z", &mut fault);
            return;
        }
    }
    let joined = op == Op::Join;
    if joined {
        // A selection from this paragraph into the next one
        let same = t != Target::Body || {
            let at: Vec<usize> = before.blocks.iter().enumerate().filter(|x| matches!(x.1, Block::Para(_))).map(|x| x.0).collect();
            k + 1 < at.len() && at[k + 1] == at[k] + 1
        };
        if k + 1 >= paras.len() || !same {
            return;
        }
    }
    let tail = if joined { dice.below(text(&paras[k + 1]).chars().count() + 1) } else { 0 };
    let keys = match op {
        Op::Type => "'ok'",
        Op::LineBreak => "shift-enter 'ok'",
        Op::WordBack => "ctrl-backspace",
        Op::WordOut => "ctrl-delete",
        Op::Heading => "alt-2",
        Op::Bullets => "ctrl-shift-l",
        Op::Underline => "ctrl-u",
        Op::Ime => "«庭の花»",
        Op::Enter => "enter 'ok'",
        Op::Backspace => "backspace",
        Op::Delete => "delete",
        Op::Bold => "ctrl-b",
        Op::Centre => "ctrl-e",
        Op::Replace | Op::Join => "'ok'",
        Op::CutPaste => "ctrl-x ctrl-v",
        Op::CopyPaste => "ctrl-c ctrl-v",
        Op::Move => ["left right", "home end", "up down", "ctrl-left shift-right", "pagedown pageup", "ctrl-home ctrl-end", "shift-down shift-end"][dice.below(7)],
    };
    let place = kind_of(&paras, k, off, t);
    let id = format!("{name} {t:?} para {k} char {a}..{b}");
    out.edits += 1;
    let mut fault = |what: String| out.add(format!("{op:?}\t{place}\t{what}"), id.clone());
    let end = if joined { base + s.len() + 1 + char_at(&text(&paras[k + 1]), tail) } else { base + char_at(&s, b) };
    put_caret(w, cx, t, base + char_at(&s, a), end);
    press(w, cx, keys);
    let after = doc(w, cx);
    // The screen and the document say the same
    let (shown, held) = w.update(cx, |this, _| {
        let held = match this.target {
            Target::Body => this.doc.body_text(),
            Target::Cell { table, row, col } => this.doc.tables().nth(table).map(|x| x.rows[row][col].paragraphs.iter().map(text).collect::<Vec<_>>().join("\n")).unwrap_or_default(),
        };
        (this.ed.text().to_string(), held)
    });
    if shown != held {
        fault("the text on the screen is not the text of the document".into());
    }
    if op == Op::Move {
        if after != before {
            fault("moving the caret changed the document".into());
        }
        return;
    }
    if let Some(what) = rest_changed(&before, &after, t) {
        fault(format!("changed: {what}"));
    }
    let now = paras_at(&after, t);
    let grown = now.len() as isize - paras.len() as isize;
    let want_grown = match op { Op::Enter => Some(1), Op::Join => Some(-1), Op::Backspace | Op::WordBack if c > 0 => Some(0), Op::Delete | Op::WordOut if c < n => Some(0), Op::Backspace | Op::Delete | Op::WordBack | Op::WordOut => None, _ => Some(0) };
    let empty_item = op == Op::Enter && n == 0 && p.list != ListKind::None;
    if want_grown.is_some_and(|g| g != grown) && !empty_item {
        fault(format!("{grown:+} paragraphs"));
    } else if !empty_item {
        // The paragraphs before and behind the edit
        let touched_old = 1 + joined as usize + (matches!(op, Op::Delete | Op::WordOut) && grown < 0) as usize;
        if matches!(op, Op::Backspace | Op::WordBack) && grown < 0 && k == 0 {
            // An empty paragraph behind the table that the document begins with goes, as in
            // Euro-Office
            if !matches!(before.blocks.first(), Some(Block::Table(_))) {
                fault("the first paragraph went away".into());
            }
            undo_redo(w, cx, &before, &after, "ctrl-z", &mut fault);
            return;
        }
        let first = if matches!(op, Op::Backspace | Op::WordBack) && grown < 0 { k - 1 } else { k };
        let touched_new = (touched_old as isize + grown + (matches!(op, Op::Backspace | Op::WordBack) && grown < 0) as isize) as usize;
        // The list button with the caret alone in an item works on all items of that level of the
        // list, as in Euro-Office
        let (mut now, mut paras) = (now.clone(), paras.clone());
        if op == Op::Bullets && p.list != ListKind::None && now.len() == paras.len() {
            let level = |p: &Paragraph| p.list_level.map(|l| l.level);
            for (i, x) in now.iter_mut().enumerate() {
                if i != k && paras[i].list_id == p.list_id && level(&paras[i]) == level(p) {
                    *x = paras[i].clone();
                }
            }
            // A list without an id is the items that stand together
            if p.list_id.is_none() {
                let same = |i: usize| paras[i].list != ListKind::None;
                let (mut a, mut b) = (k, k + 1);
                while a > 0 && same(a - 1) { a -= 1 }
                while b < paras.len() && same(b) { b += 1 }
                let own = now[k].clone();
                now.splice(a..b, (a..b).map(|_| Paragraph::default()));
                now[k] = own;
                paras.splice(a..b, (a..b).map(|_| Paragraph::default()));
            }
        }
        // The items of a list that comes from a style go off together too
        if op == Op::Bullets && now[k].list_off {
            for (i, x) in now.iter_mut().enumerate().filter(|(i, _)| *i != k) {
                if x.list_off && paras.get(i).is_some_and(|o| !o.list_off && o.style_id == p.style_id) {
                    x.list_off = false;
                }
            }
        }
        if now.get(..first) != paras.get(..first) {
            let i = now.iter().zip(&paras).position(|(x, y)| x != y).unwrap_or(0);
            fault(format!("changed: a paragraph before the edit ({})", differs(&paras[i], &now[i])));
        }
        let (r_old, r_new) = (first + touched_old + (matches!(op, Op::Backspace | Op::WordBack) && grown < 0) as usize, first + touched_new);
        // What a paragraph that goes held besides letters goes to its neighbour
        let held = |p: &Paragraph| p.sect.is_some() || p.page_break_before || !p.anchors.is_empty() || !p.images.is_empty();
        let gone_held = grown < 0 && paras[first..r_old.min(paras.len())].iter().any(held);
        if now.get(r_new..) != paras.get(r_old..) && !gone_held {
            let at = now[r_new.min(now.len())..].iter().zip(&paras[r_old.min(paras.len())..]).position(|(x, y)| x != y);
            if std::env::var_os("OFFICEWORK_TYPING_DETAIL").is_some() {
                let show = |v: &[Paragraph]| v.iter().map(|p| format!("{}{}", p.text_len(), if p.sect.is_some() { "s" } else { "" })).collect::<Vec<_>>().join(" ");
                eprintln!("{id}: was {} now {}; first {first}, was {} now {}", paras.len(), now.len(), show(&paras[k.saturating_sub(3)..(k + 8).min(paras.len())]), show(&now[k.saturating_sub(3)..(k + 8).min(now.len())]));
                let kinds = |d: &typeset::Document| d.blocks.iter().map(|b| if matches!(b, Block::Table(_)) { 'T' } else { 'p' }).collect::<String>();
                eprintln!("{}\n{}", kinds(&before), kinds(&after));
            }
            let what = at.map_or("their number".into(), |i| format!("{} behind: {}", if i == 0 { "right" } else { "further" }, differs(&paras[r_old + i], &now[r_new + i])));
            fault(format!("changed: a paragraph behind the edit ({grown:+}, {what})"));
        }
        let look = |i: usize| -> Option<&Run> { ls.get(i.wrapping_sub(1)).or(ls.first()).map(|x| &x.1) };
        let q = &now[first];
        let got = letters(q);
        let same_letters = |x: &[(char, Run)], y: &[(char, Run)]| x == y;
        let typed_ok = |x: &[(char, Run)], word: &str, l: Option<&Run>| {
            x.iter().map(|c| c.0).collect::<String>() == word && l.is_none_or(|l| x.iter().all(|c| seen_look(&c.1) == seen_look(l)))
        };
        match op {
            Op::Type | Op::Ime | Op::Replace => {
                let word = if op == Op::Ime { "庭の花" } else { "ok" };
                let m = word.chars().count();
                if got.len() != n - (b - a) + m || !same_letters(&got[..a], &ls[..a]) || !same_letters(&got[a + m..], &ls[b..]) {
                    fault("letters that were there changed".into());
                } else if !typed_ok(&got[a..a + m], word, if op == Op::Replace { ls.get(a).map(|x| &x.1) } else { look(a) }) {
                    fault("the typed letters have another look".into());
                }
                if frame(q) != frame(p) {
                    fault(format!("the paragraph changed: {}", differs(&frame(p), &frame(q))));
                }
            }
            Op::Enter => {
                let q2 = &now[first + 1];
                let second = letters(q2);
                if !same_letters(&got, &ls[..c]) || second.len() != n - c + 2 || !same_letters(&second[2..], &ls[c..]) {
                    fault("letters that were there changed".into());
                } else if !(p.style != ParaStyle::Body && c == n) && !typed_ok(&second[..2], "ok", look(c)) && !typed_ok(&second[..2], "ok", ls.get(c).map(|x| &x.1)) {
                    // The look of the letter before Enter, or of the letter that is now behind it
                    let one = |r: &Run| Paragraph { runs: vec![r.clone()], ..Default::default() };
                    fault(format!("the letters after Enter have another look ({})", look(c).map_or(String::new(), |l| differs(&one(l), &one(&second[0].1)))));
                }
                if frame(q) != frame(p) {
                    fault(format!("the first paragraph changed: {}", differs(&frame(p), &frame(q))));
                }
                if matches!(p.style, ParaStyle::Heading(_)) && c == n {
                    // A style that names no next one goes on (`w:next`, ECMA-376 17.7.4.10)
                    let own = p.style_id.as_ref().and_then(|id| before.styles.iter().find(|s| &s.id == id));
                    if q2.style != ParaStyle::Body && own.is_none_or(|s| s.next.as_ref().is_some_and(|x| *x != s.id)) {
                        fault(format!("after a heading comes {:?}", q2.style).chars().take_while(|x| *x != '(').collect());
                    }
                } else if c == n && p.style_id != q2.style_id {
                    // The style's `w:next`
                } else if frame(q2) != frame(p) {
                    fault(format!("the new paragraph is not like the first: {}", differs(&frame(p), &frame(q2))));
                }
            }
            Op::Backspace if c > 0 => {
                // One letter as the user sees it may be more than one `char`
                let gone = n - got.len().min(n);
                if gone > c {
                    fault("letters behind the caret were taken".into());
                } else if gone == 0 || !same_letters(&got[..c - gone], &ls[..c - gone]) || !same_letters(&got[c - gone..], &ls[c..]) {
                    fault("not the letter before the caret was taken".into());
                }
                if frame(q) != frame(p) {
                    fault(format!("the paragraph changed: {}", differs(&frame(p), &frame(q))));
                }
            }
            Op::Delete if c < n => {
                let gone = n - got.len().min(n);
                if gone == 0 || !same_letters(&got[..c], &ls[..c]) || !same_letters(&got[c..], &ls[c + gone..]) {
                    fault("not the letter behind the caret was taken".into());
                }
                if frame(q) != frame(p) {
                    fault(format!("the paragraph changed: {}", differs(&frame(p), &frame(q))));
                }
            }
            Op::WordBack if c > 0 => {
                let gone = n - got.len().min(n);
                if gone == 0 || gone > c || !same_letters(&got[..c - gone], &ls[..c - gone]) || !same_letters(&got[c - gone..], &ls[c..]) {
                    fault("not the word before the caret was taken".into());
                }
            }
            Op::WordOut if c < n => {
                let gone = n - got.len().min(n);
                if gone == 0 || gone > n - c || !same_letters(&got[..c], &ls[..c]) || !same_letters(&got[c..], &ls[c + gone..]) {
                    fault("not the word behind the caret was taken".into());
                }
            }
            Op::LineBreak => {
                if got.len() != n + 3 || got[c].0 != '\n' || !same_letters(&got[..c], &ls[..c]) || !same_letters(&got[c + 3..], &ls[c..]) {
                    fault("letters that were there changed".into());
                } else if !typed_ok(&got[c + 1..c + 3], "ok", look(c)) {
                    fault("the letters behind the line break have another look".into());
                }
                if frame(q) != frame(p) {
                    fault(format!("the paragraph changed: {}", differs(&frame(p), &frame(q))));
                }
            }
            Op::Heading | Op::Bullets => {
                if got.iter().map(|x| x.0).ne(ls.iter().map(|x| x.0)) {
                    fault("letters changed".into());
                }
                if op == Op::Heading && q.style != ParaStyle::Heading(2) {
                    fault("it is no heading".into());
                }
                if op == Op::Bullets && q.list == p.list && q.list_off == p.list_off {
                    fault(format!("the list did not change ({:?} {:?} {:?}, off {})", p.style, p.style_id, p.list, p.list_off));
                }
                if op == Op::Bullets && q.style != p.style {
                    fault("the style changed".into());
                }
            }
            Op::Underline => {
                let on = !ls[a..b].iter().all(|x| x.1.fmt.underline);
                if got.len() != n || got[a..b].iter().any(|x| x.1.fmt.underline != on) {
                    fault("the selection is not all underlined (or all not)".into());
                } else if !same_letters(&got[..a], &ls[..a]) || !same_letters(&got[b..], &ls[b..]) {
                    fault("letters outside the selection changed".into());
                }
            }
            Op::Backspace | Op::Delete | Op::WordBack | Op::WordOut => {
                let all = |v: &[Paragraph]| v.iter().map(text).collect::<String>();
                if all(&now) != all(&paras) {
                    fault("letters were lost where two paragraphs join".into());
                }
            }
            Op::Bold => {
                let on = !ls[a..b].iter().all(|x| x.1.fmt.bold);
                let bare = |v: &[(char, Run)]| v.iter().map(|(c, r)| { let mut r = r.clone(); r.fmt.bold = false; (*c, seen_look(&r)) }).collect::<Vec<_>>();
                if got.len() != n || got[a..b].iter().any(|x| x.1.fmt.bold != on) {
                    fault("the selection is not all bold (or all not bold)".into());
                } else if !same_letters(&got[..a], &ls[..a]) || !same_letters(&got[b..], &ls[b..]) {
                    fault("letters outside the selection changed".into());
                } else if bare(&got) != bare(&ls) {
                    fault("Bold changed another part of the look".into());
                }
            }
            Op::Centre => {
                if !same_letters(&got, &ls) {
                    fault("letters changed".into());
                }
                let mut f = frame(p);
                (f.align, f.align_explicit) = (q.align, q.align_explicit);
                if f != frame(q) {
                    fault(format!("the paragraph changed: {}", differs(&f, &frame(q))));
                }
            }
            Op::CutPaste | Op::CopyPaste => {
                let bare = |v: &[(char, Run)]| v.iter().map(|(c, r)| (*c, seen_look(r))).collect::<Vec<_>>();
                if got.iter().map(|x| x.0).ne(ls.iter().map(|x| x.0)) {
                    fault("the text is not what it was".into());
                } else if bare(&got) != bare(&ls) {
                    fault("the look is not what it was".into());
                }
                if frame(q) != frame(p) {
                    fault(format!("the paragraph changed: {}", differs(&frame(p), &frame(q))));
                }
            }
            Op::Join => {
                let next = letters(&paras[k + 1]);
                if got.len() != a + 2 + next.len() - tail {
                    fault(format!("{:+} letters when two paragraphs are joined", got.len() as isize - (a + 2) as isize - next.len() as isize + tail as isize));
                } else if !same_letters(&got[..a], &ls[..a]) || !same_letters(&got[a + 2..], &next[tail..]) {
                    let bad = if !same_letters(&got[..a], &ls[..a]) { "before" } else { "behind" };
                    let same_text = got[a + 2..].iter().map(|x| x.0).eq(next[tail..].iter().map(|x| x.0));
                    let look = got[a + 2..].iter().zip(&next[tail..]).find(|(x, y)| x != y).map(|(x, y)| differs(&Paragraph { runs: vec![y.1.clone()], ..Default::default() }, &Paragraph { runs: vec![x.1.clone()], ..Default::default() }));
                    fault(format!("letters {bad} the selection changed (same text: {same_text}, {look:?})"));
                }
            }
            Op::Move => {}
        }
    }
    undo_redo(w, cx, &before, &after, keys, &mut fault);
}

/// Undo to the document before, whole; Redo to the one after; and Undo again
fn undo_redo(w: &W, cx: Cx, before: &typeset::Document, after: &typeset::Document, keys: &str, fault: &mut dyn FnMut(String)) {
    let mut steps = 0;
    let most = keys.chars().count().max(4);
    while steps < most && doc(w, cx).blocks != before.blocks {
        cx.simulate_keystrokes("ctrl-z");
        steps += 1;
    }
    let back = doc(w, cx);
    if back.blocks != before.blocks {
        fault("Undo does not give the document back".into());
        let d = before.clone();
        w.update(cx, |this, _| this.set_doc(d));
        return;
    }
    if &back != before {
        fault("Undo leaves a part of the document changed".into());
    }
    for _ in 0..steps {
        cx.simulate_keystrokes("ctrl-y");
    }
    if &doc(w, cx) != after {
        fault("Redo does not give the edit back".into());
    }
    for _ in 0..steps {
        cx.simulate_keystrokes("ctrl-z");
    }
    if doc(w, cx).blocks != before.blocks {
        let d = before.clone();
        w.update(cx, |this, _| this.set_doc(d));
        fault("the second Undo does not give the document back".into());
    }
}

// ---- tables ------------------------------------------------------------------------------

fn span(c: &Cellbox) -> usize {
    c.col_span.max(1) as usize
}

fn width(t: &Table) -> Vec<usize> {
    t.rows.iter().map(|r| r.iter().map(span).sum()).collect()
}

fn cell_text(c: &Cellbox) -> String {
    c.paragraphs.iter().map(text).collect::<Vec<_>>().join("\n")
}

/// The words of the cells that are shown, in order
fn words(t: &Table) -> Vec<String> {
    t.rows.iter().flatten().filter(|c| c.v_merge != VMerge::Continue).map(cell_text).filter(|s| !s.is_empty()).collect()
}

/// What is wrong with the shape of a table
fn shape_fault(t: &Table) -> Option<&'static str> {
    if t.rows.iter().any(|r| r.is_empty()) {
        return Some("a row without cells");
    }
    if t.rows.iter().flatten().any(|c| c.paragraphs.is_empty()) {
        return Some("a cell without a paragraph");
    }
    let cols = t.col_mm.len();
    if cols > 0 && width(t).iter().any(|w| *w != cols) {
        return Some("a row that is not as wide as the table");
    }
    // A cell that goes on from above has one above it at the same place and as wide
    for (r, row) in t.rows.iter().enumerate() {
        let mut at = 0;
        for c in row {
            if c.v_merge == VMerge::Continue {
                let mut x = 0;
                let above = r.checked_sub(1).and_then(|r| t.rows[r].iter().find(|u| { let hit = x == at; x += span(u); hit }));
                if !above.is_some_and(|u| u.v_merge != VMerge::None && span(u) == span(c)) {
                    return Some("a merged cell without its beginning");
                }
            }
            at += span(c);
        }
    }
    None
}

/// The mouse on the lines and at the sides of a table: the line ends up where it was dragged on the
/// screen, nothing but the size changes, and what is selected is the row, the column or the cell
fn table_mouse(w: &W, cx: Cx, dice: &mut Dice, fault: &mut dyn FnMut(String), (ti, r, c): (usize, usize, usize), op: &'static str) {
    use crate::tablemouse::Spot;
    let before = doc(w, cx);
    let t = before.tables().nth(ti).unwrap();
    let at = |this: &Writer| this.page.cell_boxes.iter().find(|b| (b.table, b.row, b.col) == (ti, r, c)).copied();
    let by = (2 + dice.below(12)) as f32 * if dice.below(2) == 0 { 1.0 } else { -1.0 };
    let steps = w.update(cx, |this, _| this.undo_stack.len());
    let moved = w.update(cx, |this, _| -> Result<bool, String> {
        this.extent = None;
        let Some(b) = at(this) else { return Ok(false) }; // a cell that is not drawn
        let pb = this.page_box();
        let on = |x: f32, y: f32| (pb.px_x(x + this.left_at(y)), pb.px_y(y));
        let mm = crate::PX_PER_MM * this.zoom;
        let (want, p) = match op {
            "drag a column line" => (Spot::Col { table: ti, k: t.grid_of(r, c).end }, on(b.x_mm + b.w_mm, b.top_mm + b.h_mm / 2.0)),
            "drag a row line" => (Spot::Row { table: ti, row: t.merge_rows(r, c).end - 1 }, on(b.x_mm + b.w_mm / 2.0, b.top_mm + b.h_mm)),
            "press beside a row" => (Spot::SelRow { table: ti, row: r }, on(b.x_mm - 3.0, b.top_mm + b.h_mm / 2.0)),
            "press above a column" => (Spot::SelCol { table: ti, row: r, col: c }, on(b.x_mm + b.w_mm / 2.0, b.top_mm)),
            _ => (Spot::SelCell { table: ti, row: r, col: c }, on(b.x_mm + 1.3, b.top_mm + b.h_mm / 2.0)),
        };
        if (op == "press beside a row" && c != 0) || (op == "press above a column" && r != 0) || b.h_mm < 4.0 || b.w_mm < 6.0 {
            return Ok(false);
        }
        let left = t.cell_mar_mm.map_or(1.9, |m| m[3]);
        if op.ends_with("margin") && left < 1.5 {
            return Ok(false);
        }
        let got = this.table_spot(p.0, p.1);
        if got != Some(want) {
            // Another table beside or over this one takes the press
            let over = this.page.cell_boxes.iter().filter(|q| q.table != ti).any(|q| q.x_mm < b.x_mm + b.w_mm + 9.0 && q.x_mm + q.w_mm > b.x_mm - 9.0 && q.top_mm < b.top_mm + b.h_mm + 1.0 && q.top_mm + q.h_mm > b.top_mm - 1.0);
            return if over { Ok(false) } else { Err(format!("the press finds {got:?} in place of {want:?}")) };
        }
        this.table_press(p.0, p.1);
        let d = if op.starts_with("drag") { by * mm } else { 0.0 };
        this.table_drag_to(p.0 + d, p.1 + d);
        let to = this.table_drag.map_or(0.0, |d| d.now);
        this.table_drop();
        if op.starts_with("drag") {
            let Some(n) = at(this) else { return Err("the cell is not drawn any more".into()) };
            let (is, was) = if op.contains("column") { (n.x_mm + n.w_mm - n.x_mm, to - b.x_mm) } else { (n.h_mm, to - b.top_mm) };
            // A row is never lower than its text
            if (is - was).abs() > 0.5 && !(op.contains("row line") && is > was) {
                return Err(format!("the line was let go at {was:.1} mm and stands at {is:.1} mm"));
            }
        }
        Ok(true)
    });
    match moved {
        Ok(false) => return,
        Err(e) => return fault(e),
        Ok(true) => {}
    }
    let after = doc(w, cx);
    if op.starts_with("press") {
        if before != after || w.update(cx, |this, _| this.undo_stack.len()) != steps {
            fault("a press changed the document".into());
        }
        let cells = w.update(cx, |this, _| this.table_block().map(|b| b.cells).unwrap_or_default());
        let g = t.grid_of(r, c);
        let right = match op {
            // The part of a cell that is merged from above goes with the row where it begins
            "press beside a row" => (0..t.rows[r].len()).all(|x| cells.contains(&(r, x)) || t.rows[r][x].v_merge == VMerge::Continue || t.rows[r][x].row_pad.is_some()),
            "press above a column" => (0..t.rows.len()).all(|y| cells.iter().any(|q| q.0 == y && { let h = t.grid_of(q.0, q.1); h.start < g.end && h.end > g.start })),
            _ => cells.first() == Some(&(r, c)),
        };
        if !right {
            fault(format!("the wrong cells are selected: {cells:?}"));
        }
        return;
    }
    let u = after.tables().nth(ti).unwrap();
    if body_paras(&before) != body_paras(&after) || words(t) != words(u) || u.rows.len() != t.rows.len() || shape_fault(u).is_some() {
        fault("more than the size changed".into());
    }
    for (i, x) in before.tables().enumerate().filter(|(i, _)| *i != ti) {
        if after.tables().nth(i) != Some(x) {
            return fault("another table changed".into());
        }
    }
    w.update(cx, |this, _| this.undo_step());
    if doc(w, cx).tables().nth(ti) != Some(t) {
        fault("Undo does not come back".into());
    }
}

const TABLE_OPS: [&str; 25] = ["fill cells", "cells middle", "row height", "cells to cells", "rows to rows", "t-row-above", "t-row-below", "t-col-left", "t-col-right", "t-del-row", "t-del-col", "t-del-table", "t-dist-rows", "t-dist-cols",
    "cell-merge", "cell-split", "tab", "type over cells", "clear cells", "copy cells",
    "drag a column line", "drag a row line", "press beside a row", "press above a column", "press in a cell's margin"];

fn table_edit(w: &W, cx: Cx, dice: &mut Dice, out: &mut Faults, name: &str, op: &'static str) {
    let before = doc(w, cx);
    let tables: Vec<&Table> = before.tables().collect();
    if tables.is_empty() {
        return;
    }
    let ti = dice.below(tables.len());
    let t = tables[ti];
    if t.external.is_some() || t.rows.is_empty() || shape_fault(t).is_some() {
        return; // the file itself has a table with a fault: nothing can be said of it
    }
    let pick = |dice: &mut Dice| {
        let r = dice.below(t.rows.len());
        (r, dice.below(t.rows[r].len()))
    };
    let (r, c) = pick(dice);
    if t.rows[r][c].v_merge == VMerge::Continue {
        return;
    }
    let (mut r2, mut c2) = (r, c);
    let many = matches!(op, "cell-merge" | "type over cells" | "clear cells" | "copy cells") || dice.below(3) == 0;
    if many && op != "tab" && op != "cell-split" {
        (r2, c2) = pick(dice);
        // The mouse cannot end on the lower part of a merged cell
        if t.rows[r2][c2].v_merge == VMerge::Continue {
            return;
        }
    }
    let merged = t.rows.iter().flatten().any(|c| span(c) > 1 || c.v_merge != VMerge::None);
    let id = format!("{name} table {ti} cells {r},{c} to {r2},{c2}");
    let sort = if merged { "merged table" } else { "plain table" };
    let to = pick(dice);
    if t.rows[to.0][to.1].v_merge == VMerge::Continue && op.contains(" to ") {
        return;
    }
    out.edits += 1;
    let mut fault = |what: String| out.add(format!("{op}\t{sort}\t{what}"), id.clone());
    if op.starts_with("drag ") || op.starts_with("press ") {
        table_mouse(w, cx, dice, &mut fault, (ti, r, c), op);
        return;
    }
    put_caret(w, cx, Target::Cell { table: ti, row: r, col: c }, 0, 0);
    if (r2, c2) != (r, c) {
        w.update(cx, |this, _| {
            this.extent = Some((TextPoint { cell: Some((ti, r, c)), byte: 0 }, TextPoint { cell: Some((ti, r2, c2)), byte: 0 }));
        });
    }
    let can = w.update(cx, |this, _| match op { "cell-merge" => this.cell_can_merge(), "cell-split" => this.cell_can_split(), _ => true });
    if !can {
        return;
    }
    match op {
        "tab" => press(w, cx, "tab"),
        "fill cells" => w.update(cx, |this, _| this.cell(|c| (c.shade, c.shade_explicit) = (Some("A1B2C3".into()), true))),
        "cells middle" => w.update(cx, |this, cx| this.run_cmd("middle", cx)),
        "row height" => w.update(cx, |this, _| this.rp_apply("t-h", 2.0)),
        "cells to cells" | "rows to rows" => {
            if op == "rows to rows" {
                let last = t.rows[r2.max(r)].len() - 1;
                // Not a selection the mouse can make: an end on the lower part of a merged cell. And
                // a row of one cell is that cell
                if t.rows[r.min(r2)][0].v_merge == VMerge::Continue || t.rows[r.max(r2)][last].v_merge == VMerge::Continue || (r == r2 && last == 0) {
                    return;
                }
                w.update(cx, |this, _| this.extent = Some((TextPoint { cell: Some((ti, r.min(r2), 0)), byte: 0 }, TextPoint { cell: Some((ti, r.max(r2), last)), byte: 0 })));
            }
            press(w, cx, "ctrl-c");
            put_caret(w, cx, Target::Cell { table: ti, row: to.0, col: to.1 }, 0, 0);
            press(w, cx, "ctrl-v");
        }
        "type over cells" => press(w, cx, "'ok'"),
        "clear cells" => press(w, cx, "delete"),
        "copy cells" => press(w, cx, "ctrl-c"),
        "cell-split" => {
            w.update(cx, |this, _| this.cell_split_to(2, 1));
        }
        _ => {
            cx.update(|window, cx| w.update(cx, |this, cx| this.ctx_action(op, window, cx)));
        }
    }
    cx.run_until_parked();
    let after = doc(w, cx);
    let now: Vec<&Table> = after.tables().collect();
    // The last cell the caret can go to: what comes after it are only parts of merged cells
    let last_cell = op == "tab" && !t.rows.iter().enumerate().skip(r).any(|(y, row)| row.iter().enumerate().any(|(x, q)| (y, x) > (r, c) && q.v_merge != VMerge::Continue && q.row_pad.is_none()));
    let gone = now.len() < tables.len();
    if body_paras(&before) != body_paras(&after) && op != "t-del-table" && !gone {
        fault("the body changed".into());
    }
    for (i, x) in tables.iter().enumerate().filter(|(i, _)| *i != ti) {
        let j = if gone && i > ti { i - 1 } else { i };
        if now.get(j) != Some(x) {
            fault("another table changed".into());
            break;
        }
    }
    if gone {
        if !matches!(op, "t-del-table" | "t-del-row" | "t-del-col") {
            fault("the table went away".into());
        }
    } else if op == "t-del-table" {
        fault("the table is still there".into());
    } else {
        let u = now[ti];
        if let Some(f) = shape_fault(u) {
            fault(f.into());
        }
        let (rows, cols) = (u.rows.len() as isize - t.rows.len() as isize, u.col_mm.len() as isize - t.col_mm.len() as isize);
        let (old, new) = (words(t), words(u));
        // The chosen cells, worked out from the grid: those that begin in the rows and touch the
        // columns between the two
        let chosen: Vec<(usize, usize)> = grid(t).map_or(vec![], |g| {
            let own = |r: usize, c: usize| { let a = t.rows[r][..c].iter().map(span).sum::<usize>(); (a, a + span(&t.rows[r][c])) };
            let ((a, b), (a2, b2)) = (own(r, c), own(r2, c2));
            let mut v: Vec<_> = (r.min(r2)..=r.max(r2)).flat_map(|y| g[y][a.min(a2)..b.max(b2)].to_vec()).filter(|o| o.0 >= r.min(r2) && t.rows[o.0][o.1].row_pad.is_none()).collect();
            v.sort();
            v.dedup();
            v
        });
        let tops = |t: &Table, f: &dyn Fn(&typeset::Cellbox) -> bool| -> Vec<(usize, usize)> {
            t.rows.iter().enumerate().flat_map(|(r, row)| row.iter().enumerate().filter(|(_, c)| c.v_merge != VMerge::Continue && f(c)).map(move |(c, _)| (r, c)).collect::<Vec<_>>()).collect()
        };
        match op {
            "fill cells" if !chosen.is_empty() => {
                if tops(u, &|c| c.shade.as_deref() == Some("A1B2C3")) != chosen {
                    fault("other cells than the chosen ones have the colour".into());
                }
                if old != new || rows != 0 || cols != 0 {
                    fault("the table changed".into());
                }
            }
            "cells middle" if !chosen.is_empty() => {
                let was = tops(t, &|c| c.valign == book::VAlign::Middle);
                let mut want = chosen.clone();
                want.extend(was);
                want.sort();
                want.dedup();
                if tops(u, &|c| c.valign == book::VAlign::Middle) != want {
                    fault("other cells than the chosen ones are in the middle".into());
                }
            }
            "row height" => {
                for y in 0..u.rows.len() {
                    let (h, h0) = (u.row_mm.get(y).copied().unwrap_or(0.0), t.row_mm.get(y).copied().unwrap_or(0.0));
                    let inside = y >= r.min(r2) && y <= r.max(r2);
                    if (inside && (h - 20.0).abs() > 0.01) || (!inside && h != h0) {
                        fault(format!("a row {} the chosen ones has the wrong height", if inside { "of" } else { "outside" }));
                        break;
                    }
                }
            }
            "rows to rows" => {
                if rows != (r.max(r2) - r.min(r2) + 1) as isize || cols != 0 {
                    fault(format!("rows {rows:+}, columns {cols:+} for {} rows", r.max(r2) - r.min(r2) + 1));
                }
                if old.iter().any(|k| !new.contains(k)) {
                    fault("words of the cells went away".into());
                }
            }
            "cells to cells" if chosen.len() > 1 => {
                let copied: Vec<String> = chosen.iter().map(|&(y, x)| cell_text(&t.rows[y][x])).filter(|s| !s.is_empty()).collect();
                let all = new.join("\n");
                if copied.iter().any(|k| !all.contains(k.as_str())) {
                    fault("copied words are not there".into());
                }
            }
            "t-row-above" | "t-row-below" => {
                if rows < 1 || cols != 0 {
                    fault(format!("rows {rows:+}, columns {cols:+}"));
                }
                if old != new {
                    fault("words of the cells changed".into());
                }
            }
            "t-col-left" | "t-col-right" => {
                if rows != 0 || (cols < 1 && !t.col_mm.is_empty()) {
                    fault(format!("rows {rows:+}, columns {cols:+}"));
                }
                if old != new {
                    fault("words of the cells changed".into());
                }
            }
            "t-del-row" => {
                let (a, b) = (r.min(r2), r.max(r2));
                if rows != -((b - a + 1) as isize) {
                    fault(format!("rows {rows:+} for {} selected", if a == b { "one" } else { "some" }));
                }
                let keep: Vec<String> = t.rows.iter().enumerate().filter(|(i, _)| *i < a || *i > b).flat_map(|(_, r)| r).filter(|c| c.v_merge != VMerge::Continue).map(cell_text).filter(|s| !s.is_empty()).collect();
                if keep.iter().any(|k| !new.contains(k)) {
                    fault("words of other rows went away".into());
                }
            }
            // A row whose cells all go is taken out as well
            "t-del-col" => {
                if rows > 0 || (cols > -1 && !t.col_mm.is_empty()) {
                    fault(format!("rows {rows:+}, columns {cols:+}"));
                }
            }
            "t-dist-rows" | "t-dist-cols" | "copy cells" if old != new => fault("words of the cells changed".into()),
            "copy cells" if after.blocks != before.blocks => fault("copying changed the document".into()),
            "cell-merge" | "cell-split" => {
                // The words of the block come together, so they are compared without their order
                let sorted = |v: &Vec<String>| {
                    let mut c: Vec<char> = v.concat().chars().filter(|c| *c != '\n').collect();
                    c.sort_unstable();
                    c
                };
                if sorted(&old) != sorted(&new) {
                    fault("words of the cells changed".into());
                }
            }
            "tab" => {
                if last_cell && rows != 1 {
                    fault("Tab in the last cell adds no row".into());
                }
                if !last_cell && after.blocks != before.blocks {
                    fault("Tab changed the document".into());
                }
            }
            "clear cells" if (r2, c2) != (r, c) => {
                if rows != 0 || cols != 0 {
                    fault(format!("rows {rows:+}, columns {cols:+}"));
                }
            }
            _ => {}
        }
    }
    undo_redo(w, cx, &before, &after, "undo", &mut fault);
}

// ---- borders ------------------------------------------------------------------------------

/// Which cell stands at each place of the grid (row, column), a merged cell at all of its places
fn grid(t: &Table) -> Option<Vec<Vec<(usize, usize)>>> {
    let mut g: Vec<Vec<(usize, usize)>> = vec![];
    for (r, row) in t.rows.iter().enumerate() {
        let mut line = vec![];
        for (c, cell) in row.iter().enumerate() {
            let owner = if cell.v_merge == VMerge::Continue { *g.last()?.get(line.len())? } else { (r, c) };
            line.extend(std::iter::repeat_n(owner, span(cell)));
        }
        g.push(line);
    }
    let w = g[0].len();
    g.iter().all(|l| l.len() == w).then_some(g)
}

/// Every line of the table that can be drawn, by its place: (0 a line above or below, 1 one to the
/// left or right; row; column), and whether it is drawn. A line of one of its two cells is drawn
/// although the other says that it has none, and the word of a cell wins over the table's
/// (ECMA-376 17.4.66, rules 5 and 6)
fn lines_of(t: &Table, g: &[Vec<(usize, usize)>]) -> BTreeMap<(u8, usize, usize), bool> {
    let (rows, cols) = (g.len(), g[0].len());
    let e = t.borders;
    // What the cell at a place says of its side
    let says = |r: usize, c: usize, side: usize| {
        // Each part of a merged cell speaks for its own row, and the last one for the bottom side
        let (mut at, mut i) = (0, 0);
        while at + span(&t.rows[r][i]) <= c {
            at += span(&t.rows[r][i]);
            i += 1;
        }
        t.rows[r][i].borders.side(side)
    };
    let both = |a: Option<bool>, b: Option<bool>, table: bool| match (a, b) {
        (None, None) => table,
        _ => a == Some(true) || b == Some(true),
    };
    let mut out = BTreeMap::new();
    for r in 0..=rows {
        for c in 0..cols {
            if r > 0 && r < rows && g[r][c] == g[r - 1][c] {
                continue;
            }
            let up = (r > 0).then(|| says(r - 1, c, 2)).flatten();
            let down = (r < rows).then(|| says(r, c, 0)).flatten();
            out.insert((0, r, c), both(up, down, if r == 0 { e.top } else if r == rows { e.bottom } else { e.inside_h }));
        }
    }
    for r in 0..rows {
        for c in 0..=cols {
            if c > 0 && c < cols && g[r][c] == g[r][c - 1] {
                continue;
            }
            let left = (c > 0).then(|| says(r, c - 1, 3)).flatten();
            let right = (c < cols).then(|| says(r, c, 1)).flatten();
            out.insert((1, r, c), both(left, right, if c == 0 { e.left } else if c == cols { e.right } else { e.inside_v }));
        }
    }
    out
}

/// The lines of the table that are drawn on the page although no cell has them, or are not drawn
/// although one has. Only the lines are looked at, so the cells are laid out without their words
fn drawn_faults(d: &typeset::Document, ti: usize) -> Vec<String> {
    let Some(t) = d.tables().nth(ti) else { return vec![] };
    let Some(g) = grid(t) else { return vec![] };
    let mut t = t.clone();
    for c in t.rows.iter_mut().flatten() {
        c.paragraphs = vec![Paragraph::default()];
    }
    let want = lines_of(&t, &g);
    let one = typeset::Document { blocks: vec![Block::Table(t.clone())], ..Default::default() };
    let sheet = match paper::doc_to_sheet(&one, None) {
        Ok(x) => x.0,
        Err(e) => return vec![format!("the table is not laid out: {e}")],
    };
    let (rows, cols) = (g.len(), g[0].len());
    // Where the rows and the grid columns stand
    let (mut ys, mut xs) = (vec![None; rows + 1], vec![None; cols + 1]);
    for b in sheet.cell_boxes.iter().filter(|b| b.row < rows && b.col < t.rows[b.row].len()) {
        let at: usize = t.rows[b.row][..b.col].iter().map(span).sum();
        xs[at] = Some(b.x_mm);
        xs[at + span(&t.rows[b.row][b.col])] = Some(b.x_mm + b.w_mm);
        ys[b.row] = Some(b.top_mm);
        if t.rows[b.row][b.col].v_merge == VMerge::None {
            ys[b.row + 1].get_or_insert(b.top_mm + b.h_mm);
        }
    }
    let pad = |r: usize, c: usize| t.rows[g[r][c].0][g[r][c].1].row_pad.is_some();
    let mut out = vec![];
    for (&(dir, r, c), &yes) in &want {
        let near = if dir == 0 { [(r.wrapping_sub(1), c), (r, c)] } else { [(r, c.wrapping_sub(1)), (r, c)] };
        if near.iter().any(|&(r, c)| r < rows && c < cols && pad(r, c)) {
            continue;
        }
        // The place of the line, and the two ends of this piece of it
        let (at, ends) = if dir == 0 { (ys[r], (xs[c], xs.get(c + 1).copied().flatten())) } else { (xs[c], (ys[r], ys[r + 1])) };
        let (Some(at), (Some(e0), Some(e1))) = (at, ends) else { continue };
        // Two lines closer than this cannot be told apart
        let others = if dir == 0 { &ys } else { &xs };
        if e1 - e0 < 0.5 || others.iter().flatten().any(|o| (o - at).abs() > 0.001 && (o - at).abs() < 2.0) {
            continue;
        }
        let (i, j) = if dir == 0 { (1, 0) } else { (0, 1) };
        let mid = (e0 + e1) / 2.0;
        let drawn = sheet.rules.iter().any(|l| (l.at[i] - l.at[i + 2]).abs() < 0.01 && (l.at[i] - at).abs() < 1.0 && l.at[j] <= mid && mid <= l.at[j + 2]);
        if drawn != yes {
            out.push(format!("{}{dir}:{r}.{c}", if yes { "not drawn " } else { "drawn " }));
        }
    }
    out
}

const BORDERS: [&str; 10] = ["top", "left", "bottom", "right", "all", "outer", "none", "inner", "between", "innerv"];

/// A border from the list on the selected cells: the lines it names are drawn (or taken off), and
/// every other line of the table is as it was
fn border_edit(w: &W, cx: Cx, dice: &mut Dice, out: &mut Faults, name: &str, op: &'static str) {
    let before = doc(w, cx);
    let tables: Vec<&Table> = before.tables().collect();
    if tables.is_empty() {
        return;
    }
    let ti = dice.below(tables.len());
    let t = tables[ti];
    if t.external.is_some() || t.rows.is_empty() || shape_fault(t).is_some() {
        return;
    }
    let Some(g) = grid(t) else { return };
    let (rows, cols) = (g.len(), g[0].len());
    // One cell, some cells, a row, a column, the whole table
    let (mut r0, mut r1, mut c0, mut c1) = (dice.below(rows), dice.below(rows), dice.below(cols), dice.below(cols));
    let what = match dice.below(5) {
        0 => { (r1, c1) = (r0, c0); "one cell" }
        1 => "some cells",
        2 => { (r1, c0, c1) = (r0, 0, cols - 1); "a row" }
        3 => { (r0, r1, c1) = (0, rows - 1, c0); "a column" }
        _ => { (r0, r1, c0, c1) = (0, rows - 1, 0, cols - 1); "the whole table" }
    };
    ((r0, r1), (c0, c1)) = ((r0.min(r1), r0.max(r1)), (c0.min(c1), c0.max(c1)));
    let inside = |r: usize, c: usize| r >= r0 && r <= r1 && c >= c0 && c <= c1;
    // A selection that cuts through a merged cell is another matter
    let mut owners: Vec<(usize, usize)> = vec![];
    for r in r0..=r1 {
        for c in c0..=c1 {
            owners.push(g[r][c]);
        }
    }
    let cut = (0..rows).any(|r| (0..cols).any(|c| !inside(r, c) && owners.contains(&g[r][c])));
    if cut {
        return;
    }
    // The empty places beside a row (`w:gridBefore`) are no cells
    if owners.iter().any(|o| t.rows[o.0][o.1].row_pad.is_some()) {
        return;
    }
    owners.sort();
    owners.dedup();
    let one = owners.len() == 1;
    let (first, last) = (g[r0][c0], g[r1][c1]);
    // A selection that ends on a merged cell reaches to the row where that cell begins
    if !one && last.0 != r1 {
        return;
    }
    out.edits += 1;
    put_caret(w, cx, Target::Cell { table: ti, row: first.0, col: first.1 }, 0, 0);
    w.update(cx, |this, _| {
        if !one {
            this.extent = Some((TextPoint { cell: Some((ti, first.0, first.1)), byte: 0 }, TextPoint { cell: Some((ti, last.0, last.1)), byte: 0 }));
        }
        // A width and a colour no line of the file has: the press draws, it does not take off
        (this.bd_width, this.bd_colour) = (4.5, Some([1, 2, 3]));
    });
    let id = format!("{name} table {ti} rows {r0}..{r1} columns {c0}..{c1}");
    let mut fault = |x: String| out.add(format!("border {op}\t{what}\t{x}"), id.clone());
    w.update(cx, |this, _| {
        this.acted = false;
        this.border_press(op);
        this.acted = false;
    });
    cx.run_until_parked();
    let after = doc(w, cx);
    if body_paras(&before) != body_paras(&after) {
        fault("the body changed".into());
    }
    let u = after.tables().nth(ti).unwrap();
    if after.tables().enumerate().any(|(i, x)| i != ti && x != tables[i]) {
        fault("another table changed".into());
    }
    if words(u) != words(t) || shape_fault(u).is_some() {
        fault("the cells changed".into());
    }
    let (old, new) = (lines_of(t, &g), lines_of(u, &g));
    // The inside lines of one cell are those of the whole table (a decision of this app)
    let whole = one && matches!(op, "inner" | "between" | "innerv");
    let (mut missing, mut other, mut asked) = (0, 0, 0);
    let mut wrong: Vec<String> = vec![];
    for (&(dir, r, c), &was) in &old {
        let (a, b) = match dir {
            0 => ((r > 0).then(|| inside(r - 1, c)).unwrap_or(false), r < rows && inside(r, c)),
            _ => ((c > 0).then(|| inside(r, c - 1)).unwrap_or(false), c < cols && inside(r, c)),
        };
        let between = if whole { if dir == 0 { r > 0 && r < rows } else { c > 0 && c < cols } } else { a && b };
        let named = match op {
            "top" => dir == 0 && !a && b,
            "bottom" => dir == 0 && a && !b,
            "left" => dir == 1 && !a && b,
            "right" => dir == 1 && a && !b,
            "all" | "none" => a || b,
            "outer" => a != b,
            "inner" => between,
            "between" => dir == 0 && between,
            _ => dir == 1 && between,
        };
        let now = new[&(dir, r, c)];
        if named {
            asked += 1;
            missing += (now != (op != "none")) as usize;
            if now != (op != "none") {
                wrong.push(format!("-{dir}:{r}.{c}"));
            }
        } else {
            other += (now != was) as usize;
            if now != was {
                wrong.push(format!("+{dir}:{r}.{c}"));
            }
        }
    }
    wrong.truncate(8);
    let id = format!("{id}: {} {:?}", wrong.join(" "), g.iter().take(r1 + 2).skip(r0.saturating_sub(1)).map(|l| l.iter().map(|o| format!("{},{}", o.0, o.1)).collect::<Vec<_>>().join(" ")).take(5).collect::<Vec<_>>());
    let mut fault = |x: String| out.add(format!("border {op}\t{what}\t{x}"), id.clone());
    if missing > 0 {
        fault(if missing == asked { "none of the lines changed" } else { "only some of the lines changed" }.into());
    }
    if other > 0 {
        fault("lines that were not asked for changed".into());
    }
    let page = drawn_faults(&after, ti);
    if !page.is_empty() {
        out.add(format!("border {op}\t{what}\tthe page shows other lines"), format!("{id} {:?}", page.iter().take(6).collect::<Vec<_>>()));
    }
    let mut fault = |x: String| out.add(format!("border {op}\t{what}\t{x}"), id.clone());
    undo_redo(w, cx, &before, &after, "undo", &mut fault);
}

// ---- AsciiDoc: what is edited is in the file, and nothing else changes --------------------

/// Everything of a paragraph that an AsciiDoc file can say
fn adoc_view(p: &Paragraph, cell: bool) -> String {
    let mut s = String::new();
    if cell && matches!(p.align, typeset::Align::Center | typeset::Align::Right) {
        s.push_str(&format!("<{:?}>", p.align));
    }
    let mut look = String::new();
    // (a field that is not filled in is written as a field, without the hint)
    for r in typeset::adoc::written_fields(&p.runs).iter().filter(|r| !r.text.is_empty() && r.fmt.sdt.is_none()) {
        let f = &r.fmt;
        let now = format!("[{}{}{}]", if f.bold { "b" } else { "" }, if f.italic { "i" } else { "" }, if f.strike { "s" } else { "" });
        for c in r.text.chars() {
            // The weight of a space is not seen on the page
            if now != look && !c.is_whitespace() {
                s.push_str(&now);
                look.clone_from(&now);
            }
            s.push(c);
        }
    }
    // The white space at the end of a paragraph is not written
    s.truncate(s.trim_end().len());
    // `6. text` is read as a list that starts at 6
    if !cell {
        let (look, rest) = s.split_at(s.find(']').map_or(0, |i| i + 1));
        let n = rest.bytes().take_while(u8::is_ascii_digit).count();
        if n > 0 {
            if let Some(t) = rest[n..].strip_prefix(". ") {
                return format!("{look}{}", t.trim_start());
            }
        }
    }
    // A format that ends inside of a line to write on (`____`) has no marks AsciiDoc can read
    if s.contains("__") {
        for m in ["[]", "[b]", "[i]", "[bi]", "[s]", "[bs]", "[is]", "[bis]"] {
            s = s.replace(m, "");
        }
    }
    s
}

fn adoc_views(d: &typeset::Document) -> Vec<String> {
    let mut out = vec![];
    for b in &d.blocks {
        match b {
            // AsciiDoc has no empty paragraph
            Block::Para(p) if text(p).trim().is_empty() => {}
            Block::Para(p) => out.push(adoc_view(p, false)),
            Block::Table(t) => for (r, row) in t.rows.iter().enumerate() {
                for (c, cell) in row.iter().enumerate().filter(|(_, c)| c.v_merge != VMerge::Continue) {
                    // The specifier of a cell says one alignment for all of its paragraphs
                    let one = cell.paragraphs.iter().all(|p| p.align == cell.paragraphs[0].align);
                    let ps: Vec<String> = cell.paragraphs.iter().map(|p| adoc_view(p, one)).collect();
                    out.push(format!("({r},{c}) {}", ps.join("¶").trim_end_matches(['¶', '\n'])));
                }
            },
        }
    }
    out
}

const ADOC_OPS: [&str; 7] = ["bold", "italic", "strike", "type", "delete", "align", "all bold"];

fn adoc_edit(d: &typeset::Document, src: &str, dice: &mut Dice, out: &mut Faults, name: &str, op: &'static str) {
    use typeset::Align;
    let mut e = d.clone();
    // The paragraphs that can be edited: (in a cell, block, row, column, paragraph)
    let mut at = vec![];
    let good = |p: &Paragraph| p.raw_adoc.as_deref().is_none_or(|r| r.contains('\u{0}')) && p.nested.is_none() && p.images.is_empty() && p.images_new.is_empty()
        // The lines of a block (`====`, `[NOTE]`) are kept as they are written and hold no formats
        // (docs/design/open-differences.ja.adoc)
        && !p.style_id.as_deref().is_some_and(typeset::adoc::is_block_inner)
        && p.runs.iter().any(|r| !r.text.trim().is_empty())
        && p.runs.iter().all(|r| r.fmt.footnote.is_none() && r.fmt.field.is_none() && r.fmt.ruby.is_none() && r.fmt.sdt.is_none() && r.fmt.link.is_none() && r.fmt.style_id.is_none());
    for (b, block) in e.blocks.iter().enumerate() {
        match block {
            Block::Para(p) if good(p) && op != "align" => at.push((false, b, 0, 0, 0)),
            Block::Table(t) if t.external.is_none() => for (r, row) in t.rows.iter().enumerate() {
                for (c, cell) in row.iter().enumerate().filter(|(_, c)| c.v_merge != VMerge::Continue) {
                    at.extend(cell.paragraphs.iter().enumerate().filter(|(_, p)| good(p)).map(|(k, _)| (true, b, r, c, k)));
                }
            },
            _ => {}
        }
    }
    let (body, cells): (Vec<_>, Vec<_>) = at.into_iter().partition(|x| !x.0);
    let from = if body.is_empty() || (!cells.is_empty() && dice.below(2) == 0) { cells } else { body };
    if from.is_empty() {
        return;
    }
    let (in_cell, b, r, c, k) = from[dice.below(from.len())];
    if op == "align" {
        if let Block::Table(t) = &mut e.blocks[b] {
            let a = [Align::Left, Align::Center, Align::Right][dice.below(3)];
            t.rows[r][c].paragraphs.iter_mut().for_each(|p| p.align = a);
        }
    } else {
        let p = match &mut e.blocks[b] {
            Block::Para(p) => p,
            Block::Table(t) => &mut t.rows[r][c].paragraphs[k],
        };
        let mut l = letters(p);
        let (x, y) = (dice.below(l.len()), dice.below(l.len()));
        let (x, y) = if op == "all bold" { (0, l.len() - 1) } else { (x.min(y), x.max(y).min(x.min(y) + 12)) };
        match op {
            "type" => {
                let words = ["字", "word ", "*", "_a_", "|", " +", "# ", "[x]", "a|", "{b}", "<<c>>", "2+|", "http://a.b/c", "\\", "'", "`", "^x^", "~", "::", "...", "(C)", "--"];
                let look = l[x].1.clone();
                for (n, ch) in words[dice.below(words.len())].chars().enumerate() {
                    l.insert(x + n, (ch, look.clone()));
                }
            }
            "delete" => { l.drain(x..=y); }
            _ => for (_, r) in &mut l[x..=y] {
                match op {
                    "italic" => r.fmt.italic = !r.fmt.italic,
                    "strike" => r.fmt.strike = !r.fmt.strike,
                    _ => r.fmt.bold = !r.fmt.bold,
                }
            },
        }
        let mut runs: Vec<Run> = vec![];
        for (ch, look) in l {
            match runs.last_mut() {
                Some(r) if r.fmt == look.fmt && r.size_pt == look.size_pt && r.font == look.font => r.text.push(ch),
                _ => runs.push(Run { text: ch.to_string(), ..look }),
            }
        }
        p.runs = runs;
    }
    out.edits += 1;
    let place = if in_cell { "cell" } else { "text" };
    let mut fault = |what: String, at: String| out.add(format!("adoc\t{op}\t{place}: {what}"), format!("{name} {b}/{r}/{c}: {at}"));
    let made = typeset::adoc::write(&e);
    let again = match typeset::adoc::parse(&made) {
        Ok(d) => d,
        Err(x) => return fault("the file cannot be opened".into(), x),
    };
    let (want, got) = (adoc_views(&e), adoc_views(&again));
    if want != got {
        let i = want.iter().zip(&got).position(|(a, b)| a != b).unwrap_or(want.len().min(got.len()));
        let part = |v: &Vec<String>| v.get(i).map_or(String::new(), |s| s.chars().take(160).collect());
        fault(if want.len() != got.len() { "the number of paragraphs changes" } else { "a paragraph is read back another" }.into(), {
            // The first line of the file that is another
            let new = made.lines().zip(src.lines()).find(|(a, b)| a != b).map_or(String::new(), |(a, _)| a.chars().take(200).collect::<String>());
            format!("WANT {:?} GOT {:?} LINE {new:?}", part(&want), part(&got))
        });
        return;
    }
    // Git: the lines of the edited paragraph or row only
    let (old, new): (Vec<&str>, Vec<&str>) = (src.lines().collect(), made.lines().collect());
    let pre = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let suf = old[pre..].iter().rev().zip(new[pre..].iter().rev()).take_while(|(a, b)| a == b).count();
    let n = old.len() - pre - suf;
    // As many lines as the paragraph or the row takes when it is written alone, before or after
    let alone = |d: &typeset::Document| {
        let mut block = d.blocks[b].clone();
        if let Block::Table(t) = &mut block {
            t.rows = vec![t.rows[r].clone()];
        }
        typeset::adoc::write(&typeset::Document { blocks: vec![block], ..Default::default() }).lines().count()
    };
    let own = alone(d).max(alone(&e)) + 1;
    // (A paragraph left without text takes the blank lines after it with it)
    let n = if op == "delete" { old[pre..pre + n].iter().filter(|l| !l.trim().is_empty()).count() } else { n };
    if n > own {
        let some = |v: &[&str], end: usize| v[pre..end].iter().map(|l| l.chars().take(60).collect::<String>()).collect::<Vec<_>>().join("⏎").chars().take(900).collect::<String>();
        let (was, now) = (some(&old, old.len() - suf), some(&new, new.len() - suf));
        fault("other lines of the file change".into(), format!("{n} lines from line {} (the place has {own}): WAS {was} NOW {now} LAST {:?} {:?}", pre + 1, old[..old.len() - suf].last(), new[..new.len() - suf].last()));
    }
}

/// Documents as AsciiDoc: opened and saved without a change, then edited at many places
#[test]
fn adoc_in_long_documents() {
    let places: usize = std::env::var("OFFICEWORK_TYPING_PLACES").ok().and_then(|s| s.parse().ok()).unwrap_or(24);
    let only = std::env::var("OFFICEWORK_TYPING_ONLY").ok();
    let ops: Vec<_> = ADOC_OPS.into_iter().filter(|o| only.as_ref().is_none_or(|l| l.split(',').any(|x| x == *o))).collect();
    let mut out = Faults::default();
    for (i, (name, d)) in docs().into_iter().enumerate() {
        let start = std::time::Instant::now();
        let mut dice = Dice(seed() ^ ((i as u64 + 1) << 20));
        let src = typeset::adoc::write(&d);
        // The conversion itself: every letter and its format
        if let Ok(e) = typeset::adoc::parse(&src) {
            let (want, got) = (adoc_views(&d), adoc_views(&e));
            for (a, b) in want.iter().zip(&got).filter(|(a, b)| a != b).take(3) {
                out.add("adoc\topen\tconverted: a paragraph is read back another".into(), format!("{name} 0: WANT {a:?} GOT {b:?}"));
            }
            if want.len() != got.len() {
                out.add("adoc\topen\tconverted: the number of paragraphs changes".into(), format!("{name}: {} {}", want.len(), got.len()));
            }
        }
        match typeset::adoc::parse(&src) {
            Err(x) => out.add("adoc\topen\tthe converted file cannot be opened".into(), format!("{name}: {x}")),
            Ok(mut d) => {
                // As the app opens a file
                typeset::adoc::keep_source(&mut d, &src);
                let same = typeset::adoc::write(&d);
                if same != src {
                    let n = src.lines().zip(same.lines()).take_while(|(a, b)| a == b).count();
                    out.add("adoc\topen\tsaving without a change changes the file".into(), format!("{name} line {}", n + 1));
                }
                let first = dice.below(1000);
                for n in first..first + places {
                    adoc_edit(&d, &same, &mut dice, &mut out, &name, ops[n % ops.len()]);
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

// ---- pastes between documents ---------------------------------------------------------------

fn style_name(d: &typeset::Document, id: &Option<String>) -> Option<String> {
    let id = id.as_ref()?;
    d.styles.iter().chain(&d.styles_new).find(|s| &s.id == id).map(|s| s.name.to_lowercase())
}

/// What a copy brings along: the frame of a paragraph, without the ids that mean something only
/// in their own document
fn brought(d: &typeset::Document, p: &Paragraph) -> Paragraph {
    let mut f = frame(p);
    f.forget_theme_colours();
    f.style_id = style_name(d, &f.style_id);
    f.list_id = f.list_id.map(|_| 1);
    f
}

fn show(w: &W, cx: Cx, d: &typeset::Document) {
    let d = d.clone();
    w.update(cx, |this, cx| {
        this.native = false;
        this.view_only = false;
        this.set_doc(d);
        cx.notify();
    });
    cx.run_until_parked();
}

/// The text of every paragraph and cell, in order
fn all_text(blocks: &[Block]) -> Vec<String> {
    let mut v = vec![];
    typeset::each_paragraph(blocks, &mut |p| v.push(text(p)));
    v
}

/// Copies a stretch of `a`, pastes it at `places` places of `b`, and saves the last one
fn paste_pair(w: &W, cx: Cx, dice: &mut Dice, out: &mut Faults, (an, a): (&str, &typeset::Document), (bn, b): (&str, &typeset::Document), places: usize) {
    // The stretch: a few paragraphs, or paragraphs with a table between them
    let blocks_of: Vec<usize> = (0..a.blocks.len()).filter(|&i| matches!(a.blocks[i], Block::Para(_))).collect();
    let paras = body_paras(a);
    let hard = |p: &Paragraph| p.raw_adoc.is_some() || p.toc || p.runs.iter().any(|r| r.fmt.sdt.is_some() || r.fmt.field.is_some() || r.fmt.rev.is_some());
    let mut pick = None;
    for _ in 0..40 {
        if paras.is_empty() {
            break;
        }
        let i = dice.below(paras.len());
        let j = (i + [0, 0, 1, 2, 5][dice.below(5)]).min(paras.len() - 1);
        if paras[i..=j].iter().any(|p| hard(p)) || text(paras[i]).is_empty() || (j > i && text(paras[j]).is_empty()) {
            continue;
        }
        pick = Some((i, j));
        // Tables are few: look for them
        if blocks_of[j] - blocks_of[i] != j - i || dice.below(3) > 0 {
            break;
        }
    }
    let Some((i, j)) = pick else { return };
    let tables = blocks_of[j] - blocks_of[i] != j - i;
    let starts: Vec<usize> = paras.iter().scan(0, |at, p| { let s = *at; *at += text(p).len() + 1; Some(s) }).collect();
    let (ti, tj) = (text(paras[i]), text(paras[j]));
    let head = dice.below(2) == 0;
    let tail = dice.below(2) == 0;
    let (mut x, mut y) = (if head { 0 } else { char_at(&ti, dice.below(ti.chars().count())) }, if tail { tj.len() } else { char_at(&tj, dice.below(tj.chars().count())) });
    if i == j && x >= y {
        (x, y) = (0, ti.len());
    }
    let (from, to) = (starts[i] + x, starts[j] + y);
    show(w, cx, a);
    let same = w.update(cx, |this, cx| {
        this.switch_target(Target::Body);
        this.extent = None;
        if tables {
            this.extent = Some((TextPoint { cell: None, byte: from }, TextPoint { cell: None, byte: to }));
        } else {
            this.ed.move_to(from, false);
            this.ed.move_to(to, true);
        }
        this.copy_now(cx);
        this.extent = None;
        this.doc.blocks == a.blocks
    });
    let kind = match (tables, i == j) {
        (true, _) => "with a table",
        (_, true) => "in a line",
        _ => "lines",
    };
    if !same {
        out.add(format!("copy\t{kind}\tCopy changes the document"), format!("{an} {i}-{j}"));
    }
    let clip = &a.body_text()[from..to];
    show(w, cx, b);
    let before = doc(w, cx);
    let bp: Vec<Paragraph> = body_paras(&before).into_iter().cloned().collect();
    let btext = before.body_text();
    for n in 0..places {
        // The place: an empty paragraph, or the start, the end or the middle of one
        let empties: Vec<usize> = (0..bp.len()).filter(|&k| text(&bp[k]).is_empty()).collect();
        let k = if !empties.is_empty() && dice.below(4) == 0 { empties[dice.below(empties.len())] } else { dice.below(bp.len().max(1)) };
        let Some(q) = bp.get(k) else { return };
        if hard(q) {
            continue;
        }
        let t = text(q);
        let off = match dice.below(3) { 0 => 0, 1 => t.len(), _ => char_at(&t, dice.below(t.chars().count().max(1))) };
        let at = bp[..k].iter().map(|p| text(p).len() + 1).sum::<usize>() + off;
        put_caret(w, cx, Target::Body, at, at);
        w.update(cx, |this, cx| this.paste_now(cx));
        cx.run_until_parked();
        out.edits += 1;
        let after = doc(w, cx);
        let spot = kind_of(&bp, k, off, Target::Body);
        let mut fault = |what: String| out.add(format!("paste {kind}\t{spot}\t{what}"), format!("{an} {i}:{x}-{j}:{y} -> {bn} {k}:{off}"));
        let ap: Vec<Paragraph> = body_paras(&after).into_iter().cloned().collect();
        let want = format!("{}{clip}{}", &btext[..at], &btext[at..]);
        let grew = ap.len() as isize - bp.len() as isize;
        // (a table pasted last at the end of a paragraph leaves no empty paragraph behind it)
        if tables && y == 0 && off == t.len() && after.body_text() == format!("{}{}{}", &btext[..at], &clip[..clip.len() - 1], &btext[at..]) {
            show(w, cx, b);
            continue;
        }
        if after.body_text() != want {
            fault(format!("the text is not the one before with the copied text in it ({grew:+} paragraphs for {})", j - i));
            if std::env::var("OFFICEWORK_TYPING_ONLY").is_ok() {
                let now = after.body_text();
                let same = now.chars().zip(want.chars()).take_while(|(x, y)| x == y).count();
                let part = |s: &str| s.chars().skip(same.saturating_sub(30)).take(80).collect::<String>();
                eprintln!("TEXT {an} -> {bn}: WANT {:?} NOW {:?} at {same}, copied {:?}", part(&want), part(&now), clip.chars().take(60).collect::<String>());
            }
        } else {
            for (m, src) in paras[i..=j].iter().enumerate() {
                let got = &ap[k + m];
                let (a0, a1) = (if m == 0 { x } else { 0 }, if m == j - i { y } else { text(src).len() });
                let shift = if m == 0 { off } else { 0 };
                let cut = |p: &Paragraph, a: usize, b: usize| -> Vec<(char, Run)> {
                    let s = text(p);
                    let (c0, c1) = (s[..a].chars().count(), s[..b].chars().count());
                    letters(p)[c0..c1].to_vec()
                };
                // (the same text can stand in other paragraphs when the ends of the copy are empty)
                if text(got).len() < shift + a1 - a0 {
                    fault("the text stands in other paragraphs".into());
                    if std::env::var("OFFICEWORK_TYPING_ONLY").is_ok() {
                        eprintln!("OTHER {an} -> {bn}: {m} {:?} / {:?} copied {:?}", text(src).chars().take(50).collect::<String>(), text(got).chars().take(50).collect::<String>(), clip.chars().take(50).collect::<String>());
                    }
                    break;
                }
                let look = |d: &typeset::Document, v: Vec<(char, Run)>| v.into_iter().map(|(c, r)| {
                    let mut r2 = r.clone();
                    r2.fmt.footnote = None;
                    (c, seen_look(&r2), style_name(d, &r.fmt.style_id), r.fmt.link.clone())
                }).collect::<Vec<_>>();
                let (want, now) = (look(a, cut(src, a0, a1)), look(&after, cut(got, shift, shift + a1 - a0)));
                if let Some((p, q)) = want.iter().zip(&now).find(|(p, q)| p != q) {
                    fault(format!("the look of the letters is not the one copied: {}", if p.1 != q.1 { "format" } else if p.2 != q.2 { "style" } else { "link" }));
                }
                // The paragraph itself, when all of it was copied
                let whole = (m > 0 || (x == 0 && (t.is_empty() || (off == 0 && j > i)))) && (m < j - i || y == tj.len());
                if whole {
                    let (p, q) = (brought(a, src), brought(&after, got));
                    if p != q {
                        fault(format!("the paragraph is not the one copied: {}", differs(&p, &q)));
                    }
                }
            }
            // All the others are as they were
            let more = j - i;
            if ap[..k] != bp[..k] || ap[k + more + 1..] != bp[k + 1..] {
                fault("another paragraph changed".into());
            }
            if tables {
                let inner: Vec<&Table> = a.blocks[blocks_of[i]..blocks_of[j]].iter().filter_map(|b| match b { Block::Table(t) => Some(t), _ => None }).collect();
                let (ta, tb) = (after.tables().count(), before.tables().count());
                if ta != tb + inner.len() {
                    fault(format!("{} tables for {}", ta as isize - tb as isize, inner.len()));
                } else {
                    let first = before.blocks.iter().scan(0, |n, b| { let was = *n; if matches!(b, Block::Para(_)) { *n += 1; } Some((was, b)) }).filter(|(n, b)| *n <= k && matches!(b, Block::Table(_))).count();
                    for (m, t) in inner.iter().enumerate() {
                        let Some(got) = after.tables().nth(first + m) else { continue };
                        let bare = |d: &typeset::Document, t: &Table| {
                            let mut t = t.clone();
                            // (bookmarks stay behind: a name stands once in a document)
                            t.marks.clear();
                            // (nor do the names of the colours of a theme go along)
                            t.forget_theme_colours();
                            t.for_each_paragraph_mut(&mut |p| {
                                let runs = std::mem::take(&mut p.runs);
                                *p = Paragraph { runs, ..brought(d, p) };
                                p.runs.iter_mut().for_each(|r| r.fmt.style_id = style_name(d, &r.fmt.style_id));
                            });
                            t
                        };
                        let (p, q) = (bare(a, t), bare(&after, got));
                        if p != q {
                            let (sp, sq) = (format!("{p:#?}"), format!("{q:#?}"));
                            let line = sp.lines().zip(sq.lines()).find(|(a, b)| a != b).map(|(a, b)| format!("{} / {}", a.trim(), b.trim())).unwrap_or_default();
                            let line: String = line.chars().filter(|c| !c.is_numeric()).take(70).collect();
                            fault(format!("the table is not the one copied: {line}"));
                        }
                    }
                }
            }
        }
        // Everything that is named is there
        let mut lost = BTreeMap::new();
        typeset::each_paragraph(&after.blocks, &mut |p| {
            for id in p.style_id.iter().chain(p.runs.iter().filter_map(|r| r.fmt.style_id.as_ref())) {
                if style_name(&after, &Some(id.clone())).is_none() && style_name(a, &Some(id.clone())).is_some() {
                    lost.insert("a style that is not defined", ());
                }
            }
            for f in p.runs.iter().filter_map(|r| r.fmt.footnote.as_ref()) {
                if !after.footnotes.iter().any(|n| n.id == f.id && n.endnote == f.endnote) {
                    lost.insert("a footnote mark without its note", ());
                }
            }
        });
        for x in lost.into_keys() {
            fault(x.into());
        }
        let marks = |d: &typeset::Document| {
            let mut v = vec![];
            typeset::each_paragraph(&d.blocks, &mut |p| v.extend(p.runs.iter().filter_map(|r| r.fmt.footnote.clone()).map(|f| (f.id, f.endnote))));
            v.sort();
            v
        };
        let (m0, m1) = (marks(&before), marks(&after));
        if m1.windows(2).any(|w| w[0] == w[1]) && m0.windows(2).all(|w| w[0] != w[1]) {
            fault("two footnote marks for one note".into());
        }
        if n + 1 == places {
            // Saved over the file and opened again
            let orig = std::env::var("OFFICEWORK_TYPING_DOCS").ok().and_then(|d| std::fs::read(std::path::Path::new(&d).join(bn)).ok());
            let mut buf = std::io::Cursor::new(Vec::new());
            match ooxml::write_with(&after, orig.map(std::io::Cursor::new), &mut buf) {
                Err(e) => fault(format!("it cannot be saved: {e}")),
                // (`OFFICEWORK_TYPING_SAVED=<folder>` keeps the files)
                Ok(()) => match ooxml::read(std::io::Cursor::new({
                    if let Ok(d) = std::env::var("OFFICEWORK_TYPING_SAVED") {
                        std::fs::write(std::path::Path::new(&d).join(format!("{an}-{bn}")), buf.get_ref()).unwrap();
                    }
                    buf.into_inner()
                })) {
                    Err(e) => fault(format!("the saved file cannot be opened: {e}")),
                    Ok((back, _)) => {
                        if all_text(&back.blocks) != all_text(&after.blocks) {
                            fault("saved: another text".into());
                        } else {
                            let rp = body_paras(&back);
                            for m in k..=(k + j - i).min(rp.len() - 1) {
                                let (p, q) = (brought(&after, &ap[m]), brought(&back, rp[m]));
                                if p.style_id != q.style_id {
                                    fault("saved: another paragraph style".into());
                                }
                                if p.list != q.list || p.list_text != q.list_text {
                                    fault(format!("saved: another list ({:?} {:?} / {:?} {:?})", p.list, p.list_text, q.list, q.list_text));
                                }
                                let look = |d: &typeset::Document, p: &Paragraph| letters(p).into_iter().map(|(c, r)| (c, r.fmt.bold, r.fmt.italic, r.fmt.color.clone(), style_name(d, &r.fmt.style_id))).collect::<Vec<_>>();
                                if look(&after, &ap[m]) != look(&back, rp[m]) {
                                    fault("saved: another look of the letters".into());
                                }
                            }
                            let page = |d: &typeset::Document| paper::doc_to_sheet(d, None).map(|s| s.0.lines.iter().map(|l| l.text()).collect::<Vec<_>>());
                            if let (Ok(p), Ok(q)) = (page(&after), page(&back)) {
                                if p != q {
                                    let at = p.iter().zip(&q).find(|(a, b)| a != b).map(|(a, b)| {
                                        // From a little before the first letter that differs
                                        let same = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count().saturating_sub(12);
                                        let part = |s: &String| s.chars().skip(same).take(40).collect::<String>();
                                        format!("{:?} / {:?}", part(a), part(b))
                                    });
                                    fault("saved: the page has other lines".into());
                                    if std::env::var("OFFICEWORK_TYPING_ONLY").is_ok() {
                                        eprintln!("PAGE {an} -> {bn}: {at:?}");
                                        for (n, (x, y)) in after.tables().zip(back.tables()).enumerate() {
                                            let (x, y) = (format!("{x:#?}"), format!("{y:#?}"));
                                            let d: Vec<_> = x.lines().zip(y.lines()).filter(|(a, b)| a != b).take(6).map(|(a, b)| format!("{} / {}", a.trim(), b.trim())).collect();
                                            if !d.is_empty() {
                                                eprintln!("TABLE {bn} {n}: {d:?}");
                                            }
                                        }
                                        for x in &after.styles_new {
                                            let Some(y) = back.styles.iter().find(|y| y.id == x.id) else { continue };
                                            let (x, y) = (format!("{x:#?}"), format!("{y:#?}"));
                                            let (x, y): (Vec<_>, Vec<_>) = (x.lines().map(str::trim).collect(), y.lines().map(str::trim).collect());
                                            eprintln!("STYLE {bn}: WAS {:?} NOW {:?}", x.iter().filter(|l| !y.contains(l)).collect::<Vec<_>>(), y.iter().filter(|l| !x.contains(l)).collect::<Vec<_>>());
                                        }
                                        for m in k..=(k + j - i).min(rp.len() - 1) {
                                            eprintln!("PARA {bn} {m}: {}", differs(&brought(&after, &ap[m]), &brought(&back, rp[m])));
                                            let (x, y) = (letters(&ap[m]), letters(rp[m]));
                                            if let Some((x, y)) = x.iter().zip(&y).find(|(x, y)| x != y) {
                                                let one = |r: &Run| Paragraph { runs: vec![r.clone()], ..Default::default() };
                                                eprintln!("RUN {bn} {m} {:?}: {}", x.0, differs(&one(&x.1), &one(&y.1)));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                },
            }
        }
        undo_redo(w, cx, &before, &after, "v", &mut fault);
    }
}

/// Copies a stretch of the text of a cell or of the body of `a` and pastes it into a cell or into
/// the body of `b`, so that a cell stands at one end at least
fn paste_cell_pair(w: &W, cx: Cx, dice: &mut Dice, out: &mut Faults, (an, a): (&str, &typeset::Document), (bn, b): (&str, &typeset::Document), last: bool) {
    let cells = |d: &typeset::Document| -> Vec<Target> {
        d.tables().enumerate().filter(|(i, _)| !crate::exttable::is_external(d, *i))
            .flat_map(|(table, t)| t.rows.iter().enumerate().flat_map(move |(row, r)| {
                r.iter().enumerate().filter(|(_, c)| c.v_merge != typeset::VMerge::Continue && c.paragraphs.iter().all(|p| p.nested.is_none())).map(move |(col, _)| Target::Cell { table, row, col })
            })).collect()
    };
    let hard = |p: &Paragraph| p.raw_adoc.is_some() || p.toc || p.nested.is_some() || p.runs.iter().any(|r| r.fmt.sdt.is_some() || r.fmt.field.is_some() || r.fmt.rev.is_some());
    let (ca, cb) = (cells(a), cells(b));
    let to_cell = !cb.is_empty() && (ca.is_empty() || dice.below(3) > 0);
    let from_cell = !ca.is_empty() && (!to_cell || dice.below(3) > 0);
    if !to_cell && !from_cell {
        return;
    }
    let mut pick = None;
    for _ in 0..40 {
        let t = if from_cell { ca[dice.below(ca.len())] } else { Target::Body };
        let ps = paras_at(a, t);
        if ps.is_empty() {
            continue;
        }
        let i = dice.below(ps.len());
        let j = (i + [0, 0, 1, 2, 5][dice.below(5)]).min(ps.len() - 1);
        if ps[i..=j].iter().any(&hard) || text(&ps[i]).is_empty() || text(&ps[j]).is_empty() {
            continue;
        }
        // (the paragraphs of the body with no table between them)
        if t == Target::Body {
            let at: Vec<usize> = (0..a.blocks.len()).filter(|&i| matches!(a.blocks[i], Block::Para(_))).collect();
            if at[j] - at[i] != j - i {
                continue;
            }
        }
        pick = Some((t, ps, i, j));
        break;
    }
    let Some((from, ps, i, j)) = pick else { return };
    let start = |ps: &[Paragraph], k: usize| ps[..k].iter().map(|p| text(p).len() + 1).sum::<usize>();
    let (ti, tj) = (text(&ps[i]), text(&ps[j]));
    let (mut x, mut y) = (if dice.below(2) == 0 { 0 } else { char_at(&ti, dice.below(ti.chars().count())) }, if dice.below(2) == 0 { tj.len() } else { char_at(&tj, 1 + dice.below(tj.chars().count())) });
    if i == j && x >= y {
        (x, y) = (0, ti.len());
    }
    show(w, cx, a);
    put_caret(w, cx, from, start(&ps, i) + x, start(&ps, j) + y);
    w.update(cx, |this, cx| this.copy_now(cx));
    let clip = ps.iter().map(text).collect::<Vec<_>>().join("\n")[start(&ps, i) + x..start(&ps, j) + y].to_string();

    show(w, cx, b);
    let before = doc(w, cx);
    let mut to = Target::Body;
    let mut bp = vec![];
    for _ in 0..20 {
        to = if to_cell { cb[dice.below(cb.len())] } else { Target::Body };
        bp = paras_at(&before, to);
        // Empty cells are many
        if !to_cell || bp.iter().any(|p| !text(p).is_empty()) || dice.below(4) == 0 {
            break;
        }
    }
    if bp.is_empty() {
        return;
    }
    let k = dice.below(bp.len());
    if hard(&bp[k]) {
        return;
    }
    let t = text(&bp[k]);
    let off = match dice.below(3) { 0 => 0, 1 => t.len(), _ => char_at(&t, dice.below(t.chars().count().max(1))) };
    let at = start(&bp, k) + off;
    put_caret(w, cx, to, at, at);
    w.update(cx, |this, cx| this.paste_now(cx));
    cx.run_until_parked();
    out.edits += 1;
    let after = doc(w, cx);
    let spot = kind_of(&bp, k, off, to);
    let kind = format!("{} to {}{}", if from == Target::Body { "body" } else { "cell" }, if to == Target::Body { "body" } else { "cell" }, if i == j { "" } else { ", lines" });
    let mut fault = |what: String| out.add(format!("paste {kind}\t{spot}\t{what}"), format!("{an} {from:?} {i}:{x}-{j}:{y} -> {bn} {to:?} {k}:{off}"));
    if let Some(what) = rest_changed(&before, &after, to) {
        fault(format!("{what} changed"));
        return;
    }
    let ap = paras_at(&after, to);
    let joined = |ps: &[Paragraph]| ps.iter().map(text).collect::<Vec<_>>().join("\n");
    let was = joined(&bp);
    if joined(&ap) != format!("{}{clip}{}", &was[..at], &was[at..]) || ap.len() != bp.len() + j - i {
        fault(format!("another text ({} paragraphs for {})", ap.len(), bp.len() + j - i));
    } else {
        for (m, src) in ps[i..=j].iter().enumerate() {
            let got = &ap[k + m];
            let (a0, a1) = (if m == 0 { x } else { 0 }, if m == j - i { y } else { text(src).len() });
            let shift = if m == 0 { off } else { 0 };
            let look = |d: &typeset::Document, p: &Paragraph, a: usize, b: usize| {
                let s = text(p);
                letters(p)[s[..a].chars().count()..s[..b].chars().count()].iter().map(|(c, r)| (*c, seen_look(r), style_name(d, &r.fmt.style_id), r.fmt.link.clone())).collect::<Vec<_>>()
            };
            let (want, now) = (look(a, src, a0, a1), look(&after, got, shift, shift + a1 - a0));
            if let Some((p, q)) = want.iter().zip(&now).find(|(p, q)| p != q) {
                fault(format!("the look of the letters is not the one copied: {}", if p.1 != q.1 { "format" } else if p.2 != q.2 { "style" } else { "link" }));
            }
            let whole = (m > 0 || (x == 0 && (t.is_empty() || (off == 0 && j > i)))) && (m < j - i || y == tj.len());
            if whole {
                let (p, q) = (brought(a, src), brought(&after, got));
                if p != q {
                    fault(format!("the paragraph is not the one copied: {}", differs(&p, &q)));
                }
            }
        }
        if ap[..k] != bp[..k] || ap[k + j - i + 1..] != bp[k + 1..] {
            fault("another paragraph changed".into());
        }
    }
    if last {
        // Saved over the file and opened again
        let orig = std::env::var("OFFICEWORK_TYPING_DOCS").ok().and_then(|d| std::fs::read(std::path::Path::new(&d).join(bn)).ok());
        let mut buf = std::io::Cursor::new(Vec::new());
        match ooxml::write_with(&after, orig.map(std::io::Cursor::new), &mut buf).and_then(|_| ooxml::read(std::io::Cursor::new(buf.into_inner())).map(|x| x.0)) {
            Err(e) => fault(format!("not saved or read again: {e}")),
            Ok(back) if all_text(&back.blocks) != all_text(&after.blocks) => fault("saved: another text".into()),
            Ok(back) => {
                for (p, q) in ap[k..=k + j - i].iter().zip(&paras_at(&back, to)[k..]) {
                    let look = |d: &typeset::Document, p: &Paragraph| letters(p).into_iter().map(|(c, r)| (c, r.fmt.bold, r.fmt.italic, r.fmt.color.clone(), style_name(d, &r.fmt.style_id))).collect::<Vec<_>>();
                    if look(&after, p) != look(&back, q) {
                        if std::env::var("OFFICEWORK_TYPING_ONLY").is_ok() {
                            eprintln!("LOOK {:?}", look(&after, p).into_iter().zip(look(&back, q)).find(|(a, b)| a != b));
                        }
                        fault("saved: another look of the letters".into());
                    }
                    let (p, q) = (brought(&after, p), brought(&back, q));
                    if (&p.style_id, p.list, &p.list_text, p.align, p.left_twips, p.first_line_twips) != (&q.style_id, q.list, &q.list_text, q.align, q.left_twips, q.first_line_twips) {
                        fault(format!("saved: another paragraph: {}", differs(&p, &q)));
                    }
                }
            }
        }
    }
    undo_redo(w, cx, &before, &after, "v", &mut fault);
}

/// Copies cells of a table of `a` and pastes them into a table of `b`
fn paste_block(w: &W, cx: Cx, dice: &mut Dice, out: &mut Faults, (an, a): (&str, &typeset::Document), (bn, b): (&str, &typeset::Document), last: bool) {
    let good = |d: &typeset::Document| -> Vec<usize> {
        d.tables().enumerate().filter(|(i, t)| !crate::exttable::is_external(d, *i) && grid(t).is_some() && shape_fault(t).is_none()).map(|x| x.0).collect()
    };
    let (ga, gb) = (good(a), good(b));
    if ga.is_empty() || gb.is_empty() {
        return;
    }
    let ta = ga[dice.below(ga.len())];
    let t = a.tables().nth(ta).unwrap();
    let r0 = dice.below(t.rows.len());
    let r1 = (r0 + dice.below(4)).min(t.rows.len() - 1);
    let c0 = dice.below(t.rows[r0].len());
    let c1 = if dice.below(4) == 0 { t.rows[r1].len() - 1 } else { (c0 + dice.below(3)).min(t.rows[r1].len() - 1) };
    let c0 = if dice.below(4) == 0 { 0 } else { c0 };
    if (r0, c0) == (r1, c1) {
        return;
    }
    show(w, cx, a);
    let (part, clip) = w.update(cx, |this, cx| {
        this.switch_target(Target::Cell { table: ta, row: r1, col: c1 });
        let end = this.ed.text().len();
        this.extent = Some((TextPoint { cell: Some((ta, r0, c0)), byte: 0 }, TextPoint { cell: Some((ta, r1, c1)), byte: end }));
        this.copy_now(cx);
        let part = this.extent_blocks();
        this.extent = None;
        (part, cx.read_from_clipboard().and_then(|i| i.text()))
    });
    let [Block::Table(part)] = &part[..] else { return };
    if clip.is_none_or(|c| c.is_empty()) {
        return;
    }
    show(w, cx, b);
    let before = doc(w, cx);
    let tb = gb[dice.below(gb.len())];
    let was = before.tables().nth(tb).unwrap().clone();
    let row = dice.below(was.rows.len());
    let col = dice.below(was.rows[row].len());
    if was.rows[row][col].v_merge == VMerge::Continue || was.rows[row][col].paragraphs.iter().any(|p| p.nested.is_some()) {
        return;
    }
    put_caret(w, cx, Target::Cell { table: tb, row, col }, 0, 0);
    w.update(cx, |this, cx| this.paste_now(cx));
    cx.run_until_parked();
    out.edits += 1;
    let after = doc(w, cx);
    let rows_go_in = part.grid_width() == was.grid_width();
    let kind = if rows_go_in { "rows" } else { "cells" };
    let merged = if was.rows.iter().chain(&part.rows).flatten().any(|c| c.v_merge != VMerge::None || span(c) > 1) { "merged" } else { "plain" };
    let mut fault = |what: String| out.add(format!("block {kind}\t{merged}\t{what}"), format!("{an} {ta} {r0},{c0}-{r1},{c1} -> {bn} {tb} {row},{col}"));
    let (tx, ty): (Vec<&Table>, Vec<&Table>) = (before.tables().collect(), after.tables().collect());
    if tx.len() != ty.len() || body_paras(&before) != body_paras(&after) || (0..tx.len()).any(|i| i != tb && tx[i] != ty[i]) {
        fault("something outside of the table changed".into());
        return;
    }
    let now = ty[tb];
    if let Some(f) = shape_fault(now) {
        fault(format!("the table has {f}"));
    } else if let (Some(gx), Some(gy)) = (grid(&was), grid(now)) {
        let at = was.grid_of(row, col).start;
        let (nr, nc) = (part.rows.len(), part.grid_width());
        // Every cell that was not written on is as it was
        let mut seen = std::collections::BTreeSet::new();
        for (r, line) in gx.iter().enumerate() {
            for (c, &o) in line.iter().enumerate() {
                if !seen.insert(o) {
                    continue;
                }
                let places = || gx.iter().enumerate().flat_map(|(r, l)| l.iter().enumerate().filter(|(_, x)| **x == o).map(move |(c, _)| (r, c)));
                if !rows_go_in && places().any(|(r, c)| r >= row && r < row + nr && c >= at && c < at + nc) {
                    continue;
                }
                let r2 = if rows_go_in && r >= row { r + nr } else { r };
                let o2 = gy[r2][c];
                let (x, y) = (&was.rows[o.0][o.1], &now.rows[o2.0][o2.1]);
                if x.paragraphs != y.paragraphs {
                    fault("another cell of the table changed".into());
                    return;
                }
            }
        }
        // The copied words are there, in their order and with their looks
        let (at, top) = if rows_go_in { (0, row) } else { (at, row) };
        if let Some(gp) = grid(part) {
            let mut seen = std::collections::BTreeSet::new();
            for (r, line) in gp.iter().enumerate() {
                for (c, &o) in line.iter().enumerate() {
                    if !seen.insert(o) {
                        continue;
                    }
                    let src = &part.rows[o.0][o.1];
                    let Some(&o2) = gy.get(top + r).and_then(|l| l.get(at + c)) else {
                        fault("a copied cell has no place".into());
                        return;
                    };
                    let got = &now.rows[o2.0][o2.1];
                    if !cell_text(got).contains(&cell_text(src)) {
                        fault("the words of a copied cell are not there".into());
                        return;
                    }
                    if cell_text(got) == cell_text(src) {
                        for (p, q) in src.paragraphs.iter().zip(&got.paragraphs) {
                            let look = |d: &typeset::Document, p: &Paragraph| letters(p).iter().map(|(c, r)| (*c, seen_look(r), style_name(d, &r.fmt.style_id))).collect::<Vec<_>>();
                            if look(a, p) != look(&after, q) {
                                fault("the look of the letters is not the one copied".into());
                            }
                            let (mut x, mut y) = (brought(a, p), brought(&after, q));
                            // (the styles in a table in the cell have the ids of their document)
                            (x.nested, y.nested) = (None, None);
                            if x != y {
                                fault(format!("the paragraph is not the one copied: {}", differs(&x, &y)));
                            }
                        }
                    }
                }
            }
        }
    }
    if last {
        let orig = std::env::var("OFFICEWORK_TYPING_DOCS").ok().and_then(|d| std::fs::read(std::path::Path::new(&d).join(bn)).ok());
        let mut buf = std::io::Cursor::new(Vec::new());
        match ooxml::write_with(&after, orig.map(std::io::Cursor::new), &mut buf).and_then(|_| ooxml::read(std::io::Cursor::new(buf.into_inner())).map(|x| x.0)) {
            Err(e) => fault(format!("not saved or read again: {e}")),
            Ok(back) if all_text(&back.blocks) != all_text(&after.blocks) => fault("saved: another text".into()),
            Ok(back) => {
                let got = back.tables().nth(tb).unwrap();
                if grid(got) != grid(now) {
                    fault("saved: another shape of the table".into());
                }
                let page = |d: &typeset::Document| paper::doc_to_sheet(d, None).map(|s| s.0.lines.iter().map(|l| l.text()).collect::<Vec<_>>()).ok();
                if page(&back) != page(&after) {
                    fault("saved: the page has other lines".into());
                    if std::env::var("OFFICEWORK_TYPING_ONLY").is_ok() {
                        let (x, y) = (page(&after).unwrap_or_default(), page(&back).unwrap_or_default());
                        eprintln!("PAGE {an} -> {bn}: {:?}", x.iter().zip(&y).find(|(a, b)| a != b));
                        let y = back.tables().nth(tb).unwrap();
                        for (m, (p, q)) in now.rows.iter().flatten().flat_map(|c| &c.paragraphs).zip(y.rows.iter().flatten().flat_map(|c| &c.paragraphs)).enumerate() {
                            let (p, q) = (brought(&after, p), brought(&back, q));
                            if p != q {
                                eprintln!("PARA {bn} {m}: {}", differs(&p, &q));
                            }
                        }
                    }
                }
            }
        }
    }
    undo_redo(w, cx, &before, &after, "v", &mut fault);
}

/// Text copied in or pasted into the cells of tables
#[gpui::test]
fn cellpastes_in_long_documents(cx: &mut gpui::TestAppContext) {
    let places: usize = std::env::var("OFFICEWORK_TYPING_PLACES").ok().and_then(|s| s.parse().ok()).unwrap_or(24);
    let (w, vcx) = open(cx);
    let mut out = Faults::default();
    let docs = docs();
    for i in 0..docs.len() {
        let start = std::time::Instant::now();
        let mut dice = Dice(seed() ^ ((i as u64 + 1) << 21));
        let ((an, a), (bn, b)) = (&docs[i], &docs[(i + 1) % docs.len()]);
        show(&w, vcx, a);
        let a = doc(&w, vcx);
        for n in 0..places {
            paste_cell_pair(&w, vcx, &mut dice, &mut out, (an, &a), (bn, b), n + 1 == places);
            paste_block(&w, vcx, &mut dice, &mut out, (an, &a), (bn, b), n % 3 == 0);
        }
        eprintln!("{an}: {:.1}s", start.elapsed().as_secs_f32());
        if let Ok(f) = std::env::var("OFFICEWORK_TYPING_OUT") {
            std::fs::write(f, format!("{}\tedits\n{}", out.edits, out.report())).unwrap();
        }
    }
    let report = out.report();
    assert!(report.is_empty(), "{} edits\n{report}", out.edits);
}

/// Text copied in one document and pasted into the next one
#[gpui::test]
fn pastes_in_long_documents(cx: &mut gpui::TestAppContext) {
    let places: usize = std::env::var("OFFICEWORK_TYPING_PLACES").ok().and_then(|s| s.parse().ok()).unwrap_or(24);
    let (w, vcx) = open(cx);
    let mut out = Faults::default();
    let docs = docs();
    for i in 0..docs.len() {
        let start = std::time::Instant::now();
        let mut dice = Dice(seed() ^ ((i as u64 + 1) << 20));
        let ((an, a), (bn, b)) = (&docs[i], &docs[(i + 1) % docs.len()]);
        // The document as the program holds it
        show(&w, vcx, a);
        let a = doc(&w, vcx);
        for _ in 0..places.div_ceil(4) {
            paste_pair(&w, vcx, &mut dice, &mut out, (an, &a), (bn, b), 4);
        }
        eprintln!("{an}: {:.1}s", start.elapsed().as_secs_f32());
        if let Ok(f) = std::env::var("OFFICEWORK_TYPING_OUT") {
            std::fs::write(f, format!("{}\tedits\n{}", out.edits, out.report())).unwrap();
        }
    }
    let report = out.report();
    assert!(report.is_empty(), "{} edits\n{report}", out.edits);
}

// ---- headers and footers ---------------------------------------------------------------------

const HF_OPS: [&str; 14] = ["tab", "keys about", "type", "ime", "enter", "backspace", "delete", "replace", "bold", "centre", "line break", "word back", "cut paste", "bullets"];

/// The tables of a part, with all they hold
fn hf_tables(h: &typeset::HeadFoot) -> Vec<Table> {
    h.blocks.iter().filter_map(|b| match b { Block::Table(t) => Some(t.clone()), _ => None }).collect()
}

/// The text of a part, that of its tables too
fn words_of(h: &typeset::HeadFoot) -> String {
    let cells: String = hf_tables(h).iter().flat_map(|t| t.rows.iter().flatten().map(|c| typeset::paras_text(&c.paragraphs)).collect::<Vec<_>>()).collect();
    typeset::paras_text(&h.paragraphs) + &cells
}

/// One edit of the header or the footer of a page: the other parts and the body stay, the part has
/// the text that was typed, its tables and drawings stay, Undo gives it all back, and the saved
/// file opens with the same part and every other part of the package as it was
fn hf_edit(w: &W, cx: Cx, dice: &mut Dice, out: &mut Faults, name: &str, op: &'static str, save: bool) {
    let before = doc(w, cx);
    let footer = dice.below(2) == 0;
    let n = dice.next();
    let opened = w.update(cx, |this, cx| {
        this.hf_edit = None;
        let k = n as usize % this.page_offsets.len().max(1);
        this.scroll_mm = this.page_offsets.get(k).copied().unwrap_or(0.0);
        this.open_hf(footer);
        cx.notify();
        this.hf_edit.is_some().then_some(this.hf_slot)
    });
    let Some(slot) = opened else { return };
    // (opening a part that is not there makes an empty one)
    let made = doc(w, cx);
    let part = |d: &typeset::Document| d.clone().hf_part_mut(slot.0, slot.1, footer).clone();
    let was = part(&made);
    // The text outside the tables, or a cell
    let cells: Vec<(usize, usize, usize)> = hf_tables(&was).iter().enumerate().flat_map(|(t, x)| x.rows.iter().enumerate().flat_map(move |(r, row)| (0..row.len()).map(move |c| (t, r, c)))).collect();
    let cell = (!cells.is_empty() && dice.below(3) > 0).then(|| cells[dice.below(cells.len())]);
    if let Some((t, r, c)) = cell {
        let q = &hf_tables(&was)[t].rows[r][c];
        if q.v_merge == VMerge::Continue || q.row_pad.is_some() {
            return;
        }
        w.update(cx, |this, _| this.hf_load(slot, cell));
    }
    let paras = was.paras_at(cell);
    let full = typeset::paras_text(paras);
    let k = dice.below(paras.len().max(1));
    let Some(p) = paras.get(k) else { return };
    if p.runs.iter().any(|r| r.fmt.sdt.is_some() || r.fmt.field.is_some() || r.fmt.rev.is_some()) {
        return;
    }
    let t = text(p);
    let base: usize = paras[..k].iter().map(|p| text(p).len() + 1).sum();
    let c = match dice.below(4) { 0 => 0, 1 => t.chars().count(), _ => dice.below(t.chars().count() + 1) };
    let m = dice.below(t.chars().count() + 1);
    let (a, b) = if matches!(op, "replace" | "bold" | "cut paste") { (c.min(m), c.max(m)) } else { (c, c) };
    if a == b && matches!(op, "replace" | "bold" | "cut paste") {
        return;
    }
    let (a, b) = (base + char_at(&t, a), base + char_at(&t, b));
    w.update(cx, |this, cx| {
        this.hf_ed.move_to(a, false);
        this.hf_ed.move_to(b, true);
        cx.notify();
    });
    let keys = match op {
        "type" | "replace" => "'ok'",
        "ime" => "«庭の花»",
        "enter" => "enter 'ok'",
        "backspace" => "backspace",
        "delete" => "delete",
        "bold" => "ctrl-b",
        "centre" => "ctrl-e",
        "line break" => "shift-enter 'ok'",
        "word back" => "ctrl-backspace",
        "cut paste" => "ctrl-x ctrl-v",
        "tab" => "tab 'ok'",
        _ => "ctrl-shift-l",
    };
    out.edits += 1;
    let kind = format!("{}{}", match slot.1 { typeset::HfPart::Default => "", typeset::HfPart::First => "first ", typeset::HfPart::Even => "even " }, if footer { "footer" } else { "header" });
    let spot = format!("{}{}", if was.part.is_some() { kind } else { format!("new {kind}") }, if cell.is_some() { " cell" } else if hf_tables(&was).is_empty() { "" } else { " with a table" });
    let mut fault = |what: String| out.add(format!("{op}\t{spot}\t{what}"), format!("{name} {slot:?} para {k} {a}..{b}"));
    if op == "keys about" || op == "tab" && cell.is_some() {
        // The caret goes about and changes nothing; what is typed then goes in once, where it is
        let go = ["up", "down", "left", "right", "home", "end", "ctrl-home", "ctrl-end", "ctrl-left", "ctrl-right", "pageup", "pagedown", "shift-up", "shift-down", "shift-end"];
        for _ in 0..if op == "tab" { 1 } else { 9 } {
            press(w, cx, if op == "tab" { "tab" } else { go[dice.below(go.len())] });
        }
        if doc(w, cx) != made {
            fault("moving the caret changed the document".into());
        }
        let (at, sel, of) = w.update(cx, |this, _| (this.hf_cell, this.hf_ed.selection(), (this.hf_edit, this.hf_slot)));
        if of != (Some(footer), slot) {
            fault("the caret left the part".into());
        } else {
            let mut t = typeset::paras_text(was.paras_at(at));
            press(w, cx, "'ok'");
            let after = doc(w, cx);
            if sel.end > t.len() {
                fault("the caret is outside the text".into());
            } else {
                t.replace_range(sel, "ok");
                let now = part(&after);
                if typeset::paras_text(now.paras_at(at)) != t {
                    fault("typed at another place".into());
                }
                let letters = |h: &typeset::HeadFoot| words_of(h).len();
                if letters(&now) + typeset::paras_text(was.paras_at(at)).len() != letters(&was) + t.len() {
                    fault("another cell changed".into());
                }
            }
        }
        w.update(cx, |this, _| this.set_doc(before.clone()));
        return;
    }
    press(w, cx, keys);
    let after = doc(w, cx);
    let now = part(&after);
    let shown = w.update(cx, |this, _| this.hf_ed.text().to_string());
    let ps = now.paras_at(cell);
    if shown != typeset::paras_text(ps) {
        fault("the text on the screen is not the text of the document".into());
    }
    let want = match op {
        "type" | "replace" => Some(format!("{}ok{}", &full[..a], &full[b..])),
        "ime" => Some(format!("{}庭の花{}", &full[..a], &full[b..])),
        "enter" | "line break" => Some(format!("{}\nok{}", &full[..a], &full[b..])),
        "bold" | "centre" | "cut paste" | "bullets" => Some(full.clone()),
        "backspace" => Some(format!("{}{}", full[..a].char_indices().next_back().map_or("", |(i, _)| &full[..i]), &full[a..])),
        "delete" => Some(format!("{}{}", &full[..a], full[a..].char_indices().nth(1).map_or("", |(i, _)| &full[a + i..]))),
        // (at the start of a paragraph it can move the paragraph)
        "tab" => Some(format!("{}{}ok{}", &full[..a], if shown.contains("\tok") { "\t" } else { "" }, &full[b..])),
        _ => None,
    };
    // (Enter in an empty list item ends the list, and Backspace at the start of an item takes the mark)
    let item = p.list != ListKind::None || p.indent > 0 || p.left_twips != 0 || p.first_line_twips != 0 || p.style_id.is_some();
    if want.as_ref().is_some_and(|w| *w != shown) && !(item && a == base) {
        fault("another text".into());
        if std::env::var("OFFICEWORK_TYPING_ONLY").is_ok() {
            eprintln!("HF {name}: WANT {want:?} NOW {shown:?}");
        }
    }
    // The tables stay, and stand between the paragraphs they stood between
    let bare = |h: &typeset::HeadFoot| {
        let mut v = hf_tables(h);
        if let Some((t, r, c)) = cell {
            v[t].rows[r][c].paragraphs.clear();
        }
        v
    };
    if bare(&now) != bare(&was) {
        fault("a table is not as it was".into());
    }
    let kinds = |h: &typeset::HeadFoot| h.blocks.iter().map(|b| matches!(b, Block::Table(_))).collect::<Vec<_>>();
    if now.paragraphs.len() == was.paragraphs.len() && kinds(&now) != kinds(&was) {
        fault("a table moved".into());
    }
    if now.anchors != was.anchors || now.part != was.part {
        fault("a drawing is not as it was".into());
    }
    let (n0, n1) = (paras.len(), ps.len());
    if n1 + 1 >= n0 && n1 <= n0 + 1 {
        let head = k.saturating_sub(1).min(n1);
        let tail = (n0 - k - 1).saturating_sub(1).min(n1);
        if ps[..head] != paras[..head] || ps[n1 - tail..] != paras[n0 - tail..] {
            // (the list button works on all the items of the list)
            if op != "bullets" {
                fault("another paragraph of the part changed".into());
            }
        }
    }
    // What the page is made of follows the paragraphs
    if !now.blocks.is_empty() {
        let of_blocks: Vec<&Paragraph> = now.blocks.iter().filter_map(|b| match b { Block::Para(p) => Some(p), _ => None }).collect();
        if of_blocks != now.paragraphs.iter().collect::<Vec<_>>() {
            fault("the page shows other paragraphs".into());
        }
    }
    // (the sections that show the same part of the file change with it)
    let rest = |d: &typeset::Document| {
        let mut d = d.clone();
        d.hf_part_mut(slot.0, slot.1, footer);
        d.each_hf_mut(&mut |h| {
            if was.part.is_some() && h.part == was.part {
                *h = Default::default();
            }
        });
        *d.hf_part_mut(slot.0, slot.1, footer) = Default::default();
        d
    };
    let mut others = vec![];
    after.clone().each_hf_mut(&mut |h| {
        if now.part.is_some() && h.part == now.part {
            others.push((h.paragraphs.clone(), hf_tables(h)));
        }
    });
    if others.iter().any(|o| *o != (now.paragraphs.clone(), hf_tables(&now))) {
        fault("a section with the same part shows another one".into());
    }
    if rest(&after) != rest(&made) {
        fault("something outside the part changed".into());
    }
    if save {
        let file = std::env::var("OFFICEWORK_TYPING_DOCS").ok().and_then(|d| std::fs::read(std::path::Path::new(&d).join(name)).ok());
        let mut buf = std::io::Cursor::new(Vec::new());
        match ooxml::write_with(&after, file.as_ref().map(std::io::Cursor::new), &mut buf) {
            Err(e) => fault(format!("it cannot be saved: {e}")),
            Ok(()) => {
                if let Ok(d) = std::env::var("OFFICEWORK_TYPING_SAVED") {
                    std::fs::write(std::path::Path::new(&d).join(name), buf.get_ref()).unwrap();
                }
                match ooxml::read(std::io::Cursor::new(buf.get_ref())) {
                    Err(e) => fault(format!("the saved file cannot be opened: {e}")),
                    Ok((back, _)) => {
                        let got = part(&back);
                        let texts = |h: &typeset::HeadFoot| h.paras_at(cell).iter().map(text).collect::<Vec<_>>();
                        if std::env::var("OFFICEWORK_TYPING_ONLY").is_ok() {
                            let n = |h: &typeset::HeadFoot| (h.anchors.len(), h.anchor_para.clone(), h.paragraphs.iter().map(|p| (p.images.len(), p.anchors.len())).collect::<Vec<_>>());
                            eprintln!("{op} {name} {slot:?} {a}..{b}\n   was {:?} {:?}\n   now {:?} {:?}\n   got {:?} {:?}", texts(&was), n(&was), texts(&now), n(&now), texts(&got), n(&got));
                        }
                        if texts(&got) != texts(&now) {
                            fault("saved: another text".into());
                        } else {
                            let look = |h: &typeset::HeadFoot| h.paras_at(cell).iter().map(|p| (p.align, p.list, p.style_id.clone(), letters(p).iter().map(|(c, r)| (*c, r.fmt.bold)).collect::<Vec<_>>())).collect::<Vec<_>>();
                            if look(&got) != look(&now) {
                                fault("saved: another look".into());
                            }
                            let cells = |h: &typeset::HeadFoot| hf_tables(h).iter().map(|t| (shape_fault(t), words(t))).collect::<Vec<_>>();
                            if cells(&got) != cells(&now) {
                                fault("saved: other tables".into());
                            }
                            if got.anchors.len() != now.anchors.len() || got.paragraphs.iter().map(|p| p.images.len()).ne(now.paragraphs.iter().map(|p| p.images.len())) {
                                fault("saved: other drawings".into());
                            }
                        }
                        if all_text(&back.blocks) != all_text(&after.blocks) {
                            fault("saved: another text of the body".into());
                        }
                    }
                }
            }
        }
    }
    // Undo, step by step, gives back what was there
    let mut steps = 0;
    while steps < 6 && doc(w, cx) != made {
        cx.simulate_keystrokes("ctrl-z");
        steps += 1;
    }
    if doc(w, cx) != made {
        fault("Undo does not give the document back".into());
        w.update(cx, |this, _| this.set_doc(before.clone()));
        return;
    }
    for _ in 0..steps {
        cx.simulate_keystrokes("ctrl-y");
    }
    if doc(w, cx) != after {
        fault("Redo does not give the edit back".into());
    }
    w.update(cx, |this, _| this.set_doc(before.clone()));
}

/// The headers and the footers of long documents, on pages taken at random
#[gpui::test]
fn headers_in_long_documents(cx: &mut gpui::TestAppContext) {
    let places: usize = std::env::var("OFFICEWORK_TYPING_PLACES").ok().and_then(|s| s.parse().ok()).unwrap_or(24);
    let only = std::env::var("OFFICEWORK_TYPING_ONLY").ok();
    let ops: Vec<_> = HF_OPS.into_iter().filter(|o| only.as_ref().is_none_or(|l| l.split(',').any(|x| x == *o))).collect();
    let (w, vcx) = open(cx);
    let mut out = Faults::default();
    for (i, (name, d)) in docs().into_iter().enumerate() {
        let start = std::time::Instant::now();
        let mut dice = Dice(seed() ^ ((i as u64 + 1) << 20));
        show(&w, vcx, &d);
        for n in 0..places {
            let op = ops[dice.below(ops.len())];
            hf_edit(&w, vcx, &mut dice, &mut out, &name, op, n % 3 == 0);
        }
        eprintln!("{name}: {:.1}s", start.elapsed().as_secs_f32());
        if let Ok(f) = std::env::var("OFFICEWORK_TYPING_OUT") {
            std::fs::write(f, format!("{}\tedits\n{}", out.edits, out.report())).unwrap();
        }
    }
    let report = out.report();
    assert!(report.is_empty(), "{} edits\n{report}", out.edits);
}

const BOX_OPS: [&str; 17] = ["type", "ime", "enter", "enter twice", "backspace", "delete", "replace", "replace all", "bold", "centre", "line break", "word back", "cut paste", "paste lines", "keys about", "bullets", "new shape"];

/// The XML of a drawing without the content of its text boxes
fn hull(x: &str) -> String {
    let mut s = x.to_string();
    for c in typeset::text_box_contents(x) {
        s = s.replacen(c, "", 1);
    }
    s
}

/// What a text box holds beside its letters: elements that no edit of the text takes away
fn box_things(x: &str) -> BTreeMap<&'static str, usize> {
    let c = typeset::text_box_content(x).unwrap_or("");
    ["<w:drawing", "<w:pict", "<w:br", "<w:hyperlink", "<w:bookmarkStart", "<w:sdt>", "<w:ruby>", "<w:fldChar", "<w:instrText", "<w:tbl>", "<w:sym ", "<w:footnoteReference"]
        .into_iter()
        .map(|t| (t, c.matches(t).count()))
        .collect()
}

/// The paragraphs of a text box as the reader has them, those of tables too
fn box_paras(d: &typeset::Document, x: &str) -> Vec<Paragraph> {
    let Some(bs) = typeset::text_box_content(x).and_then(|c| d.text_boxes.get(c)) else { return vec![] };
    bs.iter()
        .flat_map(|b| match b {
            Block::Para(p) => vec![p.clone()],
            Block::Table(t) => t.rows.iter().flatten().flat_map(|c| c.paragraphs.clone()).collect(),
        })
        .collect()
}

/// One edit of the text in a text box of the file, or in a shape drawn here
fn box_edit(w: &W, cx: Cx, dice: &mut Dice, out: &mut Faults, name: &str, op: &'static str, save: bool) {
    let before = doc(w, cx);
    let is_new = op == "new shape";
    let mut op = op;
    let n = dice.next() as usize;
    // The place: a shape put on a page, or a box of the file
    let (kind, i) = if is_new {
        op = BOX_OPS[dice.below(BOX_OPS.len() - 1)];
        let k = w.update(cx, |this, cx| {
            let page = n % this.page_offsets.len().max(1);
            this.shape_put(["rect", "ellipse", "roundRect", "wedgeRectCallout"][n % 4], "shape", Some((page, 30.0, 40.0, 60.0, 30.0)), false);
            this.acted = false;
            cx.notify();
            this.doc.shapes.len() - 1
        });
        press(w, cx, ["'first line' enter 'second'", "'図形の文字'", "'a' enter enter 'b'"][n / 7 % 3]);
        // (what is typed next is a step of its own)
        w.update(cx, |this, cx| {
            this.shape_text_end();
            this.shape_text_begin(k);
            cx.notify();
        });
        (paper::BoxKind::Anchor, k)
    } else {
        let all: Vec<(paper::BoxKind, usize)> = (0..before.drawing_anchors().len())
            .map(|i| (paper::BoxKind::Anchor, i))
            .chain((0..before.inline_drawings().len()).map(|i| (paper::BoxKind::Inline, i)))
            .filter(|(k, i)| w.read_with(cx, |this, _| this.box_xml(*k, *i)).is_some_and(|x| typeset::text_box_lines(&x).is_some() && !x.contains("<wpg:wgp")))
            .collect();
        if all.is_empty() {
            return;
        }
        let (k, i) = all[n % all.len()];
        w.update(cx, |this, cx| {
            this.shape_text_end();
            this.shape_sel = None;
            this.draw_sel = Some((k, i));
            this.acted = false;
            cx.notify();
        });
        if !w.update(cx, |this, _| this.box_text_begin(k, i)) {
            return;
        }
        (k, i)
    };
    // A press on it, where the page draws it, picks it (or another one that lies over that point)
    let missed = w.update(cx, |this, _| {
        let (page, r) = if is_new {
            let sp = &this.doc.shapes[i];
            (sp.page, [sp.x_mm, sp.y_mm, sp.w_mm, sp.h_mm])
        } else {
            let b = this.box_of((kind, i)).cloned()?;
            if b.behind {
                return None;
            }
            // (the box of one in the line is in the roll already)
            let page = if kind == paper::BoxKind::Inline { this.page_of_roll(b.y_mm).0 } else { b.page };
            let r = this.drawing_rect(&b);
            let y = if kind == paper::BoxKind::Inline { r[1] - this.page_tops[page] } else { b.y_mm };
            (page, [r[0], y, r[2], r[3]])
        };
        let paper = *this.page_papers.get(page)?;
        let (x, y) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
        if this.page_tops.len() != this.page_offsets.len() || x < 0.0 || y < 0.0 || x > paper.width_mm || y > paper.height_mm {
            return None;
        }
        let (was, text, scroll) = ((this.shape_sel, this.draw_sel, this.shape_pick.clone()), (this.shape_text, this.box_text, this.box_kind, this.shape_ed.clone()), this.scroll_mm);
        this.scroll_mm = this.page_tops[page];
        let pb = this.page_box();
        this.click_at_ctrl(pb.left + x * pb.pxmm, pb.top + (this.page_tops[page] + y) * pb.pxmm, false, false);
        let got = (this.shape_sel, this.draw_sel);
        this.shape_drag = None;
        this.draw_drag = None;
        (this.shape_sel, this.draw_sel, this.shape_pick) = was;
        (this.shape_text, this.box_text, this.box_kind, this.shape_ed) = text;
        this.scroll_mm = scroll;
        (got == (None, None)).then_some(page)
    });
    if let Some(page) = missed {
        let what = if is_new { "new shape" } else { "box of the file" };
        out.add(format!("press\t{what}\ta press on it does not pick it, page {}", if page == 0 { "1" } else { "2 or later" }), format!("{name} box {i} {kind:?}"));
    }
    let made = doc(w, cx);
    let xml = |d: &typeset::Document| match kind {
        _ if is_new => String::new(),
        paper::BoxKind::Inline => d.inline_shape_xml(i).unwrap_or_default(),
        _ => d.drawing_anchors().get(i).cloned().unwrap_or_default(),
    };
    let words = |d: &typeset::Document| if is_new {
        d.shapes.get(i).and_then(|s| s.look.text.clone()).unwrap_or_default()
    } else {
        typeset::text_box_lines(&xml(d)).unwrap_or_default().join("\n")
    };
    let full = words(&made);
    let c = match dice.below(4) { 0 => 0, 1 => full.chars().count(), _ => dice.below(full.chars().count() + 1) };
    let m = dice.below(full.chars().count() + 1);
    let ranged = matches!(op, "replace" | "bold" | "cut paste");
    let (a, b) = if ranged { (c.min(m), c.max(m)) } else if op == "replace all" { (0, full.chars().count()) } else { (c, c) };
    if a == b && ranged {
        w.update(cx, |this, _| { this.shape_text_end(); this.set_doc(before.clone()) });
        return;
    }
    let (a, b) = (char_at(&full, a), char_at(&full, b));
    w.update(cx, |this, cx| {
        this.shape_ed.move_to(a, false);
        this.shape_ed.move_to(b, true);
        this.acted = false;
        cx.notify();
    });
    if op == "paste lines" {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("one\ntwo".into()));
    }
    let keys = match op {
        "type" | "replace" | "replace all" => "'ok'",
        "ime" => "«庭の花»",
        "enter" => "enter 'ok'",
        "enter twice" => "enter enter 'ok'",
        "backspace" => "backspace",
        "delete" => "delete",
        "bold" => "ctrl-b",
        "centre" => "ctrl-e",
        "line break" => "shift-enter 'ok'",
        "word back" => "ctrl-backspace",
        "cut paste" => "ctrl-x ctrl-v",
        "paste lines" => "ctrl-v",
        _ => "ctrl-shift-l",
    };
    out.edits += 1;
    let x0 = xml(&made);
    let plain = |x: &str| box_things(x).iter().filter(|(_, n)| **n > 0).map(|(t, _)| t.trim_matches(['<', '>', ' '])).collect::<Vec<_>>().join(" ");
    let spot = if is_new { "new shape".to_string() } else { format!("{} [{}]", if kind == paper::BoxKind::Inline { "inline" } else { "floating" }, plain(&x0)) };
    let mut fault = |what: String| out.add(format!("{op}\t{spot}\t{what}"), format!("{name} box {i} {a}..{b}"));
    let typing = |w: &W, cx: Cx| w.read_with(cx, |this, _| this.shape_text == Some(i) && this.box_text != is_new);
    if op == "keys about" {
        let go = ["up", "down", "left", "right", "home", "end", "ctrl-home", "ctrl-end", "ctrl-left", "ctrl-right", "pageup", "pagedown", "shift-up", "shift-down", "shift-end"];
        for _ in 0..9 {
            press(w, cx, go[dice.below(go.len())]);
        }
        if doc(w, cx) != made {
            fault("moving the caret changed the document".into());
        } else if !typing(w, cx) {
            fault("the caret left the box".into());
        } else {
            let sel = w.read_with(cx, |this, _| this.shape_ed.selection());
            let mut t = full.clone();
            t.replace_range(sel, "ok");
            press(w, cx, "'ok'");
            if words(&doc(w, cx)) != t {
                fault("typed at another place".into());
            }
        }
        w.update(cx, |this, _| { this.shape_text_end(); this.set_doc(before.clone()) });
        return;
    }
    press(w, cx, keys);
    let after = doc(w, cx);
    if !typing(w, cx) {
        fault("the caret left the box".into());
    }
    let shown = w.read_with(cx, |this, _| this.shape_ed.text().to_string());
    let got = words(&after);
    if shown != got {
        fault("the text on the screen is not the text of the document".into());
    }
    let cut = |x: &str| x.char_indices().next_back().map_or(0, |(i, _)| i);
    let want = match op {
        "type" | "replace" | "replace all" => Some(format!("{}ok{}", &full[..a], &full[b..])),
        "ime" => Some(format!("{}庭の花{}", &full[..a], &full[b..])),
        "enter" => Some(format!("{}\nok{}", &full[..a], &full[b..])),
        "enter twice" => Some(format!("{}\n\nok{}", &full[..a], &full[b..])),
        "paste lines" => Some(format!("{}one\ntwo{}", &full[..a], &full[b..])),
        "bold" | "centre" | "cut paste" | "bullets" => Some(full.clone()),
        "backspace" => Some(format!("{}{}", &full[..cut(&full[..a])], &full[a..])),
        "delete" => Some(format!("{}{}", &full[..a], full[a..].char_indices().nth(1).map_or("", |(i, _)| &full[a + i..]))),
        _ => None,
    };
    // (the paragraphs of two cells of a table in the box are not joined)
    let cells = x0.contains("<w:tbl>") && (full[a..b].contains('\n') || op == "backspace" && full[..a].ends_with('\n') || op == "delete" && full[a..].starts_with('\n'));
    if want.as_ref().is_some_and(|w| *w != got) && !(cells && got.replace('\n', "") == want.as_ref().unwrap().replace('\n', "")) {
        fault("another text".into());
        if std::env::var("OFFICEWORK_TYPING_ONLY").is_ok() {
            eprintln!("BOX {name} {op} {a}..{b}: WAS {full:?} WANT {want:?} NOW {got:?}");
        }
    }
    let x1 = xml(&after);
    if hull(&x1) != hull(&x0) {
        fault("the drawing is not as it was".into());
    }
    // (what is deleted, cut or typed over can go; typing takes nothing)
    if !matches!(op, "replace" | "replace all" | "backspace" | "delete" | "word back" | "cut paste") {
        for (t, n) in box_things(&x0) {
            if box_things(&x1)[t] < n {
                fault(format!("{t} is gone from the box"));
            }
        }
    }
    let copies = typeset::text_box_contents(&x1);
    let text_of = |c: &str| c.split("<w:t").skip(1).filter_map(|t| t.split_once('>')).map(|(_, t)| t.split("</w:t>").next().unwrap_or("").to_string()).collect::<String>();
    if copies.len() == 2 && text_of(copies[0]) != text_of(copies[1]) && typeset::text_box_contents(&x0).windows(2).all(|c| text_of(c[0]) == text_of(c[1])) {
        fault("the copy for older readers has another text".into());
    }
    // The letters keep their look, and the paragraphs that were not touched stay as they were
    let (ps, qs) = (box_paras(&made, &x0), box_paras(&after, &x1));
    let line = |at: usize| full[..at].matches('\n').count();
    if !is_new && ps.len() == full.split('\n').count() && matches!(op, "type" | "ime" | "enter" | "enter twice" | "backspace" | "delete" | "paste lines" | "line break" | "centre" | "bold") {
        let (n0, n1, k0, k1) = (ps.len(), qs.len(), line(a).saturating_sub((op == "backspace") as usize), line(b) + (op == "delete") as usize);
        let tail = n0.saturating_sub(k1 + 1);
        if n1 < tail || k0 > n1 || qs[..k0.min(n1)] != ps[..k0] || qs[n1 - tail..] != ps[n0 - tail..] {
            fault("another paragraph of the box changed".into());
        } else if matches!(op, "type" | "ime") {
            let old = letters(&ps[k0]);
            let at = full[..a].rsplit('\n').next().unwrap_or("").chars().count();
            let new = letters(&qs[k0]);
            let add = if op == "ime" { 3 } else { 2 };
            if new.len() == old.len() + add {
                let kept: Vec<_> = new[..at].iter().chain(&new[at + add..]).map(|(c, r)| (*c, seen_look(r))).collect();
                if kept != old.iter().map(|(c, r)| (*c, seen_look(r))).collect::<Vec<_>>() {
                    fault("the letters beside the typed ones look different".into());
                }
                let near = if at > 0 { old.get(at - 1) } else { old.first() };
                if near.is_some_and(|(_, r)| {
                    // (the reader names the face by the letters: the Japanese one or the Latin one)
                    let bare = |r: &Run| seen_look(&Run { font: None, ..r.clone() });
                    r.fmt.sym_font.is_none() && bare(r) != bare(&new[at].1)
                }) {
                    fault("the typed letters look different from their neighbour".into());
                    if std::env::var("OFFICEWORK_TYPING_ONLY").is_ok() {
                        eprintln!("BOX {name} {op} LOOK at {at} of {:?}\n  {}\n  {}", text(&ps[k0]), seen_look(&near.unwrap().1), seen_look(&new[at].1));
                    }
                }
            }
            if !old.is_empty() && frame(&ps[k0]) != frame(&qs[k0]) {
                fault(format!("the paragraph changed: {}", differs(&ps[k0], &qs[k0])));
            }
        }
    }
    // Everything else of the document
    let rest = |d: &typeset::Document| {
        let mut xs = d.drawing_anchors();
        let mut ys: Vec<_> = (0..d.inline_drawings().len()).map(|i| d.inline_shape_xml(i)).collect();
        if !is_new && kind == paper::BoxKind::Inline { ys[i] = None } else if !is_new { xs[i].clear() }
        let mut sh = d.shapes.clone();
        if is_new { sh[i].look = Default::default() }
        (xs, ys, sh, all_text(&d.blocks), d.blocks.len(), d.header.clone(), d.footer.clone(), d.footnotes.clone(), d.styles.len())
    };
    if rest(&after) != rest(&made) {
        fault("something outside the box changed".into());
    }
    if save {
        let file = std::env::var("OFFICEWORK_TYPING_DOCS").ok().and_then(|d| std::fs::read(std::path::Path::new(&d).join(name)).ok());
        let mut buf = std::io::Cursor::new(Vec::new());
        match ooxml::write_with(&paper::doc_with_shapes(&after), file.as_ref().map(std::io::Cursor::new), &mut buf) {
            Err(e) => fault(format!("it cannot be saved: {e}")),
            Ok(()) => {
                if let Ok(d) = std::env::var("OFFICEWORK_TYPING_SAVED") {
                    std::fs::write(std::path::Path::new(&d).join(name), buf.get_ref()).unwrap();
                }
                match ooxml::read(std::io::Cursor::new(buf.get_ref())) {
                    Err(e) => fault(format!("the saved file cannot be opened: {e}")),
                    Ok((back, _)) => {
                        // (a shape made here comes back as a drawing of the file)
                        let boxes = |d: &typeset::Document| {
                            let mut v: Vec<String> = d.drawing_anchors().iter().filter_map(|x| typeset::text_box_lines(x)).chain((0..d.inline_drawings().len()).filter_map(|i| typeset::text_box_lines(&d.inline_shape_xml(i)?))).map(|l| l.join("\n")).collect();
                            v.extend(d.shapes.iter().filter_map(|s| s.look.text.clone()).map(|t| t.replace(book::LINE_BREAK, "\n")));
                            v.retain(|t| !t.is_empty());
                            v.sort();
                            v
                        };
                        if boxes(&back) != boxes(&after) {
                            fault("saved: another text in the boxes".into());
                            if std::env::var("OFFICEWORK_TYPING_ONLY").is_ok() {
                                let (g, n) = (boxes(&back), boxes(&after));
                                eprintln!("BOX {name}: SAVED {:?} FOR {:?}", g.iter().filter(|t| !n.contains(t)).collect::<Vec<_>>(), n.iter().filter(|t| !g.contains(t)).collect::<Vec<_>>());
                            }
                        }
                        if !is_new && box_paras(&back, &xml(&back)) != qs {
                            fault("saved: another look of the box".into());
                        }
                        if all_text(&back.blocks) != all_text(&after.blocks) {
                            fault("saved: another text of the body".into());
                        }
                    }
                }
            }
        }
    }
    let mut steps = 0;
    while steps < 8 && doc(w, cx) != made {
        cx.simulate_keystrokes("ctrl-z");
        steps += 1;
    }
    if doc(w, cx) != made {
        fault("Undo does not give the document back".into());
        if std::env::var("OFFICEWORK_TYPING_ONLY").is_ok() {
            let d = doc(w, cx);
            eprintln!("BOX {name} {op} UNDO: shapes {} blocks {} header {}\n  {:?}\n  {:?}", d.shapes == made.shapes, d.blocks == made.blocks, d.header == made.header, d.shapes.get(i).map(|s| &s.look), made.shapes.get(i).map(|s| &s.look));
        }
    } else {
        for _ in 0..steps {
            cx.simulate_keystrokes("ctrl-y");
        }
        if doc(w, cx) != after {
            fault("Redo does not give the edit back".into());
        }
    }
    w.update(cx, |this, _| { this.shape_text_end(); this.set_doc(before.clone()) });
}

/// The text boxes of long documents and shapes put on their pages
#[gpui::test]
fn boxes_in_long_documents(cx: &mut gpui::TestAppContext) {
    let places: usize = std::env::var("OFFICEWORK_TYPING_PLACES").ok().and_then(|s| s.parse().ok()).unwrap_or(24);
    let only = std::env::var("OFFICEWORK_TYPING_ONLY").ok();
    let ops: Vec<_> = BOX_OPS.into_iter().filter(|o| only.as_ref().is_none_or(|l| l.split(',').any(|x| x == *o))).collect();
    let (w, vcx) = open(cx);
    let mut out = Faults::default();
    for (i, (name, d)) in docs().into_iter().enumerate() {
        let start = std::time::Instant::now();
        let mut dice = Dice(seed() ^ ((i as u64 + 1) << 20));
        show(&w, vcx, &d);
        for n in 0..places {
            let op = ops[dice.below(ops.len())];
            box_edit(&w, vcx, &mut dice, &mut out, &name, op, n % 3 == 0);
        }
        eprintln!("{name}: {:.1}s", start.elapsed().as_secs_f32());
        if let Ok(f) = std::env::var("OFFICEWORK_TYPING_OUT") {
            std::fs::write(f, format!("{}\tedits\n{}", out.edits, out.report())).unwrap();
        }
    }
    let report = out.report();
    assert!(report.is_empty(), "{} edits\n{report}", out.edits);
}

// ---- the drawings, with the mouse --------------------------------------------------------

const DRAWING_OPS: [&str; 7] = ["move", "move far", "corner", "side", "delete", "move twice", "move and type"];

/// The drawings of a document, on paragraphs and in the line, without where they stand
fn drawings_of(d: &typeset::Document) -> (Vec<String>, Vec<String>) {
    (d.drawing_anchors(), (0..d.inline_drawings().len()).map(|i| d.inline_shape_xml(i).unwrap_or_default()).collect())
}

/// One drag or deletion of a drawing of the file
fn drawing_edit(w: &W, cx: Cx, dice: &mut Dice, out: &mut Faults, name: &str, op: &'static str, save: bool) {
    let before = doc(w, cx);
    let n = dice.next() as usize;
    let (dx, dy) = (dice.below(60) as f32 - 30.0, dice.below(60) as f32 - 30.0);
    let far = (dice.below(150) as f32 + 20.0, dice.below(220) as f32 + 30.0);
    // A drawing the page shows, and the point of it that is pressed
    let picked = w.update(cx, |this, _| {
        let all: Vec<paper::DrawingBox> = this.drawing_boxes.iter().filter(|b| matches!(b.kind, paper::BoxKind::Anchor | paper::BoxKind::Inline) && b.w_mm > 4.0 && b.h_mm > 4.0).cloned().collect();
        let b = all.get(n % all.len().max(1))?.clone();
        let r = this.drawing_rect(&b);
        // (a press on the text of a box puts the caret there; its frame is pressed to move it)
        let text = this.box_xml(b.kind, b.index).is_some_and(|x| typeset::text_box_lines(&x).is_some());
        let y = r[1] + if text { 0.7 } else { r[3] / 2.0 };
        let page = this.page_of_roll(y).0;
        let q = *this.page_papers.get(page)?;
        let x = r[0] + r[2] * if text { 0.27 } else { 0.5 };
        if x < 1.0 || x > q.width_mm - 1.0 || y < this.page_top(page) || y > this.page_top(page) + q.height_mm {
            return None;
        }
        this.scroll_mm = this.page_top(page);
        this.shape_text_end();
        this.draw_sel = None;
        this.draw_grp.clear();
        let pb = this.page_box();
        let at = (pb.px_x(x), pb.px_y(y));
        this.click_at_ctrl(at.0, at.1, false, false);
        let held = this.draw_drag.take();
        this.shape_text_end();
        this.acted = false;
        // (one that lies over it, or the group it is in, is picked instead)
        let sel = this.draw_sel?;
        if held.is_none() {
            return None;
        }
        let b = this.selection_box()?;
        Some((sel, b.clone(), this.drawing_rect(&b), page, at, q, this.draw_grp.len()))
    });
    let Some((sel, b, r0, page, at, q, grouped)) = picked else {
        w.update(cx, |this, _| { this.shape_text_end(); this.draw_sel = None; this.set_doc(before.clone()) });
        return;
    };
    out.edits += 1;
    let made = doc(w, cx);
    let (x0, y0) = drawings_of(&made);
    let xml = match sel.0 { paper::BoxKind::Inline => y0.get(sel.1), _ => x0.get(sel.1) }.cloned().unwrap_or_default();
    let wrap = ["wrapNone", "wrapSquare", "wrapTight", "wrapThrough", "wrapTopAndBottom"].into_iter().find(|t| xml.contains(t)).unwrap_or("no wrap");
    let from = xml.split("<wp:positionV relativeFrom=\"").nth(1).and_then(|t| t.split('"').next()).unwrap_or("-").to_string();
    let spot = if sel.0 == paper::BoxKind::Inline { "inline".to_string() } else { format!("floating {wrap} {from}{}{}", if grouped > 0 { " group" } else { "" }, if xml.contains("layoutInCell=\"1\"") && made.drawing_dest(sel.1).is_some_and(|d| matches!(d, typeset::InlineDest::Cell { .. })) { " in a cell" } else { "" }) };
    let mut fault = |what: String| out.add(format!("{op}\t{spot}\t{what}"), format!("{name} {sel:?} page {}", page + 1));
    let top = w.read_with(cx, |this, _| this.page_top(page));
    let drag = |w: &W, cx: Cx, from: (f32, f32), to: (f32, f32)| {
        w.update(cx, |this, cx| {
            // (a press on a group that is picked picks the shape in it)
            if !matches!(op, "corner" | "side") {
                this.draw_sel = None;
                this.draw_grp.clear();
            }
            this.drag_for_check(from, to);
            this.shape_text_end();
            cx.notify();
        });
        cx.run_until_parked();
    };
    let pxmm = w.read_with(cx, |this, _| this.page_box().pxmm);
    // Where it is to stand
    let mut want = r0;
    match op {
        "move" | "move twice" | "move and type" => {
            // (it stays on its page)
            want[0] = (r0[0] + dx).clamp(0.0, (q.width_mm - r0[2]).max(0.0));
            want[1] = (r0[1] + dy).clamp(top, (top + q.height_mm - r0[3]).max(top));
        }
        "move far" => {
            want[0] = (far.0 - r0[2] / 2.0).clamp(0.0, (q.width_mm - r0[2]).max(0.0));
            want[1] = (top + far.1 - r0[3] / 2.0).clamp(top, (top + q.height_mm - r0[3]).max(top));
        }
        "corner" => { want[2] = (r0[2] * 0.7).max(4.0); want[3] = (r0[3] * 0.7).max(4.0); }
        "side" => want[2] = (r0[2] * 0.8).max(4.0),
        _ => {}
    }
    let moved = [want[0] - r0[0], want[1] - r0[1]];
    match op {
        "delete" => press(w, cx, "delete"),
        "corner" | "side" => {
            let hy = if op == "corner" { r0[1] + r0[3] } else { r0[1] + r0[3] / 2.0 };
            let (px, py) = w.update(cx, |this, _| { let pb = this.page_box(); (pb.px_x(r0[0] + r0[2]), pb.px_y(hy)) });
            drag(w, cx, (px, py), (px + (want[2] - r0[2]) * pxmm, py + if op == "corner" { (want[3] - r0[3]) * pxmm } else { 0.0 }));
        }
        _ => drag(w, cx, at, (at.0 + moved[0] * pxmm, at.1 + moved[1] * pxmm)),
    }
    let after = doc(w, cx);
    let (x1, y1) = drawings_of(&after);
    let small = moved[0].abs() < 0.5 && moved[1].abs() < 0.5 && (want[2] - r0[2]).abs() < 0.5 && (want[3] - r0[3]).abs() < 0.5;
    if op != "delete" && after == made && !small && sel.0 != paper::BoxKind::Inline {
        fault("nothing happened".into());
    }
    let gone = if op == "delete" { grouped.max(1) } else { 0 };
    if x1.len() + y1.len() + gone != x0.len() + y0.len() {
        fault(format!("{} drawings of {}", x1.len() + y1.len(), x0.len() + y0.len()));
    }
    if op != "delete" && !small {
        let now = w.read_with(cx, |this, _| this.selection_box().map(|b| (this.drawing_rect(&b), this.page_top(page))));
        match now {
            None => fault("it is not picked any more".into()),
            Some((r, t)) => {
                // (a box as tall as its text keeps that height)
                let fits = op == "corner" && xml.contains("spAutoFit") && (r[3] - r0[3]).abs() < 0.7;
                if (r[2] - want[2]).abs() > 0.7 || (r[3] - want[3]).abs() > 0.7 && !fits {
                    // (a picture keeps its proportions)
                    fault("another size".into());
                    if std::env::var("OFFICEWORK_TYPING_ONLY").is_ok() {
                        eprintln!("DRAW {name} {op} {sel:?} SIZE WAS {r0:?} WANT {want:?} NOW {r:?} fit {} rel {:?}", xml.contains("spAutoFit"), xml.split("<wp14:sizeRelV").nth(1).map(|t| t.chars().take(90).collect::<String>()));
                    }
                }
                let hangs = w.read_with(cx, |this, _| this.selection_box().is_some_and(|b| b.kind == paper::BoxKind::Anchor && b.page != this.page_of_roll(want[1] + 0.5).0));
                if hangs && op.starts_with("move") {
                    fault("it hangs from another page".into());
                    if std::env::var("OFFICEWORK_TYPING_ONLY").is_ok() {
                        eprintln!("DRAW {name} {op} {sel:?} HANGS page {} WAS {r0:?} WANT {want:?} NOW {r:?} dest {:?} -> {:?}", page + 1, made.drawing_dest(sel.1), after.drawing_dest(sel.1));
                        w.update(cx, |this, _| {
                            let n1 = this.page_tops.len();
                            let now = this.doc.clone();
                            this.set_doc(now);
                            let n2 = this.page_tops.len();
                            this.set_doc(made.clone());
                            let n3 = this.page_tops.len();
                            this.set_doc(after.clone());
                            eprintln!("DRAW {name} PAGES after {n1} again {n2} before {n3} after {}", this.page_tops.len());
                        });
                        w.read_with(cx, |this, _| eprintln!("DRAW {name} WASBOX {b:?} BOX {:?} tops {:?}", this.selection_box(), &this.page_tops[page.saturating_sub(1)..(page + 2).min(this.page_tops.len())]));
                    }
                }
                if sel.0 != paper::BoxKind::Inline {
                    let off = (r[0] - want[0]).abs().max(((r[1] - t) - (want[1] - top)).abs());
                    if off > 1.0 {
                        fault(format!("it stands at another place, {}", if off > 10.0 { "far away" } else { "a little" }));
                        if std::env::var("OFFICEWORK_TYPING_ONLY").is_ok() {
                            eprintln!("DRAW {name} {op} {sel:?} page {} WAS {r0:?} WANT {want:?} NOW {r:?} box {b:?} dest {:?} -> {:?}", page + 1, made.drawing_dest(sel.1), after.drawing_dest(sel.1));
                        }
                    }
                }
            }
        }
    }
    // Everything else stays: the text, the other drawings, the headers
    if all_text(&after.blocks) != all_text(&made.blocks) {
        fault("the text of the body changed".into());
    }
    let others = |a: &(Vec<String>, Vec<String>)| { let mut v: Vec<String> = a.0.iter().chain(&a.1).cloned().collect(); v.sort(); v };
    let (o0, o1) = (others(&(x0.clone(), y0.clone())), others(&(x1.clone(), y1.clone())));
    let lost = o0.iter().filter(|x| !o1.contains(x)).count();
    if lost > grouped.max(1) {
        fault("other drawings changed".into());
    }
    if (&after.header, &after.footer, &after.footnotes, after.blocks.len()) != (&made.header, &made.footer, &made.footnotes, made.blocks.len()) {
        fault("something outside the drawings changed".into());
    }
    if op == "move and type" {
        // The keys after a drag: Escape leaves the drawing, and a letter goes to the text
        press(w, cx, "escape 'z'");
        let typed = doc(w, cx);
        let count = |d: &typeset::Document| all_text(&d.blocks).iter().map(|t| t.chars().count()).sum::<usize>();
        if count(&typed) != count(&after) + 1 {
            fault("a letter typed after it does not go to the text".into());
            if std::env::var("OFFICEWORK_TYPING_ONLY").is_ok() {
                w.update(cx, |this, _| eprintln!("DRAW {name} {op} {sel:?} TYPED len {} for {} sel {:?} {:?} text {:?} hf {:?} target {:?} find {} status {:?}", all_text(&typed.blocks).len(), all_text(&after.blocks).len(), this.draw_sel, this.shape_sel, this.shape_text, this.hf_edit, this.target, this.find_open, this.status));
            }
        }
        if drawings_of(&typed) != (x1.clone(), y1.clone()) {
            fault("a letter typed after it changed a drawing".into());
        }
        press(w, cx, "ctrl-z");
    }
    if op == "move twice" && sel.0 != paper::BoxKind::Inline {
        // Back to where it was
        let back = w.update(cx, |this, _| {
            let r = this.drawing_rect(&this.selection_box()?);
            let pb = this.page_box();
            Some((r, (at.0 + (r[0] - r0[0]) * pb.pxmm, at.1 + (r[1] - r0[1]) * pb.pxmm)))
        });
        if let Some((r, p)) = back {
            drag(w, cx, p, (p.0 + (r0[0] - r[0]) * pxmm, p.1 + (r0[1] - r[1]) * pxmm));
            let now = w.read_with(cx, |this, _| this.selection_box().map(|b| this.drawing_rect(&b)));
            // (behind the text, or under another one, also one of the same size, it is not the one
            // that is pressed)
            let twin = |n: &[f32; 4]| (n[0] - (2.0 * r0[0] - r[0])).abs() < 0.1;
            if now.filter(|n| (n[2] - r[2]).abs() < 0.1 && !twin(n)).is_some_and(|r| (r[0] - r0[0]).abs() > 1.0 || (r[1] - r0[1]).abs() > 1.0) {
                fault("moved back, it stands at another place".into());
                if std::env::var("OFFICEWORK_TYPING_ONLY").is_ok() {
                    eprintln!("DRAW {name} {op} {sel:?} BACK WAS {r0:?} FROM {r:?} NOW {now:?}");
                }
            }
        }
    }
    let last = doc(w, cx);
    if save {
        let file = std::env::var("OFFICEWORK_TYPING_DOCS").ok().and_then(|d| std::fs::read(std::path::Path::new(&d).join(name)).ok());
        let mut buf = std::io::Cursor::new(Vec::new());
        match ooxml::write_with(&last, file.as_ref().map(std::io::Cursor::new), &mut buf) {
            Err(e) => fault(format!("it cannot be saved: {e}")),
            Ok(()) => {
                if let Ok(d) = std::env::var("OFFICEWORK_TYPING_SAVED") {
                    std::fs::write(std::path::Path::new(&d).join(name), buf.get_ref()).unwrap();
                }
                match ooxml::read(std::io::Cursor::new(buf.get_ref())) {
                    Err(e) => fault(format!("the saved file cannot be opened: {e}")),
                    Ok((back, _)) => {
                        if all_text(&back.blocks) != all_text(&last.blocks) {
                            fault("saved: another text of the body".into());
                        }
                        let places = |d: &typeset::Document| {
                            let mut v: Vec<String> = d.drawings().iter().map(|x| format!("{} {:.1} {:.1}", x.kind, x.w_mm, x.h_mm)).chain(d.inline_drawings().iter().map(|x| format!("in line {}", x.kind))).collect();
                            v.sort();
                            v
                        };
                        if places(&back) != places(&last) {
                            fault("saved: other drawings".into());
                            if let Ok(d) = std::env::var("OFFICEWORK_TYPING_SAVED") {
                                std::fs::write(std::path::Path::new(&d).join(format!("bad.{name}")), buf.get_ref()).unwrap();
                            }
                            if std::env::var("OFFICEWORK_TYPING_ONLY").is_ok() {
                                eprintln!("DRAW {name} {op} {sel:?} SAVED {:?} FOR {:?}", places(&back), places(&last));
                            }
                        }
                    }
                }
            }
        }
    }
    let mut steps = 0;
    while steps < 6 && doc(w, cx) != made {
        press(w, cx, "ctrl-z");
        steps += 1;
    }
    if doc(w, cx) != made {
        fault("Undo does not give the document back".into());
    } else {
        for _ in 0..steps {
            press(w, cx, "ctrl-y");
        }
        if doc(w, cx) != last {
            fault("Redo does not give the edit back".into());
        }
    }
    w.update(cx, |this, _| { this.shape_text_end(); this.draw_sel = None; this.draw_grp.clear(); this.set_doc(before.clone()) });
}

/// The drawings of long documents, moved, resized and deleted with the mouse
#[gpui::test]
fn drawings_in_long_documents(cx: &mut gpui::TestAppContext) {
    let places: usize = std::env::var("OFFICEWORK_TYPING_PLACES").ok().and_then(|s| s.parse().ok()).unwrap_or(24);
    let only = std::env::var("OFFICEWORK_TYPING_ONLY").ok();
    let ops: Vec<_> = DRAWING_OPS.into_iter().filter(|o| only.as_ref().is_none_or(|l| l.split(',').any(|x| x == *o))).collect();
    let (w, vcx) = open(cx);
    let mut out = Faults::default();
    for (i, (name, d)) in docs().into_iter().enumerate() {
        let start = std::time::Instant::now();
        let mut dice = Dice(seed() ^ ((i as u64 + 1) << 24));
        show(&w, vcx, &d);
        for n in 0..places {
            let op = ops[dice.below(ops.len())];
            drawing_edit(&w, vcx, &mut dice, &mut out, &name, op, n % 3 == 0);
        }
        eprintln!("{name}: {:.1}s", start.elapsed().as_secs_f32());
        if let Ok(f) = std::env::var("OFFICEWORK_TYPING_OUT") {
            std::fs::write(f, format!("{}\tedits\n{}", out.edits, out.report())).unwrap();
        }
    }
    let report = out.report();
    assert!(report.is_empty(), "{} edits\n{report}", out.edits);
}

// ---- the documents ------------------------------------------------------------------------

pub(crate) fn seed() -> u64 {
    let n: u64 = std::env::var("OFFICEWORK_TYPING_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    0x9E37_79B9_7F4A_7C15u64.wrapping_mul(2 * n + 1)
}

fn docs() -> Vec<(String, typeset::Document)> {
    if let Ok(dir) = std::env::var("OFFICEWORK_TYPING_DOCS") {
        let (part, of) = std::env::var("OFFICEWORK_TYPING_PART").ok().and_then(|s| s.split_once('/').map(|(a, b)| (a.parse().unwrap(), b.parse().unwrap()))).unwrap_or((0usize, 1usize));
        let mut all: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "docx")).collect();
        all.sort();
        let mut dice = Dice(seed());
        for i in (1..all.len()).rev() {
            all.swap(i, dice.below(i + 1));
        }
        let most: usize = std::env::var("OFFICEWORK_TYPING_FILES").ok().and_then(|s| s.parse().ok()).unwrap_or(usize::MAX);
        return all.iter().enumerate().filter(|(i, _)| i % of == part).take(most).filter_map(|(_, p)| {
            let d = ooxml::read(std::fs::File::open(p).ok()?).ok()?.0;
            Some((p.file_name()?.to_string_lossy().into_owned(), d))
        }).collect();
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    ["docs/ja/writer-manual.adoc", "docs/ja/calc-manual.adoc", "docs/en/python-manual.adoc"].iter().map(|f| {
        let d = typeset::adoc::parse_many(&std::fs::read_to_string(root.join(f)).unwrap()).unwrap().remove(0);
        // As a docx, so that what is typed on is what a user opens
        let mut buf = std::io::Cursor::new(Vec::new());
        ooxml::write(&d, &mut buf).unwrap();
        buf.set_position(0);
        (f.to_string(), ooxml::read(buf).unwrap().0)
    }).collect()
}

#[derive(PartialEq)]
enum What { Text, Tables, Borders }

fn run_docs(cx: &mut gpui::TestAppContext, what: What) {
    let places: usize = std::env::var("OFFICEWORK_TYPING_PLACES").ok().and_then(|s| s.parse().ok()).unwrap_or(24);
    let (w, vcx) = open(cx);
    let mut out = Faults::default();
    for (i, (name, d)) in docs().into_iter().enumerate() {
        let start = std::time::Instant::now();
        let mut dice = Dice(seed() ^ ((i as u64 + 1) << 20));
        w.update(vcx, |this, cx| {
            this.native = false;
            this.view_only = false;
            this.set_doc(d);
            cx.notify();
        });
        vcx.run_until_parked();
        // A number that is not one (NaN) would make every comparison say "changed"
        let d = doc(&w, vcx);
        if d != d.clone() {
            for (i, t) in d.tables().enumerate().filter(|(_, t)| *t != &(*t).clone()) {
                let s = format!("{t:#?}");
                let at = s.lines().find(|l| l.contains("NaN")).unwrap_or("?").trim().to_string();
                out.add(format!("open\t\ta table holds a number that is not one: {at}"), format!("{name} table {i}"));
            }
            continue;
        }
        if what == What::Borders {
            for (ti, t) in d.tables().enumerate().filter(|(_, t)| t.external.is_none() && !t.rows.is_empty() && shape_fault(t).is_none()) {
                let page = drawn_faults(&d, ti);
                if !page.is_empty() {
                    out.add("open\tborders\tthe page shows other lines".into(), format!("{name} table {ti} ({} rows) {:?}", t.rows.len(), page.iter().take(6).collect::<Vec<_>>()));
                }
            }
        }
        // Each document starts at another operation, so that a few places try all of them in time.
        // `OFFICEWORK_TYPING_ONLY` looks at some: `Delete,Join`, `drag a row line`
        let only = std::env::var("OFFICEWORK_TYPING_ONLY").ok();
        let wanted = |name: &str| only.as_ref().is_none_or(|l| l.split(',').any(|x| x == name));
        let table_ops: Vec<_> = TABLE_OPS.into_iter().filter(|o| wanted(o)).collect();
        let borders: Vec<_> = BORDERS.into_iter().filter(|o| wanted(o)).collect();
        let ops: Vec<Op> = OPS.into_iter().filter(|o| wanted(&format!("{o:?}"))).collect();
        let first = dice.below(1000);
        for n in first..first + places {
            // A place that this edit does not fit is not counted, and another one is tried
            for _ in 0..8 {
                let count = out.edits;
                match what {
                    What::Borders => border_edit(&w, vcx, &mut dice, &mut out, &name, borders[n % borders.len()]),
                    What::Tables => table_edit(&w, vcx, &mut dice, &mut out, &name, table_ops[n % table_ops.len()]),
                    What::Text => {
                        let cells: Vec<Target> = w.read_with(vcx, |this, _| {
                            this.doc.tables().enumerate().filter(|(_, t)| t.external.is_none()).flat_map(|(ti, t)| {
                                t.rows.iter().enumerate().flat_map(move |(r, row)| row.iter().enumerate().filter(|(_, c)| c.v_merge != VMerge::Continue).map(move |(c, _)| Target::Cell { table: ti, row: r, col: c }))
                            }).collect()
                        });
                        let t = if !cells.is_empty() && dice.below(3) == 0 { cells[dice.below(cells.len())] } else { Target::Body };
                        one_edit(&w, vcx, &mut dice, &mut out, &name, ops[n % ops.len()], t);
                    }
                }
                if out.edits > count {
                    break;
                }
            }
        }
        eprintln!("{name}: {:.1}s", start.elapsed().as_secs_f32());
        // After every document: a run that is stopped leaves what it found
        if let Ok(f) = std::env::var("OFFICEWORK_TYPING_OUT") {
            std::fs::write(f, format!("{}\tedits\n{}", out.edits, out.report())).unwrap();
        }
    }
    let report = out.report();
    assert!(report.is_empty(), "{} edits\n{report}", out.edits);
}

#[gpui::test]
fn typing_in_long_documents(cx: &mut gpui::TestAppContext) {
    run_docs(cx, What::Text);
}

#[gpui::test]
fn tables_in_long_documents(cx: &mut gpui::TestAppContext) {
    run_docs(cx, What::Tables);
}

#[gpui::test]
fn borders_in_long_documents(cx: &mut gpui::TestAppContext) {
    run_docs(cx, What::Borders);
}

// ---- footnotes and endnotes -----------------------------------------------------------------

const NOTE_OPS: [&str; 15] = ["type", "ime", "enter", "enter twice", "backspace", "delete", "replace", "bold", "centre", "line break", "word back", "cut paste", "paste lines", "keys about", "new note"];

/// The parts of a package, by their names
fn parts_of(b: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(b)).unwrap();
    (0..z.len())
        .map(|i| {
            let mut f = z.by_index(i).unwrap();
            let mut v = Vec::new();
            std::io::Read::read_to_end(&mut f, &mut v).unwrap();
            (f.name().to_string(), v)
        })
        .collect()
}

/// The notes of a part, each with its id
fn note_elements(x: &str) -> BTreeMap<String, String> {
    x.split("<w:footnote ").flat_map(|x| x.split("<w:endnote ")).skip(1)
        .map(|n| (n.split("w:id=\"").nth(1).and_then(|s| s.split('"').next()).unwrap_or("").to_string(), n.split("</w:footnotes>").next().unwrap().split("</w:endnotes>").next().unwrap().to_string()))
        .collect()
}

/// One edit of a note where the page shows it: a press puts the caret at the letter, the text is
/// the one that was typed, the body and the other notes stay, the saved file differs in that note
/// alone, and Undo gives it all back
fn note_edit(w: &W, cx: Cx, dice: &mut Dice, out: &mut Faults, name: &str, op: &'static str, save: bool) {
    let before = doc(w, cx);
    let is_new = op == "new note" || before.footnotes.is_empty();
    let op = if is_new { ["type", "ime", "enter", "line break", "paste lines"][dice.below(5)] } else { op };
    if is_new {
        let n = dice.next() as usize;
        w.update(cx, |this, cx| {
            this.hf_edit = None;
            this.switch_target(Target::Body);
            let t = this.ed.text().to_string();
            let at = (0..=n % (t.len() + 1)).rev().find(|i| t.is_char_boundary(*i)).unwrap();
            this.ed.move_to(at, false);
            this.run_cmd("footnote", cx);
            cx.notify();
        });
        let made = doc(w, cx);
        if made.footnotes.len() == before.footnotes.len() {
            return; // (a place that takes no note says so)
        }
        if all_text(&made.blocks) != all_text(&before.blocks) {
            out.add(format!("{op}\tnew\tthe mark changed the text of the body"), name.to_string());
        }
    }
    let made = doc(w, cx);
    let i = if is_new { made.footnotes.len() - 1 } else { dice.below(made.footnotes.len()) };
    let was = made.footnotes[i].clone();
    let spot = format!("{}{}", if is_new { "new " } else { "" }, if was.endnote { "endnote" } else { "footnote" });
    let k = dice.below(was.paragraphs.len().max(1));
    let Some(p) = was.paragraphs.get(k) else { return };
    if p.runs.iter().any(|r| r.fmt.sdt.is_some() || r.fmt.field.is_some() || r.fmt.rev.is_some()) {
        return;
    }
    let full = typeset::paras_text(&was.paragraphs);
    let t = text(p);
    let base: usize = was.paragraphs[..k].iter().map(|p| text(p).len() + 1).sum();
    let count = t.chars().count();
    let c = match dice.below(4) { 0 => 0, 1 => count, _ => dice.below(count + 1) };
    let m = dice.below(count + 1);
    let ranged = matches!(op, "replace" | "bold" | "cut paste");
    let (a, b) = if ranged { (c.min(m), c.max(m)) } else { (c, c) };
    if a == b && ranged {
        return;
    }
    let (a, b) = (base + char_at(&t, a), base + char_at(&t, b));
    let mut fault = |what: String| out.add(format!("{op}\t{spot}\t{what}"), format!("{name} note {i} para {k} {a}..{b}"));
    // The press, at the left edge of the letter (the end of a line for the last one)
    let hit = w.update(cx, |this, cx| {
        let (page, lines) = this.note_lines(i)?;
        let l = lines.iter().rfind(|l| l.byte0 <= a)?;
        let (x, y) = (l.x_at(a - l.byte0), this.page_top(page) + l.y_mm - 1.0);
        this.scroll_mm = (y - 60.0).max(0.0);
        let pb = this.page_box();
        this.click_at(pb.px_x(x + this.left_at(y) + 0.05), pb.px_y(y), false);
        cx.notify();
        // (a drawing that lies over the note is picked first, and a text box takes the caret)
        if this.draw_sel.take().is_some() || this.shape_text.is_some() {
            this.shape_text_end();
            this.shape_sel = None;
            return None;
        }
        Some((this.note_here(), this.hf_ed.cursor()))
    });
    match hit {
        // (a note whose mark stands in a table or a box is not printed)
        None => {
            w.update(cx, |this, _| this.set_doc(before.clone()));
            return;
        }
        Some((Some(n), at)) if n == i => {
            // (a letter with no width, or the end of a line that wraps, can be the one beside it)
            let near = full[at.min(a)..at.max(a)].chars().count();
            if near > 1 {
                fault("a press puts the caret at another letter".into());
            }
        }
        Some(_) => {
            fault("a press does not open the note".into());
            w.update(cx, |this, _| this.set_doc(before.clone()));
            return;
        }
    }
    w.update(cx, |this, cx| {
        this.hf_ed.move_to(a, false);
        this.hf_ed.move_to(b, true);
        if op == "paste lines" {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("one\ntwo".into()));
        }
        cx.notify();
    });
    out_keys(w, cx, dice, op, i, &made, &full);
    let after = doc(w, cx);
    out.edits += 1;
    let mut fault = |what: String| out.add(format!("{op}\t{spot}\t{what}"), format!("{name} note {i} para {k} {a}..{b}"));
    let now = after.footnotes[i].clone();
    let got = typeset::paras_text(&now.paragraphs);
    let shown = w.update(cx, |this, _| (this.note_here(), this.hf_ed.text().to_string()));
    if shown != (Some(i), got.clone()) {
        fault("the text on the screen is not the text of the document".into());
    }
    let want = match op {
        "type" | "replace" => Some(format!("{}ok{}", &full[..a], &full[b..])),
        "ime" => Some(format!("{}庭の花{}", &full[..a], &full[b..])),
        "enter" | "line break" => Some(format!("{}\nok{}", &full[..a], &full[b..])),
        "enter twice" => Some(format!("{}\n\nok{}", &full[..a], &full[b..])),
        "paste lines" => Some(format!("{}one\ntwo{}", &full[..a], &full[b..])),
        "bold" | "centre" | "cut paste" => Some(full.clone()),
        "backspace" => Some(format!("{}{}", full[..a].char_indices().next_back().map_or("", |(i, _)| &full[..i]), &full[a..])),
        "delete" => Some(format!("{}{}", &full[..a], full[a..].char_indices().nth(1).map_or("", |(i, _)| &full[a + i..]))),
        "keys about" => (got.replacen("ok", "", 1) == full || got.matches("ok").count() == full.matches("ok").count() + 1).then(|| got.clone()).or(Some(full.clone())),
        _ => None,
    };
    // (Backspace at the start of an indented paragraph takes the indent)
    let indented = p.list != ListKind::None || p.indent > 0 || p.left_twips != 0 || p.first_line_twips != 0 || p.style_id.is_some();
    if want.as_ref().is_some_and(|x| *x != got) && !(indented && a == base && op == "backspace") {
        fault("another text".into());
        if std::env::var("OFFICEWORK_TYPING_ONLY").is_ok() {
            w.update(cx, |this, _| eprintln!("NOTE {name} {op}: WANT {want:?} NOW {got:?} edit {:?} {:?} hf {:?} target {:?} draw {:?} text {:?} body {:?} status {:?}", this.hf_edit, this.note_slot, this.hf_ed.text(), this.target, this.draw_sel, this.shape_text, all_text(&after.blocks) == all_text(&made.blocks), this.status));
        }
    }
    let rest = |d: &typeset::Document| {
        let mut d = d.clone();
        d.footnotes[i] = Default::default();
        d
    };
    if rest(&after) != rest(&made) {
        fault("something outside the note changed".into());
    }
    // It is drawn, and the caret stands on the page of the note
    let drawn = w.update(cx, |this, _| this.note_lines(i).map(|(p, l)| (p == this.hf_page, l.iter().flat_map(|l| l.body_cells().iter().map(|c| c.ch)).filter(|c| !c.is_whitespace()).collect::<String>())));
    let plain: String = now.paragraphs.iter().flat_map(|p| p.runs.iter()).flat_map(|r| r.text.chars()).filter(|c| !c.is_whitespace()).collect();
    match drawn {
        Some((page, l)) => {
            if !page {
                fault("the caret is on another page than the note".into());
            }
            if l != plain {
                fault("the page shows another text".into());
            }
        }
        None => fault("the note is gone from the page".into()),
    }
    let file = std::env::var("OFFICEWORK_TYPING_DOCS").ok().and_then(|d| std::fs::read(std::path::Path::new(&d).join(name)).ok());
    if save {
        let written = |d: &typeset::Document| {
            let mut buf = std::io::Cursor::new(Vec::new());
            ooxml::write_with(d, file.as_ref().map(std::io::Cursor::new), &mut buf).map(|_| buf.into_inner())
        };
        match (written(&made), written(&after)) {
            (Ok(x), Ok(y)) => {
                if let Ok(d) = std::env::var("OFFICEWORK_TYPING_SAVED") {
                    std::fs::write(std::path::Path::new(&d).join(name), &y).unwrap();
                }
                let (x, y) = (parts_of(&x), parts_of(&y));
                let part = if was.endnote { "word/endnotes.xml" } else { "word/footnotes.xml" };
                for n in x.keys().chain(y.keys()).filter(|n| x.get(*n) != y.get(*n)) {
                    if n != part && !n.ends_with("notes.xml.rels") {
                        fault(format!("saved: {n} changed too"));
                    }
                }
                let of = |p: &BTreeMap<String, Vec<u8>>| note_elements(&String::from_utf8_lossy(p.get(part).map_or(&[][..], |v| v)));
                let (nx, ny) = (of(&x), of(&y));
                if nx.keys().ne(ny.keys()) {
                    fault("saved: other notes".into());
                }
                if nx.iter().filter(|(k, v)| ny.get(*k) != Some(*v)).count() > 1 {
                    fault("saved: another note changed".into());
                }
                let refs = |m: &BTreeMap<String, String>| m.values().map(|v| v.matches("<w:footnoteRef").count() + v.matches("<w:endnoteRef").count()).collect::<Vec<_>>();
                if refs(&nx) != refs(&ny) {
                    fault("saved: the number at the head of a note".into());
                }
            }
            (_, Err(e)) => fault(format!("it cannot be saved: {e}")),
            _ => {}
        }
        if let Ok(y) = written(&after) {
            match ooxml::read(std::io::Cursor::new(&y)) {
                Err(e) => fault(format!("the saved file cannot be opened: {e}")),
                Ok((back, _)) => {
                    let look = |n: &typeset::Footnote| n.paragraphs.iter().map(|p| (p.align, p.list, p.style_id.clone(), letters(p).iter().map(|(c, r)| (*c, r.fmt.bold, r.fmt.link.clone(), r.size_pt)).collect::<Vec<_>>())).collect::<Vec<_>>();
                    // (a note of an adoc gets a number for its id in the docx)
                    let nth = after.footnotes.iter().filter(|n| n.endnote == was.endnote).position(|n| n.id == was.id).unwrap_or(0);
                    let numbered = was.id.parse::<i64>().is_ok();
                    match back.footnotes.iter().filter(|n| n.endnote == was.endnote).enumerate().find(|(k, n)| if numbered { n.id == was.id } else { *k == nth }).map(|(_, n)| n) {
                        None => fault("saved: the note is gone".into()),
                        Some(n) if typeset::paras_text(&n.paragraphs) != got => fault("saved: another text".into()),
                        Some(n) if look(n) != look(&now) => fault("saved: another look".into()),
                        _ => {}
                    }
                }
            }
        }
    }
    let mut steps = 0;
    while steps < 6 && doc(w, cx) != made {
        press(w, cx, "ctrl-z");
        steps += 1;
    }
    if doc(w, cx) != made {
        fault("Undo does not give the document back".into());
    } else {
        for _ in 0..steps {
            press(w, cx, "ctrl-y");
        }
        if doc(w, cx) != after {
            fault("Redo does not give the edit back".into());
        }
    }
    w.update(cx, |this, _| this.set_doc(before.clone()));
}

/// The keys of an edit of a note
fn out_keys(w: &W, cx: Cx, dice: &mut Dice, op: &str, i: usize, made: &typeset::Document, full: &str) {
    let keys = match op {
        "type" | "replace" => "'ok'",
        "ime" => "«庭の花»",
        "enter" => "enter 'ok'",
        "enter twice" => "enter enter 'ok'",
        "backspace" => "backspace",
        "delete" => "delete",
        "bold" => "ctrl-b",
        "centre" => "ctrl-e",
        "line break" => "shift-enter 'ok'",
        "word back" => "ctrl-backspace",
        "cut paste" => "ctrl-x ctrl-v",
        "paste lines" => "ctrl-v",
        _ => "",
    };
    if op == "keys about" {
        let go = ["up", "down", "left", "right", "home", "end", "ctrl-home", "ctrl-end", "ctrl-left", "ctrl-right", "pageup", "pagedown"];
        for _ in 0..9 {
            press(w, cx, go[dice.below(go.len())]);
        }
        let at = w.update(cx, |this, _| (this.note_here(), this.hf_ed.selection().is_empty(), this.hf_ed.cursor()));
        assert!(doc(w, cx) == *made, "moving the caret changed the document");
        assert!(at.0 == Some(i) && at.1 && at.2 <= full.len(), "the caret left the note: {at:?}");
        press(w, cx, "'ok'");
        return;
    }
    press(w, cx, keys);
}

/// The notes of long documents, and new ones at places taken at random
#[gpui::test]
fn notes_in_long_documents(cx: &mut gpui::TestAppContext) {
    let places: usize = std::env::var("OFFICEWORK_TYPING_PLACES").ok().and_then(|s| s.parse().ok()).unwrap_or(24);
    let only = std::env::var("OFFICEWORK_TYPING_ONLY").ok();
    let ops: Vec<_> = NOTE_OPS.into_iter().filter(|o| only.as_ref().is_none_or(|l| l.split(',').any(|x| x == *o))).collect();
    let (w, vcx) = open(cx);
    let mut out = Faults::default();
    for (i, (name, d)) in docs().into_iter().enumerate() {
        let start = std::time::Instant::now();
        let mut dice = Dice(seed() ^ ((i as u64 + 1) << 22));
        show(&w, vcx, &d);
        for n in 0..places {
            let op = ops[dice.below(ops.len())];
            note_edit(&w, vcx, &mut dice, &mut out, &name, op, n % 3 == 0);
        }
        eprintln!("{name}: {:.1}s", start.elapsed().as_secs_f32());
        if let Ok(f) = std::env::var("OFFICEWORK_TYPING_OUT") {
            std::fs::write(f, format!("{}\tedits\n{}", out.edits, out.report())).unwrap();
        }
    }
    let report = out.report();
    assert!(report.is_empty(), "{} edits\n{report}", out.edits);
}
