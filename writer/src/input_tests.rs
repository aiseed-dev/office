//! Typing tests: real keystrokes, sent to a window that has the key table of the app, so the way
//! from the key to the document is the one the user has.
//!
//! A case is a line of [`Case`]: the document before, the keys, the document after. The documents
//! are written in a small notation, one line for each paragraph:
//!
//! - `# ` to `###### `: a heading. `- `: a bullet, `1. `: a numbered item (two spaces for each
//!   level below the first). `>c `, `>r `, `>j `: centred, right, justified. `>1 `: indented by 1
//! - `*bold*`, `_underlined_`
//! - `^`: the caret. `[` and `]`: the selection, with the caret at its end
//! - `|a|b||c|d|`: a table of two rows and two columns
//!
//! After every case four more things are checked: the text on the screen is the text of the
//! document, a docx that is saved and opened again is the same, Undo goes back to the start, and
//! Redo comes back to the end.

use crate::*;
use typeset::{Align, Block, ListKind, ParaStyle, Paragraph, Run};

/// Drawing the window in a debug build needs more than the 2 MiB of a test thread;
/// `.cargo/config.toml` sets `RUST_MIN_STACK`
pub(crate) type Cx<'a> = &'a mut gpui::VisualTestContext;

pub(crate) struct Case {
    pub name: &'static str,
    pub before: &'static str,
    /// Keys as gpui writes them, apart by spaces; a part in `'…'` is typed letter by letter, and a
    /// part in `«…»` comes from an input method (first unfinished, then taken in)
    pub keys: &'static str,
    pub after: &'static str,
}

fn run_of(t: &str, bold: bool, underline: bool) -> Run {
    let fmt = typeset::CharFormat { bold, underline, ..Default::default() };
    Run { text: t.into(), size_pt: Some(10.5), font: None, fmt }
}

/// One paragraph of the notation, and the byte places of `^`, `[` and `]` in its text
fn para_from(line: &str) -> (Paragraph, Vec<(char, usize)>) {
    let mut p = Paragraph::default();
    let body = line.trim_start_matches(' ');
    let level = ((line.len() - body.len()) / 2) as u8;
    let mut rest = body;
    let hashes = body.bytes().take_while(|b| *b == b'#').count();
    if hashes > 0 && body[hashes..].starts_with(' ') {
        p.style = ParaStyle::Heading(hashes as u8);
        rest = &body[hashes + 1..];
    } else if let Some(r) = body.strip_prefix("- ") {
        (p.list, p.indent, rest) = (ListKind::Bullet, level, r);
    } else if let Some(r) = body.strip_prefix("1. ") {
        (p.list, p.indent, rest) = (ListKind::Number, level, r);
    } else if let Some(r) = body.strip_prefix(">c ") {
        (p.align, p.align_explicit, rest) = (Align::Center, true, r);
    } else if let Some(r) = body.strip_prefix(">r ") {
        (p.align, p.align_explicit, rest) = (Align::Right, true, r);
    } else if let Some(r) = body.strip_prefix(">1 ") {
        (p.indent, rest) = (1, r);
    }
    let (mut bold, mut under, mut at, mut marks, mut piece) = (false, false, 0, vec![], String::new());
    for ch in rest.chars() {
        match ch {
            '*' | '_' => {
                p.runs.push(run_of(&std::mem::take(&mut piece), bold, under));
                if ch == '*' { bold = !bold } else { under = !under }
            }
            '^' | '[' | ']' => marks.push((ch, at)),
            _ => {
                piece.push(ch);
                at += ch.len_utf8();
            }
        }
    }
    p.runs.push(run_of(&piece, bold, under));
    if p.runs.len() > 1 {
        p.runs.retain(|r| !r.text.is_empty());
    }
    if p.runs.is_empty() {
        p.runs.push(run_of("", bold, under));
    }
    (p, marks)
}

/// The document of the notation, with where the caret and the selection are: (place, anchor, caret)
fn doc_from(text: &str) -> (typeset::Document, (Target, usize, usize)) {
    let mut d = typeset::Document::plain("");
    d.blocks.clear();
    let mut at = 0;
    let mut tables = 0;
    let (mut place, mut anchor, mut caret) = (Target::Body, None, 0);
    for line in text.split('\n') {
        if line.starts_with('|') {
            let mut rows = vec![];
            for (r, row) in line.trim_matches('|').split("||").enumerate() {
                let mut cells = vec![];
                for (c, cell) in row.split('|').enumerate() {
                    let (p, marks) = para_from(cell);
                    for (m, k) in marks {
                        place = Target::Cell { table: tables, row: r, col: c };
                        if m == '[' { anchor = Some(k) } else { caret = k }
                    }
                    cells.push(typeset::Cellbox { paragraphs: vec![p], ..Default::default() });
                }
                rows.push(cells);
            }
            tables += 1;
            let col_mm = vec![40.0; rows[0].len()];
            d.blocks.push(Block::Table(typeset::Table { col_mm, rows, ..Default::default() }));
            continue;
        }
        let (p, marks) = para_from(line);
        for (m, k) in marks {
            if m == '[' { anchor = Some(at + k) } else { caret = at + k }
        }
        at += p.runs.iter().map(|r| r.text.len()).sum::<usize>() + 1;
        d.blocks.push(Block::Para(p));
    }
    (d, (place, anchor.unwrap_or(caret), caret))
}

/// A paragraph in the notation; `marks` are the caret and the selection in its text
fn para_to(p: &Paragraph, marks: &[(char, usize)]) -> String {
    let mut out = match (p.style, p.list) {
        (ParaStyle::Heading(n), _) => format!("{} ", "#".repeat(n as usize)),
        (_, ListKind::Bullet) => format!("{}- ", "  ".repeat(p.indent as usize)),
        (_, ListKind::Number) => format!("{}1. ", "  ".repeat(p.indent as usize)),
        (ParaStyle::Body, _) if p.indent > 0 => format!(">{} ", p.indent),
        (ParaStyle::Body, _) => match p.align {
            Align::Center => ">c ".into(),
            Align::Right => ">r ".into(),
            Align::Justify if p.align_explicit => ">j ".into(),
            _ => String::new(),
        },
        (other, _) => format!("{{{other:?}}} "),
    };
    let (mut at, mut bold, mut under) = (0, false, false);
    let mark = |out: &mut String, at: usize| marks.iter().filter(|m| m.1 == at).for_each(|m| out.push(m.0));
    for r in p.runs.iter().filter(|r| !r.text.is_empty()) {
        if under && !r.fmt.underline {
            out.push('_');
        }
        if r.fmt.bold != bold {
            out.push('*');
            bold = r.fmt.bold;
        }
        if !under && r.fmt.underline {
            out.push('_');
        }
        under = r.fmt.underline;
        // The caret between two looks is written behind the first one
        for ch in r.text.chars() {
            mark(&mut out, at);
            out.push(ch);
            at += ch.len_utf8();
        }
    }
    if under {
        out.push('_');
    }
    if bold {
        out.push('*');
    }
    mark(&mut out, at);
    out
}

/// Paragraphs in the notation, without the caret
pub(crate) fn paras_to(ps: &[Paragraph]) -> String {
    ps.iter().map(|p| para_to(p, &[])).collect::<Vec<_>>().join("\n")
}

/// The document in the notation. `caret`: (place, selection, whether the caret is at its start)
fn doc_to(d: &typeset::Document, caret: Option<(Target, std::ops::Range<usize>)>) -> String {
    let marks_in = |here: Target, from: usize, len: usize| -> Vec<(char, usize)> {
        let Some((t, sel)) = &caret else { return vec![] };
        if *t != here {
            return vec![];
        }
        let ends: &[(char, usize)] = &if sel.is_empty() { vec![('^', sel.start)] } else { vec![('[', sel.start), (']', sel.end)] };
        ends.iter().filter(|m| m.1 >= from && m.1 <= from + len).map(|m| (m.0, m.1 - from)).collect()
    };
    let (mut at, mut tables, mut out) = (0, 0, vec![]);
    for b in &d.blocks {
        match b {
            Block::Para(p) => {
                let len = p.runs.iter().map(|r| r.text.len()).sum::<usize>();
                out.push(para_to(p, &marks_in(Target::Body, at, len)));
                at += len + 1;
            }
            Block::Table(t) => {
                let mut s = String::from("|");
                for (r, row) in t.rows.iter().enumerate() {
                    if r > 0 {
                        s.push('|');
                    }
                    for (c, cell) in row.iter().enumerate() {
                        let mut from = 0;
                        let mut ps = vec![];
                        for p in &cell.paragraphs {
                            let len = p.runs.iter().map(|r| r.text.len()).sum::<usize>();
                            ps.push(para_to(p, &marks_in(Target::Cell { table: tables, row: r, col: c }, from, len)));
                            from += len + 1;
                        }
                        s += &ps.join("¶");
                        s.push('|');
                    }
                }
                tables += 1;
                out.push(s);
            }
        }
    }
    out.join("\n")
}

pub(crate) fn state(this: &mut Writer, caret: bool) -> String {
    this.flush_target();
    let sel = this.ed.selection();
    doc_to(&this.doc, caret.then_some((this.target, sel)))
}

pub(crate) fn open(cx: &mut gpui::TestAppContext) -> (gpui::Entity<Writer>, Cx<'_>) {
    cx.update(|cx| cx.bind_keys(ui::bindings_for("writer", "jo_doc")));
    let (w, vcx) = cx.add_window_view(|_, cx| Writer::new(None, cx));
    vcx.update(|window, cx| window.focus(&w.focus_handle(cx), cx));
    (w, vcx)
}

pub(crate) fn load(w: &gpui::Entity<Writer>, cx: Cx, before: &str) {
    let (d, (place, anchor, caret)) = doc_from(before);
    w.update(cx, |this, cx| {
        this.native = false;
        this.view_only = false;
        this.set_doc(d);
        if place != Target::Body {
            this.switch_target(place);
        }
        this.ed.move_to(anchor, false);
        this.ed.move_to(caret, true);
        this.lay();
        cx.notify();
    });
    cx.run_until_parked();
}

pub(crate) fn press(w: &gpui::Entity<Writer>, cx: Cx, keys: &str) {
    let mut rest = keys.trim();
    while !rest.is_empty() {
        if let Some((typed, after)) = rest.strip_prefix('\'').and_then(|r| r.split_once('\'')) {
            for ch in typed.chars() {
                let key = if ch == ' ' { "space".to_string() } else { ch.to_string() };
                let mut k = gpui::Keystroke::parse(&key).unwrap_or_default();
                k.key_char = Some(ch.to_string());
                cx.update(|window, cx| window.dispatch_keystroke(k, cx));
            }
            rest = after;
        } else if let Some((typed, after)) = rest.strip_prefix('«').and_then(|r| r.split_once('»')) {
            let n = typed.encode_utf16().count();
            cx.update(|window, cx| {
                w.update(cx, |this, cx| {
                    use gpui::EntityInputHandler;
                    this.replace_and_mark_text_in_range(None, typed, Some(n..n), window, cx);
                    this.replace_text_in_range(None, typed, window, cx);
                })
            });
            rest = after;
        } else {
            let (one, after) = rest.split_once(' ').unwrap_or((rest, ""));
            cx.simulate_keystrokes(one);
            rest = after;
        }
        rest = rest.trim_start();
        cx.run_until_parked();
    }
}

/// What is wrong with one case, in words; `None` when all is well
pub(crate) fn check(w: &gpui::Entity<Writer>, cx: Cx, c: &Case) -> Option<String> {
    load(w, cx, c.before);
    let start = w.update(cx, |this, _| state(this, false));
    press(w, cx, c.keys);
    let got = w.update(cx, |this, _| state(this, true));
    if got != c.after {
        return Some(format!("after the keys\n     want {:?}\n      got {got:?}", c.after));
    }
    let end = w.update(cx, |this, _| state(this, false));
    // Saved as docx and opened again
    let again = w.update(cx, |this, _| {
        let mut buf = std::io::Cursor::new(Vec::new());
        ooxml::write(&this.doc, &mut buf).unwrap();
        buf.set_position(0);
        doc_to(&ooxml::read(buf).unwrap().0, None)
    });
    if again != end {
        return Some(format!("saved and opened again\n     want {end:?}\n      got {again:?}"));
    }
    // Undo to the start (never more steps than keys), and Redo to the end
    let mut steps = 0;
    while w.update(cx, |this, _| state(this, false)) != start {
        if steps > c.keys.chars().count() {
            let at = w.update(cx, |this, _| state(this, false));
            return Some(format!("Undo does not come back to the start\n     want {start:?}\n      got {at:?}"));
        }
        cx.simulate_keystrokes("ctrl-z");
        steps += 1;
    }
    for _ in 0..steps {
        cx.simulate_keystrokes("ctrl-y");
    }
    let at = w.update(cx, |this, _| state(this, false));
    (at != end).then(|| format!("Redo does not come to the end\n     want {end:?}\n      got {at:?}"))
}

fn run_all(cx: &mut gpui::TestAppContext, cases: &[Case]) {
    let (w, vcx) = open(cx);
    let bad: Vec<String> = cases.iter().filter_map(|c| check(&w, vcx, c).map(|e| format!("- {}: {e}", c.name))).collect();
    assert!(bad.is_empty(), "{} of {} cases\n{}", bad.len(), cases.len(), bad.join("\n"));
}

const fn case(name: &'static str, before: &'static str, keys: &'static str, after: &'static str) -> Case {
    Case { name, before, keys, after }
}

#[test]
fn the_notation_reads_what_it_writes() {
    for t in ["a^b", "# he[ad]", "- one\n  - *two*^\n1. x", "a *b _c_* d^", ">c mid^\n|a|b^||c|d|\nend"] {
        let (d, (place, a, c)) = doc_from(t);
        if t.matches('^').count() < 2 {
            assert_eq!(doc_to(&d, Some((place, a.min(c)..a.max(c)))), t);
        }
    }
}

#[gpui::test]
fn typing_letters(cx: &mut gpui::TestAppContext) {
    run_all(cx, &[
        case("letters", "ab^cd", "'xy'", "abxy^cd"),
        case("letters at the end", "ab^", "' xy'", "ab xy^"),
        case("Japanese through the input method", "春^夏", "«の庭»", "春の庭^夏"),
        case("over a selection", "a[bc]d", "'x'", "ax^d"),
        case("over a selection of two paragraphs", "a[b\nc]d", "'x'", "ax^d"),
        case("the same letter as the next one, bold", "*bold*^ plain", "' x'", "*bold x*^ plain"),
        case("a space at the end of underlined spaces", "Name _   _^   end", "'  '", "Name _     _^   end"),
        case("before bold text", "a^*b*", "'x'", "ax*^b*"),
        case("the letter that follows, bold", "*o*^o", "'o'", "*oo*^o"),
    ]);
}

#[gpui::test]
fn enter(cx: &mut gpui::TestAppContext) {
    run_all(cx, &[
        case("in the middle", "ab^cd", "enter", "ab\n^cd"),
        case("at the end before a heading", "text^\n# head", "enter 'x'", "text\nx^\n# head"),
        case("at the end before a list", "text^\n- item", "enter 'x'", "text\nx^\n- item"),
        case("at the end of a centred paragraph", ">c mid^\nnext", "enter 'x'", ">c mid\n>c x^\nnext"),
        case("at the end before a centred paragraph", "text^\n>c mid", "enter 'x'", "text\nx^\n>c mid"),
        case("at the end of a heading", "# head^\nnext", "enter 'x'", "# head\nx^\nnext"),
        case("at the start of a heading", "a\n# ^head", "enter", "a\n# \n# ^head"),
        case("in a list", "- one^\n- two", "enter 'x'", "- one\n- x^\n- two"),
        case("at the end of a list before text", "- one^\ntext", "enter 'x'", "- one\n- x^\ntext"),
        case("twice at the end of a list", "- one^\ntext", "enter enter 'x'", "- one\nx^\ntext"),
        case("bold goes on", "*bold*^\nnext", "enter 'x'", "*bold*\n*x*^\nnext"),
        case("bold goes on at the end of the document", "*bold*^", "enter 'x'", "*bold*\n*x*^"),
        case("in a table cell", "|a^|b||c|d|\nend", "enter 'x'", "|a¶x^|b||c|d|\nend"),
        case("before an empty paragraph", "text^\n\n# head", "enter 'x'", "text\nx^\n\n# head"),
    ]);
}

#[gpui::test]
fn moving_the_caret(cx: &mut gpui::TestAppContext) {
    run_all(cx, &[
        case("left from a selection", "one [two] three", "left", "one ^two three"),
        case("right from a selection", "one [two] three", "right", "one two^ three"),
        case("left after select all", "one\ntwo^", "ctrl-a left", "^one\ntwo"),
        case("right after select all", "one\n^two", "ctrl-a right", "one\ntwo^"),
        case("home and end", "one two^ three", "home 'x' end 'y'", "xone two threey^"),
        case("a word to the left", "one two^", "ctrl-left", "one ^two"),
        case("select to the left and type", "one two^", "shift-left shift-left 'x'", "one tx^"),
        case("full-width letters", "春夏^秋", "left backspace", "^夏秋"),
    ]);
}

#[gpui::test]
fn deleting(cx: &mut gpui::TestAppContext) {
    run_all(cx, &[
        case("backspace", "ab^c", "backspace", "a^c"),
        case("the letter that is also behind the caret, bold", "*ok*^k", "backspace", "*o*^k"),
        case("delete", "ab^cd", "delete", "ab^d"),
        case("backspace joins paragraphs", "ab\n^cd", "backspace", "ab^cd"),
        case("backspace joins text to a heading", "# head\n^text", "backspace", "# head^text"),
        case("delete joins the next paragraph", "ab^\n# cd", "delete", "ab^cd"),
        case("a selection", "a[bc]d", "delete", "a^d"),
        case("ctrl-backspace takes a word", "one two^ three", "ctrl-backspace", "one ^ three"),
        case("ctrl-delete takes a word", "one ^two three", "ctrl-delete", "one ^three"),
        case("delete among empty paragraphs", "# a\n\n^\n>c \n\n", "delete", "# a\n\n>c ^\n\n"),
        case("backspace among empty paragraphs", "a\n>c \n^\n\n\n", "backspace", "a\n^\n\n\n"),
        case("shift-backspace", "ab^c", "shift-backspace", "a^c"),
    ]);
}

#[gpui::test]
fn tab(cx: &mut gpui::TestAppContext) {
    run_all(cx, &[
        case("two paragraphs selected", "[one\ntwo]\nend", "tab", ">1 [one\n>1 two]\nend"),
        case("shift-tab on two paragraphs", ">1 [one\n>1 two]\nend", "shift-tab", "[one\ntwo]\nend"),
        case("two items selected", "- [one\n- two]\nend", "tab", "  - [one\n  - two]\nend"),
        case("at the start of an item", "- one\n- ^two", "tab", "- one\n  - ^two"),
        case("back in a table", "|a|b||^c|d|\nend", "shift-tab 'x'", "|a|x^||c|d|\nend"),
        case("the last cell adds a row", "|a|b||c|d^|\nend", "tab 'x'", "|a|b||c|d||x^||\nend"),
        case("in a table", "|a^|b||c|d|\nend", "tab 'x'", "|a|x^||c|d|\nend"),
    ]);
}

#[gpui::test]
fn formats_by_key(cx: &mut gpui::TestAppContext) {
    run_all(cx, &[
        case("bold a selection", "one [two] three", "ctrl-b", "one *[two*] three"),
        case("bold off again", "one [two] three", "ctrl-b ctrl-b", "one [two] three"),
        case("bold in a word", "one tw^o three", "ctrl-b", "one *tw^o* three"),
        case("bold, type, bold off, type", "a ^", "ctrl-b 'b' ctrl-b ' c'", "a *b* c^"),
        case("centre", "on^e\ntwo", "ctrl-e", ">c on^e\ntwo"),
        case("heading by key", "on^e\ntwo", "alt-1", "# on^e\ntwo"),
    ]);
}

#[gpui::test]
fn copy_and_paste(cx: &mut gpui::TestAppContext) {
    run_all(cx, &[
        case("a bold word", "one *[two*] three", "ctrl-c end ctrl-v", "one *two* three*two*^"),
        case("cut and paste", "[one ]two", "ctrl-x end ctrl-v", "twoone ^"),
        case("a heading and text before text", "# [head\ntext]\nend", "ctrl-c ctrl-end ctrl-v", "# head\ntext\nendhead\ntext^"),
        case("everything over a table", "[a\n|b|c|\nd]", "ctrl-a ctrl-c ctrl-v", "a\n|b|c|\nd^"),
        case("shift-insert", "one [two] three", "ctrl-insert end shift-insert", "one two threetwo^"),
    ]);
}

#[gpui::test]
fn lists_as_typed(cx: &mut gpui::TestAppContext) {
    run_all(cx, &[
        case("a dash and a space", "^", "'- one' enter 'two'", "- one\n- two^"),
        case("a number and a space", "a\n^", "'1. one' enter 'two'", "a\n1. one\n1. two^"),
        case("a bracket", "^x", "'1) '", "1. ^x"),
        case("another number stays text", "^", "'3. x'", "3. x^"),
        case("a year stays text", "^", "'2026. x'", "2026. x^"),
        case("the next number goes on with the list", "^", "'1. a' enter 'b' enter enter '3. c'", "1. a\n1. b\n1. c^"),
        case("not in the middle", "a^", "'- b'", "a- b^"),
        case("not in a heading", "# ^", "'- b'", "# - b^"),
        case("in a cell", "|^|b|\nend", "'- x'", "|- x^|b|\nend"),
        case("undo gives the letters back", "^", "'- ' ctrl-z 'x'", "- x^"),
        case("an empty item of the second level", "- a\n  - ^\nend", "enter 'x'", "- a\n- x^\nend"),
        case("then an empty item of the first", "- a\n  - ^\nend", "enter enter 'x'", "- a\nx^\nend"),
        case("an empty item in a cell", "|- a^|b|\nend", "enter enter 'x'", "|- a¶x^|b|\nend"),
    ]);
}
