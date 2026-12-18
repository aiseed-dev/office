//! **Filling the `table::` tables of a text document** (step 9 of
//! docs/design/large-table.ja.adoc).
//!
//! `table::売上.parquet[]` names a table whose rows are in a Parquet file. `adoc::parse` reads
//! the line only, so the table has no rows. A caller that opens the document for the screen,
//! the PDF or a conversion reads the file (the engine does not depend on `pivot`, so the caller
//! does) and calls [`fill_external_tables`] with a loader. The table then has the header row,
//! the first rows (200 unless `rows=` says otherwise) and, when rows are left out, one line
//! that says how many.
//!
//! The rows are for showing. `adoc::write` writes the `table::` line only, as before, so a
//! save as `.adoc` never copies the data into the text. A docx or an odt gets the rows that
//! are shown, as an ordinary table.

use std::sync::Arc;

use crate::{Align, Block, Cellbox, CharFormat, Document, ExternalTable, Paragraph, Run, Table};

/// The data rows a `table::` table shows when `rows=` is not given
pub const DEFAULT_SHOWN_ROWS: usize = 200;

/// The most data rows a table shows, also for `rows=all`. A cell of a document is a few
/// hundred bytes, so a file of millions of rows would take gigabytes as a document table.
pub const MAX_SHOWN_ROWS: usize = 20_000;

/// The most columns a table shows (a cell spans at most 255 grid columns)
pub const MAX_SHOWN_COLS: usize = 255;

/// The number of data rows the attributes of a `table::` line ask for: `rows=500` is 500 and
/// `rows=all` is [`MAX_SHOWN_ROWS`]. The second value is what is wrong with the attributes
/// (a `rows` that is not a number, or 0), in which case the default is used.
pub fn rows_wanted(attrs: &str) -> (usize, Option<String>) {
    for part in attrs.split(',') {
        let Some((k, v)) = part.split_once('=') else { continue };
        if k.trim() != "rows" {
            continue;
        }
        let v = v.trim().trim_matches('"');
        if v == "all" {
            return (MAX_SHOWN_ROWS, None);
        }
        return match v.parse::<usize>() {
            Ok(n) if n > 0 => (n.min(MAX_SHOWN_ROWS), None),
            _ => (
                DEFAULT_SHOWN_ROWS,
                Some(format!("table:: の rows={v} は行の数に読めません。{DEFAULT_SHOWN_ROWS} 行を表示します")),
            ),
        };
    }
    (DEFAULT_SHOWN_ROWS, None)
}

/// 12345 as `12,345`
fn grouped(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The line under a table that shows part of its rows
pub fn note_line(total: usize, shown: usize) -> String {
    format!("全 {} 行のうち {} 行を表示しています", grouped(total), grouped(shown))
}

fn cell(text: &str, bold: bool, align: Align) -> Cellbox {
    let text = text.replace(['\r', '\n'], " ");
    let runs = if text.is_empty() {
        Vec::new()
    } else {
        vec![Run { text, size_pt: None, font: None, fmt: CharFormat { bold, ..Default::default() } }]
    };
    Cellbox {
        paragraphs: vec![Paragraph { runs, align, line_spacing: 1.0, ..Default::default() }],
        ..Default::default()
    }
}

/// Reads the rows of the tables that `table::` lines name, and puts them in the tables.
///
/// `load` gives the data of a table from its line (the path as written and the attributes);
/// the caller keeps the check of the path and the limits (`book::check_data_path`, the limits
/// of `pivot::parquet`). An `Err` is shown as the only row of the table, as is, and is also
/// returned in the notes. A table that is filled already is read again.
///
/// Returns the notes, one thing per line, in the order of the tables.
pub fn fill_external_tables(
    doc: &mut Document,
    mut load: impl FnMut(&ExternalTable) -> Result<Arc<book::DataTable>, String>,
) -> Vec<String> {
    let mut notes = Vec::new();
    for b in doc.blocks.iter_mut() {
        let Block::Table(t) = b else { continue };
        if t.external.is_some() {
            fill_one(t, &mut load, &mut notes);
        }
    }
    notes
}

fn fill_one(
    t: &mut Table,
    load: &mut impl FnMut(&ExternalTable) -> Result<Arc<book::DataTable>, String>,
    notes: &mut Vec<String>,
) {
    let Some(ext) = t.external.as_mut() else { return };
    let (want, bad) = rows_wanted(&ext.attrs);
    notes.extend(bad);
    let data = match load(ext) {
        Ok(d) if d.cols() == 0 => Err(format!("列がありません: {}", ext.target)),
        other => other,
    };
    let d = match data {
        Ok(d) => d,
        Err(e) => {
            ext.total_rows = 0;
            ext.shown_rows = 0;
            t.rows = vec![vec![cell(&e, false, Align::Left)]];
            t.header_row = false;
            notes.push(e);
            return;
        }
    };
    let cols = d.cols().min(MAX_SHOWN_COLS);
    let total = d.rows();
    let shown = total.min(want);
    if d.cols() > cols {
        notes.push(format!("{}: 列が {} 列あります。左の {} 列を表示します", ext.target, d.cols(), cols));
    }
    // Number columns are put at the right edge of the cell, as a sheet does
    let right: Vec<bool> = (0..cols).map(|c| d.kind(c) == Some(book::ColumnKind::Number)).collect();
    let mut rows: Vec<Vec<Cellbox>> = Vec::with_capacity(shown + 2);
    rows.push((0..cols).map(|c| cell(d.name(c).unwrap_or_default(), true, Align::Left)).collect());
    for r in 0..shown {
        rows.push(
            (0..cols)
                .map(|c| {
                    let code = d.format(c).and_then(|f| f.number_format.as_deref());
                    let text = book::format_value(&d.value(r, c), code, false);
                    cell(&text, false, if right[c] { Align::Right } else { Align::Left })
                })
                .collect(),
        );
    }
    if shown < total {
        let mut note = cell(&note_line(total, shown), false, Align::Left);
        note.col_span = cols as u8;
        rows.push(vec![note]);
    }
    ext.total_rows = total;
    ext.shown_rows = shown;
    t.rows = rows;
    t.header_row = true;
}

#[cfg(test)]
mod tests {
    use super::*;
    use book::{ColumnSpec, ColumnValues, DataTable};

    fn data(rows: usize) -> Arc<DataTable> {
        let names = (0..rows).map(|i| Some(format!("品{i}"))).collect();
        let nums = (0..rows).map(|i| Some(i as f64 * 1000.0)).collect();
        let t = DataTable::from_columns(vec![
            ColumnSpec::new("品名", ColumnValues::Text(names)),
            ColumnSpec {
                name: "金額".into(),
                fmt: book::CellFormat { number_format: Some("#,##0".into()), ..Default::default() },
                values: ColumnValues::Number(nums),
            },
        ])
        .unwrap();
        Arc::new(t)
    }

    /// The title of a filled table is drawn above its header row
    #[test]
    fn the_title_is_drawn_above_the_filled_rows() {
        let mut d = crate::adoc::parse("前。\n\n.売上\ntable::a.parquet[]\n\n後。\n").unwrap();
        fill_external_tables(&mut d, |_| Ok(data(3)));
        let d = crate::theme::compose(&d, &crate::theme::default_theme());
        let (fam, _) = crate::tests::test_family().unwrap();
        let bytes = crate::font::load(fam).unwrap();
        let m = crate::Metrics::new(&bytes).unwrap();
        let s = crate::layout(&d, &m, &crate::Frame { measure_mm: 170.0, line_height_mm: 6.4, y0_mm: 20.0 });
        let title = s.lines.iter().find(|l| l.text() == "売上").expect("no title line");
        let head = s.lines.iter().filter(|l| l.cell == Some((0, 0, 0))).map(|l| l.y_mm).fold(f32::MAX, f32::min);
        assert!(title.y_mm < head && !title.from_body && title.cell.is_none());
        let body: Vec<String> = s.lines.iter().filter(|l| l.from_body).map(|l| l.text()).collect();
        assert_eq!(body, vec!["前。".to_string(), "後。".to_string()]);
    }

    fn doc_of(line: &str) -> Document {
        crate::adoc::parse(&format!("前。\n\n{line}\n\n後。\n")).unwrap()
    }

    fn the_table(d: &Document) -> &Table {
        d.tables().next().unwrap()
    }

    fn text_of(c: &Cellbox) -> String {
        c.paragraphs.iter().flat_map(|p| p.runs.iter()).map(|r| r.text.as_str()).collect()
    }

    #[test]
    fn the_default_is_200_rows_and_a_line_that_says_how_many() {
        let mut d = doc_of("table::売上.parquet[]");
        let notes = fill_external_tables(&mut d, |e| {
            assert_eq!(e.target, "売上.parquet");
            Ok(data(12_345))
        });
        assert!(notes.is_empty(), "{notes:?}");
        let t = the_table(&d);
        // header, 200 rows, the line
        assert_eq!(t.rows.len(), 202);
        assert_eq!(text_of(&t.rows[0][0]), "品名");
        assert_eq!(text_of(&t.rows[2][1]), "1,000");
        assert_eq!(text_of(&t.rows[2][0]), "品1");
        let last = &t.rows[201];
        assert_eq!(last.len(), 1);
        assert_eq!(last[0].span(), 2);
        assert_eq!(text_of(&last[0]), "全 12,345 行のうち 200 行を表示しています");
        let e = t.external.as_ref().unwrap();
        assert_eq!((e.total_rows, e.shown_rows), (12_345, 200));
        assert!(t.header_row);
    }

    #[test]
    fn rows_in_the_attributes_and_all() {
        let mut d = doc_of("table::a.parquet[rows=5]");
        fill_external_tables(&mut d, |_| Ok(data(12)));
        assert_eq!(the_table(&d).rows.len(), 1 + 5 + 1);
        let mut d = doc_of("table::a.parquet[rows=all]");
        fill_external_tables(&mut d, |_| Ok(data(1000)));
        // all rows and no line
        assert_eq!(the_table(&d).rows.len(), 1001);
        let mut d = doc_of("table::a.parquet[rows=500]");
        fill_external_tables(&mut d, |_| Ok(data(300)));
        assert_eq!(the_table(&d).rows.len(), 301, "no line when nothing is left out");
        let mut d = doc_of("table::a.parquet[source=x, rows=3]");
        fill_external_tables(&mut d, |_| Ok(data(10)));
        assert_eq!(the_table(&d).rows.len(), 1 + 3 + 1);
        // a `rows` that is not a number is reported and the default is used
        let mut d = doc_of("table::a.parquet[rows=many]");
        let notes = fill_external_tables(&mut d, |_| Ok(data(300)));
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert_eq!(the_table(&d).rows.len(), 202);
    }

    #[test]
    fn a_file_that_is_not_there_is_one_row() {
        let mut d = doc_of("table::売上.parquet[]");
        let notes = fill_external_tables(&mut d, |e| Err(format!("ファイルがありません: {}", e.target)));
        assert_eq!(notes, vec!["ファイルがありません: 売上.parquet".to_string()]);
        let t = the_table(&d);
        assert_eq!(t.rows.len(), 1);
        assert_eq!(text_of(&t.rows[0][0]), "ファイルがありません: 売上.parquet");
        assert!(!t.header_row);
        assert_eq!(t.external.as_ref().unwrap().shown_rows, 0);
    }

    #[test]
    fn the_text_written_is_still_the_line_only() {
        let src = "前。\n\n.売上\ntable::売上.parquet[rows=5]\n\n後。\n";
        let mut d = crate::adoc::parse(src).unwrap();
        fill_external_tables(&mut d, |_| Ok(data(12)));
        assert_eq!(crate::adoc::write(&d), src);
        // a cell that holds a line break must not make the writer put a `[cols=]` line
        let mut d = crate::adoc::parse(src).unwrap();
        fill_external_tables(&mut d, |_| {
            let t = DataTable::from_columns(vec![ColumnSpec::new(
                "メモ",
                ColumnValues::Text(vec![Some("一\n二".into())]),
            )])
            .unwrap();
            Ok(Arc::new(t))
        });
        assert_eq!(crate::adoc::write(&d), src);
    }
}
