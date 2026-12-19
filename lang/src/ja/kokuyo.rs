//! Words that the notice on official documents asks to write in kana
//! (「公用文作成の考え方」, the Council for Cultural Affairs proposal of 2022-01-07, made known by the Chief Cabinet Secretary notice of 2022-01-11, and the older
//! 「公用文における漢字使用等について」, which it refers to). The notice is a government text, so it
//! may be the source of the list (decision 3 of `docs/design/japanese.ja.adoc`).
//!
//! A word is written in kana when it is used as a formal noun, a conjunction,
//! a particle or an auxiliary verb, and in kanji when it has its own meaning
//! (事件の「事」, 時刻の「時」, 場所の「所」). The reading dictionary tells them
//! apart by part of speech and by reading: 事 read こと and marked as a formal
//! noun is こと, while the 事 of 事件 is part of another word.
//!
//! Findings are suggestions (kind 公用文). A text that is not an official
//! document may well write 事 for こと, so the kind can be turned off in the
//! proofreading panel (`Checker::off`).

use crate::check::{Finding, Kind, Source};
use crate::ja::morph::Tok;

/// What must stand before the word.
#[derive(Clone, Copy, PartialEq)]
enum Need {
    /// Nothing
    Any,
    /// A word that modifies it as a clause (a verb, an adjective, a past or negative
    /// auxiliary, an adnominal): 食べる物, したところ. Without it 物 and 所 are
    /// things and places, which stay in kanji
    Clause,
    /// Not before this word (他の大学 reads た and stays in kanji)
    NotBefore(&'static str),
}

struct Row {
    surface: &'static str,
    /// The surface starts with it (for a verb that conjugates: 出来 in 出来ない)
    prefix: bool,
    /// The reading must start with this
    reading: &'static str,
    /// The part of speech must be this (`名詞,非自立`) or start with this major (`動詞`).
    /// Empty: any
    pos: &'static str,
    need: Need,
}

const fn n(surface: &'static str, reading: &'static str, need: Need) -> Row {
    Row { surface, prefix: false, reading, pos: "名詞,非自立", need }
}
const fn any(surface: &'static str, reading: &'static str) -> Row {
    Row { surface, prefix: false, reading, pos: "", need: Need::Any }
}
/// A particle or the stem of an auxiliary: 程 of 日程 is a word of its own and the dictionary
/// does not mark it as one of these
const fn particle(surface: &'static str, reading: &'static str) -> Row {
    Row { surface, prefix: false, reading, pos: "particle", need: Need::Any }
}
const fn verb(surface: &'static str, reading: &'static str, pos: &'static str) -> Row {
    Row { surface, prefix: true, reading, pos, need: Need::Any }
}

/// The list. Every row is a word of the notice, with the part of it that says so
/// (Ⅰ-1-(3) is 「常用漢字表に使える漢字があっても仮名で書く場合」; ア to エ are its items).
/// What the notice leaves to the writer is not here: item オ (及び, 又は, 御, 余り, 既に,
/// 直ちに ... "may be kana where the reader needs it") and the words it keeps in kanji
/// (動作を表す行く, 具体的な事・物・所, 有無, 更なる). 行く itself is not listed: the dictionary cannot tell 行っている (いっている) from 行っている (おこなっている).
const TABLE: &[Row] = &[
    // Ⅰ-1-(3)-ア, formal nouns. A word with a concrete thing behind it stays in kanji,
    // so 所 and 物 need a clause before them
    n("事", "こと", Need::Any),
    n("時", "とき", Need::Any),
    n("為", "ため", Need::Any),
    n("訳", "わけ", Need::Any),
    n("通り", "とおり", Need::Any),
    n("内", "うち", Need::Any),
    n("中", "うち", Need::Any),
    n("故", "ゆえ", Need::Any),
    n("所", "ところ", Need::Clause),
    n("物", "もの", Need::Clause),
    // Ⅰ-1-(3)-ア, particles and auxiliary words
    particle("位", "くらい"),
    particle("位", "ぐらい"),
    particle("程", "ほど"),
    particle("様", "よう"),
    // Ⅰ-1-(3)-ア (助動詞) and ウ (形容詞): 無い
    Row { surface: "無い", prefix: false, reading: "ない", pos: "形容詞", need: Need::Any },
    // Ⅰ-1-(3)-ア, an auxiliary use of a verb or an adjective (the notice keeps kanji for the real
    // action: 街へ行く, 賞状を頂く). The dictionary marks the auxiliary use as 非自立
    verb("来", "", "動詞,非自立"),
    verb("見", "", "動詞,非自立"),
    verb("下さ", "くださ", "動詞,非自立"),
    verb("頂", "いただ", "動詞,非自立"),
    verb("欲", "ほ", "形容詞,非自立"),
    verb("良", "よ", "形容詞,非自立"),
    // Ⅰ-1-(3)-ア, words whose kanji has lost its meaning, and 当て字・熟字訓
    verb("有難う", "ありがとう", ""),
    any("流石", "さすが"),
    any("煙草", "たばこ"),
    any("一寸", "ちょっと"),
    any("普段", "ふだん"),
    any("滅多", "めった"),
    verb("素晴らしい", "すばらしい", ""),
    // Ⅰ-1-(3)-イ, conjunctions that are written in kana (又 only as a conjunction; 又は, 及び,
    // 並びに, 若しくは stay in kanji, and so does the adverb 更に)
    Row { surface: "又", prefix: false, reading: "また", pos: "接続詞", need: Need::Any },
    Row { surface: "更に", prefix: false, reading: "さらに", pos: "接続詞", need: Need::Any },
    Row { surface: "従って", prefix: false, reading: "したがって", pos: "接続詞", need: Need::Any },
    any("所が", "ところが"),
    any("所で", "ところで"),
    // Ⅰ-1-(3)-ウ, verbs and adverbs
    verb("有", "あ", "動詞"),
    verb("在", "あ", "動詞"),
    verb("居", "い", "動詞"),
    verb("出来", "でき", "動詞"),
    any("色々", "いろいろ"),
    any("概ね", "おおむね"),
    any("沢山", "たくさん"),
    any("丁度", "ちょうど"),
    any("余程", "よほど"),
    // Ⅰ-1-(3)-エ, kana after the laws
    any("虞", "おそれ"),
    any("且つ", "かつ"),
    any("但し", "ただし"),
    n("他", "ほか", Need::NotBefore("の")),
    n("外", "ほか", Need::Any),
];

fn pos_matches(want: &str, t: &Tok) -> bool {
    if want.is_empty() {
        return true;
    }
    if want == "particle" {
        return t.pos.major() == "助詞" || t.pos.major() == "助動詞" || t.pos.is("名詞", "非自立");
    }
    match want.split_once(',') {
        Some((major, sub)) => t.pos.is(major, sub),
        None => t.pos.major() == want,
    }
}

fn clause_before(prev: &Tok) -> bool {
    let p = &prev.pos;
    matches!(p.major(), "動詞" | "形容詞" | "助動詞" | "連体詞")
}

fn is_space(t: &Tok) -> bool {
    t.surface.chars().all(|c| c == '\u{3000}' || c == ' ' || c == '\t')
}

/// A one-character word with a space next to it is a letter of a spaced-out
/// title (日　程, 又　は), not a word of a sentence.
fn spaced_out(toks: &[Tok], i: usize) -> bool {
    toks[i].chars() == 1
        && (i.checked_sub(1).is_some_and(|k| is_space(&toks[k])) || toks.get(i + 1).is_some_and(is_space))
}

fn finding_for(toks: &[Tok], i: usize) -> Option<Finding> {
    let t = &toks[i];
    if !t.known || !t.has_kanji() || spaced_out(toks, i) {
        return None;
    }
    for r in TABLE {
        let hit = if r.prefix { t.surface.starts_with(r.surface) } else { t.surface == r.surface };
        if !hit || !t.reading.starts_with(r.reading) || !pos_matches(r.pos, t) {
            continue;
        }
        // A verb written in one character is part of a conjugation (居ます): it needs a word right after it
        if r.prefix && t.chars() == 1 && toks.get(i + 1).is_none_or(|x| x.at != t.end || x.pos.major() == "記号") {
            continue;
        }
        let prev = i.checked_sub(1).map(|k| &toks[k]);
        match r.need {
            Need::Any => {}
            Need::Clause => {
                if !prev.is_some_and(clause_before) {
                    continue;
                }
            }
            Need::NotBefore(w) => {
                if toks.get(i + 1).is_some_and(|x| x.surface == w) {
                    continue;
                }
            }
        }
        // The kana form: the reading, with the part of the surface that is already kana kept
        let kana = t.reading.clone();
        // A one-character word alone says little; show the word before it
        let (found, cand, at) = match prev {
            Some(p) if t.chars() == 1 && p.pos.major() != "記号" && p.chars() <= 4 => {
                (format!("{}{}", p.surface, t.surface), format!("{}{}", p.surface, kana), p.at)
            }
            _ => (t.surface.to_string(), kana, t.at),
        };
        return Some(Finding { kind: Kind::Kokuyo, source: Source::Dictionary, found, at: Some(at), candidates: vec![cand] });
    }
    None
}

pub fn findings(toks: &[Tok]) -> Vec<Finding> {
    (0..toks.len()).filter_map(|i| finding_for(toks, i)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ja::morph::{tests::dict, tokens};

    fn run(text: &str) -> Vec<(String, String)> {
        let toks = tokens(dict(), text).unwrap();
        findings(&toks).into_iter().map(|f| (f.found, f.candidates[0].clone())).collect()
    }

    #[test]
    fn a_formal_noun_in_kanji_is_offered_in_kana() {
        assert_eq!(run("提出する事"), vec![("する事".to_string(), "すること".to_string())]);
        assert_eq!(run("確認する為に"), vec![("する為".to_string(), "するため".to_string())]);
    }

    #[test]
    fn a_word_that_has_its_own_meaning_stays() {
        // 事件 is a word of its own; the 事 of it is not a formal noun
        assert!(run("事件を送る").is_empty());
    }

    #[test]
    fn a_verb_that_conjugates_is_found_by_its_reading() {
        assert_eq!(run("提出出来る"), vec![("出来る".to_string(), "できる".to_string())]);
    }

    #[test]
    fn an_auxiliary_verb_is_written_in_kana() {
        assert_eq!(run("確認して下さい"), vec![("下さい".to_string(), "ください".to_string())]);
        assert!(run("確認してください").is_empty());
    }

    #[test]
    fn a_thing_and_a_place_stay_in_kanji_unless_a_clause_modifies_it() {
        // 良い物 (a good thing, but a clause modifies it) is offered; 物 after a noun is a thing
        assert_eq!(run("良い物").len(), 1);
        assert!(run("資料の物").is_empty());
    }

    #[test]
    fn another_word_and_spaced_out_letters_stay() {
        // 他の大学 reads た; 日 程 is a title written with spaces
        assert!(run("他の資料").is_empty());
        assert!(run("日　程").is_empty());
        assert!(run("又　は").is_empty());
    }

    #[test]
    fn matomete_sono_ta_and_mata_wa_stay() {
        // 又は stays in kanji as a conjunction; 又 alone is offered
        assert!(run("資料又は書類").is_empty());
        assert_eq!(run("資料。又書類"), vec![("又".to_string(), "また".to_string())]);
    }
}
