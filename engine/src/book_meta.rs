//! **シートの、格子に載らない意味を表で持つ。**
//!
//! `.sheet.adoc` は「表1つ = シート1枚」です。名前の定義や入力規則は
//! セルではないので、そのままでは書けません。`[.names]` のような**役割の
//! 印**を付けた表にして、シートの表と見分けます。
//!
//! ....
//! [.names]
//! .売上台帳
//! |===
//! |name |range |scoped
//!
//! |税率 |$A$1 |true
//! |===
//! ....
//!
//! # 役割と列の見出しは英語
//!
//! **書式の一部であって、画面に出る字ではない**からです(2026-08-26
//! 発注者)。テンプレート(`.tmpl.adoc`)は人が読んで直す物なので各国語
//! ですが、こちらは利用者が直接書く物ではありません。
//!
//! 題は**シートの名前**です。どのシートの物かを言うために使います。

/// 図形を (名前, 項目, 値) の表で持つ
pub mod shape;

use crate::{Block, Cellbox, Document, Table};
use book::{
    CondKind, CondLook, CondMore, CondPeriod, CondOp, CondRule, DefinedName, Pos, Scenario, Sheet, TableDef, Validation,
};

/// 役割の印。**足したらここに書く** — `every_role_is_handled` が
/// 読み手と揃っているか確かめます。
pub const ROLES: &[&str] = &[
    "hidden", "tables", "names", "links", "conditional-format", "validations",
    "scenarios", "print-areas", "phonetics", "shapes", "images", "columns", "arrays", "comments",
];

/// The names of columns in one cell: `品名; 金額`. `;` and `%` inside a name are written `%3B`
/// and `%25`, a line break `%0A`
fn join_names(names: &[String]) -> String {
    let one = |n: &String| n.replace('%', "%25").replace(';', "%3B").replace('\r', "").replace('\n', "%0A");
    names.iter().map(one).collect::<Vec<_>>().join("; ")
}

fn split_names(s: &str) -> Vec<String> {
    if s.trim().is_empty() {
        return Vec::new();
    }
    s.split(';').map(|n| n.trim().replace("%0A", "\n").replace("%3B", ";").replace("%25", "%")).collect()
}

/// シート1枚ぶんの、格子に載らない意味を表にする。
pub fn tables_of(s: &Sheet) -> Vec<Table> {
    let mut out = Vec::new();
    let push = |out: &mut Vec<Table>, role: &str, head: &[&str], rows: Vec<Vec<String>>| {
        if !rows.is_empty() {
            out.push(table(role, &s.name, head, rows));
        }
    };

    // 隠した行と列。**絞り込みと違って保存に残る**ので意味の側です
    let mut hidden: Vec<Vec<String>> = Vec::new();
    for r in &s.row_hidden {
        hidden.push(vec!["row".into(), (r + 1).to_string()]);
    }
    for c in &s.col_hidden {
        hidden.push(vec!["column".into(), col_name(*c)]);
    }
    push(&mut out, "hidden", &["kind", "at"], hidden);

    // A large table's definition is made again from its data (`Sheet::set_data`), so it is
    // not written; its columns (name, type, number format) are written instead. The rows
    // themselves are in the Parquet file.
    if let Some(d) = &s.data {
        push(&mut out, "columns", &["name", "type", "format"],
            (0..d.cols()).map(|c| vec![
                d.name(c).unwrap_or_default().to_string(),
                column_kind_word(d.kind(c).unwrap_or(book::ColumnKind::Text)).to_string(),
                d.format(c).and_then(|f| f.number_format.clone()).unwrap_or_default(),
            ]).collect());
    } else {
        let mut head = vec!["name", "range", "style", "header", "totals",
            "banded-rows", "banded-cols", "first-col", "last-col", "filter"];
        // Formulas name the columns of a table also when its header row is switched off
        let named = |t: &TableDef| !t.header && !t.col_names.is_empty();
        let columns = s.tables.iter().any(named);
        if columns {
            head.push("columns");
        }
        push(&mut out, "tables", &head,
            s.tables.iter().map(|t| {
                let mut row = vec![
                    t.name.clone(), span(t.a, t.b), t.style.clone().unwrap_or_default(),
                    yes(t.header), yes(t.totals), yes(t.banded_rows), yes(t.banded_cols),
                    yes(t.first_col), yes(t.last_col), yes(t.filter),
                ];
                if columns {
                    row.push(if named(t) { join_names(&t.col_names) } else { String::new() });
                }
                row
            }).collect());
    }

    // Array formulas entered into a range (`<f t="array" ref>`, ECMA-376 18.3.1.40): the
    // formula stands in the first cell of the range
    push(&mut out, "arrays", &["range"],
        s.cse.iter()
            .filter(|(p, _)| s.get(**p).is_some_and(|c| c.formula.is_some()))
            .map(|(p, (h, w))| vec![span(*p, Pos::new(p.row + h - 1, p.col + w - 1))])
            .collect());

    push(&mut out, "names", &["name", "range", "scoped"],
        s.names.iter().map(|n| vec![n.name.clone(), n.range.clone(), yes(n.scoped)]).collect());

    push(&mut out, "links", &["at", "target"],
        s.links.iter().map(|(p, u)| vec![p.a1(), u.clone()]).collect());

    // One row for each entry of a thread; the entries of a cell follow each other
    push(&mut out, "comments", &["at", "who", "when", "text", "done"],
        s.comments.iter().flat_map(|(p, t)| {
            t.entries.iter().map(move |e| vec![p.a1(), e.who.clone(), e.when.clone(), e.text.clone(), yes(t.done)])
        }).collect());

    push(&mut out, "conditional-format", &["range", "rule", "look"],
        s.cond.iter().map(|r| vec![span(r.range.0, r.range.1), cond_kind(&r.kind), cond_look(&r.look)]).collect());

    push(&mut out, "validations", &["range", "kind", "op", "formula", "formula2",
        "input-title", "input-body", "error-style", "error-title", "error-body",
        "allow-blank", "hide-arrow"],
        s.validations.iter().map(|v| {
            let (it, ib) = v.input_msg.clone().unwrap_or_default();
            let (es, et, eb) = v.error_msg.clone().unwrap_or_default();
            vec![span(v.range.0, v.range.1), v.kind.clone(), v.op.clone(),
                 v.formula.clone(), v.formula2.clone(), it, ib, es, et, eb,
                 yes(v.allow_blank), yes(v.hide_arrow)]
        }).collect());

    push(&mut out, "scenarios", &["name", "comment", "cells"],
        s.scenarios.iter().map(|sc| vec![sc.name.clone(), sc.comment.clone(),
            sc.cells.iter().map(|(p, v)| format!("{}={v}", p.a1())).collect::<Vec<_>>().join(" ")]).collect());

    push(&mut out, "print-areas", &["range"],
        s.print_areas.iter().map(|(a, b)| vec![span(*a, *b)]).collect());

    push(&mut out, "phonetics", &["at", "reading"],
        s.phonetics.iter().map(|(p, r)| vec![p.a1(), r.clone()]).collect());

    // **図形は縦長の (名前, 項目, 値)。** 持ち物が 19 あるので横には並べません。
    // 名前は場所(`D5`)です — 図形そのものに名前が無いので、置き場で呼びます
    let mut shapes: Vec<Vec<String>> = Vec::new();
    // Both the shapes read and the ones added here; they read back as read
    for sp in s.shapes.iter().chain(s.shapes_new.iter()) {
        let at = sp.at.a1();
        for (item, v) in shape::to_rows(sp) {
            shapes.push(vec![at.clone(), item.to_string(), v]);
        }
    }
    push(&mut out, "shapes", &["shape", "item", "value"], shapes);

    // **Image data is written to a file next to this one.** Binary data does not
    // fit in adoc. The name is derived from the sheet name and a number, so the
    // model does not need a field for the path.
    // The cut and the turn stand in a column that is there only when a picture has them
    let looks = s.images.iter().chain(s.images_new.iter()).any(|im| im.look != Default::default());
    let heads: &[&str] = &["file", "at", "dx", "dy", "width", "height", "look"];
    push(&mut out, "images", &heads[..if looks { 7 } else { 6 }],
        s.images.iter().chain(s.images_new.iter()).enumerate().map(|(i, im)| vec![
            if im.file.is_empty() { image_file(&s.name, i, &im.data) } else { im.file.clone() },
            im.at.a1(),
            n2(im.dx_px), n2(im.dy_px), n2(im.width_px), n2(im.height_px),
            picture_look(&im.look),
        ].into_iter().take(if looks { 7 } else { 6 }).collect()).collect());

    out
}

/// The name a picture that has none gets: `images/<sheet>-<number>.<extension>`
fn image_file(sheet: &str, nth: usize, data: &[u8]) -> String {
    format!("images/{}-{}.{}", safe_name(sheet), nth + 1, crate::adoc::image_ext(data))
}

/// ファイル名に使えない字を `_` にする(どの OS でも通る形)。`%` は読むときに
/// URL の書き方として解かれるので、これも `_` にします
fn safe_name(s: &str) -> String {
    s.chars().map(|c| if "\\/:*?\"<>|%".contains(c) { '_' } else { c }).collect()
}

fn n2(v: f32) -> String {
    if (v - v.round()).abs() < 0.0005 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v}")
    }
}

/// The cut and the turn of a picture in words: `rot=270 crop=0,0,0.8,0 flip=h,v no-print`
fn picture_look(l: &book::PictureLook) -> String {
    let mut out = Vec::new();
    if l.rot != 0.0 {
        out.push(format!("rot={}", l.rot));
    }
    if l.crop != [0.0; 4] {
        out.push(format!("crop={}", l.crop.map(|v| v.to_string()).join(",")));
    }
    match (l.flip_h, l.flip_v) {
        (true, true) => out.push("flip=h,v".into()),
        (true, false) => out.push("flip=h".into()),
        (false, true) => out.push("flip=v".into()),
        _ => {}
    }
    if l.no_print {
        out.push("no-print".into());
    }
    out.join(" ")
}

fn read_picture_look(t: &str) -> book::PictureLook {
    let mut l = book::PictureLook::default();
    for w in t.split_whitespace() {
        match w.split_once('=').unwrap_or((w, "")) {
            ("rot", v) => l.rot = v.parse().ok().filter(|v: &f32| v.is_finite()).unwrap_or(0.0),
            ("crop", v) => {
                for (to, v) in l.crop.iter_mut().zip(v.split(',')) {
                    *to = v.parse().ok().filter(|v: &f32| v.is_finite()).unwrap_or(0.0);
                }
            }
            ("flip", v) => (l.flip_h, l.flip_v) = (v.contains('h'), v.contains('v')),
            ("no-print", _) => l.no_print = true,
            _ => {}
        }
    }
    l
}

/// **Reads the pictures that the `[.images]` tables of a `.sheet.adoc` name**, from `dir`, the
/// folder of the file, with the rules of documents ([`crate::adoc::read_named_picture`]) and
/// only from that folder and below it. A picture that cannot be read keeps its path and its
/// place and has no data; the return value is one note for each.
pub fn load_images(book: &mut book::Book, dir: &std::path::Path) -> Vec<String> {
    use crate::adoc::{read_named_picture, ImageFrom, NotRead, IMAGE_FILE_MAX};
    let mut notes = Vec::new();
    for s in &mut book.sheets {
        for im in s.images.iter_mut().filter(|im| im.data.is_empty() && !im.file.is_empty()) {
            let src = &im.file;
            let note = match read_named_picture(src, dir, ImageFrom::Folder, IMAGE_FILE_MAX) {
                Ok(bytes) if book::image_format(&bytes).is_some() => {
                    im.data = bytes;
                    continue;
                }
                Ok(_) => format!("この形式の絵は表示できません: {src}"),
                Err(NotRead::Web) => format!("Web の絵は読み込みません: {src}"),
                Err(NotRead::Data) => "data: の絵は読み込みません".to_string(),
                Err(NotRead::Outside | NotRead::Server) => format!("ブックのフォルダーの外の絵は読み込みません: {src}"),
                Err(NotRead::Io(e)) => format!("絵を読み込めません: {src}({e})"),
                Err(NotRead::NotFile) => format!("ファイルではないので読み込みません: {src}"),
                Err(NotRead::TooLarge) => format!("絵のファイルが大きすぎます({} MB まで): {src}", IMAGE_FILE_MAX >> 20),
            };
            notes.push(note);
        }
    }
    notes
}

/// **Writes the picture files of a `.sheet.adoc` into `dir`, before the text is written.**
///
/// A picture keeps its name. It gets a free one when it has none, when its name leads out of
/// the folder, or when a file of that name holds something else: no file is written over. A
/// file that already holds the picture is left as it is. A picture without data keeps its
/// path and nothing is written for it. The files of pictures that are no longer in the book
/// stay.
pub fn save_images(book: &mut book::Book, dir: &std::path::Path) -> Result<(), String> {
    use crate::adoc::{image_reach, percent_decode, ImageReach};
    use std::collections::HashMap;
    // What each name (decoded) is taken by in this save; None for a picture without data
    let mut taken: HashMap<String, Option<Vec<u8>>> = HashMap::new();
    // Whether the picture `data` can have the file `name`
    fn fits(taken: &HashMap<String, Option<Vec<u8>>>, dir: &std::path::Path, name: &str, data: &[u8]) -> bool {
        if let Some(t) = taken.get(name) {
            return t.as_deref() == Some(data);
        }
        let path = dir.join(name);
        match std::fs::symlink_metadata(&path) {
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
            Ok(_) => std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() == data.len() as u64)
                && std::fs::read(&path).is_ok_and(|b| b == data),
        }
    }
    let all = |s: &book::Sheet| s.images.len() + s.images_new.len();
    for im in book.sheets.iter().flat_map(|s| s.images.iter().chain(&s.images_new)) {
        if im.data.is_empty() && !im.file.is_empty() {
            taken.insert(percent_decode(&im.file), None);
        }
    }
    // The pictures that keep their names come first, so that a new name never takes one
    let mut unnamed = Vec::new();
    for (si, s) in book.sheets.iter().enumerate() {
        for i in 0..all(s) {
            let Some(im) = s.images.iter().chain(&s.images_new).nth(i) else { continue };
            if im.data.is_empty() {
                continue;
            }
            let name = percent_decode(&im.file);
            if !name.is_empty() && image_reach(&name, &dir.to_string_lossy()) == ImageReach::Inside && fits(&taken, dir, &name, &im.data) {
                taken.insert(name, Some(im.data.clone()));
            } else {
                unnamed.push((si, i));
            }
        }
    }
    for (si, i) in unnamed {
        let s = &mut book.sheets[si];
        let sheet = s.name.clone();
        let Some(im) = s.images.iter_mut().chain(&mut s.images_new).nth(i) else { continue };
        let mut nth = i;
        let name = loop {
            let name = image_file(&sheet, nth, &im.data);
            if fits(&taken, dir, &name, &im.data) {
                break name;
            }
            nth += 1;
        };
        taken.insert(name.clone(), Some(im.data.clone()));
        im.file = name;
    }
    for (name, data) in taken {
        let Some(data) = data else { continue };
        let to = dir.join(&name);
        if to.exists() {
            continue;
        }
        let fail = |e: std::io::Error| format!("{}: 書けない: {e}", to.display());
        if let Some(p) = to.parent() {
            std::fs::create_dir_all(p).map_err(fail)?;
        }
        // create_new: never over a file, never through a link
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&to).map_err(fail)?;
        std::io::Write::write_all(&mut f, &data).map_err(fail)?;
    }
    Ok(())
}

/// 役割の印の付いた表をシートへ入れる。**知らない役割は黙って飛ばします**
/// (先の版が足した印を、古い版が落とさないためです)。
pub fn take(role: &str, sheet_name: &str, rows: &[Vec<String>], s: &mut Sheet) {
    if s.name != sheet_name {
        return;
    }
    fn g(r: &[String], i: usize) -> &str {
        r.get(i).map(|x| x.trim()).unwrap_or("")
    }
    match role {
        "hidden" => {
            for r in rows {
                match g(r, 0) {
                    "row" => {
                        if let Ok(n) = g(r, 1).parse::<u32>() {
                            if n > 0 {
                                s.row_hidden.insert(n - 1);
                            }
                        }
                    }
                    "column" => {
                        if let Some(c) = col_index(g(r, 1)) {
                            s.col_hidden.insert(c);
                        }
                    }
                    _ => {}
                }
            }
        }
        "tables" => {
            // **明示の指定が正です。** シートの表に見出しの行があると
            // `to_sheet` が定義を1つ作ります。こちらの表があるときは
            // そちらが正しいので、作った分を捨てます(2026-08-26)
            s.tables.clear();
            for r in rows {
                let Some((a, b)) = read_span(g(r, 1)) else { continue };
                s.tables.push(TableDef {
                    name: g(r, 0).into(), a, b,
                    style: (!g(r, 2).is_empty()).then(|| g(r, 2).to_string()),
                    header: on(g(r, 3)), totals: on(g(r, 4)),
                    banded_rows: on(g(r, 5)), banded_cols: on(g(r, 6)),
                    first_col: on(g(r, 7)), last_col: on(g(r, 8)), filter: on(g(r, 9)),
                    col_names: split_names(g(r, 10)), ..Default::default()
                });
            }
        }
        "arrays" => {
            for r in rows {
                if let Some((a, b)) = read_span(g(r, 0)) {
                    if b.row >= a.row && b.col >= a.col {
                        s.cse.insert(a, (b.row - a.row + 1, b.col - a.col + 1));
                    }
                }
            }
        }
        "names" => {
            for r in rows {
                s.names.push(DefinedName {
                    name: g(r, 0).into(), range: g(r, 1).into(), scoped: on(g(r, 2)),
                });
            }
        }
        "links" => {
            for r in rows {
                if let Some(p) = Pos::parse(g(r, 0)) {
                    s.links.insert(p, g(r, 1).to_string());
                }
            }
        }
        "comments" => {
            for r in rows {
                let Some(at) = Pos::parse(g(r, 0)) else { continue };
                let t = s.comments.entry(at).or_default();
                t.done = on(g(r, 4));
                // The text is taken as written, with its spaces and lines
                t.entries.push(book::CommentEntry {
                    who: g(r, 1).into(),
                    when: g(r, 2).into(),
                    text: r.get(3).cloned().unwrap_or_default(),
                });
            }
        }
        "conditional-format" => {
            for r in rows {
                let Some(range) = read_span(g(r, 0)) else { continue };
                let Some(kind) = read_cond_kind(g(r, 1)) else { continue };
                s.cond.push(CondRule { range, kind, look: read_cond_look(g(r, 2)) });
            }
        }
        "validations" => {
            for r in rows {
                let Some(range) = read_span(g(r, 0)) else { continue };
                let input = (!g(r, 5).is_empty() || !g(r, 6).is_empty())
                    .then(|| (g(r, 5).to_string(), g(r, 6).to_string()));
                let error = (!g(r, 7).is_empty() || !g(r, 8).is_empty() || !g(r, 9).is_empty())
                    .then(|| (g(r, 7).to_string(), g(r, 8).to_string(), g(r, 9).to_string()));
                s.validations.push(Validation {
                    range, kind: g(r, 1).into(), op: g(r, 2).into(),
                    formula: g(r, 3).into(), formula2: g(r, 4).into(),
                    input_msg: input, error_msg: error,
                    allow_blank: on(g(r, 10)), hide_arrow: on(g(r, 11)),
                });
            }
        }
        "scenarios" => {
            for r in rows {
                let cells = g(r, 2)
                    .split_whitespace()
                    .filter_map(|x| {
                        let (at, v) = x.split_once('=')?;
                        Some((Pos::parse(at)?, v.to_string()))
                    })
                    .collect();
                s.scenarios.push(Scenario { name: g(r, 0).into(), comment: g(r, 1).into(), cells });
            }
        }
        "print-areas" => {
            for r in rows {
                if let Some(sp) = read_span(g(r, 0)) {
                    s.print_areas.push(sp);
                }
            }
        }
        "phonetics" => {
            for r in rows {
                if let Some(p) = Pos::parse(g(r, 0)) {
                    s.phonetics.insert(p, g(r, 1).to_string());
                }
            }
        }
        "shapes" => {
            // 同じ名前の行をまとめてから1つの図形にします
            let mut by_name: Vec<(String, Vec<(String, String)>)> = Vec::new();
            for r in rows {
                let name = g(r, 0).to_string();
                if name.is_empty() {
                    continue;
                }
                let item = (g(r, 1).to_string(), g(r, 2).to_string());
                match by_name.iter_mut().find(|(n, _)| *n == name) {
                    Some((_, v)) => v.push(item),
                    None => by_name.push((name, vec![item])),
                }
            }
            for (_, items) in by_name {
                s.shapes.push(shape::from_rows(&items));
            }
        }
        "images" => {
            // **The contents live in a file next to this one.** All we keep here is the
            // path, the place and the size; [`load_images`] reads the data from the path.
            for r in rows {
                let Some(at) = Pos::parse(g(r, 1)) else { continue };
                s.images.push(book::SheetImage {
                    file: g(r, 0).to_string(),
                    look: read_picture_look(g(r, 6)),
                    at,
                    dx_px: g(r, 2).parse().unwrap_or(0.0),
                    dy_px: g(r, 3).parse().unwrap_or(0.0),
                    width_px: g(r, 4).parse().unwrap_or(0.0),
                    height_px: g(r, 5).parse().unwrap_or(0.0),
                    data: Vec::new(),
                    z: 0,
                });
            }
        }
        "columns" => {
            // The columns of a large table, with no rows: the Parquet file brings the rows
            // later. `take` has no way to report, so a type word it does not know is taken
            // as text (the file's own type wins when the file is read), and a list of columns
            // that cannot make a table (names empty or repeated) leaves the sheet as it is.
            let specs: Vec<book::ColumnSpec> = rows
                .iter()
                .map(|r| {
                    let values = match g(r, 1) {
                        "number" => book::ColumnValues::Number(Vec::new()),
                        "logical" => book::ColumnValues::Logical(Vec::new()),
                        _ => book::ColumnValues::Text(Vec::new()),
                    };
                    let mut spec = book::ColumnSpec::new(g(r, 0), values);
                    // As written: its spaces are part of it
                    if let Some(f) = r.get(2).filter(|f| !f.is_empty()) {
                        spec.fmt.number_format = Some(f.clone());
                    }
                    spec
                })
                .collect();
            if let Ok(t) = book::DataTable::from_columns(specs) {
                s.set_data(t);
            }
        }
        _ => {}
    }
}

/// The word that the `[.columns]` table uses for the type of a column
fn column_kind_word(k: book::ColumnKind) -> &'static str {
    match k {
        book::ColumnKind::Number => "number",
        book::ColumnKind::Text => "text",
        book::ColumnKind::Logical => "logical",
    }
}

/// 文書から、役割の印の付いた表を取り出してシートへ入れる。
pub fn take_all(doc: &Document, sheets: &mut [Sheet]) {
    for b in &doc.blocks {
        let Block::Table(t) = b else { continue };
        let Some(role) = t.role.as_deref() else { continue };
        let Some(name) = t.title.as_deref() else { continue };
        let rows = t.text_rows();
        let body = if t.header_row && !rows.is_empty() { &rows[1..] } else { &rows[..] };
        for s in sheets.iter_mut() {
            take(role, name, body, s);
        }
    }
}

// ---------- 字にする / 字から読む ----------

fn table(role: &str, title: &str, head: &[&str], rows: Vec<Vec<String>>) -> Table {
    let cell = |s: &str| Cellbox {
        paragraphs: Document::plain(s).paragraphs().cloned().collect(),
        ..Default::default()
    };
    let mut t = Table {
        role: Some(role.to_string()),
        title: Some(title.to_string()),
        header_row: true,
        rows: vec![head.iter().map(|h| cell(h)).collect()],
        ..Default::default()
    };
    for r in rows {
        t.rows.push(r.iter().map(|x| cell(x)).collect());
    }
    t
}

fn yes(b: bool) -> String {
    b.to_string()
}

fn on(s: &str) -> bool {
    s.eq_ignore_ascii_case("true")
}

fn span(a: Pos, b: Pos) -> String {
    if a == b { a.a1() } else { format!("{}:{}", a.a1(), b.a1()) }
}

fn read_span(s: &str) -> Option<(Pos, Pos)> {
    match s.split_once(':') {
        Some((a, b)) => Some((Pos::parse(a.trim())?, Pos::parse(b.trim())?)),
        None => {
            let p = Pos::parse(s.trim())?;
            Some((p, p))
        }
    }
}

fn col_name(c: u32) -> String {
    let a1 = Pos::new(0, c).a1();
    a1.trim_end_matches(|ch: char| ch.is_ascii_digit()).to_string()
}

fn col_index(s: &str) -> Option<u32> {
    let s = s.trim();
    (!s.is_empty() && s.chars().all(|c| c.is_ascii_alphabetic()))
        .then(|| Pos::parse(&format!("{s}1")).map(|p| p.col))
        .flatten()
}

/// 条件の種類。**原文をそのまま持てる形**にします — 知らない種類を
/// 黙って落とさないためです。
fn cond_kind(k: &CondKind) -> String {
    match k {
        CondKind::Cmp(op, v) => format!("cmp {} {v}", cond_op(*op)),
        CondKind::Cell(op, f) => format!("cmp {} {f}", cond_op(*op)),
        CondKind::Between(a, b, inside) => format!("between {a} {b} {inside}"),
        CondKind::Text(s) => format!("text {s}"),
        CondKind::Dup(b) => format!("dup {b}"),
        CondKind::Top(n, bottom) => format!("top {n} {bottom}"),
        CondKind::Avg(above) => format!("avg {above}"),
        CondKind::Bar(s) => format!("bar {s}"),
        CondKind::Scale(a, b, c) => {
            format!("scale {a} {} {c}", b.clone().unwrap_or_else(|| "-".into()))
        }
        CondKind::Icons(s) => format!("icons {s}"),
        // "graded <kind>:<value>|<kind>:<value>… <the bar or scale line>"
        CondKind::Graded(base, vos) => format!(
            "graded {} {}",
            vos.iter().map(|v| format!("{}{}:{}", if v.gte { "" } else { "!" }, v.kind.as_xlsx(), v.val.replace(' ', "\\s"))).collect::<Vec<_>>().join("|"),
            cond_kind(base)
        ),
        CondKind::Formula(s) => format!("formula {s}"),
        CondKind::More(m) => match m {
            CondMore::Begins(t) => format!("more begins {t}"),
            CondMore::Ends(t) => format!("more ends {t}"),
            CondMore::NotContains(t) => format!("more notcontains {t}"),
            CondMore::Blanks(b) => format!("more blanks {b}"),
            CondMore::Errors(b) => format!("more errors {b}"),
            CondMore::Period(p) => format!("more period {}", p.as_xlsx()),
            CondMore::TopPercent(n, bottom) => format!("more toppercent {n} {bottom}"),
            CondMore::AvgEx { below, equal, std } => format!("more avgex {below} {equal} {std}"),
        },
    }
}

fn read_cond_kind(s: &str) -> Option<CondKind> {
    let mut it = s.splitn(2, ' ');
    let head = it.next()?;
    let rest = it.next().unwrap_or("");
    let w: Vec<&str> = rest.split_whitespace().collect();
    Some(match head {
        "cmp" => {
            // A value that is no number is a formula (a text in quotes, a reference)
            let (op, v) = rest.split_once(' ')?;
            let v = v.trim();
            match v.parse() {
                Ok(x) => CondKind::Cmp(read_cond_op(op), x),
                Err(_) => CondKind::Cell(read_cond_op(op), v.to_string()),
            }
        }
        "between" => CondKind::Between(
            w.first()?.parse().ok()?, w.get(1)?.parse().ok()?, on(w.get(2).copied().unwrap_or("true"))),
        "text" => CondKind::Text(rest.to_string()),
        "dup" => CondKind::Dup(on(rest.trim())),
        "top" => CondKind::Top(w.first()?.parse().ok()?, on(w.get(1).copied().unwrap_or("false"))),
        "avg" => CondKind::Avg(on(rest.trim())),
        "bar" => CondKind::Bar(rest.to_string()),
        "scale" => CondKind::Scale(
            w.first()?.to_string(),
            match w.get(1) {
                Some(&"-") | None => None,
                Some(x) => Some(x.to_string()),
            },
            w.get(2)?.to_string()),
        "icons" => CondKind::Icons(rest.to_string()),
        "graded" => {
            let (vs, base) = rest.split_once(' ')?;
            let vos = vs.split('|').map(|v| {
                let (k, val) = v.split_once(':')?;
                let (gte, k) = match k.strip_prefix('!') { Some(k) => (false, k), None => (true, k) };
                Some(book::CondVo { kind: book::CondVoKind::from_xlsx(k)?, val: val.replace("\\s", " "), gte })
            }).collect::<Option<Vec<_>>>()?;
            CondKind::Graded(Box::new(read_cond_kind(base)?), vos)
        }
        "formula" => CondKind::Formula(rest.to_string()),
        "more" => {
            let (kind, arg) = rest.split_once(' ').unwrap_or((rest, ""));
            let a: Vec<&str> = arg.split_whitespace().collect();
            CondKind::More(match kind {
                "begins" => CondMore::Begins(arg.to_string()),
                "ends" => CondMore::Ends(arg.to_string()),
                "notcontains" => CondMore::NotContains(arg.to_string()),
                "blanks" => CondMore::Blanks(on(arg.trim())),
                "errors" => CondMore::Errors(on(arg.trim())),
                "period" => CondMore::Period(CondPeriod::from_xlsx(arg.trim())?),
                "toppercent" => CondMore::TopPercent(a.first()?.parse().ok()?, on(a.get(1).copied().unwrap_or("false"))),
                "avgex" => CondMore::AvgEx {
                    below: on(a.first().copied().unwrap_or("false")),
                    equal: on(a.get(1).copied().unwrap_or("false")),
                    std: a.get(2).and_then(|x| x.parse().ok()).unwrap_or(0),
                },
                _ => return None,
            })
        }
        _ => return None,
    })
}

const COND_OPS: &[(CondOp, &str)] = &[
    (CondOp::Gt, "gt"), (CondOp::Lt, "lt"), (CondOp::Eq, "eq"),
    (CondOp::Ge, "ge"), (CondOp::Le, "le"), (CondOp::Ne, "ne"),
];

fn cond_op(o: CondOp) -> &'static str {
    COND_OPS.iter().find(|(k, _)| *k == o).map(|(_, v)| *v).unwrap_or("eq")
}

fn read_cond_op(s: &str) -> CondOp {
    COND_OPS.iter().find(|(_, v)| *v == s).map(|(k, _)| *k).unwrap_or(CondOp::Eq)
}

const COND_SIDES: [&str; 4] = ["top", "bottom", "left", "right"];

/// 掛ける見た目。**三択(入・切・言わない)**なので、言わない物は書きません
fn cond_look(l: &CondLook) -> String {
    let mut out: Vec<String> = Vec::new();
    for (name, v) in [("bold", l.bold), ("italic", l.italic), ("strike", l.strike)] {
        if let Some(b) = v {
            out.push(format!("{name}={b}"));
        }
    }
    for (name, v) in [("color", &l.color), ("fill", &l.fill)] {
        if let Some(x) = v {
            out.push(format!("{name}={x}"));
        }
    }
    if let Some((pattern, c)) = &l.hatch {
        out.push(format!("hatch={pattern}/{c}"));
    }
    for (name, e) in COND_SIDES.iter().zip(l.edges) {
        match e {
            None => {}
            Some(e) if !e.on => out.push(format!("{name}=none")),
            Some(e) => {
                let c = e.color.map_or(String::new(), |c| format!("/{c:06X}"));
                out.push(format!("{name}={}{c}", e.style.xlsx()));
            }
        }
    }
    if let Some(code) = &l.number_format {
        // Words are parted by blanks and the cells of the table by `|`
        let code = code.replace('%', "%25").replace(' ', "%20").replace('|', "%7C");
        out.push(format!("format={code}"));
    }
    if l.opts != book::CondOpts::default() {
        out.push(format!("opts={}", cond_opts(&l.opts)));
    }
    out.join(" ")
}

/// The options of a bar or an icon set as one word: names and `name:value` joined by commas
fn cond_opts(o: &book::CondOpts) -> String {
    let mut w: Vec<String> = Vec::new();
    for (on, name) in [(o.hide_value, "hide"), (o.reverse, "rev"), (o.not_percent, "nopct"), (o.stop, "stop")] {
        if on {
            w.push(name.into());
        }
    }
    if let Some(v) = o.min_len {
        w.push(format!("min:{v}"));
    }
    if let Some(v) = o.max_len {
        w.push(format!("max:{v}"));
    }
    if o.x14.is_some() {
        w.push("x14".into());
    }
    for (set, i) in &o.icons {
        w.push(format!("icon:{set}/{i}"));
    }
    if let Some(b) = &o.bar {
        w.push("bar".into());
        for (on, name) in [(b.solid, "solid"), (b.border, "border"), (b.neg_same_fill, "nsf"), (b.neg_border_own, "nbo")] {
            if on {
                w.push(name.into());
            }
        }
        for (v, name) in [
            (&b.border_color, "bc"), (&b.neg_fill, "nf"), (&b.neg_border_color, "nb"),
            (&b.axis, "ax"), (&b.axis_color, "ac"), (&b.direction, "dir"),
        ] {
            if let Some(v) = v {
                w.push(format!("{name}:{v}"));
            }
        }
    }
    w.join(",")
}

fn read_cond_opts(s: &str) -> book::CondOpts {
    let mut o = book::CondOpts::default();
    let mut b: Option<book::BarExt> = None;
    for w in s.split(',') {
        let (k, v) = w.split_once(':').map_or((w, None), |(k, v)| (k, Some(v.to_string())));
        match k {
            "hide" => o.hide_value = true,
            "rev" => o.reverse = true,
            "nopct" => o.not_percent = true,
            "stop" => o.stop = true,
            "x14" => o.x14 = Some(String::new()),
            "icon" => o.icons.extend(v.and_then(|v| v.split_once('/').and_then(|(s, i)| Some((s.to_string(), i.parse().ok()?))))),
            "min" => o.min_len = v.and_then(|v| v.parse().ok()),
            "max" => o.max_len = v.and_then(|v| v.parse().ok()),
            "bar" => b = Some(book::BarExt::default()),
            _ => {
                let Some(b) = b.as_mut() else { continue };
                match k {
                    "solid" => b.solid = true,
                    "border" => b.border = true,
                    "nsf" => b.neg_same_fill = true,
                    "nbo" => b.neg_border_own = true,
                    "bc" => b.border_color = v,
                    "nf" => b.neg_fill = v,
                    "nb" => b.neg_border_color = v,
                    "ax" => b.axis = v,
                    "ac" => b.axis_color = v,
                    "dir" => b.direction = v,
                    _ => {}
                }
            }
        }
    }
    o.bar = b.map(Box::new);
    o
}

fn read_cond_look(s: &str) -> CondLook {
    let mut l = CondLook::default();
    for part in s.split_whitespace() {
        let Some((k, v)) = part.split_once('=') else { continue };
        match k {
            "bold" => l.bold = Some(on(v)),
            "italic" => l.italic = Some(on(v)),
            "strike" => l.strike = Some(on(v)),
            "color" => l.color = Some(v.to_string()),
            "fill" => l.fill = Some(v.to_string()),
            "hatch" => l.hatch = v.split_once('/').map(|(p, c)| (p.to_string(), c.to_string())),
            "format" => l.number_format = Some(v.replace("%7C", "|").replace("%20", " ").replace("%25", "%")),
            "opts" => l.opts = read_cond_opts(v),
            _ => {
                let Some(i) = COND_SIDES.iter().position(|s| *s == k) else { continue };
                let (style, c) = v.split_once('/').map_or((v, None), |(s, c)| (s, u32::from_str_radix(c, 16).ok()));
                l.edges[i] = Some(match style {
                    "none" => book::Edge::OFF,
                    s => book::Edge::line(book::BStyle::from_xlsx(s), c),
                });
            }
        }
    }
    l
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::holes::filled_sheet;

    /// A large-table sheet with a column of each kind
    fn data_sheet() -> Sheet {
        let mut s = Sheet::new("大表");
        let mut amount = book::ColumnSpec::new("金額", book::ColumnValues::Number(vec![Some(1.0)]));
        amount.fmt.number_format = Some("#,##0".into());
        s.set_data(
            book::DataTable::from_columns(vec![
                amount,
                book::ColumnSpec::new("品名", book::ColumnValues::Text(vec![None])),
                book::ColumnSpec::new("済", book::ColumnValues::Logical(vec![None])),
            ])
            .unwrap(),
        );
        s
    }

    #[test]
    fn the_columns_role_gives_a_large_table_its_empty_columns_back() {
        let s = data_sheet();
        let ts = tables_of(&s);
        assert!(ts.iter().all(|t| t.role.as_deref() != Some("tables")), "the table definition is not written");
        let t = ts.iter().find(|t| t.role.as_deref() == Some("columns")).expect("columns");
        let rows: Vec<Vec<String>> = t.text_rows()[1..].to_vec();
        assert_eq!(rows[0], ["金額", "number", "#,##0"]);
        assert_eq!(rows[2], ["済", "logical", ""]);
        let mut back = Sheet::new("大表");
        take("columns", "大表", &rows, &mut back);
        let d = back.data.as_ref().expect("data");
        assert_eq!((d.rows(), d.cols()), (0, 3));
        assert_eq!(d.kind(1), Some(book::ColumnKind::Text));
        assert_eq!(d.kind(2), Some(book::ColumnKind::Logical));
        assert_eq!(d.format(0).and_then(|f| f.number_format.as_deref()), Some("#,##0"));
        assert_eq!(d.format(1).and_then(|f| f.number_format.as_deref()), None);
        assert_eq!(back.tables.len(), 1);
    }

    /// **役割の印と読み手が揃っているか。**
    ///
    /// [`ROLES`] に足して [`take`] に枝を足し忘れると、書いた物が読めません。
    /// 逆に枝だけ足すと、書き手が作らないので死んだ枝になります。
    #[test]
    fn the_cut_and_the_turn_of_a_picture_come_back() {
        for l in [
            book::PictureLook::default(),
            book::PictureLook { rot: 270.0, flip_h: true, flip_v: true, crop: [0.0, 0.25, 0.80686, 0.0], no_print: true },
            book::PictureLook { flip_v: true, ..Default::default() },
        ] {
            assert_eq!(read_picture_look(&picture_look(&l)), l);
        }
    }

    #[test]
    fn every_role_is_handled() {
        let s = filled_sheet("売上台帳");
        let mut 書いた: Vec<String> =
            tables_of(&s).iter().filter_map(|t| t.role.clone()).collect();
        // The roles that only a large-table sheet writes
        書いた.extend(tables_of(&data_sheet()).iter().filter_map(|t| t.role.clone()));
        for r in ROLES {
            assert!(
                書いた.iter().any(|x| x == r),
                "役割「{r}」を ROLES に書いたのに、書き手が作りません"
            );
        }
        for r in &書いた {
            assert!(ROLES.contains(&r.as_str()), "書き手が作る役割「{r}」が ROLES に無い");
        }
    }

    /// **役割の名前は英語の識別子。** 書式の一部なので訳しません
    /// (2026-08-26 発注者)。
    #[test]
    fn the_role_names_are_ascii() {
        for r in ROLES {
            assert!(
                r.chars().all(|c| c.is_ascii_lowercase() || c == '-'),
                "役割「{r}」に英小文字とハイフン以外が入っています"
            );
        }
    }

    /// 列の見出しも英語です。**利用者が直接書く物ではない**ためです。
    #[test]
    fn the_column_headings_are_ascii() {
        let s = filled_sheet("売上台帳");
        for t in tables_of(&s).into_iter().chain(tables_of(&data_sheet())) {
            for c in &t.rows[0] {
                let h = crate::paras_text(&c.paragraphs);
                assert!(
                    h.is_ascii(),
                    "役割 {:?} の見出し「{h}」が英語ではありません",
                    t.role
                );
            }
        }
    }
}

#[cfg(test)]
mod icon_point_tests {
    use super::*;
    use book::{CondVo, CondVoKind as K};

    #[test]
    fn the_points_of_an_icon_set_survive_the_meta_text() {
        let mut strict = CondVo::new(K::Num, "50");
        strict.gte = false;
        let k = CondKind::Icons("4Arrows".into())
            .with_vos(vec![CondVo::new(K::Percent, "0"), CondVo::new(K::Num, "25"), strict, CondVo::new(K::Formula, "$B$1 + 1")]);
        let text = cond_kind(&k);
        assert_eq!(read_cond_kind(&text), Some(k));
    }

    #[test]
    fn the_look_of_a_rule_survives_the_meta_text() {
        use book::{BStyle, Edge};
        let look = CondLook {
            fill: Some("FFFF00".into()),
            edges: [Some(Edge::line(BStyle::Dashed, Some(0x00C000))), None, Some(Edge::OFF), Some(Edge::line(BStyle::Thin, None))],
            number_format: Some("0% |\"a b\"".into()),
            hatch: Some(("lightUp".into(), "112233".into())),
            ..Default::default()
        };
        assert_eq!(read_cond_look(&cond_look(&look)), look);
    }

    #[test]
    fn the_options_of_a_bar_and_an_icon_set_survive_the_meta_text() {
        let o = book::CondOpts {
            hide_value: true,
            reverse: true,
            not_percent: true,
            stop: true,
            x14_id: None,
            x14: Some(String::new()),
            icons: vec![("3Flags".into(), 0), ("NoIcons".into(), 0)],
            min_len: Some(0),
            max_len: Some(100),
            bar: Some(Box::new(book::BarExt {
                solid: true,
                border: true,
                border_color: Some("0070C0".into()),
                neg_fill: Some("FF0000".into()),
                neg_border_color: Some("C00000".into()),
                neg_same_fill: true,
                neg_border_own: true,
                axis: Some("middle".into()),
                axis_color: Some("000000".into()),
                direction: Some("rightToLeft".into()),
            })),
        };
        let look = CondLook { fill: Some("FFFFFF".into()), opts: o, ..Default::default() };
        assert_eq!(read_cond_look(&cond_look(&look)), look);
    }
}
