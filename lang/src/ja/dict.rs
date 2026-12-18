//! Furigana candidates from the reading dictionary.
//!
//! The candidates are `Suggestion`s of [`super::furigana`]. The dictionary is the
//! Mozc dictionary in one file (see [`super::yomi`]); the words of a text are
//! found by a Viterbi search, and the other readings of the same word come after
//! the chosen one. The order is not the answer: a word sometimes has the right
//! reading in second place (人気 as ひとけ), so a person picks from the list.
//!
//! If the dictionary file is not installed, [`available`] returns false and
//! [`candidates`] returns nothing, because guessing would be worse than saying
//! nothing. `OFFICEWORK_YOMI` names the file (see [`super::yomi::search_paths`]).

use crate::Target;

use super::furigana::Suggestion;
use super::yomi::{self, Part, Yomi};

pub use super::yomi::kata_to_hira;

/// Whether the reading dictionary is installed. Checked when used, not when built.
pub fn available() -> bool {
    yomi::global().is_some()
}

/// One piece of the answer of the Viterbi search, with its place in the whole text.
type Parsed = Vec<Part>;

/// Parses a text line by line. The ranges are positions in the whole text.
fn parse_all(y: &Yomi, context: &str) -> Parsed {
    let mut out = Vec::new();
    let mut line_head = 0usize;
    for line in context.split('\n') {
        if !line.trim().is_empty() {
            for mut p in y.parts(line) {
                p.range = p.range.start + line_head..p.range.end + line_head;
                out.push(p);
            }
        }
        line_head += line.len() + 1;
    }
    out
}

/// Other readings of the same surface, after `first`.
fn with_alternatives(y: &Yomi, surf: &str, first: &str) -> Vec<String> {
    let mut v = vec![first.to_string()];
    for e in y.lookup(surf) {
        if !e.reading.is_empty() && !v.contains(&e.reading) {
            v.push(e.reading);
        }
    }
    v
}

/// **指定した語の読み候補を、辞書から出す。**
///
/// `context` には前後を含めた本文を渡します。同じ語でも位置で答えが変わるので、
/// `targets` は位置(`at`)で指します。
///
/// The first reading is the one the search chose; the other readings of the word
/// follow in the order of their cost. The order is not the answer (人気《ひとけ》).
pub fn candidates(context: &str, targets: &[Target]) -> Vec<Suggestion> {
    if targets.is_empty() || context.is_empty() {
        return Vec::new();
    }
    match yomi::global() {
        Some(y) => candidates_with(y, context, targets),
        None => Vec::new(),
    }
}

pub(crate) fn candidates_with(y: &Yomi, context: &str, targets: &[Target]) -> Vec<Suggestion> {
    let parts = parse_all(y, context);
    targets
        .iter()
        .map(|t| {
            let readings = reading_at(y, context, &parts, t.at, &t.base);
            Suggestion { base: t.base.clone(), at: t.at, readings }
        })
        .collect()
}

/// The readings of `base` that starts at `at`. Empty if the dictionary does not know it.
fn reading_at(y: &Yomi, context: &str, parts: &[Part], at: usize, base: &str) -> Vec<String> {
    let Some(i) = parts.iter().position(|p| p.range.start == at) else { return Vec::new() };
    let p = &parts[i];
    let surf = &context[p.range.clone()];
    if p.known && (surf == base || surf.starts_with(base)) {
        // A word with okurigana (呟く for 呟): the whole reading is returned, and the
        // caller looks at whether it starts with the ruby. Cutting it here would be a guess.
        return if surf == base { with_alternatives(y, surf, &p.reading) } else { vec![p.reading.clone()] };
    }
    // The base spans several words (a compound that was split)
    let mut s = String::new();
    let mut r = String::new();
    for q in &parts[i..] {
        if !q.known {
            return Vec::new();
        }
        s.push_str(&context[q.range.clone()]);
        r.push_str(&q.reading);
        if s.len() >= base.len() {
            break;
        }
    }
    if s == base || s.starts_with(base) {
        vec![r]
    } else {
        Vec::new()
    }
}

/// 漢字を含むか。**ふりがなを振る相手を選ぶのに使います。**
///
/// ひらがな・カタカナ・英数字だけの語には振りません。
pub fn has_kanji(s: &str) -> bool {
    s.chars().any(|c| {
        let o = c as u32;
        // CJK 統合漢字と拡張A、それに互換漢字。々(踊り字)も漢字の扱い
        (0x4E00..=0x9FFF).contains(&o)
            || (0x3400..=0x4DBF).contains(&o)
            || (0xF900..=0xFAFF).contains(&o)
            || o == 0x3005
    })
}

/// Takes the kana that stand before and after the kanji off a word: お金/おかね
/// becomes 金/かね and 読む/よむ becomes 読/よ, because ruby goes on the kanji.
/// Returns (offset of the kanji part in the surface, kanji part, its reading).
fn kanji_core<'a>(surf: &'a str, reading: &str) -> (usize, &'a str, String) {
    let mut s = surf;
    let mut r = reading;
    let mut off = 0;
    // Leading kana that are the same in the reading
    while let (Some(a), Some(b)) = (s.chars().next(), r.chars().next()) {
        if a == b && !has_kanji(&a.to_string()) && s.chars().skip(1).any(|c| has_kanji(&c.to_string())) {
            off += a.len_utf8();
            s = &s[a.len_utf8()..];
            r = &r[b.len_utf8()..];
        } else {
            break;
        }
    }
    // Trailing kana (okurigana)
    while let (Some(a), Some(b)) = (s.chars().next_back(), r.chars().next_back()) {
        if a == b && !has_kanji(&a.to_string()) && s.chars().rev().skip(1).any(|c| has_kanji(&c.to_string())) && r.chars().count() > 1 {
            s = &s[..s.len() - a.len_utf8()];
            r = &r[..r.len() - b.len_utf8()];
        } else {
            break;
        }
    }
    (off, s, r.to_string())
}

/// **本文の中の、ふりがなを振れる語を全部拾う。**
///
/// 返すのは `(位置, 語, 読みの候補)` です。候補が2つ以上ある語は、読みが割れています。
/// ルビは漢字の部分にだけ付けるので、前後のかな(お金の「お」、読むの「む」)は
/// 外します。読みが無い漢字(辞書に無い字)と、漢字を含まない語は外します。
pub fn ruby_targets(context: &str) -> Vec<Suggestion> {
    if context.is_empty() {
        return Vec::new();
    }
    match yomi::global() {
        Some(y) => ruby_targets_with(y, context),
        None => Vec::new(),
    }
}

pub(crate) fn ruby_targets_with(y: &Yomi, context: &str) -> Vec<Suggestion> {
    let mut out = Vec::new();
    for p in parse_all(y, context) {
        let surf = &context[p.range.clone()];
        if !p.known || !has_kanji(surf) || p.reading.is_empty() {
            continue;
        }
        let (off, core, first) = kanji_core(surf, &p.reading);
        let mut readings = vec![first.clone()];
        // The other readings are only offered when the whole word has no kana to cut
        if core.len() == surf.len() {
            readings = with_alternatives(y, surf, &p.reading);
        }
        out.push(Suggestion { base: core.to_string(), at: p.range.start + off, readings });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ja::yomi::tests::tiny;

    #[test]
    fn katakana_to_hiragana() {
        assert_eq!(kata_to_hira("ソノゴ"), "そのご");
        assert_eq!(kata_to_hira("ヒトケ"), "ひとけ");
        // Hiragana and symbols stay
        assert_eq!(kata_to_hira("あいう、"), "あいう、");
        assert_eq!(kata_to_hira("コーヒー"), "こーひー");
    }

    #[test]
    fn nothing_to_do_returns_empty() {
        assert!(candidates("本文です", &[]).is_empty());
        assert!(candidates("", &[Target { base: "本".into(), at: 0 }]).is_empty());
    }

    #[test]
    fn detects_kanji() {
        assert!(has_kanji("報告書"));
        assert!(has_kanji("行った"));
        assert!(has_kanji("人々"));
        assert!(!has_kanji("ひらがな"));
        assert!(!has_kanji("カタカナ"));
        assert!(!has_kanji("ABC123"));
        assert!(!has_kanji("、。"));
    }

    /// A word with split readings gets the chosen reading first and the others after it.
    #[test]
    fn ambiguous_word_has_several_candidates() {
        let y = tiny();
        let body = "人気のない路地を歩く";
        let s = candidates_with(&y, body, &[Target { base: "人気".into(), at: 0 }]);
        assert_eq!(s[0].readings, vec!["にんき".to_string(), "ひとけ".to_string()]);
        let s = candidates_with(&y, body, &[Target { base: "路地".into(), at: "人気のない".len() }]);
        assert_eq!(s[0].readings, vec!["ろじ".to_string()]);
    }

    #[test]
    fn a_compound_that_was_split_joins_the_readings() {
        let y = tiny();
        // 報告書 is one word here; ask for 報告 as a base: the word starts with it
        let s = candidates_with(&y, "報告書", &[Target { base: "報告".into(), at: 0 }]);
        assert_eq!(s[0].readings, vec!["ほうこくしょ".to_string()]);
    }

    #[test]
    fn picks_ruby_targets() {
        let y = tiny();
        let body = "人気のない路地を歩く";
        let v = ruby_targets_with(&y, body);
        let word: Vec<&str> = v.iter().map(|s| s.base.as_str()).collect();
        // 歩く is cut to 歩 (the ruby goes on the kanji)
        assert_eq!(word, vec!["人気", "路地", "歩"], "{word:?}");
        assert_eq!(v[2].readings, vec!["ある".to_string()]);
        // The kana words (の ない を) are not in the list
        assert!(v[0].readings.len() >= 2);
    }

    /// Positions are positions in the whole text, also after a line break.
    #[test]
    fn position_matches_across_newlines() {
        let y = tiny();
        let body = "報告書\n人気のない路地を歩く";
        let v = ruby_targets_with(&y, body);
        assert!(v.iter().any(|s| s.base == "報告書"));
        for s in &v {
            assert!(body[s.at..].starts_with(&s.base), "{} is not at {}", s.base, s.at);
        }
    }

    #[test]
    fn kana_around_the_kanji_are_cut() {
        assert_eq!(kanji_core("お金", "おかね"), (3, "金", "かね".to_string()));
        assert_eq!(kanji_core("読む", "よむ"), (0, "読", "よ".to_string()));
        assert_eq!(kanji_core("日本", "にほん"), (0, "日本", "にほん".to_string()));
    }

    /// With the real dictionary: skipped if it is not installed.
    #[test]
    fn real_dictionary_gives_the_readings() {
        if !available() {
            eprintln!("the reading dictionary is not installed: skipped");
            return;
        }
        let s = candidates("人気のない路地を歩く", &[Target { base: "路地".into(), at: "人気のない".len() }]);
        assert_eq!(s[0].readings, vec!["ろじ".to_string()], "{:?}", s[0].readings);
        let v = ruby_targets("報告書を読む");
        assert!(v.iter().any(|s| s.base.contains("報告")), "{v:?}");
    }
}
