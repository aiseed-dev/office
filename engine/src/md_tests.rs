//! Tests of the Markdown reader and writer (`md_doc.rs`)

use crate::doc::{Block, Document, ParaStyle, Paragraph};
use crate::md::write;

/// These tests are about the generator: the document is read without the source being kept
/// (`keep_tests.rs` has the tests of source keeping)
fn read(src: &str) -> Document {
    let mut d = crate::md::read(src);
    d.keep = None;
    d
}

/// Everything of a document that Markdown can say, as text: two documents with the same
/// fingerprint are the same document for `.md`
fn fingerprint(d: &Document) -> String {
    fn para(p: &Paragraph, out: &mut String) {
        out.push_str(&format!(
            "P {:?} sid={:?} list={:?} lt={:?} ind={} raw={:?} align={:?} imgs={:?}\n",
            p.style,
            p.style_id,
            p.list,
            p.list_text,
            p.indent,
            p.raw_adoc,
            p.align,
            p.images_new.iter().map(|i| i.src.clone()).collect::<Vec<_>>()
        ));
        for r in &p.runs {
            let f = &r.fmt;
            out.push_str(&format!(
                "  [{}{}{}{} link={:?} note={:?}] {:?}\n",
                if f.bold { "B" } else { "" },
                if f.italic { "I" } else { "" },
                if f.strike { "S" } else { "" },
                f.style_id.as_deref().map(|_| "M").unwrap_or(""),
                f.link,
                f.footnote.as_ref().map(|n| n.id.clone()),
                r.text
            ));
        }
    }
    let mut out = String::new();
    for b in &d.blocks {
        match b {
            Block::Para(p) => para(p, &mut out),
            Block::Table(t) => {
                out.push_str(&format!("T header={}\n", t.header_row));
                for row in &t.rows {
                    out.push_str("  row\n");
                    for c in row {
                        for p in &c.paragraphs {
                            para(p, &mut out);
                        }
                    }
                }
            }
        }
    }
    for f in &d.footnotes {
        out.push_str(&format!("NOTE {}\n", f.id));
        for p in &f.paragraphs {
            para(p, &mut out);
        }
    }
    out
}

/// read, write, read: the same document; and the text is then stable
fn round_trip(src: &str) -> (String, Vec<String>) {
    let d1 = read(src);
    let (text, lost) = write(&d1);
    let d2 = read(&text);
    assert_eq!(fingerprint(&d1), fingerprint(&d2), "the document changed\n--- written ---\n{text}");
    let (text2, _) = write(&d2);
    assert_eq!(text, text2, "the second writing differs");
    (text, lost)
}

const README: &str = "# officework

A Python-first office suite. See [the manual](docs/manual.md) or **ask** *us*.

## Install

```bash
pip install officework
python -m officework --help
```

1. Download it
2. Run `officework`
3. Open a file

> Note: this is a draft.

---

## Licence

- AGPL-3.0
- Commercial licences on request
";

const AI_REPORT: &str = "# Quarterly report

## Summary

Sales rose 12% (see [^1]) while costs stayed flat[^2].

| Region | Sales | Change |
|:-------|------:|:------:|
| East   | 120   | +12%   |
| West   | 90    | **-3%** |

### Tasks

- [x] Collect the numbers
- [ ] Review the **draft**
  - [x] Check the tables
- Plain item

```python
total = sum(x for x in rows)
print(f\"{total:,}\")
```

Visit <https://example.com/report> for more. ~~Old figure~~ replaced.

[^1]: Source: internal ledger.
[^2]: Costs include rent.
    Second line of the note.
";

const JAPANESE: &str = "# 議事録

令和7年度の会議について、次の通り記録する。
行を折っても文はつながる。

## 決定事項

1. 予算を承認する
2. 日程を **来月** に変更する
   - 理由:会場の都合
   - 担当:総務課

| 項目 | 金額 |
|---|---:|
| 机 | 12,000 |
| 椅子 | 8,000 |

以上
";

const NESTED: &str = "- a
  - b
    - c
      1. one
      2. two
  - d
- e

1. first
   - inner bullet
2. second

Between.

5. five
6. six
";

#[test]
fn readme_round_trips() {
    let (text, lost) = round_trip(README);
    assert!(lost.is_empty(), "{lost:?}");
    assert!(text.contains("# officework\n"));
    assert!(text.contains("```bash\npip install officework"));
    assert!(text.contains("\n---\n"));
}

#[test]
fn ai_report_round_trips() {
    let (text, lost) = round_trip(AI_REPORT);
    assert!(lost.is_empty(), "{lost:?}");
    assert!(text.contains("| East | 120 | +12% |"));
    assert!(text.contains("---: | :---:") || text.contains(":---:"));
    assert!(text.contains("[^1]: Source: internal ledger."));
    assert!(text.contains("- [x] Collect the numbers"));
    assert!(text.contains("  - [x] Check the tables"));
}

#[test]
fn japanese_round_trips() {
    let (text, _) = round_trip(JAPANESE);
    // The lines of a Japanese paragraph join with no space
    assert!(text.contains("記録する。行を折っても文はつながる。"), "{text}");
    assert!(text.contains("| 項目 | 金額 |"));
}

#[test]
fn nested_lists_round_trip() {
    let (text, _) = round_trip(NESTED);
    assert!(text.contains("- a\n  - b\n    - c\n      1. one\n      2. two\n  - d\n- e\n"), "{text}");
    // A list that starts at 5 keeps its numbers
    assert!(text.contains("5. five\n6. six"), "{text}");
}

/// Euro-Office turns every heading of a `.md` file into plain text. Here they stay headings.
#[test]
fn headings_survive() {
    let d = read("# One\n\n## Two\n\n### Three\n\n###### Six\n\nSetext\n======\n");
    let levels: Vec<_> = d.paragraphs().filter_map(|p| if let ParaStyle::Heading(n) = p.style { Some(n) } else { None }).collect();
    // The deepest heading of the model is the sixth
    assert_eq!(levels, vec![1, 2, 3, 6, 1]);
    let (text, _) = write(&d);
    assert!(text.starts_with("# One\n\n## Two\n\n### Three\n\n"), "{text}");
    assert!(text.contains("\n# Setext\n"), "{text}");
    assert!(!text.contains("===") && !text.contains("\n---"), "no underlined headings: {text}");
}

/// Euro-Office writes a rule straight after a paragraph, and the paragraph becomes a heading.
/// Here the rule has a blank line before and after it.
#[test]
fn a_rule_after_a_paragraph_survives() {
    let d = read("Some text\n\n---\n\nMore text\n");
    let (text, lost) = write(&d);
    assert!(lost.is_empty());
    assert_eq!(text, "Some text\n\n---\n\nMore text\n");
    let d2 = read(&text);
    let kinds: Vec<_> = d2.paragraphs().map(|p| (p.style, p.style_id.clone())).collect();
    assert_eq!(kinds[0], (ParaStyle::Body, None));
    assert_eq!(kinds[1].1.as_deref(), Some("横の区切り線"));
    assert_eq!(kinds[2], (ParaStyle::Body, None));
    // A paragraph whose text is made of dashes is not written as a rule or an underline
    let mut d3 = read("x\n");
    if let Block::Para(p) = &mut d3.blocks[0] {
        p.runs[0].text = "---".into();
    }
    let (t3, _) = write(&d3);
    assert_eq!(t3, "\\---\n");
    assert_eq!(fingerprint(&read(&t3)), fingerprint(&d3));
}

#[test]
fn special_characters_are_escaped() {
    let src = "A \\* star, \\_under\\_, snake_case, \\[bracket\\], \\`tick\\`, 1\\. no list, \\# no head, a \\\\ slash.\n";
    let (text, _) = round_trip(src);
    assert!(text.contains("snake_case"), "{text}");
    for line in ["\\* star", "\\[bracket\\]", "\\`tick\\`"] {
        assert!(text.contains(line), "{line} in {text}");
    }
    let d = read(src);
    let plain: String = d.paragraphs().next().unwrap().runs.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(plain, "A * star, _under_, snake_case, [bracket], `tick`, 1. no list, # no head, a \\ slash.");
}

#[test]
fn what_markdown_cannot_hold_is_listed() {
    let mut d = read("# T\n\nColoured text.\n");
    if let Block::Para(p) = &mut d.blocks[1] {
        p.runs[0].fmt.color = Some("FF0000".into());
        p.runs[0].fmt.underline = true;
        p.runs[0].size_pt = Some(20.0);
        p.align = crate::doc::Align::Center;
    }
    let (text, lost) = write(&d);
    assert_eq!(text, "# T\n\nColoured text.\n");
    for what in ["文字の色", "下線", "字の大きさ", "段落の揃え"] {
        assert!(lost.iter().any(|l| l == what), "{what} in {lost:?}");
    }
}

#[test]
fn a_table_with_merged_cells_is_listed() {
    let mut d = read("| A | B |\n|---|---|\n| 1 | 2 |\n");
    if let Block::Table(t) = &mut d.blocks[0] {
        t.rows[1][0].col_span = 2;
        t.rows[1].pop();
    }
    let (text, lost) = write(&d);
    assert!(text.contains("| 1 |  |"), "{text}");
    assert!(lost.iter().any(|l| l == "セルの結合"), "{lost:?}");
}

#[test]
fn reference_links_become_links() {
    let d = read("See [the docs][d] and [Site].\n\n[d]: http://x.test/docs\n[site]: http://y.test\n");
    let links: Vec<_> = d.paragraphs().flat_map(|p| p.runs.iter()).filter_map(|r| r.fmt.link.clone()).collect();
    assert_eq!(links, vec!["http://x.test/docs", "http://y.test"]);
    let (text, _) = write(&d);
    assert_eq!(text, "See [the docs](http://x.test/docs) and [Site](http://y.test).\n");
}

#[test]
fn footnotes_are_numbered_in_order_of_the_marks() {
    let (text, _) = round_trip("A[^b] then B[^a].\n\n[^a]: Note a.\n[^b]: Note b.\n");
    assert!(text.contains("A[^1] then B[^2]."), "{text}");
    assert!(text.contains("[^1]: Note b.\n[^2]: Note a."), "{text}");
}

#[test]
fn images_are_pictures() {
    let (text, _) = round_trip("![a logo](img/logo.png)\n\nText with ![inline](x.png) picture.\n");
    assert!(text.starts_with("![a logo](img/logo.png)\n"), "{text}");
    assert!(text.contains("![inline](x.png)"), "{text}");
}

#[test]
fn hard_breaks_and_quotes_round_trip() {
    let (text, _) = round_trip("line one  \nline two\n\n> quoted\n> text\n>\n> second\n\n- item  \n  more\n");
    assert!(text.contains("\\\n"), "{text}");
    assert!(text.contains("> quoted text\n>\n> second"), "{text}");
}

#[test]
fn code_with_fences_and_dashes() {
    let src = "```text\n----\n```inner\n```\n\n    indented code\n";
    let (text, _) = round_trip(src);
    assert!(text.contains("````text") || text.contains("```text"), "{text}");
}

/// The Markdown files of the repository are read, written and read again
#[test]
fn the_files_of_the_repository_round_trip() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if !matches!(name.as_str(), "target" | "vendor" | ".git" | ".venv" | "node_modules" | ".claude") {
                    walk(&p, out);
                }
            } else if name.ends_with(".md") {
                out.push(p);
            }
        }
    }
    let mut files = Vec::new();
    walk(&root, &mut files);
    let mut n = 0;
    for path in files {
        let rel = path.display().to_string();
        let Ok(src) = std::fs::read_to_string(&path) else { continue };
        let d1 = read(&src);
        let (text, _) = write(&d1);
        let d2 = read(&text);
        let (a, b) = (fingerprint(&d1), fingerprint(&d2));
        if a != b {
            let (la, lb): (Vec<_>, Vec<_>) = (a.lines().collect(), b.lines().collect());
            let k = la.iter().zip(&lb).position(|(x, y)| x != y).unwrap_or(0);
            panic!("{rel}: first difference at line {k}\n  read:    {:?}\n  re-read: {:?}\n--- written ---\n{text}", la.get(k), lb.get(k));
        }
        n += 1;
    }
    assert!(n > 0, "no file was found");
}

/// A rule is a line on the page, not the characters of its source (`---` or `'''`)
#[test]
fn a_rule_is_laid_out_as_a_line() {
    let (fam, _) = crate::tests::test_family().expect("no font");
    let data = crate::font::load(fam).expect("font");
    let m = crate::Metrics::new(&data).expect("metrics");
    let frame = crate::Frame { measure_mm: 160.0, line_height_mm: 6.0, y0_mm: 20.0 };
    let md = read("Above.\n\n---\n\nBelow.\n");
    let adoc = crate::adoc::parse("Above.\n\n'''\n\nBelow.\n").expect("adoc");
    for d in [&md, &adoc] {
        let sheet = crate::layout(d, &m, &frame);
        let all: String = sheet.lines.iter().map(|l| l.cells.iter().map(|c| c.ch).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(!all.contains("'''") && !all.contains("---"), "the source marks are shown: {all}");
        assert!(sheet.rules.iter().any(|r| r.at[1] == r.at[3] && r.at[2] - r.at[0] > 100.0), "no horizontal line");
    }
    assert_eq!(write(&md).0, "Above.\n\n---\n\nBelow.\n");
    assert_eq!(crate::adoc::write(&adoc), "Above.\n\n'''\n\nBelow.\n");
}

#[test]
fn front_matter_is_document_information() {
    let src = "---\ntitle: \"Monthly: report\"\nauthor: Sato\ntags:\n  - a\n  - b\n# a comment\ndate: 2026-11-24\n---\n\n# Heading\n\nText.\n";
    let d = read(src);
    assert_eq!(d.props.title, "Monthly: report");
    let first: String = d.paragraphs().next().unwrap().runs.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(first, "Heading");
    assert!(d.paragraphs().all(|p| p.style_id.as_deref() != Some("横の区切り線")));
    let (text, lost) = write(&d);
    assert!(lost.is_empty());
    assert_eq!(text, src);
    assert_eq!(fingerprint(&read(&text)), fingerprint(&d));
    // A new title is written; a document without front matter gets one for its title only
    let mut d2 = read(src);
    d2.props.title = "New".into();
    assert!(write(&d2).0.starts_with("---\ntitle: New\nauthor: Sato\n"));
    let mut d3 = read("Text.\n");
    d3.props.title = "T: x".into();
    assert_eq!(write(&d3).0, "---\ntitle: \"T: x\"\n---\n\nText.\n");
    // A rule at the top with prose between two rules is not front matter
    let d4 = read("---\nJust a line\n\n---\n\nText.\n");
    assert!(d4.props.title.is_empty());
    assert_eq!(write(&d4).0, "---\n\nJust a line\n\n---\n\nText.\n");
    // Converting to AsciiDoc keeps the keys it can and leaves the opaque parts out
    let a = crate::adoc::write(&read(src));
    assert!(a.contains(":author: Sato\n") && !a.contains("md:"), "{a}");
}

#[test]
fn emphasis_next_to_cjk_punctuation_in_cells_and_headings() {
    let d = read("# 見出し\n\n| a | b |\n|---|---|\n| x | y |\n");
    // Build the runs by hand: bold text that starts and ends with punctuation, between wide text
    let bold = |t: &str| crate::doc::Run { text: t.into(), size_pt: None, font: None, fmt: crate::doc::CharFormat { bold: true, ..Default::default() } };
    let plain = |t: &str| crate::doc::Run { text: t.into(), size_pt: None, font: None, fmt: crate::doc::CharFormat::default() };
    let runs = vec![plain("前"), bold("「重要」"), plain("です")];
    let mut d1 = d.clone();
    let mut heading = None;
    for b in &mut d1.blocks {
        if let Block::Para(p) = b {
            if matches!(p.style, ParaStyle::Heading(_)) {
                p.runs = runs.clone();
                heading = Some(());
            }
        }
    }
    heading.expect("heading");
    if let Some(Block::Table(t)) = d1.blocks.iter_mut().find(|b| matches!(b, Block::Table(_))) {
        t.rows[1][0].paragraphs[0].runs = runs.clone();
    }
    let (text, _) = write(&d1);
    assert!(text.starts_with("# 前「**重要**」です\n"), "{text}");
    assert!(text.contains("| 前「**重要**」です |"), "{text}");
    // It reads back as bold text, with the punctuation outside
    let d2 = read(&text);
    let p = d2.paragraphs().next().unwrap();
    assert!(p.runs.iter().any(|r| r.fmt.bold && r.text == "重要"), "{:?}", p.runs.iter().map(|r| (&r.text, r.fmt.bold)).collect::<Vec<_>>());
    assert_eq!(write(&d2).0, text);
    // In a paragraph the line-end rule is unchanged
    let mut d3 = read("x\n");
    if let Block::Para(p) = &mut d3.blocks[0] {
        p.runs = runs;
    }
    assert!(write(&d3).0.contains("**「重要」**"), "{}", write(&d3).0);
}

#[test]
fn pictures_are_loaded_from_the_folder_of_the_file() {
    let dir = std::env::temp_dir().join(format!("md_pics_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("img")).unwrap();
    // A 2 x 1 PNG header is enough for the size
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
    png.extend_from_slice(&[0, 0, 0, 96, 0, 0, 0, 48]);
    png.extend_from_slice(&[8, 6, 0, 0, 0]);
    std::fs::write(dir.join("img/my pic.png"), &png).unwrap();
    let src = "![a pic](img/my%20pic.png)\n\n![gone](img/none.png)\n\n![web](https://example.com/x.png)\n";
    let mut d = read(src);
    let notes = crate::adoc::load_images(&mut d, &dir, 150.0, None, Default::default());
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(notes[1].contains("Web の絵は読み込みません") && notes[1].contains("画像を読み込む場所"), "{notes:?}");
    let ps: Vec<_> = d.paragraphs().collect();
    let im = &ps[0].images_new[0];
    assert_eq!(im.bytes.len(), png.len());
    assert!((im.w_mm - 96.0 * 25.4 / 96.0).abs() < 0.01 && (im.h_mm - 12.7).abs() < 0.01);
    assert_eq!(ps[1].runs[0].text, "[図: gone]");
    assert_eq!(ps[2].runs[0].text, "[図: web]");
    // The paths are still written back
    let (text, lost) = write(&d);
    assert!(lost.is_empty(), "{lost:?}");
    assert_eq!(text, src);
    // The same for AsciiDoc
    let mut a = crate::adoc::parse("image::img/none.png[]\n\nimage::img/my pic.png[a]\n").unwrap();
    let n = crate::adoc::load_images(&mut a, &dir, 150.0, None, Default::default());
    assert!(!n.is_empty());
    assert_eq!(crate::adoc::write(&a), "image::img/none.png[]\n\nimage::img/my pic.png[a]\n");
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------------------------
// Where pictures are loaded from (the setting `image_from`)
// ---------------------------------------------------------------------------------------------

mod image_from {
    use crate::adoc::{image_reach, load_images, load_images_with, ImageFrom, ImageReach, IMAGE_FILE_MAX};
    use crate::md::read;

    fn png() -> Vec<u8> {
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
        png.extend_from_slice(&[0, 0, 0, 96, 0, 0, 0, 48]);
        png.extend_from_slice(&[8, 6, 0, 0, 0]);
        png
    }

    /// A fresh folder `<tmp>/<name>/docs` with `img/pic.png`, and `<tmp>/<name>/pic.png` outside it
    fn setup(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("img_from_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("docs");
        std::fs::create_dir_all(dir.join("img")).unwrap();
        std::fs::write(dir.join("img/pic.png"), png()).unwrap();
        std::fs::write(root.join("pic.png"), png()).unwrap();
        (root, dir)
    }

    /// Loads one picture; returns the notes and whether it was loaded, and checks that the path
    /// is still written back
    fn one(dir: &std::path::Path, src: &str, from: ImageFrom) -> (Vec<String>, bool) {
        // AsciiDoc: a backslash in a Markdown path is an escape
        let text = format!("image::{src}[]\n");
        let mut d = crate::adoc::parse(&text).unwrap();
        let notes = load_images(&mut d, dir, 150.0, None, from);
        let loaded = !d.paragraphs().next().unwrap().images_new[0].bytes.is_empty();
        assert_eq!(crate::adoc::write(&d), text);
        if !loaded {
            assert_eq!(d.paragraphs().next().unwrap().style_id.as_deref(), Some(crate::adoc::IMAGE_MISSING));
        }
        (notes, loaded)
    }

    const FOLDER_NOTE: &str = "文書のフォルダーの外の絵は読み込みません";
    const NETWORK_NOTE: &str = "別のサーバーの絵は読み込みません";

    #[test]
    fn paths_are_classified_from_the_text() {
        use ImageReach::*;
        let none = "/home/u/docs";
        let table = [
            ("img/x.png", none, Inside),
            ("./x.png", none, Inside),
            ("a//b/./x.png", none, Inside),
            ("../x.png", none, Computer),
            ("..\\x.png", none, Computer),
            ("a/../../x.png", none, Computer),
            ("/abs/x.png", none, Computer),
            ("\\abs\\x.png", none, Computer),
            ("C:\\x.png", none, Computer),
            ("c:/x.png", none, Computer),
            ("\\\\srv\\share\\x.png", none, Network),
            ("//srv/share/x.png", none, Network),
            ("\\/srv/x.png", none, Network),
            ("/\\srv/x.png", none, Network),
            // The same share as the document: no new server is contacted
            ("\\\\srv\\share\\pics\\x.png", "\\\\SRV\\Share\\docs", Computer),
            ("//srv/share/x.png", "\\\\SRV\\Share\\docs", Computer),
            ("\\\\srv\\share\\x.png", "\\\\?\\UNC\\srv\\share\\docs", Computer),
            ("//srv/share/x.png", "//srv/share/docs", Computer),
            // Another share, another server
            ("\\\\srv\\other\\x.png", "\\\\srv\\share\\docs", Network),
            ("\\\\srv2\\share\\x.png", "\\\\srv\\share\\docs", Network),
            ("\\\\srv\\share\\x.png", "\\\\?\\UNC\\srv\\other\\docs", Network),
            ("\\\\srv\\share\\x.png", "C:\\docs", Network),
        ];
        for (path, dir, want) in table {
            assert_eq!(image_reach(path, dir), want, "{path} from {dir}");
        }
    }

    #[test]
    fn the_setting_words_round_trip() {
        assert_eq!(ImageFrom::default(), ImageFrom::Computer);
        for v in [ImageFrom::Folder, ImageFrom::Computer, ImageFrom::Network, ImageFrom::Web] {
            assert_eq!(ImageFrom::parse(v.key()), Some(v));
        }
        assert_eq!(ImageFrom::Web.key(), "web");
        assert_eq!(ImageFrom::parse(" Network "), Some(ImageFrom::Network));
        assert_eq!(ImageFrom::parse("FOLDER"), Some(ImageFrom::Folder));
        assert_eq!(ImageFrom::parse(""), None);
        assert_eq!(ImageFrom::parse(" WEB "), Some(ImageFrom::Web));
        assert_eq!(ImageFrom::parse("internet"), None);
    }

    #[test]
    fn folder_reads_only_inside_the_folder() {
        let (root, dir) = setup("folder");
        let abs = root.join("pic.png").to_string_lossy().replace('\\', "/");
        let (n, ok) = one(&dir, "img/pic.png", ImageFrom::Folder);
        assert!(ok && n.is_empty(), "{n:?}");
        for src in ["../pic.png", &abs, "%2E%2E/pic.png", &format!("%2F{}", abs.trim_start_matches('/')), "img/../../pic.png"] {
            let (n, ok) = one(&dir, src, ImageFrom::Folder);
            assert!(!ok, "{src}");
            assert!(n.len() == 1 && n[0].contains(FOLDER_NOTE), "{src}: {n:?}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn folder_refuses_a_link_that_leads_out() {
        let (root, dir) = setup("link");
        std::os::unix::fs::symlink(root.join("pic.png"), dir.join("img/out.png")).unwrap();
        std::os::unix::fs::symlink(&root, dir.join("up")).unwrap();
        for src in ["img/out.png", "up/pic.png"] {
            let (n, ok) = one(&dir, src, ImageFrom::Folder);
            assert!(!ok && n[0].contains(FOLDER_NOTE), "{src}: {n:?}");
        }
        // The other settings follow the link
        let (_, ok) = one(&dir, "img/out.png", ImageFrom::Computer);
        assert!(ok);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn computer_reads_dot_dot_and_absolute_paths_but_not_another_server() {
        let (root, dir) = setup("computer");
        let abs = root.join("pic.png").to_string_lossy().replace('\\', "/");
        for src in ["../pic.png", "img/pic.png", &abs] {
            let (n, ok) = one(&dir, src, ImageFrom::Computer);
            assert!(ok && n.is_empty(), "{src}: {n:?}");
        }
        for src in ["\\\\srv\\share\\x.png", "//srv/share/x.png"] {
            let (n, ok) = one(&dir, src, ImageFrom::Computer);
            assert!(!ok && n.len() == 1 && n[0].contains(NETWORK_NOTE), "{src}: {n:?}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn network_is_not_refused_by_the_setting() {
        let (root, dir) = setup("network");
        // On Linux `//…` is a local path that does not exist: the ordinary note comes
        for src in ["//no-such-server-xyz/share/x.png", "\\\\no-such-server-xyz\\share\\x.png"] {
            let (n, ok) = one(&dir, src, ImageFrom::Network);
            assert!(!ok && n.len() == 1, "{src}: {n:?}");
            assert!(n[0].contains("絵を読み込めません"), "{n:?}");
            assert!(!n[0].contains("設定"), "{n:?}");
        }
        let (_, ok) = one(&dir, "../pic.png", ImageFrom::Network);
        assert!(ok);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn only_an_ordinary_file_is_read() {
        let (root, dir) = setup("kind");
        for from in [ImageFrom::Folder, ImageFrom::Computer, ImageFrom::Network] {
            for src in ["/dev/zero", "/dev/null", "img", "/proc/self/maps"] {
                let t = std::time::Instant::now();
                let (n, ok) = one(&dir, src, from);
                assert!(t.elapsed().as_secs() < 5, "{src} takes too long");
                assert!(!ok && n.len() == 1, "{src}: {n:?}");
            }
            for src in ["/dev/zero", "img"] {
                let (n, _) = one(&dir, src, if from == ImageFrom::Folder { ImageFrom::Computer } else { from });
                assert!(n[0].contains("ファイルではない"), "{src}: {n:?}");
            }
        }
        // A pipe is not opened (opening it would wait)
        let fifo = root.join("pipe.png");
        let c = std::ffi::CString::new(fifo.to_string_lossy().as_bytes()).unwrap();
        extern "C" {
            fn mkfifo(path: *const std::os::raw::c_char, mode: u32) -> i32;
        }
        assert_eq!(unsafe { mkfifo(c.as_ptr(), 0o600) }, 0);
        let (n, ok) = one(&dir, &fifo.to_string_lossy(), ImageFrom::Computer);
        assert!(!ok && n[0].contains("ファイルではない"), "{n:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_file_over_the_limit_is_refused() {
        let (root, dir) = setup("big");
        let size = png().len() as u64;
        for from in [ImageFrom::Folder, ImageFrom::Computer, ImageFrom::Network] {
            let mut d = read("![a](img/pic.png)\n");
            let n = load_images_with(&mut d, &dir, 150.0, None, from, size);
            assert!(n.is_empty(), "{n:?}");
            let mut d = read("![a](img/pic.png)\n");
            let n = load_images_with(&mut d, &dir, 150.0, None, from, size - 1);
            assert!(n.len() == 1 && n[0].contains("大きすぎます"), "{n:?}");
            assert!(d.paragraphs().next().unwrap().images_new[0].bytes.is_empty());
        }
        assert_eq!(IMAGE_FILE_MAX, 256 << 20);
        let mut d = read("![a](img/pic.png)\n");
        let n = load_images_with(&mut d, &dir, 150.0, None, ImageFrom::Folder, 1 << 20);
        assert!(n.is_empty(), "{n:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    // ---- web: the engine fetches nothing; it leaves the pictures and fills them later ----

    use crate::adoc::{fill_web_images, pending_web_urls};
    use std::collections::HashMap;

    /// A document that names the web pictures `a`, `b` and `a` again
    /// and a local picture that is missing
    fn web_doc() -> crate::Document {
        let text = "image::https://example.com/a.png[First]\n\nimage::http://example.com/b.png[]\n\n\
                    image::https://example.com/a.png[Again]\n\nimage::none.png[]\n";
        crate::adoc::parse(text).unwrap()
    }

    fn png_bytes() -> Vec<u8> {
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
        png.extend_from_slice(&[0, 0, 0, 96, 0, 0, 0, 48]);
        png.extend_from_slice(&[8, 6, 0, 0, 0]);
        png
    }

    #[test]
    fn web_leaves_web_pictures_pending_without_a_note() {
        let dir = std::env::temp_dir();
        let mut d = web_doc();
        let notes = load_images(&mut d, &dir, 150.0, None, ImageFrom::Web);
        // Only the missing local file is reported
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("none.png"), "{notes:?}");
        let ps: Vec<_> = d.paragraphs().collect();
        for i in 0..3 {
            assert!(ps[i].images_new[0].bytes.is_empty());
            assert_eq!(ps[i].style_id, None, "a waiting picture is not shown as missing");
        }
        assert_eq!(
            pending_web_urls(&d),
            vec!["https://example.com/a.png".to_string(), "http://example.com/b.png".to_string()],
            "each address once, in order"
        );
        // Nothing is lost for the text
        assert!(crate::adoc::write(&d).contains("image::https://example.com/a.png[First]"));
    }

    #[test]
    fn other_settings_refuse_web_pictures_and_name_the_setting() {
        let dir = std::env::temp_dir();
        for from in [ImageFrom::Folder, ImageFrom::Computer, ImageFrom::Network] {
            let mut d = web_doc();
            let notes = load_images(&mut d, &dir, 150.0, None, from);
            let web: Vec<_> = notes.iter().filter(|n| n.contains("Web の絵は読み込みません")).collect();
            assert_eq!(web.len(), 3, "{from:?}: {notes:?}");
            assert!(web.iter().all(|n| n.contains("画像を読み込む場所")), "{notes:?}");
            assert!(pending_web_urls(&d).is_empty());
            let ps: Vec<_> = d.paragraphs().collect();
            assert_eq!(ps[0].style_id.as_deref(), Some(crate::adoc::IMAGE_MISSING));
            assert_eq!(ps[0].runs[0].text, "[図: First]");
        }
    }

    #[test]
    fn web_also_loads_what_network_loads() {
        let (root, dir) = setup("webfiles");
        for src in ["img/pic.png", "../pic.png", "//srv/share/x.png"] {
            let (n_net, ok_net) = one(&dir, src, ImageFrom::Network);
            let (n_web, ok_web) = one(&dir, src, ImageFrom::Web);
            assert_eq!((n_net, ok_net), (n_web, ok_web), "{src}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn fill_puts_the_fetched_bytes_in_and_notes_each_failure() {
        let dir = std::env::temp_dir();
        let mut d = web_doc();
        load_images(&mut d, &dir, 150.0, None, ImageFrom::Web);
        let mut got: HashMap<String, Result<Vec<u8>, String>> = HashMap::new();
        got.insert("https://example.com/a.png".to_string(), Ok(png_bytes()));
        got.insert("http://example.com/b.png".to_string(), Err("時間切れです".to_string()));
        let notes = fill_web_images(&mut d, &got, 150.0, None);
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("http://example.com/b.png") && notes[0].contains("時間切れです"), "{notes:?}");
        let ps: Vec<_> = d.paragraphs().collect();
        // The same address twice is filled twice from one fetch
        for i in [0, 2] {
            assert_eq!(ps[i].images_new[0].bytes.len(), png_bytes().len());
            assert!((ps[i].images_new[0].w_mm - 25.4).abs() < 0.01);
        }
        assert_eq!(ps[1].runs[0].text, "[図: b.png]");
        assert!(pending_web_urls(&d).is_empty());
        // The addresses are still written back as they were
        let out = crate::adoc::write(&d);
        assert!(out.contains("image::https://example.com/a.png[First]") && out.contains("image::http://example.com/b.png[]"), "{out}");
    }

    #[test]
    fn fill_judges_the_bytes_and_not_what_the_server_said() {
        let dir = std::env::temp_dir();
        let mut d = crate::adoc::parse("image::https://example.com/page.png[x]\n\nimage::https://example.com/v.svg[y]\n").unwrap();
        load_images(&mut d, &dir, 150.0, None, ImageFrom::Web);
        let mut got: HashMap<String, Result<Vec<u8>, String>> = HashMap::new();
        // An HTML page under the name of a picture is not a picture
        got.insert("https://example.com/page.png".to_string(), Ok(b"<html><body>login</body></html>".to_vec()));
        got.insert("https://example.com/v.svg".to_string(), Ok(b"<svg xmlns='http://www.w3.org/2000/svg' width='10' height='10'/>".to_vec()));
        // Without the SVG callback an SVG cannot be shown
        let mut d2 = d.clone();
        let n = fill_web_images(&mut d2, &got, 150.0, None);
        assert_eq!(n.len(), 2, "{n:?}");
        assert!(n[0].contains("表示できません") && n[1].contains("SVG"), "{n:?}");
        // With the callback the SVG becomes the PNG it returns
        let svg = |_: &[u8]| -> Result<(Vec<u8>, u32, u32), String> { Ok((png_bytes(), 96, 48)) };
        let n = fill_web_images(&mut d, &got, 150.0, Some(&svg));
        assert_eq!(n.len(), 1, "{n:?}");
        let ps: Vec<_> = d.paragraphs().collect();
        assert_eq!(ps[1].images_new[0].bytes.len(), png_bytes().len());
        assert_eq!(ps[0].style_id.as_deref(), Some(crate::adoc::IMAGE_MISSING));
    }

    #[test]
    fn fill_leaves_a_picture_that_is_no_longer_waiting_or_has_another_address() {
        let dir = std::env::temp_dir();
        let mut d = web_doc();
        load_images(&mut d, &dir, 150.0, None, ImageFrom::Web);
        // While the fetch ran the user changed the first picture's address and removed the second
        if let crate::Block::Para(p) = &mut d.blocks[0] {
            p.images_new[0].src = Some("https://example.com/changed.png".to_string());
        }
        d.blocks.remove(1);
        let mut got: HashMap<String, Result<Vec<u8>, String>> = HashMap::new();
        got.insert("https://example.com/a.png".to_string(), Ok(png_bytes()));
        got.insert("http://example.com/b.png".to_string(), Ok(png_bytes()));
        let n = fill_web_images(&mut d, &got, 150.0, None);
        assert!(n.is_empty(), "{n:?}");
        let ps: Vec<_> = d.paragraphs().collect();
        assert!(ps[0].images_new[0].bytes.is_empty(), "the changed address is still waiting");
        assert_eq!(ps[1].images_new[0].bytes.len(), png_bytes().len(), "the same address is filled");
        assert_eq!(pending_web_urls(&d), vec!["https://example.com/changed.png".to_string()]);
        // Filling twice does nothing the second time
        let again = fill_web_images(&mut d, &got, 150.0, None);
        assert!(again.is_empty());
    }
}

// ---------------------------------------------------------------------------------------------
// Nesting limits: a hostile file must not overflow the stack of the whole app
// ---------------------------------------------------------------------------------------------

mod deep_nesting {
    use crate::md::{self, Block, Ext, Inline};

    const N: usize = 100_000;

    fn on_8mb<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        std::thread::Builder::new().stack_size(8 << 20).spawn(f).unwrap().join().unwrap()
    }

    /// The depth of a block tree, counted without recursion
    fn block_depth(blocks: &[Block]) -> usize {
        let mut deepest = 0;
        let mut stack: Vec<(&Block, usize)> = blocks.iter().map(|b| (b, 1)).collect();
        while let Some((b, d)) = stack.pop() {
            deepest = deepest.max(d);
            match b {
                Block::Quote(inner) => stack.extend(inner.iter().map(|b| (b, d + 1))),
                Block::List { items, .. } => {
                    stack.extend(items.iter().flat_map(|i| i.blocks.iter()).map(|b| (b, d + 1)))
                }
                _ => {}
            }
        }
        deepest
    }

    /// The depth of an inline tree, counted without recursion
    fn inline_depth(v: &[Inline]) -> usize {
        let mut deepest = 0;
        let mut stack: Vec<(&Inline, usize)> = v.iter().map(|i| (i, 1)).collect();
        while let Some((i, d)) = stack.pop() {
            deepest = deepest.max(d);
            match i {
                Inline::Emph(c) | Inline::Strong(c) | Inline::Strike(c) => stack.extend(c.iter().map(|i| (i, d + 1))),
                Inline::Link { text, .. } => stack.extend(text.iter().map(|i| (i, d + 1))),
                _ => {}
            }
        }
        deepest
    }

    /// All the text of the blocks, markers included, with no spaces
    fn text_of(blocks: &[Block]) -> String {
        fn inl(v: &[Inline], s: &mut String) {
            s.push_str(&md::plain(v));
        }
        let mut s = String::new();
        let mut stack: Vec<&Block> = blocks.iter().rev().collect();
        while let Some(b) = stack.pop() {
            match b {
                Block::Heading(_, v) | Block::Para(v) => inl(v, &mut s),
                Block::Quote(inner) => stack.extend(inner.iter().rev()),
                Block::List { items, .. } => stack.extend(items.iter().flat_map(|i| i.blocks.iter()).collect::<Vec<_>>().into_iter().rev()),
                Block::Code { text, .. } => s.push_str(text),
                _ => {}
            }
        }
        s.retain(|c| !c.is_whitespace());
        s
    }

    fn doc(src: String) -> Vec<Block> {
        on_8mb(move || {
            let p = md::parse_doc(&src, Ext::document());
            let blocks = p.blocks.clone();
            // the document model made from the same text, then everything dropped
            let _ = md::read(&src);
            drop(p);
            blocks
        })
    }

    #[test]
    fn quotes_in_a_row() {
        let b = doc(format!("{}x", "> ".repeat(N)));
        assert!(block_depth(&b) <= md::MAX_DEPTH + 1, "{}", block_depth(&b));
        // no marker and no text is lost: the deeper `>` stay as text
        assert_eq!(text_of(&b).matches('>').count(), N - md::MAX_DEPTH);
        assert!(text_of(&b).ends_with('x'));
    }

    #[test]
    fn list_markers_in_a_row() {
        let b = doc(format!("{}x", "- ".repeat(N)));
        assert!(block_depth(&b) <= md::MAX_DEPTH + 1, "{}", block_depth(&b));
        assert!(text_of(&b).ends_with('x'));
        let b = doc(format!("{}x", "1. ".repeat(N)));
        assert!(block_depth(&b) <= md::MAX_DEPTH + 1);
    }

    #[test]
    fn lists_nested_by_indentation() {
        // The text grows with the square of the depth, so the depth is smaller
        let n = 1_000;
        let src: String = (0..n).map(|k| format!("{}- x\n", "  ".repeat(k))).collect();
        let b = doc(src);
        assert!(block_depth(&b) <= md::MAX_DEPTH + 1, "{}", block_depth(&b));
        assert_eq!(text_of(&b).matches('x').count(), n);
    }

    #[test]
    fn quotes_and_lists_in_turn() {
        let b = doc(format!("{}x", "- > ".repeat(N / 2)));
        assert!(block_depth(&b) <= md::MAX_DEPTH + 1);
        let b = doc(format!("{}x", "> - ".repeat(N / 2)));
        assert!(block_depth(&b) <= md::MAX_DEPTH + 1);
    }

    #[test]
    fn quote_lines_with_more_markers_each_line() {
        let n = 3_000;
        let src: String = (1..=n).map(|k| format!("{}x\n", "> ".repeat(k))).collect();
        let b = doc(src);
        assert!(block_depth(&b) <= md::MAX_DEPTH + 1);
    }

    fn inline(src: String) -> Vec<Inline> {
        on_8mb(move || {
            let v = md::inlines(&src, Ext::document());
            // the paragraph made from it
            let _ = md::read(&src);
            v
        })
    }

    #[test]
    fn emphasis_marks_in_a_row() {
        let v = inline(format!("{}x{}", "*_".repeat(N / 2), "_*".repeat(N / 2)));
        assert!(inline_depth(&v) <= md::MAX_DEPTH + 1, "{}", inline_depth(&v));
        assert_eq!(md::plain(&v).chars().filter(|c| *c == 'x').count(), 1);
        let v = inline(format!("{}x{}", "**".repeat(N / 2), "**".repeat(N / 2)));
        assert!(inline_depth(&v) <= md::MAX_DEPTH + 1, "{}", inline_depth(&v));
        let v = inline(format!("{}x{}", "*a ".repeat(N / 4), "a* ".repeat(N / 4)));
        assert!(inline_depth(&v) <= md::MAX_DEPTH + 1, "{}", inline_depth(&v));
    }

    #[test]
    fn emphasis_deeper_than_the_limit_but_below_the_cap_of_runs() {
        // Fewer runs than the cap on runs, so that only the limit on nesting acts
        let v = inline(format!("{}x{}", "*_".repeat(1_500), "_*".repeat(1_500)));
        assert!(inline_depth(&v) <= md::MAX_DEPTH + 1, "{}", inline_depth(&v));
        let t = md::plain(&v);
        assert_eq!(t.matches('x').count(), 1);
        // marks that could not nest are text, so the line is not empty of them
        assert!(t.contains('*') && t.contains('_'));
        let v = inline(format!("{}x{}", "**".repeat(500), "**".repeat(500)));
        assert!(inline_depth(&v) <= md::MAX_DEPTH + 1, "{}", inline_depth(&v));
    }

    #[test]
    fn links_nested_below_the_limit_stay_links() {
        let v = inline(format!("{}x{}", "[".repeat(50), "](u)".repeat(50)));
        assert_eq!(inline_depth(&v), 51);
    }

    #[test]
    fn brackets_in_a_row() {
        let v = inline(format!("{}x{}", "[".repeat(N), "](u)"));
        assert!(inline_depth(&v) <= md::MAX_DEPTH + 1, "{}", inline_depth(&v));
        let v = inline(format!("{}x{}", "[".repeat(N), "]".repeat(N)));
        assert!(inline_depth(&v) <= md::MAX_DEPTH + 1, "{}", inline_depth(&v));
        let text = md::plain(&v);
        assert_eq!(text.matches('[').count(), N);
        assert_eq!(text.matches(']').count(), N);
        let v = inline(format!("{}x{}(u)", "[".repeat(N), "]".repeat(N)));
        assert!(inline_depth(&v) <= md::MAX_DEPTH + 1, "{}", inline_depth(&v));
        let v = inline(format!("{}x{}(u)", "![".repeat(N / 2), "]".repeat(N / 2)));
        assert!(inline_depth(&v) <= md::MAX_DEPTH + 1, "{}", inline_depth(&v));
    }

    #[test]
    fn nesting_below_the_limit_is_unchanged() {
        let n = md::MAX_DEPTH - 1;
        let b = doc(format!("{}x", "> ".repeat(n)));
        assert_eq!(block_depth(&b), n + 1);
        let b = doc(format!("{}x", "- ".repeat(n)));
        assert_eq!(block_depth(&b), n + 1);
        let v = inline("*a **b *c* b** a*".into());
        assert_eq!(inline_depth(&v), 4);
    }

    #[test]
    fn the_limit_is_100() {
        assert_eq!(md::MAX_DEPTH, 100);
    }
}

#[test]
fn heading_6_is_a_level_and_comes_back_as_six_hashes() {
    let src = "# One\n\n###### Six\n\nBody.\n";
    let d = read(src);
    let styles: Vec<ParaStyle> = d.paragraphs().map(|p| p.style).collect();
    assert_eq!(styles[1], ParaStyle::Heading(6));
    assert_eq!(write(&d).0, src);
    // A heading 6 made in the editor is written as six hashes
    let mut d = read("Text\n");
    if let Some(Block::Para(p)) = d.blocks.first_mut() { p.style = ParaStyle::Heading(6); }
    assert_eq!(write(&d).0, "###### Text\n");
}

// ---------------------------------------------------------------------------------------------
// Shapes in a Markdown document (md_shape.rs)
// ---------------------------------------------------------------------------------------------

mod shapes {
    use crate::doc::{DocShape, Document};
    use crate::md_shape as ms;
    use std::collections::HashMap;

    fn rect_with_text(text: &str) -> DocShape {
        DocShape {
            page: 0,
            x_mm: 20.0,
            y_mm: 40.5,
            w_mm: 50.0,
            h_mm: 30.0,
            look: book::SheetShape {
                kind: "rect".into(),
                fill: Some("4472C4".into()),
                line: Some("2F5597".into()),
                line_w: 1.0,
                text: Some(text.into()),
                text_fmt: book::TextFmt { align: book::HAlign::Center, anchor: book::TextAnchor::Middle, ..Default::default() },
                ..Default::default()
            },
            z: 0, boxed: None }
    }

    /// An opened file: a document read from `src`, its SVG files `files`, and the shapes adopted
    fn open(src: &str, files: &HashMap<String, String>) -> Document {
        let mut d = crate::md::read(src);
        ms::adopt(&mut d, &|u| files.get(u).cloned());
        d
    }

    /// A save: links the shapes, writes the files that changed, and returns the Markdown
    fn save(d: &mut Document, stem: &str, files: &mut HashMap<String, String>) -> String {
        let snapshot = files.clone();
        let made = ms::sync(d, stem, &|u| snapshot.contains_key(u), &|_| usize::MAX);
        for f in made {
            if !snapshot.get(&f.url).is_some_and(|old| ms::holds(old, &d.shapes[f.shape])) {
                files.insert(f.url, f.svg);
            }
        }
        crate::md::write(d).0
    }

    #[test]
    fn a_new_shape_is_saved_as_an_svg_with_its_definition_and_a_picture_line() {
        let mut d = crate::md::read("# 題\n\n本文です。\n");
        d.shapes.push(rect_with_text("日本語の図形"));
        let mut files = HashMap::new();
        let md = save(&mut d, "memo", &mut files);
        assert!(md.contains("![日本語の図形](images/memo-図形1.svg)"), "{md}");
        let svg = &files["images/memo-図形1.svg"];
        // The file is XML, draws the text as text and refers to no other file
        let mut r = quick_xml::Reader::from_str(svg);
        loop {
            if r.read_event().expect("the SVG is XML") == quick_xml::events::Event::Eof {
                break;
            }
        }
        assert!(svg.contains("<text") && svg.contains("日本語の図形"), "{svg}");
        assert!(svg.contains(ms::NS) && !svg.contains("href"), "{svg}");
        let back = ms::shape_of_svg(svg).expect("the definition is in the file");
        assert_eq!((back.w_mm, back.h_mm, back.look.kind.as_str()), (50.0, 30.0, "rect"));
        assert_eq!(back.look.text.as_deref(), Some("日本語の図形"));
    }

    #[test]
    fn opening_again_gives_the_same_shape_and_a_save_changes_nothing() {
        let mut d = crate::md::read("# 題\n\n本文です。\n\n終わり。\n");
        d.shapes.push(rect_with_text("中の文字"));
        let mut files = HashMap::new();
        let md = save(&mut d, "memo", &mut files);
        let mut again = open(&md, &files);
        assert_eq!(again.shapes.len(), 1);
        let (a, b) = (&d.shapes[0], &again.shapes[0]);
        assert_eq!((a.page, a.x_mm, a.y_mm, a.w_mm, a.h_mm), (b.page, b.x_mm, b.y_mm, b.w_mm, b.h_mm));
        assert_eq!(a.look.text, b.look.text);
        assert_eq!(a.look.fill, b.look.fill);
        // The picture line is not a block of the body
        assert_eq!(again.paragraphs().count(), d.paragraphs().count());
        let before = files.clone();
        let md2 = save(&mut again, "memo", &mut files);
        assert_eq!(md2, md, "the Markdown stays as it was");
        assert_eq!(files, before, "the SVG files stay as they were");
    }

    #[test]
    fn editing_the_text_of_a_shape_rewrites_only_its_svg() {
        let mut d = crate::md::read("本文です。\n");
        d.shapes.push(rect_with_text("前"));
        let mut files = HashMap::new();
        let md = save(&mut d, "memo", &mut files);
        let mut again = open(&md, &files);
        again.shapes[0].look.text = Some("後".into());
        let before = files.clone();
        let md2 = save(&mut again, "memo", &mut files);
        assert_eq!(md2, md.clone(), "the line of the Markdown is kept");
        assert_ne!(files["images/memo-図形1.svg"], before["images/memo-図形1.svg"]);
        assert!(files["images/memo-図形1.svg"].contains("後"));
        assert_eq!(files.len(), before.len());
    }

    #[test]
    fn a_kept_file_is_not_touched_when_the_source_is_kept() {
        // The source has its own way of writing the line; an unedited shape keeps it
        let mut d = crate::md::read("# 題\n\n本文です。\n");
        d.shapes.push(rect_with_text("a"));
        let mut files = HashMap::new();
        let md = save(&mut d, "memo", &mut files);
        let src = md.replace("![a](images/memo-図形1.svg)", "![ 図形の説明 ](images/memo-図形1.svg)");
        let mut again = open(&src, &files);
        assert_eq!(save(&mut again, "memo", &mut files), src);
    }

    #[test]
    fn a_deleted_shape_takes_its_picture_line_with_it() {
        let mut d = crate::md::read("本文です。\n");
        d.shapes.push(rect_with_text("消す"));
        let mut files = HashMap::new();
        let md = save(&mut d, "memo", &mut files);
        let mut again = open(&md, &files);
        again.shapes.clear();
        // (the blank line after the kept paragraph stays, as when any last block is deleted)
        assert_eq!(save(&mut again, "memo", &mut files).trim_end(), "本文です。");
    }

    #[test]
    fn two_shapes_get_two_names_and_an_existing_file_is_never_taken() {
        let mut d = crate::md::read("本文です。\n");
        d.shapes.push(rect_with_text("一"));
        d.shapes.push(rect_with_text("二"));
        let mut files = HashMap::new();
        files.insert("images/memo-図形1.svg".to_string(), "<svg xmlns=\"http://www.w3.org/2000/svg\"/>".to_string());
        let md = save(&mut d, "memo", &mut files);
        assert!(md.contains("images/memo-図形2.svg") && md.contains("images/memo-図形3.svg"), "{md}");
        assert!(!md.contains("memo-図形1.svg"), "{md}");
    }

    #[test]
    fn an_ordinary_svg_stays_a_picture() {
        let mut files = HashMap::new();
        files.insert("images/logo.svg".to_string(), "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"><rect width=\"10\" height=\"10\"/></svg>".to_string());
        let src = "![ロゴ](images/logo.svg)\n\n本文です。\n";
        let mut d = open(src, &files);
        assert!(d.shapes.is_empty());
        assert_eq!(d.blocks.len(), 2);
        assert_eq!(save(&mut d, "memo", &mut files), src);
    }

    #[test]
    fn a_damaged_definition_leaves_the_picture() {
        let mut files = HashMap::new();
        files.insert(
            "images/x.svg".to_string(),
            format!("<svg xmlns=\"http://www.w3.org/2000/svg\"><metadata><shape xmlns=\"{}\">{{\"v\":1,\"kind\":</shape></metadata></svg>", ms::NS),
        );
        let d = open("![x](images/x.svg)\n", &files);
        assert!(d.shapes.is_empty());
    }

    #[test]
    fn a_shape_without_a_line_is_listed_as_lost() {
        let mut d = crate::md::read("本文です。\n");
        d.shapes.push(rect_with_text("x"));
        let (_, lost) = crate::md::write(&d);
        assert!(lost.iter().any(|l| l.contains("図形")), "{lost:?}");
    }
}

/// HTML blocks (CommonMark 0.31 section 4.6). The examples are the spec's, written out from its
/// text; the expected blocks are what the spec's HTML output says, with Markdown inside read as
/// Markdown. Inline raw HTML is not read, so a `<em>` inside a paragraph stays text.
mod html_blocks {
    use crate::md::{parse, Block as B, Ext, Inline};

    fn doc(src: &str) -> Vec<B> {
        parse(src, Ext::document())
    }
    fn html(s: &str) -> B {
        B::Html(s.to_string())
    }
    fn is_para(b: &B, text: &str) -> bool {
        matches!(b, B::Para(v) if v == &vec![Inline::Text(text.to_string())])
    }
    fn is_emph(b: &B, text: &str) -> bool {
        matches!(b, B::Para(v) if v.len() == 1 && matches!(&v[0], Inline::Emph(e) if e == &vec![Inline::Text(text.to_string())]))
    }

    #[test]
    fn spec_148_a_table_with_a_pre_ends_at_the_blank_line() {
        // `<table><tr><td>\n<pre>\n**Hello**,` is a block of kind 6; `_world_.` is a paragraph,
        // and `</td></tr></table>` starts a block again
        let b = doc("<table><tr><td>\n<pre>\n**Hello**,\n\n_world_.\n</pre>\n</td></tr></table>");
        assert_eq!(b.len(), 3, "{b:?}");
        assert_eq!(b[0], html("<table><tr><td>\n<pre>\n**Hello**,"));
        assert!(matches!(&b[1], B::Para(v) if matches!(&v[0], Inline::Emph(_))));
        assert_eq!(b[2], html("</td></tr></table>"));
    }

    #[test]
    fn spec_149_a_table_is_one_block_and_the_indentation_stays() {
        let t = "<table>\n  <tr>\n    <td>\n           hi\n    </td>\n  </tr>\n</table>";
        let b = doc(&format!("{t}\n\nokay."));
        assert_eq!(b, vec![html(t), B::Para(vec![Inline::Text("okay.".into())])]);
    }

    #[test]
    fn spec_150_one_to_three_spaces_may_come_before_the_tag() {
        assert_eq!(doc(" <div>\n  *hello*\n         <foo><a>"), vec![html(" <div>\n  *hello*\n         <foo><a>")]);
    }

    #[test]
    fn spec_151_a_closing_tag_starts_a_block() {
        assert_eq!(doc("</div>\n*foo*"), vec![html("</div>\n*foo*")]);
    }

    #[test]
    fn spec_152_markdown_between_html_blocks_is_read() {
        let b = doc("<DIV CLASS=\"foo\">\n\n*Markdown*\n\n</DIV>");
        assert_eq!(b.len(), 3);
        assert_eq!(b[0], html("<DIV CLASS=\"foo\">"));
        assert!(is_emph(&b[1], "Markdown"));
        assert_eq!(b[2], html("</DIV>"));
    }

    #[test]
    fn spec_153_to_154_attributes_may_run_over_lines() {
        assert_eq!(doc("<div id=\"foo\"\n  class=\"bar\">\n</div>"), vec![html("<div id=\"foo\"\n  class=\"bar\">\n</div>")]);
        assert_eq!(doc("<div id=\"foo\" class=\"bar\n  baz\">\n</div>"), vec![html("<div id=\"foo\" class=\"bar\n  baz\">\n</div>")]);
    }

    #[test]
    fn spec_155_the_block_ends_at_a_blank_line() {
        let b = doc("<div>\n*foo*\n\n*bar*");
        assert_eq!(b.len(), 2);
        assert_eq!(b[0], html("<div>\n*foo*"));
        assert!(is_emph(&b[1], "bar"));
    }

    #[test]
    fn spec_156_to_160_a_tag_name_is_enough_whatever_follows() {
        for t in [
            "<div id=\"foo\"\n*hi*",
            "<div class\nfoo",
            "<div *???-&&&-<---\n*foo*",
            "<div><a href=\"bar\">*foo*</a></div>",
            "<table><tr><td>\nfoo\n</td></tr></table>",
        ] {
            assert_eq!(doc(t), vec![html(t)], "{t}");
        }
    }

    #[test]
    fn spec_161_a_fence_inside_the_block_is_text_of_it() {
        let t = "<div></div>\n``` c\nint x = 33;\n```";
        assert_eq!(doc(t), vec![html(t)]);
    }

    #[test]
    fn spec_162_to_166_kind_7_is_a_complete_tag_alone_on_its_line() {
        for t in ["<a href=\"foo\">\n*bar*\n</a>", "<Warning>\n*bar*\n</Warning>", "<i class=\"foo\">\n*bar*\n</i>", "</ins>\n*bar*", "<del>\n*foo*\n</del>"] {
            assert_eq!(doc(t), vec![html(t)], "{t}");
        }
    }

    #[test]
    fn spec_167_a_blank_line_ends_kind_7() {
        let b = doc("<del>\n\n*foo*\n\n</del>");
        assert_eq!(b.len(), 3);
        assert_eq!(b[0], html("<del>"));
        assert!(is_emph(&b[1], "foo"));
        assert_eq!(b[2], html("</del>"));
    }

    #[test]
    fn spec_168_a_tag_followed_by_text_is_a_paragraph() {
        let b = doc("<del>*foo*</del>");
        assert_eq!(b.len(), 1);
        assert!(matches!(&b[0], B::Para(_)), "{b:?}");
    }

    #[test]
    fn spec_169_a_pre_runs_to_the_line_with_the_closing_tag() {
        let t = "<pre language=\"haskell\"><code>\nimport Text.HTML.TagSoup\n\nmain :: IO ()\nmain = print $ parseTags tags\n</code></pre>";
        assert_eq!(doc(&format!("{t}\nokay")), vec![html(t), B::Para(vec![Inline::Text("okay".into())])]);
    }

    #[test]
    fn spec_170_to_172_script_and_style_run_over_blank_lines() {
        let s = "<script type=\"text/javascript\">\n// JavaScript example\n\ndocument.getElementById(\"demo\").innerHTML = \"Hello JavaScript!\";\n</script>";
        let b = doc(&format!("{s}\nokay"));
        assert_eq!(b[0], html(s));
        assert!(is_para(&b[1], "okay"));
        let y = "<style\n  type=\"text/css\">\nh1 {color:red;}\n\np {color:blue;}\n</style>";
        assert_eq!(doc(&format!("{y}\nokay"))[0], html(y));
        // No closing tag: the block runs to the end of the file
        let open = "<style\n  type=\"text/css\">\n\nfoo";
        assert_eq!(doc(open), vec![html(open)]);
    }

    #[test]
    fn spec_173_to_174_a_block_inside_a_quote_or_list_is_not_read() {
        // The spec makes an HTML block of it; this reader reads HTML blocks at the top level only
        assert!(matches!(&doc("> <div>\n> foo\n\nbar")[0], B::Quote(_)));
        assert!(matches!(&doc("- <div>\n- foo")[0], B::List { .. }));
    }

    #[test]
    fn spec_175_to_177_the_end_may_be_on_the_first_line() {
        let b = doc("<style>p{color:red;}</style>\n*foo*");
        assert_eq!(b[0], html("<style>p{color:red;}</style>"));
        assert!(is_emph(&b[1], "foo"));
        let b = doc("<!-- foo -->*bar*\n*baz*");
        assert_eq!(b[0], html("<!-- foo -->*bar*"));
        assert!(is_emph(&b[1], "baz"));
        assert_eq!(doc("<script>\nfoo\n</script>1. *bar*"), vec![html("<script>\nfoo\n</script>1. *bar*")]);
    }

    #[test]
    fn spec_178_to_181_comments_instructions_declarations_and_cdata() {
        let c = "<!-- Foo\n\nbar\n   baz -->";
        assert_eq!(doc(&format!("{c}\nokay"))[0], html(c));
        let p = "<?php\n\n  echo '>';\n\n?>";
        let b = doc(&format!("{p}\nokay"));
        assert_eq!(b[0], html(p));
        assert!(is_para(&b[1], "okay"));
        assert_eq!(doc("<!DOCTYPE html>"), vec![html("<!DOCTYPE html>")]);
        let d = "<![CDATA[\nfunction matchwo(a,b)\n{\n  if (a < b && a < 0) then {\n    return 1;\n\n  } else {\n\n    return 0;\n  }\n}\n]]>";
        let b = doc(&format!("{d}\nokay"));
        assert_eq!(b[0], html(d));
        assert!(is_para(&b[1], "okay"));
    }

    #[test]
    fn spec_182_to_183_four_spaces_make_code() {
        let b = doc("  <!-- foo -->\n\n    <!-- foo -->");
        assert_eq!(b[0], html("  <!-- foo -->"));
        assert_eq!(b[1], B::Code { lang: String::new(), text: "<!-- foo -->".into() });
        let b = doc("  <div>\n\n    <div>");
        assert_eq!(b[0], html("  <div>"));
        assert_eq!(b[1], B::Code { lang: String::new(), text: "<div>".into() });
    }

    #[test]
    fn spec_184_kind_6_interrupts_a_paragraph() {
        let b = doc("Foo\n<div>\nbar\n</div>");
        assert_eq!(b.len(), 2);
        assert!(is_para(&b[0], "Foo"));
        assert_eq!(b[1], html("<div>\nbar\n</div>"));
    }

    #[test]
    fn spec_185_text_after_the_block_without_a_blank_line_is_part_of_it() {
        assert_eq!(doc("<div>\nbar\n</div>\n*foo*"), vec![html("<div>\nbar\n</div>\n*foo*")]);
    }

    #[test]
    fn spec_186_kind_7_does_not_interrupt_a_paragraph() {
        let b = doc("Foo\n<a href=\"bar\">\nbaz");
        assert_eq!(b.len(), 1);
        assert!(matches!(&b[0], B::Para(_)));
    }

    #[test]
    fn spec_187_to_188_markdown_inside_depends_on_the_blank_lines() {
        let b = doc("<div>\n\n*Emphasized* text.\n\n</div>");
        assert_eq!(b.len(), 3);
        assert_eq!(b[0], html("<div>"));
        assert_eq!(b[2], html("</div>"));
        let t = "<div>\n*Emphasized* text.\n</div>";
        assert_eq!(doc(t), vec![html(t)]);
    }

    #[test]
    fn spec_189_a_table_with_blank_lines_is_five_blocks() {
        let b = doc("<table>\n\n<tr>\n\n<td>\nHi\n</td>\n\n</tr>\n\n</table>");
        assert_eq!(b, vec![html("<table>"), html("<tr>"), html("<td>\nHi\n</td>"), html("</tr>"), html("</table>")]);
    }

    #[test]
    fn spec_190_an_indented_cell_is_code() {
        let b = doc("<table>\n\n  <tr>\n\n    <td>\n      Hi\n    </td>\n\n  </tr>\n\n</table>");
        assert_eq!(b.len(), 5);
        assert_eq!(b[1], html("  <tr>"));
        assert_eq!(b[2], B::Code { lang: String::new(), text: "<td>\n  Hi\n</td>".into() });
        assert_eq!(b[3], html("  </tr>"));
    }

    #[test]
    fn the_flet_sets_show_html_as_text() {
        for set in ["none", "commonMark", "gitHubWeb", "gitHubFlavored"] {
            let b = parse("<div>\nfoo\n</div>", Ext::of(set));
            assert_eq!(b.len(), 1, "{set}");
            assert!(matches!(&b[0], B::Para(_)), "{set}: {b:?}");
        }
    }

    #[test]
    fn a_name_that_only_starts_like_a_block_tag_is_not_one() {
        // `<divider>` is not `<div>`; as a complete tag alone on the line it is kind 7
        assert!(matches!(&doc("<divider> x")[0], B::Para(_)));
        assert_eq!(doc("<divider>"), vec![html("<divider>")]);
        assert!(matches!(&doc("text <div>")[0], B::Para(_)));
    }

    #[test]
    fn the_columns_of_the_wordpress_import_nest_with_markdown_inside() {
        let src = "<div class=\"columns columns-2\">\n\n<div>\n\nLeft *text*.\n\n</div>\n\n<div>\n\nRight text.\n\n</div>\n\n</div>";
        let b = doc(src);
        assert_eq!(b.len(), 8, "{b:?}");
        assert_eq!(b[0], html("<div class=\"columns columns-2\">"));
        assert_eq!(b[1], html("<div>"));
        assert!(matches!(&b[2], B::Para(_)));
        assert_eq!(b[3], html("</div>"));
        assert_eq!(b[7], html("</div>"));
    }
}

/// The document model of an HTML block, the HTML export, and writing back
mod html_blocks_in_documents {
    use crate::doc::{Block, Document};

    const ARTICLE: &str = "---\ntitle: Gallery\n---\n\nFirst paragraph.\n\n<div class=\"gallery\" data-columns=\"3\">\n<figure><img src=\"a.png\" alt=\"A\"></figure>\n<figure><img src=\"b.png\" alt=\"B\"></figure>\n</div>\n\n<div class=\"columns columns-2\">\n\n<div>\n\nLeft *text* & more.\n\n</div>\n\n<div>\n\nRight text.\n\n</div>\n\n</div>\n\nLast paragraph.\n";

    fn body(d: &Document) -> String {
        crate::html_write::body(d)
    }

    #[test]
    fn the_html_export_is_raw_and_the_nesting_is_valid() {
        let d = crate::md::read(ARTICLE);
        let h = body(&d);
        assert!(!h.contains("&lt;div"), "{h}");
        assert!(!h.contains("&quot;"), "{h}");
        assert!(h.contains("<div class=\"gallery\" data-columns=\"3\">\n<figure><img src=\"a.png\" alt=\"A\"></figure>\n<figure><img src=\"b.png\" alt=\"B\"></figure>\n</div>"), "{h}");
        let at = |s: &str| h.find(s).unwrap_or_else(|| panic!("{s} in {h}"));
        // The columns open, the Markdown comes out as paragraphs inside them, and they close
        let cols = at("<div class=\"columns columns-2\">");
        let left = at("<em>text</em>");
        let right = at("Right text.");
        assert!(cols < left && left < right);
        assert!(h[cols..].contains("&amp; more"), "{h}");
        assert_eq!(h.matches("<div").count(), h.matches("</div>").count(), "{h}");
        // The paragraph after the columns is outside them
        assert!(at("Last paragraph.") > h.rfind("</div>").unwrap());
    }

    #[test]
    fn the_html_block_is_not_a_paragraph_of_text_with_markup_in_it() {
        let d = crate::md::read("<div class=\"x\">\nhi\n</div>\n");
        assert!(d.blocks.iter().all(|b| matches!(b, Block::Para(p) if !p.runs.iter().any(|r| r.text.contains("&lt;")))));
        assert_eq!(crate::md::write(&d).0, "<div class=\"x\">\nhi\n</div>\n");
    }

    #[test]
    fn the_generator_writes_an_html_block_as_it_is() {
        // With no kept source (a document made by hand, or one that was edited much)
        let mut d = crate::md::read(ARTICLE);
        d.keep = None;
        let out = crate::md::write(&d).0;
        assert!(out.contains("<div class=\"gallery\" data-columns=\"3\">\n<figure><img src=\"a.png\" alt=\"A\"></figure>\n<figure><img src=\"b.png\" alt=\"B\"></figure>\n</div>\n"), "{out}");
        assert!(out.contains("<div class=\"columns columns-2\">\n\n<div>\n\nLeft *text* & more.\n\n</div>"), "{out}");
        // And the written text reads as the same document
        let again = crate::md::read(&out);
        assert_eq!(body(&again), body(&d));
    }

    #[test]
    fn an_html_comment_with_a_blank_line_inside_is_one_block() {
        let src = "Before.\n\n<!-- one\n\ntwo -->\n\nAfter.\n";
        let mut d = crate::md::read(src);
        let h = body(&d);
        assert!(h.contains("<!-- one"), "{h}");
        assert!(h.contains("two -->"), "{h}");
        d.keep = None;
        assert_eq!(crate::md::write(&d).0, src);
    }

    #[test]
    fn a_markdown_document_saved_as_asciidoc_has_a_passthrough_block() {
        // The kept source is for the file it came from: another format is written from the model
        let mut d = crate::md::read("Text.\n\n<div class=\"gallery\">\n<figure><img src=\"a.png\"></figure>\n</div>\n");
        d.keep = None;
        let a = crate::adoc::write(&d);
        assert!(a.contains("++++\n<div class=\"gallery\">\n<figure><img src=\"a.png\"></figure>\n</div>\n++++"), "{a}");
    }
}
