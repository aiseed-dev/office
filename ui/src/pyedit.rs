//! The editor for a binder's `.py` — **shared by writer and calc**
//! (2026-08-09 発注者「zed と ONLYOFFICE の合体」「.py ファイルなので
//! 両方から使えます」)。
//!
//! The binder (the document's folder) is the same for both, so one editor
//! is enough. ここに置くのは**中身と見せ方**だけで、
//! 「どこから開くか・保存したら何をするか」はアプリ側が決める
//! (calc なら保存でセルの関数が計算し直る)。
//!
//! **編集の芯は `typeset::Editor`**(セル入力・数式バー・writer の本文と
//! 同じ物) — カーソル・選択・undo・IME はそこにある。ここが足すのは
//! **論理行の勘定と見せ方**だけ(行番号・行の上下・Home/End・字下げ・色分け)。
//!
//! zed の `editor` クレートは借りない。あれは 16 万行あって project / lsp /
//! workspace / multi_buffer を引き連れてくる — zed をほぼ丸ごと持ち込むことに
//! なる。借りているのは **GPUI**(zed の描画基盤)で、そこは既に土台。

// `panel` が中で `gpui::prelude::*` を引くので、飾りの trait はここに要らない
use gpui::rgb;
use typeset::Editor;
use std::cell::Cell;
use std::rc::Rc;

/// What the drawing and the mouse share about the code area. The drawing
/// writes it, the mouse handlers and the scroll bars read it; everything is in
/// unscaled pixels except `bounds` (window pixels of the last drawing).
#[derive(Default)]
pub struct Scroll {
    /// Horizontal scroll offset of the text
    pub hx: Cell<f32>,
    /// The widest line (or a measured part of the text) and the room for it
    pub content_w: Cell<f32>,
    pub view_w: Cell<f32>,
    /// x, y, width, height of the code area in window pixels
    pub bounds: Cell<[f32; 4]>,
    /// The next drawing moves `hx` so that the caret is inside
    pub reveal: Cell<bool>,
    /// Whole lines that fit in the area at the last drawing (0 before the first)
    pub rows: Cell<usize>,
    /// What the two scroll bars remember between frames
    pub vbar: Rc<crate::scrollbar::BarState>,
    pub hbar: Rc<crate::scrollbar::BarState>,
}

/// Width of the line number column (unscaled px)
pub const GUTTER: f32 = 40.0;
/// Height of a line (unscaled px)
pub const LINE_H: f32 = 18.0;


/// 編集中の .py。
pub struct PyEdit {
    /// モジュール名(拡張子なし)
    pub name: String,
    /// **どの置き場の .py か**(2026-08-16 に UDF とマクロを分けた)。
    /// funcs = 式から呼ぶ関数 / plugins = 人が押すマクロ。
    /// 開いた所へ書き戻す — 直したら別の置き場に増えた、を起こさない
    pub dir: std::path::PathBuf,
    pub ed: Editor,
    /// 一番上に見えている行(0 起点)
    pub top: usize,
    /// 最後に保存した中身。これと違えば「書きかけ」
    pub saved: String,
    /// How many lines are on the screen (the caret is kept inside them)
    pub view: usize,
    pub sc: Rc<Scroll>,
    /// Lines left over from a smooth wheel (a touch pad sends fractions)
    pub wheel: f32,
    /// The caret and length at the last `settle`
    seen: (usize, usize),
}

/// 画面に出す行数(パネルの高さに合わせた固定。窓の高さは見ていない)
pub const VIEW_LINES: usize = 22;

impl PyEdit {
    /// An editor on `text`, caret at the top (so that the first key does not
    /// replace everything).
    pub fn new(dir: std::path::PathBuf, name: String, text: &str) -> Self {
        PyEdit {
            name,
            dir,
            ed: Editor::new(text),
            top: 0,
            saved: text.to_string(),
            view: VIEW_LINES,
            sc: Rc::new(Scroll::default()),
            wheel: 0.0,
            seen: (0, text.len()),
        }
        .at_top()
    }

    fn at_top(mut self) -> Self {
        self.ed.move_to(0, false);
        self
    }

    /// 本文を行に割る。**空の末尾行も1行と数える**(打てる場所だから)。
    pub fn lines(&self) -> Vec<&str> {
        self.ed.text().split('\n').collect()
    }

    /// キャレットのある行と、その行頭からの桁(バイト)。
    pub fn caret(&self) -> (usize, usize) {
        let cur = self.ed.cursor();
        let head = self.ed.text()[..cur].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let row = self.ed.text()[..cur].matches('\n').count();
        (row, cur - head)
    }

    /// 行の先頭のバイト位置。
    fn line_start(&self, row: usize) -> usize {
        let t = self.ed.text();
        let mut at = 0;
        for _ in 0..row {
            match t[at..].find('\n') {
                Some(i) => at += i + 1,
                None => return t.len(),
            }
        }
        at
    }

    /// 行の長さ(バイト。改行を含まない)。
    fn line_len(&self, row: usize) -> usize {
        let st = self.line_start(row);
        self.ed.text()[st..].find('\n').unwrap_or(self.ed.text().len() - st)
    }

    /// 上下の行へ。**桁はできるだけ保つ**(行が短ければ行末)。
    pub fn move_line(&mut self, down: bool, extend: bool) {
        let (row, col) = self.caret();
        let n = self.lines().len();
        let to = if down {
            if row + 1 >= n {
                return;
            }
            row + 1
        } else {
            if row == 0 {
                return;
            }
            row - 1
        };
        let st = self.line_start(to);
        let len = self.line_len(to);
        // 桁はバイトなので、文字の途中に落ちないよう境界まで下げる
        let mut c = col.min(len);
        while c > 0 && !self.ed.text().is_char_boundary(st + c) {
            c -= 1;
        }
        self.ed.move_to(st + c, extend);
        self.follow();
    }

    pub fn home(&mut self, extend: bool) {
        let (row, _) = self.caret();
        let st = self.line_start(row);
        // 1回目は字の始まり、もう1回で行頭(Zed / VS Code と同じ作法)
        let line = &self.ed.text()[st..st + self.line_len(row)];
        let indent = line.len() - line.trim_start().len();
        let cur = self.ed.cursor();
        let to = if cur == st + indent { st } else { st + indent };
        self.ed.move_to(to, extend);
    }

    pub fn end(&mut self, extend: bool) {
        let (row, _) = self.caret();
        self.ed.move_to(self.line_start(row) + self.line_len(row), extend);
    }

    /// Enter. The new line keeps the indent of the line the caret is on, and
    /// goes 4 deeper when the text before the caret ends with `:` (a trailing
    /// comment is looked past).
    pub fn newline(&mut self) {
        let (row, col) = self.caret();
        let st = self.line_start(row);
        let line = self.ed.text()[st..st + self.line_len(row)].to_string();
        let before = &line[..col.min(line.len())];
        let indent: String = line.chars().take_while(|c| *c == ' ').collect();
        let code: String = colorize(before)
            .into_iter()
            .filter(|(_, t)| *t != Tok::Comment)
            .map(|(s, _)| s)
            .collect();
        let deeper = code.trim_end().ends_with(':');
        let mut ins = String::from("\n");
        // Do not copy more indent than there is text before the caret
        ins.push_str(&indent[..indent.len().min(before.len())]);
        if deeper {
            ins.push_str("    ");
        }
        self.ed.insert(&ins);
        self.follow();
    }

    // ---------- mouse and scrolling ----------

    /// Lines that fit: what the drawing measured, else the estimate.
    pub fn fit(&self, estimate: usize) -> usize {
        match self.sc.rows.get() {
            0 => estimate,
            n => n,
        }
    }

    /// The number of lines.
    fn count(&self) -> usize {
        self.lines().len()
    }

    /// Byte offset of the start of `row` (past the end: the end of the text).
    pub fn row_start(&self, row: usize) -> usize {
        self.line_start(row)
    }

    /// The highest value of `top`.
    pub fn max_top(&self) -> usize {
        self.count().saturating_sub(self.view.max(1))
    }

    /// Put the caret at `off`; `extend` keeps the other end of the selection.
    pub fn place(&mut self, off: usize, extend: bool) {
        self.ed.move_to(off, extend);
        self.follow();
    }

    /// The word around `off` as a range: a run of letters, digits and `_`, or
    /// a run of blanks, or one other character.
    pub fn word_range(&self, off: usize) -> std::ops::Range<usize> {
        let t = self.ed.text();
        let mut off = off.min(t.len());
        while !t.is_char_boundary(off) {
            off -= 1;
        }
        let row = t[..off].matches('\n').count();
        let st = self.line_start(row);
        let line = &t[st..st + self.line_len(row)];
        let at = off - st;
        let class = |c: char| {
            if c.is_alphanumeric() || c == '_' {
                0
            } else if c == ' ' || c == '\t' {
                1
            } else {
                2
            }
        };
        // The character under the caret, or the one before it at the end of the line
        let probe = line[at..].chars().next().or_else(|| line[..at].chars().next_back());
        let Some(pc) = probe else { return off..off };
        let k = class(pc);
        let from = if at < line.len() { at } else { at - pc.len_utf8() };
        let mut a = from;
        while let Some(c) = line[..a].chars().next_back() {
            if class(c) != k || k == 2 {
                break;
            }
            a -= c.len_utf8();
        }
        let mut b = from + pc.len_utf8();
        if k != 2 {
            while let Some(c) = line[b..].chars().next() {
                if class(c) != k {
                    break;
                }
                b += c.len_utf8();
            }
        }
        st + a..st + b
    }

    /// Double click: select the word at `off`.
    pub fn select_word(&mut self, off: usize) {
        let r = self.word_range(off);
        self.ed.move_to(r.start, false);
        self.ed.move_to(r.end, true);
        self.follow();
    }

    /// Triple click: select the whole line with its line break.
    pub fn select_line(&mut self, off: usize) {
        let t = self.ed.text();
        let row = t.bytes().take(off).filter(|b| *b == b'\n').count();
        let st = self.line_start(row);
        let en = (st + self.line_len(row) + 1).min(self.ed.text().len());
        self.ed.move_to(st, false);
        self.ed.move_to(en, true);
        self.follow();
    }

    /// Ctrl+Left / Ctrl+Right: to the start of the next word or the end of the
    /// one before. Line breaks count as blanks.
    pub fn word_move(&mut self, forward: bool, extend: bool) {
        let t = self.ed.text();
        let w = |c: char| c.is_alphanumeric() || c == '_';
        let mut p = self.ed.cursor();
        if forward {
            while let Some(c) = t[p..].chars().next() {
                if !w(c) {
                    break;
                }
                p += c.len_utf8();
            }
            while let Some(c) = t[p..].chars().next() {
                if w(c) {
                    break;
                }
                p += c.len_utf8();
            }
        } else {
            while let Some(c) = t[..p].chars().next_back() {
                if w(c) {
                    break;
                }
                p -= c.len_utf8();
            }
            while let Some(c) = t[..p].chars().next_back() {
                if !w(c) {
                    break;
                }
                p -= c.len_utf8();
            }
        }
        self.ed.move_to(p, extend);
        self.follow();
    }

    /// Ctrl+Home / Ctrl+End.
    pub fn doc_edge(&mut self, end: bool, extend: bool) {
        let to = if end { self.ed.text().len() } else { 0 };
        self.ed.move_to(to, extend);
        self.follow();
    }

    /// PageUp / PageDown: the caret and the top line both move by a page.
    pub fn page(&mut self, down: bool, extend: bool) {
        let n = self.view.max(1);
        let top = if down {
            (self.top + n).min(self.max_top())
        } else {
            self.top.saturating_sub(n)
        };
        for _ in 0..n {
            self.move_line(down, extend);
        }
        // `move_line` stops at the first and the last line; the top moves by a page
        self.top = top;
        self.follow();
    }

    /// Scroll by `lines` (the caret stays where it is). Fractions are kept for
    /// the next call so that a touch pad does not stall.
    pub fn scroll_lines(&mut self, lines: f32) {
        self.wheel += lines;
        let whole = self.wheel.trunc();
        self.wheel -= whole;
        let top = self.top as isize + whole as isize;
        self.top = top.clamp(0, self.max_top() as isize) as usize;
    }

    /// The vertical scroll bar: the first visible line (0 = top).
    pub fn scroll_to(&mut self, top: f32) {
        self.top = (top.round().max(0.0) as usize).min(self.max_top());
    }

    /// The horizontal scroll bar: the sideways offset in unscaled px.
    pub fn scroll_x_to(&mut self, x: f32) {
        let max = (self.sc.content_w.get() - self.sc.view_w.get()).max(0.0);
        self.sc.hx.set(x.clamp(0.0, max));
    }

    /// Sideways wheel, `dx` unscaled px.
    pub fn scroll_x_by(&mut self, dx: f32) {
        let max = (self.sc.content_w.get() - self.sc.view_w.get()).max(0.0);
        self.sc.hx.set((self.sc.hx.get() + dx).clamp(0.0, max));
    }

    /// Follow the caret when it has moved or the text has changed since the
    /// last call (so a wheel scroll away from the caret stays).
    pub fn settle(&mut self) {
        let now = (self.ed.cursor(), self.ed.text().len());
        if now != self.seen {
            self.seen = now;
            self.follow();
        }
    }

    /// Tab and Shift+Tab. With a selection every line it touches is indented
    /// (or dedented) by 4 spaces. Without one, Tab goes to the next multiple of
    /// 4 columns and Shift+Tab dedents the caret's line.
    pub fn indent(&mut self, back: bool) {
        let sel = self.ed.selection();
        if sel.is_empty() && !back {
            let (_, col) = self.caret();
            let line_col = {
                let (row, _) = self.caret();
                let st = self.line_start(row);
                self.ed.text()[st..st + col].chars().count()
            };
            let n = 4 - line_col % 4;
            self.ed.insert(&" ".repeat(n));
            self.follow();
            return;
        }
        let t = self.ed.text();
        let first = t[..sel.start].matches('\n').count();
        let mut last = t[..sel.end].matches('\n').count();
        // A selection that ends at the start of a line does not take that line
        if sel.end > sel.start && sel.end == self.line_start(last) && last > first {
            last -= 1;
        }
        let from = self.line_start(first);
        let to = self.line_start(last) + self.line_len(last);
        let block = self.ed.text()[from..to].to_string();
        let mut shift_first = 0isize;
        let mut shift_all = 0isize;
        let out: Vec<String> = block
            .split('\n')
            .enumerate()
            .map(|(i, l)| {
                if back {
                    let cut = if l.starts_with('\t') {
                        1
                    } else {
                        l.chars().take(4).take_while(|c| *c == ' ').count()
                    };
                    if i == 0 {
                        shift_first = -(cut as isize);
                    }
                    shift_all -= cut as isize;
                    l[cut..].to_string()
                } else if l.is_empty() {
                    l.to_string()
                } else {
                    if i == 0 {
                        shift_first = 4;
                    }
                    shift_all += 4;
                    format!("    {l}")
                }
            })
            .collect();
        let new = out.join("\n");
        let a = self.ed.cursor();
        let had = !sel.is_empty();
        self.ed.move_to(from, false);
        self.ed.move_to(to, true);
        self.ed.insert(&new);
        if had {
            // Keep the same text selected
            let s = (sel.start as isize + shift_first).max(from as isize) as usize;
            let e = (sel.end as isize + shift_all).max(s as isize) as usize;
            self.ed.move_to(s, false);
            self.ed.move_to(e, true);
        } else {
            let at = (a as isize + shift_first).max(from as isize) as usize;
            self.ed.move_to(at.min(self.ed.text().len()), false);
        }
        self.follow();
    }

    /// キャレットが見えるように送る。
    pub fn follow(&mut self) {
        self.sc.reveal.set(true);
        let (row, _) = self.caret();
        if row < self.top {
            self.top = row;
        } else if row >= self.top + self.view.max(1) {
            self.top = row + 1 - self.view.max(1);
        }
    }

    pub fn dirty(&self) -> bool {
        self.ed.text() != self.saved
    }
}

/// 新しい .py の下書き。**関数を1つ置いておく** — 空の画面より、
/// 直せる例がある方が始めやすい。
pub fn skeleton(name: &str) -> String {
    pyrun::entry::template(pyrun::entry::FUNCS, name)
}

// ---------- 色分け ----------

/// 一続きの文字と、その種類。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tok {
    Plain,
    Keyword,
    Str,
    Comment,
    Num,
    /// def / class の直後の名前(**セルから呼べる名前**なので目立たせる)
    DefName,
}

const KEYWORDS: &[&str] = &[
    "def", "class", "return", "if", "elif", "else", "for", "while", "in", "not",
    "and", "or", "import", "from", "as", "with", "try", "except", "finally",
    "raise", "lambda", "yield", "pass", "break", "continue", "global", "None",
    "True", "False", "is", "del", "assert", "async", "await",
];

/// 1行を色分けする。**行をまたぐ文字列("""…""")は追わない** — 見せ方の
/// 割り切り(間違って色が付いても中身は壊れない)。
pub fn colorize(line: &str) -> Vec<(String, Tok)> {
    let b: Vec<char> = line.chars().collect();
    let mut out: Vec<(String, Tok)> = Vec::new();
    let mut plain = String::new();
    let mut i = 0;
    let mut after_def = false;
    let push = |out: &mut Vec<(String, Tok)>, plain: &mut String| {
        if !plain.is_empty() {
            out.push((std::mem::take(plain), Tok::Plain));
        }
    };
    while i < b.len() {
        let c = b[i];
        if c == '#' {
            push(&mut out, &mut plain);
            out.push((b[i..].iter().collect(), Tok::Comment));
            return out;
        }
        if c == '"' || c == '\'' {
            push(&mut out, &mut plain);
            let mut j = i + 1;
            while j < b.len() && b[j] != c {
                j += 1;
            }
            let end = (j + 1).min(b.len());
            out.push((b[i..end].iter().collect(), Tok::Str));
            i = end;
            continue;
        }
        if c.is_alphanumeric() || c == '_' {
            let st = i;
            while i < b.len() && (b[i].is_alphanumeric() || b[i] == '_') {
                i += 1;
            }
            let w: String = b[st..i].iter().collect();
            push(&mut out, &mut plain);
            let kind = if after_def {
                after_def = false;
                Tok::DefName
            } else if KEYWORDS.contains(&w.as_str()) {
                if w == "def" || w == "class" {
                    after_def = true;
                }
                Tok::Keyword
            } else if w.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                Tok::Num
            } else {
                Tok::Plain
            };
            out.push((w, kind));
            continue;
        }
        plain.push(c);
        i += 1;
    }
    push(&mut out, &mut plain);
    out
}

pub fn tok_color(t: Tok) -> gpui::Rgba {
    match t {
        Tok::Keyword => rgb(0x0F62A8),
        Tok::Str => rgb(0xA3324A),
        Tok::Comment => rgb(0x7A8590),
        Tok::Num => rgb(0x1B6E3C),
        Tok::DefName => rgb(0x6A3AB2),
        Tok::Plain => rgb(0x1B1B1B),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(text: &str) -> PyEdit {
        PyEdit {
            name: "試".into(),
            dir: std::path::PathBuf::from("/tmp"),
            ed: Editor::new(text),
            top: 0,
            saved: text.into(),
            view: VIEW_LINES,
            sc: Default::default(),
            wheel: 0.0,
            seen: (0, text.len()),
        }
    }

    #[test]
    fn counts_lines_and_columns() {
        let mut e = p("abc\ndef\n");
        e.ed.move_to(5, false); // 2行目の 1 桁目
        assert_eq!(e.caret(), (1, 1));
        // 末尾の空行も1行と数える(打てる場所だから)
        assert_eq!(e.lines().len(), 3);
    }

    #[test]
    fn moving_up_and_down_keeps_the_column() {
        let mut e = p("abcdef\nxy\nghijkl");
        e.ed.move_to(5, false); // 1行目の 5 桁目
        e.move_line(true, false);
        assert_eq!(e.caret(), (1, 2), "短い行では行末に落ちる");
        e.move_line(true, false);
        assert_eq!(e.caret().0, 2);
        // 一番上より上・一番下より下へは行かない
        e.ed.move_to(0, false);
        e.move_line(false, false);
        assert_eq!(e.caret(), (0, 0));
    }

    #[test]
    fn columns_survive_japanese_lines() {
        // バイトで持っているので、文字の途中に落ちると即座に化ける
        let mut e = p("あいうえお\nか");
        e.end(false);
        e.move_line(true, false);
        let (r, c) = e.caret();
        assert_eq!(r, 1);
        assert!(e.ed.text().is_char_boundary(e.ed.cursor()), "文字の途中に落ちた: 桁 {c}");
    }

    #[test]
    fn newline_carries_the_indent() {
        let mut e = p("def f(x):");
        e.end(false);
        e.newline();
        assert_eq!(e.ed.text(), "def f(x):\n    ", ": の後は4つ深くする");
        e.ed.insert("return x");
        e.newline();
        assert_eq!(e.ed.text(), "def f(x):\n    return x\n    ", "字下げを引き継ぐ");
        // In the middle of a line with Japanese text, at every place of the caret
        let text = "    売上 = 合計(\"東京\")";
        for (at, _) in text.char_indices() {
            let mut e = p(text);
            e.ed.move_to(at, false);
            e.newline();
            let want = format!("{}\n{}{}", &text[..at], " ".repeat(at.min(4)), &text[at..]);
            assert_eq!(e.ed.text(), want, "caret at byte {at}");
        }
    }

    #[test]
    fn home_toggles_between_first_text_and_line_start() {
        let mut e = p("    return x");
        e.end(false);
        e.home(false);
        assert_eq!(e.ed.cursor(), 4, "1回目は字の始まり");
        e.home(false);
        assert_eq!(e.ed.cursor(), 0, "2回目は行頭");
    }

    #[test]
    fn syntax_coloring() {
        let v = colorize("def 倍(x):  # 二倍");
        assert_eq!(v[0], ("def".into(), Tok::Keyword));
        assert_eq!(v[1].1, Tok::Plain); // 空白
        assert_eq!(v[2], ("倍".into(), Tok::DefName), "セルから呼べる名前を目立たせる");
        assert!(v.iter().any(|(s, t)| *t == Tok::Comment && s.contains("二倍")));
        // 文字列は閉じていなくても行末まで
        let v = colorize("s = \"開いたまま");
        assert!(v.iter().any(|(_, t)| *t == Tok::Str));
    }

    #[test]
    fn an_unfinished_line_is_detected() {
        let mut e = p("a");
        assert!(!e.dirty());
        e.ed.insert("b");
        assert!(e.dirty(), "書きかけを見落とすと黙って捨てることになる");
    }

    /// Like `p`, with the caret at the top
    fn q(text: &str) -> PyEdit {
        p(text).at_top()
    }

    fn sel(e: &PyEdit) -> &str {
        &e.ed.text()[e.ed.selection()]
    }

    #[test]
    fn a_click_places_the_caret_and_shift_extends() {
        let mut e = q("abc\ndef\nghi");
        e.place(5, false);
        assert_eq!(e.caret(), (1, 1));
        e.place(10, true);
        assert_eq!(sel(&e), "ef\ngh");
        e.place(0, false);
        assert_eq!(sel(&e), "", "a plain click drops the selection");
    }

    #[test]
    fn double_click_selects_a_word_and_triple_click_a_line() {
        let mut e = q("x = foo_bar(1)\n    y");
        e.select_word(6);
        assert_eq!(sel(&e), "foo_bar");
        e.select_word(2);
        assert_eq!(sel(&e), "=");
        e.select_word(1);
        assert_eq!(sel(&e), " ", "a run of blanks");
        e.select_word(0);
        assert_eq!(sel(&e), "x");
        // At the end of a line the word before is taken
        e.select_word(14);
        assert_eq!(sel(&e), ")");
        e.select_line(3);
        assert_eq!(sel(&e), "x = foo_bar(1)\n");
        let mut j = q("あいう えお");
        j.select_word(4);
        assert_eq!(sel(&j), "あいう");
    }

    #[test]
    fn ctrl_arrows_go_by_words() {
        let mut e = q("foo bar_baz  qux");
        e.ed.move_to(0, false);
        e.word_move(true, false);
        assert_eq!(e.ed.cursor(), 4);
        e.word_move(true, true);
        assert_eq!(e.ed.cursor(), 13);
        assert_eq!(sel(&e), "bar_baz  ");
        e.word_move(false, false);
        assert_eq!(e.ed.cursor(), 4);
        e.doc_edge(true, true);
        assert_eq!(sel(&e), "bar_baz  qux");
        e.doc_edge(false, false);
        assert_eq!(e.ed.cursor(), 0);
    }

    #[test]
    fn tab_indents_every_line_of_a_selection_and_shift_tab_takes_it_back() {
        let mut e = q("a\n  b\n\nc\nd");
        e.ed.move_to(0, false);
        e.ed.move_to(8, true); // up to the end of "c"
        e.indent(false);
        assert_eq!(e.ed.text(), "    a\n      b\n\n    c\nd", "an empty line stays empty");
        assert_eq!(sel(&e), "a\n      b\n\n    c", "the same text stays selected");
        e.indent(true);
        assert_eq!(e.ed.text(), "a\n  b\n\nc\nd");
        assert_eq!(sel(&e), "a\n  b\n\nc");
        // One undo step takes the indent back
        e.indent(false);
        assert!(e.ed.undo());
        assert_eq!(e.ed.text(), "a\n  b\n\nc\nd");
    }

    #[test]
    fn a_selection_ending_at_a_line_start_leaves_that_line_alone() {
        let mut e = q("a\nb\nc");
        e.ed.move_to(0, false);
        e.ed.move_to(4, true); // "a\nb\n"
        e.indent(false);
        assert_eq!(e.ed.text(), "    a\n    b\nc");
    }

    #[test]
    fn tab_without_a_selection_goes_to_the_next_stop() {
        let mut e = q("ab");
        e.end(false);
        e.indent(false);
        assert_eq!(e.ed.text(), "ab  ");
        e.indent(false);
        assert_eq!(e.ed.text(), "ab      ");
        e.indent(true);
        assert_eq!(e.ed.text(), "ab      ", "Shift+Tab takes leading blanks only; there are none");
        let mut f = q("      x");
        f.end(false);
        f.indent(true);
        assert_eq!(f.ed.text(), "  x");
        assert_eq!(f.ed.cursor(), 3, "the caret stays on its text");
    }

    #[test]
    fn enter_after_a_colon_looks_past_a_comment_and_only_at_the_caret() {
        let mut e = q("if x:  # then");
        e.end(false);
        e.newline();
        assert_eq!(e.ed.text(), "if x:  # then\n    ");
        let mut m = q("def f():  pass");
        m.ed.move_to(8, false); // before the blanks, after the colon
        m.newline();
        assert_eq!(m.ed.text(), "def f():\n      pass");
        let mut n = q("    x = 1");
        n.ed.move_to(2, false); // inside the indent
        n.newline();
        assert_eq!(n.ed.text(), "  \n    x = 1", "no more indent than the text before the caret");
    }

    #[test]
    fn the_wheel_scrolls_without_moving_the_caret_and_stops_at_the_ends() {
        let text: String = (0..200).map(|i| format!("l{i}\n")).collect();
        let mut e = q(&text);
        e.view = 20;
        e.scroll_lines(3.0);
        assert_eq!((e.top, e.caret().0), (3, 0));
        e.scroll_lines(-10.0);
        assert_eq!(e.top, 0);
        e.scroll_lines(1000.0);
        assert_eq!(e.top, e.max_top());
        assert_eq!(e.max_top(), 201 - 20, "the empty last line counts");
        // Fractions add up
        e.top = 0;
        e.scroll_lines(0.4);
        e.scroll_lines(0.4);
        assert_eq!(e.top, 0);
        e.scroll_lines(0.4);
        assert_eq!(e.top, 1);
    }

    #[test]
    fn the_scroll_bar_sets_the_first_line_and_stops_at_the_ends() {
        let text: String = (0..100).map(|i| format!("l{i}\n")).collect();
        let mut e = q(&text);
        e.view = 20;
        e.scroll_to(41.4);
        assert_eq!(e.top, 41);
        e.scroll_to(-3.0);
        assert_eq!(e.top, 0);
        e.scroll_to(1e6);
        assert_eq!(e.top, e.max_top());
    }

    #[test]
    fn page_keys_move_the_caret_and_the_view_together() {
        let text: String = (0..100).map(|i| format!("l{i}\n")).collect();
        let mut e = q(&text);
        e.view = 10;
        e.page(true, false);
        assert_eq!(e.caret().0, 10);
        assert_eq!(e.top, 10);
        e.page(true, true);
        assert_eq!(e.caret().0, 20);
        assert_eq!(sel(&e).matches('\n').count(), 10);
        e.page(false, false);
        assert_eq!(e.caret().0, 10);
        assert_eq!(e.top, 10);
    }

    #[test]
    fn the_view_follows_a_caret_that_moved_but_not_a_wheel() {
        let text: String = (0..100).map(|i| format!("l{i}\n")).collect();
        let mut e = q(&text);
        e.view = 10;
        e.settle();
        e.scroll_lines(30.0);
        e.settle();
        assert_eq!(e.top, 30, "the caret did not move");
        e.ed.insert("x");
        e.settle();
        assert_eq!(e.top, 0, "typing brings the caret back into view");
    }
}
