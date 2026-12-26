//! **xlsx を読む。** 原本の形をそのまま模型へ写す。
//!
//! 読めないものは黙って落とさず `Report` に積む(ooxml と同じ作法)。

use std::io::{Read, Seek};

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

use book::{Book, Cell, Pos, Sheet, Value};

use super::write::{esc, split_defined, SID_ATTR};

#[derive(Debug, Default, Clone)]
pub struct Report {
    pub unsupported: Vec<(String, usize)>,
    pub sheets: usize,
    pub cells: usize,
    /// The parts that are not well-formed XML (`read_damaged` only; `read` refuses such a
    /// file). The workbook holds what could be read of them
    pub broken: Vec<String>,
    /// The package the workbook was read from, when it is not the bytes given: faulty parts
    /// mended, or UTF-16 parts converted (`book::package`). A save that carries parts over
    /// from the original takes them from here
    pub repaired: Option<Vec<u8>>,
}
impl Report {
    fn note(&mut self, n: &str) {
        match self.unsupported.iter_mut().find(|(x, _)| x == n) {
            Some(e) => e.1 += 1,
            None => self.unsupported.push((n.to_string(), 1)),
        }
    }
    pub fn is_lossless(&self) -> bool { self.unsupported.is_empty() }
}

/// The next event. A start tag that is at once followed by its end tag, `<x a="1"></x>`, is
/// what some writers (Euro-Office among them) make of an element without children; it comes as
/// the empty element `<x a="1"/>`, so that the code that reads the attributes of empty elements
/// sees it too. Elements named in `skip` (text and the like) are left as they are.
pub(super) fn next_leaf<'b>(
    r: &mut Reader<&[u8]>,
    buf: &'b mut Vec<u8>,
    skip: &[&[u8]],
) -> quick_xml::Result<Event<'b>> {
    let ev = r.read_event_into(buf)?;
    if let Event::Start(e) = &ev {
        if !skip.contains(&local(e.name().as_ref())) {
            let mut peek = r.clone();
            let mut t = Vec::new();
            if matches!(peek.read_event_into(&mut t), Ok(Event::End(_))) {
                let mut t2 = Vec::new();
                let _ = r.read_event_into(&mut t2);
                return Ok(Event::Empty(e.clone()));
            }
        }
    }
    Ok(ev)
}

pub(super) fn local(n: &[u8]) -> &[u8] {
    match n.iter().position(|b| *b == b':') { Some(i) => &n[i + 1..], None => n }
}
pub(super) fn attr(e: &BytesStart, want: &str) -> Option<String> {
    e.attributes().flatten().find_map(|a| {
        (local(a.key.as_ref()) == want.as_bytes())
            .then(|| String::from_utf8_lossy(&a.value).to_string())
    })
}

/// attr の実体参照(&lt; 等)を戻す版。自由な文字が入る属性(名前の類い)用
pub(super) fn attr_un(e: &BytesStart, want: &str) -> Option<String> {
    e.attributes().flatten().find_map(|a| {
        (local(a.key.as_ref()) == want.as_bytes())
            .then(|| a.unescape_value().map(|v| v.to_string()).unwrap_or_default())
    })
}

/// sharedStrings.xml → 文字列表と、そのふりがな。
///
/// 日本語の xlsx には**ふりがな**(`<rPh>`)が入る。その中にも `<t>` があるので、
/// 素直に全部の `<t>` を拾うと「提案見積書テイアンミツモリショ」になる。
/// 欧米の実装が落としがちな箇所。ふりがなは本文には混ぜず、**別に持って**
/// 保存で書き戻す(PHONETIC 関数もこれを読む)。
pub(super) fn parse_shared(xml: &str) -> (Vec<String>, Vec<Option<String>>) {
    let mut r = Reader::from_str(xml);
    r.config_mut().trim_text(false);
    let (mut out, mut cur) = (Vec::new(), String::new());
    let (mut rubies, mut ruby) = (Vec::new(), String::new());
    // The parts of the reading (`sb-eb`, comma separated)
    let mut seg = String::new();
    // The attributes of the string's `phoneticPr` (`fontId`, `type`, `alignment`), tab separated
    let mut pr = String::new();
    let (mut in_t, mut in_si, mut in_rph) = (false, false, false);
    let mut in_rt = false; // rPh の中の <t>
    let mut buf = Vec::new();
    loop {
        match r.read_event_into(&mut buf) {
            Ok(Event::Eof) | Err(_) => break,
            Ok(Event::Start(e)) => match local(e.name().as_ref()) {
                b"si" => {
                    in_si = true;
                    cur.clear();
                    ruby.clear();
                    seg.clear();
                    pr.clear();
                }
                b"rPh" => {
                    in_rph = true;
                    if !seg.is_empty() {
                        seg.push(',');
                    }
                    seg.push_str(&format!(
                        "{}-{}",
                        attr(&e, "sb").unwrap_or_default(),
                        attr(&e, "eb").unwrap_or_default()
                    ));
                }
                b"t" if in_si && !in_rph => in_t = true,
                b"t" if in_rph => in_rt = true,
                _ => {}
            },
            Ok(Event::Empty(e)) if in_si && local(e.name().as_ref()) == b"phoneticPr" => {
                pr = ["fontId", "type", "alignment"]
                    .iter()
                    .map(|k| attr(&e, k).unwrap_or_default())
                    .collect::<Vec<_>>()
                    .join("\t");
            }
            // **改行は `\n` に揃えます**(2026-08-31)。xlsx はセルの中の
            // 改行を `\r\n` で持つことがあり(国税庁の様式)、`\r` を
            // 模型に入れると adoc に書いたとき行末に出て読めなくなります
            Ok(Event::Text(t)) => {
                if in_t {
                    cur.push_str(&xstring(&t.unescape().unwrap_or_default().replace("\r\n", "\n")));
                } else if in_rt {
                    ruby.push_str(&xstring(&t.unescape().unwrap_or_default().replace("\r\n", "\n")));
                }
            }
            Ok(Event::End(e)) => match local(e.name().as_ref()) {
                b"t" => {
                    in_t = false;
                    in_rt = false;
                }
                b"rPh" => in_rph = false,
                b"si" => {
                    in_si = false;
                    out.push(std::mem::take(&mut cur));
                    // The reading, the parts it is written in and the settings (`phoneticPr`),
                    // joined by NULs. Settings alone are kept only when they say something
                    // beyond the font (a string without a reading is nearly all of the strings)
                    let own = pr.split('\t').skip(1).any(|v| !v.is_empty());
                    rubies.push(if ruby.is_empty() && !own {
                        None
                    } else {
                        Some(format!("{}\u{0}{}\u{0}{}", std::mem::take(&mut ruby), seg, pr))
                    });
                }
                _ => {}
            },
            _ => {}
        }
        buf.clear();
    }
    (out, rubies)
}

/// **セルの中の飾りが付いた共有文字列を、原文のまま取り出す。**
///
/// xlsx はセルの一部だけ色や太さを変えられます(`<si>` の中が `<r>` の
/// 並びになる。openpyxl 3.1 の `CellRichText`)。こちらは**模型に持ちません** —
/// 共通ライブラリにも adoc にも入れない、という決めです(2026-08-28 発注者)。
///
/// 代わりに、**原本の `<si>` をそのまま返します**。字が変わっていない
/// セルは飾りごと元に戻り、字を書き替えたセルは普通の字になります。
/// 模型が増えないので、画面や紙を組む速さにも響きません。
///
/// 返りは (飾りを外した字 → `<si>` の中身の原文)。飾りの無い物は入れません。
pub(super) fn rich_shared(xml: &str) -> std::collections::HashMap<String, String> {
    rich_runs(xml, "si")
}

/// **シートの中に直に書かれた飾り**(`<c t="inlineStr"><is>`)。
///
/// Excel は飾りを共有文字列に置きますが、openpyxl はセルの中に置きます。
/// 中身の作り(`<r>` の並び)は同じなので、同じ表に混ぜて持てます。
pub(super) fn rich_inline(xml: &str) -> std::collections::HashMap<String, String> {
    rich_runs(xml, "is")
}

/// **共有文字列を si の並び順で run の並びに解く**(画面と紙が描くときに
/// 使う側。`Sheet::rich_runs` の材料)。飾りの無い si は空。
/// 保存には使わない — そちらは上の原文の持ち越しのまま
pub(super) fn shared_runs(xml: &str) -> Vec<Vec<book::RichRun>> {
    bodies_of(xml, "si").map(runs_of).collect()
}

/// シートの中に直に書かれた飾り(`<is>`)を、飾りを外した字 → run の並び
/// で返す。共有文字列と違い番地の手がかりが無いので、字で引く
pub(super) fn inline_runs(xml: &str) -> std::collections::HashMap<String, Vec<book::RichRun>> {
    let mut out = std::collections::HashMap::new();
    for naka in bodies_of(xml, "is") {
        let rs = runs_of(naka);
        if rs.is_empty() {
            continue;
        }
        let moji: String = rs.iter().map(|r| r.text.as_str()).collect();
        if !moji.is_empty() {
            out.insert(moji, rs);
        }
    }
    out
}

/// The runs of the body of one `<si>` (what the writer compares with the runs of a cell)
pub(super) fn runs_of_si(naka: &str) -> Vec<book::RichRun> {
    runs_of(naka)
}

/// `<si>` / `<is>` の中身を並び順で返す
fn bodies_of<'a>(xml: &'a str, tag: &str) -> impl Iterator<Item = &'a str> + 'a {
    let hiraki = format!("<{tag}>");
    let toji = format!("</{tag}>");
    let mut rest = xml;
    std::iter::from_fn(move || {
        let a = rest.find(&hiraki)?;
        let after = &rest[a + hiraki.len()..];
        let b = after.find(&toji)?;
        let naka = &after[..b];
        rest = &after[b + toji.len()..];
        Some(naka)
    })
}

/// `<r>` の並びを run に解く。`<rPr>` の無い run は上書きなし。
/// ふりがな(`<rPh>`)は `<r>` の外に居るので、ここには混ざらない
fn runs_of(naka: &str) -> Vec<book::RichRun> {
    if !naka.contains("<r>") && !naka.contains("<r ") {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut rest = naka;
    loop {
        let i = match (rest.find("<r>"), rest.find("<r ")) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => break,
        };
        let after = &rest[i..];
        let Some(end) = after.find("</r>") else { break };
        let r_body = &after[..end];
        rest = &after[end + 4..];
        let mut run = book::RichRun::default();
        if let Some(p) = r_body.find("<rPr>") {
            let pr = &r_body[p..r_body.find("</rPr>").unwrap_or(r_body.len())];
            run.font = attr_of(pr, "rFont", "val");
            run.size_pt = attr_of(pr, "sz", "val").and_then(|v| v.parse().ok());
            run.bold = flag_of(pr, "b");
            run.italic = flag_of(pr, "i");
            // 18.4.13 u: single unless val says none; 18.4.10 strike
            run.underline = if pr.contains("<u/>") { Some(true) } else { attr_of(pr, "u", "val").map(|v| v != "none") };
            run.strike = flag_of(pr, "strike");
            run.color = attr_of(pr, "color", "rgb")
                .map(|v| if v.len() == 8 { v[2..].to_string() } else { v });
            // ECMA-376 18.4.7 vertAlign: superscript, subscript, baseline
            run.vert = attr_of(pr, "vertAlign", "val").map(|v| match v.as_str() {
                "superscript" => book::RunPosition::Superscript,
                "subscript" => book::RunPosition::Subscript,
                _ => book::RunPosition::Baseline,
            });
        }
        let mut t_rest = r_body;
        while let Some(ti) = t_rest.find("<t") {
            let after_t = &t_rest[ti..];
            let Some(j) = after_t.find('>') else { break };
            if after_t[..j].ends_with('/') {
                t_rest = &after_t[j + 1..];
                continue;
            }
            let body = &after_t[j + 1..];
            let Some(k) = body.find("</t>") else { break };
            run.text.push_str(&xstring(&unesc(&body[..k])));
            t_rest = &body[k + 4..];
        }
        if !run.text.is_empty() {
            out.push(run);
        }
    }
    out
}

/// `<sz val="10"/>` のような1要素の属性を抜く(rPr の中だけで使う)
fn attr_of(pr: &str, elem: &str, attr: &str) -> Option<String> {
    let key = format!("<{elem} ");
    let i = pr.find(&key)?;
    let end = pr[i..].find("/>").map(|j| i + j).unwrap_or(pr.len());
    let seg = &pr[i..end];
    let akey = format!("{attr}=\"");
    let a = seg.find(&akey)? + akey.len();
    let b = seg[a..].find('"')? + a;
    Some(unesc(&seg[a..b]))
}

/// `<b/>` は true、`<b val="0"/>` は false、無ければ None
fn flag_of(pr: &str, elem: &str) -> Option<bool> {
    if pr.contains(&format!("<{elem}/>")) {
        return Some(true);
    }
    attr_of(pr, elem, "val").map(|v| v != "0" && v != "false")
}

/// The text of an `ST_Xstring` (ECMA-376 22.9.2.19): `_xHHHH_` stands for the character with
/// that code point (a character XML cannot hold, such as U+0001; `_x005F_` is a literal `_`)
pub(super) fn xstring(s: &str) -> String {
    if !s.contains("_x") {
        return s.to_string();
    }
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let mut from = 0;
    while i + 7 <= b.len() {
        if b[i] == b'_' && b[i + 1] == b'x' && b[i + 6] == b'_' && b[i + 2..i + 6].iter().all(u8::is_ascii_hexdigit) {
            if let Some(c) = u32::from_str_radix(&s[i + 2..i + 6], 16).ok().and_then(char::from_u32) {
                out.push_str(&s[from..i]);
                out.push(c);
                i += 7;
                from = i;
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&s[from..]);
    out
}

/// The parts of the reading in a `<si>`: `sb-eb` of each `<rPh>`, joined by commas
pub(super) fn rph_parts(naka: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut rest = naka;
    while let Some(i) = rest.find("<rPh") {
        let r = &rest[i + 4..];
        let tag = &r[..r.find('>').unwrap_or(r.len())];
        let get = |k: &str| -> String {
            tag.find(&format!("{k}=\""))
                .map(|j| {
                    let t = &tag[j + k.len() + 2..];
                    t[..t.find('"').unwrap_or(t.len())].to_string()
                })
                .unwrap_or_default()
        };
        out.push(format!("{}-{}", get("sb"), get("eb")));
        rest = r;
    }
    out.join(",")
}

fn rich_runs(xml: &str, tag: &str) -> std::collections::HashMap<String, String> {
    let (hiraki, toji) = (format!("<{tag}>"), format!("</{tag}>"));
    let mut out = std::collections::HashMap::new();
    let mut rest = xml;
    while let Some(a) = rest.find(&hiraki) {
        let after = &rest[a + hiraki.len()..];
        let Some(b) = after.find(&toji) else { break };
        let naka = &after[..b];
        rest = &after[b + toji.len()..];
        // 飾りが無い(`<r>` を持たない)物は、いまの書き方で足ります。ふりがな
        // (`<rPh>`)のある物は、読みを区切る範囲(sb, eb)と phoneticPr を原文のまま返す
        if !naka.contains("<r>") && !naka.contains("<r ") && !naka.contains("<rPh") && !naka.contains("<phoneticPr") {
            continue;
        }
        // 飾りを外した字。**ふりがな(`<rPh>`)の中の `<t>` は混ぜません** —
        // 混ぜると「提案見積書テイアンミツモリショ」になります
        let mut moji = String::new();
        let mut reading = String::new();
        let mut r2 = naka;
        let mut rph = false;
        while let Some(i) = r2.find("<t") {
            // rPh の中に入ってしまう `<t>` を飛ばす。**読みが2つ以上続くとき**
            // (`</rPh><rPh>`)は、この前の `<t>` からの間だけ見ると取り違えるので、
            // 開きと閉じのどちらが後かで決め、書かれていなければ前のまま
            let mae = &r2[..i];
            rph = match (mae.rfind("<rPh"), mae.rfind("</rPh>")) {
                (Some(o), Some(c)) => o > c,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => rph,
            };
            let after_t = &r2[i..];
            let Some(j) = after_t.find('>') else { break };
            if after_t[..j].ends_with('/') {
                r2 = &after_t[j + 1..];
                continue;
            }
            let body = &after_t[j + 1..];
            let Some(k) = body.find("</t>") else { break };
            if !rph {
                moji.push_str(&xstring(&unesc(&body[..k])));
            } else {
                reading.push_str(&xstring(&unesc(&body[..k])));
            }
            r2 = &body[k + 4..];
        }
        if !moji.is_empty() {
            // The same text with another reading is another string (`text NUL reading`)
            if reading.is_empty() {
                out.entry(moji).or_insert_with(|| naka.to_string());
            } else {
                // Keyed by the parts of the reading too (the same text and reading can be
                // written in different parts), and by the text and reading alone
                let seg = rph_parts(naka);
                out.entry(format!("{moji}\u{0}{reading}\u{0}{seg}")).or_insert_with(|| naka.to_string());
                out.entry(format!("{moji}\u{0}{reading}")).or_insert_with(|| naka.to_string());
            }
        }
    }
    out
}

/// XML の実体参照を戻す。
///
/// **数の参照(`&#36196;`)も戻します。** openpyxl は日本語を全部この形で
/// 書きます。名前の5つだけ見ていて、実物の xlsx で拾えませんでした
/// (2026-08-28)。
/// XML の逃がしを戻す。**改行は `\n` に揃えます**(2026-08-31)。
///
/// xlsx はセルの中の改行を `\r\n` で持つことがあります(国税庁の様式)。
/// `\r` を模型に入れると、adoc に書き出したときに行末へ出て、
/// AsciiDoc の改行(` +`)と並んで読めない字になります。
pub(super) fn unesc(s: &str) -> String {
    if s.contains('\r') {
        return unesc(&s.replace("\r\n", "\n").replace('\r', "\n"));
    }
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let after = &rest[i..];
        let Some(j) = after.find(';') else {
            out.push_str(after);
            return out;
        };
        let name = &after[1..j];
        match name {
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            "amp" => out.push('&'),
            _ => {
                // `#36196`(10進)と `#x8d64`(16進)
                let n = name.strip_prefix('#').and_then(|d| match d.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16).ok(),
                    None => d.parse::<u32>().ok(),
                });
                match n.and_then(char::from_u32) {
                    Some(c) => out.push(c),
                    // 読めない参照はそのまま置きます(勝手に消さない)
                    None => out.push_str(&after[..=j]),
                }
            }
        }
        rest = &after[j + 1..];
    }
    out.push_str(rest);
    out
}

/// `<mergeCell ref="A1:B2"/>` を結合として持つ(読み飛ばすと保存で消える)。
pub(super) fn merge(e: &quick_xml::events::BytesStart, sh: &mut Sheet) {
    if let Some(r) = attr(e, "ref") {
        if let Some((a, b)) = r.split_once(':') {
            if let (Some(a), Some(b)) = (Pos::parse(a), Pos::parse(b)) {
                sh.merges.push((a, b));
            }
        }
    }
}

/// `<sheetView rightToLeft="1" showGridLines="0" zoomScale="85" …>` —
/// 画面の見え方。**Start と Empty の両方から呼ぶ** — Excel が書く sheetView は
/// 中に `<selection/>` や `<pane/>` を抱えるので Start で来る。Empty でしか
/// 見ていなかったので、**実物の xlsx では rtl すら読めていなかった**。
pub(super) fn sheet_view(e: &quick_xml::events::BytesStart, sh: &mut Sheet) {
    let on = |k: &str| match attr(e, k).as_deref() {
        Some("1") | Some("true") => Some(true),
        Some(_) => Some(false),
        None => None,
    };
    sh.rtl = on("rightToLeft") == Some(true);
    sh.show_gridlines = on("showGridLines");
    sh.show_formulas = on("showFormulas");
    sh.zoom_scale = attr(e, "zoomScale").and_then(|v| v.parse().ok()).filter(|z| *z > 0);
    // What the model does not hold is kept as written
    sh.view_extra = [
        "showZeros", "showRowColHeaders", "showOutlineSymbols", "view", "zoomScaleNormal",
        "zoomScaleSheetLayoutView", "zoomScalePageLayoutView", "defaultGridColor", "colorId",
        "showRuler", "showWhiteSpace", "windowProtection", "tabSelected", "topLeftCell",
    ]
    .iter()
    .filter_map(|k| attr(e, k).map(|v| (k.to_string(), v)))
    .collect();
}

/// `<pane xSplit="1" ySplit="1" topLeftCell="B2" activePane="bottomRight" state="frozen"/>` —
/// 固定枠。**xSplit が列、ySplit が行**(取り違えると縦横が入れ替わる)。
///
/// `state="split"` は掴んで動かす**分割**で固定ではないので捨てる。
/// 分割のときの xSplit は「何列ぶん」ではなく 1/20 ポイントの座標なので、
/// 固定として読むと途方もない列数になる — 撥ねるのが正しい。
pub(super) fn pane(e: &quick_xml::events::BytesStart, sh: &mut Sheet) {
    if !matches!(attr(e, "state").as_deref(), Some("frozen") | Some("frozenSplit")) {
        return;
    }
    // schema は小数(xsd:double)なので一度 f64 で受けてから切り捨てる
    let n = |k: &str| {
        attr(e, k).and_then(|v| v.parse::<f64>().ok()).filter(|v| *v > 0.0).unwrap_or(0.0) as u32
    };
    let (frozen_columns, frozen_rows) = (n("xSplit"), n("ySplit"));
    // 両方 0 の pane は「固定していない」— 空の固定枠を持ち越さない
    if frozen_rows > 0 || frozen_columns > 0 {
        sh.freeze = Some(book::FreezePane { frozen_rows, frozen_columns });
    }
}

/// **`<c>` がそこに置かれていたことだけを控える**([`Sheet::seen`])。
///
/// 値も書式も無いセル(`<c r="D1" s="0"/>`)は `cells` に入れない — 入れると
/// 「中身のある範囲」を意味する `extent` が狂う。だがシートの大きさとしては
/// 数える。**要素があるのは、書き手がそこまで書いたということ。**
///
/// 落とすと、呼ぶ側が正しく要求した範囲を「シートの外」と断ることになる。
pub(super) fn saw_cell(sh: &mut Sheet, p: Option<Pos>) {
    let Some(p) = p else { return };
    let (r, c) = sh.seen.unwrap_or((0, 0));
    sh.seen = Some((r.max(p.row + 1), c.max(p.col + 1)));
}

/// `<row r="3" ht="27.5" customHeight="1" outlineLevel="1" hidden="1">` —
/// 指定のある行だけ持つ(高さ・グループ化の深さ・畳み)。
pub(super) fn row_height(e: &quick_xml::events::BytesStart, sh: &mut Sheet) {
    let Some(r) = attr(e, "r").and_then(|v| v.parse::<u32>().ok()) else { return };
    if r < 1 {
        return;
    }
    let r0 = r - 1;
    // `ht` is the row height whether or not `customHeight` is set (ECMA-376
    // 18.3.1.73; decided 2026-09-24). A height without `customHeight` is
    // also noted, so that saving keeps it automatic
    if let Some(h) = attr(e, "ht").and_then(|v| v.parse::<f32>().ok()) {
        sh.row_height.insert(r0, h);
        if !matches!(attr(e, "customHeight").as_deref(), Some("1") | Some("true")) {
            sh.row_height_auto.insert(r0, h);
        }
    }
    if let Some(l) = attr(e, "outlineLevel").and_then(|v| v.parse::<u8>().ok()) {
        if l > 0 {
            sh.row_outline.insert(r0, l);
        }
    }
    if matches!(attr(e, "hidden").as_deref(), Some("1") | Some("true")) {
        sh.row_hidden.insert(r0);
    }
    // The style of the whole row (18.3.1.73: `s` is used when `customFormat` is set)
    if matches!(attr(e, "customFormat").as_deref(), Some("1") | Some("true")) {
        if let Some(x) = attr(e, "s").and_then(|v| v.parse::<u32>().ok()).filter(|x| *x > 0) {
            sh.row_xf.insert(r0, x);
        }
    }
    // **畳んである(アウトラインの「−」)。** hidden とは別で、
    // 畳んだ親の行そのものは見えている
    if matches!(attr(e, "collapsed").as_deref(), Some("1") | Some("true")) {
        sh.row_collapsed.insert(r0);
    }
}

/// `<col min="1" max="3" width="12.5"/>` — min..=max は1始まり。
///
/// 全列に近い指定(既定幅)は展開しない。1列ずつに割ると
/// 16,384 個の col になって保存が肥大する。
pub(super) fn col_width(e: &quick_xml::events::BytesStart, sh: &mut Sheet) {
    let g = |k: &str| attr(e, k).and_then(|v| v.parse::<f32>().ok());
    let (Some(min), Some(max)) = (g("min"), g("max")) else { return };
    // The style of the column (18.3.1.13). Style 0 is the default one
    if let Some(x) = attr(e, "style").and_then(|v| v.parse::<u32>().ok()).filter(|x| *x > 0) {
        if max - min > 1000.0 {
            sh.default_col_xf = Some(x);
        } else {
            for c in (min as u32)..=(max as u32) {
                if c >= 1 {
                    sh.col_xf.insert(c - 1, x);
                }
            }
        }
    }
    if let Some(w) = g("width") {
        // The width as written (digits of the default font); it becomes
        // millimetres once the whole workbook and its default font are read
        if max - min > 1000.0 {
            sh.default_col_xlsx = Some(w);
            return;
        }
        for c in (min as u32)..=(max as u32) {
            if c >= 1 {
                sh.col_xlsx.insert(c - 1, w);
            }
        }
    }
    // グループ化の深さと畳み(幅の指定が無い col でも来る)
    let level = attr(e, "outlineLevel").and_then(|v| v.parse::<u8>().ok()).unwrap_or(0);
    let hidden = matches!(attr(e, "hidden").as_deref(), Some("1") | Some("true"));
    // **畳んである(アウトラインの「−」)。** hidden とは別
    let collapsed = matches!(attr(e, "collapsed").as_deref(), Some("1") | Some("true"));
    if (level > 0 || hidden || collapsed) && max - min <= 1000.0 {
        for c in (min as u32)..=(max as u32) {
            if c >= 1 {
                if level > 0 {
                    sh.col_outline.insert(c - 1, level);
                }
                if hidden {
                    sh.col_hidden.insert(c - 1);
                }
                if collapsed {
                    sh.col_collapsed.insert(c - 1);
                }
            }
        }
    }
}

/// styles.xml の dxfs(条件付き書式の見た目)→ `CondLook` の列。
///
/// **飾りは三択。** `<b/>` は太字にする、`<b val="0"/>` は太字を外す、
/// 書いていなければ触らない。`val` の既定は true(xlsx の約束)なので、
/// 属性が無ければ Some(true)。
///
/// 下線 `<u/>` は `val="none"` のときだけ「外す」— `single`・`double` は
/// どれも「引く」に畳む(こちらは太さの別を持たない)
pub(super) fn parse_dxfs(xml: &str) -> Vec<book::CondLook> {
    use book::CondLook;
    let mut r = Reader::from_str(xml);
    let mut out: Vec<CondLook> = Vec::new();
    let mut buf = Vec::new();
    let (mut in_dxfs, mut in_dxf, mut in_font, mut in_fill) = (false, false, false, false);
    let mut cur = CondLook::default();
    loop {
        match r.read_event_into(&mut buf) {
            Ok(Event::Eof) | Err(_) => break,
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => match local(e.name().as_ref()) {
                b"dxfs" => in_dxfs = true,
                b"dxf" if in_dxfs => {
                    in_dxf = true;
                    cur = CondLook::default();
                }
                b"font" if in_dxf => in_font = true,
                b"fill" if in_dxf => in_fill = true,
                b"color" if in_font => {
                    cur.color = attr(&e, "rgb").map(|v| {
                        // 先頭の FF は 8桁(AARRGGBB)のときだけ透過(FFF2CC を壊さない)
                        if v.len() == 8 { v[2..].to_string() } else { v }
                    });
                }
                // 塗りの色は書き手によって置き場所が違う。
                //   LibreOffice  <patternFill><bgColor rgb="FFDDEBF7"/>
                //   openpyxl     <patternFill patternType="solid"><fgColor rgb="00DDEBF7"/>
                //   Excel        両方書き、片方は indexed="64"(rgb 無し)
                // **rgb を持っているほうを採る。** bgColor を先に見て、
                // それが rgb を持たないときだけ fgColor に落ちる
                b"bgColor" | b"fgColor" if in_fill => {
                    let c = attr(&e, "rgb").map(|v| {
                        if v.len() == 8 { v[2..].to_string() } else { v }
                    });
                    if c.is_some() && (local(e.name().as_ref()) == b"bgColor" || cur.fill.is_none()) {
                        cur.fill = c;
                    }
                }
                // 飾り。`val` が無ければ true(xlsx の既定)
                b"b" | b"i" | b"strike" if in_font => {
                    let on = attr(&e, "val").map(|v| v != "0" && v != "false").unwrap_or(true);
                    match local(e.name().as_ref()) {
                        b"b" => cur.bold = Some(on),
                        b"i" => cur.italic = Some(on),
                        _ => cur.strike = Some(on),
                    }
                }
                b"u" if in_font => {
                    // 太さの別(single/double/…)は持たない。none だけが「外す」
                    let on = attr(&e, "val").map(|v| v != "none").unwrap_or(true);
                    cur.underline = Some(on);
                }
                _ => {}
            },
            Ok(Event::End(e)) => match local(e.name().as_ref()) {
                b"dxfs" => in_dxfs = false,
                b"dxf" => {
                    if in_dxf {
                        out.push(std::mem::take(&mut cur));
                    }
                    in_dxf = false;
                }
                b"font" => in_font = false,
                b"fill" => in_fill = false,
                _ => {}
            },
            _ => {}
        }
        buf.clear();
    }
    out
}

/// _rels/*.rels → (Id, Type, Target, 外部か)
pub(super) fn parse_rels(xml: &str) -> Vec<(String, String, String, bool)> {
    let mut r = Reader::from_str(xml);
    let mut out = Vec::new();
    let mut buf = Vec::new();
    loop {
        match r.read_event_into(&mut buf) {
            Ok(Event::Eof) | Err(_) => break,
            Ok(Event::Start(e)) | Ok(Event::Empty(e))
                if local(e.name().as_ref()) == b"Relationship" =>
            {
                out.push((
                    attr(&e, "Id").unwrap_or_default(),
                    attr(&e, "Type").unwrap_or_default(),
                    attr_un(&e, "Target").unwrap_or_default(),
                    attr(&e, "TargetMode").as_deref() == Some("External"),
                ));
            }
            _ => {}
        }
        buf.clear();
    }
    out
}

/// The `a:graphicData@uri` of a SmartArt frame (ECMA-376 Part 1 21.4.2.22 relIds).
const DIAGRAM_URI: &str = "http://schemas.openxmlformats.org/drawingml/2006/diagram";

/// The relationship id of the laid-out drawing, from the data part's
/// `dsp:dataModelExt@relId` (MS-ODRAWXML dataModelExt; schema in 5.6). The id names a
/// relationship of the part that holds the frame.
pub(super) fn diagram_drawing_rel_id(data_xml: &str) -> Option<String> {
    let mut r = Reader::from_str(data_xml);
    let mut buf = Vec::new();
    loop {
        match r.read_event_into(&mut buf) {
            Ok(Event::Eof) | Err(_) => return None,
            Ok(Event::Empty(e)) | Ok(Event::Start(e))
                if local(e.name().as_ref()) == b"dataModelExt" =>
            {
                return attr(&e, "relId");
            }
            _ => {}
        }
        buf.clear();
    }
}

/// A group's transform for the shapes inside it: `world = a * child + b` on each axis
/// (ECMA-376 20.1.7.6 xfrm: `a:off`/`a:ext` place the group, `a:chOff`/`a:chExt` are the
/// coordinates of its children)
#[derive(Clone, Copy)]
struct GroupXf {
    ax: f64,
    bx: f64,
    ay: f64,
    by: f64,
}

impl GroupXf {
    const ID: GroupXf = GroupXf { ax: 1.0, bx: 0.0, ay: 1.0, by: 0.0 };

    /// The transform of a child group whose own `a:xfrm` holds `v` = (off, ext, chOff, chExt),
    /// inside the group `self`
    fn inside(&self, v: [f64; 8]) -> GroupXf {
        let [ox, oy, w, h, cox, coy, cw, ch] = v;
        let cw = if cw > 0.0 { cw } else { w.max(1.0) };
        let ch = if ch > 0.0 { ch } else { h.max(1.0) };
        let (sx, sy) = (w / cw, h / ch);
        GroupXf {
            ax: self.ax * sx,
            bx: self.ax * ox + self.bx - cox * self.ax * sx,
            ay: self.ay * sy,
            by: self.ay * oy + self.by - coy * self.ay * sy,
        }
    }
}

/// The shapes of a diagram drawing part (`dsp:drawing`, MS-ODRAWXML 2.1.3; schema in 5.6),
/// as (x, y, cx, cy in EMU relative to the frame, shape). Each `dsp:sp` is
/// read by the code that reads an `xdr:sp`, so the result is the same book
/// shape: the `dsp:sp` is wrapped in a synthetic one-cell anchor at its own
/// offset. `dsp:txXfrm` (the text rectangle) is cut out first, since it would be
/// read as the shape's rotation. `dsp:style` stays: the reader takes the text colour
/// from its `fontRef`, and a fill or line colour only when the shape's own `spPr` says
/// none. A shape inside a `dsp:grpSp` is moved and scaled by the group's transform.
pub(super) fn parse_diagram_drawing(
    xml: &str,
    theme: &[String],
) -> Vec<(i64, i64, i64, i64, book::SheetShape)> {
    // Byte ranges of the outermost `sp` elements, with the transform of the groups around each
    let mut r = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut spans: Vec<(usize, usize, GroupXf)> = Vec::new();
    let mut depth = 0u32;
    let mut begin = 0usize;
    let mut last = 0usize;
    // the groups open now: their transform (once their `grpSpPr` is read) and, while it is
    // being read, the numbers of the `a:xfrm`
    let mut groups: Vec<GroupXf> = Vec::new();
    let mut pending: Option<[f64; 8]> = None;
    let mut in_grp_pr = false;
    loop {
        let before = last;
        let ev = next_leaf(&mut r, &mut buf, &[b"t"]);
        last = r.buffer_position() as usize;
        match ev {
            Ok(Event::Eof) | Err(_) => break,
            Ok(Event::Start(e)) if depth == 0 && local(e.name().as_ref()) == b"grpSp" => {
                let outer = groups.last().copied().unwrap_or(GroupXf::ID);
                groups.push(outer);
            }
            Ok(Event::Start(e)) if depth == 0 && local(e.name().as_ref()) == b"grpSpPr" => {
                in_grp_pr = true;
                pending = Some([0.0; 8]);
            }
            Ok(Event::Empty(e)) | Ok(Event::Start(e)) if in_grp_pr => {
                let n = |k: &str| attr(&e, k).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
                if let Some(v) = pending.as_mut() {
                    match local(e.name().as_ref()) {
                        b"off" => (v[0], v[1]) = (n("x"), n("y")),
                        b"ext" => (v[2], v[3]) = (n("cx"), n("cy")),
                        b"chOff" => (v[4], v[5]) = (n("x"), n("y")),
                        b"chExt" => (v[6], v[7]) = (n("cx"), n("cy")),
                        _ => {}
                    }
                }
            }
            Ok(Event::End(e)) if local(e.name().as_ref()) == b"grpSpPr" && in_grp_pr => {
                in_grp_pr = false;
                if let (Some(v), true) = (pending.take(), !groups.is_empty()) {
                    // the group started with its parent's transform; now it has its own
                    let n = groups.len();
                    let parent = if n >= 2 { groups[n - 2] } else { GroupXf::ID };
                    groups[n - 1] = parent.inside(v);
                }
            }
            Ok(Event::End(e)) if depth == 0 && local(e.name().as_ref()) == b"grpSp" => {
                groups.pop();
            }
            Ok(Event::Start(e)) if local(e.name().as_ref()) == b"sp" => {
                if depth == 0 {
                    begin = before;
                }
                depth += 1;
            }
            Ok(Event::End(e)) if local(e.name().as_ref()) == b"sp" && depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    spans.push((begin, last, groups.last().copied().unwrap_or(GroupXf::ID)));
                }
            }
            _ => {}
        }
        buf.clear();
    }
    let mut wrapped = String::new();
    for (a, b, gx) in spans {
        let sp = strip_elements(&xml[a..b], &[b"txXfrm"]);
        // The shape's own offset and extent (the first a:off and a:ext)
        let (mut off, mut ext) = (None::<(i64, i64)>, None::<(i64, i64)>);
        let mut r = Reader::from_str(&sp);
        let mut buf = Vec::new();
        loop {
            match r.read_event_into(&mut buf) {
                Ok(Event::Eof) | Err(_) => break,
                Ok(Event::Empty(e)) | Ok(Event::Start(e)) => match local(e.name().as_ref()) {
                    b"off" if off.is_none() => {
                        off = Some((
                            attr(&e, "x").and_then(|v| v.parse().ok()).unwrap_or(0),
                            attr(&e, "y").and_then(|v| v.parse().ok()).unwrap_or(0),
                        ));
                    }
                    b"ext" if ext.is_none() => {
                        ext = attr(&e, "cx").zip(attr(&e, "cy")).and_then(|(x, y)| {
                            Some((x.parse().ok()?, y.parse().ok()?))
                        });
                    }
                    _ => {}
                },
                _ => {}
            }
            buf.clear();
        }
        let (Some((x, y)), Some((cx, cy))) = (off, ext) else { continue };
        let (x, y) = ((gx.ax * x as f64 + gx.bx).round() as i64, (gx.ay * y as f64 + gx.by).round() as i64);
        let (cx, cy) = ((gx.ax * cx as f64).round() as i64, (gx.ay * cy as f64).round() as i64);
        wrapped.push_str(&format!(
            "<oneCellAnchor><from><col>0</col><colOff>{x}</colOff><row>0</row><rowOff>{y}</rowOff></from><ext cx=\"{cx}\" cy=\"{cy}\"/>{sp}</oneCellAnchor>"
        ));
    }
    let doc = format!("<wsDr>{wrapped}</wsDr>");
    parse_drawing_anchors_with(&doc, theme)
        .into_iter()
        .filter_map(|(_, x, y, cx, cy, k)| match k {
            // (a diagram gives the box before the turn, an anchor the one after it)
            DrawKind::Shape(sp) if book::SheetShape::lies(sp.rot) => Some((x - (cy - cx) / 2, y - (cx - cy) / 2, cx, cy, *sp)),
            DrawKind::Shape(sp) => Some((x, y, cx, cy, *sp)),
            _ => None,
        })
        .collect()
}

/// `xml` without the elements whose local name is in `names` (with content)
fn strip_elements(xml: &str, names: &[&[u8]]) -> String {
    let mut r = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut out = String::new();
    let mut last = 0usize;
    let mut from = 0usize;
    loop {
        let before = last;
        let ev = r.read_event_into(&mut buf);
        last = r.buffer_position() as usize;
        match ev {
            Ok(Event::Eof) | Err(_) => break,
            Ok(Event::Start(e)) if names.contains(&local(e.name().as_ref())) => {
                out.push_str(&xml[from..before]);
                let name = e.name().to_owned();
                let _ = r.read_to_end_into(name, &mut Vec::new());
                last = r.buffer_position() as usize;
                from = last;
            }
            Ok(Event::Empty(e)) if names.contains(&local(e.name().as_ref())) => {
                out.push_str(&xml[from..before]);
                from = last;
            }
            _ => {}
        }
        buf.clear();
    }
    out.push_str(&xml[from..]);
    out
}

/// xl/worksheets/ からの相対の的を zip の中の道に直す("../comments1.xml" → "xl/comments1.xml")。
/// drawing のアンカーの中身(画像か図形か)。
pub(super) enum DrawKind {
    /// 画像(r:embed)
    Image(String),
    /// 図形。中身(種類・色・文字・回転・線幅…)は詰めてあり、
    /// 置き場所と大きさ(at / width / height / dx / dy)は受け手が埋める
    Shape(Box<book::SheetShape>),
    /// A chart frame, with the relationship id of its chart part. Line and area
    /// charts are read into display shapes (`chart_read`); other types are reported
    /// as not shown. A save carries the original drawing and chart parts over.
    Chart(String, Option<(Pos, f32, f32)>),
    /// **SmartArt** (a `graphicFrame` whose `a:graphicData` is a diagram,
    /// MS-ODRAWXML 2.1.3). Holds the `r:dm` relationship id of the data part,
    /// which names the laid-out result. It is not a chart.
    SmartArt(String),
    /// **数式**(テキストボックスの中の OMML)。中身は LaTeX に直した原文で、
    /// 絵にするのは受け手です。docx と同じ道([`typeset::omml`])を通ります
    Math(String),
}

/// drawing(xl/drawings/drawingN.xml)から、画像と図形のアンカーを拾う。
/// 返すのは (置き場所のセル, 幅EMU, 高さEMU, 中身)。
/// `xl/tables/tableN.xml` を読む。範囲が読めなければ None(黙って作らない)。
pub(super) fn parse_table(xml: &str) -> Option<book::TableDef> {
    let attr_of = |elem: &str, key: &str| -> Option<String> {
        let i = xml.find(&format!("<{elem}"))?;
        let rest = &xml[i..];
        let e = rest.find('>')?;
        let tag = &rest[..e];
        let k = format!("{key}=\"");
        let a = tag.find(&k)? + k.len();
        let b = tag[a..].find('"')? + a;
        Some(tag[a..b].to_string())
    };
    let r = attr_of("table", "ref")?;
    let (a, b) = match r.split_once(':') {
        Some((x, y)) => (Pos::parse(x)?, Pos::parse(y)?),
        None => {
            let p = Pos::parse(&r)?;
            (p, p)
        }
    };
    let num = |elem: &str, k: &str, d: u32| -> u32 {
        attr_of(elem, k).and_then(|v| v.parse().ok()).unwrap_or(d)
    };
    let on = |k: &str| -> bool {
        matches!(attr_of("tableStyleInfo", k).as_deref(), Some("1") | Some("true"))
    };
    Some(book::TableDef {
        name: attr_of("table", "displayName")
            .or_else(|| attr_of("table", "name"))
            .unwrap_or_else(|| "テーブル".into()),
        // **`table/@name` と `tableStyleInfo/@name` は別物。** 前者は
        // `Table1` のような識別子、後者は `TableStyleMedium2` のような見た目
        // A table the file gives no style name is drawn without a style, as
        // Excel 16.0.20430 draws it; held as an empty name, apart from a new
        // table of officework's (`None`). ECMA-376 18.5.1.5 says nothing of
        // an absent name (2026-10-16, the invoice template of Excel's gallery)
        style: Some(attr_of("tableStyleInfo", "name").unwrap_or_default()),
        a,
        b,
        header: num("table", "headerRowCount", 1) > 0,
        totals: num("table", "totalsRowCount", 0) > 0,
        banded_rows: on("showRowStripes"),
        banded_cols: on("showColumnStripes"),
        first_col: on("showFirstColumn"),
        last_col: on("showLastColumn"),
        filter: xml.contains("<autoFilter"),
        total_keep: Vec::new(),
        col_names: Vec::new(),
    })
    .map(|mut t| {
        // With no header row the names are only in the table part
        if !t.header {
            let mut rest = xml;
            while let Some(i) = rest.find("<tableColumn ") {
                let r = &rest[i..];
                let Some(e) = r.find('>') else { break };
                let tag = &r[..e];
                let nm = tag.find(" name=\"").and_then(|a| {
                    let a = a + " name=\"".len();
                    tag[a..].find('"').map(|b| unesc(&tag[a..a + b]))
                });
                t.col_names.push(nm.unwrap_or_default());
                rest = &r[e..];
            }
        }
        // Excel keeps the function and the label of a column while the total row is off
        // (18.5.1.3 `totalsRowFunction`, `totalsRowLabel`, `totalsRowFormula`): they are held
        // so that showing the row again puts them back
        if !t.totals {
            t.total_keep = table_total_defaults(xml, &t);
        }
        t
    })
}

/// The attributes of a start tag (`<name a="1" b="2">`), unprefixed ones only, as written
fn tag_attrs(tag: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = tag.trim_start_matches('<');
    rest = rest.trim_start_matches(|c: char| !c.is_whitespace()).trim_start();
    while let Some(eq) = rest.find("=\"") {
        let key = rest[..eq].trim().trim_start_matches('/');
        let after = &rest[eq + 2..];
        let Some(end) = after.find('"') else { break };
        if !key.contains(':') && key != "xmlns" && !key.is_empty() && !key.contains(char::is_whitespace) {
            out.push((key.to_string(), after[..end].to_string()));
        }
        rest = after[end + 1..].trim_start();
    }
    out
}

/// A piece of a part carried as text loses the attributes of the revision namespaces
/// (`xr:uid`, `xr2:uid`, `x14ac:dyDescent`): the root of the part declares them, and the piece
/// is written into a part that does not
pub(super) fn strip_rev_attrs(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    'outer: while let Some(i) = rest.find(" x") {
        let after = &rest[i + 1..];
        for p in ["xr:", "xr2:", "xr3:", "xr6:", "xr10:", "x14ac:"] {
            if after.starts_with(p) {
                if let Some(eq) = after.find("=\"") {
                    if let Some(q) = after[eq + 2..].find('"') {
                        out.push_str(&rest[..i]);
                        rest = &after[eq + 2 + q + 1..];
                        continue 'outer;
                    }
                }
            }
        }
        out.push_str(&rest[..i + 2]);
        rest = &rest[i + 2..];
    }
    out.push_str(rest);
    out
}

/// The end of the element `name` that starts at `at` (a self-closed one, or up to its end tag)
fn element_end(xml: &str, at: usize, name: &str) -> usize {
    let Some(gt) = xml[at..].find('>').map(|g| at + g) else { return xml.len() };
    if xml[..gt].ends_with('/') {
        return gt + 1;
    }
    let close = format!("</{name}>");
    xml[gt..].find(&close).map(|c| gt + c + close.len()).unwrap_or(xml.len())
}

/// What the table part holds that the model does not read (see [`book::TableKeep`])
pub(super) fn parse_table_keep(xml: &str) -> book::TableKeep {
    // Attributes the writer makes itself
    const OWN_TABLE: [&str; 6] = ["id", "name", "displayName", "ref", "headerRowCount", "totalsRowCount"];
    const OWN_COL: [&str; 4] = ["id", "name", "totalsRowFunction", "totalsRowLabel"];
    let mut k = book::TableKeep::default();
    let tag = |from: usize| -> &str {
        let e = xml[from..].find('>').map(|e| from + e + 1).unwrap_or(xml.len());
        &xml[from..e]
    };
    if let Some(i) = xml.find("<table ") {
        k.attrs = tag_attrs(tag(i)).into_iter().filter(|(a, _)| !OWN_TABLE.contains(&a.as_str())).collect();
    }
    let mut rest = xml;
    while let Some(i) = rest.find("<tableColumn ") {
        let r = &rest[i..];
        let Some(e) = r.find('>') else { break };
        let head = &r[..=e];
        let attrs = tag_attrs(head);
        let name = attrs.iter().find(|(a, _)| a == "name").map(|(_, v)| unesc(v)).unwrap_or_default();
        let (body, next) = if head.ends_with("/>") {
            ("", e + 1)
        } else {
            let z = r.find("</tableColumn>").unwrap_or(r.len());
            (&r[e + 1..z], z)
        };
        let mut kids = String::new();
        for el in ["calculatedColumnFormula", "xmlColumnPr"] {
            if let Some(a) = body.find(&format!("<{el}")) {
                let b = element_end(body, a, el);
                kids.push_str(&strip_rev_attrs(&body[a..b]));
            }
        }
        let extra: Vec<(String, String)> = attrs.into_iter().filter(|(a, _)| !OWN_COL.contains(&a.as_str())).collect();
        k.cols.push((name, extra, kids));
        rest = &r[next..];
    }
    // `sortState` as a child of `table` (it follows `autoFilter`; one inside `autoFilter` is
    // read with the filter)
    let inside_filter = |at: usize| -> bool {
        match (xml.find("<autoFilter"), xml.find("</autoFilter>")) {
            (Some(a), Some(z)) => a < at && at < z,
            _ => false,
        }
    };
    let mut from = 0;
    while let Some(a) = xml[from..].find("<sortState") {
        let a = from + a;
        if !inside_filter(a) {
            k.sort_state = strip_rev_attrs(&xml[a..element_end(xml, a, "sortState")]);
            break;
        }
        from = a + 1;
    }
    // Buttons: a `filterColumn` with no criteria inside (it is self-closed)
    let mut rest = xml;
    while let Some(i) = rest.find("<filterColumn ") {
        let r = &rest[i..];
        let Some(e) = r.find('>') else { break };
        if r[..=e].ends_with("/>") {
            k.filter_buttons.push_str(&strip_rev_attrs(&r[..=e]));
        }
        rest = &r[e..];
    }
    // The extension list of the table: the one that closes right before `</table>`
    if xml.trim_end().ends_with("</extLst></table>") {
        if let Some(a) = xml.rfind("<extLst") {
            k.ext = strip_rev_attrs(&xml[a..xml.rfind("</table>").unwrap_or(xml.len())]);
        }
    }
    k
}

/// SUBTOTAL function number of a `totalsRowFunction` (ST_TotalsRowFunction)
pub(super) fn total_fn_code(name: &str) -> Option<u32> {
    Some(match name {
        "sum" => 109,
        "average" => 101,
        "count" => 103,
        "countNums" => 102,
        "max" => 104,
        "min" => 105,
        "stdDev" => 107,
        "var" => 110,
        _ => return None,
    })
}

/// What each column of the table puts in its total row, from the `tableColumn` elements
fn table_total_defaults(xml: &str, t: &book::TableDef) -> Vec<Option<String>> {
    let mut out: Vec<Option<String>> = Vec::new();
    let from = t.a.row + u32::from(t.header);
    let mut rest = xml;
    let mut ci = 0u32;
    while let Some(i) = rest.find("<tableColumn ") {
        let r = &rest[i..];
        let Some(e) = r.find('>') else { break };
        let tag = &r[..e];
        let self_closed = tag.ends_with('/');
        let body_end = if self_closed { e } else { r.find("</tableColumn>").unwrap_or(r.len()) };
        let body = &r[e..body_end.max(e)];
        let get = |k: &str| -> Option<String> {
            let key = format!(" {k}=\"");
            let a = tag.find(&key)? + key.len();
            let b = tag[a..].find('"')? + a;
            Some(unesc(&tag[a..b]))
        };
        let col = Pos::new(from, t.a.col + ci).a1();
        let col_letters: String = col.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
        let range = format!("{col_letters}{}:{col_letters}{}", from + 1, t.b.row + 1);
        let item = match (get("totalsRowFunction").as_deref(), get("totalsRowLabel")) {
            (Some("custom"), _) => body
                .find("<totalsRowFormula")
                .and_then(|a| body[a..].find('>').map(|g| a + g + 1))
                .and_then(|a| body[a..].find("</totalsRowFormula>").map(|b| unesc(&body[a..a + b])))
                .map(|f| format!("={}", f.trim_start_matches('='))),
            (Some(f), _) if total_fn_code(f).is_some() => Some(format!("=SUBTOTAL({},{range})", total_fn_code(f).unwrap_or(109))),
            (_, Some(l)) if !l.is_empty() => Some(l),
            _ => None,
        };
        out.push(item);
        ci += 1;
        rest = &r[e..];
    }
    if out.iter().all(|x| x.is_none()) { Vec::new() } else { out }
}

/// xlsx `customFilter@operator` / ECMA-376 18.18.31 ST_FilterOperator, with the `*` patterns
/// of a text condition turned into the kinds of [`book::FilterOp`].
fn custom_cond(op: &str, val: &str) -> (book::FilterOp, String) {
    use book::FilterOp as O;
    let plain = |v: &str| v.replace("~*", "*").replace("~?", "?");
    let base = match op {
        "notEqual" => O::Ne,
        "greaterThan" => O::Gt,
        "greaterThanOrEqual" => O::Ge,
        "lessThan" => O::Lt,
        "lessThanOrEqual" => O::Le,
        _ => O::Eq,
    };
    if !matches!(base, O::Eq | O::Ne) {
        return (base, val.to_string());
    }
    let (starts, ends) = (val.starts_with('*') && val.len() > 1, val.ends_with('*') && !val.ends_with("~*") && val.len() > 1);
    let core = |a: usize, b: usize| &val[a..val.len() - b];
    let eq = base == O::Eq;
    // Excel writes "begins with" as `abc*`, "ends with" as `*abc`, "contains" as `*abc*`
    // (and the negations with notEqual)
    if starts && ends && val.len() > 2 && !core(1, 1).contains('*') {
        return (if eq { O::Contains } else { O::NotContains }, plain(core(1, 1)));
    }
    if ends && !starts && !core(0, 1).contains('*') {
        return (if eq { O::Begins } else { O::NotBegins }, plain(core(0, 1)));
    }
    if starts && !ends && !core(1, 0).contains('*') {
        return (if eq { O::Ends } else { O::NotEnds }, plain(core(1, 0)));
    }
    (base, val.to_string())
}

/// Reads the `<autoFilter>` of a worksheet or a table (ECMA-376 18.3.1.2): its range, the
/// filter of each column, and a `sortState` inside it. `dxfs` give the colour of a
/// `colorFilter`. `visible_values` gives a column's values in the rows the file shows, which a
/// column filtered by date groups keeps (as plain values). Returns `None` without an
/// `autoFilter` with a readable range.
pub(super) fn parse_auto_filter(
    xml: &str,
    dxfs: &[book::CondLook],
    visible_values: &dyn Fn(u32) -> Vec<String>,
    rep: &mut Report,
) -> Option<book::SheetFilter> {
    use book::{FilterCrit, FilterOp};
    let start = xml.find("<autoFilter")?;
    // The element is closed by `/>` or by `</autoFilter>` (a prefix is not used by writers)
    let head_end = xml[start..].find('>')? + start;
    let frag = if xml[..head_end].ends_with('/') {
        &xml[start..=head_end]
    } else {
        let e = xml[head_end..].find("</autoFilter>")? + head_end + "</autoFilter>".len();
        &xml[start..e]
    };
    let mut r = Reader::from_str(frag);
    let mut buf = Vec::new();
    let (mut a, mut b) = (None, None);
    let mut cols: Vec<book::FilterCol> = Vec::new();
    // The column being read
    let mut cur: Option<u32> = None;
    let mut shown: Vec<String> = Vec::new();
    let mut blank = false;
    let mut date_groups = false;
    let mut conds: Vec<(book::FilterOp, String)> = Vec::new();
    let mut and = false;
    let mut crit: Option<FilterCrit> = None;
    loop {
        match r.read_event_into(&mut buf) {
            Ok(Event::Eof) | Err(_) => break,
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => match local(e.name().as_ref()) {
                b"autoFilter" => {
                    let rf = attr(&e, "ref")?;
                    let (x, y) = rf.split_once(':').unwrap_or((&rf, &rf));
                    a = Pos::parse(x);
                    b = Pos::parse(y);
                }
                b"filterColumn" => {
                    let id: u32 = attr(&e, "colId").and_then(|v| v.parse().ok()).unwrap_or(0);
                    cur = Some(a.map(|p| p.col).unwrap_or(0) + id);
                    shown.clear();
                    blank = false;
                    date_groups = false;
                    conds.clear();
                    and = false;
                    crit = None;
                }
                b"filters" => blank = attr(&e, "blank").as_deref() == Some("1"),
                b"filter" => {
                    if let Some(v) = attr_un(&e, "val") {
                        shown.push(v);
                    }
                }
                b"dateGroupItem" => date_groups = true,
                b"customFilters" => and = attr(&e, "and").as_deref() == Some("1"),
                b"customFilter" => {
                    let op = attr(&e, "operator").unwrap_or_else(|| "equal".into());
                    conds.push(custom_cond(&op, &attr_un(&e, "val").unwrap_or_default()));
                }
                b"top10" => {
                    crit = Some(FilterCrit::Top10 {
                        top: attr(&e, "top").as_deref() != Some("0"),
                        count: attr(&e, "val").and_then(|v| v.parse::<f64>().ok()).unwrap_or(10.0) as u32,
                        percent: attr(&e, "percent").as_deref() == Some("1"),
                    });
                }
                b"dynamicFilter" => {
                    crit = match attr(&e, "type").as_deref() {
                        Some("aboveAverage") => Some(FilterCrit::Average { above: true }),
                        Some("belowAverage") => Some(FilterCrit::Average { above: false }),
                        _ => {
                            rep.note("AutoFilter by a date period (kept as the rows it hides)");
                            None
                        }
                    };
                }
                b"colorFilter" => {
                    let font = attr(&e, "cellColor").as_deref() == Some("0");
                    let look = attr(&e, "dxfId").and_then(|v| v.parse::<usize>().ok()).and_then(|i| dxfs.get(i));
                    let rgb = look.and_then(|l| if font { l.color.clone() } else { l.fill.clone() });
                    crit = Some(FilterCrit::Color { font, rgb });
                }
                b"sortState" | b"sortCondition" => {}
                _ => {}
            },
            Ok(Event::End(e)) if local(e.name().as_ref()) == b"filterColumn" => {
                {
                    if let Some(col) = cur.take() {
                        let c = if let Some(c) = crit.take() {
                            Some(c)
                        } else if !conds.is_empty() {
                            Some(FilterCrit::Custom {
                                a: conds[0].clone(),
                                b: conds.get(1).cloned(),
                                and,
                            })
                        } else if date_groups {
                            Some(FilterCrit::Values { shown: visible_values(col), blank: false })
                        } else if !shown.is_empty() || blank {
                            Some(FilterCrit::Values { shown: std::mem::take(&mut shown), blank })
                        } else {
                            None
                        };
                        if let Some(crit) = c {
                            cols.push(book::FilterCol { col, crit });
                        }
                    }
                }
            }
            _ => {}
        }
        buf.clear();
    }
    let _ = FilterOp::Eq;
    // A self-closed `filterColumn` (no body) carries no condition
    Some(book::SheetFilter { a: a?, b: b?, cols, sort: parse_sort_state(xml) })
}

/// The values of a column in the rows of the sheet that the file shows (not hidden).
fn visible_filter_values(sh: &Sheet, col: u32, range: Option<(u32, u32)>) -> Vec<String> {
    let (lo, hi) = range.unwrap_or((0, u32::MAX));
    let mut out: Vec<String> = Vec::new();
    for (p, c) in sh.cells.range(Pos::new(lo, 0)..=Pos::new(hi, u32::MAX)) {
        if p.col == col && !sh.row_hidden.contains(&p.row) {
            let v = c.value.display();
            if !v.is_empty() && !out.contains(&v) {
                out.push(v);
            }
        }
    }
    out
}

/// The rows a filter with conditions hides are the filter's, not manual hiding: they leave
/// `row_hidden` (the file writes them again from the criteria).
fn take_filter_rows(sh: &mut Sheet, f: &book::SheetFilter) {
    if f.cols.is_empty() {
        return;
    }
    let rows: Vec<u32> = sh.row_hidden.range(f.a.row + 1..=f.b.row).copied().collect();
    for r in rows {
        sh.row_hidden.remove(&r);
        sh.filter_hidden.insert(r);
    }
}

/// Reads the first `<sortState>` of a worksheet or table (ECMA-376 18.3.1.92).
pub(super) fn parse_sort_state(xml: &str) -> Option<book::SortState> {
    let start = xml.find("<sortState")?;
    let end = xml[start..].find("</sortState>").map(|i| i + start + "</sortState>".len()).or_else(|| {
        let h = xml[start..].find('>')? + start;
        xml[..h].ends_with('/').then_some(h + 1)
    })?;
    let mut r = Reader::from_str(&xml[start..end]);
    let mut buf = Vec::new();
    let (mut a, mut b) = (None, None);
    let (mut case_sensitive, mut by_row) = (false, false);
    let mut keys: Vec<book::SortKey> = Vec::new();
    loop {
        match r.read_event_into(&mut buf) {
            Ok(Event::Eof) | Err(_) => break,
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => match local(e.name().as_ref()) {
                b"sortState" => {
                    let rf = attr(&e, "ref")?;
                    let (x, y) = rf.split_once(':').unwrap_or((&rf, &rf));
                    a = Pos::parse(x);
                    b = Pos::parse(y);
                    case_sensitive = attr(&e, "caseSensitive").as_deref() == Some("1");
                    by_row = attr(&e, "columnSort").as_deref() == Some("1");
                }
                b"sortCondition" => {
                    // Sorting by colour or icon has no key of values: not kept
                    let by_value = attr(&e, "sortBy").as_deref().is_none_or(|v| v == "value");
                    let rf = attr(&e, "ref").unwrap_or_default();
                    if let (true, Some(p)) = (by_value, Pos::parse(rf.split(':').next().unwrap_or(""))) {
                        keys.push(book::SortKey {
                            index: if by_row { p.row } else { p.col },
                            desc: attr(&e, "descending").as_deref() == Some("1"),
                        });
                    }
                }
                _ => {}
            },
            _ => {}
        }
        buf.clear();
    }
    if keys.is_empty() {
        return None;
    }
    Some(book::SortState { a: a?, b: b?, keys, case_sensitive, by_row })
}

/// テキストボックスの組み方を1つの要素から拾う(`bodyPr` / `pPr` / `rPr` /
/// 箇条書きの印)。**Start と Empty の両方から呼ぶ**ので1箇所にまとめた。
pub(super) fn text_fmt_attr(e: &BytesStart, tf: &mut book::TextFmt) {
    match local(e.name().as_ref()) {
        b"bodyPr" => {
            tf.anchor = match attr(e, "anchor").as_deref() {
                Some("ctr") => book::TextAnchor::Middle,
                Some("b") => book::TextAnchor::Bottom,
                _ => book::TextAnchor::Top,
            };
            // `eaVert` keeps East Asian letters upright; every other direction is shown as text
            // turned by 90 degrees (ECMA-376 20.1.10.83)
            let vert = attr(e, "vert").unwrap_or_default();
            tf.upright = vert == "eaVert";
            tf.vertical = !tf.upright && !matches!(vert.as_str(), "" | "horz");
            // **箱の内側の余白**(EMU。2026-08-31 発注者)。書いていなければ
            // DrawingML の既定(左右 0.1in・上下 0.05in)のままです
            let emu = |k: &str| {
                attr(e, k)
                    .and_then(|v| v.parse::<f32>().ok())
                    .map(|v| v / 914400.0 * 25.4)
            };
            let m = &mut tf.ins_mm;
            m.0 = emu("lIns").unwrap_or(m.0);
            m.1 = emu("rIns").unwrap_or(m.1);
            m.2 = emu("tIns").unwrap_or(m.2);
            m.3 = emu("bIns").unwrap_or(m.3);
        }
        b"pPr" => {
            tf.align = match attr(e, "algn").as_deref() {
                Some("ctr") => book::HAlign::Center,
                Some("r") => book::HAlign::Right,
                Some("just") => book::HAlign::Justify,
                _ => book::HAlign::General,
            };
        }
        b"buChar" => tf.bullet = Some(false),
        b"buAutoNum" => tf.bullet = Some(true),
        b"buNone" => tf.bullet = None,
        b"rPr" => {
            tf.strike = attr(e, "strike").is_some_and(|v| v != "noStrike");
            tf.bold = attr(e, "b").is_some_and(|v| v == "1" || v == "true");
            // baseline は千分率。正が上付き、負が下付き
            let base = attr(e, "baseline").and_then(|v| v.parse::<i32>().ok());
            tf.sup = base.is_some_and(|b| b > 0);
            tf.sub = base.is_some_and(|b| b < 0);
            // 字の大きさは 100分の1pt。既定(11pt)は持ちません —
            // 持つと、触っていない図形まで大きさを書いたことになります
            tf.size_pt = attr(e, "sz")
                .and_then(|v| v.parse::<f32>().ok())
                .map(|v| v / 100.0)
                .filter(|v| (*v - 11.0).abs() > 0.01);
        }
        _ => {}
    }
}

/// Puts the paragraphs and runs read from a shape's text together (see `shaperuns::resolve`).
/// `tfmt` takes the look of the whole text; returns the paragraphs when some differ from it.
fn finish_runs(
    tfmt: &mut book::TextFmt,
    base: Option<book::TextFmt>,
    raw: Vec<super::shaperuns::RawPara>,
    text: Option<&str>,
) -> Option<Vec<book::ShapePara>> {
    let mut whole = base?;
    let paras = super::shaperuns::resolve(&mut whole, raw);
    // Only the look of the letters and paragraphs comes from the runs; the box keeps its own
    tfmt.bold = whole.bold;
    tfmt.strike = whole.strike;
    tfmt.size_pt = whole.size_pt;
    tfmt.color = whole.color;
    tfmt.font = whole.font;
    tfmt.sup = whole.sup;
    tfmt.sub = whole.sub;
    tfmt.align = whole.align;
    tfmt.bullet = whole.bullet;
    let paras = paras?;
    (book::paras_text(&paras) == text?).then_some(paras)
}

/// The text of a text box: its paragraphs joined with line breaks, without
/// the break after the last one. None when there is nothing but breaks.
fn box_text(t: &str) -> Option<String> {
    let t = t.strip_suffix('\n').unwrap_or(t);
    (!t.trim().is_empty()).then(|| t.to_string())
}

/// The RRGGBB a DrawingML colour element starts from: `srgbClr@val`,
/// `sysClr@lastClr`, or the theme colour a `schemeClr@val` names.
fn dml_base(e: &quick_xml::events::BytesStart, theme: &[String]) -> Option<String> {
    match local(e.name().as_ref()) {
        b"srgbClr" => attr(e, "val"),
        b"sysClr" => attr(e, "lastClr"),
        b"schemeClr" => {
            let i = book::theme::scheme_index(&attr(e, "val")?)? as usize;
            theme.get(i).cloned()
        }
        _ => None,
    }
}

#[cfg(test)]
pub(super) fn parse_drawing_anchors(xml: &str) -> Vec<(Pos, i64, i64, i64, i64, DrawKind)> {
    let office: Vec<String> = book::theme::OFFICE.iter().map(|s| s.to_string()).collect();
    parse_drawing_anchors_with(xml, &office)
}

/// [`parse_drawing_anchors`] with the workbook's theme colours, which a
/// shape's `a:schemeClr` refers to (in the order of `book::theme::resolve`)
pub(super) fn parse_drawing_anchors_with(
    xml: &str,
    theme: &[String],
) -> Vec<(Pos, i64, i64, i64, i64, DrawKind)> {
    parse_drawing_anchors_spans(xml, theme).0
}

/// [`parse_drawing_anchors_with`] and, for each item, the byte range of the anchor element
/// of the drawing part that it came from (the items of a group share one range)
#[allow(clippy::type_complexity)]
pub(super) fn parse_drawing_anchors_spans(
    xml: &str,
    theme: &[String],
) -> (Vec<(Pos, i64, i64, i64, i64, DrawKind)>, Vec<(usize, usize)>) {
    let mut anchor_start = 0usize;
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut r = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut out = Vec::new();
    // **数式(OMML)。** Excel はテキストボックスの中に
    // `<mc:AlternateContent><mc:Choice><a14:m>` として書きます。
    // 読み飛ばさないと、中の `m:t` が図形の文字に混ざります
    let mut math: Option<String> = None;
    // その数式の代わりの字(`mc:Fallback`)も読み飛ばす印。
    // 数式を採った所の分だけ落とします — 他の `mc:Fallback` は要ります
    let mut fallback_wo_tobasu = false;
    // 直前のイベントの終わり位置(原文の切り出しに使う)
    let mut last_pos = r.buffer_position() as usize;
    let (mut col, mut row) = (None::<u32>, None::<u32>);
    let (mut off_x, mut off_y) = (0i64, 0i64);
    let (mut cx, mut cy) = (None::<i64>, None::<i64>);
    let mut embed = None::<String>;
    let mut prst = None::<String>;
    // 調整値(prstGeom の avLst)。大かっこの曲がりの強さなどのつまみ
    let mut adj_list: Vec<(String, f32)> = Vec::new();
    // 図形の色: solidFill の1つ目が塗り、a:ln の中のものが線
    let (mut fill, mut line) = (None::<String>, None::<String>);
    // A colour element being read: its base RRGGBB, whether it is the line's,
    // and the transforms (shade, tint, lumMod, lumOff) inside it so far
    let mut clr: Option<(String, bool, Vec<(String, f32)>)> = None;
    // The line's preset dash (a:prstDash), None for solid
    let mut dash: Option<String> = None;
    // The line's ends (a:headEnd, a:tailEnd)
    let mut ends: book::ends::LineEnds = [None, None];
    // Whether the box's font came from an a:ea (East Asian) typeface; an ea
    // wins over a latin one, since the forms are Japanese
    let mut font_from_ea = false;
    // 図形の中の文字(a:t)と、custGeom の折れ線
    let mut text = String::new();
    let mut in_t = false;
    // テキストボックスの組み方(bodyPr / pPr / rPr から拾う)
    let mut tfmt = book::TextFmt::default();
    let mut pts: Vec<book::PathPoint> = Vec::new();
    // 曲線の3つ組を貯める場所(cubicBezTo の中だけ)
    let mut in_bez = false;
    let mut bez: Vec<(f32, f32)> = Vec::new();
    // 次に来る点が新しい輪郭の始まりか(moveTo の直後)
    let mut next_starts = false;
    let mut sp_name: Option<String> = None;
    let (mut path_w, mut path_h) = (1000.0f32, 1000.0f32);
    // The `a:ext` of the shape's own `a:xfrm`. A `a:path` without `w` / `h` (default 0,
    // ECMA-376 20.1.9.15 and the `default="0"` in dml-main.xsd) is drawn in these units.
    let mut sp_ext: Option<(f32, f32)> = None;
    let mut has_custom = false;
    // Where the `a:custGeom` being read starts, and the free form it is
    let mut custom_at = 0usize;
    let mut free: Option<(Vec<book::PathPoint>, bool)> = None;
    let mut in_from = false;
    // 右下のアンカー(xdr:to)。twoCellAnchor は「セルと一緒に動き、
    // セルと一緒に伸び縮みする」約束なので、大きさは a:ext でなく
    // from→to のセルから出す(editAs が oneCell / absolute なら従来どおり)
    let mut in_to = false;
    let (mut to_col, mut to_row) = (None::<u32>, None::<u32>);
    let (mut to_off_x, mut to_off_y) = (0i64, 0i64);
    let mut to_cells = false;
    let mut in_ln = false;
    let mut in_sp = false;
    // 束(grpSp)の番号と、いま読んでいる子の束の中での位置(EMU)
    let mut in_grp: Option<u32> = None;
    let mut ko_off: (i64, i64) = (0, 0);
    // 束は子ごとに押し出すので、入れ物の終わりで押し出す分と分ける
    let mut grp_out: Vec<(Pos, i64, i64, i64, i64, DrawKind)> = Vec::new();
    let mut is_chart = false;
    let mut chart_rid: Option<String> = None;
    let mut is_two = false;
    // An `absoluteAnchor` holds the object by a point on the sheet (`xdr:pos`, 20.5.2.1), not
    // by a cell; it is kept as the first cell and an offset that runs past it
    let mut is_abs = false;
    // A diagram frame (SmartArt) and the `r:dm` id of its data part
    let mut is_smart = false;
    let mut smart_dm: Option<String> = None;
    // 回転・反転・線幅・不透明度・影(xfrm / a:ln w / a:alpha / outerShdw)
    let mut rot = 0.0f32;
    let (mut flip_h, mut flip_v) = (false, false);
    let mut line_w = 1.5f32;
    let mut alpha: Option<f32> = None;
    let mut shadow = false;
    // effectLst の中の色や alpha を塗りと取り違えない
    let mut in_effect = false;
    // **字の色を図形の塗りと取り違えないための印**(2026-08-31)。
    // テキストボックスの `<a:rPr><a:solidFill><a:srgbClr val="000000"/>` は
    // 字の色です。国税庁の消費税の表の縦書きの箱が、これで真っ黒に
    // 塗り潰されていました
    let mut in_body = false;
    // `xdr:style` (and `dsp:style`): which reference is open (0 none, 1 lnRef, 2 fillRef,
    // 3 effectRef, 4 fontRef), and whether it is idx 0 ("no line" / "no fill")
    let (mut in_style, mut style_ref, mut style_none) = (false, 0u8, false);
    // inside a run's `a:rPr` / `a:defRPr`, and whether a run already gave the text colour
    let (mut in_rpr, mut run_clr) = (false, false);
    // In a run's `a:rPr`: the colours of its outline (`a:ln`) and of its fill, and the colour
    // element being read (with its transforms so far). The letters take the outline colour
    // when there is one, else the fill (text art is drawn as plain letters).
    let (mut rpr_ln_clr, mut rpr_fill) = (None::<String>, None::<String>);
    let mut rclr: Option<(String, bool, Vec<(String, f32)>)> = None;
    // `<a:noFill/>` を見たら、そこで決まりです。後から来る色で塗りません
    let (mut fill_kimatta, mut line_kimatta) = (false, false);
    let mut cur: Vec<u8> = Vec::new();
    // The paragraphs and runs of the text as the file says them (see `shaperuns`)
    let mut rp_paras: Vec<super::shaperuns::RawPara> = Vec::new();
    let mut rp_para: Option<super::shaperuns::RawPara> = None;
    let mut rp_run: Option<super::shaperuns::RawRun> = None;
    // The format before the first run: what the shape's style gave
    let mut rp_base: Option<book::TextFmt> = None;
    let mut text_locked = false;
    // Where the open `a:fld` starts in the drawing
    let mut fld_start: Option<usize> = None;
    loop {
        let ev = next_leaf(&mut r, &mut buf, &[b"t"]);
        let start_pos = last_pos;
        last_pos = r.buffer_position() as usize;
        while spans.len() < out.len() {
            spans.push((anchor_start, start_pos));
        }
        match ev {
            Ok(Event::Eof) | Err(_) => break,
            Ok(Event::Start(e)) => match local(e.name().as_ref()) {
                // **数式(OMML)。** 部分木ごと読み飛ばし、LaTeX に直して
                // 控えます。飛ばさないと中の `m:t` が図形の文字に混ざります
                // (docx で同じ穴を踏みました)。`a14:m` は接頭辞を落とすと `m`
                b"m" | b"oMath" | b"oMathPara" if in_body => {
                    let name = e.name().to_owned();
                    if r.read_to_end_into(name, &mut Vec::new()).is_ok() {
                        last_pos = r.buffer_position() as usize;
                        if math.is_none() {
                            math = typeset::omml::to_latex(&xml[start_pos..last_pos]);
                        }
                        fallback_wo_tobasu = true;
                    }
                }
                // 数式の代わりの字(`mc:Fallback`)。数式を採ったときだけ
                // 落とします — 他の `mc:Fallback` の中身は要ります
                b"Fallback" if fallback_wo_tobasu => {
                    let name = e.name().to_owned();
                    if r.read_to_end_into(name, &mut Vec::new()).is_ok() {
                        last_pos = r.buffer_position() as usize;
                    }
                    fallback_wo_tobasu = false;
                }
                t @ (b"oneCellAnchor" | b"twoCellAnchor" | b"absoluteAnchor") => {
                    anchor_start = start_pos;
                    (col, row, cx, cy, embed, prst, fill, line) =
                        (None, None, None, None, None, None, None, None);
                    (off_x, off_y) = (0, 0);
                    (to_col, to_row) = (None, None);
                    (to_off_x, to_off_y) = (0, 0);
                    adj_list.clear();
                    is_two = t == b"twoCellAnchor";
                    is_abs = t == b"absoluteAnchor";
                    to_cells = t == b"twoCellAnchor"
                        && !matches!(
                            attr(&e, "editAs").as_deref(),
                            Some("oneCell") | Some("absolute")
                        );
                    text.clear();
                    (rp_paras, rp_para, rp_run, rp_base, text_locked) = (Vec::new(), None, None, None, false);
                    // **組み方も1つずつ畳む。** 畳まないと、前の図形の
                    // 揃えや箇条書きが次の箱に漏れる — 1つだけの試験では
                    // 出ず、6つ並べた実物の見本で初めて出た(2026-08-13)
                    tfmt = book::TextFmt::default();
                    pts.clear();
                    sp_name = None;
                    has_custom = false;
                    free = None;
                    (path_w, path_h) = (1000.0, 1000.0);
                    sp_ext = None;
                    in_sp = false;
                    in_grp = None;
                    ko_off = (0, 0);
                    in_ln = false;
                    is_chart = false;
                    is_smart = false;
                    smart_dm = None;
                    rot = 0.0;
                    (flip_h, flip_v) = (false, false);
                    line_w = 1.5;
                    alpha = None;
                    shadow = false;
                    in_effect = false;
                    in_body = false;
                    (in_style, style_ref, style_none) = (false, 0, false);
                    (in_rpr, run_clr) = (false, false);
                    fill_kimatta = false;
                    line_kimatta = false;
                    dash = None;
                    ends = [None, None];
                    clr = None;
                    font_from_ea = false;
                }
                b"from" => in_from = true,
                b"to" => in_to = true,
                t @ (b"col" | b"row" | b"colOff" | b"rowOff") if in_from || in_to => {
                    cur = t.to_vec()
                }
                // コネクタ(cxnSp)も図形と同じ持ち物(spPr に prstGeom)。
                // 同じ道で読む — 酒税の様式の直線はこれで入っている
                b"sp" | b"cxnSp" => {
                    in_sp = true;
                    tfmt.color = None;
                    (in_style, style_ref, style_none) = (false, 0, false);
                    (in_rpr, run_clr) = (false, false);
                }
                b"style" if in_sp => in_style = true,
                b"lnRef" | b"fillRef" | b"effectRef" | b"fontRef" if in_style => {
                    style_ref = match local(e.name().as_ref()) {
                        b"lnRef" => 1,
                        b"fillRef" => 2,
                        b"effectRef" => 3,
                        _ => 4,
                    };
                    // idx 0 means no line / no fill (ECMA-376 20.1.4.2.19 fillRef, 20.1.4.2.19 lnRef)
                    style_none = style_ref <= 2 && attr(&e, "idx").as_deref() == Some("0");
                }
                // A colour of the style: the font reference gives the text colour; the line
                // and fill references give a line or fill only where the shape's own `spPr`
                // said nothing. The effect reference gives none.
                b"srgbClr" | b"sysClr" | b"schemeClr" if in_style => match style_ref {
                    4 if tfmt.color.is_none() => tfmt.color = dml_base(&e, theme),
                    1 | 2 if !style_none => {
                        let for_line = style_ref == 1;
                        let free = if for_line { line.is_none() && !line_kimatta } else { fill.is_none() && !fill_kimatta };
                        if free {
                            clr = dml_base(&e, theme).map(|b| (b, for_line, Vec::new()));
                        }
                    }
                    _ => {}
                },
                // The colour of a run (`a:rPr/a:solidFill`) wins over the style's font colour
                b"srgbClr" | b"sysClr" | b"schemeClr" if in_rpr && (!run_clr || rp_run.is_some()) && !in_effect => {
                    rclr = dml_base(&e, theme).map(|b| (b, in_ln, Vec::new()));
                }
                // **束(grpSp)。** 名前 `jogrp{番号}` が束の番号です。
                // 中の図形は1つの入れ物に並ぶので、子ごとに押し出します
                // (2026-08-29 発注者「グループ化」)
                // **`grpSp` 自身は名前を持ちません。** 番号は中の
                // `nvGrpSpPr/cNvPr` の名前(`jogrp{番号}`)にあります。
                // ここで目印だけ立て、番号は次の `cNvPr` で拾います
                // (2026-08-29。開始タグから拾おうとして 0 のままでした)
                b"grpSp" => in_grp = Some(0),
                b"cNvPr" if in_grp == Some(0) => {
                    in_grp = Some(
                        attr(&e, "name")
                            .as_deref()
                            .and_then(|n| n.strip_prefix("jogrp"))
                            .and_then(|n| n.parse::<u32>().ok())
                            .unwrap_or(0),
                    );
                }
                // グラフの入れ物。**中に入らない** — 在ったことだけ控える
                b"graphicFrame" => is_chart = true,
                // The chart part of the frame (`c:chart r:id`, 20.5.2.17 / 21.2.2.27)
                b"chart" if is_chart => chart_rid = attr(&e, "id"),
                // The frame holds a diagram, not a chart
                b"graphicData" if attr(&e, "uri").as_deref() == Some(DIAGRAM_URI) => {
                    is_smart = true;
                }
                b"relIds" if is_smart => smart_dm = attr(&e, "dm"),
                b"cNvPr" if sp_name.is_none() => sp_name = attr(&e, "name"),
                b"off" if in_sp && in_grp.is_some() => {
                    ko_off = (
                        attr(&e, "x").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0),
                        attr(&e, "y").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0),
                    );
                }
                b"xfrm" if in_sp => {
                    rot = attr(&e, "rot")
                        .and_then(|v| v.parse::<i64>().ok())
                        .map(|v| v as f32 / 60000.0)
                        .unwrap_or(0.0);
                    flip_h = attr(&e, "flipH").as_deref() == Some("1");
                    flip_v = attr(&e, "flipV").as_deref() == Some("1");
                }
                b"effectLst" => in_effect = true,
                b"txBody" => in_body = true,
                // **塗らない・線を引かないの指定。** 見たらそこで決まり
                b"noFill" if in_sp && !in_effect && !in_body => {
                    if in_ln {
                        line_kimatta = true;
                    } else {
                        fill_kimatta = true;
                    }
                }
                b"outerShdw" if in_sp => shadow = true,
                b"ln" => {
                    in_ln = true;
                    // the outline of a run (`a:rPr/a:ln`) is not the line of the shape
                    if let (Some(w), false) = (attr(&e, "w").and_then(|v| v.parse::<f32>().ok()), in_rpr) {
                        line_w = w / 12700.0;
                    }
                }
                b"p" if in_body => rp_para = Some(Default::default()),
                b"r" | b"fld" | b"br" if in_body => {
                    rp_base.get_or_insert_with(|| tfmt.clone());
                    let mut run: super::shaperuns::RawRun = Default::default();
                    match local(e.name().as_ref()) {
                        // A field is kept as the file wrote it (see `book::ParaField`)
                        b"fld" => fld_start = Some(start_pos),
                        b"br" => run.text.push(book::LINE_BREAK),
                        _ => {}
                    }
                    rp_run = Some(run);
                }
                b"bodyPr" | b"pPr" | b"buChar" | b"buAutoNum" | b"buNone" | b"rPr" | b"defRPr"
                    if in_sp =>
                {
                    if let Some(p) = rp_para.as_mut().filter(|_| in_body) {
                        super::shaperuns::para_attr(&e, p);
                    }
                    if local(e.name().as_ref()) == b"rPr" {
                        if let Some(r) = rp_run.as_mut() {
                            super::shaperuns::run_attr(&e, r);
                        }
                    }
                    text_fmt_attr(&e, &mut tfmt);
                    in_rpr = matches!(local(e.name().as_ref()), b"rPr" | b"defRPr");
                    (rpr_fill, rpr_ln_clr, rclr) = (None, None, None);
                }
                b"blip" => {
                    if embed.is_none() {
                        embed = attr(&e, "embed");
                    }
                }
                b"prstGeom" => {
                    if prst.is_none() {
                        prst = attr(&e, "prst");
                    }
                }
                b"custGeom" => {
                    has_custom = true;
                    custom_at = r.buffer_position() as usize;
                }
                // A colour with children (alpha, shade, tint, …) comes as Start:
                // keep its base and gather the transforms until its End
                b"srgbClr" | b"sysClr" | b"schemeClr" if in_sp && !in_effect && !in_body => {
                    let free = if in_ln { line.is_none() && !line_kimatta } else { fill.is_none() && !fill_kimatta };
                    if free {
                        clr = dml_base(&e, theme).map(|b| (b, in_ln, Vec::new()));
                    }
                }
                b"path" if has_custom => {
                    // w / h missing or 0: the path uses the shape's own extent
                    let (ew, eh) = sp_ext.unwrap_or((1000.0, 1000.0));
                    let pick = |k: &str, own: f32| {
                        attr(&e, k).and_then(|v| v.parse::<f32>().ok()).filter(|v| *v > 0.0).unwrap_or(own)
                    };
                    path_w = pick("w", ew);
                    path_h = pick("h", eh);
                }
                b"t" if in_sp => in_t = true,
                // **Start と Empty の両方で来る。** bodyPr も pPr も rPr も
                // 中に何か持てば Start、持たなければ Empty — 片方だけ見ていると
                // 「箇条書きを付けた途端に揃えが読めなくなる」ような穴になる
                // (sheet_view で一度踏んだのと同じ道理)
                b"bodyPr" | b"pPr" | b"buChar" | b"buAutoNum" | b"buNone" | b"rPr"
                    if in_sp =>
                {
                    text_fmt_attr(&e, &mut tfmt);
                }
                // **小道の区間。中に <a:pt/> を持つので Start で来る**
                // (Empty 側に置いて一度取り逃がした — bodyPr で踏んだのと
                // 同じ道理。3つ組かどうかはここで決まる)
                b"cubicBezTo" if has_custom => {
                    in_bez = true;
                    bez.clear();
                }
                b"lnTo" if has_custom => in_bez = false,
                // 2本目以降の moveTo は**輪郭の切れ目**(穴など)
                b"moveTo" if has_custom => {
                    in_bez = false;
                    next_starts = true;
                }
                _ => cur.clear(),
            },
            Ok(Event::Empty(e)) => match local(e.name().as_ref()) {
                // No fill and no line said by the shape itself: the references of its style give none
                b"noFill" if in_sp && !in_effect && !in_body && !in_style => {
                    if in_ln {
                        line_kimatta = true;
                    } else {
                        fill_kimatta = true;
                    }
                }
                b"graphicData" if attr(&e, "uri").as_deref() == Some(DIAGRAM_URI) => {
                    is_smart = true;
                }
                b"relIds" if is_smart => smart_dm = attr(&e, "dm"),
                b"chart" if is_chart => chart_rid = attr(&e, "id"),
                b"pos" if is_abs && !in_sp && col.is_none() => {
                    col = Some(0);
                    row = Some(0);
                    off_x = attr(&e, "x").and_then(|v| v.parse().ok()).unwrap_or(0);
                    off_y = attr(&e, "y").and_then(|v| v.parse().ok()).unwrap_or(0);
                }
                b"ext" => {
                    if cx.is_none() {
                        cx = attr(&e, "cx").and_then(|v| v.parse().ok());
                        cy = attr(&e, "cy").and_then(|v| v.parse().ok());
                    }
                    if in_sp {
                        if let Some((w, h)) = attr(&e, "cx").zip(attr(&e, "cy")) {
                            if let (Ok(w), Ok(h)) = (w.parse::<f32>(), h.parse::<f32>()) {
                                sp_ext = Some((w, h));
                            }
                        }
                    }
                }
                b"blip" => {
                    if embed.is_none() {
                        embed = attr(&e, "embed");
                    }
                }
                // **束の番号は自己完結のタグで来ます**(`<xdr:cNvPr …/>`)。
                // 開始タグの腕だけに書いて、番号が 0 のままでした(2026-08-29)
                b"cNvPr" if in_grp == Some(0) => {
                    in_grp = Some(
                        attr(&e, "name")
                            .as_deref()
                            .and_then(|n| n.strip_prefix("jogrp"))
                            .and_then(|n| n.parse::<u32>().ok())
                            .unwrap_or(0),
                    );
                }
                b"cNvPr" if sp_name.is_none() => sp_name = attr(&e, "name"),
                // 束の子の、束の中での位置(EMU)
                b"off" if in_sp && in_grp.is_some() => {
                    ko_off = (
                        attr(&e, "x").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0),
                        attr(&e, "y").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0),
                    );
                }
                // 調整値(avLst の gd)。custGeom の gdLst と混同しない
                // よう、prstGeom を見た後だけ拾う。式は必ず "val N"
                b"gd" if prst.is_some() && !has_custom => {
                    if let (Some(n), Some(f)) = (attr(&e, "name"), attr(&e, "fmla")) {
                        if let Some(v) = f.strip_prefix("val ").and_then(|v| v.trim().parse::<f32>().ok()) {
                            adj_list.push((n, v));
                        }
                    }
                }
                b"pt" if has_custom => {
                    let x = attr(&e, "x").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
                    let y = attr(&e, "y").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
                    let at = (x / path_w.max(1.0), y / path_h.max(1.0));
                    // **曲線の中では3つ組**(制御点2つ → 着地点)。
                    // 制御点は前の点の c_out / この点の c_in へ振り分ける
                    if in_bez {
                        bez.push(at);
                        if bez.len() == 3 {
                            if let Some(prev) = pts.last_mut() {
                                prev.c_out = Some(bez[0]);
                            }
                            pts.push(book::PathPoint {
                                at: bez[2],
                                start: false,
                                c_in: Some(bez[1]),
                                c_out: None,
                            });
                            bez.clear();
                        }
                    } else if std::mem::take(&mut next_starts) && !pts.is_empty() {
                        pts.push(book::PathPoint::start_at(at.0, at.1));
                    } else {
                        pts.push(book::PathPoint::at(at.0, at.1));
                    }
                }
                // A colour with no children: its base is the colour
                // (a:schemeClr refers to the theme, ECMA-376 20.1.2.3.29)
                b"srgbClr" | b"sysClr" | b"schemeClr" if in_style => match style_ref {
                    4 if tfmt.color.is_none() => tfmt.color = dml_base(&e, theme),
                    1 if !style_none && line.is_none() && !line_kimatta => line = dml_base(&e, theme),
                    2 if !style_none && fill.is_none() && !fill_kimatta => fill = dml_base(&e, theme),
                    _ => {}
                },
                b"srgbClr" | b"sysClr" | b"schemeClr" if in_rpr && (!run_clr || rp_run.is_some()) && !in_effect => {
                    if let Some(c) = dml_base(&e, theme) {
                        if in_ln { rpr_ln_clr.get_or_insert(c); } else { rpr_fill.get_or_insert(c); }
                    }
                }
                b"srgbClr" | b"sysClr" | b"schemeClr" if in_sp && !in_effect && !in_body => {
                    let v = dml_base(&e, theme);
                    if in_ln {
                        if line.is_none() && !line_kimatta {
                            line = v;
                        }
                    } else if fill.is_none() && !fill_kimatta {
                        fill = v;
                    }
                }
                // Colour transforms inside the colour being read
                // (ECMA-376 20.1.2.3: shade, tint, lumMod, lumOff)
                t @ (b"shade" | b"tint" | b"lumMod" | b"lumOff" | b"satMod") if rclr.is_some() => {
                    if let (Some(v), Some((_, _, mods))) =
                        (attr(&e, "val").and_then(|v| v.parse::<f32>().ok()), rclr.as_mut())
                    {
                        mods.push((String::from_utf8_lossy(t).into_owned(), v / 100_000.0));
                    }
                }
                t @ (b"shade" | b"tint" | b"lumMod" | b"lumOff" | b"satMod") if clr.is_some() => {
                    if let (Some(v), Some((_, _, mods))) =
                        (attr(&e, "val").and_then(|v| v.parse::<f32>().ok()), clr.as_mut())
                    {
                        mods.push((String::from_utf8_lossy(t).into_owned(), v / 100_000.0));
                    }
                }
                // The line's preset dash (ECMA-376 20.1.8.48)
                b"prstDash" if in_sp && in_ln => {
                    dash = attr(&e, "val").filter(|v| v != "solid");
                }
                // Its ends (ECMA-376 20.1.8.38, 20.1.8.57)
                t @ (b"headEnd" | b"tailEnd") if in_sp && in_ln => {
                    let end = attr(&e, "type").and_then(|k| book::ends::LineEnd::of(&k, attr(&e, "w").as_deref(), attr(&e, "len").as_deref()));
                    ends[usize::from(t == b"tailEnd")] = end;
                }
                // A line break inside a paragraph (ECMA-376 21.1.2.2.1)
                b"br" if in_body => {
                    text.push(book::LINE_BREAK);
                    if let Some(p) = rp_para.as_mut() {
                        rp_base.get_or_insert_with(|| tfmt.clone());
                        p.runs.push(super::shaperuns::RawRun { text: book::LINE_BREAK.to_string(), ..Default::default() });
                    }
                }
                // The run's font (ECMA-376 21.1.2.3.3 ea, 21.1.2.3.7 latin).
                // The model has one font per box: the first ea, or else the
                // first latin. `+mn-ea` and the like point at the theme's
                // fonts and are left out
                t @ (b"ea" | b"latin") if in_body => {
                    if let Some(face) = attr(&e, "typeface").filter(|f| !f.is_empty() && !f.starts_with('+')) {
                        let ea = t == b"ea";
                        if let Some(r) = rp_run.as_mut().filter(|r| r.font.is_none() || (ea && !r.font_ea)) {
                            r.font = Some(face.clone());
                            r.font_ea = ea;
                        }
                        if tfmt.font.is_none() || (ea && !font_from_ea) {
                            tfmt.font = Some(face);
                            font_from_ea = ea;
                        }
                    }
                }
                b"alpha" if in_sp && !in_effect && alpha.is_none() => {
                    alpha = attr(&e, "val")
                        .and_then(|v| v.parse::<f32>().ok())
                        .map(|v| v / 100_000.0);
                }
                b"outerShdw" if in_sp => shadow = true,
                // テキストボックスの組み方。**Start と Empty の両方で来る** —
                // bodyPr も pPr も rPr も、中に何か持てば Start、持たなければ
                // Empty。片方だけ見ていると「箇条書きを付けた途端に揃えが
                // 読めなくなる」種類の穴になる(sheet_view で一度踏んだ道理)
                b"bodyPr" | b"pPr" | b"buChar" | b"buAutoNum" | b"buNone" | b"rPr"
                    if in_sp =>
                {
                    if let Some(p) = rp_para.as_mut().filter(|_| in_body) {
                        super::shaperuns::para_attr(&e, p);
                    }
                    if local(e.name().as_ref()) == b"rPr" {
                        if let Some(r) = rp_run.as_mut() {
                            super::shaperuns::run_attr(&e, r);
                        }
                    }
                    text_fmt_attr(&e, &mut tfmt);
                }
                b"ln" if in_sp => {
                    if let Some(w) = attr(&e, "w").and_then(|v| v.parse::<f32>().ok()) {
                        line_w = w / 12700.0;
                    }
                }
                b"off" if in_sp && in_grp.is_some() => {
                    ko_off = (
                        attr(&e, "x").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0),
                        attr(&e, "y").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0),
                    );
                }
                b"xfrm" if in_sp => {
                    rot = attr(&e, "rot")
                        .and_then(|v| v.parse::<i64>().ok())
                        .map(|v| v as f32 / 60000.0)
                        .unwrap_or(0.0);
                    flip_h = attr(&e, "flipH").as_deref() == Some("1");
                    flip_v = attr(&e, "flipV").as_deref() == Some("1");
                }
                _ => {}
            },
            Ok(Event::Text(t)) if in_t => {
                if let Some(r) = rp_run.as_mut() {
                    r.text.push_str(&t.unescape().unwrap_or_default());
                }
                text.push_str(&t.unescape().unwrap_or_default());
            }
            Ok(Event::Text(t)) if !cur.is_empty() => {
                let raw = t.unescape().unwrap_or_default();
                let v: i64 = raw.trim().parse().unwrap_or(0);
                match (cur.as_slice(), in_to) {
                    (b"col", false) => col = Some(v.max(0) as u32),
                    (b"row", false) => row = Some(v.max(0) as u32),
                    (b"colOff", false) => off_x = v,
                    (_, false) => off_y = v,
                    (b"col", true) => to_col = Some(v.max(0) as u32),
                    (b"row", true) => to_row = Some(v.max(0) as u32),
                    (b"colOff", true) => to_off_x = v,
                    (_, true) => to_off_y = v,
                }
            }
            Ok(Event::End(e)) => match local(e.name().as_ref()) {
                b"from" => {
                    in_from = false;
                    cur.clear();
                }
                b"to" => {
                    in_to = false;
                    cur.clear();
                }
                b"col" | b"row" | b"colOff" | b"rowOff" => cur.clear(),
                b"ln" => in_ln = false,
                b"srgbClr" | b"sysClr" | b"schemeClr" if clr.is_some() => {
                    if let Some((base, for_line, mods)) = clr.take() {
                        let m: Vec<(&str, f32)> = mods.iter().map(|(n, v)| (n.as_str(), *v)).collect();
                        let c = Some(book::theme::dml_color(&base, &m));
                        if for_line { line = c } else { fill = c }
                    }
                }
                b"txBody" => in_body = false,
                b"style" => (in_style, style_ref, style_none) = (false, 0, false),
                b"lnRef" | b"fillRef" | b"effectRef" | b"fontRef" => (style_ref, style_none) = (0, false),
                b"srgbClr" | b"sysClr" | b"schemeClr" if rclr.is_some() => {
                    if let Some((base, for_ln, mods)) = rclr.take() {
                        let m: Vec<(&str, f32)> = mods.iter().map(|(n, v)| (n.as_str(), *v)).collect();
                        let c = book::theme::dml_color(&base, &m);
                        if for_ln { rpr_ln_clr.get_or_insert(c); } else { rpr_fill.get_or_insert(c); }
                    }
                }
                b"rPr" | b"defRPr" => {
                    if let Some(r) = rp_run.as_mut().filter(|_| local(e.name().as_ref()) == b"rPr") {
                        r.color = rpr_ln_clr.clone().or_else(|| rpr_fill.clone());
                    }
                    // Text art is drawn as plain letters: a solid outline (`a:ln`) gives the
                    // letter colour, since it is what makes the letters readable; else the fill
                    if let (false, Some(c)) = (run_clr, rpr_ln_clr.take().or_else(|| rpr_fill.take())) {
                        tfmt.color = Some(c);
                        run_clr = true;
                    }
                    (in_rpr, rpr_fill, rpr_ln_clr, rclr) = (false, None, None, None);
                }
                // Each paragraph starts a new line (ECMA-376 21.1.2.2.6); an
                // empty paragraph keeps its line
                b"r" | b"fld" | b"br" if in_body => {
                    if let (Some(mut run), Some(p)) = (rp_run.take(), rp_para.as_mut()) {
                        match local(e.name().as_ref()) {
                            b"fld" => run.field = fld_start.take().map(|a| xml[a..r.buffer_position() as usize].to_string()),
                            b"br" => text.push(book::LINE_BREAK),
                            _ => {}
                        }
                        p.runs.push(run);
                    }
                }
                b"p" if in_body => {
                    text.push('\n');
                    if let Some(p) = rp_para.take() {
                        rp_paras.push(p);
                    }
                }
                b"custGeom" => {
                    let (w, h) = sp_ext.unwrap_or((1000.0, 1000.0));
                    let form = &xml[custom_at..r.buffer_position() as usize];
                    let points = book::freeform::points_of(&format!(r#"<a:ext cx="{w}" cy="{h}"/>{form}"#));
                    // Ink and sparklines saved by this program are lines on a grid of 10000
                    let own = sp_name.as_deref().is_some_and(|n| n.starts_with("jo:"))
                        || form.matches("<a:path ").count() == form.matches(OWN_LINE).count();
                    if !points.is_empty() && !own {
                        // (a path says for itself that it is not filled: ECMA-376 20.1.9.15)
                        let filled = form.split("<a:path ").skip(1).any(|p| !p.split('>').next().unwrap_or("").contains("fill=\"none\""));
                        free = Some((points, filled));
                    }
                }
                b"effectLst" => in_effect = false,
                b"t" => in_t = false,
                // **束の子は、その場で1つ押し出します。** 入れ物の終わりまで
                // 待つと、最後の子だけになります(2026-08-29)
                b"sp" | b"cxnSp" if in_grp.is_some() => {
                    in_sp = false;
                    let g = in_grp.unwrap_or(0);
                    let btext = box_text(&text);
                    let paras = finish_runs(&mut tfmt, rp_base.take(), std::mem::take(&mut rp_paras), btext.as_deref());
                    let tpl = book::SheetShape {
                        fill: fill.take(),
                        line: line.take(),
                        text: btext,
                        paras,
                        text_locked: std::mem::take(&mut text_locked),
                        text_fmt: tfmt.clone(),
                        name: sp_name.clone(),
                        rot,
                        flip_h,
                        flip_v,
                        line_w,
                        dash: dash.clone(),
                        ends,
                        alpha: alpha.unwrap_or(1.0),
                        shadow,
                        group: g,
                        adj: std::mem::take(&mut adj_list),
                        ..Default::default()
                    };
                    let shape = match (prst.take(), free.take()) {
                        (Some(kind), _) => Some(book::SheetShape { kind, ..tpl }),
                        (None, Some(f)) => Some(free_shape(f, tpl)),
                        (None, None) => None,
                    };
                    if let (Some(c), Some(rr), Some(shape)) = (col, row, shape) {
                        grp_out.push((
                            Pos::new(rr, c),
                            off_x + ko_off.0,
                            off_y + ko_off.1,
                            cx.unwrap_or(300 * 9525),
                            cy.unwrap_or(200 * 9525),
                            DrawKind::Shape(Box::new(shape)),
                        ));
                    }
                    // 次の子のために、1つぶんだけ畳みます
                    pts.clear();
                    has_custom = false;
                    sp_ext = None;
                    (fill_kimatta, line_kimatta) = (false, false);
                    (fill, line) = (None, None);
                    dash = None;
                    ends = [None, None];
                    font_from_ea = false;
                    text.clear();
                    tfmt = book::TextFmt::default();
                    ko_off = (0, 0);
                    rot = 0.0;
                    (flip_h, flip_v) = (false, false);
                    line_w = 1.5;
                    alpha = None;
                    shadow = false;
                }
                b"oneCellAnchor" | b"twoCellAnchor" | b"absoluteAnchor" => {
                    if in_grp.is_some() {
                        out.append(&mut grp_out);
                        in_grp = None;
                        continue;
                    }
                    // Template for the shape (position and size are filled in
                    // by the receiver)
                    let btext = box_text(&text);
                    let paras = finish_runs(&mut tfmt, rp_base.take(), std::mem::take(&mut rp_paras), btext.as_deref());
                    let tpl = book::SheetShape {
                        fill: fill.take(),
                        line: line.take(),
                        text: btext,
                        paras,
                        text_locked: std::mem::take(&mut text_locked),
                        text_fmt: tfmt.clone(),
                        name: sp_name.clone(),
                        rot,
                        flip_h,
                        flip_v,
                        line_w,
                        dash: dash.clone(),
                        ends,
                        alpha: alpha.unwrap_or(1.0),
                        shadow,
                        adj: std::mem::take(&mut adj_list),
                        to: match (to_cells, to_col, to_row) {
                            (true, Some(c), Some(r)) => Some((
                                Pos::new(r, c),
                                to_off_x as f32 / 9525.0,
                                to_off_y as f32 / 9525.0,
                            )),
                            _ => None,
                        },
                        ..Default::default()
                    };
                    let kind = match (embed.take(), prst.take(), has_custom) {
                        // **数式が先。** 入れ物のテキストボックスではなく、
                        // 中の式を出します
                        _ if math.is_some() => math.take().map(DrawKind::Math),
                        (Some(em), _, _) => Some(DrawKind::Image(em)),
                        (None, Some(pr), _) => Some(DrawKind::Shape(Box::new(
                            book::SheetShape { kind: pr, ..tpl },
                        ))),
                        (None, None, true) if free.is_some() => {
                            free.take().map(|f| DrawKind::Shape(Box::new(free_shape(f, tpl))))
                        }
                        (None, None, true) if !pts.is_empty() => {
                            // 自作の札(jo:spark-col:底)があれば棒に組み直す。
                            // 棒は4点1組の閉じた小道 — 先頭2点の中点が中心、
                            // 1点目の y が先端
                            // 札は `jo:種類:底[:印]`。**印は後から足した欄**なので
                            // 無い古い札も読める(split_once で2欄に割ってから、
                            // 残りをさらに割る)
                            let marker = sp_name
                                .as_deref()
                                .and_then(|n| n.strip_prefix("jo:"))
                                .and_then(|n| n.split_once(':'))
                                .filter(|(k, _)| *k == "spark-col" || *k == "spark-wl");
                            let marks = sp_name
                                .as_deref()
                                .and_then(|n| n.strip_prefix("jo:"))
                                .and_then(|n| n.splitn(3, ':').nth(2))
                                .map(book::SparkMarks::parse)
                                .unwrap_or_default();
                            match marker {
                                Some((k, b)) if pts.len() >= 4 => {
                                    // 底は2欄目まで(3欄目の印を巻き込まない)
                                    let base: f32 =
                                        b.split(':').next().unwrap_or(b).parse().unwrap_or(1.0);
                                    let tops: Vec<book::PathPoint> = pts
                                        .chunks(4)
                                        .filter(|c| c.len() == 4)
                                        .map(|c| {
                                            book::PathPoint::at(
                                                (c[0].at.0 + c[1].at.0) / 2.0,
                                                c[0].at.1,
                                            )
                                        })
                                        .collect();
                                    Some(DrawKind::Shape(Box::new(
                                        book::SheetShape {
                                            kind: k.into(),
                                            points: tops,
                                            base,
                                            spark_marks: marks,
                                            ..tpl
                                        },
                                    )))
                                }
                                _ => Some(DrawKind::Shape(Box::new(
                                    book::SheetShape {
                                        kind: "spark".into(),
                                        points: std::mem::take(&mut pts),
                                        spark_marks: marks,
                                        ..tpl
                                    },
                                ))),
                            }
                        }
                        _ if is_smart => Some(DrawKind::SmartArt(smart_dm.take().unwrap_or_default())),
                        _ if is_chart => Some(DrawKind::Chart(
                            chart_rid.take().unwrap_or_default(),
                            // A twoCellAnchor holds the frame by its two cells whatever
                            // `editAs` says (20.5.2.33; `editAs` only says how the frame
                            // follows later changes of the cells, 20.5.3.2). The frame's
                            // own `a:ext` may be 0, as in files written by openpyxl
                            match (is_two, to_col, to_row) {
                                (true, Some(c), Some(r)) => Some((
                                    Pos::new(r, c),
                                    to_off_x as f32 / 9525.0,
                                    to_off_y as f32 / 9525.0,
                                )),
                                _ => None,
                            },
                        )),
                        _ => None,
                    };
                    if let (Some(c), Some(rr), Some(k)) = (col, row, kind) {
                        let (mut w, mut h) = (cx.unwrap_or(300 * 9525), cy.unwrap_or(200 * 9525));
                        // (the size of a oneCellAnchor is that of the turned box too)
                        if let (DrawKind::Shape(s), Some((ow, oh))) = (&k, sp_ext) {
                            if book::SheetShape::lies(s.rot) && (w > h) != (ow > oh) && ow != oh {
                                std::mem::swap(&mut w, &mut h);
                            }
                        }
                        // The anchor of a shape that lies on its side holds its turned box, about
                        // the same middle. The second cell is not kept: the size rules
                        let (x, y, k) = match k {
                            DrawKind::Shape(mut s) if book::SheetShape::lies(s.rot) => {
                                s.to = None;
                                (off_x + (h - w) / 2, off_y + (w - h) / 2, DrawKind::Shape(s))
                            }
                            k => (off_x, off_y, k),
                        };
                        out.push((Pos::new(rr, c), x, y, w, h, k));
                    }
                }
                _ => {}
            },
            _ => {}
        }
        buf.clear();
    }
    while spans.len() < out.len() {
        spans.push((anchor_start, last_pos.max(anchor_start)));
    }
    (out, spans)
}

/// The path of ink and sparklines as `write.rs` writes it
const OWN_LINE: &str = r#"<a:path w="10000" h="10000" fill="none">"#;

/// A shape of the points of an `a:custGeom`, and whether they are filled
fn free_shape((points, filled): (Vec<book::PathPoint>, bool), tpl: book::SheetShape) -> book::SheetShape {
    let fill = tpl.fill.clone().filter(|_| filled);
    book::SheetShape { kind: "path".into(), points, fill, ..tpl }
}

/// How the anchor at the start of `text` holds its object (ECMA-376 20.5.2.33 `editAs`, 20.5.2.24,
/// 20.5.2.1)
pub(super) fn anchor_kind_of(text: &str) -> book::AnchorKind {
    let head = &text[..text.find('>').unwrap_or(text.len())];
    if head.contains("absoluteAnchor") {
        book::AnchorKind::Abs
    } else if head.contains("oneCellAnchor") || head.contains("editAs=\"oneCell\"") {
        book::AnchorKind::One
    } else if head.contains("editAs=\"absolute\"") {
        book::AnchorKind::Abs
    } else {
        book::AnchorKind::Two
    }
}

/// `_xlnm.Print_Titles` を(シート番号, 行の部, 列の部)に解く。
///
/// 中身は `'表'!$1:$4`(行)・`'表'!$A:$B`(列)・その両方を `,` で
/// 並べた形。**行と列は別々に持つ** — 片方だけの帳票が普通にある
/// (2026-08-13 に列も持つようにした。前は行だけで、列は原文で持ち越し)。
/// どちらも解けなければ None(原文のまま持ち越す側)。
#[allow(clippy::type_complexity)]
pub(super) fn parse_print_titles(
    raw: &str,
) -> Option<(usize, Option<(u32, u32)>, Option<(u32, u32)>)> {
    let sid = raw
        .split(SID_ATTR)
        .nth(1)
        .and_then(|r| r.split('"').next())
        .and_then(|v| v.parse::<usize>().ok())?;
    let body = raw.split('>').nth(1).and_then(|r| r.split('<').next())?;
    let mut rows = None;
    let mut cols = None;
    for part in body.split(',') {
        let Some(range) = part.rsplit('!').next().map(|r| r.replace('$', "")) else {
            continue;
        };
        let Some((a, b)) = range.split_once(':') else { continue };
        let (a, b) = (a.trim().to_string(), b.trim().to_string());
        if let (Ok(x), Ok(y)) = (a.parse::<u32>(), b.parse::<u32>()) {
            if x > 0 && y > 0 {
                rows = Some((x.min(y) - 1, x.max(y) - 1));
            }
        } else if !a.is_empty() && a.chars().all(|c| c.is_ascii_alphabetic()) {
            // 列は字("A":"B")。行を足して Pos に解かせる
            if let (Some(x), Some(y)) = (
                book::Pos::parse(&format!("{a}1")),
                book::Pos::parse(&format!("{b}1")),
            ) {
                cols = Some((x.col.min(y.col), x.col.max(y.col)));
            }
        }
    }
    (rows.is_some() || cols.is_some()).then_some((sid, rows, cols))
}

pub(super) fn resolve_target(t: &str) -> String {
    if let Some(rest) = t.strip_prefix("../") {
        format!("xl/{rest}")
    } else if let Some(rest) = t.strip_prefix('/') {
        rest.to_string()
    } else {
        format!("xl/worksheets/{t}")
    }
}

/// `xl/_rels/workbook.xml.rels` の的を zip の中の道に直す。
/// 相対は `xl/` から数える("worksheets/sheet3.xml" → "xl/worksheets/sheet3.xml")。
/// 先頭の `/` は入れ物の根から、`../` は一つ上へ。
pub(super) fn resolve_book_target(t: &str) -> String {
    if let Some(rest) = t.strip_prefix('/') {
        return rest.to_string();
    }
    let mut dirs: Vec<&str> = vec!["xl"];
    let mut rest = t;
    loop {
        if let Some(r) = rest.strip_prefix("../") {
            dirs.pop();
            rest = r;
        } else if let Some(r) = rest.strip_prefix("./") {
            rest = r;
        } else {
            break;
        }
    }
    dirs.push(rest);
    dirs.join("/")
}

/// A theme colour that the sheet's reader could not resolve (`theme:INDEX:TINT`, from a tab
/// colour or a colour of a conditional format) becomes an RGB colour of the book's theme
fn resolve_theme_colours(sh: &mut Sheet, theme: &[String]) {
    let rgb = |t: &str| -> Option<String> {
        let rest = t.strip_prefix("theme:")?;
        let (i, tint) = rest.split_once(':')?;
        Some(book::theme::resolve(theme, i.parse().ok()?, tint.parse().unwrap_or(0.0)))
    };
    let mut seen: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
    if let Some(c) = &sh.tab_color {
        if c.starts_with("theme:") {
            let old = c.clone();
            sh.tab_color = rgb(&old).map(|c| format!("FF{c}"));
            if let Some(n) = &sh.tab_color {
                seen.entry(n.clone()).or_insert(old);
            }
        }
    }
    fn fix(k: &mut book::CondKind, rgb: &dyn Fn(&str) -> Option<String>, seen: &mut std::collections::BTreeMap<String, String>) {
        match k {
            book::CondKind::Bar(c) => {
                if let Some(x) = rgb(c) {
                    seen.entry(x.clone()).or_insert(c.clone());
                    *c = x;
                }
            }
            book::CondKind::Scale(a, m, b) => {
                for c in [Some(a), m.as_mut(), Some(b)].into_iter().flatten() {
                    if let Some(x) = rgb(c) {
                        seen.entry(x.clone()).or_insert(c.clone());
                        *c = x;
                    }
                }
            }
            book::CondKind::Graded(b, _) => fix(b, rgb, seen),
            _ => {}
        }
    }
    for r in &mut sh.cond {
        fix(&mut r.kind, &rgb, &mut seen);
    }
    sh.theme_colors.extend(seen);
}

/// `xl/worksheets/sheet23.xml` → 23。**数として**並べ替えるための鍵。
/// 文字列のままだと `sheet10.xml` が `sheet2.xml` より前に来る。
/// 番号の読めない部品は最後へ回す
pub(super) fn sheet_part_no(n: &str) -> u32 {
    n.rsplit_once("/sheet")
        .and_then(|(_, r)| r.strip_suffix(".xml"))
        .and_then(|d| d.parse().ok())
        .unwrap_or(u32::MAX)
}

/// `workbook.xml` の `<sheet>` の並びを、それぞれの本体の部品名に直す。
///
/// **`r:id` を `xl/_rels/workbook.xml.rels` で解くのが正道。** 部品の番号は
/// `<sheet>` の並びとも rId の順とも一致しない — Excel でシートを消したり
/// 並べ替えたりすると離れる。`r:id` か rels の項が無いときだけ、部品を
/// **数として**並べ替えて位置で対にする(昔のやり方)。
///
/// 返すのは `<sheet>` と同じ長さの列。解けなかった所は空文字
/// (中身は空になるが、**名前と並びは狂わない**)。
///
/// `entries` は zip にある部品の全部(的が実在するかを確かめる)、
/// `parts` は控えに使う `xl/worksheets/sheetN.xml` を数で並べた列
pub(super) fn sheet_parts(
    rids: &[Option<String>],
    rels: &[(String, String)],
    entries: &[String],
    parts: &[String],
) -> Vec<String> {
    rids.iter()
        .enumerate()
        .map(|(i, rid)| {
            rid.as_deref()
                .and_then(|r| rels.iter().find(|(id, _)| id == r))
                .map(|(_, target)| target.clone())
                .filter(|p| entries.iter().any(|n| n == p))
                .or_else(|| parts.get(i).cloned())
                .unwrap_or_default()
        })
        .collect()
}

/// `<definedName>` が「単純」か — こちらのモデルで往復できる名前か。
///
/// **数ではなく意味で見る。** 前は属性の**数**を数えて、知っている分
/// (`name` と `localSheetId`)にちょうど合うときだけ単純としていた。
/// LibreOffice は名前の定義すべてに `function="false" hidden="false"
/// vbProcedure="false"` を**既定値でも書く**ので数が合わず、中身は Excel と
/// 同じ(`式!$A$1:$A$5`)なのに全部「理解できない名前」へ落ちていた。
/// 式から引くと `#NAME?` になる(2026-08-09 第2便)。
///
/// 見方:
/// - `name` / `localSheetId` — 既に理解して往復させている。単純のまま
/// - 真偽の属性 — **偽(`0` / `false`)は無いのと同じ**。真なら隠し名前か
///   マクロなので、こちらでは扱わず原文で持ち越す
/// - それ以外(`comment` / `description` など中身を持つ属性)— 単純と見ると
///   保存で書き戻せず**黙って落ちる**ので、原文で持ち越す側へ回す
pub(super) fn defined_name_plain(e: &BytesStart) -> bool {
    /// 既定が偽で、立っていたら単純ではなくなる属性
    const FLAGS: [&str; 6] = [
        "hidden",
        "function",
        "vbProcedure",
        "xlm",
        "publishToServer",
        "workbookParameter",
    ];
    e.attributes().flatten().all(|a| {
        let k = String::from_utf8_lossy(local(a.key.as_ref())).to_string();
        let v = String::from_utf8_lossy(&a.value).to_string();
        match k.as_str() {
            "name" => true,
            // 読めない番号は「理解した」と言えない(シート限定が消える)
            "localSheetId" => v.parse::<usize>().is_ok(),
            _ if FLAGS.contains(&k.as_str()) => !matches!(v.as_str(), "1" | "true" | "TRUE"),
            _ => false,
        }
    })
}

/// commentsN.xml → (セル参照, 本文) の列
/// 古い `commentsN.xml`(著者の一覧 + セルごとの1件)を読む。
///
/// **著者も拾う。** 前は `<authors>` と `authorId` を捨てていたので、
/// 誰が書いたコメントか分からなくなっていた。
/// The `<text>` of each `<comment>` as written (inner XML), by cell
pub(super) fn parse_comment_texts(xml: &str) -> Vec<(Pos, String)> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(a) = rest.find("<comment ") {
        let after = &rest[a..];
        let end = element_end(after, 0, "comment");
        let el = &after[..end];
        rest = &after[end..];
        let Some(p) = el.find("ref=\"").and_then(|i| {
            let t = &el[i + 5..];
            Pos::parse(&t[..t.find('"')?])
        }) else { continue };
        if let (Some(i), Some(j)) = (el.find("<text>"), el.rfind("</text>")) {
            if i + 6 <= j {
                out.push((p, strip_rev_attrs(&el[i + 6..j])));
            }
        }
    }
    out
}

/// The `v:shape` of each note in a legacy drawing (VML), by cell
pub(super) fn parse_comment_shapes(vml: &str) -> Vec<(Pos, String)> {
    let mut out = Vec::new();
    let mut rest = vml;
    while let Some(a) = rest.find("<v:shape ") {
        let after = &rest[a..];
        let Some(z) = after.find("</v:shape>") else { break };
        let el = &after[..z + "</v:shape>".len()];
        rest = &after[z + "</v:shape>".len()..];
        if !el.contains("ObjectType=\"Note\"") {
            continue;
        }
        let num = |tag: &str| -> Option<u32> {
            let open = format!("<x:{tag}>");
            let i = el.find(&open)? + open.len();
            el[i..el[i..].find('<')? + i].trim().parse().ok()
        };
        if let (Some(r), Some(c)) = (num("Row"), num("Column")) {
            out.push((Pos::new(r, c), el.to_string()));
        }
    }
    out
}

pub(super) fn parse_comments(xml: &str) -> Vec<(Pos, book::CommentThread)> {
    use book::{CommentEntry, CommentThread};
    let mut r = Reader::from_str(xml);
    r.config_mut().trim_text(false);
    let mut out: Vec<(Pos, CommentThread)> = Vec::new();
    let mut buf = Vec::new();
    let mut cur: Option<Pos> = None;
    let mut text = String::new();
    let mut in_t = false;
    // 著者の一覧。comment@authorId がこの並びを指す
    let mut authors: Vec<String> = Vec::new();
    let mut in_authors = false;
    let mut in_author = false;
    let mut who = String::new();
    loop {
        match r.read_event_into(&mut buf) {
            Ok(Event::Eof) | Err(_) => break,
            Ok(Event::Start(e)) => match local(e.name().as_ref()) {
                b"authors" => in_authors = true,
                b"author" if in_authors => in_author = true,
                b"comment" => {
                    cur = attr(&e, "ref").and_then(|s| Pos::parse(&s));
                    text.clear();
                    who = attr(&e, "authorId")
                        .and_then(|i| i.parse::<usize>().ok())
                        .and_then(|i| authors.get(i).cloned())
                        .unwrap_or_default();
                }
                b"t" if cur.is_some() => in_t = true,
                _ => {}
            },
            Ok(Event::Text(t)) if in_t => text.push_str(&t.unescape().unwrap_or_default()),
            Ok(Event::Text(t)) if in_author => {
                who.push_str(&t.unescape().unwrap_or_default())
            }
            Ok(Event::End(e)) => match local(e.name().as_ref()) {
                b"t" => in_t = false,
                b"author" => {
                    in_author = false;
                    authors.push(std::mem::take(&mut who));
                }
                b"authors" => in_authors = false,
                b"comment" => {
                    if let Some(p) = cur.take() {
                        out.push((
                            p,
                            CommentThread {
                                done: false,
                                entries: vec![CommentEntry {
                                    who: std::mem::take(&mut who),
                                    when: String::new(),
                                    text: std::mem::take(&mut text),
                                }],
                            },
                        ));
                    }
                }
                _ => {}
            },
            _ => {}
        }
        buf.clear();
    }
    out
}

/// `xl/threadedComments/threadedCommentN.xml` を読む。**こちらが本体** —
/// 古い `commentsN.xml` はその写しなので、両方あればこちらを採る。
///
/// 1件は `<threadedComment ref dT personId id parentId done><text>…</text>`。
/// `parentId` を持つものが返信で、親の後ろに並ぶ。`personId` は
/// `xl/persons/person.xml` の表示名を指す。
pub(super) fn parse_threaded_comments(
    xml: &str,
    persons: &std::collections::BTreeMap<String, String>,
) -> Vec<(Pos, book::CommentThread)> {
    use book::{CommentEntry, CommentThread};
    let mut r = Reader::from_str(xml);
    r.config_mut().trim_text(false);
    // (場所, 自分のid, 親のid, 解決済み, 発言)
    let mut items: Vec<(Pos, String, Option<String>, bool, CommentEntry)> = Vec::new();
    let mut buf = Vec::new();
    let mut cur: Option<(Pos, String, Option<String>, bool, CommentEntry)> = None;
    let mut in_text = false;
    loop {
        match r.read_event_into(&mut buf) {
            Ok(Event::Eof) | Err(_) => break,
            Ok(Event::Start(e)) => match local(e.name().as_ref()) {
                b"threadedComment" => {
                    let p = attr(&e, "ref").and_then(|s| Pos::parse(&s));
                    let who = attr(&e, "personId")
                        .and_then(|id| persons.get(&id).cloned())
                        .unwrap_or_default();
                    cur = p.map(|p| {
                        (
                            p,
                            attr(&e, "id").unwrap_or_default(),
                            attr(&e, "parentId"),
                            matches!(attr(&e, "done").as_deref(), Some("1") | Some("true")),
                            CommentEntry {
                                who,
                                when: attr(&e, "dT").unwrap_or_default(),
                                text: String::new(),
                            },
                        )
                    });
                }
                b"text" if cur.is_some() => in_text = true,
                _ => {}
            },
            Ok(Event::Text(t)) if in_text => {
                if let Some(c) = &mut cur {
                    c.4.text.push_str(&t.unescape().unwrap_or_default());
                }
            }
            Ok(Event::End(e)) => match local(e.name().as_ref()) {
                b"text" => in_text = false,
                b"threadedComment" => {
                    if let Some(c) = cur.take() {
                        items.push(c);
                    }
                }
                _ => {}
            },
            _ => {}
        }
        buf.clear();
    }
    // 場所ごとに束ねる。**親を先に、返信をその後ろに** — 原文の並びが
    // すでにその順なので、親を持たないものを先に流し込む
    let mut out: Vec<(Pos, CommentThread)> = Vec::new();
    for (p, _id, parent, done, entry) in items {
        match out.iter_mut().find(|(q, _)| *q == p) {
            Some((_, th)) => {
                th.done |= done;
                th.entries.push(entry);
            }
            None => {
                // 親が先に来なかった筋(壊れた原文)でも落とさない
                let _ = &parent;
                out.push((p, CommentThread { done, entries: vec![entry] }));
            }
        }
    }
    out
}

/// Elements of a sheet part that keep their start and end form when nothing is between them
/// (cells, rows, texts and formulas carry state from the one to the other)
const SHEET_TEXT_ELEMENTS: &[&[u8]] = &[
    b"c", b"row", b"f", b"v", b"t", b"is", b"rPh", b"sheetData", b"worksheet", b"sheetView",
    b"sheetViews", b"customSheetView", b"oddHeader", b"oddFooter", b"evenHeader", b"evenFooter",
    b"firstHeader", b"firstFooter", b"headerFooter", b"rowBreaks", b"colBreaks",
];

pub(super) fn parse_sheet(xml: &str, shared: &[String], rubies: &[Option<String>],
               runs: &[Vec<book::RichRun>],
               styles: &[book::CellFormat], name: &str, rep: &mut Report) -> Sheet {
    let mut r = Reader::from_str(xml);
    r.config_mut().trim_text(false);
    let mut sh = Sheet::new(name);
    let (mut pos, mut ty) = (None::<Pos>, String::new());
    // いま <colBreaks> の中か(<rowBreaks> と <brk> の形が同じため)
    let mut in_col_breaks = false;
    // いま <customSheetView> の中か。**あそこにも <pane> がぶら下がる** —
    // 誰かが昔しまい込んだ表示設定を、いまの固定枠として読んでしまわないため
    // (pageSetup など他の元素も同じ形で入るが、そちらは元からの持ち越し)
    let mut in_custom_view = false;
    // **「紙 N 枚に収める」が選ばれているか**(`<pageSetUpPr fitToPage="1"/>`)。
    // これが無ければ `pageSetup` の `fitToWidth`/`fitToHeight` は効きません。
    // sheetPr はシートの先頭、pageSetup は末尾なので、先にこちらが来ます
    let mut fit_to_page = false;
    let (mut in_v, mut in_f, mut in_is) = (false, false, false);
    // Inside the <t> of an inline string: the blanks at its ends belong to the text
    let mut in_t = false;
    let (mut v, mut f) = (String::new(), String::new());
    // Shared formulas (18.3.1.40): the master (`<f t="shared" ref=".." si="N">text</f>`) keeps the
    // text, the cells that share it have `<f t="shared" si="N"/>` and get the text moved by
    // the distance from the master
    let mut shared_masters: std::collections::HashMap<String, (Pos, String)> = Default::default();
    let mut f_si: Option<String> = None;
    let mut f_child_si: Option<String> = None;
    // 印刷のヘッダー/フッター。いまどの区分の中か
    // ("oddHeader" などの元素の名前をそのまま持つ)
    let mut hf_side: Option<Vec<u8>> = None;
    let mut style: Option<usize> = None;
    let mut buf = Vec::new();
    loop {
        match next_leaf(&mut r, &mut buf, SHEET_TEXT_ELEMENTS) {
            Ok(Event::Eof) | Err(_) => break,
            Ok(Event::Start(e)) => match local(e.name().as_ref()) {
                // 印刷のヘッダー/フッター(文字は子の Text で拾う)
                b"oddHeader" | b"oddFooter" | b"evenHeader" | b"evenFooter"
                | b"firstHeader" | b"firstFooter" => {
                    hf_side = Some(local(e.name().as_ref()).to_vec());
                }
                // 奇数偶数・先頭頁で分ける旗(headerFooter の属性)。
                // **持たないと保存で偶数・先頭のヘッダーが消える**
                b"headerFooter" => {
                    let on = |k: &str| {
                        matches!(attr(&e, k).as_deref(), Some("1") | Some("true"))
                    };
                    sh.hf_diff_odd_even = on("differentOddEven");
                    sh.hf_diff_first = on("differentFirst");
                }
                b"row" => row_height(&e, &mut sh),
                b"c" => {
                    // The four attributes are taken in one pass (the first of each name counts)
                    let (mut a_r, mut a_t, mut a_ph, mut a_s) = (None, None, None, None);
                    for a in e.attributes().flatten() {
                        let slot = match local(a.key.as_ref()) {
                            b"r" => &mut a_r,
                            b"t" => &mut a_t,
                            b"ph" => &mut a_ph,
                            b"s" => &mut a_s,
                            _ => continue,
                        };
                        if slot.is_none() {
                            *slot = Some(String::from_utf8_lossy(&a.value).to_string());
                        }
                    }
                    pos = a_r.and_then(|s| Pos::parse(&s));
                    saw_cell(&mut sh, pos);
                    ty = a_t.unwrap_or_default();
                    if let (Some(p), Some(ph)) = (pos, a_ph) {
                        if ph == "1" || ph == "true" {
                            sh.phonetic_show.insert(p);
                        }
                    }
                    // s は styles.xml の cellXfs の索引。書式はそちらにある
                    // A cell without `s` has format 0 (ECMA-376 18.3.1.4, the default of `s`);
                    // it is noted when format 0 has a number format, which changes what
                    // the cell shows
                    style = a_s
                        .and_then(|s| s.parse::<usize>().ok())
                        .or_else(|| styles.first().is_some_and(|f| f.number_format.is_some()).then_some(0));
                    v.clear(); f.clear();
                    f_si = None;
                    f_child_si = None;
                }
                b"v" => in_v = true,
                b"f" => {
                    in_f = true;
                    f_si = (attr(&e, "t").as_deref() == Some("shared"))
                        .then(|| attr(&e, "si"))
                        .flatten();
                    // 昔ながらの配列数式(CSE)。**覆う範囲は式でなく人が
                    // 決める**ので、その範囲をここで覚える
                    if attr(&e, "t").as_deref() == Some("array") {
                        if let (Some(p), Some(r)) = (pos, attr(&e, "ref")) {
                            let mut it = r.split(':');
                            let a = it.next().and_then(Pos::parse);
                            let b = it.next().and_then(Pos::parse).or(a);
                            if let (Some(a), Some(b)) = (a, b) {
                                let h = b.row.saturating_sub(a.row) + 1;
                                let w = b.col.saturating_sub(a.col) + 1;
                                sh.cse.insert(p, (h, w));
                            }
                        }
                    }
                }
                b"is" => in_is = true,
                b"t" if in_is => in_t = true,
                b"mergeCell" => merge(&e, &mut sh),
                // **全行の既定の高さ。** 書いてはいたが読んでいなかった
                // (2026-08-10)。無い行はこれで描くので、落とすと行間が変わる
                b"sheetFormatPr" => {
                    sh.default_row_height =
                        attr(&e, "defaultRowHeight").and_then(|v| v.parse::<f32>().ok());
                    // **全列の既定幅もここにある。** `<col>` の無い列はこの幅
                    if sh.default_col_xlsx.is_none() {
                        sh.default_col_xlsx =
                            attr(&e, "defaultColWidth").and_then(|v| v.parse::<f32>().ok());
                    }
                    sh.base_col_xlsx = attr(&e, "baseColWidth").and_then(|v| v.parse::<f32>().ok());
                }
                b"col" => col_width(&e, &mut sh),
                // 画面の見え方と固定枠。**Excel の sheetView は子を抱えるので
                // ここ(Start)に来る** — Empty 側にも同じ組を置いてある
                b"sheetView" => sheet_view(&e, &mut sh),
                b"pane" if !in_custom_view => pane(&e, &mut sh),
                b"customSheetView" => in_custom_view = true,
                // 改ページの束。**中の <brk> は縦横で形が同じ**なので、
                // どちらの中にいるかをここで覚える(Start でしか来ない)
                b"rowBreaks" => in_col_breaks = false,
                b"colBreaks" => in_col_breaks = true,
                _ => {}
            },
            Ok(Event::Empty(e)) => match local(e.name().as_ref()) {
                b"f" => {
                    if attr(&e, "t").as_deref() == Some("shared") {
                        f_child_si = attr(&e, "si");
                    }
                }
                b"col" => col_width(&e, &mut sh),
                // **全行の既定の高さと全列の既定幅。** 原本は
                // `<sheetFormatPr defaultRowHeight="15" customHeight="1"/>` と
                // **自己終了形**で書かれるので、Empty の枝にも要る。
                // **同じ形の穴は4度目**(sheetView・docx の <w:p/>・<row/>・これ)
                b"sheetFormatPr" => {
                    sh.default_row_height =
                        attr(&e, "defaultRowHeight").and_then(|v| v.parse::<f32>().ok());
                    if sh.default_col_xlsx.is_none() {
                        sh.default_col_xlsx =
                            attr(&e, "defaultColWidth").and_then(|v| v.parse::<f32>().ok());
                    }
                    sh.base_col_xlsx = attr(&e, "baseColWidth").and_then(|v| v.parse::<f32>().ok());
                }
                // **書き手が申告した大きさ** `<dimension ref="A1:CN46"/>`。
                // 単独では信じない — `Sheet::size` が実際と大きいほうを採る
                b"sheetCalcPr" => {
                    sh.full_calc_on_load = matches!(attr(&e, "fullCalcOnLoad").as_deref(), Some("1") | Some("true"));
                }
                b"dimension" => {
                    if let Some(r) = attr(&e, "ref") {
                        let end = r.rsplit(':').next().unwrap_or(&r);
                        if let Some(p) = Pos::parse(end) {
                            sh.dim = Some((p.row + 1, p.col + 1));
                        }
                    }
                }
                // **中身の無い行 `<row r="71" ht="23.1" customHeight="1"/>`。**
                // 高さだけ決めた空行で、帳票では行間の調整によく使う。
                // Start の枝にしか置いていなかったので、**高さが落ちていた**
                // (日銀の資金循環で 115 箇所。2026-08-10)。
                //
                // **同じ形の穴は3度目。** xlsx の sheetView(Empty の枝にしか
                // 無かった)・docx の `<w:p/>`(Start の枝にしか無かった)。
                // quick-xml で読む所は、**Start と Empty の両方に置いたか**を
                // 要素ごとに確かめること
                b"row" => row_height(&e, &mut sh),
                b"c" => {
                    // 値の無い自己完結のセル。書式だけなら、それは帳票の枠 —
                    // 落とすと保存で罫線が消える(Excel 以外の道具が書く形)
                    saw_cell(&mut sh, attr(&e, "r").and_then(|s| Pos::parse(&s)));
                    if let (Some(p), Some(si)) = (
                        attr(&e, "r").and_then(|s| Pos::parse(&s)),
                        attr(&e, "s").and_then(|s| s.parse::<usize>().ok()),
                    ) {
                        let fmt = styles.get(si).cloned().unwrap_or_default();
                        if !fmt.is_plain() {
                            rep.cells += 1;
                            sh.set(p, Cell { formula: None, value: Value::Empty, fmt });
                            sh.style_of.insert(p, si as u32);
                        } else if sh.col_xf.contains_key(&p.col) || sh.row_xf.contains_key(&p.row) {
                            // A cell of its own with no look in a column or row that has one:
                            // it stays, as it hides the look of the line
                            sh.cells.insert(p, Cell::default());
                        }
                    }
                    pos = None;
                }
                b"mergeCell" => merge(&e, &mut sh),
                // 印刷の設定。読むだけ(保存は原文持ち越しが正)— PDF が従う
                b"pageSetup" => {
                    sh.landscape = attr(&e, "orientation").as_deref() == Some("landscape");
                    sh.paper_size = attr(&e, "paperSize").and_then(|v| v.parse().ok());
                    sh.print_scale = attr(&e, "scale").and_then(|v| v.parse().ok());
                    // 紙 N 枚に収める。0 は「合わせない」なので None に倒す。
                    // **`fitToPage` が選ばれていないときは読みません**
                    // (2026-08-31)。Excel はそのとき `scale` のほうを使います。
                    // 国税庁の消費税の表は `scale="78"` と `fitToWidth="2"` が
                    // 両方あり、後者を使うと 83.7% に**広がって**紙が1列増えます
                    let n = |k: &str| match attr(&e, k) {
                        Some(v) => v.parse::<u32>().ok().filter(|v| *v > 0),
                        None => Some(1),
                    };
                    if fit_to_page {
                        sh.fit_to_w = n("fitToWidth");
                        sh.fit_to_h = n("fitToHeight");
                    }
                }
                // 「紙 N 枚に収める」を選んだ印。sheetPr の子で、シートの先頭に来る
                b"pageSetUpPr" if !in_custom_view => {
                    fit_to_page =
                        matches!(attr(&e, "fitToPage").as_deref(), Some("1") | Some("true"));
                }
                b"printOptions" => {
                    let on = |k: &str| {
                        matches!(attr(&e, k).as_deref(), Some("1") | Some("true"))
                    };
                    sh.print_gridlines = on("gridLines");
                    sh.print_headings = on("headings");
                    // **紙の中で中央に置くか。** 読まないと左と上に寄ります
                    sh.h_centered = on("horizontalCentered");
                    sh.v_centered = on("verticalCentered");
                }
                // 画面の見え方(右から左・格子線・倍率)と固定枠。
                // 子を持たない sheetView はこちら(Start 側にも同じ組がある)
                b"sheetView" => sheet_view(&e, &mut sh),
                b"pane" if !in_custom_view => pane(&e, &mut sh),
                // シート見出し(タブ)の色。rgb 指定だけ拾う(theme 指定は色に解けない)
                b"tabColor" => {
                    sh.tab_color = attr(&e, "rgb").or_else(|| {
                        // A theme colour is resolved when the theme is known (`resolve_theme_colours`)
                        attr(&e, "theme").map(|t| format!("theme:{t}:{}", attr(&e, "tint").unwrap_or_default()))
                    });
                }
                // **範囲ごとの保護**(2026-08-30)。The password hash of a range is kept as written
                b"protectedRange" => {
                    if let Some(sq) = attr(&e, "sqref") {
                        let na = attr(&e, "name").unwrap_or_default();
                        let k: Vec<(String, String)> = ["algorithmName", "hashValue", "saltValue", "spinCount", "password", "securityDescriptor"]
                            .iter().filter_map(|n| attr(&e, n).map(|v| (n.to_string(), v))).collect();
                        if !k.is_empty() {
                            sh.protect_range_keys.insert(na.clone(), k);
                        }
                        sh.protect_ranges.push((na, sq));
                    }
                }
                // シートの保護。sheet="0" と書く道具は保護していない扱い
                b"sheetProtection" => {
                    sh.protected =
                        !matches!(attr(&e, "sheet").as_deref(), Some("0") | Some("false"));
                    // **xlsx は「禁じる」向きで書く**(formatCells="1" = 禁じる)。
                    // こちらは「許す」向きで持つので裏返す。属性が無いときの
                    // 既定も向きが違う: 選択は許す(false=禁じない)、
                    // 他は禁じる(true)— Excel が保護を掛けたときの初期値
                    let deny = |k: &str, when_absent: bool| -> bool {
                        match attr(&e, k).as_deref() {
                            Some("0") | Some("false") => false,
                            Some(_) => true,
                            None => when_absent,
                        }
                    };
                    // The password hash is kept as written (18.3.1.85)
                    let k: Vec<(String, String)> = ["algorithmName", "hashValue", "saltValue", "spinCount", "password"]
                        .iter().filter_map(|n| attr(&e, n).map(|v| (n.to_string(), v))).collect();
                    sh.protect_key = (!k.is_empty()).then_some(book::ProtectKey { xlsx: k, ods: None });
                    let a = &mut sh.protect_allow;
                    // **既定は禁止**(objects を書かない古い版は「図形も保護」)
                    a.objects = !deny("objects", true);
                    a.select_locked = !deny("selectLockedCells", false);
                    a.select_unlocked = !deny("selectUnlockedCells", false);
                    a.format_cells = !deny("formatCells", true);
                    a.format_cols = !deny("formatColumns", true);
                    a.format_rows = !deny("formatRows", true);
                    a.insert_cols = !deny("insertColumns", true);
                    a.insert_rows = !deny("insertRows", true);
                    a.insert_links = !deny("insertHyperlinks", true);
                    a.delete_cols = !deny("deleteColumns", true);
                    a.delete_rows = !deny("deleteRows", true);
                    a.sort = !deny("sort", true);
                    a.autofilter = !deny("autoFilter", true);
                    a.pivot = !deny("pivotTables", true);
                }
                // 改ページ。**縦(colBreaks)と横(rowBreaks)を取り違えない** —
                // どちらの中にいるかを見る。縦は読んでいなかったので、Excel で
                // 入れた列の区切りが開いて保存するだけで消えていた
                b"rowBreaks" => in_col_breaks = false,
                b"colBreaks" => in_col_breaks = true,
                b"brk" => {
                    if let Some(id) = attr(&e, "id").and_then(|v| v.parse().ok()) {
                        if in_col_breaks {
                            sh.col_breaks.push(id);
                        } else {
                            sh.row_breaks.push(id);
                        }
                    }
                }
                b"pageMargins" => {
                    let g = |k: &str| {
                        attr(&e, k).and_then(|v| v.parse::<f32>().ok()).map(|inch| inch * 25.4)
                    };
                    if let (Some(l), Some(r), Some(t), Some(b)) =
                        (g("left"), g("right"), g("top"), g("bottom"))
                    {
                        sh.margins_mm = Some((l, r, t, b));
                    }
                    if let (Some(h), Some(f)) = (g("header"), g("footer")) {
                        sh.hf_margins_mm = Some((h, f));
                    }
                }
                _ => {}
            },
            Ok(Event::Text(t)) if hf_side.is_some() => {
                let s = t.unescape().unwrap_or_default().to_string();
                if !s.is_empty() {
                    match hf_side.as_deref() {
                        Some(b"oddHeader") => sh.header = Some(s),
                        Some(b"oddFooter") => sh.footer = Some(s),
                        Some(b"evenHeader") => sh.header_even = Some(s),
                        Some(b"evenFooter") => sh.footer_even = Some(s),
                        Some(b"firstHeader") => sh.header_first = Some(s),
                        Some(b"firstFooter") => sh.footer_first = Some(s),
                        _ => {}
                    }
                }
            }
            Ok(Event::Text(t)) if in_v || in_f || in_is => {
                // The blanks between the tags of <is> are no text
                if !(in_is && !in_t) {
                    let s = t.unescape().unwrap_or_default();
                    if in_f { f.push_str(&s) } else { v.push_str(&s) }
                }
            }
            Ok(Event::End(e)) => match local(e.name().as_ref()) {
                b"oddHeader" | b"oddFooter" | b"evenHeader" | b"evenFooter"
                | b"firstHeader" | b"firstFooter" => hf_side = None,
                b"customSheetView" => in_custom_view = false,
                b"v" => in_v = false,
                b"f" => {
                    in_f = false;
                    if let (Some(si), Some(p)) = (f_si.take(), pos) {
                        if !f.is_empty() {
                            shared_masters.insert(si, (p, f.clone()));
                        }
                    }
                }
                b"is" => in_is = false,
                b"t" => in_t = false,
                b"c" => {
                    if let Some(p) = pos.take() {
                        if f.is_empty() {
                            if let Some((m, text)) = f_child_si.take().and_then(|si| shared_masters.get(&si)) {
                                f = book::offset_refs(
                                    text,
                                    i64::from(p.row) - i64::from(m.row),
                                    i64::from(p.col) - i64::from(m.col),
                                );
                            }
                        }
                        let value = match ty.as_str() {
                            "s" => {
                                let i = v.trim().parse::<usize>().ok();
                                // ふりがな(rPh)はセルに紐づけて持つ
                                if let Some(r) =
                                    i.and_then(|i| rubies.get(i).cloned()).flatten()
                                {
                                    let mut parts = r.splitn(3, '\u{0}');
                                    let reading = parts.next().unwrap_or("");
                                    let seg = parts.next().unwrap_or("");
                                    if !seg.is_empty() {
                                        sh.phonetic_seg.insert(p, seg.to_string());
                                    }
                                    if !reading.is_empty() {
                                        sh.phonetics.insert(p, reading.to_string());
                                    }
                                    // The settings of the string (`phoneticPr`): font, type, alignment
                                    if let Some(pr) = parts.next().filter(|x| !x.is_empty()) {
                                        let mut a = pr.split('\t');
                                        let font_id = a.next().and_then(|v| v.parse::<u32>().ok());
                                        let kind = a.next().and_then(book::PhoneticType::from_xml);
                                        let align = a.next().and_then(book::GuideAlign::from_xml);
                                        sh.phonetic_look.insert(p, book::PhoneticLook {
                                            kind: kind.unwrap_or_default(),
                                            align: align.unwrap_or_default(),
                                            font: None,
                                            font_id,
                                        });
                                    }
                                }
                                // セルの中の飾り(richtext)も紐づけて持つ —
                                // 描く側(画面・紙)が見る
                                if let Some(rs) = i.and_then(|i| runs.get(i)) {
                                    if !rs.is_empty() {
                                        sh.rich_runs.insert(p, rs.clone());
                                    }
                                }
                                i.and_then(|i| shared.get(i).cloned())
                                    .map(Value::Text).unwrap_or(Value::Empty)
                            }
                            "b" => Value::Bool(v.trim() == "1"),
                            "e" => Value::Error(v.trim().to_string()),
                            "str" => Value::Text(xstring(&v)),
                            // Blanks at the ends of an inline string stay (xml:space="preserve")
                            "inlineStr" => Value::Text(xstring(&v)),
                            _ => match v.trim().parse::<f64>() {
                                Ok(n) => Value::Number(n),
                                Err(_) if v.trim().is_empty() => Value::Empty,
                                Err(_) => Value::Text(v.trim().to_string()),
                            },
                        };
                        let fmt = style
                            .and_then(|i| styles.get(i).cloned())
                            .unwrap_or_default();
                        let cell = Cell {
                            formula: (!f.is_empty()).then(|| f.clone()),
                            value,
                            fmt,
                        };
                        // **罫線だけのセル**も帳票では意味を持つので落とさない
                        if cell.formula.is_some() || !cell.value.is_empty()
                            || !cell.fmt.is_plain() {
                            rep.cells += 1;
                            sh.set(p, cell);
                            // 原本の書式索引を控える(保存で据え置くため)
                            if let Some(si) = style {
                                sh.style_of.insert(p, si as u32);
                            }
                        }
                    }
                }
                _ => {}
            },
            _ => {}
        }
        buf.clear();
    }
    // A sheet without `pageMargins` is printed with Excel's normal margins.
    // ECMA-376 Part 1, 18.3.1.62 makes the element optional and gives no
    // value for its absence (only an example of 0.7in, 0.75in and 0.3in),
    // so the margins Excel uses are taken: Excel set an xlsx written without
    // the element 0.7in from the left edge (2026-10-12, Excel 16.0.20430 on
    // Windows 11), where the paper default put it at 20mm
    if sh.margins_mm.is_none() {
        sh.margins_mm = Some((0.7 * 25.4, 0.7 * 25.4, 0.75 * 25.4, 0.75 * 25.4));
    }
    if sh.hf_margins_mm.is_none() {
        sh.hf_margins_mm = Some((0.3 * 25.4, 0.3 * 25.4));
    }
    // The format of a whole column or row, as the app edits it. The number of the file's `xf`
    // stays in `col_xf` and `row_xf`, so that a line nobody changed is written back as it was
    for (c, x) in sh.col_xf.clone() {
        if let Some(f) = styles.get(x as usize).filter(|f| !f.is_plain()) {
            sh.col_fmt.insert(c, f.clone());
        }
    }
    for (r, x) in sh.row_xf.clone() {
        if let Some(f) = styles.get(x as usize).filter(|f| !f.is_plain()) {
            sh.row_fmt.insert(r, f.clone());
        }
    }
    sh
}

/// `dc:creator` の1つの文字列を著者の列に割る。
///
/// Excel は複数の著者を**1つの要素に `;` 区切り**で入れる。前後の空白は
/// 落とし、空の断片は数えない — 「山田;」は1人であって、名無しの2人目は
/// いない。区切りが無ければそのまま1人。
pub(super) fn split_creators(raw: &str) -> Vec<String> {
    raw.split(';').map(|t| t.trim()).filter(|t| !t.is_empty()).map(String::from).collect()
}

/// `docProps/custom.xml` を読む。
///
/// 一件は `<property fmtid="…" pid="…" name="…"><vt:型>値</vt:型></property>`。
/// **`fmtid` と `pid` は読まない** — この部品の `fmtid` は規格が1つに
/// 定めていて(D5CDD505-…)、`pid` は2からの連番。書くときに振り直すので
/// 原文の番号を持ち歩いても使い道がない。ただし `linkTarget` は意味を持つ
/// ので抱える。知らない型も捨てずに `Other` で抱える。
pub(super) fn parse_custom_props(xml: &str) -> Vec<book::CustomProp> {
    use book::{CustomProp, CustomVal};
    let unesc = |t: &str| {
        t.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"")
            .replace("&apos;", "'").replace("&amp;", "&")
    };
    let mut out: Vec<CustomProp> = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find("<property") {
        rest = &rest[i..];
        let Some(head_end) = rest.find('>') else { break };
        let head = &rest[..head_end];
        // name="…" を取る。無名の property は Excel も作らないので飛ばす
        let grab_attr = |want: &str| -> Option<String> {
            let pat = format!("{want}=\"");
            head.find(&pat).and_then(|a| {
                let s = &head[a + pat.len()..];
                s.find('"').map(|b| unesc(&s[..b]))
            })
        };
        let name = grab_attr("name").unwrap_or_default();
        let link = grab_attr("linkTarget").filter(|t| !t.is_empty());
        let body_end = rest.find("</property>").unwrap_or(rest.len());
        let body = &rest[head_end + 1..body_end.max(head_end + 1)];
        rest = &rest[body_end.min(rest.len())..];
        if name.is_empty() {
            continue;
        }
        // 中身は `<vt:型>値</vt:型>` ひとつ。接頭辞は原本によって変わる
        // (`vt:` が既定だが、根で既定名前空間にしている物もある)ので
        // 接頭辞は捨てて**局所名で見る**
        let Some(a) = body.find('<') else { continue };
        let Some(b) = body[a..].find('>').map(|k| a + k) else { continue };
        // The element name without attributes (`vt:vector size="1" …` is the vector)
        let tag_full = body[a + 1..b].split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("");
        let tag = tag_full.split(':').next_back().unwrap_or(tag_full);
        // A vector or an array holds elements, not text: it is kept as the file wrote it
        // (`Other("xml", …)`, written back as it is). Only the `vt:` prefix is kept, since the
        // part that is written declares that one
        if matches!(tag, "vector" | "array") && tag_full.starts_with("vt:") {
            let el = body[a..].trim().to_string();
            let el = if el.contains("</vt:") { el } else { String::new() };
            if !el.is_empty() {
                let v = CustomVal::Other("xml".to_string(), el);
                if let Some(k) = out.iter().position(|p: &CustomProp| p.name == name) {
                    out[k].value = v;
                    out[k].link = link;
                } else {
                    out.push(CustomProp { name, value: v, link });
                }
            }
            continue;
        }
        let inner = body[b + 1..]
            .find('<')
            .map(|k| &body[b + 1..b + 1 + k])
            .unwrap_or("");
        let raw = unesc(inner);
        let value = match tag {
            "lpwstr" | "lpstr" => CustomVal::Text(raw),
            "r8" | "r4" => match raw.trim().parse::<f64>() {
                Ok(n) => CustomVal::Number(n),
                Err(_) => CustomVal::Other(tag.to_string(), raw),
            },
            "filetime" | "date" => CustomVal::Date(raw),
            // XML の真偽は "true"/"false" と "1"/"0" の両方が来る
            "bool" => match raw.trim() {
                "true" | "1" => CustomVal::Bool(true),
                "false" | "0" => CustomVal::Bool(false),
                _ => CustomVal::Other(tag.to_string(), raw),
            },
            _ => CustomVal::Other(tag.to_string(), raw),
        };
        // 名前はブックの中で一意。同じ名前が二度来たら後を採る
        if let Some(k) = out.iter().position(|p: &CustomProp| p.name == name) {
            out[k].value = value;
            out[k].link = link;
        } else {
            out.push(CustomProp { name, value, link });
        }
    }
    out
}

/// **How to read an xlsx**: whose way of counting column widths the
/// workbook follows, and, if given, which date system to take over what the
/// file says (`workbookPr@date1904`)
#[derive(Debug, Clone, Default)]
pub struct ReadOptions {
    pub platform: book::Platform,
    pub date1904: Option<bool>,
    /// The time zone the workbook's clock times are in (an IANA name).
    /// None or an unknown name = the zone this computer is set to
    pub time_zone: Option<String>,
}

#[cfg(test)]
pub fn read<R: Read + Seek>(src: R) -> Result<(Book, Report), String> {
    read_with(src, &ReadOptions::default())
}

/// [`read`] with [`ReadOptions`]
pub fn read_with<R: Read + Seek>(src: R, opts: &ReadOptions) -> Result<(Book, Report), String> {
    let (mut book, rep, charts) = read_inner(src)?;
    if let Some(d) = opts.date1904 {
        book.date1904 = d;
    }
    if let Some(z) = opts.time_zone.as_deref().filter(|z| book::tz::is_zone(z.trim())) {
        book.time_zone = z.trim().to_string();
    }
    // **Column widths become millimetres here** (decided 2026-09-23): the
    // default font's digit, counted in the platform's pixels
    let digit_pt = book
        .default_font
        .as_ref()
        .and_then(|(name, pt)| {
            let pt = if *pt > 0.0 { *pt } else { book::DEFAULT_CELL_PT };
            // A default font with no name is what we write when the book
            // named none. Excel sets it in its own default font, so its
            // widths are counted with that font's digit, as
            // `ColBasis::default` counts them (`book::unnamed_digit_em`)
            if name.is_empty() {
                return Some(pt * book::unnamed_digit_em());
            }
            typeset::font::digit_em_named(name).map(|em| em * pt)
        })
        .unwrap_or(book::DEFAULT_CELL_PT * book::unnamed_digit_em());
    book.set_col_basis(opts.platform, digit_pt);
    // **Excel on Windows counts a digit in the pixels it measured**
    // (`book::mdw_of`), which MS PGothic 11pt makes 8 where the digit's width
    // rounds to 7 (2026-11-04). The same widths then come out as the screen
    // draws them; the print goes by the digit's true width
    if opts.platform == book::Platform::Windows {
        let std = book.default_font.as_ref().filter(|(n, _)| !n.is_empty());
        let mdw = std.and_then(|(n, pt)| book::mdw_of(n, if *pt > 0.0 { *pt } else { book::DEFAULT_CELL_PT }));
        if let Some(m) = mdw.filter(|m| *m != book.col_basis.mdw) {
            book.col_basis.mdw = m;
            let b = book.col_basis;
            for s in &mut book.sheets {
                s.col_mm_from_xlsx(&b);
            }
        }
    }
    // Windows Excel prints other sizes than its screen shows (`ColBasis::excel_print`)
    let font = book.default_font.as_ref().map(|(n, _)| n.clone()).unwrap_or_default();
    book.col_basis = book.col_basis.excel_print(&font, digit_pt);
    // A bigger standard font pads a column that has no width more
    let std_pt = book.default_font.as_ref().map(|(_, pt)| *pt).filter(|pt| *pt > 0.0).unwrap_or(book::DEFAULT_CELL_PT);
    book.col_basis = book.col_basis.with_font_pt(std_pt);
    // **A row with no height is fitted to what it holds**, as Excel does when
    // it opens the file (`book::row_fit`, 2026-11-04)
    let standard = book.default_font.clone();
    let basis = book.col_basis;
    for sh in &mut book.sheets {
        book::row_fit::fit_rows(sh, standard.as_ref(), &basis);
    }
    // The charts are drawn from the cells they read (`refresh_read_charts`), with the size of
    // the cells they are held by. A range the chart cannot read from the cells keeps the
    // values the file cached
    for c in charts {
        let Some(sh) = book.sheets.get_mut(c.sheet) else { continue };
        sh.read_charts.push(book::ReadChart {
            xml: c.xml,
            part: c.part,
            theme: c.theme,
            at: c.at,
            off: c.off,
            to: c.to,
            size: c.size,
            z: c.z,
            shown: 0,
            ..Default::default()
        });
    }
    super::chart_cache::refresh_read_charts(&mut book);
    Ok((book, rep))
}

/// A chart read from a drawing, drawn once the columns and rows are measured
struct PendingChart {
    sheet: usize,
    at: Pos,
    off: (f32, f32),
    to: Option<(Pos, f32, f32)>,
    size: (f32, f32),
    z: u32,
    /// The text of the chart part, and its name in the file
    xml: String,
    part: String,
    theme: Vec<String>,
}

/// The minor Latin face of a theme part (`a:minorFont/a:latin`)
pub(super) fn minor_face(tx: &str) -> Option<String> {
    tx.find("<a:minorFont>")
        .and_then(|i| tx[i..].find("<a:latin typeface=\"").map(|k| i + k + 19))
        .and_then(|i| tx[i..].find('"').map(|e| tx[i..i + e].to_string()))
        .filter(|f| !f.is_empty() && !f.starts_with('+'))
}

fn read_inner<R: Read + Seek>(src: R) -> Result<(Book, Report, Vec<PendingChart>), String> {
    let mut zip = zip::ZipArchive::new(src).map_err(|e| format!("zipを開けません: {e}"))?;
    crate::zip_guard(&mut zip)?;
    let mut rep = Report::default();
    let mut charts: Vec<PendingChart> = Vec::new();
    // A VBA project is never run and never written (an xlsm opens as its sheets)
    let macro_parts = {
        let mut ct = String::new();
        if let Ok(mut f) = zip.by_name("[Content_Types].xml") {
            let _ = f.read_to_string(&mut ct);
        }
        let names: Vec<String> = zip.file_names().map(str::to_string).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        book::macros::ooxml(&names, &ct)
    };
    if !macro_parts.is_empty() {
        rep.unsupported.push(("macros".to_string(), macro_parts.len()));
    }

    // The workbook's own parts, found through its relationships (ECMA-376
    // Part 2, 9.3: parts are reached by relationship, not by name). A
    // template of Excel's gallery keeps its theme as `xl/theme/theme11.xml`;
    // reading `theme1.xml` by name lost it, and every theme colour came out
    // as Office's default (2026-10-16)
    let book_part = {
        let mut s = String::new();
        if let Ok(mut f) = zip.by_name("xl/_rels/workbook.xml.rels") {
            let _ = f.read_to_string(&mut s);
        }
        let rels = parse_rels(&s);
        move |kind: &str, usual: &str| -> String {
            rels.iter()
                .find(|(_, ty, _, ext)| !ext && ty.rsplit('/').next() == Some(kind))
                .map(|(_, _, target, _)| resolve_book_target(target))
                .unwrap_or_else(|| usual.to_string())
        }
    };
    // 書式表を先に読む。セルの s= はこの索引
    let mut default_font: Option<(String, f32)> = None;
    let mut styles: Vec<book::CellFormat> = Vec::new();
    let mut dxfs: Vec<book::CondLook> = Vec::new();
    // テーマの色(styles より先に読む — 色を解くのに要る)
    let theme_minor: Option<String>;
    let theme_colors: Vec<String> = {
        let mut tx = String::new();
        if let Ok(mut f) = zip.by_name(&book_part("theme", "xl/theme/theme1.xml")) {
            let _ = f.read_to_string(&mut tx);
        }
        // The minor Latin face of the theme (21.1.2.3.7 +mn-lt): what text of a shape is set in
        // when its runs name no face
        theme_minor = minor_face(&tx);
        super::theme::parse(&tx)
    };
    let mut named_styles: Vec<(String, Option<u32>, book::CellFormat)> = Vec::new();
    // The fonts a phonetic guide can point at (`phoneticPr fontId`)
    let mut guide_fonts: Vec<Option<book::GuideFont>> = Vec::new();
    if let Ok(mut f) = zip.by_name(&book_part("styles", "xl/styles.xml")) {
        let mut s = String::new();
        let _ = f.read_to_string(&mut s);
        styles = crate::xlsx::styles::parse(&s, &theme_colors);
        guide_fonts = crate::xlsx::styles::guide_fonts(&s, &theme_colors);
        // **ブックの標準の書体。** 列幅をミリに直すのに要ります(2026-08-31)
        default_font = crate::xlsx::styles::default_font(&s);
        dxfs = parse_dxfs(&s);
        // 名前付きセルスタイル(「見出し 1」など)。マークダウンの見出しの
        // 書式はここから引く — 型紙に定義しておけば全ブックに効く
        named_styles = crate::xlsx::styles::parse_named(&s, &theme_colors);
    }

    let (shared, rubies, shared_run_list) = {
        let mut s = String::new();
        match zip.by_name(&book_part("sharedStrings", "xl/sharedStrings.xml")) {
            Ok(mut f) => {
                let _ = f.read_to_string(&mut s);
                let (a, b) = parse_shared(&s);
                let r = shared_runs(&s);
                (a, b, r)
            }
            Err(_) => (Vec::new(), Vec::new(), Vec::new()),
        }
    };
    // シート名(workbook.xml の並び順)と、名前の定義
    let mut names = Vec::new();
    let mut hiddens: Vec<bool> = Vec::new();
    let mut very_hiddens: Vec<bool> = Vec::new();
    let mut sheet_ids: Vec<Option<u32>> = Vec::new();
    // 各 `<sheet>` の r:id。本体の部品はこれを rels で解いて突き止める
    let mut rids: Vec<Option<String>> = Vec::new();
    // (名前, 中身) — 中身は 'Sheet1'!$A$1:$B$2 の形
    // (名前, 中身, シート限定ならその番号)
    let mut defined: Vec<(String, String, Option<usize>)> = Vec::new();
    // 理解できなかった definedName の原文(hidden 属性つき等)。捨てない
    let mut defined_raw: Vec<String> = Vec::new();
    let mut calc_manual = false;
    let mut date1904 = false;
    let mut calc_iter: Option<(u32, f64)> = None;
    let mut full_calc_on_load = false;
    let mut r1c1 = false;
    let mut read_only_rec = false;
    let mut lock_structure = false;
    let mut lock_key: Option<book::ProtectKey> = None;
    if let Ok(mut f) = zip.by_name("xl/workbook.xml") {
        let mut s = String::new();
        let _ = f.read_to_string(&mut s);
        // The reader's byte positions do not count a BOM, and `s[at..last]` below takes the
        // original text of a name by them: cut the BOM off first or every slice is 3 bytes early
        if s.starts_with('\u{feff}') {
            s.remove(0);
        }
        let mut r = Reader::from_str(&s);
        let mut buf = Vec::new();
        let mut in_defined: Option<(String, bool, usize, Option<usize>)> = None; // (name, 属性が単純か, 原文の頭)
        let mut text = String::new();
        let mut last = r.buffer_position() as usize;
        loop {
            let ev = r.read_event_into(&mut buf);
            let start_pos = last;
            last = r.buffer_position() as usize;
            match ev {
                Ok(Event::Eof) | Err(_) => break,
                Ok(Event::Start(e)) | Ok(Event::Empty(e))
                    if local(e.name().as_ref()) == b"sheet" =>
                {
                    names.push(attr_un(&e, "name").unwrap_or_else(|| "Sheet".into()));
                    sheet_ids.push(attr(&e, "sheetId").and_then(|v| v.trim().parse::<u32>().ok()));
                    hiddens.push(matches!(
                        attr(&e, "state").as_deref(),
                        Some("hidden") | Some("veryHidden")
                    ));
                    very_hiddens.push(attr(&e, "state").as_deref() == Some("veryHidden"));
                    // `r:id`(local は "id"。同居する sheetId とは別物)
                    rids.push(attr(&e, "id"));
                }
                // 計算方法(calcPr)。manual を落とすと開き直しで勝手に自動へ戻る
                // 1904年の日付系(古い Mac の Excel)。保存は原文持ち越しで
                // 守られるが、表示は 1900 系のまま=4年ずれる。黙らない
                // 読み取り専用のお願い(鍵ではない)
                Ok(Event::Start(e)) | Ok(Event::Empty(e))
                    if local(e.name().as_ref()) == b"workbookProtection" =>
                {
                    read_only_rec = matches!(
                        attr(&e, "readOnlyRecommended").as_deref(),
                        Some("1") | Some("true")
                    );
                    // ブックの構造の保護(2026-08-30)
                    lock_structure = matches!(
                        attr(&e, "lockStructure").as_deref(),
                        Some("1") | Some("true")
                    );
                    // The password hash is kept as written (18.2.29)
                    let k: Vec<(String, String)> = [
                        ("algorithmName", "workbookAlgorithmName"), ("hashValue", "workbookHashValue"),
                        ("saltValue", "workbookSaltValue"), ("spinCount", "workbookSpinCount"),
                        ("password", "workbookPassword"),
                    ].iter().filter_map(|(n, f)| attr(&e, f).map(|v| (n.to_string(), v))).collect();
                    lock_key = (!k.is_empty()).then_some(book::ProtectKey { xlsx: k, ods: None });
                }
                Ok(Event::Start(e)) | Ok(Event::Empty(e))
                    if local(e.name().as_ref()) == b"workbookPr" =>
                {
                    if matches!(attr(&e, "date1904").as_deref(), Some("1") | Some("true")) {
                        date1904 = true;
                        rep.note("1904年の日付系(日付の計算と表示は 1904-01-01 起点で扱います。保存でも保たれます)");
                    }
                }
                Ok(Event::Start(e)) | Ok(Event::Empty(e))
                    if local(e.name().as_ref()) == b"calcPr" =>
                {
                    calc_manual = attr(&e, "calcMode").as_deref() == Some("manual");
                    full_calc_on_load = matches!(attr(&e, "fullCalcOnLoad").as_deref(), Some("1") | Some("true"));
                    r1c1 = attr(&e, "refMode").as_deref() == Some("R1C1");
                    if attr(&e, "iterate").as_deref() == Some("1") {
                        let n = attr(&e, "iterateCount")
                            .and_then(|v| v.parse().ok())
                            .unwrap_or(100);
                        let d = attr(&e, "iterateDelta")
                            .and_then(|v| v.parse().ok())
                            .unwrap_or(0.001);
                        calc_iter = Some((n, d));
                    }
                }
                Ok(Event::Start(e)) if local(e.name().as_ref()) == b"definedName" => {
                    // **localSheetId は理解する。** Excel の「このシートだけ」の
                    // 名前で、素通しにしていたので式から使えなかった。
                    // 単純かどうかは属性の**意味**で決める(defined_name_plain)。
                    // 数で数えると、既定値まで書く書き手(LibreOffice)の名前が
                    // 丸ごと使えなくなる
                    let sid = attr(&e, "localSheetId").and_then(|v| v.parse::<usize>().ok());
                    let nm = attr(&e, "name").unwrap_or_default();
                    // **`_xlnm.` で始まる名前(印刷範囲・タイトル行)はここで
                    // 拾わない。** 別の道でモデルへ入れているので、こちらでも
                    // 拾うと二重になって印刷の設定が壊れる(踏んで直した)
                    let simple = defined_name_plain(&e) && !nm.starts_with("_xlnm.");
                    in_defined = Some((nm, simple, start_pos, sid));
                    text.clear();
                }
                Ok(Event::Text(t)) if in_defined.is_some() => {
                    text.push_str(&t.unescape().unwrap_or_default());
                }
                Ok(Event::End(e)) if local(e.name().as_ref()) == b"definedName" => {
                    if let Some((nm, simple, at, sid)) = in_defined.take() {
                        if simple {
                            defined.push((nm, std::mem::take(&mut text), sid));
                        } else {
                            defined_raw.push(s[at..last].to_string());
                        }
                    }
                }
                _ => {}
            }
            buf.clear();
        }
    }
    // zip にある部品の全部(rels の的が実在するかを確かめるのに使う)
    let entries: Vec<String> = (0..zip.len())
        .filter_map(|i| zip.by_index(i).ok().map(|f| f.name().to_string()))
        .collect();
    // 控え(r:id が無いか rels に項の無いとき)。**数として**並べ替える —
    // 文字列だと sheet10.xml が sheet2.xml より前に来て、シートが 10 枚以上
    // ある帳面は中身が丸ごと入れ替わる
    let mut parts: Vec<String> = entries
        .iter()
        .filter(|n| n.starts_with("xl/worksheets/sheet") && n.ends_with(".xml"))
        .cloned()
        .collect();
    parts.sort_by(|a, b| sheet_part_no(a).cmp(&sheet_part_no(b)).then_with(|| a.cmp(b)));
    // ブックの rels(rId → 部品)。**シートの割り当てはこれが正**
    let book_rels: Vec<(String, String)> = {
        let mut s = String::new();
        if let Ok(mut f) = zip.by_name("xl/_rels/workbook.xml.rels") {
            let _ = f.read_to_string(&mut s);
        }
        parse_rels(&s)
            .into_iter()
            .filter(|(id, _, _, ext)| !id.is_empty() && !ext)
            .map(|(id, _, target, _)| (id, resolve_book_target(&target)))
            .collect()
    };
    // シートの並びは `<sheet>` の順。workbook.xml が読めなかったときだけ部品順
    let paths: Vec<String> = if names.is_empty() {
        parts.clone()
    } else {
        sheet_parts(&rids, &book_rels, &entries, &parts)
    };

    let mut book = Book {
        sheets: Vec::new(),
        macro_parts,
        names_raw: defined_raw,
        theme: theme_colors.clone(),
        default_font,
        named_styles,
        calc_manual,
        date1904,
        calc_iter,
        full_calc_on_load,
        r1c1,
        read_only_rec,
        lock_structure,
        lock_key,
        ..Default::default()
    };
    // ブックの情報(docProps/core.xml)。読んで見せる。保存は原文持ち越し
    // なので、開いたファイルの情報は保存で消えない
    if let Ok(mut f) = zip.by_name("docProps/core.xml") {
        let mut s = String::new();
        let _ = f.read_to_string(&mut s);
        let unesc = |t: &str| {
            t.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&")
        };
        let grab = |tag: &str| -> String {
            let open = format!("<{tag}");
            let close = format!("</{tag}>");
            s.find(&open)
                .and_then(|i| {
                    let rest = &s[i..];
                    let a = rest.find('>')? + 1;
                    // <tag/> の自己完結は空欄
                    if rest.as_bytes().get(a - 2) == Some(&b'/') {
                        return None;
                    }
                    let b = rest.find(&close)?;
                    (b >= a).then(|| unesc(&rest[a..b]))
                })
                .unwrap_or_default()
        };
        book.props = book::BookProps {
            // **`;` 区切りで複数の著者**(Excel の慣習)。区切りが無ければ1人。
            // 空欄は0人 — 「空の名前が1人いる」ことにしない
            creators: split_creators(&grab("dc:creator")),
            title: grab("dc:title"),
            subject: grab("dc:subject"),
            keywords: grab("cp:keywords"),
            description: grab("dc:description"),
            custom: Vec::new(),
        };
    }
    // カスタムプロパティ(docProps/custom.xml)。core.xml とは**別の部品**
    if let Ok(mut f) = zip.by_name("docProps/custom.xml") {
        let mut s = String::new();
        let _ = f.read_to_string(&mut s);
        book.props.custom = parse_custom_props(&s);
    }
    // コメントを書いた人の表示名(xl/persons/*.xml)。**ブックに1つ**なので
    // シートを回る前に一度だけ読む。threadedComment@personId がここを指す
    let persons: std::collections::BTreeMap<String, String> = {
        let mut m = std::collections::BTreeMap::new();
        let names: Vec<String> = (0..zip.len())
            .filter_map(|i| zip.by_index(i).ok().map(|f| f.name().to_string()))
            .filter(|n| n.starts_with("xl/persons/") && n.ends_with(".xml"))
            .collect();
        for n in names {
            let mut s = String::new();
            if let Ok(mut f) = zip.by_name(&n) {
                let _ = f.read_to_string(&mut s);
            }
            let mut r = Reader::from_str(&s);
            let mut buf = Vec::new();
            loop {
                match r.read_event_into(&mut buf) {
                    Ok(Event::Eof) | Err(_) => break,
                    Ok(Event::Start(e)) | Ok(Event::Empty(e))
                        if local(e.name().as_ref()) == b"person" =>
                    {
                        if let (Some(id), Some(name)) =
                            (attr_un(&e, "id"), attr_un(&e, "displayName"))
                        {
                            m.insert(id, name);
                        }
                    }
                    _ => {}
                }
                buf.clear();
            }
        }
        m
    };
    for (i, path) in paths.iter().enumerate() {
        let mut s = String::new();
        if let Ok(mut f) = zip.by_name(path) { let _ = f.read_to_string(&mut s); }
        let name = names.get(i).cloned().unwrap_or_else(|| format!("Sheet{}", i + 1));
        let mut sh = parse_sheet(&s, &shared, &rubies, &shared_run_list, &styles, &name, &mut rep);
        // The sheet without its cells: the elements below are outside `sheetData`, and the
        // cells (nearly all of a large sheet) need not be scanned for them again
        let rest: std::borrow::Cow<str> = match (s.find("<sheetData"), s.rfind("</sheetData>")) {
            (Some(a), Some(z)) if a < z => {
                let z = z + "</sheetData>".len();
                std::borrow::Cow::Owned(format!("{}{}", &s[..a], &s[z..]))
            }
            _ => std::borrow::Cow::Borrowed(s.as_str()),
        };
        sh.hidden = hiddens.get(i).copied().unwrap_or(false);
        sh.very_hidden = very_hiddens.get(i).copied().unwrap_or(false);
        sh.chartsheet = path.starts_with("xl/chartsheets/");
        resolve_theme_colours(&mut sh, &theme_colors);
        for look in sh.phonetic_look.values_mut() {
            look.font = look.font_id.and_then(|i| guide_fonts.get(i as usize).cloned().flatten());
        }
        // `phoneticPr` is kept as written (it follows `sheetData` in the schema; the one
        // in a `sheetFormatPr`-less sheet is the first in the body)
        if let Some(a) = s.find("<phoneticPr") {
            let z = element_end(&s, a, "phoneticPr");
            sh.phonetic_pr = Some(strip_rev_attrs(&s[a..z]));
        }
        // The extensions of the sheet that nothing here reads (sparklines, slicers). The
        // conditional formats and the data validations of the extension are read above
        if s.trim_end().ends_with("</extLst></worksheet>") {
            if let Some(a) = s.rfind("<extLst>") {
                let mut rest = &s[a + "<extLst>".len()..];
                while let Some(i) = rest.find("<ext ") {
                    let z = element_end(rest, i, "ext");
                    let el = &rest[i..z];
                    if !["{78C0D931-6437-407d-A8EE-F0AAD7539E65}", "{CCE6A557-97BC-4b89-ADB6-D9C93CAAB3DF}"]
                        .iter()
                        .any(|u| el.contains(u))
                    {
                        sh.ext_raw.push(strip_rev_attrs(el));
                    }
                    rest = &rest[z..];
                }
            }
        }
        // `sheetPr` (what the model does not hold), the data consolidation and the
        // selection of the sheet view
        if let Some(a) = s.find("<sheetPr") {
            let end = element_end(&s, a, "sheetPr");
            let el = &s[a..end];
            sh.sheet_pr = tag_attrs(el.split('>').next().unwrap_or("").trim_end_matches('/'))
                .into_iter().filter(|(k, _)| k != "xmlns").collect();
            for (tag, out) in [("<outlinePr", &mut sh.outline_pr), ("<pageSetUpPr", &mut sh.page_setup_pr)] {
                if let Some(i) = el.find(tag) {
                    let t = &el[i..];
                    let t = &t[..t.find('>').unwrap_or(t.len())];
                    *out = tag_attrs(t.trim_end_matches('/'));
                }
            }
            sh.page_setup_pr.retain(|(k, _)| k != "fitToPage");
        }
        if let Some(a) = rest.find("<dataConsolidate") {
            let z = element_end(&rest, a, "dataConsolidate");
            sh.data_consolidate = Some(strip_rev_attrs(&rest[a..z]));
        }
        if let Some(a) = s.find("<sheetView ") {
            let z = element_end(&s, a, "sheetView");
            let el = &s[a..z];
            if let Some(gt) = el.find('>') {
                if !el[..gt].ends_with('/') {
                    let mut kept: Vec<String> = Vec::new();
                    let inner = &el[gt + 1..];
                    for tag in ["pane", "selection"] {
                        let open = format!("<{tag}");
                        let mut from = 0;
                        while let Some(i) = inner[from..].find(&open) {
                            let i = from + i;
                            let e = element_end(inner, i, tag);
                            let t = &inner[i..e];
                            // A frozen pane is rebuilt from the model
                            if !(tag == "pane" && (t.contains(r#"state="frozen""#) || t.contains(r#"state="frozenSplit""#))) {
                                kept.push(strip_rev_attrs(t));
                            }
                            from = e;
                        }
                    }
                    sh.view_children = (sh.freeze, kept);
                }
            }
        }
        // The `ignoredErrors` element is kept as written
        if let Some(a) = rest.find("<ignoredErrors") {
            if let Some(z) = rest[a..].find("</ignoredErrors>") {
                sh.ignored_errors = Some(strip_rev_attrs(&rest[a..a + z + "</ignoredErrors>".len()]));
            }
        }
        // The sheet's AutoFilter: its criteria and the last sort. The rows it hides move from
        // `row_hidden` to `filter_hidden`, which the screen works out again from the criteria
        if rest.contains("<autoFilter") {
            let f = parse_auto_filter(&rest, &dxfs, &|c| visible_filter_values(&sh, c, None), &mut rep);
            if let Some(f) = f {
                take_filter_rows(&mut sh, &f);
                sh.filter = Some(f);
            }
        }
        // シートの中に直に書かれた飾り(openpyxl の置き方)も別表へ。
        // 番地の手がかりが無いので、飾りを外した字で引き当てる
        let inline = inline_runs(&s);
        // From here on the readers look at what is outside the cells
        let s = rest.into_owned();
        if !inline.is_empty() {
            let atari: Vec<(Pos, Vec<book::RichRun>)> = sh
                .cells
                .iter()
                .filter_map(|(p, c)| match &c.value {
                    Value::Text(t) => inline.get(t).map(|rs| (*p, rs.clone())),
                    _ => None,
                })
                .collect();
            for (p, rs) in atari {
                sh.rich_runs.insert(p, rs);
            }
        }
        // このシートの rels(ハイパーリンクの先・コメントの部品への道)
        let rels_path = {
            let base = path.rsplit_once('/').map(|(_, b)| b).unwrap_or(path);
            // Beside the part: a chart sheet may have the file name of a worksheet
            let dir = path.rsplit_once('/').map_or("xl/worksheets", |(d, _)| d);
            format!("{dir}/_rels/{base}.rels")
        };
        let mut rels = Vec::new();
        if let Ok(mut f) = zip.by_name(&rels_path) {
            let mut rs = String::new();
            let _ = f.read_to_string(&mut rs);
            rels = parse_rels(&rs);
        }

            // cfRule の頭を読む(種類ごと。第1版 2026-08-07 で拡張)。
            // 読めない種類は今までどおり報告して落とす
            fn parse_cf_start(
                e: &quick_xml::events::BytesStart,
                rule: &mut Option<(String, Option<usize>)>,
                formula: &mut String,
                rep: &mut Report,
            ) {
                let ty = attr(e, "type").unwrap_or_default();
                let dxf: Option<usize> = attr(e, "dxfId").and_then(|v| v.parse().ok());
                *rule = match ty.as_str() {
                    "cellIs" => Some((attr(e, "operator").unwrap_or_default(), dxf)),
                    "containsText" => {
                        Some((format!("text:{}", attr(e, "text").unwrap_or_default()), dxf))
                    }
                    "duplicateValues" => Some(("dup".into(), dxf)),
                    "uniqueValues" => Some(("uniq".into(), dxf)),
                    "top10" => {
                        let n = attr(e, "rank")
                            .and_then(|v| v.parse::<u32>().ok())
                            .unwrap_or(10);
                        let bottom = attr(e, "bottom").as_deref() == Some("1");
                        let head = if attr(e, "percent").as_deref() == Some("1") { "toppct" } else { "top" };
                        Some((format!("{head}:{n}:{}", bottom as u8), dxf))
                    }
                    "aboveAverage" => {
                        let below = attr(e, "aboveAverage").as_deref() == Some("0");
                        let equal = attr(e, "equalAverage").as_deref() == Some("1");
                        let std: u32 = attr(e, "stdDev").and_then(|v| v.parse().ok()).unwrap_or(0);
                        if equal || std > 0 {
                            Some((format!("avgex:{}:{}:{}", below as u8, equal as u8, std.min(3)), dxf))
                        } else {
                            Some((format!("avg:{}", below as u8), dxf))
                        }
                    }
                    "beginsWith" => Some((format!("more:begins:{}", attr_un(e, "text").unwrap_or_default()), dxf)),
                    "endsWith" => Some((format!("more:ends:{}", attr_un(e, "text").unwrap_or_default()), dxf)),
                    "notContainsText" => Some((format!("more:notcontains:{}", attr_un(e, "text").unwrap_or_default()), dxf)),
                    "containsBlanks" => Some(("more:blanks:1".into(), dxf)),
                    "notContainsBlanks" => Some(("more:blanks:0".into(), dxf)),
                    "containsErrors" => Some(("more:errors:1".into(), dxf)),
                    "notContainsErrors" => Some(("more:errors:0".into(), dxf)),
                    "timePeriod" => attr(e, "timePeriod")
                        .and_then(|v| book::CondPeriod::from_xlsx(&v))
                        .map(|p| (format!("more:period:{}", p.as_xlsx()), dxf)),
                    "dataBar" => Some(("bar".into(), dxf)),
                    "colorScale" => Some(("scale".into(), dxf)),
                    "iconSet" => Some(("icons".into(), dxf)),
                    // 数式で指定。中身は <formula> の子にある(finish_cf で取る)
                    "expression" => Some(("expr".into(), dxf)),
                    _ => None,
                };
                let _ = rep;
                formula.clear();
            }

            // The points (`cfvo`) of a bar or a scale, kept when they are not the defaults
            fn graded(k: book::CondKind, cf_vos: &[(String, String, bool)]) -> book::CondKind {
                let vos: Option<Vec<book::CondVo>> = cf_vos
                    .iter()
                    .map(|(t, v, gte)| {
                        let kind = book::CondVoKind::from_xlsx(t)?;
                        let val = if matches!(kind, book::CondVoKind::Min | book::CondVoKind::Max) { String::new() } else { v.clone() };
                        Some(book::CondVo { kind, val, gte: *gte })
                    })
                    .collect();
                match vos {
                    Some(v) => k.with_vos(v),
                    None => k,
                }
            }

            // 1本の cfRule を確定して sh に積む(<cfRule …/> の自己閉じは
            // End が来ない — Empty のその場でもここを通す)
            #[allow(clippy::too_many_arguments)]
            fn finish_cf(
                sh: &mut Sheet,
                sqref: &[(Pos, Pos)],
                taken: Option<(String, Option<usize>)>,
                formula: &str,
                dxfs: &[book::CondLook],
                cf_colors: &[String],
                icon_name: Option<&str>,
                cf_vos: &[(String, String, bool)],
                raw: Option<(&str, &str)>,
            ) {
                // A rule that cannot be held is kept as the file wrote it (`raw`: the `sqref`
                // text and the `cfRule` element), unless it is a rule of the extension
                let keep_raw = |sh: &mut Sheet| {
                    if let (Some((sq, rule)), false) = (raw, sqref.is_empty()) {
                        sh.cond_raw.push(strip_rev_attrs(&format!("<conditionalFormatting sqref=\"{sq}\">{rule}</conditionalFormatting>")));
                    }
                };
                if taken.is_none() {
                    keep_raw(sh);
                }
                if let (false, Some((tag, dxf))) = (sqref.is_empty(), taken) {
                    use book::CondKind;
                    // formula は 1〜2 本(between は改行区切りで貯まる)
                    let nums: Vec<f64> = formula
                        .split('\u{1f}')
                        .filter_map(|t| t.trim().parse::<f64>().ok())
                        .collect();
                    let kind: Option<CondKind> = if let Some(t) = tag.strip_prefix("text:") {
                        Some(CondKind::Text(t.to_string()))
                    } else if tag == "dup" {
                        Some(CondKind::Dup(false))
                    } else if tag == "uniq" {
                        Some(CondKind::Dup(true))
                    } else if let Some(rest) = tag.strip_prefix("top:") {
                        let mut it = rest.split(':');
                        let n = it.next().and_then(|v| v.parse().ok()).unwrap_or(10);
                        let bottom = it.next() == Some("1");
                        Some(CondKind::Top(n, bottom))
                    } else if let Some(rest) = tag.strip_prefix("toppct:") {
                        let mut it = rest.split(':');
                        let n = it.next().and_then(|v| v.parse().ok()).unwrap_or(10);
                        Some(CondKind::More(book::CondMore::TopPercent(n, it.next() == Some("1"))))
                    } else if let Some(rest) = tag.strip_prefix("avgex:") {
                        let w: Vec<&str> = rest.split(':').collect();
                        Some(CondKind::More(book::CondMore::AvgEx {
                            below: w.first() == Some(&"1"),
                            equal: w.get(1) == Some(&"1"),
                            std: w.get(2).and_then(|v| v.parse().ok()).unwrap_or(0),
                        }))
                    } else if let Some(rest) = tag.strip_prefix("more:") {
                        use book::CondMore as M;
                        let (k, arg) = rest.split_once(':').unwrap_or((rest, ""));
                        match k {
                            "begins" => Some(CondKind::More(M::Begins(arg.to_string()))),
                            "ends" => Some(CondKind::More(M::Ends(arg.to_string()))),
                            "notcontains" => Some(CondKind::More(M::NotContains(arg.to_string()))),
                            "blanks" => Some(CondKind::More(M::Blanks(arg == "1"))),
                            "errors" => Some(CondKind::More(M::Errors(arg == "1"))),
                            _ => book::CondPeriod::from_xlsx(arg).map(|p| CondKind::More(M::Period(p))),
                        }
                    } else if let Some(rest) = tag.strip_prefix("avg:") {
                        Some(CondKind::Avg(rest == "1"))
                    } else if tag == "bar" {
                        let k = CondKind::Bar(
                            cf_colors.first().cloned().unwrap_or_else(|| "638EC6".into()),
                        );
                        Some(graded(k, cf_vos))
                    } else if tag == "scale" {
                        match cf_colors {
                            [lo, hi] => Some(graded(CondKind::Scale(lo.clone(), None, hi.clone()), cf_vos)),
                            [lo, m, hi] => Some(graded(
                                CondKind::Scale(lo.clone(), Some(m.clone()), hi.clone()),
                                cf_vos,
                            )),
                            _ => None,
                        }
                    } else if tag == "icons" {
                        // The points of the file are kept, so that a save does not change them
                        Some(graded(CondKind::Icons(icon_name.unwrap_or("3TrafficLights1").to_string()), cf_vos))
                    } else if tag == "expr" {
                        // 数式で指定。<formula> は1本(2本目以降は Excel も見ない)。
                        // 式は範囲の左上を錨にした原文のまま貯める
                        match formula.split('\u{1f}').next().map(str::trim) {
                            Some(f) if !f.is_empty() => Some(CondKind::Formula(f.to_string())),
                            _ => None,
                        }
                    } else {
                        match (book::CondOp::from_xlsx(&tag), nums.as_slice()) {
                            (Some(op), [v, ..]) => Some(CondKind::Cmp(op, *v)),
                            (None, [lo, hi]) if tag == "between" => {
                                Some(CondKind::Between(*lo, *hi, false))
                            }
                            (None, [lo, hi]) if tag == "notBetween" => {
                                Some(CondKind::Between(*lo, *hi, true))
                            }
                            // The operand is no plain number: a text or a reference
                            (Some(op), []) => formula
                                .split('\u{1f}')
                                .next()
                                .map(str::trim)
                                .filter(|f| !f.is_empty())
                                .map(|f| CondKind::Cell(op, f.to_string())),
                            _ => None,
                        }
                    };
                    match kind {
                        Some(kind) => {
                            let mut look = dxf
                                .and_then(|i| dxfs.get(i).cloned())
                                .unwrap_or_default();
                            look.src_dxf = dxf.filter(|&i| i < dxfs.len());
                            // One rule for each range of the `sqref`
                            for &range in sqref {
                                sh.cond.push(book::CondRule { range, kind: kind.clone(), look: look.clone() });
                            }
                        }
                        None => keep_raw(sh),
                    }
                }
                        
            }
        // 条件付き書式。cellIs(値との比較)だけ理解し、他は報告
        {
            let mut r = Reader::from_str(&s);
            let mut buf = Vec::new();
            let mut sqref: Vec<(Pos, Pos)> = Vec::new();
            // The `sqref` text, the start of the `cfRule` element being read and the
            // `x14:conditionalFormatting` being read (to keep what the model does not hold)
            let mut sq_raw = String::new();
            let mut rule_at: usize = 0;
            let mut x14_cf_at: Option<usize> = None;
            // The rule ids of that element, and whether all its rules went into the model
            let mut x14_cf_ids: Vec<String> = Vec::new();
            let mut x14_cf_used = true;
            let mut rule: Option<(String, Option<usize>)> = None; // (operator, dxfId)
            let mut in_formula = false;
            let mut formula = String::new();
            // バー/スケール/アイコンの中身(cfRule の子から拾う)
            let mut cf_colors: Vec<String> = Vec::new();
            let mut icon_name: Option<String> = None;
            let mut cf_vos: Vec<(String, String, bool)> = Vec::new();
            // The options of a bar or an icon set (showValue, reverse, the lengths of a bar) and
            // the Excel 2010 extension: a rule names its `x14:cfRule` by a GUID, and the extension
            // comes later in the sheet (ECMA-376 18.3.1.28, 18.3.1.49; MS-XLSX x14 data bar)
            let mut cf_opts = book::CondOpts::default();
            let mut cf_x14id = String::new();
            let mut in_x14id = false;
            let mut x14_ids: std::collections::HashMap<String, (usize, usize)> = Default::default();
            // (id, type) of the `x14:cfRule` being read, and what its children say
            let mut x14_rule: Option<(String, String)> = None;
            let mut x14_bar = book::BarExt::default();
            let mut x14_lens: (Option<u32>, Option<u32>) = (None, None);
            let is_x14 = |e: &quick_xml::events::BytesStart| e.name().as_ref().starts_with(b"x14:");
            let flag = |e: &quick_xml::events::BytesStart, k: &str, default: bool| -> bool {
                match attr(e, k).as_deref() {
                    Some("1") | Some("true") => true,
                    Some("0") | Some("false") => false,
                    _ => default,
                }
            };
            let rgb_of = |e: &quick_xml::events::BytesStart| -> Option<String> {
                let v = attr(e, "rgb")?;
                Some(if v.len() == 8 { v[2..].to_string() } else { v })
            };
            loop {
                let at = r.buffer_position() as usize;
                match r.read_event_into(&mut buf) {
                    Ok(Event::Eof) | Err(_) => break,
                    Ok(Event::Start(e)) | Ok(Event::Empty(e))
                        if e.name().as_ref() == b"x14:conditionalFormatting" =>
                    {
                        x14_cf_at = Some(at);
                        x14_cf_ids.clear();
                        x14_cf_used = true;
                        sqref.clear();
                    }
                    Ok(Event::Start(e)) | Ok(Event::Empty(e))
                        if local(e.name().as_ref()) == b"conditionalFormatting" =>
                    {
                        sq_raw = attr(&e, "sqref").unwrap_or_default();
                        // Every range of the `sqref` (ECMA-376 18.3.1.18: a list of ranges)
                        sqref = sq_raw
                            .split_whitespace()
                            .filter_map(|v| match v.split_once(':') {
                                Some((a, b)) => Some((Pos::parse(a)?, Pos::parse(b)?)),
                                None => {
                                    let p = Pos::parse(v)?;
                                    Some((p, p))
                                }
                            })
                            .collect();
                    }
                    Ok(Event::Empty(e)) if local(e.name().as_ref()) == b"cfRule" => {
                        parse_cf_start(&e, &mut rule, &mut formula, &mut rep);
                        cf_colors.clear();
                        cf_vos.clear();
                        icon_name = None;
                        cf_opts = book::CondOpts::default();
                        cf_opts.stop = flag(&e, "stopIfTrue", false);
                        cf_x14id.clear();
                        // 自己閉じは End が来ない — その場で確定
                        let before = sh.cond.len();
                        let text = &s[at..r.buffer_position() as usize];
                        finish_cf(&mut sh, &sqref, rule.take(), &formula, &dxfs,
                            &cf_colors, icon_name.as_deref(), &cf_vos, Some((&sq_raw, text)));
                        for rl in &mut sh.cond[before..] {
                            rl.look.opts = cf_opts.clone();
                        }
                    }
                    Ok(Event::Start(e)) if local(e.name().as_ref()) == b"cfRule" => {
                        parse_cf_start(&e, &mut rule, &mut formula, &mut rep);
                        rule_at = at;
                        cf_colors.clear();
                        cf_vos.clear();
                        icon_name = None;
                        cf_opts = book::CondOpts::default();
                        cf_opts.stop = flag(&e, "stopIfTrue", false);
                        cf_x14id.clear();
                        if is_x14(&e) {
                            x14_rule = Some((attr(&e, "id").unwrap_or_default(), attr(&e, "type").unwrap_or_default()));
                            x14_bar = book::BarExt::default();
                            x14_lens = (None, None);
                        }
                    }
                    // The GUID that links a rule to its extension
                    Ok(Event::Start(e)) if rule.is_some() && e.name().as_ref() == b"x14:id" => {
                        in_x14id = true;
                        cf_x14id.clear();
                    }
                    Ok(Event::Text(t)) if in_x14id => {
                        cf_x14id.push_str(t.unescape().unwrap_or_default().trim());
                    }
                    // The options of a bar and of an icon set
                    Ok(Event::Start(e)) | Ok(Event::Empty(e))
                        if rule.is_some() && !is_x14(&e) && local(e.name().as_ref()) == b"dataBar" =>
                    {
                        cf_opts.min_len = attr(&e, "minLength").and_then(|v| v.parse().ok());
                        cf_opts.max_len = attr(&e, "maxLength").and_then(|v| v.parse().ok());
                        cf_opts.hide_value = !flag(&e, "showValue", true);
                    }
                    Ok(Event::Start(e)) | Ok(Event::Empty(e))
                        if x14_rule.is_some() && e.name().as_ref() == b"x14:dataBar" =>
                    {
                        x14_lens = (
                            Some(attr(&e, "minLength").and_then(|v| v.parse().ok()).unwrap_or(0)),
                            Some(attr(&e, "maxLength").and_then(|v| v.parse().ok()).unwrap_or(100)),
                        );
                        x14_bar.solid = !flag(&e, "gradient", true);
                        x14_bar.border = flag(&e, "border", false);
                        x14_bar.neg_same_fill = flag(&e, "negativeBarColorSameAsPositive", false);
                        x14_bar.neg_border_own = !flag(&e, "negativeBarBorderColorSameAsPositive", true);
                        x14_bar.axis = attr(&e, "axisPosition").filter(|v| v == "middle" || v == "none");
                        x14_bar.direction = attr(&e, "direction").filter(|v| v == "leftToRight" || v == "rightToLeft");
                    }
                    Ok(Event::Start(e)) | Ok(Event::Empty(e)) if x14_rule.is_some() && is_x14(&e) => {
                        match e.name().as_ref() {
                            b"x14:borderColor" => x14_bar.border_color = rgb_of(&e),
                            b"x14:negativeFillColor" => x14_bar.neg_fill = rgb_of(&e),
                            b"x14:negativeBorderColor" => x14_bar.neg_border_color = rgb_of(&e),
                            b"x14:axisColor" => x14_bar.axis_color = rgb_of(&e),
                            // Icons of one's own choice for an icon set: not kept
                            _ => {}
                        }
                    }
                    Ok(Event::Start(e)) | Ok(Event::Empty(e))
                        if rule.is_some() && local(e.name().as_ref()) == b"cfvo" =>
                    {
                        cf_vos.push((attr(&e, "type").unwrap_or_default(), attr(&e, "val").unwrap_or_default(), attr(&e, "gte").as_deref() != Some("0")));
                    }
                    // cfRule の子: <color rgb>(バー/スケール)と <iconSet iconSet=…>
                    Ok(Event::Start(e)) | Ok(Event::Empty(e))
                        if rule.is_some() && local(e.name().as_ref()) == b"color" =>
                    {
                        if let Some(rgb) = attr(&e, "rgb") {
                            // 頭の FF(不透明)は1回だけ剥がす — trim_start_matches は
                            // 繰り返し剥がすので FFFFEB84(黄)が EB84 に化ける
                            let c = if rgb.len() == 8 { rgb[2..].to_string() } else { rgb };
                            cf_colors.push(c);
                        } else if let Some(t) = attr(&e, "theme") {
                            // A theme colour is resolved when the theme is known (`resolve_theme_colours`)
                            cf_colors.push(format!("theme:{t}:{}", attr(&e, "tint").unwrap_or_default()));
                        }
                    }
                    Ok(Event::Start(e)) | Ok(Event::Empty(e))
                        if rule.is_some() && local(e.name().as_ref()) == b"iconSet" =>
                    {
                        icon_name = attr(&e, "iconSet").or(Some("3TrafficLights1".into()));
                        if !is_x14(&e) {
                            cf_opts.hide_value = !flag(&e, "showValue", true);
                            cf_opts.reverse = flag(&e, "reverse", false);
                            cf_opts.not_percent = !flag(&e, "percent", true);
                        }
                    }
                    Ok(Event::Start(e)) if local(e.name().as_ref()) == b"formula" => {
                        in_formula = true;
                    }
                    Ok(Event::Text(t)) if in_formula => {
                        formula.push_str(&t.unescape().unwrap_or_default());
                    }
                    Ok(Event::End(e)) => match local(e.name().as_ref()) {
                        b"formula" => {
                            in_formula = false;
                            formula.push('\u{1f}'); // 2本目との区切り(between)
                        }
                        b"id" if in_x14id => in_x14id = false,
                        b"cfRule" => {
                            let before = sh.cond.len();
                            let text = &s[rule_at..r.buffer_position() as usize];
                            let is_ext = x14_rule.is_some();
                            finish_cf(&mut sh, &sqref, rule.take(), &formula, &dxfs,
                                &cf_colors, icon_name.as_deref(), &cf_vos,
                                if is_ext { None } else { Some((&sq_raw, text)) });
                            if let Some((id, ty)) = x14_rule.take() {
                                x14_cf_ids.push(id.clone());
                                // The extension of a bar: its fields go to the rules it was named by
                                match x14_ids.get(&id).copied() {
                                    Some((a, z)) if ty == "dataBar" => {
                                        for rl in &mut sh.cond[a..z] {
                                            rl.look.opts.min_len = x14_lens.0;
                                            rl.look.opts.max_len = x14_lens.1;
                                            rl.look.opts.bar = Some(Box::new(x14_bar.clone()));
                                        }
                                    }
                                    // Any other extension (an icon set of one's own icons, a
                                    // rule of formulas) is kept as written, named by the rule
                                    Some((a, z)) => {
                                        for rl in &mut sh.cond[a..z] {
                                            rl.look.opts.x14_id = Some(id.clone());
                                        }
                                        x14_cf_used = false;
                                    }
                                    None => x14_cf_used = false,
                                }
                            } else {
                                for rl in &mut sh.cond[before..] {
                                    rl.look.opts = cf_opts.clone();
                                }
                                if !cf_x14id.is_empty() && sh.cond.len() > before {
                                    x14_ids.insert(cf_x14id.clone(), (before, sh.cond.len()));
                                }
                            }
                        }
                        b"conditionalFormatting" if x14_cf_at.is_some() => {
                            // The end of an `x14:conditionalFormatting` (it has no `sqref`
                            // attribute). What the model holds is written again from the model
                            let from = x14_cf_at.take().unwrap_or(0);
                            if !x14_cf_used {
                                let text = strip_rev_attrs(&s[from..r.buffer_position() as usize]);
                                // Named by a rule of the model, or on its own
                                let link = x14_cf_ids.iter().find(|i| {
                                    sh.cond.iter().any(|c| c.look.opts.x14_id.as_deref() == Some(i.as_str()))
                                });
                                sh.cond_x14_raw.push((link.cloned(), text));
                            }
                        }
                        b"conditionalFormatting" => sqref.clear(),
                        _ => {}
                    },
                    _ => {}
                }
                buf.clear();
            }
        }
        // Data validation. Every rule is kept whole: type, operator, both
        // formulas and the messages, also for types this does not check.
        // Rules in the x14 extension (extLst) have the same shape, but give
        // their range as an xm:sqref child instead of an attribute; Excel
        // writes them there when a formula points to another sheet, and
        // ONLYOFFICE writes every rule there
        {
            let mut r = Reader::from_str(&s);
            let mut buf = Vec::new();
            // The formulas are children, so the rule is gathered until its end
            let mut dv: Option<book::Validation> = None;
            let mut dv_sq = String::new();
            let mut dv_x: Vec<(String, String)> = Vec::new();
            let mut in_f: u8 = 0; // 1 = formula1, 2 = formula2, 3 = sqref
            let read_attrs = |e: &quick_xml::events::BytesStart| -> (book::Validation, String, Vec<(String, String)>) {
                let a = |k: &str| attr(e, k).unwrap_or_default();
                let input = {
                    let (t, b) = (a("promptTitle"), a("prompt"));
                    (!t.is_empty() || !b.is_empty()).then_some((t, b))
                };
                let error = {
                    let (t, b) = (a("errorTitle"), a("error"));
                    let style = attr(e, "errorStyle").unwrap_or_else(|| "stop".into());
                    (!t.is_empty() || !b.is_empty()).then_some((style, t, b))
                };
                (
                    book::Validation {
                        range: (Pos::new(0, 0), Pos::new(0, 0)),
                        formula: String::new(),
                        kind: a("type"),
                        op: a("operator"),
                        formula2: String::new(),
                        input_msg: input,
                        error_msg: error,
                        allow_blank: attr(e, "allowBlank").as_deref() != Some("0"),
                        hide_arrow: attr(e, "showDropDown").as_deref() == Some("1"),
                    },
                    a("sqref"),
                    ["imeMode", "showInputMessage", "showErrorMessage"]
                        .iter()
                        .filter_map(|k| attr(e, k).map(|v| (k.to_string(), v)))
                        .collect(),
                )
            };
            let push = |sh: &mut book::Sheet, v: book::Validation, sq: &str, extra: &[(String, String)]| {
                // sqref can hold several ranges, separated by spaces. The formulas are written
                // for the first cell of them all (LibreOffice: ScRangeList::GetTopLeftCorner)
                let ranges: Vec<(Pos, Pos)> = sq
                    .split_whitespace()
                    .filter_map(|part| match part.split_once(':') {
                        Some((a, b)) => Pos::parse(a).zip(Pos::parse(b)),
                        None => Pos::parse(part).map(|p| (p, p)),
                    })
                    .collect();
                let base = ranges.iter().map(|r| r.0).min_by_key(|p| (p.col, p.row)).unwrap_or_default();
                let v = book::Validation { range: (base, base), ..v };
                {
                    for range in ranges {
                        let v = v.at(range);
                        if !extra.is_empty() {
                            sh.dv_extra.insert(range, extra.to_vec());
                        }
                        sh.validations.push(v);
                    }
                }
            };
            loop {
                match r.read_event_into(&mut buf) {
                    Ok(Event::Eof) | Err(_) => break,
                    Ok(Event::Start(e)) if local(e.name().as_ref()) == b"dataValidations" => {
                        sh.dv_window = ["xWindow", "yWindow"]
                            .iter()
                            .filter_map(|k| attr(&e, k).map(|v| (k.to_string(), v)))
                            .collect();
                    }
                    Ok(Event::Start(e)) if local(e.name().as_ref()) == b"dataValidation" => {
                        let (v, sq, x) = read_attrs(&e);
                        dv = Some(v);
                        dv_sq = sq;
                        dv_x = x;
                    }
                    // An empty element is a rule without formulas (only
                    // messages, say); it is kept too
                    Ok(Event::Empty(e)) if local(e.name().as_ref()) == b"dataValidation" => {
                        let (v, sq, x) = read_attrs(&e);
                        push(&mut sh, v, &sq, &x);
                    }
                    Ok(Event::Start(e)) if local(e.name().as_ref()) == b"formula1" => in_f = 1,
                    Ok(Event::Start(e)) if local(e.name().as_ref()) == b"formula2" => in_f = 2,
                    Ok(Event::Start(e)) if dv.is_some() && local(e.name().as_ref()) == b"sqref" => in_f = 3,
                    Ok(Event::Text(t)) if in_f > 0 => {
                        let s = t.unescape().unwrap_or_default();
                        if let Some(v) = &mut dv {
                            match in_f {
                                1 => v.formula.push_str(&s),
                                2 => v.formula2.push_str(&s),
                                _ => dv_sq.push_str(&s),
                            }
                        }
                    }
                    Ok(Event::End(e)) => match local(e.name().as_ref()) {
                        b"formula1" | b"formula2" | b"sqref" => in_f = 0,
                        b"dataValidation" => {
                            if let Some(mut v) = dv.take() {
                                v.formula = v.formula.trim().to_string();
                                v.formula2 = v.formula2.trim().to_string();
                                push(&mut sh, v, &dv_sq, &dv_x);
                            }
                        }
                        _ => {}
                    },
                    _ => {}
                }
                buf.clear();
            }
        }
        // シナリオ(入力セルの組に名前を付けたもの)。名前・覚え書き・
        // 入力セルの位置と値をそのまま持つ
        {
            let mut r = Reader::from_str(&s);
            let mut buf = Vec::new();
            let mut cur: Option<book::Scenario> = None;
            loop {
                match r.read_event_into(&mut buf) {
                    Ok(Event::Eof) | Err(_) => break,
                    Ok(Event::Start(e)) if local(e.name().as_ref()) == b"scenario" => {
                        cur = Some(book::Scenario {
                            name: attr(&e, "name").unwrap_or_default(),
                            cells: Vec::new(),
                            comment: attr(&e, "comment").unwrap_or_default(),
                        });
                    }
                    Ok(Event::Start(e)) | Ok(Event::Empty(e))
                        if local(e.name().as_ref()) == b"inputCells" =>
                    {
                        if let (Some(sc), Some(p)) =
                            (cur.as_mut(), attr(&e, "r").and_then(|v| Pos::parse(&v)))
                        {
                            sc.cells.push((p, attr(&e, "val").unwrap_or_default()));
                        }
                    }
                    Ok(Event::End(e)) if local(e.name().as_ref()) == b"scenario" => {
                        if let Some(sc) = cur.take() {
                            if !sc.name.is_empty() {
                                sh.scenarios.push(sc);
                            }
                        }
                    }
                    _ => {}
                }
                buf.clear();
            }
        }
        // ハイパーリンク。r:id の付いた外部URLだけ理解し、文書内の場所は報告
        {
            let mut r = Reader::from_str(&s);
            let mut buf = Vec::new();
            loop {
                match r.read_event_into(&mut buf) {
                    Ok(Event::Eof) | Err(_) => break,
                    Ok(Event::Start(e)) | Ok(Event::Empty(e))
                        if local(e.name().as_ref()) == b"hyperlink" =>
                    {
                        // `ref` can be a range; the link is on each cell of it (up to 2000)
                        let cells: Vec<Pos> = match attr(&e, "ref") {
                            Some(v) => match v.split_once(':') {
                                Some((a, b)) => match (Pos::parse(a), Pos::parse(b)) {
                                    (Some(a), Some(b)) if (b.row.saturating_sub(a.row) + 1) as u64 * (b.col.saturating_sub(a.col) + 1) as u64 <= 2000 => (a.row..=b.row)
                                        .flat_map(|r| (a.col..=b.col).map(move |c| Pos::new(r, c)))
                                        .collect(),
                                    (Some(a), _) => vec![a],
                                    _ => Vec::new(),
                                },
                                None => Pos::parse(&v).into_iter().collect(),
                            },
                            None => Vec::new(),
                        };
                        let rid = attr(&e, "id");
                        let disp = attr_un(&e, "display").filter(|t| !t.is_empty());
                        let tip = attr_un(&e, "tooltip").filter(|t| !t.is_empty());
                        for p in &cells {
                            if let Some(t) = &disp {
                                sh.link_display.insert(*p, t.clone());
                            }
                            if let Some(t) = &tip {
                                sh.link_tips.insert(*p, t.clone());
                            }
                        }
                        let target = match (&rid, attr_un(&e, "location")) {
                            (Some(rid), _) => rels
                                .iter()
                                .find(|(id, ty, _, ext)| id == rid && ty.ends_with("/hyperlink") && *ext)
                                .map(|(_, _, t, _)| t.clone()),
                            // id が無く location だけ=帳面の中の場所。# 付きで持つ
                            (None, Some(l)) => Some(format!("#{l}")),
                            _ => None,
                        };
                        match (cells.is_empty(), target) {
                            (false, Some(t)) => {
                                for p in cells {
                                    sh.links.insert(p, t.clone());
                                }
                            }
                            _ => rep.note("ハイパーリンク(読めない形)"),
                        }
                    }
                    _ => {}
                }
                buf.clear();
            }
        }
        let mut comment_raw: Vec<(Pos, String)> = Vec::new();
        // コメント(commentsN.xml)。rels の type で結ばれている
        if let Some((_, _, target, _)) =
            rels.iter().find(|(_, ty, _, _)| ty.ends_with("/comments"))
        {
            if let Ok(mut f) = zip.by_name(&resolve_target(target)) {
                let mut cs = String::new();
                let _ = f.read_to_string(&mut cs);
                for (p, t) in parse_comments(&cs) {
                    sh.comments.insert(p, t);
                }
                comment_raw = parse_comment_texts(&cs);
            }
        }
        // **スレッドのコメントが本体。** 古い commentsN.xml はその写しなので、
        // 両方あるときはこちらで上書きする — 写しだけ読んでいると返信が
        // 見えず、直した内容も Excel 側へ届かない(2026-08-13 に実測)
        for (_, _, target, _) in
            rels.iter().filter(|(_, t, _, _)| t.ends_with("/threadedComment"))
        {
            if let Ok(mut f) = zip.by_name(&resolve_target(target)) {
                let mut ts = String::new();
                let _ = f.read_to_string(&mut ts);
                for (p, t) in parse_threaded_comments(&ts, &persons) {
                    sh.comments.insert(p, t);
                }
            }
        }
        // The rich text and the box of each comment, kept while the comment is not edited
        for (p, text) in comment_raw {
            if let Some(th) = sh.comments.get(&p) {
                sh.comment_keep.insert(p, (text, th.flatten()));
            }
        }
        if let Some((_, _, target, _)) = rels.iter().find(|(_, ty, _, _)| ty.ends_with("/vmlDrawing")) {
            if let Ok(mut f) = zip.by_name(&resolve_target(target)) {
                let mut vs = String::new();
                let _ = f.read_to_string(&mut vs);
                for (p, shape) in parse_comment_shapes(&vs) {
                    sh.comment_vml.insert(p, shape);
                }
            }
        }
        // 表オブジェクト(xlsx の table)。範囲に変換・サイズ変更のために持つ
        for (_, _ty, target, _) in rels.iter().filter(|(_, t, _, _)| t.ends_with("/table")) {
            let tpath = resolve_target(target);
            let mut tx = String::new();
            if let Ok(mut f) = zip.by_name(&tpath) {
                let _ = f.read_to_string(&mut tx);
            }
            if let Some(t) = parse_table(&tx) {
                if tx.contains("<autoFilter") {
                    let f = parse_auto_filter(&tx, &dxfs, &|c| visible_filter_values(&sh, c, None), &mut rep);
                    if let Some(f) = f {
                        take_filter_rows(&mut sh, &f);
                        sh.table_filters.insert(t.name.clone(), f);
                    }
                }
                let keep = parse_table_keep(&tx);
                if keep != book::TableKeep::default() {
                    sh.table_keep.insert(t.name.clone(), keep);
                }
                sh.tables.push(t);
            } else {
                rep.note("表オブジェクト(範囲が読めない)");
            }
        }
        // 画像(drawing)。**表示のために**読む — 保存は原文の持ち越しが担うので、
        // ここで読んだ絵を書き直すことはしない(図形など理解しない部品を壊さない)
        if let Some((_, _, target, _)) =
            rels.iter().find(|(_, ty, _, _)| ty.ends_with("/drawing"))
        {
            let dpath = resolve_target(target);
            let mut dx = String::new();
            if let Ok(mut f) = zip.by_name(&dpath) {
                let _ = f.read_to_string(&mut dx);
            }
            let drels = {
                let (dir, base) = dpath.rsplit_once('/').unwrap_or(("xl/drawings", &dpath));
                format!("{dir}/_rels/{base}.rels")
            };
            let mut rx = String::new();
            if let Ok(mut f) = zip.by_name(&drels) {
                let _ = f.read_to_string(&mut rx);
            }
            let dmap = parse_rels(&rx);
            // The anchors come in file order, which is the stacking order:
            // the first at the bottom (ECMA-376 Part 1 §20.5.2.35, §19.3.1.45)
            // The anchors an earlier save of this program wrote carry its mark: the pictures
            // and shapes in them are this program's own objects again (`images_new`,
            // `shapes_new`), which the next save writes from the model and takes out of the
            // carried drawing; the others are the received drawing of another program
            let (anchor_list, anchor_spans) = parse_drawing_anchors_spans(&dx, &theme_colors);
            // The shapes of a group share one anchor: they move with their cells and are not
            // sized one by one
            for (z, sp) in anchor_spans.iter().enumerate() {
                if anchor_spans.iter().filter(|o| *o == sp).count() > 1 {
                    sh.anchor_kind.insert(z as u32, book::AnchorKind::One);
                }
            }
            for (z, (at, ox_emu, oy_emu, cx_emu, cy_emu, kind)) in anchor_list.into_iter().enumerate() {
                let own = anchor_spans
                    .get(z)
                    .and_then(|&(a, b)| dx.get(a..b))
                    .is_some_and(|t| t.contains(super::write::OWN_MARK));
                let z = z as u32;
                if !own && !sh.anchor_kind.contains_key(&z) {
                    if let Some(t) = anchor_spans.get(z as usize).and_then(|&(a, b)| dx.get(a..b)) {
                        let lies = matches!(&kind, DrawKind::Shape(s) if book::SheetShape::lies(s.rot));
                        sh.anchor_kind.insert(z, if lies { book::AnchorKind::One } else { anchor_kind_of(t) });
                    }
                }
                let (width_px, height_px) =
                    (cx_emu as f32 / 9525.0, cy_emu as f32 / 9525.0);
                match kind {
                    DrawKind::Image(embed) => {
                        let Some((_, _, t, _)) =
                            dmap.iter().find(|(id, _, _, _)| *id == embed)
                        else {
                            rep.note("画像(実体への参照が無い)");
                            continue;
                        };
                        let mpath = resolve_target(t);
                        let mut data = Vec::new();
                        if let Ok(mut f) = zip.by_name(&mpath) {
                            let _ = f.read_to_end(&mut data);
                        }
                        if data.is_empty() {
                            rep.note("画像(実体が見つからない)");
                            continue;
                        }
                        // The offset inside the from cell (xdr:from colOff and
                        // rowOff), as for shapes; a photo placed in the middle
                        // of its box came back at the box's corner
                        let pic = book::SheetImage {
                            file: String::new(),
                            at,
                            dx_px: ox_emu as f32 / 9525.0,
                            dy_px: oy_emu as f32 / 9525.0,
                            width_px,
                            height_px,
                            data,
                            z: if own { 0 } else { z },
                        };
                        if own {
                            sh.images_new.push(pic);
                        } else {
                            sh.images.push(pic);
                        }
                    }
                    DrawKind::Shape(mut sp) => {
                        // **描けない形を黙って四角にしない。** 保存では
                        // prstGeom の名前をそのまま返すので原本は壊れないが、
                        // 画面では四角に見える — 見える物が違うなら言う
                        if !book::can_draw(&sp.kind) {
                            rep.note("表示できない図形(代わりに四角を表示)");
                        }
                        sp.at = at;
                        sp.width_px = width_px;
                        sp.height_px = height_px;
                        // ずらし(colOff/rowOff)も読む — SmartArt の
                        // 図形の集まりが保存後も同じ場所に見える
                        sp.dx_px = ox_emu as f32 / 9525.0;
                        sp.dy_px = oy_emu as f32 / 9525.0;
                        if own {
                            sp.z = 0;
                            sh.shapes_new.push(*sp);
                        } else {
                            sp.z = z;
                            sh.shapes.push(*sp);
                        }
                    }
                    // **SmartArt.** The laid-out result (the diagram drawing part) is
                    // read as shapes inside the frame. They are display copies: the
                    // original drawing keeps the graphicFrame and the diagram parts,
                    // and a save with the original writes only that (the read
                    // shapes are not written then, as for every shape read).
                    // MS-ODRAWXML 2.1.3 (the diagram drawing part); schema in 5.6
                    DrawKind::SmartArt(dm) => {
                        let drawing = dmap
                            .iter()
                            .find(|(id, _, _, _)| *id == dm)
                            .and_then(|(_, _, t, _)| {
                                let mut data = String::new();
                                zip.by_name(&resolve_target(t)).ok()?.read_to_string(&mut data).ok()?;
                                diagram_drawing_rel_id(&data)
                            })
                            .and_then(|rid| {
                                let (_, _, t, _) = dmap.iter().find(|(id, _, _, _)| *id == rid)?;
                                let mut d = String::new();
                                zip.by_name(&resolve_target(t)).ok()?.read_to_string(&mut d).ok()?;
                                Some(d)
                            });
                        let Some(drawing) = drawing else {
                            rep.note("SmartArt(図形の絵が無いので表示できない)");
                            continue;
                        };
                        for (x, y, cx, cy, mut sp) in parse_diagram_drawing(&drawing, &theme_colors) {
                            if !book::can_draw(&sp.kind) {
                                rep.note("表示できない図形(代わりに四角を表示)");
                            }
                            sp.at = at;
                            sp.dx_px = (ox_emu + x) as f32 / 9525.0;
                            sp.dy_px = (oy_emu + y) as f32 / 9525.0;
                            sp.width_px = cx as f32 / 9525.0;
                            sp.height_px = cy as f32 / 9525.0;
                            sp.z = z;
                            sh.shapes.push(sp);
                        }
                    }
                    // **持たないが、黙らない。** グラフの模型は持たない
                    // 決めなので描かないが、在ったことは帳簿に載せる。
                    // 原本の drawing は保存で持ち越されるので壊れはしない
                    DrawKind::Chart(rid, to) => {
                        // **A display copy.** Line and area charts are drawn as shapes after
                        // the columns and rows are measured (`read_with`); the original
                        // drawing and chart parts are carried over by a save, so the chart
                        // in the saved file is the original
                        let parsed = dmap
                            .iter()
                            .find(|(id, _, _, _)| *id == rid)
                            .and_then(|(_, _, t, _)| {
                                let mut x = String::new();
                                zip.by_name(&resolve_target(t)).ok()?.read_to_string(&mut x).ok()?;
                                let drawn = super::chart_read::read_chart(&x, &theme_colors).is_some();
                                Some((x, resolve_target(t), drawn))
                            });
                        // A kind of chart that is not drawn is held too: its ranges and its
                        // place follow the rows and columns
                        if !parsed.as_ref().is_some_and(|p| p.2) {
                            rep.note("グラフ(chart)");
                        }
                        if let Some((xml, part, _)) = parsed {
                            charts.push(PendingChart {
                                xml,
                                part,
                                sheet: book.sheets.len(),
                                at,
                                off: (ox_emu as f32 / 9525.0, oy_emu as f32 / 9525.0),
                                to,
                                size: (width_px, height_px),
                                // Written by this program from the model: a save writes it again
                                z: if own { book::DETACHED_Z } else { z },
                                theme: theme_colors.clone(),
                            });
                        }
                    }
                    // **数式は絵にして置きます。** Excel はテキストボックスの
                    // 中に OMML で書きますが、こちらは LaTeX を組めるので、
                    // 読んだ式を組んで画像として置きます。大きさは組んだ
                    // 結果の寸法です(テキストボックスの大きさではありません)。
                    // 保存では原本の drawing が持ち越されるので、Excel へ
                    // 返したときも数式のままです
                    DrawKind::Math(tex) => {
                        let moji = typeset::font::for_document(None)
                            .ok()
                            .and_then(|(f, _)| typeset::font::load(f).ok());
                        match typeset::math::kumu(&tex, 11.0, moji.as_deref()) {
                            Ok(k) => sh.images.push(book::SheetImage {
                                file: String::new(),
                                at,
                                dx_px: ox_emu as f32 / 9525.0,
                                dy_px: oy_emu as f32 / 9525.0,
                                width_px: k.w_mm * 96.0 / 25.4,
                                height_px: k.h_mm * 96.0 / 25.4,
                                data: k.png,
                                z,
                            }),
                            Err(e) => rep.note(&format!("数式(組めません: {e})")),
                        }
                    }
                }
            }
        }
        // The conditional formats are read after the first pass above
        resolve_theme_colours(&mut sh, &theme_colors);
        book.sheets.push(sh);
        rep.sheets += 1;
    }
    if book.sheets.is_empty() {
        return Err("worksheet がありません(xlsxではない可能性)".into());
    }
    // 名前の定義をシートへ配る。'Sheet1'!$A$1:$B$2 の形だけ理解し、
    // それ以外(複数範囲・行列全体・_xlnm 系)は原文のまま持ち越す
    for (nm, target, sid) in defined {
        // A name that is kept as text keeps the sheet it is of (18.2.5 localSheetId)
        let kept = || {
            let local = sid.map_or(String::new(), |i| format!(" localSheetId=\"{i}\""));
            format!("<definedName name=\"{}\"{local}>{}</definedName>", esc(&nm), esc(&target))
        };
        match split_defined(&target) {
            Some((sheet_name, r)) => {
                // シート限定の印があればその番号を信じる(同じ名前が
                // 何枚にもあるとき、名前だけでは行き先が決まらない)
                let idx = sid
                    .filter(|i| *i < book.sheets.len())
                    .or_else(|| book.sheets.iter().position(|s| s.name == sheet_name));
                match idx.map(|i| &mut book.sheets[i]) {
                    // **localSheetId が付いていれば「このシートだけ」。**
                    // 前は付いていることを重なりから当てていた(推測)
                    Some(sh) => sh.names.push(book::DefinedName {
                        name: nm,
                        range: r,
                        scoped: sid.is_some(),
                    }),
                    None => book.names_raw.push(kept()),
                }
            }
            None => book.names_raw.push(kept()),
        }
    }
    // ブックに載せた Python(独自部品 xl/joPython.xml)。**読むだけで実行しない**
    {
        let mut sx = String::new();
        if let Ok(mut f) = zip.by_name("xl/joPython.xml") {
            let _ = f.read_to_string(&mut sx);
        }
        if !sx.is_empty() {
            let mut r = Reader::from_str(&sx);
            let mut buf = Vec::new();
            let mut name = None::<String>;
            let mut code = String::new();
            let mut in_s = false;
            loop {
                match r.read_event_into(&mut buf) {
                    Ok(Event::Eof) | Err(_) => break,
                    Ok(Event::Start(e)) if local(e.name().as_ref()) == b"script" => {
                        name = attr(&e, "name");
                        code.clear();
                        in_s = true;
                    }
                    Ok(Event::Text(t)) if in_s => {
                        code.push_str(&t.unescape().unwrap_or_default());
                    }
                    Ok(Event::End(e)) if local(e.name().as_ref()) == b"script" => {
                        if let Some(n) = name.take() {
                            // 古いブックに載っている Python は**関数(UDF)も含めて
                            // 読むだけ**。実行せず、保存でブックから消える
                            // (2026-08-08 発注者確定 → 2026-08-09 に UDF まで拡張:
                            // データとプログラムを1つのファイルにしない)。
                            // 黙って落とさない: 開くときの報告で言う。
                            // 取り出しは @export 名前 → 中を確かめて plugins へ
                            rep.note(
                                "ブックに載っていた Python(実行しません。@export で取り出して plugins へ。保存でブックから消えます)",
                            );
                            book.scripts.push((n, code.clone()));
                        }
                        in_s = false;
                    }
                    _ => {}
                }
                buf.clear();
            }
        }
    }
    // 変更履歴(独自部品 xl/joChanges.xml)。読んで持ち、保存で書き戻す
    {
        let mut cx = String::new();
        if let Ok(mut f) = zip.by_name("xl/joChanges.xml") {
            let _ = f.read_to_string(&mut cx);
        }
        if !cx.is_empty() {
            let mut r = Reader::from_str(&cx);
            let mut buf = Vec::new();
            loop {
                match r.read_event_into(&mut buf) {
                    Ok(Event::Eof) | Err(_) => break,
                    Ok(Event::Start(e)) | Ok(Event::Empty(e))
                        if local(e.name().as_ref()) == b"c" =>
                    {
                        let at = attr_un(&e, "at").and_then(|v| Pos::parse(&v));
                        if let Some(at) = at {
                            book.changes.push(book::ChangeRec {
                                who: attr_un(&e, "who").unwrap_or_default(),
                                when: attr_un(&e, "when").unwrap_or_default(),
                                sheet: attr_un(&e, "sheet").unwrap_or_default(),
                                at,
                                before: attr_un(&e, "before").unwrap_or_default(),
                                after: attr_un(&e, "after").unwrap_or_default(),
                            });
                        }
                    }
                    _ => {}
                }
                buf.clear();
            }
        }
    }
    // ピボットの指図(独自部品 xl/joPivot.xml)。読むだけ — 更新は明示の操作
    {
        let mut sx = String::new();
        if let Ok(mut f) = zip.by_name("xl/joPivot.xml") {
            let _ = f.read_to_string(&mut sx);
        }
        if !sx.is_empty() {
            let mut r = Reader::from_str(&sx);
            let mut buf = Vec::new();
            let mut cur: Option<book::PivotDef> = None;
            let mut field = 0u8; // 1 = <r> 行の見出し / 2 = <c> 列の見出し
            loop {
                match r.read_event_into(&mut buf) {
                    Ok(Event::Eof) | Err(_) => break,
                    Ok(Event::Start(e)) if local(e.name().as_ref()) == b"pivot" => {
                        let range = attr(&e, "src").unwrap_or_default();
                        let mut it = range.split(':');
                        let a = it.next().and_then(Pos::parse);
                        let b = it.next().and_then(Pos::parse);
                        let dest = attr(&e, "dest").and_then(|d| Pos::parse(&d));
                        if let (Some(a), Some(b), Some(dest)) = (a, b, dest) {
                            cur = Some(book::PivotDef {
                                sheet: attr_un(&e, "sheet").unwrap_or_default(),
                                src: (a, b),
                                rows_sel: Vec::new(),
                                cols_sel: Vec::new(),
                                chart_at: attr(&e, "chart").and_then(|d| Pos::parse(&d)),
                                value: attr_un(&e, "value").unwrap_or_default(),
                                agg: attr_un(&e, "agg").unwrap_or_else(|| "合計".into()),
                                totals: attr(&e, "totals").as_deref() == Some("1"),
                                subtotals: attr(&e, "subtotals").as_deref() == Some("1"),
                                blank_rows: attr(&e, "blank").as_deref() == Some("1"),
                                compact: attr(&e, "compact").as_deref() == Some("1"),
                                dest,
                                size: (
                                    attr(&e, "h").and_then(|v| v.parse().ok()).unwrap_or(0),
                                    attr(&e, "w").and_then(|v| v.parse().ok()).unwrap_or(0),
                                ),
                                hide: Vec::new(),
                                style: attr_un(&e, "style").unwrap_or_default(),
                                name: attr_un(&e, "name").unwrap_or_default(),
                                vfilter: None,
                                group_by: Vec::new(),
                                show_as: String::new(),
                                sort: String::new(),
                                source: String::new(),
                                source_name: String::new(),
                                caption: String::new(),
                                grand_caption: String::new(),
                                subtotal_caption: String::new(),
                                snap: None,
                                file: None,
                            });
                        }
                    }
                    Ok(Event::Start(e)) | Ok(Event::Empty(e)) if local(e.name().as_ref()) == b"from" => {
                        if let Some(d) = cur.as_mut() {
                            d.source = attr_un(&e, "sheet").unwrap_or_default();
                            d.source_name = attr_un(&e, "name").unwrap_or_default();
                        }
                    }
                    Ok(Event::Start(e)) if local(e.name().as_ref()) == b"r" => field = 1,
                    Ok(Event::Start(e)) if local(e.name().as_ref()) == b"c" => field = 2,
                    // 絞り込み(隠す値)。<f name="見出し"><v>値</v>…</f>
                    Ok(Event::Start(e)) if local(e.name().as_ref()) == b"f" => {
                        if let Some(d) = cur.as_mut() {
                            d.hide.push((attr_un(&e, "name").unwrap_or_default(), Vec::new()));
                        }
                    }
                    Ok(Event::Start(e)) | Ok(Event::Empty(e))
                        if local(e.name().as_ref()) == b"vf" =>
                    {
                        if let Some(d) = cur.as_mut() {
                            let op = attr_un(&e, "op").unwrap_or_default();
                            let th = attr(&e, "v").and_then(|v| v.parse().ok()).unwrap_or(0.0);
                            d.vfilter = Some((op, th));
                        }
                    }
                    Ok(Event::Start(e)) | Ok(Event::Empty(e))
                        if local(e.name().as_ref()) == b"g" =>
                    {
                        if let Some(d) = cur.as_mut() {
                            d.group_by.push((
                                attr_un(&e, "name").unwrap_or_default(),
                                attr_un(&e, "unit").unwrap_or_default(),
                            ));
                        }
                    }
                    Ok(Event::Start(e)) | Ok(Event::Empty(e))
                        if local(e.name().as_ref()) == b"sa" =>
                    {
                        if let Some(d) = cur.as_mut() {
                            d.show_as = attr_un(&e, "v").unwrap_or_default();
                        }
                    }
                    Ok(Event::Start(e)) | Ok(Event::Empty(e))
                        if local(e.name().as_ref()) == b"so" =>
                    {
                        if let Some(d) = cur.as_mut() {
                            d.sort = attr_un(&e, "v").unwrap_or_default();
                        }
                    }
                    Ok(Event::Start(e)) if local(e.name().as_ref()) == b"v" => field = 3,
                    Ok(Event::Text(t)) if field > 0 => {
                        if let Some(d) = cur.as_mut() {
                            let v = t.unescape().unwrap_or_default().to_string();
                            match field {
                                1 => d.rows_sel.push(v),
                                2 => d.cols_sel.push(v),
                                _ => {
                                    if let Some((_, vs)) = d.hide.last_mut() {
                                        vs.push(v);
                                    }
                                }
                            }
                        }
                    }
                    Ok(Event::End(e))
                        if local(e.name().as_ref()) == b"r"
                            || local(e.name().as_ref()) == b"c"
                            || local(e.name().as_ref()) == b"v" =>
                    {
                        field = 0;
                    }
                    Ok(Event::End(e)) if local(e.name().as_ref()) == b"pivot" => {
                        if let Some(d) = cur.take() {
                            book.pivots.push(d);
                        }
                    }
                    _ => {}
                }
                buf.clear();
            }
        }
    }
    // スピルの記録(独自部品 xl/joSpill.xml)。これが無いと、開き直したとき
    // 自分のスピル跡が他人のデータに見えて偽の #SPILL! になる
    {
        let mut sx = String::new();
        if let Ok(mut f) = zip.by_name("xl/joSpill.xml") {
            let _ = f.read_to_string(&mut sx);
        }
        if !sx.is_empty() {
            let mut r = Reader::from_str(&sx);
            let mut buf = Vec::new();
            loop {
                match r.read_event_into(&mut buf) {
                    Ok(Event::Eof) | Err(_) => break,
                    Ok(Event::Start(e)) | Ok(Event::Empty(e))
                        if local(e.name().as_ref()) == b"s" =>
                    {
                        let sheet = attr_un(&e, "sheet").unwrap_or_default();
                        let at = attr(&e, "at").and_then(|v| Pos::parse(&v));
                        let h: u32 =
                            attr(&e, "h").and_then(|v| v.parse().ok()).unwrap_or(0);
                        let w: u32 =
                            attr(&e, "w").and_then(|v| v.parse().ok()).unwrap_or(0);
                        if let Some(at) = at.filter(|_| h > 0 && w > 0) {
                            if let Some(s) =
                                book.sheets.iter_mut().find(|s| s.name == sheet)
                            {
                                s.spills.insert(at, (h, w));
                            }
                        }
                    }
                    _ => {}
                }
                buf.clear();
            }
        }
    }
    // 印刷範囲は編集の対象なのでモデルへ(他の definedName は原文のまま)。
    // 読めない形だけ原文に残す — 黙って捨てない
    let mut rest = Vec::new();
    for raw in std::mem::take(&mut book.names_raw) {
        if raw.contains("_xlnm.Print_Area") {
            if let Some((sid, areas)) = parse_print_area(&raw) {
                if let Some(sh) = book.sheets.get_mut(sid) {
                    sh.print_areas.extend(areas);
                    continue;
                }
            }
        }
        if raw.contains("_xlnm.Print_Titles") {
            // 行の部($1:$4)と列の部($A:$B)。片方だけの帳票も普通にある
            if let Some((sid, rows, cols)) = parse_print_titles(&raw) {
                if let Some(sh) = book.sheets.get_mut(sid) {
                    sh.print_title_rows = rows;
                    sh.print_title_cols = cols;
                    continue;
                }
            }
        }
        rest.push(raw);
    }
    book.names_raw = rest;
    // The number of each sheet in the file; a sheet that says none (or that of another) gets one
    sheet_ids.resize(book.sheets.len(), None);
    book.last_file_id = book::fill_sheet_ids(&mut sheet_ids, 0);
    for (sh, id) in book.sheets.iter_mut().zip(&sheet_ids) {
        sh.file_id = *id;
    }
    book.file_sheets = sheet_ids.into_iter().flatten().collect();
    // A shape whose text names no face is set in the theme's minor face
    let minor = theme_minor.unwrap_or_else(|| "Calibri".into());
    for sh in &mut book.sheets {
        for sp in sh.shapes.iter_mut().filter(|sp| sp.text.is_some() && sp.text_fmt.font.is_none()) {
            sp.text_fmt.font = Some(minor.clone());
        }
    }
    // The pivot tables of the standard parts (ECMA-376 18.10), after the sheets, their names
    // and tables, and our own part that they take over from
    let (found, sliced) = super::pivot::find(&mut zip, &paths);
    let found = found.into_iter().filter(|f| f.sheet < book.sheets.len()).collect();
    super::pivot::take(&mut book, found, &sliced);
    Ok((book, rep, charts))
}

/// The last cell of a sheet, XFD1048576
pub(super) const LAST_CELL: Pos = Pos { row: 1_048_575, col: 16_383 };

/// `_xlnm.Print_Area` の definedName を(シート番号, 範囲の列)に解く。
/// `,` 区切りの複数の域も受ける。読めなければ None。
pub(super) fn parse_print_area(raw: &str) -> Option<(usize, Vec<(Pos, Pos)>)> {
    let sid = raw
        .split(SID_ATTR)
        .nth(1)
        .and_then(|r| r.split('"').next())
        .and_then(|v| v.parse::<usize>().ok())?;
    let body = raw.split('>').nth(1).and_then(|r| r.split('<').next())?;
    let mut out = Vec::new();
    for part in body.split(',') {
        let range = part.rsplit('!').next().unwrap_or(part);
        let parsed = match range.split_once(':') {
            // Whole columns (`$A:$J`) or whole rows (`$1:$5`) go to the end of the sheet
            Some((x, y)) => {
                let of = |v: &str, row: u32, col: u32| -> Option<Pos> {
                    let v = v.replace('$', "");
                    match v.as_bytes().first()? {
                        c if c.is_ascii_digit() => v.parse::<u32>().ok().filter(|r| *r > 0).map(|r| Pos::new(r - 1, col)),
                        _ if v.bytes().all(|c| c.is_ascii_alphabetic()) => Pos::parse(&format!("{v}1")).map(|p| Pos::new(row, p.col)),
                        _ => Pos::parse(&v),
                    }
                };
                of(x, 0, 0).zip(of(y, LAST_CELL.row, LAST_CELL.col))
            }
            None => Pos::parse(range).map(|p| (p, p)),
        };
        out.push(parsed?);
    }
    if out.is_empty() {
        return None;
    }
    Some((sid, out))
}

#[cfg(test)]
mod rich_tests {
    use super::{inline_runs, rich_inline, rich_shared, shared_runs};

    /// **飾りを run の並びに解けるか**(描く側が見る別表の材料)。
    /// 書体・大きさ・太字と、si の並び順、飾りの無い si が空なこと。
    #[test]
    fn runs_are_parsed_with_font_size_and_bold() {
        let sst = r#"<sst><si><r><rPr><rFont val="ＭＳ ゴシック"/><sz val="9"/></rPr><t>課税数量</t></r><r><rPr><rFont val="Century"/><sz val="8"/><b/></rPr><t xml:space="preserve">Taxable volume</t></r></si><si><t>ただの字</t></si></sst>"#;
        let rs = shared_runs(sst);
        assert_eq!(rs.len(), 2, "si の数と合わない: {rs:?}");
        assert!(rs[1].is_empty(), "飾りの無い si が空でない");
        let r = &rs[0];
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].font.as_deref(), Some("ＭＳ ゴシック"));
        assert_eq!(r[0].size_pt, Some(9.0));
        assert_eq!(r[0].text, "課税数量");
        assert_eq!(r[1].font.as_deref(), Some("Century"));
        assert_eq!(r[1].bold, Some(true));
        assert_eq!(r[1].text, "Taxable volume");
    }

    /// The blanks at the ends of an inline string are part of the text (xml:space="preserve")
    #[test]
    fn an_inline_string_keeps_its_trailing_blank() {
        let xml = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is> <t xml:space="preserve">x </t> </is></c></row></sheetData></worksheet>"#;
        let mut rep = super::Report::default();
        let sh = super::super::read::parse_sheet(xml, &[], &[], &[], &[], "s", &mut rep);
        let v = &sh.get(book::Pos::new(0, 0)).unwrap().value;
        assert_eq!(v.display(), "x ");
    }

    /// シートの中に直に書かれた飾り(`<is>`)も、字で引ける形で解ける
    #[test]
    fn inline_runs_are_keyed_by_the_plain_text() {
        let sheet_xml = r#"<sheetData><row r="1"><c r="A1" t="inlineStr"><is><r><rPr><color rgb="FFCC0000"/></rPr><t>赤い字</t></r><r><t>と普通の字</t></r></is></c></row></sheetData>"#;
        let m = inline_runs(sheet_xml);
        assert_eq!(m.len(), 1, "{m:?}");
        let rs = &m["赤い字と普通の字"];
        assert_eq!(rs[0].color.as_deref(), Some("CC0000"), "先頭の FF が剥けていない");
        assert_eq!(rs[1].color, None);
    }

    /// **セルの中の飾りを、原文のまま拾えるか。**
    ///
    /// Excel は共有文字列(`<si>`)に、openpyxl はセルの中(`<is>`)に
    /// 書きます。どちらも `<r>` の並びで、拾い方は同じです。
    #[test]
    fn the_runs_in_a_cell_are_picked_up_as_they_are() {
        let sheet_xml = r#"<sheetData><row r="1"><c r="A1" t="inlineStr"><is><r><rPr><b val="1"/></rPr><t>赤い太字</t></r><r><t>と普通の字</t></r></is></c></row></sheetData>"#;
        let m = rich_inline(sheet_xml);
        assert_eq!(m.len(), 1, "拾えた数が違う: {m:?}");
        let (k, v) = m.iter().next().unwrap();
        assert_eq!(k, "赤い太字と普通の字", "飾りを外した字が違う");
        assert!(v.contains("<b val=\"1\"/>"), "飾りの原文が入っていない: {v}");
    }

    #[test]
    fn a_plain_cell_is_not_picked_up() {
        let sheet_xml = r#"<is><t>ただの字</t></is>"#;
        assert!(rich_inline(sheet_xml).is_empty(), "飾りの無い字を拾っている");
    }

    #[test]
    fn the_reading_aid_is_not_mixed_into_the_text() {
        // ふりがな(rPh)の中の <t> を混ぜると「提案書テイアンショ」になります
        let sst = r#"<si><r><rPr><b/></rPr><t>提案書</t></r><rPh sb="0" eb="3"><t>テイアンショ</t></rPh></si>"#;
        let m = rich_shared(sst);
        // Keyed by the text and the reading, and again with the parts of the reading
        assert!(m.contains_key("提案書\u{0}テイアンショ"), "{m:?}");
        assert!(m.contains_key("提案書\u{0}テイアンショ\u{0}0-3"), "{m:?}");
    }
}
