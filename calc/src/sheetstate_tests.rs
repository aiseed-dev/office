//! What belongs to one sheet (its frozen panes and its filter) stays with it, whichever way another
//! sheet comes on the screen or the order of the sheets changes. Looked at in the saved file.

use crate::*;

fn p(a1: &str) -> Pos {
    Pos::parse(a1).unwrap()
}

/// `A` has a frozen row and a filter that hides row 3, `B` has nothing; `A` is shown
fn two_sheets(this: &mut Calc, cx: &mut Context<Calc>) {
    this.sheet_mut().name = "A".into();
    for (a, v) in [("A1", "Name"), ("A2", "x"), ("A3", "y"), ("A4", "x")] {
        this.sheet_mut().set(p(a), book::Cell::input(v));
    }
    this.book.sheets.push(book::Sheet { name: "B".into(), ..Default::default() });
    this.book.sheets[1].set(p("A1"), book::Cell::input("needle"));
    this.show_sheet(0);
    this.frozen = Some(Pos::new(1, 0));
    this.cursor = p("A1");
    this.sync_input();
    this.run_cmd("setfilter", cx);
    this.auto_filter.as_mut().unwrap().hide.entry(0).or_default().insert("y".into());
    this.sync_filter_rows();
    assert!(this.sheet().filter_hidden.contains(&2));
}

/// For each sheet of the saved file: name, frozen rows, has a filter, hides rows by it
fn saved(this: &mut Calc, file: &std::path::Path) -> Vec<(String, u32, bool, bool)> {
    assert!(this.save_to(file.to_path_buf()), "{}", this.status);
    let (b, _) = sheet::xlsx::read(std::io::Cursor::new(std::fs::read(file).unwrap())).unwrap();
    b.sheets
        .iter()
        .map(|s| (s.name.clone(), s.freeze.map_or(0, |f| f.frozen_rows), s.filter.is_some(), !s.filter_hidden.is_empty()))
        .collect()
}

#[gpui::test]
fn frozen_panes_and_filters_stay_with_their_sheet(cx: &mut gpui::TestAppContext) {
    type Act = fn(&mut Calc);
    let acts: &[(&str, Act)] = &[
        ("tab", |t| t.switch_sheet(1)),
        ("tab and back", |t| {
            t.switch_sheet(1);
            t.switch_sheet(0);
        }),
        ("watch", |t| t.watch_goto(1, p("A1"))),
        ("watch and undo", |t| {
            t.switch_sheet(1);
            t.input.insert("z");
            t.commit();
            t.watch_goto(0, p("A2"));
            t.undo_now();
        }),
        ("go to", |t| assert!(t.go_to_cell(1, p("A1"), None))),
        ("add", |t| t.add_sheet()),
        ("add and undo", |t| {
            t.add_sheet();
            t.undo_now();
        }),
        ("insert before the shown sheet", |t| {
            t.sheet_menu_at = Some(0);
            t.sheet_menu_action("insert");
        }),
        ("insert before the other sheet", |t| {
            t.sheet_menu_at = Some(1);
            t.sheet_menu_action("insert");
        }),
        ("insert and undo", |t| {
            t.sheet_menu_at = Some(0);
            t.sheet_menu_action("insert");
            t.undo_now();
        }),
        ("copy the shown sheet", |t| {
            t.copy_sheet_at(0, Some("A copy")).unwrap();
        }),
        ("copy the other sheet", |t| {
            t.copy_sheet_at(1, Some("copy")).unwrap();
        }),
        ("copy the sheet that is left", |t| {
            t.switch_sheet(1);
            t.copy_sheet_at(0, Some("A copy")).unwrap();
        }),
        ("move", |t| {
            t.sheet_menu_at = Some(0);
            t.sheet_menu_action("move_right");
        }),
        ("move and undo", |t| {
            t.sheet_menu_at = Some(0);
            t.sheet_menu_action("move_right");
            t.undo_now();
        }),
        ("hide", |t| t.set_sheet_hidden(0, true).unwrap()),
        ("hide and undo", |t| {
            t.set_sheet_hidden(0, true).unwrap();
            t.undo_now();
        }),
        ("delete the shown sheet", |t| {
            t.delete_sheet_at(0).unwrap();
        }),
        ("delete and undo", |t| {
            t.delete_sheet_at(0).unwrap();
            t.undo_now();
        }),
        ("delete the other sheet", |t| {
            t.delete_sheet_at(1).unwrap();
        }),
        ("delete the other sheet from it", |t| {
            t.switch_sheet(1);
            t.delete_sheet_at(1).unwrap();
        }),
    ];
    let dir = tempdir("sheetstate");
    let mut wrong = Vec::new();
    // Saved at once, and after going through all the sheets
    for (name, act, round) in acts.iter().flat_map(|(n, a)| [(n, a, false), (n, a, true)]) {
        let c = cx.update(|cx| cx.new(|cx| Calc::new(None, cx)));
        c.update(cx, |this, cx| {
            two_sheets(this, cx);
            act(this);
            if round {
                for i in (0..this.book.sheets.len()).chain([0]) {
                    if !this.book.sheets[i].hidden {
                        this.switch_sheet(i);
                    }
                }
            }
            let got = saved(this, &dir.join("a.xlsx"));
            let bad: Vec<_> = got
                .iter()
                .filter(|(n, rows, filter, hides)| {
                    let has = n.starts_with('A');
                    (*rows, *filter, *hides) != (has as u32, has, has)
                })
                .collect();
            if !bad.is_empty() {
                wrong.push(format!("{name} (round: {round}): {bad:?}"));
            }
            let _ = std::fs::remove_file(dir.join("a.xlsx"));
        });
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

fn tempdir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("jo-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}
