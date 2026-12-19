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

/// The u-row kana of an e-row kana: め → む. 読め is the potential stem of 読む.
fn u_row(c: char) -> Option<char> {
    Some(match c {
        'え' => 'う',
        'け' => 'く',
        'げ' => 'ぐ',
        'せ' => 'す',
        'て' => 'つ',
        'ね' => 'ぬ',
        'べ' => 'ぶ',
        'め' => 'む',
        'れ' => 'る',
        _ => return None,
    })
}

/// How much cheaper the verb of the five-step type must be than the one-step verb
/// that is spelled like its potential (読む 2140 and 読める 3063; 入る and 入れる are
/// near, and 入れる is a verb of its own, so 入れれる stays with the ら抜き rule).
const POTENTIAL_MARGIN: u16 = 600;

/// One-step verbs that have a five-step partner of the same stem (届く 届ける, 向く 向ける,
/// 付く 付ける, 続く 続ける). The costs cannot tell 届け (of 届く) from 読め (of 読む),
/// so these are listed: X+れる is the ら抜き of X+られる, not an extra れ.
const PAIRED_VERBS: &[&str] = &[
    "届ける", "向ける", "付ける", "続ける", "開ける", "助ける", "掛ける", "着ける", "預ける", "傾ける", "欠ける", "抜ける", "焼ける", "退ける", "避ける",
    "設ける", "儲ける", "見つける", "片付ける", "植える", "沈める", "決める", "閉める", "始める", "集める", "進める", "止める", "詰める", "勤める", "認める",
    "染める", "絞める", "締める", "責める", "温める", "高める", "弱める", "広める", "深める", "早める", "改める", "収める", "治める", "納める", "埋める", "込める",
];

/// True when the verb `t` (ending in an e-row kana) is the potential of a verb of the
/// five-step type that the dictionary has, and that verb is the commoner word:
/// 読め of 読む, 書け of 書く, 話せ of 話す. 食べ is not (食ぶ is not a verb of today).
/// For 読めれる the suffix れる is then the extra one, and 読める is the word meant.
fn is_godan_potential(y: &Yomi, t: &Tok) -> bool {
    let Some(last) = t.surface.chars().last() else { return false };
    let Some(u) = u_row(last) else { return false };
    if PAIRED_VERBS.contains(&format!("{}る", t.surface).as_str()) {
        return false;
    }
    if !t.reading.ends_with(last) {
        return false;
    }
    let cut = |s: &str| format!("{}{}", &s[..s.len() - last.len_utf8()], u);
    let (surface, reading) = (cut(t.surface), cut(&t.reading));
    // 行け is read ゆけ here but 行く is cheapest as いく: when the dictionary has already
    // said that the word is a form of a five-step verb, the reading is not compared
    let any_reading = t.pos.conj_type().starts_with("五段");
    let godan = y
        .lookup(&surface)
        .iter()
        .filter(|e| (any_reading || e.reading == reading) && crate::ja::morph::Pos::parse(y.pos(e.left)).is("動詞", "自立") && crate::ja::morph::Pos::parse(y.pos(e.left)).conj_type().starts_with("五段"))
        .map(|e| e.cost)
        .min();
    let Some(godan) = godan else { return false };
    let own = y
        .lookup(&format!("{}る", t.surface))
        .iter()
        .filter(|e| e.reading == format!("{}る", t.reading))
        .map(|e| e.cost)
        .min()
        .unwrap_or(u16::MAX);
    own.saturating_sub(godan) >= POTENTIAL_MARGIN
}

pub fn findings(y: &Yomi, toks: &[Tok]) -> Vec<Finding> {
    let mut out = Vec::new();
    for i in 0..toks.len() {
        let t = &toks[i];
        // 読め + れる: the potential of a five-step verb (読む, 書く, 行く) with the suffix れる
        // once more. The word meant is 読める, so the suffix is taken away, not changed to られる.
        if t.pos.major() == "動詞" {
            let ends_e = t.surface.chars().last().is_some_and(|c| u_row(c).is_some());
            let potential = ends_e
                && ((t.pos.conj_type().starts_with("五段") && t.pos.conj_form() == "仮定形" && is_godan_potential(y, t))
                    || (t.pos.is("動詞", "自立") && t.pos.conj_type() == "一段" && matches!(t.pos.conj_form(), "未然形" | "連用形") && is_godan_potential(y, t)));
            if let Some(n) = toks.get(i + 1).filter(|n| potential && n.pos.is("動詞", "接尾") && n.pos.base() == "れる" && n.surface.starts_with('れ') && n.at == t.end) {
                let follow = toks.get(i + 2).filter(|f| f.at == n.end && follows(f));
                let cand = match (n.surface, follow) {
                    ("れる", _) => Some(format!("{}る", t.surface)),
                    (_, Some(f)) => Some(format!("{}{}", t.surface, f.surface)),
                    _ => None,
                };
                if let Some(cand) = cand {
                    let found = format!("{}{}{}", t.surface, n.surface, follow.filter(|_| n.surface != "れる").map_or("", |f| f.surface));
                    out.push(grammar(found, cand, t.at));
                    continue;
                }
            }
            // 続け + れる: the dictionary reads 続け as a form of 続く, but 続ける is a one-step verb
            // too (a pair of an intransitive and a transitive verb), so this is the ら抜き of 続けられる
            if ends_e && t.pos.conj_type().starts_with("五段") && t.pos.conj_form() == "仮定形" && !potential {
                let verb = format!("{}る", t.surface);
                let one_step = y.lookup(&verb).iter().any(|e| {
                    let p = crate::ja::morph::Pos::parse(y.pos(e.left));
                    p.is("動詞", "自立") && p.conj_type() == "一段"
                });
                if let Some(n) = toks.get(i + 1).filter(|n| one_step && n.pos.is("動詞", "接尾") && n.pos.base() == "れる" && n.surface.starts_with('れ') && n.at == t.end) {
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
        }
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
    fn an_extra_re_after_a_potential_is_taken_away() {
        assert_eq!(run("読めれる"), vec![("読めれる".to_string(), "読める".to_string())]);
        assert_eq!(run("読めれない"), vec![("読めれない".to_string(), "読めない".to_string())]);
    }

    #[test]
    fn a_dropped_ra_of_a_verb_with_a_five_step_partner_is_still_found() {
        for (w, c) in [("続けれる", "続けられる"), ("届けれる", "届けられる"), ("開けれる", "開けられる"), ("向けれる", "向けられる"), ("決めれる", "決められる"), ("閉めれる", "閉められる")] {
            assert_eq!(run(w), vec![(w.to_string(), c.to_string())], "{w}");
        }
    }

    #[test]
    fn words_that_end_in_re_of_their_own_are_not_found() {
        for w in ["読める", "入れる", "晴れる", "忘れる", "流れる"] {
            assert!(run(w).is_empty(), "{w}");
        }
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
