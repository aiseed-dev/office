//! The parts of the workbook that are not sheets

use super::*;

/// What `xl/workbook.xml` says
pub(super) struct BookXml {
    /// シート名(workbook.xml の並び順)と、名前の定義
    pub names: Vec<String>,
    pub hiddens: Vec<bool>,
    pub very_hiddens: Vec<bool>,
    pub sheet_ids: Vec<Option<u32>>,
    /// 各 `<sheet>` の r:id。本体の部品はこれを rels で解いて突き止める
    pub rids: Vec<Option<String>>,
    /// (名前, 中身) — 中身は 'Sheet1'!$A$1:$B$2 の形
    /// (名前, 中身, シート限定ならその番号)
    pub defined: Vec<(String, String, Option<usize>)>,
    /// 理解できなかった definedName の原文(hidden 属性つき等)。捨てない
    pub defined_raw: Vec<String>,
    pub calc_manual: bool,
    pub date1904: bool,
    pub calc_iter: Option<(u32, f64)>,
    pub full_calc_on_load: bool,
    pub r1c1: bool,
    pub read_only_rec: bool,
    pub lock_structure: bool,
    pub lock_key: Option<book::ProtectKey>,
}

/// Reads `xl/workbook.xml`
pub(super) fn book_xml<R: Read + Seek>(zip: &mut zip::ZipArchive<R>, rep: &mut Report) -> BookXml {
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
    BookXml { names, hiddens, very_hiddens, sheet_ids, rids, defined, defined_raw, calc_manual, date1904, calc_iter, full_calc_on_load, r1c1, read_only_rec, lock_structure, lock_key }
}

/// The properties of the workbook: `docProps/core.xml` and `docProps/custom.xml`
pub(super) fn props<R: Read + Seek>(zip: &mut zip::ZipArchive<R>, book: &mut Book) {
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
}

/// The names of the people who wrote comments, by their id
pub(super) fn persons<R: Read + Seek>(zip: &mut zip::ZipArchive<R>) -> std::collections::BTreeMap<String, String> {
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
    persons
}

/// Gives the defined names to their sheets
pub(super) fn defined_names(book: &mut Book, defined: Vec<(String, String, Option<usize>)>) {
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
}

/// The parts of this program: the Python of older files (never run), the tracked changes, the
/// settings of pivot tables and the record of spilled ranges
pub(super) fn own_parts<R: Read + Seek>(zip: &mut zip::ZipArchive<R>, book: &mut Book, rep: &mut Report) {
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
}

/// The print areas and the print titles go to their sheets
pub(super) fn print_names(book: &mut Book) {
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
}
