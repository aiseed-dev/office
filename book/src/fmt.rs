//! **表示形式。** `#,##0` や `yyyy年m月d日` を値に当てて、画面に出す字にする。


use super::types::*;

/// 表示形式を当てて、画面に出す文字列にする。
///
/// **付けた書式が画面に出ないなら、それは飾りでしかない。**
/// 対応するのは実務で使う分だけ — 桁区切り・小数・パーセント・通貨。
/// 日付は別の話(連番の解釈が要る)なのでここでは扱わない。
/// 書式コードの `[…]` を読み分ける。返すのは
/// **(かっこを取り除いたコード, 記号, 経過時間の札)**。
///
/// Excel の書式コードは角かっこで4種類のことを言う
/// (**`text` の印が要る** — 字下げだけの塊は rustdoc が組み立てようとして
/// 落ちる。今日この罠を他人のコードで直したそばから自分で踏んだ):
///
/// ```text
/// [$¥-411]#,##0   記号つきの地域指定 — 通貨記号はこう書かれる
/// [$-409]mmmm     地域指定だけ — 月名を何語で出すか
/// [Red] [赤]      色。ここは字を作る所なので使わない
/// [h] [mm] [ss]   経過時間(24時をまたいでも巻き戻さない)
/// ```
///
/// **前はどれも読み飛ばしていなかった**ので、`[Red]#,##0` が
/// `[Red]46,240`、`[$-409]mmmm yyyy` が `[$-446240` と出ていた
/// (2026-08-10、実物26枚のうち4枚がこの形の書式を持っていた)。
///
/// 地域の番号は取り出すが**まだ使っていない** — 月名を言語で出すには
/// 描き手に月名の表を繋ぐ必要がある(`datetime_names` に材料はある)。
/// 取り出しておくのは、繋ぐときにここを触らずに済むようにするため。
pub(super) fn take_brackets(code: &str) -> (String, String, Option<char>, Option<u32>, Option<u32>) {
    let mut out = String::new();
    let sym = String::new();
    let mut elapsed = None;
    let mut lcid = None;
    let mut loc = None;
    let mut it = code.chars().peekable();
    let mut quoted = false;
    while let Some(c) = it.next() {
        if c == '"' {
            quoted = !quoted;
            out.push(c);
            continue;
        }
        if quoted || c != '[' {
            out.push(c);
            continue;
        }
        let mut inner = String::new();
        for q in it.by_ref() {
            if q == ']' {
                break;
            }
            inner.push(q);
        }
        let low = inner.to_ascii_lowercase();
        if let Some(hex) = inner.strip_prefix(NUMBER_LOCALE_TAG) {
            // The locale a number style of an ods names (`[LOC=407]`): its separators
            loc = u32::from_str_radix(hex, 16).ok();
        } else if let Some(rest) = inner.strip_prefix('$') {
            // [$記号-地域] / [$-地域]。記号は字として出し、地域は覚える
            let mut parts = rest.splitn(2, '-');
            // The sign stands where the code writes the tag (`#,##0.00 [$€-407]` puts it after
            // the number), as a quoted text
            let name = parts.next().unwrap_or("");
            if !name.is_empty() {
                out.push('"');
                out.push_str(&name.replace('"', ""));
                out.push('"');
            }
            // 地域は16進。`[$-411]` のほか `[$-F800]` のような形もあるが、
            // 読めないものは黙って無視する(言語が分からないだけ)
            if let Some(hex) = parts.next() {
                lcid = u32::from_str_radix(hex.trim_start_matches("0x"), 16).ok();
            }
        } else if low.chars().all(|c| c == 'h' || c == 'm' || c == 's') && !low.is_empty() {
            // 経過時間。札は1字で覚える(hh も h と同じ意味)
            elapsed = low.chars().next();
            out.push_str(&inner);
        }
        // 色([Red]・[赤]・[Color3])と条件([>100])は字を作らない — 落とす
    }
    (out, sym, elapsed, lcid, loc)
}

/// The tag that carries the locale of a number style of an ods in a format code, `[LOC=407]` (the
/// hexadecimal Windows locale id). LibreOffice shows the separators of the language of the
/// style; Excel ignores the locale of `[$-407]` for them (ECMA-376 18.8.31 gives the language,
/// the calendar and the number system), so the two are told apart. An xlsx is written with
/// `[$-407]`, which is how LibreOffice writes the language of a number format
pub const NUMBER_LOCALE_TAG: &str = "LOC=";

/// Whether a format code draws a date, a time, or both: `(has_date, has_time)`, or None when the
/// code is not a date/time code (or the text code `@`). Used to show the value the way Excel's
/// formula bar does.
pub fn date_time_parts(code: &str) -> Option<(bool, bool)> {
    let (stripped, _, elapsed, lcid, _) = take_brackets(code);
    if stripped.trim() == "@" || format_date(1.0, &stripped, elapsed, lcid, 0).is_none() {
        return None;
    }
    // Letters outside quotation marks decide
    let mut letters = String::new();
    let mut quoted = false;
    for c in stripped.chars() {
        match c {
            '"' => quoted = !quoted,
            c if !quoted => letters.push(c.to_ascii_lowercase()),
            _ => {}
        }
    }
    let has_time = letters.contains('h') || letters.contains('s');
    let has_date = letters.contains(['y', 'd', 'e', 'g']) || (letters.contains('m') && !has_time);
    (has_date || has_time).then_some((has_date, has_time))
}

pub fn format_value(v: &Value, code: Option<&str>, date1904: bool) -> String {
    let shown = format_value_plain(v, code, date1904);
    let Value::Number(_) = v else { return shown };
    // The separators of the locale of the format, else those of the system
    let loc = code
        .and_then(|c| take_brackets(c).4)
        .and_then(crate::locale_fmt::locale_of_lcid)
        .or_else(crate::locale_fmt::system_locale);
    let Some(loc) = loc else { return shown };
    if let Some(code) = code {
        let (stripped, _, elapsed, lcid, _) = take_brackets(code);
        let general = stripped.trim().eq_ignore_ascii_case("general");
        if !general && (stripped.trim() == "@" || format_date(1.0, &stripped, elapsed, lcid, 0).is_some()) {
            return shown;
        }
    }
    crate::locale_fmt::localize_number(&shown, &loc)
}

/// [`format_value`] with the separators of the code (`,` and `.`), whatever locale the code or
/// the system names. A caller that works the separators out itself (the data styles of an odt)
/// uses it
pub fn format_value_plain(v: &Value, code: Option<&str>, date1904: bool) -> String {
    // 起点(1899-12-30 か、1904 ブックの 1904-01-01)。日付の描きはこれを通す
    let ep = crate::calc::excel_epoch(date1904);
    // A moment with a zone: a number format is applied to the clock time in
    // its zone; with General it shows that time and the zone's name
    if let Value::Zoned { .. } = v {
        return match code {
            Some(c) if !c.trim().is_empty() && !c.trim().eq_ignore_ascii_case("general") => {
                format_value(&Value::Number(v.local_serial()), Some(c), date1904)
            }
            _ => v.display(),
        };
    }
    let Value::Number(n) = v else { return v.display() };
    let Some(code) = code else { return v.display() };
    // 角かっこを先に読み分ける。**残すと画面にそのまま出る**
    let (stripped, bracket_sym, elapsed, lcid, _) = take_brackets(code);
    let code: &str = &stripped;

    // テキスト形式(@)は素のまま(新しく打つ分を文字として扱うのは Excel の話。
    // 表示は変えない)
    if code.trim() == "@" {
        return v.display();
    }
    // `General` written as a custom code (LibreOffice writes `<numFmt numFmtId="164"
    // formatCode="General"/>` for its default style) is the General format (18.8.30), not text
    // to put around the digits
    if code.trim().eq_ignore_ascii_case("general") {
        return v.display();
    }

    // 指数(0.00E+00 の形)。仮数の小数桁は書式の `.00` から数える
    let bare_code = structural(code);
    if let Some(epos) = bare_code.to_uppercase().find("E+") {
        let dec = bare_code[..epos]
            .rsplit_once('.')
            .map(|(_, d)| d.chars().take_while(|c| *c == '0' || *c == '#').count())
            .unwrap_or(0);
        if *n == 0.0 {
            return format!("{:.*}E+00", dec, 0.0);
        }
        let mut e = juu_no_shisuu(n.abs());
        let mut m = crate::round15::fixed(n / 10f64.powi(e), dec);
        // 9.99 with one digit is 1.0E+01, not 10.0E+00
        if m.trim_start_matches('-').starts_with("10") {
            e += 1;
            m = crate::round15::fixed(n / 10f64.powi(e), dec);
        }
        let sign = if e < 0 { '-' } else { '+' };
        return format!("{m}E{sign}{:02}", e.abs());
    }

    // 日付・時刻の書式なら、通し番号を暦に直して描く
    if let Some(s) = format_date(*n, code, elapsed, lcid, ep) {
        return s;
    }

    // Only a `%`, `,` or `.` that is not quoted or escaped is a format symbol; `0\%` and
    // `0"%"` show a literal percent sign and do not scale (ECMA-376 18.8.31)
    let percent = bare_code.contains('%');
    let n = if percent { n * 100.0 } else { *n };
    let comma = bare_code.contains(',');
    // 小数点以下の桁数は書式の `.000` から数える
    let dec = bare_code
        .rsplit_once('.')
        .map(|(_, d)| d.chars().take_while(|c| *c == '0' || *c == '#').count())
        .unwrap_or(0);

    let s = crate::round15::fixed(n.abs(), dec);
    let (int, frac) = match s.split_once('.') {
        Some((i, f)) => (i.to_string(), format!(".{f}")),
        None => (s, String::new()),
    };
    // **整数側の `0` の数だけ頭を 0 で詰める。** `0000` で 1 → `0001`。
    // 品番・会員番号・郵便番号の定番の書式で、**入れていなかった**
    // (`#,##0.00` や `¥#,##0` は効いていたので気づきにくかった)。
    // 2026-08-15、種苗の会の注文書の見本を実機で見て見つけた —
    // 番号の欄が 0001 でなく 1 で並んでいた。詰めるのは**桁区切りの前**
    // (Excel も `00,000` で 1234 → `01,234`)
    let int = {
        let sect0 = bare_code.split(';').next().unwrap_or(&bare_code);
        let intpat = sect0.split_once('.').map(|(i, _)| i).unwrap_or(sect0);
        let zeros = intpat.chars().filter(|c| *c == '0').count();
        if int.len() < zeros {
            format!("{int:0>zeros$}")
        } else {
            int
        }
    };
    let int = if comma { group(&int) } else { int };

    // **書式は `正;負;ゼロ;文字` の区画に分かれます**(2026-08-31)。
    // 負の区画があればそちらを使います。役所の表は「△ 5,148」と書き、
    // 前は区画を見ずに `-5,148` と出していました(国税庁の酒税の表)
    let sects: Vec<&str> = code.split(';').collect();
    let hu_sect = (n < 0.0).then(|| sects.get(1).copied()).flatten();
    // The third section is for zero (ECMA-376 18.8.31). A section that is
    // empty shows nothing: `#,##0;-#,##0;;` hides a zero, and `;;;` hides
    // every number. With two sections zero takes the first
    let zero_sect = (n == 0.0 && sects.len() >= 3).then(|| sects[2]);
    let sect = hu_sect
        .or(zero_sect)
        .unwrap_or_else(|| sects.first().copied().unwrap_or(code));
    if sects.len() >= 2 {
        if sect.trim().eq_ignore_ascii_case("general") {
            return v.display();
        }
        // An empty section hides the number; one with no digit places is
        // text only (`"-"` for a zero)
        if sect.trim().is_empty() {
            return String::new();
        }
        if core_range(sect).is_none() {
            return affix(sect);
        }
    }
    // A zero section with no `0` place shows no digit: each `?` is a blank
    // (`_ "¥"* "-"??_` of the accounting format is "¥ -", not "¥-0.00")
    if zero_sect.is_some() && !structural(sect).contains('0') {
        let (head, mid, tail) = match core_range(sect) {
            Some((a, b)) => (&sect[..a], &sect[a..b], &sect[b..]),
            _ => (sect, "", ""),
        };
        let blanks = structural(mid).chars().filter(|c| *c == '?').count();
        return format!("{}{}{}{}", bracket_sym, affix(head), " ".repeat(blanks), affix(tail));
    }
    if let Some(f) = format_fraction(n, sect, hu_sect.is_none()) {
        return f;
    }
    let mut out = String::new();
    // 負の区画が無ければ、こちらで `-` を付けます。区画があるときは、
    // その区画の字(`△ ` や `(`)が符号の役をします
    if n < 0.0 && hu_sect.is_none() {
        out.push('-');
    }
    // 記号は数の**前にも後ろにも**付く。`"¥"#,##0` と `#,##0.00 "€"` は
    // どちらも実際の綴りで、**前しか読まないと独・仏・西・伊・葡・露・越の
    // 記号が落ちる**(14言語のうち7つがこの並び。2026-08-10 に踏んだ)。
    // 数の芯(# 0 ?)の前と後ろを、それぞれ字として出す
    let (head, tail) = match core_range(sect) {
        Some((a, b)) => (&sect[..a], &sect[b..]),
        _ => (sect, ""),
    };
    out.push_str(&bracket_sym);
    out.push_str(&affix(head));
    out.push_str(&int);
    out.push_str(&frac);
    out.push_str(&affix(tail));
    out
}

/// A fraction format (`# ?/?`, `?/??`, `# ?/8`) as Excel shows it, or None
/// for a section that is not one. The whole part goes in front when the
/// section has a digit place before the fraction; the fraction is the nearest
/// one whose denominator has at most as many digits as the places after the
/// slash, or the fixed denominator that is written there (ECMA-376 18.8.31).
/// A negative number takes a `-` unless its own section is given
fn format_fraction(n: f64, sect: &str, sign: bool) -> Option<String> {
    let core = |c: char| c == '#' || c == '0' || c == '?';
    // The slash outside quotes and not escaped
    let slash = {
        let (mut q, mut esc, mut at) = (false, false, None);
        for (i, c) in sect.char_indices() {
            match c {
                _ if esc => esc = false,
                '\\' => esc = true,
                '"' => q = !q,
                '/' if !q => {
                    at = Some(i);
                    break;
                }
                _ => {}
            }
        }
        at?
    };
    // Digit places before the slash: the numerator's, after a possible
    // whole part and a space; the slash follows them directly
    let before = &sect[..slash];
    let after = &sect[slash + 1..];
    let num_end = before.rfind(core)? + 1;
    if num_end != before.len() {
        return None;
    }
    let num_start = before[..num_end].rfind(|c: char| !core(c)).map_or(0, |i| i + 1);
    let whole_places = before[..num_start].chars().filter(|c| core(*c)).count();
    // After the slash: either places, or a fixed denominator (it cannot
    // start with 0, which is a place)
    let (fixed, places) = if after.starts_with(|c: char| ('1'..='9').contains(&c)) {
        let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
        (digits.parse::<u32>().ok(), digits.len())
    } else {
        (None, after.chars().take_while(|c| core(*c)).count())
    };
    if places == 0 && fixed.is_none() {
        return None;
    }
    let max_den = fixed.unwrap_or_else(|| 10u32.pow(places as u32) - 1).max(1);
    let a = n.abs();
    let (whole, rest) = if whole_places > 0 { (a.floor(), a - a.floor()) } else { (0.0, a) };
    // The nearest fraction rest ≈ p/q
    let (mut bp, mut bq, mut berr) = (0u64, 1u32, f64::MAX);
    let qs: Vec<u32> = match fixed {
        Some(q) => vec![q],
        None => (1..=max_den).collect(),
    };
    for q in qs {
        let p = (rest * f64::from(q)).round();
        let err = (rest - p / f64::from(q)).abs();
        if err < berr - 1e-12 {
            (bp, bq, berr) = (p as u64, q, err);
        }
    }
    // The head and tail text around the places
    let head = affix(&sect[..before.find(core).unwrap_or(0)]);
    let tail_from = slash + 1 + places;
    let tail = affix(&sect[tail_from..]);
    let mut out = String::new();
    if n < 0.0 && sign {
        out.push('-');
    }
    out.push_str(&head);
    let (mut whole, mut bp) = (whole as u64, bp);
    if whole_places > 0 && bp == u64::from(bq) {
        whole += 1;
        bp = 0;
    }
    if whole_places > 0 {
        if bp == 0 {
            out.push_str(&whole.to_string());
        } else if whole > 0 {
            out.push_str(&format!("{whole} {bp}/{bq}"));
        } else {
            out.push_str(&format!("{bp}/{bq}"));
        }
    } else if bp == 0 {
        out.push('0');
    } else {
        out.push_str(&format!("{bp}/{bq}"));
    }
    out.push_str(&tail);
    Some(out)
}

/// The code with every literal removed: quoted text, a character after `\\`, and the
/// width characters after `_` and `*`. What is left is what the format reads as symbols
/// (`%`, `,`, `.`, `E+`, the digit places)
pub(super) fn structural(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match c {
            '"' => {
                for q in it.by_ref() {
                    if q == '"' {
                        break;
                    }
                }
            }
            '\\' | '_' | '*' => {
                it.next();
            }
            _ => out.push(c),
        }
    }
    out
}

/// The byte range from the first to the end of the last digit place (`#`, `0`, `?`) of a
/// section, not counting a quoted or escaped one
fn core_range(sect: &str) -> Option<(usize, usize)> {
    let (mut first, mut last) = (None, 0);
    let mut it = sect.char_indices();
    while let Some((i, c)) = it.next() {
        match c {
            '"' => {
                for (_, q) in it.by_ref() {
                    if q == '"' {
                        break;
                    }
                }
            }
            '\\' | '_' | '*' => {
                it.next();
            }
            '#' | '0' | '?' => {
                first.get_or_insert(i);
                last = i + 1;
            }
            _ => {}
        }
    }
    first.map(|a| (a, last))
}

/// 数の前後に付く字を出す。引用と `\` の逃げを読み、`_x`(x の幅だけ空ける)と
/// `*x`(x で埋める)は**何も出さない** — 幅の調整で、字ではない。
/// `,` と `.` は数の側が出すので落とす
pub(super) fn affix(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match c {
            '"' => {
                for q in it.by_ref() {
                    if q == '"' {
                        break;
                    }
                    out.push(q);
                }
            }
            '\\' => {
                if let Some(q) = it.next() {
                    out.push(q);
                }
            }
            '_' | '*' => {
                it.next();
            }
            // A bare separator is drawn by the number; a quoted or escaped one is text
            ',' | '.' => {}
            _ => out.push(c),
        }
    }
    out
}

/// 日付・時刻の表示形式なら描いて Some、数の形式なら None。
///
/// 見分け方: 引用部("…")を除いた地に y・d・h(または m と s の組)が
/// あれば日付・時刻。# や 0 が混ざるものは数の形式(例: `#,##0;[Red]…` の
/// Red の d を日付と見ない)。m は h・s の隣なら「分」、それ以外は「月」。
/// **和暦(g・e)は描ける。** `ggge"年"m"月"d"日"` → 令和8年8月6日、
/// `ge.m.d` → R8.8.6。元号は `calc::era_of` の表(DATESTRING と同じ道)。
/// ここの注釈は長く「まだ描けない」と嘘を書いていた(2026-08-10 に実測して
/// 気づいた)— **描ける物を描けないと書くと、次の人が二度作る**
///
/// 描けないのは**月名と曜日名**のほう。`m` は何文字並べても数字
/// (`mmmm` → `08`)で、`aaa`/`aaaa` は `YOBI` と「曜日」を日本語で返す。
/// 13言語ぶんの月名・曜日名は vendor/sdkjs/common/NumFormat.js の
/// cultureInfo にある(design/calc.ja.md「書式の一覧」参照)
pub(super) fn format_date(n: f64, code: &str, elapsed: Option<char>, lcid: Option<u32>, ep: i64) -> Option<String> {
    // **最初の節だけを使う。** 書式は `正;負;ゼロ;文字` の4節に分かれ、
    // 日付の書式はたいてい `[$-409]mmmm yyyy;@` のように末尾に文字用の
    // 節を持つ。切らないと `;@` がそのまま画面に出る
    let code = {
        let (mut cut, mut q) = (code.len(), false);
        for (i, c) in code.char_indices() {
            match c {
                '"' => q = !q,
                ';' if !q => {
                    cut = i;
                    break;
                }
                _ => {}
            }
        }
        &code[..cut]
    };
    let bare = structural(code).to_ascii_lowercase();
    // Zeros after `s.` are parts of a second, not the digit places of a number
    let places = bare.chars().filter(|c| *c == 's').count().min(1) * second_places(&bare);
    let digits = match places {
        0 => bare.clone(),
        k => bare.replace(&format!("s.{}", "0".repeat(k)), "s"),
    };
    if digits.contains('#') || digits.contains('0') {
        return None;
    }
    // Any one of the date and time letters makes a date code, whatever text stands beside it
    // (`m月`): y, m, d, h, s, the weekday `aaa` and the era letters g and e
    let datey = bare.contains(['y', 'm', 'd', 'h', 's', 'a', 'e', 'g']);
    // 経過時間の札([mm] だけ、など)も時刻の書式
    if (!datey && elapsed.is_none()) || n < 0.0 {
        return None;
    }

    let days = n.floor() as i64;
    let (y, mo, d) = crate::calc::funcs::civil_from_serial(days, ep);
    // The time, counted in the smallest part of a second the code shows
    let unit = 10i64.pow(places as u32);
    let ticks = ((n - days as f64) * 86400.0 * unit as f64).round() as i64;
    let (total, part) = (ticks / unit, ticks % unit);
    let (hh, mi, ss) = (total / 3600 % 24, total / 60 % 60, total % 60);
    let wd = crate::calc::weekday0(days, ep) as usize; // 0=日曜

    // 字句: 引用は文字どおり、同じ字の連なりは1つの札
    #[derive(PartialEq)]
    enum T {
        Run(char, usize),
        Lit(String),
        /// `AM/PM` (false) or `A/P` (true, with the letters as they are written)
        Half(Option<(char, char)>),
    }
    let mut toks: Vec<T> = Vec::new();
    let mut it = code.chars().peekable();
    while let Some(c) = it.next() {
        if c == '"' {
            let mut s = String::new();
            for q in it.by_ref() {
                if q == '"' {
                    break;
                }
                s.push(q);
            }
            toks.push(T::Lit(s));
        } else if c == '\\' {
            // `\ ` `\,` は次の1字を字として出す(Excel の逃げ)。
            // 読み飛ばさないと画面に `\` が出る
            if let Some(q) = it.next() {
                match toks.last_mut() {
                    Some(T::Lit(s)) => s.push(q),
                    _ => toks.push(T::Lit(q.to_string())),
                }
            }
        } else if let Some((half, rest)) = half_day(c, &it) {
            toks.push(T::Half(half));
            for _ in 0..rest {
                it.next();
            }
        } else if c.is_ascii_alphabetic() {
            let lc = c.to_ascii_lowercase();
            let mut len = 1;
            while it.peek().map(|p| p.to_ascii_lowercase()) == Some(lc) {
                it.next();
                len += 1;
            }
            toks.push(T::Run(lc, len));
        } else {
            match toks.last_mut() {
                Some(T::Lit(s)) => s.push(c),
                _ => toks.push(T::Lit(c.to_string())),
            }
        }
    }

    // **月名・曜日名は書式コードが運ぶ地域で決まる。** 読む人の言語では
    // ない — その書式が何語で書かれたかの話で、`[$-407]` の入ったセルは
    // 日本語で開いても独語の月名で出る(「その帳票が独語で作られた」が
    // 残るだけ。docs/design/calc.ja.md)。
    //
    // 指定が無ければ日本語。実物26枚では月名・曜日名を使う書式は
    // **2件とも地域指定を持っていた**(2026-08-10 に数えた)ので、
    // 指定なしは実質「こちらで作った書式」であり、素の言語でよい
    let names = crate::datetime_names::names(
        lcid.and_then(crate::datetime_names::lang_of_lcid).unwrap_or("ja"),
    );
    // **属格を使うか。** 露語などは「8月」と「8月の」で形が違い、
    // 日付の中(日と並ぶとき)は属格になる。`d` の札があれば属格
    let genitive = bare.contains('d');

    // 経過時間の総量(札の単位で数える)。24 時をまたいでも巻き戻さない
    let total = match elapsed {
        Some('h') => (n * 24.0).floor() as i64,
        Some('m') => (n * 24.0 * 60.0).floor() as i64,
        Some('s') => (n * 24.0 * 3600.0).round() as i64,
        _ => 0,
    };
    // With AM/PM or A/P the hours count to 12
    let twelve = toks.iter().any(|t| matches!(t, T::Half(_)));
    let hour = if twelve { (hh + 11) % 12 + 1 } else { hh };
    let mut out = String::new();
    let mut prev_hour = false; // 直前の字の札が h だったか(m の意味の判定)
    for (i, t) in toks.iter().enumerate() {
        match t {
            T::Lit(s) => out.push_str(s),
            T::Half(letters) => out.push_str(&match letters {
                Some((a, p)) => if hh < 12 { *a } else { *p }.to_string(),
                // Japanese (LCID 0x411) has its own words
                None if lcid.is_some_and(|l| l & 0xffff == 0x411) => if hh < 12 { "午前" } else { "午後" }.into(),
                None => if hh < 12 { "AM" } else { "PM" }.into(),
            }),
            T::Run(c, len) => {
                let pad = |v: i64, len: usize| {
                    if len >= 2 { format!("{v:02}") } else { v.to_string() }
                };
                match c {
                    'y' => out.push_str(&if *len >= 3 {
                        format!("{y:04}")
                    } else {
                        format!("{:02}", y.rem_euclid(100))
                    }),
                    'd' => match *len {
                        3 => out.push_str(names.days_abbr[wd]),
                        n if n >= 4 => out.push_str(names.days[wd]),
                        _ => out.push_str(&pad(d, *len)),
                    },
                    // **経過時間は巻き戻さない。** [h]:mm は 25:30 のように
                    // 24 時を超えて数える(勤怠表の合計がこれ)。札が立って
                    // いる字だけが通し、それ以外は普段どおりの時分秒
                    'h' if elapsed == Some('h') => out.push_str(&total.to_string()),
                    'm' if elapsed == Some('m') => out.push_str(&total.to_string()),
                    's' if elapsed == Some('s') => out.push_str(&total.to_string()),
                    'h' => out.push_str(&pad(hour, *len)),
                    's' => {
                        out.push_str(&pad(ss, *len));
                        // `ss.00`: the point stays in the literal that follows, the zeros are
                        // replaced below
                        if places > 0 {
                            out.push('\u{1}');
                        }
                    }
                    'm' => {
                        // 分: h の直後、または次の字の札が s のとき。それ以外は月
                        let next_s = toks[i + 1..]
                            .iter()
                            .find_map(|t| match t {
                                T::Run(c, _) => Some(*c == 's'),
                                _ => None,
                            })
                            .unwrap_or(false);
                        if *len <= 2 && (prev_hour || next_s) {
                            out.push_str(&pad(mi, *len));
                        } else {
                            let k = (mo as usize).saturating_sub(1).min(11);
                            match *len {
                                3 => out.push_str(names.months_abbr[k]),
                                4 => out.push_str(match names.months_genitive {
                                    Some(g) if genitive => g[k],
                                    _ => names.months[k],
                                }),
                                // mmmmm は頭文字1つ(J F M …)
                                n if n >= 5 => {
                                    let full = names.months[k];
                                    out.push(full.chars().next().unwrap_or('?'));
                                }
                                _ => out.push_str(&pad(mo, *len)),
                            }
                        }
                    }
                    'a' => {
                        // aaa=短い曜日、aaaa=「〜曜日」
                        // aaa=短い曜日、aaaa=完全な曜日。**表から引く** —
                        // 前は YOBI と「曜日」を日本語で焼き付けていて、
                        // どの言語で開いても「木曜日」が出ていた
                        out.push_str(if *len >= 4 { names.days[wd] } else { names.days_abbr[wd] });
                    }
                    // 和暦: g=R gg=令 ggg=令和 / e=年(ee=0詰め)。明治より前は西暦
                    'g' => if let Some((era, initial, _)) = crate::calc::era_of(days, ep) { out.push_str(match *len {
                        1 => initial,
                        2 => &era[..era.char_indices().nth(1).map(|(i, _)| i)
                            .unwrap_or(era.len())],
                        _ => era,
                    }) },
                    'e' => match crate::calc::era_of(days, ep) {
                        Some((_, _, ey)) => out.push_str(&pad(ey, *len)),
                        None => out.push_str(&y.to_string()),
                    },
                    _ => return None, // 知らない字は描けない — 黙って崩さない
                }
                if c.is_ascii_alphabetic() {
                    prev_hour = *c == 'h';
                }
            }
        }
    }
    if places > 0 {
        let zeros = format!("\u{1}.{}", "0".repeat(places));
        out = out.replace(&zeros, &format!(".{part:0places$}")).replace('\u{1}', "");
    }
    Some(out)
}

/// How many zeros follow `s.` in a lower-case code without its literals: the parts of a second
/// it shows (at most 3)
fn second_places(bare: &str) -> usize {
    bare.match_indices("s.").map(|(i, _)| bare[i + 2..].chars().take_while(|c| *c == '0').count()).max().unwrap_or(0).min(3)
}

/// `AM/PM` or `A/P` starting at `c`: what to show (None: the words, Some: the two letters) and
/// how many characters after `c` it takes
fn half_day(c: char, rest: &std::iter::Peekable<std::str::Chars>) -> Option<(Option<(char, char)>, usize)> {
    if !c.eq_ignore_ascii_case(&'a') {
        return None;
    }
    let next: Vec<char> = rest.clone().take(4).collect();
    let is = |word: &str| next.len() >= word.len() && next.iter().zip(word.chars()).all(|(a, b)| a.eq_ignore_ascii_case(&b));
    if is("m/pm") {
        return Some((None, 4));
    }
    is("/p").then(|| (Some((c, next[1])), 2))
}

/// 3桁ごとに区切る。
pub(super) fn group(s: &str) -> String {
    let b = s.as_bytes();
    let mut o = String::new();
    for (i, c) in b.iter().enumerate() {
        if i > 0 && (b.len() - i).is_multiple_of(3) {
            o.push(',');
        }
        o.push(*c as char);
    }
    o
}

/// **書式の無いセル(標準)の数の書き方。**
///
/// LibreOffice の `rtl::math::doubleToString`(`Automatic` と
/// `DecimalPlaces_Max`)に合わせてあります。Excel も同じ見え方をします。
/// 発注者 2026-09-03「独自の判断でなくて、LibreOffice に合わせて。
/// PDF の表示を合わせるのに必要です」。
///
/// **10進の有効数字15桁です。** 倍精度は10進で17桁ぶんの情報を持ちますが、
/// 下の2桁は2進との変換で出る残りかすです。`=1.1-1` の中の値は
/// 0.1000000000000000888… で、これをそのまま書くと `0.10000000000000009` に
/// なります。15桁に丸めると `0.1` です。
///
/// 決め方は3つです。
///
/// 1. 整数で、倍精度が整数を1つ残らず表せる範囲(2^53 未満)なら、整数で書く
/// 2. 10の指数が -15 以下か 15 以上なら指数の形(仮数の小数は14桁)
/// 3. それ以外は小数点の形で、小数を `14 - 指数` 桁
///
/// 末尾の 0 と、残った小数点は落とします。境界(1E15 と 1E16、1E-14 と
/// 1E-15)は LibreOffice に実際に打たせて合わせました。
pub fn hyoujun_no_ji(n: f64) -> String {
    if n.is_nan() {
        return "NaN".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "INF".into() } else { "-INF".into() };
    }
    if n == 0.0 {
        return "0".into();
    }
    // 1. 倍精度が1つ残らず表せる範囲の整数は、そのまま整数で
    const SEIGO: f64 = 9_007_199_254_740_992.0; // 2^53
    if n.fract() == 0.0 && n.abs() < SEIGO {
        return format!("{}", n as i64);
    }
    let exp = juu_no_shisuu(n.abs());
    if exp <= -15 || exp >= 15 {
        // 2. 指数の形。指数は符号と3桁(LibreOffice の書き方)
        let kasuu = n / 10f64.powi(exp);
        let mut m = format!("{kasuu:.14}");
        suso_wo_otosu(&mut m);
        let fugou = if exp < 0 { '-' } else { '+' };
        return format!("{m}E{fugou}{:03}", exp.abs());
    }
    // 3. 小数点の形。有効数字15桁になるように小数の桁を決めます
    let keta = (14 - exp).clamp(0, 340) as usize;
    let mut s = format!("{n:.*}", keta);
    suso_wo_otosu(&mut s);
    s
}

/// 末尾の 0 と、残った小数点を落とします(小数点がある字にだけ効きます)
fn suso_wo_otosu(s: &mut String) {
    if !s.contains('.') {
        return;
    }
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
}

/// **10 の指数**(`x` は正の有限の数)。
///
/// `log10().floor()` では境目でずれます。99999999999999.9 の `log10` は
/// 倍精度で 14.0 ちょうどに丸まるので、指数が 13 ではなく 14 になり、
/// 小数の桁が1桁足りずに 100000000000000 と出ていました。
///
/// 10 の冪と比べ直す手もありますが、`10f64.powi(100)` は 1e100 と同じ数に
/// なりません(積み重ねた誤差が出ます)。Rust の `{:e}` は正しく丸めた
/// 10進を返すので、そこから指数を読みます。
fn juu_no_shisuu(x: f64) -> i32 {
    let s = format!("{x:e}");
    match s.rsplit_once('e') {
        Some((_, e)) => e.parse().unwrap_or(0),
        None => 0,
    }
}

/// **列に入らない数を、桁を減らして入れる候補。** 長い順に返します。
///
/// LibreOffice と Excel は、書式の無いセルの数が列に入らないとき、
/// 桁を減らして入る形にします。`###` を出すのは、いちばん短い形でも
/// 入らないときだけです。実測(1.2cm の列)では `=1/3` が `0.3333`、
/// `=1/3*10000000` が `3E+06` と出ました。うちは `###` にしていました。
///
/// 呼ぶ側が、頭から順に「この列に入るか」を見て、最初に入った物を使います。
/// 幅は書体で測るので、ここでは字の数を決めません。
///
/// 並びは、小数点の形を桁の多い順に、次に指数の形を桁の多い順です。
/// **指数の桁は最低2桁**です(LibreOffice の幅に合わせる道はこの形です。
/// 幅に余裕があるときの `1E+016` とは違います — あちらは別の道を通ります)。
pub fn hyoujun_no_kouho(n: f64) -> Vec<String> {
    let mut v = Vec::new();
    if !n.is_finite() || n == 0.0 {
        return v;
    }
    let exp = juu_no_shisuu(n.abs());
    // 小数点の形。小数の桁を減らしていきます。
    //
    // **有効数字を1桁は残します。** 0.000012345 で小数を0桁まで減らすと
    // `0` になり、0 でない数を 0 と見せることになります。LibreOffice は
    // そうならず、`1E-05` に切り替えます
    if (-15..15).contains(&exp) {
        let hajime = (14 - exp).clamp(0, 20);
        let owari = if exp < 0 { -exp } else { 0 };
        for d in (owari..=hajime).rev() {
            let mut s = crate::round15::fixed(n, d as usize);
            suso_wo_otosu(&mut s);
            v.push(s);
        }
    }
    // 指数の形。仮数の桁を減らしていきます
    let kasuu = n / 10f64.powi(exp);
    let fugou = if exp < 0 { '-' } else { '+' };
    for m in (0..=14).rev() {
        let mut k = crate::round15::fixed(kasuu, m as usize);
        suso_wo_otosu(&mut k);
        v.push(format!("{k}E{fugou}{:02}", exp.abs()));
    }
    v.dedup();
    v
}

/// The number format code with `shift` more (or fewer) digits after the decimal point, as the
/// buttons "Increase decimal" and "Decrease decimal" make it (Euro-Office, `NumFormat.shiftFormat`).
/// Every section that shows a number is changed: a point and zeros are put after the last digit
/// place when there is no point yet (`0%` becomes `0.0%`), and the point goes when no digit is
/// left after it. None for a format that shows dates, times, fractions or text only.
pub fn shift_decimals(code: &str, shift: i32) -> Option<String> {
    let mut out: Vec<String> = Vec::new();
    let mut changed = false;
    for section in split_sections(code) {
        match shift_section(&section, shift) {
            Some(s) => {
                changed = true;
                out.push(s);
            }
            None => out.push(section),
        }
    }
    changed.then(|| out.join(";"))
}

/// Cuts a format code at the semicolons that are not quoted or escaped
fn split_sections(code: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut quote = false;
    let mut bracket = false;
    let mut chars = code.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' if !bracket => quote = !quote,
            '[' if !quote => bracket = true,
            ']' if !quote => bracket = false,
            ';' if !quote && !bracket => {
                parts.push(String::new());
                continue;
            }
            '\\' | '_' | '*' if !quote && !bracket => {
                let last = parts.last_mut().unwrap();
                last.push(c);
                if let Some(n) = chars.next() {
                    last.push(n);
                }
                continue;
            }
            _ => {}
        }
        parts.last_mut().unwrap().push(c);
    }
    parts
}

fn shift_section(section: &str, shift: i32) -> Option<String> {
    // Tokens: (text, kind) with kind 0 = other, 1 = digit place (0 # ?), 2 = decimal point
    let mut toks: Vec<(String, u8)> = Vec::new();
    let mut quote = false;
    let mut bracket = false;
    let mut chars = section.chars().peekable();
    let mut has_digit = false;
    while let Some(c) = chars.next() {
        if quote {
            toks.push((c.to_string(), 0));
            if c == '"' {
                quote = false;
            }
            continue;
        }
        if bracket {
            toks.push((c.to_string(), 0));
            if c == ']' {
                bracket = false;
            }
            continue;
        }
        match c {
            '"' => {
                quote = true;
                toks.push((c.to_string(), 0));
            }
            '[' => {
                bracket = true;
                toks.push((c.to_string(), 0));
            }
            '\\' | '_' | '*' => {
                let mut s = c.to_string();
                if let Some(n) = chars.next() {
                    s.push(n);
                }
                toks.push((s, 0));
            }
            // Dates, times, text and fractions have no decimals to move
            'y' | 'Y' | 'd' | 'D' | 'h' | 'H' | 's' | 'S' | 'm' | 'M' | '@' | '/' | 'g' | 'G' | 'b' | 'B' | 'a' | 'A' => {
                // A letter of "General" or "AM/PM" also lands here: those are not number formats
                return None;
            }
            '0' | '#' | '?' => {
                has_digit = true;
                toks.push((c.to_string(), 1));
            }
            '.' => toks.push((c.to_string(), 2)),
            _ => toks.push((c.to_string(), 0)),
        }
    }
    if !has_digit {
        return None;
    }
    let point = toks.iter().position(|t| t.1 == 2);
    let digits_after = |p: usize| {
        let mut n = 0;
        for t in &toks[p + 1..] {
            if t.1 == 1 { n += 1 } else { break }
        }
        n
    };
    let max = 30i32;
    let res: Vec<(String, u8)> = match point {
        Some(p) => {
            let n = digits_after(p);
            let want = (n + shift).clamp(0, max);
            let last = toks[p + 1..].iter().take_while(|t| t.1 == 1).last().map(|t| t.0.clone()).unwrap_or_else(|| "0".into());
            let mut v: Vec<(String, u8)> = toks[..p].to_vec();
            if want > 0 {
                v.push((".".into(), 2));
                for i in 0..want {
                    // Keep the places that were there; new ones repeat the last
                    let t = toks.get(p + 1 + i as usize).filter(|t| t.1 == 1 && i < n).map(|t| t.0.clone()).unwrap_or_else(|| last.clone());
                    v.push((t, 1));
                }
            }
            v.extend(toks[p + 1 + n as usize..].iter().cloned());
            v
        }
        None if shift > 0 => {
            // After the last digit place of the whole part
            let last = toks.iter().rposition(|t| t.1 == 1).unwrap();
            let mut v: Vec<(String, u8)> = toks[..=last].to_vec();
            v.push((".".into(), 2));
            for _ in 0..shift.min(max) {
                v.push(("0".into(), 1));
            }
            v.extend(toks[last + 1..].iter().cloned());
            v
        }
        None => return Some(section.to_string()),
    };
    Some(res.into_iter().map(|t| t.0).collect())
}

#[cfg(test)]
mod shift_decimals_tests {
    use super::shift_decimals;

    #[test]
    fn digits_after_the_point_are_added_and_removed_like_euro_office() {
        assert_eq!(shift_decimals("0", 1).as_deref(), Some("0.0"));
        assert_eq!(shift_decimals("0.00", 1).as_deref(), Some("0.000"));
        assert_eq!(shift_decimals("0.00", -1).as_deref(), Some("0.0"));
        assert_eq!(shift_decimals("0.0", -1).as_deref(), Some("0"));
        assert_eq!(shift_decimals("0", -1).as_deref(), Some("0"));
        assert_eq!(shift_decimals("0%", 1).as_deref(), Some("0.0%"));
        assert_eq!(shift_decimals("0.00%", -1).as_deref(), Some("0.0%"));
        assert_eq!(shift_decimals("#,##0.00", -1).as_deref(), Some("#,##0.0"));
        assert_eq!(shift_decimals("\"¥\"#,##0", 1).as_deref(), Some("\"¥\"#,##0.0"));
        assert_eq!(shift_decimals("0.00;[Red]-0.00", 1).as_deref(), Some("0.000;[Red]-0.000"));
        assert_eq!(shift_decimals("0.00E+00", 1).as_deref(), Some("0.000E+00"));
        assert_eq!(shift_decimals("yyyy/mm/dd", 1), None);
        assert_eq!(shift_decimals("@", 1), None);
        assert_eq!(shift_decimals("# ?/?", 1), None);
    }
}

#[cfg(test)]
mod date_code_tests {
    use super::*;

    /// A date code with text beside it needs no quotes (ECMA-376 18.8.30, 18.8.31)
    #[test]
    fn date_codes_with_bare_text_beside_them() {
        // 46204 is 2026-07-01; .5625 of a day is 13:30
        for (n, code, want) in [
            (46204.0, "m月", "7月"),
            (46204.0, "m", "7"),
            (46204.0, "mm", "07"),
            (46204.0, "d日", "1日"),
            (46204.0, "yyyy年m月d日", "2026年7月1日"),
            (46204.0, "m月d日(aaa)", "7月1日(水)"),
            (46204.5625, "h時mm分", "13時30分"),
            (46204.5625, "h時", "13時"),
            (46204.5625, "s秒", "0秒"),
            (46204.0, "[$-411]ggge年", "令和8年"),
            (46204.0, "[$-411]ge.m.d", "R8.7.1"),
            (46204.5625, "h:mm AM/PM", "1:30 PM"),
            (46204.0, "hh:mm am/pm", "12:00 AM"),
            (46204.5625, "h:mm A/P", "1:30 P"),
            (46204.5625, "[$-411]AM/PM h:mm", "午後 1:30"),
            (46204.5625, "午後h時", "午後13時"),
            (1.5625, "[h]:mm", "37:30"),
            (1.5625, "[h]時間mm分", "37時間30分"),
            (46204.5625061342, "mm:ss.00", "30:00.53"),
            (46204.5625, "h:mm:ss.000", "13:30:00.000"),
            (1234.5, "0\"m\"", "1235m"),
            (5.0, "#,##0 m", "5 m"),
        ] {
            assert_eq!(format_value_plain(&Value::Number(n), Some(code), false), want, "{code}");
        }
    }
}
