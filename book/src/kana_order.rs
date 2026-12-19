//! The order of Japanese readings for a sort that uses the phonetic guide.
//!
//! No written rule of Excel's was at hand, so this follows the Japanese collation of
//! JIS X 4061 (the dictionary order of kana), in four passes. Each pass breaks the ties of the
//! one before:
//!
//! 1. The kana in the order of the syllabary (あいうえお, かきくけこ ...) with the voiced marks
//!    and the small size ignored, and hiragana equal to katakana. The long vowel mark ー counts as
//!    the vowel of the kana before it.
//! 2. Plain before voiced (か, が) before half-voiced (は, ぱ).
//! 3. Full size before small (つ, っ), and a kana before the long vowel mark that stands for it.
//! 4. Hiragana before katakana.
//!
//! Other characters come before the kana by their code, and kanji and the rest after them. The
//! reading of a cell is in katakana, so a column of readings only needs passes 1 to 3.

/// The syllabary in dictionary order. The index is the weight of the kana.
const SYLLABARY: &str = "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわゐゑをん";
const VOICED: &str = "がぎぐげござじずぜぞだぢづでどばびぶべぼゔ";
const VOICED_BASE: &str = "かきくけこさしすせそたちつてとはひふへほう";
const HALF: &str = "ぱぴぷぺぽ";
const HALF_BASE: &str = "はひふへほ";
const SMALL: &str = "ぁぃぅぇぉっゃゅょゎゕゖ";
const SMALL_BASE: &str = "あいうえおつやゆよわかけ";
/// The vowel (あいうえお) of each kana of the syllabary, by its index
const VOWEL_OF: [usize; 48] = [
    0, 1, 2, 3, 4, // あ行
    0, 1, 2, 3, 4, // か行
    0, 1, 2, 3, 4, // さ行
    0, 1, 2, 3, 4, // た行
    0, 1, 2, 3, 4, // な行
    0, 1, 2, 3, 4, // は行
    0, 1, 2, 3, 4, // ま行
    0, 2, 4, // や行
    0, 1, 2, 3, 4, // ら行
    0, 1, 3, 4, // わ行(わゐゑを)
    0, // ん has no vowel (the mark after it is not read as one)
];

/// A sort key of a text: compares as the dictionary order of its kana
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct KanaKey {
    primary: Vec<u32>,
    voicing: Vec<u8>,
    size: Vec<u8>,
    script: Vec<u8>,
}

fn index_in(table: &str, c: char) -> Option<usize> {
    table.chars().position(|x| x == c)
}

/// What is known of a kana: its index in the syllabary, voicing (0 plain, 1 voiced, 2 half-voiced)
/// and whether it is small. `None` for a character that is not a kana.
fn kana_parts(h: char) -> Option<(usize, u8, bool)> {
    let (base, voicing, small) = if let Some(i) = index_in(VOICED, h) {
        (VOICED_BASE.chars().nth(i)?, 1, false)
    } else if let Some(i) = index_in(HALF, h) {
        (HALF_BASE.chars().nth(i)?, 2, false)
    } else if let Some(i) = index_in(SMALL, h) {
        (SMALL_BASE.chars().nth(i)?, 0, true)
    } else {
        (h, 0, false)
    };
    Some((index_in(SYLLABARY, base)?, voicing, small))
}

/// Katakana to hiragana (ァ-ヶ), so one table serves both. The second value tells katakana.
fn to_hiragana(c: char) -> (char, bool) {
    match c as u32 {
        0x30A1..=0x30F6 => (char::from_u32(c as u32 - 0x60).unwrap_or(c), true),
        _ => (c, false),
    }
}

/// The sort key of `s`. `fold_case` compares the letters of other scripts without regard to case.
pub fn kana_key(s: &str, fold_case: bool) -> KanaKey {
    let mut k = KanaKey { primary: Vec::new(), voicing: Vec::new(), size: Vec::new(), script: Vec::new() };
    // The index of the kana before, for the long vowel mark
    let mut before: Option<usize> = None;
    for c in s.chars() {
        // Full-width letters and digits count as the half-width ones
        let c = match c as u32 {
            0xFF01..=0xFF5E => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            0x3000 => ' ',
            _ => c,
        };
        if c == 'ー' {
            // ん has no vowel for the mark to repeat
            if let Some(i) = before.filter(|i| *i < 47) {
                k.primary.push(0x10000 + VOWEL_OF[i] as u32);
                k.voicing.push(0);
                k.size.push(2);
                k.script.push(0);
                continue;
            }
        }
        let (h, kata) = to_hiragana(c);
        if let Some((i, voicing, small)) = kana_parts(h) {
            k.primary.push(0x10000 + i as u32);
            k.voicing.push(voicing);
            k.size.push(small as u8);
            k.script.push(kata as u8);
            before = Some(i);
            continue;
        }
        before = None;
        let cp = if fold_case { c.to_lowercase().next().unwrap_or(c) as u32 } else { c as u32 };
        k.primary.push(if cp < 0x3400 { cp } else { 0x20000 + cp });
        k.voicing.push(0);
        k.size.push(0);
        k.script.push(0);
    }
    k
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(words: &[&str]) -> Vec<String> {
        let mut v: Vec<String> = words.iter().map(|s| s.to_string()).collect();
        v.sort_by_key(|s| kana_key(s, true));
        v
    }

    #[test]
    fn the_syllabary_is_in_dictionary_order() {
        assert_eq!(sorted(&["ワタナベ", "サイトウ", "アンドウ", "カトウ"]), ["アンドウ", "カトウ", "サイトウ", "ワタナベ"]);
    }

    #[test]
    fn voiced_and_small_kana_follow_the_plain_ones_after_the_first_pass() {
        // か < が < き: the voiced mark does not move a word away from its plain kana
        assert_eq!(sorted(&["きた", "がか", "かか", "かが"]), ["かか", "かが", "がか", "きた"]);
        // つ < っ, and both before て
        assert_eq!(sorted(&["って", "つて", "つう"]), ["つう", "つて", "って"]);
        assert_eq!(sorted(&["バカ", "ハカ", "パカ"]), ["ハカ", "バカ", "パカ"]);
    }

    #[test]
    fn the_long_vowel_mark_counts_as_the_vowel_before_it() {
        assert_eq!(sorted(&["コーヒ", "コオヒ", "コウヒ"]), ["コウヒ", "コオヒ", "コーヒ"].map(String::from));
    }

    #[test]
    fn hiragana_comes_before_katakana_when_all_else_is_equal() {
        assert_eq!(sorted(&["ニホン", "にほん"]), ["にほん", "ニホン"]);
    }
}
