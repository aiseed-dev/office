//! **Line by line source keeping** ([`crate::keep`]): a changed segment that is not a table or a
//! list (a code block, a note, a quote, a paragraph next to a block) is written with every
//! line that was not changed as it was read.
//!
//! The source text of the segment and the text of the generator are cut into lines. The lines
//! that have text are matched with a longest common subsequence. A matched line is written as
//! it was read, and the blank lines between two matched lines are the blank lines of the
//! source. A stretch of lines that is not matched (a *hunk*) is written by the generator, with
//! the line breaks of the stretch of the source that it replaces. Inside a delimited block
//! (`----`, a fence) every line is text, blank lines included, and the generator's lines are used.
//!
//! The result must read the same as the new blocks (or as the generator's text); otherwise the
//! caller writes the generator's text.

use crate::doc::Block;
use crate::keep::{line_starts, SourceKeep};
use crate::keep_fine::Dialect;
use std::hash::{Hash, Hasher};

/// A text cut into the lines that have text, and the blank lines before each of them
struct Lines {
    /// The text of each line, without its line end
    text: Vec<String>,
    /// The blank lines before each line (line ends included)
    gap: Vec<String>,
    /// The blank lines after the last line
    tail: String,
}

fn cut(src: &str) -> Lines {
    let ls = line_starts(src);
    let (mut text, mut gap, mut cur) = (Vec::new(), Vec::new(), String::new());
    for w in ls.windows(2) {
        let t = src[w[0]..w[1]].trim_end_matches(['\n', '\r']);
        if t.trim().is_empty() {
            cur.push_str(t);
            cur.push('\n');
        } else {
            text.push(t.to_string());
            gap.push(std::mem::take(&mut cur));
        }
    }
    Lines { text, gap, tail: cur }
}

fn key(line: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    line.trim_end().hash(&mut h);
    h.finish()
}

/// The text of a line that opens or closes a block in which every line is text
fn fence(line: &str, d: Dialect) -> Option<String> {
    let t = line.trim();
    match d {
        Dialect::Md => (t.starts_with("```") || t.starts_with("~~~")).then(|| t[..3].to_string()),
        Dialect::Adoc => {
            if t.starts_with("```") {
                return Some("```".to_string());
            }
            if t == "--" {
                return Some(t.to_string());
            }
            let c = t.chars().next()?;
            (t.len() >= 4 && matches!(c, '-' | '.' | '=' | '*' | '+' | '/') && t.chars().all(|x| x == c)).then(|| t.to_string())
        }
    }
}

/// For each line: it is inside a block of text lines, or it opens or closes one
fn fenced(lines: &[String], d: Dialect) -> Vec<bool> {
    let mut open: Option<String> = None;
    lines
        .iter()
        .map(|l| match (&open, fence(l, d)) {
            (Some(o), Some(f)) if *o == f || (d == Dialect::Md && f.starts_with(&o[..1])) => {
                open = None;
                true
            }
            (Some(_), _) => true,
            (None, Some(f)) => {
                open = Some(f);
                true
            }
            (None, None) => false,
        })
        .collect()
}

/// For each new key, the index of the old key it equals
fn lcs(old: &[u64], new: &[u64]) -> Vec<Option<usize>> {
    let (n, m) = (old.len(), new.len());
    let mut out = vec![None; m];
    let mut pre = 0;
    while pre < n.min(m) && old[pre] == new[pre] {
        out[pre] = Some(pre);
        pre += 1;
    }
    let mut suf = 0;
    while suf < n.min(m) - pre && old[n - 1 - suf] == new[m - 1 - suf] {
        out[m - 1 - suf] = Some(n - 1 - suf);
        suf += 1;
    }
    let (a, b) = (&old[pre..n - suf], &new[pre..m - suf]);
    if a.is_empty() || b.is_empty() || a.len().saturating_mul(b.len()) > 16_000_000 {
        return out;
    }
    let (la, lb) = (a.len(), b.len());
    let w = lb + 1;
    let mut t = vec![0u32; (la + 1) * w];
    for i in (0..la).rev() {
        for j in (0..lb).rev() {
            t[i * w + j] = if a[i] == b[j] { t[(i + 1) * w + j + 1] + 1 } else { t[(i + 1) * w + j].max(t[i * w + j + 1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < la && j < lb {
        if a[i] == b[j] {
            out[pre + j] = Some(pre + i);
            i += 1;
            j += 1;
        } else if t[(i + 1) * w + j] >= t[i * w + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// The text of the lines of a Markdown quote without their `> `, or none when a line is not one
fn unquote(s: &str) -> Option<String> {
    let mut out = String::new();
    for l in s.lines() {
        let t = l.strip_prefix('>')?;
        let t = t.strip_prefix(' ').unwrap_or(t);
        if t.starts_with('>') {
            return None;
        }
        out.push_str(t);
        out.push('\n');
    }
    Some(out)
}

/// The lines of `s` as lines of a Markdown quote
fn requote(s: &str) -> String {
    s.lines().map(|l| if l.is_empty() { ">\n".to_string() } else { format!("> {l}\n") }).collect()
}

/// A changed stretch with the line breaks of the stretch it replaces
fn rebreak(old: &str, new: &str, mode: u8) -> String {
    let (o, n) = (old.trim_end(), new.trim_end());
    let r = if mode >= 2 { crate::keep_reflow::reflow(o, n, mode == 3) } else { None };
    r.unwrap_or_else(|| crate::keep_reflow::restyle(o, n))
}

/// The text of a fenced code block written as indented code (what the source of `old` does), or
/// none when `old` is not indented code or `new` is not one fenced block
fn indented_form(old: &str, new: &str) -> Option<String> {
    let indented = |l: &str| l.starts_with("    ") || l.starts_with('\t');
    if !old.lines().filter(|l| !l.trim().is_empty()).all(indented) || old.trim().is_empty() {
        return None;
    }
    let lines: Vec<&str> = new.trim_end().lines().collect();
    if lines.len() < 2 || lines[0] != "```" || lines[lines.len() - 1] != "```" || lines[1..lines.len() - 1].iter().any(|l| l.starts_with("```")) {
        return None;
    }
    Some(lines[1..lines.len() - 1].iter().map(|l| if l.is_empty() { "\n".to_string() } else { format!("    {l}\n") }).collect())
}

/// The lines `a..b` of `l` as one text, the blank lines between them kept
fn slice(l: &Lines, a: usize, b: usize) -> String {
    let mut s = String::new();
    for i in a..b {
        if i > a {
            s.push_str(&l.gap[i]);
        }
        s.push_str(&l.text[i]);
        s.push('\n');
    }
    s
}

impl SourceKeep {
    /// The text of the segment `k` with the lines that have not changed as they were read.
    /// `new` are the model blocks of the new text and `g1` the text the generator wrote for them.
    pub fn merge_lines(&self, k: usize, new: &[Block], g1: &str, verify: &mut dyn FnMut(&str, &str, &[Block]) -> bool) -> Option<String> {
        if !self.segs.get(k)?.defs.is_empty() {
            return None;
        }
        // The changed stretches take the line breaks of the source (with the marks of the
        // source, without them, or the way the source breaks its lines only), or the
        // generator's breaks
        (0..4).rev().find_map(|mode| self.lines_with(k, new, g1, verify, mode))
    }

    fn lines_with(&self, k: usize, new: &[Block], g1: &str, verify: &mut dyn FnMut(&str, &str, &[Block]) -> bool, mode: u8) -> Option<String> {
        let d = self.dialect?;
        let old_text = self.segs[k].text.replace("\r\n", "\n");
        let g_flat = g1.replace("\r\n", "\n");
        let (o, n) = match d {
            Dialect::Md => match indented_form(&old_text, &g_flat) {
                Some(t) => (cut(&old_text), cut(&t)),
                None => (cut(&old_text), cut(&g_flat)),
            },
            Dialect::Adoc => (cut(&old_text), cut(&g_flat)),
        };
        if o.text.is_empty() || n.text.is_empty() {
            return None;
        }
        let ok: Vec<u64> = o.text.iter().map(|l| key(l)).collect();
        let nk: Vec<u64> = n.text.iter().map(|l| key(l)).collect();
        let m = lcs(&ok, &nk);
        let mut old_hit = vec![false; o.text.len()];
        m.iter().flatten().for_each(|i| old_hit[*i] = true);
        let fenced = fenced(&n.text, d);
        let (nn, no) = (n.text.len(), o.text.len());
        let mut out = String::new();
        // The blank lines before the first line are those of the source
        out.push_str(&o.gap[0]);
        let mut j = 0;
        while j < nn {
            if let Some(i) = m[j] {
                out.push_str(&o.text[i]);
                out.push('\n');
                j += 1;
            } else {
                // A hunk: the new lines j..e, and the lines of the source between the same
                // matched lines
                let mut e = j;
                while e < nn && m[e].is_none() {
                    e += 1;
                }
                let oa = if j == 0 { 0 } else { m[j - 1].map_or(0, |i| i + 1) };
                let ob = if e == nn { no } else { m[e].unwrap_or(no) };
                let text = slice(&n, j, e);
                let mut t = text.clone();
                if mode > 0 && oa < ob && !(j..e).any(|x| fenced[x]) {
                    let old_hunk = slice(&o, oa, ob);
                    let quoted = d == Dialect::Md && old_hunk.starts_with('>') && text.starts_with('>');
                    let r = if quoted {
                        match (unquote(&old_hunk), unquote(&text)) {
                            (Some(a), Some(b)) => Some(requote(&rebreak(&a, &b, mode))),
                            _ => None,
                        }
                    } else {
                        Some(rebreak(&old_hunk, &text, mode))
                    };
                    if let Some(r) = r {
                        t = format!("{}\n", r.trim_end());
                    }
                }
                out.push_str(&t);
                j = e;
            }
            if j < nn {
                // The blank lines between this line and the next one
                let prev = j - 1;
                let g = if fenced[prev] && fenced[j] {
                    // Blank lines in a block are text
                    n.gap[j].clone()
                } else {
                    match (m[prev], m[j]) {
                        (Some(a), Some(b)) if b == a + 1 => o.gap[b].clone(),
                        // A hunk starts: the blank lines that the source has before the stretch it replaces
                        (Some(a), None) if a + 1 < no && !old_hit[a + 1] => o.gap[a + 1].clone(),
                        // A hunk ends: the blank lines that the source has before the line after it
                        (None, Some(b)) if b > 0 && !old_hit[b - 1] => o.gap[b].clone(),
                        _ => n.gap[j].clone(),
                    }
                };
                out.push_str(&g);
            }
        }
        // The blank lines after the last line are those of the source
        out.push_str(&o.tail);
        if !old_text.ends_with('\n') && o.tail.is_empty() && m[nn - 1] == Some(no - 1) {
            out.pop();
        }
        let out = if self.crlf { out.replace('\n', "\r\n") } else { out };
        let flat = out.replace("\r\n", "\n");
        if !verify(&format!("{}\n", flat.trim_end_matches('\n')), g1, new) {
            return None;
        }
        Some(out)
    }
}
