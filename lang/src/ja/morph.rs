//! A word list of a text with the part of speech of each word.
//!
//! The words and their parts of speech come from the Mozc dictionary through
//! the Viterbi search of [`Yomi::parts`]. The proofreading rules that need a
//! part of speech (`kokuyo`, `grammar`, `variants`, `conversion`) read
//! this list instead of the raw search result.

use std::ops::Range;

use super::yomi::{self, Yomi};

/// The part of speech of Mozc (`id.def`): `品詞,細分類1,細分類2,細分類3,活用型,活用形,原形`.
/// A field that the dictionary leaves open is `*`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Pos<'a> {
    f: [&'a str; 7],
}

impl<'a> Pos<'a> {
    pub fn parse(s: &'a str) -> Pos<'a> {
        let mut f = [""; 7];
        for (i, x) in s.split(',').take(7).enumerate() {
            f[i] = if x == "*" { "" } else { x };
        }
        Pos { f }
    }
    /// 名詞, 動詞, 助詞 ...
    pub fn major(&self) -> &'a str {
        self.f[0]
    }
    /// 非自立, 接尾, 格助詞 ...
    pub fn sub(&self) -> &'a str {
        self.f[1]
    }
    /// 一段, 五段・カ行促音便 ...
    pub fn conj_type(&self) -> &'a str {
        self.f[4]
    }
    /// 未然形, 連用形, 基本形, 仮定形 ...
    pub fn conj_form(&self) -> &'a str {
        self.f[5]
    }
    /// The base form where the dictionary has one (empty otherwise)
    pub fn base(&self) -> &'a str {
        self.f[6]
    }
    pub fn is(&self, major: &str, sub: &str) -> bool {
        self.f[0] == major && self.f[1] == sub
    }
}

/// One word of a text.
#[derive(Debug, Clone)]
pub struct Tok<'a> {
    /// Position of the first character in the text (characters, not bytes)
    pub at: usize,
    /// Position after the last character, in characters
    pub end: usize,
    pub bytes: Range<usize>,
    pub surface: &'a str,
    /// In hiragana. Empty for a kanji the dictionary does not know
    pub reading: String,
    pub known: bool,
    pub left: u16,
    pub right: u16,
    pub pos: Pos<'a>,
}

impl Tok<'_> {
    pub fn has_kanji(&self) -> bool {
        self.surface.chars().any(yomi::is_kanji)
    }
    pub fn chars(&self) -> usize {
        self.end - self.at
    }
}

/// Where a sentence ends. A text is cut here so that the search stays small.
fn is_stop(c: char) -> bool {
    matches!(c, '。' | '\n' | '!' | '?' | '！' | '？')
}

/// The words of `text`, in order. `None` if the dictionary has no part of
/// speech table (an older file).
pub fn tokens<'a>(y: &'a Yomi, text: &'a str) -> Option<Vec<Tok<'a>>> {
    if !y.has_pos() {
        return None;
    }
    let mut out: Vec<Tok<'a>> = Vec::new();
    let mut start = 0usize; // byte
    let mut char_at = 0usize; // chars before `start`
    while start < text.len() {
        // one sentence: up to and including the stop
        let mut end = text.len();
        for (i, c) in text[start..].char_indices() {
            if is_stop(c) {
                end = start + i + c.len_utf8();
                break;
            }
        }
        let chunk = &text[start..end];
        let mut cpos = char_at;
        let mut last_byte = 0usize;
        for p in y.parts(chunk) {
            // pieces cover the chunk, so the characters between are counted once
            cpos += chunk[last_byte..p.range.start].chars().count();
            let n = chunk[p.range.clone()].chars().count();
            let b = start + p.range.start..start + p.range.end;
            out.push(Tok {
                at: cpos,
                end: cpos + n,
                surface: &text[b.clone()],
                bytes: b,
                reading: p.reading,
                known: p.known,
                left: p.left,
                right: p.right,
                pos: Pos::parse(y.pos(p.left)),
            });
            cpos += n;
            last_byte = p.range.end;
        }
        char_at += chunk.chars().count();
        start = end;
    }
    Some(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::ja::yomi::build::Builder;
    use std::sync::OnceLock;

    /// Ids of the test dictionary
    pub(crate) const NOUN: u16 = 1;
    pub(crate) const PARTICLE: u16 = 2;
    pub(crate) const SYMBOL: u16 = 3;
    pub(crate) const FORMAL: u16 = 4; // 名詞,非自立 (こと)
    pub(crate) const V_MIZEN: u16 = 5; // 動詞 一段 未然形
    pub(crate) const V_BASE: u16 = 6; // 動詞 一段 基本形
    pub(crate) const SUFFIX_RERU: u16 = 7; // 動詞,接尾 れる
    pub(crate) const SUFFIX_RARERU: u16 = 8; // 動詞,接尾 られる
    pub(crate) const V_AUX: u16 = 9; // 動詞,非自立 (ください)
    pub(crate) const ADJ: u16 = 10; // 形容詞 自立
    pub(crate) const CONJ: u16 = 11; // 接続詞
    pub(crate) const V5_BASE: u16 = 12; // 動詞 五段 基本形
    pub(crate) const V_RENYOU: u16 = 13; // 動詞 一段 連用形
    pub(crate) const TAIL_NAI: u16 = 15; // 助動詞 ない
    pub(crate) const SA_NOUN: u16 = 16; // 名詞,サ変接続
    pub(crate) const NA_STEM: u16 = 17; // 名詞,形容動詞語幹
    pub(crate) const DA: u16 = 18; // 助動詞 だ (な)
    pub(crate) const N: usize = 19;

    pub(crate) const DEFS: &str = "0 BOS/EOS,*,*,*,*,*,*\n\
        1 名詞,一般,*,*,*,*,*\n\
        2 助詞,格助詞,一般,*,*,*,*\n\
        3 記号,一般,*,*,*,*,*\n\
        4 名詞,非自立,一般,*,*,*,こと\n\
        5 動詞,自立,*,*,一段,未然形,*\n\
        6 動詞,自立,*,*,一段,基本形,*\n\
        7 動詞,接尾,*,*,一段,未然形,れる\n\
        8 動詞,接尾,*,*,一段,基本形,られる\n\
        9 動詞,非自立,*,*,五段・ラ行特殊,命令ｉ,下さる\n\
        10 形容詞,自立,*,*,形容詞・アウオ段,基本形,*\n\
        11 接続詞,*,*,*,*,*,*\n\
        12 動詞,自立,*,*,五段動詞,基本形,*\n\
        13 動詞,自立,*,*,一段,連用形,*\n\
        14 副詞,一般,*,*,*,*,*\n\
        15 助動詞,*,*,*,特殊・ナイ,基本形,ない\n\
        16 名詞,サ変接続,*,*,*,*,*\n\
        17 名詞,形容動詞語幹,*,*,*,*,*\n\
        18 助動詞,*,*,*,特殊・ダ,体言接続,だ\n";

    /// Words for the proofreading tests: (surface, reading, id, cost).
    pub(crate) const WORDS: &[(&str, &str, u16, u16)] = &[
        ("の", "の", PARTICLE, 100),
        ("が", "が", PARTICLE, 100),
        ("を", "を", PARTICLE, 100),
        ("に", "に", PARTICLE, 100),
        ("は", "は", PARTICLE, 100),
        ("で", "で", PARTICLE, 100),
        ("て", "て", PARTICLE, 100),
        ("と", "と", PARTICLE, 100),
        ("ない", "ない", TAIL_NAI, 1500),
        ("事", "こと", FORMAL, 3000),
        ("事", "じ", NOUN, 6000),
        ("事件", "じけん", NOUN, 3000),
        ("時", "とき", FORMAL, 3000),
        ("為", "ため", FORMAL, 3000),
        ("物", "もの", FORMAL, 3000),
        ("所", "ところ", FORMAL, 3000),
        ("見", "み", V_MIZEN, 3000),
        ("食べ", "たべ", V_MIZEN, 3000),
        ("れる", "れる", SUFFIX_RERU, 1000),
        ("れ", "れ", SUFFIX_RERU, 1000),
        ("られる", "られる", SUFFIX_RARERU, 1000),
        ("見る", "みる", V_BASE, 3000),
        ("食べる", "たべる", V_BASE, 3000),
        ("続け", "つづけ", V_MIZEN, 3000),
        ("続ける", "つづける", V_BASE, 1000),
        ("続く", "つづく", V5_BASE, 1500),
        ("届け", "とどけ", V_MIZEN, 3000),
        ("届ける", "とどける", V_BASE, 3000),
        ("届く", "とどく", V5_BASE, 1500),
        ("開け", "あけ", V_MIZEN, 3000),
        ("開ける", "あける", V_BASE, 3000),
        ("向け", "むけ", V_MIZEN, 3000),
        ("向ける", "むける", V_BASE, 3000),
        ("向く", "むく", V5_BASE, 1500),
        ("決め", "きめ", V_MIZEN, 3000),
        ("決める", "きめる", V_BASE, 3000),
        ("閉め", "しめ", V_MIZEN, 3000),
        ("閉める", "しめる", V_BASE, 3000),
        ("読め", "よめ", V_MIZEN, 2000),
        ("読む", "よむ", V5_BASE, 1500),
        ("読める", "よめる", V_BASE, 3000),
        ("入れ", "いれ", V_MIZEN, 3000),
        ("入る", "いる", V5_BASE, 3000),
        ("入れる", "いれる", V_BASE, 3300),
        ("晴れる", "はれる", V_BASE, 3000),
        ("忘れる", "わすれる", V_BASE, 3000),
        ("流れる", "ながれる", V_BASE, 3000),
        ("来る", "くる", V_BASE, 2000),
        ("優る", "すぐる", V_BASE, 5000),
        ("優れる", "すぐれる", V_BASE, 3000),
        ("来れる", "これる", V_BASE, 3000),
        ("切る", "きる", V5_BASE, 3000),
        ("切れる", "きれる", V_BASE, 3000),
        ("出来る", "できる", V_BASE, 3000),
        ("できる", "できる", V_BASE, 3000),
        ("下さい", "ください", V_AUX, 3000),
        ("ください", "ください", V_AUX, 3000),
        ("確認", "かくにん", SA_NOUN, 3000),
        ("する", "する", V_BASE, 3000),
        ("し", "し", V_RENYOU, 3000),
        ("良い", "よい", ADJ, 3000),
        ("又は", "または", CONJ, 2000),
        ("又", "また", CONJ, 3500),
        ("また", "また", CONJ, 3000),
        ("提出", "ていしゅつ", SA_NOUN, 3000),
        ("期限", "きげん", NOUN, 3000),
        ("期", "き", NOUN, 6000),
        ("眼", "め", NOUN, 6000),
        ("以外", "いがい", NOUN, 3000),
        ("意外", "いがい", NA_STEM, 3000),
        ("な", "な", DA, 100),
        ("子供", "こども", NOUN, 3000),
        ("子ども", "こども", NOUN, 3000),
        ("綺麗", "きれい", NOUN, 3000),
        ("きれい", "きれい", NOUN, 3000),
        ("問合せ", "といあわせ", NOUN, 3000),
        ("問い合わせ", "といあわせ", NOUN, 3000),
        ("置換", "ちかん", SA_NOUN, 3000),
        ("置き換え", "おきかえ", NOUN, 3000),
        ("私", "わたし", NOUN, 3000),
        ("わたし", "わたし", NOUN, 3000),
        ("資料", "しりょう", NOUN, 3000),
        ("送る", "おくる", V5_BASE, 3000),
        ("書類", "しょるい", NOUN, 3000),
        ("書", "しょ", NOUN, 6000),
        ("類", "るい", NOUN, 6000),
        ("田中", "たなか", NOUN, 3000),
        ("会議", "かいぎ", SA_NOUN, 3000),
        ("会", "かい", NOUN, 6000),
        ("議", "ぎ", NOUN, 6000),
        ("行う", "おこなう", V5_BASE, 3000),
        ("保証", "ほしょう", SA_NOUN, 3000),
        ("保障", "ほしょう", SA_NOUN, 3000),
        ("補償", "ほしょう", SA_NOUN, 3000),
        ("社会", "しゃかい", NOUN, 3000),
        ("関心", "かんしん", SA_NOUN, 3000),
        ("感心", "かんしん", SA_NOUN, 3000),
        ("制度", "せいど", NOUN, 3000),
        ("を", "を", PARTICLE, 100),
    ];

    /// The dictionary of the tests. Every pair of ids costs 1000 to connect,
    /// except that nothing costs to end the text and a particle cannot start it.
    pub(crate) fn dict() -> &'static Yomi {
        static D: OnceLock<Yomi> = OnceLock::new();
        D.get_or_init(|| {
            let mut b = Builder::new();
            for (s, r, id, c) in WORDS {
                b.add(r, *id, *id, *c, s);
            }
            b.set_pos_table(DEFS);
            let mut m = vec![1000u16; N * N];
            for r in 0..N {
                m[r * N] = 0;
            }
            m[PARTICLE as usize] = 8000;
            // な after a noun that takes な is cheap, after a plain noun it is not
            m[NA_STEM as usize * N + DA as usize] = 200;
            m[NOUN as usize * N + DA as usize] = 3000;
            Yomi::from_bytes(b.finish(&m, N, NOUN, SYMBOL, "test").unwrap()).unwrap()
        })
    }

    #[test]
    fn tokens_carry_the_part_of_speech_and_char_positions() {
        let y = dict();
        let text = "資料を送る。事件の事";
        let t = tokens(y, text).unwrap();
        let s: Vec<(&str, usize, &str)> = t.iter().map(|x| (x.surface, x.at, x.pos.major())).collect();
        assert_eq!(s[0], ("資料", 0, "名詞"));
        assert_eq!(s[1], ("を", 2, "助詞"));
        assert_eq!(s[2], ("送る", 3, "動詞"));
        let last = t.last().unwrap();
        assert_eq!((last.surface, last.at), ("事", 9));
        assert!(last.pos.is("名詞", "非自立"), "{:?}", last.pos);
    }

    #[test]
    fn a_dictionary_without_the_table_gives_no_tokens() {
        let mut b = Builder::new();
        b.add("あ", 1, 1, 100, "亜");
        let y = Yomi::from_bytes(b.finish(&[0; 4], 2, 1, 1, "t").unwrap()).unwrap();
        assert!(tokens(&y, "亜").is_none());
    }

    #[test]
    fn pos_fields() {
        let p = Pos::parse("動詞,自立,*,*,一段,未然形,*");
        assert_eq!((p.major(), p.sub(), p.conj_type(), p.conj_form(), p.base()), ("動詞", "自立", "一段", "未然形", ""));
    }
}
