//! Where a word starts and ends in a text, for double-click selection and for
//! Ctrl+Left / Ctrl+Right.
//!
//! Japanese has no spaces between words, so the rule has two parts:
//!
//! * Outside Japanese letters (hiragana, katakana, kanji), a word ends where the kind of
//!   character changes: letters and digits, other letters, symbols. White space is a
//!   kind of its own (see [`char_class`]). This is the rule without a dictionary.
//! * Inside a run of Japanese letters, a word is a word of the reading dictionary
//!   (`ja::morph::tokens`), as the dictionary splits the sentence. 東京都庁舎 is 東京都 and
//!   庁舎, a particle is a word (を), and an inflected word keeps its okurigana (読む, not
//!   読 and む). The dictionary splits a verb from its auxiliaries (読ま and ない), and the
//!   split is kept. Kanji that the dictionary does not know stay together as one word.
//!
//! Neither Word nor Excel documents how they split Japanese text, so this rule follows
//! the dictionary and not an observed behaviour of those programs.
//!
//! The dictionary is searched one sentence at a time (up to 。, ！, ？ or a line break) and
//! the answer is kept per sentence text, so a key press in a long paragraph analyses the
//! one sentence that the caret is in, and only the first time.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex};

use crate::ja::{morph, yomi};

/// The kind of a character for word boundaries: letters and digits, hiragana, katakana,
/// kanji and other letters, symbols. White space is class 0.
pub fn char_class(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if c.is_ascii_alphanumeric() || c == '_' {
        1
    } else if ('ぁ'..='ゖ').contains(&c) {
        2
    } else if ('ァ'..='ヶ').contains(&c) || c == 'ー' {
        3
    } else if c.is_alphabetic() {
        4
    } else {
        5
    }
}

/// Hiragana, katakana, the long vowel mark and kanji: the letters that the dictionary splits.
pub fn is_japanese(c: char) -> bool {
    matches!(char_class(c), 2 | 3) || yomi::is_kanji(c)
}

/// A sentence ends after one of these.
fn is_stop(c: char) -> bool {
    matches!(c, '。' | '\n' | '!' | '?' | '！' | '？')
}

/// The byte range of the sentence that holds the character at `pos` (`pos` may be the length
/// of the text: the sentence is then the last one). A stop character belongs to the sentence
/// that it ends.
pub fn sentence(text: &str, pos: usize) -> Range<usize> {
    let pos = pos.min(text.len());
    let start = text[..pos]
        .char_indices()
        .rev()
        .find(|(_, c)| is_stop(*c))
        .map_or(0, |(i, c)| i + c.len_utf8());
    // a character at `pos` that is itself a stop ends this sentence
    let end = text[pos..]
        .char_indices()
        .find(|(_, c)| is_stop(*c))
        .map_or(text.len(), |(i, c)| pos + i + c.len_utf8());
    start..end
}

/// The word starts inside `seg` (byte offsets, ascending, never 0), judged by `dict` for the
/// pairs of Japanese letters and by [`char_class`] for the other pairs.
pub fn breaks_with(dict: Option<&yomi::Yomi>, seg: &str) -> Vec<usize> {
    let toks = dict.and_then(|y| morph::tokens(y, seg));
    // byte offsets where a dictionary word starts
    let mut cuts: Vec<usize> = Vec::new();
    if let Some(toks) = &toks {
        let mut prev_known = true;
        for t in toks {
            // kanji that the dictionary does not know stay together
            if t.bytes.start > 0 && (t.known || prev_known) {
                cuts.push(t.bytes.start);
            }
            prev_known = t.known;
        }
    }
    let mut out = Vec::new();
    let mut prev: Option<char> = None;
    for (i, c) in seg.char_indices() {
        if let Some(p) = prev {
            let brk = if toks.is_some() && is_japanese(p) && is_japanese(c) {
                cuts.binary_search(&i).is_ok()
            } else {
                char_class(p) != char_class(c)
            };
            if brk {
                out.push(i);
            }
        }
        prev = Some(c);
    }
    out
}

const CACHE_MAX: usize = 4096;

fn cache() -> &'static Mutex<HashMap<String, Arc<Vec<usize>>>> {
    static C: std::sync::OnceLock<Mutex<HashMap<String, Arc<Vec<usize>>>>> = std::sync::OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

/// [`breaks_with`] for the installed dictionary. The answer with a dictionary is kept
/// per sentence text; without one the class rule is cheap and is not kept (so a
/// dictionary that is installed later is used at once).
pub fn breaks(seg: &str) -> Arc<Vec<usize>> {
    // a sentence without Japanese letters has nothing to ask the dictionary
    if !seg.chars().any(is_japanese) {
        return Arc::new(breaks_with(None, seg));
    }
    let Some(y) = yomi::global().filter(|y| y.has_pos()) else {
        return Arc::new(breaks_with(None, seg));
    };
    if let Some(v) = cache().lock().unwrap_or_else(|e| e.into_inner()).get(seg) {
        return v.clone();
    }
    let v = Arc::new(breaks_with(Some(y), seg));
    let mut c = cache().lock().unwrap_or_else(|e| e.into_inner());
    if c.len() >= CACHE_MAX {
        c.clear();
    }
    c.insert(seg.to_string(), v.clone());
    v
}

/// Answers "does a word start at this byte?" for one text, reusing the sentence that the
/// last question was in.
pub struct Starts<'a> {
    text: &'a str,
    seg: Range<usize>,
    breaks: Arc<Vec<usize>>,
}

impl<'a> Starts<'a> {
    pub fn new(text: &'a str) -> Starts<'a> {
        Starts { text, seg: 0..0, breaks: Arc::new(Vec::new()) }
    }

    /// Whether a word starts at byte `i` (a character boundary). The start and the end of the
    /// text are boundaries of words.
    pub fn is_start(&mut self, i: usize) -> bool {
        if i == 0 || i >= self.text.len() {
            return true;
        }
        if !self.seg.contains(&i) {
            self.seg = sentence(self.text, i);
            self.breaks = breaks(&self.text[self.seg.clone()]);
        }
        if i == self.seg.start {
            // a sentence starts after a stop character: the kind of character decides
            let p = self.text[..i].chars().next_back().unwrap();
            let c = self.text[i..].chars().next().unwrap();
            return char_class(p) != char_class(c);
        }
        self.breaks.binary_search(&(i - self.seg.start)).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ja::morph::tests::dict;

    /// `text` with a bar at every word start
    fn split(dict: Option<&yomi::Yomi>, text: &str) -> String {
        let mut o = String::new();
        let mut last = 0;
        for i in breaks_with(dict, text) {
            o += &text[last..i];
            o.push('|');
            last = i;
        }
        o + &text[last..]
    }

    #[test]
    fn without_a_dictionary_a_word_ends_where_the_kind_of_character_changes() {
        assert_eq!(split(None, "資料を送る"), "資料|を|送|る");
        assert_eq!(split(None, "Excel の表"), "Excel| |の|表");
    }

    #[test]
    fn a_dictionary_word_keeps_its_okurigana_and_a_particle_is_a_word() {
        let y = Some(dict());
        assert_eq!(split(y, "資料を送る"), "資料|を|送る");
        assert_eq!(split(y, "資料の書類"), "資料|の|書類");
    }

    #[test]
    fn auxiliaries_are_words_of_their_own() {
        let y = Some(dict());
        assert_eq!(split(y, "見ない"), "見|ない");
        assert_eq!(split(y, "食べない"), "食べ|ない");
    }

    #[test]
    fn outside_japanese_letters_the_kind_of_character_still_decides() {
        let y = Some(dict());
        assert_eq!(split(y, "Excel の資料を送る"), "Excel| |の|資料|を|送る");
        assert_eq!(split(y, "ab12 資料、送る"), "ab12| |資料|、|送る");
    }

    #[test]
    fn kanji_that_the_dictionary_does_not_know_stay_together() {
        let y = Some(dict());
        // 丸亀 and 城 are not in the test dictionary
        assert_eq!(split(y, "丸亀城を送る"), "丸亀城|を|送る");
    }

    #[test]
    fn a_sentence_is_found_around_a_position() {
        let t = "あい。うえお\nかき";
        assert_eq!(sentence(t, 0), 0..t.find('う').unwrap());
        assert_eq!(sentence(t, t.find('え').unwrap()), t.find('う').unwrap()..t.find('か').unwrap());
        assert_eq!(sentence(t, t.len()), t.find('か').unwrap()..t.len());
    }

    #[test]
    fn starts_answer_across_sentences() {
        let t = "あい。うえお";
        let mut s = Starts::new(t);
        assert!(s.is_start(0));
        assert!(!s.is_start(3), "あ and い are both hiragana");
        assert!(s.is_start(6), "after 。");
        assert!(s.is_start(t.len()));
    }

    fn real() -> Option<&'static yomi::Yomi> {
        let y = yomi::global().filter(|y| y.has_pos());
        if y.is_none() {
            eprintln!("the reading dictionary is not installed: skipped");
        }
        y
    }

    #[test]
    fn real_dictionary_splits_words() {
        let Some(y) = real() else { return };
        let y = Some(y);
        assert_eq!(split(y, "報告書を読む"), "報告書|を|読む");
        assert_eq!(split(y, "確認しました"), "確認|し|まし|た");
        assert_eq!(split(y, "Excel の表を開く"), "Excel| |の|表|を|開く");
        assert_eq!(split(y, "読まない本"), "読ま|ない|本");
    }

    #[test]
    fn real_dictionary_a_long_paragraph_is_fast_after_the_first_analysis() {
        let Some(_) = real() else { return };
        let s = "東京都庁舎の確認を行い、報告書を読んで資料を送りました。";
        let text = s.repeat(10_000 / s.chars().count() + 1);
        let walk = |text: &str| {
            let mut st = Starts::new(text);
            let mut n = 0;
            for (i, _) in text.char_indices() {
                if st.is_start(i) {
                    n += 1;
                }
            }
            n
        };
        let t0 = std::time::Instant::now();
        let n = walk(&text);
        let first = t0.elapsed();
        let t1 = std::time::Instant::now();
        assert_eq!(walk(&text), n);
        let again = t1.elapsed();
        eprintln!("{} chars: first {first:?}, again {again:?}", text.chars().count());
        assert!(again.as_millis() < 50, "{again:?}");
    }
}
