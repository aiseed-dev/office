//! officework.doc — `ooxml`(docx)の Python 束縛。
//!
//! `sheet` と同じ論法: **原本を正として、変えた所だけ書き戻す。**
//! `Doc.open` が読んだバイトを抱えたまま、`save` が `ooxml::write_with` に渡すので、
//! 様式・ヘッダー・図形・変更履歴・こちらが読めなかった部品まで原本のまま残る。
//! python-docx が苦手なのはまさにそこ(理解できない部品を書き直してしまう)。
//!
//!     from officework import doc
//!     d = doc.Doc.open("報告書.docx")
//!     print(d.unsupported)     # 読めなかった物はここに出る(黙って落とさない)
//!     d[3].text = "差し替え"    # 段落の書式は据え置き
//!     d.replace("旧社名", "新社名")
//!     d.save("out.docx")
//!
//! **`typeset::Document` をそのまま見せない。** あれは組版の模型で、
//! `Run.size_pt` や `CharFormat` まで Python に出すと細かすぎる。
//! ここで見せるのは 文書 / 段落 / 表・行・セル の薄い層だけ。

use std::sync::{Arc, Mutex, MutexGuard};

use pyo3::exceptions::{PyIOError, PyIndexError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyDict;

use typeset::{Block, CharFormat, Document, Paragraph, Run};

/// 文書の中身。Doc / Paragraph / Table が同じ物を見るために1枚挟む
/// (pysheet の `Inner` と同じ作り)。
struct Inner {
    /// The file the data was read from, when parts of it are faulty (`allow_damaged=True`).
    /// It is never written over
    damaged: Option<ops::Damaged>,
    doc: Document,
    /// 開いた元のファイル。保存時に、こちらが作り直さない部品
    /// (図形・様式・変更履歴・読めなかった部品)を持ち越すために取っておく。
    /// **これが売り文句の土台** — 無いと python-docx と同じ問題を抱える
    original: Option<Vec<u8>>,
    /// 読めなかった物の帳簿。黙って落とさない(ooxml の Report と同じ)
    unsupported: Vec<(String, usize)>,
    /// For a document made by `fill_form`: the form and the data it was
    /// filled from, so the draw list can name the fields
    made_from: Option<(Document, book::Book)>,
    /// The document was read from an odt, or written as one: it holds what the
    /// odt said, so it is written as an odt as it stands
    odt_source: bool,
    /// The file the document was opened from. The folder of it decides the format that
    /// `save("x.html")` and `save("x.pdf")` use, and the folder of the formats
    source: Option<String>,
    /// The paragraphs of the header and of the footer were changed: what the pages are made of
    /// and the sections that show the same part take it at the next [`lock`]
    hf_edited: [bool; 2],
}

fn lock(inner: &Arc<Mutex<Inner>>) -> PyResult<MutexGuard<'_, Inner>> {
    let mut g = inner
        .lock()
        .map_err(|_| PyValueError::new_err("別の操作が失敗した後で、文書の状態が信用できない"))?;
    for (footer, edited) in [(false, g.hf_edited[0]), (true, g.hf_edited[1])] {
        if edited {
            g.doc.hf_part_mut(None, typeset::HfPart::Default, footer).sync_blocks(None);
            g.doc.share_hf(None, typeset::HfPart::Default, footer);
        }
    }
    g.hf_edited = [false; 2];
    Ok(g)
}

/// 段落の在り処。Python 側の handle は位置だけ持ち、中身は触るたびに引き直す
/// (pysheet の `PySheet { idx }` と同じ考え方)。
#[derive(Clone)]
enum Loc {
    /// 本文の blocks[i](必ず Block::Para)
    Body(usize),
    /// 表のセルの中の段落
    Cell { block: usize, row: usize, col: usize, para: usize },
    /// ヘッダー(`true`)/ フッター(`false`)の段落。
    /// **模型はここを段落の列で持っています** — 本家と同じように
    /// 揃えや書式を掛けられます(2026-08-28)
    HeadFoot { header: bool, para: usize },
}

impl Inner {
    /// Whether the document is native text (an `.adoc` or `.md` file, or a document that names
    /// a format): the formats of its folder look after it. A docx or odt has its own look.
    fn native(&self) -> bool {
        self.doc.format_name().is_some()
            || self.source.as_deref().is_some_and(|p| is_adoc(p) || is_md(p))
    }

    /// The folder whose `書式/` the document looks in: the folder of the file it was opened
    /// from, else the folder of the file being written (`out`)
    fn format_folder(&self, out: &str) -> std::path::PathBuf {
        let parent = |p: &str| {
            std::path::Path::new(p)
                .parent()
                .filter(|d| !d.as_os_str().is_empty())
                .map(|d| d.to_path_buf())
                .unwrap_or_else(|| std::path::PathBuf::from("."))
        };
        match &self.source {
            Some(src) => parent(src),
            None => parent(out),
        }
    }

    /// 本文の段落が blocks の何番目にいるか(順番どおり)。
    fn body_blocks(&self) -> Vec<usize> {
        self.doc
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| matches!(b, Block::Para(_)))
            .map(|(i, _)| i)
            .collect()
    }

    /// 表が blocks の何番目にいるか(順番どおり)。
    fn table_blocks(&self) -> Vec<usize> {
        self.doc
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| matches!(b, Block::Table(_)))
            .map(|(i, _)| i)
            .collect()
    }

    fn para(&self, loc: &Loc) -> Option<&Paragraph> {
        match loc {
            Loc::Body(b) => match self.doc.blocks.get(*b)? {
                Block::Para(p) => Some(p),
                _ => None,
            },
            Loc::HeadFoot { header, para } => {
                let hf = if *header { &self.doc.header } else { &self.doc.footer };
                hf.paragraphs.get(*para)
            }
            Loc::Cell { block, row, col, para } => match self.doc.blocks.get(*block)? {
                Block::Table(t) => t.rows.get(*row)?.get(*col)?.paragraphs.get(*para),
                _ => None,
            },
        }
    }

    fn para_mut(&mut self, loc: &Loc) -> Option<&mut Paragraph> {
        match loc {
            Loc::Body(b) => match self.doc.blocks.get_mut(*b)? {
                Block::Para(p) => Some(p),
                _ => None,
            },
            Loc::HeadFoot { header, para } => {
                self.hf_edited[!*header as usize] = true;
                let hf = if *header { &mut self.doc.header } else { &mut self.doc.footer };
                hf.paragraphs.get_mut(*para)
            }
            Loc::Cell { block, row, col, para } => match self.doc.blocks.get_mut(*block)? {
                Block::Table(t) => t.rows.get_mut(*row)?.get_mut(*col)?.paragraphs.get_mut(*para),
                _ => None,
            },
        }
    }

    fn table(&self, block: usize) -> Option<&typeset::Table> {
        match self.doc.blocks.get(block)? {
            Block::Table(t) => Some(t),
            _ => None,
        }
    }

    /// 途中の節(sectPr を持つ段落)が blocks の何番目にいるか(順番どおり)。
    /// 文書末の節はこれに含まれない(Document::sect_raw / page が持つ)
    fn section_blocks(&self) -> Vec<usize> {
        self.doc
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| matches!(b, Block::Para(p) if p.sect.is_some()))
            .map(|(i, _)| i)
            .collect()
    }

    /// 本文と表のセル、すべての段落の在り処を上から順に。
    /// `find` と `replace` が歩く順番でもある。
    fn all_locs(&self) -> Vec<Loc> {
        let mut out = Vec::new();
        for (bi, b) in self.doc.blocks.iter().enumerate() {
            match b {
                Block::Para(_) => out.push(Loc::Body(bi)),
                Block::Table(t) => {
                    for (ri, row) in t.rows.iter().enumerate() {
                        for (ci, cell) in row.iter().enumerate() {
                            for pi in 0..cell.paragraphs.len() {
                                out.push(Loc::Cell { block: bi, row: ri, col: ci, para: pi });
                            }
                        }
                    }
                }
            }
        }
        out
    }
}

/// 段落の字(run をつないだもの)。
fn para_text(p: &Paragraph) -> String {
    p.runs.iter().map(|r| r.text.as_str()).collect()
}

/// ページ番号の印を読める字に直す。
///
/// typeset はページ番号を私用領域の1字(`PAGE_MARK` = U+E000、総ページ数は
/// U+E001)で持ち、組むときに実際の番号にする。**Python へその字をそのまま
/// 出さない** — 見ても意味が分からず、比べる相手も持っていない。
/// `#`(ページ番号)と `##`(総ページ数)に置く。
///
/// **使うのはヘッダーとフッターだけ。** 段落やセルの字には掛けない —
/// あちらは `text` の代入や `replace` で書き戻す口があり、読んだ字と
/// 中の字が食い違うと「読んだままを戻したら壊れた」が起きるため。
fn marks_to_text(s: &str) -> String {
    s.replace(typeset::PAGES_MARK, "##").replace(typeset::PAGE_MARK, "#")
}

/// [`marks_to_text`] の逆。**`##` を先に見ます** — `#` から先に直すと
/// `##` が `#` 2つになり、総ページ数がページ番号2つに化けます。
fn text_to_marks(s: &str) -> String {
    s.replace("##", &typeset::PAGES_MARK.to_string())
        .replace('#', &typeset::PAGE_MARK.to_string())
}

/// 段落の字を丸ごと入れ替える。**段落の性質(見出し・寄せ・箇条書き・字下げ・
/// しおり・図・アンカー)はそのまま**で、run だけを1本に置き換える。
///
/// 書式は**先頭 run のものを継ぐ**。これは typeset の `set_paras_text`
/// (writer がセルとヘッダーの編集で使っている規則)と同じ — Python から
/// 触ったときと writer で打ったときで結果が変わらないようにする。
/// 継ぐ物には `CharFormat` を丸ごと含む(記入欄 `sdt` も継ぐ)。
/// **帳票の差し込みでは、記入欄が記入欄のまま残るのが正しい**ため。
///
/// 段落が空(run が無い)なら、既定の大きさの素の run を作る。
fn set_para_text(p: &mut Paragraph, text: &str) {
    let snap = p.snap_text();
    let (pt, font, fmt) = p
        .runs
        .first()
        .map(|r| (r.size_pt, r.font.clone(), r.fmt.clone()))
        .unwrap_or((None, None, CharFormat::default()));
    p.runs = vec![Run { text: text.to_string(), size_pt: pt, font, fmt }];
    p.follow_text(snap);
}

/// run の並びから、名前つき記入欄のまとまりを拾う → (名前, 始まり, 終わり)。
/// 記入欄(w:sdt)は fmt.sdt を持つ**連続した run** で、同じ欄の run は
/// 同じ中身の Sdt を指す。名前(w:tag)が空の欄は「名前で引く」対象にならない
fn sdt_groups(runs: &[typeset::Run]) -> Vec<(String, usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < runs.len() {
        let Some(sdt) = runs[i].fmt.sdt.clone() else {
            i += 1;
            continue;
        };
        let start = i;
        while i < runs.len() && runs[i].fmt.sdt.as_deref() == Some(sdt.as_ref()) {
            i += 1;
        }
        if !sdt.tag.is_empty() {
            out.push((sdt.tag.clone(), start, i));
        }
    }
    out
}

/// run の並びの中で `old` を `new` に置き換える。返りは置き換えた回数。
///
/// `text` の代入と違い、**run の切れ目をそのまま残す** — 見つかった所だけを
/// 差し替えるので、同じ段落の他の書式(太字の見出し語など)は動かない。
/// 差し替えた字は、見つかり始めた run の書式になる。
/// 帳票の差し込み(「旧社名」→「新社名」)はこちらが本筋。
fn replace_in_runs(runs: &mut [Run], old: &str, new: &str) -> usize {
    if old.is_empty() || runs.is_empty() {
        return 0;
    }
    let whole: String = runs.iter().map(|r| r.text.as_str()).collect();
    // run ごとの [始まり, 終わり)(バイト)
    let mut spans = Vec::with_capacity(runs.len());
    let mut at = 0usize;
    for r in runs.iter() {
        spans.push((at, at + r.text.len()));
        at += r.text.len();
    }
    // 見つかった所を左から、重ならないように拾う
    let mut hits: Vec<(usize, usize)> = Vec::new();
    let mut from = 0usize;
    while let Some(i) = whole[from..].find(old) {
        let s = from + i;
        hits.push((s, s + old.len()));
        from = s + old.len();
    }
    if hits.is_empty() {
        return 0;
    }
    // run ごとに、自分に掛かる部分だけを切り貼りする。
    // 掛かりが複数の run に跨るときは、**始まりを含む run が新しい字を持ち**、
    // 続きの run からは掛かった分を落とす
    for (ri, r) in runs.iter_mut().enumerate() {
        let (rs, re) = spans[ri];
        if rs == re {
            continue;
        }
        let mut out = String::new();
        let mut cur = rs; // この run で、まだ書き出していない位置
        for &(hs, he) in &hits {
            if he <= rs || hs >= re {
                continue; // 掛からない
            }
            let cut = hs.max(rs);
            out.push_str(&whole[cur..cut]);
            if hs >= rs {
                out.push_str(new); // 始まりを含む run だけが新しい字を持つ
            }
            cur = he.min(re);
        }
        if cur < re {
            out.push_str(&whole[cur..re]);
        }
        r.text = out;
    }
    hits.len()
}

/// 空のセル(空の段落を1つ持つ)。docx のセルは段落無しでは立たないので、
/// 表を組むとき・行や列を足すときはこれを敷く。
fn empty_cell() -> typeset::Cellbox {
    typeset::Cellbox {
        paragraphs: vec![Paragraph { line_spacing: 1.0, ..Default::default() }],
        ..Default::default()
    }
}

/// Python の添字(負も可)→ 0起点の位置。
fn resolve(i: isize, len: usize, what: &str) -> PyResult<usize> {
    let n = len as isize;
    let k = if i < 0 { i + n } else { i };
    if k < 0 || k >= n {
        return Err(PyIndexError::new_err(format!("{what}は {len} しかない: {i}")));
    }
    Ok(k as usize)
}

// ───────────────────────────────────────── 文書

/// docx の文書。
#[pyclass(name = "Doc", module = "officework.doc")]
struct PyDoc {
    inner: Arc<Mutex<Inner>>,
}

/// Loads the pictures a `.md` or `.adoc` file names, from where `from` allows; the return value
/// lists the ones that could not be loaded (and why).
///
/// With [`typeset::adoc::ImageFrom::Web`] the `http://` and `https://` pictures are fetched here
/// (Python waits, at most 60 seconds for all of them, with the GIL released) by the `webget`
/// crate, with the same limits as in the window of the writer.
fn load_pictures(py: Python<'_>, doc: &mut typeset::Document, path: &str, from: typeset::adoc::ImageFrom) -> Vec<String> {
    let dir = std::path::Path::new(path).parent().map(|d| d.to_path_buf()).unwrap_or_default();
    let mut notes = typeset::adoc::load_images(doc, &dir, 160.0, None, from);
    if from == typeset::adoc::ImageFrom::Web {
        let urls = typeset::adoc::pending_web_urls(doc);
        if !urls.is_empty() {
            let got = py.detach(|| webget::fetch_all(&urls, webget::TOTAL_TIMEOUT));
            notes.extend(typeset::adoc::fill_web_images(doc, &got, 160.0, None));
        }
    }
    notes
}

/// Reads the Parquet files of the `table::` tables of a text document into their tables
/// ([`typeset::fill_external_tables`]). The folder is the folder of the document. What could not
/// be read is returned, one thing per line.
fn fill_tables(doc: &mut typeset::Document, path: &str) -> Vec<String> {
    let dir = std::path::Path::new(path).parent().unwrap_or(std::path::Path::new("."));
    let dir = if dir.as_os_str().is_empty() { std::path::Path::new(".") } else { dir };
    typeset::fill_external_tables(doc, |e| pivot::parquet::load_data_table(dir, &e.target, false).map(Arc::new))
}

/// Raises one `UserWarning` (the call of the user is two frames up, past the Python wrapper)
fn warn_user(py: Python<'_>, msg: &str) -> PyResult<()> {
    let msg = std::ffi::CString::new(msg.replace('\0', " ")).unwrap_or_default();
    PyErr::warn(py, &py.get_type::<pyo3::exceptions::PyUserWarning>(), &msg, 3)
}

impl PyDoc {
    /// The reading of [`PyDoc::open`], for the kind of file the extension says
    fn open_file(py: Python<'_>, path: &str, lang: Option<&str>, images: Option<&str>, allow_damaged: bool) -> PyResult<PyDoc> {
        crate::set_language_of(lang);
        let from = match images {
            None => typeset::adoc::ImageFrom::default(),
            Some(w) => typeset::adoc::ImageFrom::parse(w).ok_or_else(|| {
                PyValueError::new_err(format!("images は \"folder\"・\"computer\"・\"network\"・\"web\" のどれか: {w}"))
            })?,
        };
        let bytes =
            std::fs::read(path).map_err(|e| PyIOError::new_err(format!("{path}: 読めない: {e}")))?;
        // **`.adoc` はネイティブの文書**(2026-09-04)。エンジンの adoc の読み手で
        // 読み、読めなかった物は帳簿へ(docx の Report と同じ扱い)
        if is_adoc(path) {
            let src = String::from_utf8(bytes)
                .map_err(|e| PyIOError::new_err(format!("{path}: UTF-8 として読めない: {e}")))?;
            let (mut doc, notes) = typeset::adoc::parse_full(&src)
                .map_err(|e| PyIOError::new_err(format!("{path}: adoc として読めない: {e}")))?;
            // Keep the text of each block (a file of one document only, as the app does), so
            // that a save writes the blocks that were not changed as they were read
            if matches!(typeset::adoc::parse_many_full(&src), Ok((d, _)) if d.len() == 1) {
                typeset::adoc::keep_source(&mut doc, &src);
            }
            // Pictures the text names are loaded as the argument `images` says (the network only for "web")
            let pics = load_pictures(py, &mut doc, path, from);
            // The rows of the `table::` tables are read from their Parquet files, which are
            // looked for in the folder of the document and under it only
            let tables = fill_tables(&mut doc, path);
            // The pictures and tables were filled in after reading: the blocks as they are now
            // count as unchanged
            typeset::adoc::seal(&mut doc);
            return Ok(PyDoc {
                inner: Arc::new(Mutex::new(Inner { hf_edited: [false; 2], damaged: None,
                    doc,
                    original: None,
                    unsupported: notes.into_iter().map(|n| { let k = ledger_count(&n); (n, k) }).chain(pics.into_iter().chain(tables).map(|n| (n, 1))).collect(),
                    made_from: None,
                    odt_source: false,
                source: None,
                })),
            });
        }
        // **A Markdown file is a document** (docs/design/markdown.ja.adoc): read by the engine's
        // reader into the same model as an `.adoc`
        if is_md(path) {
            let src = String::from_utf8(bytes)
                .map_err(|e| PyIOError::new_err(format!("{path}: UTF-8 として読めない: {e}")))?;
            let mut doc = typeset::md::read(&src);
            let pics = load_pictures(py, &mut doc, path, from);
            // The pictures were filled in after reading: the blocks as they are now count as unchanged
            typeset::md::seal(&mut doc);
            return Ok(PyDoc {
                inner: Arc::new(Mutex::new(Inner { hf_edited: [false; 2], damaged: None,
                    doc,
                    original: None,
                    unsupported: pics.into_iter().map(|n| (n, 1)).collect(),
                    made_from: None,
                    odt_source: false,
                source: None,
                })),
            });
        }
        // **An odt is read into the same model** (the odt crate), with its tracked
        // changes (`changes`, `accept_all_changes`…). `save("x.odt")` writes an odt
        if is_odt(path) {
            let (doc, rep) = odt::read(std::io::Cursor::new(&bytes))
                .map_err(|e| PyIOError::new_err(format!("{path}: odt として読めない: {e}")))?;
            return Ok(PyDoc {
                inner: Arc::new(Mutex::new(Inner { hf_edited: [false; 2], damaged: None,
                    doc,
                    original: None,
                    unsupported: rep.notes.into_iter().map(|n| (n, 1)).collect(),
                    made_from: None,
                    odt_source: true,
                source: None,
                })),
            });
        }
        // **A .doc (Word 97-2003) is read into the same model.** It keeps no original, so a
        // save writes a new docx, and `save("x.doc")` is refused
        if std::path::Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("doc")) {
            let (doc, rep) = ooxml::word97::read(std::io::Cursor::new(&bytes))
                .map_err(|e| PyIOError::new_err(format!("{path}: doc として読めない: {e}")))?;
            return Ok(PyDoc {
                inner: Arc::new(Mutex::new(Inner { hf_edited: [false; 2], damaged: None,
                    doc,
                    original: None,
                    unsupported: rep.unsupported,
                    made_from: None,
                    odt_source: false,
                source: None,
                })),
            });
        }
        let (doc, rep) = ooxml::read_damaged(std::io::Cursor::new(&bytes))
            .map_err(|e| PyIOError::new_err(format!("{path}: docx として読めない: {e}")))?;
        let damaged = crate::damaged_file(path, &rep.broken, allow_damaged)?;
        Ok(PyDoc {
            inner: Arc::new(Mutex::new(Inner { hf_edited: [false; 2], damaged,
                doc,
                // The parts carried over by a save come from what was read
                original: Some(rep.repaired.unwrap_or(bytes)),
                unsupported: rep.unsupported,
                made_from: None,
                odt_source: false,
                source: None,
            })),
        })
    }
}

#[pymethods]
impl PyDoc {
    /// 空の文書。
    ///
    /// `lang` は組むときの言語です(`"ja"`, `"en"` など)。渡さなければ
    /// 設定ファイルと OS の言語から決めます(2026-08-30)。
    #[new]
    #[pyo3(signature = (lang = None))]
    fn new(lang: Option<&str>) -> PyDoc {
        crate::set_language_of(lang);
        let mut doc = Document { kinsoku_rules: typeset::KinsokuRules::high(), ..Default::default() };
        // まっさらの文書が保存で持つスタイル定義と**一覧を一致させる** —
        // 書かれる物が見えない一覧は嘘になる。
        //
        // 出どころは同梱の既定のテンプレートです(2026-08-27)。前は
        // 4つ決め打ちで、実際に書かれる 23 個と食い違っていました
        doc.styles.push(typeset::StyleInfo {
            id: "Normal".into(),
            name: "Normal".into(),
            kind: "paragraph".into(),
            look: Default::default(),
            ..Default::default()
        });
        for d in &typeset::theme::default_theme().styles {
            if d.name == "本文" {
                continue;
            }
            let (id, name) = ooxml::style_names(&d.name);
            doc.styles.push(typeset::StyleInfo {
                id,
                name,
                kind: "paragraph".into(),
                look: Default::default(),
                ..Default::default()
            });
        }
        PyDoc {
            inner: Arc::new(Mutex::new(Inner { hf_edited: [false; 2], damaged: None,
                doc,
                original: None,
                unsupported: Vec::new(),
                made_from: None,
                odt_source: false,
                source: None,
            })),
        }
    }

    /// docx を開く。**元のバイトを抱えたまま**持つ(`save` で使う)。
    ///
    /// `lang` は [`PyDoc::new`] と同じです。
    ///
    /// `images` is for an `.adoc` or `.md` file: where the pictures it names are loaded from.
    /// `"folder"` reads only the folder of the file and below it, `"computer"` (the default)
    /// also reads a path with `..` or an absolute path, `"network"` also reads `\\server\share\…`,
    /// and `"web"` also fetches `http://` and `https://` pictures (Python waits for them; see the
    /// manual for the limits). Only ordinary files up to 256 MB are read. Another word raises
    /// `ValueError`.
    #[staticmethod]
    #[pyo3(signature = (path, lang = None, images = None, allow_damaged = false))]
    fn open(py: Python<'_>, path: &str, lang: Option<&str>, images: Option<&str>, allow_damaged: bool) -> PyResult<PyDoc> {
        let d = Self::open_file(py, path, lang, images, allow_damaged)?;
        lock(&d.inner)?.source = Some(path.to_string());
        Ok(d)
    }

    /// **Fill a template with data** (forms, 2026-08-17).
    ///
    /// This is a different thing from [`fill`](Self::fill), which writes one
    /// entry field. That one handles a single field; this one handles the whole
    /// template.
    ///
    /// It replaces `{{member}}`, and a table row that contains `{{群.項目}}` is
    /// repeated once per data row. **This rewrites the document** (save under
    /// another name first if you want to keep the template).
    ///
    /// A name that is not in the data is left as `{{member}}` and reported in the
    /// return value. Blanking it would quietly produce an invoice with an empty
    /// amount field.
    ///
    /// ```python
    /// d = doc.Doc.open("請求書.docx")
    /// d.render({"宛名": "みほん商事", "合計": "3,000"},
    ///          {"明細": [{"品名": "鉛筆", "数量": "10"},
    ///                    {"品名": "消しゴム", "数量": "5"}]})
    /// d.save("out.docx")
    /// ```
    /// A Word template filled in place (ooxml::patch): only the text of the
    /// marks and the mail merge fields changes; the rest of the file is
    /// copied as it was. Returns the names the data lacks altogether
    #[staticmethod]
    fn fill_template(template: &str, data: &crate::PyBook, out: &str) -> PyResult<Vec<String>> {
        let bytes = std::fs::read(template)
            .map_err(|e| PyIOError::new_err(format!("{template}: 読めない: {e}")))?;
        let book = crate::lock(&data.inner)?.book.clone();
        let (filled, missing) = ooxml::patch::fill_template(&bytes, &book).map_err(PyValueError::new_err)?;
        std::fs::write(out, filled).map_err(|e| PyIOError::new_err(format!("{out}: 書けない: {e}")))?;
        Ok(missing)
    }

    /// A document form filled from a data book (a sheet `Book`), with the
    /// marks of sheet forms. Returns the filled document and the names the
    /// data lacks altogether
    #[staticmethod]
    fn fill_form(form: &PyDoc, data: &crate::PyBook) -> PyResult<(PyDoc, Vec<String>, Vec<(String, u32, u32)>)> {
        let book = crate::lock(&data.inner)?.book.clone();
        let g = lock(&form.inner)?;
        let f = ops::drawlist::fill_doc_form(&g.doc, &book).map_err(PyValueError::new_err)?;
        let overflow: Vec<(String, u32, u32)> =
            f.overflow.iter().map(|o| (o.table.clone(), *o.rows.start(), *o.rows.end())).collect();
        let (doc, missing) = (f.doc, f.missing);
        Ok((
            PyDoc {
                inner: Arc::new(Mutex::new(Inner { hf_edited: [false; 2], damaged: None,
                    doc,
                    original: g.original.clone(),
                    unsupported: g.unsupported.clone(),
                    made_from: Some((g.doc.clone(), book)),
                    odt_source: false,
                source: None,
                })),
            },
            missing,
            overflow,
        ))
    }

    // The draw list as JSON text (docs/design/drawlist.ja.adoc); a document
    // made by `fill_form` also lists its fields
    fn draw_list(&self) -> PyResult<String> {
        let g = lock(&self.inner)?;
        let v = match &g.made_from {
            Some((form, data)) => ops::drawlist::doc_form(form, data, &g.doc),
            None => ops::drawlist::doc(&g.doc),
        }
        .map_err(PyValueError::new_err)?;
        Ok(v.to_string())
    }

    #[pyo3(signature = (values, rows = None))]
    fn render(
        &self,
        values: std::collections::BTreeMap<String, String>,
        rows: Option<std::collections::BTreeMap<String, Vec<std::collections::BTreeMap<String, String>>>>,
    ) -> PyResult<String> {
        let mut d = typeset::fill::Data { values, rows: rows.unwrap_or_default() };
        // 数でも文字でも受けたいので、値はここまでで文字にしてもらう
        let _ = &mut d;
        let mut g = lock(&self.inner)?;
        let (out, rep) = typeset::fill::fill(&g.doc, &d);
        g.doc = out;
        Ok(rep.summary())
    }

    /// The parts that could not be read in full (a damaged file opened with
    /// `allow_damaged=True`); empty when the file was read whole
    #[getter]
    fn damaged_parts(&self) -> PyResult<Vec<String>> {
        Ok(lock(&self.inner)?.damaged.as_ref().map(|d| d.parts.clone()).unwrap_or_default())
    }

    /// 保存する。開いた元のファイルがあれば `ooxml::write_with` に渡し、
    /// **こちらが作り直さない部品は原本のまま持ち越す**(様式・図形・変更履歴・
    /// 読めなかった部品)。openpyxl / python-docx との違いはここ。
    ///
    /// 拡張子が `.pdf` なら紙に、`.png` なら絵になります。`dpi` は絵の
    /// 細かさで、既定は 150 です(`.png` のときだけ効きます)。
    #[pyo3(signature = (path, dpi = None))]
    fn save(&self, py: Python<'_>, path: &str, dpi: Option<f32>) -> PyResult<()> {
        let mut g = lock(&self.inner)?;
        crate::refuse_damaged(&g.damaged, path)?;
        // **`.adoc` は本文をそのまま字で**(2026-09-04)。docx から開いた物も
        // adoc で保存できる(蒸留の出口の1つ)。git で差分を読める大きさを超える物は、
        // 書いたうえで警告する(docs/design/large-table.ja.adoc)
        if is_adoc(path) {
            let (text, notes) = typeset::adoc::write_with_notes(&g.doc);
            drop(g);
            std::fs::write(path, text).map_err(|e| PyIOError::new_err(format!("{path}: 書けない: {e}")))?;
            if notes.text_only_paragraphs > 0 {
                warn_user(
                    py,
                    &format!(
                        "{} 個の段落は、書式が変わる回数が {} 回を超えているので、文字だけを書きました。docx と odt には書式も書きます。",
                        notes.text_only_paragraphs,
                        typeset::adoc::MAX_FORMAT_CHANGES
                    ),
                )?;
            }
            if !notes.long_tables.is_empty() {
                let list: Vec<String> = notes
                    .long_tables
                    .iter()
                    .map(|(t, n)| if t.is_empty() { format!("{n} 行") } else { format!("{t}({n} 行)") })
                    .collect();
                warn_user(
                    py,
                    &format!(
                        "次の表は {} 行を超えています: {}。adoc に書く表は、git で差分を読めるように、200 行までを目安にしています。大きな表は、Parquet のファイルに分けて table:: の行で指せます。",
                        typeset::adoc::WARN_TABLE_ROWS,
                        list.join("、")
                    ),
                )?;
            }
            return Ok(());
        }
        // **`.md` is Markdown**: what Markdown cannot hold is added to `unsupported`, as for an
        // odt. A picture with no file name is written next to the text (`images/図1.png`)
        if is_md(path) {
            let dir = std::path::Path::new(path).parent().unwrap_or(std::path::Path::new("."));
            for (rel, bytes) in typeset::adoc::assign_image_paths(&mut g.doc) {
                let to = dir.join(&rel);
                if let Some(d) = to.parent() {
                    std::fs::create_dir_all(d).map_err(|e| PyIOError::new_err(format!("{path}: 書けない: {e}")))?;
                }
                std::fs::write(&to, bytes.as_slice()).map_err(|e| PyIOError::new_err(format!("{path}: 書けない: {e}")))?;
            }
            // A name given in Python (`d.format = "通知文"`) goes to the front matter
            if let Some(n) = g.doc.format_name().map(str::to_string) {
                g.doc.set_format_name(Some(&n), true);
            }
            let (text, lost) = typeset::md::write(&g.doc);
            std::fs::write(path, text).map_err(|e| PyIOError::new_err(format!("{path}: 書けない: {e}")))?;
            for n in lost {
                match g.unsupported.iter_mut().find(|(k, _)| *k == n) {
                    Some((_, c)) => *c += 1,
                    None => g.unsupported.push((n, 1)),
                }
            }
            return Ok(());
        }
        // **`.png` なら絵にします**(2026-08-29)。頁ごとに1枚で、
        // 2枚目からは名前に `-2`・`-3` が付きます
        if std::path::Path::new(path)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("png"))
        {
            ops::png::doc(&g.doc, None, std::path::Path::new(path), dpi.unwrap_or(ops::png::DPI))
                .map_err(|e| PyIOError::new_err(format!("{path}: PNG にできない: {e}")))?;
            return Ok(());
        }
        // **`.pdf` なら紙にします**(2026-08-27 発注者「エンジンで pdf を
        // つくるところまで」)。新しい口は作りません — 拡張子で行き先が
        // 決まるのは、この階が前からやっていることです。
        //
        // openpyxl にも python-docx にも無い所です。本家は組版を持たないので
        // PDF を作れず、有料の別実装を買うか LibreOffice を裏で起こすしか
        // ありません
        if std::path::Path::new(path)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        {
            // **The format of the document is used as the app uses it** (the folder of the
            // document, the name in its head, the print variant `書式/名前-印刷.toml` when
            // there is one). A docx or odt has no format of the folder: the built-in default
            let theme = g.native().then(|| {
                typeset::theme::resolve(Some(&g.format_folder(path)), g.doc.format_name(), Some("印刷")).0
            });
            return ops::pdf::doc(&g.doc, theme.as_ref(), std::path::Path::new(path))
                .map_err(|e| PyIOError::new_err(format!("{path}: PDF にできない: {e}")));
        }
        // **`.html` is one page of HTML** with the look as CSS in it. The format is the web
        // variant `書式/名前-web.toml` of the document's format when there is one. The
        // pictures are written beside it
        if std::path::Path::new(path)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"))
        {
            let folder = g.format_folder(path);
            let (theme, _) = if g.native() {
                typeset::theme::resolve(Some(&folder), g.doc.format_name(), Some("web"))
            } else {
                (typeset::theme::user_theme(&typeset::theme::config_dir()), None)
            };
            let page = typeset::html_write::page(&g.doc, &theme);
            drop(g);
            std::fs::write(path, &page.html).map_err(|e| PyIOError::new_err(format!("{path}: 書けない: {e}")))?;
            let dir = std::path::Path::new(path).parent().unwrap_or(std::path::Path::new("."));
            for (rel, bytes) in &page.assets {
                // Nothing is written outside the folder of the page
                let Some(to) = typeset::html_write::asset_place(dir, rel) else { continue };
                if let Some(d) = to.parent() {
                    std::fs::create_dir_all(d).map_err(|e| PyIOError::new_err(format!("{path}: 書けない: {e}")))?;
                }
                std::fs::write(&to, bytes.as_slice()).map_err(|e| PyIOError::new_err(format!("{path}: 書けない: {e}")))?;
            }
            return Ok(());
        }
        // An odt is written from the model: the names under which the odt could
        // not hold something are added to `unsupported` (`保存で失われる`). A document
        // that was not read from an odt first gets its styles worked out, as the
        // PDF does
        if is_odt(path) {
            let doc = if g.odt_source {
                g.doc.clone()
            } else {
                typeset::theme::compose(&g.doc, &typeset::theme::default_theme())
            };
            let mut buf = std::io::Cursor::new(Vec::new());
            // An `.ott` is written as the template type
            let _target = book::macros::TargetGuard::new(std::path::Path::new(path));
            let rep = odt::write_with(&doc, &mut buf, &odt::WriteOptions::default())
                .map_err(|e| PyIOError::new_err(format!("{path}: 書けない: {e}")))?;
            std::fs::write(path, buf.into_inner())
                .map_err(|e| PyIOError::new_err(format!("{path}: 書けない: {e}")))?;
            for n in rep.notes {
                match g.unsupported.iter_mut().find(|(k, _)| *k == n) {
                    Some((_, c)) => *c += 1,
                    None => g.unsupported.push((n, 1)),
                }
            }
            g.odt_source = true;
            return Ok(());
        }
        // A .doc (Word 97-2003) is read but never written; docx content under a .doc name
        // would not open in Word
        if std::path::Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("doc")) {
            return Err(PyIOError::new_err(format!("{path}: doc には書けません。.docx で保存してください")));
        }
        // **図形はそのページの段落へ結び付けてから書きます。** docx は
        // 「何ページ目か」を持てないので、組み上がりを見ないと置き場が
        // 決まりません(2026-08-29)
        let doc = if g.doc.shapes.is_empty() {
            g.doc.clone()
        } else {
            paper::doc_with_shapes(&g.doc)
        };
        let mut buf = std::io::Cursor::new(Vec::new());
        // .docm and .dotm keep the VBA project of the file that was opened (never run)
        let _target = book::macros::TargetGuard::new(std::path::Path::new(path));
        let rep = match &g.original {
            Some(bytes) => ooxml::write_with_report(&doc, Some(std::io::Cursor::new(bytes)), None, &mut buf),
            None => ooxml::write_with_report(&doc, None::<std::io::Cursor<Vec<u8>>>, None, &mut buf),
        }
        .map_err(|e| PyIOError::new_err(format!("{path}: 書けない: {e}")))?;
        std::fs::write(path, buf.into_inner())
            .map_err(|e| PyIOError::new_err(format!("{path}: 書けない: {e}")))?;
        // What the docx could not hold is added to `unsupported`, as for an odt
        for n in rep.notes {
            match g.unsupported.iter_mut().find(|(k, _)| *k == n) {
                Some((_, c)) => *c += 1,
                None => g.unsupported.push((n, 1)),
            }
        }
        Ok(())
    }

    /// The name of the format the document uses (`:書式:` of an `.adoc`, `書式:` in the front
    /// matter of an `.md`), or `None` when it names none (it then uses the format `標準` of its
    /// folder). Setting `None` or an empty string removes the name.
    #[getter(format)]
    fn format_name(&self) -> PyResult<Option<String>> {
        Ok(lock(&self.inner)?.doc.format_name().map(str::to_string))
    }

    #[setter(format)]
    fn set_format(&self, name: Option<String>) -> PyResult<()> {
        let mut g = lock(&self.inner)?;
        let markdown = g.source.as_deref().is_some_and(is_md);
        let name = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
        g.doc.set_format_name(name.as_deref(), markdown);
        Ok(())
    }

    /// **Splits a document into the text and the format** (the same as File > "Make it an
    /// adoc (separate the body and the format)" of the app). `path` is the `.adoc` to write; the
    /// format is written as `書式/<name>.toml` in its folder, `<name>` being the file name of
    /// the `.adoc` without the extension (`<name>-2` when the folder has a format of that name
    /// already, so no other document changes its look). The text names the format with
    /// `:書式:`. Pictures are written beside the text. Returns the format file written.
    fn save_adoc(&self, py: Python<'_>, path: &str) -> PyResult<String> {
        let g = lock(&self.inner)?;
        crate::refuse_damaged(&g.damaged, path)?;
        let (mut body, theme, _report) = typeset::distill::distill(&g.doc);
        drop(g);
        let adoc_at = std::path::Path::new(path);
        let folder = adoc_at
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .map(|d| d.to_path_buf())
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let base = adoc_at
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| PyValueError::new_err(format!("{path}: 名前がありません")))?;
        let name = if typeset::theme::find_in_folder(&folder, Some(&base), None).is_some() {
            typeset::theme::free_name(&folder, &base)
        } else {
            base
        };
        let toml_at = typeset::theme::format_file(&folder, &name, None);
        // The format is written complete: it decides the look by itself
        let complete = typeset::theme::complete(theme, &typeset::theme::config_dir());
        std::fs::create_dir_all(folder.join(typeset::theme::FORMAT_DIR))
            .and_then(|_| std::fs::write(&toml_at, typeset::theme::write(&complete)))
            .map_err(|e| PyIOError::new_err(format!("{}: 書けない: {e}", toml_at.display())))?;
        body.set_format_name(Some(&name), false);
        for (rel, bytes) in typeset::adoc::assign_image_paths(&mut body) {
            let to = folder.join(&rel);
            if let Some(d) = to.parent() {
                std::fs::create_dir_all(d).map_err(|e| PyIOError::new_err(format!("{path}: 書けない: {e}")))?;
            }
            std::fs::write(&to, bytes.as_slice()).map_err(|e| PyIOError::new_err(format!("{path}: 書けない: {e}")))?;
        }
        let (text, notes) = typeset::adoc::write_with_notes(&body);
        std::fs::write(path, text).map_err(|e| PyIOError::new_err(format!("{path}: 書けない: {e}")))?;
        if notes.text_only_paragraphs > 0 {
            warn_user(
                py,
                &format!(
                    "{} 個の段落は、書式が変わる回数が {} 回を超えているので、文字だけを書きました。",
                    notes.text_only_paragraphs,
                    typeset::adoc::MAX_FORMAT_CHANGES
                ),
            )?;
        }
        Ok(toml_at.to_string_lossy().to_string())
    }

    // ── ブロックの語彙(2026-09-04。docs/design/agent.ja.adoc「Python の文書 API も
    // ブロックに」)。エージェントの道具・MCP の `doc_*`・writer の受け口と同じ名前で、
    // ブロック(段落・見出し・表)の番号で AsciiDoc の字を読み書きする。実体は
    // typeset::blocks ──

    /// 文書全体を AsciiDoc の字で
    fn adoc(&self) -> PyResult<String> {
        let g = lock(&self.inner)?;
        Ok(typeset::adoc::write(&g.doc))
    }

    /// 地図: 題と見出しの一覧 `[(番号, 段, 字), …]`。段は題が 0、`==` が 1
    fn outline(&self) -> PyResult<Vec<(usize, u8, String)>> {
        let g = lock(&self.inner)?;
        Ok(typeset::blocks::outline(&g.doc).into_iter().map(|h| (h.index, h.level, h.text)).collect())
    }

    /// ブロックの数
    fn block_count(&self) -> PyResult<usize> {
        Ok(lock(&self.inner)?.doc.blocks.len())
    }

    /// ブロック `start`〜`end`(両端を含む。`end` を省けば1つ)を
    /// `[(番号, 照合の字, AsciiDoc), …]` で読む
    #[pyo3(signature = (start, end = None))]
    fn blocks(&self, start: usize, end: Option<usize>) -> PyResult<Vec<(usize, String, String)>> {
        let g = lock(&self.inner)?;
        typeset::blocks::read(&g.doc, start, end.unwrap_or(start))
            .map(|v| v.into_iter().map(|b| (b.index, b.stamp, b.adoc)).collect())
            .map_err(PyValueError::new_err)
    }

    /// ブロック `start`〜`end` を AsciiDoc の断片で書き替える。`stamps` に読んだ時の
    /// 照合の字を並べると、その間に変わっていたら断る。返りは入れた数
    #[pyo3(signature = (start, end, adoc, stamps = None))]
    fn replace_blocks(&self, start: usize, end: usize, adoc: &str, stamps: Option<Vec<String>>) -> PyResult<usize> {
        let mut g = lock(&self.inner)?;
        typeset::blocks::replace(&mut g.doc, start, end, adoc, stamps.as_deref()).map_err(PyValueError::new_err)
    }

    /// ブロック `at` の前に断片を差し込む。`at` が数と同じなら末尾。返りは入れた数
    fn insert_blocks(&self, at: usize, adoc: &str) -> PyResult<usize> {
        let mut g = lock(&self.inner)?;
        typeset::blocks::insert(&mut g.doc, at, adoc).map_err(PyValueError::new_err)
    }

    /// ブロック `start`〜`end` を消す。返りは消した数
    #[pyo3(signature = (start, end = None, stamps = None))]
    fn delete_blocks(&self, start: usize, end: Option<usize>, stamps: Option<Vec<String>>) -> PyResult<usize> {
        let mut g = lock(&self.inner)?;
        typeset::blocks::delete(&mut g.doc, start, end.unwrap_or(start), stamps.as_deref())
            .map_err(PyValueError::new_err)
    }

    /// ブロック `start`〜`end` に書式を付ける。`props` は `[(名前, 字), …]`
    /// (`typeset::blocks::FORMAT_KEYS`。空の字は指定を外す)。返りは付けた数
    fn format_blocks(&self, start: usize, end: usize, props: Vec<(String, String)>) -> PyResult<usize> {
        let mut g = lock(&self.inner)?;
        typeset::blocks::format(&mut g.doc, start, end, &props).map_err(PyValueError::new_err)
    }

    /// 字を含むブロック `[(番号, 前後の字), …]`
    fn find_blocks(&self, text: &str) -> PyResult<Vec<(usize, String)>> {
        let g = lock(&self.inner)?;
        Ok(typeset::blocks::find(&g.doc, text))
    }

    /// **ページ数。** PDF と同じ組み方で紙面を組んで数えます(PDF は
    /// 書きません)。画面の下端に出る「ページ」と同じ数です。
    fn page_count(&self) -> PyResult<usize> {
        let g = lock(&self.inner)?;
        let (sheet, page, _) = paper::doc_to_sheet(&g.doc, None)
            .map_err(|e| PyValueError::new_err(format!("紙面を組めない: {e}")))?;
        Ok(paper::doc_leaves(&sheet, page).len())
    }

    /// **Work the fields of the document out again** and return how many
    /// results changed. A field keeps the result the file holds until this is
    /// called (opening and saving do not work it out): the page and the text of
    /// a cross reference (`PAGEREF`, `REF`), `DATE`, `TIME`, `SEQ` and the
    /// document properties. Page numbers come from the same layout as the PDF.
    /// A cross reference to a bookmark that is not there is left as it is.
    fn update_fields(&self) -> PyResult<usize> {
        let mut g = lock(&self.inner)?;
        let has_ref = g.doc.paragraphs().flat_map(|p| p.runs.iter()).any(|r| r.fmt.field.is_some());
        // Laying the document out is the costly part: only when a page is asked for
        let labels = if has_ref
            && g.doc.paragraphs().flat_map(|p| p.runs.iter()).any(|r| r.fmt.field.as_ref().is_some_and(|f| f.page))
        {
            paper::page_labels(&g.doc, None).map_err(|e| PyValueError::new_err(format!("紙面を組めない: {e}")))?
        } else {
            Default::default()
        };
        let texts: std::collections::BTreeMap<String, String> = g
            .doc
            .paragraphs()
            .flat_map(|p| p.runs.iter())
            .filter_map(|r| r.fmt.field.as_ref())
            .filter(|f| !f.page)
            .filter_map(|f| Some((f.name.clone(), g.doc.bookmark_text(&f.name)?.trim().to_string())))
            .collect();
        let mut n = g.doc.refresh_fields(|name, page| {
            if page { labels.get(name).cloned() } else { texts.get(name).cloned() }
        });
        n += g.doc.update_fields(&typeset::FieldTime::now());
        Ok(n)
    }

    /// **The tracked changes of the body and its tables, in document order**,
    /// as `(index, kind, author, date, text)`. `kind` is one of `insertion`,
    /// `deletion`, `move_to`, `move_from`, `text_format`, `paragraph_format`,
    /// `paragraph_mark_inserted`, `paragraph_mark_deleted`, `numbering`,
    /// `section_format`, `table_format`, `row_format`, `row_inserted`,
    /// `row_deleted`, `cell_inserted`, `cell_deleted`, `cell_merged`,
    /// `cell_format`. `text` is the text inserted or deleted.
    fn changes(&self) -> PyResult<Vec<(usize, String, String, Option<String>, String)>> {
        let g = lock(&self.inner)?;
        Ok(g.doc
            .tracked_changes()
            .into_iter()
            .map(|c| (c.index, c.kind.name().to_string(), c.author, c.date, c.text))
            .collect())
    }

    /// Accept (`accept` true) or reject every tracked change. Returns
    /// `(done, left)`: the changes dealt with, and the changes that were left
    /// as they are because the model cannot do them (see
    /// `typeset::revision_apply`).
    fn resolve_all_changes(&self, accept: bool) -> PyResult<(usize, usize)> {
        let mut g = lock(&self.inner)?;
        let action = if accept { typeset::RevAction::Accept } else { typeset::RevAction::Reject };
        let r = g.doc.resolve_changes(action, &typeset::RevScope::All, Some(&ooxml::DocxProps));
        Ok((r.done, r.skipped))
    }

    /// Accept or reject the change `index` of [`changes`](Self::changes) (and
    /// the other end of a move). Returns `(done, left)`
    fn resolve_change(&self, index: usize, accept: bool) -> PyResult<(usize, usize)> {
        let mut g = lock(&self.inner)?;
        if index >= g.doc.tracked_changes().len() {
            return Err(PyValueError::new_err(format!("変更 {index} はありません")));
        }
        let action = if accept { typeset::RevAction::Accept } else { typeset::RevAction::Reject };
        let r = g.doc.resolve_changes(action, &typeset::RevScope::Change(index), Some(&ooxml::DocxProps));
        Ok((r.done, r.skipped))
    }

    /// The body text as it was before the tracked changes (every change
    /// rejected). `text` is the text with every change accepted.
    fn original_text(&self) -> PyResult<String> {
        let g = lock(&self.inner)?;
        Ok(g.doc.original_view(Some(&ooxml::DocxProps)).body_text())
    }

    /// 読めなかった物の帳簿 [(名前, 回数)]。空なら取りこぼしなし。
    /// **黙って落とさない** — ここに出た物も、原本から持ち越されて保存はされる。
    #[getter]
    fn unsupported(&self) -> PyResult<Vec<(String, usize)>> {
        Ok(lock(&self.inner)?.unsupported.clone())
    }

    /// **持っていない口に書かれたことを帳簿に足す。**
    ///
    /// 本家(python-docx)にあってこちらの模型が持たない設定は、断ると
    /// 台本がそこで止まり、持っている物まで書けなくなります。受けて
    /// 捨てますが、**黙っては捨てません** — ここに足して `unsupported`
    /// に出します(2026-09-01)。
    fn note_unsupported(&self, the_name: &str) -> PyResult<()> {
        let mut g = lock(&self.inner)?;
        match g.unsupported.iter_mut().find(|(n, _)| n == the_name) {
            Some((_, k)) => *k += 1,
            None => g.unsupported.push((the_name.to_string(), 1)),
        }
        Ok(())
    }

    /// 本文の段落の一覧(表の中の段落は入らない)。
    #[getter]
    fn paragraphs(&self) -> PyResult<Vec<PyParagraph>> {
        let g = lock(&self.inner)?;
        Ok(g.body_blocks()
            .into_iter()
            .map(|b| PyParagraph { inner: Arc::clone(&self.inner), loc: Loc::Body(b) })
            .collect())
    }

    /// All the comments of the document, in the order of the paragraphs they belong to
    /// (read only). Each is a `Comment` (`.author`, `.text`, `.date`, `.initials`).
    #[getter]
    fn comments(&self) -> PyResult<Vec<PyComment>> {
        let g = lock(&self.inner)?;
        Ok(g.doc.paragraphs().flat_map(|p| p.comments.iter().cloned()).map(|c| PyComment { c }).collect())
    }

    /// 表の一覧。
    #[getter]
    fn tables(&self) -> PyResult<Vec<PyTable>> {
        let g = lock(&self.inner)?;
        Ok(g.table_blocks()
            .into_iter()
            .map(|b| PyTable { inner: Arc::clone(&self.inner), block: b })
            .collect())
    }

    /// 本文の段落を番号で。`d[3]` / `d[-1]`。
    fn __getitem__(&self, i: isize) -> PyResult<PyParagraph> {
        let g = lock(&self.inner)?;
        let blocks = g.body_blocks();
        let k = resolve(i, blocks.len(), "本文の段落")?;
        Ok(PyParagraph { inner: Arc::clone(&self.inner), loc: Loc::Body(blocks[k]) })
    }

    /// 本文の段落の数。
    fn __len__(&self) -> PyResult<usize> {
        Ok(lock(&self.inner)?.body_blocks().len())
    }

    /// 本文の字(段落を改行で繋いだもの)。表の中は入らない。
    #[getter]
    fn text(&self) -> PyResult<String> {
        let g = lock(&self.inner)?;
        Ok(g.body_blocks()
            .into_iter()
            .filter_map(|b| g.para(&Loc::Body(b)).map(para_text))
            .collect::<Vec<_>>()
            .join("\n"))
    }

    /// **文書ぜんたいの書体**(docx の `w:docDefaults`)。
    ///
    /// 段落や run が自分で指定していなければこれを使います。`None` は
    /// 「言わない」で、開いた機械の既定に従います。
    ///
    /// **PDF にもここが効きます。** 名前が見つからなければ、系統を保った
    /// 代替(明朝 → 明朝)に落ちます。
    #[getter]
    fn font(&self) -> PyResult<Option<String>> {
        Ok(lock(&self.inner)?.doc.font.clone())
    }

    #[setter]
    fn set_font(&self, value: Option<String>) -> PyResult<()> {
        let v = value.filter(|s| !s.trim().is_empty());
        lock(&self.inner)?.doc.font = v;
        Ok(())
    }

    /// **禁則処理のレベル**(Word の「禁則処理のレベル」)。`"standard"`(標準)か
    /// `"high"`(高レベル)です。高レベルは「ぁ」「っ」などの小さい仮名と
    /// 長音「ー」も行の頭に置きません。docx では `w:strictFirstAndLastChars`
    /// として保存されます。新しい文書と adoc・md の文書は `"high"`、
    /// 設定の無い docx は `"standard"` です。
    #[getter]
    fn kinsoku_level(&self) -> PyResult<&'static str> {
        Ok(if lock(&self.inner)?.doc.kinsoku_rules.strict { "high" } else { "standard" })
    }

    #[setter]
    fn set_kinsoku_level(&self, value: &str) -> PyResult<()> {
        let strict = match value {
            "standard" => false,
            "high" => true,
            _ => return Err(PyValueError::new_err(format!("kinsoku_level は \"standard\" か \"high\": {value}"))),
        };
        lock(&self.inner)?.doc.kinsoku_rules.strict = strict;
        Ok(())
    }

    /// 文書ぜんたいの字の大きさ(pt)。`None` は既定(10.5pt)
    #[getter]
    fn size_pt(&self) -> PyResult<Option<f32>> {
        Ok(lock(&self.inner)?.doc.size_pt)
    }

    #[setter]
    fn set_size_pt(&self, value: Option<f32>) -> PyResult<()> {
        if let Some(v) = value {
            if !(1.0..=400.0).contains(&v) {
                return Err(PyValueError::new_err(format!("字の大きさは 1〜400pt: {v}")));
            }
        }
        lock(&self.inner)?.doc.size_pt = value;
        Ok(())
    }

    /// **ヘッダーに段落を足す。** 返りは普通の段落なので、揃えも書式も
    /// 掛けられます(2026-08-28、連載のサンプルで要りました)。
    #[pyo3(signature = (text="", *, footer=false))]
    fn add_hf_paragraph(&self, text: &str, footer: bool) -> PyResult<PyParagraph> {
        let mut g = lock(&self.inner)?;
        let mut p = Paragraph { line_spacing: 1.0, ..Default::default() };
        set_para_text(&mut p, &text_to_marks(text));
        let hf = if footer { &mut g.doc.footer } else { &mut g.doc.header };
        hf.paragraphs.push(p);
        let para = hf.paragraphs.len() - 1;
        Ok(PyParagraph {
            inner: Arc::clone(&self.inner),
            loc: Loc::HeadFoot { header: !footer, para },
        })
    }

    /// ヘッダー(フッター)の段落の一覧
    #[pyo3(signature = (*, footer=false))]
    fn hf_paragraphs(&self, footer: bool) -> PyResult<Vec<PyParagraph>> {
        let g = lock(&self.inner)?;
        let hf = if footer { &g.doc.footer } else { &g.doc.header };
        Ok((0..hf.paragraphs.len())
            .map(|para| PyParagraph {
                inner: Arc::clone(&self.inner),
                loc: Loc::HeadFoot { header: !footer, para },
            })
            .collect())
    }

    /// ヘッダーの字。ページ番号は `#`、総ページ数は `##` で書きます
    /// ([`marks_to_text`])。改行があれば段落が分かれます。
    #[getter]
    fn header(&self) -> PyResult<String> {
        Ok(marks_to_text(&typeset::paras_text(&lock(&self.inner)?.doc.header.paragraphs)))
    }

    #[setter]
    fn set_header(&self, text: &str) -> PyResult<()> {
        let mut g = lock(&self.inner)?;
        let t = text_to_marks(text);
        typeset::set_paras_text(&mut g.doc.header.paragraphs, &t);
        g.hf_edited[0] = true;
        Ok(())
    }

    /// フッターの字。ヘッダーと同じくページ番号は `#`。
    #[getter]
    fn footer(&self) -> PyResult<String> {
        Ok(marks_to_text(&typeset::paras_text(&lock(&self.inner)?.doc.footer.paragraphs)))
    }

    #[setter]
    fn set_footer(&self, text: &str) -> PyResult<()> {
        let mut g = lock(&self.inner)?;
        let t = text_to_marks(text);
        typeset::set_paras_text(&mut g.doc.footer.paragraphs, &t);
        g.hf_edited[1] = true;
        Ok(())
    }

    /// `needle` を含む段落を、本文・表のセルの区別なく上から順に返す。
    /// 差し込みの下ごしらえ(どこに入るのか先に見る)。
    fn find(&self, needle: &str) -> PyResult<Vec<PyParagraph>> {
        let g = lock(&self.inner)?;
        Ok(g.all_locs()
            .into_iter()
            .filter(|l| g.para(l).is_some_and(|p| para_text(p).contains(needle)))
            .map(|loc| PyParagraph { inner: Arc::clone(&self.inner), loc })
            .collect())
    }

    /// 本文と表のセルを通して `old` を `new` に置き換える。返りは置き換えた回数。
    /// **run の切れ目を残す**ので、同じ段落の他の書式は動かない。帳票の差し込みはこれ。
    fn replace(&self, old: &str, new: &str) -> PyResult<usize> {
        let mut g = lock(&self.inner)?;
        let locs = g.all_locs();
        let mut n = 0;
        for loc in locs {
            if let Some(p) = g.para_mut(&loc) {
                n += replace_in_runs(&mut p.runs, old, new);
            }
        }
        Ok(n)
    }

    /// 名前つき記入欄(コンテンツコントロール)の一覧 [(名前, いまの値)]。
    /// 名前は docx の w:tag — writer の「記入欄に名前を付ける」が付ける物で、
    /// writer マクロの fields() と同じ言葉。同じ名前が複数あればその数だけ並ぶ。
    /// 本文も表のセルの中も見る(帳票の記入欄はたいてい表の中にある)
    fn fields(&self) -> PyResult<Vec<(String, String)>> {
        let g = lock(&self.inner)?;
        let mut out = Vec::new();
        for loc in g.all_locs() {
            let Some(p) = g.para(&loc) else { continue };
            for (tag, s, e) in sdt_groups(&p.runs) {
                let text: String = p.runs[s..e].iter().map(|r| r.text.as_str()).collect();
                out.push((tag, text));
            }
        }
        // An odt has input fields, user fields and variables instead
        out.extend(g.doc.odf_fields());
        Ok(out)
    }

    /// 名前の記入欄**すべて**に value を書く(writer マクロの fill と同じ言葉)。
    /// 返りは書いた欄の数(0 なら、その名前の欄が無い — 黙って成功にしない)。
    /// 書式は欄の先頭 run のまま
    fn fill(&self, name: &str, value: &str) -> PyResult<usize> {
        let mut g = lock(&self.inner)?;
        let locs = g.all_locs();
        let mut n = 0;
        for loc in locs {
            let Some(p) = g.para_mut(&loc) else { continue };
            let groups = sdt_groups(&p.runs);
            let snap = p.snap_text();
            for (tag, s, e) in groups {
                if tag != name {
                    continue;
                }
                p.runs[s].text = value.to_string();
                for r in &mut p.runs[s + 1..e] {
                    r.text.clear();
                }
                n += 1;
            }
            p.follow_text(snap);
        }
        if n == 0 {
            // An odt: the input fields named so, and the user field or variable of that name
            n = g.doc.odf_fill(name, value);
        }
        Ok(n)
    }

    /// 名前の記入欄の最初の一つの値。無ければ None(空文字と区別が付く)
    fn extract(&self, name: &str) -> PyResult<Option<String>> {
        let g = lock(&self.inner)?;
        for loc in g.all_locs() {
            let Some(p) = g.para(&loc) else { continue };
            for (tag, s, e) in sdt_groups(&p.runs) {
                if tag == name {
                    return Ok(Some(p.runs[s..e].iter().map(|r| r.text.as_str()).collect()));
                }
            }
        }
        if let Some((_, v)) = g.doc.odf_fields().into_iter().find(|(n, _)| n == name) {
            return Ok(Some(v));
        }
        Ok(None)
    }

    /// 本文の末尾に段落を足す。
    fn add_paragraph(&self, text: &str) -> PyResult<PyParagraph> {
        let mut g = lock(&self.inner)?;
        let mut p = Paragraph { line_spacing: 1.0, ..Default::default() };
        set_para_text(&mut p, text);
        g.doc.blocks.push(Block::Para(p));
        let b = g.doc.blocks.len() - 1;
        Ok(PyParagraph { inner: Arc::clone(&self.inner), loc: Loc::Body(b) })
    }

    /// スタイル定義の一覧 [(styleId, 名前, 種類)]。
    /// 種類は docx のまま: "paragraph" / "character" / "table" / "numbering"。
    /// 定義の本体は styles.xml が持ち、保存で原本のまま持ち越される —
    /// ここは名乗りの一覧(2026-08-12 発注者確定「持たない主義では無理」)。
    #[getter]
    fn styles(&self) -> PyResult<Vec<(String, String, String)>> {
        let g = lock(&self.inner)?;
        Ok(g.doc
            .styles
            .iter()
            .chain(g.doc.styles_new.iter())
            .map(|s| (s.id.clone(), s.name.clone(), s.kind.clone()))
            .collect())
    }

    /// **スタイル定義の性質を読む。** 返りは dict。
    ///
    /// 鍵: based_on(元になるスタイルの styleId)/ hidden(一覧に出さない)/
    /// unhide_when_used(使ったら出す)/ locked(書き替えを禁じる)/
    /// quick_style(リボンの一覧に出す)/ priority(並べる順)。
    fn style_props<'py>(&self, py: Python<'py>, name: &str) -> PyResult<Bound<'py, PyDict>> {
        let g = lock(&self.inner)?;
        let s = g
            .doc
            .styles
            .iter()
            .chain(g.doc.styles_new.iter())
            .find(|s| s.name == name || s.id == name)
            .ok_or_else(|| PyValueError::new_err(format!("スタイル「{name}」が無い")))?;
        let d = PyDict::new(py);
        d.set_item("based_on", s.based_on.clone())?;
        d.set_item("hidden", s.hidden)?;
        d.set_item("unhide_when_used", s.unhide_when_used)?;
        d.set_item("locked", s.locked)?;
        d.set_item("quick_style", s.quick_style)?;
        d.set_item("priority", s.priority)?;
        d.set_item("alignment", s.para.align.map(align_word))?;
        d.set_item("space_before", s.para.space_before_pt)?;
        d.set_item("space_after", s.para.space_after_pt)?;
        d.set_item("line_spacing", s.para.line_spacing)?;
        d.set_item("indent_level", s.para.indent)?;
        d.set_item(
            "first_line_indent",
            s.para.first_line_twips.map(|t| t as f32 / 20.0),
        )?;
        Ok(d)
    }

    /// スタイル定義の性質を書く。**渡した鍵だけ**を替えます。
    ///
    /// 原本から読んだスタイルでも書けます。保存では、触った定義だけを
    /// styles.xml で差し替えます(触っていない物は1字も動きません)。
    #[pyo3(signature = (name, **kw))]
    fn set_style_props(&self, name: &str, kw: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        let Some(kw) = kw else { return Ok(()) };
        let mut g = lock(&self.inner)?;
        // **本体と足した分を別々に見ます。** 両方をつないで可変で借りると
        // 借用が二重になります
        let where_to = g.doc.styles.iter().position(|s| s.name == name || s.id == name);
        let s = match where_to {
            Some(i) => &mut g.doc.styles[i],
            None => {
                let j = g
                    .doc
                    .styles_new
                    .iter()
                    .position(|s| s.name == name || s.id == name)
                    .ok_or_else(|| {
                        PyValueError::new_err(format!("スタイル「{name}」が無い"))
                    })?;
                &mut g.doc.styles_new[j]
            }
        };
        for (k, v) in kw.iter() {
            let k: String = k.extract()?;
            match k.as_str() {
                "based_on" => {
                    s.based_on = if v.is_none() { None } else { Some(v.extract()?) }
                }
                "hidden" => s.hidden = v.extract()?,
                "unhide_when_used" => s.unhide_when_used = v.extract()?,
                "locked" => s.locked = v.extract()?,
                "quick_style" => s.quick_style = v.extract()?,
                "priority" => {
                    s.priority = if v.is_none() { None } else { Some(v.extract()?) }
                }
                "alignment" => {
                    s.para.align = if v.is_none() {
                        None
                    } else {
                        let w: String = v.extract()?;
                        Some(align_of(&w).ok_or_else(|| {
                            PyValueError::new_err(format!("揃えに「{w}」はありません"))
                        })?)
                    }
                }
                "space_before" => {
                    s.para.space_before_pt =
                        if v.is_none() { None } else { Some(v.extract()?) }
                }
                "space_after" => {
                    s.para.space_after_pt =
                        if v.is_none() { None } else { Some(v.extract()?) }
                }
                "line_spacing" => {
                    s.para.line_spacing = if v.is_none() { None } else { Some(v.extract()?) }
                }
                "indent_level" => {
                    s.para.indent = if v.is_none() { None } else { Some(v.extract()?) }
                }
                "first_line_indent" => {
                    s.para.first_line_twips = if v.is_none() {
                        None
                    } else {
                        let pt: f32 = v.extract()?;
                        Some((pt * 20.0).round() as i32)
                    }
                }
                _ => {
                    return Err(PyValueError::new_err(format!(
                        "スタイルの性質に「{k}」はありません。使えるのは \
                         based_on / hidden / unhide_when_used / locked / \
                         quick_style / priority / alignment / space_before / \
                         space_after / line_spacing / indent_level / \
                         first_line_indent"
                    )))
                }
            }
        }
        Ok(())
    }

    /// **このアプリで足したスタイルを消す。**
    ///
    /// 原本から読んだスタイルは消せません。styles.xml は据え置きが基本で、
    /// 消すと、そのスタイルを当てた段落が原本の中で行き場を失います。
    /// 正直に断ります(黙って何もしない、はしません)。
    fn remove_style(&self, name: &str) -> PyResult<()> {
        let mut g = lock(&self.inner)?;
        let before = g.doc.styles_new.len();
        g.doc.styles_new.retain(|s| s.name != name && s.id != name);
        if g.doc.styles_new.len() < before {
            return Ok(());
        }
        if g.doc.styles.iter().any(|s| s.name == name || s.id == name) {
            return Err(PyValueError::new_err(format!(
                "スタイル「{name}」は原本の物なので消せません\
                 (このアプリで足した物だけ消せます)"
            )));
        }
        Err(PyValueError::new_err(format!("スタイル「{name}」が無い")))
    }

    /// スタイルを足す。styleId は名前から空白を抜いた形(Word の流儀)。
    /// 同じ物が居れば断る。
    ///
    /// **見た目も一緒に渡せます**(2026-08-27)。渡さなかった物は
    /// 「言わない」— 元になるスタイルから受け継ぎます。`False` を渡すと
    /// **わざわざ切る**ことになり、意味が違います。
    ///
    ///     d.add_style("注記", bold=True, color="9C2B2B", size=9)
    ///
    /// 後から変えるときは [`set_style_look`] を使います。
    #[pyo3(signature = (name, kind="paragraph", *, bold=None, italic=None,
                        underline=None, strike=None, size=None, color=None,
                        font=None, fill=None))]
    #[allow(clippy::too_many_arguments)]
    fn add_style(
        &self,
        name: &str,
        kind: &str,
        bold: Option<bool>,
        italic: Option<bool>,
        underline: Option<bool>,
        strike: Option<bool>,
        size: Option<f32>,
        color: Option<String>,
        font: Option<String>,
        fill: Option<String>,
    ) -> PyResult<()> {
        if name.is_empty() {
            return Err(PyValueError::new_err("スタイルの名前が空です"));
        }
        if !matches!(kind, "paragraph" | "character" | "table") {
            return Err(PyValueError::new_err(format!(
                "種類は paragraph / character / table: {kind:?}"
            )));
        }
        let id: String = name.chars().filter(|c| !c.is_whitespace()).collect();
        let (color, fill) = (crate::rgb_of(color)?, crate::rgb_of(fill)?);
        let mut g = lock(&self.inner)?;
        if g.doc
            .styles
            .iter()
            .chain(g.doc.styles_new.iter())
            .any(|s| s.id == id || s.name == name)
        {
            return Err(PyValueError::new_err(format!("スタイル「{name}」は既にあります")));
        }
        g.doc.styles_new.push(typeset::StyleInfo {
            id,
            name: name.to_string(),
            kind: kind.to_string(),
            look: typeset::StyleLook {
                bold, italic, underline, strike,
                size_pt: size, color, font, fill, font_latin: None,
                // fields the engine added later (caps, theme fonts) keep
                // their defaults here
                ..Default::default()
            },
            ..Default::default()
        });
        Ok(())
    }

    /// **自作スタイルの見た目を変える。**
    ///
    /// 渡さなかった物はそのまま(消しません)。消したいときは
    /// `clear=True` を付けて、消したい物だけ渡し直します。
    ///
    ///     d.set_style_look("注記", size=10.5)
    ///
    /// **odt から読んだスタイルは変えられます。** 保存では、変えた定義だけを
    /// styles.xml で差し替えます(アプリのスタイルの変更と同じ道です)。
    /// 大きさ・太さ・斜体・書体は、欧文と和文の両方が変わります。
    /// **docx から読んだスタイルは変えられません。** 定義は据え置きで
    /// 持ち越す決めなので、触ると原本の様式が崩れます。
    #[pyo3(signature = (name, *, bold=None, italic=None, underline=None,
                        strike=None, size=None, color=None, font=None,
                        fill=None, clear=false, align=None,
                        space_before=None, space_after=None))]
    #[allow(clippy::too_many_arguments)]
    fn set_style_look(
        &self,
        name: &str,
        bold: Option<bool>,
        italic: Option<bool>,
        underline: Option<bool>,
        strike: Option<bool>,
        size: Option<f32>,
        color: Option<String>,
        font: Option<String>,
        fill: Option<String>,
        clear: bool,
        align: Option<&str>,
        space_before: Option<f32>,
        space_after: Option<f32>,
    ) -> PyResult<()> {
        let (color, fill) = (crate::rgb_of(color)?, crate::rgb_of(fill)?);
        let mut g = lock(&self.inner)?;
        if let Some(s) = g.doc.styles.iter_mut().find(|s| s.name == name || s.id == name) {
            if s.odf.is_none() {
                return Err(PyValueError::new_err(format!(
                    "「{name}」は原本のスタイルです。定義は原本のまま持ち越すので変えられません"
                )));
            }
            if clear {
                s.look = Default::default();
            }
            let align = match align {
                None => None,
                Some("left") => Some(typeset::Align::Left),
                Some("center") => Some(typeset::Align::Center),
                Some("right") => Some(typeset::Align::Right),
                Some("justify") => Some(typeset::Align::Justify),
                Some(a) => {
                    return Err(PyValueError::new_err(format!(
                        "align は left / center / right / justify: {a:?}"
                    )))
                }
            };
            // The same change the app's `set_style` makes
            s.apply_edit(&typeset::StyleEdit {
                align,
                space_before_pt: space_before,
                space_after_pt: space_after,
                size_pt: size,
                bold,
                italic,
                underline,
                strike,
                color,
                font,
                ..Default::default()
            });
            if fill.is_some() {
                s.look.fill = fill;
            }
            return Ok(());
        }
        let Some(s) = g.doc.styles_new.iter_mut().find(|s| s.name == name || s.id == name) else {
            return Err(PyValueError::new_err(format!("スタイル「{name}」がありません")));
        };
        if align.is_some() || space_before.is_some() || space_after.is_some() {
            return Err(PyValueError::new_err(
                "align・space_before・space_after は odt から読んだスタイルだけに使えます",
            ));
        }
        if clear {
            s.look = Default::default();
        }
        let l = &mut s.look;
        for (v, slot) in [
            (bold, &mut l.bold), (italic, &mut l.italic),
            (underline, &mut l.underline), (strike, &mut l.strike),
        ] {
            if v.is_some() {
                *slot = v;
            }
        }
        if size.is_some() {
            l.size_pt = size;
        }
        for (v, slot) in [(color, &mut l.color), (font, &mut l.font), (fill, &mut l.fill)] {
            if v.is_some() {
                *slot = v;
            }
        }
        Ok(())
    }

    /// スタイルの見た目を読む。無ければ `None`。
    /// 返るのは設定した物だけの辞書です。
    fn style_look(&self, py: Python<'_>, name: &str) -> PyResult<Option<Py<PyAny>>> {
        let g = lock(&self.inner)?;
        let Some(s) = g
            .doc
            .styles
            .iter()
            .chain(g.doc.styles_new.iter())
            .find(|s| s.name == name || s.id == name)
        else {
            return Ok(None);
        };
        let d = pyo3::types::PyDict::new(py);
        let l = &s.look;
        for (k, v) in [("bold", l.bold), ("italic", l.italic),
                       ("underline", l.underline), ("strike", l.strike)] {
            if let Some(x) = v {
                d.set_item(k, x)?;
            }
        }
        if let Some(x) = l.size_pt {
            d.set_item("size", x)?;
        }
        for (k, v) in [("color", &l.color), ("font", &l.font), ("fill", &l.fill)] {
            if let Some(x) = v {
                d.set_item(k, x)?;
            }
        }
        Ok(Some(d.into_any().unbind()))
    }

    /// 段落と表を**文書の順で**返す(python-docx の iter_inner_content)。
    /// paragraphs / tables は種類別 — 差し込み文書の「上から順に」はこちら。
    fn iter_inner_content(&self, py: Python<'_>) -> PyResult<Vec<Py<PyAny>>> {
        let g = lock(&self.inner)?;
        let mut out: Vec<Py<PyAny>> = Vec::new();
        for (bi, b) in g.doc.blocks.iter().enumerate() {
            match b {
                Block::Para(_) => out.push(
                    Py::new(py, PyParagraph { inner: Arc::clone(&self.inner), loc: Loc::Body(bi) })?
                        .into_any(),
                ),
                Block::Table(_) => out.push(
                    Py::new(py, PyTable { inner: Arc::clone(&self.inner), block: bi })?.into_any(),
                ),
            }
        }
        Ok(out)
    }

    /// 文書の情報(docProps/core.xml)。python-docx の core_properties の役 —
    /// author(作成者)・title・keywords・subject・comments の読み書き。
    #[getter]
    fn core_properties(&self) -> PyCoreProps {
        PyCoreProps { inner: Arc::clone(&self.inner) }
    }

    /// 節を足す(python-docx の add_section と同じ切り方)。
    ///
    /// **切るのは末尾** — いままで書いた分が前の節になり、これから足す物が
    /// 新しい節に入る。中では、いまの文書末の節を「sectPr だけを持つ空の
    /// 段落」として本文の末尾に置く(これが docx の途中の節の書き方)。
    /// 文書末の節はそのまま残るので、新しい節は同じ紙と余白を継ぐ(本家も
    /// 設定を写す)— 変えたければ返ってきた節の紙・余白を書き替える。
    ///
    /// start_type は "new_page"(既定)と "continuous" だけ。新しい段・
    /// 偶数頁・奇数頁は模型に無いので**正直に断る** — 黙って改ページに
    /// 落とすと、刷ったときに別物になる。返りは新しい**文書末の節**。
    #[pyo3(signature = (start_type="new_page"))]
    fn add_section(&self, start_type: &str) -> PyResult<PySection> {
        let continuous =
            match start_type.to_ascii_lowercase().replace(['_', ' '], "").as_str() {
                "newpage" | "2" => false,
                "continuous" | "0" => true,
                other => {
                    return Err(PyValueError::new_err(format!(
                        "節の始め方は new_page か continuous だけ\
                         (新しい段・偶数頁・奇数頁は模型に無い): {other:?}"
                    )))
                }
            };
        let mut g = lock(&self.inner)?;
        let page = g.doc.page.unwrap_or_default();
        // **空の sectPr から始めません。** 空だと途中の節が紙も余白も
        // 持たず、開いたソフトの既定(英語圏の Word なら Letter)で
        // 表示されます(2026-08-30)
        let raw = g
            .doc
            .sect_raw
            .clone()
            .unwrap_or_else(|| ooxml::sect_xml(&page));
        // 始め方は**新しい節の物**です(python-docx と同じ)。模型は「この
        // 区切りで改ページするか」を区切りの側に持つので、区切りにも同じ
        // 印を付けます。文書末の sectPr にも w:type を書くのは、Word が
        // 節の始め方をその節の sectPr から読むためです
        let raw = set_sect_continuous(&raw, continuous);
        let brk = typeset::SectionBreak { raw: raw.clone(), page, continuous, hf: typeset::HfKey::DOCUMENT };
        g.doc.blocks.push(Block::Para(Paragraph {
            line_spacing: 1.0,
            sect: Some(brk),
            ..Default::default()
        }));
        // 文書末の節は据え置き = 新しい節が同じ紙と余白を継ぐ(本家と同じ)
        g.doc.page = Some(page);
        g.doc.sect_raw = Some(raw);
        let idx = g.section_blocks().len(); // 末尾の節は途中の節の次
        Ok(PySection { inner: Arc::clone(&self.inner), idx })
    }

    /// 節(セクション)の一覧。途中の節(順)+ 文書末の節。
    /// 紙の大きさ・余白の読み書きは各節の手から — 書きは**原文の sectPr へ
    /// 属性差し替え**なので、理解しない設定(ヘッダー参照・段組み)は崩れない。
    #[getter]
    fn sections(&self) -> PyResult<Vec<PySection>> {
        let g = lock(&self.inner)?;
        let n = g.section_blocks().len() + 1; // +1 = 文書末の節
        Ok((0..n).map(|idx| PySection { inner: Arc::clone(&self.inner), idx }).collect())
    }

    /// Add a picture (the role of python-docx's add_picture). A path or bytes.
    /// The size is in mm (omitted, it is the picture's own size converted from
    /// 96dpi to mm; give only one side and the aspect ratio is kept). It returns
    /// the paragraph that holds the picture.
    #[pyo3(signature = (image, width_mm=None, height_mm=None))]
    fn add_picture(
        &self,
        image: &Bound<'_, PyAny>,
        width_mm: Option<f32>,
        height_mm: Option<f32>,
    ) -> PyResult<PyParagraph> {
        let (data, w_mm, h_mm) = read_picture(image, width_mm, height_mm)?;
        let mut g = lock(&self.inner)?;
        let mut p = Paragraph { line_spacing: 1.0, ..Default::default() };
        p.images_new.push(typeset::InlineImage {
            bytes: std::sync::Arc::new(data),
            w_mm,
            h_mm,
            tex: None, // python-docx's add_picture. Formulas use a different API
            src: None, // relative path in a native document. Here we hold the bytes
            off: 0,
            shape: None, // a picture, never a drawn shape,
            fill: None,
            parts: Vec::new(),
            valign: Default::default(),
        });
        g.doc.blocks.push(Block::Para(p));
        let b = g.doc.blocks.len() - 1;
        Ok(PyParagraph { inner: Arc::clone(&self.inner), loc: Loc::Body(b) })
    }

    /// 改ページを足す(python-docx の add_page_break の役)。
    /// 本家は「改ページの run を持つ段落」を足すが、うちの模型は改ページを
    /// **段落の性質(page_break_before)**で持つ — 空の段落に印を付けて返す。
    /// 紙の上の意味(ここで頁が変わる)は同じで、本家の
    /// paragraph_format.page_break_before でもそのまま読める。
    fn add_page_break(&self) -> PyResult<PyParagraph> {
        let mut g = lock(&self.inner)?;
        let p = Paragraph { line_spacing: 1.0, page_break_before: true, ..Default::default() };
        g.doc.blocks.push(Block::Para(p));
        let b = g.doc.blocks.len() - 1;
        Ok(PyParagraph { inner: Arc::clone(&self.inner), loc: Loc::Body(b) })
    }

    /// 本文の末尾に見出しを足す(python-docx の add_heading の役)。
    /// level は 1〜3 — この模型の見出しは3段まで(スタイル定義は持たない主義)。
    /// level=0(Title)は無い物なので正直に断る。
    #[pyo3(signature = (text="", level=1))]
    /// 見出しを足す。`level` は 0〜3 で、**0 は文書の表題**です
    /// (python-docx と同じ。模型は `ParaStyle::Title` を持っています)。
    fn add_heading(&self, text: &str, level: u8) -> PyResult<PyParagraph> {
        if level > 3 {
            return Err(PyValueError::new_err(format!(
                "見出しは 0〜3(0 は表題。この模型の見出しは3段まで): {level}"
            )));
        }
        let mut g = lock(&self.inner)?;
        let mut p = Paragraph {
            line_spacing: 1.0,
            style: if level == 0 {
                typeset::ParaStyle::Title
            } else {
                typeset::ParaStyle::Heading(level)
            },
            ..Default::default()
        };
        set_para_text(&mut p, text);
        g.doc.blocks.push(Block::Para(p));
        let b = g.doc.blocks.len() - 1;
        Ok(PyParagraph { inner: Arc::clone(&self.inner), loc: Loc::Body(b) })
    }

    /// 本文の末尾に表を組む(rows × cols)。各セルは空の段落を1つ持つ
    /// (docx のセルは段落無しでは立たない)。列の幅は等分。
    /// **ページに貼り付く図形を置く。**
    ///
    /// 2026-08-29 発注者「docx の図形をやって」。python-docx には無い所です
    /// (本家は画像しか置けません)。
    ///
    /// 置き場と大きさは紙の左上からの mm です。形は xlsx と同じ名前
    /// ("rect" / "roundRect" / "ellipse" / "rightArrow" / "diamond" / "line")。
    #[pyo3(signature = (kind, x, y, width, height, *, fill=None, line=None,
                        line_width=1.5, text=None, rotation=0.0, opacity=1.0,
                        shadow=false, page=0))]
    #[allow(clippy::too_many_arguments)]
    fn add_shape(
        &self,
        kind: &str,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        fill: Option<String>,
        line: Option<String>,
        line_width: f32,
        text: Option<String>,
        rotation: f32,
        opacity: f32,
        shadow: bool,
        page: usize,
    ) -> PyResult<()> {
        const KINDS: [&str; 6] =
            ["rect", "roundRect", "ellipse", "rightArrow", "diamond", "line"];
        if !KINDS.contains(&kind) {
            return Err(PyValueError::new_err(format!(
                "図形に「{kind}」はありません。使えるのは {}",
                KINDS.join(" / ")
            )));
        }
        if !(width > 0.0 && height > 0.0) {
            return Err(PyValueError::new_err("図形の幅と高さは正の数で"));
        }
        let mut g = lock(&self.inner)?;
        g.doc.shapes.push(typeset::DocShape {
            page,
            x_mm: x,
            y_mm: y,
            w_mm: width,
            h_mm: height,
            look: book::SheetShape {
                kind: kind.into(),
                fill: crate::rgb_of(fill)?,
                line: crate::rgb_of(line)?,
                line_w: line_width.max(0.1),
                text,
                rot: rotation,
                alpha: opacity.clamp(0.0, 1.0),
                shadow,
                ..Default::default()
            },
            z: 0, boxed: None });
        Ok(())
    }

    /// 置いた図形の数
    #[getter]
    fn shapes(&self) -> PyResult<usize> {
        Ok(lock(&self.inner)?.doc.shapes.len())
    }

    fn add_table(&self, rows: usize, cols: usize) -> PyResult<PyTable> {
        if rows == 0 || cols == 0 {
            return Err(PyValueError::new_err("表は1行1列から"));
        }
        let mut g = lock(&self.inner)?;
        let t = typeset::Table {
            rows: (0..rows).map(|_| (0..cols).map(|_| empty_cell()).collect()).collect(),
            col_mm: Vec::new(),
            ..Default::default()
        };
        g.doc.blocks.push(Block::Table(t));
        let block = g.doc.blocks.len() - 1;
        Ok(PyTable { inner: Arc::clone(&self.inner), block })
    }

    fn __repr__(&self) -> PyResult<String> {
        let g = lock(&self.inner)?;
        Ok(format!(
            "<officework.doc.Doc 段落 {} ・表 {}>",
            g.body_blocks().len(),
            g.table_blocks().len()
        ))
    }
}

// ───────────────────────────────────────── 節(セクション)

/// mm → docx の twips(1/20 pt)。sectPr の原文の属性がこの単位
fn mm_twips(mm: f32) -> i64 {
    (mm as f64 / 25.4 * 1440.0).round() as i64
}

/// sectPr の原文の属性を差し替える(要素・属性が無ければ足す)。
/// **原文を正として、変えた属性だけ触る** — 理解しない属性はそのまま残る
/// **字の属性**を差し替える(`w:orient="landscape"` など)。
/// 数の版と分けてあるのは、数に直せない値があるためです。
fn patch_sect_text(raw: &str, tag: &str, attr: &str, val: &str) -> String {
    let open = format!("<{tag}");
    let Some(i) = raw.find(&open) else { return raw.into() };
    let Some(end) = raw[i..].find("/>").map(|g| i + g) else { return raw.into() };
    let pat = format!("{attr}=\"");
    let mut out = raw.to_string();
    match raw[i..end].find(&pat) {
        Some(k) => {
            let a = i + k + pat.len();
            let Some(b) = raw[a..end].find('"').map(|g| a + g) else { return raw.into() };
            out.replace_range(a..b, val);
        }
        None => out.insert_str(end, &format!(" {attr}=\"{val}\"")),
    }
    out
}

fn patch_sect(raw: &str, tag: &str, attr: &str, val: i64) -> String {
    let open = format!("<{tag}");
    if let Some(i) = raw.find(&open) {
        let Some(end) = raw[i..].find("/>").map(|g| i + g) else { return raw.into() };
        let pat = format!("{attr}=\"");
        if let Some(a) = raw[i..end].find(&pat) {
            let vs = i + a + pat.len();
            let Some(ve) = raw[vs..].find('"') else { return raw.into() };
            format!("{}{}{}", &raw[..vs], val, &raw[vs + ve..])
        } else {
            format!("{} {attr}=\"{}\"{}", &raw[..end], val, &raw[end..])
        }
    } else if let Some(c) = raw.rfind("</w:sectPr>") {
        format!("{}<{tag} {attr}=\"{}\"/>{}", &raw[..c], val, &raw[c..])
    } else {
        raw.into()
    }
}

/// sectPr の原文に「続き」の印(`<w:type w:val="continuous"/>`)を置く・外す。
/// **改ページする節が docx の既定**なので、印は続きのときだけ書く
/// (スキーマでは sectPr の頭のほう — pgSz より前に来る)。
fn set_sect_continuous(raw: &str, continuous: bool) -> String {
    // 既にある w:type は落としてから置き直す
    let mut s = raw.to_string();
    while let Some(i) = s.find("<w:type") {
        match s[i..].find("/>") {
            Some(j) => s.replace_range(i..i + j + 2, ""),
            None => break,
        }
    }
    if !continuous {
        return s;
    }
    let ins = r#"<w:type w:val="continuous"/>"#;
    match s.find('>') {
        Some(i) if s.starts_with("<w:sectPr") => {
            s.insert_str(i + 1, ins);
            s
        }
        _ => format!("<w:sectPr>{ins}</w:sectPr>"),
    }
}

/// **向きの札を、いまの縦横に合わせる。**
///
/// 幅と高さを直に書き替えたときも `w:orient` を揃えます。前は
/// `orientation` を使ったときしか札が付かず、`page_width` で横長にすると
/// Word の「ページ設定」が縦のままでした(2026-08-30)。
fn match_orientation(raw: &str, p: &typeset::PageSetup) -> String {
    let direction = if p.w_mm > p.h_mm { "landscape" } else { "portrait" };
    patch_sect_text(raw, "w:pgSz", "w:orient", direction)
}

/// 1つの節。idx が途中の節(sectPr を持つ段落の順)の数までなら途中、
/// その次が文書末の節。位置で引き直す手(段落・run と同じ作法)。
#[pyclass(name = "Section", module = "officework.doc")]
struct PySection {
    inner: Arc<Mutex<Inner>>,
    idx: usize,
}

impl PySection {
    /// (節の PageSetup を読む)。途中の節は段落の sect、最後は文書の page
    fn page(&self) -> PyResult<typeset::PageSetup> {
        let g = lock(&self.inner)?;
        let mids = g.section_blocks();
        if self.idx < mids.len() {
            match g.doc.blocks.get(mids[self.idx]) {
                Some(Block::Para(p)) => {
                    Ok(p.sect.as_ref().map(|s| s.page).unwrap_or_default())
                }
                _ => Err(PyIndexError::new_err("この節はもう文書に無い")),
            }
        } else {
            Ok(g.doc.page.unwrap_or_default())
        }
    }

    /// 節の PageSetup と sectPr の原文を一緒に書き替える
    fn mutate(&self, f: impl FnOnce(&mut typeset::PageSetup, &mut String)) -> PyResult<()> {
        let mut g = lock(&self.inner)?;
        let mids = g.section_blocks();
        if self.idx < mids.len() {
            let bi = mids[self.idx];
            match g.doc.blocks.get_mut(bi) {
                Some(Block::Para(p)) => match p.sect.as_mut() {
                    Some(s) => {
                        f(&mut s.page, &mut s.raw);
                        Ok(())
                    }
                    None => Err(PyIndexError::new_err("この節はもう文書に無い")),
                },
                _ => Err(PyIndexError::new_err("この節はもう文書に無い")),
            }
        } else {
            let mut page = g.doc.page.unwrap_or_default();
            // 空から始めると、書き替えた辺の余白しか残りません(2026-08-30)
            let mut raw = g
                .doc
                .sect_raw
                .clone()
                .unwrap_or_else(|| ooxml::sect_xml(&page));
            f(&mut page, &mut raw);
            g.doc.page = Some(page);
            g.doc.sect_raw = Some(raw);
            Ok(())
        }
    }
}

#[pymethods]
impl PySection {
    /// **節の始め方。** `"new_page"`(改ページして始める)か
    /// `"continuous"`(改ページしない)。
    ///
    /// 文書末の節は改ページの概念を持たないので `"new_page"` を返します
    /// (本家も既定はこれです)。読みが無くて連載のサンプルが止まりました
    /// (2026-08-28)。
    #[getter]
    fn start_type(&self) -> PyResult<&'static str> {
        let g = lock(&self.inner)?;
        let mids = g.section_blocks();
        // 節の始め方は、**その節の前にある区切り**が決めます(python-docx と
        // 同じ数え方)。最初の節の前には区切りが無いので new_page です。
        // 前は自分の後ろの区切りを見ていたので、`add_section("continuous")`
        // の印が1つ前の節に付いて見えました
        if self.idx == 0 {
            return Ok("new_page");
        }
        match g.doc.blocks.get(mids[self.idx - 1]) {
            Some(Block::Para(p)) => Ok(match p.sect.as_ref() {
                Some(sc) if sc.continuous => "continuous",
                _ => "new_page",
            }),
            _ => Err(PyIndexError::new_err("この節はもう文書に無い")),
        }
    }

    #[getter]
    fn page_width_mm(&self) -> PyResult<f32> {
        Ok(self.page()?.w_mm)
    }

    #[setter]
    fn set_page_width_mm(&self, v: f32) -> PyResult<()> {
        self.mutate(|p, raw| {
            p.w_mm = v;
            *raw = patch_sect(raw, "w:pgSz", "w:w", mm_twips(v));
            *raw = match_orientation(raw, p);
        })
    }

    #[getter]
    fn page_height_mm(&self) -> PyResult<f32> {
        Ok(self.page()?.h_mm)
    }

    #[setter]
    fn set_page_height_mm(&self, v: f32) -> PyResult<()> {
        self.mutate(|p, raw| {
            p.h_mm = v;
            *raw = patch_sect(raw, "w:pgSz", "w:h", mm_twips(v));
            *raw = match_orientation(raw, p);
        })
    }

    /// **紙の向きを変える**(2026-08-27。台帳の追補)。
    /// `"portrait"` / `"landscape"`。
    ///
    /// 読むのは動いていましたが、**変える口がありません**でした。
    /// 幅と高さを1つずつ入れ替えると、途中で正方形になって
    /// 「どちらの向きか」が決まらない瞬間ができます。1手で入れ替えます。
    #[setter]
    fn set_orientation(&self, value: &str) -> PyResult<()> {
        let want_landscape = match value {
            "landscape" | "横" => true,
            "portrait" | "縦" => false,
            other => {
                return Err(PyValueError::new_err(format!(
                    "向きは portrait / landscape: {other:?}"
                )))
            }
        };
        let p0 = self.page()?;
        if (p0.w_mm > p0.h_mm) == want_landscape {
            return Ok(());
        }
        let (w, h) = (p0.h_mm, p0.w_mm);
        self.mutate(|p, raw| {
            p.w_mm = w;
            p.h_mm = h;
            *raw = patch_sect(raw, "w:pgSz", "w:w", mm_twips(w));
            *raw = patch_sect(raw, "w:pgSz", "w:h", mm_twips(h));
            // **本家は向きの札も持ちます。** 大きさだけ入れ替えて札を
            // 置いたままにすると、Word の「ページ設定」が食い違います
            *raw = patch_sect_text(
                raw,
                "w:pgSz",
                "w:orient",
                if want_landscape { "landscape" } else { "portrait" },
            );
        })
    }

    #[getter]
    fn left_margin_mm(&self) -> PyResult<f32> {
        Ok(self.page()?.left_mm)
    }

    #[setter]
    fn set_left_margin_mm(&self, v: f32) -> PyResult<()> {
        self.mutate(|p, raw| {
            p.left_mm = v;
            *raw = patch_sect(raw, "w:pgMar", "w:left", mm_twips(v));
        })
    }

    #[getter]
    fn right_margin_mm(&self) -> PyResult<f32> {
        Ok(self.page()?.right_mm)
    }

    #[setter]
    fn set_right_margin_mm(&self, v: f32) -> PyResult<()> {
        self.mutate(|p, raw| {
            p.right_mm = v;
            *raw = patch_sect(raw, "w:pgMar", "w:right", mm_twips(v));
        })
    }

    #[getter]
    fn top_margin_mm(&self) -> PyResult<f32> {
        Ok(self.page()?.top_mm)
    }

    #[setter]
    fn set_top_margin_mm(&self, v: f32) -> PyResult<()> {
        self.mutate(|p, raw| {
            p.top_mm = v;
            *raw = patch_sect(raw, "w:pgMar", "w:top", mm_twips(v));
        })
    }

    #[getter]
    fn bottom_margin_mm(&self) -> PyResult<f32> {
        Ok(self.page()?.bottom_mm)
    }

    #[setter]
    fn set_bottom_margin_mm(&self, v: f32) -> PyResult<()> {
        self.mutate(|p, raw| {
            p.bottom_mm = v;
            *raw = patch_sect(raw, "w:pgMar", "w:bottom", mm_twips(v));
        })
    }

    /// 向き。"portrait" か "landscape"(紙の幅と高さから見る)。
    #[getter]
    fn orientation(&self) -> PyResult<&'static str> {
        let p = self.page()?;
        Ok(if p.w_mm > p.h_mm { "landscape" } else { "portrait" })
    }

    fn __repr__(&self) -> PyResult<String> {
        let p = self.page()?;
        Ok(format!("<officework.doc.Section {:.0}×{:.0}mm>", p.w_mm, p.h_mm))
    }
}

// ───────────────────────────────────────── 文書の情報

/// 文書の情報(docProps/core.xml)。python-docx の core_properties の形。
/// 呼び名は本家に合わせる: author = docx の dc:creator、comments = 説明欄。
#[pyclass(name = "CoreProperties", module = "officework.doc")]
struct PyCoreProps {
    inner: Arc<Mutex<Inner>>,
}

#[pymethods]
impl PyCoreProps {
    #[getter]
    fn author(&self) -> PyResult<String> {
        Ok(lock(&self.inner)?.doc.props.creator.clone())
    }
    #[setter]
    fn set_author(&self, value: &str) -> PyResult<()> {
        lock(&self.inner)?.doc.props.creator = value.to_string();
        Ok(())
    }
    #[getter]
    fn title(&self) -> PyResult<String> {
        Ok(lock(&self.inner)?.doc.props.title.clone())
    }
    #[setter]
    fn set_title(&self, value: &str) -> PyResult<()> {
        lock(&self.inner)?.doc.props.title = value.to_string();
        Ok(())
    }
    #[getter]
    fn keywords(&self) -> PyResult<String> {
        Ok(lock(&self.inner)?.doc.props.keywords.clone())
    }
    #[setter]
    fn set_keywords(&self, value: &str) -> PyResult<()> {
        lock(&self.inner)?.doc.props.keywords = value.to_string();
        Ok(())
    }
    #[getter]
    fn subject(&self) -> PyResult<String> {
        Ok(lock(&self.inner)?.doc.props.subject.clone())
    }
    #[setter]
    fn set_subject(&self, value: &str) -> PyResult<()> {
        lock(&self.inner)?.doc.props.subject = value.to_string();
        Ok(())
    }
    #[getter]
    fn comments(&self) -> PyResult<String> {
        Ok(lock(&self.inner)?.doc.props.description.clone())
    }
    #[setter]
    fn set_comments(&self, value: &str) -> PyResult<()> {
        lock(&self.inner)?.doc.props.description = value.to_string();
        Ok(())
    }

    fn __repr__(&self) -> PyResult<String> {
        let g = lock(&self.inner)?;
        Ok(format!(
            "<officework.doc.CoreProperties {:?} by {:?}>",
            g.doc.props.title, g.doc.props.creator
        ))
    }
}

// ───────────────────────────────────────── コメント

/// A comment of a paragraph. It unpacks as `(author, text)` as the comments of a paragraph
/// did before they had a date.
#[pyclass(name = "Comment", module = "officework.doc", skip_from_py_object)]
#[derive(Clone)]
struct PyComment {
    c: typeset::Comment,
}

#[pymethods]
impl PyComment {
    #[getter]
    fn author(&self) -> String {
        self.c.author.clone()
    }

    #[getter]
    fn text(&self) -> String {
        self.c.text.clone()
    }

    #[getter]
    fn initials(&self) -> Option<String> {
        self.c.initials.clone()
    }

    /// The date and time as a `datetime.datetime` with no time zone (the local wall clock,
    /// to the minute), or `None` when the comment has no date.
    #[getter]
    fn date<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        let Some((y, mo, d, h, mi)) = self.c.wall_clock() else { return Ok(None) };
        let dt = py.import("datetime")?.getattr("datetime")?;
        Ok(Some(dt.call1((y, mo, d, h, mi))?))
    }

    fn __len__(&self) -> usize {
        2
    }

    fn __getitem__(&self, i: isize) -> PyResult<String> {
        match i {
            0 | -2 => Ok(self.c.author.clone()),
            1 | -1 => Ok(self.c.text.clone()),
            _ => Err(PyIndexError::new_err("A comment has 2 items: (author, text)")),
        }
    }

    fn __iter__(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let t = pyo3::types::PyTuple::new(py, [self.c.author.clone(), self.c.text.clone()])?;
        Ok(t.as_any().call_method0("__iter__")?.unbind())
    }

    fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
        match other.extract::<PyRef<'_, PyComment>>() {
            Ok(o) => o.c == self.c,
            Err(_) => other
                .extract::<(String, String)>()
                .is_ok_and(|(a, t)| a == self.c.author && t == self.c.text),
        }
    }

    fn __repr__(&self) -> String {
        format!("<officework.doc.Comment {:?} {:?} {:?}>", self.c.author, self.c.date, self.c.text)
    }
}

// ───────────────────────────────────────── 段落

/// 1つの段落。本文にも表のセルの中にもある。
#[pyclass(name = "Paragraph", module = "officework.doc")]
struct PyParagraph {
    inner: Arc<Mutex<Inner>>,
    loc: Loc,
}

impl PyParagraph {
    fn with<T>(&self, f: impl FnOnce(&Paragraph) -> T) -> PyResult<T> {
        let g = lock(&self.inner)?;
        let p = g.para(&self.loc).ok_or_else(|| {
            PyIndexError::new_err("この段落はもう文書に無い(文書の形が変わった)")
        })?;
        Ok(f(p))
    }

    fn with_mut<T>(&self, f: impl FnOnce(&mut Paragraph) -> T) -> PyResult<T> {
        let mut g = lock(&self.inner)?;
        let p = g.para_mut(&self.loc).ok_or_else(|| {
            PyIndexError::new_err("この段落はもう文書に無い(文書の形が変わった)")
        })?;
        Ok(f(p))
    }
}

#[pymethods]
impl PyParagraph {
    /// 段落の字(run をつないだもの)。
    #[getter]
    fn text(&self) -> PyResult<String> {
        self.with(para_text)
    }

    /// 字を入れ替える。**段落の性質(見出し・寄せ・箇条書き・字下げ・しおり・図)は
    /// 据え置き**で、字の書式は先頭 run のものを継ぐ。
    ///
    /// 段落の中で書式が分かれている(「請求先: 」が明朝で「□□□」が太字、など)
    /// ときは、**全部が先頭 run の書式になる**。分かれ目を残したいときは
    /// `replace()` を使う — そちらは見つかった所だけを差し替える。
    #[setter]
    fn set_text(&self, text: &str) -> PyResult<()> {
        if text.contains('\n') {
            return Err(PyValueError::new_err(
                "段落は1つ。改行を入れたいなら段落を分けるか、セルなら Cell.text に入れる",
            ));
        }
        self.with_mut(|p| set_para_text(p, text))
    }

    /// この段落の中だけで置き換える。返りは置き換えた回数。
    /// **run の切れ目を残す**(書式の分かれ目が動かない)。
    fn replace(&self, old: &str, new: &str) -> PyResult<usize> {
        self.with_mut(|p| {
            let snap = p.snap_text();
            let n = replace_in_runs(&mut p.runs, old, new);
            p.follow_text(snap);
            n
        })
    }

    /// この段落の**前**に段落を差す(python-docx と同じ口。add_paragraph は
    /// 末尾だけ)。手元の段落・run の札は**位置**で指しているので、
    /// 差した後は引き直すこと(シートの札と同じ作法)。
    #[pyo3(signature = (text=""))]
    fn insert_paragraph_before(&self, text: &str) -> PyResult<PyParagraph> {
        let mut g = lock(&self.inner)?;
        let mut p = Paragraph { line_spacing: 1.0, ..Default::default() };
        set_para_text(&mut p, text);
        match self.loc {
            Loc::Body(b) => {
                if b > g.doc.blocks.len() {
                    return Err(PyIndexError::new_err("この段落はもう文書に無い"));
                }
                g.doc.insert_block(b, Block::Para(p));
                Ok(PyParagraph { inner: Arc::clone(&self.inner), loc: Loc::Body(b) })
            }
            Loc::HeadFoot { header, para } => {
                g.hf_edited[!header as usize] = true;
                let hf = if header { &mut g.doc.header } else { &mut g.doc.footer };
                if para > hf.paragraphs.len() {
                    return Err(PyIndexError::new_err("この段落はもうヘッダーに無い"));
                }
                hf.paragraphs.insert(para, p);
                Ok(PyParagraph {
                    inner: Arc::clone(&self.inner),
                    loc: Loc::HeadFoot { header, para },
                })
            }
            Loc::Cell { block, row, col, para } => {
                let cell = match g.doc.blocks.get_mut(block) {
                    Some(Block::Table(t)) => {
                        t.rows.get_mut(row).and_then(|r| r.get_mut(col))
                    }
                    _ => None,
                }
                .ok_or_else(|| PyIndexError::new_err("このセルはもう文書に無い"))?;
                if para > cell.paragraphs.len() {
                    return Err(PyIndexError::new_err("この段落はもうセルに無い"));
                }
                cell.paragraphs.insert(para, p);
                Ok(PyParagraph {
                    inner: Arc::clone(&self.inner),
                    loc: Loc::Cell { block, row, col, para },
                })
            }
        }
    }

    /// 書式のまとまり(run)の一覧。位置で引き直す**手**(handle)—
    /// 読みも書きもここから(python-docx の run と同じ使い方)。
    #[getter]
    fn runs(&self) -> PyResult<Vec<PyRun>> {
        let n = self.with(|p| p.runs.len())?;
        Ok((0..n)
            .map(|idx| PyRun { inner: Arc::clone(&self.inner), loc: self.loc.clone(), idx })
            .collect())
    }

    /// この段落のリンク [(字, URL)]。python-docx の hyperlinks と同じ役。
    #[getter]
    fn hyperlinks(&self) -> PyResult<Vec<(String, String)>> {
        self.with(|p| {
            p.runs
                .iter()
                .filter_map(|r| r.fmt.link.clone().map(|u| (r.text.clone(), u)))
                .collect()
        })
    }

    /// 段落の末尾にリンクを足す(python-docx の add_hyperlink と同じ役)。
    /// 書式は末尾の run を継ぐ。返りは足した run。
    #[pyo3(signature = (text, address))]
    fn add_hyperlink(&self, text: &str, address: &str) -> PyResult<PyRun> {
        let idx = self.with_mut(|p| {
            let (pt, font, mut fmt) = p
                .runs
                .last()
                .map(|r| (r.size_pt, r.font.clone(), r.fmt.clone()))
                .unwrap_or((None, None, CharFormat::default()));
            fmt.link = Some(address.to_string());
            p.runs.push(Run { text: text.to_string(), size_pt: pt, font, fmt });
            p.runs.len() - 1
        })?;
        Ok(PyRun { inner: Arc::clone(&self.inner), loc: self.loc.clone(), idx })
    }

    /// 段落の末尾に run を継ぎ足す(python-docx の add_run)。
    /// 書式は**末尾の run のものを継ぐ**(text の代入が先頭を継ぐのと対 —
    /// 続きを書くなら続きの書式)。段落が空なら既定の大きさの素の run。
    #[pyo3(signature = (text=""))]
    /// 段落の末尾に run を足す(python-docx の `add_run`)。
    ///
    /// **書式は継ぎません。** 素の run を作り、太字などは呼ぶ側が
    /// 足します(本家と同じ)。前は直前の run から書式を丸ごと写して
    /// いたので、`太字 → 普通 → 斜体` と足すと後ろが全部太字のままに
    /// なっていました(2026-09-01。python-docx の見本で見つかりました)。
    ///
    /// 書体と大きさだけは継ぎます — 段落の途中で書体が戻るのは
    /// 見た目の事故になるためです。どちらも呼ぶ側で上書きできます。
    fn add_run(&self, text: &str) -> PyResult<PyRun> {
        let idx = self.with_mut(|p| {
            let (pt, font) = p
                .runs
                .last()
                .map(|r| (r.size_pt, r.font.clone()))
                .unwrap_or((None, None));
            p.runs.push(Run {
                text: text.to_string(),
                size_pt: pt,
                font,
                fmt: CharFormat::default(),
            });
            p.runs.len() - 1
        })?;
        Ok(PyRun { inner: Arc::clone(&self.inner), loc: self.loc.clone(), idx })
    }

    /// 段落の役目かスタイル。役目を知る物は "body" / "heading1"〜 / "toc1" 等、
    /// それ以外のスタイルは**名前**(styles.xml の名乗り。無ければ styleId)。
        /// **スタイルが言っている字の見た目を読む。** 中身は `Doc.style_look` と
    /// 同じです。段落から直に引けると `p.style.font.size` が通ります。
    fn style_look(&self, py: Python<'_>, name: &str) -> PyResult<Option<Py<PyAny>>> {
        let g = lock(&self.inner)?;
        let Some(st) = g
            .doc
            .styles
            .iter()
            .chain(g.doc.styles_new.iter())
            .find(|s| s.name == name || s.id == name)
        else {
            return Ok(None);
        };
        let d = PyDict::new(py);
        let l = &st.look;
        for (k, v) in [("bold", l.bold), ("italic", l.italic),
                       ("underline", l.underline), ("strike", l.strike)] {
            if let Some(x) = v {
                d.set_item(k, x)?;
            }
        }
        if let Some(x) = l.size_pt {
            d.set_item("size", x)?;
        }
        for (k, v) in [("color", &l.color), ("font", &l.font), ("fill", &l.fill)] {
            if let Some(x) = v {
                d.set_item(k, x)?;
            }
        }
        Ok(Some(d.into_any().unbind()))
    }

    /// **スタイル定義の性質を読む。** 中身は `Doc.style_props` と同じです。
    /// 段落から直に引けると、`p.style.base_style` のような書き方が通ります。
    fn style_props<'py>(&self, py: Python<'py>, name: &str) -> PyResult<Bound<'py, PyDict>> {
        let g = lock(&self.inner)?;
        let s = g
            .doc
            .styles
            .iter()
            .chain(g.doc.styles_new.iter())
            .find(|s| s.name == name || s.id == name)
            .ok_or_else(|| PyValueError::new_err(format!("スタイル「{name}」が無い")))?;
        let d = PyDict::new(py);
        d.set_item("name", if s.name.is_empty() { s.id.clone() } else { s.name.clone() })?;
        d.set_item("style_id", s.id.clone())?;
        d.set_item("based_on", s.based_on.clone())?;
        d.set_item("hidden", s.hidden)?;
        d.set_item("unhide_when_used", s.unhide_when_used)?;
        d.set_item("locked", s.locked)?;
        d.set_item("quick_style", s.quick_style)?;
        d.set_item("priority", s.priority)?;
        d.set_item("alignment", s.para.align.map(align_word))?;
        d.set_item("space_before", s.para.space_before_pt)?;
        d.set_item("space_after", s.para.space_after_pt)?;
        d.set_item("line_spacing", s.para.line_spacing)?;
        d.set_item("indent_level", s.para.indent)?;
        d.set_item(
            "first_line_indent",
            s.para.first_line_twips.map(|t| t as f32 / 20.0),
        )?;
        Ok(d)
    }

    /// **持っていない口に書かれたことを帳簿に足す。**
    /// 中身は `Doc.note_unsupported` と同じです。
    fn note_unsupported(&self, the_name: &str) -> PyResult<()> {
        let mut g = lock(&self.inner)?;
        match g.unsupported.iter_mut().find(|(n, _)| n == the_name) {
            Some((_, k)) => *k += 1,
            None => g.unsupported.push((the_name.to_string(), 1)),
        }
        Ok(())
    }

    /// **この段落のスタイルの styleId**(docx の `w:pStyle w:val`)。
    /// 名前(`style`)ではなくファイルの中の名前です。無ければ None。
    #[getter]
    fn style_id(&self) -> PyResult<Option<String>> {
        let g = lock(&self.inner)?;
        let p = g.para(&self.loc).ok_or_else(|| {
            PyIndexError::new_err("この段落はもう文書に無い(文書の形が変わった)")
        })?;
        Ok(p.style_id.clone())
    }

    #[getter]
    fn style(&self) -> PyResult<String> {
        let g = lock(&self.inner)?;
        let p = g.para(&self.loc).ok_or_else(|| {
            PyIndexError::new_err("この段落はもう文書に無い(文書の形が変わった)")
        })?;
        Ok(match p.style {
            typeset::ParaStyle::Body => match &p.style_id {
                Some(id) => g
                    .doc
                    .styles
                    .iter()
                    .chain(g.doc.styles_new.iter())
                    .find(|s| s.id == *id)
                    .map(|s| if s.name.is_empty() { s.id.clone() } else { s.name.clone() })
                    .unwrap_or_else(|| id.clone()),
                None => "body".to_string(),
            },
            typeset::ParaStyle::Title => "title".to_string(),
            typeset::ParaStyle::Heading(n) => format!("heading{n}"),
            typeset::ParaStyle::Toc(n) => format!("toc{n}"),
            typeset::ParaStyle::Tof => "tof".to_string(),
            // 引用(AsciiDoc の `____`)。**下の set_style が受ける綴りと
            // 同じ物を返す** — 読んで書き戻したら元に戻ること
            typeset::ParaStyle::Quote => "quote".to_string(),
        })
    }

    /// 段落の役目かスタイルを替える。"body"("Normal")と "heading1"〜3
    /// ("Heading 1"・"見出し 1" でも)は役目として持ち、それ以外は
    /// **styles にある段落スタイルの名前**を受ける(2026-08-12 発注者確定 —
    /// 無い名前は add_style で作ってから。黙って作らない)。
    #[setter]
    fn set_style(&self, value: &str) -> PyResult<()> {
        let v = value.to_ascii_lowercase().replace(' ', "");
        // 見出しと目次は 1〜9 の段を受けます(`style` の getter が返す綴りを
        // そのまま書き戻せるように)。docx の Heading1〜9 / TOC1〜9 と同じです
        let para_h_mm = |head: &str| -> Option<u8> {
            v.strip_prefix(head)
                .and_then(|n| n.parse::<u8>().ok())
                .filter(|n| (1..=9).contains(n))
        };
        let role = match v.as_str() {
            "body" | "normal" | "標準" => Some(typeset::ParaStyle::Body),
            "title" | "表題" => Some(typeset::ParaStyle::Title),
            "quote" | "引用" => Some(typeset::ParaStyle::Quote),
            "tof" | "図表目次" => Some(typeset::ParaStyle::Tof),
            _ => para_h_mm("heading")
                .or_else(|| para_h_mm("見出し"))
                .map(typeset::ParaStyle::Heading)
                .or_else(|| para_h_mm("toc").or_else(|| para_h_mm("目次")).map(typeset::ParaStyle::Toc)),
        };
        // 箇条書きと番号付きは日本語の名前でも受けます(手引きがこの
        // 書き方です)。Word の組み込みスタイルの名前に直してから探します
        let value = match v.as_str() {
            "箇条書き" | "listbullet" => "List Bullet",
            "番号付き" | "番号付きリスト" | "listnumber" => "List Number",
            _ => value,
        };
        let mut g = lock(&self.inner)?;
        let (style, style_id) = match role {
            Some(r) => (r, None),
            None => {
                let found = g
                    .doc
                    .styles
                    .iter()
                    .chain(g.doc.styles_new.iter())
                    .find(|s| {
                        (s.name == value || s.id == value)
                            && (s.kind == "paragraph" || s.kind.is_empty())
                    })
                    .map(|s| s.id.clone());
                // **Word が使ったときに作る組み込みスタイル**なら、ここで
                // 作ります(List Bullet など)。Word と同じ振る舞いです
                let found = found.or_else(|| {
                    typeset::latent_style(value).map(|(id, name)| {
                        g.doc.styles_new.push(typeset::StyleInfo {
                            id: id.to_string(),
                            name: name.to_string(),
                            kind: "paragraph".into(),
                            ..Default::default()
                        });
                        id.to_string()
                    })
                });
                match found {
                    Some(id) => (typeset::ParaStyle::Body, Some(id)),
                    None => {
                        return Err(PyValueError::new_err(format!(
                            "スタイル「{value}」が styles に無い(add_style で作ってから)"
                        )))
                    }
                }
            }
        };
        let p = g.para_mut(&self.loc).ok_or_else(|| {
            PyIndexError::new_err("この段落はもう文書に無い(文書の形が変わった)")
        })?;
        p.style = style;
        // **箇条書きのスタイルは、箇条書きにします**(2026-09-01 発注者
        // 「箇条書きも番号リストもできていない」)。前は名前を付けるだけで、
        // 模型の `list` が None のままでした。行頭文字も番号も出ません
        if let Some(id) = style_id.as_deref() {
            let v = id.to_ascii_lowercase();
            if v.starts_with("listbullet") {
                p.list = typeset::ListKind::Bullet;
            } else if v.starts_with("listnumber") || v.starts_with("listparagraph") {
                p.list = typeset::ListKind::Number;
            }
        }
        p.style_id = style_id;
        Ok(())
    }

    /// 行の寄せ。"left" / "center" / "right" / "justify" / "distribute"。
    /// **文書が何も言っていなければ `None`** です(2026-09-01)。既定は左ですが、
    /// 「左と言った」と「言わない」は別で、後者はスタイルから受け継ぎます。
    #[getter]
    fn align(&self) -> PyResult<Option<String>> {
        self.with(|p| {
            (p.align_explicit || p.align != typeset::Align::Left)
                .then(|| align_word(p.align).to_string())
        })
    }

    #[setter]
    fn set_align(&self, value: &str) -> PyResult<()> {
        let a = match value {
            "left" => typeset::Align::Left,
            "center" => typeset::Align::Center,
            "right" => typeset::Align::Right,
            "justify" => typeset::Align::Justify,
            "distribute" => typeset::Align::Distribute,
            _ => {
                return Err(PyValueError::new_err(format!(
                    "寄せは left / center / right / justify / distribute: {value:?}"
                )))
            }
        };
        self.with_mut(|p| {
            p.align = a;
            p.align_explicit = true;
        })
    }

    /// 行間の倍率。docx の `w:spacing w:lineRule="auto"` と対です。
    /// **文書が何も言っていなければ `None`**(1.0 とは別)。
    #[getter]
    fn line_spacing(&self) -> PyResult<Option<f32>> {
        self.with(|p| (p.line_spacing > 0.0).then_some(p.line_spacing))
    }

    #[setter]
    fn set_line_spacing(&self, value: f32) -> PyResult<()> {
        if !(0.5..=5.0).contains(&value) {
            return Err(PyValueError::new_err(format!(
                "行間の倍率は 0.5〜5.0(それ以外は読みにくさの事故): {value}"
            )));
        }
        self.with_mut(|p| p.line_spacing = value)
    }

    /// **1行目の字下げ(pt)。** 正で字下げ、負でぶら下げです。
    ///
    /// 日本の書類は本文の1行目を全角1字ぶん下げます(10.5pt の字なら
    /// 10.5pt)。模型は docx と同じ twip で持っているので、ここで直します。
    #[getter]
    /// **文書が何も言っていなければ `None`** です。
    fn first_line_indent(&self) -> PyResult<Option<f32>> {
        self.with(|p| (p.first_line_twips != 0).then_some(p.first_line_twips as f32 / 20.0))
    }

    #[setter]
    fn set_first_line_indent(&self, value: f32) -> PyResult<()> {
        if !(-200.0..=200.0).contains(&value) {
            return Err(PyValueError::new_err(format!(
                "1行目の字下げは -200〜200pt: {value}"
            )));
        }
        self.with_mut(|p| p.first_line_twips = (value * 20.0).round() as i32)
    }

    /// **左のインデント(段数)。** 1段 = 全角2字ぶんです。
    ///
    /// docx は twip で持ちますが、模型は段数です(日本の書類の慣習)。
    /// pt との対応は本文の字の大きさで変わるので、ここは段数のまま渡します。
    #[getter]
    fn indent_level(&self) -> PyResult<u32> {
        self.with(|p| p.indent as u32)
    }

    /// **左の字下げ(pt)。** docx の `w:ind w:left` をそのまま。
    /// 段数(`indent_level`)は全角2字きざみなので、細かい値はこちらです。
    /// 何も言っていなければ `None`。
    #[getter]
    fn left_indent(&self) -> PyResult<Option<f32>> {
        self.with(|p| (p.left_twips != 0).then_some(p.left_twips as f32 / 20.0))
    }

    #[setter]
    fn set_left_indent(&self, value: Option<f32>) -> PyResult<()> {
        self.with_mut(|p| p.left_twips = value.map_or(0, |v| (v * 20.0).round() as i32))
    }

    /// **行間の決め方。** `"auto"`(倍率)・`"exact"`(この高さで固定)・
    /// `"atLeast"`(この高さ以上)。何も言っていなければ `None`。
    #[getter]
    fn line_spacing_rule(&self) -> PyResult<Option<String>> {
        self.with(|p| match p.line_pt {
            Some((_, true)) => Some("exact".to_string()),
            Some((_, false)) => Some("atLeast".to_string()),
            None => (p.line_spacing > 0.0).then(|| "auto".to_string()),
        })
    }

    #[setter]
    fn set_indent_level(&self, value: u32) -> PyResult<()> {
        if value > 9 {
            return Err(PyValueError::new_err(format!("インデントは 0〜9 段: {value}")));
        }
        self.with_mut(|p| p.indent = value as u8)
    }

    /// **段落の前の空き(pt)**(台帳 #5。2026-08-27)。
    ///
    /// 開催通知のような1枚物で、見出しと本文の間を空けるのに要ります。
    #[getter]
    fn space_before(&self) -> PyResult<Option<f32>> {
        self.with(|p| (p.space_before_pt != 0.0).then_some(p.space_before_pt))
    }

    #[setter]
    fn set_space_before(&self, value: f32) -> PyResult<()> {
        if !(0.0..=200.0).contains(&value) {
            return Err(PyValueError::new_err(format!("段落の前の空きは 0〜200pt: {value}")));
        }
        self.with_mut(|p| p.space_before_pt = value)
    }

    /// **段落の後ろの空き(pt)**(台帳 #5)。
    #[getter]
    fn space_after(&self) -> PyResult<Option<f32>> {
        self.with(|p| (p.space_after_pt != 0.0).then_some(p.space_after_pt))
    }

    #[setter]
    fn set_space_after(&self, value: f32) -> PyResult<()> {
        if !(0.0..=200.0).contains(&value) {
            return Err(PyValueError::new_err(format!("段落の後ろの空きは 0〜200pt: {value}")));
        }
        self.with_mut(|p| p.space_after_pt = value)
    }

    /// この段落の前で改ページする(docx の w:pageBreakBefore)。
    #[getter]
    fn page_break_before(&self) -> PyResult<bool> {
        self.with(|p| p.page_break_before)
    }

    #[setter]
    fn set_page_break_before(&self, value: bool) -> PyResult<()> {
        self.with_mut(|p| p.page_break_before = value)
    }

    /// 表のセルの中の段落なら True。
    #[getter]
    fn in_table(&self) -> bool {
        matches!(self.loc, Loc::Cell { .. })
    }

    /// この段落の画像 [(幅mm, 高さmm)]。開いた文書にあった物と
    /// add_picture で足した物の両方が見える(sheet の images と同じ形)。
    #[getter]
    fn images(&self) -> PyResult<Vec<(f32, f32)>> {
        self.with(|p| {
            p.images
                .iter()
                .chain(p.images_new.iter())
                .map(|im| (im.w_mm, im.h_mm))
                .collect()
        })
    }

    /// The comments of this paragraph, as `Comment` objects (`.author`, `.text`, `.date`,
    /// `.initials`). A comment unpacks as `(author, text)`. A comment belongs to the whole
    /// paragraph (the model keeps no range inside the text).
    #[getter]
    fn comments(&self) -> PyResult<Vec<PyComment>> {
        self.with(|p| p.comments.iter().cloned().map(|c| PyComment { c }).collect())
    }

    /// Adds a comment to this paragraph. `date` is the time of the comment: `None` is now
    /// (local time), or give a `datetime` (a timezone-aware one is turned into local time) or
    /// an ISO 8601 string. It is saved in `w:date` (docx) or `dc:date` (odt).
    #[pyo3(signature = (text, author="", date=None))]
    fn add_comment(&self, text: &str, author: &str, date: Option<&Bound<'_, PyAny>>) -> PyResult<()> {
        let date = match date {
            None => book::tz::local_now().1,
            Some(d) if d.is_none() => book::tz::local_now().1,
            Some(d) => {
                let s = if let Ok(s) = d.extract::<String>() {
                    s
                } else {
                    let mut d = d.clone();
                    if !d.getattr("tzinfo")?.is_none() {
                        d = d.call_method0("astimezone")?;
                        d = d.call_method("replace", (), Some(&{
                            let kw = PyDict::new(d.py());
                            kw.set_item("tzinfo", d.py().None())?;
                            kw
                        }))?;
                    }
                    d.call_method1("strftime", ("%Y-%m-%dT%H:%M:%S",))?.extract::<String>()?
                };
                if typeset::Comment::parse_date(&s).is_none() {
                    return Err(PyValueError::new_err(format!("The date of a comment is a datetime or an ISO 8601 string: {s:?}")));
                }
                s
            }
        };
        self.with_mut(|p| {
            p.comments.push(typeset::Comment {
                author: author.to_string(),
                text: text.to_string(),
                date: Some(date),
                initials: None,
                ..Default::default()
            })
        })
    }

    fn __repr__(&self) -> PyResult<String> {
        let t = self.text()?;
        let short: String = t.chars().take(20).collect();
        Ok(format!(
            "<officework.doc.Paragraph {:?}{}>",
            short,
            if t.chars().count() > 20 { "…" } else { "" }
        ))
    }
}

/// 書式のまとまり。**位置(段落+何番目)で引き直す手**(handle)。
/// 当初は凍った写しだったが、run 単位の書き(add_text / clear / bold の
/// 代入)のために手に変えた(2026-08-12 夜)。段落の text の代入や
/// replace で run の並びが変わった後は、runs から引き直すこと。
#[pyclass(name = "Run", module = "officework.doc")]
struct PyRun {
    inner: Arc<Mutex<Inner>>,
    loc: Loc,
    idx: usize,
}

impl PyRun {
    fn with<T>(&self, f: impl FnOnce(&Run) -> T) -> PyResult<T> {
        let g = lock(&self.inner)?;
        let r = g
            .para(&self.loc)
            .and_then(|p| p.runs.get(self.idx))
            .ok_or_else(|| {
                PyIndexError::new_err("この run はもう文書に無い(段落の形が変わった)")
            })?;
        Ok(f(r))
    }

    fn with_mut<T>(&self, f: impl FnOnce(&mut Run) -> T) -> PyResult<T> {
        let mut g = lock(&self.inner)?;
        let p = g.para_mut(&self.loc).ok_or_else(|| {
            PyIndexError::new_err("この段落はもう文書に無い(文書の形が変わった)")
        })?;
        let r = p.runs.get_mut(self.idx).ok_or_else(|| {
            PyIndexError::new_err("この run はもう文書に無い(段落の形が変わった)")
        })?;
        Ok(f(r))
    }
}

#[pymethods]
impl PyRun {
    /// **Add a picture to this run's paragraph** (the role of python-docx's
    /// `run.add_picture`). A path or bytes.
    ///
    /// The original puts the picture inside the run, but in this model the
    /// **paragraph** holds pictures. It sits in the same paragraph, so it prints
    /// in the same place. This was listed as "picture inside a run" on the
    /// tracking list (2026-08-28).
    #[pyo3(signature = (image, width_mm=None, height_mm=None))]
    fn add_picture(
        &self,
        image: &Bound<'_, PyAny>,
        width_mm: Option<f32>,
        height_mm: Option<f32>,
    ) -> PyResult<()> {
        let (data, w_mm, h_mm) = read_picture(image, width_mm, height_mm)?;
        let mut g = lock(&self.inner)?;
        let p = g.para_mut(&self.loc).ok_or_else(|| {
            PyIndexError::new_err("この段落はもう文書に無い")
        })?;
        p.images_new.push(typeset::InlineImage {
            bytes: std::sync::Arc::new(data),
            w_mm,
            h_mm,
            tex: None,
            src: None,
            off: 0,
            shape: None, // a picture, never a drawn shape,
            fill: None,
            parts: Vec::new(),
            valign: Default::default(),
        });
        Ok(())
    }

    #[getter]
    fn text(&self) -> PyResult<String> {
        self.with(|r| r.text.clone())
    }

    #[setter]
    fn set_text(&self, value: &str) -> PyResult<()> {
        self.with_mut(|r| r.text = value.to_string())
    }

    /// 字の大きさ(pt)。**None は「指定なし」**(文書の既定に従う)—
    /// 本家 python-docx の font.size が None を返すのと同じ約束。
    /// 以前はここで 10.5 を作って返していた(往復で焼き付く穴の一部)
    #[getter]
    fn size_pt(&self) -> PyResult<Option<f32>> {
        self.with(|r| r.size_pt)
    }

    /// None を入れると指定を外す(文書の既定に従う字に戻る)
    #[setter]
    fn set_size_pt(&self, value: Option<f32>) -> PyResult<()> {
        if let Some(v) = value {
            if !(1.0..=400.0).contains(&v) {
                return Err(PyValueError::new_err(format!("文字の大きさ(pt)が変: {v}")));
            }
        }
        self.with_mut(|r| r.size_pt = value)
    }

    #[getter]
    fn font(&self) -> PyResult<Option<String>> {
        self.with(|r| r.font.clone())
    }

    #[setter]
    fn set_font(&self, value: Option<String>) -> PyResult<()> {
        self.with_mut(|r| r.font = value.filter(|v| !v.is_empty()))
    }

    /// **太字。三択です。** `True` = 太字、`False` = あえて太字にしない、
    /// `None` = 何も言わない(スタイルや文書の既定に従う)。
    ///
    /// python-docx と同じ約束です。前は `None` を `False` に潰していたので、
    /// 受け継ぎの情報が消えていました(2026-09-01)。
    #[getter]
    fn bold(&self) -> PyResult<Option<bool>> {
        self.with(|r| r.fmt.explicit.bold.then_some(r.fmt.bold))
    }

    #[setter]
    fn set_bold(&self, value: Option<bool>) -> PyResult<()> {
        self.with_mut(|r| {
            r.fmt.bold = value.unwrap_or(false);
            r.fmt.explicit.bold = value.is_some();
        })
    }

    /// 斜体。三択は [`bold`](Self::bold) と同じです。
    #[getter]
    fn italic(&self) -> PyResult<Option<bool>> {
        self.with(|r| r.fmt.explicit.italic.then_some(r.fmt.italic))
    }

    #[setter]
    fn set_italic(&self, value: Option<bool>) -> PyResult<()> {
        self.with_mut(|r| {
            r.fmt.italic = value.unwrap_or(false);
            r.fmt.explicit.italic = value.is_some();
        })
    }

    /// **蛍光ペン**(台帳 #9)。色の名前(`yellow` `green` …)か、無ければ `None`。
    ///
    /// docx の `w:highlight` は**決まった色の名前**しか受けません。
    /// 好きな色を塗りたいときは背景の塗り(`fill`)を使います。
    #[getter]
    fn highlight(&self) -> PyResult<Option<String>> {
        self.with(|r| r.fmt.highlight.clone())
    }

    #[setter]
    fn set_highlight(&self, value: Option<String>) -> PyResult<()> {
        self.with_mut(|r| r.fmt.highlight = value)
    }

    #[getter]
    fn underline(&self) -> PyResult<Option<bool>> {
        self.with(|r| r.fmt.explicit.underline.then_some(r.fmt.underline))
    }

    #[setter]
    fn set_underline(&self, value: Option<bool>) -> PyResult<()> {
        self.with_mut(|r| {
            r.fmt.underline = value.unwrap_or(false);
            r.fmt.explicit.underline = value.is_some();
        })
    }

    /// 取り消し線。三択は [`bold`](Self::bold) と同じです。
    #[getter]
    fn strike(&self) -> PyResult<Option<bool>> {
        self.with(|r| r.fmt.explicit.strike.then_some(r.fmt.strike))
    }

    #[setter]
    fn set_strike(&self, value: Option<bool>) -> PyResult<()> {
        self.with_mut(|r| {
            r.fmt.strike = value.unwrap_or(false);
            r.fmt.explicit.strike = value.is_some();
        })
    }

    /// 上付き(x²)。docx の `w:vertAlign w:val="superscript"`
    #[getter]
    fn superscript(&self) -> PyResult<bool> {
        self.with(|r| r.fmt.superscript)
    }

    #[setter]
    fn set_superscript(&self, value: bool) -> PyResult<()> {
        // 上と下は同時に付きません。片方を立てたらもう片方は寝かせます
        self.with_mut(|r| {
            r.fmt.superscript = value;
            if value {
                r.fmt.subscript = false;
            }
        })
    }

    /// 下付き(H₂O)
    #[getter]
    fn subscript(&self) -> PyResult<bool> {
        self.with(|r| r.fmt.subscript)
    }

    #[setter]
    fn set_subscript(&self, value: bool) -> PyResult<()> {
        self.with_mut(|r| {
            r.fmt.subscript = value;
            if value {
                r.fmt.superscript = false;
            }
        })
    }

    #[getter]
    fn color(&self) -> PyResult<Option<String>> {
        self.with(|r| r.fmt.color.clone())
    }

    #[setter]
    fn set_color(&self, value: Option<String>) -> PyResult<()> {
        let color = crate::rgb_of(value)?;
        self.with_mut(|r| r.fmt.color = color)
    }

    /// 文字スタイル。読みは styles の名前(無ければ styleId、指定なしは None)。
    /// 書きは **styles にある文字スタイルの名前**(None で外す)。
    #[getter]
    fn style(&self) -> PyResult<Option<String>> {
        let g = lock(&self.inner)?;
        let r = g
            .para(&self.loc)
            .and_then(|p| p.runs.get(self.idx))
            .ok_or_else(|| PyIndexError::new_err("この run はもう文書に無い"))?;
        Ok(r.fmt.style_id.as_ref().map(|id| {
            g.doc
                .styles
                .iter()
                .chain(g.doc.styles_new.iter())
                .find(|s| s.id == *id)
                .map(|s| if s.name.is_empty() { s.id.clone() } else { s.name.clone() })
                .unwrap_or_else(|| id.clone())
        }))
    }

    #[setter]
    fn set_style(&self, value: Option<&str>) -> PyResult<()> {
        let mut g = lock(&self.inner)?;
        let id = match value {
            None => None,
            Some(v) => {
                let found = g
                    .doc
                    .styles
                    .iter()
                    .chain(g.doc.styles_new.iter())
                    .find(|s| (s.name == v || s.id == v) && s.kind == "character")
                    .map(|s| s.id.clone());
                // **Word が使ったときに作る文字スタイル**なら、ここで作ります
                // (`Subtitle Char` など)。段落のスタイルと同じ作法です
                let found = found.or_else(|| {
                    typeset::latent_style(v).map(|(id, name)| {
                        g.doc.styles_new.push(typeset::StyleInfo {
                            id: id.to_string(),
                            name: name.to_string(),
                            kind: "character".into(),
                            ..Default::default()
                        });
                        id.to_string()
                    })
                });
                match found {
                    Some(id) => Some(id),
                    None => {
                        return Err(PyValueError::new_err(format!(
                            "文字スタイル「{v}」が styles に無い(add_style(名前, \"character\") で作ってから)"
                        )))
                    }
                }
            }
        };
        let p = g
            .para_mut(&self.loc)
            .ok_or_else(|| PyIndexError::new_err("この段落はもう文書に無い"))?;
        let r = p
            .runs
            .get_mut(self.idx)
            .ok_or_else(|| PyIndexError::new_err("この run はもう文書に無い"))?;
        r.fmt.style_id = id;
        Ok(())
    }

    /// リンク先(URL。無ければ None)。**囲み(w:hyperlink)が掛かりを決める**
    /// ので、書式と同じ持ち場に置いてある — run を切り貼りしても付いて回る。
    #[getter]
    fn hyperlink(&self) -> PyResult<Option<String>> {
        self.with(|r| r.fmt.link.clone())
    }

    #[setter]
    fn set_hyperlink(&self, value: Option<String>) -> PyResult<()> {
        self.with_mut(|r| r.fmt.link = value.filter(|v| !v.is_empty()))
    }

    /// 改行を足す(python-docx の add_break)。docx の w:br になる。
    fn add_break(&self) -> PyResult<()> {
        self.with_mut(|r| r.text.push('\n'))
    }

    /// タブを足す(python-docx の add_tab)。docx の w:tab になる。
    fn add_tab(&self) -> PyResult<()> {
        self.with_mut(|r| r.text.push('\t'))
    }

    /// 字を後ろに継ぎ足す(python-docx の add_text)。書式はこの run のまま。
    fn add_text(&self, text: &str) -> PyResult<()> {
        self.with_mut(|r| r.text.push_str(text))
    }

    /// 字を消す(書式は残る)。返りは自分(python-docx と同じ)。
    fn clear(slf: PyRef<'_, Self>) -> PyResult<PyRef<'_, Self>> {
        slf.with_mut(|r| r.text.clear())?;
        Ok(slf)
    }

    fn __repr__(&self) -> PyResult<String> {
        self.with(|r| {
            let mut m = Vec::new();
            if r.fmt.bold {
                m.push("太");
            }
            if r.fmt.italic {
                m.push("斜");
            }
            if r.fmt.underline {
                m.push("下線");
            }
            format!(
                "<officework.doc.Run {:?}{}{}>",
                r.text,
                match r.size_pt {
                    Some(pt) => format!(" {pt}pt"),
                    None => String::new(),
                },
                if m.is_empty() { String::new() } else { format!(" {}", m.join("・")) }
            )
        })
    }
}

// ───────────────────────────────────────── 表

/// 表。`t[行][列]` でセルに届く。
#[pyclass(name = "Table", module = "officework.doc")]
struct PyTable {
    inner: Arc<Mutex<Inner>>,
    block: usize,
}

#[pymethods]
impl PyTable {
    /// 行の数。
    fn __len__(&self) -> PyResult<usize> {
        let g = lock(&self.inner)?;
        Ok(g.table(self.block).map(|t| t.rows.len()).unwrap_or(0))
    }

    /// 行を番号で。`t[1]` / `t[-1]`。
    fn __getitem__(&self, i: isize) -> PyResult<PyRow> {
        let g = lock(&self.inner)?;
        let t = g
            .table(self.block)
            .ok_or_else(|| PyIndexError::new_err("この表はもう文書に無い"))?;
        let k = resolve(i, t.rows.len(), "行")?;
        Ok(PyRow { inner: Arc::clone(&self.inner), block: self.block, row: k })
    }

    /// 行の一覧。
    #[getter]
    fn rows(&self) -> PyResult<Vec<PyRow>> {
        let g = lock(&self.inner)?;
        let n = g.table(self.block).map(|t| t.rows.len()).unwrap_or(0);
        Ok((0..n)
            .map(|row| PyRow { inner: Arc::clone(&self.inner), block: self.block, row })
            .collect())
    }

    /// 行を1つ足す(末尾)。列の数はいちばん広い行に合わせ、
    /// 各セルは空の段落を1つ持つ。明細行の継ぎ足しはこれ。
    fn add_row(&self) -> PyResult<PyRow> {
        let mut g = lock(&self.inner)?;
        let t = match g.doc.blocks.get_mut(self.block) {
            Some(Block::Table(t)) => t,
            _ => return Err(PyIndexError::new_err("この表はもう文書に無い")),
        };
        let cols = t.rows.iter().map(|r| r.len()).max().unwrap_or(1);
        t.rows.push((0..cols).map(|_| empty_cell()).collect());
        let row = t.rows.len() - 1;
        Ok(PyRow { inner: Arc::clone(&self.inner), block: self.block, row })
    }

    /// 列を1つ足す(右端。全部の行に空のセルが付く)。
    /// `width_mm` は新しい列の幅 — 元の列に幅の指定が無い(等分)ときは
    /// 幅を渡すと、その幅で足します。
    #[pyo3(signature = (width_mm=None))]
    fn add_column(&self, width_mm: Option<f32>) -> PyResult<()> {
        let mut g = lock(&self.inner)?;
        let page = g.doc.page;
        let t = match g.doc.blocks.get_mut(self.block) {
            Some(Block::Table(t)) => t,
            _ => return Err(PyIndexError::new_err("この表はもう文書に無い")),
        };
        // **幅を持たない表に幅つきの列を足すときは、今ある列を等分で
        // 埋めてから足します。** 前は断っていましたが、本家(python-docx)は
        // 通る書き方で、断ると台本が止まります(2026-08-28)。等分の値は
        // 紙の幅から余白を引いた物を列の数で割った物 — 見た目は変わりません
        let wide = t.rows.iter().map(|r| r.len()).max().unwrap_or(0);
        if let Some(w) = width_mm {
            if t.col_mm.is_empty() && wide > 0 {
                let pg = page.unwrap_or_default();
                let usable = (pg.w_mm - pg.left_mm - pg.right_mm).max(10.0);
                t.col_mm = vec![usable / wide as f32; wide];
            }
            t.col_mm.push(w);
        } else if !t.col_mm.is_empty() {
            // 幅を持つ表に幅なしで足すときは、今の平均を入れます
            let mean_w = t.col_mm.iter().sum::<f32>() / t.col_mm.len() as f32;
            t.col_mm.push(mean_w);
        }
        for r in t.rows.iter_mut() {
            r.push(empty_cell());
        }
        Ok(())
    }

    /// (行数, いちばん長い行の列数)。DataFrame の shape と同じ向き。
    /// 列数を行ごとに見ないのは、結合のある帳票では行によって数が違うため。
    #[getter]
    fn shape(&self) -> PyResult<(usize, usize)> {
        let g = lock(&self.inner)?;
        Ok(match g.table(self.block) {
            Some(t) => (t.rows.len(), t.rows.iter().map(|r| r.len()).max().unwrap_or(0)),
            None => (0, 0),
        })
    }

    /// 中身を list[list[str]] で(行ごと)。そのまま polars に渡せる。
    fn values(&self) -> PyResult<Vec<Vec<String>>> {
        let g = lock(&self.inner)?;
        Ok(match g.table(self.block) {
            Some(t) => t
                .rows
                .iter()
                .map(|r| r.iter().map(|c| typeset::paras_text(&c.paragraphs)).collect())
                .collect(),
            None => Vec::new(),
        })
    }

    /// **列の幅(mm)。**(2026-08-27。台帳の追補)
    ///
    /// 空なら等分です。列の数より短ければ、足りない分は等分になります。
    ///
    ///     t.col_widths_mm = [30, 60, 20]
    #[getter]
    fn col_widths_mm(&self) -> PyResult<Vec<f32>> {
        let g = lock(&self.inner)?;
        Ok(g.table(self.block).map(|t| t.col_mm.clone()).unwrap_or_default())
    }

    #[setter]
    fn set_col_widths_mm(&self, value: Vec<f32>) -> PyResult<()> {
        if value.iter().any(|v| *v <= 0.0) {
            return Err(PyValueError::new_err("列の幅は 0 より大きい数です"));
        }
        let mut g = lock(&self.inner)?;
        match g.doc.blocks.get_mut(self.block) {
            Some(Block::Table(t)) => {
                t.col_mm = value;
                // **mm を入れたら比は捨てます。** 両方あると、どちらが正か
                // 分からなくなります(adoc は比、docx は mm で持ちます)
                t.col_ratio.clear();
                Ok(())
            }
            _ => Err(PyIndexError::new_err("この表はもう文書に無い")),
        }
    }

    /// **Only the name** of the table style (the styleId of docx's w:tblStyle).
    /// We do not keep the definition (styles.xml); we carry the name we read and
    /// return it. A name that needs a definition is expected to be defined in the
    /// styles.xml of the original template.
    #[getter]
    fn style(&self) -> PyResult<Option<String>> {
        let g = lock(&self.inner)?;
        Ok(g.table(self.block).and_then(|t| t.style.clone()))
    }

    #[setter]
    fn set_style(&self, value: Option<String>) -> PyResult<()> {
        let mut g = lock(&self.inner)?;
        match g.doc.blocks.get_mut(self.block) {
            Some(Block::Table(t)) => {
                t.style = value.filter(|v| !v.is_empty());
                Ok(())
            }
            _ => Err(PyIndexError::new_err("この表はもう文書に無い")),
        }
    }

    /// 表の置き方。"left" / "center" / "right"、指定なしは None。
    #[getter]
    fn alignment(&self) -> PyResult<Option<String>> {
        let g = lock(&self.inner)?;
        Ok(g.table(self.block).and_then(|t| t.align).map(|a| {
            match a {
                typeset::Align::Center => "center",
                typeset::Align::Right => "right",
                _ => "left",
            }
            .to_string()
        }))
    }

    #[setter]
    fn set_alignment(&self, value: Option<&str>) -> PyResult<()> {
        let a = match value {
            None => None,
            Some("left") => Some(typeset::Align::Left),
            Some("center") => Some(typeset::Align::Center),
            Some("right") => Some(typeset::Align::Right),
            Some(v) => {
                return Err(PyValueError::new_err(format!(
                    "表の置き方は left / center / right(か None): {v:?}"
                )))
            }
        };
        let mut g = lock(&self.inner)?;
        match g.doc.blocks.get_mut(self.block) {
            Some(Block::Table(t)) => {
                t.align = a;
                Ok(())
            }
            _ => Err(PyIndexError::new_err("この表はもう文書に無い")),
        }
    }

    /// 列幅を中身に合わせるか(docx の tblLayout。python-docx と同じ真偽)。
    /// False = 固定(w:tblLayout type="fixed")。
    #[getter]
    fn autofit(&self) -> PyResult<bool> {
        let g = lock(&self.inner)?;
        Ok(g.table(self.block).map(|t| !t.fixed_layout).unwrap_or(true))
    }

    #[setter]
    fn set_autofit(&self, value: bool) -> PyResult<()> {
        let mut g = lock(&self.inner)?;
        match g.doc.blocks.get_mut(self.block) {
            Some(Block::Table(t)) => {
                t.fixed_layout = !value;
                Ok(())
            }
            _ => Err(PyIndexError::new_err("この表はもう文書に無い")),
        }
    }

    fn __repr__(&self) -> PyResult<String> {
        let (r, c) = self.shape()?;
        Ok(format!("<officework.doc.Table {r}行 × {c}列>"))
    }
}

/// 表の1行。
#[pyclass(name = "Row", module = "officework.doc")]
struct PyRow {
    inner: Arc<Mutex<Inner>>,
    block: usize,
    row: usize,
}

impl PyRow {
    fn len_of(&self, g: &Inner) -> usize {
        g.table(self.block).and_then(|t| t.rows.get(self.row)).map(|r| r.len()).unwrap_or(0)
    }
}

#[pymethods]
impl PyRow {
    /// 列の数。
    fn __len__(&self) -> PyResult<usize> {
        let g = lock(&self.inner)?;
        Ok(self.len_of(&g))
    }

    /// セルを番号で。`t[1][2]` / `row[-1]`。
    fn __getitem__(&self, i: isize) -> PyResult<PyCell> {
        let g = lock(&self.inner)?;
        let k = resolve(i, self.len_of(&g), "列")?;
        Ok(PyCell {
            inner: Arc::clone(&self.inner),
            block: self.block,
            row: self.row,
            col: k,
        })
    }

    /// **行の高さ(mm)。** 0 は「中身なり」(指定なし)です。
    ///
    /// docx は「少なくともこの高さ」で書きます。字が入り切らない行は
    /// 指定より高くなります(Word と同じで、字を切りません)。
    #[getter]
    fn height(&self) -> PyResult<f32> {
        let g = lock(&self.inner)?;
        Ok(g.table(self.block)
            .and_then(|t| t.row_mm.get(self.row).copied())
            .unwrap_or(0.0))
    }

    #[setter]
    fn set_height(&self, value: f32) -> PyResult<()> {
        if !(0.0..=1000.0).contains(&value) {
            return Err(PyValueError::new_err(format!("行の高さは 0〜1000mm: {value}")));
        }
        let mut g = lock(&self.inner)?;
        let Some(Block::Table(t)) = g.doc.blocks.get_mut(self.block) else {
            return Err(PyIndexError::new_err("この表はもう文書に無い"));
        };
        // **行と同じ長さに伸ばしてから**入れます。足りないまま添字で
        // 触ると、後ろの行だけ高さを付けたときに前の行がずれます
        if t.row_mm.len() < t.rows.len() {
            t.row_mm.resize(t.rows.len(), 0.0);
        }
        match t.row_mm.get_mut(self.row) {
            Some(h) => *h = value,
            None => return Err(PyIndexError::new_err("その行は表の外です")),
        }
        Ok(())
    }

    /// セルの一覧。
    #[getter]
    fn cells(&self) -> PyResult<Vec<PyCell>> {
        let g = lock(&self.inner)?;
        Ok((0..self.len_of(&g))
            .map(|col| PyCell {
                inner: Arc::clone(&self.inner),
                block: self.block,
                row: self.row,
                col,
            })
            .collect())
    }

    fn __repr__(&self) -> PyResult<String> {
        Ok(format!("<officework.doc.Row {}列>", self.__len__()?))
    }
}

/// 表のセル。中には段落が並んでいる。
#[pyclass(name = "Cell", module = "officework.doc")]
struct PyCell {
    inner: Arc<Mutex<Inner>>,
    block: usize,
    row: usize,
    col: usize,
}

impl PyCell {
    fn paras<T>(&self, f: impl FnOnce(&Vec<Paragraph>) -> T) -> PyResult<T> {
        let g = lock(&self.inner)?;
        let c = g
            .table(self.block)
            .and_then(|t| t.rows.get(self.row))
            .and_then(|r| r.get(self.col))
            .ok_or_else(|| PyIndexError::new_err("このセルはもう文書に無い"))?;
        Ok(f(&c.paragraphs))
    }
}

#[pymethods]
impl PyCell {
    /// **このセルから相手のセルまでを1つに結合する。**
    ///
    /// python-docx と同じく、結合した左上のセルを返します。横の結合は
    /// docx の `w:gridSpan`、縦は `w:vMerge` です。呑まれたセルの字は
    /// 消えます(Excel の結合と同じ — 左上だけが残ります)。
    ///
    /// **同じ行か同じ列だけ**です。四角い塊の結合(2行2列など)は、
    /// 行ごとに横を結んでから縦に結びます。
    fn merge(&self, other: &PyCell) -> PyResult<PyCell> {
        if self.block != other.block {
            return Err(PyValueError::new_err("別の表のセルとは結合できません"));
        }
        let (r0, r1) = (self.row.min(other.row), self.row.max(other.row));
        let (c0, c1) = (self.col.min(other.col), self.col.max(other.col));
        if r0 != r1 && c0 != c1 {
            return Err(PyValueError::new_err(
                "結合できるのは同じ行か同じ列です。四角い塊は、行ごとに横を\
                 結んでから縦に結んでください",
            ));
        }
        let mut g = lock(&self.inner)?;
        let Some(Block::Table(t)) = g.doc.blocks.get_mut(self.block) else {
            return Err(PyIndexError::new_err("この表はもう文書に無い"));
        };
        if r1 >= t.rows.len() || t.rows[r0..=r1].iter().any(|r| c1 >= r.len()) {
            return Err(PyIndexError::new_err("そのセルは表の外です"));
        }
        if r0 == r1 {
            // 横に結ぶ。**呑まれたセルは格子から取り除きます** — 残すと
            // 読み手には「3つ分の1つ + 空2つ = 5列」に見えます
            // (2026-08-27、python-docx で開いて気づきました)
            let wide = (c1 - c0 + 1) as u8;
            t.rows[r0].drain((c0 + 1)..=c1);
            t.rows[r0][c0].col_span = wide;
        } else {
            // 縦に結ぶ。先頭が Start、続きが Continue
            t.rows[r0][c0].v_merge = typeset::VMerge::Start;
            for r in (r0 + 1)..=r1 {
                t.rows[r][c0] = typeset::Cellbox {
                    v_merge: typeset::VMerge::Continue,
                    ..Default::default()
                };
            }
        }
        Ok(PyCell {
            inner: Arc::clone(&self.inner),
            block: self.block,
            row: r0,
            col: c0,
        })
    }

    /// **セルの中の縦位置。** `"top"` / `"center"` / `"bottom"`。
    /// docx の既定は `"top"` です(表計算の既定の下揃えとは違います)。
    #[getter]
    fn vertical_alignment(&self) -> PyResult<&'static str> {
        let g = lock(&self.inner)?;
        let c = g
            .table(self.block)
            .and_then(|t| t.rows.get(self.row))
            .and_then(|r| r.get(self.col))
            .ok_or_else(|| PyIndexError::new_err("このセルはもう文書に無い"))?;
        Ok(match c.valign {
            book::VAlign::Middle => "center",
            book::VAlign::Bottom => "bottom",
            _ => "top",
        })
    }

    #[setter]
    fn set_vertical_alignment(&self, value: &str) -> PyResult<()> {
        let v = match value {
            "top" => book::VAlign::Top,
            "center" | "middle" => book::VAlign::Middle,
            "bottom" => book::VAlign::Bottom,
            _ => {
                return Err(PyValueError::new_err(format!(
                    "縦位置は top / center / bottom です: {value:?}"
                )))
            }
        };
        let mut g = lock(&self.inner)?;
        let Some(Block::Table(t)) = g.doc.blocks.get_mut(self.block) else {
            return Err(PyIndexError::new_err("この表はもう文書に無い"));
        };
        match t.rows.get_mut(self.row).and_then(|r| r.get_mut(self.col)) {
            Some(c) => c.valign = v,
            None => return Err(PyIndexError::new_err("そのセルは表の外です")),
        }
        Ok(())
    }

    /// **セルの幅(mm)。** docx は幅を**列**で持つので、これはこのセルが
    /// 居る列の幅です。同じ列の別の行に入れても同じ所を触ります
    /// (python-docx も同じ振る舞いです)。
    #[getter]
    fn width(&self) -> PyResult<f32> {
        let g = lock(&self.inner)?;
        Ok(g.table(self.block)
            .and_then(|t| t.col_mm.get(self.col).copied())
            .unwrap_or(0.0))
    }

    #[setter]
    fn set_width(&self, value: f32) -> PyResult<()> {
        if !(0.0..=1000.0).contains(&value) {
            return Err(PyValueError::new_err(format!("列の幅は 0〜1000mm: {value}")));
        }
        let mut g = lock(&self.inner)?;
        let Some(Block::Table(t)) = g.doc.blocks.get_mut(self.block) else {
            return Err(PyIndexError::new_err("この表はもう文書に無い"));
        };
        let wide = t.rows.iter().map(|r| r.len()).max().unwrap_or(0);
        if t.col_mm.len() < wide {
            t.col_mm.resize(wide, 0.0);
        }
        match t.col_mm.get_mut(self.col) {
            Some(w) => *w = value,
            None => return Err(PyIndexError::new_err("その列は表の外です")),
        }
        Ok(())
    }

    /// セルの字(段落を改行で繋いだもの)。
    #[getter]
    fn text(&self) -> PyResult<String> {
        self.paras(|ps| typeset::paras_text(ps))
    }

    /// セルの字を入れ替える。改行があれば段落が分かれる。
    /// 段落と同じ規則で、**同じ位置の段落の書式を継ぐ**
    /// (typeset の `set_paras_text` — writer のセル編集と同じ)。
    #[setter]
    fn set_text(&self, text: &str) -> PyResult<()> {
        let mut g = lock(&self.inner)?;
        let cell = match g.doc.blocks.get_mut(self.block) {
            Some(Block::Table(t)) => {
                t.rows.get_mut(self.row).and_then(|r| r.get_mut(self.col))
            }
            _ => None,
        }
        .ok_or_else(|| PyIndexError::new_err("このセルはもう文書に無い"))?;
        typeset::set_paras_text(&mut cell.paragraphs, text);
        Ok(())
    }

    /// セルの中の段落の一覧。
    #[getter]
    fn paragraphs(&self) -> PyResult<Vec<PyParagraph>> {
        let n = self.paras(|ps| ps.len())?;
        Ok((0..n)
            .map(|para| PyParagraph {
                inner: Arc::clone(&self.inner),
                loc: Loc::Cell {
                    block: self.block,
                    row: self.row,
                    col: self.col,
                    para,
                },
            })
            .collect())
    }

    fn __repr__(&self) -> PyResult<String> {
        Ok(format!("<officework.doc.Cell {:?}>", self.text()?))
    }
}

/// `officework._sheet` の副モジュールとして `doc` を建てる。
/// **1つの wheel に同居させる**ため(利用者に2つ入れさせない)。
/// Python から見える名前は `officework.doc`(officework/_doc.py が受ける)。
pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {
    let m = PyModule::new(parent.py(), "doc")?;
    m.add_class::<PyDoc>()?;
    m.add_class::<PyParagraph>()?;
    m.add_class::<PyComment>()?;
    m.add_class::<PyRun>()?;
    m.add_class::<PyTable>()?;
    m.add_class::<PyRow>()?;
    m.add_class::<PyCell>()?;
    m.add_class::<PyCoreProps>()?;
    m.add_class::<PySection>()?;
    m.add_function(wrap_pyfunction!(formats, &m)?)?;
    m.add_function(wrap_pyfunction!(shared_formats, &m)?)?;
    m.add_function(wrap_pyfunction!(copy_format, &m)?)?;
    m.add_function(wrap_pyfunction!(make_variant, &m)?)?;
    parent.add_submodule(&m)
}

/// The formats of a folder (`<folder>/書式/*.toml`): `[(name, [purposes of the variants that
/// exist])]`. The purposes are `web`, `印刷` and `docx`. `標準` comes first.
#[pyfunction]
fn formats(folder: &str) -> Vec<(String, Vec<String>)> {
    let dir = std::path::Path::new(folder);
    typeset::theme::folder_format_names(dir)
        .into_iter()
        .map(|n| {
            let v = typeset::theme::format_variants(dir, &n);
            (n, v)
        })
        .collect()
}

/// The names of the formats shared on this machine (`~/.config/aiseed-office/書式/`)
#[pyfunction]
fn shared_formats() -> Vec<String> {
    typeset::theme::shared_format_names()
}

/// Copies the format `src` of the folder (or a shared one) to `<folder>/書式/<dst>.toml`
/// with its variants, written as files that say the whole look. A name that exists is refused
/// (`ValueError`). Returns the files written.
#[pyfunction]
fn copy_format(folder: &str, src: &str, dst: &str) -> PyResult<Vec<String>> {
    typeset::theme::copy_format(std::path::Path::new(folder), src, dst)
        .map(|v| v.into_iter().map(|p| p.to_string_lossy().to_string()).collect())
        .map_err(PyValueError::new_err)
}

/// Makes the variant of a format for `purpose` (`web` or `印刷`): a copy of the format that
/// says the whole look, and for `web` with the width following the window. An existing variant
/// is refused (`ValueError`). Returns the file written.
#[pyfunction]
fn make_variant(folder: &str, name: &str, purpose: &str) -> PyResult<String> {
    typeset::theme::make_variant(std::path::Path::new(folder), name, purpose)
        .map(|p| p.to_string_lossy().to_string())
        .map_err(PyValueError::new_err)
}

/// 画像を読み、置く大きさ(mm)を決める。**段落と run の両方が使います** —
/// 2つに書くと、片方だけ縦横比の扱いが違う、が起きます。
fn read_picture(
    image: &Bound<'_, PyAny>,
    width_mm: Option<f32>,
    height_mm: Option<f32>,
) -> PyResult<(Vec<u8>, f32, f32)> {
    let data: Vec<u8> = if let Ok(b) = image.extract::<Vec<u8>>() {
        b
    } else if let Ok(p) = image.extract::<String>() {
        std::fs::read(&p).map_err(|e| PyIOError::new_err(format!("{p}: 読めない: {e}")))?
    } else {
        return Err(PyTypeError::new_err(
            "画像は 径路の文字列 か bytes(PNG / JPEG)で渡してください",
        ));
    };
    let (wpx, hpx) = ops::image_px(&data).ok_or_else(|| {
        PyValueError::new_err("PNG / JPEG として読めない(大きさが測れない)")
    })?;
    // 実寸(96dpi)を既定に、渡された辺へ縦横比を保って合わせる
    let (w0, h0) = (wpx as f32 * 25.4 / 96.0, hpx as f32 * 25.4 / 96.0);
    let (w_mm, h_mm) = match (width_mm, height_mm) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, w * h0 / w0),
        (None, Some(h)) => (h * w0 / h0, h),
        (None, None) => (w0, h0),
    };
    Ok((data, w_mm, h_mm))
}

/// 揃えの言い換え。**1箇所で決めます** — 段落とスタイルで綴りがずれると、
/// 同じ物が別の名前で返ります
fn align_word(a: typeset::Align) -> &'static str {
    match a {
        typeset::Align::Left => "left",
        typeset::Align::Center => "center",
        typeset::Align::Right => "right",
        typeset::Align::Justify => "justify",
        typeset::Align::Distribute => "distribute",
    }
}

fn align_of(v: &str) -> Option<typeset::Align> {
    Some(match v {
        "left" => typeset::Align::Left,
        "center" => typeset::Align::Center,
        "right" => typeset::Align::Right,
        "justify" | "both" => typeset::Align::Justify,
        "distribute" => typeset::Align::Distribute,
        _ => return None,
    })
}




/// Whether the path ends in `.odt` or `.ott`, its template type (case does not matter)
fn is_odt(path: &str) -> bool {
    std::path::Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("odt") || e.eq_ignore_ascii_case("ott"))
}

/// Whether the path ends in `.md` (case does not matter)
fn is_md(path: &str) -> bool {
    std::path::Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("md"))
}

/// Whether the path ends in `.adoc` (case does not matter)
fn is_adoc(path: &str) -> bool {
    std::path::Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case("adoc"))
}

// 試験は末尾に置きます(clippy の items_after_test_module)
#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, bold: bool) -> Run {
        Run {
            text: text.to_string(),
            size_pt: Some(10.5),
            font: None,
            fmt: CharFormat { bold, ..Default::default() },
        }
    }

    #[test]
    fn paragraph_text_is_the_runs_joined() {
        let p = Paragraph { runs: vec![run("請求先: ", false), run("株式会社甲", true)], ..Default::default() };
        assert_eq!(para_text(&p), "請求先: 株式会社甲");
    }

    #[test]
    fn assigning_text_inherits_the_first_runs_format() {
        let mut p = Paragraph {
            runs: vec![run("見出し", true), run("つづき", false)],
            align: typeset::Align::Center,
            ..Default::default()
        };
        set_para_text(&mut p, "差し替え");
        assert_eq!(p.runs.len(), 1, "run は1本にまとまる");
        assert_eq!(p.runs[0].text, "差し替え");
        assert!(p.runs[0].fmt.bold, "先頭 run の太字を継ぐ");
        assert_eq!(p.align, typeset::Align::Center, "段落の性質は据え置き");
    }

    #[test]
    fn assigning_to_an_empty_paragraph_leaves_the_size_unset() {
        // 以前はここで 10.5 が入っていた — それが往復の焼き付きの入り口。
        // 無指定(None)は文書の既定に従う、が正しい形
        let mut p = Paragraph::default();
        set_para_text(&mut p, "あ");
        assert_eq!(p.runs[0].size_pt, None);
    }

    #[test]
    fn replace_keeps_run_boundaries() {
        let mut runs = vec![run("請求先: ", false), run("旧社名", true), run(" 御中", false)];
        assert_eq!(replace_in_runs(&mut runs, "旧社名", "新社名"), 1);
        assert_eq!(runs.len(), 3, "run の数は変わらない");
        assert_eq!(runs[1].text, "新社名");
        assert!(runs[1].fmt.bold, "見つかった run の書式のまま");
        assert!(!runs[0].fmt.bold, "隣の run は動かない");
    }

    #[test]
    fn replace_matches_across_runs() {
        // 「旧社名」が 旧/社名 に割れている(Word が普通に作る形)
        let mut runs = vec![run("あ旧", false), run("社名い", true)];
        assert_eq!(replace_in_runs(&mut runs, "旧社名", "新社名"), 1);
        assert_eq!(runs[0].text, "あ新社名", "始まりを含む run が新しい字を持つ");
        assert_eq!(runs[1].text, "い", "続きの run からは掛かった分だけ落ちる");
    }

    #[test]
    fn replace_counts_every_occurrence() {
        let mut runs = vec![run("甲と甲と甲", false)];
        assert_eq!(replace_in_runs(&mut runs, "甲", "乙"), 3);
        assert_eq!(runs[0].text, "乙と乙と乙");
    }

    #[test]
    fn replace_does_nothing_when_not_found() {
        let mut runs = vec![run("あいう", false)];
        assert_eq!(replace_in_runs(&mut runs, "えお", "x"), 0);
        assert_eq!(runs[0].text, "あいう");
        // 空の needle で無限に回らないこと
        assert_eq!(replace_in_runs(&mut runs, "", "x"), 0);
    }

    #[test]
    fn replace_survives_empty_runs() {
        let mut runs = vec![run("", false), run("旧社名", false), run("", false)];
        assert_eq!(replace_in_runs(&mut runs, "旧社名", "新"), 1);
        assert_eq!(runs.iter().map(|r| r.text.as_str()).collect::<String>(), "新");
    }

    #[test]
    fn the_page_number_field_reads_as_text() {
        // 私用領域の字をそのまま Python へ出さない
        let s = format!("- {} / {} -", typeset::PAGE_MARK, typeset::PAGES_MARK);
        assert_eq!(marks_to_text(&s), "- # / ## -");
        assert_eq!(marks_to_text("印の無い字"), "印の無い字");
    }

    #[test]
    fn negative_indexes_work() {
        assert_eq!(resolve(-1, 3, "行").unwrap(), 2);
        assert_eq!(resolve(0, 3, "行").unwrap(), 0);
        assert!(resolve(3, 3, "行").is_err());
        assert!(resolve(-4, 3, "行").is_err());
    }

    #[test]
    fn form_fields_are_found_by_name() {
        let sdt = |tag: &str| {
            Some(Box::new(typeset::Sdt { tag: tag.into(), ..Default::default() }))
        };
        let run = |text: &str, s: Option<Box<typeset::Sdt>>| typeset::Run {
            text: text.into(),
            size_pt: Some(10.5),
            font: None,
            fmt: typeset::CharFormat { sdt: s, ..Default::default() },
        };
        let runs = vec![
            run("前置き ", None),
            run("ここに", sdt("宛先")), // 同じ欄が2つの run に割れている形
            run("社名", sdt("宛先")),
            run(" と ", None),
            run("0", sdt("金額")),
            run("印", sdt("")), // 名前なしの欄は「名前で引く」対象にならない
        ];
        let g = sdt_groups(&runs);
        assert_eq!(
            g,
            vec![("宛先".to_string(), 1, 3), ("金額".to_string(), 4, 5)],
            "欄のまとまりが違う: {g:?}"
        );
    }
}

/// How many times the kind of an adoc ledger entry came: "kind × 3(3 行目ほか)"
/// gives 3, an entry without " × " gives 1
fn ledger_count(entry: &str) -> usize {
    entry
        .split_once(" × ")
        .and_then(|(_, rest)| rest.split(|c: char| !c.is_ascii_digit()).next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(1)
}

#[cfg(test)]
mod ledger_tests {
    #[test]
    fn a_kind_seen_three_times_counts_three() {
        assert_eq!(super::ledger_count("字下げの段落(literal) × 3(3 行目ほか)"), 3);
        assert_eq!(super::ledger_count("字下げの段落(literal)(4 行目)"), 1);
    }
}
