//! **Line breaks of a changed paragraph** ([`crate::keep`]): a paragraph that is written again
//! after an edit keeps the line breaks of the source it was read from.
//!
//! The generator writes one sentence on each line (AsciiDoc) or one line for the paragraph
//! (Markdown). A paragraph that a person wrote on one line, or broke at commas, would change on
//! every line after one typed character. The old source and the generated text are compared
//! by their characters, without the white space between them, and the white space of the old
//! source is used again between the characters that both texts have. Where the text is new,
//! the generator's breaks are used when the paragraph is written one sentence per line, and
//! the seam of the reader (a space between Latin words, none between Japanese characters)
//! when it is not.

/// A text cut into its characters (white space left out) and the white space before each one
struct Gapped {
    chars: Vec<char>,
    gaps: Vec<String>,
}

fn is_gap(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

fn gapped(s: &str) -> Gapped {
    let s = s.replace("\r\n", "\n").replace('\r', "\n");
    let (mut chars, mut gaps) = (Vec::new(), Vec::new());
    let mut gap = String::new();
    for c in s.chars() {
        if is_gap(c) {
            gap.push(c);
        } else {
            chars.push(c);
            gaps.push(std::mem::take(&mut gap));
        }
    }
    Gapped { chars, gaps }
}

/// How the old source breaks its lines
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breaks {
    /// No line break inside the paragraph
    None,
    /// Every line break follows the end of a sentence
    Sentence,
    /// Breaks at other places
    Other,
}

fn is_end(c: char) -> bool {
    matches!(c, '。' | '！' | '？' | '!' | '?' | '.')
}

fn breaks_of(g: &Gapped) -> Breaks {
    let at: Vec<usize> = (1..g.chars.len()).filter(|&i| g.gaps[i].contains('\n')).collect();
    if at.is_empty() {
        Breaks::None
    } else if at.iter().all(|&i| is_end(g.chars[i - 1])) {
        Breaks::Sentence
    } else {
        Breaks::Other
    }
}

/// The white space the generator put before `chars[j]`, as it is written in a paragraph that
/// breaks its lines the way `style` says
fn adapt(n: &Gapped, j: usize, style: Breaks) -> String {
    let gap = &n.gaps[j];
    if j == 0 || !gap.contains('\n') || style == Breaks::Sentence {
        return gap.clone();
    }
    // A line break that means something (`+` at the end of a line, two spaces, a backslash)
    let prev = n.chars[j - 1];
    if gap.trim_end_matches('\n').ends_with(' ') || prev == '\\' || (prev == '+' && n.gaps[j - 1].contains(' ')) {
        return gap.clone();
    }
    crate::adoc::seam(&prev.to_string(), &n.chars[j].to_string()).to_string()
}

/// For each character of `g`, the index of the character of `o` it is matched with
fn align(o: &[char], g: &[char]) -> Option<Vec<Option<usize>>> {
    let (no, ng) = (o.len(), g.len());
    let mut out = vec![None; ng];
    let mut pre = 0;
    while pre < no.min(ng) && o[pre] == g[pre] {
        out[pre] = Some(pre);
        pre += 1;
    }
    let mut suf = 0;
    while suf < no.min(ng) - pre && o[no - 1 - suf] == g[ng - 1 - suf] {
        out[ng - 1 - suf] = Some(no - 1 - suf);
        suf += 1;
    }
    let (a, b) = (&o[pre..no - suf], &g[pre..ng - suf]);
    if !a.is_empty() && !b.is_empty() {
        if a.len().saturating_mul(b.len()) > 4_000_000 {
            return None;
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
    }
    // A text that is mostly new has nothing to keep its breaks from
    let same = out.iter().flatten().count();
    (same * 2 >= ng.min(no)).then_some(out)
}

fn join(n: &Gapped, gaps: &[String], extra: &[Vec<(String, char)>], skip: &[bool]) -> String {
    let mut s = String::new();
    for j in 0..=n.chars.len() {
        for (g, c) in &extra[j] {
            s.push_str(g);
            s.push(*c);
        }
        if j < n.chars.len() && !skip[j] {
            s.push_str(&gaps[j]);
            s.push(n.chars[j]);
        }
    }
    s
}

/// Marks of inline formatting. The generator writes `*bold*` where a person may have written
/// `**bold**`: the mark that the new text does not have is kept, and the check after tells
/// whether the text still reads the same
fn is_mark(c: char) -> bool {
    matches!(c, '*' | '_' | '`' | '#')
}

/// The new text with the white space of the old text where both have the same characters.
/// Both are one paragraph (or one list item); the result has `\n` line ends and no end.
///
/// With `marks`, a stretch where the two texts differ only in marks of inline formatting (the
/// generator writes `*bold*` where a person wrote `**bold**`, and a backslash before a mark
/// that a person left bare) is taken from the old text. The check after tells whether the text
/// still reads the same.
pub fn reflow(old: &str, new: &str, marks: bool) -> Option<String> {
    let (o, n) = (gapped(old), gapped(new));
    if o.chars.is_empty() || n.chars.is_empty() {
        return None;
    }
    let a = align(&o.chars, &n.chars)?;
    let style = breaks_of(&o);
    let mut gaps: Vec<String> = (0..n.chars.len()).map(|j| adapt(&n, j, style)).collect();
    gaps[0] = n.gaps[0].clone();
    let set = |gaps: &mut Vec<String>, j: usize, g: &str| {
        if j > 0 && !g.is_empty() {
            gaps[j] = g.to_string();
        }
    };
    let mut extra: Vec<Vec<(String, char)>> = vec![Vec::new(); n.chars.len() + 1];
    let mut skip = vec![false; n.chars.len()];
    let pairs: Vec<(usize, usize)> = a.iter().enumerate().filter_map(|(j, i)| i.map(|i| (j, i))).collect();
    let mut prev: Option<(usize, usize)> = None;
    for next in pairs.iter().copied().map(Some).chain(std::iter::once(None)) {
        let (j0, i0) = prev.map_or((0, 0), |p| (p.0 + 1, p.1 + 1));
        let (j1, i1) = next.unwrap_or((n.chars.len(), o.chars.len()));
        let (ni, nd) = (j1 - j0, i1 - i0);
        let first = (i0 < o.chars.len() && prev.is_some()).then(|| o.gaps[i0].as_str());
        let last = next.map(|(_, i)| o.gaps[i].as_str());
        // Text of a macro that the generator writes in a shorter form (`link:target[text]` for
        // `target`): old text that is only `link:`, or stands in brackets, is taken from the old
        let macro_only = marks && ni == 0 && nd > 0 && {
            let t: String = o.chars[i0..i1].iter().collect();
            t == "link:" || (t.starts_with('[') && t.ends_with(']')) || (i0 > 0 && i1 < o.chars.len() && o.chars[i0 - 1] == '[' && o.chars[i1] == ']')
        };
        let mark_only = marks
            && (ni > 0 || nd > 0)
            && (macro_only || n.chars[j0..j1].iter().all(|c| is_mark(*c) || *c == '\\') && o.chars[i0..i1].iter().all(|c| is_mark(*c)));
        if mark_only {
            (j0..j1).for_each(|j| skip[j] = true);
            extra[j1] = (i0..i1).map(|i| (o.gaps[i].clone(), o.chars[i])).collect();
            if let Some((j, i)) = next {
                // What stands after the marks is next to them as it was in the old text
                gaps[j] = o.gaps[i].clone();
                if nd > 0 && j > 0 {
                    // The first of the marks is as far from the text before it as it was
                    extra[j1][0].0 = first.unwrap_or("").to_string();
                }
            }
        } else if ni == 0 && nd == 0 {
            if let Some((j, i)) = next {
                if j > 0 {
                    gaps[j] = o.gaps[i].clone();
                }
            }
        } else if ni == 0 {
            // Old text was taken out: one of the two white spaces around it stays
            if let (Some((j, _)), Some(f), Some(l)) = (next, first, last) {
                set(&mut gaps, j, if f.contains('\n') { f } else { l });
            }
        } else if nd == 0 {
            // New text between two characters that were next to each other
            if let (Some((j, i)), true) = (next, prev.is_some()) {
                let og = o.gaps[i].as_str();
                let (nb, na) = (!n.gaps[j0].is_empty(), !n.gaps[j].is_empty());
                let after = match (nb, na) {
                    (false, true) => true,
                    (true, false) => false,
                    _ => !o.chars[i - 1].is_ascii_punctuation() && !"、。，．！？）」』".contains(o.chars[i - 1]),
                };
                set(&mut gaps, if after { j } else { j0 }, og);
            }
        } else {
            // Replaced text: the white space before and after the old text goes with the new
            if let Some(f) = first {
                set(&mut gaps, j0, f);
            }
            if let (Some((j, _)), Some(l)) = (next, last) {
                set(&mut gaps, j, l);
            }
        }
        prev = next;
    }
    Some(join(&n, &gaps, &extra, &skip))
}

/// The new text with its line breaks changed to the style of the old text only
pub fn restyle(old: &str, new: &str) -> String {
    let (o, n) = (gapped(old), gapped(new));
    let style = breaks_of(&o);
    if n.chars.is_empty() {
        return new.to_string();
    }
    let mut gaps: Vec<String> = (0..n.chars.len()).map(|j| adapt(&n, j, style)).collect();
    gaps[0] = n.gaps[0].clone();
    join(&n, &gaps, &vec![Vec::new(); n.chars.len() + 1], &vec![false; n.chars.len()])
}

/// The text up to its trailing white space, and the trailing white space
fn split_end(s: &str) -> (&str, &str) {
    let body = s.trim_end_matches(['\n', '\r', ' ', '\t']);
    (body, &s[body.len()..])
}

/// A list item (or a paragraph) written again after an edit: its text with the breaks of
/// `old`, and the end of `new`. Returns the text of `new` when nothing is left to change.
pub fn reflow_unit(old: &str, new: &str, drop: bool, verify: &mut dyn FnMut(&str) -> bool) -> Option<String> {
    let (ob, ot) = split_end(old);
    let (nb, nt) = split_end(new);
    // The unit ends the way the old one did: the generator puts a blank line before the next
    // item where the source has none
    let nt = if ot.is_empty() { nt } else { ot };
    let crlf = new.contains("\r\n");
    let nb_flat = nb.replace("\r\n", "\n");
    for cand in [reflow(ob, &nb_flat, drop), Some(restyle(ob, &nb_flat))].into_iter().flatten() {
        if cand == nb_flat {
            continue;
        }
        if verify(&cand) {
            let cand = if crlf { cand.replace('\n', "\r\n") } else { cand };
            let nt = if crlf { nt.replace("\r\n", "\n").replace('\n', "\r\n") } else { nt.to_string() };
            return Some(format!("{cand}{nt}"));
        }
    }
    None
}

/// The text is one plain paragraph that shows how its source breaks lines: it has a line break
/// inside it, or more than one sentence
pub fn shows_breaks(src: &str) -> bool {
    let body = src.trim_end();
    if !body.chars().next().is_some_and(|c| c.is_alphabetic()) {
        return false;
    }
    let g = gapped(body);
    let broken = g.gaps.iter().skip(1).any(|x| x.contains('\n'));
    let sentences = (1..g.chars.len()).filter(|&i| is_end(g.chars[i - 1]) && !g.gaps[i].is_empty()).count();
    broken || sentences > 0
}

/// A new paragraph written with the line breaks of another paragraph of the document. None when
/// that changes nothing or the check fails.
pub fn like_paragraph(sample: &str, new: &str, verify: &mut dyn FnMut(&str) -> bool) -> Option<String> {
    let (nb, nt) = split_end(new);
    let nb_flat = nb.replace("\r\n", "\n");
    let cand = restyle(sample.trim_end(), &nb_flat);
    if cand == nb_flat || !verify(&cand) {
        return None;
    }
    Some(format!("{cand}{nt}"))
}

/// A unit written again with the white space and the marks of the old one, without any
/// other change of its line breaks
pub fn reflow_marks(old: &str, new: &str, drop: bool) -> Option<String> {
    let (ob, ot) = split_end(old);
    let (nb, nt) = split_end(new);
    let nt = if ot.is_empty() { nt } else { ot };
    let cand = reflow(ob, &nb.replace("\r\n", "\n"), drop)?;
    Some(format!("{cand}{nt}"))
}
