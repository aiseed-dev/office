//! A homophone that the sentence may not want: 以外 for 意外, 保障 for 保証,
//! 感心 for 関心.
//!
//! A word the dictionary has is not a spelling mistake, so this is no check of
//! the word. It asks the question the kana-kanji conversion asked when the
//! text was typed: of the words that are read the same way, which one does the
//! sentence around it fit best? The dictionary has the costs of Mozc: the cost
//! of a word, and the cost of two words next to each other (by their parts of
//! speech). The written word is compared with each homophone in its place.
//! When another one is much cheaper in this sentence, the written word is
//! reported with that one as the candidate, as a thing to confirm.
//!
//! The public Mozc dictionary has no words collected from the Web, so the finding
//! says 確かめてください and never that the word is wrong.
//!
//! **Measured on 304 official documents (forms of ministries, courts and
//! cities): 131 findings, nearly all wrong** (死亡/脂肪, 戸籍/小関, 私的/指摘).
//! Two plain nouns that are read the same fit the same places, and the connection
//! costs cannot tell them apart; the check only keeps pairs of different kinds
//! (以外 and 意外) and still misfires, so it starts switched off
//! (`Kind::default_on`).

use std::collections::HashSet;

use crate::check::{Finding, Kind, Source};
use crate::ja::morph::{Pos, Tok};
use crate::ja::yomi::Yomi;

/// How much cheaper the other word must be as a word and in its connections.
pub const MARGIN_WORD: i32 = 1500;
pub const MARGIN_CONNECTION: i32 = 600;
/// The other word must be at least as common as the written one (its cost may be this much higher)
pub const SAME_WORD: i32 = 300;

fn is_content(t: &Tok) -> bool {
    t.known
        && t.has_kanji()
        && !t.reading.is_empty()
        && match t.pos.major() {
            "名詞" => !matches!(t.pos.sub(), "非自立" | "接尾" | "数" | "固有名詞" | "代名詞"),
            "動詞" | "形容詞" => t.pos.sub() == "自立",
            "副詞" => true,
            _ => false,
        }
}

/// What a word costs where it stands: (connection with the word before and after, the word).
struct Cost {
    connection: i32,
    word: i32,
}

fn cost(y: &Yomi, prev: Option<&Tok>, next: Option<&Tok>, left: u16, right: u16, word: u16) -> Cost {
    let before = prev.map_or(0, |p| p.right);
    let after = next.map_or(0, |n| n.left);
    Cost { connection: y.connection_cost(before, left) + y.connection_cost(right, after), word: word as i32 }
}

pub fn findings(y: &Yomi, toks: &[Tok]) -> Vec<Finding> {
    let readings: HashSet<String> = toks.iter().filter(|t| is_content(t)).map(|t| t.reading.clone()).collect();
    if readings.is_empty() {
        return Vec::new();
    }
    let homophones = y.homophones(&readings);
    let mut out = Vec::new();
    for (i, t) in toks.iter().enumerate().filter(|(_, t)| is_content(t)) {
        let Some(others) = homophones.get(&t.reading) else { continue };
        let prev = i.checked_sub(1).map(|k| &toks[k]);
        let next = toks.get(i + 1);
        // The written word as the dictionary has it (the entry of this part of speech)
        let Some(own) = y.lookup(t.surface).into_iter().find(|e| e.left == t.left && e.reading == t.reading) else { continue };
        let mine = cost(y, prev, next, own.left, own.right, own.cost);
        let mut best: Option<(&str, Cost)> = None;
        for (surface, e) in others {
            if surface == t.surface || !surface.chars().any(crate::ja::yomi::is_kanji) {
                continue;
            }
            let p = Pos::parse(y.pos(e.left));
            // Same major part of speech, but another kind of it: 以外 is a noun, 意外 a noun that
            // takes な. Two plain nouns (機関/期間) read the same and fit the same places, and
            // the connection costs of the dictionary cannot tell which one the sentence wants
            if p.major() != t.pos.major() || p.sub() == t.pos.sub() {
                continue;
            }
            let c = cost(y, prev, next, e.left, e.right, e.cost);
            if best.as_ref().is_none_or(|(_, b)| c.connection + c.word < b.connection + b.word) {
                best = Some((surface, c));
            }
        }
        if let Some((surface, c)) = best {
            // The connection is what the sentence says; the word cost only says how common the word is
            if mine.connection - c.connection >= MARGIN_CONNECTION && c.word - mine.word <= SAME_WORD {
                out.push(Finding {
                    kind: Kind::Conversion,
                    source: Source::Dictionary,
                    found: t.surface.to_string(),
                    at: Some(t.at),
                    candidates: vec![surface.to_string()],
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ja::morph::{tests::dict, tokens};

    fn run(text: &str) -> Vec<(String, String)> {
        let y = dict();
        let toks = tokens(y, text).unwrap();
        findings(y, &toks).into_iter().map(|f| (f.found, f.candidates[0].clone())).collect()
    }

    #[test]
    fn a_noun_where_the_sentence_wants_a_noun_that_takes_na_is_offered_the_other() {
        // 意外な: the な fits 意外 (a noun that takes な) and not 以外
        assert_eq!(run("以外な書類"), vec![("以外".to_string(), "意外".to_string())]);
        assert!(run("意外な書類").is_empty());
    }

    #[test]
    fn the_homophones_of_a_reading_are_listed_with_their_kanji() {
        let want: HashSet<String> = ["いがい".to_string()].into_iter().collect();
        let h = dict().homophones(&want);
        let mut surfaces: Vec<&str> = h["いがい"].iter().map(|(s, _)| s.as_str()).collect();
        surfaces.sort();
        assert_eq!(surfaces, ["以外", "意外"]);
    }

    #[test]
    fn a_word_that_fits_is_left_alone() {
        assert!(run("資料以外").is_empty());
        assert!(run("保証を行う").is_empty());
    }

    #[test]
    fn homophones_of_one_kind_are_not_compared() {
        // 保証 and 保障 are both nouns of the same kind: the connection costs cannot tell them apart
        assert!(run("保障を行う").is_empty());
    }
}
