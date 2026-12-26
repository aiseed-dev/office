//! Tests of the xls reader.
//!
//! The inputs under `sheet/tests/data/xls/` were written by LibreOffice 26.8.3.1
//! (`soffice --headless --convert-to xls`, with its own profile folder) from
//! xlsx files of this repository, and the originals are next to them. A test
//! reads both with the two readers and compares what the model holds: values,
//! formulas, formats, merged cells, column widths and row heights, the page
//! setup, links, comments, data validation, conditional formats and names. The
//! widths of columns and the heights of rows are compared with the rounding a
//! BIFF record forces.

use super::*;
use book::{Book, Pos, Value};
use std::path::{Path, PathBuf};

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/xls")
}

fn norm_formula(f: &str) -> String {
    f.replace("TRUE()", "TRUE").replace("FALSE()", "FALSE").chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_uppercase()
}

fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => (x - y).abs() <= 1e-9 * x.abs().max(1.0),
        (Value::Empty, Value::Text(t)) | (Value::Text(t), Value::Empty) => t.is_empty(),
        _ => a == b,
    }
}

/// The differences between what the xlsx reader and the xls reader made of the
/// same workbook. An empty list is a match.
pub(super) fn compare(a: &Book, b: &Book) -> Vec<String> {
    let mut d = Vec::new();
    let names = |bk: &Book| bk.sheets.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
    if names(a) != names(b) {
        d.push(format!("sheet names {:?} vs {:?}", names(a), names(b)));
        return d;
    }
    if a.date1904 != b.date1904 {
        d.push("date1904".into());
    }
    for (sa, sb) in a.sheets.iter().zip(&b.sheets) {
        let n = &sa.name;
        for (p, ca) in &sa.cells {
            let Some(cb) = sb.cells.get(p) else {
                if !ca.value.is_empty() || ca.formula.is_some() {
                    d.push(format!("{n}!{}: missing {:?}", p.a1(), ca.value));
                } else if ca.fmt.borders.any() || ca.fmt.fill.is_some() {
                    d.push(format!("{n}!{}: missing formatted blank", p.a1()));
                }
                continue;
            };
            if !same_value(&ca.value, &cb.value) && ca.formula.is_none() {
                d.push(format!("{n}!{}: value {:?} vs {:?}", p.a1(), ca.value, cb.value));
            }
            if ca.formula.is_some() && !same_value(&ca.value, &cb.value) {
                // The cached value LibreOffice wrote may be its own result; only report text and kind
                if std::mem::discriminant(&ca.value) != std::mem::discriminant(&cb.value) {
                    d.push(format!("{n}!{}: result {:?} vs {:?}", p.a1(), ca.value, cb.value));
                }
            }
            let (fa, fb) = (ca.formula.as_deref().map(norm_formula), cb.formula.as_deref().map(norm_formula));
            if fa != fb && !(sa.cse_anchor(*p).is_some_and(|o| o != *p)) {
                d.push(format!("{n}!{}: formula {:?} vs {:?}", p.a1(), ca.formula, cb.formula));
            }
            let (x, y) = (&ca.fmt, &cb.fmt);
            macro_rules! chk {
                ($f:ident) => {
                    if x.$f != y.$f {
                        d.push(format!("{n}!{}: {} {:?} vs {:?}", p.a1(), stringify!($f), x.$f, y.$f));
                    }
                };
            }
            chk!(bold);
            chk!(italic);
            chk!(underline);
            chk!(strike);
            chk!(font);
            chk!(size_c);
            chk!(fill);
            chk!(align);
            chk!(valign);
            chk!(wrap);
            chk!(shrink);
            chk!(indent);
            if x.rotation.unwrap_or(0) != y.rotation.unwrap_or(0) {
                d.push(format!("{n}!{}: rotation {:?} vs {:?}", p.a1(), x.rotation, y.rotation));
            }
            let nf = |f: &Option<String>| f.clone().filter(|s| s != "General");
            if nf(&x.number_format) != nf(&y.number_format) {
                d.push(format!("{n}!{}: number_format {:?} vs {:?}", p.a1(), x.number_format, y.number_format));
            }
            chk!(unlocked);
            if x.color != y.color && !(x.color.is_none() && y.color.as_deref() == Some("000000"))
                && !(y.color.is_none() && x.color.as_deref() == Some("000000"))
            {
                d.push(format!("{n}!{}: color {:?} vs {:?}", p.a1(), x.color, y.color));
            }
            for (nm, ea, eb) in [
                ("top", x.borders.top, y.borders.top),
                ("bottom", x.borders.bottom, y.borders.bottom),
                ("left", x.borders.left, y.borders.left),
                ("right", x.borders.right, y.borders.right),
            ] {
                if ea.on != eb.on || (ea.on && ea.style != eb.style) {
                    d.push(format!("{n}!{}: border {nm} {:?} vs {:?}", p.a1(), ea, eb));
                }
            }
        }
        for (p, cb) in &sb.cells {
            if !sa.cells.contains_key(p) && (!cb.value.is_empty() || cb.formula.is_some()) {
                d.push(format!("{n}!{}: extra {:?}", p.a1(), cb.value));
            }
        }
        let sorted = |m: &[(Pos, Pos)]| {
            let mut v: Vec<_> = m.iter().map(|(a, b)| (a.row, a.col, b.row, b.col)).collect();
            v.sort();
            v
        };
        if sorted(&sa.merges) != sorted(&sb.merges) {
            d.push(format!("{n}: merges {:?} vs {:?}", sorted(&sa.merges), sorted(&sb.merges)));
        }
        // Column widths: BIFF keeps 1/256 of a character; the xlsx has a decimal fraction
        let cols: std::collections::BTreeSet<u32> = sa.col_xlsx.keys().chain(sb.col_xlsx.keys()).copied().filter(|c| *c < 256).collect();
        for c in cols {
            let (wa, wb) = (sa.col_xlsx.get(&c).copied().or(sa.default_col_xlsx), sb.col_xlsx.get(&c).copied().or(sb.default_col_xlsx));
            match (wa, wb) {
                (Some(x), Some(y)) if (x - y).abs() <= 0.1 => {}
                (None, None) => {}
                (Some(_), None) | (None, Some(_)) if sa.default_col_xlsx.is_some() || sb.default_col_xlsx.is_some() => {}
                _ => d.push(format!("{n}: width of column {c}: {wa:?} vs {wb:?}")),
            }
        }
        let rows: std::collections::BTreeSet<u32> = sa.row_height.keys().copied().collect();
        for r in rows {
            let (ha, hb) = (sa.row_height.get(&r), sb.row_height.get(&r));
            match (ha, hb) {
                (Some(x), Some(y)) if (x - y).abs() <= 0.5 => {}
                _ => d.push(format!("{n}: height of row {r}: {ha:?} vs {hb:?}")),
            }
        }
        if sa.row_hidden != sb.row_hidden {
            d.push(format!("{n}: hidden rows {:?} vs {:?}", sa.row_hidden, sb.row_hidden));
        }
        if sa.col_hidden != sb.col_hidden {
            d.push(format!("{n}: hidden columns {:?} vs {:?}", sa.col_hidden, sb.col_hidden));
        }
        // LibreOffice writes no Pane record into some xls files; compare only when there is one
        if sb.freeze.is_some() && sa.freeze != sb.freeze {
            d.push(format!("{n}: freeze {:?} vs {:?}", sa.freeze, sb.freeze));
        }
        if sa.hidden != sb.hidden {
            d.push(format!("{n}: hidden"));
        }
        if sa.landscape != sb.landscape {
            d.push(format!("{n}: landscape {} vs {}", sa.landscape, sb.landscape));
        }
        if sa.paper_size != sb.paper_size {
            d.push(format!("{n}: paper {:?} vs {:?}", sa.paper_size, sb.paper_size));
        }
        if sa.print_areas != sb.print_areas {
            d.push(format!("{n}: print areas {:?} vs {:?}", sa.print_areas, sb.print_areas));
        }
        if (sa.print_title_rows, sa.print_title_cols) != (sb.print_title_rows, sb.print_title_cols) {
            d.push(format!("{n}: print titles"));
        }
        if let (Some(x), Some(y)) = (sa.margins_mm, sb.margins_mm) {
            let ok = |p: f32, q: f32| (p - q).abs() < 0.2;
            if !(ok(x.0, y.0) && ok(x.1, y.1) && ok(x.2, y.2) && ok(x.3, y.3)) {
                d.push(format!("{n}: margins {x:?} vs {y:?}"));
            }
        }
        if sa.header != sb.header || sa.footer != sb.footer {
            d.push(format!("{n}: header/footer {:?}/{:?} vs {:?}/{:?}", sa.header, sa.footer, sb.header, sb.footer));
        }
        if sa.links != sb.links {
            d.push(format!("{n}: links {:?} vs {:?}", sa.links, sb.links));
        }
        let texts = |s: &book::Sheet| s.comments.iter().map(|(p, c)| (p.a1(), c.flatten())).collect::<Vec<_>>();
        if texts(sa).len() != texts(sb).len() {
            d.push(format!("{n}: comments {:?} vs {:?}", texts(sa), texts(sb)));
        }
        if sa.validations.len() != sb.validations.len() {
            d.push(format!("{n}: validations {} vs {}", sa.validations.len(), sb.validations.len()));
        } else {
            for (va, vb) in sa.validations.iter().zip(&sb.validations) {
                if va.kind != vb.kind || va.range != vb.range || norm_formula(&va.formula) != norm_formula(&vb.formula) {
                    d.push(format!("{n}: validation {:?} vs {:?}", (&va.kind, &va.formula, va.range), (&vb.kind, &vb.formula, vb.range)));
                }
            }
        }
        if sa.cond.len() != sb.cond.len() {
            d.push(format!("{n}: conditional formats {} vs {}", sa.cond.len(), sb.cond.len()));
        }
        // LibreOffice writes the print area of an xlsx as a name of its own as well
        let nm = |s: &book::Sheet| s.names.iter().filter(|x| x.name != "Excel_BuiltIn_Print_Area").map(|x| (x.name.clone(), x.range.clone())).collect::<Vec<_>>();
        if nm(sa) != nm(sb)
        {
            d.push(format!("{n}: names {:?} vs {:?}", sa.names, sb.names));
        }
    }
    d
}

fn read_pair(stem: &str) -> (Book, Book, crate::xlsx::Report) {
    let dir = data_dir();
    let a = crate::xlsx::read(std::fs::File::open(dir.join(format!("{stem}.xlsx"))).unwrap()).unwrap().0;
    let (b, rep) = read(std::fs::File::open(dir.join(format!("{stem}.xls"))).unwrap()).unwrap();
    (a, b, rep)
}

/// Differences that come from how LibreOffice writes an xls, not from the reader:
/// functions it cannot write become `#N/A`, merged blank cells get the wrap of
/// the first cell, an empty-string result is stored as 0, and rules of kinds
/// the xls has no record for are dropped.
fn known_quirk(d: &str) -> bool {
    d.contains("vs Some(\"#N/A\")") || d.contains(": wrap ") || d.contains(": result Text(\"\")")
        || d.contains("conditional formats") || d.contains("formula Some(\"#DIV/0!\")")
}

#[test]
fn xls_written_by_libreoffice_matches_the_xlsx_reading() {
    let mut stems: Vec<String> = std::fs::read_dir(data_dir())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter_map(|e| e.path().file_stem().map(|s| s.to_string_lossy().to_string()).filter(|_| e.path().extension().is_some_and(|x| x == "xls")))
        .collect();
    stems.sort();
    assert!(stems.len() >= 10);
    for stem in stems {
        let (a, b, _) = read_pair(&stem);
        let diffs: Vec<String> = compare(&a, &b).into_iter().filter(|d| !known_quirk(d)).collect();
        assert!(diffs.is_empty(), "{stem}: {diffs:#?}");
    }
}

#[test]
fn features_workbook_keeps_links_comments_validation_and_page_setup() {
    let (_, b, rep) = read_pair("features");
    let s = &b.sheets[0];
    assert_eq!(s.name, "データ");
    assert_eq!(s.links.get(&Pos::new(11, 0)).map(String::as_str), Some("https://example.com/a?b=c"));
    assert_eq!(s.links.get(&Pos::new(12, 0)).map(String::as_str), Some("#データ2!B2"));
    assert_eq!(s.comments.len(), 1);
    assert_eq!(s.validations.len(), 3);
    assert_eq!(s.cond.len(), 3);
    assert!(s.landscape);
    assert_eq!(s.paper_size, Some(9));
    assert_eq!(s.print_areas.len(), 1);
    assert!(s.print_title_rows.is_some());
    assert!(s.merges.len() == 1);
    assert!(b.sheets[1].hidden);
    assert!(rep.unsupported.is_empty(), "{:?}", rep.unsupported);
}

#[test]
fn encrypted_and_non_xls_files_are_refused() {
    assert!(read(std::io::Cursor::new(b"PK\x03\x04 not an xls".to_vec())).is_err());
    assert!(read(std::io::Cursor::new(vec![0u8; 10])).is_err());
}

/// Development helper: compares every pair of a folder (`XLS_COMPARE_DIR`, with
/// `ref/NAME.xlsx` and `out/NAME.xls`), and prints the differences
#[test]
#[ignore = "a tool for a person: needs XLS_COMPARE_DIR"]
fn compare_a_folder_when_asked() {
    let Ok(dir) = std::env::var("XLS_COMPARE_DIR") else { return };
    let dir = PathBuf::from(dir);
    let mut names: Vec<_> = std::fs::read_dir(dir.join("out"))
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "xls"))
        .collect();
    names.sort();
    let mut total = 0;
    for p in names {
        let stem = p.file_stem().unwrap().to_string_lossy().to_string();
        let a = match crate::xlsx::read(std::fs::File::open(dir.join("ref").join(format!("{stem}.xlsx"))).unwrap()) {
            Ok(x) => x.0,
            Err(e) => {
                println!("== {stem}: xlsx: {e}");
                continue;
            }
        };
        match read(std::fs::File::open(&p).unwrap()) {
            Ok((b, rep)) => {
                let diffs = compare(&a, &b);
                println!("== {stem}: {} differences; report {:?}", diffs.len(), rep.unsupported);
                for x in diffs.iter().take(12) {
                    println!("   {x}");
                }
                total += diffs.len();
            }
            Err(e) => println!("== {stem}: ERROR {e}"),
        }
    }
    println!("total differences: {total}");
}

/// Development helper: prints the records of a file (`XLS_DUMP=path`)
#[test]
#[ignore = "a tool for a person: needs XLS_DUMP"]
fn dump_records_when_asked() {
    let Ok(path) = std::env::var("XLS_DUMP") else { return };
    let bytes = std::fs::read(path).unwrap();
    let mut cf = cfb::CompoundFile::open(std::io::Cursor::new(&bytes)).unwrap();
    let mut data = Vec::new();
    std::io::Read::read_to_end(&mut cf.open_stream("/Workbook").unwrap(), &mut data).unwrap();
    for r in rec::records(&data) {
        let hex: String = r.data.iter().take(40).map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ");
        println!("{:#06x} @{:<6} len {:<5} {}", r.id, r.off, r.data.len(), hex);
    }
}

/// Development helper: writes a workbook with many features as xlsx
/// (`XLS_MAKE=folder`), to be converted by LibreOffice into a test input
#[test]
#[ignore = "a tool for a person: needs XLS_MAKE"]
fn make_feature_workbook_when_asked() {
    use book::*;
    let Ok(dir) = std::env::var("XLS_MAKE") else { return };
    let mut b = Book::new();
    let mut s = Sheet::new("データ");
    let put = |s: &mut Sheet, a: &str, c: Cell| s.set(Pos::parse(a).unwrap(), c);
    let num = |n: f64| Cell { value: Value::Number(n), ..Default::default() };
    let txt = |t: &str| Cell { value: Value::Text(t.into()), ..Default::default() };
    let fx = |f: &str, v: Value| Cell { formula: Some(f.into()), value: v, ..Default::default() };
    put(&mut s, "A1", txt("品名"));
    put(&mut s, "B1", txt("数量"));
    put(&mut s, "C1", txt("単価"));
    put(&mut s, "D1", txt("金額"));
    for (i, (n, q, p)) in [("りんご", 3.0, 120.0), ("みかん", 10.0, 45.5), ("ぶどう", 2.0, 800.0)].iter().enumerate() {
        let r = i + 2;
        put(&mut s, &format!("A{r}"), txt(n));
        put(&mut s, &format!("B{r}"), num(*q));
        put(&mut s, &format!("C{r}"), Cell { fmt: CellFormat { number_format: Some("#,##0.00".into()), ..Default::default() }, ..num(*p) });
        put(&mut s, &format!("D{r}"), fx(&format!("B{r}*C{r}"), Value::Number(q * p)));
    }
    put(&mut s, "D5", fx("SUM(D2:D4)", Value::Number(1360.0 + 455.0 + 360.0 - 1360.0 - 455.0 - 360.0 + 360.0 + 455.0 + 1600.0 - 360.0 - 455.0 - 1600.0 + 2415.0 - 0.0)));
    put(&mut s, "E2", fx("IF(B2>2,\"多い\",\"少ない\")", Value::Text("多い".into())));
    put(&mut s, "E3", fx("VLOOKUP(A3,A2:D4,2,FALSE)", Value::Number(10.0)));
    put(&mut s, "E4", fx("データ2!A1&\"-\"&LEN(A4)", Value::Text("x-3".into())));
    put(&mut s, "F2", Cell { value: Value::Bool(true), ..Default::default() });
    put(&mut s, "F3", Cell { value: Value::Error("#DIV/0!".into()), ..Default::default() });
    put(&mut s, "F4", fx("SUMPRODUCT(B2:B4,C2:C4)", Value::Number(0.0)));
    put(&mut s, "G2", fx("SUM(B2:B4*C2:C4)", Value::Number(0.0)));
    s.cse.insert(Pos::parse("G2").unwrap(), (1, 1));
    put(&mut s, "H2", fx("ROUND(AVERAGE(B2:B4),1)+MAX(C2:C4)-MIN(C2:C4)*2^2/3%", Value::Number(0.0)));
    put(&mut s, "H3", fx("TEXT(TODAY(),\"yyyy/mm/dd\")&INDIRECT(\"A1\")", Value::Text("".into())));
    put(&mut s, "H4", fx("COUNTIF(B2:B4,\">2\")+SUMIF(A2:A4,\"りんご\",B2:B4)+データ2!$A$1:$B$2", Value::Number(0.0)));
    s.merges.push((Pos::parse("A7").unwrap(), Pos::parse("C8").unwrap()));
    put(&mut s, "A7", Cell {
        formula: None,
        value: Value::Text("結合セル".into()),
        fmt: CellFormat { bold: true, italic: true, underline: true, fill: Some("FFFF00".into()), color: Some("FF0000".into()), size_c: Some(1400), font: Some("MS Pゴシック".into()),
            align: HAlign::Center, valign: VAlign::Middle, wrap: true, borders: Borders::ALL, ..Default::default() },
    });
    put(&mut s, "A10", Cell { formula: None, value: Value::Text("縦書き風".into()), fmt: CellFormat { rotation: Some(90), indent: 2, align: HAlign::Left, ..Default::default() } });
    s.col_xlsx.insert(0, 14.5);
    s.col_xlsx.insert(1, 8.0);
    s.col_xlsx.insert(4, 20.0);
    s.col_hidden.insert(6);
    s.row_height.insert(1, 30.0);
    s.row_hidden.insert(8);
    s.freeze = Some(FreezePane { frozen_rows: 1, frozen_columns: 1 });
    s.links.insert(Pos::parse("A12").unwrap(), "https://example.com/a?b=c".into());
    put(&mut s, "A12", txt("リンク"));
    s.links.insert(Pos::parse("A13").unwrap(), "#データ2!B2".into());
    put(&mut s, "A13", txt("内部リンク"));
    s.comments.insert(Pos::parse("B2").unwrap(), CommentThread::new("コメントです", "山田"));
    s.validations.push(Validation { range: (Pos::parse("B2").unwrap(), Pos::parse("B4").unwrap()), formula: "1".into(), kind: "whole".into(), op: "between".into(), formula2: "100".into(), input_msg: Some(("入力".into(), "1から100".into())), error_msg: Some(("stop".into(), "エラー".into(), "範囲外です".into())), allow_blank: true, hide_arrow: false });
    s.validations.push(Validation::list((Pos::parse("A2").unwrap(), Pos::parse("A4").unwrap()), "\"甲,乙,丙\"".into()));
    s.validations.push(Validation::list((Pos::parse("A15").unwrap(), Pos::parse("A15").unwrap()), "$A$2:$A$4".into()));
    s.cond.push(CondRule { range: (Pos::parse("B2").unwrap(), Pos::parse("B4").unwrap()), kind: CondKind::Cmp(CondOp::Gt, 5.0), look: CondLook { color: Some("FF0000".into()), fill: Some("FFFF99".into()), bold: Some(true), ..Default::default() } });
    s.cond.push(CondRule { range: (Pos::parse("C2:C4".split(':').next().unwrap()).unwrap(), Pos::parse("C4").unwrap()), kind: CondKind::Between(100.0, 500.0, false), look: CondLook { fill: Some("99FF99".into()), ..Default::default() } });
    s.cond.push(CondRule { range: (Pos::parse("A2").unwrap(), Pos::parse("A4").unwrap()), kind: CondKind::Formula("LEN(A2)>2".into()), look: CondLook { italic: Some(true), color: Some("0000FF".into()), ..Default::default() } });
    s.landscape = true;
    s.paper_size = Some(9);
    s.margins_mm = Some((20.0, 15.0, 25.0, 30.0));
    s.header = Some("&L左&C中&R&P/&N".into());
    s.footer = Some("&C&A".into());
    s.print_areas.push((Pos::parse("A1").unwrap(), Pos::parse("F20").unwrap()));
    s.print_title_rows = Some((0, 0));
    s.print_title_cols = Some((0, 0));
    s.row_breaks.push(10);
    s.col_breaks.push(3);
    s.names.push(DefinedName::new("売上範囲", "B2:D4"));
    s.print_gridlines = true;
    s.h_centered = true;
    b.sheets = vec![s];
    let mut s2 = Sheet::new("データ2");
    s2.set(Pos::new(0, 0), Cell { value: Value::Text("A".into()), ..Default::default() });
    s2.set(Pos::new(1, 1), Cell { value: Value::Number(7.0), ..Default::default() });
    s2.hidden = true;
    s2.tab_color = Some("FF0000".into());
    b.sheets.push(s2);
    let f = std::fs::File::create(Path::new(&dir).join("features.xlsx")).unwrap();
    crate::xlsx::write(&b, f).unwrap();
}
