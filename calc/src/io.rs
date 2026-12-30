//! main.rs からの純移動(2026-08-06 の分割)。挙動は変えない。

use crate::*;

// 排他ロック・署名の鍵・16進は ops(calc と writer で1本。2026-08-12 段A)。
// 訳の要る文言だけ、ここで包む
// 16進と .sig の道の組み立ては、署名の中身ごと ops へ移りました
// (2026-08-21)。ここから使う物だけ残します
pub(crate) use ops::{lock_identity, lock_path_for};

/// 先客のロックを読む(あれば名乗りを返す)。自分自身のロックは先客と見ない。
pub(crate) fn foreign_lock(p: &std::path::Path) -> Option<String> {
    ops::foreign_lock(p, ui::t!("someone"))
}

/// 鍵が用意できなかった理由を、その言語の文で言う(本体は ops)。
///
/// **鍵を読む所そのものは ops の1本**です(2026-08-21 に署名の中身も
/// そちらへ移しました)。ここに残るのは訳の要る文言だけで、置き場を
/// アプリ側にするのは、訳の走査が `calc/src` `writer/src` `ui/src` しか
/// 見ないからです。
/// **How to read an xlsx**, from settings.toml (decided 2026-09-23/24).
///
/// - `xlsx_platform`: `windows` (default) or `mac`, the Excel that made the
///   file. It decides how column widths turn into lengths.
/// - `xlsx_dates`: `file` (default), `1900` or `1904`. Anything but `file`
///   takes over the file's `workbookPr@date1904`.
/// - `time_zone`: an IANA name. Empty or unknown = this computer's zone.
pub(crate) fn xlsx_read_options() -> sheet::xlsx::ReadOptions {
    let get = |k: &str| ui::settings::get(k).map(|v| v.trim().to_ascii_lowercase());
    sheet::xlsx::ReadOptions {
        platform: match get("xlsx_platform").as_deref() {
            Some("mac") => book::Platform::Mac,
            _ => book::Platform::Windows,
        },
        date1904: match get("xlsx_dates").as_deref() {
            Some("1900") => Some(false),
            Some("1904") => Some(true),
            _ => None,
        },
        time_zone: ui::settings::get("time_zone")
            .map(|v| v.trim().to_string())
            .filter(|v| book::tz::is_zone(v)),
    }
}

pub(crate) fn key_err_msg(e: ops::KeyErr) -> String {
    match e {
        ops::KeyErr::Corrupt => ui::t!("key_file_damaged_config").to_string(),
        ops::KeyErr::NoRandom(e) => ui::tf!("cant_get_random_numbers", e).to_string(),
        ops::KeyErr::CantStore(e) => ui::tf!("cant_store_key", e).to_string(),
    }
}

impl Calc {
    /// Replace the workbook's path. **Move `book.path` along with it** —
    /// `CELL("filename")` needs it to return `path[filename]sheetname`.
    /// If the two are kept apart, one goes stale and the formula answers with the old
    /// file name.
    pub(crate) fn set_path(&mut self, p: Option<PathBuf>) {
        self.book.path =
            p.as_ref().map(|x| x.display().to_string()).unwrap_or_default();
        self.path = p;
        self.save_hint = None;
        self.shown_src = None;
    }

    /// Whether the workbook has no file yet and came from the Excel workbook tile of the home
    /// page: Save proposes `.xlsx`
    pub(crate) fn is_new_xlsx(&self) -> bool {
        self.path.is_none() && self.want_xlsx
    }

    /// Makes this workbook one whose first Save proposes `.xlsx` (the Excel workbook tile of the
    /// home page). The workbook itself is the same
    pub fn make_xlsx(&mut self) {
        self.want_xlsx = true;
    }

    /// The name Save and Save As propose for a workbook read from an .xls: the same name
    /// with `.xlsx`, in the folder of the .xls
    pub(crate) fn save_proposal(&self) -> Option<(PathBuf, String)> {
        if let Some(d) = self.damaged_now() {
            return Some((d.source.parent()?.to_path_buf(), ui::damaged::recovered_name(&d.source, "xlsx")));
        }
        let src = self.save_hint.as_ref().filter(|_| self.path.is_none())?;
        let stem = src.file_stem()?.to_string_lossy().to_string();
        Some((src.parent()?.to_path_buf(), format!("{stem}.xlsx")))
    }

    /// What was said on reading of the file on screen, when parts of it are faulty
    pub(crate) fn damaged_now(&self) -> Option<&ops::Damaged> {
        ops::damaged_at(&self.damaged, self.path.as_deref().or(self.shown_src.as_deref())).filter(|d| !d.parts.is_empty())
    }

    /// The parts of the workbook on screen that could not be read in full
    pub(crate) fn damaged_parts(&self) -> Vec<String> {
        self.damaged_now().map(|d| d.parts.clone()).unwrap_or_default()
    }

    /// Tells in a window which parts of the file are faulty and that it is not written over
    pub(crate) fn say_damaged(&mut self, parts: &[String]) {
        self.warn(ui::damaged::open_message(parts));
        let lines = ui::damaged::part_lines(parts);
        let mut notes: Vec<SharedString> = lines.into_iter().map(SharedString::from).collect();
        notes.append(&mut self.notes);
        self.notes = notes;
    }

    /// 自分のロックを外す(閉じる・別のファイルへ移るとき)。
    pub(crate) fn release_lock(&mut self) {
        if let Some(lp) = self.my_lock.take() {
            let _ = std::fs::remove_file(lp);
        }
    }

    /// このファイルのロックを見て、先客が居れば警告、居なければ自分が取る。
    pub(crate) fn acquire_lock(&mut self, p: &std::path::Path) {
        self.release_lock();
        match foreign_lock(p) {
            Some(who) => {
                self.locked_by = Some(who);
                // ロックは取らない(先客の邪魔をしない)
            }
            None => {
                self.locked_by = None;
                let lp = lock_path_for(p);
                // LibreOffice と同じ気持ちの中身(名乗りだけ。厳密な書式は要らない)
                if std::fs::write(&lp, format!("{},;", lock_identity())).is_ok() {
                    self.my_lock = Some(lp);
                }
            }
        }
    }

    pub(crate) fn open(&mut self, p: PathBuf) {
        self.template_src = None;
        let template = ui::template::is_template(&p);
        self.open_file(p.clone());
        // A template opens as a new untitled workbook with its content: saving asks for a
        // name and never writes over the template
        if template && self.path.as_deref() == Some(p.as_path()) {
            self.release_lock();
            self.locked_by = None;
            self.set_path(None);
            self.shown_src = Some(p.clone());
            self.dirty = false;
            if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("xltx")) {
                self.template_src = Some(p);
            }
        }
    }

    fn open_file(&mut self, p: PathBuf) {
        let bytes = match std::fs::read(&p) {
            Ok(b) => b,
            Err(e) => {
                self.status = ui::tf!("cant_open", e).into();
                return;
            }
        };
        self.reading = Some(ops::Seen::of(&p, bytes.clone()));
        // **開いたファイルまでの道を木の中で開く**(IDE の auto-reveal)。
        // 根がまだ無ければ先に立てる — 後のパネルの同期が展開を捨てない
        // よう、パネルと同じ答え(選んだフォルダ、無ければ親)で立てる
        if self.fl_tree.root().as_os_str().is_empty() {
            if let Some(dir) = self
                .chosen_folder
                .clone()
                .or_else(|| p.parent().map(|x| x.to_path_buf()))
            {
                self.fl_tree.set_root(dir);
            }
        }
        self.fl_tree.reveal(&p);
        // **`.adoc` は字のファイル**なので、zip の道は通らない
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("adoc")) {
            self.open_adoc(p, bytes);
            return;
        }
        // `.csv` も字のファイル。データタブ「CSV の形」の文字コードと区切りで読む
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv")) {
            self.open_csv(p, bytes);
            return;
        }
        // `.ods` is a zip, but not an xlsx: it has its own reader and no repair path
        // (`.ots`, its template type, is read the same way)
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ods") || e.eq_ignore_ascii_case("ots")) {
            self.open_ods(p, bytes);
            return;
        }
        // An .xls (Excel 97-2003) has its own reader and is never written back
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("xls")) {
            self.open_xls(p, bytes);
            return;
        }
        if ooxml::crypt::is_encrypted(&bytes) {
            // パネルでパスワードを聞き、Enter が続きをやる
            self.pw_pending = Some(p);
            self.pw_show = false;
            self.prompt = Some(("pw-open", Editor::new("")));
            self.status =
                ui::t!("workbook_encrypted_type_password").into();
            return;
        }
        self.open_plain(p, bytes);
    }

    /// 平文(zip)の xlsx を読み込む。open とパスワードのパネルの共通の続き。
    pub(crate) fn open_plain(&mut self, p: PathBuf, bytes: Vec<u8>) {
        // 前のブックのパスワードを引きずらない(暗号化して開いた時だけ
        // パネルの続きが後から入れ直す)
        self.encrypt_pw = None;
        self.recovered_from = None;
        // 読めなかったときに拾い直すので、中身は控えておきます
        let bytes2 = bytes.clone();
        // A workbook with faulty parts opens with what can be read, and says so
        match sheet::xlsx::read_damaged_with(std::io::Cursor::new(bytes), &xlsx_read_options()) {
            Ok((mut book, rep)) => {
                crate::recalc_opened(&mut book);
                let notes = rep.unsupported.iter().map(|(n, c)| open_note(n, *c, true)).collect();
                let status = ui::tf!(
                    "sheets_cells",
                    rep.sheets,
                    rep.cells,
                    p.file_name().unwrap_or_default().to_string_lossy()
                );
                ops::note_read(&mut self.damaged, &p, rep.broken.clone(), rep.repaired);
                if rep.broken.is_empty() {
                    self.adopt_book(p, book, notes, status);
                } else {
                    let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                    self.adopt_book(p, book, notes, ui::tf!("damaged_status", name).to_string().into());
                    // Only read: other people's work on the file need not wait
                    self.release_lock();
                    self.say_damaged(&rep.broken);
                }
            }
            // **読めなかった。**「開けません」で終わらせず、拾う道と
            // 控えを並べます(2026-08-09 発注者確定「拾う。ただし必ず言い、
            // 上書きは禁じる」)
            Err(e) => self.offer_repair(p, bytes2, &e),
        }
    }

    /// **壊れたブックの逃げ道を並べる**(開いて修復。2026-08-22)。
    ///
    /// 控えがあれば**先にそちらを勧めます** — 9世代の控えは、拾い集めた
    /// 穴あきより確実です。拾うのはその後の手段です。
    pub(crate) fn offer_repair(&mut self, p: PathBuf, bytes: Vec<u8>, why: &str) {
        let record = ops::history::list(Some(&p));
        let mut items: Vec<(String, String)> = record
            .iter()
            .map(|(name, _)| (name.clone(), ui::tf!("open_kept_copy", name.clone()).to_string()))
            .collect();
        items.extend(crate::util::menu(&[ui::item!("salvage_what_can_read")]));
        self.repair_pend = Some((p, bytes));
        self.pick_note = Some(if record.is_empty() {
            ui::t!("there_no_kept_copies").into()
        } else {
            ui::t!("kept_copy_safer_salvaging").into()
        });
        self.pick_kind = "repair";
        self.pick = Some((items, (60.0, 120.0)));
        self.status = ui::tf!("file_cannot_read", why).into();
    }

    /// **`.adoc` のブックを読み込む**(2026-08-19)。
    ///
    /// 値は持たないので、読んだ所で計算し直します(式が正本)。
    /// 読めなかった物は帳簿に出します。
    pub(crate) fn open_adoc(&mut self, p: PathBuf, bytes: Vec<u8>) {
        self.encrypt_pw = None;
        self.recovered_from = None;
        let src = match String::from_utf8(bytes) {
            Ok(s) => s,
            Err(_) => {
                self.status = ui::t!("cannot_open_text_not").into();
                return;
            }
        };
        match typeset::book_adoc::parse(&src) {
            Ok((mut book, report)) => {
                let mut notes: Vec<SharedString> =
                    report.iter().map(|r| SharedString::from(r.clone())).collect();
                // The Parquet files of the large tables, read from the folder of the file
                // before the book is calculated again; what could not be read goes to the notes
                let dir = match p.parent() {
                    Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
                    _ => PathBuf::from("."),
                };
                notes.extend(Self::load_data_files(&mut book, &dir).into_iter().map(SharedString::from));
                notes.extend(typeset::book_meta::load_images(&mut book, &dir).into_iter().map(SharedString::from));
                // **見た目はテンプレートが決めます**(E群。DESIGN 4段目)。
                // `.adoc` のブックは意味だけを持ちます — 列の幅・行の高さ・
                // 用紙の設定はここで当てます。
                //
                // The look file is the format the text names (`:書式: 名前`), else
                // the folder's `書式/標準.tmpl.adoc`, else (old form) the only
                // `.tmpl.adoc` of the folder. With several, `find_for` returns
                // None: choosing is for the person (never silently the first).
                //
                // **当てたことは言います。** 開いただけで列の幅が変わるので、
                // 黙っていると「なぜこの幅なのか」が分かりません
                if let Some(tp) = typeset::book_adoc::look_file(&src, &p) {
                    match std::fs::read_to_string(&tp)
                        .map_err(|e| e.to_string())
                        .and_then(|t| typeset::booktmpl::parse(&t))
                    {
                        Ok(theme) => {
                            typeset::booktmpl::apply(&theme, &mut book);
                            notes.push(SharedString::from(ui::tf!(
                                "applied_layout_template",
                                tp.file_name().unwrap_or_default().to_string_lossy()
                            )));
                        }
                        // **読めなくてもブックは開きます。** 見た目が当たらない
                        // だけで、中身は読めています
                        Err(e) => notes.push(SharedString::from(ui::tf!(
                            "cannot_read_layout_template",
                            tp.file_name().unwrap_or_default().to_string_lossy(),
                            e
                        ))),
                    }
                }
                typeset::col_fit::widen_all(&mut book);
                let status = ui::tf!(
                    "sheets_2",
                    book.sheets.len(),
                    p.file_name().unwrap_or_default().to_string_lossy()
                );
                self.adopt_book(p, book, notes, status);
            }
            Err(e) => self.status = ui::tf!("cant_open", e).into(),
        }
    }

    /// Open an `.ods` workbook (ODF first: DESIGN "決め: ODF を先にする").
    ///
    /// **A workbook read completely keeps its path**, so Ctrl+S writes the
    /// ods back with `sheet::ods::write`. When the reader reported parts it
    /// does not understand (comments, pictures, conditional formats…), saving
    /// would drop them from the original, so that workbook gets no path:
    /// Ctrl+S asks for a name, as for a workbook opened from csv, and the
    /// original `.ods` is never overwritten.
    ///
    /// A file that cannot be read is only reported in the status bar: the repair
    /// path ([`Self::offer_repair`]) salvages broken xlsx zips and does not apply.
    pub(crate) fn open_ods(&mut self, p: PathBuf, bytes: Vec<u8>) {
        self.encrypt_pw = None;
        self.recovered_from = None;
        match sheet::ods::read(std::io::Cursor::new(bytes)) {
            Ok((mut book, rep)) => {
                crate::recalc_opened(&mut book);
                let complete = rep.unsupported.is_empty();
                let notes = rep.unsupported.iter().map(|(n, c)| open_note(n, *c, false)).collect();
                let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                let status = if complete {
                    ui::tf!("sheets_cells", rep.sheets, rep.cells, name)
                } else {
                    ui::tf!("ods_opened_save_as", name, rep.sheets, rep.cells)
                };
                self.adopt_book(p, book, notes, status.to_string());
                if !complete {
                    // No path (see above). Like csv, the lock is not kept either
                    self.release_lock();
                    self.locked_by = None;
                    self.set_path(None);
                    self.dirty = false;
                }
            }
            Err(e) => self.status = ui::tf!("cant_open", e).into(),
        }
    }

    /// Open an `.xls` workbook (Excel 97-2003) with `sheet::xls`.
    ///
    /// **The workbook gets no path**, as one opened from csv: the .xls is never written, so
    /// Save asks for a name (proposing the same name with `.xlsx`) and Save As does the same.
    /// What the reader did not read (charts, pictures, VBA…) is listed in the notes, as for
    /// an xlsx. A file that cannot be read is only reported in the status bar; the repair
    /// path salvages broken xlsx zips and does not apply.
    pub(crate) fn open_xls(&mut self, p: PathBuf, bytes: Vec<u8>) {
        self.encrypt_pw = None;
        self.recovered_from = None;
        match sheet::xls::read(std::io::Cursor::new(bytes)) {
            Ok((mut book, rep)) => {
                crate::recalc_opened(&mut book);
                let notes = rep.unsupported.iter().map(|(n, c)| open_note(n, *c, false)).collect();
                let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                let status = ui::tf!("xls_opened_save_as", name, rep.sheets, rep.cells);
                self.adopt_book(p.clone(), book, notes, status.to_string());
                self.release_lock();
                self.locked_by = None;
                self.set_path(None);
                self.shown_src = Some(p.clone());
                self.save_hint = Some(p);
                self.dirty = false;
            }
            Err(e) => self.status = ui::tf!("cant_open", e).into(),
        }
    }

    /// CSV を開く(手引き `docs/ja/commands/データ/CSV の形.adoc`)。
    ///
    /// 文字コードと区切りは「CSV の形」で選んである組を使います。書き出しと
    /// 同じ6組で、自動判定はしません — 化けたら形を替えて開き直します。
    /// 中身は値だけの新しいブック(シート名はファイル名)になります。
    /// **道は持たせません。** CSV には式も書式も入らないので、Ctrl+S で
    /// CSV に上書きせず、「名前を付けて保存」で xlsx か adoc にします
    pub(crate) fn open_csv(&mut self, p: PathBuf, bytes: Vec<u8>) {
        self.encrypt_pw = None;
        self.recovered_from = None;
        let (enc, delim) = Self::csv_kinds()
            .iter()
            .find(|(k, _, _)| *k == self.csv_kind)
            .map(|(_, _, (e, d))| (*e, *d))
            .unwrap_or(("utf8bom", ','));
        let kind_label = self.csv_kind_label();
        let Some(text) = decode_csv(&bytes, enc) else {
            self.status = ui::tf!("csv_cannot_read_as", kind_label).into();
            return;
        };
        let rows = parse_csv(&text, delim);
        let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let name = if stem.is_empty() { "Sheet1".to_string() } else { stem };
        let mut sh = book::Sheet::new(&name);
        for (r, row) in rows.iter().enumerate() {
            for (c, v) in row.iter().enumerate() {
                if !v.is_empty() {
                    sh.set(Pos::new(r as u32, c as u32), book::Cell::input(v));
                }
            }
        }
        let mut book = book::Book { sheets: vec![sh], ..Default::default() };
        // 「=SUM(B2:B5)」のような字は数式として入るので、一度計算する
        crate::recalc_all(&mut book);
        let status = ui::tf!(
            "opened_csv_rows_save_as",
            p.file_name().unwrap_or_default().to_string_lossy(),
            kind_label,
            rows.len()
        );
        self.adopt_book(p, book, Vec::new(), status.to_string());
        // 道は持たない(上の説明)。開いた印は付ける
        self.release_lock();
        self.locked_by = None;
        self.set_path(None);
        self.dirty = false;
    }

    /// **見た目をテンプレートへ出す**(E群。2026-08-20)。
    ///
    /// 出したときだけ、その旨の1行を返します。
    ///
    /// *すでにテンプレートが1枚あるときは何もしません。* 配られた物は
    /// 書き替えない決めです(2026-08-18 発注者)。その代わり、見た目が
    /// そちらの持ち物であることを言います。
    ///
    /// *見た目が何も無いときも作りません。* 空のテンプレートを置いても
    /// フォルダが散らかるだけです。
    fn look_into_template(&self, book: &std::path::Path) -> Option<String> {
        let theme = typeset::booktmpl::from_book(&self.book);
        if theme.is_empty() {
            return None;
        }
        let src = std::fs::read_to_string(book).unwrap_or_default();
        if let Some(tp) = typeset::book_adoc::look_file(&src, book).filter(|t| t.is_file()) {
            return Some(
                ui::tf!(
                    "column_widths_page_setup",
                    tp.file_name().unwrap_or_default().to_string_lossy()
                )
                .to_string(),
            );
        }
        // A text that names a format gets that format's file; else the standard of the folder
        let dir = book.parent().unwrap_or(std::path::Path::new("."));
        let tp = match typeset::book_adoc::format_of(&src) {
            Some(n) => dir.join(typeset::theme::FORMAT_DIR).join(format!("{n}.tmpl.adoc")),
            None => typeset::booktmpl::default_path(book),
        };
        if let Some(d) = tp.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let src = typeset::booktmpl::write(&theme);
        match typeset::atomic::save(&tp, |mut f| {
            use std::io::Write as _;
            f.write_all(src.as_bytes()).map_err(|e| e.to_string())
        }) {
            Ok(_) => Some(
                ui::tf!(
                    "wrote_column_widths_page",
                    tp.file_name().unwrap_or_default().to_string_lossy()
                )
                .to_string(),
            ),
            Err(e) => Some(ui::tf!("cannot_write_layout_template", e).to_string()),
        }
    }

    /// Put a workbook that has finished loading on screen. **The shared tail of xlsx
    /// and adoc** — it is one routine so that fixing only one of them cannot make the
    /// two disagree. **Takes in a salvaged workbook** (opened and repaired).
    ///
    /// Only two things differ from an ordinary open. It raises the flag that refuses
    /// to overwrite, and it **keeps showing "salvaged" in the band at the bottom of
    /// the window**. The status bar is replaced by the next operation, so the status
    /// bar alone is not enough.
    pub(crate) fn adopt_salvaged(
        &mut self,
        p: PathBuf,
        book: book::Book,
        notes: Vec<SharedString>,
        status: String,
        parts: Vec<String>,
    ) {
        // The original is a broken zip: nothing of it can be carried into a saved file
        ops::note_read(&mut self.damaged, &p, parts, None);
        self.adopt_book(p, book, notes, status);
        // 拾った物は元のファイルの写しではありません。**錠は取りません** —
        // 読むだけなので、他の人の作業を止める理由がありません
        self.release_lock();
    }

    fn adopt_book(&mut self, p: PathBuf, book: book::Book, notes: Vec<SharedString>, status: String) {
        {
            {
                self.seen = self.reading.take().filter(|s| s.is_for(&p));
                self.repair_pend = None;
                self.long_warned.clear();
                self.long_check = false;
                self.notes = notes;
                self.status = status.into();
                self.book = book;
                // Pivot tables kept in our own part by an earlier version become pivot tables
                // of the file at the next save, when their cells are still what they give
                pivot::attach_snapshots(&mut self.book, crate::py::pivot_spec);
                // **最終版の札は開いたときに言わないと意味がありません。**
                // 鍵ではないので、伝わらなければ何もしていないのと同じです
                if self.final_mark() {
                    self.status = ui::t!(
                        "workbook_marked_final_not"
                    )
                    .into();
                }
                // 計算方法はファイルの指定に従う(開いたときは上の一度きりの
                // 計算で値を見せ、以後の編集では勝手に回さない)
                self.auto_calc = !self.book.calc_manual;
                self.active = 0;
                self.cursor = Pos::new(0, 0);
                self.view = Pos::new(0, 0);
                self.split = None;
                self.anchor = None;
                self.frozen = None;
                self.auto_filter = None;
                self.filter_panel = None;
                self.load_filter_with(true);
                // ファイルの固定枠を画面へ(sheet_ui もここで作り直す)
                self.freeze_from_book();
                self.undo_stack.clear();
                self.redo_stack.clear();
                self.clip_range = None;
                self.acquire_lock(&p);
                if let Some(who) = self.locked_by.clone() {
                    self.status = ui::tf!(
                        "open_cant_save_over",
                        self.status,
                        who
                    )
                    .into();
                }
                Self::note_recent(&p);
                self.set_path(Some(p));
                self.sync_input();
            }
        }
    }

    /// 上書きの前に、いまの中身を控える(最大9世代)。**中身は `ops::history`**
    /// — writer と calc で同じ物を使います
    pub(crate) fn keep_version(&self, p: &std::path::Path) {
        // A part whose program asked for no history writes none
        if !self.part_keeps_history() {
            return;
        }
        ops::history::keep(p);
    }

    /// 控えの一覧(新しい順)。(表示名, パス)
    pub(crate) fn versions(&self) -> Vec<(String, PathBuf)> {
        ops::history::list(self.path.as_deref())
    }

    /// Opens a kept version. The file stays as it is: the workbook is an untitled copy, and
    /// saving asks for a name (to go back to the version, the person saves it under the name of
    /// the file). What was typed since the last save would be lost, so it is asked first
    pub(crate) fn open_version(&mut self, q: &std::path::Path) {
        if self.dirty {
            self.ask(ui::t!("history_unsaved_ask"), crate::msgbox::MsgYes::OpenVersion(q.to_path_buf()));
            return;
        }
        self.open_version_now(q);
    }

    /// [`Self::open_version`] after the question was answered
    pub(crate) fn open_version_now(&mut self, q: &std::path::Path) {
        let raw = match std::fs::read(q) {
            Ok(b) => b,
            Err(e) => {
                self.status = ui::tf!("cant_read_copy", e).into();
                return;
            }
        };
        // A text workbook and an ods are read as their file is, from the folder of the file (the
        // look, the pictures and the data files are looked for there), and then have no name
        let is = |x: &str| q.extension().is_some_and(|e| e.eq_ignore_ascii_case(x));
        if let Some(at) = ops::history::original_of(q).filter(|_| is("adoc") || is("ods") || is("ots")) {
            self.reading = Some(ops::Seen::of(&at, Vec::new()));
            if is("adoc") {
                self.open_adoc(at, raw);
            } else {
                self.open_ods(at, raw);
            }
            // The workbook on the screen took it: the version was read
            if self.reading.take().is_none() {
                self.release_lock();
                self.locked_by = None;
                self.set_path(None);
                self.seen = None;
                self.dirty = true;
                self.status = ui::t!("opened_copy_untitled_saving").into();
            }
            return;
        }
        let raw = if ooxml::crypt::is_encrypted(&raw) {
            match self.encrypt_pw.as_ref().map(|pw| ooxml::crypt::decrypt(&raw, pw)) {
                Some(Ok(b)) => b,
                _ => {
                    self.status =
                        ui::t!("copy_encrypted_current_password").into();
                    return;
                }
            }
        } else {
            raw
        };
        match sheet::xlsx::read_with(std::io::Cursor::new(raw), &xlsx_read_options()) {
            Ok((mut book, _rep)) => {
                crate::recalc_opened(&mut book);
                self.release_lock();
                self.locked_by = None;
                self.book = book;
                // 計算方法はファイルの指定に従う(開いたときは上の一度きりの
                // 計算で値を見せ、以後の編集では勝手に回さない)
                self.auto_calc = !self.book.calc_manual;
                self.active = 0;
                self.cursor = Pos::new(0, 0);
                self.view = Pos::new(0, 0);
                self.split = None;
                self.anchor = None;
                self.frozen = None;
                self.auto_filter = None;
                self.filter_panel = None;
                self.load_filter_with(true);
                // ファイルの固定枠を画面へ(sheet_ui もここで作り直す)
                self.freeze_from_book();
                self.undo_stack.clear();
                self.redo_stack.clear();
                self.clip_range = None;
                self.set_path(None);
                self.dirty = true;
                self.sync_input();
                self.status = ui::t!("opened_copy_untitled_saving").into();
                if let Some(d) = ops::recover_damaged(q) {
                    let parts = d.parts.clone();
                    if ops::damaged_at(&self.damaged, Some(&d.source)).is_none() {
                        self.damaged.push(d);
                    }
                    self.say_damaged(&parts);
                }
            }
            Err(e) => self.status = ui::tf!("cant_read_copy", e).into(),
        }
    }

    /// 原本の中身(暗号化されていれば解いた平文)。部品の持ち越しに使う
    pub(crate) fn original_plain(&self) -> Option<Vec<u8>> {
        // A damaged workbook carries parts over from what was read, not from the faulty file
        let source = self.path.as_deref().or(self.template_src.as_deref());
        if let Some(d) = ops::damaged_at(&self.damaged, source) {
            return d.original.clone();
        }
        // As it was read: the file on the disk may be another one by now, or gone
        let read = self.path.as_deref().and_then(|p| self.seen.as_ref().filter(|s| s.is_for(p))?.package());
        let bytes = match read {
            Some(b) => b,
            None => std::fs::read(self.path.as_ref().or(self.template_src.as_ref())?).ok()?,
        };
        if ooxml::crypt::is_encrypted(&bytes) {
            let pw = self.encrypt_pw.as_ref()?;
            ooxml::crypt::decrypt(&bytes, pw).ok()
        } else {
            Some(bytes)
        }
    }

    /// The figures the status bar shows for the selection, as Euro-Office's
    /// `getSelectionMathInfo` counts them: `count` is the cells that are not empty, an empty text
    /// from a file counts too (the rows a filter hides are left out), and the others run over the numbers among them.
    /// Nothing is shown for a single cell, or for a selection too large to count at every
    /// redraw.
    pub(crate) fn sel_math(&self) -> Option<SelMath> {
        self.anchor?;
        let (a, b) = self.sel_rect();
        let cells = (b.row - a.row + 1) as u64 * (b.col - a.col + 1) as u64;
        // A large table adds up its columns directly, so a whole column of a million rows
        // costs one pass over numbers and no cell is built
        if let Some(d) = &self.sheet().data {
            if cells < 2 {
                return None;
            }
            let mut m = SelMath { count: 0, nums: 0, min: 0.0, max: 0.0, sum: 0.0 };
            let last_col = (d.cols() as u32).checked_sub(1)?;
            for c in a.col..=b.col.min(last_col) {
                if a.row == 0 {
                    m.count += 1; // the name of the column is a text
                }
                if b.row >= 1 {
                    let (n, nums, mn, mx, sum) =
                        d.column_stats(c as usize, (a.row.max(1) - 1) as usize, b.row as usize - 1);
                    m.count += n;
                    if nums > 0 {
                        if m.nums == 0 {
                            (m.min, m.max) = (mn, mx);
                        } else {
                            m.min = m.min.min(mn);
                            m.max = m.max.max(mx);
                        }
                        m.nums += nums;
                        m.sum += sum;
                    }
                }
            }
            return (m.count >= 2).then_some(m);
        }
        if !(2..=200_000).contains(&cells) {
            return None;
        }
        let mut m = SelMath { count: 0, nums: 0, min: 0.0, max: 0.0, sum: 0.0 };
        for r in a.row..=b.row {
            if !self.filter_keeps(r) {
                continue;
            }
            for c in a.col..=b.col {
                // A large table gives the value alone: building the whole cell for up to
                // 200,000 places at every redraw would be slow
                let owned;
                let value: &Value = if self.sheet().data.is_some() {
                    owned = self.sheet().value(Pos::new(r, c));
                    &owned
                } else {
                    match self.sheet().get(Pos::new(r, c)) {
                        Some(cell) => &cell.value,
                        None => continue,
                    }
                };
                match value {
                    Value::Empty => {}
                    Value::Number(v) => {
                        m.count += 1;
                        if m.nums == 0 {
                            m.min = *v;
                            m.max = *v;
                        } else {
                            m.min = m.min.min(*v);
                            m.max = m.max.max(*v);
                        }
                        m.nums += 1;
                        m.sum += *v;
                    }
                    _ => m.count += 1,
                }
            }
        }
        (m.count >= 2).then_some(m)
    }

    /// チャット(申し送り帳)の置き場。ブックの隣の 名前.xlsx.chat.txt
    pub(crate) fn chat_path(&self) -> Option<PathBuf> {
        self.path.as_ref().map(|p| {
            let mut os = p.as_os_str().to_owned();
            os.push(".chat.txt");
            PathBuf::from(os)
        })
    }

    /// **控えの置き場と道は `ops` に1本**(2026-08-21)。文章にも要る
    /// ので出しました。ここは呼び出し側を変えないための包みです
    pub(crate) fn recover_path_for(orig: Option<&std::path::Path>) -> PathBuf {
        ops::recover_path_for(orig, "xlsx", "未保存のブック")
    }

    /// The bytes of an autorecover copy: an xlsx, wrapped with the document password
    /// (Agile, as Excel 2013+ writes it) when there is one. When the wrapping fails the
    /// copy is not written: it is never written in the clear for a protected document.
    pub(crate) fn recover_bytes(book: &Book, pw: Option<&str>) -> Option<Vec<u8>> {
        let mut buf = std::io::Cursor::new(Vec::new());
        sheet::xlsx::write(book, &mut buf).ok()?;
        let plain = buf.into_inner();
        match pw {
            Some(pw) => ooxml::crypt::encrypt_agile(&plain, pw).ok(),
            None => Some(plain),
        }
    }

    /// Write the autorecover backup. **Copy the contents first, then write on another
    /// thread** — so that a large report does not freeze the screen. Success or failure
    /// is not shown in the status bar (a message every few minutes would be in the way,
    /// so it speaks only when it fails).
    pub(crate) fn write_recover(&mut self, cx: &mut Context<Self>) {
        let dst = Self::recover_path_for(self.path.as_deref());
        // 控えにも固定枠を載せる(復旧したときに画面が変わらないように)
        self.freeze_into_book();
        let book = self.book_with_typed_shape();
        let orig = self.path.clone();
        let damaged = self.damaged_now().map(|d| ops::Damaged { original: None, ..d.clone() });
        // Read at each write: a password added or removed while editing changes the
        // next copy
        let pw = self.encrypt_pw.clone();
        let task = cx.background_executor().spawn(async move {
            // The key derivation (100,000 rounds) runs here, off the UI thread
            let bytes = Self::recover_bytes(&book, pw.as_deref())?;
            ops::write_private(&dst, &bytes).ok()?;
            ops::note_recover_damaged(&dst, damaged.as_ref());

            // Note the original path (so that a recovery can say which file the copy is of)
            if let Some(o) = &orig {
                ops::write_private(&dst.with_extension("path"), o.to_string_lossy().as_bytes()).ok()?;
            }
            Some(())
        });
        cx.spawn(async move |this, cx| {
            let ok = task.await.is_some();
            let _ = this.update(cx, |c, _| {
                c.recover_at = std::time::Instant::now();
                if !ok {
                    // **黙って諦めない。** 控えが取れていないことは言う
                    c.status = ui::t!("cant_write_auto_recovery")
                        .into();
                }
            });
        })
        .detach();
    }

    /// 無事に保存できたら控えは要らない(消し忘れると次の起動で
    /// 「落ちた後です」と嘘を言う)
    pub(crate) fn drop_recover(&mut self) {
        ops::drop_recover(self.path.as_deref(), "xlsx", "未保存のブック");
        // The copy it was recovered from is saved too now
        if let Some(p) = self.recovered_from.take() {
            ops::remove_recover(&p);
        }
    }

    /// Opens a recovery copy (`name` is the original it is a copy of). The copy is not taken for
    /// the original: the workbook has no path until it is saved under a name.
    pub fn open_recover(&mut self, path: PathBuf, name: String) {
        self.open(path.clone());
        // A copy of a password-protected workbook waits for its password: the
        // rest is done when it is typed (the "pw-open" prompt)
        if self.pw_pending.as_deref() == Some(path.as_path()) {
            self.pw_recover = Some((path, name));
            return;
        }
        if self.path.as_deref() != Some(path.as_path()) {
            return; // not read; the status says why
        }
        self.set_path(None);
        self.dirty = true;
        self.recovered_from = Some(path);
        self.status = ui::tf!("opened_backup_original_check", name).into();
    }

    /// The recovery copies that belong to this workbook as it is open now: the one it was
    /// recovered from and, when it has unsaved changes, the one written while it is edited. A copy
    /// of a file that is open without changes is left over from an earlier run.
    pub fn own_recover_copies(&self) -> Vec<PathBuf> {
        let running = self.dirty.then(|| Self::recover_path_for(self.path.as_deref()));
        self.recovered_from.iter().cloned().chain(running).collect()
    }

    /// Reads the settings of the app again (they were changed on the home page).
    pub fn reload_settings(&mut self) {
        self.dark = ui::dark_at_start();
        self.ui_scale = ui::ui_scale();
        self.autocorrect = crate::state::autocorrect_setting();
        // The trust of a folder may have been taken away: its functions and macros stop
        crate::py::refresh_udfs();
        self.after_udfs_changed();
    }

    /// 起動のときに残っている控え(前回落ちた跡)。(見える名前, 控えの道)
    pub(crate) fn stale_recovers() -> Vec<(String, PathBuf)> {
        ops::stale_recovers("xlsx")
    }

    /// 最近開いた・保存したブックの控え(writer と同じ作法)
    /// 最近使ったファイルは **face::recent の1つの一覧**(統合の段8)。
    /// 文章と表で分けません — 使う人から見ればファイルはファイルです
    pub(crate) fn note_recent(p: &std::path::Path) {
        ui::recent::note(p);
    }

    pub(crate) fn recent_list() -> Vec<PathBuf> {
        ui::recent::list()
    }

    /// The templates File > New from template lists: those of the folder being worked in
    /// (the folder shown in the panel), then the user's templates folder
    pub(crate) fn template_list(&self) -> Vec<PathBuf> {
        ui::template::list(ui::template::SHEET, &[], self.folder().as_deref())
    }

    /// A new untitled workbook made from a template (File > New from template). Unsaved
    /// changes stop it, as for File > New.
    pub fn new_from_template(&mut self, p: PathBuf) {
        if self.dirty {
            self.status = ui::t!("there_unsaved_changes_save").into();
            return;
        }
        self.tab = self.prev_tab;
        self.open(p);
    }

    /// 新しいブック。未保存の変更があるときは作らない(黙って捨てない)。
    pub(crate) fn new_book(&mut self) -> bool {
        if self.dirty {
            self.status =
                ui::t!("there_unsaved_changes_save").into();
            return false;
        }
        self.release_lock();
        self.locked_by = None;
        self.set_path(None);
        self.encrypt_pw = None;
        self.recovered_from = None;
        self.notes = Vec::new();
        self.book = Book::new();
        self.active = 0;
        self.cursor = Pos::new(0, 0);
        self.view = Pos::new(0, 0);
        self.split = None;
        self.anchor = None;
        self.frozen = None;
        self.auto_filter = None;
        self.more_filters.clear();
                self.filter_panel = None;
        self.slicers.clear();
        self.slicer_sel = 0;
        self.slicer_cfg = false;
        self.slicer_drag = None;
        self.sheet_ui.clear();
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.dirty = false;
        self.sync_input();
        self.status = ui::t!("new_workbook").into();
        true
    }

    /// Save As with one file type (the template types of the Download as list): the dialog
    /// offers that type only, and a name typed without its extension gets it
    pub(crate) fn save_as_type(&mut self, label: &'static str, ext: &'static str, cx: &mut Context<Self>) {
        let ask = cx.background_executor().spawn(async move {
            rfd::FileDialog::new().add_filter(label, &[ext]).save_file()
        });
        cx.spawn(async move |this, cx| {
            let r = ask.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(mut p) = r {
                    if p.extension().is_none() {
                        p.set_extension(ext);
                    }
                    this.save_to(p);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 名前を付けて保存(いつでもダイアログ。別のスレッド — rfd は同期)
    pub(crate) fn save_as(&mut self, cx: &mut Context<Self>) {
        let proposal = self.save_proposal();
        let xlsx_first = self.is_new_xlsx();
        let ask = cx.background_executor().spawn(async move {
            let mut d = rfd::FileDialog::new();
            if let Some((dir, name)) = proposal {
                d = d.set_directory(dir).set_file_name(&name);
            } else if xlsx_first {
                d = d.set_file_name(format!("{}.xlsx", ui::t!("untitled_workbook")));
            }
            // A new Excel workbook proposes .xlsx: its filter comes first
            if xlsx_first {
                d = d.add_filter("Excelブック", &["xlsx"]);
            }
            d = d
                // **ブックの正本(AsciiDoc)を先頭に。** 窓が既定で選ぶのが
                // ここなので、並びがそのまま既定の形になる
                .add_filter("officework のブック", &["adoc"]);
            if !xlsx_first {
                d = d.add_filter("Excelブック", &["xlsx"]);
            }
            d
                .add_filter("OpenDocument スプレッドシート", &["ods"])
                // The template types, labelled as Euro-Office labels them in its Save as
                // list. Their content is the same as the xlsx and the ods; opening one makes
                // a new workbook
                .add_filter("XLTX", &["xltx"])
                .add_filter("OTS", &["ots"])
                .add_filter("CSV(いまのシートの値だけ)", &["csv"])
                .save_file()
        });
        cx.spawn(async move |this, cx| {
            let r = ask.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(mut p) = r {
                    // A name typed without an extension in a new Excel workbook is an .xlsx
                    if xlsx_first && p.extension().is_none() {
                        p.set_extension("xlsx");
                    }
                    let typed_name = p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
                    // **拡張子を打たなかったら正本(`.sheet.adoc`)。**
                    // 前は `.xlsx` に落ちていて、名前の決め(2026-08-18)と
                    // 食い違っていた
                    let as_text = (p.extension().is_none() && !xlsx_first)
                        || p.extension().is_some_and(|e| e.eq_ignore_ascii_case("adoc"));
                    if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv")) {
                        this.write_csv(&p);
                    } else if as_text {
                        // **表の名前に揃える。** `売上台帳` や `売上台帳.adoc` の
                        // まま書くと、一覧が「文書」と読んでしまう
                        let p = face::folder::as_sheet_adoc(&p);
                        let fixed_name =
                            p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
                        this.save_to(p);
                        // **Do not rename silently.** When it is changed, say so in the status bar
                        if fixed_name != typed_name {
                            this.status =
                                ui::tf!("saved_spreadsheets_named_double", fixed_name)
                                    .into();
                        }
                    } else {
                        this.save_to(p);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// いまのシートを CSV に書き出す(値だけ。UTF-8 BOM+CRLF — Excel が
    /// 文字化けせずに開ける形)。**self.path は動かさない** — CSV は式も
    /// 書式も他のシートも持てないので、「保存先」にはしない。
    pub(crate) fn export_csv_dialog(&mut self, cx: &mut Context<Self>) {
        self.commit();
        let name = format!("{}.csv", self.book.sheets[self.active].name);
        let ask = cx.background_executor().spawn(async move {
            rfd::FileDialog::new()
                .add_filter("CSV", &["csv"])
                .set_file_name(&name)
                .save_file()
        });
        cx.spawn(async move |this, cx| {
            let r = ask.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(p) = r {
                    this.write_csv(&p);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// CSV の形の並び `(鍵, 見出し, (文字コード, 区切り))`。
    /// **引き当ては鍵**(日本語のまま。`csv_kind` に持ち続ける字)、画面は見出し。
    /// **Shift_JIS を出せることが要**(日本の会計ソフトはまだ CP932)
    #[allow(clippy::type_complexity)]
    pub(crate) fn csv_kinds() -> Vec<(&'static str, &'static str, (&'static str, char))> {
        vec![
            row(ui::item!("utf_8_bom_comma"), ("utf8bom", ',')),
            row(ui::item!("shift_jis_cp932_comma"), ("sjis", ',')),
            row(ui::item!("utf_8_no_bom"), ("utf8", ',')),
            row(ui::item!("utf_8_bom_tab"), ("utf8bom", '\t')),
            row(ui::item!("shift_jis_cp932_tab"), ("sjis", '\t')),
            row(ui::item!("utf_8_bom_semicolon"), ("utf8bom", ';')),
        ]
    }

    /// いまの CSV の形の**見出し**(画面に出す字)。鍵が読めなければ鍵のまま
    pub(crate) fn csv_kind_label(&self) -> String {
        Self::csv_kinds()
            .iter()
            .find(|(k, _, _)| *k == self.csv_kind)
            .map(|(_, l, _)| (*l).to_string())
            .unwrap_or_else(|| self.csv_kind.to_string())
    }

    pub(crate) fn write_csv(&mut self, p: &std::path::Path) -> bool {
        let (enc, delim) = Self::csv_kinds()
            .iter()
            .find(|(k, _, _)| *k == self.csv_kind)
            .map(|(_, _, (e, d))| (*e, *d))
            .unwrap_or(("utf8bom", ','));
        let kind_label = self.csv_kind_label();
        let s = &self.book.sheets[self.active];
        let (rows, cols) = s.extent();
        let mut out = String::new();
        if enc == "utf8bom" {
            out.push('\u{feff}'); // BOM — Excel の既定の読みに合わせる
        }
        for r in 0..rows {
            let mut line: Vec<String> = Vec::new();
            for c in 0..cols.max(1) {
                let v = crate::util::shown(s, book::Pos::new(r, c))
                    .map(|x| x.value.display())
                    .unwrap_or_default();
                if v.contains(delim) || v.contains('"') || v.contains('\n') || v.contains('\r') {
                    line.push(format!("\"{}\"", v.replace('"', "\"\"")));
                } else {
                    line.push(v);
                }
            }
            out.push_str(&line.join(&delim.to_string()));
            out.push_str("\r\n");
        }
        // Shift_JIS に無い字は「?」に化ける。**黙って化けさせない** —
        // 何文字落ちたかを数えて言う(帳票の名前が化けるのは事故)
        let (bytes, lost) = if enc == "sjis" {
            let (cow, _, had_err) = encoding_rs::SHIFT_JIS.encode(&out);
            let n = if had_err {
                out.chars().filter(|ch| {
                    let mut b = [0u8; 4];
                    let one = ch.encode_utf8(&mut b);
                    encoding_rs::SHIFT_JIS.encode(one).2
                }).count()
            } else {
                0
            };
            (cow.into_owned(), n)
        } else {
            (out.into_bytes(), 0)
        };
        // Beside and then renamed: a failure leaves the old file whole
        match typeset::atomic::write(p, &bytes) {
            Ok(()) => {
                // Like Euro-Office, a part is told when a workbook with more than one
                // sheet was saved as csv: only the current sheet was written
                let many = self.book.sheets.len() > 1;
                self.part_note_not_kept(if many { vec![ui::t!("csv_saved_current_sheet_only").to_string()] } else { Vec::new() });
                // 何が入らないかを黙らない(CSV は値だけの形式)
                self.status = ui::tf!(
                    "wrote_csv_values_sheet",
                    p.display(),
                    kind_label,
                    if lost > 0 {
                        format!("。**{lost} 文字が Shift_JIS に無く「?」になりました**")
                    } else {
                        String::new()
                    }
                )
                .into();
            }
            Err(e) => {
                self.status = ui::tf!("not_export_csv", e).into();
                return false;
            }
        }
        true
    }

    /// **Write the current sheet out as a web page (HTML).** The owner decided on
    /// 2026-08-15 that a web export in calc would make the work easier.
    ///
    /// Building pages from a ledger has been done with Python scripts so far, but
    /// **when it is just one table turned into one page, getting it straight out of
    /// the app is quicker** — and it reaches people who do not have Python.
    ///
    /// Decisions:
    ///
    /// - **No JavaScript.** Tables and text only, so it opens on a slow line or an old machine
    /// - **Run values through the number format** (`format_value`). `0001` stays `0001`,
    ///   and `¥#,##0` comes out as `¥360`. The page should show what the screen shows
    /// - **The first row becomes the header** (`<th>`). The top of a table is usually a header
    /// - **Bold and alignment are carried over** (other formatting is dropped)
    /// - **Formulas show their result.** Someone reading the page does not need the formula
    /// - **Merged cells are not handled.** Rather than dropping them silently, **say so** —
    ///   a sheet with merged cells reports the count in the status bar (nothing breaks quietly)
    pub(crate) fn write_html(&mut self, p: &std::path::Path) {
        use std::fmt::Write as _;
        let s = &self.book.sheets[self.active];
        let (rows, cols) = s.extent();
        let cols = cols.max(1);
        let d1904 = self.book.date1904;
        let esc = |t: &str| {
            t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
        };
        let title = s.name.clone();
        let mut out = String::new();
        let _ = write!(
            out,
            concat!(
                "<!doctype html>\n<html lang=\"ja\"><head><meta charset=\"utf-8\">\n",
                "<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n",
                "<title>{}</title>\n<style>\n",
                "body{{font-family:sans-serif;max-width:60em;margin:0 auto;padding:1em;",
                "line-height:1.7;color:#222}}\n",
                "table{{border-collapse:collapse;width:100%}}\n",
                "th,td{{border:1px solid #ccc;padding:.4em .6em}}\n",
                "th{{background:#eff2f4;text-align:left}}\n",
                ".r{{text-align:right}}.c{{text-align:center}}.b{{font-weight:bold}}\n",
                "</style></head><body>\n<h1>{}</h1>\n<table>\n"
            ),
            esc(&title),
            esc(&title)
        );
        let mut merge_of = 0usize;
        for r in 0..rows {
            out.push_str("<tr>");
            for c in 0..cols {
                let pos = book::Pos::new(r, c);
                let cell = s.get(pos);
                let text = cell
                    .map(|x| {
                        book::format_value(
                            &x.value,
                            x.fmt.number_format.as_deref(),
                            d1904,
                        )
                    })
                    .unwrap_or_default();
                let mut mark = String::new();
                if let Some(x) = cell {
                    if x.fmt.bold {
                        mark.push('b');
                    }
                    match x.fmt.align {
                        book::HAlign::Right => mark.push('r'),
                        book::HAlign::Center => mark.push('c'),
                        _ => {}
                    }
                }
                let group = if mark.is_empty() {
                    String::new()
                } else {
                    format!(" class=\"{}\"", mark.chars().map(|ch| ch.to_string())
                        .collect::<Vec<_>>().join(" "))
                };
                let name = if r == 0 { "th" } else { "td" };
                let _ = write!(out, "<{name}{group}>{}</{name}>", esc(&text));
            }
            out.push_str("</tr>\n");
        }
        merge_of += s.merges.len();
        out.push_str(concat!(
            "</table>\n<p style=\"color:#666;font-size:.9em\">",
            "この頁は表計算の台帳から作っています。</p>\n</body></html>\n"
        ));

        match std::fs::write(p, out.as_bytes()) {
            Ok(()) => {
                // 入らない物を黙らない
                self.status = ui::tf!(
                    "exported_web_sheet_only",
                    p.display(),
                    if merge_of > 0 {
                        format!("。**結合 {merge_of} 箇所は頁では効きません**")
                    } else {
                        String::new()
                    }
                )
                .into();
            }
            Err(e) => {
                self.status = ui::tf!("not_export_web", e).into();
            }
        }
    }

    /// Web に書き出す(場所を訊く)。CSV と同じ流儀 — **self.path は動かさない**
    pub(crate) fn export_html_dialog(&mut self, cx: &mut Context<Self>) {
        self.commit();
        let name = format!("{}.html", self.book.sheets[self.active].name);
        let ask = cx.background_executor().spawn(async move {
            rfd::FileDialog::new()
                .add_filter("Web の頁", &["html"])
                .set_file_name(&name)
                .save_file()
        });
        cx.spawn(async move |this, cx| {
            let r = ask.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(mut p) = r {
                    if p.extension().is_none() {
                        p.set_extension("html");
                    }
                    this.write_html(&p);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn a_save(&mut self, _: &ui::Save, _: &mut Window, cx: &mut Context<Self>) {
        // With the macros dialog open, Ctrl+S is its Save (not the workbook's)
        if self.macro_dlg.is_some() {
            self.macro_act(ui::macrodlg::Act::Save, cx);
            cx.notify();
            return;
        }
        // A part saves to the file it was opened from, and only when it may
        // be changed; it has no file dialog (`save` would ask for a name)
        if self.part.is_some() && (self.part_ro() || self.path.is_none()) {
            return;
        }
        self.save(false, cx); cx.notify();
    }
    pub(crate) fn a_open(&mut self, _: &ui::Open, _: &mut Window, cx: &mut Context<Self>) {
        // **埋め込みなら aiseed-office に出してもらいます**(統合の段3)。
        // 開く物の種類で画面が決まるので、選ぶ窓は持ち主が出すのが筋です
        if self.embedded {
            self.open_dialog_request = true;
        } else {
            self.open_dialog(cx);
        }
        cx.notify();
    }

    /// 開くファイルを選ぶ。**ダイアログは別のスレッド** — rfd は同期で、
    /// メインスレッドで開くと画面ごと固まる(終了確認と同じ作法)。
    pub(crate) fn open_dialog(&mut self, cx: &mut Context<Self>) {
        let ask = cx.background_executor().spawn(async {
            rfd::FileDialog::new()
                .add_filter("ブック", &["xlsx", "xlsm", "xls", "xltx", "ods", "ots", "adoc", "csv"])
                .add_filter("Excelブック", &["xlsx"])
                .add_filter("Excel 97-2003 (.xls)", &["xls"])
                .add_filter("XLTX", &["xltx"])
                .add_filter("OpenDocument スプレッドシート", &["ods"])
                .add_filter("OTS", &["ots"])
                .add_filter("officework のブック", &["adoc"])
                .add_filter("CSV", &["csv"])
                .pick_file()
        });
        cx.spawn(async move |this, cx| {
            let r = ask.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(p) = r {
                    this.open(p);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 終了の要求。書きかけが無ければ即終了、あれば確認を**別のスレッド**で出す。
    /// 確認のダイアログでメインスレッドを塞がない — 塞ぐと画面ごと固まり、
    /// GNOME に「応答なし」と判定される(踏んで直した)。
    /// 「はい」でも保存できなかった(保存の窓を閉じた等)なら終了しない —
    /// 書きかけを黙って捨てない。
    pub(crate) fn request_quit(&mut self, cx: &mut Context<Self>) {
        self.commit();
        // 確認を出すのは**未保存の変更があるとき**。名前の無い新規でも、
        // 何か打ってあれば出す — 打った物を黙って捨てない(発注者 2026-08-06。
        // 2026-08-03 の「実ファイルに限る」を改訂: 新規が見本入りだった頃は
        // 「試し打ち」扱いでよかったが、空白の新規は実の仕事が始まる場所)。
        // 本当に空のままの新規は、従来どおり黙って閉じる(煩くしない)
        let empty_new = self.path.is_none()
            && self.book.sheets.iter().all(|s| s.cells.is_empty() && s.data.is_none());
        if !self.dirty || empty_new {
            self.release_lock();
            cx.quit();
            return;
        }
        // 確認は**窓の中のパネル**で出す。rfd の OS ダイアログは親窓を持てず
        // **スクリーンの中央**に出て、窓から離れすぎる(発注者 2026-08-06)
        self.quit_ask = true;
        cx.notify();
    }

    pub(crate) fn a_quit(&mut self, _: &ui::Quit, _: &mut Window, cx: &mut Context<Self>) {
        // The window belongs to the program that owns the part: pass the action on to it
        if self.part.is_some() {
            cx.propagate();
            return;
        }
        self.request_quit(cx);
    }

    /// PDF に書き出す。保存先の選択は**別のスレッド**(rfd は同期)。
    pub(crate) fn save_pdf(&mut self, cx: &mut Context<Self>) {
        self.save_pdf_range(cx, false);
    }

    /// The same, for the selection when `selection` (it is the print area while the PDF is made).
    pub(crate) fn save_pdf_range(&mut self, cx: &mut Context<Self>, selection: bool) {
        self.commit();
        let ask = cx.background_executor().spawn(async {
            rfd::FileDialog::new()
                .add_filter("PDF", &["pdf"])
                .set_file_name("帳票.pdf")
                .save_file()
        });
        cx.spawn(async move |this, cx| {
            let r = ask.await;
            let _ = this.update(cx, |this, cx| {
                if r.is_none() {
                    this.pdf_opts = None;
                }
                if let Some(p) = r {
                    if selection && this.anchor.is_some() {
                        let old = this.book.sheets[this.active].print_areas.clone();
                        let (a, b) = this.sel_rect();
                        this.book.sheets[this.active].print_areas = vec![(a, b)];
                        this.write_pdf(&p);
                        this.book.sheets[this.active].print_areas = old;
                    } else {
                        this.write_pdf(&p);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 画像ファイルを選んで、いまのセルに浮かべる(選択は別のスレッド)。
    pub(crate) fn insert_image_dialog(&mut self, cx: &mut Context<Self>) {
        let ask = cx.background_executor().spawn(async {
            rfd::FileDialog::new()
                .add_filter("画像", &["png", "jpg", "jpeg", "bmp", "gif"])
                .pick_file()
        });
        cx.spawn(async move |this, cx| {
            let r = ask.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(p) = r {
                    match std::fs::read(&p) {
                        Ok(data) => match image_px(&data) {
                            Some((w, h)) => {
                                this.checkpoint();
                                let at = this.cursor;
                                this.sheet_mut().images_new.push(book::SheetImage {
                                    file: String::new(),
                                    look: Default::default(),
                                    at,
            dx_px: 0.0,
            dy_px: 0.0,
                                    width_px: w as f32,
                                    height_px: h as f32,
                                    data,
                                    z: 0,
                                });
                                this.dirty = true;
                                this.status = ui::tf!(
                                    "placed_image_goes_into",
                                    at.a1()
                                )
                                .into();
                            }
                            None => {
                                this.status =
                                    ui::t!("cant_read_image_choose").into();
                            }
                        },
                        Err(e) => this.status = ui::tf!("cant_read", e).into(),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// **いまのシートの紙**(大きさ・向き)と、効かせたものの言い分。
    /// PDF と画面の紙の切れ目が**同じ紙で数える**ように一か所に置く
    pub(crate) fn paper_of_sheet(&self) -> (paper::Paper, Vec<String>) {
        let sh = &self.book.sheets[self.active];
        let mut paper = paper::Paper::default();
        let mut desc: Vec<String> = Vec::new();
        if let Some(code) = sh.paper_size {
            match paper_mm(code) {
                Some((w, h, name)) => {
                    paper.width_mm = w;
                    paper.height_mm = h;
                    if code != 9 {
                        desc.push(name.into());
                    }
                }
                None => desc.push(format!("用紙コード{code}は未対応・A4で出します")),
            }
        }
        if sh.landscape {
            std::mem::swap(&mut paper.width_mm, &mut paper.height_mm);
            desc.push(ui::t!("landscape").into());
        }
        (paper, desc)
    }

    /// **このブックの数字1文字の幅(画素)。** 列幅を紙の長さに直す物差し
    /// です(2026-08-31)。標準の書体が分からなければ 0 を返し、紙の側が
    /// ＭＳ 明朝 10.5pt と同じ 7 に落とします
    /// 大きさを言っていないセルの字の大きさ(pt)。ブックの標準の書体の大きさ。
    /// 無ければ 9.5(こちらが書く xlsx の標準)
    pub(crate) fn default_pt(&self) -> f32 {
        self.book.default_font.as_ref().map(|(_, pt)| *pt).filter(|p| *p > 0.0).unwrap_or(book::DEFAULT_CELL_PT)
    }

    /// 画面に見せる**紙の切れ目**(行, 列)。刷る側と同じ規則で数える
    pub(crate) fn page_breaks_now(&self) -> (Vec<u32>, Vec<u32>) {
        let (paper, _) = self.paper_of_sheet();
        let sh = &self.book.sheets[self.active];
        let setup = paper::grid::PrintSetup {
            areas: sh.print_areas.clone(),
            margins_mm: sh.margins_mm,
            date1904: self.book.date1904,
            col_basis: self.book.col_basis,
            default_pt: self.default_pt(),
            theme: self.book.theme.clone(),
            cell_styles: self.book.cell_style_list(),
            sparklines: self.book.sparklines(self.active),
            cond: Some(self.book.cond_ready(self.active, &|_| true)),
            default_font: self.book.default_font.as_ref().map(|(n, _)| n.clone()).unwrap_or_default(),
            as_libreoffice: self.book.print_as_libreoffice,
        };
        paper::grid::page_starts(sh, paper, &setup)
    }

    /// **ブック全体を1つの PDF に。** シートを順に束ね、頁番号(&P)と
    /// 総頁(&N)は**ブック通し**で振る(paper::grid::book_to_pdf)。
    /// 隠したシートは刷らない(画面と同じです)。返り値は報告用の文言です。
    ///
    /// いま呼んでいるのは rpc.rs だけで、そちらは unix でしか組みません。
    /// そのため Windows では「使われていない」と警告が出ます。この関数自体は
    /// どの OS でも動くので、消さずに警告だけ止めます。
    #[cfg_attr(not(unix), allow(dead_code))]
    pub(crate) fn write_book_pdf(&mut self, p: &std::path::Path) -> Result<String, String> {
        let opts = self.pdf_opts.take().unwrap_or_default();
        let (_, exact) = typeset::font::for_document(None).map_err(|e| e.to_string())?;
        let fonts = ops::pdf::book_faces(&self.book)?;
        let prev = self.active;
        let mut jobs: Vec<(&book::Sheet, paper::Paper, paper::grid::PrintSetup)> = Vec::new();
        // 紙と余白は**シートごと**に効く(1冊に縦と横が混ざってよい)。
        // paper_of_sheet はいま出ているシートを見るので、順に差し替えて集める
        let mut papers: Vec<paper::Paper> = Vec::new();
        for i in 0..self.book.sheets.len() {
            self.active = i;
            papers.push(self.paper_of_sheet().0);
        }
        self.active = prev;
        for (i, sh) in self.book.sheets.iter().enumerate() {
            if sh.hidden {
                continue;
            }
            jobs.push((
                sh,
                papers[i],
                paper::grid::PrintSetup {
                    areas: if opts.ignore_area { Vec::new() } else { sh.print_areas.clone() },
                    margins_mm: sh.margins_mm,
                    date1904: self.book.date1904,
            col_basis: self.book.col_basis,
            default_pt: self.default_pt(),
            theme: self.book.theme.clone(),
            cell_styles: self.book.cell_style_list(),
            sparklines: self.book.sparklines(i),
            cond: Some(self.book.cond_ready(i, &|_| true)),
            default_font: self.book.default_font.as_ref().map(|(n, _)| n.clone()).unwrap_or_default(),
            as_libreoffice: self.book.print_as_libreoffice,
                },
            ));
        }
        if jobs.is_empty() {
            return Err(ui::t!("nothing_print_every_sheet").to_string());
        }
        let n_sheets = jobs.len();
        let mut buf = Vec::new();
        let clipped = paper::grid::book_to_pdf_pages(&jobs, &fonts, opts.pages, &mut buf)?;
        std::fs::write(p, buf).map_err(|e| e.to_string())?;
        Ok(format!(
            "PDF にしました — {}({} シート){}{}",
            p.file_name().unwrap_or_default().to_string_lossy(),
            n_sheets,
            if exact { "" } else { " ※代替フォント" },
            if clipped > 0 {
                format!("({clipped} 列は1列で紙より広く、切れています)")
            } else {
                String::new()
            }
        ))
    }

    /// Whether the file was written; the status says what went wrong
    pub(crate) fn write_pdf(&mut self, p: &std::path::Path) -> bool {
        let (_, exact) = match typeset::font::for_document(None) {
            Ok(x) => x,
            Err(e) => {
                self.status = ui::tf!("cant_write_pdf", e).into();
                return false;
            }
        };
        let fonts = match ops::pdf::book_faces(&self.book) {
            Ok(d) => d,
            Err(e) => {
                self.status = ui::tf!("cant_write_pdf", e).into();
                return false;
            }
        };
        // 帳票の印刷設定(pageSetup / pageMargins / Print_Area)に従う。
        // 効かせたものは status に言う(黙って既定で出さない)
        let opts = self.pdf_opts.take().unwrap_or_default();
        let sh = &self.book.sheets[self.active];
        let mut paper = paper::Paper::default();
        let mut desc: Vec<String> = Vec::new();
        if let Some(code) = sh.paper_size {
            match paper_mm(code) {
                Some((w, h, name)) => {
                    paper.width_mm = w;
                    paper.height_mm = h;
                    if code != 9 {
                        desc.push(name.into());
                    }
                }
                None => desc.push(format!("用紙コード{code}は未対応・A4で出します")),
            }
        }
        if sh.landscape {
            std::mem::swap(&mut paper.width_mm, &mut paper.height_mm);
            desc.push(ui::t!("landscape").into());
        }
        let areas = if opts.ignore_area { Vec::new() } else { sh.print_areas.clone() };
        let setup = paper::grid::PrintSetup {
            areas: areas.clone(),
            margins_mm: sh.margins_mm,
            date1904: self.book.date1904,
            col_basis: self.book.col_basis,
            default_pt: self.default_pt(),
            theme: self.book.theme.clone(),
            cell_styles: self.book.cell_style_list(),
            sparklines: self.book.sparklines(self.active),
            cond: Some(self.book.cond_ready(self.active, &|_| true)),
            default_font: self.book.default_font.as_ref().map(|(n, _)| n.clone()).unwrap_or_default(),
            as_libreoffice: self.book.print_as_libreoffice,
        };
        match areas.len() {
            0 => {}
            1 => desc.push(format!("印刷範囲 {}:{}", areas[0].0.a1(), areas[0].1.a1())),
            n => desc.push(format!(
                "印刷範囲 {} 域(それぞれ別の紙に刷ります): {}",
                n,
                areas
                    .iter()
                    .map(|(a, b)| format!("{}:{}", a.a1(), b.a1()))
                    .collect::<Vec<_>>()
                    .join("、")
            )),
        }
        let mut clipped = 0u32;
        let r = typeset::atomic::save(p, |f| {
            paper::grid::book_to_pdf_pages(
                &[(&self.book.sheets[self.active], paper, setup.clone())],
                &fonts,
                opts.pages,
                std::io::BufWriter::new(f),
            )
            .map(|n| clipped = n)
        });
        let written = r.is_ok();
        self.status = match r {
            // 紙に入り切らなかった列は黙らない
            Ok(_) => format!(
                "PDF にしました — {}{}{}{}",
                p.file_name().unwrap_or_default().to_string_lossy(),
                if desc.is_empty() {
                    String::new()
                } else {
                    format!("({})", desc.join("・"))
                },
                if exact { "" } else { " ※代替フォント" },
                if clipped > 0 {
                    format!("({clipped} 列は1列で紙より広く、切れています — 幅を詰めるか用紙を大きく)")
                } else {
                    String::new()
                }
            )
            .into(),
            Err(e) => format!("PDF にできません: {e}").into(),
        };
        written
    }

    /// The numbers of the anchors of the drawings follow the file that was written: in the
    /// book, and in the sheets the steps of Undo and Redo hold
    pub(crate) fn renumber_anchors(&mut self, r: &sheet::xlsx::WriteReport) {
        sheet::xlsx::renumber_anchors(&mut self.book, r);
        let ids: Vec<Option<u32>> = self.book.sheets.iter().map(|s| s.file_id).collect();
        for step in self.undo_stack.iter_mut().chain(self.redo_stack.iter_mut()) {
            for h in step.iter_mut() {
                if let crate::UndoStep::WholeBook(_, sh) = h {
                    // The sheet of the step is the one the report names by its number in the file
                    if let Some((_, map)) = r.anchors.iter().find(|(i, _)| sh.file_id.is_some() && ids.get(*i).copied().flatten() == sh.file_id) {
                        sheet::xlsx::renumber_sheet(sh, map);
                    }
                }
                if let crate::UndoStep::Layout(_, l) = h {
                    for sh in l.sheets.iter_mut() {
                        if let Some((_, map)) = r.anchors.iter().find(|(i, _)| sh.file_id.is_some() && ids.get(*i).copied().flatten() == sh.file_id) {
                            sheet::xlsx::renumber_sheet(sh, map);
                        }
                    }
                }
            }
        }
    }

    /// 保存。名前が無ければ選ばせる(**ダイアログは別のスレッド**)。
    /// `then_quit` なら保存が済んだときだけ終了する — 書きかけを黙って捨てない。
    pub(crate) fn save(&mut self, then_quit: bool, cx: &mut Context<Self>) {
        // The typed text becomes a step of the sheet; the box is loaded again so that Undo
        // goes to that step and not to the history of the characters just typed
        let was_typing = self.editing();
        self.commit();
        if was_typing {
            self.sync_input();
        }
        // **A damaged workbook is not written over its file** (2026-08-09 for a salvaged one):
        // what could not be read would be lost. Save asks for a name, as Save As does
        let held = self.path.clone().filter(|p| ops::guards(&self.damaged, p));
        if held.is_some() {
            self.status = ui::t!("damaged_no_overwrite").into();
        }
        if let Some(p) = self.path.clone().filter(|_| held.is_none()) {
            if self.locked_by.is_some() {
                // 先客の作業を後勝ちで潰さない。別の名前でなら保存できる
                self.status = ui::tf!("open_no_overwrite_use", self.locked_by.as_deref().unwrap_or("誰か"))
                .into();
            } else {
                self.save_to(p);
                if then_quit && !self.dirty {
                    self.release_lock();
                    cx.quit();
                }
                return;
            }
        }
        let proposal = self.save_proposal();
        let ask = cx.background_executor().spawn(async move {
            let mut d = rfd::FileDialog::new();
            if let Some((dir, name)) = proposal {
                d = d.set_directory(dir).set_file_name(&name);
            }
            d.add_filter("Excelブック", &["xlsx"])
                .add_filter("OpenDocument スプレッドシート", &["ods"])
                .add_filter("XLTX", &["xltx"])
                .add_filter("OTS", &["ots"])
                .save_file()
        });
        cx.spawn(async move |this, cx| {
            let r = ask.await;
            let _ = this.update(cx, |this, cx| {
                match r {
                    Some(p) => {
                        this.save_to(p);
                        if then_quit && !this.dirty {
                            this.release_lock();
                            cx.quit();
                        }
                    }
                    None => this.status = ui::t!("save_cancelled_no_name").into(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Whether `p` is the file of this workbook and another program changed it since it was read
    /// or saved here. A save to another name was asked by the dialog that gave the name
    pub(crate) fn changed_outside(&self, p: &std::path::Path) -> bool {
        self.path.as_deref() == Some(p) && self.seen.as_ref().is_some_and(|s| s.is_for(p) && s.changed())
    }

    /// The person (or the program that saves) allows writing over what is in the file now
    pub(crate) fn allow_file_now(&mut self, p: &std::path::Path) {
        if let Some(s) = self.seen.as_mut().filter(|s| s.is_for(p)) {
            s.allow();
        }
    }

    /// Writes the workbook to `p`, after a question when another program changed the file since.
    /// A successful save clears `dirty`. Returns whether the file was written; the status says
    /// what went wrong
    pub(crate) fn save_to(&mut self, p: PathBuf) -> bool {
        if self.changed_outside(&p) {
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
            self.status = ui::tf!("changed_outside_not_saved", name).into();
            self.ask(ui::tf!("changed_outside_ask", name), crate::msgbox::MsgYes::SaveOver(p));
            return false;
        }
        let written = self.write_to(p.clone());
        // What was written is what this view knows of the file
        if written && self.path.as_deref() == Some(p.as_path()) {
            self.seen = ops::Seen::now(&p);
        }
        written
    }

    fn write_to(&mut self, p: PathBuf) -> bool {
        // A csv holds the values of one sheet: it is written as csv, not as an
        // xlsx under a csv name, and it does not become the file being edited
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv")) {
            self.commit();
            return self.write_csv(&p);
        }
        let as_ods = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ods") || e.eq_ignore_ascii_case("ots"));
        // An ods is not encrypted by this writer; saving it in the clear
        // would quietly drop the password
        if as_ods && self.encrypt_pw.is_some() {
            self.status = ui::t!("ods_cannot_save_yet").into();
            return false;
        }
        // Every way of writing a workbook ends here (Save As, the socket, a program that
        // holds the view): the file a damaged workbook was read from stays as it is
        if ops::guards(&self.damaged, &p) {
            self.status = ui::t!("damaged_no_overwrite").into();
            self.warn(ui::t!("damaged_no_overwrite"));
            return false;
        }
        let was_damaged = self.damaged_now().is_some();
        // Save As and the other ways that name the file come here without the commit of Save
        self.settle_shape_text();
        // 画面の固定枠をモデルへ。**書く前に必ず** — これが無いと、
        // calc で固定した枠がファイルに載らない
        self.freeze_into_book();
        // 原本の部品(図形・テーマ・印刷設定)を持ち越す。読み終えてから書く。
        // 暗号化されていた原本は解いた平文を渡す
        // **`.adoc` を開いていたら原本は渡さない** — 字のファイルは xlsx の
        // 部品を持っていないので、zip として読ませると保存が落ちます
        // An ods has no xlsx parts to carry over either
        let was_text = self.path.as_ref().is_some_and(|q| {
            q.extension().is_some_and(|e| {
                e.eq_ignore_ascii_case("adoc") || e.eq_ignore_ascii_case("ods") || e.eq_ignore_ascii_case("ots")
            })
        });
        // For a damaged file `original_plain` gives what was read of it, or nothing when
        // the zip itself was broken (2026-08-22)
        let original: Option<std::io::Cursor<Vec<u8>>> = if was_text {
            None
        } else {
            self.original_plain().map(std::io::Cursor::new)
        };
        let as_text = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("adoc"));
        // 上書きの前に、直前の中身をバージョン履歴に控える
        if p.exists() {
            self.keep_version(&p);
        }
        // The sheets added since the file was opened get their numbers, so that the workbook
        // and the file agree and the next save finds the parts of each sheet
        self.book.number_sheets();
        // What the ods writer left out, listed after saving
        let mut ods_left_out: Vec<(String, usize)> = Vec::new();
        // What the xlsx writer left out (by the notes the readers give)
        let mut xlsx_left_out: Vec<String> = Vec::new();
        // Where the anchors of the drawing of the original went in the file written
        let mut anchor_report: Option<sheet::xlsx::WriteReport> = None;
        // A macro-enabled target (.xlsm, .xltm) keeps the VBA project of the file it came from
        let target = book::macros::TargetGuard::new(&p);
        let saved = if as_ods {
            let (bytes, rep) = sheet::ods::write(&self.book);
            ods_left_out = rep.left_out;
            typeset::atomic::save(&p, |mut f| {
                use std::io::Write as _;
                f.write_all(&bytes).map_err(|e| e.to_string())
            })
        } else if as_text {
            if self.encrypt_pw.is_some() {
                // **暗号を黙って外さない。** AsciiDoc は字のままのファイル
                // なので暗号化して書けない。前はここで平文のまま書いていて、
                // パスワードで守ったつもりのブックが誰でも読める字になった
                // (2026-08-19 の見直しで気づいた)
                Err(ui::t!("asciidoc_plain_text_file").to_string())
            } else if let Err(e) = self.save_data_files(&p) {
                // The Parquet files go first: a failure leaves the old text as it was
                Err(e)
            } else {
                // **ブックの正本を `.adoc` で書く**(2026-08-19)。値は書かず、
                // 式のまま出します。載らない物は下で帳簿に出します
                let src = typeset::book_adoc::write(&self.book);
                typeset::atomic::save(&p, |mut f| {
                    use std::io::Write as _;
                    f.write_all(src.as_bytes()).map_err(|e| e.to_string())
                })
            }
        } else if let Some(pw) = self.encrypt_pw.clone() {
            // 暗号化は zip 丸ごとが単位 — 一度メモリへ書いてから包む。
            // Agile 方式(AES-256。Excel 2013+ の既定)で書く — 本物と相互
            // 検証済み。読みは Standard(2007)も Agile も両方できる
            let mut plain = Vec::new();
            sheet::xlsx::write_with_report(&self.book, original, std::io::Cursor::new(&mut plain))
                .and_then(|r| {
                    xlsx_left_out = r.notes.clone();
                    anchor_report = Some(r);
                    ooxml::crypt::encrypt_agile(&plain, &pw)
                })
                .and_then(|enc| {
                    typeset::atomic::save(&p, |mut f| {
                        use std::io::Write as _;
                        f.write_all(&enc).map_err(|e| e.to_string())
                    })
                })
        } else {
            typeset::atomic::save(&p, |f| {
                let r = sheet::xlsx::write_with_report(&self.book, original, std::io::BufWriter::new(f))?;
                xlsx_left_out = r.notes.clone();
                anchor_report = Some(r);
                Ok(())
            })
        };
        drop(target);
        let written = saved.is_ok();
        match saved {
            Ok(_) => {
                // The new file holds what is on screen: the notes of the damaged one go
                if was_damaged {
                    self.notes.clear();
                }
                // 文に差し込む添え書きも画面の文言 — 訳さないと日本語だけ残る
                let enc_note = if self.encrypt_pw.is_some() {
                    ui::t!("encrypted")
                } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("xltx") || e.eq_ignore_ascii_case("ots")) {
                    ui::t!("template_opening_makes_new")
                } else if as_text {
                    ui::t!("formulas_kept_appearance_not")
                } else if !ods_left_out.is_empty() {
                    ui::t!("ods_not_written_listed")
                } else if !xlsx_left_out.is_empty() {
                    ui::t!("xlsx_not_written_listed")
                } else {
                    ""
                };
                for n in xlsx_left_out {
                    let n = SharedString::from(n);
                    if !self.notes.contains(&n) {
                        self.notes.push(n);
                    }
                }
                if as_ods {
                    self.notes = ods_left_out
                        .iter()
                        .map(|(what, n)| {
                            if what == "macros" {
                                SharedString::from(ods_part_name(what))
                            } else {
                                SharedString::from(format!("{} × {n}", ods_part_name(what)))
                            }
                        })
                        .collect();
                }
                // **載らなかった物を黙って落とさない。** 帳簿に出します
                if as_text {
                    self.notes =
                        typeset::book_adoc::write_report(&self.book).into_iter().map(SharedString::from).collect();
                    // **見た目の行き先を作ります**(E群)。`.adoc` のブックは
                    // 意味だけを持つので、列の幅・行の高さ・用紙はここで
                    // テンプレートへ出します。出さないと、保存して開き直す
                    // たびに幅が既定へ戻ります。
                    //
                    // **すでにある物は書き替えません**(2026-08-18 発注者
                    // 「テンプレートの持ち主は指示する人」)。1枚あるなら、
                    // 見た目はそちらの持ち物です
                    if let Some(m) = self.look_into_template(&p) {
                        self.notes.push(SharedString::from(m));
                    }
                }
                self.status = ui::tf!("saved_2", p.file_name().unwrap_or_default().to_string_lossy(), enc_note)
                .into();
                // The ordinary sheets over 180 rows: one line in the status bar
                if as_text {
                    if let Some(line) = self.long_sheets_after_save() {
                        self.status = format!("{} {line}", self.status).into();
                    }
                }
                self.acquire_lock(&p);
                Self::note_recent(&p);
                // **無事に保存できたら自動復旧の控えは捨てる。** 残すと
                // 次の起動で「前回落ちました」と嘘を言う。道が変わる
                // (名前を付けて保存)ときは古い道の分も捨てる
                self.drop_recover();
                self.set_path(Some(p));
                self.drop_recover();
                self.dirty = false;
                // The numbers the model keeps for the pictures, shapes and charts it read follow
                // the file just written, in the steps of Undo and Redo as well: the next save
                // reads that file as the original
                if let Some(r) = &anchor_report {
                    self.renumber_anchors(r);
                }
                // The pictures, shapes, text boxes and sparklines made in the app stay the
                // app's own objects after the save: the file marks their anchors, and the next
                // save takes them out of the carried drawing and writes them again from the
                // model, so a save never writes one twice and a deleted one is gone from the
                // file. Only the charts made through Python (`chart_part`) are written as parts
                // of their own that the next save carries over, so they become received ones
                let mut moved_chart = false;
                for sh in self.book.sheets.iter_mut().filter(|_| !as_ods) {
                    if sh.shapes_new.iter().any(|s| s.chart_part != 0) {
                        let (charts, rest): (Vec<_>, Vec<_>) =
                            std::mem::take(&mut sh.shapes_new).into_iter().partition(|s| s.chart_part != 0);
                        sh.shapes_new = rest;
                        sh.shapes.extend(charts);
                        moved_chart = true;
                    }
                }
                if moved_chart {
                    self.shape_sel = None;
                    self.shape_multi.clear();
                    self.shape_drag = None;
                    self.point_edit = None;
                }
            }
            Err(e) => self.status = ui::tf!("cant_save", e).into(),
        }
        written
    }
}

/// A line of the notes of an opened workbook: what the reader did not understand and how often.
/// The macros of the file are said in a sentence: they are never run. `xlsx` is true for a
/// workbook read by the xlsx reader, whose VBA project is kept by a save as .xlsm or .xltm
/// (DESIGN 2026-11-25); the VBA of an .xls and the macros of an .ods are never written
fn open_note(name: &str, count: usize, xlsx: bool) -> SharedString {
    if name == "macros" {
        return SharedString::from(if xlsx { ui::t!("macros_not_run_xlsm") } else { ui::t!("macros_not_run") });
    }
    SharedString::from(format!("{name} × {count}"))
}

/// The screen's name for a part the ods writer left out
/// (`sheet::ods::WriteReport`)
fn ods_part_name(what: &str) -> String {
    match what {
        "comment" => ui::t!("comment"),
        "hyperlink" => ui::t!("hyperlink_menu"),
        "conditional_formatting" => ui::t!("conditional_formatting"),
        "data_validation" => ui::t!("data_validation"),
        "shape" => ui::t!("shapes_images"),
        "table" => ui::t!("excel_tables"),
        "scenario" => ui::t!("scenario_part"),
        "macros" => ui::t!("macros_not_run"),
        "sheet_protection" => ui::t!("protect_sheet_2"),
        "filter" => ui::t!("filter_menu"),
        _ => return what.to_string(),
    }
    .to_string()
}

/// CSV のバイト列を、選んだ文字コードで字にする。読めなければ None。
/// `utf8bom` と `utf8` は同じ読み方(先頭の BOM はあれば外す)。
/// `sjis` は CP932(Excel の日本語版の CSV)。
pub(crate) fn decode_csv(bytes: &[u8], enc: &str) -> Option<String> {
    if enc == "sjis" {
        let (cow, _, had_err) = encoding_rs::SHIFT_JIS.decode(bytes);
        if had_err {
            return None;
        }
        return Some(cow.into_owned());
    }
    let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8(body.to_vec()).ok()
}

/// CSV の字を行と列に分ける(RFC 4180 の作法)。
/// 二重引用符で囲んだ中の区切り・改行・`""` を扱う。改行は CRLF でも LF でもよい。
/// 末尾の空行は数えない
pub(crate) fn parse_csv(text: &str, delim: char) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if quoted {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                }
            } else {
                field.push(ch);
            }
            continue;
        }
        match ch {
            '"' if field.is_empty() => quoted = true,
            c if c == delim => row.push(std::mem::take(&mut field)),
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            '\n' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            c => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod csv_tests {
    use super::*;

    #[test]
    fn quoted_fields_keep_commas_newlines_and_doubled_quotes() {
        let t = "名前,備考\r\n\"山田, 太郎\",\"1行目\n2行目\"\r\n鈴木,\"彼は\"\"はい\"\"と言った\"\r\n";
        let rows = parse_csv(t, ',');
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1], vec!["山田, 太郎", "1行目\n2行目"]);
        assert_eq!(rows[2], vec!["鈴木", "彼は\"はい\"と言った"]);
    }

    #[test]
    fn tab_and_semicolon_delimiters_split_the_same_way() {
        assert_eq!(parse_csv("a\tb\n1\t2", '\t'), vec![vec!["a", "b"], vec!["1", "2"]]);
        assert_eq!(parse_csv("a;b\n1;2\n", ';'), vec![vec!["a", "b"], vec!["1", "2"]]);
    }

    #[test]
    fn empty_trailing_line_is_not_a_row() {
        assert_eq!(parse_csv("a,b\r\n", ',').len(), 1);
        assert!(parse_csv("", ',').is_empty());
    }

    #[test]
    fn utf8_bom_is_dropped_and_shift_jis_is_decoded() {
        let mut b = vec![0xEF, 0xBB, 0xBF];
        b.extend_from_slice("部署,金額".as_bytes());
        assert_eq!(decode_csv(&b, "utf8bom").as_deref(), Some("部署,金額"));
        assert_eq!(decode_csv(&b, "utf8").as_deref(), Some("部署,金額"));
        let (sj, _, _) = encoding_rs::SHIFT_JIS.encode("部署,金額");
        assert_eq!(decode_csv(&sj, "sjis").as_deref(), Some("部署,金額"));
        // Shift_JIS のバイト列を UTF-8 として読むと断る(黙って化けさせない)
        assert!(decode_csv(&sj, "utf8bom").is_none());
    }
}

/// What [`Calc::sel_math`] counts in the selection.
pub(crate) struct SelMath {
    pub count: u64,
    /// How many of the counted cells are numbers; min, max and sum run over those.
    pub nums: u64,
    pub min: f64,
    pub max: f64,
    pub sum: f64,
}
