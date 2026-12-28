//! The macro recorder of the writer (View > Record macro).
//!
//! What a person does to the document is written as block operations of
//! `officework.app.doc`, so that the recording runs as it stands. The recorder does
//! not hook every command: at each step of Ctrl+Z (a checkpoint) and at the end it
//! compares the document with the one it last saw, and writes the difference as
//! `fill`, `delete_blocks`, `insert_blocks` and `replace_blocks` lines. A run of
//! typing is one step, so it is one `replace_blocks`.
//!
//! What blocks cannot say is not written. A change of the page, a header, a footer,
//! a shape, a note or a style becomes a comment line that says so. A change of the
//! look of the characters that AsciiDoc cannot write (colour, size, face, alignment,
//! spacing) is written as `format_blocks`, when it is the same through a whole block.

use crate::*;
use typeset::{blocks, Document};

/// What the recorder keeps while it records
pub(crate) struct Recording {
    /// The document as the recorder last saw it
    base: Document,
    /// The lines of `main()`
    pub(crate) lines: Vec<String>,
    /// While paused nothing is written, and what is done meanwhile is not seen
    pub(crate) paused: bool,
}

/// A Python string literal for `s`
pub(crate) fn py_str(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Per block: the stamp of the block's AsciiDoc
fn stamps(doc: &Document) -> Vec<String> {
    (0..doc.blocks.len())
        .map(|i| blocks::write_range(doc, i, i).map(|a| blocks::stamp(&a)).unwrap_or_default())
        .collect()
}

/// What of a document the blocks do not carry and the recorder can compare cheaply
fn outside_blocks(d: &Document) -> String {
    format!(
        "{:?}|{:?}|{:?}|{:?}|{}|{}|{}|{}|{}",
        d.page,
        d.sect_raw,
        d.page_color,
        d.watermark,
        d.shapes.len(),
        d.footnotes.len(),
        d.styles.len(),
        d.header.paragraphs.len() + d.footer.paragraphs.len(),
        d.ink.len()
    )
}

/// The hunks of the difference between two lists of stamps: `(old range, new range)`,
/// from the longest common run of blocks
fn hunks(old: &[String], new: &[String]) -> Vec<(std::ops::Range<usize>, std::ops::Range<usize>)> {
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (o, n) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
    let whole = |o: &[String], n: &[String]| vec![(head..head + o.len(), head..head + n.len())];
    if o.is_empty() && n.is_empty() {
        return Vec::new();
    }
    // The middle is compared cell by cell (longest common subsequence). A very large
    // middle is one hunk: it is right, only longer
    if o.len().saturating_mul(n.len()) > 4_000_000 || o.is_empty() || n.is_empty() {
        return whole(o, n);
    }
    let (r, c) = (o.len() + 1, n.len() + 1);
    let mut t = vec![0u32; r * c];
    for i in (0..o.len()).rev() {
        for j in (0..n.len()).rev() {
            t[i * c + j] = if o[i] == n[j] { t[(i + 1) * c + j + 1] + 1 } else { t[(i + 1) * c + j].max(t[i * c + j + 1]) };
        }
    }
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    let (mut open_i, mut nj) = (None::<usize>, None::<usize>);
    let close = |open_i: &mut Option<usize>, nj: &mut Option<usize>, i: usize, j: usize, out: &mut Vec<_>| {
        if open_i.is_some() || nj.is_some() {
            out.push((head + open_i.unwrap_or(i)..head + i, head + nj.unwrap_or(j)..head + j));
            *open_i = None;
            *nj = None;
        }
    };
    while i < o.len() || j < n.len() {
        if i < o.len() && j < n.len() && o[i] == n[j] {
            close(&mut open_i, &mut nj, i, j, &mut out);
            i += 1;
            j += 1;
        } else if j < n.len() && (i == o.len() || t[i * c + j + 1] >= t[(i + 1) * c + j]) {
            nj.get_or_insert(j);
            open_i.get_or_insert(i);
            j += 1;
        } else {
            open_i.get_or_insert(i);
            nj.get_or_insert(j);
            i += 1;
        }
    }
    close(&mut open_i, &mut nj, i, j, &mut out);
    out
}

/// The lines (the body of `main()`, with `d` attached) that turn `old` into `new`
pub(crate) fn diff_lines(old: &Document, new: &Document) -> Vec<String> {
    let mut lines = Vec::new();
    // Fill-in fields first: a field written as text would lose its place as a field
    let mut base = old.clone();
    let (a, b) = (old.sdt_values(), new.sdt_values());
    if a.len() == b.len() && a.iter().zip(&b).all(|(x, y)| x.0 == y.0) {
        let mut done: Vec<&str> = Vec::new();
        for (name, _) in &b {
            if done.contains(&name.as_str()) {
                continue;
            }
            done.push(name);
            let mine: Vec<&String> = b.iter().filter(|(n, _)| n == name).map(|(_, v)| v).collect();
            let was: Vec<&String> = a.iter().filter(|(n, _)| n == name).map(|(_, v)| v).collect();
            if mine != was && mine.iter().all(|v| *v == mine[0]) {
                lines.push(format!("d.fill({}, {})", py_str(name), py_str(mine[0])));
                base.set_sdt_text(name, mine[0]);
            }
        }
    }
    let (old_stamps, new_stamps) = (stamps(&base), stamps(new));
    let hs = hunks(&old_stamps, &new_stamps);
    // The look the blocks do not say (colour, size, face, alignment, spacing), for the final
    // numbers of the blocks: written after the hunks, which give the blocks their numbers
    let mut looks: Vec<(usize, Vec<(String, String)>)> = Vec::new();
    let unsaid = std::cell::Cell::new(false);
    {
        let mut note = |i: usize, was: Option<blocks::Look>, now: Option<blocks::Look>| {
            let (Some(now), was) = (now, was.unwrap_or_default()) else { return };
            if now.mixed.is_some() && now.mixed != was.mixed {
                unsaid.set(true);
            }
            let mut diff: Vec<(String, String)> = Vec::new();
            for (k, v) in &now.props {
                if was.props.iter().find(|(wk, _)| wk == k).map(|(_, wv)| wv) != Some(v) {
                    diff.push((k.to_string(), v.clone()));
                }
            }
            for (k, _) in &was.props {
                if !now.props.iter().any(|(nk, _)| nk == k) {
                    // The setting taken away: what the look is without it
                    let none = match *k {
                        "align" => "left",
                        "line_spacing" => "1",
                        "space_before" | "space_after" => "0",
                        _ => "",
                    };
                    diff.push((k.to_string(), none.to_string()));
                }
            }
            if !diff.is_empty() {
                looks.push((i, diff));
            }
        };
        // Blocks the hunks leave as they are
        let (mut o, mut n) = (0, 0);
        for (ho, hn) in hs.iter().chain(std::iter::once(&(old_stamps.len()..old_stamps.len(), new_stamps.len()..new_stamps.len()))) {
            while o < ho.start && n < hn.start {
                note(n, blocks::look_of(&base, o), blocks::look_of(new, n));
                o += 1;
                n += 1;
            }
            // The blocks a hunk puts in are made by the replay from AsciiDoc: they are the
            // same as the new ones except for what the AsciiDoc does not say
            if !hn.is_empty() {
                let made = blocks::write_range(new, hn.start, hn.end - 1).ok().and_then(|a| blocks::parse_fragment(&a).ok());
                if let Some(made) = made.filter(|m| m.len() == hn.len()) {
                    let mut fresh = Document::default();
                    fresh.blocks = made;
                    for (k, i) in hn.clone().enumerate() {
                        note(i, blocks::look_of(&fresh, k), blocks::look_of(new, i));
                    }
                } else {
                    unsaid.set(true);
                }
            }
            o = ho.end;
            n = hn.end;
        }
    }
    for (o, n) in hs {
        let adoc = |r: &std::ops::Range<usize>| blocks::write_range(new, r.start, r.end - 1).unwrap_or_default();
        lines.push(match (o.is_empty(), n.is_empty()) {
            (true, _) => format!("d.insert_blocks({}, {})", n.start, py_str(&adoc(&n))),
            (_, true) => format!("d.delete_blocks({}, {})", n.start, n.start + o.len() - 1),
            _ => format!("d.replace_blocks({}, {}, {})", n.start, n.start + o.len() - 1, py_str(&adoc(&n))),
        });
    }
    // Consecutive blocks with the same change of look are one line
    let mut k = 0;
    while k < looks.len() {
        let mut e = k;
        while e + 1 < looks.len() && looks[e + 1].0 == looks[e].0 + 1 && looks[e + 1].1 == looks[k].1 {
            e += 1;
        }
        let args: Vec<String> = looks[k]
            .1
            .iter()
            .map(|(name, v)| {
                let lit = match (name.as_str(), v.as_str()) {
                    ("color" | "size" | "font", "") => "None".to_string(),
                    ("size" | "line_spacing" | "space_before" | "space_after", n) => n.to_string(),
                    ("bold" | "italic" | "underline" | "strike", "true") => "True".to_string(),
                    ("bold" | "italic" | "underline" | "strike", _) => "False".to_string(),
                    (_, t) => py_str(t),
                };
                format!("{name}={lit}")
            })
            .collect();
        lines.push(format!("d.format_blocks({}, {}, {})", looks[k].0, looks[e].0, args.join(", ")));
        k = e + 1;
    }
    if unsaid.get() {
        lines.push(
            "# Not recorded: a look that is not the same through a whole block (a part of a paragraph in \
             another colour, size or face) cannot be written as blocks"
                .into(),
        );
    }
    if outside_blocks(old) != outside_blocks(new) {
        lines.push(
            "# Not recorded: a change of the page, a header, a footer, a shape, a note or a style \
             cannot be written as blocks"
                .into(),
        );
    }
    lines
}

/// The text of a macro file for a recording: the docstring, then `main()` that
/// attaches to the document the macro is run from
pub(crate) fn as_macro(lines: &[String], doc: Option<&std::path::Path>) -> String {
    let mut out = String::from("\"\"\"A recording of the operations on a document.\n");
    if let Some(p) = doc {
        out.push_str(&format!("\nDocument: {}\n", p.display()));
    }
    out.push_str("\"\"\"\n\nfrom officework.app import doc\n\n\ndef main():\n    d = doc.Doc.attach()\n");
    if lines.iter().all(|l| l.starts_with('#')) {
        out.push_str("    # No operation was recorded\n    pass\n");
    }
    for l in lines {
        out.push_str("    ");
        out.push_str(l);
        out.push('\n');
    }
    out
}

impl Writer {
    /// Starts recording from the document as it is (a recording before is dropped)
    pub(crate) fn rec_start(&mut self) {
        self.flush_target();
        self.rec = Some(Recording { base: self.doc.clone(), lines: Vec::new(), paused: false });
        self.status = ui::t!("recording_started_what_becomes").into();
    }

    /// Writes what changed since the recorder last looked. Called at each
    /// checkpoint (the document is as the step before left it) and at the end.
    /// A macro that runs while recording is not recorded
    pub(crate) fn rec_flush(&mut self) {
        if self.macro_batch.is_some() || self.rec.as_ref().is_none_or(|r| r.paused) {
            return;
        }
        self.flush_target();
        let Some(rec) = self.rec.as_mut() else { return };
        let lines = diff_lines(&rec.base, &self.doc);
        if !lines.is_empty() {
            rec.base = self.doc.clone();
            rec.lines.extend(lines);
        } else {
            // The look of what the blocks do not say is not a difference; keep the
            // newest copy so that the next difference is only the next step
            rec.base = self.doc.clone();
        }
    }

    /// What a macro or a socket request did while recording is not part of it
    pub(crate) fn rec_resync(&mut self) {
        let doc = self.doc.clone();
        if let Some(r) = self.rec.as_mut() {
            if !r.paused {
                r.base = doc;
            }
        }
    }

    /// View > Pause recording / Resume recording
    pub(crate) fn rec_pause_toggle(&mut self) {
        if self.rec.is_none() {
            return;
        }
        self.rec_flush();
        let doc = self.doc.clone();
        let Some(r) = self.rec.as_mut() else { return };
        r.paused = !r.paused;
        if !r.paused {
            // What was done while it was paused is not part of the recording
            r.base = doc;
        }
        self.status = if r.paused { ui::t!("macro_view_pause") } else { ui::t!("macro_view_resume") }.into();
    }

    /// Stops recording and returns the text of the macro. None when it was not recording
    pub(crate) fn rec_stop(&mut self) -> Option<String> {
        self.rec_flush();
        let r = self.rec.take()?;
        Some(as_macro(&r.lines, self.path.as_deref()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(x: &str) -> Vec<String> {
        x.chars().map(|c| c.to_string()).collect()
    }

    /// The hunks of a difference are where the blocks differ, in the numbers of the
    /// document as the earlier hunks left it
    #[test]
    fn the_hunks_are_the_places_where_the_blocks_differ() {
        assert_eq!(
            hunks(&s("abcde"), &s("aXcef")),
            vec![(1..2, 1..2), (3..4, 3..3), (5..5, 4..5)]
        );
        assert!(hunks(&s("abc"), &s("abc")).is_empty());
        assert_eq!(hunks(&s(""), &s("ab")), vec![(0..0, 0..2)]);
        assert_eq!(hunks(&s("ab"), &s("")), vec![(0..2, 0..0)]);
    }

    #[test]
    fn a_python_string_keeps_what_it_says() {
        assert_eq!(py_str("a\"b\\c\n日本"), "\"a\\\"b\\\\c\\n日本\"");
    }
}
