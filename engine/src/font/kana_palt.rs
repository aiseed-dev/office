//! **Kana of a proportional font that this machine lacks** (DESIGN.adoc, decided 2026-10-31).
//!
//! Meiryo UI, MS UI Gothic, Yu Gothic UI, MS P Gothic and MS P Mincho give each kana its own
//! width. When a document names one of them and neither the font nor a substitute of equal
//! widths is here, the kana are laid out and drawn with the `palt` values of the substitute
//! face (GPOS single adjustment: placement and advance). Only hiragana, katakana and the long
//! vowel mark take them; punctuation and brackets stay full width. ODF documents are left
//! alone, and so is vertical text.
//!
//! The switch is a mark on the face name ([`PALT_MARK`]): whoever resolves a face for a docx,
//! an xlsx, an adoc or an md puts it on, and whoever measures or draws reads it.

use super::{embedded_family, norm, resolve};
use ttf_parser::gpos::{PositioningSubtable, SingleAdjustment};
use ttf_parser::opentype_layout::LayoutTable;
use ttf_parser::{Face, RawFace};

/// The mark on the name of a face whose kana take `palt`. It stands after the weight mark and
/// before the half-width and line marks
pub const PALT_MARK: &str = "#palt";

/// The families with proportional kana, as [`norm`] writes them. A name that begins with
/// `yugothicui` is one of the weights of Yu Gothic UI
const PROPORTIONAL_KANA: &[&str] =
    &["meiryoui", "msuigothic", "ＭＳUIゴシック", "ＭＳＵＩゴシック", "yugothicui", "mspgothic", "ＭＳＰゴシック", "mspmincho", "ＭＳＰ明朝"];

/// Hiragana, katakana and the long vowel mark. The middle dot and the double hyphen of the
/// katakana block are punctuation
pub fn is_kana(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{3096}' | '\u{309D}'..='\u{309F}' | '\u{30A1}'..='\u{30FA}'
        | '\u{30FC}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}')
}

fn has_proportional_kana(name: &str) -> bool {
    let key = norm(name);
    PROPORTIONAL_KANA.iter().any(|n| {
        let n = norm(n);
        key == n || (n == "yugothicui" && key.starts_with(&n))
    })
}

thread_local! {
    static SUPPRESSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// While it lives, [`kana_palt_wanted`] says no on this thread
pub struct NoKanaPalt(bool);

impl Drop for NoKanaPalt {
    fn drop(&mut self) {
        SUPPRESSED.with(|s| s.set(self.0));
    }
}

/// For work on an ODF file that goes through code shared with the other formats
pub fn without_kana_palt() -> NoKanaPalt {
    NoKanaPalt(SUPPRESSED.with(|s| s.replace(true)))
}

/// Whether the kana of text that names the font `name` take `palt`: the font has proportional
/// kana, this machine does not have it, and no substitute of equal widths is here. The answer
/// for a name is kept, as layout asks often
pub fn kana_palt_wanted(name: &str) -> bool {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static SEEN: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    if SUPPRESSED.with(|s| s.get()) {
        return false;
    }
    let name = super::plain_name(name);
    let seen = SEEN.get_or_init(Default::default);
    if let Some(v) = seen.lock().ok().and_then(|s| s.get(name).copied()) {
        return v;
    }
    let v = has_proportional_kana(name) && resolve(name).is_none() && embedded_family(name).is_none();
    if let Ok(mut s) = seen.lock() {
        s.insert(name.to_string(), v);
    }
    v
}

/// Whether a face name carries [`PALT_MARK`]
pub fn has_palt_mark(name: &str) -> bool {
    name.contains(PALT_MARK)
}

/// The name with the mark, when the font it names wants `palt`; else the name as it is.
/// For names that have no other mark, or only the weight mark
pub fn mark_kana_palt(name: &str) -> std::borrow::Cow<'_, str> {
    if !has_palt_mark(name) && kana_palt_wanted(name) {
        format!("{name}{PALT_MARK}").into()
    } else {
        name.into()
    }
}

/// The name without the mark
pub fn without_palt_mark(name: &str) -> String {
    name.replacen(PALT_MARK, "", 1)
}

/// The block the kana are in ([`is_kana`]): a table of this many entries begins at `FIRST_KANA`
const FIRST_KANA: u32 = 0x3041;
const KANA_SPAN: usize = 0x3200 - FIRST_KANA as usize;

/// **The `palt` of the kana of one face.** The values are read once for a face and shared, as
/// layout and drawing ask for every letter. It takes the face data, so that programs that read
/// fonts with another version of the parser can use it
#[derive(Clone)]
pub struct KanaPalt {
    /// (x placement, change of the x advance) from [`FIRST_KANA`] on
    values: std::sync::Arc<[(i16, i16)]>,
}

impl KanaPalt {
    /// `None` when the face has no `palt` feature (BIZ UD, Ume): nothing changes then
    pub fn of(face: &Face<'_>) -> Option<KanaPalt> {
        kept(face_key(face.raw_face()), || read_kana_palt(face))
    }

    /// [`KanaPalt::of`] the face number `index` of the data
    pub fn from_data(data: &[u8], index: u32) -> Option<KanaPalt> {
        kept(face_key(&RawFace::parse(data, index).ok()?), || read_kana_palt(&Face::parse(data, index).ok()?))
    }

    /// (x placement, change of the x advance) of the glyph of `ch`, in font units. Both are 0
    /// for a letter that is not kana
    pub fn adjustment(&self, ch: char) -> (i32, i32) {
        let at = u32::from(ch).checked_sub(FIRST_KANA).and_then(|i| self.values.get(i as usize));
        at.map_or((0, 0), |&(shift, change)| (i32::from(shift), i32::from(change)))
    }
}

/// The values of a face that was read before, else those `read` gives
fn kept(key: u64, read: impl FnOnce() -> Option<KanaPalt>) -> Option<KanaPalt> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static KEPT: OnceLock<Mutex<HashMap<u64, Option<KanaPalt>>>> = OnceLock::new();
    let kept = KEPT.get_or_init(Default::default);
    if let Some(v) = kept.lock().ok().and_then(|k| k.get(&key).cloned()) {
        return v;
    }
    let v = read();
    if let Ok(mut k) = kept.lock() {
        k.insert(key, v.clone());
    }
    v
}

/// What tells a face from any other: the table directory holds the checksum, the place and the
/// length of every table
fn face_key(face: &RawFace<'_>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    face.data.len().hash(&mut h);
    for r in face.table_records {
        (r.tag.0, r.check_sum, r.offset, r.length).hash(&mut h);
    }
    h.finish()
}

fn read_kana_palt(face: &Face<'_>) -> Option<KanaPalt> {
    let gpos = face.tables().gpos?;
    let palt = ttf_parser::Tag::from_bytes(b"palt");
    let mut lookups: Vec<u16> = Vec::new();
    for i in 0..gpos.features.len() {
        let Some(f) = gpos.features.get(i).filter(|f| f.tag == palt) else { continue };
        for li in f.lookup_indices {
            if !lookups.contains(&li) {
                lookups.push(li);
            }
        }
    }
    if lookups.is_empty() {
        return None;
    }
    let value = |i: usize| {
        let glyph = char::from_u32(FIRST_KANA + i as u32).filter(|c| is_kana(*c)).and_then(|c| face.glyph_index(c));
        glyph.and_then(|g| single_adjustment(&gpos, &lookups, g)).unwrap_or((0, 0))
    };
    Some(KanaPalt { values: (0..KANA_SPAN).map(value).collect() })
}

/// The value of the first lookup that covers the glyph: the lookups of the languages of a face
/// repeat one another
fn single_adjustment(gpos: &LayoutTable<'_>, lookups: &[u16], glyph: ttf_parser::GlyphId) -> Option<(i16, i16)> {
    for li in lookups {
        let Some(lookup) = gpos.lookups.get(*li) else { continue };
        for si in 0..lookup.subtables.len() {
            let Some(PositioningSubtable::Single(single)) = lookup.subtables.get::<PositioningSubtable>(si) else {
                continue;
            };
            let value = match single {
                SingleAdjustment::Format1 { coverage, value } => coverage.get(glyph).map(|_| value),
                SingleAdjustment::Format2 { coverage, values } => coverage.get(glyph).and_then(|i| values.get(i)),
            };
            if let Some(v) = value {
                return Some((v.x_placement, v.x_advance));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Japanese face of this machine that has `palt`, if any
    fn palt_face() -> Option<std::sync::Arc<Vec<u8>>> {
        ["Noto Sans CJK JP", "Noto Serif CJK JP"].iter().find_map(|n| {
            let data = super::super::load_arc(resolve(n)?).ok()?;
            KanaPalt::of(&Face::parse(&data, 0).ok()?)?;
            Some(data)
        })
    }

    #[test]
    fn kana_are_the_letters_and_the_long_vowel_mark() {
        for c in "ひらがなカタカナーゔヴ".chars() {
            assert!(is_kana(c), "{c}");
        }
        for c in "、。「」・゠漢Aｱ ".chars() {
            assert!(!is_kana(c), "{c}");
        }
    }

    #[test]
    fn only_the_fonts_with_proportional_kana_are_listed() {
        for n in ["Meiryo UI", "MS UI Gothic", "ＭＳ UI ゴシック", "Yu Gothic UI Semibold", "ＭＳ Ｐゴシック", "MS PMincho"] {
            assert!(has_proportional_kana(n), "{n}");
        }
        for n in ["Meiryo", "ＭＳ ゴシック", "游ゴシック", "Yu Gothic", "Arial", ""] {
            assert!(!has_proportional_kana(n), "{n}");
        }
    }

    #[test]
    fn the_mark_is_put_only_on_an_absent_font_of_the_list() {
        assert_eq!(mark_kana_palt("Arial"), "Arial");
        if resolve("Meiryo UI").is_none() {
            assert_eq!(mark_kana_palt("Meiryo UI"), "Meiryo UI#palt");
            assert_eq!(mark_kana_palt("Meiryo UI#palt"), "Meiryo UI#palt");
            let _off = without_kana_palt();
            assert_eq!(mark_kana_palt("Meiryo UI"), "Meiryo UI");
        }
    }

    #[test]
    fn palt_narrows_the_kana_and_leaves_the_rest() {
        let Some(data) = palt_face() else { return };
        let palt = KanaPalt::from_data(&data, 0).unwrap();
        for c in ['ト', 'ッ', 'ョ'] {
            let (shift, change) = palt.adjustment(c);
            assert!(change < 0 && shift < 0, "{c} {shift} {change}");
        }
        for c in ['漢', '、', '「', 'A'] {
            assert_eq!(palt.adjustment(c), (0, 0), "{c}");
        }
    }
}
