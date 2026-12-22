//! **Working out the fields that need no layout** (ECMA-376 17.16.5): the
//! date and the time (`DATE`, `TIME`, 17.16.5.13 and 17.16.5.65), the
//! sequence numbers (`SEQ`, 17.16.5.56) and the document properties (`AUTHOR`,
//! `TITLE`, `SUBJECT`, `KEYWORDS`, `COMMENTS`).
//!
//! The result of a field is the text it had when it was last worked out.
//! [`Document::update_fields`] works it out again, as Word does when it prints.
//! The page numbers and the page of a cross reference are for the paper to
//! work out (`paper::page_numbers`), because only the paper knows the pages.
//! The date and time format of a `\@` switch is the picture of 17.16.4.1.

use crate::doc::{Block, Document, ParaStyle, Paragraph};
use crate::field::FieldInstr;

/// A moment as the clock shows it
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    /// 0 is Sunday
    pub weekday: u32,
}

impl FieldTime {
    /// The clock time `secs` seconds after the Unix epoch shows, with the zone
    /// already added
    pub fn from_local_secs(secs: i64) -> FieldTime {
        let days = secs.div_euclid(86400);
        let rem = secs.rem_euclid(86400);
        // Civil date from the day count (Howard Hinnant's algorithm)
        let z = days + 719468;
        let era = z.div_euclid(146097);
        let doe = z.rem_euclid(146097);
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = if m <= 2 { y + 1 } else { y };
        FieldTime {
            year: y as i32,
            month: m as u32,
            day: d as u32,
            hour: (rem / 3600) as u32,
            minute: (rem % 3600 / 60) as u32,
            second: (rem % 60) as u32,
            weekday: ((days + 4).rem_euclid(7)) as u32,
        }
    }

    /// The clock of this computer (its time zone)
    pub fn now() -> FieldTime {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        FieldTime::from_local_secs(secs + book::tz::offset_secs("", secs))
    }
}

const JP_ERAS: [(i32, u32, u32, &str, &str, &str); 5] = [
    (2019, 5, 1, "令和", "令", "R"),
    (1989, 1, 8, "平成", "平", "H"),
    (1926, 12, 25, "昭和", "昭", "S"),
    (1912, 7, 30, "大正", "大", "T"),
    (1868, 1, 25, "明治", "明", "M"),
];

/// The Japanese era of a date: (year of the era, full name, short name, letter)
fn era_of(t: &FieldTime) -> Option<(i32, &'static str, &'static str, &'static str)> {
    JP_ERAS
        .iter()
        .find(|(y, m, d, ..)| (t.year, t.month, t.day) >= (*y, *m, *d))
        .map(|(y, _, _, full, short, letter)| (t.year - y + 1, *full, *short, *letter))
}

const JP_WEEK: [&str; 7] = ["日", "月", "火", "水", "木", "金", "土"];
const EN_WEEK: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const EN_MONTH: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October",
    "November", "December",
];

/// The digits of a year in kanji (Word writes the zero as `○`, U+25CB)
const KANJI_DIGIT: [char; 10] = ['○', '一', '二', '三', '四', '五', '六', '七', '八', '九'];

/// A number below 100 in Japanese numerals (`A` and `O` of 17.16.4.1)
fn kanji_number(n: u32) -> String {
    const D: [&str; 10] = ["〇", "一", "二", "三", "四", "五", "六", "七", "八", "九"];
    match n {
        0..=9 => D[n as usize].to_string(),
        10 => "十".to_string(),
        11..=19 => format!("十{}", D[(n % 10) as usize]),
        _ => {
            let (t, o) = (n / 10, n % 10);
            format!("{}十{}", D[t as usize], if o == 0 { "" } else { D[o as usize] })
        }
    }
}

/// **A date and time picture** (ECMA-376 17.16.4.1, the `\@` switch) applied
/// to a moment. Items in capitals or small letters of one kind repeat to make
/// the item longer (`yyyy`, `MMM`); `'text'` is text; any other character is
/// itself. The names of the weekday and the month are Japanese for `aaa`,
/// `aaaa`, `w` and `W`, as the standard says for ja-JP, and those of the language
/// of the run for `ddd`, `dddd`, `MMM` and `MMMM` ([`date_picture_in`]).
///
/// The standard gives no table for the time items (`h`, `H`, `m`, `s`,
/// `am/pm`); they are read from its examples (`h:mm am/pm` gives `5:28 PM`,
/// `HH:mm` gives `17:28`).
///
/// Checked against Word 16.0.20527 (2026-11-04, `CREATEDATE` fields with these
/// pictures; `engine/tests/word_date_pictures.rs` holds what Word gave):
/// * `aaa` is the day of the week; one or two more `a` are the letter `a` (so
///   `aaaa` gives `水a`, not `水曜日`).
/// * `e`, `ee`, `n`, `nn` are the year of the era, `E` the same in kanji numerals
///   (`六十四`), `EE` the Gregorian year in kanji digits (`二○二六`). The first
///   year of an era followed by `年` is `元` in all of them (`ggge年` gives
///   `令和元年`).
/// * `g` is the letter of the era (`R`), `gg` and `G` its short name (`令`), `ggg`
///   and `GG` its full name (`令和`).
/// * `A`, `O`, `w` and `W` write once for each letter (`ww` gives `水水`).
/// * `a/p` is the same as `am/pm`; `A/P` is the day in kanji and `/P`.
/// * `bb` and `bbbb` are the Buddhist Era year, `BB` and `BBBB` the Gregorian one.
///
/// What depends on the language of the run (`w:lang` `w:val`, which the model keeps
/// in [`CharFormat::lang`](crate::doc::CharFormat::lang) when it is not American
/// English): in a `ja-JP` run Word writes `MMM` as `5`, `MMMM` as `5月`, `ddd`
/// as `水`, `dddd` as `水曜日` and `am/pm` as `午前`/`午後`; in an `en-US` run it
/// writes `May`, `Wed`, `Wednesday` and `AM`. This function gives the names of an
/// `en-US` run; [`date_picture_in`] takes the language. A lone `AM` is the
/// letter `A` and the month (`A5`) in both.
pub fn date_picture(picture: &str, t: &FieldTime) -> String {
    date_picture_in(picture, t, None)
}

/// Whether a language tag (`ja-JP`, `ja`) is Japanese: only the Latin names of
/// the date and the mark of the half of the day follow it
pub fn is_japanese_lang(lang: Option<&str>) -> bool {
    lang.is_some_and(|l| l.len() >= 2 && l[..2].eq_ignore_ascii_case("ja") && l[2..].chars().next().is_none_or(|c| c == '-' || c == '_'))
}

/// [`date_picture`] for the language of the run the field is in (`lang` is
/// `CharFormat::lang`; `None` is `en-US`, which is what the model keeps for it).
/// Word 16.0.20527 (2026-11-04) with the run in `ja-JP`: `MMM` is the number of
/// the month, `MMMM` the number and `月`, `ddd` and `DDD` the weekday in one
/// character, `dddd` and `DDDD` the weekday and `曜日`, `am/pm`, `AM/PM` and
/// `a/p` `午前` or `午後`. Nothing else changes with the language, and every
/// language but Japanese is given the names of `en-US` (the others are not
/// measured)
pub fn date_picture_in(picture: &str, t: &FieldTime, lang: Option<&str>) -> String {
    let ja = is_japanese_lang(lang);
    let half_of_day = |out: &mut String| {
        out.push_str(match (ja, t.hour < 12) {
            (true, true) => "午前",
            (true, false) => "午後",
            (false, true) => "AM",
            (false, false) => "PM",
        })
    };
    let cs: Vec<char> = picture.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        let run = cs[i..].iter().take_while(|x| **x == c).count();
        match c {
            '\'' => {
                // Text up to the next quote
                let end = cs[i + 1..].iter().position(|x| *x == '\'').map(|p| i + 1 + p);
                match end {
                    Some(e) => {
                        out.extend(&cs[i + 1..e]);
                        i = e + 1;
                    }
                    None => {
                        out.extend(&cs[i + 1..]);
                        i = cs.len();
                    }
                }
                continue;
            }
            'y' | 'Y' => {
                let y = t.year;
                if run <= 2 {
                    out.push_str(&format!("{:02}", y.rem_euclid(100)));
                } else {
                    out.push_str(&format!("{y:04}"));
                }
            }
            'M' => match run {
                1 => out.push_str(&t.month.to_string()),
                2 => out.push_str(&format!("{:02}", t.month)),
                3 if ja => out.push_str(&t.month.to_string()),
                3 => out.push_str(&EN_MONTH[t.month as usize - 1][..3]),
                _ if ja => out.push_str(&format!("{}月", t.month)),
                _ => out.push_str(EN_MONTH[t.month as usize - 1]),
            },
            'd' | 'D' => match run {
                1 => out.push_str(&t.day.to_string()),
                2 => out.push_str(&format!("{:02}", t.day)),
                3 if ja => out.push_str(JP_WEEK[t.weekday as usize]),
                3 => out.push_str(&EN_WEEK[t.weekday as usize][..3]),
                _ if ja => out.push_str(&format!("{}曜日", JP_WEEK[t.weekday as usize])),
                _ => out.push_str(EN_WEEK[t.weekday as usize]),
            },
            // The day of the week in Japanese
            'a' if cs.get(i + 1) == Some(&'m') && cs.get(i + 2) == Some(&'/') => {
                // `am/pm`
                half_of_day(&mut out);
                i += 5;
                continue;
            }
            // Word reads `a/p` as it reads `am/pm`
            'a' if cs.get(i + 1) == Some(&'/') && cs.get(i + 2) == Some(&'p') => {
                half_of_day(&mut out);
                i += 3;
                continue;
            }
            'A' if cs[i..].starts_with(&['A', 'M', '/', 'P', 'M']) => {
                half_of_day(&mut out);
                i += 5;
                continue;
            }
            // A lone `AM` is the letter `A` and the month (`A5`): the day in
            // kanji needs the `A` to stand alone or with more of its kind
            'A' if run == 1 && cs.get(i + 1) == Some(&'M') => {
                out.push('A');
                i += 1;
                continue;
            }
            // `aaa` is the day of the week; the `a` left over are the letter itself
            'a' => {
                for _ in 0..run / 3 {
                    out.push_str(JP_WEEK[t.weekday as usize]);
                }
                if run % 3 != 0 {
                    out.push('a');
                }
            }
            'w' | 'W' => (0..run).for_each(|_| out.push_str(JP_WEEK[t.weekday as usize])),
            'A' => (0..run).for_each(|_| out.push_str(&kanji_number(t.day))),
            'O' => (0..run).for_each(|_| out.push_str(&kanji_number(t.month))),
            'g' | 'G' => match era_of(t) {
                Some((_, full, short, letter)) => out.push_str(match (c, run) {
                    ('g', 1) => letter,
                    ('g', 2) | ('G', 1) => short,
                    _ => full,
                }),
                None => out.push_str(&format!("{:04}", t.year)),
            },
            'e' | 'n' | 'E' if !(c == 'E' && run >= 2) => {
                let y = era_of(t).map(|e| e.0).unwrap_or(t.year);
                // The first year of an era in front of `年` is `元`
                if y == 1 && cs.get(i + run) == Some(&'年') {
                    out.push('元');
                } else if c == 'E' && y < 100 {
                    out.push_str(&kanji_number(y as u32));
                } else if c == 'E' {
                    out.extend(y.to_string().chars().map(|d| KANJI_DIGIT[d as usize - '0' as usize]));
                } else if run == 1 {
                    out.push_str(&y.to_string());
                } else {
                    out.push_str(&format!("{y:02}"));
                }
            }
            // The Gregorian year in kanji digits
            'E' => out.extend(format!("{:04}", t.year).chars().map(|d| KANJI_DIGIT[d as usize - '0' as usize])),
            // The Buddhist Era year (`bb`, `bbbb`) and the Gregorian one (`BB`, `BBBB`)
            'b' | 'B' if run >= 2 => {
                let y = if c == 'b' { t.year + 543 } else { t.year };
                if run >= 4 {
                    out.push_str(&format!("{y:04}"));
                } else {
                    out.push_str(&format!("{:02}", y.rem_euclid(100)));
                }
            }
            'H' => out.push_str(&if run == 1 { t.hour.to_string() } else { format!("{:02}", t.hour) }),
            'h' => {
                let h = match t.hour % 12 {
                    0 => 12,
                    h => h,
                };
                out.push_str(&if run == 1 { h.to_string() } else { format!("{h:02}") });
            }
            'm' => out.push_str(&if run == 1 { t.minute.to_string() } else { format!("{:02}", t.minute) }),
            's' => out.push_str(&if run == 1 { t.second.to_string() } else { format!("{:02}", t.second) }),
            _ => {
                out.push(c);
                i += 1;
                continue;
            }
        }
        i += run;
    }
    out
}

/// The picture a `DATE` or `TIME` field without a `\@` switch takes: the
/// standard says it is implementation defined (17.16.1), and these are the
/// short date and time of a Japanese computer
fn default_picture(name: &str) -> &'static str {
    if name == "TIME" { "H:mm" } else { "yyyy/M/d" }
}

/// The result of a `REF` to a bookmark (ECMA-376 17.16.5.50): the text the
/// bookmark covers, in the case a `\* Upper`, `Lower`, `Caps` or `FirstCap`
/// switch asks for (Word 16.0.20527 gave `THE TARGET ON PAGE 2` for
/// `REF target \* Upper`). `None` leaves the result as it is: the bookmark is
/// not there, or a switch asks for what the model does not work out (the
/// paragraph number `\n`, `\r` and `\w`, the position `\p`, the footnote
/// `\f`, the delimiter `\d`)
fn ref_text(f: &FieldInstr, texts: &std::collections::HashMap<String, String>) -> Option<String> {
    let mut text = texts.get(f.args.first()?)?.clone();
    for (name, arg) in &f.switches {
        match (name.as_str(), arg.as_deref().map(str::to_ascii_lowercase).as_deref()) {
            ("h", _) | ("*", Some("mergeformat" | "charformat")) => {}
            ("*", Some("upper")) => text = text.to_uppercase(),
            ("*", Some("lower")) => text = text.to_lowercase(),
            ("*", Some("firstcap")) => {
                let mut cs = text.chars();
                text = cs.next().map(|c| c.to_uppercase().chain(cs.flat_map(|c| c.to_lowercase())).collect()).unwrap_or_default();
            }
            ("*", Some("caps")) => {
                let mut start = true;
                text = text
                    .chars()
                    .flat_map(|c| {
                        let r: Vec<char> = if start { c.to_uppercase().collect() } else { c.to_lowercase().collect() };
                        start = c.is_whitespace();
                        r
                    })
                    .collect();
            }
            _ => return None,
        }
    }
    Some(text)
}

/// A number in the format of a `\*` switch (17.16.4.3)
fn seq_format(n: i64, fmt: Option<&str>) -> String {
    let alpha = |n: i64, upper: bool| -> String {
        // a..z, aa..zz, aaa..zzz (17.16.4.3 "alphabetic")
        let n = n.max(1) as usize;
        let letter = (b'a' + ((n - 1) % 26) as u8) as char;
        let s: String = std::iter::repeat_n(letter, (n - 1) / 26 + 1).collect();
        if upper { s.to_uppercase() } else { s }
    };
    match fmt {
        Some("ROMAN") => crate::doc::NoteNumFmt::UpperRoman.label(n.max(1) as usize),
        Some("roman") => crate::doc::NoteNumFmt::LowerRoman.label(n.max(1) as usize),
        Some("ALPHABETIC") => alpha(n, true),
        Some("alphabetic") => alpha(n, false),
        Some("CIRCLENUM") if (1..=20).contains(&n) => char::from_u32(0x2460 + n as u32 - 1).unwrap().to_string(),
        _ => n.to_string(),
    }
}

impl Document {
    /// **Work the fields that need no layout out again**: `DATE` and `TIME`
    /// take `now`, `SEQ` counts, `AUTHOR`, `TITLE`, `SUBJECT`, `KEYWORDS` and
    /// `COMMENTS` take the document's properties. A field with `w:fldLock` is
    /// left as it is. Only a field whose marks are in one paragraph is
    /// worked out. The new result is put in the first run of the old one
    /// ([`Paragraph::set_field_result`]). Returns how many results changed
    pub fn update_fields(&mut self, now: &FieldTime) -> usize {
        self.update_fields_in(now, None)
    }

    /// [`Self::update_fields`] for the fields of some paragraphs only: `only`
    /// is a range of the numbers of the paragraphs of the body, counted as
    /// [`Document::paragraphs`] counts them (a table is skipped). A sequence is
    /// still counted over the whole document, so a `SEQ` in the range gets the
    /// number it has there. `None` is every paragraph, those of the tables
    /// included. Returns how many results changed
    pub fn update_fields_in(&mut self, now: &FieldTime, only: Option<std::ops::Range<usize>>) -> usize {
        self.work_fields_out(now, only, false, false)
    }

    /// Number the `SEQ` fields again in the order of the document (the captions), and leave
    /// every other field as it is. Returns how many results changed
    pub fn renumber_sequences(&mut self) -> usize {
        self.work_fields_out(&FieldTime::now(), None, false, true)
    }

    /// **The fields Word works out again when it prints** (`PrintOut` and
    /// `ExportAsFixedFormat`, with "Update fields before printing" off,
    /// Word 16.0.20527, 2026-11-04): `DATE`, `TIME`, `SEQ` and `REF`, as
    /// [`Self::update_fields`] does them, and not the document information
    /// (`TITLE`, `AUTHOR`, `SUBJECT`, `KEYWORDS`, `COMMENTS`), which Word
    /// leaves as the file holds them. `PAGEREF`, `NUMPAGES` and `PAGE` are
    /// for the paper. Returns how many results changed
    pub fn update_fields_for_print(&mut self, now: &FieldTime) -> usize {
        self.work_fields_out(now, None, true, false)
    }

    fn work_fields_out(&mut self, now: &FieldTime, only: Option<std::ops::Range<usize>>, print: bool, seq_only: bool) -> usize {
        let props = self.props.clone();
        // The text each bookmark that a `REF` names covers
        let mut ref_texts: std::collections::HashMap<String, String> = Default::default();
        let mut body: Option<String> = None;
        for p in self.paragraphs() {
            for sp in p.field_spans() {
                let f = FieldInstr::parse(&sp.instr);
                if f.name == "REF" {
                    if let Some(name) = f.args.first() {
                        if !ref_texts.contains_key(name) {
                            if let Some(r) = self.bookmark_range(name) {
                                let all = body.get_or_insert_with(|| self.body_text());
                                if let Some(t) = all.get(r) {
                                    ref_texts.insert(name.clone(), t.trim().to_string());
                                }
                            }
                        }
                    }
                }
            }
        }
        // The language of Latin text by style (ECMA-376 17.3.2.20), worked out before the
        // paragraphs are borrowed for writing: what a run says, its character style, its
        // paragraph style (the default one when it has none), then `w:docDefaults`
        let style_lang: std::collections::HashMap<String, String> = self
            .styles
            .iter()
            .chain(self.styles_new.iter())
            .filter_map(|s| self.style_lang(Some(&s.id)).map(|l| (s.id.clone(), l)))
            .collect();
        let doc_lang = self.lang_default.val.clone();
        let para_default_lang = self.style_lang(None).or_else(|| doc_lang.clone());
        let lang_of = |own: Option<&str>, rstyle: Option<&str>, pstyle: Option<&str>| -> Option<String> {
            own.map(str::to_string)
                .or_else(|| rstyle.and_then(|s| style_lang.get(s).cloned()))
                .or_else(|| match pstyle {
                    Some(s) => style_lang.get(s).cloned().or_else(|| doc_lang.clone()),
                    None => para_default_lang.clone(),
                })
        };
        let mut changed = 0usize;
        // SEQ: the counter of each identifier, and the heading level that
        // resets it (`\s`)
        let mut counters: std::collections::HashMap<String, (i64, Option<u8>)> = Default::default();
        // `f` gets the paragraph and its number among the paragraphs of the
        // body (None for a paragraph in a table)
        fn walk(
            blocks: &mut [Block],
            f: &mut dyn FnMut(&mut Paragraph, Option<usize>),
        ) {
            let mut top = 0usize;
            for b in blocks {
                match b {
                    Block::Para(p) => {
                        let n = top;
                        top += 1;
                        if let Some(t) = p.nested.as_deref_mut() {
                            for c in t.rows.iter_mut().flatten() {
                                for q in &mut c.paragraphs {
                                    f(q, None);
                                }
                            }
                        } else {
                            f(p, Some(n));
                        }
                    }
                    Block::Table(t) => {
                        for c in t.rows.iter_mut().flatten() {
                            for q in &mut c.paragraphs {
                                f(q, None);
                            }
                        }
                    }
                }
            }
        }
        walk(&mut self.blocks, &mut |p, number| {
            let in_range = match (&only, number) {
                (None, _) => true,
                (Some(r), Some(n)) => r.contains(&n),
                (Some(_), None) => false,
            };
            // A heading resets the sequences that name its level
            if let ParaStyle::Heading(level) = p.style {
                for (n, lvl) in counters.values_mut() {
                    if lvl.is_some_and(|l| level <= l) {
                        *n = 0;
                    }
                }
            }
            if p.fields.is_empty() {
                return;
            }
            let n = p.field_spans().len();
            for k in 0..n {
                let Some(sp) = p.field_spans().into_iter().nth(k) else { break };
                if sp.locked || !sp.has_result {
                    continue;
                }
                let f = FieldInstr::parse(&sp.instr);
                let new = match f.name.as_str() {
                    _ if seq_only && f.name != "SEQ" => None,
                    "DATE" | "TIME" => {
                        let pic = f.arg_of("@").unwrap_or(default_picture(&f.name)).to_string();
                        // The names follow the language of the run that holds the result
                        let (own, rstyle) = p.field_result_lang_style(&sp);
                        let lang = lang_of(own.as_deref(), rstyle.as_deref(), p.style_id.as_deref());
                        Some(date_picture_in(&pic, now, lang.as_deref()))
                    }
                    "SEQ" => {
                        let Some(id) = f.args.first() else { continue };
                        let e = counters.entry(id.clone()).or_insert((0, None));
                        if let Some(r) = f.arg_of("r").and_then(|v| v.parse::<i64>().ok()) {
                            e.0 = r;
                        } else if !f.has("c") {
                            // `\n` (the next) and no switch both count
                            e.0 += 1;
                        }
                        if let Some(l) = f.arg_of("s").and_then(|v| v.parse::<u8>().ok()) {
                            e.1 = Some(l);
                        }
                        // The number as the format switch writes it; the switch
                        // names an argument other than a format when it is
                        // `\* MERGEFORMAT` and the like
                        let fmt = f
                            .switches
                            .iter()
                            .find(|(n, _)| n == "*")
                            .and_then(|(_, a)| a.as_deref())
                            .filter(|a| !a.eq_ignore_ascii_case("mergeformat") && !a.eq_ignore_ascii_case("charformat"));
                        Some(if f.has("h") { String::new() } else { seq_format(e.0, fmt) })
                    }
                    "REF" => ref_text(&f, &ref_texts),
                    "AUTHOR" if f.args.is_empty() && !print => Some(props.creator.clone()),
                    "TITLE" if f.args.is_empty() && !print => Some(props.title.clone()),
                    "SUBJECT" if f.args.is_empty() && !print => Some(props.subject.clone()),
                    "KEYWORDS" if f.args.is_empty() && !print => Some(props.keywords.clone()),
                    "COMMENTS" if f.args.is_empty() && !print => Some(props.description.clone()),
                    _ => None,
                };
                let Some(new) = new else { continue };
                if in_range && p.text_between(sp.from, sp.to) != new {
                    p.set_field_result(&sp.id, &new);
                    changed += 1;
                }
            }
        });
        changed
    }
}
