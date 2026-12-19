//! Japanese. A dictionary alone cannot find a wrong conversion such as
//! 以外 for 意外, because both are valid words. What can be checked without a
//! model is checked by lists and rules: notation variants (`notation`),
//! repeated expressions (`wording`) and okurigana (`okurigana`). Furigana
//! candidates come from the Mozc reading dictionary (`dict`, `yomi`).

pub mod aozora;
pub mod conversion;
pub mod dict;
pub mod furigana;
pub mod grammar;
pub mod kokuyo;
pub mod morph;
pub mod notation;
pub mod okurigana;
pub mod typed;
pub mod variants;
pub mod wording;
pub mod yomi;

use crate::{Language, Target};

pub struct Japanese;

impl Language for Japanese {
    fn tag(&self) -> &'static str {
        "ja"
    }

    fn name(&self) -> &'static str {
        "日本語"
    }

    /// **足りない。** 誤変換は辞書に有る語になる
    fn dictionary_suffices(&self) -> bool {
        false
    }

    fn detect(&self, text: &str) -> bool {
        text.chars().any(|c| {
            let u = c as u32;
            (0x3040..=0x30FF).contains(&u) || (0x4E00..=0x9FFF).contains(&u)
        })
    }

    /// 漢字の連なりを拾う。**どれに振るかは決め打ちしない** — 候補を出して、選ぶのは人。
    fn reading_targets(&self, text: &str) -> Vec<Target> {
        let is_kanji = |c: char| {
            let u = c as u32;
            (0x4E00..=0x9FFF).contains(&u) || u == 0x3005
        };
        let mut out = Vec::new();
        let mut cur = String::new();
        let mut start = 0usize;
        for (i, ch) in text.chars().enumerate() {
            if is_kanji(ch) {
                if cur.is_empty() {
                    start = i;
                }
                cur.push(ch);
            } else if !cur.is_empty() {
                out.push(Target { base: std::mem::take(&mut cur), at: start });
            }
        }
        if !cur.is_empty() {
            out.push(Target { base: cur, at: start });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kana_or_kanji_means_japanese() {
        assert!(Japanese.detect("これは"));
        assert!(Japanese.detect("漢字"));
        assert!(Japanese.detect("Radeon で動く"));
        assert!(!Japanese.detect("This is English."));
    }

    #[test]
    fn picks_kanji_runs() {
        let t = Japanese.reading_targets("その後、日本語を読む");
        let bases: Vec<&str> = t.iter().map(|x| x.base.as_str()).collect();
        assert_eq!(bases, vec!["後", "日本語", "読"], "{bases:?}");
        assert_eq!(t[0].at, 2, "位置がずれている");
    }

    #[test]
    fn no_kanji_no_targets() {
        assert!(Japanese.reading_targets("ひらがなだけ").is_empty());
    }
}
