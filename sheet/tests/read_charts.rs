//! The charts of an opened file follow the cells they read, on the screen and in the file that
//! is saved; a picture put in a sheet whose drawing was written by openpyxl is kept.

use book::{Book, Cell, Pos};
use std::io::{Cursor, Read};

const FILE: &[u8] = include_bytes!("data/openpyxl_charts.xlsx");

fn p(a1: &str) -> Pos {
    Pos::parse(a1).unwrap()
}

fn read(bytes: &[u8]) -> Book {
    sheet::xlsx::read(Cursor::new(bytes)).unwrap().0
}

fn save(b: &Book, original: &[u8]) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    sheet::xlsx::write_with(b, Some(Cursor::new(original)), &mut out).unwrap();
    out.into_inner()
}

fn part(bytes: &[u8], name: &str) -> String {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut s = String::new();
    z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
    s
}

fn svgs(b: &Book) -> Vec<String> {
    b.sheets[0].shapes.iter().filter(|s| s.read_chart == 1).map(|s| s.to_svg()).collect()
}

/// openpyxl writes no cache of the values into a chart: the chart is drawn from the cells
#[test]
fn a_chart_without_a_cache_is_drawn_from_the_cells() {
    let b = read(FILE);
    assert_eq!(b.sheets[0].read_charts.len(), 2);
    assert!(!svgs(&b).is_empty(), "the bar chart is not drawn");
    assert!(b.sheets[0].shapes.iter().any(|s| s.read_chart == 2), "the line chart is not drawn");
}

/// A changed value draws the chart again and is in the cache of the chart part that is saved
#[test]
fn a_chart_follows_a_changed_value_and_is_saved_with_it() {
    let mut b = read(FILE);
    let before = svgs(&b);
    b.sheets[0].set(p("B3"), Cell::input("500"));
    book::calc::recalc_all(&mut b);
    assert!(sheet::xlsx::refresh_read_charts(&mut b), "no chart was drawn again");
    let after = svgs(&b);
    assert_ne!(before, after, "the bars did not change");
    // Nothing changed since: nothing is drawn again
    assert!(!sheet::xlsx::refresh_read_charts(&mut b));
    let saved = save(&b, FILE);
    let c1 = part(&saved, "xl/charts/chart1.xml");
    assert!(c1.contains("<v>500</v>"), "the cache of the saved chart has the old value: {c1}");
    // The other chart reads the same cells
    assert!(part(&saved, "xl/charts/chart2.xml").contains("<v>500</v>"));
    // The chart is still one chart and the values that did not change are the file's
    assert!(c1.contains("<v>10</v>") && c1.contains("<v>50</v>"), "{c1}");
    // Saved again with no change: the part is as it was
    let again = save(&read(&saved), &saved);
    assert_eq!(part(&again, "xl/charts/chart1.xml"), c1, "an unchanged chart was written differently");
}

/// A chart part that is already right is carried byte for byte
#[test]
fn an_unchanged_chart_part_is_carried_as_it_is() {
    let b = read(FILE);
    let saved = save(&b, FILE);
    // The file has no cache, so the first save writes one; the second is the same as the first
    let second = save(&read(&saved), &saved);
    assert_eq!(part(&saved, "xl/charts/chart2.xml"), part(&second, "xl/charts/chart2.xml"));
}

/// A picture made in the app, put in a sheet whose drawing has no `xdr` prefix, is written in
/// that drawing and is still there when the file is read again, and the charts stay
#[test]
fn a_picture_put_in_a_drawing_of_openpyxl_is_kept() {
    let mut b = read(FILE);
    b.sheets[0].images_new.push(book::SheetImage {
        file: String::new(),
        look: Default::default(),
        at: p("H2"),
        dx_px: 0.0,
        dy_px: 0.0,
        width_px: 80.0,
        height_px: 40.0,
        data: book::image_format::BLANK_PNG.to_vec(),
        z: 0,
    });
    let saved = save(&b, FILE);
    let d = part(&saved, "xl/drawings/drawing1.xml");
    assert!(d.contains("<xdr:pic>"), "the picture is not in the drawing: {d}");
    assert!(d.matches("graphicFrame>").count() >= 2, "a chart is gone: {d}");
    // The root has no `xdr` prefix: the anchor of the picture declares what it uses
    assert!(d.contains("<xdr:oneCellAnchor xmlns:xdr="), "the prefixes of the new anchor are not declared: {d}");
    let back = read(&saved);
    assert_eq!(back.sheets[0].images_new.len(), 1, "the picture is lost on reading");
    assert_eq!(back.sheets[0].read_charts.len(), 2, "a chart is lost");
    // And deleted again: the drawing has no picture and the part is gone
    let mut b2 = back;
    b2.sheets[0].images_new.clear();
    let saved2 = save(&b2, &saved);
    assert!(!part(&saved2, "xl/drawings/drawing1.xml").contains("<xdr:pic>"));
    let z = zip::ZipArchive::new(Cursor::new(&saved2)).unwrap();
    assert!(!z.file_names().any(|n| n.starts_with("xl/media/")), "the picture part is left");
}

/// A hidden column takes no room: the chart over it is narrower, and is as wide as before when
/// the column is shown again
#[test]
fn a_chart_over_a_hidden_column_is_narrower() {
    let mut b = read(FILE);
    let right = |b: &Book| b.sheets[0].shapes.iter().filter(|s| s.read_chart == 1).map(|s| s.dx_px + s.width_px).fold(0.0, f32::max);
    // The end of the chart is held by a cell
    let from = b.sheets[0].read_charts[0].at;
    b.sheets[0].read_charts[0].to = Some((Pos::new(from.row + 15, from.col + 8), 0.0, 0.0));
    sheet::xlsx::refresh_read_charts(&mut b);
    let wide = right(&b);
    b.sheets[0].col_hidden.insert(from.col + 2);
    assert!(sheet::xlsx::refresh_read_charts(&mut b), "the chart was not drawn again");
    let narrow = right(&b);
    assert!(narrow < wide - 20.0, "{narrow} is not less than {wide}");
    b.sheets[0].col_hidden.clear();
    sheet::xlsx::refresh_read_charts(&mut b);
    assert_eq!(right(&b), wide);
}
