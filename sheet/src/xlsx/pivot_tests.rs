//! Pivot tables written as parts of SpreadsheetML and read again (ECMA-376 Part 1, 18.10)

use std::io::{Cursor, Read as _, Write as _};

use book::{Book, Cell, Pos, PivotDef};

use super::{read, write, write_with};

fn pos(s: &str) -> Pos {
    Pos::parse(s).unwrap()
}

/// Sheet1 holds the data, "Report" the pivot table
pub(super) fn data_book() -> Book {
    let mut b = Book::new();
    let rows: [[&str; 5]; 9] = [
        ["Region", "Item", "Day", "Amount", "Paid"],
        ["East", "Apple", "2025-01-15", "10", "TRUE"],
        ["East", "Banana", "2025-02-03", "20", "FALSE"],
        ["East", "Apple", "2025-04-20", "30", "TRUE"],
        ["West", "Apple", "2025-05-02", "40", "TRUE"],
        ["West", "Cherry", "2026-01-09", "50", "FALSE"],
        ["West", "Banana", "2026-03-11", "60", ""],
        ["", "Cherry", "2026-07-30", "70", "TRUE"],
        ["East", "Cherry", "2026-08-01", "", "TRUE"],
    ];
    for (r, row) in rows.iter().enumerate() {
        for (c, t) in row.iter().enumerate() {
            if t.is_empty() {
                continue;
            }
            let mut cell = Cell::input(t);
            if r > 0 && c == 2 {
                let n: Vec<u32> = t.split('-').map(|x| x.parse().unwrap()).collect();
                cell.value = book::Value::Number(book::pivot::serial_of(n[0] as i64 as _, n[1] as _, n[2] as _, false));
                cell.fmt.number_format = Some("yyyy-mm-dd".into());
            }
            b.sheets[0].set(Pos::new(r as u32, c as u32), cell);
        }
    }
    b.sheets.push(book::Sheet::new("Report"));
    b
}

pub(super) fn def(rows: &[&str], cols: &[&str]) -> PivotDef {
    PivotDef {
        sheet: "Report".into(),
        source: "Sheet1".into(),
        src: (pos("A1"), pos("E9")),
        rows_sel: rows.iter().map(|s| s.to_string()).collect(),
        cols_sel: cols.iter().map(|s| s.to_string()).collect(),
        value: "Amount".into(),
        agg: "sum".into(),
        totals: true,
        compact: true,
        dest: pos("B3"),
        name: "PivotTable1".into(),
        ..Default::default()
    }
}

/// A book with the pivot table `d` placed
pub(super) fn placed(mut d: PivotDef) -> Book {
    let mut b = data_book();
    pivot::apply(&mut b, &mut d).expect("placed");
    b.pivots.push(d);
    b
}

pub(super) fn saved(b: &Book) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    write(b, &mut out).expect("written");
    out.into_inner()
}

pub(super) fn resaved(b: &Book, original: &[u8]) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    write_with(b, Some(Cursor::new(original.to_vec())), &mut out).expect("written");
    out.into_inner()
}

pub(super) fn opened(file: &[u8]) -> Book {
    read(Cursor::new(file.to_vec())).expect("read").0
}

pub(super) fn parts_of(file: &[u8]) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut zip = zip::ZipArchive::new(Cursor::new(file.to_vec())).unwrap();
    (0..zip.len())
        .map(|i| {
            let mut f = zip.by_index(i).unwrap();
            let mut bytes = Vec::new();
            f.read_to_end(&mut bytes).unwrap();
            (f.name().to_string(), bytes)
        })
        .collect()
}

pub(super) fn text_of(file: &[u8], name: &str) -> String {
    String::from_utf8(parts_of(file).remove(name).unwrap_or_else(|| panic!("no part {name}"))).unwrap()
}

pub(super) fn zipped(parts: &std::collections::BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in parts {
        w.start_file(name.as_str(), zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(bytes).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn pivot_parts(file: &[u8]) -> std::collections::BTreeMap<String, Vec<u8>> {
    parts_of(file).into_iter().filter(|(n, _)| n.contains("pivot") || n.contains("Pivot")).collect()
}

/// Every part of a pivot table that is in the file is named by a relationship and a content
/// type, and every relationship and content type of a pivot table has its part
pub(super) fn assert_nothing_dangles(file: &[u8]) {
    let parts = parts_of(file);
    let types = String::from_utf8_lossy(&parts["[Content_Types].xml"]).to_string();
    for piece in types.split("<Override ").skip(1) {
        let name = piece.split("PartName=\"/").nth(1).unwrap().split('"').next().unwrap();
        assert!(parts.contains_key(name), "content type without a part: {name}");
    }
    let mut named = std::collections::HashSet::new();
    for (name, bytes) in parts.iter().filter(|(n, _)| n.ends_with(".rels")) {
        let folder = name.split("_rels/").next().unwrap().trim_end_matches('/').to_string();
        for (_, _, target, external) in super::read::parse_rels(&String::from_utf8_lossy(bytes)) {
            if external || !target.contains("pivot") {
                continue;
            }
            let mut path: Vec<&str> = folder.split('/').filter(|s| !s.is_empty()).collect();
            if target.starts_with('/') {
                path.clear();
            }
            for s in target.split('/').filter(|s| !s.is_empty()) {
                if s == ".." {
                    path.pop();
                } else {
                    path.push(s);
                }
            }
            let path = path.join("/");
            assert!(parts.contains_key(&path), "{name} names {path}, which is not there");
            named.insert(path);
        }
    }
    for name in parts.keys().filter(|n| n.contains("pivot") && !n.contains("_rels")) {
        assert!(named.contains(name), "no relationship names {name}");
    }
    let workbook = String::from_utf8_lossy(&parts["xl/workbook.xml"]).to_string();
    let rels = String::from_utf8_lossy(&parts["xl/_rels/workbook.xml.rels"]).to_string();
    for piece in workbook.split("<pivotCache ").skip(1) {
        let rid = piece.split("r:id=\"").nth(1).unwrap().split('"').next().unwrap();
        assert!(rels.contains(&format!("Id=\"{rid}\"")), "pivotCache without a relationship: {rid}");
    }
}

/// The definition read again, without what is only in the model
pub(super) fn settings(d: &PivotDef) -> PivotDef {
    let mut d = d.clone();
    d.snap = None;
    d.file = None;
    d.caption = String::new();
    d.grand_caption = String::new();
    d
}

#[test]
fn a_pivot_table_is_written_as_the_parts_of_the_standard() {
    let b = placed(def(&["Region"], &[]));
    let file = saved(&b);
    let parts = parts_of(&file);
    for name in [
        "xl/pivotTables/pivotTable1.xml",
        "xl/pivotTables/_rels/pivotTable1.xml.rels",
        "xl/pivotCache/pivotCacheDefinition1.xml",
        "xl/pivotCache/pivotCacheRecords1.xml",
        "xl/pivotCache/_rels/pivotCacheDefinition1.xml.rels",
    ] {
        assert!(parts.contains_key(name), "no part {name}");
    }
    assert!(!parts.contains_key("xl/joPivot.xml"), "our own part is not needed");
    assert_nothing_dangles(&file);
    let table = text_of(&file, "xl/pivotTables/pivotTable1.xml");
    // Region in B3, the labels and the blank below it, the grand total
    assert!(table.contains("<location ref=\"B3:C7\" firstHeaderRow=\"1\" firstDataRow=\"1\" firstDataCol=\"1\"/>"), "{table}");
    let cache = text_of(&file, "xl/pivotCache/pivotCacheDefinition1.xml");
    assert!(cache.contains("<worksheetSource ref=\"A1:E9\" sheet=\"Sheet1\"/>"), "{cache}");
    assert!(cache.contains("recordCount=\"8\""), "{cache}");
    assert!(text_of(&file, "xl/workbook.xml").contains("<pivotCaches><pivotCache cacheId=\"1\""));
}

#[test]
fn every_setting_comes_back() {
    let mut list = vec![def(&["Region"], &[])];
    let mut d = def(&["Region", "Item"], &[]);
    d.subtotals = true;
    d.blank_rows = true;
    list.push(d.clone());
    d.compact = false;
    list.push(d);
    let mut d = def(&["Region"], &["Item"]);
    d.totals = false;
    list.push(d);
    list.push(def(&["Region", "Item"], &["Paid"]));
    for agg in ["count", "mean", "min", "max", "median"] {
        let mut d = def(&["Region"], &[]);
        d.agg = agg.into();
        list.push(d);
    }
    for show in ["total", "running_total", "difference"] {
        let mut d = def(&["Region", "Item"], &[]);
        d.show_as = show.into();
        list.push(d);
    }
    for sort in ["labels_z", "labels_z_2", "largest_value_first", "smallest_value_first"] {
        let mut d = def(&["Region", "Item"], &[]);
        d.sort = sort.into();
        list.push(d);
    }
    // The sums are Apple 80, Banana 80, Cherry 120
    for (op, th) in [(">", 80.0), (">=", 120.0), ("<", 100.0), ("<=", 80.0), ("=", 80.0)] {
        let mut d = def(&["Item"], &[]);
        d.vfilter = Some((op.into(), th));
        list.push(d);
    }
    for unit in ["months", "quarters", "years"] {
        let mut d = def(&["Day"], &[]);
        d.group_by = vec![("Day".into(), unit.into())];
        list.push(d);
    }
    let mut d = def(&["Amount"], &[]);
    d.group_by = vec![("Amount".into(), "幅:25".into())];
    list.push(d);
    let mut d = def(&["Region", "Item"], &[]);
    d.hide = vec![("Item".into(), vec!["Banana".into()])];
    d.chart_at = Some(pos("H2"));
    d.style = "green".into();
    list.push(d);
    let mut d = def(&["Region"], &[]);
    d.style = "orange".into();
    d.name = "A <name> & \"quotes\"".into();
    list.push(d);

    for (i, d) in list.into_iter().enumerate() {
        let b = placed(d);
        let file = saved(&b);
        assert!(!parts_of(&file).contains_key("xl/joPivot.xml"), "case {i} has no standard form: {:?}", b.pivots[0]);
        assert_nothing_dangles(&file);
        let back = opened(&file);
        assert_eq!(back.pivots.len(), 1, "case {i} is not read: {:?}\n{}", b.pivots[0], text_of(&file, "xl/pivotTables/pivotTable1.xml"));
        assert_eq!(settings(&back.pivots[0]), settings(&b.pivots[0]), "case {i}");
        assert_eq!(back.sheets[1].cells.len(), b.sheets[1].cells.len(), "case {i}: reading changed cells");
        // A second save writes the same parts
        let again = resaved(&back, &file);
        assert_eq!(pivot_parts(&again), pivot_parts(&file), "case {i}: the parts of an unchanged table");
        assert_nothing_dangles(&again);
        // A refresh of what was read gives the cells that were saved
        let mut r = back.clone();
        let mut d = r.pivots[0].clone();
        pivot::apply(&mut r, &mut d).expect("refreshed");
        for (p, c) in &b.sheets[1].cells {
            let now = r.sheets[1].get(*p).map(|c| c.value.display()).unwrap_or_default();
            assert_eq!(now, c.value.display(), "case {i} at {}", p.a1());
        }
        // Set PIVOT_DUMP to a folder to check the files with other programs
        if let Ok(dir) = std::env::var("PIVOT_DUMP") {
            std::fs::write(format!("{dir}/case{i:02}.xlsx"), &file).unwrap();
        }
    }
}

/// A table with two values cannot be said by the settings here
fn with_two_values(file: &[u8]) -> Vec<u8> {
    let mut parts = parts_of(file);
    let name = "xl/pivotTables/pivotTable1.xml";
    let table = String::from_utf8(parts[name].clone()).unwrap();
    let a = table.find("<dataField ").unwrap();
    let b = a + table[a..].find("/>").unwrap() + 2;
    let second = table[a..b].replace("name=\"", "name=\"again ");
    let table = format!("{}{second}{}", &table[..b], &table[b..]).replace("<dataFields count=\"1\">", "<dataFields count=\"2\">");
    parts.insert(name.into(), table.into_bytes());
    zipped(&parts)
}

#[test]
fn a_table_that_cannot_be_said_is_carried_byte_for_byte() {
    let other = with_two_values(&saved(&placed(def(&["Region"], &[]))));
    let back = opened(&other);
    assert!(back.pivots.is_empty(), "it must not look as if it can be refreshed");
    assert_eq!(back.carried_pivots.len(), 1);
    let again = resaved(&back, &other);
    assert_eq!(pivot_parts(&again), pivot_parts(&other));
    assert_nothing_dangles(&again);
    assert_eq!(opened(&again).carried_pivots.len(), 1);
}

#[test]
fn a_refreshed_table_replaces_its_old_parts() {
    let first = saved(&placed(def(&["Region", "Item"], &[])));
    let mut b = opened(&first);
    let mut d = b.pivots[0].clone();
    d.rows_sel = vec!["Item".into()];
    pivot::apply(&mut b, &mut d).unwrap();
    b.pivots[0] = d;
    let second = resaved(&b, &first);
    assert_nothing_dangles(&second);
    assert_eq!(pivot_parts(&second).len(), 5, "{:?}", pivot_parts(&second).keys().collect::<Vec<_>>());
    assert_eq!(text_of(&second, "xl/workbook.xml").matches("<pivotCache ").count(), 1);
    assert_eq!(opened(&second).pivots[0].rows_sel, ["Item"]);
    // Taken away: the parts leave the file
    b.pivots.clear();
    let third = resaved(&b, &second);
    assert_nothing_dangles(&third);
    assert!(pivot_parts(&third).is_empty(), "{:?}", pivot_parts(&third).keys().collect::<Vec<_>>());
    assert!(!text_of(&third, "xl/workbook.xml").contains("pivotCache"));
}

#[test]
fn two_tables_keep_one_cache_as_long_as_one_needs_it() {
    let mut b = placed(def(&["Region"], &[]));
    b.sheets.push(book::Sheet::new("Copy"));
    b.sheets[2].cells = b.sheets[1].cells.clone();
    let file = saved(&b);
    let mut b = opened(&file);
    b.copy_pivots("Report", "Copy");
    let two = resaved(&b, &file);
    assert_nothing_dangles(&two);
    assert_eq!(pivot_parts(&two).keys().filter(|n| n.contains("pivotCacheDefinition") && !n.contains("_rels")).count(), 1);
    assert_eq!(pivot_parts(&two).keys().filter(|n| n.starts_with("xl/pivotTables/p")).count(), 2);
    let mut b = opened(&two);
    assert_eq!(b.pivots.len(), 2);
    b.pivots.retain(|d| d.sheet == "Copy");
    let one = resaved(&b, &two);
    assert_nothing_dangles(&one);
    assert_eq!(opened(&one).pivots.len(), 1);
}

#[test]
fn the_places_follow_edits_and_a_new_sheet_name() {
    let file = saved(&placed(def(&["Region"], &[])));
    for carried in [false, true] {
        let file = if carried { with_two_values(&file) } else { file.clone() };
        let mut b = opened(&file);
        for _ in 0..2 {
            b.insert_row_at(0, 0);
        }
        b.insert_row_at(1, 0);
        b.sheets[0].name = "Data 1".into();
        book::rename_sheet_refs(&mut b, "Sheet1", "Data 1");
        let again = resaved(&b, &file);
        assert_nothing_dangles(&again);
        let table = text_of(&again, "xl/pivotTables/pivotTable1.xml");
        assert!(table.contains("<location ref=\"B4:"), "carried {carried}: {table}");
        let cache = text_of(&again, "xl/pivotCache/pivotCacheDefinition1.xml");
        assert!(cache.contains("<worksheetSource ref=\"A3:E11\" sheet=\"Data 1\"/>"), "carried {carried}: {cache}");
        let back = opened(&again);
        assert_eq!(back.pivots.len() + back.carried_pivots.len(), 1);
        assert_eq!(back.pivots.len(), usize::from(!carried));
    }
}

#[test]
fn a_pivot_table_that_is_brought_back_is_written_again() {
    let file = saved(&placed(def(&["Region"], &[])));
    for carried in [false, true] {
        let file = if carried { with_two_values(&file) } else { file.clone() };
        let before = opened(&file);
        let mut b = before.clone();
        b.remove_sheet(1);
        let without = resaved(&b, &file);
        assert_nothing_dangles(&without);
        assert!(pivot_parts(&without).is_empty(), "{:?}", pivot_parts(&without).keys().collect::<Vec<_>>());
        // Undo: the sheet is back in the model, the file on disk is the one without it
        let back = resaved(&before, &without);
        assert_nothing_dangles(&back);
        assert_eq!(pivot_parts(&back), pivot_parts(&file), "carried {carried}");
    }
}

#[test]
fn settings_of_an_earlier_version_become_a_pivot_table_at_the_next_save() {
    // What an earlier version wrote: values and our own part
    let mut b = placed(def(&["Region"], &[]));
    b.pivots[0].snap = None;
    let old = saved(&b);
    assert!(parts_of(&old).contains_key("xl/joPivot.xml"));
    assert!(pivot_parts(&old).keys().all(|n| n == "xl/joPivot.xml"));
    let mut back = opened(&old);
    assert_eq!(back.pivots.len(), 1);
    pivot::attach_snapshots(&mut back, pivot::from_def);
    let new = resaved(&back, &old);
    assert!(!parts_of(&new).contains_key("xl/joPivot.xml"));
    assert_nothing_dangles(&new);
    assert_eq!(opened(&new).pivots.len(), 1);
}
