//! Grammar that the part of speech can tell: a verb written without the 「ら」
//! of the potential (ら抜き言葉) and a particle written twice.
//!
//! * ら抜き: 食べれる, 見れない, 来れる. A one-step verb (一段) in its imperfective
//!   or continuative form followed by the suffix れる. 食べられる has the
//!   suffix られる, so it is not found. The conditional of the same verb
//!   (見れば, 食べれば) is a correct form and is not found. The words that end
//!   in れる of their own (切れる, 忘れる, 遅れる) are single words of another
//!   conjugation, so they are not found either.
//! * Repeated particles: のの, がが, をを, にに, でで when two particles of the
//!   same sound stand next to each other as two words.
//!
//! Both are suggestions (kind 文法). Colloquial writing may use ら抜き on
//! purpose, so the kind can be turned off in the proofreading panel.

use crate::check::{Finding, Kind, Source};
use crate::ja::morph::Tok;
use crate::ja::yomi::Yomi;

const PARTICLES: [&str; 5] = ["の", "が", "を", "に", "で"];

/// The auxiliary that follows the verb and belongs to it: ない, た, て, ます.
fn follows(t: &Tok) -> bool {
    match t.pos.major() {
        "助動詞" => true,
        "助詞" => t.pos.sub() == "接続助詞" && t.surface == "て",
        _ => false,
    }
}

pub fn findings(y: &Yomi, toks: &[Tok]) -> Vec<Finding> {
    let mut out = Vec::new();
    for i in 0..toks.len() {
        let t = &toks[i];
        // 食べ + れる
        if t.pos.is("動詞", "自立")
            && t.pos.conj_type() == "一段"
            && matches!(t.pos.conj_form(), "未然形" | "連用形")
        {
            if let Some(n) = toks.get(i + 1) {
                if n.pos.is("動詞", "接尾") && n.pos.base() == "れる" && n.surface.starts_with('れ') && n.at == t.end {
                    let mut found = format!("{}{}", t.surface, n.surface);
                    let mut cand = format!("{}ら{}", t.surface, n.surface);
                    if let Some(f) = toks.get(i + 2).filter(|f| f.at == n.end && follows(f)) {
                        found.push_str(f.surface);
                        cand.push_str(f.surface);
                    }
                    out.push(grammar(found, cand, t.at));
                    continue;
                }
            }
            // 来れ(ない): the dictionary reads 来れ as one word of the one-step type
            if t.surface.ends_with("来れ") && t.reading.ends_with("これ") {
                let mut found = t.surface.to_string();
                let mut cand = t.surface.replace("来れ", "来られ");
                if let Some(f) = toks.get(i + 1).filter(|f| f.at == t.end && follows(f)) {
                    found.push_str(f.surface);
                    cand.push_str(f.surface);
                }
                out.push(grammar(found, cand, t.at));
                continue;
            }
        }
        // 見れる, 来れる as one word: the verb without れる and with る is a one-step verb
        if t.pos.is("動詞", "自立") && t.pos.conj_form() == "基本形" && t.surface.ends_with("れる") {
            let stem = &t.surface[..t.surface.len() - "れる".len()];
            // The reading of the verb with る must be the reading of this word with れる
            // (見る みる / 見れる みれる; 優る まさる is not 優れる すぐれる). 来る is こ-れる
            let r = t.reading.strip_suffix("れる").unwrap_or("");
            // and the plain verb must be the commoner word: 見る (1498) is cheaper than 見れる (3115),
            // but the dictionary has 優る (すぐる, 5313) and 優れる (3815) as an ordinary pair
            let own = y.lookup(t.surface).iter().filter(|e| e.left == t.left).map(|e| e.cost).min().unwrap_or(u16::MAX);
            let one_step = |e: &crate::ja::yomi::Entry| {
                let p = crate::ja::morph::Pos::parse(y.pos(e.left));
                let base = e.reading.strip_suffix("る").unwrap_or("");
                p.is("動詞", "自立")
                    && (p.conj_type() == "一段" || p.conj_type().starts_with("カ変"))
                    && (base == r || (stem == "来" && base == "く" && r == "こ"))
                    && e.cost < own
            };
            if stem.chars().last().is_some_and(crate::ja::yomi::is_kanji) && y.lookup(&format!("{stem}る")).iter().any(one_step) {
                out.push(grammar(t.surface.to_string(), format!("{stem}られる"), t.at));
                continue;
            }
        }
        // のの
        if t.pos.major() == "助詞" && PARTICLES.contains(&t.surface) {
            if let Some(n) = toks.get(i + 1) {
                if n.surface == t.surface && n.pos.major() == "助詞" && n.at == t.end {
                    out.push(grammar(format!("{}{}", t.surface, n.surface), t.surface.to_string(), t.at));
                }
            }
        }
    }
    out
}

fn grammar(found: String, cand: String, at: usize) -> Finding {
    Finding { kind: Kind::Grammar, source: Source::Dictionary, found, at: Some(at), candidates: vec![cand] }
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
    fn a_dropped_ra_is_found_as_a_verb_and_the_suffix() {
        assert_eq!(run("食べれる"), vec![("食べれる".to_string(), "食べられる".to_string())]);
        assert_eq!(run("食べれない"), vec![("食べれない".to_string(), "食べられない".to_string())]);
    }

    #[test]
    fn a_dropped_ra_is_found_in_a_single_word() {
        assert_eq!(run("来れる"), vec![("来れる".to_string(), "来られる".to_string())]);
    }

    #[test]
    fn the_correct_forms_are_not_found() {
        assert!(run("食べられる").is_empty());
        assert!(run("見られる").is_empty());
        // A word of its own that ends in れる: 切る is not a one-step verb
        assert!(run("切れる").is_empty());
        // 優れる has 優る (すぐる) as a stem in the dictionary, but 優れる is the commoner word
        assert!(run("優れる").is_empty());
    }

    #[test]
    fn a_particle_written_twice_is_found_across_a_word_boundary() {
        assert_eq!(run("資料のの書類"), vec![("のの".to_string(), "の".to_string())]);
        assert_eq!(run("資料をを送る"), vec![("をを".to_string(), "を".to_string())]);
    }

    #[test]
    fn two_particles_with_a_word_between_are_not_a_repeat() {
        assert!(run("資料の書類の資料").is_empty());
    }
}
