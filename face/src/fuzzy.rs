//! **Matching like a web search** for the folder search (the dialog "Search a folder").
//!
//! The query is split into words:
//! - words separated by spaces (half or full width): a file must contain all of them, anywhere;
//! - `"…"`: an exact phrase;
//! - `-word`: a file that contains the word is left out.
//!
//! Differences that people do not mean are ignored: full and half width, upper and lower case
//! (unless the case option is on), hiragana and katakana, and the variants of the long vowel
//! mark and the hyphen. The positions are mapped back to the original text, so that the
//! caller can show and highlight the right characters.
//!
//! When a word has no match in a file, a line that holds the word with okurigana put in or left
//! out ("見積書" and "見積り書", "申込書" and "申し込み書") is accepted as a near match. The
//! replace in all files never uses this module: it stays exact.

use crate::search::Hit;
use std::ops::Range;
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

/// How the words are matched.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Opt {
    /// Upper and lower case are different
    pub case: bool,
    /// The fuzzy search: width, kana and hyphen differences are ignored and near matches count.
    /// Off is the exact search (the characters as they are, apart from the case option).
    pub smart: bool,
}

/// A text after normalizing, with where each character came from in the original text.
pub struct Norm {
    pub ch: Vec<char>,
    /// The byte where the original character starts / ends
    pub from: Vec<usize>,
    pub to: Vec<usize>,
}

fn fold(c: char, o: Opt) -> char {
    let c = if o.case { c } else { c.to_lowercase().next().unwrap_or(c) };
    if !o.smart {
        return c;
    }
    match c {
        // Katakana to hiragana (including the iteration marks)
        '\u{30A1}'..='\u{30F6}' | '\u{30FD}' | '\u{30FE}' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
        // Hyphens, dashes, the minus sign and the long vowel mark are one
        '-' | '\u{2010}'..='\u{2015}' | '\u{2212}' | '\u{FF0D}' | '\u{FF70}' | '\u{30FC}' => '\u{30FC}',
        c if c.is_whitespace() && c != '\n' => ' ',
        c => c,
    }
}

fn is_mark(c: char) -> bool {
    is_combining_mark(c) || c == '\u{FF9E}' || c == '\u{FF9F}'
}

/// NFKC (full and half width, circled digits, …), case, kana and hyphen folding.
pub fn normalize(text: &str, o: Opt) -> Norm {
    let mut n = Norm { ch: Vec::with_capacity(text.len() / 2), from: Vec::new(), to: Vec::new() };
    let mut it = text.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        let mut end = i + c.len_utf8();
        let mut cluster = String::new();
        cluster.push(c);
        // A base character and the marks after it are normalized together (ｶﾞ becomes ガ)
        while let Some(&(j, d)) = it.peek() {
            if !is_mark(d) {
                break;
            }
            cluster.push(d);
            end = j + d.len_utf8();
            it.next();
        }
        if o.smart {
            for k in cluster.nfkc() {
                n.ch.push(fold(k, o));
                n.from.push(i);
                n.to.push(end);
            }
        } else {
            for k in cluster.chars() {
                n.ch.push(fold(k, o));
                n.from.push(i);
                n.to.push(end);
            }
        }
    }
    n
}

/// One word of the query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    pub ch: Vec<char>,
    pub phrase: bool,
}

/// A query split into the words that must be there and the words that must not.
#[derive(Debug, Clone, Default)]
pub struct Parsed {
    pub words: Vec<Word>,
    pub not: Vec<Vec<char>>,
}

fn is_quote(c: char) -> bool {
    matches!(c, '"' | '\u{201C}' | '\u{201D}' | '\u{FF02}')
}

/// Splits the query (see the module). Words that normalize to nothing are dropped.
pub fn parse(q: &str, o: Opt) -> Parsed {
    let cs: Vec<char> = q.chars().collect();
    let mut p = Parsed::default();
    let mut i = 0;
    while i < cs.len() {
        if cs[i].is_whitespace() {
            i += 1;
            continue;
        }
        let mut neg = false;
        if (cs[i] == '-' || cs[i] == '\u{FF0D}') && cs.get(i + 1).is_some_and(|c| !c.is_whitespace()) {
            neg = true;
            i += 1;
        }
        let (text, phrase) = if is_quote(cs[i]) {
            let s = i + 1;
            let mut e = s;
            while e < cs.len() && !is_quote(cs[e]) {
                e += 1;
            }
            i = (e + 1).min(cs.len());
            (cs[s..e].iter().collect::<String>(), true)
        } else {
            let s = i;
            while i < cs.len() && !cs[i].is_whitespace() {
                i += 1;
            }
            (cs[s..i].iter().collect::<String>(), false)
        };
        let ch = normalize(text.trim(), o).ch;
        if ch.is_empty() {
            continue;
        }
        if neg {
            p.not.push(ch);
        } else {
            p.words.push(Word { ch, phrase });
        }
    }
    p
}

/// Where `needle` starts in `hay` (all places).
fn find_all(hay: &[char], needle: &[char]) -> Vec<usize> {
    let mut out = Vec::new();
    if needle.is_empty() || hay.len() < needle.len() {
        return out;
    }
    for i in 0..=hay.len() - needle.len() {
        if hay[i] == needle[0] && hay[i..i + needle.len()] == *needle {
            out.push(i);
        }
    }
    out
}

fn is_hira(c: char) -> bool {
    ('\u{3041}'..='\u{309F}').contains(&c)
}

/// A near match of a word in a line: the word without its hiragana (the okurigana), found in the
/// line with at most two hiragana between one character and the next. Returns the span.
fn near_in(line: &[char], w: &[char]) -> Option<(usize, usize)> {
    if w.len() < 3 {
        return None;
    }
    let sk: Vec<char> = w.iter().copied().filter(|c| !is_hira(*c)).collect();
    if sk.len() < 2 {
        return None;
    }
    'start: for s in 0..line.len() {
        if line[s] != sk[0] {
            continue;
        }
        let mut pos = s;
        for &want in &sk[1..] {
            let mut found = None;
            for g in 0..=2 {
                let j = pos + 1 + g;
                if j >= line.len() {
                    break;
                }
                if line[j] == want {
                    found = Some(j);
                    break;
                }
                if !is_hira(line[j]) {
                    break;
                }
            }
            match found {
                Some(j) => pos = j,
                None => continue 'start,
            }
        }
        return Some((s, pos + 1));
    }
    None
}

/// What the search of one body found.
pub struct Found {
    pub hits: Vec<Hit>,
    /// Some word matched only as a near match
    pub near: bool,
    /// 2: one line holds all the words, 1: one paragraph does, 0: neither
    pub together: u8,
}

/// The result for one body: `excluded` when a `-word` is in it.
pub struct Analysis {
    pub excluded: bool,
    pub found: Option<Found>,
}

pub fn search_body(body: &str, p: &Parsed, o: Opt, cap: usize) -> Analysis {
    let none = Analysis { excluded: false, found: None };
    if p.words.is_empty() {
        return none;
    }
    let n = normalize(body, o);
    for x in &p.not {
        if !find_all(&n.ch, x).is_empty() {
            return Analysis { excluded: true, found: None };
        }
    }
    // Lines of the normalized text (the same count as the lines of the original)
    let mut starts = vec![0usize];
    for (i, c) in n.ch.iter().enumerate() {
        if *c == '\n' {
            starts.push(i + 1);
        }
    }
    let line_of = |i: usize| starts.partition_point(|s| *s <= i) - 1;
    let line_end = |l: usize| starts.get(l + 1).map_or(n.ch.len(), |s| s - 1);
    // line -> (index in the normalized text where the first match starts, near)
    let mut by_line: std::collections::BTreeMap<usize, (usize, bool)> = Default::default();
    let mut lines_of_word: Vec<std::collections::BTreeSet<usize>> = Vec::new();
    let mut any_near = false;
    for w in &p.words {
        let mut lines = std::collections::BTreeSet::new();
        let at = find_all(&n.ch, &w.ch);
        if !at.is_empty() {
            for s in at {
                let l = line_of(s);
                lines.insert(l);
                let e = by_line.entry(l).or_insert((s, false));
                if !e.1 {
                    e.0 = e.0.min(s);
                } else {
                    *e = (s, false);
                }
            }
        } else if !w.phrase && o.smart {
            for l in 0..starts.len() {
                let (a, b) = (starts[l], line_end(l));
                if b <= a {
                    continue;
                }
                if let Some((s, _)) = near_in(&n.ch[a..b], &w.ch) {
                    lines.insert(l);
                    by_line.entry(l).or_insert((a + s, true));
                    any_near = true;
                }
            }
        }
        if lines.is_empty() {
            return none;
        }
        lines_of_word.push(lines);
    }
    let mut together = 0u8;
    let mut common = lines_of_word[0].clone();
    for l in &lines_of_word[1..] {
        common = common.intersection(l).copied().collect();
    }
    if !common.is_empty() {
        together = 2;
    } else if lines_of_word.len() > 1 {
        // A paragraph is the lines between blank lines
        let blank = |l: usize| n.ch[starts[l]..line_end(l)].iter().all(|c| *c == ' ');
        let mut para = vec![0usize; starts.len()];
        let mut id = 0;
        for l in 0..starts.len() {
            if blank(l) {
                id += 1;
            }
            para[l] = id;
        }
        let sets: Vec<std::collections::BTreeSet<usize>> =
            lines_of_word.iter().map(|ls| ls.iter().map(|l| para[*l]).collect()).collect();
        let mut c = sets[0].clone();
        for s in &sets[1..] {
            c = c.intersection(s).copied().collect();
        }
        if !c.is_empty() {
            together = 1;
        }
    }
    // The original lines, with the byte where each starts
    let mut orig: Vec<(usize, &str)> = Vec::new();
    let mut at = 0usize;
    for l in body.split('\n') {
        orig.push((at, l));
        at += l.len() + 1;
    }
    let mut hits = Vec::new();
    for (l, (s, near)) in by_line {
        if hits.len() >= cap {
            break;
        }
        let Some((ls, text)) = orig.get(l) else { continue };
        hits.push(Hit {
            line: l as u32 + 1,
            text: text.to_string(),
            at: n.from[s].max(*ls).min(*ls + text.len()),
            near,
        });
    }
    Analysis { excluded: false, found: Some(Found { hits, near: any_near, together }) }
}

/// Whether every word of the query is in the file name (the name ranks first).
pub fn name_has_all(name: &str, p: &Parsed, o: Opt) -> bool {
    if p.words.is_empty() {
        return false;
    }
    let n = normalize(name, o);
    p.words.iter().all(|w| !find_all(&n.ch, &w.ch).is_empty())
        && p.not.iter().all(|x| find_all(&n.ch, x).is_empty())
}

/// The byte ranges of `text` to show in bold: the places of the words, or the near matches of
/// the words that have no place.
pub fn highlights(text: &str, p: &Parsed, o: Opt) -> Vec<Range<usize>> {
    let n = normalize(text, o);
    let mut out: Vec<Range<usize>> = Vec::new();
    for w in &p.words {
        let at = find_all(&n.ch, &w.ch);
        let spans: Vec<(usize, usize)> = if at.is_empty() {
            if !o.smart {
                continue;
            }
            near_in(&n.ch, &w.ch).into_iter().collect()
        } else {
            at.into_iter().map(|s| (s, s + w.ch.len())).collect()
        };
        for (s, e) in spans {
            if e > s && e <= n.ch.len() {
                out.push(n.from[s]..n.to[e - 1]);
            }
        }
    }
    out.sort_by_key(|r| (r.start, r.end));
    let mut merged: Vec<Range<usize>> = Vec::new();
    for r in out {
        match merged.last_mut() {
            Some(l) if r.start <= l.end => l.end = l.end.max(r.end),
            _ => merged.push(r),
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMART: Opt = Opt { case: false, smart: true };
    const EXACT: Opt = Opt { case: false, smart: false };

    fn hit(body: &str, q: &str) -> bool {
        search_body(body, &parse(q, SMART), SMART, 99).found.is_some()
    }

    fn near(body: &str, q: &str) -> Option<bool> {
        search_body(body, &parse(q, SMART), SMART, 99).found.map(|f| f.near)
    }

    #[test]
    fn words_may_be_anywhere_and_in_any_order() {
        assert!(hit("注文書\n\n納期は来週\n", "納期 注文書"));
        assert!(hit("注文書\n納期", "注文書　納期"));
        assert!(!hit("注文書\n", "注文書 納期"));
    }

    #[test]
    fn a_phrase_must_be_exact_and_a_minus_leaves_files_out() {
        assert!(hit("quick brown fox", "\"brown fox\""));
        assert!(!hit("brown quick fox", "\"brown fox\""));
        let a = search_body("見積書 下書き", &parse("見積書 -下書き", SMART), SMART, 9);
        assert!(a.excluded && a.found.is_none());
        assert!(hit("見積書 確定", "見積書 -下書き"));
        assert!(hit("-1 は負", "ー1"), "a leading long vowel mark is a word, not a minus");
    }

    #[test]
    fn differences_nobody_means_are_ignored() {
        assert!(hit("ＡＢＣ　１２３", "abc 123"));
        assert!(hit("ﾃｽﾄ ｶﾞｲﾄﾞ", "てすと がいど"));
        assert!(hit("サーバー", "さーばー"));
        assert!(hit("サーバ－設定", "サーバー設定"));
        assert!(hit("①番", "1番"));
        // The case option keeps the case
        let c = Opt { case: true, smart: true };
        assert!(search_body("ABC", &parse("abc", c), c, 9).found.is_none());
        assert!(search_body("ABC", &parse("ABC", c), c, 9).found.is_some());
    }

    #[test]
    fn positions_point_into_the_original_text() {
        let t = "全角ＡＢＣです";
        let h = highlights(t, &parse("abc", SMART), SMART);
        assert_eq!(h.len(), 1);
        assert_eq!(&t[h[0].clone()], "ＡＢＣ");
        let a = search_body("あ\n全角ＡＢＣ", &parse("abc", SMART), SMART, 9).found.unwrap();
        assert_eq!(a.hits[0].line, 2);
        assert_eq!(&"あ\n全角ＡＢＣ"[a.hits[0].at..a.hits[0].at + 3], "Ａ");
    }

    #[test]
    fn okurigana_variants_are_near_matches() {
        assert_eq!(near("見積り書を送る", "見積書"), Some(true));
        assert_eq!(near("申し込み書", "申込書"), Some(true));
        assert_eq!(near("申込書", "申し込み書"), Some(true));
        assert_eq!(near("打ち合わせ議事録", "打合せ"), Some(true));
        // An exact hit is not marked as near
        assert_eq!(near("見積書", "見積書"), Some(false));
    }

    #[test]
    fn unrelated_words_do_not_match() {
        assert!(!hit("請求書を送る", "見積書"));
        assert!(!hit("申告書", "申込書"));
        assert!(!hit("見積もり依頼書", "見積書"));
        assert!(!hit("打ち上げ", "打合せ"));
    }

    #[test]
    fn files_with_all_words_in_one_line_rank_together() {
        let f = |b: &str| search_body(b, &parse("a1 b2", SMART), SMART, 9).found.unwrap().together;
        assert_eq!(f("a1 b2"), 2);
        assert_eq!(f("a1\nb2\n\nx"), 1);
        assert_eq!(f("a1\n\nb2"), 0);
    }

    #[test]
    fn the_exact_search_takes_the_characters_as_they_are() {
        let f = |b: &str, q: &str| search_body(b, &parse(q, EXACT), EXACT, 9).found.is_some();
        assert!(f("ABC abc", "abc"));
        assert!(!f("ＡＢＣ", "abc"), "full width is a different text");
        assert!(!f("サーバー", "さーばー"));
        assert!(!f("見積り書", "見積書"), "no near matches");
        assert!(f("注文書 納期", "納期 注文書"), "words and phrases work here too");
        assert!(search_body("下書き 見積書", &parse("見積書 -下書き", EXACT), EXACT, 9).excluded);
    }

    #[test]
    fn the_name_can_hold_the_words() {
        assert!(name_has_all("注文書_2026.docx", &parse("注文書 2026", SMART), SMART));
        assert!(!name_has_all("注文書.docx", &parse("見積書", SMART), SMART));
    }
}
