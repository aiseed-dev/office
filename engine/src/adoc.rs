//! **AsciiDoc の読み書き** — ネイティブ文書の保存形式(段階B)。
//!
//! DESIGN「本文とテンプレートを分ける」(2026-08-16 発注者): ネイティブ文書は
//! 意味だけを AsciiDoc で持ち、見た目はテンプレート([`crate::theme`])が持つ。
//! ここが読むのは **AsciiDoc の部分集合** — DESIGN の対応表が正本。
//!
//! # 門番
//!
//! `write(parse(src)) == src`(恒等)。書きは常に**正規形**を出す
//! (段落は1行・区切りは空行1つ)ので、正規形どうしで恒等が成り立つ。
//!
//! # 部分集合の決め
//!
//! - 段落の中の行の継ぎ方は AsciiDoc と違い**空白を挟まない**(日本語の
//!   文を行で折っても語が割れないように)。書きは1段落=1行で出すので、
//!   往復には影響しない
//! - 表のセルは1行=1行(docx の縦結合は `.N+`、横結合は `N+` の頭書き)
//! - ルビは自前のインライン `ruby:字[よみ]`(AsciiDoc に無い。規約)
//! - 記入欄は `field:タグ[表示名,種類]`(2026-08-17 に足した)。**記入欄は
//!   意味**です — 「ここに名前を書く」という指示であって見た目ではないので、
//!   意味だけの本文に書けます。アプリの形(HTML の form)で書き出す土台
//! - ペン・変更履歴は**ここに無い** — 互換モード(docx)の機能
//!   (DESIGN の決め。歴史とコメントは git)
//!
//! # 扱わない書き方は帳簿に出す
//!
//! 本家の AsciiDoc には、うちが扱わない書き方がたくさんあります(註記・
//! コードブロック・取り込み・属性の参照など)。それらは**字としては本文に残り、
//! 意味は落ちます**。[`parse_full`] が落ちた物の一覧を返し、writer が画面に
//! 出します。**2026-08-18 まで黙って化けていました** — この註の上のほうに
//! 「知らない書き方は Err で言う」と書いてありましたが、8つ試して8つとも
//! 黙って本文になっていました。書いてあることと実物が違っていたので、
//! 実物のほうを直しました

use crate::doc::{
    Align, Block, Cellbox, CharFormat, Document, ExternalTable, InlineImage, ListKind, Paragraph, ParaStyle, Run,
    Table, VMerge,
};

// ---- 書き ------------------------------------------------------------------

/// Whether a head attribute names the format of the document. `:書式:` is the name; `:template:`
/// and `:テンプレート:` are the old keys and are read the same (DESIGN, "テンプレートと書式を
/// 分ける", 2026-12-14).
///
/// A value that names a Word or Excel file (`:template: 送付状.docx`) is not a format: it is the
/// file the text fills with data (see [`crate::Document::format_name`]).
pub fn is_format_key(k: &str) -> bool {
    k == "書式" || k == "template" || k == "テンプレート"
}

/// **Sets or clears the name of the format** in the head of the text (`:書式: 通知文`).
///
/// `Some(name)` replaces the line that names the format (under any of its keys, which is
/// written `:書式:` from then on) or puts the line first in the head's attributes. `None`
/// removes the line, so the document uses the standard format of its folder.
pub fn set_format(doc: &mut crate::Document, name: Option<&str>) {
    match name {
        Some(n) => {
            let mut placed = false;
            let mut kept: Vec<(String, String)> = Vec::new();
            for (k, v) in std::mem::take(&mut doc.attrs) {
                if is_format_key(&k) {
                    if !placed {
                        placed = true;
                        kept.push(("書式".to_string(), n.to_string()));
                    }
                } else {
                    kept.push((k, v));
                }
            }
            if !placed {
                kept.insert(0, ("書式".to_string(), n.to_string()));
            }
            doc.attrs = kept;
            doc.template = Some(n.to_string());
        }
        None => {
            doc.attrs.retain(|(k, _)| !is_format_key(k));
            doc.template = None;
        }
    }
}

/// The same as [`set_format`] for the text of an AsciiDoc file, which is edited as it is (the
/// split view of an `.adoc`): only the line that names the format changes, every other
/// character stays.
///
/// `Some(name)` replaces the line (under any of its keys) or, when the head has none, puts
/// `:書式: name` first among the attribute lines of the head (after the title, and after the
/// author and revision lines if there are any). A text without a title gets the line at its top,
/// with a blank line after it when the text goes on with something that is not an attribute.
/// `None` removes the line.
pub fn set_format_in_text(text: &str, name: Option<&str>) -> String {
    if text.trim().is_empty() {
        return name.map(|n| format!(":書式: {n}\n")).unwrap_or_else(|| text.to_string());
    }
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let attr_key = |l: &str| -> Option<String> {
        let rest = l.strip_prefix(':')?;
        let (k, _) = rest.split_once(':')?;
        (!k.is_empty() && !k.contains(' ')).then(|| k.trim_start_matches('!').trim_end_matches('!').to_string())
    };
    let mut i = 0;
    while i < lines.len() && (lines[i].trim().is_empty() || lines[i].starts_with("//")) {
        i += 1;
    }
    let titled = lines.get(i).is_some_and(|l| l.starts_with("= "));
    let start = if titled { i + 1 } else { i };
    // The head runs to the first blank line. Without a title it is the attribute lines at the top.
    let mut end = start;
    while end < lines.len() && !lines[end].trim().is_empty() && (titled || attr_key(&lines[end]).is_some()) {
        end += 1;
    }
    let found: Vec<usize> = (start..end).filter(|&k| attr_key(&lines[k]).is_some_and(|k| is_format_key(&k))).collect();
    match name {
        Some(n) => {
            let line = format!(":書式: {n}");
            if let Some(&first) = found.first() {
                lines[first] = line;
                for &k in found[1..].iter().rev() {
                    lines.remove(k);
                }
            } else {
                let mut at = start;
                if titled {
                    let mut skipped = 0;
                    while at < end && skipped < 2 && attr_key(&lines[at]).is_none() {
                        at += 1;
                        skipped += 1;
                    }
                }
                lines.insert(at, line);
                if !titled && lines.get(at + 1).is_some_and(|l| !l.trim().is_empty() && attr_key(l).is_none()) {
                    lines.insert(at + 1, String::new());
                }
            }
        }
        None => {
            for &k in found.iter().rev() {
                lines.remove(k);
                // The blank line that was put after a line at the top of a text without a title goes with it
                if !titled && k == start && lines.get(k).is_some_and(|l| l.trim().is_empty()) && end == start + found.len() {
                    lines.remove(k);
                }
            }
        }
    }
    lines.join("\n")
}

thread_local! {
    /// The document being written holds the cells of a workbook ([`write_sheets`])
    static SHEETS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// [`write`] for the cells of a workbook, where a space at the end of a cell is part of its value
/// and is kept (as ` {empty}`)
pub(crate) fn write_sheets(doc: &Document) -> String {
    let before = SHEETS.replace(true);
    let s = write(doc);
    SHEETS.set(before);
    s
}

/// 模型 → AsciiDoc(正規形)。**意味だけを書く** — 見た目の欄
/// (size_pt・font・色…)は見ない。ネイティブ文書では常に空のはずで、
/// docx をそのまま通すと、本文に直に付いた書式は落ちる(書式を別ファイルへ
/// 移すのは distill の仕事)
pub fn write(doc: &Document) -> String {
    let text = write_with_notes(doc).0;
    // One empty paragraph is an empty file, and an empty file stays one
    if text == "\n" { String::new() } else { text }
}

/// The most times the formatting of a paragraph may change for the paragraph to be written
/// with its formatting. A paragraph of more changes is written as its text only.
///
/// What counts as a change: two runs that follow each other and have a different
/// [`CharFormat`] (`runs[i].fmt != runs[i - 1].fmt`), so a paragraph of 1,001 runs that
/// alternate between two formats has 1,000 changes and keeps its formatting, and one of 1,002
/// runs has 1,001 and loses it. The limit is for a git diff that a person can read
/// (docs/design/large-table.ja.adoc) and it stops the slow writing of a paragraph of a hundred
/// thousand marks. A docx and an odt are not written through this and keep the formatting.
pub const MAX_FORMAT_CHANGES: usize = 1000;

/// An ordinary table with more data rows than this still goes into the text as it is, and
/// [`WriteNotes::long_tables`] says so (the same number as `book_adoc::WARN_ROWS`)
pub const WARN_TABLE_ROWS: usize = 180;

/// What a save as AsciiDoc did that the person should be told ([`write_with_notes`])
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WriteNotes {
    /// How many paragraphs were written as their text only, because their formatting changed
    /// more than [`MAX_FORMAT_CHANGES`] times
    pub text_only_paragraphs: usize,
    /// The tables written with more than [`WARN_TABLE_ROWS`] data rows: the title of the
    /// table (empty when it has none) and the number of its data rows. A `table::` table is
    /// not in the list.
    pub long_tables: Vec<(String, usize)>,
}

thread_local! {
    /// The notes of the `write_with_notes` that is running, and the paragraphs it has
    /// counted (by the address of their runs, since a paragraph is looked at more than once)
    static WRITING: std::cell::RefCell<(WriteNotes, std::collections::HashSet<usize>)> =
        std::cell::RefCell::new(Default::default());
}

/// [`write`], and what the save should say: the paragraphs that were written as text only
/// and the long tables. The text is the same as `write` gives.
pub fn write_with_notes(doc: &Document) -> (String, WriteNotes) {
    let marked = doc.without_empty_marks();
    let doc = marked.as_ref().unwrap_or(doc);
    WRITING.with(|w| *w.borrow_mut() = Default::default());
    let out = write_body(&with_block_lines(doc));
    let notes = WRITING.with(|w| std::mem::take(&mut *w.borrow_mut()).0);
    (out, notes)
}

/// The lines of AsciiDoc that a docx carries as paragraphs with our style names (`----`,
/// `[source,python]`, `// note`, `.title`, `'''`) are such lines again. A docx written from an
/// AsciiDoc text came back with the marks as letters (`{empty}----`), and the code between them
/// was no code any more. `include::` stays text: the file can come from anyone.
fn with_block_lines(doc: &Document) -> std::borrow::Cow<'_, Document> {
    let text = |p: &Paragraph| p.runs.iter().map(|r| r.text.as_str()).collect::<String>();
    // The line that a paragraph stands for, when its style and its text agree
    let line = |b: &Block| -> Option<(&'static str, String)> {
        let Block::Para(p) = b else { return None };
        let style = p.style_id.as_deref()?;
        if p.raw_adoc.is_some() || p.list != ListKind::None {
            return None;
        }
        let t = text(p);
        if t.contains('\n') {
            return None;
        }
        match style {
            "ブロックの題" if !t.trim().is_empty() && !t.starts_with(['.', ' ']) => Some(("ブロックの題", format!(".{t}"))),
            "横の区切り線" if t.trim().is_empty() => Some(("横の区切り線", "'''".into())),
            "字下げ" if t.starts_with([' ', '\t']) && !t.trim().is_empty() => Some(("字下げ", t)),
            "ブロックの区切り" | "指定の行" | "覚え書き" | "コールアウト" => {
                vendor_only_syntax(&t).filter(|(_, r)| *r == style).map(|(_, r)| (r, t.trim_end().to_string()))
            }
            _ => None,
        }
    };
    // The mark that a paragraph of a block with no marks around it needs
    let mark = |b: Option<&Block>| match b {
        Some(Block::Para(p)) if p.raw_adoc.is_none() => match p.style_id.as_deref()? {
            "コードブロック" | "ブロックの中" => Some("----"),
            "字のまま出すブロック" => Some("...."),
            "覚え書きのブロック" => Some("////"),
            _ => None,
        },
        _ => None,
    };
    let is_mark = |b: Option<&Block>| matches!(b, Some(Block::Para(p)) if p.style_id.as_deref() == Some("ブロックの区切り"));
    let bare = |bs: &[Block], i: usize| {
        let m = mark(bs.get(i))?;
        (i == 0 || mark(bs.get(i - 1)) != Some(m) && !is_mark(bs.get(i - 1))).then_some(m)
    };
    if !doc.blocks.iter().any(|b| line(b).is_some()) && (0..doc.blocks.len()).all(|i| bare(&doc.blocks, i).is_none()) {
        return std::borrow::Cow::Borrowed(doc);
    }
    let mut out = doc.clone();
    let mut close = None;
    for i in 0..doc.blocks.len() {
        let Some((role, l)) = line(&doc.blocks[i]) else { continue };
        let next = doc.blocks.get(i + 1).and_then(line);
        let took_blank = i == 0 || matches!(&out.blocks[i - 1], Block::Para(q) if q.raw_adoc.as_deref().is_some_and(|r| r.ends_with('\n')));
        let lead = if took_blank { "" } else { "\n" };
        let raw = match role {
            "ブロックの区切り" if close == Some(i) => format!("{l}\n"),
            "ブロックの区切り" => {
                // A mark without its partner would take in the rest of the document
                let inner = doc.blocks[i + 1..].iter()
                    .take_while(|b| matches!(b, Block::Para(q) if q.style_id.as_deref().is_some_and(is_block_inner)))
                    .count();
                let end = i + 1 + inner;
                if doc.blocks.get(end).and_then(line) != Some(("ブロックの区切り", close_mark(&l))) {
                    continue;
                }
                close = Some(end);
                l
            }
            "指定の行" => format!("{lead}{l}"),
            "覚え書き" | "コールアウト" if next.as_ref().is_some_and(|n| n.0 == role) => format!("{lead}{l}"),
            "覚え書き" | "コールアウト" => format!("{lead}{l}\n"),
            "字下げ" if next.as_ref().is_some_and(|n| n.0 == role) => l,
            "ブロックの題" => l,
            _ => format!("{l}\n"),
        };
        if let Block::Para(p) = &mut out.blocks[i] {
            p.raw_adoc = Some(raw);
        }
    }
    // Code without marks (a person gave the style to a paragraph, or deleted a mark in Word)
    let mut i = 0;
    while i < out.blocks.len() {
        let real = |b: Option<&Block>| matches!(b, Some(Block::Para(p)) if p.raw_adoc.is_some()) && is_mark(b);
        let Some(m) = mark(out.blocks.get(i)) else {
            i += 1;
            continue;
        };
        let mut end = i;
        while mark(out.blocks.get(end)) == Some(m) {
            end += 1;
        }
        if real(i.checked_sub(1).and_then(|k| out.blocks.get(k))) {
            i = end;
            continue;
        }
        let edge = |raw: String| {
            Block::Para(Paragraph { style_id: Some("ブロックの区切り".into()), raw_adoc: Some(raw), line_spacing: 1.0, ..Default::default() })
        };
        out.blocks.insert(end, edge(format!("{m}\n")));
        out.blocks.insert(i, edge(m.into()));
        i = end + 2;
    }
    std::borrow::Cow::Owned(out)
}

/// How many times the formatting changes along the runs of a paragraph
fn format_changes(runs: &[Run]) -> usize {
    runs.windows(2).filter(|w| w[0].fmt != w[1].fmt).count()
}

/// The head of the text: the title and the attributes, as the generator writes them (without
/// the blank line after it)
fn head_text(doc: &Document) -> String {
    // 頭(題名と属性)。**属性は読んだ順に返します** — 並べ替えると、
    // 書いた人の差分が「全部変わった」に見えます
    let mut head = String::new();
    // 表題は本文の先頭の段落(ParaStyle::Title)から出します。段落が無く
    // 文書の情報にだけ題名があるとき(docx から来た文書など)はそちらから
    let title_para = matches!(doc.blocks.first(), Some(Block::Para(p)) if p.style == ParaStyle::Title);
    if title_para {
        if let Some(Block::Para(p)) = doc.blocks.first() {
            head.push_str(&format!("= {}\n", runs_text(&p.runs, doc)));
        }
    } else if !doc.props.title.is_empty() && SHEETS.get() {
        head.push_str(&format!("= {}\n", doc.props.title));
    } else if !doc.props.title.is_empty() && !doc.attrs.iter().any(|(k, _)| k == "title") {
        // The title of the properties alone is not on the page. `= title` would put it there;
        // the attribute `title` is what Asciidoctor has for a title that is not shown
        head.push_str(&format!(":title: {}\n", doc.props.title));
    }
    let name = is_format_key;
    if let Some(t) = &doc.template {
        if !doc.attrs.iter().any(|(k, _)| name(k)) {
            // The app named the format after the text was read (the text did not have it)
            head.push_str(&format!(":書式: {t}\n"));
        }
    }
    // 節のある文書は、最初の節の用紙を頭に書きます(`:page-size:` など)。
    // 読んだ値ではなく**いまの用紙**を書きます — 画面で変えた分が保存で消えないように
    let geo = crate::layout::section_geometry(doc);
    let mut page_head_done = false;
    let mut push_page_head = |head: &mut String| {
        if page_head_done { return; }
        page_head_done = true;
        for (k, v) in page_attr_pairs(&geo[0]) {
            head.push_str(&format!(":{k}: {v}\n"));
        }
    };
    for (k, v) in &doc.attrs {
        // Entries of a Markdown file's front matter that AsciiDoc cannot take apart
        if k == "md:front" || k == "md:yaml" {
            continue;
        }
        if k.is_empty() {
            head.push_str(&format!("{v}\n")); // 原文のままの行(著者の行など)
            continue;
        }
        if !geo.is_empty() && is_page_attr_key(k) {
            push_page_head(&mut head);
            continue;
        }
        // The name of the format can change later, so the current value is written
        let v = if name(k) {
            doc.template.clone().unwrap_or_else(|| v.clone())
        } else if k == "title" && !title_para && !SHEETS.get() {
            if doc.props.title.is_empty() {
                continue;
            }
            doc.props.title.clone()
        } else {
            v.clone()
        };
        // 値の無い属性は `:名前:` と書く(後ろに空白を足さない)
        if v.is_empty() {
            head.push_str(&format!(":{k}:\n"));
        } else {
            head.push_str(&format!(":{k}: {v}\n"));
        }
    }
    if !geo.is_empty() {
        push_page_head(&mut head);
    }
    head
}

fn write_body(doc: &Document) -> String {
    let mut out = String::new();
    let head = head_text(doc);
    let title_para = matches!(doc.blocks.first(), Some(Block::Para(p)) if p.style == ParaStyle::Title);
    let geo = crate::layout::section_geometry(doc);
    if let Some(k) = doc.keep.clone().filter(|k| k.from == Some(crate::keep_fine::Dialect::Adoc) && k.lead_ok(doc)) {
        // Blocks that did not change since the file was read are written as they were
        let lead = k.lead;
        let head_out = if crate::keep::hash_text(&[&head]) == k.head_hash {
            k.head.clone()
        } else if head.is_empty() {
            String::new()
        } else {
            format!("{head}\n")
        };
        let edited: Vec<(&str, bool)> = doc.footnotes.iter().filter(|n| n.edited).map(|n| (n.id.as_str(), n.endnote)).collect();
        let parts = k.plan_with(&doc.blocks[lead..], &|b| {
            let marked = |p: &Paragraph| p.runs.iter().filter_map(|r| r.fmt.footnote.as_ref()).any(|f| edited.contains(&(f.id.as_str(), f.endnote)));
            !edited.is_empty() && match b {
                Block::Para(p) => marked(p),
                Block::Table(t) => t.all_paragraphs().into_iter().any(marked),
            }
        });
        let mut verify = |mixed: &str, generated: &str, new: &[Block]| match (parse_with_ledger(mixed), parse_with_ledger(generated)) {
            (Ok((a, _)), Ok((b, _))) => {
                let m = crate::keep_fine::content_hashes(&a.blocks);
                m == crate::keep_fine::content_hashes(new) || m == crate::keep_fine::content_hashes(&b.blocks)
            }
            _ => false,
        };
        let text = k.compose(&head_out, &parts, &doc.blocks[lead..], &mut verify, |from, to| {
            let mut run = String::new();
            write_blocks(&mut run, doc, &geo, lead + from, lead + to, title_para);
            normalise_end(run)
        });
        return pages_of_now(text, &k.segs.iter().flat_map(|s| [s.text.as_str(), s.after.as_str()]).collect::<String>(), doc, &geo);
    }
    if !head.is_empty() {
        out.push_str(&head);
        out.push('\n');
    }
    write_blocks(&mut out, doc, &geo, 0, doc.blocks.len(), title_para);
    normalise_end(out)
}

/// The page of the section that starts after the block `bi`
fn page_after(doc: &Document, geo: &[crate::PageSetup], bi: usize) -> Option<crate::PageSetup> {
    geo.get(bi + 1).copied().or(doc.page)
}

/// The end of a section, after the paragraph `bi` that carries it: the page of the next section
/// as `[page-…]`, and `<<<` when that section starts on a new page. It belongs to the paragraph
/// before it, as the reader has it, so that an edit on either side keeps it
fn section_mark(out: &mut String, doc: &Document, geo: &[crate::PageSetup], bi: usize) {
    let Block::Para(Paragraph { sect: Some(sb), .. }) = &doc.blocks[bi] else { return };
    let Some(page) = page_after(doc, geo, bi) else { return };
    out.push_str(&page_attr_line(&page));
    out.push('\n');
    if !sb.continuous {
        out.push_str("<<<\n");
    }
    out.push('\n');
}

/// Where the `[page-…]` lines of a text are, without their line ends
fn page_lines(text: &str) -> Vec<(usize, usize)> {
    let mut marks: Vec<(usize, usize)> = Vec::new();
    let mut open: Option<String> = None;
    for w in crate::keep::line_starts(text).windows(2) {
        let l = text[w[0]..w[1]].trim_end();
        match &open {
            Some(d) if l == d || (d == "```" && l.starts_with(d.as_str())) => open = None,
            Some(_) => {}
            None if page_attrs(l).is_some() => marks.push((w[0], w[0] + l.len())),
            None => open = delimiter(l),
        }
    }
    marks
}

/// The `[page-…]` lines of a text that was put together from kept parts, with the pages that the
/// sections have now: the page of a section is not a part of the paragraph above the line.
/// A line that still says the page is written as it stood in `source`
fn pages_of_now(text: String, source: &str, doc: &Document, geo: &[crate::PageSetup]) -> String {
    let next: Vec<crate::PageSetup> = doc.blocks.iter().enumerate()
        .filter(|(_, b)| matches!(b, Block::Para(p) if p.sect.is_some()))
        .filter_map(|(bi, _)| page_after(doc, geo, bi))
        .collect();
    if next.is_empty() {
        return text;
    }
    let marks = page_lines(&text);
    if marks.len() != next.len() {
        return text;
    }
    let old: Vec<&str> = page_lines(source).into_iter().map(|(a, b)| &source[a..b]).collect();
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    let mut before = geo.first().copied().unwrap_or_default();
    let count = next.len();
    for (n, ((a, b), page)) in marks.into_iter().zip(next).enumerate() {
        let says = |l: &str| page_attrs(l).and_then(|v| apply_page_attrs(before, &v).ok()).is_some_and(|p| page_attr_pairs(&p) == page_attr_pairs(&page));
        out.push_str(&text[from..a]);
        match old.get(n).filter(|l| old.len() == count && says(l)) {
            Some(l) => out.push_str(l),
            None if says(&text[a..b]) => out.push_str(&text[a..b]),
            None => out.push_str(&page_attr_line(&page)),
        }
        from = b;
        before = page;
    }
    out.push_str(&text[from..]);
    out
}

/// The text of the blocks `from..to`
fn write_blocks(out: &mut String, doc: &Document, geo: &[crate::PageSetup], from: usize, to: usize, title_para: bool) {
    let mut quote_open = false;
    for bi in from..to {
        let b = &doc.blocks[bi];
        if bi == 0 && title_para {
            continue; // 頭で書いた
        }
        match b {
            Block::Para(p) => {
                // An empty paragraph that only ends a section: the mark below stands for it
                if p.runs.is_empty() && p.sect.is_some() && p.raw_adoc.is_none() && p.images_new.is_empty() && p.images.is_empty() {
                    if quote_open {
                        close_quote(out);
                        quote_open = false;
                    }
                    section_mark(out, doc, geo, bi);
                    continue;
                }
                let is_quote = p.style == ParaStyle::Quote;
                if quote_open && !is_quote {
                    close_quote(out);
                    quote_open = false;
                }
                if is_quote && !quote_open {
                    out.push_str("____\n");
                    quote_open = true;
                }
                // 同じ種類のリストが続く間は空行を挟まない(1つのリスト)。
                // ラベル付きリスト(`項目:: 値`)も同じ — 空行を入れると
                // 1つの一覧が2つに割れます(2026-08-18)
                let desc = p.style_id.as_deref().is_some_and(is_desc_list);
                let next_is_cont = matches!(doc.blocks.get(bi + 1), Some(Block::Para(q))
                    if matches!(q.style_id.as_deref(), Some("一覧の続き") | Some("覚え書き") | Some("コールアウト") | Some("指定の行") | Some("条件") | Some("取り込み") | Some("引用の作者")));
                // 項目だけの `term::` の直後の一覧は、その項目の説明(空行を挟まない)
                let term_then_list = desc
                    && desc_term_only(&runs_text(&p.runs, doc))
                    && matches!(doc.blocks.get(bi + 1), Some(Block::Para(q)) if q.list != ListKind::None);
                let tight = next_is_cont
                    || term_then_list
                    || (p.list != ListKind::None || desc)
                        && matches!(
                            doc.blocks.get(bi + 1),
                            Some(Block::Para(q))
                                if q.list == p.list
                                    && q.style_id.as_deref().is_some_and(is_desc_list) == desc
                                    // **次が新しい一覧の始めなら、空行を残します**
                                    && q.style_id.as_deref() != Some(DESC_LIST_START)
                        );
                write_para(out, p, doc, tight);
                if p.sect.is_some() {
                    if quote_open {
                        close_quote(out);
                        quote_open = false;
                    }
                    section_mark(out, doc, geo, bi);
                }
            }
            Block::Table(t) => {
                if quote_open {
                    close_quote(out);
                    quote_open = false;
                }
                write_table(out, t, doc);
            }
        }
    }
    if quote_open {
        close_quote(out);
    }
}

/// The end of the text: one blank line at most, and a line end
fn normalise_end(mut out: String) -> String {
    // 末尾は空行1つに揃える(正規形)
    while out.ends_with("\n\n") {
        out.pop();
    }
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// 引用の塊を閉じる。中の段落は空行付きで書いてあるので、閉じの直前の空行は
/// 1つ落とす(`____\n段落\n\n段落\n____`)
fn close_quote(out: &mut String) {
    if out.ends_with("\n\n") {
        out.pop();
    }
    out.push_str("____\n\n");
}

fn write_para(out: &mut String, p: &Paragraph, doc: &Document, in_quote: bool) {
    let from = out.len();
    write_para_lines(out, p, doc, in_quote);
    // A paragraph that shows nothing (a picture that has no file) leaves no line of its style: the
    // line would give the style to the block that follows
    let role = p.style_id.as_ref().map(|n| format!("[.{n}]\n"));
    if let Some(r) = role.filter(|r| out[from..].starts_with(r.as_str()) && out[from + r.len()..].trim().is_empty()) {
        out.replace_range(from..from + r.len(), "");
    }
}

fn write_para_lines(out: &mut String, p: &Paragraph, doc: &Document, in_quote: bool) {
    // **原文のまま持ち越した行は、そのまま返します。**
    // 空行を入れないのは、`----` の塊の中で行が離れてしまうからです
    if let Some(raw) = &p.raw_adoc {
        if p.page_break_before {
            out.push_str("<<<\n\n");
        }
        out.push_str(raw);
        out.push('\n');
        return;
    }
    // A picture that could not be loaded shows its description as text; the picture is written
    if p.style_id.as_deref() == Some(IMAGE_MISSING) {
        if let Some(src) = p.images_new.first().and_then(|i| i.src.as_ref()) {
            out.push_str(&format!("image::{src}[]\n\n"));
            return;
        }
    }
    if p.page_break_before {
        out.push_str("<<<\n\n");
    }
    // AsciiDoc has an anchor and no range: a bookmark is written where it starts
    for bm in p.bookmark_names() {
        out.push_str(&format!("[[{bm}]]\n"));
    }
    // **段落のスタイル名**(2026-08-16)。AsciiDoc の塊の属性の書き方。
    // 書いていなかったので、右パネルで着せた名前が保存で黙って消えていた
    // (実機で見つけた — 試験は合成しか見ていなかった)
    if let Some(n) = &p.style_id {
        // **塊の中は字のまま1行で書きます。** 行の中の書き方として
        // 読んでいないので、書くときも印を付けません。空行もそのまま
        if is_block_inner(n) {
            for r in &p.runs {
                out.push_str(&r.text);
            }
            out.push('\n');
            return;
        }
        // ラベル付きリストは字に `::` が入っているので、名前は書かない。
        // 一覧の始めの印も同じ — *印は空行を残すためだけ*の物なので、
        // 字には出しません
        if is_desc_list(n) {
            // 説明は文の切れ目で行を分ける(本文の段落と同じ。2026-09-03)
            let text = runs_text(&p.runs, doc);
            // 印の位置は頭の空白(字下げ)を除いた字で数えてある
            let lead = text.len() - text.trim_start().len();
            match desc_marker(&text) {
                Some((m, i)) if !text[lead + i + m.len()..].trim().is_empty() => {
                    let at = lead + i + m.len();
                    out.push_str(&text[..at]);
                    out.push(' ');
                    out.push_str(&split_sentences(text[at..].trim_start()).join("\n"));
                }
                _ => out.push_str(&text),
            }
            out.push('\n');
            if !in_quote {
                out.push('\n');
            }
            return;
        }
        // 註記は本家の印で書く(`[.註記]` ではなく `NOTE: `)
        if let Some(mark) = admon_mark(n) {
            out.push_str(mark);
            out.push(' ');
            out.push_str(&split_sentences(&runs_text(&p.runs, doc)).join("\n"));
            out.push_str("\n\n");
            return;
        }
        // The style of an empty paragraph is not written: AsciiDoc has no empty paragraph, and the
        // line would give the style to the paragraph that follows
        let empty = p.runs.iter().all(|r| r.text.trim().is_empty() && r.fmt.sdt.is_none() && r.fmt.footnote.is_none() && r.fmt.field.is_none())
            && p.images_new.is_empty() && p.images.is_empty();
        if !empty {
            out.push_str(&format!("[.{n}]\n"));
        }
    }
    // この段落が画像だけなら image:: のブロックで
    if let Some(im) = p.images_new.first().or_else(|| p.images.first()) {
        if p.runs.iter().all(|r| r.text.is_empty()) {
            if let Some(tex) = &im.tex {
                out.push_str(&format!("stem:[{tex}]\n\n"));
                return;
            }
            if let Some(src) = &im.src {
                out.push_str(&format!("image::{src}[]\n\n"));
                return;
            }
        }
    }
    let head = match (p.style, p.list) {
        // A heading with no letters is an empty line: `== ` alone would be read as text
        (ParaStyle::Heading(_), _) if p.runs.iter().all(|r| r.text.trim().is_empty() && r.fmt.sdt.is_none() && r.fmt.footnote.is_none()) => String::new(),
        // AsciiDoc sections stop at `======` (level 5); a heading 6 (from
        // Markdown or docx) is written at level 5, so it opens again as a heading
        (ParaStyle::Heading(n), _) => "=".repeat(n.min(5) as usize + 1) + " ",
        // 読んだ印(`-`・`7.`・`i)`)があればそのまま。docx 由来の `○` は違う
        (_, ListKind::Bullet | ListKind::Number)
            if p.list_text.as_deref().is_some_and(is_adoc_list_mark) =>
        {
            format!("{} ", p.list_text.as_deref().unwrap_or_default())
        }
        (_, ListKind::Bullet) => "*".repeat(p.indent as usize + 1) + " ",
        (_, ListKind::Number) => ".".repeat(p.indent as usize + 1) + " ",
        _ => String::new(),
    };
    out.push_str(&head);
    let ends_in_break = |r: &Run| r.text.trim_end_matches([' ', '\t']).ends_with('\n');
    let text = if p.runs.iter().rev().find(|r| !r.text.trim_matches([' ', '\t']).is_empty()).is_some_and(ends_in_break) {
        runs_text(&without_end_spaces(&p.runs), doc)
    } else {
        runs_text(&p.runs, doc)
    };
    // **一文一行で書きます**(2026-08-18)。git の差分が文ごとになるので、
    // 1文直したときに何を直したのか読めます。読むときは続く行を1つの段落に
    // 継ぐので、開き直すと元の1段落に戻ります。
    //
    // 切るのは本文の段落と箇条書きの項目です。見出しは1行の物なので切りません
    // (箇条書きの続きの行は読む側が項目に継ぐので、切ってよい。2026-09-03)
    // 段落の中の改行は ` +` で書きます(本家の書き方)
    let text = text.replace('\n', " +\n");
    let may_break = p.style == ParaStyle::Body && (head.is_empty() || p.list != ListKind::None);
    if may_break {
        let text = split_sentences(&text).join("\n");
        // `[x]` at the start of an item would make it a task
        let task = !head.is_empty() && ["[ ] ", "[x] ", "[X] ", "[*] "].iter().any(|m| text.starts_with(m));
        if task {
            out.push_str(EMPTY_PARA);
        }
        out.push_str(&guard_lines(&text, head.is_empty()));
    } else {
        out.push_str(&text);
    }
    out.push('\n');
    if !in_quote {
        out.push('\n');
    }
}

/// Whether a line of text would be read as the start of a block, or as a line that is not text:
/// a block attribute line, a delimiter, a rule, a heading, a list, a title, a macro, a comment.
/// `1. ` at the start of a paragraph is left: it is read as a list that starts at that number, so
/// the number is still there (`start` says the line is the first one of a paragraph)
fn looks_like_block(line: &str, start: bool) -> bool {
    let t = line.trim_end();
    let Some(c) = t.chars().next() else { return false };
    // Full-width spaces, then the mark of a list (`　　  **字**` is no item)
    if c == '\u{3000}' {
        let rest = t.trim_start();
        return rest.starts_with(['*', '-', '.', '#', '=']) && looks_like_block(rest, start);
    }
    if matches!(c, ' ' | '\t') || c == '[' && t.ends_with(']') || t.starts_with("//") && !t.starts_with("///") {
        return true;
    }
    // One mark over and over: a delimiter, a rule, a page break, the line under a heading
    let bare: Vec<char> = t.chars().filter(|x| *x != ' ').collect();
    if "=-~^+_*'<`\"/".contains(c) && bare.iter().all(|x| *x == c)
            && (bare.len() > 2 || !start && bare.len() > 1 || matches!(t, "+" | "--"))
        || t.len() >= 4 && bare.iter().all(|x| *x == '.')
        || matches!(t, ",===" | ":===" | "!===")
        || is_table_delim(t)
        || t.starts_with("```")
    {
        return true;
    }
    // A mark and a space: a heading, a list, a quote
    if let Some((head, _)) = t.split_once([' ', '\t']) {
        let all = |m: char, max: usize| head.len() <= max && head.chars().all(|x| x == m);
        let numbered = |end: char| head.strip_suffix(end).filter(|n| !n.is_empty());
        if all('=', 6) || all('#', 6) || all('*', 5) || all('.', 5) || matches!(head, "-" | "•" | ">" | "--")
            || numbered('.').is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_alphabetic())
            || !start && numbered('.').is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
            || numbered(')').is_some_and(|n| n.bytes().all(|b| b"IVXivx".contains(&b)))
            || head.strip_prefix('<').and_then(|x| x.strip_suffix('>')).is_some_and(|n| n == "." || !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            || matches!(head, "NOTE:" | "TIP:" | "IMPORTANT:" | "WARNING:" | "CAUTION:")
        {
            return true;
        }
    }
    // `.title`, `:name: value`, `macro::target[]`
    if c == '.' && t[1..].starts_with(|x: char| x != '.' && !x.is_whitespace()) {
        return true;
    }
    if let Some(rest) = t.strip_prefix(':') {
        if let Some((name, after)) = rest.split_once(':') {
            let name = name.trim_matches('!');
            if !name.is_empty() && !name.contains(char::is_whitespace) && (after.is_empty() || after.starts_with(' ')) {
                return true;
            }
        }
    }
    t.ends_with(']') && t.split_once("::").is_some_and(|(n, r)| r.contains('[') && !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
}

/// The runs without the spaces at the end of the paragraph. In a cell they were written as
/// ` {empty}`, which says nothing to a reader (Word leaves many of them). A line break at the end
/// has no line after it, and its ` +` would be read as text
fn without_end_spaces(runs: &[Run]) -> std::borrow::Cow<'_, [Run]> {
    if SHEETS.get() || !runs.iter().rev().find(|r| !r.text.is_empty()).is_some_and(|r| r.text.ends_with([' ', '\n'])) {
        return std::borrow::Cow::Borrowed(runs);
    }
    let mut out = runs.to_vec();
    for r in out.iter_mut().rev() {
        if r.fmt.sdt.is_some() || r.fmt.footnote.is_some() {
            break;
        }
        r.text.truncate(r.text.trim_end_matches([' ', '\n']).len());
        if !r.text.is_empty() {
            break;
        }
    }
    out.retain(|r| !r.text.is_empty() || r.fmt.sdt.is_some() || r.fmt.footnote.is_some());
    std::borrow::Cow::Owned(out)
}

/// Text that is written as a paragraph, with `{empty}` where a line of it would be read as
/// something else ([`looks_like_block`]), and in the middle of a `::` or `;;` that would make a
/// list of terms. `first` says whether the first line stands at the start of its line
fn guard_lines(text: &str, first: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for (k, line) in text.split('\n').enumerate() {
        if k > 0 {
            out.push('\n');
        }
        // `[.role]#[text#]` is read as a line of attributes. A mark after `{empty}` is not read as a
        // mark (`}` stands before it), so the guard goes to the end there
        let role = line.starts_with("[.") && line.split_once(']').is_some_and(|(_, t)| t.starts_with(['#', '*', '_', '`']));
        let guard = (k > 0 || first) && looks_like_block(line, k == 0);
        if guard && !role {
            out.push_str(EMPTY_PARA);
        }
        let b = line.as_bytes();
        let mut from = 0;
        for i in 1..b.len() {
            let pair = b[i] == b[i - 1] && matches!(b[i], b':' | b';');
            if pair && matches!(b.get(i + 1), None | Some(b' ') | Some(b'\t')) {
                out.push_str(&line[from..i]);
                out.push_str(EMPTY_PARA);
                from = i;
            }
        }
        out.push_str(&line[from..]);
        if guard && role {
            out.push_str(EMPTY_PARA);
        }
    }
    out
}

/// **その `.` は略語の点か。**
///
/// 「Dr. Smith」の `.` の後ろは空白と大文字ですが、文の終わりではありません。
/// 頭文字1文字(`J. R. R.`)も同じです。ここで切ると、1つの名前が2行に
/// 割れます(2026-08-18 に見本で見つけました)。
fn after_abbrev(before: &[char]) -> bool {
    let word: String = before
        .iter()
        .rev()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if word.len() == 1 {
        return true; // 頭文字
    }
    const ABBREVS: &[&str] = &[
        "Dr", "Mr", "Mrs", "Ms", "Prof", "Sr", "Jr", "St", "vs", "etc", "Fig", "No", "Vol",
        "Inc", "Ltd", "Co", "Corp", "Ave", "Rd", "approx", "cf", "al",
    ];
    ABBREVS.iter().any(|x| x.eq_ignore_ascii_case(&word))
}

/// **1つの段落を、文ごとの行に切ります。**
///
/// 切るのは `。` `!` `?` の後ろです。欧文の `.` は、後ろが**空白と大文字**の
/// ときだけ切ります(`Dr.` や `example.com` で切らないため)。
///
/// `[…]` の中と `` ` `` で囲んだ中では切りません。脚注(`footnote:[…]`)の
/// 文にも `。` が入るので、そこで切ると書き方が壊れます。
fn split_sentences(s: &str) -> Vec<String> {
    let b: Vec<char> = s.chars().collect();
    let mut out: Vec<String> = Vec::new();
    let mut now = String::new();
    let mut depth = 0i32;
    let mut mono = false;
    // **強調の途中では切りません**(2026-08-18)。`*太字。*` の中で切ると
    // 印が片方だけの行になり、次に開いたとき別の意味になります
    // (README を自分のエンジンに通して見つけました)
    let mut bold = false;
    let mut italic = false;
    // Inside of `[.role]#…#`
    let mut hash = false;
    // The second letter of `**`, `__` or `##`, which is one mark
    let mut second = false;
    let mut escaped = false;
    for (i, c) in b.iter().enumerate() {
        now.push(*c);
        if std::mem::take(&mut second) {
            continue;
        }
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' => {
                escaped = true; // `\*` は字の `*`
                continue;
            }
            '`' => mono = !mono,
            '[' if !mono => depth += 1,
            ']' if !mono => depth = (depth - 1).max(0),
            '*' | '_' if !mono && depth == 0 => {
                let on = if *c == '*' { &mut bold } else { &mut italic };
                *on = !*on;
                second = b.get(i + 1) == Some(c);
            }
            '#' if !mono && depth == 0 && (hash || i > 0 && b[i - 1] == ']') => {
                hash = !hash;
                second = b.get(i + 1) == Some(c);
            }
            _ => {}
        }
        if depth > 0 || mono || bold || italic || hash {
            continue;
        }
        let cut = match c {
            // A space after it would be lost at the line end (Japanese lines are joined without one)
            '。' | '！' | '？' => b.get(i + 1).is_none_or(|n| !n.is_whitespace()),
            '.' => {
                matches!(
                    (b.get(i + 1), b.get(i + 2)),
                    (Some(' '), Some(next_of)) if next_of.is_ascii_uppercase() || *next_of == '('
                ) && !after_abbrev(&b[..i])
            }
            _ => false,
        };
        // 行末の `.` の後ろの空白は落とす(次の行の頭には要らない)
        if cut && i + 1 < b.len() {
            out.push(std::mem::take(&mut now));
            if b.get(i + 1) == Some(&' ') {
                // 欧文の切れ目。空白は捨てて、読むときに継ぎ目で足し直す
            }
        }
    }
    if !now.is_empty() {
        out.push(now);
    }
    // **2行目からの頭の空白だけ**落とします(欧文の切れ目のぶん)。
    // 1行目の空白は書いた人の字なので残します
    out.into_iter()
        .enumerate()
        .map(|(i, x)| if i == 0 { x } else { x.trim_start_matches([' ', '\t']).to_string() })
        .filter(|x| !x.is_empty())
        .collect()
}

/// この run の**次に来る字**(囲みの外の字を見るため)
/// run の並び → インラインの印つきの1行
pub(crate) fn runs_text(runs: &[Run], doc: &Document) -> String {
    let given = runs;
    let written = written_fields(runs);
    let joined = joined_links(&written);
    let same = same_marks_joined(&joined, false);
    let runs: &[Run] = &same;
    if runs.len() > MAX_FORMAT_CHANGES && format_changes(runs) > MAX_FORMAT_CHANGES {
        // Too many changes for a diff to be read: the text only, in one run
        let key = given.as_ptr() as usize;
        WRITING.with(|w| {
            let mut w = w.borrow_mut();
            if w.1.insert(key) {
                w.0.text_only_paragraphs += 1;
            }
        });
        let text: String = runs.iter().map(|r| r.text.as_str()).collect();
        let plain = [Run { text, size_pt: None, font: None, fmt: CharFormat::default() }];
        return runs_text_marked(&plain, doc);
    }
    runs_text_marked(runs, doc)
}

/// The runs that AsciiDoc writes with the same marks as one run each. With `spaces_out`, the
/// spaces at the edge of bold and italic text stand outside of the marks
fn same_marks_joined(runs: &[Run], spaces_out: bool) -> std::borrow::Cow<'_, [Run]> {
    let alone = |r: &Run| r.text.is_empty() || r.fmt.footnote.is_some() || r.fmt.sdt.is_some() || r.fmt.field.is_some()
        || r.fmt.ruby.is_some() || internal_anchor(r).is_some();
    if runs.len() < 2 && runs.iter().all(|r| !r.fmt.bold && !r.fmt.italic) {
        return std::borrow::Cow::Borrowed(runs);
    }
    // Cut the spaces off the bold and italic runs
    let mut cut: Vec<(Run, bool)> = Vec::with_capacity(runs.len());
    for r in runs {
        if !spaces_out || alone(r) || r.fmt.link.is_some() || !(r.fmt.bold || r.fmt.italic) {
            let space = spaces_out && !alone(r) && r.fmt.link.is_none() && r.text.chars().all(char::is_whitespace);
            cut.push((r.clone(), space));
            continue;
        }
        let t = &r.text;
        let head = t.len() - t.trim_start().len();
        let tail = if head == t.len() { t.len() } else { t.trim_end().len() };
        for (part, space) in [(&t[..head], true), (&t[head..tail], false), (&t[tail..], true)] {
            if !part.is_empty() {
                cut.push((Run { text: part.to_string(), ..r.clone() }, space));
            }
        }
    }
    let mut out: Vec<Run> = Vec::with_capacity(cut.len());
    // Spaces that alone are bold: `** **` at the start of a line would be an item of a list
    let whole: Vec<(CharFormat, bool)> = cut.iter()
        .map(|(r, _)| (crate::inline::carried(&r.fmt), !alone(r) && r.fmt.link.is_none() && r.text.chars().all(char::is_whitespace)))
        .collect();
    for i in 0..cut.len() {
        let (mut r, space) = (cut[i].0.clone(), cut[i].1);
        // (a tab and the spaces around it are runs of their own in a file)
        let ends = |w: &&(CharFormat, bool)| w.0 != whole[i].0 || !w.1;
        let same = |w: Option<&(CharFormat, bool)>| w.is_some_and(|w| w.0 == whole[i].0);
        if !spaces_out && whole[i].1 && !same(whole[..i].iter().rev().find(ends)) && !same(whole[i + 1..].iter().find(ends)) {
            r.fmt.bold = false;
            r.fmt.italic = false;
        }
        if space {
            let next = cut[i + 1..].iter().find(|c| !c.1).map(|c| &c.0.fmt);
            let before = cut[..i].iter().rev().find(|c| !c.1).map(|c| &c.0.fmt);
            let both = |f: fn(&CharFormat) -> bool| before.is_some_and(f) && next.is_some_and(f);
            r.fmt.bold = both(|f| f.bold);
            r.fmt.italic = both(|f| f.italic);
        }
        match out.last_mut() {
            Some(l) if !alone(l) && !alone(&r) && crate::inline::carried(&l.fmt) == crate::inline::carried(&r.fmt) => l.text.push_str(&r.text),
            _ => out.push(r),
        }
    }
    std::borrow::Cow::Owned(out)
}

/// The marks are single where AsciiDoc can read them, double where they do not read back, and
/// left out where neither does: the letters come before the format
fn runs_text_marked(runs: &[Run], doc: &Document) -> String {
    let (single, score) = marked(runs, doc, false, Pass::None);
    if score == (0, 0) {
        return single;
    }
    let (mut best, mut score) = (single, score);
    let out = same_marks_joined(runs, true);
    for (runs, all_double) in [(runs, true), (&out[..], false), (&out[..], true)] {
        let (text, other) = marked(runs, doc, all_double, Pass::None);
        if other < score {
            (best, score) = (text, other);
        }
        if score == (0, 0) {
            return best;
        }
    }
    let is_mark = |c: char| "*_`#".contains(c);
    for (pass, there) in [
        (Pass::Edges, out.iter().any(|r| r.text.starts_with(is_mark) || r.text.ends_with(is_mark))),
        (Pass::All, out.iter().any(|r| r.text.contains(is_mark))),
    ] {
        for all_double in [false, true] {
            if !there {
                continue;
            }
            let (text, other) = marked(&out, doc, all_double, pass);
            if other < score {
                (best, score) = (text, other);
            }
            if score == (0, 0) {
                return best;
            }
        }
    }
    if score.0 == 0 || runs.iter().any(|r| r.fmt.footnote.is_some() || r.fmt.sdt.is_some() || r.fmt.field.is_some() || r.fmt.ruby.is_some() || r.fmt.link.is_some() || internal_anchor(r).is_some()) {
        return best;
    }
    let text: String = runs.iter().map(|r| r.text.as_str()).collect();
    let (plain, bare) = marked(&[Run { text, size_pt: None, font: None, fmt: CharFormat::default() }], doc, false, Pass::None);
    if bare.0 < score.0 { plain } else { best }
}

/// Which letters that are themselves marks (`*`, `_`, `` ` ``, `#`) are written as `++*++`: a mark
/// beside them or behind them in the line would take them for its own
#[derive(Clone, Copy, PartialEq)]
enum Pass {
    None,
    /// Those at the edge of a run (`Sold*` in bold)
    Edges,
    All,
}

/// The line of `runs`, and how far it is from them when it is read again
fn marked(runs: &[Run], doc: &Document, all_double: bool, pass: Pass) -> (String, (usize, usize)) {
    // **書いた行を読み直して、意図と違う所だけ `\` を足します。**
    // 本家の `\` は「次の印は字です」の意味で、印として読まれない所に
    // 付けると `\` がそのまま読者に見えます(2026-09-02)
    crate::inline::settle_scored(&marked_src(runs, doc, all_double, pass), runs)
}

/// The text of [`marked`] before the `\` are put in
fn marked_src(runs: &[Run], doc: &Document, all_double: bool, pass: Pass) -> String {
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Span {
        Bold,
        Italic,
        Mono,
    }
    const SPANS: [Span; 3] = [Span::Bold, Span::Italic, Span::Mono];
    let has = |r: &Run, k: Span| match k {
        Span::Bold => r.fmt.bold,
        Span::Italic => r.fmt.italic,
        Span::Mono => r.fmt.style_id.as_deref() == Some(MONO),
    };
    // 囲みの終わり(start から先で、その書式を持たない最初の run の番号)
    let end_of = |start: usize, k: Span| {
        runs[start..].iter().position(|x| !has(x, k)).map_or(runs.len(), |n| start + n)
    };
    // その run を書いたとき最初に出る字(マクロなら頭の字)
    let first_char = |r: &Run| -> Option<char> {
        if r.fmt.footnote.is_some() || r.fmt.sdt.is_some() {
            Some('f')
        } else if r.fmt.field.is_some() || internal_anchor(r).is_some() {
            Some('<')
        } else if r.fmt.ruby.is_some() {
            Some('r')
        } else if r.fmt.link.is_some() {
            Some('h')
        } else {
            r.text.chars().next()
        }
    };
    let is_char = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric());
    let is_space = |c: Option<char>| c.is_some_and(|c| c.is_whitespace());
    // **印を1つにするか2つにするかは、囲みの外の字と中身の端で決まります。**
    // 本家は一重の印を、外側の隣が字のときと、中身が空白で始まるか
    // 終わるときに印として読みません(2026-08-18。2026-09-02 に本家の
    // `QUOTE_SUBS` を写して条件を揃えた)。開くときと閉じるときで数が
    // 違うと対にならないので、開く前に閉じた先まで見て決めます
    let should_double = |before: Option<char>, start: usize, k: Span| -> bool {
        let end = end_of(start, k);
        let after = runs.get(end).and_then(first_char);
        let first = runs[start].text.chars().next();
        let last = runs[end - 1].text.chars().last();
        all_double || is_char(before) || is_char(after) || is_space(first) || is_space(last)
    };
    let mark_of = |k: Span, double: bool| match (k, double) {
        (Span::Bold, true) => "**",
        (Span::Bold, false) => "*",
        (Span::Italic, true) => "__",
        (Span::Italic, false) => "_",
        (Span::Mono, true) => "``",
        (Span::Mono, false) => "`",
    };
    let mut s = String::new();
    // いま開いている囲み(開いた順。閉じるのは逆順)
    let mut stack: Vec<(Span, bool)> = Vec::new();
    let mut next = 0;
    for (ri, r) in runs.iter().enumerate() {
        if ri < next {
            continue;
        }
        // The pieces of one link with their own formats: `URL[text *bold*]`
        let link_end = runs[ri..].iter().position(|x| r.fmt.link.is_none() || x.fmt.link != r.fmt.link || !in_link_text(x)).map_or(runs.len(), |n| ri + n);
        if link_end > ri + 1 {
            while let Some((k, dbl)) = stack.pop() {
                s.push_str(mark_of(k, dbl));
            }
            let inner: Vec<Run> = runs[ri..link_end].iter().map(|x| {
                let mut x = x.clone();
                x.fmt.link = None;
                x.text = x.text.replace(']', "\\]");
                x
            }).collect();
            let url = r.fmt.link.as_deref().unwrap_or_default();
            let bare = ["https://", "http://", "file://", "ftp://", "irc://"].iter().any(|sc| url.starts_with(sc))
                && s.chars().last().is_none_or(|c| " \t\n>()[];\"'".contains(c));
            s.push_str(&format!("{}{url}[{}]", if bare { "" } else { "link:" }, marked_src(&inner, doc, all_double, pass)));
            next = link_end;
            continue;
        }
        let want: Vec<Span> = SPANS.iter().copied().filter(|&k| has(r, k)).collect();
        // **閉じるのは開いた逆順です**(本家と同じ入れ子)。途中の物を
        // 閉じるときは上の物も一度閉じて、続くなら開き直します
        while stack.iter().any(|(k, _)| !want.contains(k)) {
            let (k, dbl) = stack.pop().expect("空でない");
            s.push_str(mark_of(k, dbl));
        }
        // **A role is attached to a mark that opens and closes inside this run**
        // (`[.path]_径路_`, the way AsciiDoc itself writes it). We look at italic
        // first, then bold; if neither is set we use the `[.名前]#字#` form
        // (2026-09-02).
        // **Underline and strikethrough use AsciiDoc's built-in roles**
        // (`underline` / `line-through`), decided on 2026-09-11. If there is a
        // character style name, join it with `.`.
        let role_s: Option<String> = {
            let mut names: Vec<&str> = Vec::new();
            // (`footnote:[]` says itself what it is)
            if let Some(n) = r.fmt.style_id.as_deref().filter(|n| *n != MONO && r.fmt.footnote.is_none()) {
                names.push(n);
            }
            if r.fmt.underline {
                names.push("underline");
            }
            if r.fmt.strike {
                names.push("line-through");
            }
            (!names.is_empty()).then(|| names.join("."))
        };
        let role = role_s.as_deref();
        let opens_alone = |k: Span| {
            want.contains(&k) && !stack.iter().any(|(q, _)| *q == k) && end_of(ri, k) == ri + 1
        };
        let role_on_mark: Option<Span> = match role {
            Some(_) if opens_alone(Span::Italic) => Some(Span::Italic),
            Some(_) if opens_alone(Span::Bold) => Some(Span::Bold),
            _ => None,
        };
        for k in SPANS {
            if want.contains(&k) && !stack.iter().any(|(q, _)| *q == k) {
                let dbl = should_double(s.chars().last(), ri, k);
                if role_on_mark == Some(k) {
                    s.push_str(&format!("[.{}]", role.unwrap_or_default()));
                }
                s.push_str(mark_of(k, dbl));
                stack.push((k, dbl));
            }
        }
        // 脚注の印(字を持たない run)
        if let Some(fr) = &r.fmt.footnote {
            if let Some(fnote) = doc.footnotes.iter().find(|f| f.id == fr.id && f.endnote == fr.endnote) {
                let text: String = fnote
                    .paragraphs
                    .iter()
                    .flat_map(|p| p.runs.iter())
                    .map(|r| r.text.as_str())
                    .collect();
                s.push_str(&format!("footnote:[{text}]"));
            }
            continue;
        }
        // A link to a bookmark of the document (`w:hyperlink w:anchor`) is written
        // as an AsciiDoc cross reference with its own text, `<<anchor,text>>`.
        // It reads back as a cross reference, which is the same jump
        let xref_name: Option<String> = r.fmt.field.as_ref().map(|f| f.name.clone())
            .or_else(|| internal_anchor(r).map(str::to_string));
        if let Some(name) = xref_name {
            let f = crate::RefField { name, page: false };
            // 参照。字が名前と同じなら `<<名前>>`、違えば `<<名前,字>>`
            let _ = f.page;
            // URL やパスの形の名前(`://` `.` `/` `#` を含む)は `xref:名前[字]` で
            // 書きます。`<<URL>>` は本家がリンクに読み、`<<page.adoc,字>>` は
            // 別の文書への参照として読まれないためです(2026-09-02 に本家の
            // 手引き 176 枚で退行して分かった)
            if f.name.contains(['/', '.', '#', ':', '{']) {
                let text = if r.text == f.name { String::new() } else { esc(&r.text) };
                s.push_str(&format!("xref:{}[{}]", esc(&f.name), text));
            } else if r.text.is_empty() || r.text == f.name {
                s.push_str(&format!("<<{}>>", esc(&f.name)));
            } else {
                s.push_str(&format!("<<{},{}>>", esc(&f.name), esc(&r.text)));
            }
            continue;
        }
        // 上付き・下付きは**意味**(x² / H₂O)。AsciiDoc の標準の印。
        // 中に空白があるときは `^+字+^` と passthrough で包みます(本家は
        // 上付きの中に空白を許さない)
        let (sup, sub) = (r.fmt.superscript, r.fmt.subscript);
        let padded = r.text.chars().any(char::is_whitespace);
        let (sup_open, sup_close) = match (sup, sub, padded) {
            (true, _, true) => ("^+", "+^"),
            (true, _, false) => ("^", "^"),
            (_, true, true) => ("~+", "+~"),
            (_, true, false) => ("~", "~"),
            _ => ("", ""),
        };
        s.push_str(sup_open);
        // **文字単位のスタイル**(2026-08-16)は AsciiDoc の役割の書き方
        // `[.名前]#字#`。蛍光ペンは本家のマーク `#字#`(色は運びません)。
        // 前後が字か、中身の端が空白なら二重の印
        let before = s.chars().last();
        let after = runs.get(ri + 1).and_then(first_char);
        let dbl = all_double || is_char(before)
            || is_char(after)
            || is_space(r.text.chars().next())
            || is_space(r.text.chars().last());
        let (open, close) = match role {
            Some(_) if role_on_mark.is_some() => (String::new(), ""),
            // リンクの役割は `[字,role=名前]` に入れる(下で書く)
            Some(_) if r.fmt.link.is_some() => (String::new(), ""),
            Some(n) if dbl => (format!("[.{n}]##"), "##"),
            Some(n) => (format!("[.{n}]#"), "#"),
            None if r.fmt.highlight.is_some() && dbl => ("##".to_string(), "##"),
            None if r.fmt.highlight.is_some() => ("#".to_string(), "#"),
            None => (String::new(), ""),
        };
        s.push_str(&open);
        if let Some(sdt) = &r.fmt.sdt {
            s.push_str(&field_src(sdt));
        } else if let Some(ruby) = &r.fmt.ruby {
            s.push_str(&format!("ruby:{}[{}]", esc(&r.text), ruby));
        } else if let Some(url) = &r.fmt.link {
            // **前が字なら `link:` を付けます。** 本家は `表計算https://…[名]` を
            // リンクとして読みません(2026-08-18 に本家で確かめました)。
            // 裸の URL は、直前が行頭・空白・`<>()[];"'` のときだけリンクに
            // なるので、それ以外は `link:` を付けます
            let prev = s.chars().last();
            // 直前が `<` なら裸で書かない(`<URL>` の形に読まれて `<` が消える)
            let bare_ok = prev.is_none_or(|c| {
                // (a full-width space or bracket before it does not make a link in Asciidoctor)
                matches!(c, ' ' | '\t' | '\n' | '>' | '(' | ')' | '[' | ']' | ';' | '"' | '\'')
            });
            // 裸の URL は後ろの字を飲み込むので、次が空白か `,.?!);:` のときだけ裸で書く
            let next = runs.get(ri + 1).and_then(first_char);
            let next_ok = next.is_none_or(|c| c.is_whitespace() || matches!(c, ',' | '.' | '?' | '!' | ')' | ';' | ':'));
            let url_tail_ok = !url.ends_with([',', '.', '?', '!', ')', ';', ':']);
            // An address with no scheme (`../en/x.adoc`, `#part`) is a link only as `link:`
            let has_scheme = ["https://", "http://", "file://", "ftp://", "irc://"].iter().any(|sc| url.starts_with(sc));
            let head = if !bare_ok || !has_scheme { "link:" } else { "" };
            // 対象が空なら `link:[字]` の形しかありません
            let head = if url.is_empty() { "link:" } else { head };
            if r.text == *url && role.is_none() {
                // 字と URL が同じなら裸で書く(本家の `class="bare"` と同じ)
                if bare_ok && next_ok && url_tail_ok && !url.is_empty() && !url.contains(['[', ']']) {
                    s.push_str(url);
                } else {
                    s.push_str(&format!("{head}{url}[]"));
                }
            } else {
                // `]` は `\]` に逃がし、`\` は passthrough で包む(`\]` と紛れないように)
                let text = if r.text == *url {
                    String::new()
                } else {
                    esc(&r.text.replace('\\', "+\\+").replace(']', "\\]"))
                };
                let text = if text.contains('=') || (role.is_some() && text.contains(',')) {
                    format!("\"{text}\"")
                } else {
                    text
                };
                match role {
                    Some(n) if text.is_empty() => s.push_str(&format!("{head}{url}[role={n}]")),
                    Some(n) => s.push_str(&format!("{head}{url}[{text},role={n}]")),
                    None => s.push_str(&format!("{head}{url}[{text}]")),
                }
            }
        } else if pass == Pass::All {
            let is_mark = |c: char| "*_`#".contains(c);
            let mut rest = r.text.as_str();
            while let Some(at) = rest.find(is_mark) {
                let end = rest[at..].find(|c| !is_mark(c)).map_or(rest.len(), |n| at + n);
                s.push_str(&format!("{}++{}++", esc(&rest[..at]), &rest[at..end]));
                rest = &rest[end..];
            }
            s.push_str(&esc(rest));
        } else if pass == Pass::Edges {
            let is_mark = |c: char| "*_`#".contains(c);
            let head = r.text.len() - r.text.trim_start_matches(is_mark).len();
            let tail = r.text.trim_end_matches(is_mark).len().max(head);
            for (part, pass) in [(&r.text[..head], true), (&r.text[head..tail], false), (&r.text[tail..], true)] {
                match (part.is_empty(), pass) {
                    (true, _) => {}
                    (_, true) => s.push_str(&format!("++{part}++")),
                    _ => s.push_str(&esc(part)),
                }
            }
        } else {
            s.push_str(&esc(&r.text));
        }
        s.push_str(close);
        s.push_str(sup_close);
    }
    while let Some((k, dbl)) = stack.pop() {
        s.push_str(mark_of(k, dbl));
    }
    s
}

/// 本文の字の中の、印にもなりうる字に仮の字を付ける。
/// 本物に戻して `\` を足すかどうか決めるのは [`crate::inline::settle_scored`]
fn esc(t: &str) -> String {
    t.chars().map(crate::inline::twin).collect()
}

/// The bookmark a run links to inside the document: a link with a
/// `w:anchor` and no external target (ECMA-376 17.16.22)
fn internal_anchor(r: &Run) -> Option<&str> {
    if r.fmt.link.is_some() {
        return None;
    }
    r.fmt.link_attrs.as_deref().and_then(|a| a.anchor.as_deref()).filter(|a| !a.is_empty())
}

/// 記入欄の `[…]` の中身 → (表示名, 種類, 選択肢)。
///
/// 種類の名前は日本語で書きます。知らない名前は**文字の欄として扱い、
/// 黙って捨てません**(表示名の一部として残ります)。
pub(crate) fn parse_field(s: &str) -> (String, crate::doc::SdtKind, Vec<String>) {
    use crate::doc::SdtKind as K;
    let mut items = Vec::new();
    let (alias, rest) = match s.split_once(',') {
        Some((a, r)) => (a.trim().to_string(), r.trim()),
        None => (s.trim().to_string(), ""),
    };
    if let Some(list) = rest.strip_prefix("選ぶ:").or_else(|| rest.strip_prefix("打てる選ぶ:")) {
        items = list.split('|').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
        let k = if rest.starts_with("打てる選ぶ") { K::Combo } else { K::Dropdown };
        return (alias, k, items);
    }
    let kind = match rest {
        "複数行" => K::Complex,
        "チェック" => K::Checkbox,
        "ラジオ" => K::Radio,
        "日付" => K::Date,
        "メール" => K::Email,
        "電話" => K::Phone,
        "画像" => K::Picture,
        "署名" => K::Signature,
        _ => K::Text,
    };
    // 知らない種類は表示名に戻します(黙って落とさない)
    let alias = if kind == K::Text && !rest.is_empty() && rest != "文字" {
        format!("{alias},{rest}")
    } else {
        alias
    };
    (alias, kind, items)
}

/// Whether a form field has nothing filled in: it is blank, shows its hint (`w:showingPlcHdr`,
/// ECMA-376 17.5.2.39) or its own name, is a box that is not ticked, or is a place for a picture
fn is_blank_field(sdt: &crate::doc::Sdt, raw: Option<&crate::doc::SdtRaw>, text: &str) -> bool {
    use crate::doc::SdtKind as K;
    let text = text.trim();
    let hint = raw.is_some_and(|r| {
        r.pr.find("<w:showingPlcHdr").is_some_and(|i| {
            let tag = &r.pr[i..i + r.pr[i..].find('>').unwrap_or(r.pr.len() - i)];
            !["\"0\"", "\"false\"", "\"off\""].iter().any(|v| tag.contains(v))
        })
    });
    text.is_empty()
        || hint
        || text == sdt.alias.trim()
        || text == sdt.tag.trim()
        || match sdt.kind {
            K::Picture => true,
            K::Checkbox | K::Radio => matches!(text, "☐" | "□" | "○" | "◯"),
            _ => false,
        }
}

/// The runs as they are written to AsciiDoc and HTML: a form field with nothing filled in is one
/// run without text (it is written as a field), and one that is filled in is its text, as
/// ordinary text. The text was left out of the file before
pub fn written_fields(runs: &[Run]) -> std::borrow::Cow<'_, [Run]> {
    if runs.iter().all(|r| r.fmt.sdt.is_none()) {
        return std::borrow::Cow::Borrowed(runs);
    }
    let uid = |r: &Run| r.fmt.sdt_raw.as_ref().map(|x| x.uid);
    let mut out = Vec::with_capacity(runs.len());
    let mut i = 0;
    while i < runs.len() {
        let Some(sdt) = runs[i].fmt.sdt.as_deref() else {
            out.push(runs[i].clone());
            i += 1;
            continue;
        };
        // The runs of one field. Two fields without text side by side are two fields
        let mut j = i + 1;
        while j < runs.len()
            && runs[j].fmt.sdt.as_deref() == Some(sdt)
            && uid(&runs[j]) == uid(&runs[i])
            && (uid(&runs[i]).is_some() || !(runs[i].text.is_empty() && runs[j].text.is_empty()))
        {
            j += 1;
        }
        let text: String = runs[i..j].iter().map(|r| r.text.as_str()).collect();
        // Word's templates put their sentences into controls named after them ("Due date:"). Such a
        // name is no name of a field: the sentence is written
        let sentence = matches!(sdt.kind, crate::doc::SdtKind::Text | crate::doc::SdtKind::Complex)
            && !text.trim().is_empty()
            && [&sdt.tag, &sdt.alias].iter().any(|n| n.contains([':', ':', '。', '<', '>', '[', ']', '\n']));
        if !sentence && is_blank_field(sdt, runs[i].fmt.sdt_raw.as_deref(), &text) {
            let mut r = runs[i].clone();
            r.text.clear();
            // The character style of the hint (grey letters) is not the field's
            r.fmt.style_id = None;
            out.push(r);
        } else {
            out.extend(runs[i..j].iter().cloned().map(|mut r| {
                r.fmt.sdt = None;
                r.fmt.sdt_raw = None;
                r
            }));
        }
        i = j;
    }
    std::borrow::Cow::Owned(out)
}

/// Whether a piece of a link can stand in `URL[…]` with marks of its own: `=` there would make
/// the text a list of attributes, and a role has its own `[…]`
fn in_link_text(r: &Run) -> bool {
    !r.text.is_empty() && !r.text.contains('=') && !r.fmt.underline && !r.fmt.strike && !r.fmt.superscript && !r.fmt.subscript
        && r.fmt.highlight.is_none() && r.fmt.style_id.as_deref().is_none_or(|n| n == MONO)
        && r.fmt.field.is_none() && r.fmt.footnote.is_none() && r.fmt.ruby.is_none() && r.fmt.sdt.is_none()
}

/// The runs with the pieces of one link made one run (Word cuts the entry of a table of contents
/// into the text, a tab and the page number, and each of them was a link of its own)
fn joined_links(runs: &[Run]) -> std::borrow::Cow<'_, [Run]> {
    // Pieces of a link to a page that differ in bold, italic or code stay apart
    // (`marked` writes them into one link)
    let apart = |a: &Run, b: &Run| a.fmt.link.is_some() && crate::inline::carried(&a.fmt) != crate::inline::carried(&b.fmt)
        && in_link_text(a) && in_link_text(b);
    let same = |a: &Run, b: &Run| {
        let plain = |r: &Run| !r.text.is_empty() && r.fmt.field.is_none() && r.fmt.footnote.is_none() && r.fmt.ruby.is_none() && r.fmt.sdt.is_none();
        plain(a) && plain(b) && a.fmt.link == b.fmt.link && internal_anchor(a) == internal_anchor(b)
            && (a.fmt.link.is_some() || internal_anchor(a).is_some()) && !apart(a, b)
    };
    if !runs.windows(2).any(|w| same(&w[0], &w[1])) {
        return std::borrow::Cow::Borrowed(runs);
    }
    let mut out: Vec<Run> = Vec::with_capacity(runs.len());
    for r in runs {
        match out.last_mut() {
            Some(l) if same(l, r) => l.text.push_str(&r.text),
            _ => out.push(r.clone()),
        }
    }
    std::borrow::Cow::Owned(out)
}

/// 記入欄 → `field:…[…]` の字。読み手と対になります。
fn field_src(s: &crate::doc::Sdt) -> String {
    use crate::doc::SdtKind as K;
    let mut o = format!("field:{}[{}", s.tag, s.alias);
    match s.kind {
        K::Text => {}
        K::Dropdown => o.push_str(&format!(",選ぶ:{}", s.items.join("|"))),
        K::Combo => o.push_str(&format!(",打てる選ぶ:{}", s.items.join("|"))),
        K::Complex => o.push_str(",複数行"),
        K::Checkbox => o.push_str(",チェック"),
        K::Radio => o.push_str(",ラジオ"),
        K::Date => o.push_str(",日付"),
        K::Email => o.push_str(",メール"),
        K::Phone => o.push_str(",電話"),
        K::Picture => o.push_str(",画像"),
        K::Signature => o.push_str(",署名"),
    }
    o.push(']');
    o
}

/// 表の中の空行の印。`a|`(AsciiDoc として組むセル)の中では**段落の
/// 切れ目**になります。本文に出ない字なので、中身と紛れません。
const TABLE_BLANK_ROW: &str = "\u{0}";

/// Stands on both sides of the number of a table in a cell while the text of the cell is put
/// together or taken apart. The character does not come out in a file
const TABLE_IN_CELL: char = '\u{2}';

/// 空の段落の書き方(本家の作法)。空行を並べても1つの切れ目にまとまるので、
/// **何行あったか**を残すにはこれを置きます。
const EMPTY_PARA: &str = "{empty}";

/// **このセルの字は式か。**
///
/// 表計算の式(`=SUM(B2:B4)`)は、セルの中の書き方(太字・斜体)として
/// 読んではいけません。`=A2*B2*C2` の `*B2*` を太字と読むと、印が消えて
/// `A2B2C2` という別の式になり、**黙って `#NAME?` に化けます**
/// (2026-08-19 に実際に踏みました)。
///
/// セルの中の見出し(`= 見出し` `== 見出し`)と見分けるのは**空白**です。
/// 式は `=` の後ろに空白を置きません。
///
/// 読みと書きの両方がこの1つの決めを見ます — 2箇所に書くと必ずずれます。
pub use book::is_formula_cell;

/// そのセルの格子の列(左のセルの span の和)
pub(crate) fn grid_col(row: &[Cellbox], k: usize) -> usize {
    row[..k].iter().map(|c| c.span()).sum()
}

/// 縦結合の始まりが呑む行数(自分+下の Continue の数)。
///
/// **HTML の書き出しも同じ数え方を使います**([`crate::html_write`])。
/// 結合の数え方が2箇所にあると、adoc と HTML で表の形が違ってきます。
pub(crate) fn vspan_of(t: &Table, ri: usize, col: usize) -> u8 {
    let mut n = 1u8;
    for row in &t.rows[ri + 1..] {
        let hit = row
            .iter()
            .enumerate()
            .find(|(k, _)| grid_col(row, *k) == col)
            .map(|(_, c)| c.v_merge == VMerge::Continue)
            .unwrap_or(false);
        if hit {
            n += 1;
        } else {
            break;
        }
    }
    n
}

/// The rows of a table as one paragraph each, the cells with a space between them: for a place
/// that cannot hold a table (a table in a table in a table; a cell of a Markdown table)
pub(crate) fn rows_as_paragraphs(t: &Table) -> Vec<Paragraph> {
    let mut out = Vec::new();
    for row in &t.rows {
        let mut runs: Vec<Run> = Vec::new();
        for p in row.iter().flat_map(|c| &c.paragraphs) {
            let inner = p.nested.as_deref().map(rows_as_paragraphs);
            for q in inner.as_deref().unwrap_or(std::slice::from_ref(p)) {
                if q.runs.iter().all(|r| r.text.is_empty() && r.fmt.sdt.is_none() && r.fmt.footnote.is_none()) {
                    continue;
                }
                if !runs.is_empty() {
                    runs.push(Run { text: " ".into(), size_pt: None, font: None, fmt: CharFormat::default() });
                }
                runs.extend(q.runs.iter().cloned());
            }
        }
        if !runs.is_empty() {
            out.push(Paragraph { runs, line_spacing: 1.0, ..Default::default() });
        }
    }
    out
}

/// A table in a cell, as AsciiDoc writes it: `!===` round it and `!` before each cell. AsciiDoc
/// has no third level, so a table inside this one is written as its text, a paragraph for a row
fn nested_table_src(t: &Table, doc: &Document) -> String {
    let mut t = t.clone();
    t.role = None;
    t.title = None;
    for c in t.rows.iter_mut().flatten() {
        if c.paragraphs.iter().any(|p| p.nested.is_some()) {
            c.paragraphs = std::mem::take(&mut c.paragraphs)
                .into_iter()
                .flat_map(|p| p.nested.as_deref().map(rows_as_paragraphs).unwrap_or_else(|| vec![p]))
                .collect();
        }
    }
    let mut s = String::new();
    write_table(&mut s, &t, doc);
    let mut out = String::with_capacity(s.len());
    let mut it = s.trim_end().chars();
    while let Some(c) = it.next() {
        match c {
            '\\' => {
                out.push(c);
                out.extend(it.next());
            }
            '|' => out.push('!'),
            '!' => out.push_str("\\!"),
            c => out.push(c),
        }
    }
    out
}

/// A line of a table in a cell in the form of an ordinary table (`!` → `|`), the reverse of
/// [`nested_table_src`]
fn nested_line(l: &str) -> String {
    let mut out = String::with_capacity(l.len());
    let mut it = l.chars();
    while let Some(c) = it.next() {
        match c {
            '\\' => match it.next() {
                Some('!') => out.push('!'),
                n => {
                    out.push(c);
                    out.extend(n);
                }
            },
            '!' => out.push('|'),
            c => out.push(c),
        }
    }
    out
}

fn is_nested_table_delim(t: &str) -> bool {
    t.starts_with("!===") && t[1..].chars().all(|c| c == '=')
}

/// Reads the table that starts at the first of `lines` (its `[cols=]` line or `!===`): the table
/// and how many lines it takes. `None` when no whole table starts there
fn parse_nested_table(lines: &[&str], doc: &mut Document, fresh_note: &mut usize) -> Option<(Table, usize)> {
    let ratio = cols_of(lines.first()?);
    let open = usize::from(ratio.is_some());
    if !is_nested_table_delim(lines.get(open)?.trim()) {
        return None;
    }
    let body = &lines[open + 1..];
    let n = body.iter().position(|l| is_nested_table_delim(l.trim()))?;
    let body: Vec<String> = body[..n].iter().map(|l| nested_line(l)).collect();
    let mut rows: Vec<&str> = body.iter().map(String::as_str).collect();
    // A blank line after the first row makes it the header row; one before it says there is none
    let first = rows.iter().position(|l| *l != TABLE_BLANK_ROW)?;
    let one_line = cell_kind(rows[first]) == Some(false);
    let header = first == 0 && one_line && rows.get(1) == Some(&TABLE_BLANK_ROW);
    if header {
        rows.remove(1);
    }
    let mut t = parse_table_lines(&rows[first..], doc, fresh_note, ratio.as_ref().map(Vec::len)).ok()?;
    t.header_row |= header;
    t.col_ratio = ratio.unwrap_or_default();
    Some((t, open + n + 2))
}

fn write_table(out: &mut String, t: &Table, doc: &Document) {
    // **表の役割**(`[.names]`)。題より前に書く — AsciiDoc は塊の指定を
    // 題の前に置く作法です
    if let Some(role) = &t.role {
        out.push_str(&format!("[.{role}]\n"));
    }
    // 表の題(`.名前`)。表の名前になるので、桁の指定より前に書く
    if let Some(name) = &t.title {
        out.push_str(&format!(".{name}\n"));
    }
    // **`a|` のセルがあるときは桁の数を必ず書きます。** 中身が次の行に
    // 続くので、読むときに「最初の行のセルの数」では桁を数えられません
    // **改行を持つセルも「複数行のセル」です**(2026-08-31)。`a|` で書かれ、
    // 中身が次の行へ続くので、桁の数を `[cols=]` で先に言っておかないと
    // 読む側が行の切れ目を見誤ります(隣のセルが次の行へ落ちました)
    // 原文のまま返すセル(読んだ時の字のまま)は、元の形で書かれるので数えません
    // (The rows of a `table::` table are for showing; none of them is written)
    let has_many_paras = t.external.is_none() && t.rows.iter().flatten().filter(|c| !cell_raw_is_fresh(c)).any(|c| {
        c.paragraphs.len() > 1
            || c.paragraphs.iter().any(|p| p.nested.is_some())
            || c.paragraphs.iter().any(|p| p.runs.iter().any(|r| r.text.contains('\n')))
    });
    if t.col_ratio.is_empty() && has_many_paras {
        let cols: usize = t.rows.first().map(|r| r.iter().map(|c| c.span()).sum()).unwrap_or(0);
        if cols > 0 {
            out.push_str(&format!("[cols=\"{}\"]\n", vec!["1"; cols].join(",")));
        }
    }
    // 桁の割合(`[cols="1,3"]`)。表の直前の行として書く
    if !t.col_ratio.is_empty() {
        let numbers: Vec<String> = t
            .col_ratio
            .iter()
            .map(|v| {
                if (v - v.round()).abs() < 0.001 {
                    format!("{}", *v as i64)
                } else {
                    format!("{v}")
                }
            })
            .collect();
        out.push_str(&format!("[cols=\"{}\"]\n", numbers.join(",")));
    }
    if let Some(ext) = &t.external {
        out.push_str(&format!("table::{}[{}]\n\n", ext.target, ext.attrs));
        return;
    }
    let data_rows = t.rows.len().saturating_sub(usize::from(t.header_row));
    if data_rows > WARN_TABLE_ROWS {
        WRITING.with(|w| w.borrow_mut().0.long_tables.push((t.title.clone().unwrap_or_default(), data_rows)));
    }
    out.push_str("|===\n");
    // **原文の控えがあり、セルが1つも直されていなければ、原文をそのまま返す**
    if let Some((body, stamp)) = table_raw(t) {
        if stamp == table_stamp(t) {
            out.push_str(body);
            out.push_str("|===\n\n");
            return;
        }
    }
    // The blank line after the first row makes it the header row. A cell of a header row cannot
    // reach down into the body (Asciidoctor cuts it off and the cells below move), so the cells
    // of such a row are written as header cells (`h|`)
    let header_cells = t.header_row
        && t.rows.first().is_some_and(|r| r.iter().enumerate().any(|(k, c)| c.v_merge == VMerge::Start && vspan_of(t, 0, grid_col(r, k)) > 1));
    for (ri, row) in t.rows.iter().enumerate() {
        // この行にもうセルを書いたか(縦の結合の続きは書かないので、
        // 番号ではなく実際に書いたかで見ます)
        let mut wrote = false;
        // 直前のセルが複数段落だったか(次のセルを行頭から始めるため)
        let mut prev_is_multi = false;
        // What stood after the cell before, when that cell is written as it was read
        let mut prev_raw: Option<RawEnd> = None;
        // Between two cells: `spec` is the specifier of the one that follows
        let between = |out: &mut String, multi: bool, raw: Option<RawEnd>, spec: &str| match raw {
            Some(RawEnd::Line) => out.push('\n'),
            // `^|a|b` is as it was typed; `^|a2+|b` would be read as another cell
            Some(RawEnd::Text) if !spec.is_empty() && !out.ends_with([' ', '\t', '\n']) => out.push(' '),
            Some(RawEnd::Text) => {}
            // A cell of several paragraphs: the next cell starts on a line of its own
            None => out.push(if multi { '\n' } else { ' ' }),
        };
        for (k, cell) in row.iter().enumerate() {
            // 縦結合の続き = セルを書かない(頭の .N+ が占める)
            if matches!(cell.v_merge, VMerge::Continue) {
                continue;
            }
            // **読んだ時の原文があり、字がそのままなら原文を返す**(指定も中身も)
            let raw_cell = cell.paragraphs.first().and_then(cell_raw);
            let mut raw_spec: Option<String> = None;
            if let Some((src, stamp)) = raw_cell.and_then(|r| r.split_once('\u{0}')) {
                raw_spec = src.split_once('|').map(|(sp, _)| sp.to_string());
                if stamp == cell_stamp(&cell.paragraphs) {
                    if wrote {
                        between(out, prev_is_multi, prev_raw, raw_spec.as_deref().unwrap_or(""));
                    }
                    prev_raw = Some(match src.strip_suffix(CELL_ENDS_LINE) {
                        Some(src) => {
                            out.push_str(src);
                            RawEnd::Line
                        }
                        None => {
                            out.push_str(src);
                            RawEnd::Text
                        }
                    });
                    wrote = true;
                    prev_is_multi = false;
                    continue;
                }
            }
            // **セルの間に空白を1つ置きます**(2026-08-18)。詰めて書くと、
            // 前のセルの終わりの `8*` が「8回くり返す」の指定として読まれ、
            // 表が崩れます(本家で確かめました)。
            //
            // **区切りは結合の頭書きより先に書きます**(2026-08-19 に直した)。
            // 逆にすると `6+` が前のセルの字の末尾にくっつき、区切りの空白が
            // その後ろに来るので、読むときに指定として読めません。行の
            // 2つ目から先の結合が**黙って消えて**いました
            // **セルの中に改行があるときも `a|` にします**(2026-08-31)。
            // 素のセルは1行しか書けないので、改行がそのまま出ると行が割れます
            let ori_ari = cell
                .paragraphs
                .iter()
                .any(|p| p.runs.iter().any(|r| r.text.contains('\n')));
            let has_table = cell.paragraphs.iter().any(|p| p.nested.is_some());
            let many_paras = cell.paragraphs.len() > 1 || ori_ari || has_table;
            // AsciiDoc writes both spans as <colspan>.<rowspan>+ (e.g. `3.2+`)
            let rows = match cell.v_merge {
                VMerge::Start => vspan_of(t, ri, grid_col(row, k)).max(1) as usize,
                _ => 1,
            };
            let old = raw_spec.as_deref().map(cell_spec).unwrap_or_default();
            // A cell of several paragraphs is `a|`: a plain cell is laid out as one paragraph
            let style = if many_paras {
                Some('a')
            } else if header_cells && ri == 0 {
                Some('h')
            } else {
                old.style
            };
            let new = CellSpec { cols: cell.span(), rows, align: cell_align(cell), vertical: old.vertical.clone(), style };
            let spec = match raw_spec {
                // Nothing of it changed: as it was read
                Some(spec) if old == new => spec,
                _ => new.text(),
            };
            if wrote {
                between(out, prev_is_multi, prev_raw, &spec);
            }
            wrote = true;
            prev_is_multi = many_paras;
            prev_raw = None;
            out.push_str(&spec);
            out.push('|');
            // **式は字のまま出します。** `=C2*150` の `*` を逃がすと
            // `=C2\*150` になり、設計の見本とも本家の見え方とも違います
            let raw: String = cell
                .paragraphs
                .iter()
                .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>())
                .collect::<Vec<_>>()
                .join(" ");
            let mut tables: Vec<String> = Vec::new();
            // A text of several paragraphs that starts with `=` (a comment) is no formula
            let text = if is_formula_cell(&raw) && !has_table && cell.paragraphs.len() < 2 {
                raw
            } else {
                // The blank paragraph that Word asks for after a table that ends a cell is not written
                let shown = match &cell.paragraphs[..] {
                    [head @ .., t, end] if t.nested.is_some() && end.nested.is_none() && end.runs.iter().all(|r| r.text.is_empty()) => {
                        &cell.paragraphs[..head.len() + 1]
                    }
                    all => all,
                };
                let mut paras = Vec::with_capacity(shown.len());
                for p in shown {
                    paras.push(match p.nested.as_deref() {
                        Some(t) => {
                            tables.push(nested_table_src(t, doc));
                            format!("{TABLE_IN_CELL}{}{TABLE_IN_CELL}", tables.len() - 1)
                        }
                        None => {
                            let text = runs_text(&without_end_spaces(&p.runs), doc).replace(TABLE_IN_CELL, "");
                            // An empty line inside of one paragraph is not a new paragraph
                            let text = if text.contains("\n\n") {
                                text.split('\n').enumerate()
                                    .map(|(i, l)| if i > 0 && l.is_empty() { EMPTY_PARA } else { l })
                                    .collect::<Vec<_>>().join("\n")
                            } else {
                                text
                            };
                            // Only an `a|` cell can hold blocks
                            if many_paras { guard_lines(&text, true) } else { text }
                        }
                    });
                }
                // **空の段落は `{empty}` で書きます**(本家の書き方)。
                // 空行を並べても本家は1つの切れ目にまとめるので、様式の
                // 「書き込む余白」が何行あったかが消えてしまいます
                if many_paras {
                    for p in paras.iter_mut() {
                        if p.trim().is_empty() {
                            *p = EMPTY_PARA.to_string();
                        }
                    }
                }
                // 複数段落は空行で区切ります(`a|` の中身の作法)。
                // **段落の中の改行は AsciiDoc の改行**(行末の ` +`)です。
                // 空行で区切ると段落が2つになり、間が余分に空きます —
                // 表計算のセルの「区　分 / Type」はそれでは違う見え方です
                let mut t = paras
                    .join(if many_paras { "\n\n" } else { " " })
                    .replace('\n', " +\n")
                    .replace(" +\n +\n", "\n\n");
                // **継ぐ行の頭の空白を守ります**(2026-08-31)。読む側は
                // 続きの行の頭を落とします(adoc の字下げは字ではないため)。
                // `{empty}` を置くと、その後ろの空白は字として残ります
                // 1行目の頭も同じです。`|` のすぐ後ろの空白は、読む側が
                // セルの区切りの飾りとして落とします
                // 行末の空白も同じです。`|` の手前の空白はセルの区切りの
                // 飾りなので、読む側が落とします
                t = t
                    .split('\n')
                    .map(|l| {
                        let mut o = l.to_string();
                        if o.starts_with(' ') {
                            o.insert_str(0, EMPTY_PARA);
                        }
                        if o.ends_with(' ') {
                            o.push_str(EMPTY_PARA);
                        }
                        o
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                t
            };
            // **縦棒は逃がします**(2026-08-20 に見つけた)。逃がさないと
            // 中身の `|` が次のセルの頭と読まれ、**1つのセルが2つに割れて
            // 行がずれます**。`|===` を含むセルなら表そのものが途中で
            // 終わります。読む側は前から `\|` を飛ばしていたので、
            // 足りなかったのは書く側だけです。
            //
            // *式も逃がします。* `="A|B"` のようなセルがあるためです。
            // `*` を逃がさない決め(下の `is_formula_cell` の枝)とは別で、
            // `|` はセルの切れ目そのものなので、逃がさないと形が壊れます
            let mut text = text.replace('|', "\\|");
            if text.starts_with("===") && text.trim_end().bytes().all(|b| b == b'=') {
                // `|===` would end the table
                text.insert_str(0, EMPTY_PARA);
            }
            for (k, src) in tables.iter().enumerate() {
                let mark = format!("{TABLE_IN_CELL}{k}{TABLE_IN_CELL}");
                let start = if text.starts_with(&mark) { "\n" } else { "" };
                text = text.replacen(&mark, &format!("{start}{src}"), 1);
            }
            out.push_str(&text);
        }
        out.push('\n');
        if ri == 0 && t.header_row && !header_cells {
            out.push('\n'); // 見出しの行の印
        }
    }
    out.push_str("|===\n\n");
}

/// 画像の中身から拡張子を見ます(先頭の数バイトで分かります)。
///
/// **HTML の書き出しも同じ物を使います**([`crate::html_write`])。名前の付け方が
/// 2箇所にあると、同じ画像が形式によって違う名前になります。
pub fn image_ext(bytes: &[u8]) -> &'static str {
    match book::image_format(bytes) {
        Some(f) if f.ext == "jpeg" => "jpg",
        Some(f) => f.ext,
        None => "png",
    }
}

/// **Gives a path to images that do not have one.** The return value lists the
/// files to write together with the text (path relative to the text, contents).
///
/// adoc points at an image with `image::径路[]`, so an image without a path cannot
/// be written. Images that came from docx, and images inserted on screen, have no
/// path, so they are named here. **Without a name the picture is lost on save**
/// (fixed on 2026-08-18).
///
/// Writing the image data itself is not this function's job (the engine does not
/// touch files). The caller writes the returned files.
pub fn assign_image_paths(doc: &mut Document) -> Vec<(String, std::sync::Arc<Vec<u8>>)> {
    // すでに使われている名前(同じ名前で上書きしないため)
    let mut used: Vec<String> = Vec::new();
    each_image(doc, &mut |im| {
        if let Some(s) = &im.src {
            used.push(s.clone());
        }
    });
    let mut out = Vec::new();
    let mut n = 0usize;
    each_image(doc, &mut |im| {
        if im.src.is_some() || im.bytes.is_empty() {
            return;
        }
        let name = loop {
            n += 1;
            let name = format!("images/図{n}.{}", image_ext(&im.bytes));
            if !used.contains(&name) {
                break name;
            }
        };
        used.push(name.clone());
        im.src = Some(name.clone());
        out.push((name, im.bytes.clone()));
    });
    out
}

/// The style name of a picture paragraph whose file could not be shown: the paragraph holds
/// the description as text, and the writers still write the picture it stands for
pub const IMAGE_MISSING: &str = "画像の代わりの文字";

/// The size in pixels of a PNG, JPEG or GIF, read from its head
fn pixel_size(b: &[u8]) -> Option<(u32, u32)> {
    if b.starts_with(&[0x89, b'P', b'N', b'G']) {
        let w = u32::from_be_bytes(b.get(16..20)?.try_into().ok()?);
        let h = u32::from_be_bytes(b.get(20..24)?.try_into().ok()?);
        return Some((w, h));
    }
    if b.starts_with(b"GIF8") {
        let w = u16::from_le_bytes(b.get(6..8)?.try_into().ok()?) as u32;
        let h = u16::from_le_bytes(b.get(8..10)?.try_into().ok()?) as u32;
        return Some((w, h));
    }
    if b.starts_with(&[0xFF, 0xD8]) {
        let mut i = 2usize;
        while i + 9 < b.len() {
            if b[i] != 0xFF {
                return None;
            }
            let marker = b[i + 1];
            if marker == 0xFF || (0xD0..=0xD9).contains(&marker) || marker == 0x01 {
                i += 2;
                continue;
            }
            let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
            if matches!(marker, 0xC0..=0xC3) {
                let h = u16::from_be_bytes([b[i + 5], b[i + 6]]) as u32;
                let w = u16::from_be_bytes([b[i + 7], b[i + 8]]) as u32;
                return Some((w, h));
            }
            i += 2 + len;
        }
    }
    None
}

/// `%20` and the like in a path written in a URL
pub(crate) fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// Where [`load_images`] may read a picture from (the setting `image_from`)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ImageFrom {
    /// Only pictures in the folder of the document and below it
    Folder,
    /// Also pictures named with `..` or an absolute path (the default)
    #[default]
    Computer,
    /// Also pictures named in the form `\\server\share\…` (another server)
    Network,
    /// Also pictures named by an `http://` or `https://` address. The engine does not fetch them:
    /// [`load_images`] leaves them for [`pending_web_urls`] and [`fill_web_images`]
    Web,
}

impl ImageFrom {
    /// `folder`, `computer`, `network` or `web`, with spaces around and in any ASCII case
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        [Self::Folder, Self::Computer, Self::Network, Self::Web].into_iter().find(|v| s.eq_ignore_ascii_case(v.key()))
    }

    /// The word the setting is written with
    pub fn key(self) -> &'static str {
        match self {
            Self::Folder => "folder",
            Self::Computer => "computer",
            Self::Network => "network",
            Self::Web => "web",
        }
    }
}

/// The largest picture file that is read (256 MiB)
pub const IMAGE_FILE_MAX: u64 = 1 << 28;

/// How far from the folder of the document a picture path reaches
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageReach {
    /// In the folder of the document or below it
    Inside,
    /// Elsewhere on this computer: a leading separator, a drive letter or a `..` component
    Computer,
    /// On another server: starts with two separators (`\\server\share`)
    Network,
}

/// `//server/share` of a path written with either separator, in lower case; `None` when the
/// path is not in that form. The Windows form `\\?\UNC\server\share` is the same share.
fn unc_share(p: &str) -> Option<String> {
    let n = p.replace('\\', "/").to_ascii_lowercase();
    let n = match n.strip_prefix("//?/unc/") {
        Some(rest) => format!("//{rest}"),
        None => n,
    };
    let rest = n.strip_prefix("//")?;
    let mut it = rest.split('/').filter(|c| !c.is_empty());
    let server = it.next()?;
    let share = it.next().unwrap_or("");
    Some(format!("//{server}/{share}"))
}

/// **Classifies a picture path** (already percent-decoded) against the folder of the document
/// `dir`, from the text alone: no file is touched, so the answer is the same on every OS. Both
/// `/` and `\` count as separators everywhere. A path on the same `\\server\share` as `dir`
/// is [`ImageReach::Computer`], because no new server is contacted.
pub fn image_reach(path: &str, dir: &str) -> ImageReach {
    let is_sep = |c: char| c == '/' || c == '\\';
    let mut ch = path.chars();
    let (c1, c2) = (ch.next(), ch.next());
    if c1.is_some_and(is_sep) && c2.is_some_and(is_sep) {
        return match (unc_share(path), unc_share(dir)) {
            (Some(a), Some(b)) if a == b => ImageReach::Computer,
            _ => ImageReach::Network,
        };
    }
    if c1.is_some_and(is_sep) || (c1.is_some_and(|c| c.is_ascii_alphabetic()) && c2 == Some(':')) {
        return ImageReach::Computer;
    }
    if path.split(is_sep).any(|c| c == "..") {
        return ImageReach::Computer;
    }
    ImageReach::Inside
}

/// Why a picture that a text file names was not read
pub(crate) enum NotRead {
    /// An `http://` or `https://` address
    Web,
    /// A `data:` address
    Data,
    /// Outside the folder of the document, where [`ImageFrom`] does not reach
    Outside,
    /// On another server
    Server,
    /// Cannot be opened or read (the text of the error)
    Io(String),
    /// Not an ordinary file (a folder, a device, a pipe)
    NotFile,
    /// Larger than the limit
    TooLarge,
}

/// **The bytes of a picture that a text file names**: the one set of rules for documents
/// ([`load_images`]) and workbooks ([`crate::book_meta::load_images`]). `src` is the path as
/// written; it is percent-decoded and taken from `dir`. Nothing is fetched from the network.
pub(crate) fn read_named_picture(src: &str, dir: &std::path::Path, from: ImageFrom, max: u64) -> Result<Vec<u8>, NotRead> {
    if is_web(src) {
        return Err(NotRead::Web);
    }
    if src.to_ascii_lowercase().starts_with("data:") {
        return Err(NotRead::Data);
    }
    let decoded = percent_decode(src);
    let reach = image_reach(&decoded, &dir.to_string_lossy());
    let path = dir.join(&decoded);
    match (reach, from) {
        (ImageReach::Inside, _) => {}
        (_, ImageFrom::Folder) => return Err(NotRead::Outside),
        (ImageReach::Network, ImageFrom::Computer) => return Err(NotRead::Server),
        _ => {}
    }
    // A link inside the folder may lead out of it
    if from == ImageFrom::Folder {
        let root = std::fs::canonicalize(if dir.as_os_str().is_empty() { std::path::Path::new(".") } else { dir });
        if let (Ok(root), Ok(real)) = (root, std::fs::canonicalize(&path)) {
            if !real.starts_with(&root) {
                return Err(NotRead::Outside);
            }
        }
    }
    read_picture(&path, max)
}

/// Reads a picture file: only an ordinary file, and at most `max` bytes. The kind is checked
/// before the file is opened, because opening a pipe waits and a device such as `/dev/zero`
/// never ends. A file that reports a length of 0 (`/proc`) is cut at the limit too.
fn read_picture(path: &std::path::Path, max: u64) -> Result<Vec<u8>, NotRead> {
    use std::io::Read;
    let meta = std::fs::metadata(path).map_err(|e| NotRead::Io(e.to_string()))?;
    if !meta.is_file() {
        return Err(NotRead::NotFile);
    }
    if meta.len() > max {
        return Err(NotRead::TooLarge);
    }
    let f = std::fs::File::open(path).map_err(|e| NotRead::Io(e.to_string()))?;
    let mut bytes = Vec::new();
    f.take(max.saturating_add(1)).read_to_end(&mut bytes).map_err(|e| NotRead::Io(e.to_string()))?;
    if bytes.len() as u64 > max {
        return Err(NotRead::TooLarge);
    }
    Ok(bytes)
}

/// **Loads the pictures a text file names** (`image::img/x.png[]`, `![a](img/x.png)`) from the
/// folder of the file, so that they are shown and embedded when the document is saved as docx or
/// odt. A relative path is taken from `dir`. The engine never fetches from the network: an
/// address that starts with `http://` or `https://` is reported, except with [`ImageFrom::Web`],
/// where it is left as it is (no bytes, no note) for the caller to fetch ([`pending_web_urls`])
/// and fill in ([`fill_web_images`]).
///
/// `from` says how far from `dir` a path may reach (see [`ImageFrom`] and [`image_reach`]); the
/// path is judged after percent-decoding. With [`ImageFrom::Folder`] the real file must also be
/// inside the real folder, so a link that leads out is refused. For every setting only an
/// ordinary file of at most [`IMAGE_FILE_MAX`] bytes is read.
///
/// A picture that cannot be shown (a missing file, a refused path, an address, a format the
/// screen cannot draw) keeps its path, so that it is written back, and its paragraph shows the
/// description as text (style [`IMAGE_MISSING`]). The return value is one note for each such
/// picture.
///
/// `measure_mm` is the width of the text; a wider picture is made smaller in proportion. `svg`
/// turns an SVG into a PNG, at three times its size (the pixels of the PNG and its width and
/// height are returned); without it an SVG is reported like any other format that cannot be shown.
pub fn load_images(
    doc: &mut Document,
    dir: &std::path::Path,
    measure_mm: f32,
    svg: Option<&dyn Fn(&[u8]) -> Result<(Vec<u8>, u32, u32), String>>,
    from: ImageFrom,
) -> Vec<String> {
    load_images_with(doc, dir, measure_mm, svg, from, IMAGE_FILE_MAX)
}

/// The picture of a paragraph that still has no bytes, with its address
fn pending_picture(p: &Paragraph) -> Option<String> {
    let im = p.images_new.first().filter(|i| i.bytes.is_empty() && i.tex.is_none())?;
    im.src.clone()
}

/// The address of a web picture that is still waiting to be fetched: it has no bytes and has
/// not been shown as missing
fn waiting_web(p: &Paragraph) -> Option<String> {
    if p.style_id.as_deref() == Some(IMAGE_MISSING) {
        return None;
    }
    pending_picture(p).filter(|s| is_web(s))
}

/// Whether an address is an `http://` or `https://` one
fn is_web(src: &str) -> bool {
    let lower = src.trim_start().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// Bytes of a picture that were read, made into the bytes and the size (in mm) the document
/// holds. The kind is judged from the bytes, never from a name or a Content-Type
fn finish_picture(
    bytes: Vec<u8>,
    src: &str,
    svg: Option<&dyn Fn(&[u8]) -> Result<(Vec<u8>, u32, u32), String>>,
) -> Result<(Vec<u8>, f32, f32), String> {
    if book::image_format::is_svg(&bytes) {
        match svg {
            Some(f) => f(&bytes).map(|(png, w, h)| (png, w as f32 / 3.0 * 25.4 / 96.0, h as f32 / 3.0 * 25.4 / 96.0)),
            None => Err(format!("SVG の絵は表示できません: {src}")),
        }
    } else {
        match pixel_size(&bytes) {
            Some((w, h)) if w > 0 && h > 0 => Ok((bytes, w as f32 * 25.4 / 96.0, h as f32 * 25.4 / 96.0)),
            _ => Err(format!("この形式の絵は表示できません: {src}")),
        }
    }
}

/// Puts the result of loading a picture into its paragraph: the bytes and the size (shrunk to
/// `measure_mm`), or, for a failure, the note and the description as text
fn place_picture(p: &mut Paragraph, src: &str, result: Result<(Vec<u8>, f32, f32), String>, measure_mm: f32, notes: &mut Vec<String>) {
    match result {
        Ok((bytes, mut w, mut h)) => {
            if measure_mm > 0.0 && w > measure_mm {
                h *= measure_mm / w;
                w = measure_mm;
            }
            let im = &mut p.images_new[0];
            im.bytes = std::sync::Arc::new(bytes);
            im.w_mm = w;
            im.h_mm = h;
        }
        Err(note) => {
            notes.push(note);
            if p.runs.iter().all(|r| r.text.is_empty()) && p.style_id.is_none() {
                let alt = p.raw_adoc.as_deref().and_then(|r| {
                    let rest = r.trim().strip_prefix("image::")?;
                    let open = rest.find('[')?;
                    rest[open + 1..].strip_suffix(']').map(str::to_string)
                });
                let shown = alt.filter(|a| !a.is_empty()).unwrap_or_else(|| src.rsplit('/').next().unwrap_or(src).to_string());
                p.style_id = Some(IMAGE_MISSING.to_string());
                p.runs.push(Run { text: format!("[図: {shown}]"), size_pt: None, font: None, fmt: CharFormat::default() });
            }
        }
    }
}

/// Calls `f` for every paragraph of the document, tables included
fn each_para(doc: &mut Document, f: &mut dyn FnMut(&mut Paragraph)) {
    for b in &mut doc.blocks {
        match b {
            Block::Para(p) => f(p),
            Block::Table(t) => {
                for row in &mut t.rows {
                    for c in row.iter_mut() {
                        for p in &mut c.paragraphs {
                            f(p);
                        }
                    }
                }
            }
        }
    }
}

/// [`load_images`] with the size limit as a parameter (for the tests)
pub(crate) fn load_images_with(
    doc: &mut Document,
    dir: &std::path::Path,
    measure_mm: f32,
    svg: Option<&dyn Fn(&[u8]) -> Result<(Vec<u8>, u32, u32), String>>,
    from: ImageFrom,
    max: u64,
) -> Vec<String> {
    let mut notes: Vec<String> = Vec::new();
    each_para(doc, &mut |p: &mut Paragraph| {
        let Some(src) = pending_picture(p) else { return };
        if is_web(&src) && from == ImageFrom::Web {
            // Left as it is for the caller to fetch
            return;
        }
        let result = read_named_picture(&src, dir, from, max)
            .map_err(|e| match e {
                NotRead::Web => format!("Web の絵は読み込みません(設定「画像を読み込む場所」): {src}"),
                NotRead::Data => "data: の絵は読み込みません".to_string(),
                NotRead::Outside => format!("文書のフォルダーの外の絵は読み込みません(設定「画像を読み込む場所」): {src}"),
                NotRead::Server => format!("別のサーバーの絵は読み込みません(設定「画像を読み込む場所」): {src}"),
                NotRead::Io(e) => format!("絵を読み込めません: {src}({e})"),
                NotRead::NotFile => format!("ファイルではないので読み込みません: {src}"),
                NotRead::TooLarge => format!("絵のファイルが大きすぎます({} MB まで): {src}", max >> 20),
            })
            .and_then(|bytes| finish_picture(bytes, &src, svg));
        place_picture(p, &src, result, measure_mm, &mut notes);
    });
    notes
}

/// **The `http://` and `https://` addresses of the pictures that are still waiting to be
/// fetched**, in the order they appear, each one once (a picture named twice is fetched once).
/// Only [`load_images`] with [`ImageFrom::Web`] leaves such pictures. The caller fetches them
/// and gives the answers to [`fill_web_images`].
pub fn pending_web_urls(doc: &Document) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    let mut see = |p: &Paragraph| {
        if let Some(src) = waiting_web(p) {
            if !urls.contains(&src) {
                urls.push(src);
            }
        }
    };
    for b in &doc.blocks {
        match b {
            Block::Para(p) => see(p),
            Block::Table(t) => t.rows.iter().flat_map(|r| r.iter()).flat_map(|c| c.paragraphs.iter()).for_each(&mut see),
        }
    }
    urls
}

/// **Fills in the pictures fetched from the web.** `got` maps an address to the bytes that were
/// fetched, or to the reason it could not be fetched (the address is put in front of the reason
/// in the note). A picture is filled only when it is still waiting (no bytes yet) and its address
/// is in `got`, so a picture that was changed or removed while the fetch ran is left alone.
///
/// The bytes are judged like those of a file: the kind comes from the bytes, never from the
/// Content-Type the server said, and an SVG goes through `svg`. A picture that fails keeps its
/// address and shows its description as text, like a missing file. The return value is one note
/// for each such picture. `measure_mm` and `svg` are as for [`load_images`].
pub fn fill_web_images(
    doc: &mut Document,
    got: &std::collections::HashMap<String, Result<Vec<u8>, String>>,
    measure_mm: f32,
    svg: Option<&dyn Fn(&[u8]) -> Result<(Vec<u8>, u32, u32), String>>,
) -> Vec<String> {
    let mut notes: Vec<String> = Vec::new();
    each_para(doc, &mut |p: &mut Paragraph| {
        let Some(src) = waiting_web(p) else { return };
        let Some(answer) = got.get(&src) else { return };
        let result = match answer {
            Ok(bytes) => finish_picture(bytes.clone(), &src, svg),
            Err(reason) => Err(format!("Web の絵を読み込めません: {src}({reason})")),
        };
        place_picture(p, &src, result, measure_mm, &mut notes);
    });
    notes
}

/// 文書の中の画像を、出てくる順に1つずつ渡します(表の中も見ます)。
fn each_image(doc: &mut Document, f: &mut dyn FnMut(&mut InlineImage)) {
    for b in &mut doc.blocks {
        let paras: Vec<&mut Paragraph> = match b {
            Block::Para(p) => vec![p],
            Block::Table(t) => t
                .rows
                .iter_mut()
                .flat_map(|r| r.iter_mut())
                .flat_map(|c| c.paragraphs.iter_mut())
                .collect(),
        };
        for p in paras {
            for im in p.images_new.iter_mut().chain(p.images.iter_mut()) {
                f(im);
            }
        }
    }
}

/// **この文書を adoc で保存すると落ちるもの。**
///
/// adoc は意味だけを持つので、見た目とページの飾りは保存で消えます。
/// 消すこと自体は決めたとおりですが、**黙って消しません** — 何が消えるかを
/// 数えて呼ぶ側に返し、呼ぶ側が人に見せます。
///
/// 消えた物の行き先はテンプレートです(DESIGN の対応表)。ただしテンプレートが
/// まだ持てない欄(ヘッダー・フッター・透かし・縦書き)もあるので、いまは
/// 「消える」と言うのが正確です。
pub fn dropped(doc: &Document) -> Vec<&'static str> {
    let mut v: Vec<&'static str> = Vec::new();
    let mut push = |name: &'static str| {
        if !v.contains(&name) {
            v.push(name);
        }
    };
    if !doc.header.paragraphs.is_empty() {
        push("ヘッダー");
    }
    if !doc.footer.paragraphs.is_empty() {
        push("フッター");
    }
    if doc.watermark.is_some() {
        push("透かし");
    }
    if doc.page_color.is_some() {
        push("ページの色");
    }
    if doc.vertical {
        push("縦書き");
    }
    if doc.page.map(|p| p.columns > 1).unwrap_or(false) {
        push("段組み");
    }
    // 手描きの線は保存で SVG の絵になります(writer の `ink_to_images`)。
    // 消えないので、ここでは数えません
    // **表の中の段落も見ます。** 事務の様式は中身が表の中にあるので、
    // 本文だけ見ると「何も落ちません」と嘘を言うことになります
    let in_table = doc.blocks.iter().filter_map(|b| match b {
        Block::Table(t) => Some(t),
        Block::Para(_) => None,
    });
    let cells = in_table
        .flat_map(|t| t.rows.iter())
        .flat_map(|r| r.iter())
        .flat_map(|c| {
            // The alignment that the specifier of the cell says (`>|`) is kept
            let kept = cell_align(c);
            c.paragraphs.iter().map(move |p| (p, kept))
        });
    for (p, kept) in doc.paragraphs().map(|p| (p, crate::doc::Align::Left)).chain(cells) {
        if !p.comments.is_empty() {
            push("コメント");
        }
        if p.align != kept {
            push("段落の揃え");
        }
        // (the indent of an item of a list is its level, which is written)
        if p.list == ListKind::None && (p.indent > 0 || p.first_line_twips != 0) {
            push("字下げ");
        }
        if p.line_spacing > 0.0 && p.line_spacing != 1.0 {
            push("行間");
        }
        if p.space_before_pt != 0.0 || p.space_after_pt != 0.0 {
            push("段落の前後の空き");
        }
        if p.shade.is_some() {
            push("段落の背景色");
        }
        if p.boxed {
            push("段落の囲み");
        }
        if p.dropcap {
            push("ドロップキャップ");
        }
        if matches!(p.style, ParaStyle::Toc(_) | ParaStyle::Tof) {
            push("目次の印");
        }
        for r in &p.runs {
            // 相互参照は「しおりの文字」と「ページ番号」の2種類だが、adoc は
            // `<<名前>>` の1種類しか持たない。ページ番号は文字の参照になる
            if r.fmt.field.as_ref().is_some_and(|f| f.page) {
                push("相互参照のページ番号");
            }
            if r.fmt.color.is_some() {
                push("文字の色");
            }
            if r.size_pt.is_some() {
                push("字の大きさ");
            }
            if r.font.is_some() {
                push("フォント");
            }
        }
    }
    v
}

// ---- 読み ------------------------------------------------------------------

/// **本家の AsciiDoc にはあるが、うちが扱わない書き方。** 見つけたら名前を返す。
///
/// 字は本文として残しますが、意味は落ちています。落ちたことを言うためだけの
/// 判定なので、**確かに本家の書き方だと分かる形だけ**を見ます(迷う形は
/// 見ません — 普通の日本語の文を「読めなかった」と言うほうが害が大きい)。
/// 次の行が空行か(原文のまま持ち越すとき、後ろの空行も含めるため)
fn next_is_blank<'a, I: Iterator<Item = (usize, &'a str)>>(
    it: &mut std::iter::Peekable<I>,
) -> bool {
    it.peek().map(|(_, l)| l.trim().is_empty()).unwrap_or(false)
}

// ---- 節の用紙(asciidoctor-pdf の書き方)---------------------------------

/// 節の用紙の属性の名前。`[page-size=A3, page-layout=landscape, page-margin=15mm]`
/// を改ページ `<<<` の前に置くと、そこから新しい節になり、用紙が変わります
/// (asciidoctor-pdf の `page-layout` と同じ形。size と margin はその仲間です)。
/// 頭の `:page-size:` などは最初の節の用紙です。
const PAGE_ATTR_KEYS: &[&str] = &["page-size", "page-layout", "page-margin", "page-columns"];

fn is_page_attr_key(k: &str) -> bool {
    PAGE_ATTR_KEYS.contains(&k)
}

/// `[k=v, k=v]` の行なら、対を返します。**page- の名前を1つも持たない行は
/// 節の用紙ではありません**(`[source,python]` などは今までどおり)。
fn page_attrs(l: &str) -> Option<Vec<(String, String)>> {
    let inner = l.strip_prefix('[')?.strip_suffix(']')?;
    if inner.starts_with('[') || inner.starts_with('.') {
        return None;
    }
    // 角括弧の中のコンマ(`page-margin=[20, 15, 20, 15]`)では切りません
    let mut parts: Vec<String> = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for ch in inner.chars() {
        match ch {
            '[' => { depth += 1; cur.push(ch); }
            ']' => { depth -= 1; cur.push(ch); }
            ',' if depth == 0 => { parts.push(std::mem::take(&mut cur)); }
            _ => cur.push(ch),
        }
    }
    parts.push(cur);
    let mut out = Vec::new();
    for part in parts {
        let (k, v) = part.trim().split_once('=')?;
        out.push((k.trim().to_string(), v.trim().trim_matches('"').to_string()));
    }
    if out.iter().any(|(k, _)| is_page_attr_key(k)) { Some(out) } else { None }
}

/// mm の数を読む。`20` も `20mm` も 20。
fn mm_of(v: &str) -> Result<f32, String> {
    v.trim().trim_end_matches("mm").trim().parse::<f32>().map_err(|_| format!("mm の数で書いてください: {v}"))
}

/// 用紙の属性を、いまの用紙に重ねます。
fn apply_page_attrs(base: crate::PageSetup, attrs: &[(String, String)]) -> Result<crate::PageSetup, String> {
    let mut pg = base;
    for (k, v) in attrs {
        match k.as_str() {
            "page-size" => {
                let landscape = pg.w_mm > pg.h_mm;
                let (w, h) = crate::theme::youshi_mm(v)
                    .or_else(|| crate::theme::youshi_mm(&v.to_ascii_uppercase()))
                    .ok_or_else(|| format!("知らない用紙: {v}(A4 / A3 / B5 / Letter)"))?;
                let (w, h) = (w.min(h), w.max(h));
                (pg.w_mm, pg.h_mm) = if landscape { (h, w) } else { (w, h) };
            }
            "page-layout" => {
                let landscape = match v.to_ascii_lowercase().as_str() {
                    "landscape" | "横" => true,
                    "portrait" | "縦" => false,
                    other => return Err(format!("page-layout は portrait か landscape: {other}")),
                };
                let (w, h) = (pg.w_mm.min(pg.h_mm), pg.w_mm.max(pg.h_mm));
                (pg.w_mm, pg.h_mm) = if landscape { (h, w) } else { (w, h) };
            }
            "page-margin" => {
                let t = v.trim();
                if let Some(list) = t.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                    let ns: Vec<f32> = list.split(',').map(mm_of).collect::<Result<_, _>>()?;
                    match ns.as_slice() {
                        [a] => { pg.top_mm = *a; pg.right_mm = *a; pg.bottom_mm = *a; pg.left_mm = *a; }
                        [tb, lr] => { pg.top_mm = *tb; pg.bottom_mm = *tb; pg.left_mm = *lr; pg.right_mm = *lr; }
                        [t, r, b, l] => { pg.top_mm = *t; pg.right_mm = *r; pg.bottom_mm = *b; pg.left_mm = *l; }
                        _ => return Err("page-margin は 1・2・4 つの数(上, 右, 下, 左)で書きます".into()),
                    }
                } else {
                    let m = mm_of(t)?;
                    (pg.top_mm, pg.right_mm, pg.bottom_mm, pg.left_mm) = (m, m, m, m);
                }
            }
            "page-columns" => {
                pg.columns = v.trim().parse::<u8>().map_err(|_| format!("page-columns は段の数: {v}"))?;
            }
            _ => {} // page- でない属性は、ここでは読みません
        }
    }
    Ok(pg)
}

/// 頭の `:page-size:` などから最初の節の用紙を作ります。無ければ None
fn page_from_attrs(attrs: &[(String, String)]) -> Result<Option<crate::PageSetup>, String> {
    let pairs: Vec<(String, String)> = attrs.iter().filter(|(k, _)| is_page_attr_key(k)).cloned().collect();
    if pairs.is_empty() {
        return Ok(None);
    }
    apply_page_attrs(crate::PageSetup::default(), &pairs).map(Some)
}

/// 用紙の名前(英語)。読む側は日本語の名前も受けます
fn youshi_en(pg: &crate::PageSetup) -> &'static str {
    match crate::theme::youshi_na((pg.w_mm.min(pg.h_mm), pg.w_mm.max(pg.h_mm))) {
        "レター" => "Letter",
        na => na,
    }
}

fn mm_text(v: f32) -> String {
    if (v - v.round()).abs() < 0.01 { format!("{}", v.round() as i64) } else { format!("{v:.1}") }
}

/// 用紙を属性の対に(書く側)。size・layout・margin は必ず、columns は 2 段以上のとき
fn page_attr_pairs(pg: &crate::PageSetup) -> Vec<(&'static str, String)> {
    let margin = if pg.top_mm == pg.right_mm && pg.top_mm == pg.bottom_mm && pg.top_mm == pg.left_mm {
        format!("{}mm", mm_text(pg.top_mm))
    } else {
        format!("[{}mm, {}mm, {}mm, {}mm]", mm_text(pg.top_mm), mm_text(pg.right_mm), mm_text(pg.bottom_mm), mm_text(pg.left_mm))
    };
    let mut v = vec![
        ("page-size", youshi_en(pg).to_string()),
        ("page-layout", if pg.w_mm > pg.h_mm { "landscape" } else { "portrait" }.to_string()),
        ("page-margin", margin),
    ];
    if pg.cols() > 1 {
        v.push(("page-columns", pg.cols().to_string()));
    }
    v
}

/// `[page-size=A4, page-layout=portrait, page-margin=20mm]` の行(書く側)
fn page_attr_line(pg: &crate::PageSetup) -> String {
    let body: Vec<String> = page_attr_pairs(pg).into_iter().map(|(k, v)| format!("{k}={v}")).collect();
    format!("[{}]", body.join(", "))
}


fn vendor_only_syntax(l: &str) -> Option<(&'static str, &'static str)> {
    let t = l.trim_end();
    let ts = t.trim_start();
    // ブロックの区切り(DELIMITED_BLOCKS)。**うちが意味を知っている物は除く** —
    // 引用(____)と表(|===)は編集できます
    for (mark, name) in DELIMITED {
        if is_delim(t, mark) {
            return Some((name, "ブロックの区切り"));
        }
    }
    // 横の区切り線。改ページ(<<<)はうちが扱うので除く
    if matches!(t, "'''" | "---" | "***" | "___") {
        return Some(("横の区切り線", "横の区切り線"));
    }
    if ts.starts_with("include::") {
        return Some(("取り込み(include::)", "取り込み"));
    }
    // 条件の行(`ifdef::属性[]` `ifndef::` `ifeval::` `endif::`)
    if ["ifdef::", "ifndef::", "ifeval::", "endif::"].iter().any(|h| ts.starts_with(h)) {
        return Some(("条件の行(ifdef::)", "条件"));
    }
    // 本文の途中の属性の項目(`:名前: 値`)。頭の外でも本家は受けます
    if is_attr_entry(ts) {
        return Some(("属性の項目(:名前: 値)", "属性の項目"));
    }
    // **作業のリスト**(`* [ ] やること`)。**段も見ます** —
    // 2026-08-25 まで1段目しか拾わず、`** [ ]` は普通の箇条書きになって
    // `[ ]` が字として残っていました。`- [ ]`(Markdown の書き方)も
    // `[x]` だけ拾って `[ ]` を落としていました
    if is_task_list(ts) {
        return Some(("チェックの箇条書き", "チェック"));
    }
    if ts.starts_with("//") {
        return Some(("覚え書きの行(//)", "覚え書き"));
    }
    // markdown 流の引用(`> 文`)。本家はこれも引用として組む。行ごとに原文のまま
    if ts == ">" || ts.starts_with("> ") {
        return Some(("引用の行(>)", "引用の行"));
    }
    // コールアウトの一覧(`<1> 説明`)。コードブロックの後ろに並ぶ。行ごとに原文のまま
    if ts.starts_with('<') {
        if let Some(rest) = ts.strip_prefix('<').and_then(|r| r.split_once('>')) {
            let (num, after) = rest;
            if !num.is_empty() && (num == "." || num.chars().all(|c| c.is_ascii_digit())) && after.starts_with(' ') {
                return Some(("コールアウトの一覧(<1>)", "コールアウト"));
            }
        }
    }
    // ブロックの題(.題)。箇条書きの `. ` とは違う
    if ts.starts_with('.') && !ts.starts_with(". ") && ts.len() > 1 && !ts.starts_with("..") {
        return Some(("ブロックの題(.題)", "ブロックの題"));
    }
    // **塊の指定の行**(`[source,python]` `[cols="1,3"]` `[quote, 誰]` など)。
    // 次の塊に掛かる行なので、**続きの行と離してはいけません**。前は普通の
    // 段落として読んでいたので、保存で `[source,python]` と `----` の間に
    // 空行が入り、指定が塊に掛からなくなっていました(2026-08-18 に
    // 実際に往復させて見つけました)。
    //
    // **`[[しおり]]` と `[.スタイル名]` は除きます** — こちらが意味を
    // 知っている書き方で、この関数より後ろで読まれます(2026-08-18 に
    // しおりを飲み込んで試験が落ちました)
    if ts.starts_with('[')
        && ts.ends_with(']')
        && ts.len() > 2
        && !ts.starts_with("[[")
        && !ts.starts_with("[.")
    {
        return Some(("ブロックの指定([…])", "指定の行"));
    }
    // 属性の参照 {member}。うちの差し込みは {{member}} なので、二重は数えない
    let b = ts.as_bytes();
    for (i, c) in ts.char_indices() {
        let double = b.get(i + 1) == Some(&b'{') || (i > 0 && b[i - 1] == b'{');
        if c == '{' && !double && ts[i..].contains('}') {
            return Some(("属性の参照({member})", ""));
        }
    }
    None
}

/// **等幅の字のスタイル名。** 読む側と書く側で同じ名前を使うための1箇所
pub const MONO: &str = "等幅";

/// 註記の頭(asciidoctor の `ADMONITION_STYLES`)
const ADMONITION: &[&str] = &["NOTE:", "TIP:", "IMPORTANT:", "WARNING:", "CAUTION:"];

/// 註記の段落のスタイル名。**並びは [`ADMONITION`] と同じ**(印ごとに別の
/// スタイルにするので、テンプレートで色を分けられます)。2026-08-18。
///
/// どれなのかを字に残さないので、本文を直しても印は壊れません
const ADMON_STYLE: &[&str] = &["註記", "ヒント", "重要", "警告", "注意"];

/// **塊の中身の段落のスタイル名。** 種類ごとに別の名前にして、テンプレートで
/// 見た目(等幅・背景・出さない)を決められるようにします(2026-09-03)。
/// 書くときはどれも字のまま1行で返します(印は付けません)
const BLOCK_INNER: &[&str] = &[
    "ブロックの中", "コードブロック", "字のまま出すブロック", "例のブロック", "サイドバー", "覚え書きのブロック",
    "そのまま通すブロック", "詩のブロック",
    "註記のブロック", "ヒントのブロック", "重要のブロック", "警告のブロック", "注意のブロック",
];

/// 塊の中身の段落か(書くときは字のまま返す)
pub fn is_block_inner(name: &str) -> bool {
    BLOCK_INNER.contains(&name)
}

/// 画面と紙で**等幅**にする塊
pub fn is_mono_block(name: &str) -> bool {
    matches!(name, "ブロックの中" | "コードブロック" | "字のまま出すブロック" | "そのまま通すブロック" | "字下げ")
}

/// 画面と紙に**出さない**行(覚え書き)
pub fn is_hidden_block(name: &str) -> bool {
    matches!(name, "覚え書きのブロック" | "覚え書き")
}

/// 塊の中身のスタイル名を、区切りの印と直前の指定の行(`[source,python]`
/// `[NOTE]` `[verse]` など)から決めます。
fn block_inner_style(mark: &str, spec: Option<&str>) -> &'static str {
    let spec = spec.map(|s| s.trim().trim_start_matches('[').trim_end_matches(']').to_string());
    let first = spec.as_deref().and_then(|s| s.split(',').next()).map(|s| s.trim().to_string());
    if let Some(f) = first.as_deref() {
        if let Some(i) = ADMONITION.iter().position(|m| m.trim_end_matches(':') == f) {
            return ["註記のブロック", "ヒントのブロック", "重要のブロック", "警告のブロック", "注意のブロック"][i];
        }
        match f {
            "verse" => return "詩のブロック",
            "literal" => return "字のまま出すブロック",
            "source" | "listing" => return "コードブロック",
            _ => {}
        }
    }
    match mark.chars().next().unwrap_or(' ') {
        '-' if mark.trim() == "--" => "ブロックの中",
        '-' | '`' => "コードブロック",
        '.' => "字のまま出すブロック",
        '=' => "例のブロック",
        '*' => "サイドバー",
        '/' => "覚え書きのブロック",
        '+' => "そのまま通すブロック",
        _ => "ブロックの中",
    }
}

/// **1行で1つと決まっている段落のスタイル名か。**
/// 註記とラベル付きリストは、続く行を呑むと形が壊れます
/// **ラベル付きリストの行か**(始めの行も含む)。
///
/// 空行で区切られた2つ目の一覧は [`説明のリストの始め`] という名前です。
/// 印が無いと、書き戻しで空行が消えて*2つの一覧が1つに繋がります*
/// (2026-08-25。問答形式を見ていて見つけました)
pub(crate) fn is_desc_list(name: &str) -> bool {
    name == "説明のリスト" || name == DESC_LIST_START
}

/// 空行のあとに始まるラベル付きリストの印
pub(crate) const DESC_LIST_START: &str = "説明のリストの始め";

/// 箇条書きの行か。返るのは(段, 中身)。段は 0 から。
/// AsciiDoc は印の数が段です(`*` が1段目、`**` が2段目)
fn is_bullet(l: &str, mark: char) -> Option<(u8, &str)> {
    let n = l.chars().take_while(|c| *c == mark).count();
    // 本家は印の数に上限を置かない(試験には 26 段の物がある)
    if n == 0 || n > 40 {
        return None;
    }
    let rest = l[n..].strip_prefix(' ')?;
    Some(((n - 1) as u8, rest))
}

/// 番号を明示した箇条書き(`7. 字` `a. 字` `i) 字` `IV) 字`)。返るのは(印, 中身)。
/// 本家はこれらを番号付きの一覧として読む(印が番号の始めと種類を決める)
fn is_numbered_marker(l: &str) -> Option<(&str, &str)> {
    let (mark, rest) = l.split_once(' ')?;
    if mark.is_empty() || rest.is_empty() {
        return None;
    }
    let body = mark.strip_suffix('.').or_else(|| mark.strip_suffix(')'))?;
    if body.is_empty() {
        return None;
    }
    let digits = body.chars().all(|c| c.is_ascii_digit());
    let alpha = body.chars().count() == 1 && body.chars().all(|c| c.is_ascii_alphabetic());
    let roman = mark.ends_with(')') && body.chars().all(|c| "ivxlcdmIVXLCDM".contains(c));
    if (digits && mark.ends_with('.')) || alpha || roman {
        Some((mark, rest))
    } else {
        None
    }
}

/// 箇条書きの印として、書くときにそのまま返せる物か(docx から来た `○` などは違う)
fn is_adoc_list_mark(m: &str) -> bool {
    m == "-" || is_numbered_marker(&format!("{m} x")).is_some()
}

/// `-` の箇条書きの行か。返るのは中身。
///
/// **`-` は1段目だけ**です(AsciiDoc の決め。`--` は塊の囲みなので、
/// 箇条書きとして読むと囲みが壊れます)。
fn is_dash_bullet(l: &str) -> Option<&str> {
    let rest = l.strip_prefix("- ")?;
    Some(rest)
}

/// ラベル付きリストの行か(`項目:: 値`)。
/// マクロ(`名前:対象[…]`)と紛れないよう `:: ` を見ます
fn is_labelled(l: &str) -> bool {
    desc_marker(l).is_some()
}

/// ラベル付きリストの行なら、その印(`::` `:::` `::::` `;;`)と項目の終わりの位置。
/// 印の後ろは空白か行末(`項目::` だけの行は、説明が次の行に来る形)。
/// 項目には空白が入ってよい(`Backend names:: …`。本家の作法。2026-09-02)
fn desc_marker(l: &str) -> Option<(&'static str, usize)> {
    let ts = l.trim_start();
    for m in ["::::", ":::", "::", ";;"] {
        let mut from = 0;
        while let Some(k) = ts[from..].find(m) {
            let i = from + k;
            let after = &ts[i + m.len()..];
            let ok_after = after.is_empty() || after.starts_with(' ') || after.starts_with('\t');
            let term = &ts[..i];
            // 項目の頭の錨(`[[名前]]項目::`)は項目の一部。それ以外の `[` は
            // マクロの印なので項目ではない
            let term_wo_anchor = if term.starts_with("[[") {
                term.find("]]").map(|e| &term[e + 2..]).unwrap_or(term)
            } else {
                term
            };
            if ok_after && i > 0 && !term_wo_anchor.contains('[') && !term.ends_with(':') && !term.ends_with(';') {
                return Some((m, i));
            }
            from = i + 1;
        }
    }
    None
}

/// 項目だけで説明の無いラベル付きリストの行か(`項目::`)。説明は次の行に続く
fn desc_term_only(l: &str) -> bool {
    match desc_marker(l) {
        Some((m, i)) => l.trim_start()[i + m.len()..].trim().is_empty(),
        None => false,
    }
}

/// その行が註記なら (スタイル名, 中身) を返す
fn is_admon(l: &str) -> Option<(&'static str, &str)> {
    let ts = l.trim_start();
    for (i, mark) in ADMONITION.iter().enumerate() {
        if let Some(rest) = ts.strip_prefix(mark) {
            if let Some(body) = rest.strip_prefix(' ') {
                return Some((ADMON_STYLE[i], body));
            }
        }
    }
    None
}

/// スタイル名から註記の印を引く(書くとき)
fn admon_mark(name: &str) -> Option<&'static str> {
    ADMON_STYLE.iter().position(|n| *n == name).map(|i| ADMONITION[i])
}

/// ブロックの区切り(asciidoctor の `DELIMITED_BLOCKS`)。**うちが意味を知っている
/// `____`(引用)と `|===`(表)は入れません。**
///
/// 表は `docs/design/asciidoctor-syntax.json` に写してあり、
/// `tools/adoc_syntax_check.py` が本家の表とずれていないか見ます
/// (2026-08-18 発注者「表示については、こちらからとりこんだら」)。
const DELIMITED: &[(&str, &str)] = &[
    ("----", "コードブロック(----)"),
    ("....", "字のまま出すブロック(....)"),
    ("====", "例のブロック(====)"),
    ("****", "サイドバー(****)"),
    ("++++", "そのまま通すブロック(++++)"),
    ("////", "覚え書きのブロック(////)"),
    ("~~~~", "オープンブロック(~~~~)"),
    ("--", "オープンブロック(--)"),
    ("```", "コードブロック(```)"),
    (",===", "表(,===)"),
    (":===", "表(:===)"),
    ("!===", "表(!===)"),
];

/// その行が区切りか。**印は伸ばせます**(`-----` も `----` と同じ)。
/// 4字の印は同じ字の並び、それ以外はちょうどその字。
fn is_delim(t: &str, mark: &str) -> bool {
    let head = mark.chars().next().unwrap_or(' ');
    if mark.chars().count() == 4 && mark.chars().all(|c| c == head) {
        return t.chars().count() >= 4 && t.chars().all(|x| x == head);
    }
    // ``` は言語を続けて書ける(```ruby)。閉じは ``` だけ
    if mark == "```" {
        return t.starts_with("```") && !t[3..].contains('`');
    }
    t == mark
}

/// 開きの印に対する閉じの印(```ruby を開いたら閉じは ```)
/// 表の区切りか。`|===` と、それより長い `|=======` も受ける(本家の作法)
fn is_table_delim(t: &str) -> bool {
    t.starts_with("|===") && t[1..].chars().all(|c| c == '=')
}

fn close_mark(open: &str) -> String {
    if open.starts_with("```") { "```".to_string() } else { open.to_string() }
}


/// **1つのファイルに入っている文書を全部読む**(2026-08-19 発注者)。
///
/// 同時に送る請求書の原稿をまとめて置く、といった使い方のためです。
/// *1枚ずつが独立した文書*で、部や章のような「1つの文書の一部」ではありません。
///
/// 切れ目は `= 題` です。新しい印は足していません — いまも1枚の文書は
/// `= 題` から始まるので、*それが何度も出てきたらその数だけ文書がある*、
/// というだけの決めです。
///
/// 最初の `= 題` より前にある行(`:doctype: book` などの属性)は、
/// 1枚目の文書の物になります。`:doctype: book` は[`write_many`]が付ける
/// 印なので、読むときに落とします(二重に付かないようにするため)。
pub fn parse_many(src: &str) -> Result<Vec<Document>, String> {
    let block = split_docs(src);
    let mut out = Vec::with_capacity(block.len());
    for s in block {
        out.push(parse(&s)?);
    }
    Ok(out)
}

/// [`parse_many`] with the ledger: the kinds of markup it could not read.
///
/// The documents of one file share one ledger. Each kind is listed once,
/// with the file's first line it is on and how many times it appears in
/// the whole file (2026-09-30). A file of 50 similar documents listed the
/// same kind 50 times once the entries carried line numbers.
pub fn parse_many_full(src: &str) -> Result<(Vec<Document>, Vec<String>), String> {
    let mut docs = Vec::new();
    let mut ledger: Ledger = std::collections::BTreeMap::new();
    // Where each document starts in the file, so the lines named in the
    // errors and the ledger are the file's lines, not the document's
    let mut from = 0usize;
    for s in split_docs(src) {
        let head = s.trim_end_matches('\n');
        let off = match src.get(from..).and_then(|rest| rest.find(head)) {
            Some(i) if !head.is_empty() => {
                let at = from + i;
                from = at + head.len();
                src[..at].matches('\n').count()
            }
            _ => 0,
        };
        let (d, r) = parse_with_ledger(&s).map_err(|e| shift_lines(&e, off))?;
        docs.push(d);
        for (k, v) in r {
            ledger.entry(k).or_default().extend(v.into_iter().map(|l| l + off));
        }
    }
    Ok((docs, ledger_lines(ledger)))
}

/// Add `off` to every line number written as "N 行目" in a message
fn shift_lines(msg: &str, off: usize) -> String {
    if off == 0 {
        return msg.to_string();
    }
    let mut out = String::with_capacity(msg.len());
    let mut rest = msg;
    while let Some(i) = rest.find(" 行目") {
        let head = &rest[..i];
        let digits = head.len() - head.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        let (before, num) = head.split_at(head.len() - digits);
        out.push_str(before);
        match num.parse::<usize>() {
            Ok(n) => out.push_str(&(n + off).to_string()),
            Err(_) => out.push_str(num),
        }
        out.push_str(" 行目");
        rest = &rest[i + " 行目".len()..];
    }
    out.push_str(rest);
    out
}

/// 何枚もの文書を1つのファイルの字にする。
///
/// 2枚以上あるときは頭に `:doctype: book` を付けます。本家はこれが無いと
/// 2枚目の `= 題` を誤りとして扱います(2026-08-19 に確かめました)。
///
/// **名前の無い文書には番号で名前を付けます**(`文書 2`)。名前が無いと
/// 読み直したときに切れ目が分からず、画面のタブにも出せないためです。
pub fn write_many(docs: &[Document]) -> String {
    write_many_with_notes(docs).0
}

/// [`write_many`], with what the save should say ([`write_with_notes`]), for all the documents
pub fn write_many_with_notes(docs: &[Document]) -> (String, WriteNotes) {
    WRITING.with(|w| *w.borrow_mut() = Default::default());
    let mut out = String::new();
    for (i, d) in docs.iter().enumerate() {
        let mut s = write_body(d);
        if docs.len() <= 1 {
            out = s;
            break;
        }
        if !has_heading(d) {
            s = format!("= 文書 {}\n{}", i + 1, s);
        }
        // **`[discrete]` を付けます。** これが無いと本家が「部には節が要る」と
        // 警告します(2026-08-19 発注者「警告が出ないように考えろ」)
        out.push_str(DOC_SEP_MARK);
        out.push('\n');
        out.push_str(s.trim_end());
        out.push_str("\n\n");
    }
    let notes = WRITING.with(|w| std::mem::take(&mut *w.borrow_mut()).0);
    (out, notes)
}

/// 文書の切れ目に付ける印。本家の「節ではない見出し」の書き方です。
const DOC_SEP_MARK: &str = "[discrete]";

fn has_heading(d: &Document) -> bool {
    matches!(d.blocks.first(), Some(Block::Para(p)) if p.style == ParaStyle::Title)
        || !d.props.title.is_empty()
}

/// その行が文書の切れ目(`= 題`)か。行頭にあることが要ります。
fn is_doc_title(l: &str) -> bool {
    l.starts_with("= ") && l.len() > 2
}

/// 字を文書ごとに切る。
///
/// **塊の中の `= ` では切りません。** 例のブロック(`====`)や字のまま出すブロック
/// (`....`)、表(`|===`)の中に `= 題` と書いてあっても、それは中身です。
fn split_docs(src: &str) -> Vec<String> {
    let lines: Vec<&str> = src.split('\n').collect();
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    // いま開いている塊の印(None なら塊の外)
    let mut opened: Option<String> = None;
    let mut saw_title = false;
    // 直前の行が `[discrete]` の切れ目だったか(次の題行で二重に切らないため)
    let mut split_by_mark = false;
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i];
        let t = line.trim_end();
        let content = t.trim();
        match &opened {
            Some(mark) => {
                if is_delim(content, mark) {
                    opened = None;
                }
            }
            None => {
                if is_table_delim(content) || content == "____" {
                    opened = Some(if content == "____" { "____".to_string() } else { "|===".to_string() });
                } else if let Some((mark, _)) = DELIMITED.iter().find(|(d, _)| is_delim(content, d)) {
                    opened = Some((*mark).to_string());
                } else if content == DOC_SEP_MARK && next_is_title(&lines, i) {
                    // **切れ目の印。** 印そのものは持ち越しません。
                    //
                    // **前置きだけの塊は文書にしません**(2026-08-24)。
                    // `:doctype: book` を頭に置いた形([`write_many`] が書く形)
                    // では、1つ目の `[discrete]` より前が属性だけになります。
                    // そこで切ると、*中身の無い節が1つ増えます* — 節タブが
                    // 1つ余分に出る形で、実際に踏みました
                    if saw_title && !cur.trim().is_empty() {
                        out.push(std::mem::take(&mut cur));
                    }
                    if !saw_title {
                        // **前置き(属性だけの塊)は捨てます**(2026-08-24)。
                        // `:doctype: book` は書き手が付ける物なので、読み手が
                        // 抱えると2つの困り事になります — 中身の無い節が1つ
                        // 増えるか、1枚目の `= 題` が1行目に来なくなって
                        // *題が本文の字に落ちます*(実際に踏みました)
                        cur.clear();
                    }
                    saw_title = true;
                    // **次の行の題で、もう一度切らせません。** 印で切った直後に
                    // 題の枝がまた切ると、*前置きだけの塊が1つ増えます*
                    split_by_mark = true;
                    i += 1;
                    continue;
                } else if is_doc_title(t) {
                    // 印の無い `= 題` でも切ります(手で書いたファイル)。
                    // **2枚目からが切れ目** — 1枚目の題より前は属性です
                    if saw_title && !split_by_mark {
                        out.push(std::mem::take(&mut cur));
                    }
                    saw_title = true;
                    split_by_mark = false;
                }
            }
        }
        cur.push_str(line);
        cur.push('\n');
        i += 1;
    }
    out.push(cur);
    // 中身の無い塊(末尾の空行だけ)は文書として数えません
    out.retain(|s| !s.trim().is_empty());
    // **頭の空行を落とします。** `= 題` が1行目に来ないと、読み手が
    // 文書の題として取らず、字のまま本文に落ちます
    for s in out.iter_mut() {
        while s.starts_with('\n') {
            s.remove(0);
        }
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

/// 覚え書きの行の次(覚え書きは飛ばす)が `= 題` か `:名前: 値` か
/// 属性の項目の行か(`:名前: 値` `:名前:` `:名前!:`)。値は空か空白で始まる。
/// `:accept::` はラベル付きリストの項目で、属性ではない(本家と同じ。2026-09-03)
fn is_attr_entry(l: &str) -> bool {
    let Some(rest) = l.strip_prefix(':') else { return false };
    let Some((k, v)) = rest.split_once(':') else { return false };
    let k = k.strip_suffix('!').unwrap_or(k);
    (v.is_empty() || v.starts_with([' ', '\t']))
        && !k.is_empty()
        && k.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-')
}

/// `[.名前]` の直後に原文のままの行が来たとき、その名前を指定の行として
/// 原文のまま戻す(段落のスタイルとしては付ける先が無い。2026-09-03)
fn push_pending_style(doc: &mut Document, pending_style: &mut Option<String>, style_blank: &mut usize) {
    if let Some(name) = pending_style.take() {
        // 空行は `[.名前]` の行の前にあった数(この行を読んだ時に控えた物)
        let blank_before = std::mem::take(style_blank);
        let mut q = Paragraph {
            line_spacing: 1.0,
            style_id: Some("指定の行".to_string()),
            raw_adoc: Some(format!("{}[.{name}]", "\n".repeat(blank_before))),
            ..Default::default()
        };
        q.runs.push(Run { text: format!("[.{name}]"), size_pt: None, font: None, fmt: CharFormat::default() });
        doc.blocks.push(Block::Para(q));
    }
}

fn next_is_head(lines: &std::iter::Peekable<std::iter::Enumerate<std::str::Lines<'_>>>) -> bool {
    lines
        .clone()
        .map(|(_, l)| l.trim_end())
        .skip(1)
        .find(|l| !l.starts_with("//"))
        .is_some_and(|l| l.starts_with("= ") || is_attr_entry(l))
}

/// `[discrete]` の次(空行は飛ばす)が `= 題` か。
fn next_is_title(line: &[&str], at: usize) -> bool {
    line[at + 1..]
        .iter()
        .find(|l| !l.trim().is_empty())
        .is_some_and(|l| is_doc_title(l.trim_end()))
}

/// AsciiDoc(部分集合)→ 模型。**意味だけが入る** — 見た目の欄は触らない。
/// 形が壊れていれば Err、うちが扱わない書き方は [`parse_full`] の帳簿に出る
pub fn parse(src: &str) -> Result<Document, String> {
    parse_full(src).map(|(d, _)| d)
}

/// AsciiDoc (a subset) to (model, ledger).
///
/// The ledger lists markup that was read but is not ours. AsciiDoc has
/// much markup we do not handle (admonitions, code blocks, includes and
/// so on). Its text is kept, but its meaning is lost. Turning it silently
/// into body text left the writer unaware until they saw the result
/// (2026-08-18; eight tries until then all turned silently).
pub fn parse_full(src: &str) -> Result<(Document, Vec<String>), String> {
    let (doc, ledger) = parse_with_ledger(src)?;
    Ok((doc, ledger_lines(ledger)))
}

/// **Keeps the source of the text the document was read from**, so that [`write`] gives back
/// the text of every block that was not changed ([`crate::keep`]).
///
/// The text is cut at its blank lines (not inside a delimited block) into chunks. Each chunk is
/// read alone, and its blocks must be equal to the blocks the whole text gave at that place;
/// chunks that do not read the same alone (a list that goes on after a blank line, for one)
/// are joined with the next ones until they do. Where that fails the keep is not made, and the
/// document is written by the generator as before.
pub fn keep_source(doc: &mut Document, raw: &str) {
    doc.keep = None;
    let norm = |t: &str| t.replace("\r\n", "\n");
    let cuts = chunk_ranges(raw);
    if cuts.is_empty() {
        return;
    }
    let title_para = matches!(doc.blocks.first(), Some(Block::Para(p)) if p.style == ParaStyle::Title);
    let lead = title_para as usize;
    let has_head = title_para || !doc.attrs.is_empty() || !doc.props.title.is_empty();
    let mut first = 0;
    let mut head = String::new();
    let mut head_hash = 0;
    if has_head {
        // The head is the first chunk: the title, the attributes, up to the first blank line
        let (a, b) = cuts[0];
        let Ok((h, _)) = parse_with_ledger(&norm(&raw[a..b])) else {
            return;
        };
        let same_attrs = format!("{:?}", h.attrs) == format!("{:?}", doc.attrs);
        let same_lead = h.blocks.len() == lead && (lead == 0 || crate::keep::hash_block(&h.blocks[0]) == crate::keep::hash_block(&doc.blocks[0]));
        if !same_attrs || !same_lead || h.props.title != doc.props.title {
            return;
        }
        head = raw[..b].to_string();
        head_hash = crate::keep::hash_text(&[&head_text(doc)]);
        first = 1;
    }
    let want: Vec<u64> = crate::keep::hashes(&doc.blocks[lead.min(doc.blocks.len())..]);
    let body_start = if first == 1 { cuts[0].1 } else { 0 };
    let mut spans: Vec<(usize, String, String)> = Vec::new();
    // Where the span before starts
    let mut prev_at = None;
    // The footnotes before the text that is read, and before the span before it
    let (mut notes, mut prev_notes) = (0, 0);
    let pages = PagesOf::new(raw);
    let mut at = 0;
    let mut i = first;
    const MAX_JOIN: usize = 48;
    while i < cuts.len() {
        let mut done = false;
        for span in 1..=MAX_JOIN.min(cuts.len() - i) {
            let (a, b) = (cuts[i].0, cuts[i + span - 1].1);
            let found = chunk_hashes(raw, a, b, (prev_at, prev_notes), spans.last(), (&pages, notes), &norm).into_iter().find(|(hs, _)| at + hs.len() <= want.len() && want[at..at + hs.len()] == hs[..]);
            // A chunk without blocks (`<<<`, an anchor) says something about the next one
            if let Some((hs, n)) = found.filter(|(hs, _)| !hs.is_empty() || i + span == cuts.len()) {
                // The first chunk of the body takes the blank lines before it
                let from = if spans.is_empty() { body_start.min(a) } else { a };
                spans.push((hs.len(), raw[from..b].to_string(), String::new()));
                prev_at = Some(from);
                (prev_notes, notes) = (notes, n);
                at += hs.len();
                i += span;
                done = true;
                break;
            }
        }
        if !done {
            // The rest as one piece, if it reads the same as a whole
            let a = cuts[i].0;
            let from = if spans.is_empty() { body_start.min(a) } else { a };
            let rest = chunk_hashes(raw, a, raw.len(), (prev_at, prev_notes), spans.last(), (&pages, notes), &norm).into_iter().find(|(hs, _)| at + hs.len() == want.len() && want[at..] == hs[..]);
            let Some((hs, _)) = rest else { return };
            spans.push((hs.len(), raw[from..].to_string(), String::new()));
            at += hs.len();
            break;
        }
    }
    if at != want.len() {
        return;
    }
    // What follows the last chunk (nothing: the chunks cover the text to its end)
    let crlf = raw.contains("\r\n");
    doc.keep = Some(std::sync::Arc::new(crate::keep::SourceKeep::new(head, head_hash, lead, doc, spans, crlf, crate::keep_fine::Dialect::Adoc)));
    build_fine(doc);
}

/// The page in force at each place of a text, as the attribute lines of a head. A section break
/// keeps the page of the section that ends there, which was stated far above it
struct PagesOf(Vec<(usize, String)>);

impl PagesOf {
    fn new(raw: &str) -> PagesOf {
        let starts = crate::keep::line_starts(raw);
        let mut now: Vec<(String, String)> = Vec::new();
        let mut out = Vec::new();
        let mut open: Option<String> = None;
        let mut in_head = true;
        for w in starts.windows(2) {
            let l = raw[w[0]..w[1]].trim_end();
            if let Some(d) = &open {
                if l == d || (d == "```" && l.starts_with(d.as_str())) {
                    open = None;
                }
                continue;
            }
            if l.is_empty() {
                in_head = false;
                continue;
            }
            let said: Vec<(String, String)> = if in_head {
                PAGE_ATTR_KEYS.iter().filter_map(|k| {
                    let v = l.strip_prefix(':')?.strip_prefix(k)?.strip_prefix(':')?;
                    Some((k.to_string(), v.trim().to_string()))
                }).collect()
            } else if let Some(v) = page_attrs(l) {
                v
            } else {
                open = delimiter(l);
                continue;
            };
            if said.is_empty() {
                continue;
            }
            for (k, v) in said {
                now.retain(|(q, _)| *q != k);
                now.push((k, v));
            }
            let head: String = now.iter().map(|(k, v)| format!(":{k}: {v}\n")).collect();
            out.push((w[1], head));
        }
        PagesOf(out)
    }

    /// The head lines for the text that starts at `at`
    fn at(&self, at: usize) -> &str {
        let n = self.0.partition_point(|(end, _)| *end <= at);
        if n == 0 { "" } else { &self.0[n - 1].1 }
    }
}

/// The hashes of the blocks of the text `raw[a..b]`, as they may be read: after the span before
/// it (a block reads differently alone than after another one: a line that keeps the blank
/// lines before it), and alone. With each, how many footnotes there are up to its end.
fn chunk_hashes(
    raw: &str,
    a: usize,
    b: usize,
    (prev_at, prev_notes): (Option<usize>, usize),
    prev: Option<&(usize, String, String)>,
    (pages, notes): (&PagesOf, usize),
    norm: &dyn Fn(&str) -> String,
) -> Vec<(Vec<u64>, usize)> {
    let mut out = Vec::new();
    if let (Some((count, text, _)), Some(at)) = (prev, prev_at) {
        let page = pages.at(at);
        let end = if page.is_empty() { "" } else { "\n" };
        if let Ok((d, _)) = parse_part(&format!("{page}{end}{}{}", norm(text), norm(&raw[a..b])), prev_notes) {
            if d.blocks.len() >= *count {
                out.push((crate::keep::hashes(&d.blocks[*count..]), prev_notes + d.footnotes.len()));
            }
        }
    }
    if let Ok((d, _)) = parse_part(&format!("{}{}", before_chunk(raw, a, pages.at(a)), norm(&raw[a..b])), notes) {
        out.push((crate::keep::hashes(&d.blocks), notes + d.footnotes.len()));
    }
    out
}

/// Cuts the tables and lists of the kept source into units ([`crate::keep_fine`])
fn build_fine(doc: &mut Document) {
    let Some(mut keep) = doc.keep.take() else { return };
    if keep.lead_ok(doc) {
        let lead = keep.lead;
        let title_para = lead == 1;
        let geo = crate::layout::section_geometry(doc);
        let d: &Document = doc;
        std::sync::Arc::make_mut(&mut keep).build_fine(&d.blocks[lead..], crate::keep_fine::Dialect::Adoc, |from, to| {
            let mut run = String::new();
            write_blocks(&mut run, d, &geo, lead + from, lead + to, title_para);
            normalise_end(run)
        });
        // The writing above counted nothing that a save should tell
        WRITING.with(|w| *w.borrow_mut() = Default::default());
    }
    doc.keep = Some(keep);
}

/// The blank lines that end the text before `at`, as the reader counts them for the first line
/// of a chunk that is read alone
/// `page` is the head that states the page in force there
fn before_chunk(raw: &str, at: usize, page: &str) -> String {
    let n = raw[..at].lines().rev().take_while(|l| l.trim_matches([' ', '\t', '\r']).is_empty()).count();
    if n == 0 {
        return if page.is_empty() { String::new() } else { format!("{page}\n") };
    }
    // The blank lines count for the first line only after something that ends the head
    format!(":keep: 1\n{page}\n{}", "\n".repeat(n))
}

/// Takes the hashes of the blocks again, after the document was changed on opening
pub fn seal(doc: &mut Document) {
    let blocks = std::mem::take(&mut doc.blocks);
    if let Some(k) = doc.keep.as_mut() {
        std::sync::Arc::make_mut(k).reseal(&blocks);
    }
    doc.blocks = blocks;
    // The head is written from the attributes and the format the document has now
    let hh = crate::keep::hash_text(&[&head_text(doc)]);
    if let Some(k) = doc.keep.as_mut() {
        std::sync::Arc::make_mut(k).head_hash = hh;
    }
    build_fine(doc);
}

/// The byte ranges of the chunks of a text: a chunk is lines of text and the blank lines after
/// them. A blank line inside a delimited block (`----`, `====`, `|===`, a fence) does not end it.
fn chunk_ranges(raw: &str) -> Vec<(usize, usize)> {
    let starts = crate::keep::line_starts(raw);
    let n = starts.len().saturating_sub(1);
    let mut out = Vec::new();
    let mut open: Option<String> = None;
    let (mut start, mut has_text, mut in_tail) = (0usize, false, false);
    let mut prev_blank = true;
    for k in 0..n {
        let (a, b) = (starts[k], starts[k + 1]);
        // A full-width space is a letter, for the reader too
        let t = raw[a..b].trim_end_matches([' ', '\t', '\r', '\n']);
        let blank = t.is_empty();
        if open.is_none() && !blank && has_text && in_tail {
            out.push((start, a));
            start = a;
            has_text = false;
            in_tail = false;
        }
        if blank {
            if open.is_none() && has_text {
                in_tail = true;
            }
        } else {
            has_text = true;
            in_tail = false;
            match &open {
                Some(d) => {
                    let closes = if d == "```" { t.starts_with("```") } else { t == d };
                    if closes {
                        open = None;
                    }
                }
                None => {
                    // A line of marks right under a line of text is the underline of a heading
                    let under_text = !prev_blank && !raw[starts[k.saturating_sub(1)]..a].trim_start().starts_with(['[', '.']);
                    if let Some(d) = delimiter(t).filter(|_| !under_text) {
                        open = Some(d);
                    }
                }
            }
        }
        prev_blank = blank;
    }
    if start < raw.len() {
        out.push((start, raw.len()));
    }
    out
}

/// The line that closes a block opened by `t`, when `t` opens one
fn delimiter(t: &str) -> Option<String> {
    let c = t.chars().next()?;
    if t.starts_with("```") {
        return Some("```".to_string());
    }
    if t.starts_with("|===") {
        return Some("|===".to_string());
    }
    if t == "--" {
        return Some(t.to_string());
    }
    if "-.=*_+/".contains(c) && t.len() >= 4 && t.chars().all(|x| x == c) {
        return Some(t.to_string());
    }
    None
}

/// Each kind of markup we do not read, and the file's lines it is on
/// (from 1)
type Ledger = std::collections::BTreeMap<&'static str, Vec<usize>>;

/// The ledger as text. The first line it is on goes with each kind, so
/// the writer can say where to look (2026-09-28)
fn ledger_lines(ledger: Ledger) -> Vec<String> {
    ledger
        .into_iter()
        .map(|(k, v)| match v.as_slice() {
            [l] => format!("{k}({l} 行目)"),
            [l, ..] => format!("{k} × {}({l} 行目ほか)", v.len()),
            [] => k.to_string(),
        })
        .collect()
}

/// [`parse_full`] with the ledger before it is made into text
fn parse_with_ledger(src: &str) -> Result<(Document, Ledger), String> {
    parse_part(src, 0)
}

/// Takes away the last paragraph, a `[cols=…]` line or a title that belongs to the table being
/// read. A page break that went to it goes to the table
fn pop_lead(doc: &mut Document, pending: &mut bool, at: &mut usize) {
    if let Some(Block::Para(p)) = doc.blocks.pop() {
        if p.page_break_before {
            *pending = true;
            *at = doc.blocks.len();
        }
    }
}

/// `<<<` before a table or a block that is kept as it is written: the page break goes to that
/// block. A table has no break of its own, so an empty paragraph before it takes it
fn place_break(doc: &mut Document, pending: &mut bool, at: usize) {
    if !*pending || doc.blocks.len() <= at {
        return;
    }
    *pending = false;
    match &mut doc.blocks[at] {
        Block::Para(p) => p.page_break_before = true,
        Block::Table(_) => doc.blocks.insert(at, Block::Para(Paragraph { line_spacing: 1.0, page_break_before: true, ..Default::default() })),
    }
}

/// `notes` is how many footnotes stand before this text: their ids go on from there
fn parse_part(src: &str, notes: usize) -> Result<(Document, Ledger), String> {
    let mut ledger: Ledger = std::collections::BTreeMap::new();
    let mut doc = Document { kinsoku_rules: crate::doc::KinsokuRules::high(), ..Default::default() };
    // Two-line (setext) headings become the `=` form first (the older
    // AsciiDoc markup). That joins two lines into one, so `file_line` maps
    // each line of the joined text back to the file's line (from 1), and
    // the lines named in errors and the ledger are the file's (2026-09-30)
    let (src_atx, file_lines) = setext_to_atx(src);
    let file_line = |ln: usize| file_lines.get(ln).copied().unwrap_or(ln + 1);
    let src: &str = &src_atx;
    let mut lines = src.lines().enumerate().peekable();
    let mut pending_bookmarks: Vec<String> = Vec::new();
    // 継いでいる段落(塊の番号と、貯めた原文)。段落の終わりでまとめて読む
    let mut pending: Option<(usize, String)> = None;
    let mut pending_break = false;
    // How many blocks there were at the `<<<`
    let mut break_at = 0usize;
    let mut pending_style: Option<String> = None;
    // `[.名前]` の行の前にあった空行の数(指定の行として戻すときに使う)
    let mut style_blank = 0usize;
    let mut in_quote = false;
    let mut fresh_note = notes;
    // 直前の行が「継げる本文」だったか(空行と特別な行で倒れる)
    let mut prev_is_body = false;
    // **直前の行もラベル付きリストだったか。** 空行で切れた2つ目の一覧に
    // 印を付けるために要ります(印が無いと書き戻しで空行が消えて、
    // 別々の一覧が1つに繋がります)
    let mut prev_is_desc_list = false;
    // 字下げの段落(literal)の途中か
    let mut in_literal = false;
    // 直前に続いた空行の数
    let mut blank_run = 0usize;
    // 直前の段落が一覧の項目か(項目の直後の `.題` `:名前:` `== 見出し` は字として継ぐ)
    let mut prev_is_list_item = false;
    // 節。`[page-…]` の行で前の段落に節の印を付け、そこからの用紙を持つ
    let mut cur_page: Option<crate::PageSetup> = None;
    // 直前に節の印を付けた塊(次の行が `<<<` なら改ページする節にする)
    let mut sect_just: Option<usize> = None;

    // 文書の頭: `= 題名` と `:鍵: 値`。**空行までが頭**(本家の作法)
    let mut head_done = false;
    // 頭に入ったか(`= 題` か `:鍵:` を1つでも見たか)。見ていない文書の
    // 1行目を頭の行と誤らないための旗
    let mut in_head = false;
    while let Some((_, line)) = lines.peek().copied() {
        // (a full-width space is a letter)
        let l = line.trim_end_matches([' ', '\t', '\r']);
        // 頭の前や中の覚え書き(`// tag::title[]` など)は、頭の原文の行として
        // 持ち越します。前は頭を打ち切っていたので、続く `= 題` が本文の
        // 見出しになり、その次の `:名前: 値` が題に混ざりました(2026-09-02)
        if !head_done && l.starts_with("//") && (in_head || next_is_head(&lines)) {
            doc.attrs.push((String::new(), l.to_string()));
            lines.next();
            continue;
        }
        if !head_done && !matches!(doc.blocks.first(), Some(Block::Para(p)) if p.style == ParaStyle::Title) && l.starts_with("= ") {
            let title = l[2..].trim().to_string();
            // **表題は本文の段落にもする**(2026-08-18)。文書の情報にしか
            // 入れないと紙面に出ず、開いた人には題名が消えて見えます。
            // `props.title` にも同じ字を入れて、docx の文書の情報と往復します
            doc.props.title = title.clone();
            let mut p = Paragraph {
                style: ParaStyle::Title,
                line_spacing: 1.0,
                ..Default::default()
            };
            // The marks of the title are marks, as in Asciidoctor (`= The *new* book`)
            p.runs = match parse_inline(&title, &mut doc, &mut fresh_note) {
                Ok(runs) if !runs.is_empty() => runs,
                _ => vec![Run { text: title, size_pt: None, font: None, fmt: CharFormat::default() }],
            };
            doc.props.title = p.runs.iter().map(|r| r.text.as_str()).collect();
            doc.blocks.push(Block::Para(p));
            in_head = true;
            lines.next();
            continue;
        }
        if !head_done {
            if let Some(rest) = l.strip_prefix(':') {
                if let Some((k, v)) = rest.split_once(':').filter(|(_, v)| v.is_empty() || v.starts_with([' ', '\t'])) {
                    let (k, v) = (k.trim().to_string(), v.trim().to_string());
                    // **知らない名前も捨てません。** AsciiDoc の文書は頭に
                    // 属性を並べます(`:author:` `:revdate:` など)。捨てると、
                    // 普通の AsciiDoc を開いて保存しただけで消えます
                    // (2026-08-18。それまでは知らない名前で読むのをやめていました)
                    if is_format_key(&k) {
                        doc.template = Some(v.clone());
                    }
                    if k == "title" && doc.props.title.is_empty() {
                        doc.props.title = v.clone();
                    }
                    doc.attrs.push((k, v));
                    in_head = true;
                    lines.next();
                    continue;
                }
            }
            if l.is_empty() {
                head_done = true;
                lines.next();
                continue;
            }
            // **頭は空行まで続きます**(本家の作法)。`:鍵: 値` でない行
            // (著者の行など)も**そのまま持ち越します** — 前はここで頭を
            // 打ち切っていたので、後ろに並ぶ属性が本文に落ち、書き戻しで
            // 消えていました(2026-08-18、本家の README で見つけた)。
            // 鍵が空の項目は「原文のままの行」の印です
            if in_head {
                doc.attrs.push((String::new(), l.to_string()));
                lines.next();
                continue;
            }
            // 頭の印が1つも無い文書は、そのまま本文へ
        }
        break;
    }

    while let Some((ln, line)) = lines.next() {
        place_break(&mut doc, &mut pending_break, break_at);
        // 行末は半角の空白だけ落とす(全角の空白と U+2028 は字。本家は \n でしか切らない)
        let l = line.trim_end_matches([' ', '\t', '\r']);
        if l.is_empty() {
            prev_is_body = false; // 空行が段落の切れ目
            prev_is_desc_list = false;
            prev_is_list_item = false;
            blank_run += 1;
            continue;
        }
        // この行の前にあった空行の数(原文のままの行が、書き戻しで空きを保つのに使う)
        let blank_before = std::mem::take(&mut blank_run);
        // 印(箇条書き・番号・項目)は字下げしてあってもよい(本家の作法)。
        // 字下げの段落(literal)と取り違えないよう、先に見ておく
        let lt = l.trim_start();
        let list_like = is_bullet(lt, '*').is_some()
            || is_dash_bullet(lt).is_some()
            || is_bullet(lt, '.').is_some()
            || is_numbered_marker(lt).is_some()
            || is_labelled(lt)
            || vendor_only_syntax(lt).is_some_and(|(_, r)| r == "コールアウト");
        // **字下げの段落(literal)。** 段落の頭の行が空白で始まれば、その段落は
        // 字のまま組む物で、行も継ぎません(本家の作法)。原文のまま持ちます
        let indented = line.starts_with(' ') || line.starts_with('\t');
        if indented && !list_like && (!prev_is_body || in_literal) {
            ledger.entry("字下げの段落(literal)").or_default().push(file_line(ln));
            // 直前の `[.役割]` と錨は、この段落の前に原文のまま戻す(2026-09-03。
            // 前は次の普通の段落に付いて、字下げの段落の後ろに出ていた)
            push_pending_style(&mut doc, &mut pending_style, &mut style_blank);
            let mut lead = String::new();
            for bm in pending_bookmarks.drain(..) {
                lead.push_str(&format!("[[{bm}]]\n"));
            }
            let mut p = Paragraph {
                line_spacing: 1.0,
                style_id: Some("字下げ".to_string()),
                raw_adoc: Some(format!("{lead}{}", if next_is_blank(&mut lines) { format!("{l}\n") } else { l.to_string() })),
                ..Default::default()
            };
            p.runs.push(Run { text: l.to_string(), size_pt: None, font: None, fmt: CharFormat::default() });
            doc.blocks.push(Block::Para(p));
            prev_is_body = false;
            prev_is_desc_list = false;
            in_literal = true;
            continue;
        }
        in_literal = false;
        // **節の用紙**(asciidoctor-pdf の書き方)。この行で前の段落までが
        // 1つの節になり、ここから先は新しい用紙です。次の行が `<<<` なら
        // 改ページし、無ければ続き(continuous)の節です
        // **一覧の項目の直後(空行なし)の `.題` `:名前: 値` `== 見出し` は、項目の字の続き**
        // (本家の作法。2026-09-03)。ブロックの題や属性や見出しとして読みません
        let folds_into_item = prev_is_body
            && prev_is_list_item
            && (l.starts_with('.') && !l.starts_with(". ") && !is_bullet(l, '.').is_some()
                || is_attr_entry(l)
                || heading_of(l).is_some());
        if folds_into_item {
            if let Some((_, src)) = pending.as_mut() {
                src.push_str(seam_src(src, l));
                src.push_str(l);
            }
            continue;
        }
        if let Some(attrs) = page_attrs(l) {
            let base = match cur_page {
                Some(pg) => pg,
                None => match doc.page {
                    Some(pg) => pg,
                    None => page_from_attrs(&doc.attrs).map_err(|e| format!("頭の属性: {e}"))?.unwrap_or_default(),
                },
            };
            let brk = crate::SectionBreak { raw: String::new(), page: base, continuous: true, hf: Default::default() };
            match doc.blocks.last_mut() {
                Some(Block::Para(p)) if p.sect.is_none() => p.sect = Some(brk),
                _ => doc.blocks.push(Block::Para(Paragraph { line_spacing: 1.0, sect: Some(brk), ..Default::default() })),
            }
            sect_just = Some(doc.blocks.len() - 1);
            cur_page = Some(apply_page_attrs(base, &attrs).map_err(|e| format!("{} 行目: {e}", file_line(ln)))?);
            prev_is_body = false;
            prev_is_desc_list = false;
            continue;
        }
        if let Some((what, role)) = vendor_only_syntax(l) {
            // **種類が分かる塊は帳簿に載せません**(2026-09-03)。コード・字のまま・
            // 例・傍注・覚え書き・そのまま通すブロックは中身に種類の名前が付き、画面と
            // 紙と Web で種類どおりに出ます。オープンブロック(`--` `~~~~`)と表の別記法は
            // まだ中身を読まないので載せたままです
            let wakaru = role == "ブロックの区切り" && !what.starts_with("オープンブロック") && !what.starts_with("表(");
            if !wakaru {
                ledger.entry(what).or_default().push(file_line(ln));
            }
            // **原文のまま持ち越し、役割の名前を付けます。**
            // 意味は分からなくても、字は壊さず返し、テンプレートで見た目を
            // 決められるようにします(2026-08-18)。役割が空の物
            // (属性の参照)は、行そのものはうちの書き方なので普通に読みます
            if !role.is_empty() {
                // 後ろに空行があればそれも原文に含める(塊の中で行が
                // 離れず、塊の外では離れる — 元のままに返るのはこの形だけ)
                // **一覧の中に来る行は、前の空行の数と錨も原文に含めます。**
                // 空行の数は本家にとって意味(どの項目に付くか・一覧が切れるか)
                // なので、書き戻しで数を保ちます(2026-09-03)
                // `[.名前]` の直後に原文のままの行(ブロックの区切り・横の区切り線など)が
                // 来たら、その名前は指定の行として原文のまま戻す(段落のスタイルと
                // しては付ける先が無い。2026-09-03)
                // ただしブロックの題(`.題`)の前の役割と錨は、題の後ろの表や塊の物なので
                // 消費しない(`[.tables]` `.売上台帳` `|===` の並び)
                // `[cols=...]` also belongs to the table below (`[.shapes]` `.name` `[cols]` `|===`)
                if role != "ブロックの題" && !(role == "指定の行" && cols_of(l).is_some()) {
                    push_pending_style(&mut doc, &mut pending_style, &mut style_blank);
                }
                let keeps_blanks = matches!(role, "覚え書き" | "コールアウト" | "指定の行" | "条件" | "取り込み" | "引用の作者");
                // 直前の原文のままの行が後ろの空行を1つ抱えていれば、その分は引く
                let prev_took_blank = matches!(doc.blocks.last(), Some(Block::Para(q))
                    if q.raw_adoc.as_deref().is_some_and(|r| r.ends_with('\n')));
                // 塊の前の錨(`[[名前]]` `[[名前,字]]`)も、どの役割でも原文に戻す
                let mut lead: String = if keeps_blanks {
                    "\n".repeat(blank_before.saturating_sub(prev_took_blank as usize))
                } else {
                    String::new()
                };
                // (`[cols=...]` with an anchor before it is still the line of the table)
                if role != "ブロックの題" && !(role == "指定の行" && cols_of(l).is_some()) {
                    for bm in pending_bookmarks.drain(..) {
                        lead.push_str(&format!("[[{bm}]]\n"));
                    }
                }
                let raw = |l: &str, blank_line: bool, doc: &mut Document| {
                    let mut p = Paragraph {
                        line_spacing: 1.0,
                        style_id: Some(role.to_string()),
                        raw_adoc: Some(format!("{lead}{}", if blank_line { format!("{l}\n") } else { l.to_string() })),
                        ..Default::default()
                    };
                    // ブロックの題は先頭の `.` を取った字で見せます(原文は raw_adoc)
                    let shown = if role == "ブロックの題" { l.trim_start().trim_start_matches('.').to_string() } else { l.to_string() };
                    if role == "横の区切り線" {
                        // A rule is drawn as a line under an empty paragraph (screen and paper
                        // alike); the source line stays in `raw_adoc`, which is what is written back
                        // The colour is the one the template's `横の区切り線` style has (8A8A8A)
                        let pen = crate::doc::BorderPen::parse("single", Some("6"), Some("1"), Some("8A8A8A"));
                        p.border = crate::doc::ParaBorder { bottom: true, space_pt: 1.0, w_pt: 0.75, pens: [None, None, pen, None, None], ..Default::default() };
                    } else {
                        p.runs.push(Run {
                            text: shown,
                            size_pt: None,
                            font: None,
                            fmt: CharFormat::default(),
                        });
                    }
                    doc.blocks.push(Block::Para(p));
                };
                let empty = |it: &mut std::iter::Peekable<_>| -> bool { next_is_blank(it) };
                raw(l, empty(&mut lines), &mut doc);
                // 区切りの塊(`----` など)は**閉じるまでまるごと**持ち越す
                prev_is_body = false; // 原文のままの行に続きを繋がない
                prev_is_desc_list = false;
                if role == "ブロックの区切り" {
                    let mark = l.trim_end().to_string();
                    // 中身のスタイル名。直前の指定の行(`[source,python]` など)は
                    // 今しがた raw() が押した区切りの1つ前に居ます
                    let spec: Option<String> = match doc.blocks.len().checked_sub(2).map(|i| &doc.blocks[i]) {
                        Some(Block::Para(q)) if q.style_id.as_deref() == Some("指定の行") => {
                            Some(q.runs.iter().map(|r| r.text.as_str()).collect())
                        }
                        _ => None,
                    };
                    let inner_style = block_inner_style(&mark, spec.as_deref());
                    while let Some((_, l2)) = lines.next() {
                        let closing = l2.trim_end() == close_mark(&mark);
                        if closing {
                            // 閉じの印。後ろの空行も原文に含めて持ち越す
                            let blank_line = empty(&mut lines);
                            let mut q = Paragraph {
                                line_spacing: 1.0,
                                style_id: Some("ブロックの区切り".to_string()),
                                raw_adoc: Some(if blank_line {
                                    format!("{}\n", l2.trim_end())
                                } else {
                                    l2.trim_end().to_string()
                                }),
                                ..Default::default()
                            };
                            q.runs.push(Run {
                                text: l2.trim_end().to_string(),
                                size_pt: None,
                                font: None,
                                fmt: CharFormat::default(),
                            });
                            doc.blocks.push(Block::Para(q));
                            break;
                        }
                        // **塊の中身は画面で直せます**(2026-08-18)。
                        // 原文のまま持ち越すのをやめ、普通の段落にしました。
                        // 字は読んだまま入れます — 塊の中の `*` は太字の印では
                        // ないので、行の中の書き方として読んではいけません。
                        // 空行も1つの段落として残します(前は落ちていました)
                        doc.blocks.push(Block::Para(Paragraph {
                            line_spacing: 1.0,
                            style_id: Some(inner_style.to_string()),
                            runs: vec![Run {
                                text: l2.trim_end().to_string(),
                                size_pt: None,
                                font: None,
                                fmt: CharFormat::default(),
                            }],
                            ..Default::default()
                        }));
                    }
                }
                continue;
            }
        }
        if l == "____" {
            in_quote = !in_quote;
            continue;
        }
        // **引用の段落の作者の行**(`"…"` で始まる段落の直後の `-- 名前, 出典`)。
        // 原文のまま持ち、前の段落の直後に書き戻す(2026-09-03)
        if l.starts_with("-- ") && pending.as_ref().is_some_and(|(_, src)| src.starts_with('"')) {
            flush_pending(&mut pending, &mut doc, &mut fresh_note)?;
            let mut p = Paragraph {
                line_spacing: 1.0,
                style_id: Some("引用の作者".to_string()),
                raw_adoc: Some(if next_is_blank(&mut lines) { format!("{l}\n") } else { l.to_string() }),
                ..Default::default()
            };
            p.runs.push(Run { text: l.to_string(), size_pt: None, font: None, fmt: CharFormat::default() });
            doc.blocks.push(Block::Para(p));
            prev_is_body = false;
            continue;
        }
        // **一覧の続き `+`。** 次の段落を上の項目に付ける印。原文のまま持ち、
        // 前後の段落とは継がない(2026-09-03。前は次の段落の字に混ざっていた)
        if l == "+" {
            flush_pending(&mut pending, &mut doc, &mut fresh_note)?;
            // 前の空行の数を保つ(空行の数で、どの段の項目に付くかが決まる)
            let prev_took_blank = matches!(doc.blocks.last(), Some(Block::Para(q))
                if q.raw_adoc.as_deref().is_some_and(|r| r.ends_with('\n')));
            let mut p = Paragraph {
                line_spacing: 1.0,
                style_id: Some("一覧の続き".to_string()),
                raw_adoc: Some(format!("{}+", "\n".repeat(blank_before.saturating_sub(prev_took_blank as usize)))),
                ..Default::default()
            };
            p.runs.push(Run { text: "+".to_string(), size_pt: None, font: None, fmt: CharFormat::default() });
            doc.blocks.push(Block::Para(p));
            prev_is_body = false;
            continue;
        }
        if l == "<<<" {
            // `[page-…]` の直後の `<<<` は、その節の始め方(改ページ)です
            if sect_just.is_some() && sect_just == doc.blocks.len().checked_sub(1) {
                if let Some(Block::Para(p)) = doc.blocks.last_mut() {
                    if let Some(sb) = p.sect.as_mut() {
                        sb.continuous = false;
                    }
                }
                sect_just = None;
            } else {
                pending_break = true;
                break_at = doc.blocks.len();
            }
            continue;
        }
        if let Some(name) = l.strip_prefix("[[").and_then(|s| s.strip_suffix("]]")) {
            pending_bookmarks.push(name.to_string());
            continue;
        }
        // 段落のスタイル名(次の塊に掛かる)
        if let Some(name) = l.strip_prefix("[.").and_then(|s| s.strip_suffix(']')) {
            // `[.output,subs=…]` のように他の指定が並ぶ物は、指定の行として原文のまま
            if !name.is_empty() && !name.contains(['[', ']', '#', ' ', ',', '=']) {
                pending_style = Some(name.to_string());
                style_blank = blank_before;
                continue;
            }
        }
        if is_table_delim(l) {
            let mut rows: Vec<&str> = Vec::new();
            let mut closed = false;
            // **1行目の後ろの空行が「見出しの行」の印**(AsciiDoc の作法)
            let mut heading_line = false;
            // `|===` の直後が空行なら、見出しの行は無い(本家の作法。2026-09-03)
            let mut no_header = false;
            // 空行を見た時点で本当の行が何行あったか(印の行は数えません)
            let mut real_line = 0usize;
            // いま `a|` のセルの中にいるか(続きの行では持ち越します)
            let mut in_anchor = false;
            // `|===` の中身の原文(控えにする)
            let mut body = String::new();
            for (_, tl) in lines.by_ref() {
                // **末尾は半角の空きだけ落とします。** 全角の空白(U+3000)は
                // 日本語の様式では字下げなので、落とすと見た目が変わります
                let tl = tl.trim_end_matches([' ', '\t', '\r']);
                if is_table_delim(tl) {
                    closed = true;
                    break;
                }
                body.push_str(tl);
                body.push('\n');
                if tl.is_empty() {
                    if real_line == 0 {
                        no_header = true;
                        continue;
                    }
                    // 1行目の後ろの空行は**見出しの印**(今までどおり)。
                    // ただし `a|` のセルの中の空行は段落の切れ目なので、
                    // 見出しの印と取り違えません
                    if real_line == 1 && !in_anchor && !no_header {
                        heading_line = true;
                        continue;
                    }
                    // それ以外の空行は `a|` のセルの中の段落の切れ目かも
                    // しれないので、印として残して後で見分けます
                    if real_line > 0 {
                        rows.push(TABLE_BLANK_ROW);
                    }
                    continue;
                }
                real_line += 1;
                // セルの頭がある行だけ、種類を取り直します
                if let Some(a) = cell_kind(tl) {
                    in_anchor = a;
                }
                rows.push(tl);
            }
            if !closed {
                return Err(format!("{} 行目: |=== が閉じていません", file_line(ln)));
            }
            // **桁の数は先に `[cols=]` から取ります。** `a|` のセルは中身が
            // 次の行に続くので、「最初の行のセルの数」では数えられません
            let col_spec = match doc.blocks.last() {
                Some(Block::Para(prev)) if prev.style_id.as_deref() == Some("指定の行") => {
                    cols_of(prev.raw_adoc.as_deref().unwrap_or("")).map(|ratio| ratio.len())
                }
                _ => None,
            };
            let mut t = parse_table_lines(&rows, &mut doc, &mut fresh_note, col_spec)?;
            t.header_row |= heading_line && !no_header;
            keep_table_raw(&mut t, &body);
            // **直前の `[cols="1,3"]` は表の物です**(2026-08-18)。原文のまま
            // 持ち越した段落として残っているので、取り込んで消します。
            // 残したままだと、書くときに二重に出ます
            if let Some(Block::Para(prev)) = doc.blocks.last() {
                if prev.style_id.as_deref() == Some("指定の行") {
                    if let Some(ratio) = cols_of(prev.raw_adoc.as_deref().unwrap_or("")) {
                        t.col_ratio = ratio;
                        pop_lead(&mut doc, &mut pending_break, &mut break_at);
                        // **読めたので帳簿から下げます**(2026-08-19、表の題と
                        // 同じ作法)。桁の割合は表に取り込んだので、
                        // 「読み飛ばした」と言うと嘘になります
                        if let Some(n) = ledger.get_mut("ブロックの指定([…])") {
                            n.pop();
                            if n.is_empty() {
                                ledger.remove("ブロックの指定([…])");
                            }
                        }
                    }
                }
            }
            // **直前の `.題` も表の物です**(2026-08-18)。表の名前になるので、
            // 原文のまま持ち越すのをやめて表に入れます
            if let Some(Block::Para(prev)) = doc.blocks.last() {
                if prev.style_id.as_deref() == Some("ブロックの題") {
                    // 字は `.` を取った題そのもの(2026-09-03。前は原文の字だった)
                    let title: String = prev.runs.iter().map(|r| r.text.as_str()).collect();
                    if !title.trim().is_empty() {
                        let name = title.trim();
                        t.title = Some(name.to_string());
                        pop_lead(&mut doc, &mut pending_break, &mut break_at);
                        // **読めたので帳簿から下げます。** 表の題は取り込んだ
                        // ので、「読めなかった」と言うと嘘になります
                        if let Some(n) = ledger.get_mut("ブロックの題(.題)") {
                            n.pop();
                            if n.is_empty() {
                                ledger.remove("ブロックの題(.題)");
                            }
                        }
                    }
                }
            }
            // **直前の `[.name]` は表の役割です**(2026-08-26)
            if let Some(role) = pending_style.take() {
                t.role = Some(role);
            }
            doc.blocks.push(Block::Table(t));
            continue;
        }
        if let Some(rest) = l.strip_prefix("table::") {
            // A table kept in another file (a large table of a workbook). The
            // title line and the `[.role]` before it belong to the table, as
            // they do for a `|===` table.
            let (target, attrs) = split_macro_target(rest)
                .ok_or_else(|| format!("{} 行目: table:: の形が読めません", file_line(ln)))?;
            let mut t = Table {
                external: Some(ExternalTable { target: target.to_string(), attrs: attrs.to_string(), ..Default::default() }),
                ..Default::default()
            };
            if let Some(Block::Para(prev)) = doc.blocks.last() {
                if prev.style_id.as_deref() == Some("ブロックの題") {
                    let title: String = prev.runs.iter().map(|r| r.text.as_str()).collect();
                    if !title.trim().is_empty() {
                        t.title = Some(title.trim().to_string());
                        pop_lead(&mut doc, &mut pending_break, &mut break_at);
                        if let Some(n) = ledger.get_mut("ブロックの題(.題)") {
                            n.pop();
                            if n.is_empty() {
                                ledger.remove("ブロックの題(.題)");
                            }
                        }
                    }
                }
            }
            if let Some(role) = pending_style.take() {
                t.role = Some(role);
            }
            doc.blocks.push(Block::Table(t));
            continue;
        }
        if let Some(rest) = l.strip_prefix("image::") {
            let (path, attrs) = split_macro_target(rest)
                .ok_or_else(|| format!("{} 行目: image:: の形が読めません", file_line(ln)))?;
            let mut p = base_para(&mut pending_bookmarks, &mut pending_break, &mut pending_style);
            p.images_new.push(InlineImage { shape: None,
                bytes: std::sync::Arc::new(Vec::new()),
                w_mm: 0.0,
                h_mm: 0.0,
                tex: None,
                src: Some(path.to_string()),
                off: 0,
                fill: None,
                parts: Vec::new(), valign: Default::default(),
            });
            // **`[…]` の中身(代替の字・幅・リンク)は原文のまま持ちます**(2026-09-03)。
            // 模型には代替の字の欄が無いので、行を丸ごと覚えて書き戻しで返します。
            // 錨や改ページの印を抱えた段落は、原文の道では書けないので普通に書きます
            if !attrs.trim().is_empty() && p.bookmarks.is_empty() && !p.page_break_before && p.style_id.is_none() {
                let blank_line = next_is_blank(&mut lines);
                p.raw_adoc = Some(if blank_line { format!("{l}\n") } else { l.to_string() });
            }
            doc.blocks.push(Block::Para(p));
            continue;
        }
        if let Some(rest) = l.strip_prefix("stem:[") {
            let tex = rest
                .strip_suffix(']')
                .ok_or_else(|| format!("{} 行目: stem:[ が閉じていません", file_line(ln)))?;
            let mut p = base_para(&mut pending_bookmarks, &mut pending_break, &mut pending_style);
            p.images_new.push(InlineImage { shape: None,
                bytes: std::sync::Arc::new(Vec::new()),
                w_mm: 0.0,
                h_mm: 0.0,
                tex: Some(tex.to_string()),
                src: None,
                off: 0,
                fill: None,
                parts: Vec::new(), valign: Default::default(),
            });
            doc.blocks.push(Block::Para(p));
            continue;
        }
        // 見出し・リスト・本文
        let mut p = base_para(&mut pending_bookmarks, &mut pending_break, &mut pending_style);
        let body = if let Some(rest) = heading_of(l) {
            let (n, text) = rest;
            p.style = ParaStyle::Heading(n);
            text
        } else if let Some((name, text)) = is_admon(l) {
            // 註記(`NOTE: 文`)。**印は字に残しません** — どれなのかは
            // 段落のスタイルが持ちます(2026-08-18)
            p.style_id = Some(name.to_string());
            text
        } else if is_labelled(l) {
            // ラベル付きリスト(`項目:: 値`)。**`::` は字のまま残します** —
            // 画面で項目も値も直せて、書き戻しもそのままです(2026-08-18)
            // **空行で切れた2つ目の一覧には、始めの印を付けます。**
            // 付けないと、書き戻しで空行が落ちて1つに繋がります
            let cont = prev_is_desc_list
                || !matches!(doc.blocks.last(), Some(Block::Para(q))
                             if q.style_id.as_deref().is_some_and(is_desc_list));
            p.style_id = Some(if cont {
                "説明のリスト".to_string()
            } else {
                DESC_LIST_START.to_string()
            });
            l
        } else if let Some((tab, rest)) = is_bullet(lt, '*') {
            // **入れ子の箇条書き**(`**` `***`)。AsciiDoc は印の数が段です
            p.list = ListKind::Bullet;
            p.indent = tab;
            rest
        } else if let Some(rest) = is_dash_bullet(lt) {
            // **`-` の箇条書き。** AsciiDoc は `*` と `-` の両方を受けます。
            // `-` は1段目だけで、入れ子にはできません(本家の決め)。
            // 見ていなかったので、2つの項目が1つの段落に潰れ、印の `-` も
            // 字のまま出ていました(2026-08-27 に実物の PDF で気づいた)。
            // 印は覚えておいて、書くときも `-` で返します(`*` と混ぜると
            // 本家は入れ子と読むので、変えてはいけない。2026-09-03)
            p.list = ListKind::Bullet;
            p.indent = 0;
            p.list_text = Some("-".to_string());
            rest
        } else if let Some((tab, rest)) = is_bullet(lt, '.') {
            p.list = ListKind::Number;
            p.indent = tab;
            rest
        } else if let Some((mark, rest)) = is_numbered_marker(lt) {
            // 番号を明示した一覧(`7.` `a.` `i)` `IV)`)。印を覚えて、そのまま返す
            p.list = ListKind::Number;
            p.indent = 0;
            p.list_text = Some(mark.to_string());
            rest
        } else {
            l
        };
        if in_quote {
            p.style = ParaStyle::Quote;
        }
        // **継ぐかどうかは、字を読む前に決まります**(見出しか・箇条書きか・
        // 名前つきか)。継ぐなら字を貯めて、段落の終わりでまとめて読みます
        // 引用の塊(`____`)の中の行も、空行までは1つの段落(2026-09-03。前は
        // 1行ごとに別の段落になり、段落の間の空行が書き戻しで消えていた)
        let continued = prev_is_body
            && matches!(p.style, ParaStyle::Body | ParaStyle::Quote)
            && pending.as_ref().is_none_or(|(i, _)| matches!(doc.blocks.get(*i), Some(Block::Para(q)) if q.style == p.style))
            && p.list == ListKind::None
            && p.bookmarks.is_empty()
            && p.style_id.is_none()
            && !p.page_break_before;
        if !continued {
            flush_pending(&mut pending, &mut doc, &mut fresh_note)?;
        }
        // 継ぐ行の頭の空白は落とします(続きの印であって、字ではありません)
        // (a full-width space is a letter)
        let body = if continued { body.trim_start_matches([' ', '\t']) } else { body };
        // **続く行は同じ段落に継ぐ**(AsciiDoc の作法)。段落の切れ目は空行で、
        // 行の折り返しではありません。80 桁で折った普通の AsciiDoc を開くと、
        // 前は行ごとにバラバラの段落になり、保存で空行が入って構造が変わって
        // いました(2026-08-18)。**継ぎ目に空白は入れません** — 日本語の文を
        // 行で折っても語が割れないようにするためです
        // **1行で1つと決まっている段落には、次の行を継ぎません。**
        // 註記(`NOTE: 文`)とラベル付きリスト(`項目:: 値`)がそれです。
        //
        // 利用者が付けた名前(`[.強調の囲み]`)は別です。**普通の段落と同じで、
        // 何行にもわたって書けます**(2026-08-18 に見本を揃えたとき、
        // 2行目が別の段落になって気づきました)
        // **箇条書きの項目にも、続きの行は継ぎます。** AsciiDoc では
        // 空行までが1つの項目です(2026-08-18 に設計文書を読み返して
        // 見つけました — 続きの行が別の段落になり、字下げの塊に化けて
        // いました)
        // **見出しには続きの行を継ぎません**(見出しは1行の物)。継ぐと
        // 直後の `:名前: 値` や本文が題名に混ざります(2026-09-02 に本家の
        // 手引きで見つけた)
        // **項目だけのラベル付きリスト(`項目::`)には、次の行(説明)を継ぎます**
        // (2026-09-03。本家は説明を次の行に書く形も受ける)
        // ラベル付きリストの項目にも続きの行を継ぎます(本家は説明の続きとして読む。
        // 2026-09-03。前は「1行で1つ」だったので続きが別の段落になっていた)
        // 註記(`NOTE: 文`)にも続きの行を継ぎます(本家は空行まで1つの註記。
        // 2026-09-03 に本家の手引きで、2行目が別の段落になっているのを見つけた)
        prev_is_body = p.raw_adoc.is_none()
            && !matches!(p.style, ParaStyle::Heading(_) | ParaStyle::Title);
        prev_is_list_item = p.list != ListKind::None || p.style_id.as_deref().is_some_and(is_desc_list);
        prev_is_desc_list = p.style_id.as_deref().is_some_and(is_desc_list);
        if continued {
            if let Some((_, src)) = pending.as_mut() {
                // **行末の ` +` は AsciiDoc の改行**です。段落の中の改行として
                // 字に持ち、書くときに ` +` に戻します(2026-09-02)
                if let Some(head) = src.strip_suffix(" +") {
                    src.truncate(head.len());
                    src.push('\n');
                } else {
                    src.push_str(seam_src(src, body));
                }
                src.push_str(body);
                continue;
            }
        }
        doc.blocks.push(Block::Para(p));
        pending = Some((doc.blocks.len() - 1, body.to_string()));
    }
    flush_pending(&mut pending, &mut doc, &mut fresh_note)?;
    place_break(&mut doc, &mut pending_break, break_at);
    // 最後の節の用紙。節が無ければ頭の `:page-…:` だけを見ます(無ければ None のまま =
    // テンプレートが決めます)
    match cur_page {
        Some(pg) => doc.page = Some(pg),
        None => {
            if doc.page.is_none() {
                doc.page = page_from_attrs(&doc.attrs).map_err(|e| format!("頭の属性: {e}"))?;
            }
        }
    }
    Ok((doc, ledger))
}

fn base_para(
    bookmarks: &mut Vec<String>,
    brk: &mut bool,
    style: &mut Option<String>,
) -> Paragraph {
    // A bookmark made by an anchor `[[name]]` covers the paragraph after it:
    // the end is at `usize::MAX`, which means the end of the text (it is
    // fitted to the text at the first edit, and saving clamps it)
    let mut marks = Vec::new();
    for name in std::mem::take(bookmarks) {
        let [s, e] = crate::BookmarkMark::pair(&name, usize::MAX);
        marks.insert(marks.iter().filter(|m: &&crate::BookmarkMark| m.start).count(), s);
        marks.push(e);
    }
    Paragraph {
        bookmarks: marks,
        page_break_before: std::mem::take(brk), column_break_before: false,
        style_id: style.take(),
        ..Default::default()
    }
}

/// Rewrites two-line (setext) headings, a text line underlined, into the
/// `=` form. This is the older AsciiDoc markup (2026-09-03).
///
/// A text line followed by a line of one repeated character (`=` `-` `~`
/// `^` `+`), within one character of the text line's length, is a heading.
/// `=` is the document title, `-` is `==`, `~` is `===`, `^` is `====` and
/// `+` is `=====`. Lines inside delimited blocks are left alone. Saving
/// writes the `=` form, so the text changes, but Asciidoctor lays it out
/// the same way.
///
/// (Heading levels go up to 5 (2026-08-18). In AsciiDoc `=` is the title
/// and headings start at `==`, so `======` is heading 5, the last level.)
///
/// The second value gives, for each line of the result, the file's line it
/// came from (from 1). A joined heading names its text line.
fn setext_to_atx(src: &str) -> (String, Vec<usize>) {
    let lines: Vec<&str> = src.lines().collect();
    let mut out = String::with_capacity(src.len());
    let mut map = Vec::with_capacity(lines.len());
    let mut open: Option<&str> = None;
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i].trim_end();
        if let Some(mark) = open {
            // A block closes with the same line that opened it (same length
            // too). `~~~~~~` inside `~~~~` is content
            if l == mark {
                open = None;
            }
            out.push_str(lines[i]);
            out.push('\n');
            map.push(i + 1);
            i += 1;
            continue;
        }
        let underline = lines.get(i + 1).map(|n| n.trim_end()).and_then(|n| {
            let c = n.chars().next()?;
            if !"=-~^+".contains(c) || !n.chars().all(|x| x == c) {
                return None;
            }
            let (a, b) = (l.chars().count() as i64, n.chars().count() as i64);
            if b < 2 || (a - b).abs() > 1 {
                return None;
            }
            Some(c)
        });
        // A line without letters or digits (`!@#$`) is not a heading, as
        // in Asciidoctor
        let candidate = !l.is_empty()
            && l.chars().any(|c| c.is_alphanumeric())
            && heading_of(l).is_none()
            && !l.starts_with(['[', ':', '<', '|', '.', '*', '-', '+', '/', '=', '~', '^', ' ', '\t'])
            && !is_labelled(l);
        if let (Some(c), true) = (underline, candidate) {
            let level = "=-~^+".find(c).unwrap_or(0);
            out.push_str(&"=".repeat(level + 1));
            out.push(' ');
            out.push_str(l);
            out.push('\n');
            map.push(i + 1);
            i += 2;
            continue;
        }
        if is_table_delim(l) || l == "____" {
            open = Some(l);
        } else if DELIMITED.iter().any(|(d, _)| is_delim(l, d)) {
            open = Some(if l.starts_with("```") { "```" } else { l });
        }
        out.push_str(lines[i]);
        out.push('\n');
        map.push(i + 1);
        i += 1;
    }
    if !src.ends_with('\n') && out.ends_with('\n') {
        out.pop();
    }
    (out, map)
}

fn heading_of(l: &str) -> Option<(u8, &str)> {
    for n in (1..=5u8).rev() {
        let mark = "=".repeat(n as usize + 1) + " ";
        if let Some(rest) = l.strip_prefix(&mark) {
            return Some((n, rest));
        }
    }
    None
}

/// `[cols="1,3"]` の行から桁の割合を読む。読めなければ `None`。
///
/// 本家には `cols="1,2,3"`(比)のほかに `cols="3*"`(同じ幅を3つ)や
/// `cols="<,^,>"`(揃え)もあります。**うちが読むのは比だけ**で、それ以外の
/// 指定が混じっていたら手を出しません(半分だけ効かせると、書いた人は
/// 何が効いたのか分からなくなります)
fn cols_of(line: &str) -> Option<Vec<f32>> {
    let inner = line.trim().strip_prefix('[')?.strip_suffix(']')?;
    let v = inner.trim().strip_prefix("cols=")?.trim();
    let v = v.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(v);
    // `3*` は「同じ幅を3つ」. AsciiDoc sets no limit; a sheet can have as
    // many columns as Excel (16384), and the writer says them all
    if let Some(n) = v.strip_suffix('*').and_then(|s| s.trim().parse::<usize>().ok()) {
        return (1..=MAX_COLS).contains(&n).then(|| vec![1.0; n]);
    }
    let mut out = Vec::new();
    for part in v.split(',') {
        let p = part.trim();
        if p.is_empty() {
            return None;
        }
        out.push(p.parse::<f32>().ok().filter(|x| *x > 0.0)?);
    }
    (!out.is_empty() && out.len() <= MAX_COLS).then_some(out)
}

/// The most columns a `[cols=]` line is read with: Excel's (XFD)
const MAX_COLS: usize = 16384;

/// `path[attrs]` を (path, attrs) に割る
fn split_macro_target(s: &str) -> Option<(&str, &str)> {
    let open = s.find('[')?;
    let close = s.rfind(']')?;
    (close == s.len() - 1).then(|| (&s[..open], &s[open + 1..close]))
}

/// インラインの印を run の並びへ。中身は [`crate::inline`](本家と同じ順で
/// 置き換えます)
fn parse_inline(text: &str, doc: &mut Document, fresh_note: &mut usize) -> Result<Vec<Run>, String> {
    crate::inline::parse(text, doc, fresh_note)
}

/// 継いだ段落の字を、まとめて run の並びにする。
///
/// **行ごとに読まず、段落をまるごと読みます。** 本家は段落を1つの
/// 文字列にして印を探すので、一重の印の前後の条件(直前が字でない・
/// 直後が字でない)は行をまたいで効きます(2026-09-02)
fn flush_pending(
    pending: &mut Option<(usize, String)>,
    doc: &mut Document,
    fresh_note: &mut usize,
) -> Result<(), String> {
    if let Some((idx, src)) = pending.take() {
        let runs = parse_inline(&src, doc, fresh_note)?;
        if let Some(Block::Para(p)) = doc.blocks.get_mut(idx) {
            p.runs = runs;
        }
    }
    Ok(())
}

/// 行を継ぐときの継ぎ目を原文の字で決める。印の字は飛ばして、
/// 前の行の最後の字と次の行の最初の字を見ます
fn seam_src(before: &str, after: &str) -> &'static str {
    // 行末が裸の URL なら、次の行の字を URL に食わせないために空白を入れます
    // (URL が `]` や句読点で閉じていれば、そのまま継ぎます)
    let last_word = before.rsplit(char::is_whitespace).next().unwrap_or("");
    let url_open = |c: char| c.is_ascii_alphanumeric() || "/_-#%~.?=&+".contains(c);
    if last_word.contains("://") && last_word.chars().last().is_some_and(url_open) {
        return " ";
    }
    let is_mark = |c: &char| crate::inline::MARK_CHARS.contains(c);
    let a: String = before.chars().rev().find(|c| !is_mark(c)).into_iter().collect();
    let b: String = after.chars().find(|c| !is_mark(c)).into_iter().collect();
    seam(&a, &b)
}

/// セルの原文があり、字が読んだ時のままか(そのセルは原文で書かれる)
/// **表の原文の控え。** `|===` の中身をそのまま持ち、セルが1つも直されていない
/// 間は書き戻しでそのまま返す(2026-09-03)。行の切り方(1行に1セルずつ書いた表・
/// 行の間の空行)は模型に無いので、原文でしか返せない。
///
/// 置き場は1つ目のセルの1つ目の段落の `raw_adoc` で、セルの控えの前に
/// `\u{1}原文\u{0}照合の字\u{1}` を付ける(`Table` の型は doc.rs にあり、欄を足すのは
/// 別の回)。照合の字は全セルの字と結合と見出しの有無を繋いだ物
const TABLE_RAW_MARK: char = '\u{1}';

fn table_stamp(t: &Table) -> String {
    let mut st = String::new();
    st.push_str(if t.header_row { "h" } else { "-" });
    for row in &t.rows {
        st.push('\u{1e}');
        for c in row {
            st.push('\u{1f}');
            st.push_str(&format!("{}{}", c.span(), matches!(c.v_merge, VMerge::Continue) as u8));
            st.push_str(&cell_stamp(&c.paragraphs));
        }
    }
    st
}

/// 表の原文の控え(原文, 照合の字)。1つ目のセルから読む
fn table_raw(t: &Table) -> Option<(&str, &str)> {
    let r = t.rows.first()?.first()?.paragraphs.first()?.raw_adoc.as_deref()?;
    let rest = r.strip_prefix(TABLE_RAW_MARK)?;
    let end = rest.find(TABLE_RAW_MARK)?;
    rest[..end].split_once('\u{0}')
}

/// 表の原文の控えを1つ目のセルに付ける
fn keep_table_raw(t: &mut Table, body: &str) {
    let stamp = table_stamp(t);
    if let Some(p) = t.rows.first_mut().and_then(|r| r.first_mut()).and_then(|c| c.paragraphs.first_mut()) {
        let cell = p.raw_adoc.take().unwrap_or_default();
        p.raw_adoc = Some(format!("{TABLE_RAW_MARK}{body}\u{0}{stamp}{TABLE_RAW_MARK}{cell}"));
    }
}

/// セルの控え(`指定|原文\u{0}照合の字`)。表の控えが前に付いていれば外して返す
fn cell_raw(p: &Paragraph) -> Option<&str> {
    let r = p.raw_adoc.as_deref()?;
    let r = match r.strip_prefix(TABLE_RAW_MARK) {
        Some(rest) => &rest[rest.find(TABLE_RAW_MARK)? + 1..],
        None => r,
    };
    (!r.is_empty()).then_some(r)
}

fn cell_raw_is_fresh(c: &Cellbox) -> bool {
    match c.paragraphs.first().and_then(cell_raw).and_then(|r| r.split_once('\u{0}')) {
        Some((_, stamp)) => stamp == cell_stamp(&c.paragraphs),
        None => false,
    }
}

/// セルの字の控え(段落ごとの字を空行で繋いだ物)。原文を返してよいかの照合に使う
fn cell_stamp(paras: &[Paragraph]) -> String {
    paras
        .iter()
        .map(|p| match p.nested.as_deref() {
            Some(t) => table_stamp(t),
            None => para_stamp(p),
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The text of a paragraph of a cell with its alignment and formats. A cell whose text is the
/// same but was made bold (or right-aligned) must not be written as it was read.
/// How the runs are divided makes no difference
fn para_stamp(p: &Paragraph) -> String {
    use std::fmt::Write;
    let mut st = String::new();
    if p.align != Align::Left {
        let _ = write!(st, "\u{2}{:?}\u{2}", p.align);
    }
    let plain = CharFormat::default();
    let is_plain = |r: &Run| r.size_pt.is_none() && r.font.is_none() && r.fmt == plain;
    let mut before: Option<&Run> = None;
    for r in p.runs.iter().filter(|r| !r.text.is_empty() || !is_plain(r)) {
        let same = match before {
            Some(b) => b.fmt == r.fmt && b.size_pt == r.size_pt && b.font == r.font,
            None => is_plain(r),
        };
        if !same {
            let _ = write!(st, "\u{3}{:?}{:?}{:?}\u{3}", r.size_pt, r.font, r.fmt);
        }
        st.push_str(&r.text);
        before = Some(r);
    }
    st
}

/// The specifier of a cell taken apart: `2.3+^.>a` spans 2 columns and 3 rows, stands in the
/// middle and at the bottom, and holds AsciiDoc
#[derive(Default, PartialEq, Debug)]
struct CellSpec {
    cols: usize,
    rows: usize,
    align: Align,
    /// The vertical part with its dot (`.^`), as it was written
    vertical: String,
    /// `a`, `h`, `m`, `s`, `e`, `l`, `d`
    style: Option<char>,
}

impl CellSpec {
    fn text(&self) -> String {
        let span = match (self.cols, self.rows) {
            (1, 1) => String::new(),
            (1, r) => format!(".{r}+"),
            (c, 1) => format!("{c}+"),
            (c, r) => format!("{c}.{r}+"),
        };
        let align = match self.align {
            Align::Center => "^",
            Align::Right => ">",
            _ => "",
        };
        format!("{span}{align}{}{}", self.vertical, self.style.map(String::from).unwrap_or_default())
    }
}

/// At the end of the kept source of a cell: the line ended there, and the next cell of the row
/// was on a line of its own
const CELL_ENDS_LINE: char = '\u{4}';

/// What stood after a cell in the source
#[derive(Clone, Copy)]
enum RawEnd {
    /// The end of the line
    Line,
    /// The next cell
    Text,
}

fn cell_spec(spec: &str) -> CellSpec {
    let mut out = CellSpec { cols: 1, rows: 1, ..Default::default() };
    let rest = match spec.split_once('+') {
        Some((span, rest)) => {
            let (c, r) = span.split_once('.').unwrap_or((span, ""));
            out.cols = c.parse().unwrap_or(1).max(1);
            out.rows = r.parse().unwrap_or(1).max(1);
            rest
        }
        None => spec.split_once('*').map_or(spec, |(_, rest)| rest),
    };
    let mut dot = false;
    for c in rest.chars() {
        match c {
            '.' => dot = true,
            '<' | '^' | '>' if dot => {
                out.vertical = format!(".{c}");
                dot = false;
            }
            '^' => out.align = Align::Center,
            '>' => out.align = Align::Right,
            'a'..='z' => out.style = Some(c),
            _ => {}
        }
    }
    out
}

/// The alignment that the specifier of a cell can say: its paragraphs all stand in the middle
/// or at the right
fn cell_align(c: &Cellbox) -> Align {
    let a = c.paragraphs.first().map(|p| p.align).unwrap_or_default();
    let one = matches!(a, Align::Center | Align::Right) && c.paragraphs.iter().all(|p| p.align == a);
    if one { a } else { Align::Left }
}

fn parse_table_lines(
    rows_src: &[&str],
    doc: &mut Document,
    fresh_note: &mut usize,
    col_spec: Option<usize>,
) -> Result<Table, String> {
    let mut t = Table::default();
    // **セルの中身は次の行に続きます**(本家の作法。2026-08-18 に直した)。
    // `|` で始まらない行は前の行の続きです。前は「表の行はセルごとに | で
    // 始める」と断っていたので、本家の手引き 176 枚のうち 11 枚が開けません
    // でした
    let mut joined: Vec<String> = Vec::new();
    // **原文の行の並び**(`joined` と同じ切り方で、行は改行のまま継ぐ)。
    // セルの原文を覚えるのに使う(2026-09-03)
    let mut joined_orig: Vec<String> = Vec::new();
    // The tables in the cells, in the order of their marks in `joined`
    let mut tables: Vec<Option<Table>> = Vec::new();
    let mut skip = 0usize;
    for (li, l) in rows_src.iter().enumerate() {
        if skip > 0 {
            skip -= 1;
            continue;
        }
        let bare = l.trim();
        if (is_nested_table_delim(bare) || bare.starts_with("[cols="))
            && joined.last().is_some_and(|b| last_cell_is_adoc(b))
        {
            if let Some((t, n)) = parse_nested_table(&rows_src[li..], doc, fresh_note) {
                if let (Some(before), Some(bo)) = (joined.last_mut(), joined_orig.last_mut()) {
                    if !before.ends_with('|') && !before.ends_with("\n\n") {
                        before.push_str("\n\n");
                    }
                    before.push_str(&format!("{TABLE_IN_CELL}{}{TABLE_IN_CELL}", tables.len()));
                    for x in &rows_src[li..li + n] {
                        bo.push('\n');
                        if *x != TABLE_BLANK_ROW {
                            bo.push_str(x);
                        }
                    }
                }
                tables.push(Some(t));
                skip = n - 1;
                continue;
            }
        }
        // **空行は `a|` のセルの中だけ段落の切れ目にします。**
        // ほかの空行は今までどおり捨てます(表の見た目のための空行なので)
        if *l == TABLE_BLANK_ROW {
            if let Some(before) = joined.last_mut() {
                if last_cell_is_adoc(before) && !before.ends_with("\n\n") {
                    before.push_str("\n\n");
                    if let Some(bo) = joined_orig.last_mut() {
                        bo.push('\n');
                    }
                }
            }
            continue;
        }
        let head = l.trim_start();
        if joined.is_empty() || head.starts_with('|') || cell_has_attrs(head) {
            joined.push((*l).to_string());
            joined_orig.push((*l).to_string());
        } else if let Some(before) = joined.last_mut() {
            if let Some(bo) = joined_orig.last_mut() {
                bo.push('\n');
                bo.push_str(l);
            }
            // 続きの行。**全角の空白は字下げなので残します**
            let cont = trim_edges(l);
            // **行末の ` +` は AsciiDoc の改行**です(2026-08-31)。段落の
            // 切れ目ではなく1つの段落の中の改行なので、印を落として
            // 改行で継ぎます。表計算のセルの「区　分 / Type」がこの形です
            if before.ends_with(" +") {
                before.truncate(before.len() - 2);
                before.push('\n');
                // **`{empty}` の後ろの空白は字です**(書く側が置いた印)。
                // 印だけ外して、空白はそのまま残します
                match l.trim_start().strip_prefix(EMPTY_PARA) {
                    // An empty line inside of the paragraph: two breaks in a row would read as
                    // the end of the paragraph
                    Some(" +") => before.push_str(&format!("{EMPTY_PARA} +")),
                    Some(nokori) => before.push_str(nokori),
                    None => before.push_str(cont),
                }
                continue;
            }
            if before.ends_with(TABLE_IN_CELL) {
                before.push_str("\n\n");
            }
            // 段落の切れ目の直後は、字を継ぎ足す空白を入れません
            if !before.ends_with("\n\n") {
                before.push_str(seam(before, cont));
            }
            before.push_str(cont);
        }
    }

    // **セルは流れで並びます**(本家の作法。2026-08-18 に直した)。
    // 1行に1セルずつ書いても、桁の数で行に切り分けられます。前は
    // 「1行 = 1行」だったので、そう書いた表が縦1列に潰れていました。
    // 桁の数は**最初の行のセルの数**で決めます(本家は `cols=` があれば
    // それを見ますが、うちは塊の属性をまだ読みません)
    let mut cells: Vec<Cellbox> = Vec::new();
    let mut first_row_cols = 0usize;
    // Every cell of the first line is `h|`
    let mut all_h = !joined.is_empty();
    for (li, l) in joined.iter().enumerate() {
        let mut restv: &str = l;
        let mut restv_orig: &str = joined_orig.get(li).map(|s| s.as_str()).unwrap_or("");
        let mut this_row_cols = 0usize;
        while !restv.is_empty() {
            // `M.N+` spans M columns and N rows; `.N+` and `M+` span one way.
            // `.N+M+` is what older files of ours wrote, so it is still read.
            let (vspan, hspan, after_h) = match take_num(restv) {
                Ok((m, r2)) if r2.starts_with(".") && take_num(&r2[1..]).is_ok_and(|(_, r3)| r3.starts_with('+')) => {
                    let (n, r3) = take_num(&r2[1..])?;
                    (n, m, &r3[1..])
                }
                _ => {
                    // (`.^|` states the vertical alignment only)
                    let (vspan, after_v) = if let Some(r) = restv.strip_prefix('.').filter(|r| r.starts_with(|c: char| c.is_ascii_digit())) {
                        let (n, r2) = take_num(r)?;
                        let r3 = r2.strip_prefix('+').ok_or("縦結合は .N+ の形")?;
                        (n, r3)
                    } else {
                        (0u8, restv)
                    };
                    let (hspan, after_h) = match take_num(after_v) {
                        Ok((n, r2)) if r2.starts_with('+') => (n, &r2[1..]),
                        _ => (0u8, after_v),
                    };
                    (vspan, hspan, after_h)
                }
            };
            // **本家のセルの指定を読み飛ばします**(`h|` 見出し・`^|` 中央・
            // `a|` AsciiDoc として組む など)。うちが効かせるのは結合だけで、
            // 残りは字にせず、指定として捨てます
            let after_spec = skip_attrs(after_h);
            // `a|` は「中を AsciiDoc として組む」= **段落を複数持てる**セル。
            // 実物の様式では 395 セルのうち 63 セルがこれに当たります(2026-08-19)
            let asciidoc_cell = after_h[..after_h.len() - after_spec.len()].contains('a');
            let body = after_spec
                .strip_prefix('|')
                .ok_or_else(|| format!("表の行はセルごとに | で始める: {l}"))?;
            // **セルの指定の字**(`2.2+^.^` `a` `3*` `>s` など)。結合以外は
            // 効かせませんが、字は覚えて書き戻しでそのまま返します(2026-09-03)。
            // 置き場はセルの1つ目の段落の raw_adoc(セルの段落では他に使いません)
            let spec: &str = &restv[..restv.len() - body.len() - 1];
            let end = next_cell_start(body);
            let (cell_text, restn) = body.split_at(end);
            // セルの中身の原文(次のセルの頭まで。区切りの空白や改行も含む)。
            // 原文の行の並びを、同じ指定の字を目印に同じ所まで進めます
            let orig_cell: &str = {
                let ro = restv_orig.trim_start_matches([' ', '\t', '\n']);
                if ro.starts_with(spec) && ro[spec.len()..].starts_with('|') {
                    let body_orig = &ro[spec.len() + 1..];
                    let end_orig = next_cell_start(body_orig);
                    let (co, rn) = body_orig.split_at(end_orig);
                    restv_orig = rn;
                    co
                } else {
                    restv_orig = "";
                    cell_text
                }
            };
            let mut cb = Cellbox {
                col_span: hspan,
                v_merge: if vspan > 1 { VMerge::Start } else { VMerge::None },
                ..Default::default()
            };
            // 縦結合の残り行数は、後で桁に切るときに使う
            // **式は字のまま取ります**(太字の印として読まない)
            // **空の段落も残します。** 様式のセルは、書き込む余白として
            // 空の段落を持っていることがあります(実物で 59 セル)。
            // 末尾の改行がその段落を表すので、分ける前には落としません
            // **行末の ` +` は AsciiDoc の改行**です(2026-08-31)。
            // 段落の切れ目ではないので、1つの段落の中の改行に戻します。
            // 表計算のセルの「区　分 / Type」がこの形です
            let hodoita;
            let cell_text: &str = if cell_text.contains(" +\n") {
                hodoita = cell_text.replace(" +\n", "\n");
                &hodoita
            } else {
                cell_text
            };
            // **`{empty}` の後ろの空白は字です**(書く側が置いた印)。
            // 印だけ外します — `{empty}` だけのセルは空の段落なので触りません
            let hazushita;
            let (cell_text, atama_wo_nokosu, oshiri_wo_nokosu): (&str, bool, bool) = {
                let mut t = cell_text.trim_matches(|c: char| c == '\t' || c == '\r');
                let mut atama = false;
                let mut oshiri = false;
                if let Some(n) = t.trim_start().strip_prefix(EMPTY_PARA) {
                    if !n.is_empty() {
                        t = n;
                        atama = true;
                    }
                }
                if let Some(n) = t.trim_end().strip_suffix(EMPTY_PARA).filter(|n| !n.ends_with('\\')) {
                    if !n.is_empty() {
                        t = n;
                        oshiri = true;
                    }
                }
                hazushita = t.to_string();
                (&hazushita, atama, oshiri)
            };
            let raw = cell_text.trim_matches(|c: char| c == ' ' || c == '\t' || c == '\r');
            // (the spaces after `{empty}` belong to the first paragraph)
            let raw = if atama_wo_nokosu { cell_text.trim_end_matches([' ', '\t', '\r']) } else { raw };
            let first = raw;
            let para_text: Vec<&str> = if asciidoc_cell && raw.contains("\n\n") {
                // Inside an `a|` cell each paragraph may start with `{empty}`
                // to keep its leading spaces, as the writer puts it there
                raw.split("\n\n")
                    .map(|q| match q.trim_start_matches(['\n', '\r']).strip_prefix(EMPTY_PARA) {
                        Some(n) if !n.is_empty() => n.trim_end_matches([' ', '\t', '\r', '\n']),
                        _ if atama_wo_nokosu && std::ptr::eq(q.as_ptr(), first.as_ptr()) => q.trim_end_matches([' ', '\t', '\r', '\n']),
                        _ => trim_edges(q),
                    })
                    .collect()
            } else if atama_wo_nokosu || oshiri_wo_nokosu {
                // 印を外した側の空白は**字として残します**
                let mut t = cell_text;
                if !atama_wo_nokosu {
                    t = t.trim_start_matches([' ', '\t', '\r', '\n']);
                }
                if !oshiri_wo_nokosu {
                    t = t.trim_end_matches([' ', '\t', '\r', '\n']);
                }
                vec![t]
            } else {
                vec![trim_edges(cell_text)]
            };
            let mut paras = Vec::with_capacity(para_text.len());
            for p in para_text {
                let table = p
                    .strip_prefix(TABLE_IN_CELL)
                    .and_then(|x| x.strip_suffix(TABLE_IN_CELL))
                    .and_then(|x| x.parse::<usize>().ok())
                    .and_then(|k| tables.get_mut(k)?.take());
                if let Some(t) = table {
                    paras.push(Paragraph { nested: Some(Box::new(t)), line_spacing: 1.0, ..Default::default() });
                    continue;
                }
                paras.push(Paragraph {
                    // `{empty}` は**空の段落**(書いた側と同じ決め)
                    runs: if p == EMPTY_PARA {
                        Vec::new()
                    } else if is_formula_cell(p) {
                        // **式は字のまま取ります**(太字の印として読まない)。
                        // ただし逃がした縦棒だけは戻します — 書く側が
                        // `="A|B"` を `="A\|B"` にするので、そのままだと
                        // 逆斜線が式の中に残ります(2026-08-20)
                        vec![Run {
                            text: p.replace("\\|", "|"),
                            size_pt: None,
                            font: None,
                            fmt: CharFormat::default(),
                        }]
                    } else {
                        // `\|` はセルの区切りの逃がし。字は `|` です
                        parse_inline(&p.replace("\\|", "|"), doc, fresh_note)?
                    },
                    line_spacing: 1.0,
                    ..Default::default()
                });
            }
            // 縦結合の行数を持ち回る場所が無いので、印だけ立てて
            // 下の切り分けで数える(`.N+` は N-1 行ぶん下に伸びる)。
            // **頭の段落にだけ**立てます
            if vspan > 1 {
                if let Some(p) = paras.first_mut() {
                    p.indent = vspan - 1;
                }
            }
            // `>|` and `^|`: the text of the cell stands at the right or in the middle
            let said = cell_spec(spec);
            if said.align != Align::Left {
                for p in &mut paras {
                    p.align = said.align;
                }
            }
            if !(li == 0 && said.style == Some('h')) {
                all_h &= li != 0;
            }
            cb.paragraphs = paras;
            // **セルの原文(指定 + 中身)を覚えます**(2026-09-03)。指定があるか、
            // 中身が複数行(`a|` の中の塊・一覧、`l|` の改行)のときです。置き場は
            // 1つ目の段落の raw_adoc で、`原文\u{0}読んだ時の字` の形。書き戻しは
            // 今の字が読んだ時のままの時だけ原文を返し、画面で直したセルは普通に書きます
            if !spec.is_empty() || orig_cell.contains('\n') {
                let stamp = cell_stamp(&cb.paragraphs);
                if let Some(p0) = cb.paragraphs.first_mut() {
                    let end = if restn.is_empty() { CELL_ENDS_LINE.to_string() } else { String::new() };
                    p0.raw_adoc = Some(format!("{spec}|{orig_cell}{end}\u{0}{stamp}"));
                }
            }
            this_row_cols += cb.span();
            cells.push(cb);
            restv = restn;
        }
        if li == 0 {
            first_row_cols = this_row_cols;
        }
    }
    let ncols = col_spec.filter(|n| *n > 0).unwrap_or(first_row_cols).max(1);

    // 桁の数で行に切る。縦結合が下の行の桁を占めるぶんも数える
    let mut vstarts: Vec<(usize, u8, usize)> = Vec::new(); // (column, rows left, column span)
    let mut it = cells.into_iter().peekable();
    while it.peek().is_some() || !vstarts.is_empty() {
        let mut row: Vec<Cellbox> = Vec::new();
        let mut cols = 0usize;
        vstarts.sort_by_key(|x| x.0);
        let pending = vstarts.clone();
        let mut next_vstarts: Vec<(usize, u8, usize)> = Vec::new();
        for (col, rest, span) in pending {
            // 上から伸びてきた分を、その桁に置く
            while cols < col {
                match it.next() {
                    Some(c) => {
                        // A row span left of a continued column also reaches down
                        let vertical = c.paragraphs.first().map(|p| p.indent).unwrap_or(0);
                        if vertical > 0 {
                            next_vstarts.push((cols, vertical, c.span()));
                        }
                        cols += c.span();
                        row.push(c);
                    }
                    None => break,
                }
            }
            // The continued cell covers as many columns as the cell it continues
            row.push(Cellbox { v_merge: VMerge::Continue, col_span: if span > 1 { span as u8 } else { 0 }, ..Default::default() });
            cols += span;
            if rest > 1 {
                next_vstarts.push((col, rest - 1, span));
            }
        }
        while cols < ncols {
            // **入れると溢れるセルは、次の行の頭にします**(2026-08-31)。
            // 前は幅を見ずに入れていたので、11 セルの後ろに幅 10 のセルが来ると
            // 1行に 21 桁ぶん詰まり、そこから後ろが**1行ずつずれて**
            // いました(国税庁の酒税の表で 47 セル)
            if let Some(tsugi) = it.peek() {
                if cols > 0 && cols + tsugi.span() > ncols {
                    break;
                }
            }
            let Some(c) = it.next() else { break };
            let s = c.span();
            let vertical = c.paragraphs.first().map(|p| p.indent).unwrap_or(0);
            if vertical > 0 {
                next_vstarts.push((cols, vertical, s));
            }
            cols += s;
            row.push(c);
        }
        if row.is_empty() {
            break;
        }
        // 持ち回りに使った indent を消す(段落の字下げではない)
        for c in &mut row {
            for p in &mut c.paragraphs {
                p.indent = 0;
            }
        }
        t.rows.push(row);
        vstarts = next_vstarts;
    }
    // The header row that `write_table` writes with `h|` cells
    t.header_row = all_h && first_row_cols == ncols;
    Ok(t)
}

/// 行を継ぐときの継ぎ目。**日本語どうしは空白を入れず、欧文は入れます。**
///
/// AsciiDoc は続く行を1つの段落にします。日本語の文を行で折ったときに空白が
/// 入ると語の間が空いて見え、英語の文で空白を入れないと語がくっつきます
/// (2026-08-18、本家の手引きを読ませて `CSS.The build` が出た)。
pub(crate) fn seam(before: &str, after: &str) -> &'static str {
    let a = before.chars().next_back();
    let b = after.strip_prefix(EMPTY_PARA).unwrap_or(after).chars().next();
    let wide_char = |c: Option<char>| {
        c.is_some_and(|c| {
            matches!(c as u32,
                0x3000..=0x303F   // 約物
                | 0x3040..=0x30FF // かな
                | 0x4E00..=0x9FFF // 漢字
                | 0xFF00..=0xFFEF // 全角
            )
        })
    };
    if wide_char(a) || wide_char(b) { "" } else { " " }
}

/// セルの指定(揃え・見出し・種類)を読み飛ばす。`|` の手前まで返す。
///
/// 本家の形は `[N*][N+][.N+][<^>][a-z]|`。うちが効かせるのは結合(`N+`・`.N+`)
/// だけで、残りは**指定として捨てます**(字にはしません)。
fn skip_attrs(s: &str) -> &str {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'<' | b'^' | b'>' | b'.' | b'*' | b'+' => i += 1,
            b'0'..=b'9' => i += 1,
            // 種類は1字(a=AsciiDoc・h=見出し・m=等幅・s=太字・e=斜体・l=そのまま・d=既定)
            c if c.is_ascii_lowercase() && b.get(i + 1) == Some(&b'|') => i += 1,
            _ => break,
        }
    }
    &s[i..]
}

/// 前後の**半角の空き**だけを落とす。
///
/// `trim` は全角の空白(U+3000)まで落とします。日本語の様式では行頭の
/// 全角空白が**字下げ**なので、落とすと見た目が変わります
/// (実物の様式で2セルが当たりました。2026-08-19)。
fn trim_edges(s: &str) -> &str {
    s.trim_matches(|c: char| c == ' ' || c == '\t' || c == '\r' || c == '\n')
}

/// その行の**最後のセル**が `a|`(AsciiDoc として組む)か。
///
/// 空行を段落の切れ目として残すのは、このセルの中だけです。表の見た目を
/// 整えるための空行まで段落にすると、ふつうの表が崩れます。
fn last_cell_is_adoc(s: &str) -> bool {
    cell_kind(s).unwrap_or(false)
}

/// その行の最後のセルが `a|` か。**セルの頭が1つも無ければ `None`**
/// (前の行の続きなので、呼ぶ側は前の判断をそのまま持ち越します)。
fn cell_kind(s: &str) -> Option<bool> {
    let b = s.as_bytes();
    let mut i = 0usize;
    let mut a = None;
    while i < b.len() {
        if b[i] == b'\\' {
            // The character after it is skipped whole: it can be more than one byte long
            i += 1 + s[i + 1..].chars().next().map_or(0, |c| c.len_utf8());
            continue;
        }
        if b[i] == b'|' {
            a = Some(false); // 指定なしのセル
            i += 1;
            continue;
        }
        // 指定つきの頭(`a|` `h|` `2+|`)。空白か行頭の後ろだけ見ます
        // (not right after a `|`: in `|a|b` the `a` is the content of a cell, as in Asciidoctor)
        if (i == 0 || b[i - 1] == b' ' || b[i - 1] == b'\n') && b[i] != b' ' {
            let rest = &s[i..];
            let after = skip_attrs(rest);
            if after.starts_with('|') {
                let attrs = &rest[..rest.len() - after.len()];
                a = Some(attrs.contains('a'));
                i += attrs.len() + 1;
                continue;
            }
        }
        i += s[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
    }
    a
}

/// その行がセルの指定つきで始まるか(`h|` `^|` `2+|` など)
fn cell_has_attrs(l: &str) -> bool {
    skip_attrs(l).starts_with('|') && !l.starts_with('|')
}

/// 次のセルの `|`(結合の頭書きも考慮)の位置。無ければ末尾
fn next_cell_start(s: &str) -> usize {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' {
            // The character after it is skipped whole: it can be more than one byte long
            i += 1 + s[i + 1..].chars().next().map_or(0, |c| c.len_utf8());
            continue;
        }
        if b[i] == b'|' {
            return i;
        }
        // **指定つきの頭**(`h|` `^|` `2+|` `.2+|`)。空白の後ろにあるときだけ
        // 指定と見ます — 字の途中の `a|` を頭と読まないためです
        // 段落の切れ目(`a|` のセルの中)の後ろも行頭として見ます
        // (`s` starts right after a `|`: in `|a|b` the `a` is the content of a cell, as in Asciidoctor)
        if i > 0
            && matches!(b[i - 1], b' ' | b'\n')
            && b[i] != b' '
            && skip_attrs(&s[i..]).starts_with('|')
        {
            return i;
        }
        i += s[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
    }
    b.len()
}

fn take_num(s: &str) -> Result<(u8, &str), String> {
    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    if end == 0 {
        return Err("数がありません".into());
    }
    Ok((s[..end].parse().map_err(|_| "数が読めません")?, &s[end..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bold blanks are written without marks, also where a tab cuts them into runs, as a docx does
    #[test]
    fn bold_blanks_cut_at_a_tab_have_no_marks() {
        let run = |t: &str, bold: bool| Run { text: t.into(), size_pt: None, font: None, fmt: CharFormat { bold, strike: true, ..Default::default() } };
        let written = |runs: Vec<Run>| {
            let mut d = Document::plain("");
            let Block::Para(p) = &mut d.blocks[0] else { panic!() };
            p.runs = runs;
            write(&d)
        };
        let one = written(vec![run("  ", true), run("字", false)]);
        assert_eq!(written(vec![run(" ", true), run(" ", true), run("字", false)]), one);
        assert!(!one.contains('*'), "{one}");
        assert!(written(vec![run(" ", true), run("太", true)]).contains('*'));
    }

    /// A backslash before a character of more than one byte (`yyyy\\年`, a number format in a cell)
    /// is read; it ended the program before
    #[test]
    fn a_backslash_before_a_japanese_character_in_a_cell_is_read() {
        let d = parse("|===\n|yyyy\\年m\\月 |次\n|\\年 |末\\\n|===\n").unwrap();
        let t = d.blocks.iter().find_map(|b| if let Block::Table(t) = b { Some(t) } else { None }).unwrap();
        assert_eq!(t.rows.len(), 2);
        let text = |r: usize, c: usize| t.rows[r][c].paragraphs.iter().flat_map(|p| &p.runs).map(|r| r.text.as_str()).collect::<String>();
        assert!(text(0, 0).contains('年'), "{:?}", text(0, 0));
        assert_eq!(text(0, 1), "次");
    }

    /// 恒等の門番。**正規形どうしで write(parse(x)) == x**
    fn round_trip(src: &str) {
        let doc = parse(src).expect(src);
        let back = write(&doc);
        assert_eq!(back, src, "往復で崩れた");
    }

    /// A table in a cell is written with `!===`, as AsciiDoc does, and reads back; before it was
    /// left out. A table in that one is written as its text
    #[test]
    fn a_table_in_a_cell_is_written_and_read() {
        let para = |t: &str| Paragraph {
            runs: vec![Run { text: t.into(), size_pt: None, font: None, fmt: CharFormat::default() }],
            line_spacing: 1.0,
            ..Default::default()
        };
        let cell = |ps: Vec<Paragraph>| Cellbox { paragraphs: ps, ..Default::default() };
        let holds = |t: Table| Paragraph { nested: Some(Box::new(t)), ..Default::default() };
        let third = Table { rows: vec![vec![cell(vec![para("深い1")]), cell(vec![para("深い2")])]], ..Default::default() };
        let inner = Table {
            rows: vec![
                vec![cell(vec![para("品名")]), cell(vec![para("数")])],
                vec![cell(vec![para("A|B 注意!")]), cell(vec![para("1"), para("2")])],
                vec![cell(vec![holds(third)]), cell(vec![para("末")])],
            ],
            header_row: true,
            ..Default::default()
        };
        let mut d = Document::default();
        d.blocks.push(Block::Table(Table {
            rows: vec![
                vec![cell(vec![para("左")]), cell(vec![para("前"), holds(inner.clone()), para("後")])],
                vec![cell(vec![holds(inner), Paragraph::default()]), cell(vec![para("右下")])],
            ],
            ..Default::default()
        }));
        let src = write(&d);
        let table = "[cols=\"1,1\"]\n!===\n!品名 !数\n\n!A\\|B 注意\\! a!1\n\n2\n!深い1 深い2 !末\n!===";
        assert_eq!(src, format!("[cols=\"1,1\"]\n|===\n|左 a|前\n\n{table}\n\n後\na|\n{table}\n|右下\n|===\n"), "{src}");
        let back = parse(&src).unwrap();
        let Block::Table(t) = &back.blocks[0] else { panic!("{src}") };
        assert_eq!((t.rows.len(), t.rows[0].len(), t.rows[1].len()), (2, 2, 2));
        let ps = &t.rows[0][1].paragraphs;
        assert_eq!((ps.len(), ps[1].nested.is_some(), t.rows[1][0].paragraphs.len()), (3, true, 1));
        let n = ps[1].nested.as_deref().unwrap();
        let text = |c: &Cellbox| cell_stamp(&c.paragraphs);
        assert!(n.header_row);
        assert_eq!(n.rows.iter().map(|r| r.iter().map(text).collect::<Vec<_>>()).collect::<Vec<_>>(),
            [["品名", "数"], ["A|B 注意!", "1\n\n2"], ["深い1 深い2", "末"]]);
        round_trip(&src);
        // An edit inside the table is written, not the text the file had
        let mut e = parse(&src).unwrap();
        let Block::Table(t) = &mut e.blocks[0] else { unreachable!() };
        t.rows[0][1].paragraphs[1].nested.as_mut().unwrap().rows[0][0].paragraphs[0].runs[0].text = "名前".into();
        let edited = write(&e);
        assert_eq!(edited.matches("!名前 !数").count(), 1, "{edited}");
        assert_eq!(parse(&edited).map(|d| write(&d)), Ok(edited));
        // The page has a table in the cell
        let html = crate::html_write::body(&d);
        assert_eq!(html.matches("<table>").count(), 5, "{html}");
        // An open `!===` that has no end stays text
        assert!(parse("|===\na|x\n\n!===\n!a\n|===\n").is_ok());
    }

    /// Text that looks like the start of a block is written so that it reads as text, in a
    /// paragraph and in a cell, and `{empty}` is not letters
    #[test]
    fn text_that_looks_like_a_block_stays_text() {
        let para = |t: &str| Paragraph {
            runs: vec![Run { text: t.into(), size_pt: None, font: None, fmt: CharFormat::default() }],
            line_spacing: 1.0,
            ..Default::default()
        };
        let texts = [
            "[名前]", "[NOTE]", "----", "====", "== 見出し風", "* 星", "- 棒", ". 点", "a. 字", "// 覚え", "|===", "!===",
            ".題風", "....", "___", "--", "```", "NOTE: 注意", "項目:: 値", "項目::", "<<<", "'''", "***", " 頭の空白",
            "image::a.png[]", "include::a[]", ":名前: 値", "{empty}", "> 引用", "<1> 番号", "文 1。[x] 文 2。[名前]",
        ];
        let mut d = Document::default();
        for t in texts {
            d.blocks.push(Block::Para(para(t)));
        }
        let cell = |ps: Vec<Paragraph>| Cellbox { paragraphs: ps, ..Default::default() };
        d.blocks.push(Block::Table(Table {
            rows: texts.iter().map(|t| vec![cell(vec![para("前"), para(t)]), cell(vec![para(t)])]).collect(),
            ..Default::default()
        }));
        let src = write(&d);
        let back = parse(&src).unwrap();
        let text = |p: &Paragraph| p.runs.iter().map(|r| r.text.as_str()).collect::<String>();
        for (b, t) in back.blocks.iter().zip(texts) {
            let Block::Para(p) = b else { panic!("{t}: not a paragraph\n{src}") };
            assert_eq!((text(p).as_str(), p.style, p.list, p.raw_adoc.is_none()), (t, ParaStyle::Body, ListKind::None, true), "{src}");
        }
        let Some(Block::Table(t)) = back.blocks.get(texts.len()) else { panic!("{src}") };
        for (row, t) in t.rows.iter().zip(texts) {
            assert_eq!((text(&row[0].paragraphs[1]).as_str(), text(&row[1].paragraphs[0]).as_str()), (t, t), "{src}");
        }
        round_trip(&src);
        // Ordinary text gets nothing
        for t in ["1. 目的", "[注] 前後に文字", "10:30 開始", "A::B の形", "...", "(1) 番号", "https://example.com/a", "* なし*", "- "] {
            let mut d = Document::default();
            d.blocks.push(Block::Para(para(t)));
            let w = write(&d);
            assert_eq!(w.contains("{empty}"), t == "* なし*", "{w}");
        }
    }

    /// The pieces of one link are one link; a heading with no letters is not written as `== `
    #[test]
    fn the_pieces_of_a_link_are_joined_and_an_empty_heading_is_left_out() {
        let to = |t: &str, a: &str| Run {
            text: t.into(),
            size_pt: None,
            font: None,
            fmt: CharFormat {
                link_attrs: Some(Box::new(crate::doc::LinkAttrs { anchor: Some(a.into()), ..Default::default() })),
                ..Default::default()
            },
        };
        let web = |t: &str| Run { fmt: CharFormat { link: Some("https://example.com/".into()), ..Default::default() }, ..to(t, "") };
        let mut d = Document::default();
        d.blocks.push(Block::Para(Paragraph { runs: vec![to("第 1 章", "a"), to(" ", "a"), to("3", "a"), to("次", "b"), web("見"), web("本")], ..Default::default() }));
        d.blocks.push(Block::Para(Paragraph { style: ParaStyle::Heading(1), ..Default::default() }));
        d.blocks.push(Block::Para(Paragraph { style: ParaStyle::Heading(1), runs: vec![Run { fmt: CharFormat::default(), ..to("章", "") }], ..Default::default() }));
        let src = write(&d);
        assert!(src.starts_with("<<a,第 1 章 3>><<b,次>>https://example.com/[見本]\n"), "{src}");
        assert_eq!(src.matches("==").count(), 1, "{src}");
    }

    /// A cell of one letter with no space round it is a cell, not the attributes of the next one
    #[test]
    fn a_cell_of_one_letter_is_not_an_attribute() {
        let cells = |src: &str| {
            let d = parse(src).unwrap();
            let Some(Block::Table(t)) = d.blocks.iter().find(|b| matches!(b, Block::Table(_))) else { panic!() };
            t.rows.iter().map(|r| r.iter().map(|c| cell_stamp(&c.paragraphs)).collect::<Vec<_>>()).collect::<Vec<_>>()
        };
        assert_eq!(cells("|===\n|a|b|h\n|2|s|m\n|===\n"), [["a", "b", "h"], ["2", "s", "m"]]);
        assert_eq!(cells("|===\n|x a|y h|z\n|===\n"), [["x", "y", "z"]]);
        // A cross reference to a heading has somewhere to go in the page
        let html = |s: &str| crate::html_write::body(&parse(s).unwrap());
        assert!(html("<<目的>> と <<_第_2_章>>\n\n== 目的\n\n== 第 2 章\n").contains("id=\"目的\""));
        assert!(html("<<目的>> と <<_第_2_章>>\n\n== 目的\n\n== 第 2 章\n").contains("id=\"_第_2_章\""));
        assert!(!html("== 目的\n").contains("id="));
    }

    /// Asciidoctor makes a link of a bare address only after a half-width space or bracket: after a
    /// full-width one the address gets `link:`
    #[test]
    fn an_address_after_a_full_width_mark_gets_link() {
        let run = |t: &str, link: bool| Run {
            text: t.into(),
            size_pt: None,
            font: None,
            fmt: CharFormat { link: link.then(|| "https://example.com/".into()), ..Default::default() },
        };
        for (before, head) in [("（", "link:"), ("「", "link:"), ("、", "link:"), ("　", "link:"), ("は", "link:"), ("は ", ""), ("(", "")] {
            let mut d = Document::default();
            d.blocks.push(Block::Para(Paragraph { runs: vec![run(before, false), run("例", true)], line_spacing: 1.0, ..Default::default() }));
            let src = write(&d);
            assert_eq!(src, format!("{before}{head}https://example.com/[例]\n"));
            let back = parse(&src).unwrap();
            let Block::Para(p) = &back.blocks[0] else { panic!() };
            assert_eq!(p.runs.last().unwrap().fmt.link.as_deref(), Some("https://example.com/"), "{src}");
        }
    }

    /// Letters whose formatting AsciiDoc cannot say are written as they are; a `\` was put into
    /// them and letters were lost
    #[test]
    fn underscores_with_a_look_of_their_own_are_kept() {
        let run = |t: &str| Run {
            text: t.into(),
            size_pt: Some(12.0),
            font: None,
            fmt: CharFormat { lang: Some("ja-JP".into()), ..Default::default() },
        };
        for t in ["__", "a __ b", "**", "``"] {
            let mut d = Document::default();
            d.blocks.push(Block::Para(Paragraph { runs: vec![run(t)], line_spacing: 1.0, ..Default::default() }));
            assert_eq!(write(&d), format!("{t}\n"));
        }
    }

    /// A `table::` line becomes a table with no rows that names the file; the title and the
    /// role before it belong to it, and the line is written back as it was.
    #[test]
    fn a_table_macro_line_is_an_external_table() {
        let src = "前の文です。\n\n[.big]\n.売上\ntable::data/決算-売上.parquet[source=x]\n\n後の文です。\n";
        let (d, notes) = parse_full(src).unwrap();
        assert!(d.blocks.len() == 3, "{:?}", d.blocks.len());
        let Block::Table(t) = &d.blocks[1] else { panic!("not a table") };
        assert!(t.rows.is_empty());
        assert_eq!(t.title.as_deref(), Some("売上"));
        assert_eq!(t.role.as_deref(), Some("big"));
        let ext = t.external.as_ref().unwrap();
        assert_eq!((ext.target.as_str(), ext.attrs.as_str()), ("data/決算-売上.parquet", "source=x"));
        assert!(!notes.iter().any(|n| n.contains("題")), "the title was reported as unread: {notes:?}");
        round_trip(src);
        assert!(parse("table::a.parquet\n").is_err());
    }

    /// A paragraph whose formatting changes more than 1,000 times is written as its text.
    #[test]
    fn a_paragraph_with_too_many_format_changes_is_written_as_text() {
        let para = |changes: usize| {
            let runs = (0..=changes)
                .map(|i| Run {
                    text: format!("{}", i % 10),
                    size_pt: None,
                    font: None,
                    fmt: CharFormat { bold: i % 2 == 1, ..Default::default() },
                })
                .collect();
            let mut d = Document::default();
            d.blocks.push(Block::Para(Paragraph { runs, line_spacing: 1.0, ..Default::default() }));
            d
        };
        // 1,000 changes keep their formatting
        let (text, notes) = write_with_notes(&para(MAX_FORMAT_CHANGES));
        assert!(text.contains("*1*"), "{}", &text[..text.len().min(200)]);
        assert_eq!(notes, WriteNotes::default());
        // 1,001 do not: the text only, and it is counted once
        let (text, notes) = write_with_notes(&para(MAX_FORMAT_CHANGES + 1));
        assert!(!text.contains('*'), "{}", &text[..text.len().min(200)]);
        assert_eq!(notes.text_only_paragraphs, 1);
        let digits: String = (0..=MAX_FORMAT_CHANGES + 1).map(|i| char::from(b'0' + (i % 10) as u8)).collect();
        assert_eq!(text.trim_end(), digits);
        // `write` gives the same text
        assert_eq!(write(&para(MAX_FORMAT_CHANGES + 1)), text);
        // a cell of a table is a paragraph too
        let mut d = para(MAX_FORMAT_CHANGES + 1);
        let Some(Block::Para(p)) = d.blocks.pop() else { unreachable!() };
        let mut cell = Cellbox::default();
        cell.paragraphs.push(p);
        d.blocks.push(Block::Table(Table { rows: vec![vec![cell]], ..Default::default() }));
        let (_, notes) = write_with_notes(&d);
        assert_eq!(notes.text_only_paragraphs, 1);
    }

    /// An ordinary table of more than 180 data rows is written as it is, and the save says so.
    #[test]
    fn a_long_table_is_written_and_reported() {
        let table = |n: usize| {
            let mut s = String::from(".台帳\n|===\n|番号 |品名\n\n");
            for i in 0..n {
                s.push_str(&format!("|{i} |品\n"));
            }
            s.push_str("|===\n");
            s
        };
        let (d, _) = parse_full(&table(WARN_TABLE_ROWS)).unwrap();
        assert!(write_with_notes(&d).1.long_tables.is_empty());
        let src = table(WARN_TABLE_ROWS + 1);
        let (d, _) = parse_full(&src).unwrap();
        let (text, notes) = write_with_notes(&d);
        assert_eq!(notes.long_tables, vec![("台帳".to_string(), WARN_TABLE_ROWS + 1)]);
        assert_eq!(text, src);
        // a `table::` table is not a long table
        let (d, _) = parse_full("table::a.parquet[]\n").unwrap();
        assert!(write_with_notes(&d).1.long_tables.is_empty());
    }

    /// **節ごとの用紙**(2026-09-02 発注者。asciidoctor-pdf の書き方に合わせた)。
    /// `[page-…]` と `<<<` で新しい節になり、頭の `:page-…:` が最初の節の用紙
    #[test]
    fn sections_carry_their_paper() {
        let src = ":page-size: A4\n:page-layout: portrait\n:page-margin: 20mm\n\n縦の本文です。\n\n[page-size=A3, page-layout=landscape, page-margin=15mm]\n<<<\n\n横の本文です。\n";
        let d = parse(src).unwrap();
        let ps: Vec<&Paragraph> = d.paragraphs().collect();
        assert_eq!(ps.len(), 2);
        let sb = ps[0].sect.as_ref().expect("前の段落に節の印が無い");
        assert!(!sb.continuous, "改ページする節になっていない");
        assert_eq!((sb.page.w_mm, sb.page.h_mm, sb.page.left_mm), (210.0, 297.0, 20.0), "最初の節の用紙");
        let last = d.page.expect("最後の節の用紙が無い");
        assert_eq!((last.w_mm, last.h_mm, last.top_mm), (420.0, 297.0, 15.0), "横の A3 になっていない: {last:?}");
        assert_eq!(write(&d), src, "往復で変わった");
    }

    #[test]
    fn a_continuous_section_has_no_page_break_line() {
        let src = "本文です。\n\n[page-size=A4, page-layout=portrait, page-margin=[25mm, 15mm, 25mm, 15mm]]\n\n続きの本文です。\n";
        let d = parse(src).unwrap();
        let sb = d.paragraphs().next().unwrap().sect.as_ref().unwrap();
        assert!(sb.continuous, "続きの節になっていない");
        let last = d.page.unwrap();
        assert_eq!((last.top_mm, last.right_mm, last.bottom_mm, last.left_mm), (25.0, 15.0, 25.0, 15.0));
        assert_eq!(write(&d), ":page-size: A4\n:page-layout: portrait\n:page-margin: 20mm\n\n".to_string() + src, "往復で変わった");
    }

    #[test]
    fn a_section_after_a_table_gets_its_own_empty_paragraph() {
        let src = "|===\n|a |b\n|===\n\n[page-size=B5, page-layout=portrait, page-margin=20mm]\n<<<\n\n後の本文です。\n";
        let d = parse(src).unwrap();
        assert!(matches!(&d.blocks[1], Block::Para(p) if p.runs.is_empty() && p.sect.is_some()), "表の後に節の印の段落が無い: {:?}", d.blocks.len());
        assert_eq!(d.page.unwrap().w_mm, 182.0);
        let w = write(&d);
        assert!(w.contains("|===\n\n[page-size=B5"), "表の後の切れ目が書けていない:\n{w}");
    }

    #[test]
    fn unknown_paper_is_refused_by_line() {
        let e = parse("本文です。\n\n[page-size=Z9]\n<<<\n\n次です。\n").unwrap_err();
        assert!(e.contains("3 行目") && e.contains("知らない用紙"), "{e}");
        assert!(parse("本文です。\n\n[page-layout=sideways]\n").is_err());
        // page- を持たない指定の行は、今までどおり原文のまま持ち越す
        let d = parse("[source,python]\n----\nprint(1)\n----\n").unwrap();
        assert!(d.paragraphs().all(|p| p.sect.is_none()));
    }

    #[test]
    fn the_header_alone_sets_the_first_paper() {
        let d = parse(":page-size: Letter\n:page-layout: landscape\n\n本文です。\n").unwrap();
        let pg = d.page.unwrap();
        assert_eq!((pg.w_mm, pg.h_mm), (279.4, 215.9));
        // 節が無ければ頭はそのまま(値も順も変えない)
        assert_eq!(write(&d), ":page-size: Letter\n:page-layout: landscape\n\n本文です。\n");
        assert!(parse("本文です。\n").unwrap().page.is_none(), "何も書いていないのに用紙を決めた");
    }

    /// **編集できるようにした書き方**(2026-08-18)。原文のまま持ち越すのを
    /// やめ、意味として読んで書き戻す形にしたので、往復で崩れないことを見る
    #[test]
    fn heading_4_and_5_round_trip() {
        round_trip("= 題\n\n===== 四段目\n\n====== 五段目\n");
        let doc = parse("===== 四段目\n").unwrap();
        let p = doc.paragraphs().next().unwrap();
        assert_eq!(p.style, ParaStyle::Heading(4));
        assert_eq!(p.runs[0].text, "四段目", "印が字に残っている");
    }

    #[test]
    fn monospace_round_trips() {
        // 後ろが字なので二重の印(本家は `\`字\`と` を等幅として読まない)
        round_trip("``等幅の字``と普通の字。\n");
        round_trip("等幅は `これ` です。\n");
        let doc = parse("``等幅の字``と普通の字。\n").unwrap();
        let p = doc.paragraphs().next().unwrap();
        assert_eq!(p.runs[0].fmt.style_id.as_deref(), Some(MONO));
        assert_eq!(p.runs[0].text, "等幅の字", "印が字に残っている");
        // **対でない印は書式にしない** — 後ろが全部等幅になるのを防ぐ
        let doc = parse("7`は素数ではありません。\n").unwrap();
        let p = doc.paragraphs().next().unwrap();
        assert!(p.runs.iter().all(|r| r.fmt.style_id.is_none()), "片方だけの ` を書式にした");
    }

    #[test]
    fn admonitions_round_trip() {
        round_trip("NOTE: 気をつけて。\n\nWARNING: 危ない。\n\nTIP: こつです。\n");
        let doc = parse("WARNING: 危ない。\n").unwrap();
        let p = doc.paragraphs().next().unwrap();
        assert_eq!(p.style_id.as_deref(), Some("警告"));
        assert_eq!(p.runs[0].text, "危ない。", "印が字に残っている");
    }

    #[test]
    fn a_labelled_list_round_trips() {
        // 続いている間は空行で割らない(1つの一覧)
        round_trip("項目:: その説明\n別の項目:: 別の説明\n");
        let doc = parse("項目:: その説明\n").unwrap();
        let p = doc.paragraphs().next().unwrap();
        assert_eq!(p.style_id.as_deref(), Some("説明のリスト"));
    }

    #[test]
    fn table_column_specs_round_trip() {
        round_trip("[cols=\"1,3\"]\n|===\n|狭い |広い\n|あ |い\n|===\n");
        let doc = parse("[cols=\"1,3\"]\n|===\n|あ|い\n|===\n").unwrap();
        let t = doc.tables().next().unwrap();
        assert_eq!(t.col_ratio, vec![1.0, 3.0]);
        // 比のまま持つ。mm になるのはテンプレートを合成するとき
        assert!(t.col_mm.is_empty(), "読んだ時点で mm を決めてしまった");
    }

    /// An edit in a row of cells with specifiers leaves the other cells alone, also when each
    /// cell has a line of its own
    #[test]
    fn the_cells_beside_an_edited_cell_keep_their_text() {
        let src = "[cols=\"1,1,1,1\"]\n|===\na|一\n\n二\n2+^|三\n>|四|五\n^|六^|七 ^|八\n|===\n";
        for (ri, ci) in [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (1, 3)] {
            let mut doc = parse(src).unwrap();
            let t = table_of(&mut doc);
            let Some(c) = t.rows.get_mut(ri).and_then(|r| r.get_mut(ci)) else { continue };
            c.paragraphs[0].runs[0].text.push('字');
            let want: Vec<String> = t.rows.iter().flatten().map(|c| c.paragraphs.iter().map(|p| p.runs.iter().map(|r| r.text.clone()).collect::<String>()).collect::<Vec<_>>().join("/")).collect();
            let made = write(&doc);
            let mut again = parse(&made).unwrap();
            let got: Vec<String> = table_of(&mut again).rows.iter().flatten().map(|c| c.paragraphs.iter().map(|p| p.runs.iter().map(|r| r.text.clone()).collect::<String>()).collect::<Vec<_>>().join("/")).collect();
            assert_eq!(got, want, "{made}");
        }
    }

    /// The text of every block that was not edited comes back as it was typed, also with sections
    /// of other pages, several footnotes, and page breaks before tables and code
    #[test]
    fn the_source_is_kept_around_sections_and_footnotes() {
        let src = "= 題\n:page-size: A4\n:page-margin: [20mm, 15mm, 20mm, 15mm]\n\n一  つ目footnote:[注の一]。\n\n\n\n[page-size=A3, page-layout=landscape, page-margin=12.7mm]\n<<<\n\n二つ目footnote:[注の二]。\n\n[page-margin=9mm]\n\n三  つ目。\n\n<<<\n\n|===\n|a|b\n|===\n\n<<<\n\n----\ncode\n----\n\n<<<\n\n[[here]]\n四  つ目footnote:[注の三]。\n";
        let mut doc = parse(src).unwrap();
        keep_source(&mut doc, src);
        assert!(doc.keep.is_some());
        assert_eq!(write(&doc), src);
        let n = doc.blocks.iter().position(|b| matches!(b, Block::Para(p) if p.runs.iter().any(|r| r.text.contains("二つ目")))).unwrap();
        if let Block::Para(p) = &mut doc.blocks[n] {
            p.runs[0].text.insert(0, '新');
        }
        assert_eq!(write(&doc), src.replace("二つ目", "新二つ目"));
        // An edit just above a section leaves the section; a new page of the section is written
        let mut doc = parse(src).unwrap();
        keep_source(&mut doc, src);
        if let Block::Para(p) = &mut doc.blocks[1] {
            p.runs[0].text.insert(0, '新');
        }
        assert_eq!(write(&doc), src.replace("一  つ目", "新一  つ目"));
        doc.page.as_mut().unwrap().top_mm = 31.0;
        let made = write(&doc);
        assert!(made.contains("[page-size=A3, page-layout=landscape, page-margin=[31mm, 9mm, 9mm, 9mm]]\n\n三"), "{made}");
        assert!(made.contains("page-margin=12.7mm]\n<<<\n\n二"), "{made}");
        // Without the kept text: the breaks stay before the table and the code
        doc.keep = None;
        let made = write(&doc);
        let at = |t: &str| made.find(t).unwrap_or_else(|| panic!("{t} in {made}"));
        assert!(made[..at("|===")].trim_end().ends_with("<<<"), "{made}");
        assert!(made[..at("----")].trim_end().ends_with("<<<"), "{made}");
    }

    /// Marks that stand side by side read back, and what they stand around too
    #[test]
    fn neighbouring_formats_read_back() {
        let run = |t: &str, f: &dyn Fn(&mut Run)| {
            let mut r = Run { text: t.into(), size_pt: None, font: None, fmt: CharFormat::default() };
            f(&mut r);
            r
        };
        let cases: Vec<Vec<Run>> = vec![
            // Runs of a docx that differ only in the size and the font
            vec![run("研究課題", &|r| r.fmt.underline = true), run("名", &|r| (r.fmt.underline, r.size_pt) = (true, Some(9.0))), run("：", &|r| (r.fmt.underline, r.font) = (true, Some("X".into())))],
            vec![run("（", &|_| ()), run("1", &|r| r.fmt.italic = true), run("）対象は", &|r| (r.fmt.italic, r.fmt.bold) = (true, true)), run("希望により", &|r| r.fmt.bold = true), run("行う。", &|_| ())],
            vec![run("規格です。 ", &|_| ()), run("次の文です。", &|r| r.fmt.bold = true)],
            vec![run("題", &|_| ()), run("  雑誌 ", &|r| r.fmt.bold = true), run("名", &|_| ())],
            vec![run("[導入部", &|r| r.fmt.strike = true), run("]", &|_| ())],
            vec![run("下", &|r| r.fmt.underline = true), run("消", &|r| r.fmt.strike = true), run("両", &|r| (r.fmt.strike, r.fmt.underline) = (true, true))],
        ];
        let letters = |runs: &[Run]| -> Vec<(char, [bool; 4])> {
            runs.iter().flat_map(|r| r.text.chars().map(|c| (c, if c.is_whitespace() { [false; 4] } else { [r.fmt.bold, r.fmt.italic, r.fmt.underline, r.fmt.strike] })).collect::<Vec<_>>()).collect()
        };
        for runs in cases {
            let mut p = Document::plain("x").paragraphs().next().unwrap().clone();
            p.runs = runs;
            let made = write(&Document { blocks: vec![Block::Para(p.clone())], ..Default::default() });
            let again = parse(&made).unwrap();
            assert_eq!(letters(&again.paragraphs().next().unwrap().runs), letters(&p.runs), "{made}");
        }
    }

    /// A line does not end between the last letter of a format and its mark
    #[test]
    fn a_line_ends_behind_the_mark() {
        let run = |t: &str, f: &dyn Fn(&mut CharFormat)| {
            let mut fmt = CharFormat::default();
            f(&mut fmt);
            Run { text: t.into(), size_pt: None, font: None, fmt }
        };
        let made = |runs: Vec<Run>| {
            let mut p = Document::plain("x").paragraphs().next().unwrap().clone();
            p.runs = runs;
            write(&Document { blocks: vec![Block::Para(p)], ..Default::default() })
        };
        let none = |_: &mut CharFormat| ();
        assert_eq!(made(vec![run("段落", &none), run("。", &|f| f.bold = true)]), "段落**。**\n");
        assert_eq!(made(vec![run("段落", &none), run("文。", &|f| f.underline = true), run("次。", &none), run("後。", &none)]), "段落[.underline]##文。##次。\n後。\n");
        assert_eq!(made(vec![run("前。", &none), run("段。", &|f| f.bold = true), run("次。", &none)]), "前。\n**段。**次。\n");
        // An item of the second level is written with its level
        assert!(dropped(&parse("* 一\n** 二\n").unwrap()).is_empty());
    }

    /// Letters that the conversion of a docx lost: a full-width indent after a break, an empty
    /// line inside of a paragraph, the tab of an entry of a table of contents, bold spaces
    #[test]
    fn blank_letters_of_a_docx_come_back() {
        let run = |t: &str, bold: bool, anchor: bool| {
            let link = anchor.then(|| Box::new(crate::doc::LinkAttrs { anchor: Some("_Toc1".into()), ..Default::default() }));
            Run { text: t.into(), size_pt: None, font: None, fmt: CharFormat { bold, link_attrs: link, ..Default::default() } }
        };
        let text = |p: &Paragraph| p.runs.iter().map(|r| r.text.as_str()).collect::<String>();
        for runs in [
            vec![run("一。\n\u{3000}（ア）二。\n\n三", false, false)],
            vec![run("一。\t3", false, false)],
            vec![run("二。 三", false, false)],
            vec![run("ハイライト。\t", false, true), run("3", false, false)],
            vec![run("\u{3000}  ", false, false), run("  ", true, false), run("   （", false, false)],
            vec![run("\u{3000}  ", false, false), run("  \u{3000}（３", true, false), run("）年", false, false)],
        ] {
            let mut p = Document::plain("x").paragraphs().next().unwrap().clone();
            p.runs = runs;
            let want = text(&p);
            let made = write(&Document { blocks: vec![Block::Para(p.clone())], ..Default::default() });
            let again = parse(&made).unwrap();
            assert_eq!(again.paragraphs().map(text).collect::<Vec<_>>(), [want.as_str()], "{made}");
            let mut doc = parse("|===\n|a |b\n|===\n").unwrap();
            if let Block::Table(t) = &mut doc.blocks[0] {
                t.rows[0][0].paragraphs = vec![p];
            }
            let made = write(&doc);
            let again = parse(&made).unwrap();
            let got: Vec<String> = again.tables().next().unwrap().rows[0][0].paragraphs.iter().map(text).collect();
            assert_eq!(got, [want.as_str()], "{made}");
        }
    }

    /// The alignment of a cell goes to the Web page too
    #[test]
    fn the_alignment_of_a_cell_is_in_the_html() {
        let html = crate::html_write::body(&parse("|===\n^|中 >|右 |左\n|===\n").unwrap());
        assert!(html.contains("<td style=\"text-align:center\">中</td><td style=\"text-align:right\">右</td><td>左</td>"), "{html}");
    }

    /// An anchor before the line of the columns: the columns are the table's
    #[test]
    fn an_anchor_before_the_columns_of_a_table() {
        let src = "一。\n\n[[here]]\n[cols=\"1,3\"]\n|===\n|a |b\n|===\n\n二。\n";
        let mut doc = parse(src).unwrap();
        assert_eq!(doc.paragraphs().count(), 2);
        assert_eq!(doc.tables().next().unwrap().col_ratio.len(), 2);
        keep_source(&mut doc, src);
        assert_eq!(write(&doc), src);
    }

    /// A title that only the properties have does not come onto the page
    #[test]
    fn the_title_of_the_properties_is_an_attribute() {
        let mut doc = parse("一。\n").unwrap();
        doc.props.title = "様式".into();
        let made = write(&doc);
        assert_eq!(made, ":title: 様式\n\n一。\n");
        let mut again = parse(&made).unwrap();
        assert_eq!((again.props.title.as_str(), again.paragraphs().count()), ("様式", 1));
        assert_eq!(write(&again), made);
        again.props.title = "別の名前".into();
        assert_eq!(write(&again), ":title: 別の名前\n\n一。\n");
        again.props.title.clear();
        assert_eq!(write(&again).trim_start(), "一。\n");
    }

    /// The title has formats too, and a line break at the end of a paragraph leaves no ` +`
    #[test]
    fn what_stands_around_an_edited_block_stays_as_it_was_written() {
        let edit = |src: &str| {
            let mut d = parse(src).unwrap();
            keep_source(&mut d, src);
            assert_eq!(write(&d), src);
            for b in d.blocks.iter_mut().rev() {
                match b {
                    Block::Table(t) => t.rows[0][0].paragraphs[0].runs[0].text = "Z".into(),
                    Block::Para(p) if p.runs.iter().any(|r| !r.text.is_empty()) && p.raw_adoc.is_none() => p.runs[0].text = "Z".into(),
                    _ => continue,
                }
                break;
            }
            write(&d)
        };
        // A page break before a table with a `[cols]` line or a title belongs to the table
        assert_eq!(edit("前\n\n<<<\n\n\n\n[cols=\"1,1\"]\n|===\n|a |b\n|===\n"), "前\n\n<<<\n\n\n\n[cols=\"1,1\"]\n|===\n|Z |b\n|===\n");
        assert_eq!(edit("前\n\n<<<\n\n.題\n[cols=\"1,1\"]\n|===\n|a |b\n|===\n"), "前\n\n<<<\n\n.題\n[cols=\"1,1\"]\n|===\n|Z |b\n|===\n");
        // An anchor at the end of the file
        assert_eq!(edit("|===\n|a |b\n|===\n\n[[z]]\n"), "|===\n|Z |b\n|===\n\n[[z]]\n");
        assert_eq!(edit("前\n\n== 題\n\n[[z]]\n"), "前\n\n== Z\n\n[[z]]\n");
        // The lines in front of a block, and the blank lines between them
        assert_eq!(edit("前\n\n[[a]]\n\n\n<<<\n\n[[b]]\n[.x]\n== 題\n"), "前\n\n[[a]]\n\n\n<<<\n\n[[b]]\n[.x]\n== Z\n");
        assert_eq!(edit("前\n\n[.x]\n\n\n\n[.y]\n文\n"), "前\n\n[.x]\n\n\n\n[.y]\nZ\n");
    }

    #[test]
    fn formats_beside_marks_and_in_links_and_sentences_in_controls() {
        let run = |t: &str, bold: bool, link: Option<&str>| Run {
            text: t.into(), size_pt: None, font: None, fmt: CharFormat { bold, link: link.map(str::to_string), ..Default::default() },
        };
        let goes = |runs: Vec<Run>, want: &str| {
            let d = Document { blocks: vec![Block::Para(Paragraph { line_spacing: 1.0, runs: runs.clone(), ..Default::default() })], ..Default::default() };
            assert_eq!(write(&d), want);
            let look = |r: &[Run]| r.iter().flat_map(|r| r.text.chars().map(|c| (c, r.fmt.bold, r.fmt.link.clone())).collect::<Vec<_>>()).collect::<Vec<_>>();
            let Block::Para(p) = &parse(want).unwrap().blocks[0] else { panic!() };
            assert_eq!(look(&p.runs), look(&runs));
        };
        // A `*` at the edge of bold text
        goes(vec![run("Goods Sold*", true, None)], "*Goods Sold++*++*\n");
        goes(vec![run("x ", false, None), run("ab**", true, None), run("****, J", false, None)], "x *ab++**++*++****++, J\n");
        // Many of them in the line, and bold text behind them
        goes(vec![run("20**-****** (*y*m*d)、名称：", false, None), run("材料", true, None), run("、人：＊", false, None)],
            "20++**++-++******++ (++*++y++*++m++*++d)、名称：*材料*、人：＊\n");
        // One link whose text is bold in part
        let u = Some("https://a.b/c");
        goes(vec![run("見る ", false, None), run("重要", true, u), run(" な]話", false, u)], "見る https://a.b/c[*重要* な\\]話]\n");
        round_trip("link:x.adoc[a `b` c]\n");
        // White space after the last line break of a paragraph
        let d = Document { blocks: vec![Block::Para(Paragraph { runs: vec![run("a\n ", false, None)], ..Default::default() })], ..Default::default() };
        assert_eq!(write(&d), "a\n");
        // A control named after the sentence in it is that sentence; a name is a field
        let field = |t: &str| {
            let mut r = run(t, false, None);
            r.fmt.sdt = Some(Box::new(crate::doc::Sdt { alias: t.into(), tag: t.into(), ..Default::default() }));
            write(&Document { blocks: vec![Block::Para(Paragraph { runs: vec![r], ..Default::default() })], ..Default::default() })
        };
        assert_eq!(field("期限の日付:"), "期限の日付:\n");
        assert_eq!(field("氏名"), "field:氏名[氏名]\n");
    }

    #[test]
    fn a_title_with_marks_and_a_break_at_the_end() {
        let doc = parse("= *新しい* 本\n\n一。\n").unwrap();
        let title = doc.paragraphs().next().unwrap();
        assert_eq!((title.runs[0].text.as_str(), title.runs[0].fmt.bold), ("新しい", true));
        assert_eq!(doc.props.title, "新しい 本");
        assert!(write(&doc).starts_with("= *新しい* 本\n"));
        let mut doc = parse("一。\n").unwrap();
        if let Block::Para(p) = &mut doc.blocks[0] {
            p.runs[0].text.push('\n');
        }
        assert_eq!(write(&doc), "一。\n");
    }

    /// The style of an empty paragraph would go to the paragraph after it
    #[test]
    fn the_style_of_an_empty_paragraph_is_not_written() {
        let styled = |t: &str, s: Option<&str>| {
            let mut p = Document::plain(t).paragraphs().next().unwrap().clone();
            p.style_id = s.map(String::from);
            Block::Para(p)
        };
        let doc = Document { blocks: vec![styled("一", Some("a3")), styled("", Some("a3")), styled("二", None)], ..Default::default() };
        let made = write(&doc);
        assert_eq!(made.matches("[.a3]").count(), 1, "{made}");
        let again = parse(&made).unwrap();
        assert_eq!(again.paragraphs().last().unwrap().style_id, None);
    }

    /// A line of one full-width space is text, not a blank line
    #[test]
    fn a_line_of_a_full_width_space_is_kept() {
        let src = "\u{3000}\n\n一。\n\n\u{3000}\n\n\n二。\n";
        let mut doc = parse(src).unwrap();
        keep_source(&mut doc, src);
        assert_eq!(write(&doc), src);
    }

    fn table_of(doc: &mut Document) -> &mut Table {
        doc.blocks.iter_mut().find_map(|b| match b { Block::Table(t) => Some(t), _ => None }).unwrap()
    }

    /// A cell that was only made bold, or moved to the right, is written with that; the other
    /// cells and a table that nobody touched stay as they were typed
    #[test]
    fn a_format_given_to_a_cell_is_written() {
        let src = "|===\n|品目 |数\n\n|米  と麦|1\n.^|a >s|b\n|===\n";
        let edit = |ri: usize, ci: usize, f: &dyn Fn(&mut Paragraph)| {
            let mut doc = parse(src).unwrap();
            let t = table_of(&mut doc);
            f(&mut t.rows[ri][ci].paragraphs[0]);
            write(&doc)
        };
        assert_eq!(write(&parse(src).unwrap()).trim_end(), src.trim_end());
        assert!(edit(1, 0, &|p| p.runs[0].fmt.bold = true).contains("|*米  と麦* |1\n.^|a >s|b\n"));
        assert!(edit(2, 0, &|p| p.runs[0].fmt.bold = true).contains("\n.^|*a* >s|b\n"));
        assert!(edit(2, 0, &|p| p.align = Align::Center).contains("\n^.^|a >s|b\n"));
        assert!(edit(2, 1, &|p| p.align = Align::Left).contains("\n.^|a s|b\n"));
        assert!(edit(1, 1, &|p| p.align = Align::Right).contains("|米  と麦 >|1\n"));
        // How the runs are divided is not a change
        assert_eq!(edit(1, 0, &|p| {
            let mut second = p.runs[0].clone();
            second.text = p.runs[0].text.split_off(3);
            p.runs.push(second);
        }).trim_end(), src.trim_end());
    }

    /// `>|` and `^|` put the text at the right and in the middle, and come back after an edit
    #[test]
    fn the_alignment_of_a_cell_is_read_and_written() {
        let doc = parse("|===\n|a >|1 ^|中 2+>.^|広い\n|===\n").unwrap();
        let t = doc.tables().next().unwrap();
        let aligns: Vec<Align> = t.rows[0].iter().map(|c| c.paragraphs[0].align).collect();
        assert_eq!(aligns, [Align::Left, Align::Right, Align::Center, Align::Right]);
        assert!(!dropped(&doc).contains(&"段落の揃え"));
        assert_eq!(cell_spec("2.3+^.>a"), CellSpec { cols: 2, rows: 3, align: Align::Center, vertical: ".>".into(), style: Some('a') });
        assert_eq!(cell_spec(".2+"), CellSpec { cols: 1, rows: 2, ..Default::default() });
        assert_eq!(cell_spec("3*>"), CellSpec { cols: 1, rows: 1, align: Align::Right, ..Default::default() });
    }

    /// A header cell that reaches down into the body: the header row is written with `h|` cells
    #[test]
    fn a_header_cell_over_two_rows() {
        let src = "|===\n.2+h|品目 2+h|数量\n|春 |夏\n|米 |1 |2\n|===\n";
        let mut doc = parse(src).unwrap();
        let t = table_of(&mut doc);
        assert!(t.header_row);
        for c in t.rows.iter_mut().flatten() {
            c.paragraphs.iter_mut().for_each(|p| p.raw_adoc = None);
        }
        assert_eq!(write(&doc).trim_end(), src.trim_end());
        // A cell that spans only columns leaves the usual form
        let src = "|===\n2+|品目 |数量\n\n|春 |夏 |秋\n|===\n";
        assert!(parse(src).unwrap().tables().next().unwrap().header_row);
        assert!(!parse("|===\nh|春 |夏\n|1 |2\n|===\n").unwrap().tables().next().unwrap().header_row);
    }

    /// A cell spanning both ways is `<colspan>.<rowspan>+`, and the rows
    /// below keep the whole width free, also left of another row span.
    #[test]
    fn a_cell_spanning_rows_and_columns_keeps_its_width() {
        let src = "|===\n|a 2.3+|b .2+|c\n|d\n|e |f\n|===\n";
        let doc = parse(src).unwrap();
        let t = doc.tables().next().unwrap();
        let widths: Vec<usize> = t.rows.iter().map(|r| r.iter().map(|c| c.span()).sum()).collect();
        assert_eq!(widths, vec![4, 4, 4]);
        assert_eq!(t.rows[2][0].paragraphs[0].runs[0].text, "e");
        assert_eq!(t.rows[2][2].paragraphs[0].runs[0].text, "f");
        assert!(write(&doc).contains("2.3+|b"));
        // the order older files of ours wrote is still read
        let old = parse("|===\n|a .3+2+|b .2+|c\n|d\n|e |f\n|===\n").unwrap();
        assert_eq!(old.tables().next().unwrap().rows[0][1].span(), 2);
    }

    #[test]
    fn leading_spaces_after_empty_survive_in_an_asciidoc_cell() {
        let doc = parse("[cols=\"1\"]\n|===\na|あ\n\n{empty}  い\n|===\n").unwrap();
        let t = doc.tables().next().unwrap();
        let texts: Vec<String> = t.rows[0][0].paragraphs.iter()
            .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect();
        assert_eq!(texts, vec!["あ", "  い"]);
    }

    /// A sheet wider than 16 columns keeps its title and column line
    /// (the resume form has 17)
    #[test]
    fn a_cols_line_of_many_columns_is_read() {
        let cols = vec!["1"; 17].join(",");
        let cells = vec!["|x"; 17].join(" ");
        let doc = parse(&format!(".題\n[cols=\"{cols}\"]\n|===\n{cells}\n|===\n")).unwrap();
        let t = doc.tables().next().unwrap();
        assert_eq!(t.title.as_deref(), Some("題"));
        assert_eq!(t.col_ratio.len(), 17);
        assert_eq!(doc.blocks.len(), 1);
        let doc = parse(".題\n[cols=\"20*\"]\n|===\n|x\n|===\n").unwrap();
        assert_eq!(doc.tables().next().unwrap().col_ratio.len(), 20);
    }

    #[test]
    fn a_role_stays_with_its_table_across_a_cols_line() {
        let doc = parse("[.shapes]\n.図形\n[cols=\"1,1\"]\n|===\n|a |b\n|===\n").unwrap();
        let t = doc.tables().next().unwrap();
        assert_eq!(t.role.as_deref(), Some("shapes"));
        assert_eq!(t.title.as_deref(), Some("図形"));
        assert_eq!(doc.blocks.len(), 1);
    }

    #[test]
    fn a_block_attribute_line_stays_with_its_block() {
        // 前は空行が入り、指定が塊に掛からなくなっていた
        round_trip("[source,python]\n----\nprint(1)\n----\n");
    }

    /// **一文一行**(2026-08-18)。git の差分が文ごとになる
    #[test]
    fn the_body_is_written_one_sentence_per_line() {
        let doc = parse("一つ目です。二つ目です。\n").unwrap();
        assert_eq!(write(&doc), "一つ目です。\n二つ目です。\n");
        // 読むと1つの段落に戻る(和字の継ぎ目に空白は入れない)
        round_trip("一つ目です。\n二つ目です。\n");
    }

    #[test]
    fn latin_text_breaks_only_at_spaces_and_capitals() {
        // 略語と頭文字では切らない
        round_trip("Dr. Smith went home.\nThe next one starts here.\n");
        let doc = parse("See example.com/a.b for more.\n").unwrap();
        assert_eq!(write(&doc), "See example.com/a.b for more.\n");
    }

    #[test]
    fn no_line_break_inside_a_box() {
        // 脚注の中の `。` と、等幅の中の `。`
        round_trip("脚注つきです。\nfootnote:[注の中の文。切りません]続きです。\n");
        round_trip("`コードの中。切りません` と 普通の文。\n");
    }

    #[test]
    fn headings_are_not_broken_and_bullet_items_break_at_sentences() {
        // 見出しは1行の物。箇条書きの項目は本文と同じく一文一行で書き、
        // 読むときは続きの行を項目に継ぐ(2026-09-03)
        round_trip("== 見出し。二文目。\n\n* 一つ。\n二つ。\n");
        let d = parse("* 一つ。二つ。\n").unwrap();
        assert_eq!(write(&d), "* 一つ。\n二つ。\n");
        let back = parse(&write(&d)).unwrap();
        assert_eq!(back.blocks.len(), 1, "続きの行が別の段落になった");
    }

    #[test]
    fn a_user_named_paragraph_can_span_any_number_of_lines() {
        // 註記とラベル付きリストだけが1行で1つ。名前つきの段落は普通の段落
        round_trip("[.強調の囲み]\n一つ目です。\n二つ目です。\n");
    }

    /// **表の題は表の物**(2026-08-18)。calc のシート名になり、式の中では
    /// 表の名前になる(`=SUM(売上台帳[金額])`)
    #[test]
    fn a_table_title_goes_into_the_table_and_round_trips() {
        round_trip(".売上台帳\n|===\n|品名 |金額\n\n|ペン |100\n|===\n");
        let (doc, ledger) = parse_full(".売上台帳\n|===\n|品名 |金額\n\n|ペン |100\n|===\n")
            .expect("読めない");
        let t = doc.tables().next().expect("表が無い");
        assert_eq!(t.title.as_deref(), Some("売上台帳"));
        assert!(t.header_row, "見出しの行が落ちた");
        // **取り込んだので帳簿には出さない**(出すと嘘になる)
        assert!(!ledger.iter().any(|x| x.contains("ブロックの題")), "{ledger:?}");
        // 表と関係のない `.題` は、いままでどおり原文のまま持ち越す
        let (_, ledger2) = parse_full(".ただの題\n\n本文。\n").expect("読めない");
        assert!(ledger2.iter().any(|x| x.contains("ブロックの題")), "{ledger2:?}");
    }

    #[test]
    fn nested_bullets_round_trip() {
        round_trip("* 一段目\n** 二段目\n*** 三段目\n* また一段目\n");
        round_trip(". 一つ目\n.. 中の一つ目\n");
        let doc = parse("** 二段目\n").unwrap();
        let p = doc.paragraphs().next().unwrap();
        assert_eq!(p.list, ListKind::Bullet);
        assert_eq!(p.indent, 1);
        assert_eq!(p.runs[0].text, "二段目");
    }

    /// **塊の中身は種類の名前を持つ**(2026-09-03)。区切りの印と、直前の
    /// `[…]` の指定で決まる。書き戻しは字のまま(往復は変わらない)
    #[test]
    fn block_bodies_carry_their_kind() {
        let src = "[source,python]\n----\nprint(1)\n----\n\n....\nそのまま\n....\n\n[NOTE]\n====\n註記の中\n====\n\n====\n例の中\n====\n\n****\n傍注の中\n****\n\n////\n見えない\n////\n\n[verse]\n--\n詩の行\n--\n\n++++\n<b>生</b>\n++++\n";
        let d = parse(src).unwrap();
        let kinds: Vec<(String, String)> = d
            .paragraphs()
            .filter(|p| p.style_id.as_deref().is_some_and(is_block_inner))
            .map(|p| (p.style_id.clone().unwrap(), p.runs[0].text.clone()))
            .collect();
        assert_eq!(kinds, vec![
            ("コードブロック".to_string(), "print(1)".to_string()),
            ("字のまま出すブロック".to_string(), "そのまま".to_string()),
            ("註記のブロック".to_string(), "註記の中".to_string()),
            ("例のブロック".to_string(), "例の中".to_string()),
            ("サイドバー".to_string(), "傍注の中".to_string()),
            ("覚え書きのブロック".to_string(), "見えない".to_string()),
            ("詩のブロック".to_string(), "詩の行".to_string()),
            ("そのまま通すブロック".to_string(), "<b>生</b>".to_string()),
        ]);
        assert_eq!(write(&d), src, "往復で変わった");
        assert!(is_mono_block("コードブロック") && is_hidden_block("覚え書きのブロック"));
    }

    /// ブロックの題と字下げの段落(2026-09-03)。題は `.` を取った字で持ち、原文はそのまま。
    /// 表の前の題は表に入る。字下げは等幅
    #[test]
    fn block_titles_show_without_the_dot_and_literal_paragraphs_are_mono() {
        let src = ".コードの題\n----\nx\n----\n\n.表の題\n|===\n|a\n|===\n\n  字下げの段落\n";
        let d = parse(src).unwrap();
        let title = d.paragraphs().find(|p| p.style_id.as_deref() == Some("ブロックの題")).expect("題が無い");
        assert_eq!(title.runs[0].text, "コードの題");
        assert_eq!(title.raw_adoc.as_deref(), Some(".コードの題"));
        assert_eq!(d.tables().next().unwrap().title.as_deref(), Some("表の題"), "表の題が取り込まれていない");
        assert!(d.paragraphs().any(|p| p.style_id.as_deref() == Some("字下げ")));
        assert!(is_mono_block("字下げ"));
        assert_eq!(write(&d), src, "往復で変わった");
    }

    /// **セルの原文は、字がそのままなら原文で返す**(2026-09-03)。指定(`2+^`)も
    /// `a|` の中の塊も改行も、そのまま戻る。画面で字を直したセルは普通に書く
    #[test]
    fn table_cells_keep_their_source_until_edited() {
        let src = "|===\n|1 2+^|2 |3\n\n^|5 a|--\nNOTE: 中\n\n続き\n-- |7\n|===\n";
        let d = parse(src).unwrap();
        assert_eq!(write(&d), src, "往復で変わった");
        // 2行目の1つ目のセル(`^|5`)の字を直すと、指定は保ったまま普通に書く
        let mut d2 = d.clone();
        if let Block::Table(t) = &mut d2.blocks[0] {
            let c = &mut t.rows[1][0];
            c.paragraphs[0].runs[0].text = "五".to_string();
        }
        let w = write(&d2);
        assert!(w.contains("^|五"), "直したセルが原文のままか、指定が消えた:\n{w}");
        assert!(w.contains("a|--\nNOTE: 中\n\n続き\n-- |7"), "直していないセルの原文が崩れた:\n{w}");
    }

    #[test]
    fn the_body_of_a_code_block_can_be_edited() {
        // 塊の中の `*` は太字の印ではない。空行も残る
        round_trip("[source,python]\n----\nprint(\"*ほし*\")\n\nprint(1)\n----\n");
        let doc = parse("----\nprint(1)\n----\n").unwrap();
        let inner: Vec<&Paragraph> = doc
            .paragraphs()
            .filter(|p| p.style_id.as_deref() == Some("コードブロック"))
            .collect();
        assert_eq!(inner.len(), 1);
        assert!(inner[0].raw_adoc.is_none(), "字のまま持っていて直せない");
        assert_eq!(inner[0].runs[0].text, "print(1)");
    }

    #[test]
    fn headings_body_and_lists_round_trip() {
        round_trip("= 月次報告\n:template: 社内標準\n\n== まとめ\n\n売上は前月比で伸びた。\n\n* 東京\n* 大阪\n\n. 一番\n. 二番\n");
    }

    /// **下線と取り消し線は本家の役割で往復する**(2026-09-11 発注者「太字・斜体と
    /// 同じ意味の書式として通す」)。docx から来た run の旗が adoc に書かれ、
    /// 読むと旗に戻る。文字スタイルの名前があれば `.` でつなぐ
    #[test]
    fn underline_and_strike_round_trip_as_roles() {
        // 前後が字なので二重の印(本家の決まり。一重の `#` は字の隣で閉じない)
        round_trip("[.underline]##下線##と[.line-through]##消し##と[.注意.underline]##両方##。\n");
        let d = parse("[.underline]##下線##と[.line-through]##消し##と[.注意.underline]##両方##。\n").unwrap();
        let runs: Vec<&Run> = d.paragraphs().flat_map(|p| p.runs.iter()).collect();
        let r = |t: &str| runs.iter().find(|r| r.text == t).copied().unwrap_or_else(|| panic!("{t} が無い: {runs:?}"));
        assert!(r("下線").fmt.underline && !r("下線").fmt.strike && r("下線").fmt.style_id.is_none());
        assert!(r("消し").fmt.strike && !r("消し").fmt.underline && r("消し").fmt.style_id.is_none());
        assert!(r("両方").fmt.underline && r("両方").fmt.style_id.as_deref() == Some("注意"));
        assert!(!r("と").fmt.underline && !r("と").fmt.strike);
        // 旗を立てた run を書くと役割になる
        let mut d = Document::plain("下線と消し");
        if let Block::Para(p) = &mut d.blocks[0] {
            let run = |t: &str, ul: bool, st: bool| Run {
                text: t.to_string(), size_pt: None, font: None,
                fmt: CharFormat { underline: ul, strike: st, ..Default::default() },
            };
            p.runs = vec![run("下線", true, false), run("と", false, false), run("消し", false, true)];
        }
        assert_eq!(write(&d), "[.underline]##下線##と[.line-through]##消し##\n");
    }

    #[test]
    fn emphasis_and_quotes_round_trip() {
        // **囲みの外が字なので二重の印。** 本家は `*要点*だけ` を強調として
        // 読まない(2026-08-18 に本家で確かめた)
        round_trip("**要点**だけ__斜めに__言う。\n\n____\n引用の文。\n____\n");
    }

    #[test]
    fn footnotes_ruby_refs_and_bookmarks_round_trip() {
        round_trip("[[序]]\n本文footnote:[注の中身]の続きruby:漢字[かんじ]まで。\n\n<<序>>を見よ。\n");
    }

    /// A link to a bookmark of the document (`w:hyperlink w:anchor`) is written
    /// as a cross reference with its own text and reads back as one; the
    /// bookmark is the anchor `[[name]]` before its paragraph
    #[test]
    fn an_internal_link_is_written_as_a_cross_reference() {
        let mut d = parse("見出し\n\n本文。\n").unwrap();
        let attrs = crate::LinkAttrs { anchor: Some("sec1".into()), ..Default::default() };
        if let Some(Block::Para(p)) = d.blocks.get_mut(0) {
            p.add_bookmark("sec1");
        }
        if let Some(Block::Para(p)) = d.blocks.get_mut(1) {
            p.runs.insert(0, Run {
                text: "前の節".into(), size_pt: None, font: None,
                fmt: CharFormat { link_attrs: Some(Box::new(attrs)), ..Default::default() },
            });
        }
        let out = write(&d);
        assert!(out.contains("[[sec1]]\n見出し"), "{out}");
        assert!(out.contains("<<sec1,前の節>>本文。"), "{out}");
        // Read back, the jump is the same
        let back = parse(&out).unwrap();
        let p = back.paragraphs().nth(1).unwrap();
        assert_eq!(p.runs[0].fmt.field.as_ref().map(|f| f.name.as_str()), Some("sec1"));
        assert_eq!(back.bookmark_names(), vec!["sec1".to_string()]);
    }

    #[test]
    fn links_formulas_images_and_page_breaks_round_trip() {
        round_trip("https://example.jp[例のサイト]を見る。\n\nstem:[x^2 + y^2 = 1]\n\nimage::images/図1.png[]\n\n<<<\n\n次の頁の文。\n");
    }

    #[test]
    fn a_table_round_trips_with_its_merges() {
        round_trip("|===\n|品 |数\n2+|合計だけの行\n|===\n");
    }

    #[test]
    fn the_reading_carries_meaning_only() {
        let d = parse("== 見出し\n\n**太い**字。\n").unwrap();
        let ps: Vec<&Paragraph> = d.paragraphs().collect();
        assert_eq!(ps[0].style, ParaStyle::Heading(1));
        // 見た目の欄は触らない — 大きさも書体も色も無指定のまま
        for p in &ps {
            for r in &p.runs {
                assert_eq!(r.size_pt, None);
                assert_eq!(r.font, None);
                assert_eq!(r.fmt.color, None);
            }
        }
        assert!(ps[1].runs[0].fmt.bold, "強調は意味なので入る");
    }

    #[test]
    fn an_escaped_mark_stays_as_text() {
        // **`\` は、印として読まれる所にだけ効きます**(本家の決め)。
        // `\*印*` の `*` は対になっていて印として読まれるので、`\` が
        // それを止めて字にします。書き戻せば同じ字に戻ります
        let d = parse("星は \\*印* と書く。\n").unwrap();
        let p: Vec<&Paragraph> = d.paragraphs().collect();
        let text: String = p[0].runs.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(text, "星は *印* と書く。");
        assert!(!p[0].runs.iter().any(|r| r.fmt.bold));
        assert_eq!(write(&d), "星は \\*印* と書く。\n");
        // 対の無い `*` は印にならないので、`\` も要らない(付けると見える)
        let d = parse("5 * 3 です。\n").unwrap();
        assert_eq!(write(&d), "5 * 3 です。\n");
    }

    /// 見出しの次の行は継がない。頭の覚え書きと本文の属性の項目は原文のまま
    #[test]
    fn a_heading_does_not_absorb_the_next_line() {
        let src = "// tag::title[]\n= 題\n:url-x: https://example.jp\n// end::title[]\n\n== 見出し\n本文の1行目。\n\n:page-x: 値\n\n本文。\n";
        let d = parse(src).unwrap();
        assert_eq!(d.attrs.iter().find(|(k, _)| k == "url-x").map(|(_, v)| v.as_str()), Some("https://example.jp"));
        let ps: Vec<&Paragraph> = d.paragraphs().collect();
        let heading = ps.iter().find(|p| p.style == ParaStyle::Heading(1)).expect("見出し");
        assert_eq!(heading.runs[0].text, "見出し", "見出しに次の行が混ざった");
        assert!(ps.iter().any(|p| p.raw_adoc.as_deref().map(str::trim_end) == Some(":page-x: 値")), "属性の項目が原文で残らない");
        // 書き戻しの正規形: 頭の覚え書きは題の後ろ、見出しの後ろは空行
        let want = src.replace("// tag::title[]\n= 題\n", "= 題\n// tag::title[]\n").replace("== 見出し\n", "== 見出し\n\n");
        assert_eq!(write(&d), want);
    }

    /// 行の中の `image:` の属性にある URL はリンクにしない(本家は画像を先に読む)
    #[test]
    fn a_url_inside_an_inline_image_macro_is_not_a_link() {
        let src = "image:a.jpg[A,100,,link=\"https://example.jp/a.jpg\"] と字。\n";
        let d = parse(src).unwrap();
        let p = d.paragraphs().next().unwrap();
        assert!(p.runs.iter().all(|r| r.fmt.link.is_none()), "画像の属性の URL がリンクになった");
        assert_eq!(write(&d), src);
    }

    #[test]
    fn superscript_and_subscript_round_trip() {
        round_trip("水は H^2^O ではなく H~2~O。\n");
    }

    #[test]
    fn character_level_styles_round_trip() {
        round_trip("ここは[.注意]#気をつける#ところ。\n");
        // **A `[.` in ordinary text is not escaped** (2026-08-18). Only the
        // `[.名前]#` form is escaped. AsciiDoc itself has role syntax such as
        // `[.path]_径路_`, so escaping every `[.` would insert `\\` and turn the
        // text into something else.
        round_trip("配列は [.5] と書く。\n");
        round_trip("径路は [.path]_data/x_ です。\n");
    }

    #[test]
    fn paragraph_style_names_round_trip() {
        round_trip("[.注意書き]\nここは気をつける。\n\nふつうの段落。\n");
        // A picture that has no file name leaves no line of its style for the next block
        let mut d = parse("前。\n\n次。\n").unwrap();
        let Block::Para(p) = &mut d.blocks[0] else { panic!() };
        p.runs.clear();
        p.style_id = Some("絵の段落".into());
        p.images.push(InlineImage { bytes: std::sync::Arc::new(vec![1]), shape: None, w_mm: 1.0, h_mm: 1.0, tex: None, src: None, off: 0, fill: None, parts: Vec::new(), valign: Default::default() });
        assert!(!write(&d).contains("[.絵の段落]"), "{}", write(&d));
    }

    /// **普通の AsciiDoc の文書が開ける。** 頭の属性(`:author:` など)は
    /// AsciiDoc の作法で、知らない名前だからと読むのをやめては、ただの
    /// AsciiDoc が開けないアプリになります(2026-08-18 に直しました)。
    /// 知らない名前も**持ち越して往復します** — 開いて保存しただけで
    /// 書いた人の字が消えないためです。
    #[test]
    fn unknown_attributes_are_carried_and_round_trip() {
        let src = "= 月次報告\n:author: 山田太郎\n:revdate: 2026-08-18\n:template: 社内標準\n\n                   == まとめ\n\n本文です。\n";
        let d = parse(src).expect("普通の AsciiDoc が読めない");
        assert_eq!(d.template.as_deref(), Some("社内標準"));
        assert_eq!(d.attrs.len(), 3, "属性を落とした: {:?}", d.attrs);
        assert_eq!(write(&d), src, "往復していない");
    }

    /// Bold text that begins with `[x]` is no item of a checklist, which has a space after its mark
    #[test]
    fn bold_text_that_begins_with_a_box_is_not_a_checklist() {
        for line in ["* [x] a", "** [ ] b", "- [ ] c", "* [X]"] {
            assert!(is_task_list(line), "{line}");
        }
        for line in ["*[x]a*", "**[ ] a**", "*[x] a*", "* [x]a", "[x] a", "-[ ] a"] {
            assert!(!is_task_list(line), "{line}");
        }
        let d = parse("前\n\n[.a7]\n*[x]書式*\n").unwrap();
        let p = d.paragraphs().last().unwrap();
        assert_eq!((p.style_id.as_deref(), p.runs[0].text.as_str(), p.runs[0].fmt.bold), (Some("a7"), "[x]書式", true));
    }

    /// `:書式:` names the format; the old keys `:template:` and `:テンプレート:` read the same,
    /// and a docx or xlsx named there is a file to fill, not a format
    #[test]
    fn the_format_key_and_the_old_keys_name_the_format() {
        for key in ["書式", "template", "テンプレート"] {
            let src = format!("= 通知\n:{key}: 通知文\n\n本文です。\n");
            let d = parse(&src).unwrap();
            assert_eq!(d.format_name(), Some("通知文"), "{key}");
            assert_eq!(write(&d), src, "{key} does not round trip");
        }
        let d = parse("= 送付状\n:template: 送付状.docx\n\n本文です。\n").unwrap();
        assert_eq!(d.template.as_deref(), Some("送付状.docx"));
        assert_eq!(d.format_name(), None);
        // A name given by the app is written with the new key
        let mut d = parse("= 通知\n\n本文です。\n").unwrap();
        d.template = Some("報告書".into());
        assert!(write(&d).contains(":書式: 報告書\n"), "{}", write(&d));
    }
}

/// Whether the line is an item of a checklist: `*` or `-` as many times as the item is deep, a
/// space, `[ ]` or `[x]`, and a space or the end of the line, as in Asciidoctor. Without the
/// space, `*[x]words*` is bold text
pub(crate) fn is_task_list(t: &str) -> bool {
    let Some(mark) = t.chars().next().filter(|c| *c == '*' || *c == '-') else { return false };
    let Some(rest) = t.trim_start_matches(mark).strip_prefix([' ', '\t']) else { return false };
    let rest = rest.trim_start();
    ["[ ]", "[x]", "[X]"].iter().any(|b| rest.strip_prefix(b).is_some_and(|r| r.is_empty() || r.starts_with([' ', '\t'])))
}

/// **`-` の箇条書き**(2026-08-27)。AsciiDoc は `*` と `-` の両方を
/// 受けます。`-` を見ていなかったので、項目が1つの段落に潰れ、印も
/// 字のまま出ていました。実物の PDF を見て気づきました。
#[cfg(test)]
mod dash_bullet_tests {
    #[test]
    fn a_dash_list_becomes_separate_items() {
        let d = super::parse("本文。\n\n- 一つ目\n- 二つ目\n\n終わり。\n").expect("読めない");
        let items: Vec<String> = d
            .blocks
            .iter()
            .filter_map(|b| match b {
                crate::Block::Para(p) if p.list == crate::ListKind::Bullet => {
                    Some(p.runs.iter().map(|r| r.text.as_str()).collect())
                }
                _ => None,
            })
            .collect();
        assert_eq!(items, vec!["一つ目", "二つ目"], "項目に分かれていない");
    }

    /// **印は字として残りません。** `-` が本文に出ていました
    #[test]
    fn the_dash_is_not_left_in_the_text() {
        let d = super::parse("- 単価は税抜きです\n").expect("読めない");
        let t: String = d
            .blocks
            .iter()
            .filter_map(|b| match b {
                crate::Block::Para(p) => Some(p.runs.iter().map(|r| r.text.as_str()).collect::<String>()),
                _ => None,
            })
            .collect();
        assert!(!t.contains('-'), "印が字として残っている: {t:?}");
    }

    /// **`--` は塊の囲み**です。箇条書きとして読むと囲みが壊れます
    #[test]
    fn a_double_dash_is_a_block_fence_not_a_bullet() {
        let d = super::parse("--\n囲みの中\n--\n").expect("読めない");
        let bullets = d
            .blocks
            .iter()
            .filter(|b| matches!(b, crate::Block::Para(p) if p.list == crate::ListKind::Bullet))
            .count();
        assert_eq!(bullets, 0, "囲みを箇条書きとして読んでいる");
    }

    /// **The lines named in an error and in the ledger are the file's
    /// lines**, also in the second document of a file with two
    #[test]
    fn lines_named_are_the_files_lines() {
        let src = "= 一枚目\n\n本文。\n\n= 二枚目\n\n  字下げの段落\n\n|===\n|a |b\n";
        let e = super::parse_many_full(src).expect_err("the table is open");
        assert!(e.starts_with("9 行目"), "{e}");
        let ok = "= 一枚目\n\n本文。\n\n= 二枚目\n\n  字下げの段落\n";
        let (_, ledger) = super::parse_many_full(ok).expect("reads");
        assert!(ledger.iter().any(|x| x.contains("(7 行目)")), "{ledger:?}");
    }

    /// A two-line (setext) heading takes two of the file's lines. The lines
    /// named after it are still the file's, in the ledger and in errors
    #[test]
    fn lines_after_a_setext_heading_are_the_files_lines() {
        let src = "Heading\n-------\n\n  字下げの段落\n";
        let (_, ledger) = super::parse_full(src).expect("reads");
        assert_eq!(ledger, vec!["字下げの段落(literal)(4 行目)".to_string()]);
        let bad = "Title\n=====\n\nSection\n-------\n\n|===\n|a |b\n";
        let e = super::parse_full(bad).expect_err("the table is open");
        assert!(e.starts_with("7 行目"), "{e}");
    }

    /// The documents of one file share one ledger. The same kind is listed
    /// once, with the first line and the count for the whole file
    #[test]
    fn one_kind_is_listed_once_per_file() {
        let src = "= 一枚目\n\n  字下げの段落\n\n= 二枚目\n\n  字下げの段落\n\n  もう1つ\n";
        let (docs, ledger) = super::parse_many_full(src).expect("reads");
        assert_eq!(docs.len(), 2);
        assert_eq!(ledger, vec!["字下げの段落(literal) × 3(3 行目ほか)".to_string()]);
    }
}

/// AsciiDoc nested 100,000 deep. The reader holds its place in a loop and its
/// blocks are flat, so none of these forms recurses; the tests keep it so.
/// Each parse runs on a thread with an ordinary 8 MiB stack, and the result is
/// written back and dropped there too.
#[cfg(test)]
mod deep_nesting {
    use super::*;

    const N: usize = 100_000;

    fn on_8mb<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        std::thread::Builder::new().stack_size(8 << 20).spawn(f).unwrap().join().unwrap()
    }

    /// Reads the text, writes it back, and drops everything. Whether the text
    /// is read or refused does not matter here; it must come back.
    fn through(src: String) -> Result<usize, String> {
        on_8mb(move || {
            let started = std::time::Instant::now();
            let r = parse_full(&src).map(|(d, _)| {
                let n = d.blocks.len();
                let _ = write(&d);
                n
            });
            // The time grows with the number of lines: 1 to 6 seconds in a debug build here, and
            // over 20 on the machines of GitHub. A reader whose time grows with the square of
            // them would need far more than two minutes
            assert!(started.elapsed().as_secs() < 120, "{:?}", started.elapsed());
            r
        })
    }

    #[test]
    fn delimited_blocks_in_blocks() {
        // different marks nest in AsciiDoc; the same mark closes the block
        let marks = ["====", "****", "____", "--", "....", "----"];
        let src: String = (0..N).map(|k| format!("{}\n", marks[k % marks.len()])).collect();
        let _ = through(src);
        // marks that grow by one each line, so that each one is a new block
        let src: String = (0..2_000).map(|k| format!("{}\n", "=".repeat(4 + k))).collect();
        let _ = through(src);
        let src: String = (0..N).map(|k| format!("[quote]\n{}\ntext\n", marks[k % 3])).collect();
        let _ = through(src);
    }

    #[test]
    fn lists_nested_by_marker_depth() {
        for mark in ["*", ".", "-"] {
            let src: String = (0..N).map(|k| format!("{} x\n", mark.repeat(1 + k % 40))).collect();
            assert!(through(src).is_ok());
            // deeper than the 40 marks that make a list item: it is text
            assert!(through(format!("{} x\n", mark.repeat(N))).is_ok());
            // marks that go deeper one by one
            let src: String = (1..=300).map(|k| format!("{} x\n", mark.repeat(k))).collect();
            assert!(through(src).is_ok());
        }
        let src: String = (0..N).map(|k| format!("{}. x\n", k)).collect();
        assert!(through(src).is_ok());
    }

    #[test]
    fn list_continuations() {
        let src: String = (0..N / 2).map(|_| "* x\n+\n--\ny\n--\n".to_string()).collect();
        assert!(through(src).is_ok());
        let src: String = (0..N).map(|_| "* x\n+\n".to_string()).collect();
        assert!(through(src).is_ok());
        let src: String = (0..N / 2).map(|k| format!("{} x\n+\n", "*".repeat(1 + k % 40))).collect();
        assert!(through(src).is_ok());
        let src: String = (0..N).map(|_| "term::\n  desc\n".to_string()).collect();
        assert!(through(src).is_ok());
    }

    #[test]
    fn tables_inside_cells() {
        // a table in an `a|` cell uses `!===`; a table in that one cannot use another mark
        let open = "|===\na|\n";
        let src = format!("{}x\n{}", open.repeat(N / 2), "|===\n".repeat(N / 2));
        let _ = through(src);
        let src = format!("{}x\n{}", "|===\na|\n!===\na!\n".repeat(N / 4), "!===\n|===\n".repeat(N / 4));
        let _ = through(src);
        let src = format!("|===\n{}|===\n", "a|".repeat(N));
        let _ = through(src);
        let src = format!("|===\n{}\n|===\n", "|x ".repeat(N));
        let _ = through(src);
    }

    #[test]
    fn inline_forms() {
        let forms: Vec<String> = vec![
            format!("{}x{}", "*_".repeat(N / 2), "_*".repeat(N / 2)),
            format!("{}x{}", "**".repeat(N / 2), "**".repeat(N / 2)),
            format!("{}x{}", "[.role]#".repeat(N / 8), "#".repeat(N / 8)),
            format!("{}x{}", "footnote:[".repeat(N / 10), "]".repeat(N / 10)),
            "footnote:[".repeat(N / 10),
            format!("{}x{}", "link:u[".repeat(N / 7), "]".repeat(N / 7)),
            format!("{}x{}", "pass:[".repeat(N / 6), "]".repeat(N / 6)),
            format!("{}x{}", "+++".repeat(N / 3), "+++".repeat(N / 3)),
            format!("{}x{}", "`\"".repeat(N / 2), "\"`".repeat(N / 2)),
            format!("{}x{}", "<<".repeat(N / 2), ">>".repeat(N / 2)),
            format!("{}x{}", "{a".repeat(N / 2), "}".repeat(N / 2)),
            format!("{}x{}", "image:a[".repeat(N / 8), "]".repeat(N / 8)),
            "\\*".repeat(N),
            "^a^~b~".repeat(N / 6),
        ];
        for f in forms {
            // Only the reading is run here. Writing a paragraph of 100,000 marks back
            // takes minutes (`inline::settle` compares the line with its reading, which
            // costs the square of the length); that is a time limit, not a nesting one.
            let ok = on_8mb(move || {
                let started = std::time::Instant::now();
                let r = parse_full(&f).is_ok();
                assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
                r
            });
            let _ = ok;
        }
    }

    #[test]
    fn attribute_references_nest_no_deeper_than_one_pass() {
        // an attribute whose value names itself
        let src = ":a: {a}{a}\n:b: {a}\n\n{b} {a}\n".to_string();
        assert!(through(src).is_ok());
        let src: String = (0..N / 4).map(|k| format!(":a{}: {{a{}}}\n", k, k + 1)).collect::<String>() + "\n{a0}\n";
        assert!(through(src).is_ok());
    }
}

#[cfg(test)]
mod heading_six {
    use super::*;

    fn heading_of_text(doc: &Document) -> Option<ParaStyle> {
        doc.blocks.iter().find_map(|b| match b {
            Block::Para(p) if p.runs.iter().any(|r| r.text.contains("小見出し")) => Some(p.style),
            _ => None,
        })
    }

    /// A heading 6 (from Markdown `######` or a docx Heading 6) is written as
    /// `======`, the last AsciiDoc section level, and opens again as a heading
    #[test]
    fn a_heading_6_is_written_at_level_5_and_reads_back_as_a_heading() {
        let mut doc = parse("====== 小見出し\n").expect("not read");
        for b in &mut doc.blocks {
            if let Block::Para(p) = b {
                if p.runs.iter().any(|r| r.text.contains("小見出し")) {
                    p.style = ParaStyle::Heading(6);
                }
            }
        }
        assert_eq!(heading_of_text(&doc), Some(ParaStyle::Heading(6)));
        let text = write(&doc);
        assert!(text.contains("====== 小見出し"), "{text}");
        assert!(!text.contains("======="), "{text}");
        let back = parse(&text).expect("not read back");
        assert_eq!(heading_of_text(&back), Some(ParaStyle::Heading(5)));
    }
}
