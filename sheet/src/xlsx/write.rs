//! **xlsx を書く。** こちらが作り直す部品以外は、原本から持ち越す。
//!
//! 図形・テーマ・印刷設定・文書情報は原本のまま写す。**理解しない部品を
//! 壊さない**ための作りで、`write_with` に原本を渡すとそれが効く。

use std::io::{Cursor, Read, Seek, Write};

use quick_xml::events::{BytesEnd, BytesStart, BytesText, Event};
use quick_xml::{Reader, Writer};

use book::{Book, Cell, Pos, Sheet, Value};

use super::read::{attr, local, parse_rels, resolve_book_target, resolve_target, sheet_part_no, sheet_parts};

/// localSheetId 属性の頭(引用符の入れ子を避けるため定数で持つ)
pub(super) const SID_ATTR: &str = "localSheetId=\"";

// ---------- 書く ----------

pub(super) const CT: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>__SHEETS__<Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/></Types>"#;

pub(super) const RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;

pub(super) const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
/// スレッドのコメントの名前空間(2018。Excel 365 以降がこちらを見る)
pub(super) const TCNS: &str =
    "http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments";

/// 番号から決まった形の GUID を作る。
///
/// **乱数を使わない。** 同じブックを2回書いたら同じ物が出てほしい —
/// 差分が読めなくなるし、試験も書けない。Excel は中身を見ず、
/// 一意であることしか要求しない
pub(super) fn guid(n: usize) -> String {
    format!("{{00000000-0000-0000-0000-{n:012X}}}")
}
pub(super) const RNS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// The look of the dxf a colour filter points to (a fill, or a font colour).
fn color_filter_look(c: &book::FilterCrit) -> Option<book::CondLook> {
    match c {
        book::FilterCrit::Color { font, rgb: Some(rgb) } => Some(if *font {
            book::CondLook { color: Some(rgb.clone()), ..Default::default() }
        } else {
            book::CondLook { fill: Some(rgb.clone()), ..Default::default() }
        }),
        _ => None,
    }
}

/// `<sortState>` of a sort (ECMA-376 18.3.1.92).
fn sort_state_xml(st: &book::SortState) -> String {
    let rng = |a: book::Pos, b: book::Pos| format!("{}:{}", a.a1(), b.a1());
    let mut x = format!(r#"<sortState ref="{}""#, rng(st.a, st.b));
    if st.by_row {
        x.push_str(r#" columnSort="1""#);
    }
    if st.case_sensitive {
        x.push_str(r#" caseSensitive="1""#);
    }
    x.push('>');
    for k in &st.keys {
        let (a, b) = if st.by_row {
            (book::Pos::new(k.index, st.a.col), book::Pos::new(k.index, st.b.col))
        } else {
            (book::Pos::new(st.a.row, k.index), book::Pos::new(st.b.row, k.index))
        };
        // The key range leaves out the header row of a column sort
        let (a, b) = if st.by_row { (a, b) } else { (book::Pos::new(a.row + 1, a.col), b) };
        x.push_str(&format!(
            r#"<sortCondition{} ref="{}"/>"#,
            if k.desc { r#" descending="1""# } else { "" },
            rng(a, b)
        ));
    }
    x.push_str("</sortState>");
    x
}

/// `[Content_Types].xml` without the `Override`s whose `PartName` `drop` accepts. The
/// attributes may come in any order and use either quote.
fn remove_overrides(ct: &str, drop: impl Fn(&str) -> bool) -> String {
    let mut out = String::with_capacity(ct.len());
    let mut rest = ct;
    while let Some(i) = rest.find("<Override") {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let Some(j) = tail.find('>') else {
            out.push_str(tail);
            return out;
        };
        let el = &tail[..=j];
        let part = el.find("PartName=").and_then(|k| {
            let v = &el[k + "PartName=".len()..];
            let q = v.chars().next()?;
            let v = &v[1..];
            v.find(q).map(|e| v[..e].to_string())
        });
        if !part.as_deref().is_some_and(&drop) {
            out.push_str(el);
        }
        rest = &tail[j + 1..];
    }
    out.push_str(rest);
    out
}

/// Whether `bytes` is well-formed XML (the parts that are carried as they are must be)
fn well_formed(bytes: &[u8]) -> bool {
    let mut r = Reader::from_reader(bytes);
    let mut buf = Vec::new();
    loop {
        match r.read_event_into(&mut buf) {
            Ok(Event::Eof) => return true,
            Err(_) => return false,
            // The attributes are read only when asked for
            Ok(Event::Start(e) | Event::Empty(e)) => {
                if e.attributes().any(|a| a.is_err()) {
                    return false;
                }
                // The parser does not require a space between two attributes
                let raw: &[u8] = e.as_ref();
                let mut quote = 0u8;
                for w in raw.windows(2) {
                    if quote == 0 {
                        if w[0] == b'"' || w[0] == b'\'' {
                            quote = w[0];
                        }
                    } else if w[0] == quote {
                        quote = 0;
                        if !w[1].is_ascii_whitespace() && w[1] != b'/' {
                            return false;
                        }
                    }
                }
            }
            _ => {}
        }
        buf.clear();
    }
}

#[cfg(test)]
pub(super) fn well_formed_for_test(bytes: &[u8]) -> bool {
    well_formed(bytes)
}

/// The inner XML of the top-level `dxfs` of a styles.xml and the number of `dxf` in it
/// (ECMA-376 18.8.15). `x14:dxfs` of an `extLst` is not matched.
fn original_dxfs(styles: &str) -> (String, usize) {
    let Some(i) = styles.find("<dxfs") else { return (String::new(), 0) };
    let Some(open_end) = styles[i..].find('>').map(|j| i + j) else { return (String::new(), 0) };
    if styles[..=open_end].ends_with("/>") {
        return (String::new(), 0);
    }
    let Some(close) = styles[open_end..].find("</dxfs>").map(|j| open_end + j) else {
        return (String::new(), 0);
    };
    let inner = &styles[open_end + 1..close];
    let n = inner.matches("<dxf>").count() + inner.matches("<dxf ").count() + inner.matches("<dxf/>").count();
    (inner.to_string(), n)
}

/// `<autoFilter>` with the filter of every column (ECMA-376 18.3.2.1). `with_sort` puts the
/// sort inside it, as a table does.
fn auto_filter_xml(f: &book::SheetFilter, dxfs: &[book::CondLook], dxf_off: usize, with_sort: bool) -> String {
    use book::{FilterCrit, FilterOp as O};
    let mut x = format!(r#"<autoFilter ref="{}:{}""#, f.a.a1(), f.b.a1());
    let sort = if with_sort { f.sort.as_ref() } else { None };
    if f.cols.is_empty() && sort.is_none() {
        x.push_str("/>");
        return x;
    }
    x.push('>');
    let cond = |op: O, v: &str| -> (&'static str, String) {
        match op {
            O::Eq => ("equal", v.to_string()),
            O::Ne => ("notEqual", v.to_string()),
            O::Gt => ("greaterThan", v.to_string()),
            O::Ge => ("greaterThanOrEqual", v.to_string()),
            O::Lt => ("lessThan", v.to_string()),
            O::Le => ("lessThanOrEqual", v.to_string()),
            O::Begins => ("equal", format!("{v}*")),
            O::NotBegins => ("notEqual", format!("{v}*")),
            O::Ends => ("equal", format!("*{v}")),
            O::NotEnds => ("notEqual", format!("*{v}")),
            O::Contains => ("equal", format!("*{v}*")),
            O::NotContains => ("notEqual", format!("*{v}*")),
        }
    };
    for c in &f.cols {
        x.push_str(&format!(r#"<filterColumn colId="{}">"#, c.col.saturating_sub(f.a.col)));
        match &c.crit {
            FilterCrit::Values { shown, blank } => {
                x.push_str(if *blank { r#"<filters blank="1">"# } else { "<filters>" });
                for v in shown {
                    x.push_str(&format!(r#"<filter val="{}"/>"#, esc(v)));
                }
                x.push_str("</filters>");
            }
            FilterCrit::Custom { a, b, and } => {
                x.push_str(if *and { r#"<customFilters and="1">"# } else { "<customFilters>" });
                for (op, v) in std::iter::once(a).chain(b.iter()) {
                    let (name, val) = cond(*op, v);
                    x.push_str(&format!(r#"<customFilter operator="{name}" val="{}"/>"#, esc(&val)));
                }
                x.push_str("</customFilters>");
            }
            FilterCrit::Top10 { top, count, percent } => {
                x.push_str(&format!(
                    r#"<top10{}{} val="{count}"/>"#,
                    if *top { "" } else { r#" top="0""# },
                    if *percent { r#" percent="1""# } else { "" },
                ));
            }
            FilterCrit::Average { above } => {
                x.push_str(&format!(
                    r#"<dynamicFilter type="{}"/>"#,
                    if *above { "aboveAverage" } else { "belowAverage" }
                ));
            }
            FilterCrit::Color { font, .. } => {
                let id = color_filter_look(&c.crit).and_then(|l| dxfs.iter().position(|p| *p == l).map(|i| i + dxf_off));
                x.push_str(&format!(
                    r#"<colorFilter{}{}/>"#,
                    id.map(|i| format!(r#" dxfId="{i}""#)).unwrap_or_default(),
                    if *font { r#" cellColor="0""# } else { "" },
                ));
            }
        }
        x.push_str("</filterColumn>");
    }
    if let Some(st) = sort {
        x.push_str(&sort_state_xml(st));
    }
    x.push_str("</autoFilter>");
    x
}

/// The attributes and the child element of a `tableColumn` for what its total row holds
/// (ECMA-376 18.5.1.3): a `SUBTOTAL` of a known function is `totalsRowFunction`, another formula
/// is `custom` with its `totalsRowFormula`, a text is `totalsRowLabel`.
fn total_column_xml(text: Option<&str>) -> (String, String) {
    let Some(t) = text else { return (String::new(), String::new()) };
    let Some(f) = t.strip_prefix('=') else {
        return (format!(r#" totalsRowLabel="{}""#, esc(t)), String::new());
    };
    let up = f.trim().to_ascii_uppercase();
    let name = up
        .strip_prefix("SUBTOTAL(")
        .and_then(|r| r.split(',').next())
        .and_then(|n| n.trim().parse::<u32>().ok())
        .and_then(|n| match n {
            1 | 101 => Some("average"),
            2 | 102 => Some("countNums"),
            3 | 103 => Some("count"),
            4 | 104 => Some("max"),
            5 | 105 => Some("min"),
            7 | 107 => Some("stdDev"),
            9 | 109 => Some("sum"),
            10 | 110 => Some("var"),
            _ => None,
        });
    match name {
        Some(n) => (format!(r#" totalsRowFunction="{n}""#), String::new()),
        None => (r#" totalsRowFunction="custom""#.to_string(), format!("<totalsRowFormula>{}</totalsRowFormula>", esc(f))),
    }
}

/// Text for a string of a cell or a comment. A character that XML 1.0 cannot hold is written as
/// `_xHHHH_`, and a literal `_xHHHH_` as `_x005F_xHHHH_` (ECMA-376 22.9.2.19 ST_Xstring)
pub(super) fn esc_xstring(s: &str) -> String {
    esc(&escape_controls(s))
}

/// [`esc_xstring`] without the escapes of XML itself, for a writer that adds those
fn escape_controls(s: &str) -> String {
    let mut plain = String::with_capacity(s.len());
    let b = s.as_bytes();
    let mut i = 0;
    for (k, ch) in s.char_indices() {
        if k < i {
            continue;
        }
        let looks_coded = ch == '_' && k + 7 <= b.len() && b[k + 1] == b'x' && b[k + 6] == b'_'
            && b[k + 2..k + 6].iter().all(u8::is_ascii_hexdigit);
        if looks_coded {
            plain.push_str("_x005F_");
        } else if matches!(ch, '\u{0}'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}') {
            plain.push_str(&format!("_x{:04X}_", ch as u32));
        } else {
            plain.push(ch);
        }
        i = k + ch.len_utf8();
    }
    plain
}

pub(super) fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
     .replace('"', "&quot;")
}

/// definedName の中身を (シート名, "A1" か "A1:B2") に分ける。
/// 'Sheet 1'!$A$1 の引用も解く。理解できない形なら None(原文で持ち越す側)。
pub(super) fn split_defined(target: &str) -> Option<(String, String)> {
    let (sheet, r) = target.split_once('!')?;
    let sheet = sheet.trim();
    let sheet = if let Some(q) = sheet.strip_prefix('\'') {
        q.strip_suffix('\'')?.replace("''", "'")
    } else {
        sheet.to_string()
    };
    let plain: String = r.chars().filter(|c| *c != '$').collect();
    // A1 か A1:B2 の形だけ。複数範囲(カンマ)や行・列全体は理解しない
    let ok = match plain.split_once(':') {
        Some((a, b)) => Pos::parse(a).is_some() && Pos::parse(b).is_some(),
        None => Pos::parse(&plain).is_some(),
    };
    // A part without `$` moves with the cell that uses the name. A reference with some `$` is
    // held as written; one without any is kept as text, as the model reads that as absolute
    let parts = if r.contains(':') { 2 } else { 1 };
    match r.matches('$').count() {
        0 => None,
        n if n == 2 * parts => ok.then_some((sheet, plain)),
        _ => ok.then_some((sheet, r.to_string())),
    }
}

/// "A1" / "A1:B2" → "$A$1" / "$A$1:$B$2". A reference that has a `$` is already as it shall be
pub(super) fn dollars(r: &str) -> String {
    if r.contains('$') {
        return r.to_string();
    }
    let one = |s: &str| -> String {
        let split = s.find(|c: char| c.is_ascii_digit()).unwrap_or(s.len());
        let (c, n) = s.split_at(split);
        format!("${c}${n}")
    };
    match r.split_once(':') {
        Some((a, b)) => format!("{}:{}", one(a), one(b)),
        None => one(r),
    }
}

/// 原本の workbook.xml の definedNames を、こちらの塊に置き換える。
/// 原文の workbook.xml の <sheet> に state="hidden" を差し替える。
/// **知らない属性は残す** — 名前・sheetId・r:id はそのまま。
/// 原本の workbook.xml の計算方法(calcPr calcMode)をこちらのモデルに合わせる。
/// 他の属性(calcId 等)は据え置く。calcPr が無い原本に手動を書くときは
/// definedNames の後(スキーマの順)に差し込む
/// calcPr の1本(新規保存)。手動と反復のどちらも無ければ空
pub(super) fn calc_pr_xml(book: &Book) -> String {
    let mut attrs = String::new();
    if book.calc_manual {
        attrs.push_str(r#" calcMode="manual""#);
    }
    if let Some((n, d)) = book.calc_iter {
        attrs.push_str(&format!(r#" iterate="1" iterateCount="{n}" iterateDelta="{d}""#));
    }
    if book.r1c1 {
        attrs.push_str(r#" refMode="R1C1""#);
    }
    if attrs.is_empty() { String::new() } else { format!("<calcPr{attrs}/>") }
}

/// calcPr の iterate 系3属性を差し替える(付ける/外す)。
/// calcPr の refMode 属性を差し替える(付ける/外す)。
pub(super) fn patch_refmode(tag: &str, r1c1: bool) -> String {
    let mut t = tag.to_string();
    while let Some(a) = t.find(" refMode=\"") {
        let vstart = a + " refMode=\"".len();
        let Some(vend) = t[vstart..].find('"') else { break };
        t.replace_range(a..vstart + vend + 1, "");
    }
    if r1c1 {
        if let Some(stripped) = t.strip_suffix("/>") {
            t = format!("{stripped} refMode=\"R1C1\"/>");
        } else if let Some(stripped) = t.strip_suffix('>') {
            t = format!("{stripped} refMode=\"R1C1\">");
        }
    }
    t
}

pub(super) fn patch_iterate(tag: &str, iter: Option<(u32, f64)>) -> String {
    let mut t = tag.to_string();
    for name in ["iterate", "iterateCount", "iterateDelta"] {
        while let Some(a) = t.find(&format!(" {name}=\"")) {
            let vstart = a + name.len() + 3;
            let Some(vend) = t[vstart..].find('"') else { break };
            t.replace_range(a..vstart + vend + 1, "");
        }
    }
    if let Some((n, d)) = iter {
        let ins = format!(r#" iterate="1" iterateCount="{n}" iterateDelta="{d}""#);
        if let Some(stripped) = t.strip_suffix("/>") {
            t = format!("{stripped}{ins}/>");
        } else if let Some(stripped) = t.strip_suffix('>') {
            t = format!("{stripped}{ins}>");
        }
    }
    t
}

pub(super) fn patch_calc_pr(workbook: &str, manual: bool) -> String {
    let mode = if manual { "manual" } else { "auto" };
    if let Some(start) = workbook.find("<calcPr") {
        let Some(len) = workbook[start..].find('>') else { return workbook.into() };
        let tag = &workbook[start..start + len + 1];
        let new_tag = if let Some(a) = tag.find("calcMode=\"") {
            // 既にある calcMode の値だけ差し替える
            let vstart = a + "calcMode=\"".len();
            match tag[vstart..].find('"') {
                Some(vend) => format!("{}{}{}", &tag[..vstart], mode, &tag[vstart + vend..]),
                None => return workbook.into(),
            }
        } else if manual {
            tag.replacen("<calcPr", r#"<calcPr calcMode="manual""#, 1)
        } else {
            return workbook.into(); // calcMode 無し=自動。触らない
        };
        format!("{}{}{}", &workbook[..start], new_tag, &workbook[start + len + 1..])
    } else if manual {
        // calcPr が無い原本。definedNames の後(無ければ sheets の後)に差し込む
        let ins = r#"<calcPr calcMode="manual"/>"#;
        if let Some(p) = workbook.find("</definedNames>") {
            let at = p + "</definedNames>".len();
            format!("{}{}{}", &workbook[..at], ins, &workbook[at..])
        } else if let Some(p) = workbook.find("</sheets>") {
            let at = p + "</sheets>".len();
            format!("{}{}{}", &workbook[..at], ins, &workbook[at..])
        } else {
            workbook.into()
        }
    } else {
        workbook.into()
    }
}

/// workbook.xml の `<sheet>` から `r:id` を**並び順に**拾う。
/// 書き出しで「どの部品がどのシートの物か」を読みと同じ道理で解くのに使う
pub(super) fn sheet_rids(xml: &str) -> Vec<Option<String>> {
    let mut r = Reader::from_str(xml);
    let mut out = Vec::new();
    let mut buf = Vec::new();
    loop {
        match r.read_event_into(&mut buf) {
            Ok(Event::Eof) | Err(_) => break,
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) if local(e.name().as_ref()) == b"sheet" => {
                out.push(attr(&e, "id"));
            }
            _ => {}
        }
        buf.clear();
    }
    out
}

/// 原本のブックの rels を、書き出す番号へ向け直す。
///
/// 本体は `<sheet>` の並び順に `sheet1..N` と振り直して書くので、
/// **原本の的を持ち越すと `<sheet>` が別の部品を指す** — 消した跡や
/// 並べ替えで、rId の順と部品の番号は離れているため。
/// `rids` は原本の `<sheet>` の並び順の `r:id`
/// **ブックの標準の書体(名前, pt)。** ブックが言っていれば(読んだ xlsx)それ、
/// 無ければ名前なしの標準の大きさ(`book::DEFAULT_CELL_PT`、11pt)。
/// Excel は標準の大きさで行の既定の高さを決めるので、書かないと機械ごとに
/// 違う紙になる(2026-09-08)
pub(super) fn default_font_of(book: &Book) -> (String, f32) {
    // 名前はブックが言っているときだけ。こちらの機械の書体の名前は書かない
    // (読み戻しで素のセルに名前が付いて、往復で書式が変わる)。Excel は
    // 名前の無い書体を自分の既定の字面で描く — 大きさが同じなら行の高さも
    // 同じになり、こちらの紙とほぼ同じ紙になる
    book.default_font.clone().unwrap_or((String::new(), book::DEFAULT_CELL_PT))
}

/// コメントを書いた人の一覧(xl/persons/person.xml)への関係。**部品を書くなら
/// 必ず一緒に書く。** 部品だけあって関係が無いと、Excel はスレッド形式の
/// コメントの人を引けず、壊れたファイルと見て開かない(2026-09-08、Mac の
/// Excel で確かめた。出勤簿の xlsx が黙って開かなかった)
/// Excel が xlsx の `<v>` に受けるエラーの字。他(エンジンの `#ERROR!` など)は
/// `#VALUE!` に寄せる — Excel は知らない字を壊れたファイルと見る
pub(super) fn excel_error(e: &str) -> &str {
    const OK: &[&str] = &[
        "#NULL!", "#DIV/0!", "#VALUE!", "#REF!", "#NAME?", "#NUM!", "#N/A",
        "#GETTING_DATA", "#SPILL!", "#CALC!", "#FIELD!", "#CONNECT!", "#BLOCKED!", "#UNKNOWN!",
    ];
    if OK.contains(&e) { e } else { "#VALUE!" }
}

pub(super) const PERSON_REL: &str = r#"<Relationship Id="rIdPS" Type="http://schemas.microsoft.com/office/2017/10/relationships/person" Target="persons/person.xml"/>"#;

/// スレッド形式のコメントが1つでもあるか(= persons の部品を書くか)
pub(super) fn has_persons(book: &Book) -> bool {
    book.sheets.iter().any(|s| s.comments.values().any(|t| !t.entries.is_empty()))
}

pub(super) fn patch_book_rels(rels: &str, rids: &[Option<String>], plan: &SheetPlan, persons: bool, chart: &[bool]) -> String {
    let mut inner = String::new();
    let mut have = vec![false; plan.rids.len()];
    for (id, ty, target, ext) in parse_rels(rels) {
        let at = rids.iter().position(|r| r.as_deref() == Some(id.as_str())).and_then(|k| plan.now_at(k));
        if let Some(k) = at {
            have[k] = true;
        }
        let (ty, target) = match at {
            // A chart sheet is carried as it was (its part is not written again)
            Some(k) if chart.get(k) == Some(&true) => (ty, target),
            // 書き出す並びの番号へ。中身も worksheet として書くので型も揃える
            Some(k) => (format!("{RNS}/worksheet"), format!("worksheets/sheet{}.xml", k + 1)),
            // `<sheet>` から指されていないシートの項は落とす。
            // 書き出す部品に無いものを残すと Excel が「修復」に入る
            None if ty.ends_with("/worksheet") || ty.ends_with("/chartsheet") => continue,
            // A VBA project is not carried (see `is_vba_part`), so its relationship goes too
            None if !book::macros::keep_vba() && (ty.ends_with("/vbaProject") || ty.ends_with("/vbaProjectSignature")) => continue,
            // The theme is always written as `theme1.xml` (the original's
            // part, such as Excel's `theme11.xml`, is not carried)
            None if ty.ends_with("/theme") => (ty, "theme/theme1.xml".to_string()),
            None => (ty, target),
        };
        inner.push_str(&format!(
            r#"<Relationship Id="{}" Type="{}" Target="{}"{}/>"#,
            esc(&id),
            esc(&ty),
            esc(&target),
            if ext { r#" TargetMode="External""# } else { "" }
        ));
    }
    // The sheets that the original does not have
    for (k, rid) in plan.rids.iter().enumerate().filter(|(k, _)| !have[*k]) {
        inner.push_str(&format!(
            r#"<Relationship Id="{}" Type="{RNS}/worksheet" Target="worksheets/sheet{}.xml"/>"#,
            esc(rid), k + 1
        ));
    }
    // **共有文字列の関係は必ず要る。** こちらは必ず xl/sharedStrings.xml を
    // 書き、セルは t="s" の索引で字を指す — 関係が無いと、厳密な読み手
    // (openpyxl / lxml)は文字列の表を見つけられず添字が外れる。
    // openpyxl が作った原本には**この関係が無い**ので、持ち越しだけでは
    // 落ちる(2026-08-13、テーブルの検分で踏んだ)
    if persons && !inner.contains("/relationships/person\"") {
        inner.push_str(PERSON_REL);
    }
    if !inner.contains("/relationships/theme\"") {
        let mut id = "rIdTH".to_string();
        let mut n = 2;
        while inner.contains(&format!("Id=\"{id}\"")) {
            id = format!("rIdTH{n}");
            n += 1;
        }
        inner.push_str(&format!(
            r#"<Relationship Id="{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme" Target="theme/theme1.xml"/>"#
        ));
    }
    if !inner.contains("/sharedStrings\"") {
        let mut id = "rIdSS".to_string();
        let mut n = 2;
        while inner.contains(&format!("Id=\"{id}\"")) {
            id = format!("rIdSS{n}");
            n += 1;
        }
        inner.push_str(&format!(
            r#"<Relationship Id="{id}" Type="{RNS}/sharedStrings" Target="sharedStrings.xml"/>"#
        ));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
         {inner}</Relationships>"
    )
}

/// How the sheets of the workbook go with the sheets of the original file, and what the
/// written `<sheets>` says of each.
pub(super) struct SheetPlan {
    /// For each sheet of the workbook, its place in the original (`None`: not in it)
    pub from: Vec<Option<usize>>,
    /// The `sheetId` of each sheet
    pub ids: Vec<u32>,
    /// The `r:id` of each sheet
    pub rids: Vec<String>,
    /// The `<sheet>` elements of the original, as written there
    tags: Vec<String>,
    /// Whether sheets were added, removed, moved or renamed
    pub changed: bool,
}

/// The `<sheet>` elements of a workbook.xml with the place of the content of `<sheets>`
fn sheet_tags(workbook: &str) -> (Option<(usize, usize)>, Vec<String>) {
    let mut r = Reader::from_str(workbook);
    let (mut from, mut span, mut tags) = (None, None, Vec::new());
    loop {
        let at = r.buffer_position() as usize;
        match r.read_event() {
            Ok(Event::Eof) | Err(_) => break,
            Ok(Event::Start(e)) if local(e.name().as_ref()) == b"sheets" => from = Some(r.buffer_position() as usize),
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) if from.is_some() && local(e.name().as_ref()) == b"sheet" => {
                tags.push(workbook[at..r.buffer_position() as usize].to_string());
            }
            Ok(Event::End(e)) if local(e.name().as_ref()) == b"sheets" => {
                span = from.map(|a| (a, at));
                break;
            }
            _ => {}
        }
    }
    (span, tags)
}

/// The value of an attribute in the text of a start tag, as it is written, with its place
fn tag_attr(tag: &str, name: &str) -> Option<(usize, usize, String)> {
    let b = tag.as_bytes();
    let mut i = 0;
    while let Some(k) = tag[i..].find(name) {
        let a = i + k;
        let e = a + name.len();
        i = e;
        if a == 0 || !b[a - 1].is_ascii_whitespace() {
            continue;
        }
        let rest = tag[e..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else { continue };
        let rest = rest.trim_start();
        let q = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let v = tag.len() - rest.len() + 1;
        let len = tag[v..].find(q)?;
        return Some((a, v + len + 1, tag[v..v + len].to_string()));
    }
    None
}

/// The start tag with the attribute set to `value` (escaped here), or without it
fn set_tag_attr(tag: &str, name: &str, value: Option<&str>) -> String {
    let text = value.map(|v| format!("{name}=\"{}\"", esc(v)));
    match (tag_attr(tag, name), text) {
        (Some((a, b, _)), Some(t)) => format!("{}{t}{}", &tag[..a], &tag[b..]),
        (Some((a, b, _)), None) => format!("{}{}", tag[..a].trim_end(), &tag[b..]),
        (None, Some(t)) => {
            let cut = tag.len() - if tag.ends_with("/>") { 2 } else { 1 };
            format!("{} {t}{}", tag[..cut].trim_end(), &tag[cut..])
        }
        (None, None) => tag.to_string(),
    }
}

fn sheet_state(sh: &book::Sheet) -> Option<&'static str> {
    match (sh.hidden, sh.very_hidden) {
        (true, true) => Some("veryHidden"),
        (true, false) => Some("hidden"),
        _ => None,
    }
}

impl SheetPlan {
    /// `workbook` and `rels` are the parts of the original (empty when there is none)
    pub fn new(book: &Book, workbook: &str, rels: &str) -> SheetPlan {
        let (_, tags) = sheet_tags(workbook);
        let mut file_ids: Vec<Option<u32>> =
            tags.iter().map(|t| tag_attr(t, "sheetId").and_then(|v| v.2.trim().parse().ok())).collect();
        let last = book::fill_sheet_ids(&mut file_ids, 0);
        let mut from: Vec<Option<usize>> =
            book.sheets.iter().map(|s| s.file_id.and_then(|id| file_ids.iter().position(|f| *f == Some(id)))).collect();
        // The second sheet with the same number is a copy
        for i in 0..from.len() {
            if from[i].is_some() && from[..i].contains(&from[i]) {
                from[i] = None;
            }
        }
        // A workbook that was never numbered (made in code and written over an earlier save of
        // it): its sheets are found by name
        for i in 0..from.len() {
            if book.sheets[i].file_id.is_none() {
                let name = esc(&book.sheets[i].name);
                let k = tags.iter().position(|t| tag_attr(t, "name").is_some_and(|v| v.2 == name));
                from[i] = k.filter(|_| !from.contains(&k));
            }
        }
        let mut ids: Vec<Option<u32>> =
            from.iter().zip(&book.sheets).map(|(k, s)| k.map_or(s.file_id, |k| file_ids[k])).collect();
        book::fill_sheet_ids(&mut ids, last.max(book.last_file_id));
        let taken: std::collections::HashSet<String> = parse_rels(rels).into_iter().map(|r| r.0).collect();
        let orig = sheet_rids(workbook);
        let mut n = 0;
        let rids = from
            .iter()
            .map(|k| match k.and_then(|k| orig.get(k).cloned().flatten()).filter(|r| taken.contains(r)) {
                Some(r) => r,
                None => loop {
                    n += 1;
                    let r = format!("rId{n}");
                    if !taken.contains(&r) {
                        break r;
                    }
                },
            })
            .collect();
        let same = from.len() == tags.len() && from.iter().enumerate().all(|(i, k)| *k == Some(i));
        let named = tags.iter().zip(&book.sheets).all(|(t, s)| tag_attr(t, "name").is_some_and(|v| v.2 == esc(&s.name)));
        SheetPlan { from, ids: ids.into_iter().flatten().collect(), rids, changed: !(same && named), tags }
    }

    /// The place in the workbook of a sheet of the original
    pub fn now_at(&self, orig: usize) -> Option<usize> {
        self.from.iter().position(|k| *k == Some(orig))
    }

    fn tag(&self, book: &Book, i: usize, prefix: &str, rel_ns: bool) -> String {
        let sh = &book.sheets[i];
        let kept = self.from[i].map(|k| self.tags[k].clone()).filter(|t| t.contains(&format!("\"{}\"", esc(&self.rids[i]))));
        let Some(mut t) = kept else {
            let state = sheet_state(sh).map(|s| format!(" state=\"{s}\"")).unwrap_or_default();
            let ns = if rel_ns { String::new() } else { format!(" xmlns:r=\"{RNS}\"") };
            return format!(
                "<{prefix}sheet{ns} name=\"{}\" sheetId=\"{}\"{state} r:id=\"{}\"/>",
                esc(&sh.name), self.ids[i], self.rids[i]
            );
        };
        if tag_attr(&t, "name").is_none_or(|v| super::read::unesc(&v.2) != sh.name) {
            t = set_tag_attr(&t, "name", Some(&sh.name));
        }
        t = set_tag_attr(&t, "sheetId", Some(&self.ids[i].to_string()));
        set_tag_attr(&t, "state", sheet_state(sh))
    }

    /// The `<sheets>` of the original with the sheets of the workbook in it, and the sheet
    /// that is on show when the file is opened (`activeTab`), which is counted by place
    pub fn patch_workbook(&self, workbook: &str, book: &Book) -> String {
        let (Some((a, b)), _) = sheet_tags(workbook) else { return workbook.to_string() };
        let open = workbook[..a].rfind('<').map_or("", |i| &workbook[i + 1..a]);
        let prefix = open.split_whitespace().next().and_then(|n| n.split_once(':')).map(|(p, _)| format!("{p}:")).unwrap_or_default();
        let rel_ns = workbook[..a].contains(&format!("xmlns:r=\"{RNS}\"")) || workbook[..a].contains(&format!("xmlns:r='{RNS}'"));
        let list: String = (0..book.sheets.len()).map(|i| self.tag(book, i, &prefix, rel_ns)).collect();
        let mut out = String::new();
        let mut rest = &workbook[..a];
        let moved = self.from.len() != self.tags.len() || self.from.iter().enumerate().any(|(i, k)| *k != Some(i));
        while let Some(i) = rest.find("workbookView ").filter(|_| moved) {
            let end = rest[i..].find('>').map_or(rest.len(), |e| i + e + 1);
            out.push_str(&rest[..i]);
            let mut t = rest[i..end].to_string();
            let old = tag_attr(&t, "activeTab").and_then(|v| v.2.parse::<usize>().ok()).unwrap_or(0);
            let shown = |i: &usize| book.sheets.get(*i).is_some_and(|s| !s.hidden);
            let new = self
                .now_at(old)
                .filter(shown)
                .or_else(|| (0..book.sheets.len()).find(shown))
                .unwrap_or(0);
            t = set_tag_attr(&t, "activeTab", (new > 0).then_some(new.to_string()).as_deref());
            t = set_tag_attr(&t, "firstSheet", None);
            out.push_str(&t);
            rest = &rest[end..];
        }
        out.push_str(rest);
        format!("{out}{list}{}", &workbook[b..])
    }
}

/// `docProps/app.xml` without the names of the sheets, which are optional
/// (ECMA-376 Part 1 22.2.2.8 and 22.2.2.26) and are those of the original
fn drop_part_titles(app: &str) -> String {
    let mut s = app.to_string();
    for el in ["HeadingPairs", "TitlesOfParts"] {
        let (open, close) = (format!("<{el}>"), format!("</{el}>"));
        if let (Some(a), Some(b)) = (s.find(&open), s.find(&close)) {
            s.replace_range(a..b + close.len(), "");
        }
    }
    s
}

/// The parts that only the removed sheets lead to (their drawings, charts, pictures and
/// printer settings). `gone` and `kept` are the parts the two groups start from.
fn parts_left_over(parts: &[(String, Vec<u8>)], gone: Vec<String>, kept: Vec<String>) -> std::collections::HashSet<String> {
    let reach = |start: Vec<String>, stop: &std::collections::HashSet<String>| {
        let mut seen = std::collections::HashSet::new();
        let mut todo = start;
        while let Some(p) = todo.pop() {
            if stop.contains(&p) || !seen.insert(p.clone()) {
                continue;
            }
            let (dir, base) = p.rsplit_once('/').unwrap_or(("", &p));
            let rels = format!("{dir}/_rels/{base}.rels");
            if let Some((_, buf)) = parts.iter().find(|(n, _)| *n == rels) {
                for (_, _, t, ext) in parse_rels(&String::from_utf8_lossy(buf)) {
                    if !ext {
                        todo.push(part_target(dir, &t));
                    }
                }
            }
        }
        seen
    };
    let kept = reach(kept, &Default::default());
    let mut out = reach(gone, &kept);
    let rels: Vec<String> =
        out.iter().filter_map(|p| p.rsplit_once('/')).map(|(d, b)| format!("{d}/_rels/{b}.rels")).collect();
    out.extend(rels);
    out
}

/// The part that a relationship target names, from the folder `dir` of the part that has it
/// Each anchor of `anchors` (the text this program writes, with the prefixes `xdr`, `a` and `r`)
/// declares the three namespaces on its own element, for a drawing whose root does not
fn declare_drawing_ns(anchors: &str) -> String {
    let ns = concat!(
        " xmlns:xdr=\"http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing\"",
        " xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"",
        " xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">"
    );
    let mut out = anchors.to_string();
    for tag in ["<xdr:oneCellAnchor>", "<xdr:twoCellAnchor>", "<xdr:absoluteAnchor>"] {
        out = out.replace(tag, &format!("{}{ns}", &tag[..tag.len() - 1]));
    }
    out
}

/// What an anchor this program wrote carries right after its opening tag: an XML comment, which
/// every reader of the format passes over. A drawing read again shows by it which objects the
/// program made itself, so they are its own objects again (selected, moved, deleted) and not
/// the received drawing of another program
pub(super) const OWN_MARK: &str = "<!--aiseed-office:own-->";

/// `anchor` with [`OWN_MARK`] after its opening tag
fn mark_own(anchor: String) -> String {
    let mut a = anchor;
    if let Some(i) = a.find('>') {
        a.insert_str(i + 1, OWN_MARK);
    }
    a
}

/// The relationship ids (`r:embed`, `r:link`, `r:id`, …) an XML text names
fn named_rel_ids(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(k) = xml[at..].find(" r:") {
        let a = at + k + 3;
        let Some(eq) = xml[a..].find("=\"") else { break };
        let (name, v0) = (&xml[a..a + eq], a + eq + 2);
        let Some(q) = xml[v0..].find('"') else { break };
        if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphabetic()) {
            out.push(xml[v0..v0 + q].to_string());
        }
        at = v0 + q;
    }
    out
}

/// Takes the anchors marked [`OWN_MARK`] out of the carried drawing `dpath`, and the
/// relationships of the drawing that only they used, and the parts (pictures) no relationship
/// of the carried parts reaches any more
fn strip_own_anchors(carried: &mut Vec<(String, Vec<u8>)>, dpath: &str, extra_kept: &[String], dropped: &mut std::collections::HashSet<String>) {
    let Some(pos) = carried.iter().position(|(n, _)| n == dpath) else { return };
    let xml = String::from_utf8_lossy(&carried[pos].1).to_string();
    if !xml.contains(OWN_MARK) {
        return;
    }
    let mut out = xml.clone();
    let mut used: Vec<String> = Vec::new();
    while let Some(m) = out.find(OWN_MARK) {
        // The opening tag ends just before the mark
        let Some(a) = out[..m].rfind('<') else { break };
        let name_end = out[a..].find([' ', '>']).map(|k| a + k).unwrap_or(m);
        let name = out[a + 1..name_end].to_string();
        let close = format!("</{name}>");
        let Some(b) = out[m..].find(&close).map(|k| m + k + close.len()) else { break };
        used.extend(named_rel_ids(&out[a..b]));
        out.replace_range(a..b, "");
    }
    carried[pos].1 = out.into_bytes();
    release_drawing_rels(carried, dpath, used, extra_kept, dropped);
}

/// The relationships of the carried drawing `dpath` that named `used` ids and that the drawing
/// no longer names, and then the parts nothing reaches any more: the picture or chart part they
/// led to and what that part leads to in turn (its relationships, the embedded workbook of a
/// chart, its colours and style parts). A part that another relationship still reaches stays.
/// The names of the parts taken out go into `dropped`, for the content types.
fn release_drawing_rels(
    carried: &mut Vec<(String, Vec<u8>)>,
    dpath: &str,
    mut used: Vec<String>,
    extra_kept: &[String],
    dropped: &mut std::collections::HashSet<String>,
) {
    let Some(pos) = carried.iter().position(|(n, _)| n == dpath) else { return };
    let still: std::collections::HashSet<String> = named_rel_ids(&String::from_utf8_lossy(&carried[pos].1)).into_iter().collect();
    used.retain(|id| !still.contains(id));
    if used.is_empty() {
        return;
    }
    let (dir, base) = dpath.rsplit_once('/').unwrap_or(("xl/drawings", dpath));
    let rels_name = format!("{dir}/_rels/{base}.rels");
    let Some(rpos) = carried.iter().position(|(n, _)| *n == rels_name) else { return };
    let mut rels = String::from_utf8_lossy(&carried[rpos].1).to_string();
    let mut gone_targets: Vec<String> = Vec::new();
    for (id, _, target, ext) in parse_rels(&rels.clone()) {
        if !used.contains(&id) {
            continue;
        }
        // The element of this relationship
        let key = format!("Id=\"{id}\"");
        if let Some(h) = rels.find(&key) {
            if let (Some(a), Some(b)) = (rels[..h].rfind("<Relationship"), rels[h..].find("/>")) {
                rels.replace_range(a..h + b + 2, "");
            }
        }
        if !ext {
            gone_targets.push(part_target(dir, &target));
        }
    }
    carried[rpos].1 = rels.into_bytes();
    // What the parts that are gone lead to, and of that what no part that stays leads to
    let all: std::collections::HashSet<String> = parts_left_over(carried, gone_targets.clone(), Vec::new());
    let mut kept: Vec<String> = carried
        .iter()
        .map(|(n, _)| n.clone())
        .filter(|n| !n.ends_with(".rels") && !all.contains(n))
        .collect();
    kept.extend(extra_kept.iter().cloned());
    let left = parts_left_over(carried, gone_targets, kept);
    carried.retain(|(n, _)| !left.contains(n));
    dropped.extend(left);
}

fn part_target(dir: &str, target: &str) -> String {
    if let Some(abs) = target.strip_prefix('/') {
        return abs.to_string();
    }
    let mut at: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    for s in target.split('/') {
        match s {
            ".." => {
                at.pop();
            }
            "." | "" => {}
            _ => at.push(s),
        }
    }
    at.join("/")
}

/// 読み取り専用のお願いと、ブックの構造の保護を workbook.xml に織り込む。
/// **鍵ではないので password は書きません** — 掛けた振りをしない
/// The attributes of a workbook password hash (`workbookHashValue` and the others).
fn workbook_key_attrs(key: Option<&book::ProtectKey>) -> String {
    let mut a = String::new();
    if let Some(k) = key {
        for (n, v) in &k.xlsx {
            let mut name = String::from("workbook");
            name.push_str(&n[..1].to_uppercase());
            name.push_str(&n[1..]);
            a.push_str(&format!(" {name}=\"{}\"", v.replace('&', "&amp;").replace('"', "&quot;")));
        }
    }
    a
}

pub(super) fn patch_protection(workbook: &str, read_only: bool, lock: bool, key: Option<&book::ProtectKey>) -> String {
    let on = read_only || lock || key.is_some_and(|k| !k.xlsx.is_empty());
    let mut s = workbook.to_string();
    // 既存の workbookProtection は取り除いてから置き直す
    if let Some(i) = s.find("<workbookProtection") {
        if let Some(j) = s[i..].find("/>") {
            s.replace_range(i..i + j + 2, "");
        } else if let Some(j) = s[i..].find("</workbookProtection>") {
            s.replace_range(i..i + j + "</workbookProtection>".len(), "");
        }
    }
    if !on {
        return s;
    }
    // 位置は fileVersion/workbookPr の後・bookViews の前(スキーマの並び)。
    // 手近な目印として <sheets> の前に置く
    match s.find("<bookViews").or_else(|| s.find("<sheets")) {
        Some(i) => {
            let mut a = String::new();
            if lock {
                a.push_str(r#" lockStructure="1""#);
            }
            if read_only {
                a.push_str(r#" readOnlyRecommended="1""#);
            }
            a.push_str(&workbook_key_attrs(key));
            s.insert_str(i, &format!("<workbookProtection{a}/>"));
            s
        }
        None => s,
    }
}

pub(super) fn patch_defined_names(workbook: &str, block: &str) -> String {
    let mut s = workbook.to_string();
    if let Some(i) = s.find("<definedNames>") {
        if let Some(j) = s[i..].find("</definedNames>") {
            s.replace_range(i..i + j + "</definedNames>".len(), "");
        }
    } else if let Some(i) = s.find("<definedNames/>") {
        s.replace_range(i..i + "<definedNames/>".len(), "");
    }
    if block.is_empty() {
        return s;
    }
    // After sheets, functionGroups and externalReferences (ECMA-376 18.2.27 order); Excel
    // refuses a workbook whose definedNames come before externalReferences
    let at = ["</externalReferences>", "</functionGroups>", "</sheets>"]
        .iter()
        .find_map(|t| s.find(t).map(|i| i + t.len()));
    match at {
        Some(at) => {
            s.insert_str(at, block);
            s
        }
        None => s,
    }
}

/// A1 を絶対参照($A$1)にする。Print_Area は絶対参照で書くのが通り相場。
pub(super) fn abs_a1(p: Pos) -> String {
    let a1 = p.a1();
    let split = a1.find(|c: char| c.is_ascii_digit()).unwrap_or(0);
    format!("${}${}", &a1[..split], &a1[split..])
}

/// 全シートの名前の定義 + 印刷範囲 + 理解しなかった原文を definedNames の塊にする。
pub(super) fn defined_names_xml(book: &Book) -> String {
    let mut inner = String::new();
    // The names kept as text count the sheets in the order of the file they were read from:
    // counted again in the order of the workbook, and dropped with their sheet
    let recount = |raw: &String| -> Option<String> {
        let end = raw.find('>')?;
        let Some((a, b, v)) = tag_attr(&raw[..=end], "localSheetId") else { return Some(raw.clone()) };
        let Some(id) = v.parse::<usize>().ok().and_then(|k| book.file_sheets.get(k)) else { return Some(raw.clone()) };
        let now = book.sheets.iter().position(|s| s.file_id == Some(*id))?;
        Some(format!("{}localSheetId=\"{now}\"{}", &raw[..a], &raw[b..]))
    };
    let raws: Vec<String> = book.names_raw.iter().filter_map(recount).collect();
    // The hidden `_xlnm._FilterDatabase` of a file is written again below from the sheet's
    // filter (LibreOffice finds the AutoFilter by this name)
    // One that points at nothing (`#REF!`) is dropped, and so is one of a sheet that has a filter.
    // The others (a table's, say) are kept with their `hidden` flag
    let rewritten = |r: &str| {
        let sheet = r.find("localSheetId=\"").and_then(|i| {
            let t = &r[i + 14..];
            t[..t.find('"')?].parse::<usize>().ok()
        });
        r.contains("#REF!") || sheet.and_then(|i| book.sheets.get(i)).is_some_and(|s| s.filter.is_some())
    };
    // A name of the model takes the place of a text of the same name and scope: two of them
    // would not open in Excel
    let replaced = |r: &str| {
        let Some(end) = r.find('>') else { return false };
        let Some((_, _, name)) = tag_attr(&r[..=end], "name") else { return false };
        let sid = tag_attr(&r[..=end], "localSheetId").and_then(|(_, _, v)| v.parse::<usize>().ok());
        let same = |d: &book::DefinedName| d.name.to_lowercase() == name.to_lowercase();
        match sid {
            Some(i) => book.sheets.get(i).is_some_and(|s| s.names.iter().any(|d| d.scoped && same(d))),
            None => book.sheets.iter().any(|s| s.names.iter().any(|d| !d.scoped && same(d))),
        }
    };
    for raw in raws.iter().filter(|r| !replaced(r) && (!r.contains("_xlnm._FilterDatabase") || !rewritten(r))) {
        inner.push_str(raw);
    }
    for (i, sh) in book.sheets.iter().enumerate() {
        if let Some(f) = &sh.filter {
            inner.push_str(&format!(
                "<definedName name=\"_xlnm._FilterDatabase\" localSheetId=\"{i}\" hidden=\"1\">'{}'!{}:{}</definedName>",
                esc(&sh.name.replace('\'', "''")),
                abs_a1(f.a),
                abs_a1(f.b)
            ));
        }
    }
    // タイトル行・列(モデルが正)。両方あれば **, で並べる**(Excel の形。
    // 列が先 — Excel が書く順)
    for (i, sh) in book.sheets.iter().enumerate() {
        let name = sh.name.replace('\'', "''");
        let mut parts: Vec<String> = Vec::new();
        if let Some((a, b)) = sh.print_title_cols {
            // 列は字で($A:$B)。Pos の a1 から行番号を落として使う
            let letter = |c: u32| {
                let a1 = Pos::new(0, c).a1();
                a1.trim_end_matches(|ch: char| ch.is_ascii_digit()).to_string()
            };
            parts.push(format!("'{name}'!${}:${}", letter(a), letter(b)));
        }
        if let Some((a, b)) = sh.print_title_rows {
            parts.push(format!("'{name}'!${}:${}", a + 1, b + 1));
        }
        if !parts.is_empty() {
            inner.push_str(&format!(
                "<definedName name=\"_xlnm.Print_Titles\" localSheetId=\"{i}\">{}</definedName>",
                esc(&parts.join(","))
            ));
        }
    }
    // 印刷範囲(モデルが正)。シート名は常に引用符で包む(空白・記号に安全)
    for (i, sh) in book.sheets.iter().enumerate() {
        if sh.print_areas.is_empty() {
            continue;
        }
        let refs: Vec<String> = sh
            .print_areas
            .iter()
            .map(|(a, b)| {
                let name = sh.name.replace('\'', "''");
                let last = super::read::LAST_CELL;
                // Whole columns and whole rows are written as such, as Excel does
                if a.row == 0 && b.row == last.row {
                    let col = |p: Pos| abs_a1(Pos::new(0, p.col)).trim_end_matches("$1").to_string();
                    format!("'{name}'!{}:{}", col(*a), col(*b))
                } else if a.col == 0 && b.col == last.col {
                    format!("'{name}'!${}:${}", a.row + 1, b.row + 1)
                } else {
                    format!("'{name}'!{}:{}", abs_a1(*a), abs_a1(*b))
                }
            })
            .collect();
        inner.push_str(&format!(
            "<definedName name=\"_xlnm.Print_Area\" localSheetId=\"{i}\">{}</definedName>",
            esc(&refs.join(","))
        ));
    }
    // 人が付けた名前。**同じ名前が2枚以上のシートにあるときだけ
    // localSheetId を付ける。**
    //
    // こちらのモデルは名前を「指す先のシート」に持たせていて、Excel の
    // 適用範囲は**名前が自分で持っている**(`DefinedName.scoped`)。
    // 前は「同じ名前が2枚にあるかどうか」から当てていた — 重なっていない
    // シート限定の名前が作れず、逆に偶然重なったブック全体の名前が
    // シート限定に落ちていた。いまは持っている印のとおりに書く。
    //
    // **重なりの見張りは残す。** ブック全体の名前が2つあると Excel は
    // 開けないので、そうなる組み合わせは書き出しで防ぐ(後勝ちで限定する)
    let mut seen: std::collections::HashMap<&str, usize> = Default::default();
    for s in &book.sheets {
        for d in &s.names {
            if !d.scoped {
                *seen.entry(d.name.as_str()).or_insert(0) += 1;
            }
        }
    }
    for (i, s) in book.sheets.iter().enumerate() {
        for d in &s.names {
            // 持っている印か、ブック全体の名前が重なっているとき
            let scoped = d.scoped || seen.get(d.name.as_str()).copied().unwrap_or(0) > 1;
            let sid = if scoped { format!(" localSheetId=\"{i}\"") } else { String::new() };
            inner.push_str(&format!(
                "<definedName name=\"{}\"{}>'{}'!{}</definedName>",
                esc(&d.name),
                sid,
                s.name.replace('\'', "''"),
                dollars(&d.range)
            ));
        }
    }
    if inner.is_empty() {
        String::new()
    } else {
        format!("<definedNames>{inner}</definedNames>")
    }
}

/// 自己閉じ要素の属性を差し替える(無ければ足す)。他の属性は触らない。
pub(super) fn set_attr(el: &str, name: &str, value: &str) -> String {
    let pat = format!("{name}=\"");
    if let Some(i) = el.find(&pat) {
        let vstart = i + pat.len();
        if let Some(vend) = el[vstart..].find('"') {
            let mut out = String::with_capacity(el.len() + value.len());
            out.push_str(&el[..vstart]);
            out.push_str(value);
            out.push_str(&el[vstart + vend..]);
            return out;
        }
    }
    el.replacen("/>", &format!(" {name}=\"{value}\"/>"), 1)
}

/// The margin `paper::Paper` prints a sheet with when the sheet has none (mm)
const PAPER_MARGIN_MM: f32 = 20.0;

/// The elements of a worksheet that sit on the legacy (VML) drawing, as the original file wrote
/// them: form controls, embedded objects, the header and footer pictures. The model does not
/// hold them, so a save carries them as they are (ECMA-376 18.3.1: `legacyDrawing`,
/// `legacyDrawingHF`, `drawingHF`, `picture`, `oleObjects`, `controls`).
#[derive(Default, Clone, Debug)]
struct LegacyCarry {
    /// `r:id` of `<legacyDrawing>`
    legacy_rid: Option<String>,
    /// `r:id` of `<legacyDrawingHF>`
    hf_rid: Option<String>,
    /// (kind, raw XML) in the order of the original, which is the order of the schema
    elements: Vec<(String, String)>,
}

/// What one sheet writes of its legacy drawing (see [`LegacyCarry`]): the original VML parts
/// that are still in the file (with the original `r:id`) and the elements to write
struct LegacyPlan {
    elements: Vec<(String, String)>,
    legacy: Option<(String, Vec<u8>)>,
    hf: Option<(String, Vec<u8>)>,
    /// The original drawing held comment boxes that are gone: it is written without them
    rest_only: bool,
}

/// The direct children of the root element of `xml`: (name with prefix, start, end) in bytes
fn top_children(xml: &str) -> Vec<(String, usize, usize)> {
    let mut r = Reader::from_str(xml);
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut cur: Option<(String, usize)> = None;
    loop {
        let before = r.buffer_position() as usize;
        match r.read_event() {
            Ok(Event::Eof) | Err(_) => break,
            Ok(Event::Start(e)) => {
                if depth == 1 {
                    cur = Some((String::from_utf8_lossy(e.name().as_ref()).to_string(), before));
                }
                depth += 1;
            }
            Ok(Event::Empty(e)) => {
                if depth == 1 {
                    out.push((
                        String::from_utf8_lossy(e.name().as_ref()).to_string(),
                        before,
                        r.buffer_position() as usize,
                    ));
                }
            }
            Ok(Event::End(_)) => {
                depth = depth.saturating_sub(1);
                if depth == 1 {
                    if let Some((n, st)) = cur.take() {
                        out.push((n, st, r.buffer_position() as usize));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The value of the attribute `r:id` in the first tag of `raw`
fn rid_of(raw: &str) -> Option<String> {
    let tag = &raw[..raw.find('>').unwrap_or(raw.len())];
    let i = tag.find(":id=\"")? + 5;
    let j = tag[i..].find('"')?;
    Some(tag[i..i + j].to_string())
}

/// `raw` with the namespaces its descendants use declared on its first tag, so it can be put in
/// a worksheet whose root declares only the main namespace and `r`
fn with_namespaces(raw: &str) -> String {
    const DECLS: [(&str, &str); 4] = [
        ("xmlns:r", RNS),
        ("xmlns:mc", "http://schemas.openxmlformats.org/markup-compatibility/2006"),
        ("xmlns:x14", "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main"),
        ("xmlns:xdr", "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"),
    ];
    let Some(gt) = raw.find('>') else { return raw.to_string() };
    let end = if raw[..gt].ends_with('/') { gt - 1 } else { gt };
    let tag = &raw[..end];
    let mut add = String::new();
    for (k, v) in DECLS {
        if !tag.contains(&format!("{k}=")) {
            add.push_str(&format!(" {k}=\"{v}\""));
        }
    }
    format!("{}{}{}", &raw[..end], add, &raw[end..])
}

/// What a worksheet of the original file keeps on its legacy drawing (see [`LegacyCarry`])
fn legacy_carry(xml: &str) -> LegacyCarry {
    let mut c = LegacyCarry::default();
    for (name, a, z) in top_children(xml) {
        let local = name.rsplit(':').next().unwrap_or(&name).to_string();
        let raw = &xml[a..z];
        match local.as_str() {
            "legacyDrawing" => {
                c.legacy_rid = rid_of(raw);
                c.elements.push((local, raw.to_string()));
            }
            "legacyDrawingHF" => {
                c.hf_rid = rid_of(raw);
                c.elements.push((local, raw.to_string()));
            }
            "drawingHF" | "picture" => c.elements.push((local, raw.to_string())),
            "oleObjects" => c.elements.push((local, with_namespaces(raw))),
            // Excel writes controls (and sometimes OLE objects) inside `mc:AlternateContent`
            "AlternateContent" if raw.contains("<controls") || raw.contains("<oleObjects") => {
                c.elements.push(("controls".to_string(), with_namespaces(raw)))
            }
            _ => {}
        }
    }
    c
}

/// The parts of an original VML drawing that are not the boxes of comments: the id blocks of
/// its shapes (`o:idmap`), its shape types other than the comment box's, and its shapes other
/// than comment boxes (`x:ClientData ObjectType="Note"`)
struct VmlRest {
    idmap: Vec<String>,
    shapetypes: String,
    shapes: String,
}

fn vml_without_notes(vml: &str) -> VmlRest {
    let mut out = VmlRest { idmap: Vec::new(), shapetypes: String::new(), shapes: String::new() };
    if let Some(i) = vml.find("<o:idmap") {
        let tag = &vml[i..i + vml[i..].find('>').unwrap_or(0)];
        if let Some(j) = tag.find("data=\"") {
            let t = &tag[j + 6..];
            out.idmap = t[..t.find('"').unwrap_or(0)].split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
        }
    }
    let mut rest = vml;
    while let Some(i) = rest.find("<v:shapetype") {
        let r = &rest[i..];
        let end = r.find("</v:shapetype>").map(|e| e + "</v:shapetype>".len()).unwrap_or(r.len());
        let el = &r[..end];
        if !el.contains("id=\"_x0000_t202\"") {
            out.shapetypes.push_str(el);
        }
        rest = &r[end..];
    }
    let mut rest = vml;
    while let Some(i) = rest.find("<v:shape") {
        let r = &rest[i..];
        // `<v:shapetype` and `<v:shapelayout` are other elements
        if !r["<v:shape".len()..].starts_with(|c: char| c.is_whitespace()) {
            rest = &r["<v:shape".len()..];
            continue;
        }
        let end = r.find("</v:shape>").map(|e| e + "</v:shape>".len()).unwrap_or(r.len());
        let el = &r[..end];
        if !el.contains("ObjectType=\"Note\"") {
            out.shapes.push_str(el);
        }
        rest = &r[end..];
    }
    out
}

/// 印刷まわりの塊(pageMargins → pageSetup → drawing の順 = schema の順)。
/// 原文があれば**属性だけ差し替える**(拡大縮小など知らない属性を残す)。
/// 無ければモデルの値から最小の要素を作る。
pub(super) fn print_extra_xml(orig: &str, sh: &Sheet) -> String {
    let take = |pat: &str| -> Option<String> {
        let i = orig.find(pat)?;
        let j = orig[i..].find("/>")? + i + 2;
        Some(orig[i..j].to_string())
    };
    let inch = |mm: f32| format!("{:.5}", mm / 25.4);
    // printOptions(枠線・見出しの印刷)。モデルの真偽を原文へ織り込む
    let popts = {
        let el = take("<printOptions").unwrap_or_else(|| "<printOptions/>".to_string());
        let el = set_attr(&el, "gridLines", if sh.print_gridlines { "1" } else { "0" });
        let el = set_attr(&el, "headings", if sh.print_headings { "1" } else { "0" });
        // ECMA-376 18.3.1.70: horizontalCentered and verticalCentered
        let el = set_attr(&el, "horizontalCentered", if sh.h_centered { "1" } else { "0" });
        let el = set_attr(&el, "verticalCentered", if sh.v_centered { "1" } else { "0" });
        if !sh.print_gridlines && !sh.print_headings && !sh.h_centered && !sh.v_centered
            && !orig.contains("<printOptions")
        {
            None
        } else {
            Some(el)
        }
    };
    let margins = match (sh.margins_mm, take("<pageMargins")) {
        (Some((l, r, t, b)), Some(el)) => {
            let el = set_attr(&el, "left", &inch(l));
            let el = set_attr(&el, "right", &inch(r));
            let el = set_attr(&el, "top", &inch(t));
            let el = set_attr(&el, "bottom", &inch(b));
            Some(match sh.hf_margins_mm {
                Some((h, f)) => set_attr(&set_attr(&el, "header", &inch(h)), "footer", &inch(f)),
                None => el,
            })
        }
        (Some((l, r, t, b)), None) => {
            let (h, f) = sh.hf_margins_mm.unwrap_or((7.62, 7.62));
            Some(format!(
                "<pageMargins left=\"{}\" right=\"{}\" top=\"{}\" bottom=\"{}\" header=\"{}\" footer=\"{}\"/>",
                inch(l), inch(r), inch(t), inch(b), inch(h), inch(f)
            ))
        }
        (None, Some(el)) => Some(el),
        // A sheet that never had margins is printed here with the paper's
        // default margin (`paper::Paper`, 20mm). Write it, so Excel does not
        // fall back on its own 0.7in and 0.75in and print another page
        (None, None) => {
            let (h, f) = sh.hf_margins_mm.unwrap_or((7.62, 7.62));
            Some(format!(
                "<pageMargins left=\"{m}\" right=\"{m}\" top=\"{m}\" bottom=\"{m}\" header=\"{}\" footer=\"{}\"/>",
                inch(h), inch(f), m = inch(PAPER_MARGIN_MM)
            ))
        }
    };
    let setup = {
        let orig_el = take("<pageSetup");
        if !sh.landscape && sh.paper_size.is_none() && sh.print_scale.is_none()
            && sh.fit_to_w.is_none() && sh.fit_to_h.is_none()
            && orig_el.is_none()
        {
            None
        } else {
            let el = orig_el.unwrap_or_else(|| "<pageSetup/>".to_string());
            let el = set_attr(
                &el,
                "orientation",
                if sh.landscape { "landscape" } else { "portrait" },
            );
            // No value in the model is the default of the screen (A4, 100 %): a value the
            // original file had is replaced by it, or a change back to the default (Undo, 100 %
            // again) would leave the old paper and scale in the file (18.3.1.51)
            let el = match sh.paper_size {
                Some(c) => set_attr(&el, "paperSize", &c.to_string()),
                None if el.contains("paperSize=\"") => set_attr(&el, "paperSize", "9"),
                None => el,
            };
            let el = match sh.print_scale {
                Some(sc) => set_attr(&el, "scale", &sc.to_string()),
                None if el.contains("scale=\"") => set_attr(&el, "scale", "100"),
                None => el,
            };
            // 紙 N 枚に収める。**片方だけ指定でも両方書く**(0 = 合わせない)
            // — 書かないと読み手の既定(1)が効いて意図しない縮小になる
            let el = if sh.fit_to_w.is_some() || sh.fit_to_h.is_some() {
                let el = set_attr(&el, "fitToWidth", &sh.fit_to_w.unwrap_or(0).to_string());
                set_attr(&el, "fitToHeight", &sh.fit_to_h.unwrap_or(0).to_string())
            } else {
                el
            };
            Some(el)
        }
    };
    let mut out = String::new();
    if let Some(po) = popts {
        out.push_str(&po);
    }
    if let Some(m) = margins {
        out.push_str(&m);
    }
    if let Some(su) = setup {
        out.push_str(&su);
    }
    // 印刷のヘッダー/フッター(schema では pageSetup の後・rowBreaks の前)。
    // **奇数・偶数・先頭頁の別も書く** — 持たずに落としていたころは、
    // 左右で綴じる帳票を開いて保存すると偶数頁の組みが消えていた(2026-08-13)
    if sh.header.is_some()
        || sh.footer.is_some()
        || sh.header_even.is_some()
        || sh.footer_even.is_some()
        || sh.header_first.is_some()
        || sh.footer_first.is_some()
    {
        let esc = |t: &str| t.replace('&', "&amp;").replace('<', "&lt;");
        let mut attrs = String::new();
        if sh.hf_diff_odd_even {
            attrs.push_str(" differentOddEven=\"1\"");
        }
        if sh.hf_diff_first {
            attrs.push_str(" differentFirst=\"1\"");
        }
        out.push_str(&format!("<headerFooter{attrs}>"));
        // 並びはスキーマ(CT_HeaderFooter)の順: odd → even → first
        for (tag, v) in [
            ("oddHeader", &sh.header),
            ("oddFooter", &sh.footer),
            ("evenHeader", &sh.header_even),
            ("evenFooter", &sh.footer_even),
            ("firstHeader", &sh.header_first),
            ("firstFooter", &sh.footer_first),
        ] {
            if let Some(t) = v {
                out.push_str(&format!("<{tag}>{}</{tag}>", esc(t)));
            }
        }
        out.push_str("</headerFooter>");
    }
    // 改ページ(モデルが正。原文の rowBreaks は読みでモデルへ入っている)
    if !sh.row_breaks.is_empty() {
        let mut sorted = sh.row_breaks.clone();
        sorted.sort_unstable();
        sorted.dedup();
        out.push_str(&format!(
            r#"<rowBreaks count="{}" manualBreakCount="{}">"#,
            sorted.len(),
            sorted.len()
        ));
        for r in sorted {
            out.push_str(&format!(r#"<brk id="{r}" max="16383" man="1"/>"#));
        }
        out.push_str("</rowBreaks>");
    }
    // 縦の改ページ(schema では rowBreaks の後)
    if !sh.col_breaks.is_empty() {
        let mut sorted = sh.col_breaks.clone();
        sorted.sort_unstable();
        sorted.dedup();
        out.push_str(&format!(
            r#"<colBreaks count="{}" manualBreakCount="{}">"#,
            sorted.len(),
            sorted.len()
        ));
        for c in sorted {
            out.push_str(&format!(r#"<brk id="{c}" max="1048575" man="1"/>"#));
        }
        out.push_str("</colBreaks>");
    }
    // ignoredErrors (18.3.1.51) follows the breaks and comes before the drawing
    if let Some(e) = &sh.ignored_errors {
        out.push_str(e);
    }
    if let Some(d) = take("<drawing") {
        out.push_str(&d);
    }
    out
}

pub(super) const CORE_REL: &str = r#"<Relationship Id="rIdCore" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/>"#;

pub(super) const CORE_XML_EMPTY: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:dcmitype=\"http://purl.org/dc/dcmitype/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"></cp:coreProperties>";

/// core.xml の1つのタグを差し替える(無ければ足す)。原文の他の欄は残す。
///
/// **元の開きタグの属性は保つ。** openpyxl は `xmlns:dc` を根ではなく
/// **要素自身に**宣言する(`<dc:creator xmlns:dc="…">`)— 属性ごと
/// 作り直すと接頭辞の宣言が消え、厳密な読み手(lxml)が開けない
/// 壊れた XML になる(2026-08-13、1904 の適合検査で発覚)。
pub(super) fn set_core_tag(s: &str, tag: &str, val: &str) -> String {
    let esc = |t: &str| t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    if let Some(i) = s.find(&open) {
        let rest = &s[i..];
        let Some(gt) = rest.find('>') else { return s.to_string() };
        let selfclosed = gt > 0 && rest.as_bytes()[gt - 1] == b'/';
        let attrs_end = if selfclosed { gt - 1 } else { gt };
        let attrs = rest[open.len()..attrs_end].trim_end();
        let sep = if attrs.is_empty() { "" } else { " " };
        let repl = if val.is_empty() {
            format!("<{tag}{sep}{attrs}/>")
        } else {
            format!("<{tag}{sep}{attrs}>{}</{tag}>", esc(val))
        };
        if selfclosed {
            return format!("{}{}{}", &s[..i], repl, &rest[gt + 1..]);
        }
        if let Some(c) = rest.find(&close) {
            return format!("{}{}{}", &s[..i], repl, &rest[c + close.len()..]);
        }
        s.to_string()
    } else if let Some(i) = s.rfind("</cp:coreProperties>") {
        // 足すとき: 根に接頭辞の宣言が無い core.xml(openpyxl 産)もあるので、
        // dc: の欄は要素自身に宣言を付けて足す(openpyxl と同じ流儀)
        let decl = if tag.starts_with("dc:") {
            r#" xmlns:dc="http://purl.org/dc/elements/1.1/""#
        } else {
            ""
        };
        let repl = if val.is_empty() {
            format!("<{tag}{decl}/>")
        } else {
            format!("<{tag}{decl}>{}</{tag}>", esc(val))
        };
        format!("{}{}{}", &s[..i], repl, &s[i..])
    } else {
        s.to_string()
    }
}

pub(super) const CUSTOM_REL: &str = r#"<Relationship Id="rIdCustom" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/custom-properties" Target="docProps/custom.xml"/>"#;

pub(super) const CUSTOM_CT: &str = r#"<Override PartName="/docProps/custom.xml" ContentType="application/vnd.openxmlformats-officedocument.custom-properties+xml"/>"#;

/// `.rels` から、その先を指す `<Relationship …/>` を取り除く。
/// 部品を消したのに関係が残ると、包みが「無い先」を指して壊れる。
/// The `ref` of a dynamic-array formula (Excel 365): the spill range of a spill origin, or the cell
/// itself when the whole formula is one call of a spilling function whose answer is a single value
/// (Excel marks those as dynamic arrays too). Legacy CSE formulas are not dynamic.
fn dynamic_ref(sh: &Sheet, p: &Pos, c: &Cell) -> Option<String> {
    let f = c.formula.as_ref()?;
    if sh.cse.contains_key(p) {
        return None;
    }
    if let Some((h, wd)) = sh.spills.get(p) {
        if *h > 1 || *wd > 1 {
            let end = Pos::new(p.row + h - 1, p.col + wd - 1);
            return Some(format!("{}:{}", p.a1(), end.a1()));
        }
        return Some(p.a1());
    }
    book::calc::is_dynamic_array_formula(f).then(|| p.a1())
}

/// `xl/metadata.xml` with the one record that marks a dynamic array (XLDAPR)
const DYNAMIC_METADATA: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<metadata xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:xda="http://schemas.microsoft.com/office/spreadsheetml/2017/dynamicarray"><metadataTypes count="1"><metadataType name="XLDAPR" minSupportedVersion="120000" copy="1" pasteAll="1" pasteValues="1" merge="1" splitFirst="1" rowColShift="1" clearFormats="1" clearComments="1" assign="1" coerce="1" cellMeta="1"/></metadataTypes><futureMetadata name="XLDAPR" count="1"><bk><extLst><ext uri="{bdbb8cdc-fa1e-496e-a857-3c3f30c029c3}"><xda:dynamicArrayProperties fDynamic="1" fCollapsed="0"/></ext></extLst></bk></futureMetadata><cellMetadata count="1"><bk><rc t="1" v="0"/></bk></cellMetadata></metadata>"#;
const METADATA_REL: &str = r#"<Relationship Id="rIdMD" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sheetMetadata" Target="metadata.xml"/>"#;
const METADATA_CT: &str = r#"<Override PartName="/xl/metadata.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheetMetadata+xml"/>"#;

/// `rels` without the relationships to the parts of a VBA project (see [`is_vba_part`])
fn drop_vba_rels(rels: &str) -> String {
    let mut out = String::with_capacity(rels.len());
    let mut rest = rels;
    while let Some(i) = rest.find("<Relationship ") {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let Some(j) = tail.find("/>").map(|j| j + 2) else {
            out.push_str(tail);
            return out;
        };
        let el = &tail[..j];
        let target = el.find("Target=\"").map(|k| &el[k + 8..]).and_then(|t| t.find('"').map(|e| &t[..e]));
        if !target.is_some_and(is_vba_part) {
            out.push_str(el);
        }
        rest = &tail[j..];
    }
    out.push_str(rest);
    out
}

pub(super) fn drop_rel_to(rels: &str, target: &str) -> String {
    let mut s = rels.to_string();
    loop {
        let Some(hit) = s.find(&format!("Target=\"{target}\"")) else { return s };
        // その属性を抱えている <Relationship … /> の頭と尻
        let Some(a) = s[..hit].rfind("<Relationship") else { return s };
        let Some(b) = s[hit..].find("/>").map(|k| hit + k + 2) else { return s };
        s.replace_range(a..b, "");
    }
}

/// カスタムプロパティを1つの文字列に繋ぐ(`dc:creator` の中身)。
///
/// **Excel は `;` で継ぐ。** 名前そのものに `;` が入っていたら区切りと
/// 見分けが付かないので、繋ぐ前に落とす — 開き直したときに1人が2人に
/// 化ける方が、記号が1つ消えるより悪い。
pub(super) fn join_creators(v: &[String]) -> String {
    v.iter()
        .map(|s| s.replace(';', " ").trim().to_string())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("; ")
}

/// `docProps/custom.xml` をモデルから組む。
///
/// `fmtid` はこの部品に規格が定めた1つの値。`pid` は **2から連番** —
/// 0と1は予約で、飛ばすと読み手が拒む。`linkTarget` は原本のまま返す。
pub(super) fn custom_props_xml(props: &[book::CustomProp]) -> String {
    use book::CustomVal;
    let esc = |t: &str| {
        t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
    };
    let mut s = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/custom-properties\" xmlns:vt=\"http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes\">",
    );
    for (i, p) in props.iter().enumerate() {
        // A vector or an array kept as the file wrote it
        if let book::CustomVal::Other(t, v) = &p.value {
            if t == "xml" {
                let link = match &p.link {
                    Some(t) => format!(r#" linkTarget="{}""#, esc(t)),
                    None => String::new(),
                };
                s.push_str(&format!(
                    r#"<property fmtid="{{D5CDD505-2E9C-101B-9397-08002B2CF9AE}}" pid="{}" name="{}"{link}>{v}</property>"#,
                    i + 2,
                    esc(&p.name)
                ));
                continue;
            }
        }
        let (tag, val) = match &p.value {
            CustomVal::Text(t) => ("lpwstr".to_string(), esc(t)),
            // 数は**丸めずそのまま**。整数は小数点を付けない綴りで出す
            CustomVal::Number(n) => ("r8".to_string(), format!("{n}")),
            CustomVal::Date(d) => ("filetime".to_string(), esc(d)),
            CustomVal::Bool(b) => ("bool".to_string(), if *b { "true" } else { "false" }.into()),
            CustomVal::Other(t, v) => (t.clone(), esc(v)),
        };
        let link = match &p.link {
            Some(t) => format!(r#" linkTarget="{}""#, esc(t)),
            None => String::new(),
        };
        s.push_str(&format!(
            r#"<property fmtid="{{D5CDD505-2E9C-101B-9397-08002B2CF9AE}}" pid="{}" name="{}"{link}><vt:{tag}>{val}</vt:{tag}></property>"#,
            i + 2,
            esc(&p.name)
        ));
    }
    s.push_str("</Properties>");
    s
}

/// docProps/core.xml をブックの情報で差し替える。
pub(super) fn patch_core_props(orig: &str, p: &book::BookProps) -> String {
    let creator = join_creators(&p.creators);
    let mut s = orig.to_string();
    for (tag, v) in [
        ("dc:creator", &creator),
        ("dc:title", &p.title),
        ("dc:subject", &p.subject),
        ("cp:keywords", &p.keywords),
        ("dc:description", &p.description),
    ] {
        s = set_core_tag(&s, tag, v);
    }
    s
}

/// **書いた xlsx を型紙(XLTX)に仕立て直す。**
///
/// 中身は xlsx と同じで、違うのは `[Content_Types].xml` の宣言ひとつだけ
/// (`...spreadsheetml.sheet.main+xml` → `...template.main+xml`)。
/// 開くと「この型紙から新しいブック」になる。
///
/// 書き手を二重に持たないよう、**出来上がった zip を作り直す**形にした。
pub fn to_template(bytes: &[u8]) -> Result<Vec<u8>, String> {
    const FROM: &str = "spreadsheetml.sheet.main+xml";
    const TO: &str = "spreadsheetml.template.main+xml";
    let mut zin = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut out = std::io::Cursor::new(Vec::new());
    {
        let mut zout = zip::ZipWriter::new(&mut out);
        let opts: zip::write::FileOptions<'_, ()> =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let mut swapped = false;
        for i in 0..zin.len() {
            let mut f = zin.by_index(i).map_err(|e| e.to_string())?;
            let name = f.name().to_string();
            let mut buf = Vec::new();
            std::io::copy(&mut f, &mut buf).map_err(|e| e.to_string())?;
            if name == "[Content_Types].xml" {
                let t = String::from_utf8_lossy(&buf).to_string();
                if t.contains(FROM) {
                    swapped = true;
                }
                buf = t.replace(FROM, TO).into_bytes();
            }
            zout.start_file(name, opts).map_err(|e| e.to_string())?;
            zout.write_all(&buf).map_err(|e| e.to_string())?;
        }
        if !swapped {
            // **黙って xlsx のまま出さない。** 宣言を書き換えられなければ
            // 型紙ではないので、そう言って止める
            return Err("型紙の宣言が見つかりません(xlsx の作りが変わった?)".into());
        }
        zout.finish().map_err(|e| e.to_string())?;
    }
    Ok(out.into_inner())
}

pub fn write<W: Write + Seek>(book: &Book, dst: W) -> Result<(), String> {
    write_with(book, None::<std::io::Cursor<Vec<u8>>>, dst)
}

/// A part of a VBA project (`xl/vbaProject.bin`, its signature, `xl/vbaData.xml`)
fn is_vba_part(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l.ends_with("vbaproject.bin") || l.ends_with("vbaprojectsignature.bin") || l.ends_with("vbadata.xml")
}

/// What was left out when an xlsx was written
#[derive(Debug, Default, Clone)]
pub struct WriteReport {
    /// One line for each kind of thing that the model holds and the xlsx does not get
    /// (`…(保存で失われる)`, as the notes of the readers)
    pub notes: Vec<String>,
    /// For each sheet whose drawing of the original was carried: where each anchor of the drawing
    /// as it was read is in the drawing as written, `None` for one that is gone. The numbers
    /// the model keeps for the pictures, shapes and charts it read (`z`) follow it
    /// ([`renumber_anchors`]), so that the next save finds each one again in the file just written.
    pub anchors: Vec<(usize, Vec<Option<u32>>)>,
}

/// Gives the pictures, shapes and charts of `sh` that were read from the file the numbers of
/// their anchors in the file that was written (`map`, see [`WriteReport::anchors`]); one whose
/// anchor is gone gets [`book::DETACHED_Z`], and the next save writes it as a new object
pub fn renumber_sheet(sh: &mut book::Sheet, map: &[Option<u32>]) {
    let to = |z: u32| -> u32 {
        if z == book::DETACHED_Z {
            z
        } else {
            map.get(z as usize).copied().flatten().unwrap_or(book::DETACHED_Z)
        }
    };
    sh.anchor_kind = std::mem::take(&mut sh.anchor_kind)
        .into_iter()
        .filter_map(|(z, k)| Some(to(z)).filter(|z| *z != book::DETACHED_Z).map(|z| (z, k)))
        .collect();
    for im in sh.images.iter_mut().filter(|im| im.z != u32::MAX) {
        im.z = to(im.z);
    }
    for s in sh.shapes.iter_mut().filter(|s| s.chart_part == 0) {
        s.z = to(s.z);
    }
    for c in sh.read_charts.iter_mut() {
        c.z = to(c.z);
    }
}

/// [`renumber_sheet`] for the sheets of a book, as the report of the write says
pub fn renumber_anchors(book: &mut Book, rep: &WriteReport) {
    for (i, map) in &rep.anchors {
        if let Some(sh) = book.sheets.get_mut(*i) {
            renumber_sheet(sh, map);
        }
    }
}

thread_local! {
    /// For each sheet whose carried drawing was written: where each anchor of the drawing as it
    /// was read is in the drawing as written (None when it is gone)
    static ANCHOR_MAP: std::cell::RefCell<Vec<(usize, Vec<Option<u32>>)>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Set when a picture of a format that cannot be told by its first bytes is written
    static UNKNOWN_PICTURE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// [`write_with`] that also says what the xlsx does not get
pub fn write_with_report<R: Read + Seek, W: Write + Seek>(
    book: &Book,
    original: Option<R>,
    dst: W,
) -> Result<WriteReport, String> {
    UNKNOWN_PICTURE.with(|c| c.set(false));
    ANCHOR_MAP.with(|m| m.borrow_mut().clear());
    write_with(book, original, dst)?;
    let mut rep = WriteReport::default();
    rep.anchors = ANCHOR_MAP.with(|m| std::mem::take(&mut *m.borrow_mut()));
    if UNKNOWN_PICTURE.with(|c| c.replace(false)) {
        rep.notes.push("画像(形式が分からず、Excel で開けない。保存で失われる)".to_string());
    }
    for im in book.sheets.iter().flat_map(|s| s.images.iter().chain(&s.images_new)).filter(|im| im.data.is_empty()) {
        rep.notes.push(format!("画像({} を読み込めていないので、xlsx に入れない。保存で失われる)", im.file));
    }
    if !book.macro_parts.is_empty() && !book::macros::keep_vba() {
        rep.notes.push(format!("マクロ({}。実行せず、保存でも書かない。保存で失われる)", book::macros::describe(&book.macro_parts)));
    }
    Ok(rep)
}

/// Adds the parts to the archive in their order. Each part is compressed on its own thread
/// (the longest work of a save of a large workbook is the compression), as the archive
/// would have compressed it itself, and the compressed data is copied in as it is.
fn add_parts<W: Write + Seek>(
    zip: &mut zip::ZipWriter<W>,
    parts: Vec<(String, String)>,
    o: zip::write::FileOptions<'_, ()>,
) -> Result<(), String> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let next = AtomicUsize::new(0);
    let done: Vec<std::sync::Mutex<Option<Result<Vec<u8>, String>>>> = parts.iter().map(|_| Default::default()).collect();
    let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).min(parts.len()).clamp(1, 16);
    std::thread::scope(|sc| {
        for _ in 0..workers {
            sc.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some((name, data)) = parts.get(i) else { break };
                let r = (|| -> Result<Vec<u8>, String> {
                    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
                    z.start_file(name.as_str(), o).map_err(|e| e.to_string())?;
                    z.write_all(data.as_bytes()).map_err(|e| e.to_string())?;
                    Ok(z.finish().map_err(|e| e.to_string())?.into_inner())
                })();
                if let Ok(mut g) = done[i].lock() {
                    *g = Some(r);
                }
            });
        }
    });
    for d in done {
        let bytes = d.into_inner().ok().flatten().ok_or("compression failed")??;
        let mut a = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
        let f = a.by_index_raw(0).map_err(|e| e.to_string())?;
        zip.raw_copy_file(f).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The namespace of the Excel 2010 extensions of a worksheet
const X14_NS: &str = "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main";

/// One `x14:conditionalFormatting` for a data bar with the Excel 2010 extension: the lengths,
/// the border, the negative bars, the axis and the direction (MS-XLSX, `x14:dataBar`)
fn x14_data_bar(id: &str, sqref: &str, o: &book::CondOpts, b: &book::BarExt, vos: &[book::CondVo]) -> String {
    use book::CondVoKind as K;
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;");
    let mut at = format!(
        r#" minLength="{}" maxLength="{}""#,
        o.min_len.unwrap_or(10),
        o.max_len.unwrap_or(90)
    );
    if b.solid {
        at.push_str(r#" gradient="0""#);
    }
    if b.border {
        at.push_str(r#" border="1""#);
    }
    if b.neg_same_fill {
        at.push_str(r#" negativeBarColorSameAsPositive="1""#);
    }
    if b.neg_border_own {
        at.push_str(r#" negativeBarBorderColorSameAsPositive="0""#);
    }
    if let Some(a) = &b.axis {
        at.push_str(&format!(r#" axisPosition="{a}""#));
    }
    if let Some(d) = &b.direction {
        at.push_str(&format!(r#" direction="{d}""#));
    }
    let cfvo: String = vos
        .iter()
        .map(|v| match v.kind {
            K::Min => r#"<x14:cfvo type="autoMin"/>"#.to_string(),
            K::Max => r#"<x14:cfvo type="autoMax"/>"#.to_string(),
            k => format!(r#"<x14:cfvo type="{}"><xm:f>{}</xm:f></x14:cfvo>"#, k.as_xlsx(), esc(&v.val)),
        })
        .collect();
    let col = |tag: &str, c: &Option<String>| c.as_ref().map(|c| format!(r#"<x14:{tag} rgb="FF{c}"/>"#)).unwrap_or_default();
    format!(
        r#"<x14:conditionalFormatting xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main"><x14:cfRule type="dataBar" id="{id}"><x14:dataBar{at}>{cfvo}{}{}{}{}</x14:dataBar></x14:cfRule><xm:sqref>{sqref}</xm:sqref></x14:conditionalFormatting>"#,
        col("borderColor", &b.border_color),
        col("negativeFillColor", &b.neg_fill),
        col("negativeBorderColor", &b.neg_border_color),
        col("axisColor", &b.axis_color),
    )
}

/// 保存する。`original` に開いた元のファイルを渡すと、こちらが作り直す部品
/// (シート・共有文字列・書式)以外 — **図形・テーマ・印刷設定・文書情報** —
/// を原本から持ち越す。渡さないと消える。
///
/// calcChain.xml だけは意図して捨てる(位置が古いままだと Excel が
/// 誤った計算順で開くことがある。無ければ Excel が作り直す)。
/// The sheets of `book` with drawings read from a file that are not in the workbook `src`
fn sheets_not_in<R: Read + Seek>(book: &Book, src: &mut R) -> Vec<usize> {
    let drawn = |s: &book::Sheet| {
        !s.images.is_empty()
            || s.shapes.iter().any(|p| p.read_chart == 0)
            || s.read_charts.iter().any(|c| !c.deleted && c.z != book::DETACHED_Z)
    };
    if !book.sheets.iter().any(drawn) {
        return Vec::new();
    }
    let mut wb = String::new();
    if let Ok(mut z) = zip::ZipArchive::new(&mut *src) {
        if let Ok(mut f) = z.by_name("xl/workbook.xml") {
            let _ = f.read_to_string(&mut wb);
        }
    }
    let _ = src.seek(std::io::SeekFrom::Start(0));
    if wb.is_empty() {
        return Vec::new();
    }
    let from = SheetPlan::new(book, &wb, "").from;
    (0..book.sheets.len()).filter(|&i| from[i].is_none() && drawn(&book.sheets[i])).collect()
}

/// Whether a save writes objects of this sheet itself (made in the app, or not in the file any
/// more), besides the drawing it carries
fn has_own_objects(sh: &book::Sheet) -> bool {
    !sh.images_new.is_empty() || !sh.shapes_new.is_empty() || sh.read_charts.iter().any(is_loose_chart)
}

/// A chart read from a file whose anchor is not in the file any more: it is written again from the
/// text of its part
fn is_loose_chart(c: &book::ReadChart) -> bool {
    c.z == book::DETACHED_Z && !c.deleted && !c.xml.is_empty()
}

pub fn write_with<R: Read + Seek, W: Write + Seek>(
    book: &Book,
    original: Option<R>,
    dst: W,
) -> Result<(), String> {
    // A large-table sheet is written as ordinary cells
    if book.has_data() {
        return write_with(&book.expanded(), original, dst);
    }
    // A picture without data (a `.sheet.adoc` named a file that could not be read) is left
    // out: an empty part would be a broken picture. [`write_with_report`] names it
    if book.sheets.iter().any(|s| s.images.iter().chain(&s.images_new).any(|i| i.data.is_empty())) {
        let mut own = book.clone();
        for s in &mut own.sheets {
            s.images.retain(|i| !i.data.is_empty());
            s.images_new.retain(|i| !i.data.is_empty());
        }
        return write_with(&own, original, dst);
    }
    // A sheet that the file does not hold any more (deleted, saved, and brought back by Undo):
    // the file has no drawing to carry for it, so its pictures, shapes and charts are written
    // like ones made in the app, and the model hears that their anchors are not the file's
    let mut original = original;
    let orphans: Vec<usize> = original.as_mut().map(|r| sheets_not_in(book, r)).unwrap_or_default();
    if !orphans.is_empty() {
        let mut own = book.clone();
        for i in orphans {
            let s = &mut own.sheets[i];
            let top = s.images.iter().map(|x| x.z).chain(s.shapes.iter().map(|x| x.z)).chain(s.read_charts.iter().map(|x| x.z));
            let top = top.filter(|&z| z < book::DETACHED_Z).max().unwrap_or(0);
            ANCHOR_MAP.with(|m| m.borrow_mut().push((i, vec![None; top as usize + 1])));
            let read = std::mem::take(&mut s.images);
            s.images_new.splice(0..0, read);
            let (charts, read): (Vec<_>, Vec<_>) = std::mem::take(&mut s.shapes).into_iter().partition(|p| p.read_chart != 0);
            s.shapes = charts;
            s.shapes_new.splice(0..0, read);
            s.read_charts.iter_mut().for_each(|c| c.z = book::DETACHED_Z);
        }
        return write_with(&own, original, dst);
    }
    // A picture or shape whose anchor is no longer in the file (a save took it out and an Undo
    // brought it back) is written like one made in the app
    if book.sheets.iter().any(|s| {
        s.images.iter().any(|i| i.z == book::DETACHED_Z) || s.shapes.iter().any(|p| p.z == book::DETACHED_Z && p.chart_part == 0 && p.read_chart == 0)
    }) {
        let mut own = book.clone();
        for s in &mut own.sheets {
            let (gone, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut s.images).into_iter().partition(|i| i.z == book::DETACHED_Z);
            s.images = rest;
            s.images_new.extend(gone.into_iter().map(|mut i| {
                i.z = 0;
                i
            }));
            let (gone, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut s.shapes)
                .into_iter()
                .partition(|p| p.z == book::DETACHED_Z && p.chart_part == 0 && p.read_chart == 0);
            s.shapes = rest;
            s.shapes_new.extend(gone.into_iter().map(|mut p| {
                p.z = 0;
                p
            }));
        }
        return write_with(&own, original, dst);
    }
    // Without the original file nothing carries the shapes that were read
    // (from an adoc book, or an xlsx saved on its own), so they are written
    // like the ones made in the app
    // (The pictures the same: they came with the file read and are not carried either)
    if original.is_none() && book.sheets.iter().any(|s| !s.shapes.is_empty() || !s.images.is_empty()) {
        let mut own = book.clone();
        for s in &mut own.sheets {
            let read = std::mem::take(&mut s.shapes);
            s.shapes_new.splice(0..0, read);
            let read = std::mem::take(&mut s.images);
            s.images_new.splice(0..0, read);
        }
        // The file written holds them as this program's own objects, so the numbers the model
        // keeps for them go: the next save, which reads this file as the original, writes them
        // again from the model and not from the drawing it takes them out of
        for (i, sh) in book.sheets.iter().enumerate() {
            let top = sh
                .images
                .iter()
                .map(|im| im.z)
                .chain(sh.shapes.iter().map(|p| p.z))
                .chain(sh.read_charts.iter().map(|c| c.z))
                .filter(|&z| z < book::DETACHED_Z)
                .max();
            let Some(top) = top else { continue };
            let mut map: Vec<Option<u32>> = vec![None; top as usize + 1];
            for c in &sh.read_charts {
                if let Some(m) = map.get_mut(c.z as usize) {
                    *m = Some(c.z);
                }
            }
            for p in sh.shapes.iter().filter(|p| p.chart_part != 0 || p.read_chart != 0) {
                if let Some(m) = map.get_mut(p.z as usize) {
                    *m = Some(p.z);
                }
            }
            ANCHOR_MAP.with(|m| m.borrow_mut().push((i, map)));
        }
        return write_with(&own, original, dst);
    }
    // 原本の部品と、各シートの引き継ぎ要素(印刷まわり・図形)を先に読む
    let mut carried: Vec<(String, Vec<u8>)> = Vec::new();
    // How the sheets go with those of the original; made again below when there is one
    let mut plan = SheetPlan::new(book, "", "");
    // Chart sheets are carried over only when there is an original file to carry them from
    let mut chart_kept = vec![false; book.sheets.len()];
    // The parts of the original that only its removed sheets use
    let mut left_over: std::collections::HashSet<String> = Default::default();
    // Parts taken out of the carried ones because the objects that named them were deleted
    let mut dropped_parts: std::collections::HashSet<String> = Default::default();
    let mut sheet_extras: Vec<String> = Vec::new();
    // The legacy drawing of each sheet (form controls, embedded objects) and the VML parts
    let mut sheet_legacy: Vec<LegacyCarry> = Vec::new();
    let mut orig_vml: std::collections::HashMap<String, Vec<u8>> = std::collections::HashMap::new();
    // [Content_Types] とシートの rels は「そのまま」ではなく、
    // リンク・コメントのぶんを織り込んで作り直す
    let mut orig_ct: Option<String> = None;
    let mut orig_sheet_rels: Vec<Option<String>> = Vec::new();
    // The relationships of the sheets of the original that are not in the workbook any more
    let mut orig_gone_rels: Vec<String> = Vec::new();
    // The pivot parts of the original that the model holds are written again from the model
    let mut pivot_claimed = super::pivot::Claimed::default();
    let mut orig_styles: Option<String> = None;
    // The workbook's own theme part: its format scheme (fills, lines, effects) and object
    // defaults are kept, while the colours are the model's
    let mut orig_theme: Option<String> = None;
    // 原本の共有文字列。**セルの中の飾り(richtext)をそのまま返す**ために持つ
    let mut orig_shared: Option<String> = None;
    // シートの中に直に書かれた飾り(openpyxl はこちらに書く)。
    // 飾りを外した字 → `<r>` の並びの原文
    let mut orig_inline: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    if let Some(src) = original {
        if let Ok(mut z) = zip::ZipArchive::new(src) {
            // **どの部品がどのシートの物かは r:id で解く**(読みと同じ道理)。
            // 部品の番号は `<sheet>` の並びとは一致しない。ここを部品の番号で
            // 数えていたので、引き継ぐ印刷設定と図形が別のシートへ付いていた
            let mut orig_wb = String::new();
            if let Ok(mut f) = z.by_name("xl/workbook.xml") {
                let _ = f.read_to_string(&mut orig_wb);
            }
            let mut orig_wb_rels = String::new();
            if let Ok(mut f) = z.by_name("xl/_rels/workbook.xml.rels") {
                let _ = f.read_to_string(&mut orig_wb_rels);
            }
            let orig_rids = sheet_rids(&orig_wb);
            plan = SheetPlan::new(book, &orig_wb, &orig_wb_rels);
            for (i, sh) in book.sheets.iter().enumerate() {
                chart_kept[i] = sh.chartsheet && plan.from[i].is_some();
            }
            let orig_parts: Vec<String> = {
                let entries: Vec<String> = (0..z.len())
                    .filter_map(|i| z.by_index(i).ok().map(|f| f.name().to_string()))
                    .collect();
                let mut parts: Vec<String> = entries
                    .iter()
                    .filter(|n| n.starts_with("xl/worksheets/sheet") && n.ends_with(".xml"))
                    .cloned()
                    .collect();
                parts.sort_by(|a, b| {
                    sheet_part_no(a).cmp(&sheet_part_no(b)).then_with(|| a.cmp(b))
                });
                let rels: Vec<(String, String)> = parse_rels(&orig_wb_rels)
                    .into_iter()
                    .filter(|(id, _, _, ext)| !id.is_empty() && !ext)
                    .map(|(id, _, target, _)| (id, resolve_book_target(&target)))
                    .collect();
                sheet_parts(&orig_rids, &rels, &entries, &parts)
            };
            // The place in the workbook of the sheet a part of the original belongs to
            let book_at = |part: &str| orig_parts.iter().position(|p| p == part).and_then(|k| plan.now_at(k));
            // The relationships of the sheets that are not in the workbook any more
            let gone_rels = &mut orig_gone_rels;
            for i in 0..z.len() {
                let Ok(mut f) = z.by_index(i) else { continue };
                let name = f.name().to_string();
                let regenerated = name.starts_with("xl/worksheets/sheet")
                    && name.ends_with(".xml")
                    || name == "xl/sharedStrings.xml"
                    || name == "xl/styles.xml"
                    || name == "xl/calcChain.xml"
                    // コメントの部品はこちらが作り直す
                    || name.starts_with("xl/comments")
                    // スレッドと人の一覧もモデルが正。**古い物を残すと
                    // 新しい写しと食い違う**(この節が直したかった穴そのもの)
                    || name.starts_with("xl/threadedComments/")
                    || name.starts_with("xl/persons/")
                    || name.starts_with("xl/drawings/vmlDrawing");
                let mut buf = Vec::new();
                if f.read_to_end(&mut buf).is_err() {
                    continue;
                }
                if name.starts_with("xl/drawings/vmlDrawing") {
                    orig_vml.insert(name.clone(), buf.clone());
                }
                // The relationships of a VML drawing (its pictures, the objects it holds) go with
                // the drawing under its new name
                if name.starts_with("xl/drawings/_rels/vmlDrawing") {
                    orig_vml.insert(name.clone(), buf.clone());
                    continue;
                }
                if name.starts_with("xl/worksheets/sheet") && name.ends_with(".xml") {
                    // シート本体は作り直すが、印刷まわりと図形の参照は引き継ぐ
                    let s = String::from_utf8_lossy(&buf);
                    // セルの中に直に書かれた飾りを拾う(openpyxl の書き方)
                    orig_inline.extend(crate::xlsx::read::rich_inline(&s));
                    let mut extra = String::new();
                    for pat in ["<printOptions", "<pageMargins", "<pageSetup", "<drawing"] {
                        if let Some(i) = s.find(pat) {
                            if let Some(j) = s[i..].find("/>") {
                                extra.push_str(&s[i..i + j + 2]);
                            }
                        }
                    }
                    // 部品の番号ではなく**このシートの並び順**へ入れる
                    if let Some(k) = book_at(&name) {
                        while sheet_extras.len() <= k {
                            sheet_extras.push(String::new());
                        }
                        sheet_extras[k] = extra;
                        while sheet_legacy.len() <= k {
                            sheet_legacy.push(LegacyCarry::default());
                        }
                        sheet_legacy[k] = legacy_carry(&s);
                    }
                }
                if name == "xl/workbook.xml" {
                    // 名前の定義はこちらの帳簿(モデル+原文持ち越し)が正。
                    // 原本の definedNames を置き換えて持ち越す
                    let s = String::from_utf8_lossy(&buf).to_string();
                    let patched = patch_defined_names(&s, &defined_names_xml(book));
                    // The sheets are the model's: their names, order and state
                    let patched = plan.patch_workbook(&patched, book);
                    // 計算方法もこちらが正(F9 で手動にしたら残す)
                    let patched = patch_calc_pr(&patched, book.calc_manual);
                    // 読み取り専用のお願い(鍵ではない)
                    let patched = patch_protection(&patched, book.read_only_rec, book.lock_structure, book.lock_key.as_ref());
                    // 反復計算も原本の calcPr に織り込む(無ければ足し、切っていれば外す)
                    let patched = if let Some(start) = patched.find("<calcPr") {
                        match patched[start..].find('>') {
                            Some(len) => {
                                let tag = &patched[start..start + len + 1];
                                format!(
                                    "{}{}{}",
                                    &patched[..start],
                                    patch_refmode(&patch_iterate(tag, book.calc_iter), book.r1c1),
                                    &patched[start + len + 1..]
                                )
                            }
                            None => patched,
                        }
                    } else if book.calc_iter.is_some() || book.r1c1 {
                        // calcPr が無い原本に反復だけ足す(manual と同じ差し込み場所)
                        let ins = calc_pr_xml(book);
                        if let Some(p) = patched.find("</definedNames>") {
                            let at = p + "</definedNames>".len();
                            format!("{}{}{}", &patched[..at], ins, &patched[at..])
                        } else if let Some(p) = patched.find("</sheets>") {
                            let at = p + "</sheets>".len();
                            format!("{}{}{}", &patched[..at], ins, &patched[at..])
                        } else {
                            patched
                        }
                    } else {
                        patched
                    };
                    carried.push((name, patched.into_bytes()));
                    continue;
                }
                // The workbook's theme, whatever its name (Excel's gallery
                // templates keep `theme11.xml`): the model's colours are
                // written as `theme1.xml` below, so the original is not
                // carried. A chart's `themeOverrideN.xml` is kept
                if is_book_theme(&name) {
                    if orig_theme.is_none() {
                        orig_theme = Some(String::from_utf8_lossy(&buf).to_string());
                    }
                    continue;
                }
                if name == "xl/sharedStrings.xml" {
                    // 原本の共有文字列は**セルの中の飾りの土台**として持つ。
                    // 作り直すと、字は残るが色や太さが消えます
                    // (2026-08-28、台帳の第4便)
                    orig_shared = Some(String::from_utf8_lossy(&buf).to_string());
                    continue;
                }
                if name == "xl/styles.xml" {
                    // 原本の書式表は**据え置き合成の土台**として持つ
                    // (作り直すと、読みで拾えない書式が消える — 発注者 2026-08-06)
                    // A styles.xml that is not well-formed XML (an older version of this
                    // app wrote one without the space between attributes) is not carried:
                    // the styles are built again from the cells, so the saved file is valid
                    if well_formed(&buf) {
                        orig_styles = Some(String::from_utf8_lossy(&buf).to_string());
                    }
                    continue;
                }
                if name.starts_with("xl/tables/") {
                    continue; // 表オブジェクトはモデルから作り直す
                }
                if name == "docProps/core.xml" {
                    // ブックの情報はこちらのモデルが正。原文の他の欄は残す
                    let s = String::from_utf8_lossy(&buf).to_string();
                    carried.push((name, patch_core_props(&s, &book.props).into_bytes()));
                    continue;
                }
                if name == "docProps/custom.xml" {
                    continue; // カスタムプロパティはモデルから作り直す(下)
                }
                if name == "[Content_Types].xml" {
                    orig_ct = Some(String::from_utf8_lossy(&buf).to_string());
                    continue;
                }
                if let Some(base) = name
                    .strip_prefix("xl/worksheets/_rels/")
                    .and_then(|r| r.strip_suffix(".rels"))
                {
                    // この rels の持ち主の部品を、並び順へ直して置く
                    if let Some(k) = book_at(&format!("xl/worksheets/{base}")) {
                        while orig_sheet_rels.len() <= k {
                            orig_sheet_rels.push(None);
                        }
                        orig_sheet_rels[k] = Some(String::from_utf8_lossy(&buf).to_string());
                    } else {
                        gone_rels.push(String::from_utf8_lossy(&buf).to_string());
                    }
                    continue;
                }
                if name == "xl/_rels/workbook.xml.rels" {
                    // 本体は並び順の番号で書き出すので、的もそこへ向け直す
                    let s = String::from_utf8_lossy(&buf).to_string();
                    let fixed = patch_book_rels(&s, &orig_rids, &plan, has_persons(book), &chart_kept);
                    carried.push((name, fixed.into_bytes()));
                    continue;
                }
                // A VBA project is never run. It is carried over byte for byte into a
                // macro-enabled file (.xlsm, .xltm) and not written into any other (the macro-enabled content type goes below)
                if (is_vba_part(&name) || name.to_ascii_lowercase().starts_with("xl/_rels/vbaproject")) && !book::macros::keep_vba() {
                    continue;
                }
                if name == "docProps/app.xml" && plan.changed {
                    carried.push((name, drop_part_titles(&String::from_utf8_lossy(&buf)).into_bytes()));
                    continue;
                }
                if !regenerated {
                    carried.push((name, buf));
                }
            }
            // Before the parts of the removed sheets are taken out, while their pivot
            // tables still say which caches they use
            let of_sheets: Vec<&String> = orig_sheet_rels.iter().flatten().chain(gone_rels.iter()).collect();
            pivot_claimed = super::pivot::claimed(&of_sheets, &carried);
            let gone_sheets: Vec<String> = (0..orig_parts.len()).filter(|k| plan.now_at(*k).is_none()).map(|k| orig_parts[k].clone()).collect();
            if !gone_sheets.is_empty() {
                let targets = |rels: &str| -> Vec<String> {
                    parse_rels(rels).into_iter().filter(|r| !r.3).map(|r| part_target("xl/worksheets", &r.2)).collect()
                };
                let mut gone: Vec<String> = gone_rels.iter().flat_map(|r| targets(r)).collect();
                gone.extend(gone_sheets.into_iter().filter(|p| !p.starts_with("xl/worksheets/")));
                let mut kept: Vec<String> = orig_sheet_rels.iter().flatten().flat_map(|r| targets(r)).collect();
                for (owner, dir) in [("_rels/.rels", ""), ("xl/_rels/workbook.xml.rels", "xl")] {
                    if let Some((_, buf)) = carried.iter().find(|(n, _)| n == owner) {
                        let rels = parse_rels(&String::from_utf8_lossy(buf));
                        kept.extend(rels.into_iter().filter(|r| !r.3).map(|r| part_target(dir, &r.2)));
                    }
                }
                left_over = parts_left_over(&carried, gone, kept);
                carried.retain(|(n, _)| !left_over.contains(n));
            }
        }
    }

    carried.retain(|(n, _)| !pivot_claimed.parts.contains(n));
    let pivot_ids = carried
        .iter()
        .find(|(n, _)| n == "xl/workbook.xml")
        .map(|(_, b)| super::pivot::ids_that_stay(&String::from_utf8_lossy(b), &pivot_claimed.rids))
        .unwrap_or_default();
    let pivot_taken: std::collections::HashSet<String> = carried.iter().map(|(n, _)| n.clone()).collect();
    let pivot_out = super::pivot::parts(book, &pivot_taken, &pivot_ids);
    dropped_parts.extend(pivot_claimed.parts.iter().cloned());

    let any_chart = chart_kept.iter().any(|&c| c);
    // The drawing part of a sheet that gets its first drawing: a name no carried part has
    // (a sheet that was moved keeps the part it had)
    let mut drawing_no: Vec<usize> = Vec::new();
    for i in 0..book.sheets.len() {
        let taken = |n: usize| {
            let name = format!("xl/drawings/drawingC{n}.xml");
            drawing_no.contains(&n) || carried.iter().any(|(c, _)| *c == name)
        };
        let n = (i + 1..).find(|n| !taken(*n)).unwrap_or(i + 1);
        drawing_no.push(n);
    }

    // The legacy drawing of every sheet: what is carried as it was, and what is merged into the
    // VML of the sheet's comments (both are in one drawing part when a sheet has both)
    let legacy_plan: Vec<LegacyPlan> = (0..book.sheets.len())
        .map(|i| {
            let lc = sheet_legacy.get(i).cloned().unwrap_or_default();
            let rels = orig_sheet_rels.get(i).cloned().flatten().map(|r| parse_rels(&r)).unwrap_or_default();
            let vml_of = |rid: &Option<String>| -> Option<(String, Vec<u8>)> {
                let rid = rid.as_ref()?;
                let (_, ty, target, _) = rels.iter().find(|(id, ..)| id == rid)?;
                if !ty.ends_with("/vmlDrawing") {
                    return None;
                }
                Some((rid.clone(), orig_vml.get(&resolve_target(target))?.clone()))
            };
            let mut legacy = vml_of(&lc.legacy_rid);
            let hf = vml_of(&lc.hf_rid);
            // The boxes of comments are the model's. Without comments, a drawing that held
            // boxes is written again without them, and dropped when nothing else is left
            let mut rest_only = false;
            if let Some((_, b)) = &legacy {
                let text = String::from_utf8_lossy(b);
                if book.sheets[i].comments.is_empty() && text.contains("ObjectType=\"Note\"") {
                    if vml_without_notes(&text).shapes.is_empty() {
                        legacy = None;
                    } else {
                        rest_only = true;
                    }
                }
            }
            LegacyPlan { elements: lc.elements, legacy, hf, rest_only }
        })
        .collect();
    // The relationships file of an original VML part (named after the part), if it has one
    let vml_rels = |rid_bytes: &Option<(String, Vec<u8>)>, i: usize| -> Option<Vec<u8>> {
        let rels = orig_sheet_rels.get(i).cloned().flatten()?;
        let (rid, _) = rid_bytes.as_ref()?;
        let (_, _, target, _) = parse_rels(&rels).into_iter().find(|(id, ..)| id == rid)?;
        let part = resolve_target(&target);
        let (dir, file) = part.rsplit_once('/')?;
        orig_vml.get(&format!("{dir}/_rels/{file}.rels")).cloned()
    };
    for (i, plan) in legacy_plan.iter().enumerate() {
        if let Some(b) = vml_rels(&plan.legacy, i) {
            carried.push((format!("xl/drawings/_rels/vmlDrawing{}.vml.rels", i + 1), b));
        }
        if let Some(b) = vml_rels(&plan.hf, i) {
            carried.push((format!("xl/drawings/_rels/vmlDrawingHF{}.vml.rels", i + 1), b));
        }
        if let Some((_, bytes)) = &plan.legacy {
            // With comments the shapes are merged into the comments' own drawing (below)
            if book.sheets[i].comments.is_empty() && !plan.rest_only {
                carried.push((format!("xl/drawings/vmlDrawing{}.vml", i + 1), bytes.clone()));
            }
        }
        if let Some((_, bytes)) = &plan.hf {
            carried.push((format!("xl/drawings/vmlDrawingHF{}.vml", i + 1), bytes.clone()));
        }
    }

    let mut zip = zip::ZipWriter::new(dst);
    let o: zip::write::FileOptions<'_, ()> =
        zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    // 共有文字列を集める(ふりがなも添える — 落とすと日本語の宝が消える)。
    // 同じ字で違う読みの2セルは、別の文字列にする(PHONETIC とふりがな表示がセルごとに合う)
    let mut shared: Vec<String> = Vec::new();
    let mut shared_ruby: Vec<Option<String>> = Vec::new();
    // The parts the reading is written in, for the strings that have a reading
    let mut shared_seg: Vec<Option<String>> = Vec::new();
    // The phonetic settings (`phoneticPr`) of the strings that have their own
    let mut shared_look: Vec<Option<book::PhoneticLook>> = Vec::new();
    // The runs of the strings that have rich text: the runs as the model holds them (to find the
    // original `<si>` again) and the same with every property filled in from the cell's format
    // (what is written)
    let mut shared_rich: Vec<Option<RichOut>> = Vec::new();
    let mut idx = std::collections::HashMap::new();
    // The strings that have no reading (nearly all of them) are looked up by their text alone,
    // so that no copy of the text is made for the lookup
    let mut idx_plain: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for sh in &book.sheets {
        for (p, c) in &sh.cells {
            if let Value::Text(t) = &c.value {
                let ruby = sh.phonetics.get(p).filter(|r| !r.is_empty());
                let look = sh.phonetic_look.get(p);
                let rich = rich_out(book, sh, p, c, t);
                if ruby.is_none() && look.is_none() && rich.is_none() {
                    if c.formula.is_some() {
                        continue; // written in the cell itself (`t="str"`)
                    }
                    if !idx_plain.contains_key(t.as_str()) {
                        idx_plain.insert(t.clone(), shared.len());
                        shared.push(t.clone());
                        shared_ruby.push(None);
                        shared_seg.push(None);
                        shared_look.push(None);
                        shared_rich.push(None);
                    }
                    continue;
                }
                let seg = ruby.and_then(|_| sh.phonetic_seg.get(p)).cloned();
                let key = (t.clone(), ruby.cloned(), seg.clone(), look_key(look), rich.as_ref().map(|r| format!("{r:?}")));
                if let std::collections::hash_map::Entry::Vacant(slot) = idx.entry(key) {
                    slot.insert(shared.len());
                    shared.push(t.clone());
                    shared_ruby.push(ruby.cloned());
                    shared_seg.push(seg);
                    shared_look.push(look.cloned());
                    shared_rich.push(rich);
                }
            }
        }
    }

    // 原本の書式表を読み戻す(据え置き合成の照合用)。
    // 読みと同じ関数で解くので、読みで拾えない書式も**同じように**落ち、
    // 「触っていないセル」は必ず一致して原本の索引のまま書き戻る
    let orig_fmts: Option<Vec<book::CellFormat>> =
        orig_styles.as_ref().map(|xml| crate::xlsx::styles::parse(xml, &book.theme));
    // このセルは原本の書式のままか(なら索引ごと据え置く)
    let kept_style = |sh: &Sheet, p: &Pos, fmt: &book::CellFormat| -> Option<u32> {
        let fmts = orig_fmts.as_ref()?;
        let i = *sh.style_of.get(p)?;
        (fmts.get(i as usize)? == fmt).then_some(i)
    };
    // The style number of the format of a whole column or row: the number of the original file
    // while the line still has the format it was read with, else a new style
    let line_kept = |xf: Option<&u32>, fmt: &book::CellFormat| -> Option<u32> {
        let fmts = orig_fmts.as_ref()?;
        let i = *xf?;
        (fmts.get(i as usize)? == fmt).then_some(i)
    };
    // 使われている書式を集めて表にする(据え置きのセルは除く)。
    // 索引を <c s="…"> に配る
    let used: Vec<book::CellFormat> = {
        let mut v = Vec::new();
        for sh in &book.sheets {
            for (c, f) in &sh.col_fmt {
                if line_kept(sh.col_xf.get(c), f).is_none() && !f.is_plain() && !v.contains(f) {
                    v.push(f.clone());
                }
            }
            for (r, f) in &sh.row_fmt {
                if line_kept(sh.row_xf.get(r), f).is_none() && !f.is_plain() && !v.contains(f) {
                    v.push(f.clone());
                }
            }
        }
        for sh in &book.sheets {
            for (p, c) in &sh.cells {
                if kept_style(sh, p, &c.fmt).is_some() {
                    continue;
                }
                if !c.fmt.is_plain() && !v.contains(&c.fmt) {
                    v.push(c.fmt.clone());
                }
            }
        }
        v
    };
    // A cell given a built-in style (Heading 1, Accent1, ...) points to it, so the style is
    // written even when the book never listed it (ECMA-376 18.8.7, 18.8.8)
    let named_new: Vec<(String, book::CellFormat)> = {
        let mut v = book.named_styles_new.clone();
        for f in &used {
            let Some(n) = f.style.as_deref() else { continue };
            let known = book.named_styles.iter().any(|(m, _, _)| m == n) || v.iter().any(|(m, _)| m == n);
            if !known {
                if let Some(b) = book::cellstyle::by_name(n) {
                    let mut sf = b.fmt.clone();
                    sf.style = None;
                    v.push((n.to_string(), sf));
                }
            }
        }
        v
    };
    // Whether the styles of the original file stay as they are (new ones are added after
    // them): the style numbers of the original are still right then
    let mut styles_kept = true;
    let (mut styles_xml, style_idx) = match orig_styles
        .as_ref()
        .and_then(|xml| crate::xlsx::styles::append_to(xml, &used, &named_new, &book.named_styles))
    {
        Some(r) => r,
        // 原本が無い(新規)か、節の見つからない styles.xml なら作り直し
        None => {
            styles_kept = false;
            crate::xlsx::styles::build(&used, &named_new, Some(&default_font_of(book)))
        }
    };
    // The fonts of the phonetic guides: a font the file had keeps its number, a new one is added
    // to `<fonts>`
    let guide_font_ids: std::collections::HashMap<String, u32> = {
        let orig: Vec<Option<book::GuideFont>> = orig_styles
            .as_deref()
            .map(|x| crate::xlsx::styles::guide_fonts(x, &book.theme))
            .unwrap_or_default();
        let mut ids = std::collections::HashMap::new();
        let mut fresh: Vec<book::GuideFont> = Vec::new();
        for sh in &book.sheets {
            for l in sh.phonetic_look.values() {
                let Some(f) = &l.font else { continue };
                if styles_kept && l.font_id.is_some_and(|i| orig.get(i as usize).and_then(|o| o.as_ref()) == Some(f)) {
                    continue;
                }
                if !fresh.contains(f) {
                    fresh.push(f.clone());
                }
            }
        }
        if let Some(first) = crate::xlsx::styles::append_guide_fonts(&mut styles_xml, &fresh) {
            for (k, f) in fresh.iter().enumerate() {
                ids.insert(format!("{f:?}"), (first + k) as u32);
            }
        }
        ids
    };
    // 条件付き書式の見た目(dxfs)。全シートの規則から集めて番号を振る
    // The `dxf`s of the original file. A rule whose look is still the one it was read with
    // points at its own `dxf` again, so that what the model does not hold (borders, number
    // formats) stays
    let orig_dxf_looks: Vec<book::CondLook> =
        orig_styles.as_deref().map(crate::xlsx::read::parse_dxfs).unwrap_or_default();
    let reuse_dxf = |l: &book::CondLook| -> Option<usize> {
        l.src_dxf.filter(|&i| orig_dxf_looks.get(i).is_some_and(|d| *d == l.dxf_part()))
    };
    let dxf_list: Vec<book::CondLook> = {
        let mut v: Vec<book::CondLook> = Vec::new();
        for sh in &book.sheets {
            for r in &sh.cond {
                // The options of a bar or an icon set are not part of a dxf
                if reuse_dxf(&r.look).is_none() && !v.contains(&r.look.dxf_part()) {
                    v.push(r.look.dxf_part());
                }
            }
            for f in sh.filter.iter().chain(sh.table_filters.values()) {
                for c in &f.cols {
                    if let Some(l) = color_filter_look(&c.crit) {
                        if !v.contains(&l) {
                            v.push(l);
                        }
                    }
                }
            }
        }
        v
    };
    // The `dxf`s the original styles.xml already has stay as they are: table styles
    // (`tableStyleElement/@dxfId`), tables and pivot tables point at them. The ones made here
    // come after them, so their ids start at `dxf_off`.
    let (orig_dxfs_inner, dxf_off) = original_dxfs(&styles_xml);
    let styles_xml = if dxf_list.is_empty() {
        styles_xml
    } else {
        let mut dx = format!("<dxfs count=\"{}\">{orig_dxfs_inner}", dxf_off + dxf_list.len());
        for look in &dxf_list {
            dx.push_str("<dxf>");
            // font の中身は**順番が決まっている**(b, i, strike, u, color)。
            // 並べ替えると Excel が styles.xml ごと撥ねる
            let f = |on: Option<bool>, tag: &str| match on {
                Some(true) => format!("<{tag}/>"),
                Some(false) => format!("<{tag} val=\"0\"/>"),
                None => String::new(),
            };
            let font = format!(
                "{}{}{}{}{}",
                f(look.bold, "b"),
                f(look.italic, "i"),
                f(look.strike, "strike"),
                match look.underline {
                    Some(true) => "<u/>".to_string(),
                    Some(false) => "<u val=\"none\"/>".to_string(),
                    None => String::new(),
                },
                look.color
                    .as_ref()
                    .map(|c| format!("<color rgb=\"FF{c}\"/>"))
                    .unwrap_or_default(),
            );
            if !font.is_empty() {
                dx.push_str(&format!("<font>{font}</font>"));
            }
            if let Some(f) = &look.fill {
                dx.push_str(&format!(
                    "<fill><patternFill><bgColor rgb=\"FF{f}\"/></patternFill></fill>"
                ));
            }
            dx.push_str("</dxf>");
        }
        dx.push_str("</dxfs>");
        let mut s = styles_xml;
        // 原本に dxfs の節があれば置き換える(二重の節は不正)。無ければ挿す
        if let Some(i) = s.find("<dxfs") {
            let end = match s[i..].find("</dxfs>") {
                Some(j) => i + j + "</dxfs>".len(),
                // <dxfs count="0"/> の自己完結形
                None => i + s[i..].find("/>").map(|j| j + 2).unwrap_or(0),
            };
            if end > i {
                s.replace_range(i..end, &dx);
            }
        } else if let Some(p) = s.rfind("</styleSheet>") {
            s.insert_str(p, &dx);
        }
        s
    };

    let overrides: String = (1..=book.sheets.len())
        .filter(|i| !chart_kept[i - 1])
        .map(|i| format!(r#"<Override PartName="/xl/worksheets/sheet{i}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#))
        .collect();
    // このアプリで挿した画像(グラフ)の部品。原本に drawing のあるシートは
    // **その部品の中へアンカーと rels を継ぎ足す**(drawing は1シート1部品の決まり)。
    // 無いシートは drawingC{N}.xml を新しく作る
    let mut media_out: Vec<(String, Vec<u8>)> = Vec::new();
    let mut fresh_parts: Vec<(String, String)> = Vec::new();
    // What the parts that are generated (the workbook, the sheets) lead to: it stays whatever
    // the drawings no longer name
    let mut extra_kept: Vec<String> = vec!["xl/workbook.xml".to_string()];
    for onr in orig_sheet_rels.iter().flatten() {
        for (_, _, t, ext) in parse_rels(onr) {
            if !ext {
                extra_kept.push(resolve_target(&t));
            }
        }
    }
    // The pictures, shapes and charts read from the file that were moved, resized, deleted or
    // given other text in the app: their anchors in the carried drawing are rewritten in one
    // pass; everything else of the drawing stays as it was
    for (i, sh) in book.sheets.iter().enumerate() {
        let dpath = orig_sheet_rels.get(i).cloned().flatten().and_then(|onr| {
            parse_rels(&onr)
                .into_iter()
                .find(|(_, ty, _, _)| ty.ends_with("/drawing"))
                .map(|(_, _, t, _)| resolve_target(&t))
        });
        let Some(dpath) = dpath else { continue };
        let cells = Cells { sh, basis: &book.col_basis };
        let minor = carried
            .iter()
            .find(|(n, _)| n.starts_with("xl/theme/theme"))
            .and_then(|(_, b)| super::read::minor_face(&String::from_utf8_lossy(b)))
            .unwrap_or_else(|| "Calibri".into());
        // Whether the picture an anchor names is in the package
        let rels_name = {
            let (dir, base) = dpath.rsplit_once('/').unwrap_or(("xl/drawings", &dpath));
            format!("{dir}/_rels/{base}.rels")
        };
        let rels: Vec<(String, String, String, bool)> = carried
            .iter()
            .find(|(n, _)| *n == rels_name)
            .map(|(_, b)| parse_rels(&String::from_utf8_lossy(b)))
            .unwrap_or_default();
        let parts: Vec<(String, bool)> = carried.iter().map(|(n, b)| (n.clone(), !b.is_empty())).collect();
        let readable = |id: &str| {
            rels.iter().find(|(i, _, _, _)| i == id).is_some_and(|(_, _, t, _)| {
                let path = resolve_target(t);
                parts.iter().any(|(n, ok)| *n == path && *ok)
            })
        };
        let mut gone_ids: Vec<String> = Vec::new();
        for (name, buf) in carried.iter_mut() {
            if *name == dpath {
                let xml = String::from_utf8_lossy(buf).to_string();
                let (patched, map, ids) = patch_read_drawing(&xml, sh, &cells, &minor, &readable);
                if let Some(x) = patched {
                    *buf = x.into_bytes();
                }
                ANCHOR_MAP.with(|m| m.borrow_mut().push((i, map)));
                gone_ids = ids;
            }
        }
        // The parts only the anchors taken out led to go with them
        release_drawing_rels(&mut carried, &dpath, gone_ids, &extra_kept, &mut dropped_parts);
    }
    // The charts of the file keep the values they were saved with in their caches: they are
    // made from the cells again, so a chart that follows a changed value is saved with it
    for (name, buf) in carried.iter_mut() {
        if name.starts_with("xl/charts/chart") && name.ends_with(".xml") {
            // The ranges that moved with the rows, the columns or the names of the sheets
            let held = book
                .sheets
                .iter()
                .flat_map(|s| &s.read_charts)
                .find(|c| c.part == *name && !c.deleted && c.z != book::DETACHED_Z);
            // `chartC`: made by this program; the ones not read from the file are in the model
            if held.is_none() && name.starts_with("xl/charts/chartC") {
                continue;
            }
            if let Some(x) = held.and_then(|c| super::chart_cache::patch_refs(&String::from_utf8_lossy(buf), &c.xml)) {
                *buf = x.into_bytes();
            }
            if let Some(x) = super::chart_cache::patch_caches(&String::from_utf8_lossy(buf), book) {
                *buf = x.into_bytes();
            }
        }
    }
    // The anchors an earlier save of this program wrote are written again from the model
    // below (`images_new`, `shapes_new`), so they leave the carried drawing here, with the
    // relationships and the pictures only they used. A picture or shape deleted since then is
    // thus gone from the file, and one moved or changed is there once. Anchors of other
    // programs are never touched.
    for (i, _) in book.sheets.iter().enumerate() {
        let dpath = orig_sheet_rels.get(i).cloned().flatten().and_then(|onr| {
            parse_rels(&onr)
                .into_iter()
                .find(|(_, ty, _, _)| ty.ends_with("/drawing"))
                .map(|(_, _, t, _)| resolve_target(&t))
        });
        if let Some(dpath) = dpath {
            strip_own_anchors(&mut carried, &dpath, &extra_kept, &mut dropped_parts);
        }
    }
    // 連番は原本にある imageC の続きから(前の保存で足した分と衝突しない)
    let mut media_n = 0usize;
    for (name, _) in &carried {
        if let Some(rest) = name.strip_prefix("xl/media/imageC") {
            if let Some(num) = rest.split('.').next().and_then(|v| v.parse::<usize>().ok()) {
                media_n = media_n.max(num);
            }
        }
    }
    // Charts: `xl/charts/chartC{n}.xml`, numbered after the ones an earlier save of this
    // library left in the carried parts
    let mut chart_n = 0usize;
    for (name, _) in &carried {
        if let Some(rest) = name.strip_prefix("xl/charts/chartC") {
            if let Some(num) = rest.split('.').next().and_then(|v| v.parse::<usize>().ok()) {
                chart_n = chart_n.max(num);
            }
        }
    }
    for (i, sh) in book.sheets.iter().enumerate() {
        if !has_own_objects(sh) {
            continue;
        }
        let mut anchors = String::new();
        let mut rels_add = String::new();
        let cells = Cells { sh, basis: &book.col_basis };
        let shape_within = |sp: &book::SheetShape| -> book::SheetShape {
            let mut s2 = sp.clone();
            // (the offset of the anchor's box, which `shape_xml` writes as it is)
            let (dx, dy, _, _) = sp.anchor_box();
            (s2.at, s2.dx_px, s2.dy_px) = cells.within(sp.at, dx, dy);
            s2.to = sp.to.filter(|_| !book::SheetShape::lies(sp.rot)).map(|(to, tx, ty)| cells.within(to, tx, ty));
            s2
        };
        // **束ねた図形は1つの `xdr:grpSp` にまとめます**(2026-08-29)。
        // Excel でも束として開け、まとめて動かせます。束ねていない図形は
        // 今までどおり1枚ずつです
        let mut sunda: Vec<usize> = Vec::new();
        for (k, spn) in sh.shapes_new.iter().enumerate() {
            if sunda.contains(&k) {
                continue;
            }
            let base = (i as u32) * 100 + k as u32 + 50;
            // A chart made through `Sheet.add_chart`: the shapes drawn for the app and the
            // PDF are not written; the frame is written as one real chart part
            if spn.chart_part != 0 {
                if let Some(spec) = &spn.chart {
                    chart_n += 1;
                    let rid = format!("rIdCH{chart_n}");
                    fresh_parts.push((
                        format!("xl/charts/chartC{chart_n}.xml"),
                        super::chart::chart_space_xml(spec),
                    ));
                    rels_add.push_str(&format!(
                        r#"<Relationship Id="{rid}" Type="{RNS}/chart" Target="../charts/chartC{chart_n}.xml"/>"#
                    ));
                    anchors.push_str(&super::chart::chart_anchor_xml(&shape_within(spn), &rid, base));
                }
                continue;
            }
            if spn.group == 0 {
                anchors.push_str(&mark_own(shape_anchor_xml(&shape_within(spn), base)));
                continue;
            }
            let nakama: Vec<usize> = sh
                .shapes_new
                .iter()
                .enumerate()
                .filter(|(_, s2)| s2.group == spn.group)
                .map(|(n, _)| n)
                .collect();
            sunda.extend(&nakama);
            if nakama.len() < 2 {
                anchors.push_str(&mark_own(shape_anchor_xml(&shape_within(spn), base)));
                continue;
            }
            anchors.push_str(&mark_own(group_anchor_xml(
                &nakama.iter().map(|&n| &sh.shapes_new[n]).collect::<Vec<_>>(),
                base,
                &cells,
            )));
        }
        for (k, c) in sh.read_charts.iter().enumerate().filter(|(_, c)| is_loose_chart(c)) {
            chart_n += 1;
            let rid = format!("rIdCH{chart_n}");
            let xml = super::chart_cache::standalone(&c.xml);
            let xml = super::chart_cache::patch_caches(&xml, book).unwrap_or(xml);
            fresh_parts.push((format!("xl/charts/chartC{chart_n}.xml"), xml));
            rels_add.push_str(&format!(
                r#"<Relationship Id="{rid}" Type="{RNS}/chart" Target="../charts/chartC{chart_n}.xml"/>"#
            ));
            let (at, ox, oy) = cells.within(c.at, c.off.0, c.off.1);
            let to = c.to.map(|(p, x, y)| cells.within(p, x, y));
            let id = (i as u32) * 100 + k as u32 + 80;
            anchors.push_str(&mark_own(super::chart::frame_anchor_xml((at, ox, oy), to, c.size, &rid, id)));
        }
        for (k, im) in sh.images_new.iter().enumerate() {
            // The parts of the picture: one, or for an SVG the blank raster and the SVG
            let parts = picture_parts(&im.data);
            let mut rids = Vec::new();
            for (ext, data) in parts {
                media_n += 1;
                let rid = format!("rIdC{media_n}");
                media_out.push((format!("xl/media/imageC{media_n}.{ext}"), data));
                rels_add.push_str(&format!(
                    r#"<Relationship Id="{rid}" Type="{RNS}/image" Target="../media/imageC{media_n}.{ext}"/>"#
                ));
                rids.push(rid);
            }
            let _ = k;
            let rid = rids[0].clone();
            let svg_rid = rids.get(1).cloned();
            let mut im2 = im.clone();
            (im2.at, im2.dx_px, im2.dy_px) = cells.within(im.at, im.dx_px, im.dy_px);
            anchors.push_str(&mark_own(image_anchor_xml(&im2, &rid, svg_rid.as_deref(), (i as u32) * 100 + k as u32 + 2)));
        }
        let orig_target = orig_sheet_rels.get(i).cloned().flatten().and_then(|onr| {
            parse_rels(&onr)
                .into_iter()
                .find(|(_, ty, _, _)| ty.ends_with("/drawing"))
                .map(|(_, _, t, _)| resolve_target(&t))
        });
        match orig_target {
            Some(dpath) => {
                for (name, buf) in carried.iter_mut() {
                    if *name == dpath {
                        let mut xml = String::from_utf8_lossy(buf).to_string();
                        // The closing tag of the root, with whatever prefix the writer of the
                        // file gave it (openpyxl writes `<wsDr>` with the namespace as default)
                        let end = xml.rfind("</").filter(|&i| xml[i..].trim_end().ends_with("wsDr>"));
                        if let Some(p) = end {
                            // The anchors here are written with the prefixes `xdr`, `a` and
                            // `r`: each declares them itself when the root does not
                            let declared = xml[..p].contains("xmlns:xdr=");
                            let add = if declared { anchors.clone() } else { declare_drawing_ns(&anchors) };
                            xml.insert_str(p, &add);
                            *buf = xml.into_bytes();
                        }
                    }
                }
                let drels = {
                    let (dir, base) = dpath.rsplit_once('/').unwrap_or(("xl/drawings", &dpath));
                    format!("{dir}/_rels/{base}.rels")
                };
                let mut found = false;
                for (name, buf) in carried.iter_mut() {
                    if *name == drels {
                        let mut xml = String::from_utf8_lossy(buf).to_string();
                        if let Some(p) = xml.rfind("</Relationships>") {
                            xml.insert_str(p, &rels_add);
                            *buf = xml.into_bytes();
                        }
                        found = true;
                    }
                }
                if !found {
                    fresh_parts.push((drels, format!(
                        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rels_add}</Relationships>"
                    )));
                }
            }
            None => {
                fresh_parts.push((
                    format!("xl/drawings/drawingC{}.xml", drawing_no[i]),
                    format!(
                        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<xdr:wsDr xmlns:xdr=\"http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">{anchors}</xdr:wsDr>"
                    ),
                ));
                fresh_parts.push((
                    format!("xl/drawings/_rels/drawingC{}.xml.rels", drawing_no[i]),
                    format!(
                        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rels_add}</Relationships>"
                    ),
                ));
            }
        }
    }

    if let Some((_, buf)) = carried.iter_mut().find(|(n, _)| n == "xl/workbook.xml") {
        *buf = super::pivot::patch_workbook(&String::from_utf8_lossy(buf), &pivot_out.caches, &pivot_claimed.rids).into_bytes();
    }
    if let Some((_, buf)) = carried.iter_mut().find(|(n, _)| n == "xl/_rels/workbook.xml.rels") {
        let mut r = String::from_utf8_lossy(buf).to_string();
        for id in &pivot_claimed.rids {
            if let Some(a) = r.find(&format!("<Relationship Id=\"{id}\"")) {
                if let Some(len) = r[a..].find("/>") {
                    r.replace_range(a..a + len + 2, "");
                }
            }
        }
        if let Some(i) = r.rfind("</Relationships>") {
            r.insert_str(i, &pivot_out.book_rels);
        }
        *buf = r.into_bytes();
    }
    // ブックに載せた Python・ピボット・スピルの記録はモデルが正(古い部品は写さない)
    carried.retain(|(name, _)| {
        name != "xl/joPython.xml" && name != "xl/joPivot.xml" && name != "xl/joSpill.xml"
        && name != "xl/joChanges.xml"
        // The metadata part is written again below when a dynamic array needs it
        && name != "xl/metadata.xml"
    });
    let dyn_any = book.sheets.iter().any(|sh| sh.cells.iter().any(|(p, c)| dynamic_ref(sh, p, c).is_some()));
    if let Some((_, buf)) = carried.iter_mut().find(|(n, _)| n == "xl/_rels/workbook.xml.rels") {
        let mut r = drop_rel_to(&String::from_utf8_lossy(buf), "metadata.xml");
        // A relationship to a VBA project that is not written would point at nothing
        if !book::macros::keep_vba() {
            r = drop_vba_rels(&r);
        }
        if dyn_any {
            if let Some(i) = r.rfind("</Relationships>") {
                r.insert_str(i, METADATA_REL);
            }
        }
        *buf = r.into_bytes();
    }
    let carry = !carried.is_empty();
    // ブックの情報。原本に core.xml が無い・新規ブックでも、書いた情報は残す
    let pr = &book.props;
    let props_any = !(pr.creators.is_empty()
        && pr.title.is_empty()
        && pr.subject.is_empty()
        && pr.keywords.is_empty()
        && pr.description.is_empty());
    let had_core = carried.iter().any(|(n, _)| n == "docProps/core.xml");
    let core_fresh = !had_core && props_any;
    if core_fresh {
        carried.push((
            "docProps/core.xml".to_string(),
            patch_core_props(CORE_XML_EMPTY, pr).into_bytes(),
        ));
        // 持ち越した .rels に core の関係が無ければ足す
        if let Some((_, buf)) = carried.iter_mut().find(|(n, _)| n == "_rels/.rels") {
            let s = String::from_utf8_lossy(buf).to_string();
            if !s.contains("core-properties") {
                if let Some(i) = s.rfind("</Relationships>") {
                    let mut s2 = s.clone();
                    s2.insert_str(i, CORE_REL);
                    *buf = s2.into_bytes();
                }
            }
        }
    }
    // カスタムプロパティ(docProps/custom.xml)。**部品・宣言・関係の3つで
    // ひと組** — どれか1つでも欠けると、Excel は「修復しました」と言って
    // 開く(関係だけ残って部品が無い方が重い。無い先を指すので壊れた包み)。
    // 中身は上の持ち越しで一度落としてあるので、ここが唯一の書き手
    let custom_any = !book.props.custom.is_empty();
    if custom_any {
        carried.push((
            "docProps/custom.xml".to_string(),
            custom_props_xml(&book.props.custom).into_bytes(),
        ));
    }
    if let Some((_, buf)) = carried.iter_mut().find(|(n, _)| n == "_rels/.rels") {
        let mut s = String::from_utf8_lossy(buf).to_string();
        let had = s.contains("docProps/custom.xml");
        if custom_any && !had {
            if let Some(i) = s.rfind("</Relationships>") {
                s.insert_str(i, CUSTOM_REL);
            }
        } else if !custom_any && had {
            // 全部消したら関係も畳む。**空の部品を置いて誤魔化さない**
            s = drop_rel_to(&s, "docProps/custom.xml");
        }
        *buf = s.into_bytes();
    }
    for (name, buf) in &carried {
        zip.start_file(name.as_str(), o).map_err(|e| e.to_string())?;
        zip.write_all(buf).map_err(|e| e.to_string())?;
    }
    for (name, buf) in &media_out {
        zip.start_file(name.as_str(), o).map_err(|e| e.to_string())?;
        zip.write_all(buf).map_err(|e| e.to_string())?;
    }
    // The parts are compressed on several threads: a part waits here until enough text is
    // collected, then all that wait are compressed at once and added in the order they came
    let mut pending: Vec<(String, String)> = Vec::new();
    let mut pending_len = 0usize;
    let mut put = |name: &str, data: &str| -> Result<(), String> {
        pending_len += data.len();
        pending.push((name.to_string(), data.to_string()));
        if pending_len > 48 << 20 {
            add_parts(&mut zip, std::mem::take(&mut pending), o)?;
            pending_len = 0;
        }
        Ok(())
    };
    // [Content_Types]。コメントの部品を持つときは、その宣言も要る
    {
        let mut ct = match &orig_ct {
            Some(s) => s.clone(),
            None => CT.replace("__SHEETS__", &overrides),
        };
        // The main type follows the extension being saved to: macro-enabled for .xlsm and .xltm,
        // an ordinary workbook otherwise (the project is not written there)
        ct = book::macros::retarget_main_type(&ct);
        // The declarations of the tables are made again (no empty one is left when there are
        // fewer). The sheets' too: the part numbers of the original may have gaps (removed
        // parts) while this writes sheet1..N in order, so carrying the original declarations
        // would miss parts that exist and declare ones that do not. The attribute order of an
        // `Override` is free (many writers put `ContentType` first), so they are found by
        // `PartName`, not by the text; a part declared twice makes Excel refuse the file.
        ct = remove_overrides(&ct, |part| {
            // The declaration of a VBA project that is not written
            (is_vba_part(part) && !book::macros::keep_vba())
                || part.starts_with("/xl/tables/")
                || part == "/xl/metadata.xml"
                || left_over.contains(part.trim_start_matches('/'))
                || dropped_parts.contains(part.trim_start_matches('/'))
                || (orig_ct.is_some()
                    && (part.starts_with("/xl/worksheets/")
                        || (part.starts_with("/xl/chartsheets/") && !any_chart)
                        // The original theme's declaration goes with its part (above)
                        || (part.starts_with("/xl/theme/") && is_book_theme(part.trim_start_matches('/')))))
        });
        if orig_ct.is_some() {
            // 宣言の並び順は問われないので最後へ足す
            if let Some(p) = ct.rfind("</Types>") {
                ct.insert_str(p, &overrides);
            }
        }
        let n_tables: usize = book.sheets.iter().map(|s| s.tables.len()).sum();
        let has_comments = book.sheets.iter().any(|s| !s.comments.is_empty());
        let mut add = String::new();
        // 共有文字列の宣言。**必ず書く部品なので必ず宣言する** —
        // 原本(openpyxl 産など)に無いことがあり、持ち越しだけでは漏れる
        // (関係の側と対。2026-08-13)
        if !ct.contains("/xl/sharedStrings.xml") {
            add.push_str(r#"<Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/>"#);
        }
        if dyn_any {
            add.push_str(METADATA_CT);
        }
        for n in 1..=n_tables {
            add.push_str(&format!(
                r#"<Override PartName="/xl/tables/table{n}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml"/>"#
            ));
        }
        let any_vml = legacy_plan.iter().any(|p| p.legacy.is_some() || p.hf.is_some());
        if (has_comments || any_vml) && !ct.contains("Extension=\"vml\"") {
            add.push_str(r#"<Default Extension="vml" ContentType="application/vnd.openxmlformats-officedocument.vmlDrawing"/>"#);
        }
        for (i, sh) in book.sheets.iter().enumerate() {
            let part = format!("/xl/comments{}.xml", i + 1);
            if !sh.comments.is_empty() && !ct.contains(&part) {
                add.push_str(&format!(r#"<Override PartName="{part}" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml"/>"#));
            }
            // スレッドの本体。**古い写しと同じ回で宣言する**
            let tpart = format!("/xl/threadedComments/threadedComment{}.xml", i + 1);
            if !sh.comments.is_empty() && !ct.contains(&tpart) {
                add.push_str(&format!(r#"<Override PartName="{tpart}" ContentType="application/vnd.ms-excel.threadedcomments+xml"/>"#));
            }
        }
        // 挿した画像の部品の宣言(絵の拡張子と、新しく作った drawing)
        for f in book::image_format::ALL {
            if media_out.iter().any(|(n, _)| n.ends_with(&format!(".{}", f.ext))) && !ct.contains(&format!("Extension=\"{}\"", f.ext)) {
                add.push_str(&format!(r#"<Default Extension="{}" ContentType="{}"/>"#, f.ext, f.mime));
            }
        }
        for (name, _) in &fresh_parts {
            if name.starts_with("xl/drawings/drawingC") && name.ends_with(".xml") {
                add.push_str(&format!(
                    r#"<Override PartName="/{name}" ContentType="application/vnd.openxmlformats-officedocument.drawing+xml"/>"#
                ));
            }
            if name.starts_with("xl/charts/chartC") && name.ends_with(".xml") {
                add.push_str(&format!(
                    r#"<Override PartName="/{name}" ContentType="application/vnd.openxmlformats-officedocument.drawingml.chart+xml"/>"#
                ));
            }
        }
        if !ct.contains("/xl/theme/theme1.xml") {
            add.push_str(r#"<Override PartName="/xl/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/>"#);
        }
        if has_comments && !ct.contains("/xl/persons/person.xml") {
            add.push_str(r#"<Override PartName="/xl/persons/person.xml" ContentType="application/vnd.ms-excel.person+xml"/>"#);
        }
        if core_fresh && !ct.contains("core-properties") {
            add.push_str(r#"<Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>"#);
        }
        // カスタムプロパティの宣言。**消えたときは宣言も畳む**(部品の無い
        // 宣言は Excel の修復を呼ぶ)。持ち越しでない CT にも同じ手で足りる
        let ct_has_custom = ct.contains("/docProps/custom.xml");
        if custom_any && !ct_has_custom {
            add.push_str(CUSTOM_CT);
        } else if !custom_any && ct_has_custom {
            if let Some(i) = ct.find(r#"<Override PartName="/docProps/custom.xml""#) {
                if let Some(j) = ct[i..].find("/>") {
                    ct.replace_range(i..i + j + 2, "");
                }
            }
        }
        add.push_str(&pivot_out.content_types);
        if !add.is_empty() {
            if let Some(p) = ct.rfind("</Types>") {
                ct.insert_str(p, &add);
            }
        }
        put("[Content_Types].xml", &ct)?;
        for (name, bytes) in &pivot_out.parts {
            put(name, std::str::from_utf8(bytes).map_err(|e| format!("{name}: {e}"))?)?;
        }
    }
    for (name, xml) in &fresh_parts {
        put(name, xml)?;
    }
    // **ブックには Python を一切書かない**(発注者確定 2026-08-09:
    // データとプログラムを1つのファイルにしない — xlsm の逆)。
    // 関数(UDF)も手続きも plugins の .py にある。古いブックから読んだ
    // コードは保存で消える(開くときの報告でそう言う。取り出しは @export)
    // 変更履歴(独自部品 xl/joChanges.xml)。Excel は読まない — 正直な劣化
    if !book.changes.is_empty() {
        let mut cx = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<joChanges>",
        );
        for c in &book.changes {
            cx.push_str(&format!(
                "<c who=\"{}\" when=\"{}\" sheet=\"{}\" at=\"{}\" before=\"{}\" after=\"{}\"/>",
                esc(&c.who), esc(&c.when), esc(&c.sheet), c.at.a1(),
                esc(&c.before), esc(&c.after)
            ));
        }
        cx.push_str("</joChanges>");
        put("xl/joChanges.xml", &cx)?;
    }
    // A pivot table is written as the standard parts above. One that cannot be (its cells are
    // from an earlier version) keeps its settings in our own part until it is refreshed
    let own: Vec<&book::PivotDef> = book.pivots.iter().filter(|d| !super::pivot::has_parts(d)).collect();
    if !own.is_empty() {
        let mut px = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<joPivot>",
        );
        for d in own {
            px.push_str(&format!(
                "<pivot sheet=\"{}\" src=\"{}:{}\" dest=\"{}\" h=\"{}\" w=\"{}\" value=\"{}\" agg=\"{}\" totals=\"{}\" subtotals=\"{}\" blank=\"{}\" compact=\"{}\" style=\"{}\" name=\"{}\" chart=\"{}\">",
                esc(&d.sheet),
                d.src.0.a1(),
                d.src.1.a1(),
                d.dest.a1(),
                d.size.0,
                d.size.1,
                esc(&d.value),
                esc(&d.agg),
                d.totals as u8,
                d.subtotals as u8,
                d.blank_rows as u8,
                d.compact as u8,
                esc(&d.style),
                esc(&d.name),
                d.chart_at.map(|p| p.a1()).unwrap_or_default(),
            ));
            if !d.source.is_empty() || !d.source_name.is_empty() {
                px.push_str(&format!("<from sheet=\"{}\" name=\"{}\"/>", esc(&d.source), esc(&d.source_name)));
            }
            for r in &d.rows_sel {
                px.push_str(&format!("<r>{}</r>", esc(r)));
            }
            for c in &d.cols_sel {
                px.push_str(&format!("<c>{}</c>", esc(c)));
            }
            for (f, vs) in &d.hide {
                px.push_str(&format!("<f name=\"{}\">", esc(f)));
                for v in vs {
                    px.push_str(&format!("<v>{}</v>", esc(v)));
                }
                px.push_str("</f>");
            }
            // 値のフィルターとグループ化(第2版)
            if let Some((op, th)) = &d.vfilter {
                px.push_str(&format!("<vf op=\"{}\" v=\"{}\"/>", esc(op), th));
            }
            for (f, unit) in &d.group_by {
                px.push_str(&format!("<g name=\"{}\" unit=\"{}\"/>", esc(f), esc(unit)));
            }
            if !d.sort.is_empty() {
                px.push_str(&format!("<so v=\"{}\"/>", esc(&d.sort)));
            }
            if !d.show_as.is_empty() {
                px.push_str(&format!("<sa v=\"{}\"/>", esc(&d.show_as)));
            }
            px.push_str("</pivot>");
        }
        px.push_str("</joPivot>");
        put("xl/joPivot.xml", &px)?;
    }
    if book.sheets.iter().any(|s| !s.spills.is_empty()) {
        let mut sx = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<joSpill>",
        );
        for s in &book.sheets {
            for (at, (h, w)) in &s.spills {
                sx.push_str(&format!(
                    "<s sheet=\"{}\" at=\"{}\" h=\"{h}\" w=\"{w}\"/>",
                    esc(&s.name),
                    at.a1()
                ));
            }
        }
        sx.push_str("</joSpill>");
        put("xl/joSpill.xml", &sx)?;
    }
    if !carry {
        let mut add = String::new();
        if core_fresh {
            add.push_str(CORE_REL);
        }
        if custom_any {
            add.push_str(CUSTOM_REL);
        }
        put("_rels/.rels", &RELS.replace("</Relationships>", &format!("{add}</Relationships>")))?;
    }

    let sheets_xml: String = book.sheets.iter().enumerate()
        .map(|(i, s)| format!(r#"<sheet name="{}" sheetId="{}"{} r:id="rId{}"/>"#,
                              esc(&s.name), plan.ids[i],
                              match (s.hidden, s.very_hidden) {
                                  (true, true) => r#" state="veryHidden""#,
                                  (true, false) => r#" state="hidden""#,
                                  _ => "",
                              },
                              i + 1))
        .collect();
    if !carry {
    put("xl/workbook.xml", &format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="{NS}" xmlns:r="{RNS}">{}<sheets>{sheets_xml}</sheets>{}{}{}</workbook>"#,
        // 保護(スキーマでは sheets の前)。読み取り専用のお願いと、
        // ブックの構造の保護。**鍵は書きません** — 掛けた振りをしない
        // (2026-08-30。原本を持ち越す道にだけ足して、こちらを忘れました)
        match (book.lock_structure, book.read_only_rec, book.lock_key.as_ref().filter(|k| !k.xlsx.is_empty())) {
            (false, false, None) => String::new(),
            (l, r, k) => format!(
                "<workbookProtection{}{}{}/>",
                if l { r#" lockStructure="1""# } else { "" },
                if r { r#" readOnlyRecommended="1""# } else { "" },
                workbook_key_attrs(k),
            ),
        },
        defined_names_xml(book),
        // 手動計算をファイルに残す(自動は既定なので書かない)
        calc_pr_xml(book).as_str(),
        if pivot_out.caches.is_empty() {
            String::new()
        } else {
            format!("<pivotCaches>{}</pivotCaches>", pivot_out.caches)
        }))?;

    let wrels: String = (1..=book.sheets.len())
        .map(|i| format!(r#"<Relationship Id="rId{i}" Type="{RNS}/worksheet" Target="worksheets/sheet{i}.xml"/>"#))
        .collect();
    put("xl/_rels/workbook.xml.rels", &format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{wrels}<Relationship Id="rIdSS" Type="{RNS}/sharedStrings" Target="sharedStrings.xml"/><Relationship Id="rIdST" Type="{RNS}/styles" Target="styles.xml"/>{}{}{}{}</Relationships>"#,
        // **テーマの部品を書く時だけ、テーマへの関係を書く。** 部品が無いのに
        // 関係だけがあると、Excel はファイルが壊れていると見て開かない
        // (2026-09-08、Mac の Excel で確かめた。警告を止めた状態では黙って
        // 開かず、修復の問い合わせを出す)。LibreOffice と openpyxl は
        // 見過ごすので、Excel を相手にするまで気付かなかった
        r#"<Relationship Id="rIdTH" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme" Target="theme/theme1.xml"/>"#,
        // 人の一覧の部品を書くなら、その関係も(上の PERSON_REL の説明)
        if has_persons(book) { PERSON_REL } else { "" },
        if dyn_any { METADATA_REL } else { "" },
        pivot_out.book_rels))?;
    }

    // The theme's colours: the ones read, a new set after a change of
    // palette, and the default for a book that has none. Always written, so
    // the colours a cell or a table style takes from the theme are the ones
    // officework draws, whatever an Excel would take for a book without a
    // theme (Excel 16.0.20430 takes its 2023 theme, older ones the 2013 one)
    let theme_xml = match orig_theme.as_deref() {
        // Same colours as the model: the original, as it was
        Some(o) if super::theme::parse(o) == book.theme => o.to_string(),
        // Other colours: the original with its colour scheme replaced
        Some(o) => {
            let new = super::theme::to_xml(&book.theme);
            let span = |t: &str| -> Option<(usize, usize)> {
                let a = t.find("<a:clrScheme")?;
                let z = t[a..].find("</a:clrScheme>")? + a + "</a:clrScheme>".len();
                Some((a, z))
            };
            match (span(o), span(&new)) {
                (Some((a, z)), Some((na, nz))) => format!("{}{}{}", &o[..a], &new[na..nz], &o[z..]),
                _ => new,
            }
        }
        None => super::theme::to_xml(&book.theme),
    };
    put("xl/theme/theme1.xml", &theme_xml)?;
    if dyn_any {
        put("xl/metadata.xml", DYNAMIC_METADATA)?;
    }
    put("xl/styles.xml", &styles_xml)?;

    // **飾りの付いた字は原本のまま返します。** 字が変わっていないセルは
    // 色も太さも元どおりになります(2026-08-28、台帳の第4便)
    let mut kazari = orig_shared
        .as_deref()
        .map(crate::xlsx::read::rich_shared)
        .unwrap_or_default();
    // **共有文字列が先、シートの中が後。** 同じ字が両方にあるのは
    // 普通ではありませんが、あれば共有文字列の方が正です
    for (k, v) in orig_inline {
        kazari.entry(k).or_insert(v);
    }
    let si: String = shared
        .iter()
        .zip(&shared_ruby)
        .zip(&shared_seg)
        .zip(&shared_look)
        .zip(&shared_rich)
        .map(|((((s, ruby), seg), look), rich)| {
            let pr = look.as_ref().map(|l| phonetic_pr_xml(l, styles_kept, &guide_font_ids));
            // Rich text: the original `<si>` when the runs are the ones it holds (the file comes
            // back as it was), otherwise the runs as they are now
            if let Some(r) = rich {
                let orig = ruby
                    .as_ref()
                    .and_then(|ru| seg.as_ref().and_then(|g| kazari.get(&format!("{s}\u{0}{ru}\u{0}{g}"))))
                    .or_else(|| kazari.get(&match ruby {
                        Some(ru) => format!("{s}\u{0}{ru}"),
                        None => s.clone(),
                    }));
                return match orig {
                    Some(naka) if crate::xlsx::read::runs_of_si(naka) == r.model && ruby_unchanged(naka, ruby.as_deref()) => match &pr {
                        Some(pr) => format!("<si>{}</si>", with_phonetic_pr(naka, pr)),
                        None => format!("<si>{naka}</si>"),
                    },
                    _ => rich_si(r, ruby.as_deref(), pr.as_deref()),
                };
            }
            match ruby
            .as_ref()
            .and_then(|r| seg.as_ref().and_then(|g| kazari.get(&format!("{s}\u{0}{r}\u{0}{g}"))))
            .or_else(|| kazari.get(&match ruby {
                Some(r) => format!("{s}\u{0}{r}"),
                None => s.clone(),
            })) {
            // 飾りのある字。**ふりがなも原文に入っている**ので、そのまま。
            // ただし読みを書き替えてあるときは、原文の区切りが合わない
            Some(naka) if ruby_unchanged(naka, ruby.as_deref()) => match &pr {
                Some(pr) => format!("<si>{}</si>", with_phonetic_pr(naka, pr)),
                None => format!("<si>{naka}</si>"),
            },
            _ => plain_si(s, ruby.as_deref(), pr.as_deref()),
            }
        })
        .collect();
    put("xl/sharedStrings.xml", &format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<sst xmlns="{NS}" count="{}" uniqueCount="{}">{si}</sst>"#, shared.len(), shared.len()))?;

    // コメントを書いた人の一覧。**ブックに1つ**(xl/persons/person.xml)。
    // シートを回る前に集めておく — 同じ人が複数のシートに書いていても1件
    let book_persons: Vec<String> = {
        let mut v: Vec<String> = Vec::new();
        for s in &book.sheets {
            for th in s.comments.values() {
                for e in &th.entries {
                    if !v.contains(&e.who) {
                        v.push(e.who.clone());
                    }
                }
            }
        }
        v
    };
    if !book_persons.is_empty() {
        let list: String = book_persons
            .iter()
            .enumerate()
            .map(|(k, name)| {
                format!(
                    r#"<person displayName="{}" id="{}" userId="{}" providerId="None"/>"#,
                    esc(name),
                    guid(900_000 + k),
                    esc(name)
                )
            })
            .collect();
        put("xl/persons/person.xml", &format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<personList xmlns="{TCNS}" xmlns:x="{NS}">{list}</personList>"#))?;
    }

    for (i, sh) in book.sheets.iter().enumerate() {
        if chart_kept[i] {
            continue;
        }
        let mut w = Writer::new(Cursor::new(Vec::new()));
        let mut ws = BytesStart::new("worksheet");
        ws.push_attribute(("xmlns", NS));
        ws.push_attribute(("xmlns:r", RNS));
        w.write_event(Event::Start(ws)).unwrap();
        // シート見出し(タブ)の色と「紙 N 枚に収める」の印。
        // schema ではどちらも worksheet の先頭(sheetPr)に入ります。
        // **印が無いと Excel は fitToWidth/fitToHeight を読みません**
        // (2026-08-31)。前は pageSetup の属性しか書いていなかったので、
        // こちらで紙に収める設定をしても Excel では効いていませんでした
        let osameru = sh.fit_to_w.is_some() || sh.fit_to_h.is_some();
        if sh.tab_color.is_some() || osameru || !sh.sheet_pr.is_empty() || !sh.outline_pr.is_empty()
            || !sh.page_setup_pr.is_empty()
        {
            let mut sp = BytesStart::new("sheetPr");
            for (k, v) in &sh.sheet_pr {
                sp.push_attribute((k.as_str(), v.as_str()));
            }
            w.write_event(Event::Start(sp)).unwrap();
            if let Some(c) = &sh.tab_color {
                let mut tc = BytesStart::new("tabColor");
                match sh.theme_colors.get(c).and_then(|t| t.strip_prefix("theme:")).and_then(|t| t.split_once(':')) {
                    Some((i, tint)) => {
                        tc.push_attribute(("theme", i));
                        if !tint.is_empty() {
                            tc.push_attribute(("tint", tint));
                        }
                    }
                    // `rgb` is ARGB (ECMA-376 18.8.19): a colour of six digits gets the alpha `FF`
                    None if c.len() == 6 => tc.push_attribute(("rgb", format!("FF{c}").as_str())),
                    None => tc.push_attribute(("rgb", c.as_str())),
                }
                w.write_event(Event::Empty(tc)).unwrap();
            }
            if !sh.outline_pr.is_empty() {
                let mut op = BytesStart::new("outlinePr");
                for (k, v) in &sh.outline_pr {
                    op.push_attribute((k.as_str(), v.as_str()));
                }
                w.write_event(Event::Empty(op)).unwrap();
            }
            if osameru || !sh.page_setup_pr.is_empty() {
                let mut pp = BytesStart::new("pageSetUpPr");
                if osameru {
                    pp.push_attribute(("fitToPage", "1"));
                }
                for (k, v) in &sh.page_setup_pr {
                    pp.push_attribute((k.as_str(), v.as_str()));
                }
                w.write_event(Event::Empty(pp)).unwrap();
            }
            w.write_event(Event::End(BytesEnd::new("sheetPr"))).unwrap();
        }
        // 画面の見え方(schema では sheetPr の次)。右から左・固定枠・格子線・
        // 倍率がここに集まる。**rtl のときだけ書いていたので固定枠を置く場所が
        // なかった** — 常に書き、中身は持っているものだけを載せる
        {
            w.write_event(Event::Start(BytesStart::new("sheetViews"))).unwrap();
            let mut sv = BytesStart::new("sheetView");
            if sh.rtl {
                sv.push_attribute(("rightToLeft", "1"));
            }
            // 読んだときだけ返す(None は原文に無かった = Excel の既定)。
            // 既定を書き足さないので、触っていない帳票の差分が増えない
            let b10 = |v: bool| if v { "1" } else { "0" };
            if let Some(v) = sh.show_formulas {
                sv.push_attribute(("showFormulas", b10(v)));
            }
            if let Some(v) = sh.show_gridlines {
                sv.push_attribute(("showGridLines", b10(v)));
            }
            if let Some(z) = sh.zoom_scale {
                sv.push_attribute(("zoomScale", z.to_string().as_str()));
            }
            for (k, v) in &sh.view_extra {
                sv.push_attribute((k.as_str(), v.as_str()));
            }
            sv.push_attribute(("workbookViewId", "0"));
            // The panes and selections of the file stay while the frozen pane is as it was
            let kept_view: &[String] = if sh.view_children.0 == sh.freeze { &sh.view_children.1 } else { &[] };
            match sh.freeze {
                None if kept_view.is_empty() => w.write_event(Event::Empty(sv)).unwrap(),
                None => {
                    w.write_event(Event::Start(sv)).unwrap();
                    for k in kept_view {
                        w.get_mut().write_all(k.as_bytes()).unwrap();
                    }
                    w.write_event(Event::End(BytesEnd::new("sheetView"))).unwrap();
                }
                Some(f) => {
                    w.write_event(Event::Start(sv)).unwrap();
                    let mut p = BytesStart::new("pane");
                    // **xSplit が列、ySplit が行。** 0 の側は書かない
                    // (Excel は書かない。書くと「0列を固定」の余計な指定になる)
                    if f.frozen_columns > 0 {
                        p.push_attribute(("xSplit", f.frozen_columns.to_string().as_str()));
                    }
                    if f.frozen_rows > 0 {
                        p.push_attribute(("ySplit", f.frozen_rows.to_string().as_str()));
                    }
                    // 止めた枠のすぐ右下のセル = 繰る側の左上
                    let tl = Pos::new(f.frozen_rows, f.frozen_columns);
                    p.push_attribute(("topLeftCell", tl.a1().as_str()));
                    // 動く側の枠。行だけ止めれば下、列だけ止めれば右、両方なら右下
                    p.push_attribute((
                        "activePane",
                        match (f.frozen_rows > 0, f.frozen_columns > 0) {
                            (true, true) => "bottomRight",
                            (true, false) => "bottomLeft",
                            _ => "topRight",
                        },
                    ));
                    p.push_attribute(("state", "frozen"));
                    w.write_event(Event::Empty(p)).unwrap();
                    for k in kept_view {
                        w.get_mut().write_all(k.as_bytes()).unwrap();
                    }
                    w.write_event(Event::End(BytesEnd::new("sheetView"))).unwrap();
                }
            }
            w.write_event(Event::End(BytesEnd::new("sheetViews"))).unwrap();
        }
        // **行の既定の高さは必ず書き、`customHeight="1"` を付けます**(2026-09-08、
        // Excel と並べて見つけた)。付けないと Excel は defaultRowHeight を無視して
        // 標準の書体から高さを決め直すので(游ゴシック 12pt で 20pt)、高さを
        // 言っていない行がこちらの紙と合わない。
        // グループ化があるときは深さの最大も書く(Excel のアウトライン欄の
        // 1 2 3 ボタンがこれを見る)。cols より前が作法
        {
            let mut fp = BytesStart::new("sheetFormatPr");
            let dh = sh.default_row_height.unwrap_or(book::DEFAULT_ROW_PT);
            // The base of the default column width, as it was read; without
            // it a column that states no width comes back at 8 digits
            if let Some(bw) = sh.base_col_xlsx {
                fp.push_attribute(("baseColWidth", bw.to_string().as_str()));
            }
            fp.push_attribute(("defaultRowHeight", dh.to_string().as_str()));
            if !sh.default_row_auto {
                fp.push_attribute(("customHeight", "1"));
            }
            if let Some(m) = sh.row_outline.values().max() {
                fp.push_attribute(("outlineLevelRow", m.to_string().as_str()));
            }
            if let Some(m) = sh.col_outline.values().max() {
                fp.push_attribute(("outlineLevelCol", m.to_string().as_str()));
            }
            w.write_event(Event::Empty(fp)).unwrap();
        }
        // 列幅・列のグループ化。読んだものを返す(捨てると帳票の形が変わる)。
        // 同じ指定が並ぶ区間は1つの col にまとめる
        //
        // The widths are millimetres inside, turned back into Excel's digits
        // with the workbook's conversion; a column that kept its width writes
        // the number it was read with (`col_xlsx_to_write`)
        let basis = book.col_basis;
        // The style of a column is the number of the original file's `xf`
        // (the format the app holds for the column; a number of the file whose format the model
        // cannot hold, a plain one, stays while the column has no format of its own)
        let col_xf = |c: u32| -> Option<u32> {
            match sh.col_fmt.get(&c) {
                Some(f) => line_kept(sh.col_xf.get(&c), f)
                    .filter(|_| styles_kept)
                    .or_else(|| style_idx.get(f).map(|i| *i as u32))
                    .filter(|i| *i > 0),
                None if styles_kept => sh.col_xf.get(&c).copied().filter(|x| {
                    orig_fmts.as_ref().and_then(|v| v.get(*x as usize)).is_none_or(|f| f.is_plain())
                }),
                None => None,
            }
        };
        let default_xf = if styles_kept { sh.default_col_xf } else { None };
        if !sh.col_mm.is_empty()
            || sh.default_col_mm.is_some()
            || !sh.col_outline.is_empty()
            || !sh.col_hidden.is_empty()
            || !sh.col_collapsed.is_empty()
            || !sh.col_fmt.is_empty()
            || !sh.col_xf.is_empty() && styles_kept
            || default_xf.is_some()
        {
            w.write_event(Event::Start(BytesStart::new("cols"))).unwrap();
            let default_width = sh.default_col_xlsx_to_write(&basis);
            // 列ごとの指定(幅・深さ・畳み・書式)をひとつの走査にまとめる
            let mut marks: std::collections::BTreeSet<u32> =
                sh.col_mm.keys().copied().collect();
            marks.extend(sh.col_outline.keys().copied());
            marks.extend(sh.col_hidden.iter().copied());
            marks.extend(sh.col_collapsed.iter().copied());
            if styles_kept {
                marks.extend(sh.col_xf.keys().copied());
            }
            marks.extend(sh.col_fmt.keys().copied());
            type Spec = (Option<f32>, Option<u8>, bool, Option<u32>, bool);
            let spec = |c: u32| -> Spec {
                (
                    sh.col_xlsx_to_write(c, &basis),
                    sh.col_outline.get(&c).copied(),
                    sh.col_hidden.contains(&c),
                    col_xf(c),
                    sh.col_collapsed.contains(&c),
                )
            };
            let same = |a: &Spec, b: &Spec| {
                a.1 == b.1
                    && a.2 == b.2
                    && a.3 == b.3
                    && a.4 == b.4
                    && match (a.0, b.0) {
                        (Some(x), Some(y)) => (x - y).abs() < 1e-6,
                        (None, None) => true,
                        _ => false,
                    }
            };
            // The columns that nothing is said of get the default width and style. Ranges of
            // `col` must not overlap (18.3.1.13), so the default fills the gaps
            let has_default = default_width.is_some() || default_xf.is_some();
            let no_width = default_width.or_else(|| {
                Some(basis.mm_to_chars(basis.default_mm(sh.base_col_xlsx.unwrap_or(8.0))))
            });
            let mut put_col = |c0: u32, c1: u32, sp: &Spec, default: bool| {
                let mut e = BytesStart::new("col");
                e.push_attribute(("min", (c0 + 1).to_string().as_str()));
                e.push_attribute(("max", (c1 + 1).to_string().as_str()));
                if default {
                    if let Some(dw) = default_width {
                        e.push_attribute(("width", dw.to_string().as_str()));
                    }
                    if let Some(x) = default_xf {
                        e.push_attribute(("style", x.to_string().as_str()));
                    }
                } else {
                    // A column without a width of its own still gets one: Euro-Office
                    // writes the sheet's default width there (and a width of 0 hides
                    // a column that has none when it reads the file back)
                    if let Some(wd) = sp.0.or(no_width) {
                        e.push_attribute(("width", wd.to_string().as_str()));
                    }
                    if let Some(x) = sp.3 {
                        e.push_attribute(("style", x.to_string().as_str()));
                    }
                    if sp.0.is_some() {
                        e.push_attribute(("customWidth", "1"));
                    }
                    if let Some(l) = sp.1 {
                        e.push_attribute(("outlineLevel", l.to_string().as_str()));
                    }
                    if sp.2 {
                        e.push_attribute(("hidden", "1"));
                    }
                    // The summary column of a collapsed group (18.3.1.13 col@collapsed)
                    if sp.4 {
                        e.push_attribute(("collapsed", "1"));
                    }
                }
                w.write_event(Event::Empty(e)).unwrap();
            };
            let cols: Vec<u32> = marks.into_iter().collect();
            let mut i = 0;
            let mut next = 0u32;
            while i < cols.len() {
                let c0 = cols[i];
                let sp = spec(c0);
                let mut c1 = c0;
                while i + 1 < cols.len() && cols[i + 1] == c1 + 1 && same(&spec(cols[i + 1]), &sp)
                {
                    c1 = cols[i + 1];
                    i += 1;
                }
                if has_default && c0 > next {
                    put_col(next, c0 - 1, &sp, true);
                }
                put_col(c0, c1, &sp, false);
                next = c1 + 1;
                i += 1;
            }
            if has_default && next <= 16383 {
                put_col(next, 16383, &(None, None, false, None, false), true);
            }
            w.write_event(Event::End(BytesEnd::new("cols"))).unwrap();
        }
        w.write_event(Event::Start(BytesStart::new("sheetData"))).unwrap();

        let mut rows: std::collections::BTreeMap<u32, Vec<(&Pos, &Cell)>> = Default::default();
        for (p, c) in &sh.cells { rows.entry(p.row).or_default().push((p, c)); }
        // Rows with no cells still get a <row> when they are grouped, hidden
        // or have their own height (a form's empty spacer rows)
        for r in sh.row_outline.keys().chain(sh.row_collapsed.iter()).chain(sh.row_hidden.iter()).chain(sh.filter_hidden.iter()).chain(sh.row_height.keys()) {
            rows.entry(*r).or_default();
        }
        if styles_kept {
            for r in sh.row_xf.keys() {
                rows.entry(*r).or_default();
            }
        }
        for r in sh.row_fmt.keys() {
            rows.entry(*r).or_default();
        }
        for (r, cells) in rows {
            let mut row = BytesStart::new("row");
            row.push_attribute(("r", (r + 1).to_string().as_str()));
            if let Some(h) = sh.row_height.get(&r) {
                row.push_attribute(("ht", h.to_string().as_str()));
                // An automatic height read from the file stays automatic
                // while it is unchanged (Sheet::row_height_auto)
                if sh.row_height_auto.get(&r) != Some(h) {
                    row.push_attribute(("customHeight", "1"));
                }
            }
            if let Some(l) = sh.row_outline.get(&r) {
                row.push_attribute(("outlineLevel", l.to_string().as_str()));
            }
            if sh.row_hidden.contains(&r) || sh.filter_hidden.contains(&r) {
                row.push_attribute(("hidden", "1"));
            }
            // The summary row of a collapsed group (18.3.1.73 row@collapsed)
            if sh.row_collapsed.contains(&r) {
                row.push_attribute(("collapsed", "1"));
            }
            let row_style: Option<u32> = match sh.row_fmt.get(&r) {
                Some(f) => line_kept(sh.row_xf.get(&r), f)
                    .filter(|_| styles_kept)
                    .or_else(|| style_idx.get(f).map(|i| *i as u32))
                    .filter(|i| *i > 0),
                None if styles_kept => sh.row_xf.get(&r).copied().filter(|x| {
                    orig_fmts.as_ref().and_then(|v| v.get(*x as usize)).is_none_or(|f| f.is_plain())
                }),
                None => None,
            };
            if let Some(x) = row_style {
                row.push_attribute(("s", x.to_string().as_str()));
                row.push_attribute(("customFormat", "1"));
            }
            w.write_event(Event::Start(row)).unwrap();
            for (p, c) in cells {
                let mut ce = BytesStart::new("c");
                ce.push_attribute(("r", p.a1().as_str()));
                let mut show_ph = false;
                let (ty, text) = match &c.value {
                    Value::Text(t) => {
                        let ruby = sh.phonetics.get(p).filter(|r| !r.is_empty()).cloned();
                        let seg = ruby.as_ref().and_then(|_| sh.phonetic_seg.get(p)).cloned();
                        // The cell shows its reading (`ph`, ECMA-376 18.3.1.4)
                        if ruby.is_some() && sh.phonetic_show.contains(p) {
                            show_ph = true;
                        }
                        let look = sh.phonetic_look.get(p);
                        let rich = rich_out(book, sh, p, c, t);
                        if ruby.is_none() && look.is_none() && rich.is_none() {
                            if c.formula.is_some() {
                                // The text a formula gives (ST_CellType `str`, ECMA-376 18.18.11)
                                ("str", escape_controls(t))
                            } else {
                                ("s", idx_plain[t.as_str()].to_string())
                            }
                        } else {
                            let i = idx[&(t.clone(), ruby, seg, look_key(look), rich.as_ref().map(|r| format!("{r:?}")))];
                            ("s", i.to_string())
                        }
                    }
                    Value::Number(n) => ("", n.to_string()),
                    // A moment with a zone keeps its formula (ZONED, TO_ZONE),
                    // which is what brings the zone back. The value written is
                    // the clock time in that zone, the local time that
                    // ECMA-376 18.17.4.1 says serial date-times are
                    v @ Value::Zoned { .. } => ("", v.local_serial().to_string()),
                    Value::Bool(b) => ("b", (*b as u8).to_string()),
                    // **Excel に無いエラーの字は書かない。** エンジンの `#ERROR!`
                    // (式が読めない)を `<v>` に書くと、Excel は壊れたファイルと
                    // 見て開かない(2026-09-08、棚卸表で見つけた)。Excel の
                    // エラーの字だけ通し、他は #VALUE! にする
                    Value::Error(e) => ("e", excel_error(e).to_string()),
                    Value::Empty => ("", String::new()),
                };
                if !ty.is_empty() { ce.push_attribute(("t", ty)); }
                if show_ph { ce.push_attribute(("ph", "1")); }
                // 書式は styles.xml 側にあり、ここは索引だけ。
                // 触っていないセルは**原本の索引のまま**(書式の据え置き)
                if let Some(i) = kept_style(sh, p, &c.fmt) {
                    if i > 0 {
                        ce.push_attribute(("s", i.to_string().as_str()));
                    }
                } else if let Some(s) = style_idx.get(&c.fmt).filter(|i| **i > 0) {
                    ce.push_attribute(("s", s.to_string().as_str()));
                }
                // A dynamic array carries the cell metadata record 1 (`cm`), the XLDAPR mark in
                // xl/metadata.xml; without it Excel 365 treats the formula as a legacy one
                let dyn_ref = dynamic_ref(sh, p, c);
                if dyn_ref.is_some() {
                    ce.push_attribute(("cm", "1"));
                }
                w.write_event(Event::Start(ce)).unwrap();
                if let Some(f) = &c.formula {
                    let mut fe = BytesStart::new("f");
                    // 昔ながらの配列数式は t="array" と覆う範囲を添えて返す。
                    // **返さないと、開いて保存しただけで普通の式に落ちる**
                    if let Some((h, wd)) = sh.cse.get(p) {
                        let end = Pos::new(p.row + h - 1, p.col + wd - 1);
                        fe.push_attribute(("t", "array"));
                        // Excel writes a one-cell range as `M1`, not `M1:M1`
                        let r = if end == *p { p.a1() } else { format!("{}:{}", p.a1(), end.a1()) };
                        fe.push_attribute(("ref", r.as_str()));
                    }
                    if let Some(r) = &dyn_ref {
                        fe.push_attribute(("t", "array"));
                        fe.push_attribute(("ref", r.as_str()));
                    }
                    w.write_event(Event::Start(fe)).unwrap();
                    w.write_event(Event::Text(BytesText::new(&book::xlfn::add(f)))).unwrap();
                    w.write_event(Event::End(BytesEnd::new("f"))).unwrap();
                }
                // (an empty text is a value too, and without `v` the cell would have none)
                if !text.is_empty() || ty == "str" {
                    w.write_event(Event::Start(BytesStart::new("v"))).unwrap();
                    w.write_event(Event::Text(BytesText::new(&text))).unwrap();
                    w.write_event(Event::End(BytesEnd::new("v"))).unwrap();
                }
                w.write_event(Event::End(BytesEnd::new("c"))).unwrap();
            }
            w.write_event(Event::End(BytesEnd::new("row"))).unwrap();
        }
        w.write_event(Event::End(BytesEnd::new("sheetData"))).unwrap();
        // シートの保護(パスワード無し。効き目はアプリが守る)。
        // 作法どおり sheetData の直後・mergeCells の前
        if sh.protected {
            let mut pr = BytesStart::new("sheetProtection");
            pr.push_attribute(("sheet", "1"));
            pr.push_attribute(("scenarios", "1"));
            // **既定に頼らず全部書く。** 属性ごとに既定の向きが違うので、
            // 省くと読み手によって解釈が割れる
            let a = &sh.protect_allow;
            let d = |allow: bool| if allow { "0" } else { "1" };
            if let Some(key) = &sh.protect_key {
                for (n, v) in &key.xlsx {
                    pr.push_attribute((n.as_str(), v.as_str()));
                }
            }
            for (k, v) in [
                ("selectLockedCells", a.select_locked),
                ("selectUnlockedCells", a.select_unlocked),
                ("formatCells", a.format_cells),
                ("formatColumns", a.format_cols),
                ("formatRows", a.format_rows),
                ("insertColumns", a.insert_cols),
                ("insertRows", a.insert_rows),
                ("insertHyperlinks", a.insert_links),
                ("deleteColumns", a.delete_cols),
                ("deleteRows", a.delete_rows),
                ("sort", a.sort),
                ("autoFilter", a.autofilter),
                ("pivotTables", a.pivot),
                ("objects", a.objects),
            ] {
                pr.push_attribute((k, d(v)));
            }
            w.write_event(Event::Empty(pr)).unwrap();
        }
        // **範囲ごとの保護**(2026-08-30)。作法どおり sheetProtection の
        // 直後です。The password hash of a range is written as the file had it
        if !sh.protect_ranges.is_empty() {
            w.write_event(Event::Start(BytesStart::new("protectedRanges"))).unwrap();
            for (na, hani) in &sh.protect_ranges {
                let mut r = BytesStart::new("protectedRange");
                r.push_attribute(("sqref", hani.as_str()));
                r.push_attribute(("name", na.as_str()));
                // The password and owners the file gave the range stay as written (18.3.1.79)
                if let Some(k) = sh.protect_range_keys.get(na) {
                    for (a, v) in k {
                        r.push_attribute((a.as_str(), v.as_str()));
                    }
                }
                w.write_event(Event::Empty(r)).unwrap();
            }
            w.write_event(Event::End(BytesEnd::new("protectedRanges"))).unwrap();
        }
        // シナリオ。**作法どおり sheetProtection の後・mergeCells の前**。
        // `current` と `show` は「いま出しているのはどれか」で、こちらは
        // シナリオを当てても覚えないので 0 のままにします
        if !sh.scenarios.is_empty() {
            let mut sc = BytesStart::new("scenarios");
            sc.push_attribute(("current", "0"));
            sc.push_attribute(("show", "0"));
            w.write_event(Event::Start(sc)).unwrap();
            for s2 in &sh.scenarios {
                let mut e = BytesStart::new("scenario");
                e.push_attribute(("name", s2.name.as_str()));
                e.push_attribute(("locked", "0"));
                e.push_attribute(("count", s2.cells.len().to_string().as_str()));
                if !s2.comment.is_empty() {
                    e.push_attribute(("comment", s2.comment.as_str()));
                }
                w.write_event(Event::Start(e)).unwrap();
                for (p, v) in &s2.cells {
                    let mut c = BytesStart::new("inputCells");
                    c.push_attribute(("r", p.a1().as_str()));
                    c.push_attribute(("val", v.as_str()));
                    w.write_event(Event::Empty(c)).unwrap();
                }
                w.write_event(Event::End(BytesEnd::new("scenario"))).unwrap();
            }
            w.write_event(Event::End(BytesEnd::new("scenarios"))).unwrap();
        }
        // The sheet's AutoFilter, after the scenarios and before mergeCells (ECMA-376 18.3.1.99)
        if let Some(f) = &sh.filter {
            use std::io::Write;
            let xml = auto_filter_xml(f, &dxf_list, dxf_off, false);
            w.get_mut().write_all(xml.as_bytes()).unwrap();
            if let Some(st) = &f.sort {
                w.get_mut().write_all(sort_state_xml(st).as_bytes()).unwrap();
            }
        }
        // dataConsolidate (18.3.1.29) follows the filter and the sort state
        if let Some(d) = &sh.data_consolidate {
            w.get_mut().write_all(d.as_bytes()).unwrap();
        }
        // 結合を返す。読めたのに書かないと、開いて保存しただけで帳票が壊れる
        if !sh.merges.is_empty() {
            let mut mc = BytesStart::new("mergeCells");
            mc.push_attribute(("count", sh.merges.len().to_string().as_str()));
            w.write_event(Event::Start(mc)).unwrap();
            for (a, b) in &sh.merges {
                let mut m = BytesStart::new("mergeCell");
                m.push_attribute(("ref", format!("{}:{}", a.a1(), b.a1()).as_str()));
                w.write_event(Event::Empty(m)).unwrap();
            }
            w.write_event(Event::End(BytesEnd::new("mergeCells"))).unwrap();
        }
        w.write_event(Event::End(BytesEnd::new("worksheet"))).unwrap();
        let mut body = String::from_utf8(w.into_inner().into_inner()).unwrap();
        // The `ext` elements of the sheet's `extLst`
        let mut x14_ext = String::new();
        // phoneticPr (18.3.1.64) comes after mergeCells and before the conditional formats
        if let Some(p) = &sh.phonetic_pr {
            if let Some(pos) = body.rfind("</worksheet>") {
                body.insert_str(pos, p);
            }
        }
        // 条件付き書式(schema では mergeCells の後・hyperlinks の前)
        if !sh.cond.is_empty() || !sh.cond_raw.is_empty() || !sh.cond_x14_raw.is_empty() {
            let mut cf = String::new();
            // The `x14:cfRule`s of the data bars that have the Excel 2010 extension
            let mut x14_cf = String::new();
            for (n, r) in sh.cond.iter().enumerate() {
                let dxf = reuse_dxf(&r.look).unwrap_or_else(|| {
                    dxf_list.iter().position(|p| *p == r.look.dxf_part()).unwrap_or(0) + dxf_off
                });
                let (a, b) = r.range;
                let sq = if a == b {
                    a.a1()
                } else {
                    format!("{}:{}", a.a1(), b.a1())
                };
                use book::CondKind;
                let inner = match &r.kind {
                    CondKind::Cmp(op, v) => format!(
                        r#"<cfRule type="cellIs" dxfId="{dxf}" priority="{}" operator="{}"><formula>{v}</formula></cfRule>"#,
                        n + 1, op.as_xlsx()
                    ),
                    CondKind::Cell(op, f) => format!(
                        r#"<cfRule type="cellIs" dxfId="{dxf}" priority="{}" operator="{}"><formula>{}</formula></cfRule>"#,
                        n + 1,
                        op.as_xlsx(),
                        book::xlfn::add(f).replace('&', "&amp;").replace('<', "&lt;")
                    ),
                    CondKind::Between(lo, hi, out) => format!(
                        r#"<cfRule type="cellIs" dxfId="{dxf}" priority="{}" operator="{}"><formula>{lo}</formula><formula>{hi}</formula></cfRule>"#,
                        n + 1, if *out { "notBetween" } else { "between" }
                    ),
                    CondKind::Text(t) => format!(
                        r#"<cfRule type="containsText" dxfId="{dxf}" priority="{}" operator="containsText" text="{}"/>"#,
                        n + 1,
                        t.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
                    ),
                    CondKind::Dup(false) => format!(
                        r#"<cfRule type="duplicateValues" dxfId="{dxf}" priority="{}"/>"#,
                        n + 1
                    ),
                    CondKind::Dup(true) => format!(
                        r#"<cfRule type="uniqueValues" dxfId="{dxf}" priority="{}"/>"#,
                        n + 1
                    ),
                    CondKind::More(m) => {
                        use book::CondMore as M;
                        let ea = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;");
                        let top_left = a.a1();
                        // A text in a formula is in quotes, with the quotes in it doubled
                        let lit = |s: &str| ea(&format!("\"{}\"", s.replace('"', "\"\"")));
                        let pri = n + 1;
                        match m {
                            M::Begins(t) => format!(
                                r#"<cfRule type="beginsWith" dxfId="{dxf}" priority="{pri}" operator="beginsWith" text="{}"><formula>LEFT({top_left},LEN({}))={}</formula></cfRule>"#,
                                ea(t), lit(t), lit(t)
                            ),
                            M::Ends(t) => format!(
                                r#"<cfRule type="endsWith" dxfId="{dxf}" priority="{pri}" operator="endsWith" text="{}"><formula>RIGHT({top_left},LEN({}))={}</formula></cfRule>"#,
                                ea(t), lit(t), lit(t)
                            ),
                            M::NotContains(t) => format!(
                                r#"<cfRule type="notContainsText" dxfId="{dxf}" priority="{pri}" operator="notContains" text="{}"><formula>ISERROR(SEARCH({},{top_left}))</formula></cfRule>"#,
                                ea(t), lit(t)
                            ),
                            M::Blanks(true) => format!(
                                r#"<cfRule type="containsBlanks" dxfId="{dxf}" priority="{pri}"><formula>LEN(TRIM({top_left}))=0</formula></cfRule>"#
                            ),
                            M::Blanks(false) => format!(
                                r#"<cfRule type="notContainsBlanks" dxfId="{dxf}" priority="{pri}"><formula>LEN(TRIM({top_left}))&gt;0</formula></cfRule>"#
                            ),
                            M::Errors(true) => format!(
                                r#"<cfRule type="containsErrors" dxfId="{dxf}" priority="{pri}"><formula>ISERROR({top_left})</formula></cfRule>"#
                            ),
                            M::Errors(false) => format!(
                                r#"<cfRule type="notContainsErrors" dxfId="{dxf}" priority="{pri}"><formula>NOT(ISERROR({top_left}))</formula></cfRule>"#
                            ),
                            M::Period(p) => format!(
                                r#"<cfRule type="timePeriod" dxfId="{dxf}" priority="{pri}" timePeriod="{}"><formula>{}</formula></cfRule>"#,
                                p.as_xlsx(),
                                ea(&p.formula(&top_left))
                            ),
                            M::TopPercent(k, bottom) => format!(
                                r#"<cfRule type="top10" dxfId="{dxf}" priority="{pri}" percent="1"{} rank="{k}"/>"#,
                                if *bottom { r#" bottom="1""# } else { "" }
                            ),
                            M::AvgEx { below, equal, std } => format!(
                                r#"<cfRule type="aboveAverage" dxfId="{dxf}" priority="{pri}"{}{}{}/>"#,
                                if *below { r#" aboveAverage="0""# } else { "" },
                                if *equal { r#" equalAverage="1""# } else { "" },
                                if *std > 0 { format!(r#" stdDev="{std}""#) } else { String::new() }
                            ),
                        }
                    }
                    CondKind::Top(k, bottom) => format!(
                        r#"<cfRule type="top10" dxfId="{dxf}" priority="{}" rank="{k}"{}/>"#,
                        n + 1,
                        if *bottom { r#" bottom="1""# } else { "" }
                    ),
                    CondKind::Avg(below) => format!(
                        r#"<cfRule type="aboveAverage" dxfId="{dxf}" priority="{}"{}/>"#,
                        n + 1,
                        if *below { r#" aboveAverage="0""# } else { "" }
                    ),
                    // バー/スケール/アイコンは dxf を使わない(色は中身に持つ)
                    CondKind::Bar(_) | CondKind::Scale(..) | CondKind::Graded(..) | CondKind::Icons(_) => {
                        let (base, vos) = match &r.kind {
                            CondKind::Graded(b, v) => ((**b).clone(), v.clone()),
                            k => (k.clone(), k.default_vos()),
                        };
                        let vo: String = vos
                            .iter()
                            .map(|v| match v.kind {
                                book::CondVoKind::Min | book::CondVoKind::Max => format!(r#"<cfvo type="{}"/>"#, v.kind.as_xlsx()),
                                _ => format!(
                                    r#"<cfvo type="{}" val="{}"{}/>"#,
                                    v.kind.as_xlsx(),
                                    v.val.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;"),
                                    if v.gte { "" } else { r#" gte="0""# }
                                ),
                            })
                            .collect();
                        // A colour that was a theme colour in the file is one again
                        let col = |c: &str| -> String {
                            match sh.theme_colors.get(c).and_then(|t| t.strip_prefix("theme:")).and_then(|t| t.split_once(':')) {
                                Some((i, "")) => format!(r#"<color theme="{i}"/>"#),
                                Some((i, tint)) => format!(r#"<color theme="{i}" tint="{tint}"/>"#),
                                None => format!(r#"<color rgb="FF{c}"/>"#),
                            }
                        };
                        match base {
                            CondKind::Scale(lo, mid, hi) => {
                                let cols = match mid {
                                    Some(m) => format!("{}{}{}", col(&lo), col(&m), col(&hi)),
                                    None => format!("{}{}", col(&lo), col(&hi)),
                                };
                                format!(r#"<cfRule type="colorScale" priority="{}"><colorScale>{vo}{cols}</colorScale></cfRule>"#, n + 1)
                            }
                            CondKind::Bar(color) => {
                                let o = &r.look.opts;
                                let mut at = String::new();
                                if let Some(v) = o.min_len {
                                    at.push_str(&format!(r#" minLength="{v}""#));
                                }
                                if let Some(v) = o.max_len {
                                    at.push_str(&format!(r#" maxLength="{v}""#));
                                }
                                if o.hide_value {
                                    at.push_str(r#" showValue="0""#);
                                }
                                // The Excel 2010 extension, named by a GUID (MS-XLSX x14:dataBar)
                                let ext = match &o.bar {
                                    Some(b) => {
                                        let id = format!("{{00000000-0000-4000-8000-{:012X}}}", n + 1);
                                        x14_cf.push_str(&x14_data_bar(&id, &sq, o, b, &vos));
                                        format!(r#"<extLst><ext uri="{{B025F937-C7B1-47D3-B67F-A62EFF666E3E}}" xmlns:x14="{X14_NS}"><x14:id>{id}</x14:id></ext></extLst>"#)
                                    }
                                    None => String::new(),
                                };
                                format!(
                                    r#"<cfRule type="dataBar" priority="{}"><dataBar{at}>{vo}{}</dataBar>{ext}</cfRule>"#,
                                    n + 1,
                                    col(&color)
                                )
                            }
                            CondKind::Icons(name) => {
                                let o = &r.look.opts;
                                let mut at = String::new();
                                if o.hide_value {
                                    at.push_str(r#" showValue="0""#);
                                }
                                if o.not_percent {
                                    at.push_str(r#" percent="0""#);
                                }
                                if o.reverse {
                                    at.push_str(r#" reverse="1""#);
                                }
                                format!(
                                    r#"<cfRule type="iconSet" priority="{}"><iconSet iconSet="{name}"{at}>{vo}</iconSet></cfRule>"#,
                                    n + 1
                                )
                            }
                            _ => String::new(),
                        }
                    }
                    // 数式で指定。**持っている原文をそのまま返す** —
                    // 画面で解くときにずらした式は、間違っても書かない
                    CondKind::Formula(f) => format!(
                        r#"<cfRule type="expression" dxfId="{dxf}" priority="{}"><formula>{}</formula></cfRule>"#,
                        n + 1,
                        book::xlfn::add(f).replace('&', "&amp;").replace('<', "&lt;")
                    ),
                };
                // `stopIfTrue` is an attribute of the rule (18.3.1.10). The Excel 2010 extension
                // that is kept as it was read is named by its GUID, inside the rule
                let mut inner = inner;
                if r.look.opts.stop {
                    inner = inner.replacen("<cfRule ", r#"<cfRule stopIfTrue="1" "#, 1);
                }
                if let (Some(id), false) = (&r.look.opts.x14_id, inner.contains("<extLst>")) {
                    let ext = format!(r#"<extLst><ext uri="{{B025F937-C7B1-47D3-B67F-A62EFF666E3E}}" xmlns:x14="{X14_NS}"><x14:id>{id}</x14:id></ext></extLst>"#);
                    inner = match inner.strip_suffix("</cfRule>") {
                        Some(h) => format!("{h}{ext}</cfRule>"),
                        None => match inner.strip_suffix("/>") {
                            Some(h) => format!("{h}>{ext}</cfRule>"),
                            None => inner,
                        },
                    };
                }
                cf.push_str(&format!(
                    r#"<conditionalFormatting sqref="{sq}">{inner}</conditionalFormatting>"#
                ));
            }
            // The rules the model does not hold, as the file wrote them. Their priorities
            // follow the ones above (a number is not used twice)
            for (k, raw) in sh.cond_raw.iter().enumerate() {
                let mut t = raw.clone();
                if let Some(a) = t.find(" priority=\"") {
                    if let Some(z) = t[a + 11..].find('"') {
                        t.replace_range(a + 11..a + 11 + z, &(sh.cond.len() + k + 1).to_string());
                    }
                }
                cf.push_str(&t);
            }
            // The extensions kept as written: one named by a rule goes while that rule is there
            for (link, raw) in &sh.cond_x14_raw {
                let on = match link {
                    Some(id) => sh.cond.iter().any(|c| c.look.opts.x14_id.as_deref() == Some(id.as_str())),
                    None => true,
                };
                if on {
                    x14_cf.push_str(raw);
                }
            }
            if let Some(pos) = body.rfind("</worksheet>") {
                body.insert_str(pos, &cf);
            }
            if !x14_cf.is_empty() {
                x14_ext = format!(
                    r#"<ext uri="{{78C0D931-6437-407d-A8EE-F0AAD7539E65}}" xmlns:x14="{X14_NS}" xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main"><x14:conditionalFormattings>{x14_cf}</x14:conditionalFormattings></ext>"#
                );
            }
        }
        // データの入力規則(schema では conditionalFormatting の後・hyperlinks の前)
        if !sh.validations.is_empty() {
            // 属性は " も守る(文言が入るため)。本文は & と < だけ
            let ea = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;");
            let et = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;");
            let mut dv = format!(r#"<dataValidations count="{}""#, sh.validations.len());
            for (k, v) in &sh.dv_window {
                dv.push_str(&format!(r#" {k}="{v}""#));
            }
            dv.push('>');
            for v in &sh.validations {
                let (a, b) = v.range;
                let sq = if a == b { a.a1() } else { format!("{}:{}", a.a1(), b.a1()) };
                let mut attrs = String::new();
                if !v.kind.is_empty() {
                    attrs.push_str(&format!(r#" type="{}""#, ea(&v.kind)));
                }
                if !v.op.is_empty() {
                    attrs.push_str(&format!(r#" operator="{}""#, ea(&v.op)));
                }
                if let Some((style, t, m)) = &v.error_msg {
                    attrs.push_str(&format!(
                        r#" errorStyle="{}" errorTitle="{}" error="{}""#,
                        ea(style), ea(t), ea(m)
                    ));
                }
                if let Some((t, m)) = &v.input_msg {
                    attrs.push_str(&format!(
                        r#" promptTitle="{}" prompt="{}""#,
                        ea(t), ea(m)
                    ));
                }
                if v.hide_arrow {
                    attrs.push_str(r#" showDropDown="1""#);
                }
                let extra = sh.dv_extra.get(&v.range);
                let ex = |k: &str| extra.and_then(|x| x.iter().find(|(a, _)| a == k)).map(|(_, b)| b.as_str());
                if let Some(x) = ex("imeMode") {
                    attrs.push_str(&format!(r#" imeMode="{x}""#));
                }
                // Rules made here show both messages; a rule read keeps what the file said
                let (show_in, show_err) = if extra.is_some() {
                    (ex("showInputMessage").unwrap_or("0"), ex("showErrorMessage").unwrap_or("0"))
                } else {
                    ("1", "1")
                };
                let mut fs = String::new();
                if !v.formula.is_empty() {
                    fs.push_str(&format!("<formula1>{}</formula1>", et(&book::xlfn::add(&v.formula))));
                }
                if !v.formula2.is_empty() {
                    fs.push_str(&format!("<formula2>{}</formula2>", et(&book::xlfn::add(&v.formula2))));
                }
                dv.push_str(&format!(
                    r#"<dataValidation{attrs} allowBlank="{}" showInputMessage="{show_in}" showErrorMessage="{show_err}" sqref="{sq}">{fs}</dataValidation>"#,
                    if v.allow_blank { "1" } else { "0" },
                ));
            }
            dv.push_str("</dataValidations>");
            if let Some(pos) = body.rfind("</worksheet>") {
                body.insert_str(pos, &dv);
            }
        }
        // ハイパーリンク(schema では mergeCells の後・印刷まわりの前)
        if !sh.links.is_empty() {
            let mut hl = String::from("<hyperlinks>");
            for (n, (p, url)) in sh.links.iter().enumerate() {
                // The attributes keep their order: ref, r:id, location, tooltip, display
                let mut tip = sh.link_tips.get(p).filter(|t| !t.is_empty())
                    .map(|t| format!(r#" tooltip="{}""#, esc(t))).unwrap_or_default();
                if let Some(d) = sh.link_display.get(p).filter(|d| !d.is_empty()) {
                    tip.push_str(&format!(r#" display="{}""#, esc(d)));
                }
                if let Some(loc) = url.strip_prefix('#') {
                    hl.push_str(&format!(
                        r#"<hyperlink ref="{}" location="{}"{tip}/>"#, p.a1(), esc(loc)));
                } else {
                    hl.push_str(&format!(
                        r#"<hyperlink ref="{}" r:id="rIdHL{}"{tip}/>"#, p.a1(), n + 1));
                }
            }
            hl.push_str("</hyperlinks>");
            if let Some(pos) = body.rfind("</worksheet>") {
                body.insert_str(pos, &hl);
            }
        }
        // 印刷まわり(原本の原文にモデルの向き・用紙・余白を織り込む)と
        // 図形の参照を、schema の位置(hyperlinks の後)へ
        {
            let orig = sheet_extras.get(i).map(|s| s.as_str()).unwrap_or("");
            let extra = print_extra_xml(orig, sh);
            if !extra.is_empty() {
                if let Some(pos) = body.rfind("</worksheet>") {
                    body.insert_str(pos, &extra);
                }
            }
        }
        // このアプリで挿した画像。原本に drawing が無ければ新しい部品への参照を足す
        // (原本に有るときは、その部品の中へアンカーを継ぎ足す — 部品は1シート1つの決まり)
        if has_own_objects(sh)
            && !body.contains("<drawing ")
        {
            if let Some(pos) = body.rfind("</worksheet>") {
                body.insert_str(pos, r#"<drawing r:id="rIdDRW"/>"#);
            }
        }
        // 表オブジェクトへの参照(schema では最後の方)
        if !sh.tables.is_empty() {
            let base: usize = book.sheets[..i].iter().map(|s| s.tables.len()).sum();
            let mut tp = format!(r#"<tableParts count="{}">"#, sh.tables.len());
            for k in 0..sh.tables.len() {
                tp.push_str(&format!(r#"<tablePart r:id="rIdTBL{}"/>"#, base + k + 1));
            }
            tp.push_str("</tableParts>");
            if let Some(pos) = body.rfind("</worksheet>") {
                body.insert_str(pos, &tp);
            }
        }
        // The legacy drawing and what sits on it (ECMA-376 18.3.1.1 `worksheet`: after `drawing`,
        // before `tableParts` and `extLst`): the VML of the comments, or the original's; the
        // header and footer pictures; embedded objects; form controls
        {
            let plan = &legacy_plan[i];
            let mut block = String::new();
            if !sh.comments.is_empty() {
                block.push_str(r#"<legacyDrawing r:id="rIdVML"/>"#);
            }
            for (kind, raw) in &plan.elements {
                match kind.as_str() {
                    "legacyDrawing" => {
                        if sh.comments.is_empty() && plan.legacy.is_some() {
                            block.push_str(raw);
                        }
                    }
                    "legacyDrawingHF" => {
                        if plan.hf.is_some() {
                            block.push_str(raw);
                        }
                    }
                    _ => block.push_str(raw),
                }
            }
            if !block.is_empty() {
                let pos = body.find("<tableParts").or_else(|| body.rfind("</worksheet>"));
                if let Some(pos) = pos {
                    body.insert_str(pos, &block);
                }
            }
        }
        // The extension list is the last element of a worksheet
        for e in &sh.ext_raw {
            x14_ext.push_str(e);
        }
        if !x14_ext.is_empty() {
            if let Some(pos) = body.rfind("</worksheet>") {
                body.insert_str(pos, &format!("<extLst>{x14_ext}</extLst>"));
            }
        }
        put(&format!("xl/worksheets/sheet{}.xml", i + 1),
            &format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n{body}"))?;

        // このシートの rels。原本のもの(図形など)は残し、
        // リンク・コメントのぶんはこちらが作り直す
        let orig = orig_sheet_rels.get(i).cloned().flatten();
        if !sh.links.is_empty() || !sh.comments.is_empty() || orig.is_some()
            || has_own_objects(sh)
            || !sh.tables.is_empty()
            || !pivot_out.sheet_rels[i].is_empty()
        {
            let mut inner = pivot_out.sheet_rels[i].clone();
            if let Some(o) = &orig {
                for (id, ty, target, ext) in parse_rels(o) {
                    if ty.ends_with("/hyperlink")
                        || ty.ends_with("/comments")
                        || ty.ends_with("/vmlDrawing")
                        || ty.ends_with("/table")
                        || ty.ends_with("/pivotTable")
                        // The thread parts are written again below, so the
                        // original's relationship to one would be a second
                        // one with the same Id, or to a part that is gone
                        || ty.ends_with("/threadedComment")
                    {
                        continue;
                    }
                    inner.push_str(&format!(
                        r#"<Relationship Id="{}" Type="{}" Target="{}"{}/>"#,
                        esc(&id), esc(&ty), esc(&target),
                        if ext { r#" TargetMode="External""# } else { "" }
                    ));
                }
            }
            for (n, (_, url)) in sh.links.iter().enumerate() {
                if url.starts_with('#') {
                    continue; // 帳面の中の場所は location 属性だけで足りる
                }
                inner.push_str(&format!(
                    r#"<Relationship Id="rIdHL{}" Type="{RNS}/hyperlink" Target="{}" TargetMode="External"/>"#,
                    n + 1, esc(url)
                ));
            }
            let had_drawing = orig.as_deref().is_some_and(|o| o.contains("/drawing\""));
            if has_own_objects(sh) && !had_drawing {
                inner.push_str(&format!(
                    r#"<Relationship Id="rIdDRW" Type="{RNS}/drawing" Target="../drawings/drawingC{}.xml"/>"#,
                    drawing_no[i]
                ));
            }
            {
                let base: usize = book.sheets[..i].iter().map(|s| s.tables.len()).sum();
                for k in 0..sh.tables.len() {
                    let n = base + k + 1;
                    inner.push_str(&format!(
                        r#"<Relationship Id="rIdTBL{n}" Type="{RNS}/table" Target="../tables/table{n}.xml"/>"#
                    ));
                }
            }
            // The original's legacy drawing (form controls, objects) and header and footer
            // pictures, under the ids the sheet's elements name
            if sh.comments.is_empty() {
                if let Some((rid, _)) = &legacy_plan[i].legacy {
                    inner.push_str(&format!(
                        r#"<Relationship Id="{}" Type="{RNS}/vmlDrawing" Target="../drawings/vmlDrawing{}.vml"/>"#,
                        esc(rid), i + 1
                    ));
                }
            }
            if let Some((rid, _)) = &legacy_plan[i].hf {
                inner.push_str(&format!(
                    r#"<Relationship Id="{}" Type="{RNS}/vmlDrawing" Target="../drawings/vmlDrawingHF{}.vml"/>"#,
                    esc(rid), i + 1
                ));
            }
            if !sh.comments.is_empty() {
                inner.push_str(&format!(
                    r#"<Relationship Id="rIdCM" Type="{RNS}/comments" Target="../comments{}.xml"/>"#,
                    i + 1
                ));
                inner.push_str(&format!(
                    r#"<Relationship Id="rIdVML" Type="{RNS}/vmlDrawing" Target="../drawings/vmlDrawing{}.vml"/>"#,
                    i + 1
                ));
                // スレッドの本体への道。**この関係が無いと Excel は
                // 古い写しだけを見る** = 返信も解決も無かったことになる
                inner.push_str(&format!(
                    r#"<Relationship Id="rIdTC" Type="http://schemas.microsoft.com/office/2017/10/relationships/threadedComment" Target="../threadedComments/threadedComment{}.xml"/>"#,
                    i + 1
                ));
            }
            put(&format!("xl/worksheets/_rels/sheet{}.xml.rels", i + 1), &format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{inner}</Relationships>"))?;
        }
        if legacy_plan[i].rest_only {
            if let Some((_, b)) = &legacy_plan[i].legacy {
                let rest = vml_without_notes(&String::from_utf8_lossy(b));
                let idmap = rest.idmap.join(",");
                put(&format!("xl/drawings/vmlDrawing{}.vml", i + 1), &format!(
                    r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:x="urn:schemas-microsoft-com:office:excel"><o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="{idmap}"/></o:shapelayout>{}{}</xml>"#,
                    rest.shapetypes, rest.shapes))?;
            }
        }
        // 表オブジェクトの部品
        {
            let base: usize = book.sheets[..i].iter().map(|s| s.tables.len()).sum();
            for (k, t) in sh.tables.iter().enumerate() {
                let n = base + k + 1;
                let r = if t.a == t.b {
                    t.a.a1()
                } else {
                    format!("{}:{}", t.a.a1(), t.b.a1())
                };
                // 列の名前は見出し行から。空なら「列N」(Excel は空名を嫌う)
                let mut cols = String::new();
                let keep = sh.table_keep.get(&t.name);
                for (ci, c) in (t.a.col..=t.b.col).enumerate() {
                    let nm = if t.header {
                        sh.get(Pos::new(t.a.row, c))
                            .map(|x| x.value.display())
                            .filter(|v| !v.is_empty())
                            .unwrap_or_else(|| format!("列{}", ci + 1))
                    } else {
                        // No header cells: the names the file gave, which formulas refer to
                        t.col_names
                            .get(ci)
                            .filter(|v| !v.is_empty())
                            .cloned()
                            .unwrap_or_else(|| format!("列{}", ci + 1))
                    };
                    // What the total row holds for the column: its cell while the row is on,
                    // what was kept while it is off (18.5.1.3)
                    let total_text: Option<String> = if t.totals {
                        sh.get(Pos::new(t.b.row, c)).and_then(|x| match &x.formula {
                            Some(f) => Some(format!("={}", f.trim_start_matches('='))),
                            None => Some(x.value.display()).filter(|v| !v.is_empty()),
                        })
                    } else {
                        t.total_keep.get(ci).cloned().flatten()
                    };
                    let (mut tattr, mut tbody) = total_column_xml(total_text.as_deref());
                    // What the file said of the column and the model does not read: found by
                    // name, so that a column that was renamed or moved does not take another's
                    let written = nm.replace('\r', "_x000d_").replace('\n', "_x000a_").replace('\t', "_x0009_");
                    if let Some((_, extra, kids)) = keep.and_then(|k| k.cols.iter().find(|c| c.0 == nm || c.0 == written)) {
                        for (a, v) in extra {
                            tattr.push_str(&format!(" {a}=\"{v}\""));
                        }
                        // The children of a column are in order: formula, total formula, xml mapping
                        tbody = format!("{kids}{tbody}");
                    }
                    // A line break, tab or carriage return in a header is written as Excel does
                    // (`_x000a_`); a raw one in an attribute is read as a space and no longer
                    // matches the header cell, and Excel refuses the file
                    let nm = nm.replace('\r', "_x000d_").replace('\n', "_x000a_").replace('\t', "_x0009_");
                    if tbody.is_empty() {
                        cols.push_str(&format!(r#"<tableColumn id="{}" name="{}"{tattr}/>"#, ci + 1, esc(&nm)));
                    } else {
                        cols.push_str(&format!(r#"<tableColumn id="{}" name="{}"{tattr}>{tbody}</tableColumn>"#, ci + 1, esc(&nm)));
                    }
                }
                let b01 = |v: bool| if v { "1" } else { "0" };
                // The table's own attributes and parts that the model does not read
                let (tab_attrs, sort_state, ext) = match keep {
                    Some(k) => (
                        k.attrs.iter().map(|(a, v)| format!(" {a}=\"{v}\"")).collect::<String>(),
                        k.sort_state.clone(),
                        k.ext.clone(),
                    ),
                    None => Default::default(),
                };
                let xml = format!(
                    concat!(
                        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
                        r#"<table xmlns="{ns}" id="{n}" name="{nm}" displayName="{nm}" ref="{r}""#,
                        r#" headerRowCount="{hdr}" totalsRowCount="{tot}"{tab_attrs}>"#,
                        r#"{af}{sort_state}<tableColumns count="{cnt}">{cols}</tableColumns>"#,
                        r#"<tableStyleInfo{sty} showFirstColumn="{fc}""#,
                        r#" showLastColumn="{lc}" showRowStripes="{rs}" showColumnStripes="{cs}"/>"#,
                        r#"{ext}</table>"#
                    ),
                    ns = NS,
                    n = n,
                    nm = esc(&t.name),
                    r = r,
                    hdr = if t.header { 1 } else { 0 },
                    tot = if t.totals { 1 } else { 0 },
                    // A table without a header row has no filter buttons, so no autoFilter
                    // either (18.5.1.2: the filter lies on the header row)
                    af = if t.filter && t.header {
                        let af = match sh.table_filters.get(&t.name) {
                            Some(f) => auto_filter_xml(f, &dxf_list, dxf_off, keep.is_none_or(|k| k.sort_state.is_empty())),
                            None => format!(r#"<autoFilter ref="{r}"/>"#),
                        };
                        // The buttons a column hides come right after the opening tag
                        match keep.map(|k| k.filter_buttons.as_str()).filter(|b| !b.is_empty()) {
                            Some(b) => match af.strip_suffix("/>") {
                                Some(h) => format!("{h}>{b}</autoFilter>"),
                                None => match af.find('>') {
                                    Some(i) => format!("{}{b}{}", &af[..=i], &af[i + 1..]),
                                    None => af,
                                },
                            },
                            None => af,
                        }
                    } else {
                        String::new()
                    },
                    cnt = (t.b.col - t.a.col + 1),
                    cols = cols,
                    tab_attrs = tab_attrs,
                    sort_state = sort_state,
                    ext = ext,
                    // **原本の様式を据え置く。** ここを決め打ちにしていたので、
                    // `TableStyleLight9` の帳票を開いて保存すると青くなっていた
                    // No name for a table the file gave none (an empty name)
                    sty = match t.style.as_deref() {
                        Some("") => String::new(),
                        s => format!(r#" name="{}""#, esc(s.unwrap_or("TableStyleMedium2"))),
                    },
                    fc = b01(t.first_col),
                    lc = b01(t.last_col),
                    rs = b01(t.banded_rows),
                    cs = b01(t.banded_cols),
                );
                put(&format!("xl/tables/table{n}.xml"), &xml)?;
            }
        }
        // コメントの本体と、Excel がコメントに使う最小の VML 図形
        if !sh.comments.is_empty() {
            let persons = &book_persons;
            // Every comment is the head of a thread: its legacy copy is by the author
            // `tc={id}` and carries `xr:uid` with the id of the thread's first entry, which is
            // how Excel and Euro-Office find the threaded comment that belongs to the copy.
            // Without them a reader shows the flat text, with no replies, state or times.
            // The ids are those of the threaded part below (`guid(i * 1000 + n)`, n counting
            // entries in the order of the cells).
            let mut head_id: std::collections::BTreeMap<Pos, String> = Default::default();
            {
                let mut n = 0usize;
                for (p, th) in &sh.comments {
                    if !th.entries.is_empty() {
                        head_id.insert(*p, guid(i * 1000 + n + 1));
                    }
                    n += th.entries.len();
                }
            }
            let mut authors: Vec<String> = Vec::new();
            let mut cl = String::new();
            for (p, th) in &sh.comments {
                let (aid, uid) = match head_id.get(p) {
                    Some(id) => {
                        authors.push(format!("tc={id}"));
                        (authors.len() - 1, format!(r#" xr:uid="{id}""#))
                    }
                    None => {
                        let who = th.entries.first().map(|e| e.who.clone()).unwrap_or_default();
                        let k = authors.iter().position(|a| *a == who).unwrap_or_else(|| {
                            authors.push(who);
                            authors.len() - 1
                        });
                        (k, String::new())
                    }
                };
                // **写しには筋を一続きにして書く。** 頭だけ書くと、古い
                // 読み手には返信が無かったことになる
                let flat = th.flatten();
                match sh.comment_keep.get(p).filter(|(_, was)| *was == flat) {
                    // The text as the file wrote it, with the fonts of its runs
                    Some((text, _)) => cl.push_str(&format!(
                        r#"<comment ref="{}" authorId="{aid}"{uid}><text>{text}</text></comment>"#,
                        p.a1()
                    )),
                    None => cl.push_str(&format!(
                        r#"<comment ref="{}" authorId="{aid}"{uid}><text><r><t xml:space="preserve">{}</t></r></text></comment>"#,
                        p.a1(),
                        esc_xstring(&flat)
                    )),
                }
            }
            if authors.is_empty() {
                authors.push(String::new());
            }
            let al: String =
                authors.iter().map(|a| format!("<author>{}</author>", esc(a))).collect();
            put(&format!("xl/comments{}.xml", i + 1), &format!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<comments xmlns="{NS}" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:xr="http://schemas.microsoft.com/office/spreadsheetml/2014/revision" mc:Ignorable="xr"><authors>{al}</authors><commentList>{cl}</commentList></comments>"#))?;
            let mut shapes = String::new();
            // The shapes of the original drawing that are not comment boxes (form controls)
            // stay in the drawing, with their shape types and id blocks
            let rest = legacy_plan[i]
                .legacy
                .as_ref()
                .map(|(_, b)| vml_without_notes(&String::from_utf8_lossy(b)))
                .unwrap_or(VmlRest { idmap: Vec::new(), shapetypes: String::new(), shapes: String::new() });
            // Ids of the boxes kept from the file stay; new ones count on from the highest
            let mut next_id = 1025u32;
            let rest_ids = rest.shapes.match_indices("id=\"_x0000_s").filter_map(|(k, _)| {
                let t = &rest.shapes[k + 12..];
                t[..t.find('"').unwrap_or(0)].parse::<u32>().ok()
            });
            for n in rest_ids {
                // Only the ids of the first block (1024 to 2047) can meet those of the boxes
                if (1025..2048).contains(&n) {
                    next_id = next_id.max(n + 1);
                }
            }
            for sp in sh.comment_vml.values() {
                if let Some(i) = sp.find("id=\"_x0000_s") {
                    let t = &sp[i + 12..];
                    if let Ok(n) = t[..t.find('"').unwrap_or(0)].parse::<u32>() {
                        next_id = next_id.max(n + 1);
                    }
                }
            }
            for (n, (p, th)) in sh.comments.iter().enumerate() {
                if let (Some(sp), Some((_, was))) = (sh.comment_vml.get(p), sh.comment_keep.get(p)) {
                    if *was == th.flatten() {
                        shapes.push_str(&comment_box_follows(sp, *p));
                        continue;
                    }
                }
                let n = n + (next_id - 1025) as usize;
                shapes.push_str(&format!(
                    r##"<v:shape id="_x0000_s{}" type="#_x0000_t202" style="position:absolute;margin-left:80pt;margin-top:2pt;width:120pt;height:60pt;z-index:{};visibility:hidden" fillcolor="#ffffe1" o:insetmode="auto"><v:fill color2="#ffffe1"/><x:ClientData ObjectType="Note"><x:MoveWithCells/><x:SizeWithCells/><x:AutoFill>False</x:AutoFill><x:Row>{}</x:Row><x:Column>{}</x:Column></x:ClientData></v:shape>"##,
                    1025 + n, n + 1, p.row, p.col
                ));
            }
            let mut idmap = vec!["1".to_string()];
            for d in &rest.idmap {
                if !idmap.contains(d) {
                    idmap.push(d.clone());
                }
            }
            let idmap = idmap.join(",");
            put(&format!("xl/drawings/vmlDrawing{}.vml", i + 1), &format!(
                r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:x="urn:schemas-microsoft-com:office:excel"><o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="{idmap}"/></o:shapelayout><v:shapetype id="_x0000_t202" coordsize="21600,21600" o:spt="202" path="m,l,21600r21600,l21600,xe"><v:stroke joinstyle="miter"/><v:path gradientshapeok="t" o:connecttype="rect"/></v:shapetype>{}{shapes}{}</xml>"#,
                rest.shapetypes, rest.shapes))?;
            // **スレッドの本体。** 近代の Excel はこちらを見るので、
            // 古い写しと**同じ回で必ず一緒に書く** — 片方だけ書き換えると、
            // 直したつもりの文が Excel に映らない(2026-08-13 に実測した穴)
            let mut tc = String::new();
            let mut n = 0usize;
            for (p, th) in &sh.comments {
                let mut parent: Option<String> = None;
                let done = if th.done { r#" done="1""# } else { r#" done="0""# };
                for e in &th.entries {
                    n += 1;
                    let id = guid(i * 1000 + n);
                    let pid = match &parent {
                        Some(x) => format!(r#" parentId="{x}""#),
                        None => String::new(),
                    };
                    let person = match persons.iter().position(|a| *a == e.who) {
                        Some(k) => guid(900_000 + k),
                        None => guid(900_000),
                    };
                    // 日付は綴りのまま返す。無ければ書かない(嘘の日付を作らない)
                    let dt = if e.when.is_empty() {
                        String::new()
                    } else {
                        format!(r#" dT="{}""#, esc(&e.when))
                    };
                    tc.push_str(&format!(
                        r#"<threadedComment ref="{}"{dt} personId="{person}" id="{id}"{pid}{}><text>{}</text></threadedComment>"#,
                        p.a1(),
                        if parent.is_none() { done } else { "" },
                        esc(&e.text)
                    ));
                    if parent.is_none() {
                        parent = Some(id);
                    }
                }
            }
            put(&format!("xl/threadedComments/threadedComment{}.xml", i + 1), &format!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<ThreadedComments xmlns="{TCNS}">{tc}</ThreadedComments>"#))?;
        }
    }
    add_parts(&mut zip, pending, o)?;
    zip.finish().map_err(|e| e.to_string())?;
    Ok(())
}

/// A workbook theme part, `xl/theme/theme<number>.xml` (not a chart's
/// `themeOverride<number>.xml`)
fn is_book_theme(name: &str) -> bool {
    name.strip_prefix("xl/theme/theme")
        .and_then(|r| r.strip_suffix(".xml"))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// **A sheet's columns and rows, measured for placing drawings** (pixels at
/// 96 dpi, as `SheetShape::dx_px` and the paper count them).
pub(super) struct Cells<'a> {
    pub sh: &'a book::Sheet,
    pub basis: &'a book::ColBasis,
}

impl Cells<'_> {
    fn col_px(&self, c: u32) -> f32 {
        self.sh.col_haba_mm(c, self.basis) * 96.0 / 25.4
    }

    fn row_px(&self, r: u32) -> f32 {
        // As the paper measures a row: its height, the sheet's default, 7mm
        self.sh.row_height.get(&r).copied().or(self.sh.default_row_height)
            .map(|pt| pt * 96.0 / 72.0)
            .unwrap_or(7.0 * 96.0 / 25.4)
    }

    /// **The cell that holds a point, and the offset within it.**
    ///
    /// ECMA-376 Part 1, 20.5.2.11 and 20.5.2.27: `xdr:colOff` and
    /// `xdr:rowOff` are offsets within the cell. The model keeps a drawing
    /// as a cell and an offset that may run past it (the shapes a chart is
    /// drawn with all hang from one cell); written that way, Excel kept each
    /// offset inside its cell and piled the chart up there (2026-10-12)
    pub fn within(&self, mut at: book::Pos, mut dx: f32, mut dy: f32) -> (book::Pos, f32, f32) {
        while dx < 0.0 && at.col > 0 {
            at.col -= 1;
            dx += self.col_px(at.col);
        }
        while dy < 0.0 && at.row > 0 {
            at.row -= 1;
            dy += self.row_px(at.row);
        }
        while at.col < 16_383 {
            let w = self.col_px(at.col);
            if dx < w - 0.001 {
                break;
            }
            dx -= w;
            at.col += 1;
        }
        while at.row < 1_048_575 {
            let h = self.row_px(at.row);
            if dy < h - 0.001 {
                break;
            }
            dy -= h;
            at.row += 1;
        }
        (at, dx.max(0.0), dy.max(0.0))
    }

    /// A cell and an offset as pixels from the sheet's top left
    pub fn abs(&self, at: book::Pos, dx: f32, dy: f32) -> (f32, f32) {
        let x: f32 = (0..at.col).map(|c| self.col_px(c)).sum();
        let y: f32 = (0..at.row).map(|r| self.row_px(r)).sum();
        (x + dx, y + dy)
    }
}

/// 挿した図形1枚のアンカー(oneCellAnchor の xdr:sp)。Excel でも図形として開ける。
/// The `a:pPr` of a paragraph: its alignment and bullet, or the shape's. A bullet is a buChar, a
/// number a buAutoNum (arabic digits and a period)
pub(super) fn shape_ppr_xml(sp: &book::SheetShape, p: &book::ShapePara) -> String {
    let (al, bu) = sp.para_look(p);
    let algn = match al {
        book::HAlign::Center => r#" algn="ctr""#,
        book::HAlign::Right => r#" algn="r""#,
        book::HAlign::Justify => r#" algn="just""#,
        _ => "",
    };
    let bullet = match bu {
        Some(true) => r#"<a:buFont typeface="+mj-lt"/><a:buAutoNum type="arabicPeriod"/>"#,
        Some(false) => r#"<a:buFont typeface="Arial"/><a:buChar char="・"/>"#,
        None => "",
    };
    if algn.is_empty() && bullet.is_empty() {
        String::new()
    } else {
        format!("<a:pPr{algn}>{bullet}</a:pPr>")
    }
}

/// The properties of a run (21.1.2.3.9): the size in hundredths of a point (11 pt when nothing
/// says), bold, italic, underline, strikethrough, the baseline in thousandths (Office's own 30000
/// and -25000), then the colour, which comes before the typeface (a:latin and a:ea, 21.1.2.3.7 /
/// 21.1.2.3.3)
fn shape_rpr_xml(tag: &str, l: &book::RunLook) -> String {
    shape_rpr_lang(tag, l, "ja-JP")
}

fn shape_rpr_lang(tag: &str, l: &book::RunLook, lang: &str) -> String {
    let sz = format!(r#" sz="{}""#, (l.size_pt * 100.0).round().max(100.0) as u32);
    let flags = format!(
        "{}{}{}{}{}",
        if l.bold { r#" b="1""# } else { "" },
        if l.italic { r#" i="1""# } else { "" },
        if l.underline { r#" u="sng""# } else { "" },
        if l.strike { r#" strike="sngStrike""# } else { "" },
        if l.sup { r#" baseline="30000""# } else if l.sub { r#" baseline="-25000""# } else { "" },
    );
    let fill = match l.color.as_deref() {
        Some(c) => format!(r#"<a:solidFill><a:srgbClr val="{}"/></a:solidFill>"#, esc(c)),
        None => String::new(),
    };
    let face = match l.font.as_deref() {
        Some(f) => format!(r#"<a:latin typeface="{f}"/><a:ea typeface="{f}"/>"#, f = esc(f)),
        None => String::new(),
    };
    let kids = format!("{fill}{face}");
    if kids.is_empty() {
        format!("<a:{tag} lang=\"{lang}\"{sz}{flags}/>")
    } else {
        format!("<a:{tag} lang=\"{lang}\"{sz}{flags}>{kids}</a:{tag}>")
    }
}

/// One paragraph of a shape's text as `a:p`. `ppr` and `end` replace the generated paragraph
/// properties and end properties (the bytes a file already had)
pub(super) fn shape_para_xml(sp: &book::SheetShape, p: &book::ShapePara, ppr: Option<&str>, end: Option<&str>) -> String {
    let tf = &sp.text_fmt;
    let ppr = ppr.map(str::to_string).unwrap_or_else(|| shape_ppr_xml(sp, p));
    if p.runs.iter().all(|r| r.text.is_empty()) {
        let whole = book::RunLook::of(tf, &book::RichRun::default());
        let end = end.map(str::to_string).unwrap_or_else(|| shape_rpr_xml("endParaRPr", &whole));
        format!("<a:p>{ppr}{end}</a:p>")
    } else {
        let chars = para_chars(sp, p);
        let runs = gen_pieces(&chars, 0..chars.len(), &[]);
        format!("<a:p>{ppr}{runs}{}</a:p>", end.unwrap_or(""))
    }
}

/// A character of a paragraph with the look it is shown in and the field it belongs to
type PChar = (char, book::RunLook, Option<String>);

fn para_chars(sp: &book::SheetShape, p: &book::ShapePara) -> Vec<PChar> {
    let mut v = Vec::new();
    let mut off = 0usize;
    for r in &p.runs {
        let l = book::RunLook::of(&sp.text_fmt, r);
        for c in r.text.chars() {
            let f = p.fields.iter().find(|f| off >= f.at && off < f.at + f.len).map(|f| f.xml.clone());
            v.push((c, l.clone(), f));
            off += c.len_utf8();
        }
    }
    v
}

/// A run of the file next to a place that is written again: its look, its `a:rPr` as the file
/// wrote it and its language
struct Neighbour {
    look: book::RunLook,
    rpr: Option<String>,
    lang: Option<String>,
}

/// The runs, fields and breaks for `chars[range]`. A piece whose look is a neighbour's takes that
/// run's `a:rPr` as it was; any other takes the language of the nearest neighbour.
fn gen_pieces(chars: &[PChar], range: std::ops::Range<usize>, near: &[Neighbour]) -> String {
    let lang = near.iter().find_map(|n| n.lang.as_deref()).unwrap_or("ja-JP").to_string();
    let rpr_for = |tag: &str, l: &book::RunLook| -> String {
        if let Some(n) = near.iter().find(|n| n.look == *l && n.rpr.is_some()) {
            let raw = n.rpr.clone().unwrap();
            if tag == "rPr" {
                return raw;
            }
        }
        shape_rpr_lang(tag, l, &lang)
    };
    let mut out = String::new();
    let mut i = range.start;
    while i < range.end {
        let (c, l, f) = &chars[i];
        if let Some(xml) = f {
            let mut j = i;
            while j < range.end && chars[j].2.as_ref() == Some(xml) {
                j += 1;
            }
            out.push_str(xml);
            i = j;
        } else if *c == book::LINE_BREAK {
            out.push_str(&format!("<a:br>{}</a:br>", rpr_for("rPr", l)));
            i += 1;
        } else {
            let mut j = i;
            let mut t = String::new();
            while j < range.end && chars[j].2.is_none() && chars[j].0 != book::LINE_BREAK && chars[j].1 == *l {
                t.push(chars[j].0);
                j += 1;
            }
            out.push_str(&format!("<a:r>{}<a:t>{}</a:t></a:r>", rpr_for("rPr", l), esc(&t)));
            i = j;
        }
    }
    out
}

pub(super) fn shape_anchor_xml(sp: &book::SheetShape, id: u32) -> String {
    shape_xml(sp, id, None)
}

/// 図形1つ。`naka_off` を渡すと**束の子**(`xdr:sp` だけ)を返します
pub(super) fn shape_xml(sp: &book::SheetShape, id: u32, naka_off: Option<(i64, i64)>) -> String {
    let (cx, cy) = ((sp.width_px * 9525.0) as i64, (sp.height_px * 9525.0) as i64);
    // 不透明度は srgbClr の子 a:alpha(10万分率)。1.0 なら書かない
    let alpha = if sp.alpha < 0.999 {
        format!(
            "<a:alpha val=\"{}\"/>",
            (sp.alpha.clamp(0.0, 1.0) * 100_000.0) as i64
        )
    } else {
        String::new()
    };
    let fill = match &sp.fill {
        Some(c) => format!("<a:solidFill><a:srgbClr val=\"{c}\">{alpha}</a:srgbClr></a:solidFill>"),
        None => "<a:noFill/>".to_string(),
    };
    // The preset dash follows the fill inside a:ln (CT_LineProperties order)
    let dash = match sp.dash.as_deref() {
        Some(d) => format!("<a:prstDash val=\"{d}\"/>"),
        None => String::new(),
    };
    let line = match &sp.line {
        Some(c) => format!(
            "<a:ln w=\"{w}\"><a:solidFill><a:srgbClr val=\"{c}\">{alpha}</a:srgbClr></a:solidFill>{dash}{ends}</a:ln>",
            ends = book::ends::to_xml(&sp.ends),
            w = (sp.line_w.max(0.1) * 12700.0) as i64
        ),
        None => String::new(),
    };
    // 影(右下への落ち影)。色は固定の灰 — 画面の描き方と揃える
    let effect = if sp.shadow {
        concat!(
            "<a:effectLst><a:outerShdw blurRad=\"50800\" dist=\"50800\" ",
            "dir=\"2700000\" algn=\"tl\" rotWithShape=\"0\">",
            "<a:srgbClr val=\"9E9E9E\"><a:alpha val=\"35000\"/></a:srgbClr>",
            "</a:outerShdw></a:effectLst>"
        )
    } else {
        ""
    };
    // 回転(6万分の1度)と反転は xfrm の属性
    let mut xfrm_attrs = String::new();
    let rot = sp.rot.rem_euclid(360.0);
    if rot != 0.0 {
        xfrm_attrs.push_str(&format!(" rot=\"{}\"", (rot * 60000.0) as i64));
    }
    if sp.flip_h {
        xfrm_attrs.push_str(" flipH=\"1\"");
    }
    if sp.flip_v {
        xfrm_attrs.push_str(" flipV=\"1\"");
    }
    // 形: 折れ線(spark)は custGeom、他は prstGeom。
    // 縦棒・勝ち負けも custGeom(棒ごとに4点の閉じた小道 — Excel でも棒に見える)
    let bars = matches!(sp.kind.as_str(), "spark-col" | "spark-wl");
    // 点で形を作るもの。**自由な形(path)もここ** — prstGeom には
    // "path" という名前が無いので、prst に流すと Excel が読めない
    let poly = matches!(sp.kind.as_str(), "spark" | "ink" | "marker" | "path");
    let geom = if bars && !sp.points.is_empty() {
        let n = sp.points.len().max(1) as f32;
        let bw = (10000.0 / n * 0.7).max(120.0);
        let base = (sp.base * 10000.0) as i64;
        let mut path = String::new();
        for pp in &sp.points {
            let (cx_, ty) = (pp.at.0, pp.at.1);
            let (l, r) = (
                ((cx_ * 10000.0) - bw / 2.0) as i64,
                ((cx_ * 10000.0) + bw / 2.0) as i64,
            );
            let t = (ty * 10000.0) as i64;
            path.push_str(&format!(
                concat!(
                    "<a:moveTo><a:pt x=\"{l}\" y=\"{t}\"/></a:moveTo>",
                    "<a:lnTo><a:pt x=\"{r}\" y=\"{t}\"/></a:lnTo>",
                    "<a:lnTo><a:pt x=\"{r}\" y=\"{b}\"/></a:lnTo>",
                    "<a:lnTo><a:pt x=\"{l}\" y=\"{b}\"/></a:lnTo>",
                    "<a:close/>"
                ),
                l = l, r = r, t = t, b = base
            ));
        }
        format!(
            concat!(
                "<a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/>",
                "<a:rect l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>",
                "<a:pathLst><a:path w=\"10000\" h=\"10000\">{}</a:path></a:pathLst>",
                "</a:custGeom>"
            ),
            path
        )
    } else if poly && !sp.points.is_empty() {
        let mut path = String::new();
        // 0..1 を 10000 の目盛りへ
        // (a free form on a finer grid, which also tells it from ink and sparklines when read)
        let size = if sp.kind == "path" { 100_000.0 } else { 10_000.0 };
        let g = |p: (f32, f32)| ((p.0 * size) as i64, (p.1 * size) as i64);
        for (i, pp) in sp.points.iter().enumerate() {
            let (px_, py_) = g(pp.at);
            // **輪郭の切れ目でも moveTo**(穴のある形は輪郭が2本以上)
            if i == 0 || pp.start {
                if pp.start {
                    path.push_str("<a:close/>");
                }
                path.push_str(&format!(
                    "<a:moveTo><a:pt x=\"{px_}\" y=\"{py_}\"/></a:moveTo>"
                ));
                continue;
            }
            let prev = &sp.points[i - 1];
            match (prev.c_out, pp.c_in) {
                (None, None) => path.push_str(&format!(
                    "<a:lnTo><a:pt x=\"{px_}\" y=\"{py_}\"/></a:lnTo>"
                )),
                (co, ci) => {
                    // **曲線は制御点2つ+着地点の3つ組**(xlsx の cubicBezTo)。
                    // 片方しか無ければ、その端の点自身を控えに使う
                    let (c1x, c1y) = g(co.unwrap_or(prev.at));
                    let (c2x, c2y) = g(ci.unwrap_or(pp.at));
                    path.push_str(&format!(
                        "<a:cubicBezTo><a:pt x=\"{c1x}\" y=\"{c1y}\"/><a:pt x=\"{c2x}\" y=\"{c2y}\"/><a:pt x=\"{px_}\" y=\"{py_}\"/></a:cubicBezTo>"
                    ));
                }
            }
        }
        format!(
            concat!(
                "<a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/>",
                "<a:rect l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>",
                "<a:pathLst><a:path w=\"{size}\" h=\"{size}\"{}>{}</a:path></a:pathLst>",
                "</a:custGeom>"
            ),
            // (a free form with a fill is filled: ECMA-376 20.1.9.15 `fill`)
            if sp.kind == "path" && sp.fill.is_some() { "" } else { " fill=\"none\"" },
            path,
            size = size as i64,
        )
    } else {
        let adj: String = sp.adj.iter().map(|(n, v)| format!(r#"<a:gd name="{}" fmla="val {}"/>"#, esc(n), v.round() as i64)).collect();
        format!("<a:prstGeom prst=\"{}\"><a:avLst>{adj}</a:avLst></a:prstGeom>", sp.kind)
    };
    // 中の文字(テキストボックス)。組み方は sp.text_fmt から。
    // **既定のときは属性を書かない** — 書かないことが既定を表す(xlsx の作法)
    let txt = match &sp.text {
        Some(_) => {
            let tf = &sp.text_fmt;
            let anchor = match tf.anchor {
                book::TextAnchor::Top => "",
                book::TextAnchor::Middle => r#" anchor="ctr""#,
                book::TextAnchor::Bottom => r#" anchor="b""#,
            };
            let vert = match (tf.upright, tf.vertical) {
                (true, _) => r#" vert="eaVert""#,
                (_, true) => r#" vert="vert""#,
                _ => "",
            };
            // One a:p for each paragraph (ECMA-376 21.1.2.2.6)
            let paras: String = sp.paras_or_plain().iter().map(|p| shape_para_xml(sp, p, None, None)).collect();
            // The box's inset when it is not DrawingML's default (ECMA-376
            // 21.1.2.1.1: 91440 EMU left and right, 45720 top and bottom).
            // Read into `TextFmt::ins_mm` but never written until 2026-10-13,
            // so saving set every box back to the default
            let ins = if tf.ins_mm != book::TextFmt::default().ins_mm {
                let emu = |mm: f32| (mm / 25.4 * 914400.0).round() as i64;
                let (l, r, t, b) = tf.ins_mm;
                format!(r#" lIns="{}" tIns="{}" rIns="{}" bIns="{}""#, emu(l), emu(t), emu(r), emu(b))
            } else {
                String::new()
            };
            format!(
                "<xdr:txBody><a:bodyPr wrap=\"square\"{ins}{anchor}{vert}/><a:lstStyle/>{paras}</xdr:txBody>"
            )
        }
        None => String::new(),
    };
    // 折れ線ものは name に自作の札を残す — 開き直しで組み直せる。
    // **印は3つ目の欄**(無ければ空。古い札とも読み合える)
    let name = if matches!(sp.kind.as_str(), "spark-col" | "spark-wl") {
        format!("jo:{}:{:.4}:{}", sp.kind, sp.base, sp.spark_marks.tag())
    } else if sp.kind == "spark" && sp.spark_marks != book::SparkMarks::default() {
        format!("jo:spark:0:{}", sp.spark_marks.tag())
    } else if let Some(n) = sp.name.as_deref().filter(|n| !n.starts_with("jo:")) {
        // The name the file gave it (a template's `写真`), kept on saving
        esc(n)
    } else {
        format!("図形 {id}")
    };
    let xfrm = xfrm_attrs;
    // **中身(`xdr:sp`)は束の子としても使います。** `off` は束の中での
    // 位置(EMU)で、束ねていないときは 0,0 です
    let (off_x, off_y) = naka_off.unwrap_or((0, 0));
    let sp_xml = format!(
        concat!(
            "<xdr:sp macro=\"\" textlink=\"\">",
            "<xdr:nvSpPr><xdr:cNvPr id=\"{id}\" name=\"{name}\"/><xdr:cNvSpPr/></xdr:nvSpPr>",
            "<xdr:spPr><a:xfrm{xfrm}><a:off x=\"{ox}\" y=\"{oy}\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>",
            "{geom}{fill}{line}{effect}</xdr:spPr>{txt}",
            "</xdr:sp>"
        ),
        id = id,
        name = name,
        xfrm = xfrm,
        ox = off_x,
        oy = off_y,
        cx = cx,
        cy = cy,
        geom = geom,
        fill = fill,
        line = line,
        effect = effect,
        txt = txt,
    );
    if naka_off.is_some() {
        return sp_xml;
    }
    let (cx, cy) = if book::SheetShape::lies(sp.rot) { (cy, cx) } else { (cx, cy) };
    // A shape held by two cells stretches with them: xdr:twoCellAnchor,
    // from, to, the shape, clientData (ECMA-376 CT_TwoCellAnchor). Written
    // as one cell and a size, it kept the size it had before the rows
    // around it changed
    if let Some((to, tdx, tdy)) = sp.to {
        return format!(
            concat!(
                "<xdr:twoCellAnchor>",
                "<xdr:from><xdr:col>{col}</xdr:col><xdr:colOff>{dx}</xdr:colOff>",
                "<xdr:row>{row}</xdr:row><xdr:rowOff>{dy}</xdr:rowOff></xdr:from>",
                "<xdr:to><xdr:col>{tcol}</xdr:col><xdr:colOff>{tdx}</xdr:colOff>",
                "<xdr:row>{trow}</xdr:row><xdr:rowOff>{tdy}</xdr:rowOff></xdr:to>",
                "{sp_xml}",
                "<xdr:clientData/></xdr:twoCellAnchor>"
            ),
            sp_xml = sp_xml,
            col = sp.at.col,
            row = sp.at.row,
            dx = (sp.dx_px * 9525.0).round() as i64,
            dy = (sp.dy_px * 9525.0).round() as i64,
            tcol = to.col,
            trow = to.row,
            tdx = (tdx * 9525.0).round() as i64,
            tdy = (tdy * 9525.0).round() as i64,
        );
    }
    format!(
        concat!(
            "<xdr:oneCellAnchor>",
            "<xdr:from><xdr:col>{col}</xdr:col><xdr:colOff>{dx}</xdr:colOff>",
            "<xdr:row>{row}</xdr:row><xdr:rowOff>{dy}</xdr:rowOff></xdr:from>",
            "<xdr:ext cx=\"{cx}\" cy=\"{cy}\"/>",
            "{sp_xml}",
            "<xdr:clientData/></xdr:oneCellAnchor>"
        ),
        sp_xml = sp_xml,
        col = sp.at.col,
        row = sp.at.row,
        dx = (sp.dx_px * 9525.0).round() as i64,
        dy = (sp.dy_px * 9525.0).round() as i64,
        cx = cx,
        cy = cy,
    )
}

/// **束ねた図形を1つの `xdr:grpSp` にする。**
///
/// 2026-08-29 発注者「グループ化」。Excel でも束として開け、まとめて
/// 動かせます(名前で覚える細工ではなく、本物の group です)。
///
/// 子の座標は**束の中の EMU** です。`chOff`/`chExt` を `off`/`ext` と
/// 同じにしてあるので、子は束の左上からの位置をそのまま書けます。
fn group_anchor_xml(sps: &[&book::SheetShape], id: u32, cells: &Cells) -> String {
    // The group's box in pixels from the sheet's top left, with the sheet's
    // own column widths and row heights; it is anchored at the cell that
    // holds its top left corner (an offset stays within its cell)
    let px = |sp: &book::SheetShape| -> (f32, f32) { cells.abs(sp.at, sp.dx_px, sp.dy_px) };
    let atama = sps
        .iter()
        .min_by(|a, b| {
            let (ax, ay) = px(a);
            let (bx, by) = px(b);
            (ay, ax).partial_cmp(&(by, bx)).unwrap_or(std::cmp::Ordering::Equal)
        })
        .copied()
        .expect("束が空");
    let (bx, by) = px(atama);
    let mut w = 0.0f32;
    let mut h = 0.0f32;
    for sp in sps {
        let (x, y) = px(sp);
        w = w.max(x - bx + sp.width_px);
        h = h.max(y - by + sp.height_px);
    }
    let (cx, cy) = ((w * 9525.0) as i64, (h * 9525.0) as i64);
    let mut ko = String::new();
    for (n, sp) in sps.iter().enumerate() {
        let (x, y) = px(sp);
        ko.push_str(&shape_xml(
            sp,
            id + n as u32 + 1,
            Some((((x - bx) * 9525.0) as i64, ((y - by) * 9525.0) as i64)),
        ));
    }
    let (at, adx, ady) = cells.within(book::Pos { row: 0, col: 0 }, bx, by);
    format!(
        concat!(
            "<xdr:oneCellAnchor>",
            "<xdr:from><xdr:col>{col}</xdr:col><xdr:colOff>{dx}</xdr:colOff>",
            "<xdr:row>{row}</xdr:row><xdr:rowOff>{dy}</xdr:rowOff></xdr:from>",
            "<xdr:ext cx=\"{cx}\" cy=\"{cy}\"/>",
            "<xdr:grpSp>",
            "<xdr:nvGrpSpPr><xdr:cNvPr id=\"{id}\" name=\"jogrp{g}\"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr>",
            "<xdr:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/>",
            "<a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm></xdr:grpSpPr>",
            "{ko}",
            "</xdr:grpSp><xdr:clientData/></xdr:oneCellAnchor>"
        ),
        col = at.col,
        row = at.row,
        dx = (adx * 9525.0).round() as i64,
        dy = (ady * 9525.0).round() as i64,
        cx = cx,
        cy = cy,
        id = id,
        g = atama.group,
        ko = ko,
    )
}

/// 挿した画像1枚のアンカー(oneCellAnchor)。大きさは px → EMU(9525 EMU = 1px)。
pub(super) fn image_anchor_xml(im: &book::SheetImage, rid: &str, svg_rid: Option<&str>, id: u32) -> String {
    // An SVG is named by the extension of the blip (MS-ODRAWXML 2.3.3); the blip itself names the raster
    let blip = match svg_rid {
        Some(svg) => format!(
            concat!(
                "<a:blip r:embed=\"{}\"><a:extLst><a:ext uri=\"{{96DAC541-7B7A-43D3-8B79-37D633B846F1}}\">",
                "<asvg:svgBlip xmlns:asvg=\"http://schemas.microsoft.com/office/drawing/2016/SVG/main\" r:embed=\"{}\"/>",
                "</a:ext></a:extLst></a:blip>"
            ),
            rid, svg
        ),
        None => format!("<a:blip r:embed=\"{rid}\"/>"),
    };
    let (cx, cy) = ((im.width_px * 9525.0) as i64, (im.height_px * 9525.0) as i64);
    format!(
        concat!(
            "<xdr:oneCellAnchor>",
            "<xdr:from><xdr:col>{col}</xdr:col><xdr:colOff>{cox}</xdr:colOff>",
            "<xdr:row>{row}</xdr:row><xdr:rowOff>{roy}</xdr:rowOff></xdr:from>",
            "<xdr:ext cx=\"{cx}\" cy=\"{cy}\"/>",
            "<xdr:pic><xdr:nvPicPr><xdr:cNvPr id=\"{id}\" name=\"画像 {id}\"/><xdr:cNvPicPr/></xdr:nvPicPr>",
            "<xdr:blipFill>{blip}<a:stretch><a:fillRect/></a:stretch></xdr:blipFill>",
            "<xdr:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm>",
            "<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></xdr:spPr></xdr:pic>",
            "<xdr:clientData/></xdr:oneCellAnchor>"
        ),
        col = im.at.col,
        row = im.at.row,
        cox = (im.dx_px * 9525.0).round() as i64,
        roy = (im.dy_px * 9525.0).round() as i64,
        cx = cx,
        cy = cy,
        id = id,
        blip = blip
    )
}

/// **Writes the new place of the pictures read from the file.** `imgs` are the sheet's read
/// pictures: one made before the last save has `z == u32::MAX` and is the next of the last
/// picture anchors of the drawing (the anchors a save appends, in the order of the model);
/// the others are the anchor `z` of the drawing, counted as the reader counts them. An anchor
/// whose picture still has the place and size it was read with stays byte for byte as it was.
/// None when no anchor changes.
fn read_picture_patches(xml: &str, imgs: &[book::SheetImage], cells: &Cells, readable: &dyn Fn(&str) -> bool) -> Vec<(usize, usize, String)> {
    let theme: Vec<String> = book::theme::OFFICE.iter().map(|s| s.to_string()).collect();
    let (entries, spans) = super::read::parse_drawing_anchors_spans(xml, &theme);
    let is_pic = |e: usize| matches!(entries[e].5, super::read::DrawKind::Image(_));
    let pics: Vec<usize> = (0..entries.len()).filter(|&e| is_pic(e)).collect();
    let later = imgs.iter().filter(|im| im.z == u32::MAX).count();
    let mut tail = pics[pics.len().saturating_sub(later)..].iter();
    let mut patches: Vec<(usize, usize, String)> = Vec::new();
    // A picture of the file that is gone from the model was deleted in the app: its anchor goes.
    // One the reader could not read (no part behind it) is not in the model either, and stays
    for e in 0..entries.len() {
        let super::read::DrawKind::Image(embed) = &entries[e].5 else { continue };
        let (a, b) = spans[e];
        if b > xml.len() || a >= b || spans.iter().filter(|s| **s == (a, b)).count() != 1 {
            continue;
        }
        if !imgs.iter().any(|im| im.z as usize == e) && imgs.iter().all(|im| im.z != u32::MAX) && readable(embed) {
            patches.push((a, b, String::new()));
        }
    }
    for im in imgs {
        let e = if im.z == u32::MAX {
            match tail.next() {
                Some(e) => *e,
                None => continue,
            }
        } else if (im.z as usize) < entries.len() && is_pic(im.z as usize) {
            im.z as usize
        } else {
            continue;
        };
        let (at, ox, oy, cx, cy, _) = &entries[e];
        let (ox, oy) = (*ox as f32 / 9525.0, *oy as f32 / 9525.0);
        let (ow, oh) = (*cx as f32 / 9525.0, *cy as f32 / 9525.0);
        let moved = im.at != *at || (im.dx_px - ox).abs() > 0.5 || (im.dy_px - oy).abs() > 0.5;
        let axes = ((im.width_px - ow).abs() > 0.5, (im.height_px - oh).abs() > 0.5);
        let sized = axes.0 || axes.1;
        if !moved && !sized {
            continue;
        }
        let (a, b) = spans[e];
        if b > xml.len() || a >= b || spans.iter().filter(|s| **s == (a, b)).count() != 1 {
            continue; // a group of drawings shares one anchor: not rewritten
        }
        if let Some(t) = rewrite_picture_anchor(&xml[a..b], im, (*at, ox, oy), axes, cells) {
            patches.push((a, b, t));
        }
    }
    patches
}

/// The start and end of every `a:p` inside the `txBody` of an anchor (as byte positions of the
/// anchor text), and where the body's last paragraph ends; None when there is no body
fn tx_paragraphs(t: &str) -> Option<Vec<(usize, usize)>> {
    let body = t.find("txBody>").map(|i| i + 7)?;
    let body_end = t[body..].find("txBody>").map(|i| body + i)?;
    let mut out = Vec::new();
    let mut at = body;
    while let Some(i) = t[at..body_end].find('<').map(|i| at + i) {
        let name_end = t[i + 1..body_end].find([' ', '>', '/']).map(|k| i + 1 + k)?;
        let name = &t[i + 1..name_end];
        let local = name.rsplit(':').next().unwrap_or(name);
        if local == "p" {
            let tag_end = t[name_end..body_end].find('>').map(|k| name_end + k)?;
            if t[..tag_end].ends_with('/') {
                out.push((i, tag_end + 1));
                at = tag_end + 1;
            } else {
                let close = format!("</{name}>");
                let e = t[tag_end..body_end].find(&close).map(|k| tag_end + k + close.len())?;
                out.push((i, e));
                at = e;
            }
        } else {
            at = name_end;
        }
    }
    Some(out)
}

/// The `a:pPr` (or `a:endParaRPr`) element of a paragraph as the file wrote it
fn para_part<'a>(p: &'a str, tag: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(i) = p[from..].find('<').map(|i| from + i) {
        let name_end = p[i + 1..].find([' ', '>', '/']).map(|k| i + 1 + k)?;
        let name = &p[i + 1..name_end];
        if name.rsplit(':').next() == Some(tag) {
            let tag_end = p[name_end..].find('>').map(|k| name_end + k)?;
            if p[..tag_end].ends_with('/') {
                return Some(&p[i..tag_end + 1]);
            }
            let close = format!("</{name}>");
            let e = p[tag_end..].find(&close).map(|k| tag_end + k + close.len())?;
            return Some(&p[i..e]);
        }
        from = name_end;
    }
    None
}

/// The direct children of an `a:p` as (local name, start, end) in the paragraph text
fn para_children(p: &str) -> Option<Vec<(String, usize, usize)>> {
    let open_end = p.find('>')? + 1;
    let close = p.rfind("</")?;
    if p[..open_end].ends_with("/>") {
        return Some(Vec::new());
    }
    let mut out = Vec::new();
    let mut at = open_end;
    while let Some(i) = p[at..close].find('<').map(|i| at + i) {
        let name_end = p[i + 1..close].find([' ', '>', '/']).map(|k| i + 1 + k)?;
        let name = &p[i + 1..name_end];
        let local = name.rsplit(':').next().unwrap_or(name).to_string();
        let tag_end = p[name_end..close].find('>').map(|k| name_end + k)?;
        let e = if p[..tag_end].ends_with('/') {
            tag_end + 1
        } else {
            let closing = format!("</{name}>");
            p[tag_end..].find(&closing).map(|k| tag_end + k + closing.len())?
        };
        out.push((local, i, e));
        at = e;
    }
    Some(out)
}

fn unesc_xml(t: &str) -> String {
    t.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// The text a run, field or break element spells
fn elem_text(raw: &str, local: &str) -> String {
    if local == "br" {
        return book::LINE_BREAK.to_string();
    }
    let mut out = String::new();
    let mut from = 0;
    while let Some(i) = raw[from..].find("<a:t").map(|i| from + i) {
        let rest = &raw[i + 4..];
        if !(rest.starts_with('>') || rest.starts_with(' ')) {
            from = i + 4;
            continue;
        }
        let Some(gt) = raw[i..].find('>').map(|k| i + k + 1) else { break };
        if raw[..gt].ends_with("/>") {
            from = gt;
            continue;
        }
        let Some(e) = raw[gt..].find("</a:t>").map(|k| gt + k) else { break };
        out.push_str(&unesc_xml(&raw[gt..e]));
        from = e + 6;
    }
    out
}

fn lang_of(raw: &str) -> Option<String> {
    let i = raw.find("lang=\"")? + 6;
    let e = raw[i..].find('"')? + i;
    Some(raw[i..e].to_string())
}

/// A changed paragraph written again: the runs, fields and breaks of the file that the change
/// did not reach stay as they were (their attributes too), and so do `a:pPr` and `a:endParaRPr`.
/// What changed is written new, in the language of the run next to it. None when the file's
/// paragraph is not what the model says it was (it is then written whole)
fn rewrite_para(
    orig: &str,
    old_sp: &book::SheetShape,
    old_p: &book::ShapePara,
    new_sp: &book::SheetShape,
    new_p: &book::ShapePara,
    ppr: Option<&str>,
    endp: Option<&str>,
) -> Option<String> {
    let kids = para_children(orig)?;
    let oc = para_chars(old_sp, old_p);
    let nc = para_chars(new_sp, new_p);
    // The elements that spell the text, with the characters they cover
    let mut elems: Vec<(String, usize, usize, usize, usize)> = Vec::new(); // local, a, b, char0, char1
    let mut n = 0usize;
    for (local, a, b) in &kids {
        if matches!(local.as_str(), "r" | "fld" | "br") {
            let len = elem_text(&orig[*a..*b], local).chars().count();
            elems.push((local.clone(), *a, *b, n, n + len));
            n += len;
        }
    }
    if n != oc.len() {
        return None;
    }
    let same = |x: &PChar, y: &PChar| x == y;
    let mut pre = 0;
    while pre < oc.len().min(nc.len()) && same(&oc[pre], &nc[pre]) {
        pre += 1;
    }
    let mut suf = 0;
    while suf < oc.len().min(nc.len()) - pre && same(&oc[oc.len() - 1 - suf], &nc[nc.len() - 1 - suf]) {
        suf += 1;
    }
    let kp = elems.iter().take_while(|e| e.4 <= pre).count();
    let mut ks = 0;
    while ks < elems.len() - kp && elems[elems.len() - 1 - ks].3 >= oc.len() - suf {
        ks += 1;
    }
    let pre_end = if kp > 0 { elems[kp - 1].4 } else { 0 };
    let suf_old = if ks > 0 { elems[elems.len() - ks].3 } else { oc.len() };
    let new_end = nc.len() - (oc.len() - suf_old);
    let near: Vec<Neighbour> = {
        let mut v = Vec::new();
        let mid = &elems[kp..elems.len() - ks];
        let before = kp.checked_sub(1).map(|i| &elems[i]);
        let after = if ks > 0 { Some(&elems[elems.len() - ks]) } else { None };
        for e in before.into_iter().chain(mid.iter()).chain(after) {
            let raw = &orig[e.1..e.2];
            v.push(Neighbour {
                look: oc.get(e.3).map(|c| c.1.clone()).unwrap_or_else(|| book::RunLook::of(&old_sp.text_fmt, &Default::default())),
                rpr: (e.0 == "r").then(|| para_part(raw, "rPr").map(str::to_string)).flatten(),
                lang: lang_of(raw),
            });
        }
        v
    };
    let open_end = orig.find('>')? + 1;
    let open = if orig[..open_end].ends_with("/>") { "<a:p>" } else { &orig[..open_end] };
    let mut out = String::from(open);
    out.push_str(&ppr.map(str::to_string).unwrap_or_else(|| shape_ppr_xml(new_sp, new_p)));
    for e in &elems[..kp] {
        out.push_str(&orig[e.1..e.2]);
    }
    out.push_str(&gen_pieces(&nc, pre_end..new_end, &near));
    for e in &elems[elems.len() - ks..] {
        out.push_str(&orig[e.1..e.2]);
    }
    if let Some(e) = endp {
        out.push_str(e);
    }
    out.push_str("</a:p>");
    Some(out)
}

/// Writes the text of a shape read from the file back into its anchor: the paragraphs that did
/// not change stay byte for byte, as do `a:bodyPr`, `a:lstStyle` and everything round them. A
/// changed paragraph keeps its own `a:pPr` (when its alignment and bullet are the same) and
/// `a:endParaRPr`, and gets new runs.
fn patch_shape_text(anchor: &str, old: &book::SheetShape, new: &book::SheetShape) -> Option<String> {
    let spans = tx_paragraphs(anchor)?;
    let (po, pn) = (old.paras_or_plain(), new.paras_or_plain());
    let whole_same = old.text_fmt == new.text_fmt;
    if whole_same && po == pn {
        return None;
    }
    let mut out = String::new();
    let mut last = 0usize;
    // A file whose paragraph count the model does not follow gets every paragraph written again
    let follows = spans.len() == po.len() && !spans.is_empty();
    let first = spans.first().map(|s| s.0)?;
    let end = spans.last().map(|s| s.1)?;
    if !follows {
        out.push_str(&anchor[..first]);
        for p in &pn {
            out.push_str(&shape_para_xml(new, p, None, None));
        }
        out.push_str(&anchor[end..]);
        return Some(out);
    }
    for (k, (a, b)) in spans.iter().enumerate() {
        out.push_str(&anchor[last..*a]);
        last = *b;
        let unchanged = whole_same && pn.get(k) == po.get(k);
        match pn.get(k) {
            None => {}
            Some(_) if unchanged => out.push_str(&anchor[*a..*b]),
            Some(p) => {
                let orig = &anchor[*a..*b];
                let same_look = old.para_look(&po[k]) == new.para_look(p);
                let ppr = if same_look { para_part(orig, "pPr") } else { None };
                let endp = para_part(orig, "endParaRPr");
                let o = &po[k];
                match rewrite_para(orig, old, o, new, p, ppr, endp) {
                    Some(x) => out.push_str(&x),
                    None => out.push_str(&shape_para_xml(new, p, ppr, endp)),
                }
            }
        }
    }
    // Paragraphs added after the last one
    for p in pn.iter().skip(spans.len()) {
        out.push_str(&shape_para_xml(new, p, None, None));
    }
    out.push_str(&anchor[last..]);
    Some(out)
}

/// The shapes read from the file that were moved, resized, deleted or whose text changed: their
/// anchors in the carried drawing are rewritten and everything else stays as it was. A shape
/// shares its anchor with others (a group, a SmartArt, a chart): such an anchor is never touched.
fn read_shape_patches(xml: &str, shapes: &[book::SheetShape], cells: &Cells, minor: &str) -> Vec<(usize, usize, String)> {
    let theme: Vec<String> = book::theme::OFFICE.iter().map(|s| s.to_string()).collect();
    let (entries, spans) = super::read::parse_drawing_anchors_spans(xml, &theme);
    let mut patches: Vec<(usize, usize, String)> = Vec::new();
    for e in 0..entries.len() {
        let super::read::DrawKind::Shape(old) = &entries[e].5 else { continue };
        // The reader sets a text that names no face in the theme's minor face; the shape as
        // it was read is the one to compare with
        let mut old = (**old).clone();
        if old.text.is_some() && old.text_fmt.font.is_none() {
            old.text_fmt.font = Some(minor.to_string());
        }
        let old = &old;
        let (a, b) = spans[e];
        if b > xml.len() || a >= b {
            continue;
        }
        if spans.iter().filter(|s| **s == (a, b)).count() != 1 {
            // The shapes of a group share one anchor. It moves with its cells as a whole: the
            // cells of its corners change by what the cells of the shapes changed by, and
            // nothing else of it is touched. Done once, for the first shape of the group
            if spans.iter().position(|s| *s == (a, b)) != Some(e) {
                continue;
            }
            let Some(sp) = shapes.iter().find(|s| s.z as usize == e && s.read_chart == 0 && s.chart_part == 0 && !s.kept) else { continue };
            let (at0, _, _, _, _, _) = &entries[e];
            let (dr, dc) = (sp.at.row as i64 - at0.row as i64, sp.at.col as i64 - at0.col as i64);
            if (dr, dc) != (0, 0) {
                if let Some(t) = shift_anchor_cells(&xml[a..b], dr, dc) {
                    patches.push((a, b, t));
                }
            }
            continue;
        }
        let mine: Vec<&book::SheetShape> = shapes
            .iter()
            .filter(|s| s.z as usize == e && s.read_chart == 0 && s.chart_part == 0 && !s.kept)
            .collect();
        let Some(&sp) = mine.first().filter(|_| mine.len() == 1) else {
            // Deleted in the app: its anchor goes
            if mine.is_empty() && !shapes.iter().any(|s| s.z as usize == e) {
                patches.push((a, b, String::new()));
            }
            continue;
        };
        let (at, ox, oy, cx, cy, _) = &entries[e];
        let (ox, oy) = (*ox as f32 / 9525.0, *oy as f32 / 9525.0);
        let (ow, oh) = (*cx as f32 / 9525.0, *cy as f32 / 9525.0);
        let moved = sp.at != *at || (sp.dx_px - ox).abs() > 0.5 || (sp.dy_px - oy).abs() > 0.5;
        let axes = ((sp.width_px - ow).abs() > 0.5, (sp.height_px - oh).abs() > 0.5);
        let sized = axes.0 || axes.1;
        let mut t = xml[a..b].to_string();
        let mut changed = false;
        if moved || sized {
            let lies = book::SheetShape::lies(old.rot);
            let (dx_px, dy_px, width_px, height_px) = book::SheetShape { rot: old.rot, ..sp.clone() }.anchor_box();
            let (ox, oy, axes) = if lies { (ox + (ow - oh) / 2.0, oy + (oh - ow) / 2.0, (axes.1, axes.0)) } else { (ox, oy, axes) };
            let im = book::SheetImage {
                file: String::new(),
                at: sp.at,
                dx_px,
                dy_px,
                width_px,
                height_px,
                data: Vec::new(),
                z: sp.z,
            };
            if let Some(mut n) = rewrite_picture_anchor(&t, &im, (*at, ox, oy), axes, cells) {
                // (the shape's own size is that of the box that is not turned)
                if lies && sized {
                    let own = |w: f32, h: f32| format!("<a:ext cx=\"{}\" cy=\"{}\"/>", (w * 9525.0).round() as i64, (h * 9525.0).round() as i64);
                    n = n.replacen(&own(width_px, height_px), &own(height_px, width_px), 1);
                }
                t = n;
                changed = true;
            }
        }
        if !sp.text_locked {
            if let Some(n) = patch_shape_text(&t, old, sp) {
                t = n;
                changed = true;
            }
        }
        if changed {
            patches.push((a, b, t));
        }
    }
    patches
}

/// The charts of the file that were moved, resized or deleted in the app: their anchors in the
/// carried drawing are rewritten or taken out; the chart part itself stays as it was
fn read_chart_patches(xml: &str, charts: &[book::ReadChart], cells: &Cells) -> Vec<(usize, usize, String)> {
    if !charts.iter().any(|c| c.moved || c.sized || c.deleted) {
        return Vec::new();
    }
    let theme: Vec<String> = book::theme::OFFICE.iter().map(|s| s.to_string()).collect();
    let (entries, spans) = super::read::parse_drawing_anchors_spans(xml, &theme);
    let mut patches: Vec<(usize, usize, String)> = Vec::new();
    for rc in charts.iter().filter(|c| c.moved || c.sized || c.deleted) {
        let e = rc.z as usize;
        if e >= entries.len() || !matches!(entries[e].5, super::read::DrawKind::Chart(..)) {
            continue;
        }
        let (a, b) = spans[e];
        if b > xml.len() || a >= b || spans.iter().filter(|s| **s == (a, b)).count() != 1 {
            continue;
        }
        if rc.deleted {
            patches.push((a, b, String::new()));
            continue;
        }
        let (at, ox, oy, ocx, ocy, _) = &entries[e];
        let (ox, oy) = (*ox as f32 / 9525.0, *oy as f32 / 9525.0);
        let axes = (
            rc.sized && (rc.size.0 - *ocx as f32 / 9525.0).abs() > 0.5,
            rc.sized && (rc.size.1 - *ocy as f32 / 9525.0).abs() > 0.5,
        );
        let im = book::SheetImage {
            file: String::new(),
            at: rc.at,
            dx_px: rc.off.0,
            dy_px: rc.off.1,
            width_px: rc.size.0,
            height_px: rc.size.1,
            data: Vec::new(),
            z: rc.z,
        };
        if let Some(t) = rewrite_picture_anchor(&xml[a..b], &im, (*at, ox, oy), axes, cells) {
            patches.push((a, b, t));
        }
    }
    patches
}

/// The pictures, shapes and charts of the file changed in the app, written into the carried
/// drawing. The numbers of the anchors are those of the drawing as it was read, so all patches
/// are made from it before one is applied: an anchor taken out must not move the numbers of the
/// ones after it for the next kind of object
fn patch_read_drawing(
    xml: &str,
    sh: &book::Sheet,
    cells: &Cells,
    minor: &str,
    readable: &dyn Fn(&str) -> bool,
) -> (Option<String>, Vec<Option<u32>>, Vec<String>) {
    let mut patches = read_picture_patches(xml, &sh.images, cells, readable);
    patches.extend(read_shape_patches(xml, &sh.shapes, cells, minor));
    patches.extend(read_chart_patches(xml, &sh.read_charts, cells));
    // Where each anchor of the drawing is after this save: the ones taken out go, and so do the
    // ones this program wrote (they are written again at the end)
    let theme: Vec<String> = book::theme::OFFICE.iter().map(|s| s.to_string()).collect();
    let (_, spans) = super::read::parse_drawing_anchors_spans(xml, &theme);
    let mut map: Vec<Option<u32>> = Vec::with_capacity(spans.len());
    let mut kept = 0u32;
    for &(a, b) in &spans {
        let taken = patches.iter().any(|p| p.0 == a && p.1 == b && p.2.is_empty());
        let own = xml.get(a..b).is_some_and(|t| t.contains(OWN_MARK));
        if taken || own {
            map.push(None);
        } else {
            map.push(Some(kept));
            kept += 1;
        }
    }
    // The relationships the anchors that are taken out named
    let gone_ids: Vec<String> = patches
        .iter()
        .filter(|p| p.2.is_empty())
        .flat_map(|p| named_rel_ids(xml.get(p.0..p.1).unwrap_or_default()))
        .collect();
    if patches.is_empty() {
        return (None, map, gone_ids);
    }
    patches.sort_by_key(|p| std::cmp::Reverse(p.0));
    let mut out = xml.to_string();
    for (a, b, t) in patches {
        out.replace_range(a..b, &t);
    }
    (Some(out), map, gone_ids)
}

/// The `v:shape` of a comment as the file wrote it, for the cell the comment is on now: the row
/// and the column it names (`x:Row`, `x:Column`) and the cells of its box (`x:Anchor`: left column,
/// offset, top row, offset, right column, offset, bottom row, offset; Part 4, VML) move by what the
/// cell moved by, so that the box goes with the cell when lines are inserted or deleted
fn comment_box_follows(sp: &str, p: book::Pos) -> String {
    let num = |t: &str, tag: &str| -> Option<(usize, usize, i64)> {
        let open = format!(":{tag}>");
        let i = t.find(&open)? + open.len();
        let j = t[i..].find('<')? + i;
        Some((i, j, t[i..j].trim().parse().ok()?))
    };
    let (Some((_, _, row)), Some((_, _, col))) = (num(sp, "Row"), num(sp, "Column")) else { return sp.to_string() };
    let (dr, dc) = (p.row as i64 - row, p.col as i64 - col);
    if dr == 0 && dc == 0 {
        return sp.to_string();
    }
    let mut t = sp.to_string();
    for (tag, v) in [("Row", p.row as i64), ("Column", p.col as i64)] {
        if let Some((i, j, _)) = num(&t, tag) {
            t.replace_range(i..j, &v.to_string());
        }
    }
    let open = ":Anchor>";
    if let Some(i) = t.find(open).map(|i| i + open.len()) {
        if let Some(j) = t[i..].find('<').map(|j| j + i) {
            let parts: Vec<i64> = t[i..j].split(',').filter_map(|v| v.trim().parse().ok()).collect();
            if parts.len() == 8 {
                let d = [dc, 0, dr, 0, dc, 0, dr, 0];
                let moved: Vec<String> = parts.iter().zip(d).map(|(v, d)| (v + d).max(0).to_string()).collect();
                t.replace_range(i..j, &moved.join(", "));
            }
        }
    }
    t
}

/// An anchor with the cells of its corners moved by `dr` rows and `dc` columns (offsets and size
/// are kept). None for an anchor with no cells (`absoluteAnchor`)
fn shift_anchor_cells(text: &str, dr: i64, dc: i64) -> Option<String> {
    let name_end = text.find([' ', '>'])?;
    let name = &text[1..name_end];
    if !name.ends_with("CellAnchor") {
        return None;
    }
    let p = match name.rfind(':') {
        Some(i) => &name[..=i],
        None => "",
    };
    let mut t = text.to_string();
    for tag in ["from", "to"] {
        let Some(a) = t.find(&format!("<{p}{tag}>")) else { continue };
        let Some(e) = t[a..].find(&format!("</{p}{tag}>")).map(|e| e + a) else { continue };
        let mut seg = t[a..e].to_string();
        for (el, d) in [("row", dr), ("col", dc)] {
            let open = format!("<{p}{el}>");
            let Some(i) = seg.find(&open).map(|i| i + open.len()) else { continue };
            let Some(j) = seg[i..].find('<').map(|j| j + i) else { continue };
            let v: i64 = seg[i..j].trim().parse().ok()?;
            seg.replace_range(i..j, &(v + d).max(0).to_string());
        }
        t.replace_range(a..e, &seg);
    }
    Some(t)
}

/// The integer inside `<{p}{name}>` of `text`
fn anchor_int(text: &str, p: &str, name: &str) -> Option<i64> {
    let open = format!("<{p}{name}>");
    let i = text.find(&open)? + open.len();
    text[i..].split('<').next()?.trim().parse().ok()
}

/// `<{p}from>` or `<{p}to>`: the cell and the offsets (EMU), written for a place in pixels
fn anchor_corner(p: &str, tag: &str, at: book::Pos, dx: f32, dy: f32) -> String {
    format!(
        "<{p}{tag}><{p}col>{}</{p}col><{p}colOff>{}</{p}colOff><{p}row>{}</{p}row><{p}rowOff>{}</{p}rowOff></{p}{tag}>",
        at.col, (dx * 9525.0).round() as i64, at.row, (dy * 9525.0).round() as i64
    )
}

/// One picture anchor with its new place (and size when `sized`). A two cell anchor keeps
/// the size it had when the picture only moved
fn rewrite_picture_anchor(
    text: &str,
    im: &book::SheetImage,
    old: (book::Pos, f32, f32),
    axes: (bool, bool),
    cells: &Cells,
) -> Option<String> {
    let sized = axes.0 || axes.1;
    let name_end = text.find([' ', '>'])?;
    let name = &text[1..name_end];
    let p = match name.rfind(':') {
        Some(i) => &name[..=i],
        None => "",
    };
    let two = name.ends_with("twoCellAnchor");
    if name.ends_with("absoluteAnchor") {
        // A point on the sheet and a size (20.5.2.1): the point is where the cell and the
        // offset are now
        let (x, y) = cells.abs(im.at, im.dx_px, im.dy_px);
        let (px, py) = ((x * 9525.0).round() as i64, (y * 9525.0).round() as i64);
        let mut t = text.to_string();
        let a = t.find(&format!("<{p}pos "))?;
        let b = t[a..].find("/>")? + a + 2;
        t.replace_range(a..b, &format!("<{p}pos x=\"{px}\" y=\"{py}\"/>"));
        if sized {
            let (cx, cy) = ((im.width_px * 9525.0).round() as i64, (im.height_px * 9525.0).round() as i64);
            let a = t.find(&format!("<{p}ext "))?;
            let b = t[a..].find("/>")? + a + 2;
            t.replace_range(a..b, &format!("<{p}ext cx=\"{cx}\" cy=\"{cy}\"/>"));
            if let Some(x) = t.find("<a:xfrm") {
                if let Some(a) = t[x..].find("<a:ext ").map(|a| a + x) {
                    if let Some(b) = t[a..].find("/>").map(|b| b + a + 2) {
                        t.replace_range(a..b, &format!("<a:ext cx=\"{cx}\" cy=\"{cy}\"/>"));
                    }
                }
            }
        }
        return Some(t);
    }
    if !two && !name.ends_with("oneCellAnchor") {
        return None;
    }
    let replace = |t: &mut String, tag: &str, new: String| -> Option<()> {
        let (open, close) = (format!("<{p}{tag}>"), format!("</{p}{tag}>"));
        let a = t.find(&open)?;
        let b = t[a..].find(&close)? + a + close.len();
        t.replace_range(a..b, &new);
        Some(())
    };
    let mut t = text.to_string();
    let (at, dx, dy) = cells.within(im.at, im.dx_px, im.dy_px);
    // The old end corner, before the start corner is replaced
    let old_to = if two {
        let to = book::Pos::new(anchor_int(&t[t.find(&format!("<{p}to>"))?..], p, "row")? as u32,
            anchor_int(&t[t.find(&format!("<{p}to>"))?..], p, "col")? as u32);
        let seg = &t[t.find(&format!("<{p}to>"))?..];
        let (tx, ty) = (
            anchor_int(seg, p, "colOff")? as f32 / 9525.0,
            anchor_int(seg, p, "rowOff")? as f32 / 9525.0,
        );
        Some((to, tx, ty))
    } else {
        None
    };
    replace(&mut t, "from", anchor_corner(p, "from", at, dx, dy))?;
    if let Some((to, tx, ty)) = old_to {
        // The end corner moves with the start corner: by the cells it moved by when it stayed
        // at the same offset in its cell, else by the same distance. A side whose length
        // changed takes the corner from the new length
        let same_off = (im.dx_px - old.1).abs() < 0.5 && (im.dy_px - old.2).abs() < 0.5;
        let moved = if same_off {
            let (dr, dc) = (im.at.row as i64 - old.0.row as i64, im.at.col as i64 - old.0.col as i64);
            (book::Pos::new((to.row as i64 + dr).max(0) as u32, (to.col as i64 + dc).max(0) as u32), tx, ty)
        } else {
            let (x0, y0) = cells.abs(old.0, old.1, old.2);
            let (x1, y1) = cells.abs(im.at, im.dx_px, im.dy_px);
            let (ex, ey) = cells.abs(to, tx, ty);
            cells.within(book::Pos::new(0, 0), (ex + x1 - x0).max(0.0), (ey + y1 - y0).max(0.0))
        };
        let resized = cells.within(im.at, im.dx_px + im.width_px, im.dy_px + im.height_px);
        let (col, tx2) = if axes.0 { (resized.0.col, resized.1) } else { (moved.0.col, moved.1) };
        let (row, ty2) = if axes.1 { (resized.0.row, resized.2) } else { (moved.0.row, moved.2) };
        replace(&mut t, "to", anchor_corner(p, "to", book::Pos::new(row, col), tx2, ty2))?;
    }
    if sized {
        let (cx, cy) = ((im.width_px * 9525.0).round() as i64, (im.height_px * 9525.0).round() as i64);
        let ext = format!("<a:ext cx=\"{cx}\" cy=\"{cy}\"/>");
        if !two {
            let tag = format!("<{p}ext ");
            let a = t.find(&tag)?;
            let b = t[a..].find("/>")? + a + 2;
            t.replace_range(a..b, &format!("<{p}ext cx=\"{cx}\" cy=\"{cy}\"/>"));
        }
        // The picture's own transform repeats the size
        if let Some(x) = t.find("<a:xfrm") {
            if let Some(a) = t[x..].find("<a:ext ").map(|a| a + x) {
                if let Some(b) = t[a..].find("/>").map(|b| b + a + 2) {
                    if !t[a..b].contains("uri=") {
                        t.replace_range(a..b, &ext);
                    }
                }
            }
        }
    }
    Some(t)
}

/// The parts a picture is written as: `(extension, bytes)`. A picture of a format the package
/// has no name for is written as a png, as it always was; an SVG is the blank raster that older
/// readers draw first, and the SVG
pub(super) fn picture_parts(data: &[u8]) -> Vec<(&'static str, Vec<u8>)> {
    match book::image_format(data) {
        Some(f) if f == book::image_format::SVG => vec![("png", book::image_format::BLANK_PNG.to_vec()), ("svg", data.to_vec())],
        Some(f) => vec![(f.ext, data.to_vec())],
        None => {
            UNKNOWN_PICTURE.with(|c| c.set(true));
            vec![("png", data.to_vec())]
        }
    }
}

/// 飾りの無い共有文字列1件。ふりがながあれば `<rPh>` で添えます。
///
/// **ふりがなは日本語の xlsx の宝**です。落とすと PHONETIC 関数も
/// 振り仮名の表示も消えます。
/// Whether the phonetic text of an original `<si>` (its `<rPh>` parts joined) is the reading
/// the model has. A string without `<rPh>` is always the same (its runs are carried)
fn ruby_unchanged(naka: &str, ruby: Option<&str>) -> bool {
    if !naka.contains("<rPh") {
        return ruby.is_none();
    }
    let mut joined = String::new();
    let mut rest = naka;
    while let Some(a) = rest.find("<rPh") {
        let after = &rest[a..];
        let Some(z) = after.find("</rPh>") else { break };
        let part = &after[..z];
        if let Some(t) = part.find("<t") {
            if let Some(g) = part[t..].find('>') {
                let body = &part[t + g + 1..];
                joined.push_str(&crate::xlsx::read::unesc(body.split("</t>").next().unwrap_or("")));
            }
        }
        rest = &after[z + 6..];
    }
    Some(joined.as_str()) == ruby
}

/// The rich text of a cell as it is written: `model` are the runs the cell holds, `full` the same
/// with every property filled in from the cell's format (a run of a shared string does not follow
/// the cell's font), `theme` the theme colour of the cell's text
#[derive(Debug, Clone, PartialEq)]
struct RichOut {
    model: Vec<book::RichRun>,
    full: Vec<book::RichRun>,
    theme: Option<(u8, i32)>,
}

/// The rich text of the cell at `p`: only a text cell whose runs spell its text
fn rich_out(book: &Book, sh: &Sheet, p: &Pos, c: &Cell, t: &str) -> Option<RichOut> {
    let runs = sh.rich_runs.get(p).filter(|rs| !rs.is_empty())?;
    if c.formula.is_some() || runs.iter().map(|r| r.text.as_str()).collect::<String>() != t {
        return None;
    }
    let f = &c.fmt;
    let (dname, dpt) = book.default_font.clone().unwrap_or_else(|| ("Calibri".to_string(), book::DEFAULT_CELL_PT));
    let full = runs
        .iter()
        .map(|r| book::RichRun {
            text: r.text.clone(),
            font: Some(r.font.clone().or_else(|| f.font.clone()).unwrap_or_else(|| dname.clone())),
            size_pt: Some(r.size_pt.or(f.size_c.map(|c| c as f32 / 100.0)).unwrap_or(dpt)),
            bold: Some(r.bold.unwrap_or(f.bold)),
            italic: Some(r.italic.unwrap_or(f.italic)),
            color: r.color.clone().or_else(|| f.color.clone()),
            // A run follows the position of the cell (a raised cell has raised runs) unless it
            // says otherwise; "baseline" is only written where the cell is raised or lowered
            vert: match (r.vert, f.superscript, f.subscript) {
                (None, true, _) => Some(book::RunPosition::Superscript),
                (None, _, true) => Some(book::RunPosition::Subscript),
                (Some(book::RunPosition::Baseline), false, false) => None,
                (v, _, _) => v,
            },
            underline: Some(r.underline.unwrap_or(f.underline)),
            strike: Some(r.strike.unwrap_or(f.strike)),
        })
        .collect();
    // A run with a colour of its own is not the theme colour of the cell
    Some(RichOut { model: runs.clone(), full, theme: f.color_theme })
}

/// `<r><rPr>…</rPr><t>…</t></r>` for each run (ECMA-376 18.4.4, 18.4.7)
fn rich_si(r: &RichOut, ruby: Option<&str>, pr: Option<&str>) -> String {
    let mut s = String::from("<si>");
    for run in &r.full {
        s.push_str("<r><rPr>");
        if run.bold == Some(true) { s.push_str("<b/>") }
        if run.italic == Some(true) { s.push_str("<i/>") }
        if run.strike == Some(true) { s.push_str("<strike/>") }
        if run.underline == Some(true) { s.push_str("<u/>") }
        match run.vert {
            Some(book::RunPosition::Superscript) => s.push_str("<vertAlign val=\"superscript\"/>"),
            Some(book::RunPosition::Subscript) => s.push_str("<vertAlign val=\"subscript\"/>"),
            Some(book::RunPosition::Baseline) => s.push_str("<vertAlign val=\"baseline\"/>"),
            None => {}
        }
        if let Some(pt) = run.size_pt { s.push_str(&format!("<sz val=\"{pt}\"/>")) }
        match (&run.color, r.theme, r.model.iter().find(|m| m.text == run.text).and_then(|m| m.color.as_ref())) {
            (_, _, Some(c)) => s.push_str(&format!("<color rgb=\"FF{c}\"/>")),
            (_, Some((i, 0)), None) => s.push_str(&format!("<color theme=\"{i}\"/>")),
            (_, Some((i, t)), None) => s.push_str(&format!("<color theme=\"{i}\" tint=\"{}\"/>", t as f32 / 1000.0)),
            (Some(c), None, None) => s.push_str(&format!("<color rgb=\"FF{c}\"/>")),
            _ => {}
        }
        if let Some(f) = &run.font { s.push_str(&format!("<rFont val=\"{}\"/>", esc(f))) }
        s.push_str(&format!("</rPr><t xml:space=\"preserve\">{}</t></r>", esc_xstring(&run.text)));
    }
    if let Some(ru) = ruby {
        let n: usize = r.full.iter().map(|x| x.text.chars().count()).sum();
        s.push_str(&format!("<rPh sb=\"0\" eb=\"{n}\"><t>{}</t></rPh>{}", esc_xstring(ru), pr.unwrap_or("<phoneticPr fontId=\"0\"/>")));
    } else if let Some(pr) = pr {
        s.push_str(pr);
    }
    s.push_str("</si>");
    s
}

fn plain_si(s: &str, ruby: Option<&str>, pr: Option<&str>) -> String {
    match (ruby, pr) {
        (Some(r), _) => format!(
            "<si><t xml:space=\"preserve\">{}</t>\
             <rPh sb=\"0\" eb=\"{}\"><t>{}</t></rPh>\
             {}</si>",
            esc_xstring(s),
            s.chars().count(),
            esc_xstring(r),
            pr.unwrap_or("<phoneticPr fontId=\"0\"/>")
        ),
        (None, Some(pr)) => format!("<si><t xml:space=\"preserve\">{}</t>{pr}</si>", esc_xstring(s)),
        (None, None) => format!("<si><t xml:space=\"preserve\">{}</t></si>", esc_xstring(s)),
    }
}

/// What tells two cells' phonetic settings apart in the table of strings
fn look_key(look: Option<&book::PhoneticLook>) -> Option<String> {
    look.map(|l| format!("{l:?}"))
}

/// The `<phoneticPr>` element of a string (ECMA-376 18.4.3). `type` and `alignment` are left out
/// when they are the defaults of the attributes, as Excel writes them
fn phonetic_pr_xml(
    l: &book::PhoneticLook,
    styles_kept: bool,
    guide_font_ids: &std::collections::HashMap<String, u32>,
) -> String {
    let font_id = match &l.font {
        Some(f) => guide_font_ids.get(&format!("{f:?}")).copied().or(l.font_id.filter(|_| styles_kept)),
        None => l.font_id.filter(|_| styles_kept),
    }
    .unwrap_or(0);
    let mut x = format!("<phoneticPr fontId=\"{font_id}\"");
    if l.kind != book::PhoneticType::FullKatakana {
        x.push_str(&format!(" type=\"{}\"", l.kind.xml()));
    }
    if l.align != book::GuideAlign::Left {
        x.push_str(&format!(" alignment=\"{}\"", l.align.xml()));
    }
    x.push_str("/>");
    x
}

/// The body of an original `<si>` with its `<phoneticPr>` replaced by `pr` (added when it had none)
fn with_phonetic_pr(naka: &str, pr: &str) -> String {
    let mut body = naka.to_string();
    if let Some(a) = body.find("<phoneticPr") {
        let z = match body[a..].find("/>").map(|i| (i, 2)).zip(body[a..].find("</phoneticPr>").map(|i| (i, 13))) {
            Some(((x, lx), (y, ly))) => if x < y { a + x + lx } else { a + y + ly },
            None => match (body[a..].find("/>"), body[a..].find("</phoneticPr>")) {
                (Some(x), _) => a + x + 2,
                (None, Some(y)) => a + y + 13,
                (None, None) => return body,
            },
        };
        body.replace_range(a..z, pr);
    } else {
        body.push_str(pr);
    }
    body
}

#[cfg(test)]
mod table_filter_tests {
    use book::{Book, Cell, Pos};
    use std::io::Cursor;

    /// 表の「フィルタのボタン」は `<autoFilter>` として表の XML に出て、
    /// 読み直しても残る。前はボタンを押しても旗が立たず、保存で消えていた
    #[test]
    fn a_table_filter_flag_round_trips_as_auto_filter() {
        let mut b = Book::new();
        for (r, row) in [["部署", "金額"], ["営業", "100"], ["総務", "50"]].iter().enumerate() {
            for (c, v) in row.iter().enumerate() {
                b.sheets[0].set(Pos::new(r as u32, c as u32), Cell::input(v));
            }
        }
        b.sheets[0].tables.push(book::TableDef {
            name: "売上表".into(),
            a: Pos::new(0, 0),
            b: Pos::new(2, 1),
            filter: true,
            ..Default::default()
        });
        let mut buf = Cursor::new(Vec::new());
        super::write(&b, &mut buf).expect("書けない");
        // zip の中の表の XML に autoFilter がある
        let mut z = zip::ZipArchive::new(Cursor::new(buf.get_ref().clone())).expect("zip でない");
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut z.by_name("xl/tables/table1.xml").expect("表が無い"), &mut xml)
            .unwrap();
        assert!(xml.contains(r#"<autoFilter ref="A1:B3"/>"#), "autoFilter が出ていない: {xml}");
        buf.set_position(0);
        let (back, _) = crate::xlsx::read(buf).expect("読めない");
        assert!(back.sheets[0].tables[0].filter, "filter が往復しない");
        // 旗を下ろせば出ない
        b.sheets[0].tables[0].filter = false;
        let mut buf2 = Cursor::new(Vec::new());
        super::write(&b, &mut buf2).expect("書けない");
        let mut z2 = zip::ZipArchive::new(Cursor::new(buf2.get_ref().clone())).unwrap();
        let mut xml2 = String::new();
        std::io::Read::read_to_string(&mut z2.by_name("xl/tables/table1.xml").unwrap(), &mut xml2).unwrap();
        assert!(!xml2.contains("<autoFilter"), "旗が無いのに autoFilter が出る");
    }
}
