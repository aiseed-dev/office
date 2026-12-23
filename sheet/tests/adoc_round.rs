//! **実物のブックで adoc の往復を測る。**
//!
//! 作り物の表ではなく `sample/*.xlsx` を読んで、adoc に書き、読み戻して、
//! **値がそのまま戻るか**を1枚ずつ見ます。往復が緑でも「見える物が合って
//! いる」とは言えないので、セルの値を1つずつ突き合わせます。

use book::Pos;

/// 値の並びを取り出す(比べるため)
fn value_table(b: &book::Book) -> Vec<(String, Vec<(u32, u32, String)>)> {
    b.sheets
        .iter()
        .map(|s| {
            let (rows, cols) = s.extent();
            let mut v = Vec::new();
            for r in 0..rows {
                for c in 0..cols {
                    let d = s.value(Pos::new(r, c)).display();
                    if !d.is_empty() {
                        v.push((r, c, d));
                    }
                }
            }
            (s.name.clone(), v)
        })
        .collect()
}

#[test]
fn a_real_book_round_trips_through_adoc() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("sample");
    let mut seen = 0;
    let mut matched = 0;
    let mut report = Vec::new();

    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("sample が無いので飛ばす: {}", dir.display());
        return;
    };
    let mut paths: Vec<_> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "xlsx"))
        .collect();
    paths.sort();

    for p in paths {
        let Ok(f) = std::fs::File::open(&p) else { continue };
        let Ok((from, _)) = sheet::xlsx::read(std::io::BufReader::new(f)) else { continue };
        seen += 1;
        let name = p.file_name().unwrap().to_string_lossy().to_string();

        let src = typeset::book_adoc::write(&from);
        let (back, _) = typeset::book_adoc::parse(&src).expect("adoc が読めない");

        let a = value_table(&from);
        let b = value_table(&back);
        if a == b {
            matched += 1;
        } else {
            let sheet = a.len().min(b.len());
            let mut delta = Vec::new();
            for i in 0..sheet {
                if a[i] != b[i] {
                    let difference = a[i].1.iter().zip(b[i].1.iter()).filter(|(x, y)| x != y).take(2).collect::<Vec<_>>();
                    delta.push(format!("{} 元{}件→戻{}件 例{:?}", a[i].0, a[i].1.len(), b[i].1.len(), difference));
                }
            }
            report.push(format!("{name}: シート {}→{} / {}", a.len(), b.len(), delta.join(" | ")));
        }
    }

    println!("実物 {seen} 冊のうち {matched} 冊が値まで往復した");
    for r in &report {
        println!("  ちがい: {r}");
    }
    assert!(seen > 0, "実物を1冊も読めていない");
    assert_eq!(matched, seen, "値が往復しないブックがある:\n  {}", report.join("\n  "));
}

/// Every picture of a workbook has its line in the text and its file beside it, and the report of
/// what the text leaves out does not name the pictures
#[test]
fn pictures_have_a_line_and_a_file() {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("sample").join("写真の台帳.xlsx");
    let Ok(f) = std::fs::File::open(&p) else { return };
    let (mut b, _) = sheet::xlsx::read(std::io::BufReader::new(f)).expect("the sample can be read");
    let data: Vec<Vec<u8>> = b.sheets.iter().flat_map(|s| s.images.iter().map(|i| i.data.clone())).collect();
    assert!(!data.is_empty(), "the sample has pictures");
    let dir = std::env::temp_dir().join(format!("adoc-pictures-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    typeset::book_meta::save_images(&mut b, &dir).unwrap();
    let (mut back, _) = typeset::book_adoc::parse(&typeset::book_adoc::write(&b)).unwrap();
    let notes = typeset::book_meta::load_images(&mut back, &dir);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(notes.is_empty(), "{notes:?}");
    let again: Vec<Vec<u8>> = back.sheets.iter().flat_map(|s| s.images.iter().map(|i| i.data.clone())).collect();
    assert!(again == data, "a picture came back with other bytes");
    let left_out = typeset::book_adoc::write_report(&b);
    assert!(!left_out.iter().any(|x| x.contains("画像")), "{left_out:?}");
}
