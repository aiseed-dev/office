//! `date_picture` against what Word 16.0.20527 answered (2026-11-04) to
//! `CREATEDATE \@ "picture"` fields: `data/word_date_pictures.tsv`, made by
//! `tools/winvm_word_dates.py`. One line is the moment, the language of the run
//! (`ja` is `ja-JP`, `en` is `en-US`), the picture and Word's answer.
//!
//! Both languages are compared: `date_picture_in` is given `ja-JP` for a `ja` line (Word
//! writes `5`, `水` and `午前` for `MMM`, `ddd` and `am/pm` there) and nothing for an `en`
//! line (`May`, `Wed`, `AM`).

use typeset::{date_picture_in, FieldTime};

/// Days since 1970-01-01 of a civil date (Howard Hinnant's algorithm)
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn moment(s: &str) -> FieldTime {
    let n: Vec<i64> = s.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).map(|x| x.parse().unwrap()).collect();
    let secs = days_from_civil(n[0], n[1], n[2]) * 86400 + n[3] * 3600 + n[4] * 60 + n[5];
    FieldTime::from_local_secs(secs)
}

#[test]
fn the_pictures_give_what_word_gave() {
    let data = include_str!("data/word_date_pictures.tsv");
    let (mut seen, mut wrong) = (0usize, Vec::new());
    for line in data.lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
        let f: Vec<&str> = line.split('\t').collect();
        let (at, lang, pic, want) = (f[0], f[1], f[2], f[3]);
        // Word does not read a lone `B` or `b`: it answers with an error text in the
        // language of its own screen
        if want.starts_with("エラー") {
            continue;
        }
        seen += 1;
        let got = date_picture_in(pic, &moment(at), (lang == "ja").then_some("ja-JP"));
        if got != want {
            wrong.push(format!("{lang} {at} [{pic}]: Word {want:?}, here {got:?}"));
        }
    }
    assert!(seen > 500, "the fixture is read: {seen}");
    assert!(wrong.is_empty(), "{} differ from Word:\n{}", wrong.len(), wrong.join("\n"));
}
