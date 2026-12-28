//! Shapes, text boxes, sparklines and pictures made in the app behave the same before a save,
//! after it and after the file is opened again: they can be selected, moved and deleted, and
//! one undo brings a deleted one back.

use crate::*;

fn shape(kind: &str, at: Pos, w: f32, h: f32) -> book::SheetShape {
    book::SheetShape {
        at,
        width_px: w,
        height_px: h,
        kind: kind.into(),
        fill: Some("4472C4".into()),
        line: Some("1B6E3C".into()),
        ..Default::default()
    }
}

fn spark(at: Pos) -> book::SheetShape {
    book::SheetShape {
        at,
        width_px: 90.0,
        height_px: 30.0,
        kind: "spark".into(),
        line: Some("1B6E3C".into()),
        points: vec![book::PathPoint::at(0.0, 0.9), book::PathPoint::at(0.5, 0.1), book::PathPoint::at(1.0, 0.6)],
        ..Default::default()
    }
}

fn picture(at: Pos) -> book::SheetImage {
    book::SheetImage {
        file: String::new(),
        look: Default::default(),
        at,
        dx_px: 0.0,
        dy_px: 0.0,
        width_px: 60.0,
        height_px: 40.0,
        data: book::image_format::BLANK_PNG.to_vec(),
        z: 0,
    }
}

/// The middle of a shape on the screen
fn centre(this: &Calc, sp: &book::SheetShape) -> (f32, f32) {
    let (x, y, w, h) = this.shape_rect(sp).expect("the shape is on the screen");
    (x + w / 2.0, y + h / 2.0)
}

fn put_objects(this: &mut Calc) {
    let sh = &mut this.book.sheets[0];
    sh.shapes_new.push(shape("rect", Pos::new(2, 1), 80.0, 40.0));
    let mut tb = shape("rect", Pos::new(6, 1), 100.0, 40.0);
    tb.text = Some("abc".into());
    sh.shapes_new.push(tb);
    sh.shapes_new.push(spark(Pos::new(10, 1)));
    sh.images_new.push(picture(Pos::new(14, 1)));
}

fn check_all_can_be_selected_and_moved(this: &mut Calc, what: &str) {
    for k in 0..3 {
        let sp = this.sheet().shapes_new.get(k).unwrap_or_else(|| panic!("{what}: shape {k} is not in shapes_new")).clone();
        let (x, y) = centre(this, &sp);
        this.mouse_down_at(x, y, false, false, 1);
        assert_eq!(this.shape_sel, Some(k), "{what}: a click on shape {k} does not select it");
        // Moving by a drag: 30 px down
        this.shape_drag_at(x, y + 30.0, false);
        this.mouse_up();
        let moved = &this.sheet().shapes_new[k];
        assert!(
            moved.at != sp.at || (moved.dy_px - sp.dy_px).abs() > 1.0,
            "{what}: shape {k} did not move"
        );
        // And back by undo
        this.undo_now();
        assert_eq!(this.sheet().shapes_new[k].at, sp.at, "{what}: undo does not bring shape {k} back");
        assert!((this.sheet().shapes_new[k].dy_px - sp.dy_px).abs() < 0.5, "{what}: undo does not bring shape {k} back");
        this.shape_sel = None;
    }
    // The picture
    let im = this.sheet().images_new.first().expect("the picture").clone();
    let (ox, oy) = this.cell_origin_px(im.at).unwrap();
    let hit = this.image_at(ox + 10.0, oy + 10.0);
    assert!(hit.is_some(), "{what}: the picture is not hit");
}

#[gpui::test]
fn objects_can_be_selected_moved_and_deleted_after_a_save_and_after_opening(cx: &mut gpui::TestAppContext) {
    let dir = std::env::temp_dir().join(format!("jo-objsaved-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("objects.xlsx");
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _cx| {
        put_objects(this);
        check_all_can_be_selected_and_moved(this, "before the save");
        this.save_to(p.clone());
        assert!(p.exists(), "{}", this.status);
        check_all_can_be_selected_and_moved(this, "after the save");
        // A second save, still the same objects
        this.save_to(p.clone());
        check_all_can_be_selected_and_moved(this, "after the second save");
        // The picture is deleted after saving, and one undo brings it back
        let im = this.sheet().images_new.first().unwrap().clone();
        let (ox, oy) = this.cell_origin_px(im.at).unwrap();
        this.mouse_down_at(ox + 10.0, oy + 10.0, false, false, 1);
        this.mouse_up();
        assert!(this.img_sel.is_some(), "after the save: a click on the picture selects it");
        assert!(this.delete_selected_image());
        assert!(this.sheet().images_new.is_empty() && this.sheet().images.is_empty(), "{}", this.status);
        this.undo_now();
        assert_eq!(this.sheet().images_new.len(), 1, "one undo brings the picture back");
        this.sheet_mut().images_new.clear();
        this.save_to(p.clone());
    });
    // Opened again: the objects the app made are the app's objects again; the picture was deleted
    let d = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    d.update(cx, |this, _cx| {
        this.open(p.clone());
        assert!(this.sheet().images.is_empty() && this.sheet().images_new.is_empty(), "the deleted picture came back");
        check_shapes_only(this);
    });
    let _ = std::fs::remove_dir_all(&dir);
}

fn check_shapes_only(this: &mut Calc) {
    for k in 0..3 {
        let sp = this.sheet().shapes_new.get(k).unwrap_or_else(|| panic!("after opening: shape {k} is not selectable")).clone();
        let (x, y) = centre(this, &sp);
        this.mouse_down_at(x, y, false, false, 1);
        assert_eq!(this.shape_sel, Some(k), "after opening: a click on shape {k} does not select it");
        this.mouse_up();
        this.shape_sel = None;
    }
    // Delete one with the menu action and bring it back by undo
    this.shape_sel = Some(2);
    this.shape_menu_action("sh-del");
    assert_eq!(this.sheet().shapes_new.len(), 2);
    this.undo_now();
    assert_eq!(this.sheet().shapes_new.len(), 3, "one undo brings the sparkline back");
}

/// The charts of an opened file follow a typed value, an undo and are saved with the new values
#[gpui::test]
fn the_charts_of_an_opened_file_follow_a_changed_value(cx: &mut gpui::TestAppContext) {
    let dir = std::env::temp_dir().join(format!("jo-chartfollow-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("charts.xlsx");
    std::fs::write(&p, include_bytes!("../../sheet/tests/data/openpyxl_charts.xlsx")).unwrap();
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _cx| {
        this.open(p.clone());
        let svgs = |this: &Calc| -> Vec<String> {
            this.sheet().shapes.iter().filter(|s| s.read_chart == 1).map(|s| s.to_svg()).collect()
        };
        let before = svgs(this);
        assert!(!before.is_empty(), "the chart is not drawn");
        this.cursor = Pos::parse("B3").unwrap();
        this.sync_input();
        this.input = Editor::new("500");
        assert!(this.commit());
        let after = svgs(this);
        assert_ne!(before, after, "a typed value does not change the chart");
        this.undo_now();
        assert_eq!(svgs(this), before, "an undo does not bring the chart back");
        this.redo_sheet();
        assert_eq!(svgs(this), after, "a redo does not draw the new value");
        this.save_to(p.clone());
    });
    let (b, _) = sheet::xlsx::read(std::io::Cursor::new(std::fs::read(&p).unwrap())).unwrap();
    assert!(b.sheets[0].read_charts[0].xml.contains("<v>500</v>"), "the saved chart has the old value");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A chart of an opened file is selected, moved, resized and deleted whole, like a picture, and
/// a save changes only its anchor in the drawing
#[gpui::test]
fn a_chart_of_an_opened_file_is_selected_moved_resized_and_deleted(cx: &mut gpui::TestAppContext) {
    let dir = std::env::temp_dir().join(format!("jo-chartmove-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("charts.xlsx");
    std::fs::write(&p, include_bytes!("../../sheet/tests/data/openpyxl_charts.xlsx")).unwrap();
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, _cx| {
        this.open(p.clone());
        let (x0, y0, w0, h0) = {
            let f = this.chart_first(1).expect("the chart is drawn");
            this.rshape_rect(f).unwrap()
        };
        // A click inside the chart selects the whole chart, whatever part is under the point
        this.mouse_down_at(x0 + w0 / 2.0, y0 + h0 / 2.0, false, false, 1);
        this.mouse_up();
        let sel = this.rsel.expect("a click on the chart selects it");
        assert_eq!(this.sheet().shapes[sel].read_chart, 1);
        assert!(this.object_selected());
        // Moving it keeps its size and puts the frame where it was dragged
        this.mouse_down_at(x0 + 20.0, y0 + 20.0, false, false, 1);
        this.rshape_drag_at(x0 + 20.0 + 70.0, y0 + 20.0 + 60.0, false);
        this.mouse_up();
        let f = this.chart_first(1).unwrap();
        let (x1, y1, w1, h1) = this.rshape_rect(f).unwrap();
        assert!((w1 - w0).abs() < 1.0 && (h1 - h0).abs() < 1.0, "a move changed the size");
        assert!((x1 - x0 - 70.0).abs() < 3.0 && (y1 - y0 - 60.0).abs() < 3.0, "moved to {x1},{y1} from {x0},{y0}");
        assert!(this.sheet().read_charts[0].moved);
        // The grip at the bottom right corner resizes it
        this.mouse_down_at(x1 + w1 - 4.0, y1 + h1 - 4.0, false, false, 1);
        this.rshape_drag_at(x1 + w1 + 50.0, y1 + h1 + 30.0, false);
        this.mouse_up();
        let f = this.chart_first(1).unwrap();
        let (_, _, w2, h2) = this.rshape_rect(f).unwrap();
        assert!((w2 - w1 - 50.0).abs() < 3.0 && (h2 - h1 - 30.0).abs() < 3.0, "resized to {w2}x{h2} from {w1}x{h1}");
        assert!(this.sheet().read_charts[0].sized);
        this.save_to(p.clone());
        // Delete takes every shape of the chart; one undo brings them back
        let n = this.sheet().shapes.len();
        assert!(this.delete_rshape());
        assert!(this.sheet().shapes.iter().all(|s| s.read_chart != 1));
        this.undo_now();
        assert_eq!(this.sheet().shapes.len(), n, "one undo brings the chart back");
        assert!(!this.sheet().read_charts[0].deleted);
        // Deleted and saved: the chart is not in the file any more, the other one is
        this.rsel = this.chart_first(1);
        assert!(this.delete_rshape());
        this.save_to(dir.join("deleted.xlsx"));
    });
    let (d, _) = sheet::xlsx::read(std::io::Cursor::new(std::fs::read(dir.join("deleted.xlsx")).unwrap())).unwrap();
    assert_eq!(d.sheets[0].read_charts.len(), 1, "the deleted chart is still in the file");
    // The file keeps both charts; the first has its new place and size, the second is as it was
    let (b, _) = sheet::xlsx::read(std::io::Cursor::new(std::fs::read(&p).unwrap())).unwrap();
    assert_eq!(b.sheets[0].read_charts.len(), 2, "a chart is gone from the file");
    let (orig, _) = sheet::xlsx::read(std::io::Cursor::new(&include_bytes!("../../sheet/tests/data/openpyxl_charts.xlsx")[..])).unwrap();
    let (o, n) = (&orig.sheets[0].read_charts, &b.sheets[0].read_charts);
    assert!(o[0].at != n[0].at || o[0].off != n[0].off, "the chart did not move in the file");
    assert!(n[0].size != o[0].size || n[0].to != o[0].to, "the chart did not change its size in the file");
    assert_eq!((o[1].at, o[1].off, o[1].size), (n[1].at, n[1].off, n[1].size), "the other chart changed");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Align and Merge Shapes of the ribbon: choosing an item moves or merges the shapes and never
/// writes the id of the item into a cell
#[gpui::test]
fn the_lists_of_align_and_merge_shapes_do_not_write_into_a_cell(cx: &mut gpui::TestAppContext) {
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    c.update(cx, |this, cx| {
        for (r, cc) in [(2u32, 1u32), (4, 3)] {
            this.sheet_mut().shapes_new.push(shape("rect", Pos::new(r, cc), 40.0, 20.0));
        }
        this.cursor = Pos::new(0, 0);
        this.shape_sel = Some(0);
        this.shape_multi = vec![1];
        let x_of = |this: &Calc, i: usize| {
            let sp = &this.sheet().shapes_new[i];
            this.cell_origin_px(sp.at).unwrap().0 + sp.dx_px
        };
        this.run_cmd("img-align", cx);
        assert_eq!(this.pick_kind, "sh-align", "the list of Align did not open");
        this.apply_pick("sh-al-l", cx);
        assert!((x_of(this, 0) - x_of(this, 1)).abs() < 0.5, "the shapes are not aligned left");
        assert!(this.sheet().get(Pos::new(0, 0)).is_none(), "an id was written into the cell");
        this.shape_sel = Some(0);
        this.shape_multi = vec![1];
        this.run_cmd("shapes-merge", cx);
        assert_eq!(this.pick_kind, "sh-bool");
        this.apply_pick("sh-b-union", cx);
        assert_eq!(this.sheet().shapes_new.len(), 1, "the shapes were not merged");
        assert!(this.sheet().get(Pos::new(0, 0)).is_none(), "an id was written into the cell");
        // A list kind that nothing handles writes nothing
        this.pick_kind = "no-such-list";
        this.apply_pick("sh-al-l", cx);
        assert!(this.sheet().get(Pos::new(0, 0)).is_none(), "an unknown list wrote its id into a cell");
    });
}

/// A row inserted, saved, taken back and saved again: the chart of the file is where it was and
/// reads the cells it read, in the program and in the file. The same for the subtotals
#[gpui::test]
fn undo_after_a_save_brings_the_chart_and_its_ranges_back(cx: &mut gpui::TestAppContext) {
    let dir = std::env::temp_dir().join(format!("jo-chartundo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("charts.xlsx");
    std::fs::write(&p, include_bytes!("../../sheet/tests/data/openpyxl_charts.xlsx")).unwrap();
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    let state = |b: &Book| -> Vec<(Pos, Vec<String>)> {
        b.sheets[0]
            .read_charts
            .iter()
            .map(|c| {
                let mut v = Vec::new();
                let _ = book::map_chart_refs(&c.xml, &mut |f| {
                    v.push(f.to_string());
                    None
                });
                (c.at, v)
            })
            .collect()
    };
    c.update(cx, |this, _cx| {
        this.open(p.clone());
        let before = state(&this.book);
        assert!(!before.is_empty());
        this.cursor = Pos::new(1, 0);
        this.anchor = Some(Pos::new(1, 0));
        this.whole_lines(true, true);
        this.save_to(p.clone());
        let (saved, _) = sheet::xlsx::read(std::fs::File::open(&p).unwrap()).unwrap();
        assert_eq!(state(&saved), state(&this.book));
        assert!(before.iter().zip(state(&saved)).all(|(a, b)| a.1 != b.1), "the ranges did not follow the row");
        this.undo_now();
        assert_eq!(state(&this.book), before);
        this.save_to(p.clone());
        let (saved, _) = sheet::xlsx::read(std::fs::File::open(&p).unwrap()).unwrap();
        assert_eq!(state(&saved), before, "the file keeps the chart where the undone row had put it");
    });
    let _ = std::fs::remove_dir_all(&dir);
}

/// A sheet with charts deleted, saved, brought back by Undo and saved again: the file has its
/// charts. The same for a copy of the sheet, whose charts read the copy
#[gpui::test]
fn a_sheet_brought_back_after_a_save_is_saved_with_its_charts(cx: &mut gpui::TestAppContext) {
    let dir = std::env::temp_dir().join(format!("jo-chartsheet-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("charts.xlsx");
    std::fs::write(&p, include_bytes!("../../sheet/tests/data/openpyxl_charts.xlsx")).unwrap();
    let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
    let read = |p: &std::path::Path| sheet::xlsx::read(std::fs::File::open(p).unwrap()).unwrap().0;
    c.update(cx, |this, _cx| {
        this.open(p.clone());
        let n = this.book.sheets[0].read_charts.len();
        let name = this.book.sheets[0].name.clone();
        assert!(n > 0);
        this.book.sheets.push(book::Sheet::new("Other"));
        this.save_to(p.clone());
        this.checkpoint_layout();
        this.book.sheets.remove(0);
        this.save_to(p.clone());
        assert_eq!(read(&p).sheets.len(), 1);
        this.undo_now();
        for _ in 0..2 {
            this.save_to(p.clone());
            let b = read(&p);
            assert_eq!(b.sheets[0].name, name);
            assert_eq!(b.sheets[0].read_charts.len(), n, "the charts of the sheet are not in the file");
        }
        let copy = this.book.copy_of_sheet(0, "My copy");
        this.book.sheets.push(copy);
        this.save_to(p.clone());
        let b = read(&p);
        let k = b.sheets.iter().position(|s| s.name == "My copy").unwrap();
        assert_eq!(b.sheets[k].read_charts.len(), n);
        assert!(b.sheets[k].read_charts[0].xml.contains("'My copy'!"), "the charts of the copy read the old sheet");
        assert_eq!(b.sheets[0].read_charts.len(), n);
    });
    let _ = std::fs::remove_dir_all(&dir);
}
