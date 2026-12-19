//! Notation variants that the shape of the written word cannot show: the same
//! word written with kanji in one place and in kana in another (子供/子ども,
//! 綺麗/きれい, 出来る/できる), found by the reading of the dictionary.
//!
//! `notation` finds the variants of okurigana (問合せ/問い合わせ) from the shape
//! alone. Here two words are variants when the dictionary reads them the same
//! way, they have the same part of speech, and the written forms are two ways
//! of writing one word:
//!
//! * one is only kana (three or more characters) and is the reading of the other
//!   (きれい and 綺麗), or
//! * some of the kanji of one are written in kana in the other (子ども and 子供).
//!   The same kanji with other okurigana (取り組み and 取組) are left to `notation`.
//!
//! Homophones that are different words (以外/意外, 保証/保障) have kanji that
//! are not part of each other, so they are not variants. Like the other
//! notation findings, each form points at the other forms; neither is said to
//! be right.

use std::collections::BTreeMap;

use crate::check::{Finding, Kind, Source};
use crate::ja::morph::Tok;
use crate::ja::yomi::is_kanji;

fn is_hira(c: char) -> bool {
    (0x3041..=0x3096).contains(&(c as u32)) || c == 'ー'
}

fn skeleton(s: &str) -> Vec<char> {
    s.chars().filter(|c| is_kanji(*c)).collect()
}

fn is_subsequence(small: &[char], big: &[char]) -> bool {
    let mut it = big.iter();
    small.iter().all(|c| it.any(|d| d == c))
}

/// Whether `a` and `b` (two surfaces with one reading) are two ways of writing one word.
fn variant(a: &str, b: &str, reading: &str) -> bool {
    let (ka, kb) = (skeleton(a), skeleton(b));
    // Hiragana only: a word in katakana is a loanword, an emphasis or a reading written
    // beside the word (カケイ after 家計), not a second way of writing it
    let kana_only = |s: &str, k: &[char]| k.is_empty() && s.chars().count() >= 3 && s.chars().all(is_hira) && s == reading;
    if kana_only(a, &ka) {
        return !kb.is_empty();
    }
    if kana_only(b, &kb) {
        return !ka.is_empty();
    }
    // Both have kanji: the kanji of one are among the kanji of the other, and some kanji of the
    // other are written in kana. The same kanji with other okurigana (取組/取り組み) are the
    // business of the shape check in `notation`, which does not trust a lone reading: the dictionary
    // reads 後 as うしろ in some sentences, and then 後ろ and 後 would be one word
    !ka.is_empty()
        && !kb.is_empty()
        && ka != kb
        && (is_subsequence(&ka, &kb) || is_subsequence(&kb, &ka))
}

/// A word that can be written in more than one way: not a particle, a suffix, a number or a name.
fn is_content(t: &Tok) -> bool {
    if !t.known || t.reading.is_empty() {
        return false;
    }
    match t.pos.major() {
        "名詞" => !matches!(t.pos.sub(), "非自立" | "接尾" | "数" | "固有名詞" | "接続詞的" | "特殊"),
        "動詞" => t.pos.sub() == "自立",
        "形容詞" => t.pos.sub() == "自立",
        "副詞" => true,
        _ => false,
    }
}

/// The findings. `taken` are the character ranges that other notation findings
/// already point at; a word inside one is not reported twice.
pub fn findings(toks: &[Tok], taken: &[(usize, usize)]) -> Vec<Finding> {
    // reading and part of speech -> the written forms in order of first appearance
    let mut groups: BTreeMap<(String, String, String, String), Vec<&Tok>> = BTreeMap::new();
    for t in toks.iter().filter(|t| is_content(t)) {
        let key = (t.reading.clone(), t.pos.major().to_string(), t.pos.sub().to_string(), t.pos.conj_type().to_string());
        groups.entry(key).or_default().push(t);
    }
    let mut out = Vec::new();
    for ((reading, ..), ts) in groups {
        let mut forms: Vec<&str> = Vec::new();
        for t in &ts {
            if !forms.contains(&t.surface) {
                forms.push(t.surface);
            }
        }
        if forms.len() < 2 {
            continue;
        }
        for t in ts {
            if taken.iter().any(|&(a, b)| t.at < b && a < t.end) {
                continue;
            }
            let cand: Vec<String> = forms.iter().filter(|f| **f != t.surface && variant(f, t.surface, &reading)).map(|f| f.to_string()).collect();
            if !cand.is_empty() {
                out.push(Finding { kind: Kind::Notation, source: Source::Dictionary, found: t.surface.to_string(), at: Some(t.at), candidates: cand });
            }
        }
    }
    out.sort_by_key(|f| f.at);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ja::morph::{tests::dict, tokens};

    fn run(text: &str) -> Vec<(String, Vec<String>)> {
        let toks = tokens(dict(), text).unwrap();
        findings(&toks, &[]).into_iter().map(|f| (f.found, f.candidates)).collect()
    }

    #[test]
    fn kanji_and_kana_of_one_word_are_variants() {
        let f = run("子供の資料。子どもの書類。");
        assert_eq!(f.len(), 2, "{f:?}");
        assert_eq!(f[0], ("子供".to_string(), vec!["子ども".to_string()]));
        assert_eq!(f[1], ("子ども".to_string(), vec!["子供".to_string()]));
    }

    #[test]
    fn a_word_in_kana_is_a_variant_of_its_kanji() {
        let f = run("綺麗な資料。きれいな書類。");
        assert_eq!(f.len(), 2, "{f:?}");
    }

    #[test]
    fn homophones_are_not_variants() {
        // 以外 and 意外 are read the same, but they are two words
        assert!(run("資料以外。意外な書類。").is_empty());
        assert!(run("保証と保障と補償").is_empty());
    }

    #[test]
    fn a_form_used_alone_is_not_a_mixture() {
        assert!(run("子供の資料。子供の書類。").is_empty());
    }

    #[test]
    fn a_word_that_another_finding_covers_is_not_reported_twice() {
        let toks = tokens(dict(), "子供の資料。子どもの書類。").unwrap();
        let f = findings(&toks, &[(0, 2)]);
        assert_eq!(f.len(), 1, "{f:?}");
        assert_eq!(f[0].found, "子ども");
    }
}
