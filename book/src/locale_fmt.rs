//! How a language and country write numbers and short dates, for the data styles of an odt
//! (`number:language` and `number:country`). A number format code is worked out in the
//! separators of English (`,` between thousands, `.` before the decimals); [`localize_number`]
//! turns the text into the separators of the locale.
//!
//! The table was read off LibreOffice 25.2 on 2026-11-05: a document with a number style and a
//! date style (with `number:format-source="language"` and `number:automatic-order="true"`) for
//! each locale was converted to text, with 1234567.891 as the number and 2012-02-18 as the date.
//! The separators in it are those of LibreOffice's own locale data, which differ from CLDR in
//! places (fr-LU groups by a space where CLDR has a full stop).

/// What a locale writes differently from English
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Locale {
    pub decimal: char,
    /// The separator between thousands
    pub group: char,
    /// The integer part is grouped by 3 and then by 2 (`12,34,567`)
    pub indian: bool,
    /// The date that `number:format-source="language"` stands for, as a picture of
    /// a `DATE` field (`dd/MM/yyyy`)
    pub short_date: &'static str,
}

const NB: char = '\u{a0}';

const fn l(decimal: char, group: char, short_date: &'static str) -> Locale {
    Locale { decimal, group, indian: false, short_date }
}

/// (language, country, locale). A language alone takes the first of its countries
const TABLE: &[(&str, &str, Locale)] = &[
    ("en", "US", l('.', ',', "M/d/yy")),
    ("en", "GB", l('.', ',', "dd/MM/yy")),
    ("en", "IN", Locale { decimal: '.', group: ',', indian: true, short_date: "dd/MM/yy" }),
    ("ja", "JP", l('.', ',', "yy/M/d")),
    ("zh", "CN", l('.', ',', "yy年M月d日")),
    ("ko", "KR", l('.', ',', "yy년 M월 d일")),
    ("fr", "FR", l(',', NB, "dd/MM/yyyy")),
    ("fr", "LU", l(',', NB, "dd/MM/yyyy")),
    ("fr", "BE", l(',', '.', "dd/MM/yy")),
    ("fr", "CH", l('.', '\'', "dd.MM.yy")),
    ("de", "DE", l(',', '.', "dd.MM.yy")),
    ("de", "AT", l(',', '.', "dd.MM.yyyy")),
    ("de", "CH", l('.', '\'', "dd.MM.yy")),
    ("es", "ES", l(',', '.', "dd/MM/yy")),
    ("it", "IT", l(',', '.', "dd/MM/yy")),
    ("pt", "BR", l(',', '.', "dd/MM/yy")),
    ("ru", "RU", l(',', NB, "d.M.yy")),
    ("sv", "SE", l(',', NB, "yyyy-MM-dd")),
    ("nl", "NL", l(',', '.', "dd-MM-yy")),
    ("pl", "PL", l(',', NB, "yy-M-d")),
];

/// The Windows locale ids (the low 16 bits of the language info of `[$-409]`) of the table
const LCIDS: &[(u32, &str, &str)] = &[
    (0x409, "en", "US"),
    (0x809, "en", "GB"),
    (0x4009, "en", "IN"),
    (0x411, "ja", "JP"),
    (0x804, "zh", "CN"),
    (0x412, "ko", "KR"),
    (0x40C, "fr", "FR"),
    (0x140C, "fr", "LU"),
    (0x80C, "fr", "BE"),
    (0x100C, "fr", "CH"),
    (0x407, "de", "DE"),
    (0xC07, "de", "AT"),
    (0x807, "de", "CH"),
    (0x40A, "es", "ES"),
    (0xC0A, "es", "ES"),
    (0x410, "it", "IT"),
    (0x416, "pt", "BR"),
    (0x419, "ru", "RU"),
    (0x41D, "sv", "SE"),
    (0x413, "nl", "NL"),
    (0x415, "pl", "PL"),
];

/// The locale of a Windows locale id; an id that is not in the table takes the first country of
/// its language when the language is (the id of another country of French, say)
pub fn locale_of_lcid(lcid: u32) -> Option<Locale> {
    let id = lcid & 0xFFFF;
    if let Some((_, l, c)) = LCIDS.iter().find(|(k, _, _)| *k == id) {
        return locale(l, c);
    }
    // The primary language is the low 10 bits
    LCIDS.iter().find(|(k, _, _)| k & 0x3FF == id & 0x3FF).and_then(|(_, l, _)| locale(l, ""))
}

/// The language of the system ("" until the application sets it)
static LANGUAGE: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

static SYSTEM: std::sync::RwLock<Option<Locale>> = std::sync::RwLock::new(None);

/// **The locale of the system**, whose separators every number shows in when its format names no
/// locale of its own (Excel shows `#,##0.00` in the separators of the regional settings; so does
/// LibreOffice for a format that has no language). None until the application sets it: English
/// and Japanese write numbers alike, and a library that read the environment by itself would
/// make the same file show differently on each machine in a test
pub fn set_system_locale(tag: &str) {
    let tag = tag.split(['.', '@']).next().unwrap_or("");
    let mut parts = tag.split(['_', '-']);
    let language = parts.next().unwrap_or("");
    let country = parts.next().unwrap_or("");
    let loc = if language.is_empty() || language.eq_ignore_ascii_case("c") || language.eq_ignore_ascii_case("posix") { None } else { locale(language, country) };
    *SYSTEM.write().unwrap() = loc;
    *LANGUAGE.write().unwrap() = if loc.is_some() { format!("{language}-{country}").to_lowercase() } else { String::new() };
}

/// [`set_system_locale`] with the regional setting of the environment: `LC_ALL`, else
/// `LC_NUMERIC`, else `LANG`. The applications call it once at the start
pub fn set_system_locale_from_env() {
    let tag = ["LC_ALL", "LC_NUMERIC", "LANG"].iter().filter_map(|k| std::env::var(k).ok()).find(|v| !v.is_empty());
    if let Some(tag) = tag {
        set_system_locale(&tag);
    }
}

/// The language set by [`set_system_locale`], as `datetime_names::names` takes it
pub fn system_language() -> String {
    LANGUAGE.read().unwrap().clone()
}

/// The locale set by [`set_system_locale`]
pub fn system_locale() -> Option<Locale> {
    *SYSTEM.read().unwrap()
}

/// The locale of a language and a country (`fr`, `LU`); the country may be empty
pub fn locale(language: &str, country: &str) -> Option<Locale> {
    let language = language.to_ascii_lowercase();
    TABLE
        .iter()
        .find(|(l, c, _)| *l == language && c.eq_ignore_ascii_case(country))
        .or_else(|| TABLE.iter().find(|(l, _, _)| *l == language))
        .map(|(_, _, loc)| *loc)
}

/// `text`, which a format code worked out with `,` and `.`, in the separators of `loc`. Only a
/// mark that stands beside a digit is a separator: a full stop that ends a word is left alone
pub fn localize_number(text: &str, loc: &Locale) -> String {
    let cs: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len() + 4);
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c.is_ascii_digit() {
            // The run of digits and thousands separators: `1,234,567`
            let mut j = i;
            while j < cs.len() && (cs[j].is_ascii_digit() || (cs[j] == ',' && cs.get(j + 1).is_some_and(|d| d.is_ascii_digit()))) {
                j += 1;
            }
            let run: String = cs[i..j].iter().collect();
            let digits: String = run.chars().filter(char::is_ascii_digit).collect();
            if run.contains(',') {
                out.push_str(&group(&digits, loc));
            } else {
                out.push_str(&run);
            }
            i = j;
            continue;
        }
        if c == '.' && i > 0 && cs[i - 1].is_ascii_digit() && cs.get(i + 1).is_some_and(|d| d.is_ascii_digit()) {
            out.push(loc.decimal);
        } else {
            out.push(c);
        }
        i += 1;
    }
    out
}

fn group(digits: &str, loc: &Locale) -> String {
    let n = digits.len();
    let mut out = String::new();
    for (k, d) in digits.chars().enumerate() {
        let left = n - k;
        out.push(d);
        // A separator after the digit when the digits that remain start a group
        let r = left - 1;
        let at = if loc.indian { r == 3 || (r > 3 && (r - 3).is_multiple_of(2)) } else { r > 0 && r.is_multiple_of(3) };
        if k + 1 < n && at {
            out.push(loc.group);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_take_the_separators_of_the_locale() {
        let fr = locale("fr", "LU").unwrap();
        assert_eq!(localize_number("500,000.00", &fr), "500\u{a0}000,00");
        assert_eq!(localize_number("1,234,567.89", &fr), "1\u{a0}234\u{a0}567,89");
        let de = locale("de", "DE").unwrap();
        assert_eq!(localize_number("1,234,567.89", &de), "1.234.567,89");
        assert_eq!(localize_number("-12.5 EUR", &de), "-12,5 EUR");
        let ch = locale("de", "CH").unwrap();
        assert_eq!(localize_number("1,234.50", &ch), "1'234.50");
        let ja = locale("ja", "JP").unwrap();
        assert_eq!(localize_number("1,234,567.89", &ja), "1,234,567.89");
        let us = locale("en", "US").unwrap();
        assert_eq!(localize_number("1,234,567.89", &us), "1,234,567.89");
        let inr = locale("en", "IN").unwrap();
        assert_eq!(localize_number("1,234,567.89", &inr), "12,34,567.89");
        // A full stop that ends a word is not a decimal mark
        assert_eq!(localize_number("No. 5, total 1,000.5", &de), "No. 5, total 1.000,5");
    }

    #[test]
    fn a_language_alone_takes_its_first_country() {
        assert_eq!(locale("fr", "").unwrap().decimal, ',');
        assert_eq!(locale("DE", "XX").unwrap().group, '.');
        assert!(locale("xx", "YY").is_none());
    }

    #[test]
    fn the_short_date_follows_the_locale() {
        assert_eq!(locale("fr", "LU").unwrap().short_date, "dd/MM/yyyy");
        assert_eq!(locale("en", "US").unwrap().short_date, "M/d/yy");
        assert_eq!(locale("ja", "JP").unwrap().short_date, "yy/M/d");
    }
}
